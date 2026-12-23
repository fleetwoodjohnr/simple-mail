//! Microsoft calendars, which have no CalDAV. Instances come already expanded and are turned
//! into iCalendar so the rest of the app reads one format.

use serde_json::{Value, json};

use super::ical::{self, Event};
use crate::{Error, Result, net};

const BASE: &str = "https://graph.microsoft.com/v1.0/me";

fn call(method: &str, url: &str, token: &str, body: Option<&Value>) -> Result<Value> {
    // Pages of results link to each other; the token must only ever go to Microsoft.
    if !url.starts_with("https://graph.microsoft.com/") {
        return Err(Error::new("Unexpected calendar address"));
    }
    let request = ureq::http::Request::builder()
        .method(method)
        .uri(url)
        .header("Authorization", format!("Bearer {token}"))
        .header("Content-Type", "application/json")
        .header("Prefer", "outlook.timezone=\"UTC\", outlook.body-content-type=\"text\"")
        .body(body.map(Value::to_string).unwrap_or_default())
        .map_err(|_| Error::new("Bad calendar address"))?;
    let failed = |e: ureq::Error| Error::new(format!("Couldn't reach Microsoft: {e}"));
    let mut response = net::http(url).run(request).map_err(failed)?;
    let status = response.status().as_u16();
    let text = response.body_mut().with_config().limit(16 << 20).read_to_string().map_err(failed)?;
    if !(200..300).contains(&status) {
        return Err(Error::new(format!("Microsoft refused the calendar request ({status})")));
    }
    Ok(serde_json::from_str(&text).unwrap_or(Value::Null))
}

fn pages(first: String, token: &str) -> Result<Vec<Value>> {
    let mut url = Some(first);
    let mut out = Vec::new();
    while let Some(next) = url.take() {
        let page = call("GET", &next, token, None)?;
        out.extend(page["value"].as_array().cloned().unwrap_or_default());
        url = page["@odata.nextLink"].as_str().map(str::to_string);
        if out.len() > 20_000 {
            break;
        }
    }
    Ok(out)
}

/// (id, name, color, readonly)
pub fn calendars(token: &str) -> Result<Vec<(String, String, String, bool)>> {
    Ok(pages(format!("{BASE}/calendars?$top=100"), token)?
        .iter()
        .filter_map(|c| {
            Some((
                c["id"].as_str()?.into(),
                c["name"].as_str().unwrap_or("Calendar").into(),
                c["hexColor"].as_str().unwrap_or("").into(),
                !c["canEdit"].as_bool().unwrap_or(false),
            ))
        })
        .collect())
}

fn seconds(value: &Value) -> Option<i64> {
    let text = value["dateTime"].as_str()?;
    chrono::NaiveDateTime::parse_from_str(text.split('.').next()?, "%Y-%m-%dT%H:%M:%S").ok().map(|t| t.and_utc().timestamp())
}

fn event(v: &Value) -> Option<(String, String)> {
    let text = |v: &Value| v.as_str().unwrap_or_default().to_string();
    let e = Event {
        uid: v["id"].as_str()?.into(),
        summary: text(&v["subject"]),
        location: text(&v["location"]["displayName"]),
        description: text(&v["body"]["content"]).trim().to_string(),
        start: seconds(&v["start"])?,
        end: seconds(&v["end"])?,
        all_day: v["isAllDay"].as_bool().unwrap_or(false),
        cancelled: v["isCancelled"].as_bool().unwrap_or(false),
        organizer: text(&v["organizer"]["emailAddress"]["address"]),
        attendees: v["attendees"].as_array().map(|a| a.iter().map(|x| text(&x["emailAddress"]["address"])).collect()).unwrap_or_default(),
        alarm: v["isReminderOn"].as_bool().unwrap_or(false).then(|| v["reminderMinutesBeforeStart"].as_i64().unwrap_or(15)),
        ..Default::default()
    };
    Some((e.uid.clone(), ical::write(std::slice::from_ref(&e))))
}

/// (event id, iCalendar text) for every instance between the two times.
pub fn events(token: &str, calendar: &str, from: i64, to: i64) -> Result<Vec<(String, String)>> {
    let stamp = |at: i64| chrono::DateTime::from_timestamp(at, 0).unwrap_or_default().format("%Y-%m-%dT%H:%M:%SZ").to_string();
    let url =
        format!("{BASE}/calendars/{}/calendarView?startDateTime={}&endDateTime={}&$top=200", segment(calendar), stamp(from), stamp(to));
    Ok(pages(url, token)?.iter().filter_map(event).collect())
}

