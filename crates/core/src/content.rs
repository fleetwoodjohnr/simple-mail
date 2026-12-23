//! Turning a received message into things that are safe to store and show. Everything here reads
//! hostile input.

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use mail_parser::{AddressList, MessageParser, MessagePart, MessageRef};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::model::Parsed;

fn addresses(list: Option<AddressList>) -> String {
    let Some(list) = list else { return String::new() };
    list.mailboxes()
        .filter_map(|m| {
            let address = m.address()?;
            Some(match m.name() {
                Some(name) if !name.is_empty() => format!("{} <{address}>", name.replace(['<', '>', '"', ','], " ").trim()),
                _ => address.to_string(),
            })
        })
        .collect::<Vec<_>>()
        .join(", ")
}

fn header(m: &MessageRef, name: &str) -> String {
    m.headers()
        .get(name.to_string())
        .map(|h| String::from_utf8_lossy(h.raw_value()).split_whitespace().collect::<Vec<_>>().join(" "))
        .unwrap_or_default()
}

/// What the person's own provider says about the sender: `spf=pass dkim=fail dmarc=none`.
fn authentication(m: &MessageRef) -> String {
    // The first header in the message is the one added last, by the receiving server.
    let first =
        m.headers().all("Authentication-Results".to_string()).next().map(|h| String::from_utf8_lossy(h.raw_value()).to_ascii_lowercase());
    let Some(first) = first else { return String::new() };
    ["spf", "dkim", "dmarc"]
        .iter()
        .filter_map(|check| {
            let at = first.find(&format!("{check}="))? + check.len() + 1;
            let result: String = first[at..].chars().take_while(char::is_ascii_alphabetic).collect();
            Some(format!("{check}={result}"))
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Unsubscribe {
    pub url: Option<String>,
    pub mailto: Option<String>,
    /// The sender supports unsubscribing without opening a page (RFC 8058).
    pub one_click: bool,
}

fn unsubscribe(m: &MessageRef) -> String {
    let raw = header(m, "List-Unsubscribe");
    let mut u = Unsubscribe { one_click: header(m, "List-Unsubscribe-Post").contains("One-Click"), ..Default::default() };
    for part in raw.split('<').skip(1).filter_map(|p| p.split('>').next()) {
        let link: String = part.split_whitespace().collect();
        if link.starts_with("https://") {
            u.url.get_or_insert(link);
        } else if link.starts_with("mailto:") {
            u.mailto.get_or_insert(link);
        }
    }
    u.one_click &= u.url.is_some();
    if u.url.is_none() && u.mailto.is_none() { String::new() } else { serde_json::to_string(&u).unwrap_or_default() }
}

/// Parses a whole message, or just its header block (`full` false).
pub fn parse(raw: &[u8], size: i64, fallback_date: i64, full: bool) -> Parsed {
    let parser = MessageParser::default();
    let message = if full { parser.parse(raw) } else { parser.parse_headers(raw) };
    let Some(message) = message else {
        let id = format!("{}@simple-mail.invalid", hex::encode(Sha256::digest(raw)));
        return Parsed {
            message_id: id.clone(),
            thread: id,
            date: fallback_date,
            size,
            subject: "(unreadable message)".into(),
            ..Default::default()
        };
    };
    let m = message.root();
    let header_end = raw.windows(4).position(|w| w == b"\r\n\r\n").unwrap_or(raw.len());
    let message_id = m
        .message_id()
        .filter(|id| !id.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| format!("{}@simple-mail.invalid", hex::encode(Sha256::digest(&raw[..header_end]))));
    // ponytail: the first reference is the start of the conversation; a client that trims
    // References splits the thread. Full JWZ threading if that shows up in practice.
    let thread = m
        .references()
        .and_then(|r| r.iter().next())
        .or_else(|| m.in_reply_to().and_then(|r| r.iter().next()))
        .map_or_else(|| message_id.clone(), str::to_string);
    let from = m.from().and_then(|f| f.first());
    let list_id =
        m.list_id().and_then(|l| l.first()).and_then(|a| a.address()).map(str::to_string).unwrap_or_else(|| header(&m, "List-Id"));
    let mut p = Parsed {
        message_id,
        thread,
        subject: m.subject().unwrap_or_default().trim().to_string(),
        from_name: from.and_then(|f| f.name()).unwrap_or_default().to_string(),
        from_addr: from.and_then(|f| f.address()).unwrap_or_default().to_string(),
        recipients: addresses(m.to()),
        cc: addresses(m.cc()),
        date: m.date().map(|d| d.to_timestamp()).filter(|d| *d > 0).unwrap_or(fallback_date),
        size,
        attach: m
            .content_type()
            .is_some_and(|c| c.ctype().eq_ignore_ascii_case("multipart") && c.subtype().is_some_and(|s| s.eq_ignore_ascii_case("mixed"))),
        snippet: String::new(),
        list_id,
        unsubscribe: unsubscribe(&m),
        auth: authentication(&m),
        text: String::new(),
    };
    // A wildly wrong clock must not pin a message to the top for ever.
    if p.date > fallback_date + 86_400 && fallback_date > 0 {
        p.date = fallback_date;
    }
    if full {
        let text = m.body_text(0).unwrap_or_default();
        p.snippet = text.split_whitespace().take(40).collect::<Vec<_>>().join(" ").chars().take(160).collect();
        p.text = text.chars().take(200_000).collect();
        p.attach = !attachment_parts(&m).is_empty();
    }
    p
}

fn is_calendar(p: &MessagePart) -> bool {
    p.content_type()
        .is_some_and(|c| c.ctype().eq_ignore_ascii_case("text") && c.subtype().is_some_and(|s| s.eq_ignore_ascii_case("calendar")))
}

fn attachment_parts<'m>(m: &MessageRef<'m>) -> Vec<MessagePart<'m>> {
    // Pictures the text refers to are part of the text, not files sent along.
    let html = m.body_html(0).unwrap_or_default();
    m.attachments()
        .filter(|p| !p.content_id().is_some_and(|id| html.contains(&format!("cid:{id}"))))
        // Likewise an invitation without a file name: the reader shows it as one.
        .filter(|p| !(p.attachment_name().is_none() && is_calendar(p)))
        .collect()
}

#[derive(Debug, Clone, Serialize)]
pub struct Attachment {
    pub index: usize,
    pub name: String,
    pub mime: String,
    pub size: usize,
    /// Opening it could run a program.
    pub risky: bool,
}

/// A name that is safe to create in the Downloads folder.
pub fn safe_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if c.is_control()
                || "/\\:*?\"<>|".contains(c)
                || ('\u{202a}'..='\u{202e}').contains(&c)
                || ('\u{2066}'..='\u{2069}').contains(&c)
            {
                '_'
            } else {
                c
            }
        })
        .collect();
    let cleaned = cleaned.trim_matches(['.', ' ']);
    if cleaned.is_empty() { "attachment".into() } else { cleaned.chars().take(180).collect() }
}

