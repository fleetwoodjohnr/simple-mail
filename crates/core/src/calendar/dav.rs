//! CalDAV: finding calendars and reading and writing events.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use url::Url;

use crate::{Error, Result, net};

pub enum Login {
    Basic { user: String, password: String },
    Bearer(String),
}

impl Login {
    fn header(&self) -> String {
        match self {
            Login::Basic { user, password } => format!("Basic {}", BASE64.encode(format!("{user}:{password}"))),
            Login::Bearer(token) => format!("Bearer {token}"),
        }
    }
}

/// The password must not follow a redirect to someone else's server.
fn same_site(a: &Url, b: &Url) -> bool {
    let site = |u: &Url| {
        let host = u.host_str().unwrap_or_default();
        let parts: Vec<&str> = host.rsplit('.').take(2).collect();
        if host.parse::<std::net::IpAddr>().is_ok() || parts.len() < 2 { host.to_string() } else { parts.join(".") }
    };
    site(a) == site(b) && (b.scheme() == "https" || b.host_str().is_some_and(net::is_local))
}

struct Reply {
    status: u16,
    body: String,
    etag: String,
    url: Url,
}

fn request(method: &str, url: &Url, login: &Login, headers: &[(&str, &str)], body: &str) -> Result<Reply> {
    let mut url = url.clone();
    for _ in 0..5 {
        let mut builder = ureq::http::Request::builder().method(method).uri(url.as_str()).header("Authorization", login.header());
        for (name, value) in headers {
            builder = builder.header(*name, *value);
        }
        let request = builder.body(body.to_string()).map_err(|_| Error::new("Bad calendar address"))?;
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .timeout_global(Some(std::time::Duration::from_secs(60)))
            .https_only(!url.host_str().is_some_and(net::is_local))
            .user_agent("simple-mail")
            .allow_non_standard_methods(true)
            .http_status_as_error(false)
            .max_redirects(0)
            .max_redirects_will_error(false)
            .build()
            .into();
        let mut response = agent.run(request).map_err(|e| Error::new(format!("Couldn't reach the calendar server: {e}")))?;
        let status = response.status().as_u16();
        let header = |n: &str| response.headers().get(n).and_then(|v| v.to_str().ok()).map(str::to_string);
        if (300..400).contains(&status) {
            let next =
                header("location").and_then(|l| url.join(&l).ok()).ok_or_else(|| Error::new("The calendar server redirected nowhere"))?;
            if !same_site(&url, &next) {
                return Err(Error::new("The calendar server redirected to another site"));
            }
            url = next;
            continue;
        }
        let etag = header("etag").unwrap_or_default();
        let body = response
            .body_mut()
            .with_config()
            .limit(32 << 20)
            .read_to_string()
            .map_err(|e| Error::new(format!("Calendar download failed: {e}")))?;
        return Ok(Reply { status, body, etag, url });
    }
    Err(Error::new("The calendar server redirects too often"))
}

fn check(status: u16) -> Result<()> {
    match status {
        200..300 => Ok(()),
        401 | 403 => Err(Error::new("The calendar server refused the sign-in or the change")),
        412 => Err(Error::new("The event changed on the server. Refresh and try again")),
        _ => Err(Error::new(format!("The calendar server answered {status}"))),
    }
}

fn propfind(url: &Url, login: &Login, depth: &str, props: &str) -> Result<(String, Url)> {
    let body = format!(
        "<?xml version=\"1.0\"?><d:propfind xmlns:d=\"DAV:\" xmlns:c=\"urn:ietf:params:xml:ns:caldav\" xmlns:i=\"http://apple.com/ns/ical/\"><d:prop>{props}</d:prop></d:propfind>"
    );
    let reply = request("PROPFIND", url, login, &[("Depth", depth), ("Content-Type", "application/xml; charset=utf-8")], &body)?;
    check(reply.status)?;
    Ok((reply.body, reply.url))
}

