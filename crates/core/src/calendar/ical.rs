//! The iCalendar format: reading, repeating events, and writing.

use chrono::{DateTime, Local, NaiveDate, NaiveDateTime, TimeZone, Utc};
use chrono_tz::Tz;

/// One `NAME;PARAM=x:VALUE` line.
#[derive(Debug, Clone)]
pub struct Property {
    pub name: String,
    pub params: Vec<(String, String)>,
    pub value: String,
}

impl Property {
    pub fn param(&self, name: &str) -> Option<&str> {
        self.params.iter().find(|p| p.0 == name).map(|p| p.1.as_str())
    }
}

fn property(line: &str) -> Option<Property> {
    let mut quoted = false;
    let colon = line
        .char_indices()
        .find(|&(_, c)| {
            quoted ^= c == '"';
            c == ':' && !quoted
        })?
        .0;
    let (head, value) = (&line[..colon], &line[colon + 1..]);
    let mut parts = head.split(';');
    let name = parts.next()?.to_ascii_uppercase();
    let params = parts.filter_map(|p| p.split_once('=')).map(|(k, v)| (k.to_ascii_uppercase(), v.trim_matches('"').to_string())).collect();
    Some(Property { name, params, value: value.to_string() })
}

pub fn unescape(text: &str) -> String {
    let mut out = String::new();
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('n' | 'N') => out.push('\n'),
                Some(other) => out.push(other),
                None => break,
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn escape(text: &str) -> String {
    text.replace('\\', "\\\\").replace(';', "\\;").replace(',', "\\,").replace("\r\n", "\\n").replace(['\n', '\r'], "\\n")
}

/// The properties of each `VEVENT`, with alarms and other nested parts left out, plus the
/// minutes before the start its first alarm asks for.
pub fn events(ics: &str) -> Vec<(Vec<Property>, Option<i64>)> {
    let unfolded = ics.replace("\r\n", "\n").replace("\n ", "").replace("\n\t", "");
    let mut out = Vec::new();
    let mut current: Option<(Vec<Property>, Option<i64>)> = None;
    let mut depth = 0;
    for p in unfolded.lines().filter_map(property) {
        match (p.name.as_str(), p.value.to_ascii_uppercase().as_str()) {
            ("BEGIN", "VEVENT") => current = Some((Vec::new(), None)),
            ("END", "VEVENT") => out.extend(current.take()),
            ("BEGIN", _) if current.is_some() => depth += 1,
            ("END", _) if current.is_some() && depth > 0 => depth -= 1,
            _ => {
                if let Some((properties, alarm)) = current.as_mut() {
                    if depth == 0 {
                        properties.push(p);
                    } else if p.name == "TRIGGER" && alarm.is_none() {
                        *alarm = before(&p.value);
                    }
                }
            }
        }
    }
    out
}

/// `-PT15M`, `-P1DT2H` as minutes before.
fn before(trigger: &str) -> Option<i64> {
    let rest = trigger.strip_prefix('-')?.strip_prefix('P')?;
    let (mut total, mut number) = (0i64, String::new());
    for c in rest.chars() {
        match c {
            '0'..='9' => number.push(c),
            'T' => {}
            unit => {
                let n: i64 = number.parse().ok()?;
                number.clear();
                total += n * match unit {
                    'W' => 10_080,
                    'D' => 1440,
                    'H' => 60,
                    'M' => 1,
                    _ => 0,
                };
            }
        }
    }
    Some(total)
}

fn local_zone() -> Tz {
    iana_time_zone::get_timezone().ok().and_then(|z| z.parse().ok()).unwrap_or(chrono_tz::UTC)
}

/// A date or time value: (unix seconds, whether it names a whole day, its time zone).
pub fn time(p: &Property) -> Option<(i64, bool, Tz)> {
    let v = p.value.trim();
    if v.len() == 8 {
        let day = NaiveDate::parse_from_str(v, "%Y%m%d").ok()?;
        return Some((day.and_hms_opt(0, 0, 0)?.and_utc().timestamp(), true, chrono_tz::UTC));
    }
    let utc = v.ends_with('Z');
    let naive = NaiveDateTime::parse_from_str(v.trim_end_matches('Z'), "%Y%m%dT%H%M%S").ok()?;
    let zone = if utc { chrono_tz::UTC } else { p.param("TZID").and_then(|z| z.parse().ok()).unwrap_or_else(local_zone) };
    // A time skipped by daylight saving is read an hour later.
    let at = zone
        .from_local_datetime(&naive)
        .earliest()
        .or_else(|| zone.from_local_datetime(&(naive + chrono::Duration::hours(1))).earliest())?;
    Some((at.timestamp(), false, zone))
}

#[derive(Debug, Clone, Default)]
pub struct Event {
    pub uid: String,
    pub summary: String,
    pub location: String,
    pub description: String,
    pub start: i64,
    pub end: i64,
    pub all_day: bool,
    pub zone: Option<Tz>,
    pub rrule: String,
    pub excluded: Vec<i64>,
    /// Set on a changed instance of a repeating event: the start it replaces.
    pub recurrence_id: Option<i64>,
    pub cancelled: bool,
    pub organizer: String,
    pub attendees: Vec<String>,
    pub sequence: i64,
    pub alarm: Option<i64>,
}

fn mail_address(value: &str) -> String {
    value.strip_prefix("mailto:").or_else(|| value.strip_prefix("MAILTO:")).unwrap_or(value).to_string()
}

pub fn parse(ics: &str) -> Vec<Event> {
    events(ics)
        .into_iter()
        .filter_map(|(properties, alarm)| {
            let mut e = Event { alarm, ..Default::default() };
            let mut end = None;
            let mut duration = None;
            for p in &properties {
                match p.name.as_str() {
                    "UID" => e.uid = p.value.clone(),
                    "SUMMARY" => e.summary = unescape(&p.value),
                    "LOCATION" => e.location = unescape(&p.value),
                    "DESCRIPTION" => e.description = unescape(&p.value),
                    "DTSTART" => {
                        let (at, day, zone) = time(p)?;
                        (e.start, e.all_day, e.zone) = (at, day, Some(zone));
                    }
                    "DTEND" => end = time(p).map(|t| t.0),
                    "DURATION" => duration = before(&format!("-{}", p.value)).map(|m| m * 60),
                    "RRULE" => e.rrule = p.value.clone(),
                    "EXDATE" => {
                        for value in p.value.split(',') {
                            e.excluded.extend(time(&Property { value: value.to_string(), ..p.clone() }).map(|t| t.0));
                        }
                    }
                    "RECURRENCE-ID" => e.recurrence_id = time(p).map(|t| t.0),
                    "STATUS" => e.cancelled = p.value.eq_ignore_ascii_case("CANCELLED"),
                    "ORGANIZER" => e.organizer = mail_address(&p.value),
                    "ATTENDEE" => e.attendees.push(mail_address(&p.value)),
                    "SEQUENCE" => e.sequence = p.value.parse().unwrap_or(0),
                    _ => {}
                }
            }
            e.zone?;
            e.end = end.or(duration.map(|d| e.start + d)).unwrap_or(if e.all_day { e.start + 86_400 } else { e.start });
            Some(e)
        })
        .collect()
}

/// The starts of a repeating event that overlap `from..to`.
fn repeats(e: &Event, from: i64, to: i64) -> Option<Vec<i64>> {
    let zone = e.zone.unwrap_or(chrono_tz::UTC);
    let start: DateTime<Tz> = zone.timestamp_opt(e.start, 0).single()?;
    // The library wants UNTIL in UTC for a zoned start; calendars often write it as a bare date.
    let rule: String = e
        .rrule
        .split(';')
        .map(|part| match part.split_once('=') {
            Some(("UNTIL", until)) if until.len() == 8 => format!("UNTIL={until}T235959Z"),
            Some(("UNTIL", until)) if !until.ends_with('Z') => format!("UNTIL={until}Z"),
            _ => part.to_string(),
        })
        .collect::<Vec<_>>()
        .join(";");
    let text = format!("DTSTART;TZID={}:{}\nRRULE:{rule}", zone.name(), start.format("%Y%m%dT%H%M%S"));
    let set: rrule::RRuleSet = text.parse().ok()?;
    let edge = |at: i64| Utc.timestamp_opt(at, 0).single().map(|t| t.with_timezone(&rrule::Tz::UTC));
    let length = (e.end - e.start).max(0);
    let found = set.after(edge(from - length)?).before(edge(to)?).all(1000).dates;
    Some(found.into_iter().map(|d| d.timestamp()).collect())
}

/// Every instance within `from..to` of the events in one resource, with changed instances and
/// exclusions taken into account. Each comes with its original start.
pub fn occurrences(events: &[Event], from: i64, to: i64) -> Vec<(Event, i64)> {
    let mut out = Vec::new();
    let changed: Vec<(&str, i64)> = events.iter().filter_map(|e| Some((e.uid.as_str(), e.recurrence_id?))).collect();
    for e in events {
        let overlaps = |start: i64, end: i64| start < to && end.max(start + 1) > from;
        if e.rrule.is_empty() || e.recurrence_id.is_some() {
            if !e.cancelled && overlaps(e.start, e.end) {
                out.push((e.clone(), e.recurrence_id.unwrap_or(e.start)));
            }
            continue;
        }
        // A rule that can't be read still shows its first instance.
        let starts = repeats(e, from, to).unwrap_or_else(|| vec![e.start]);
        for start in starts {
            if e.cancelled || e.excluded.contains(&start) || changed.contains(&(e.uid.as_str(), start)) {
                continue;
            }
            let end = start + (e.end - e.start);
            if overlaps(start, end) {
                out.push((Event { start, end, ..e.clone() }, start));
            }
        }
    }
    out
}

fn stamp(at: i64) -> String {
    Utc.timestamp_opt(at, 0).single().unwrap_or_default().format("%Y%m%dT%H%M%SZ").to_string()
}

fn when(name: &str, at: i64, all_day: bool, zoned: bool) -> String {
    let utc = Utc.timestamp_opt(at, 0).single().unwrap_or_default();
    if all_day {
        format!("{name};VALUE=DATE:{}", utc.format("%Y%m%d"))
    } else if zoned {
        let zone = local_zone();
        format!("{name};TZID={}:{}", zone.name(), utc.with_timezone(&zone).format("%Y%m%dT%H%M%S"))
    } else {
        format!("{name}:{}", stamp(at))
    }
}

/// Folds long lines as the format requires.
fn fold(lines: &[String]) -> String {
    let mut out = String::new();
    for line in lines {
        let mut length = 0;
        for c in line.chars() {
            if length + c.len_utf8() > 74 {
                out.push_str("\r\n ");
                length = 1;
            }
            out.push(c);
            length += c.len_utf8();
        }
        out.push_str("\r\n");
    }
    out
}

fn wrap(method: &str, events: Vec<String>) -> String {
    let mut lines = vec!["BEGIN:VCALENDAR".to_string(), "VERSION:2.0".into(), "PRODID:-//Simple Mail//EN".into()];
    if !method.is_empty() {
        lines.push(format!("METHOD:{method}"));
    }
    lines.extend(events);
    lines.push("END:VCALENDAR".into());
    fold(&lines)
}

fn event_lines(e: &Event) -> Vec<String> {
    // Repeating events keep their wall-clock time across daylight saving.
    let zoned = !e.rrule.is_empty();
    let mut lines = vec![
        "BEGIN:VEVENT".to_string(),
        format!("UID:{}", e.uid.replace(['\r', '\n'], "")),
        format!("DTSTAMP:{}", stamp(crate::now())),
        format!("SEQUENCE:{}", e.sequence),
        when("DTSTART", e.start, e.all_day, zoned),
        when("DTEND", e.end, e.all_day, zoned),
        format!("SUMMARY:{}", escape(&e.summary)),
    ];
    if let Some(at) = e.recurrence_id {
        lines.push(when("RECURRENCE-ID", at, e.all_day, zoned));
    }
    if !e.location.is_empty() {
        lines.push(format!("LOCATION:{}", escape(&e.location)));
    }
    if !e.description.is_empty() {
        lines.push(format!("DESCRIPTION:{}", escape(&e.description)));
    }
    if !e.rrule.is_empty() {
        lines.push(format!("RRULE:{}", e.rrule.replace(['\r', '\n'], "")));
    }
    for x in &e.excluded {
        lines.push(when("EXDATE", *x, e.all_day, zoned));
    }
    let address = |a: &str| a.replace(['\r', '\n', ';', ':', '"'], "");
    if !e.organizer.is_empty() {
        lines.push(format!("ORGANIZER:mailto:{}", address(&e.organizer)));
    }
    for a in &e.attendees {
        lines.push(format!("ATTENDEE:mailto:{}", address(a)));
    }
    if let Some(minutes) = e.alarm {
        lines.extend([
            "BEGIN:VALARM".into(),
            "ACTION:DISPLAY".into(),
            "DESCRIPTION:Reminder".into(),
            format!("TRIGGER:-PT{minutes}M"),
            "END:VALARM".into(),
        ]);
    }
    lines.push("END:VEVENT".into());
    lines
}

/// One stored resource: a series and its changed instances.
pub fn write(events: &[Event]) -> String {
    wrap("", events.iter().flat_map(event_lines).collect())
}

/// The answer to an invitation (`ACCEPTED`, `TENTATIVE` or `DECLINED`).
pub fn reply(e: &Event, me: &str, status: &str) -> String {
    let mine = Event { attendees: vec![], alarm: None, rrule: String::new(), excluded: vec![], description: String::new(), ..e.clone() };
    let mut lines = event_lines(&mine);
    let at = lines.len() - 1;
    lines.insert(at, format!("ATTENDEE;PARTSTAT={status}:mailto:{}", me.replace(['\r', '\n', ';', ':'], "")));
    wrap("REPLY", lines)
}

/// Today's date where the person is, for tests and defaults.
pub fn today() -> NaiveDate {
    Local::now().date_naive()
}

#[cfg(test)]
mod tests {
    use super::*;

    const WEEKLY: &str = "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:a\r\nSUMMARY:Stand\\, up\r\nDTSTART;TZID=Europe/Berlin:20261019T090000\r\n\
DTEND;TZID=Europe/Berlin:20261019T093000\r\nRRULE:FREQ=WEEKLY;UNTIL=20261116\r\nEXDATE;TZID=Europe/Berlin:20261102T090000\r\n\
BEGIN:VALARM\r\nTRIGGER:-P1DT1H\r\nDESCRIPTION:not the event's\r\nEND:VALARM\r\nEND:VEVENT\r\nBEGIN:VEVENT\r\nUID:a\r\n\
SUMMARY:Moved\r\nRECURRENCE-ID;TZID=Europe/Berlin:20261109T090000\r\nDTSTART;TZID=Europe/Berlin:20261110T100000\r\n\
DURATION:PT1H\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";

    #[test]
    fn a_series_keeps_local_time_and_honours_changes() {
        let parsed = parse(WEEKLY);
        assert_eq!((parsed.len(), parsed[0].summary.as_str(), parsed[0].alarm), (2, "Stand, up", Some(1500)));
        let mut got: Vec<(String, String)> = occurrences(&parsed, 1_790_000_000, 1_800_000_000)
            .into_iter()
            .map(|(e, _)| (chrono_tz::Europe::Berlin.timestamp_opt(e.start, 0).unwrap().format("%m-%d %H:%M").to_string(), e.summary))
            .collect();
        got.sort();
        // 09:00 both before and after the clocks change; 11-02 excluded; 11-09 moved.
        let expected = ["10-19 09:00", "10-26 09:00", "11-10 10:00", "11-16 09:00"];
        assert_eq!(got.iter().map(|g| g.0.as_str()).collect::<Vec<_>>(), expected);
    }

    #[test]
    fn what_is_written_reads_back() {
        let e = Event {
            uid: "u1".into(),
            summary: "Lunch; with, commas\nand lines that are long enough to need folding because the format says so éééééééé".into(),
            start: 1_800_000_000,
            end: 1_800_003_600,
            zone: Some(chrono_tz::UTC),
            organizer: "boss@example.com".into(),
            alarm: Some(10),
            ..Default::default()
        };
        let text = write(std::slice::from_ref(&e));
        assert!(text.lines().all(|l| l.len() <= 75), "{text}");
        let back = &parse(&text)[0];
        assert_eq!((&back.summary, back.start, back.end, back.alarm), (&e.summary, e.start, e.end, Some(10)));
        let answer = reply(&e, "me@example.com", "ACCEPTED");
        assert!(
            answer.contains("METHOD:REPLY") && answer.replace("\r\n ", "").contains("ATTENDEE;PARTSTAT=ACCEPTED:mailto:me@example.com")
        );
    }
}