fn risky(name: &str) -> bool {
    const RISKY: &[&str] = &[
        "exe", "bat", "cmd", "com", "scr", "js", "jse", "vbs", "ps1", "jar", "msi", "sh", "run", "desktop", "appimage", "deb", "rpm",
        "apk", "dmg", "pkg", "app", "iso", "img", "lnk", "hta", "html", "htm", "svg", "docm", "xlsm", "pptm", "reg", "py",
    ];
    name.rsplit_once('.').is_some_and(|(_, ext)| RISKY.contains(&ext.to_ascii_lowercase().as_str()))
}

fn part_name(p: &MessagePart, n: usize) -> String {
    match p.attachment_name() {
        Some(name) => safe_name(name),
        None if p.is_message() => format!("message-{n}.eml"),
        None => format!("attachment-{n}"),
    }
}

/// The bytes and safe name of attachment `index` as listed by [`render`].
pub fn attachment(raw: &[u8], index: usize) -> Option<(String, Vec<u8>)> {
    let message = MessageParser::default().parse(raw)?;
    let m = message.root();
    let parts = attachment_parts(&m);
    let part = parts.get(index)?;
    Some((part_name(part, index + 1), part.decoded().into_owned()))
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct Body {
    /// A complete document for a sandboxed frame.
    pub html: String,
    /// The words alone, for quoting in a reply.
    pub text: String,
    /// The message is plain text (drawn in the app's own colors).
    pub plain: bool,
    /// Remote pictures that were not loaded.
    pub blocked: usize,
    pub attachments: Vec<Attachment>,
    /// An invitation or reply, as iCalendar text.
    pub invite: Option<String>,
    pub reply_to: String,
    pub references: Vec<String>,
}

pub struct View<'a> {
    pub dark: bool,
    /// Where allowed remote pictures are fetched from (the app's own protocol), or none to block.
    pub image_proxy: Option<&'a str>,
}