fn child_href(xml: &str, property: &str) -> Option<String> {
    let doc = roxmltree::Document::parse(xml).ok()?;
    let node = doc.descendants().find(|n| n.tag_name().name() == property)?;
    node.descendants().find(|n| n.tag_name().name() == "href")?.text().map(|t| t.trim().to_string())
}

#[derive(Debug, Clone)]
pub struct Found {
    pub url: String,
    pub name: String,
    pub color: String,
    pub readonly: bool,
}

fn collections(xml: &str, base: &Url) -> Vec<Found> {
    let Ok(doc) = roxmltree::Document::parse(xml) else { return vec![] };
    let mut out = Vec::new();
    for response in doc.descendants().filter(|n| n.tag_name().name() == "response") {
        let has = |name: &str| response.descendants().any(|n| n.tag_name().name() == name);
        let text = |name: &str| {
            response.descendants().find(|n| n.tag_name().name() == name).and_then(|n| n.text()).map(str::trim).unwrap_or_default()
        };
        let is_calendar = response
            .descendants()
            .any(|n| n.tag_name().name() == "resourcetype" && n.children().any(|c| c.tag_name().name() == "calendar"));
        let components: Vec<&str> =
            response.descendants().filter(|n| n.tag_name().name() == "comp").filter_map(|n| n.attribute("name")).collect();
        if !is_calendar || (!components.is_empty() && !components.contains(&"VEVENT")) {
            continue;
        }
        let Ok(url) = base.join(text("href")) else { continue };
        // Privileges are listed only by servers that support them; without them, assume writable.
        let readonly = has("current-user-privilege-set") && !has("write") && !has("write-content") && !has("bind") && !has("all");
        let color = text("calendar-color");
        out.push(Found {
            name: if text("displayname").is_empty() { "Calendar".into() } else { text("displayname").to_string() },
            color: color.get(..7).filter(|c| c.starts_with('#')).unwrap_or_default().to_string(),
            url: url.to_string(),
            readonly,
        });
    }
    out
}

/// The calendars behind a server or account address.
pub fn discover(start: &str, login: &Login) -> Result<Vec<Found>> {
    let start = Url::parse(start).map_err(|_| Error::new("That is not a web address"))?;
    let mut tries = vec![start.clone()];
    if start.path() == "/" {
        tries.extend(start.join("/.well-known/caldav").ok());
        tries.reverse();
    }
    let mut last = Error::new("No calendars were found there");
    for url in tries {
        let attempt = || -> Result<Vec<Found>> {
            let (xml, at) = propfind(&url, login, "0", "<d:current-user-principal/>")?;
            let principal = child_href(&xml, "current-user-principal").and_then(|h| at.join(&h).ok()).unwrap_or(at);
            let (xml, at) = propfind(&principal, login, "0", "<c:calendar-home-set/>")?;
            let home = child_href(&xml, "calendar-home-set").and_then(|h| at.join(&h).ok()).unwrap_or(at);
            let (xml, at) = propfind(
                &home,
                login,
                "1",
                "<d:resourcetype/><d:displayname/><d:current-user-privilege-set/><c:supported-calendar-component-set/><i:calendar-color/>",
            )?;
            Ok(collections(&xml, &at))
        };
        match attempt() {
            Ok(found) if !found.is_empty() => return Ok(found),
            Ok(_) => {}
            Err(e) => last = e,
        }
    }
    Err(last)
}

