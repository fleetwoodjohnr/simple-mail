//! Calendars: what is stored, what the window shows, and keeping it in step with the servers.
//! Events are kept as iCalendar resources whatever their source.

pub mod dav;
pub mod graph;
pub mod ical;

use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::store::Store;
use crate::{Error, Result, net, now};

/// How far back and ahead server calendars are kept.
const PAST: i64 = 366 * 86_400;
const AHEAD: i64 = 2 * 366 * 86_400;

#[derive(Debug, Clone, Serialize)]
pub struct Calendar {
    pub id: i64,
    pub account_id: Option<i64>,
    /// `local`, `dav`, `graph` or `ics`.
    pub kind: String,
    pub url: String,
    pub name: String,
    pub color: String,
    pub readonly: bool,
    pub enabled: bool,
    pub error: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Occurrence {
    pub event: i64,
    pub calendar: i64,
    pub summary: String,
    pub location: String,
    pub description: String,
    pub start: i64,
    pub end: i64,
    pub all_day: bool,
    /// Its start before any change, which names it within its series.
    pub original: i64,
    pub repeat: String,
    pub readonly: bool,
    pub color: String,
    pub attendees: Vec<String>,
    pub organizer: String,
    pub alarm: Option<i64>,
}

/// What the event form sends.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Input {
    pub calendar: i64,
    /// An existing event.
    pub event: Option<i64>,
    pub original: i64,
    pub summary: String,
    pub location: String,
    pub description: String,
    pub start: i64,
    pub end: i64,
    pub all_day: bool,
    /// ``, `DAILY`, `WEEKLY`, `MONTHLY`, `YEARLY`, or a whole rule kept from before.
    pub repeat: String,
    pub attendees: Vec<String>,
    pub alarm: Option<i64>,
}

pub struct Stored {
    pub id: i64,
    pub calendar: i64,
    pub href: String,
    pub etag: String,
    pub ics: String,
}

impl Store {
    pub fn calendars(&self) -> Result<Vec<Calendar>> {
        self.read(|c| {
            let mut s =
                c.prepare_cached("SELECT id, account_id, kind, url, name, color, readonly, enabled, error FROM calendars ORDER BY id")?;
            let rows = s.query_map([], |r| {
                Ok(Calendar {
                    id: r.get(0)?,
                    account_id: r.get(1)?,
                    kind: r.get(2)?,
                    url: r.get(3)?,
                    name: r.get(4)?,
                    color: r.get(5)?,
                    readonly: r.get(6)?,
                    enabled: r.get(7)?,
                    error: r.get(8)?,
                })
            })?;
            Ok(rows.collect::<rusqlite::Result<_>>()?)
        })
    }

    pub fn calendar(&self, id: i64) -> Result<Calendar> {
        self.calendars()?.into_iter().find(|c| c.id == id).ok_or_else(|| Error::new("That calendar no longer exists"))
    }

    /// Adds a calendar unless the account already has one at that address.
    pub fn add_calendar(&self, account: Option<i64>, kind: &str, url: &str, name: &str, color: &str, readonly: bool) -> Result<i64> {
        self.write(|c| {
            let found: Option<i64> = c
                .query_row("SELECT id FROM calendars WHERE kind = ?1 AND url = ?2 AND account_id IS ?3", params![kind, url, account], |r| {
                    r.get(0)
                })
                .optional()?;
            if let Some(id) = found {
                return Ok(id);
            }
            let color = if color.is_empty() {
                let n: i64 = c.query_row("SELECT count(*) FROM calendars", [], |r| r.get(0))?;
                ["#206be3", "#0b8159", "#8456d5", "#d52954", "#ad5b09", "#0e7e7a", "#6761da", "#60728a"][(n % 8) as usize]
            } else {
                color
            };
            c.execute(
                "INSERT INTO calendars(account_id, kind, url, name, color, readonly) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![account, kind, url, name, color, readonly],
            )?;
            Ok(c.last_insert_rowid())
        })
    }

    pub fn set_calendar(&self, id: i64, name: &str, color: &str, enabled: bool) -> Result<()> {
        self.write(|c| {
            c.execute("UPDATE calendars SET name = ?2, color = ?3, enabled = ?4 WHERE id = ?1", params![id, name, color, enabled])?;
            Ok(())
        })
    }

    pub fn remove_calendar(&self, id: i64) -> Result<()> {
        self.write(|c| {
            c.execute("DELETE FROM calendars WHERE id = ?1", [id])?;
            Ok(())
        })
    }