fn segment(id: &str) -> String {
    id.bytes()
        .map(|b| if b.is_ascii_alphanumeric() || b"-_=".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") })
        .collect()
}

fn body(e: &Event) -> Value {
    let time = |at: i64| json!({"dateTime": chrono::DateTime::from_timestamp(at, 0).unwrap_or_default().format("%Y-%m-%dT%H:%M:%S").to_string(), "timeZone": "UTC"});
    let mut v = json!({
        "subject": e.summary,
        "location": {"displayName": e.location},
        "body": {"contentType": "text", "content": e.description},
        "start": time(e.start),
        "end": time(e.end),
        "isAllDay": e.all_day,
        "isReminderOn": e.alarm.is_some(),
        "reminderMinutesBeforeStart": e.alarm.unwrap_or(0),
        "attendees": e.attendees.iter().map(|a| json!({"emailAddress": {"address": a}, "type": "required"})).collect::<Vec<_>>(),
    });
    let day = chrono::DateTime::from_timestamp(e.start, 0).unwrap_or_default();
    let weekday = day.format("%A").to_string().to_lowercase();
    let pattern = match e.rrule.strip_prefix("FREQ=") {
        Some("DAILY") => Some(json!({"type": "daily", "interval": 1})),
        Some("WEEKLY") => Some(json!({"type": "weekly", "interval": 1, "daysOfWeek": [weekday]})),
        Some("MONTHLY") => {
            Some(json!({"type": "absoluteMonthly", "interval": 1, "dayOfMonth": day.format("%-d").to_string().parse::<u32>().unwrap_or(1)}))
        }
        Some("YEARLY") => Some(
            json!({"type": "absoluteYearly", "interval": 1, "dayOfMonth": day.format("%-d").to_string().parse::<u32>().unwrap_or(1), "month": day.format("%-m").to_string().parse::<u32>().unwrap_or(1)}),
        ),
        _ => None,
    };
    if let Some(pattern) = pattern {
        v["recurrence"] = json!({"pattern": pattern, "range": {"type": "noEnd", "startDate": day.format("%Y-%m-%d").to_string()}});
    }
    v
}

pub fn create(token: &str, calendar: &str, e: &Event) -> Result<()> {
    call("POST", &format!("{BASE}/calendars/{}/events", segment(calendar)), token, Some(&body(e))).map(drop)
}

pub fn update(token: &str, id: &str, e: &Event) -> Result<()> {
    call("PATCH", &format!("{BASE}/events/{}", segment(id)), token, Some(&body(e))).map(drop)
}

pub fn delete(token: &str, id: &str) -> Result<()> {
    call("DELETE", &format!("{BASE}/events/{}", segment(id)), token, None).map(drop)
}

/// `accept`, `tentativelyAccept` or `decline`.
pub fn respond(token: &str, id: &str, answer: &str) -> Result<()> {
    call("POST", &format!("{BASE}/events/{}/{answer}", segment(id)), token, Some(&json!({"sendResponse": true}))).map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn events_convert_both_ways() {
        let v = json!({"id": "AAk=", "subject": "Review", "start": {"dateTime": "2026-12-22T10:00:00.0000000"}, "end": {"dateTime": "2026-12-22T11:00:00.0000000"},
            "attendees": [{"emailAddress": {"address": "a@x.example"}}], "isReminderOn": true, "reminderMinutesBeforeStart": 5});
        let (id, ics) = event(&v).expect("event");
        let back = &ical::parse(&ics)[0];
        assert_eq!((id.as_str(), back.summary.as_str(), back.end - back.start, back.alarm), ("AAk=", "Review", 3600, Some(5)));
        let out = body(&Event { rrule: "FREQ=WEEKLY".into(), ..back.clone() });
        assert_eq!(out["recurrence"]["pattern"]["daysOfWeek"][0], "tuesday");
        assert_eq!(segment("a/b?c="), "a%2Fb%3Fc=");
        assert!(call("GET", "https://evil.example/", "t", None).is_err());
    }
}