fn percent(text: &str) -> String {
    let mut out = String::with_capacity(text.len() * 2);
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Removes everything that runs, navigates on its own or phones home. `inline` maps a
/// Content-ID to a data: address. Returns the markup and how many remote pictures were held back.
pub fn sanitize(html: &str, inline: &HashMap<String, String>, image_proxy: Option<&str>) -> (String, usize) {
    // The sanitizer's filter must own what it uses.
    let blocked = Arc::new(AtomicUsize::new(0));
    let (counter, inline, proxy) = (blocked.clone(), inline.clone(), image_proxy.map(str::to_string));
    let mut builder = ammonia::Builder::default();
    builder
        .rm_clean_content_tags(["style"])
        .add_tags(["style", "font", "center"])
        .add_generic_attributes([
            "style",
            "class",
            "id",
            "align",
            "valign",
            "bgcolor",
            "width",
            "height",
            "border",
            "cellpadding",
            "cellspacing",
            "color",
            "face",
            "size",
            "dir",
            "lang",
        ])
        .url_schemes(["http", "https", "mailto", "cid", "data"].into_iter().collect())
        .url_relative(ammonia::UrlRelative::Deny)
        .link_rel(Some("noopener noreferrer"))
        .attribute_filter(move |element, attribute, value| {
            let lower = value.trim_start().to_ascii_lowercase();
            match (element, attribute) {
                ("img", "src") => {
                    if let Some(id) = value.strip_prefix("cid:") {
                        return inline.get(id).map(|d| Cow::Owned(d.clone()));
                    }
                    if lower.starts_with("data:image/") {
                        return Some(value.into());
                    }
                    match &proxy {
                        Some(proxy) if lower.starts_with("http") => Some(format!("{proxy}{}", percent(value)).into()),
                        _ => {
                            counter.fetch_add(1, Ordering::Relaxed);
                            None
                        }
                    }
                }
                // Links open in the system browser, so only addresses it may safely receive.
                (_, "href") => {
                    (lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("mailto:")).then(|| value.into())
                }
                (_, "src" | "cite" | "background") => None,
                _ => Some(value.into()),
            }
        });
    let clean = builder.clean(html).to_string();
    // Pictures named in CSS are stopped by the frame's content policy; count them for the banner.
    let css = clean.to_ascii_lowercase().matches("url(http").count()
        + clean.to_ascii_lowercase().matches("url('http").count()
        + clean.to_ascii_lowercase().matches("url(&quot;http").count();
    (clean, blocked.load(Ordering::Relaxed) + if image_proxy.is_none() { css } else { 0 })
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// Plain text with its web addresses made clickable.
fn linkify(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find("http://").into_iter().chain(rest.find("https://")).min() {
        out.push_str(&escape(&rest[..at]));
        let tail = &rest[at..];
        let end = tail.find(|c: char| c.is_whitespace() || "<>\"'".contains(c)).unwrap_or(tail.len());
        let link = tail[..end].trim_end_matches(['.', ',', ')', ']', ';', ':', '!', '?']);
        out.push_str(&format!("<a href=\"{0}\" rel=\"noopener noreferrer\">{0}</a>", escape(link)));
        rest = &tail[link.len()..];
    }
    out.push_str(&escape(rest));
    out
}

fn document(body: &str, plain: bool, view: &View) -> String {
    // Designed mail assumes a white page; plain text follows the app's theme.
    let (fg, bg, link) = if plain && view.dark {
        ("#ececf0", "transparent", "#8ab4ff")
    } else {
        ("#17171c", if plain { "transparent" } else { "#ffffff" }, "#1a5fd0")
    };
    let remote =
        view.image_proxy.map(|p| p.split('/').next().unwrap_or_default().to_string() + "//" + p.split('/').nth(2).unwrap_or_default());
    format!(
        "<!doctype html><html><head><meta charset=\"utf-8\"><meta name=\"color-scheme\" content=\"{}\">\
         <meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; style-src 'unsafe-inline'; img-src data: {}; script-src 'none'; form-action 'none'; base-uri 'none'\">\
         <style>html,body{{margin:0;padding:0}}body{{color:{fg};background:{bg};font:14px/1.55 'Inter Variable',system-ui,sans-serif;\
         padding:{};overflow-wrap:anywhere;user-select:text}}img{{max-width:100%;height:auto}}a{{color:{link}}}pre{{white-space:pre-wrap;font:inherit;margin:0}}\
         blockquote{{margin:8px 0 8px 2px;padding-left:12px;border-left:3px solid #9a9aa5}}table{{max-width:100%}}</style></head><body>{body}</body></html>",
        if plain && view.dark { "dark" } else { "light" },
        remote.unwrap_or_default(),
        if plain { "2px 0" } else { "16px" },
    )
}

/// Everything the reader needs to show one downloaded message.
pub fn render(raw: &[u8], view: &View) -> Body {
    let Some(message) = MessageParser::default().parse(raw) else {
        return Body { html: document("<pre>This message could not be read.</pre>", true, view), plain: true, ..Default::default() };
    };
    let m = message.root();
    let inline: HashMap<String, String> = m
        .parts()
        .filter_map(|p| {
            let id = p.content_id()?;
            let kind = p.content_type()?;
            let sub = kind.subtype()?.to_ascii_lowercase();
            (kind.ctype().eq_ignore_ascii_case("image")
                && ["png", "jpeg", "gif", "webp"].contains(&sub.as_str())
                && p.decoded_len() < 8 << 20)
                .then(|| (id.to_string(), format!("data:image/{sub};base64,{}", BASE64.encode(p.decoded()))))
        })
        .collect();
    let html = m.html_body().find(|p| matches!(p.kind(), mail_parser::PartKind::Html)).and_then(|p| p.text());
    let (body, blocked, plain) = match html {
        Some(html) => {
            let (clean, blocked) = sanitize(&html, &inline, view.image_proxy);
            (clean, blocked, false)
        }
        None => (format!("<pre>{}</pre>", linkify(&m.body_text(0).unwrap_or_default())), 0, true),
    };
    let attachments = attachment_parts(&m)
        .iter()
        .enumerate()
        .map(|(index, p)| {
            let name = part_name(p, index + 1);
            let mime = p
                .content_type()
                .map(|c| format!("{}/{}", c.ctype(), c.subtype().unwrap_or("octet-stream")).to_ascii_lowercase())
                .unwrap_or_default();
            Attachment { index, risky: risky(&name), name, mime, size: p.decoded_len() }
        })
        .collect();
    let invite = m
        .parts()
        .find(|p| is_calendar(p) || p.attachment_name().is_some_and(|n| n.ends_with(".ics")))
        .map(|p| String::from_utf8_lossy(&p.decoded()).into_owned())
        .filter(|ics| ics.contains("BEGIN:VEVENT"));
    Body {
        html: document(&body, plain, view),
        text: m.body_text(0).map(|t| t.into_owned()).unwrap_or_default(),
        plain,
        blocked,
        attachments,
        invite,
        reply_to: addresses(m.reply_to()),
        references: m.references().map(|r| r.iter().map(str::to_string).collect()).unwrap_or_default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Markup that has broken mail readers. Nothing here may survive in a form that runs or
    /// fetches.
    const HOSTILE: &[&str] = &[
        "<script>alert(1)</script>",
        "<img src=x onerror=alert(1)>",
        "<img src=\"https://tracker.example/p.gif\">",
        "<svg><style><img src=x onerror=alert(1)></style></svg>",
        "<math><mi><style></style><img src=x onerror=alert(1)></mi></math>",
        "<a href=\"javascript:alert(1)\">x</a>",
        "<a href=\"data:text/html,<script>alert(1)</script>\">x</a>",
        "<iframe src=\"https://evil.example\"></iframe>",
        "<form action=\"https://evil.example\"><input name=password></form>",
        "<meta http-equiv=refresh content=\"0;url=https://evil.example\">",
        "<base href=\"https://evil.example/\">",
        "<object data=\"https://evil.example\"></object><embed src=x>",
        "<link rel=stylesheet href=\"https://evil.example/x.css\">",
        "<style></style><img src=\"//evil.example/a.png\">",
        "<body onload=alert(1)><div onclick=alert(1)>x</div>",
        "<noscript><p title=\"</noscript><img src=x onerror=alert(1)>\">",
        "<table background=\"https://evil.example/b.png\"><tr><td>x</td></tr></table>",
        "<video src=\"https://evil.example/v.mp4\" poster=\"https://evil.example/p.png\"></video>",
    ];

    #[test]
    fn hostile_markup_is_removed() {
        for input in HOSTILE {
            let (clean, _) = sanitize(input, &HashMap::new(), None);
            let low = clean.to_ascii_lowercase();
            // Inside a style element text is inert; no element may carry any of these.
            let outside_style: String = low
                .split("<style>")
                .enumerate()
                .map(|(n, s)| if n == 0 { s.to_string() } else { s.split_once("</style>").map(|x| x.1.to_string()).unwrap_or_default() })
                .collect();
            for bad in [
                "<script",
                "onerror",
                "onload",
                "onclick",
                "javascript:",
                "<iframe",
                "<form",
                "<input",
                "<meta",
                "<base",
                "<object",
                "<embed",
                "<link",
                "<video",
                "src=\"http",
                "src=\"//",
                "background=",
                "data:text",
            ] {
                assert!(!outside_style.contains(bad), "{input} kept {bad}: {clean}");
            }
        }
    }

    #[test]
    fn remote_pictures_are_counted_and_only_proxied_when_allowed() {
        let html = "<img src=\"https://t.example/a.gif?u=1&v=2\"><img src=cid:logo>";
        let inline = HashMap::from([("logo".to_string(), "data:image/png;base64,AA==".to_string())]);
        let (blocked, n) = sanitize(html, &inline, None);
        assert_eq!(n, 1);
        assert!(!blocked.contains("t.example") && blocked.contains("data:image/png"));
        let (shown, n) = sanitize(html, &inline, Some("sm://localhost/img?u="));
        assert_eq!(n, 0);
        assert!(shown.contains("sm://localhost/img?u=https%3A%2F%2Ft.example%2Fa.gif%3Fu%3D1%26v%3D2"));
    }

    const MESSAGE: &[u8] =
        b"Message-ID: <2@x>\r\nReferences: <1@x>\r\nFrom: Ada <ada@example.com>\r\nTo: Bo <bo@example.com>, c@example.com\r\n\
Subject: Hello\r\nDate: Tue, 22 Dec 2026 10:00:00 +0000\r\nAuthentication-Results: mx.example.com; spf=pass x; dkim=fail; dmarc=pass\r\n\
List-Unsubscribe: <mailto:u@x.example>, <https://x.example/u>\r\nList-Unsubscribe-Post: List-Unsubscribe=One-Click\r\n\
Content-Type: multipart/mixed; boundary=b\r\n\r\n--b\r\nContent-Type: text/plain\r\n\r\nSee https://example.com/a. <b>\r\n\
--b\r\nContent-Type: application/octet-stream\r\nContent-Disposition: attachment; filename=\"../../.bashrc.sh\"\r\n\r\nrm -rf\r\n--b--\r\n";

    #[test]
    fn messages_parse_into_headers_threads_and_safe_attachments() {
        let p = parse(MESSAGE, 500, 1_900_000_000, true);
        assert_eq!((p.message_id.as_str(), p.thread.as_str(), p.from_addr.as_str()), ("2@x", "1@x", "ada@example.com"));
        assert_eq!(p.recipients, "Bo <bo@example.com>, c@example.com");
        assert_eq!(p.auth, "spf=pass dkim=fail dmarc=pass");
        assert!(p.attach && p.unsubscribe.contains("\"one_click\":true"));
        let body = render(MESSAGE, &View { dark: false, image_proxy: None });
        assert!(body.plain && body.html.contains("<a href=\"https://example.com/a\"") && body.html.contains("&lt;b&gt;"));
        assert_eq!((body.attachments[0].name.as_str(), body.attachments[0].risky), ("_.._.bashrc.sh", true));
        assert_eq!(attachment(MESSAGE, 0).map(|a| a.1), Some(b"rm -rf".to_vec()));
        // Headers alone are enough to list a message.
        let head = parse(&MESSAGE[..MESSAGE.windows(4).position(|w| w == b"\r\n\r\n").expect("end") + 4], 500, 1_900_000_000, false);
        assert_eq!((head.subject.as_str(), head.attach, head.snippet.as_str()), ("Hello", true, ""));
    }
}