    pub fn calendar_synced(&self, id: i64, error: &str) -> Result<()> {
        self.write(|c| {
            c.execute("UPDATE calendars SET synced = ?2, error = ?3 WHERE id = ?1", params![id, now(), error])?;
            Ok(())
        })
    }

    /// Replaces what a server calendar holds.
    pub fn set_events(&self, calendar: i64, events: &[(String, String, String)]) -> Result<()> {
        self.write(|c| {
            c.execute("DELETE FROM events WHERE calendar_id = ?1", [calendar])?;
            let mut s = c.prepare_cached("INSERT OR REPLACE INTO events(calendar_id, href, etag, ics) VALUES (?1, ?2, ?3, ?4)")?;
            for (href, etag, ics) in events {
                s.execute(params![calendar, href, etag, ics])?;
            }
            Ok(())
        })
    }

    pub fn put_event(&self, calendar: i64, href: &str, etag: &str, ics: &str) -> Result<()> {
        self.write(|c| {
            c.execute(
                "INSERT INTO events(calendar_id, href, etag, ics) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(calendar_id, href) DO UPDATE SET etag = ?3, ics = ?4",
                params![calendar, href, etag, ics],
            )?;
            Ok(())
        })
    }

    pub fn delete_event_row(&self, id: i64) -> Result<()> {
        self.write(|c| {
            c.execute("DELETE FROM events WHERE id = ?1", [id])?;
            Ok(())
        })
    }

    pub fn event(&self, id: i64) -> Result<Stored> {
        self.read(|c| {
            c.query_row("SELECT id, calendar_id, href, etag, ics FROM events WHERE id = ?1", [id], |r| {
                Ok(Stored { id: r.get(0)?, calendar: r.get(1)?, href: r.get(2)?, etag: r.get(3)?, ics: r.get(4)? })
            })
            .optional()?
            .ok_or_else(|| Error::new("That event no longer exists"))
        })
    }

    /// Every instance between the two times in the calendars that are shown.
    // ponytail: parses every stored event on each call (a few ms for thousands); index by date if it shows.
    pub fn occurrences(&self, from: i64, to: i64) -> Result<Vec<Occurrence>> {
        let calendars = self.calendars()?;
        let rows: Vec<(i64, i64, String)> = self.read(|c| {
            let mut s = c.prepare_cached(
                "SELECT e.id, e.calendar_id, e.ics FROM events e JOIN calendars c ON c.id = e.calendar_id WHERE c.enabled = 1",
            )?;
            Ok(s.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<rusqlite::Result<_>>()?)
        })?;
        let mut out = Vec::new();
        for (id, calendar_id, ics) in rows {
            let Some(calendar) = calendars.iter().find(|c| c.id == calendar_id) else { continue };
            for (e, original) in ical::occurrences(&ical::parse(&ics), from, to) {
                out.push(Occurrence {
                    event: id,
                    calendar: calendar_id,
                    summary: e.summary,
                    location: e.location,
                    description: e.description,
                    start: e.start,
                    end: e.end,
                    all_day: e.all_day,
                    original,
                    repeat: e.rrule,
                    readonly: calendar.readonly,
                    color: calendar.color.clone(),
                    attendees: e.attendees,
                    organizer: e.organizer,
                    alarm: e.alarm,
                });
            }
        }
        out.sort_by_key(|o| (o.start, o.end));
        Ok(out)
    }

    /// Reminders that have come due and were not shown yet.
    pub fn due_reminders(&self) -> Result<Vec<Occurrence>> {
        let now = now();
        let mut out = Vec::new();
        for o in self.occurrences(now - 3600, now + 8 * 86_400)? {
            let Some(minutes) = o.alarm else { continue };
            let at = o.start - minutes * 60;
            // Missed by more than an hour (the computer was off): too late to be useful.
            if at > now || at < now - 3600 || o.end < now {
                continue;
            }
            let key = format!("{}:{}", o.event, o.start);
            let fresh = self.write(|c| Ok(c.execute("INSERT OR IGNORE INTO reminded VALUES (?1, ?2)", params![key, now])? == 1))?;
            if fresh {
                out.push(o);
            }
        }
        Ok(out)
    }
}