/// (address, etag, iCalendar text) of every event between the two times.
pub fn events(calendar: &str, login: &Login, from: i64, to: i64) -> Result<Vec<(String, String, String)>> {
    let url = Url::parse(calendar).map_err(|_| Error::new("Bad calendar address"))?;
    let stamp = |at: i64| chrono::DateTime::from_timestamp(at, 0).unwrap_or_default().format("%Y%m%dT%H%M%SZ").to_string();
    let body = format!(
        "<?xml version=\"1.0\"?><c:calendar-query xmlns:d=\"DAV:\" xmlns:c=\"urn:ietf:params:xml:ns:caldav\"><d:prop><d:getetag/><c:calendar-data/></d:prop>\
         <c:filter><c:comp-filter name=\"VCALENDAR\"><c:comp-filter name=\"VEVENT\"><c:time-range start=\"{}\" end=\"{}\"/></c:comp-filter></c:comp-filter></c:filter></c:calendar-query>",
        stamp(from),
        stamp(to)
    );
    let reply = request("REPORT", &url, login, &[("Depth", "1"), ("Content-Type", "application/xml; charset=utf-8")], &body)?;
    check(reply.status)?;
    let doc = roxmltree::Document::parse(&reply.body).map_err(|_| Error::new("The calendar server sent an unreadable answer"))?;
    Ok(doc
        .descendants()
        .filter(|n| n.tag_name().name() == "response")
        .filter_map(|r| {
            let text = |name: &str| r.descendants().find(|n| n.tag_name().name() == name).and_then(|n| n.text());
            let href = reply.url.join(text("href")?.trim()).ok()?;
            Some((href.to_string(), text("getetag").unwrap_or_default().to_string(), text("calendar-data")?.to_string()))
        })
        .collect())
}

/// Creates (empty etag) or replaces an event. Returns the new etag, if the server says.
pub fn put(href: &str, etag: &str, ics: &str, login: &Login) -> Result<String> {
    let url = Url::parse(href).map_err(|_| Error::new("Bad event address"))?;
    let condition = if etag.is_empty() { ("If-None-Match", "*") } else { ("If-Match", etag) };
    let reply = request("PUT", &url, login, &[("Content-Type", "text/calendar; charset=utf-8"), condition], ics)?;
    check(reply.status)?;
    Ok(reply.etag)
}

pub fn delete(href: &str, etag: &str, login: &Login) -> Result<()> {
    let url = Url::parse(href).map_err(|_| Error::new("Bad event address"))?;
    let headers: &[(&str, &str)] = if etag.is_empty() { &[] } else { &[("If-Match", etag)] };
    let reply = request("DELETE", &url, login, headers, "")?;
    if reply.status == 404 { Ok(()) } else { check(reply.status) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calendars_are_picked_out_of_a_listing() {
        let xml = r#"<d:multistatus xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav" xmlns:i="http://apple.com/ns/ical/">
<d:response><d:href>/u/home/</d:href><d:propstat><d:prop><d:resourcetype><d:collection/></d:resourcetype></d:prop></d:propstat></d:response>
<d:response><d:href>/u/home/work/</d:href><d:propstat><d:prop><d:resourcetype><d:collection/><c:calendar/></d:resourcetype>
<d:displayname>Work</d:displayname><i:calendar-color>#FF0000FF</i:calendar-color><d:current-user-privilege-set><d:privilege><d:read/></d:privilege></d:current-user-privilege-set></d:prop></d:propstat></d:response>
<d:response><d:href>/u/home/tasks/</d:href><d:propstat><d:prop><d:resourcetype><c:calendar/></d:resourcetype>
<c:supported-calendar-component-set><c:comp name="VTODO"/></c:supported-calendar-component-set></d:prop></d:propstat></d:response></d:multistatus>"#;
        let found = collections(xml, &Url::parse("https://dav.example/").expect("url"));
        assert_eq!(found.len(), 1);
        assert_eq!(
            (found[0].url.as_str(), found[0].color.as_str(), found[0].readonly),
            ("https://dav.example/u/home/work/", "#FF0000", true)
        );
        let u = |s| Url::parse(s).expect("url");
        assert!(same_site(&u("https://caldav.icloud.com/"), &u("https://p55-caldav.icloud.com/x")));
        assert!(!same_site(&u("https://caldav.icloud.com/"), &u("https://evil.example/")));
        assert!(!same_site(&u("https://a.example.com/"), &u("http://a.example.com/")));
    }
}