/// The series and changed instances of a resource after the person's edit.
pub fn edited(existing: &str, input: &Input, organizer: &str) -> Vec<ical::Event> {
    let mut events = ical::parse(existing);
    let repeat = match input.repeat.as_str() {
        "" => String::new(),
        "DAILY" | "WEEKLY" | "MONTHLY" | "YEARLY" => format!("FREQ={}", input.repeat),
        other => other.to_string(),
    };
    let series = events.iter().position(|e| e.recurrence_id.is_none());
    let old = series.map(|i| events[i].clone()).unwrap_or_default();
    // The form shows one instance; the change to its time applies to the whole series.
    let shift = if old.rrule.is_empty() || input.original == 0 { None } else { Some(input.start - input.original) };
    let start = shift.map_or(input.start, |s| old.start + s);
    let attendees: Vec<String> = input.attendees.iter().filter(|a| a.contains('@')).cloned().collect();
    let event = ical::Event {
        uid: if old.uid.is_empty() { format!("{}@simple-mail", crate::random_hex::<16>().unwrap_or_default()) } else { old.uid.clone() },
        summary: input.summary.clone(),
        location: input.location.clone(),
        description: input.description.clone(),
        start,
        end: start + (input.end - input.start).max(if input.all_day { 86_400 } else { 0 }),
        all_day: input.all_day,
        zone: Some(chrono_tz::UTC),
        excluded: if shift.unwrap_or(0) == 0 { old.excluded.clone() } else { vec![] },
        rrule: repeat,
        organizer: if attendees.is_empty() {
            old.organizer.clone()
        } else if old.organizer.is_empty() {
            organizer.to_string()
        } else {
            old.organizer.clone()
        },
        attendees,
        sequence: if old.uid.is_empty() { 0 } else { old.sequence + 1 },
        alarm: input.alarm,
        recurrence_id: None,
        cancelled: false,
    };
    match series {
        Some(i) => events[i] = event,
        None => events = vec![event],
    }
    // Changed instances of a series that no longer exists as before would reappear as extras.
    if shift.unwrap_or(0) != 0 || events.iter().any(|e| e.recurrence_id.is_none() && e.rrule.is_empty()) {
        events.retain(|e| e.recurrence_id.is_none());
    }
    events
}

/// The resource without one instance of its series.
pub fn without_instance(existing: &str, original: i64) -> Vec<ical::Event> {
    let mut events = ical::parse(existing);
    events.retain(|e| e.recurrence_id != Some(original));
    if let Some(series) = events.iter_mut().find(|e| e.recurrence_id.is_none()) {
        series.excluded.push(original);
        series.sequence += 1;
    }
    events
}

/// Downloads a subscribed calendar and splits it into one resource per event series.
pub fn subscription(url: &str) -> Result<Vec<(String, String, String)>> {
    let url = url.strip_prefix("webcal://").map_or_else(|| url.to_string(), |rest| format!("https://{rest}"));
    let failed = |e: ureq::Error| Error::new(format!("Couldn't download the calendar: {e}"));
    let mut response = net::http(&url).get(&url).call().map_err(failed)?;
    if !response.status().is_success() {
        return Err(Error::new(format!("The calendar address answered {}", response.status().as_u16())));
    }
    let text = response.body_mut().with_config().limit(16 << 20).read_to_string().map_err(failed)?;
    if !text.contains("BEGIN:VCALENDAR") {
        return Err(Error::new("That address is not a calendar"));
    }
    Ok(split(&text))
}

pub fn split(ics: &str) -> Vec<(String, String, String)> {
    let mut by_uid: std::collections::BTreeMap<String, Vec<ical::Event>> = Default::default();
    for e in ical::parse(ics) {
        by_uid.entry(e.uid.clone()).or_default().push(e);
    }
    by_uid.into_iter().map(|(uid, events)| (uid, String::new(), ical::write(&events))).collect()
}

/// The span fetched from servers.
pub fn window() -> (i64, i64) {
    (now() - PAST, now() + AHEAD)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editing_one_instance_moves_the_series_and_deleting_one_excludes_it() {
        let start = 1_800_000_000;
        let input = Input { summary: "Sync".into(), start, end: start + 3600, repeat: "DAILY".into(), ..Default::default() };
        let first = ical::write(&edited("", &input, "me@x.example"));
        let third = start + 2 * 86_400;
        let moved = edited(
            &first,
            &Input { original: third, start: third + 1800, end: third + 5400, repeat: "FREQ=DAILY".into(), ..input.clone() },
            "me@x.example",
        );
        assert_eq!((moved[0].start, moved[0].end, moved[0].sequence), (start + 1800, start + 5400, 1));
        let cut = ical::write(&without_instance(&first, third));
        let days = ical::occurrences(&ical::parse(&cut), start, start + 4 * 86_400);
        assert_eq!(days.len(), 3);
        assert!(days.iter().all(|d| d.1 != third));
        assert_eq!(split(&first).len(), 1);
    }
}
