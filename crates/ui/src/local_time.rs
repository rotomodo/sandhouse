//! Times in the viewer's own time zone, for meetings. The browser's clock
//! decides (chrono's `Local` asks JavaScript's `Date` in wasm), so only
//! render these in the browser: the server's zone is likely another, and
//! what it rendered wouldn't match what hydrates. Data loaded with
//! `use_resource` is, since the server doesn't wait for it.

use chrono::{DateTime, Datelike, Local, NaiveDate, NaiveDateTime, NaiveTime, TimeZone, Utc};
use dioxus::prelude::*;

/// "18:00".
pub(crate) fn clock(at: DateTime<Utc>) -> String {
    clock_in(&Local, at)
}

/// "Today", "Tomorrow", or "Tuesday 20 October" (with the year if it isn't
/// this one), for headings over a day's meetings.
pub(crate) fn day_heading(at: DateTime<Utc>, now: DateTime<Utc>) -> String {
    day_heading_in(&Local, at, now)
}

/// "today at 18:00", "tomorrow at 18:00", "Tue 20 Oct at 18:00".
pub(crate) fn when(at: DateTime<Utc>, now: DateTime<Utc>) -> String {
    when_in(&Local, at, now)
}

/// The day an occurrence falls on, to group them by.
pub(crate) fn day_of(at: DateTime<Utc>) -> NaiveDate {
    at.with_timezone(&Local).date_naive()
}

/// For an `<input type="datetime-local">`.
pub(crate) fn to_input(at: DateTime<Utc>) -> String {
    at.with_timezone(&Local).format("%Y-%m-%dT%H:%M").to_string()
}

/// What an `<input type="datetime-local">` says, as a time. `None` if it's
/// empty, or a time the clocks skip.
pub(crate) fn from_input(value: &str) -> Option<DateTime<Utc>> {
    from_input_in(&Local, value)
}

/// For an `<input type="date">`.
pub(crate) fn to_date_input(at: DateTime<Utc>) -> String {
    at.with_timezone(&Local).format("%Y-%m-%d").to_string()
}

/// The end of the day an `<input type="date">` says: a series ending on a
/// day still meets that day.
pub(crate) fn end_of_date_input(value: &str) -> Option<DateTime<Utc>> {
    end_of_date_in(&Local, value)
}

/// The browser's time zone, as an IANA name ("Europe/London"); "UTC" if
/// it won't say.
pub(crate) async fn time_zone() -> String {
    document::eval("return Intl.DateTimeFormat().resolvedOptions().timeZone || 'UTC';")
        .join::<String>()
        .await
        .unwrap_or_else(|_| "UTC".to_owned())
}

fn clock_in<Tz: TimeZone>(tz: &Tz, at: DateTime<Utc>) -> String
where
    Tz::Offset: std::fmt::Display,
{
    at.with_timezone(tz).format("%H:%M").to_string()
}

fn day_heading_in<Tz: TimeZone>(tz: &Tz, at: DateTime<Utc>, now: DateTime<Utc>) -> String
where
    Tz::Offset: std::fmt::Display,
{
    let (day, today) = (at.with_timezone(tz).date_naive(), now.with_timezone(tz).date_naive());
    match (day - today).num_days() {
        0 => "Today".to_owned(),
        1 => "Tomorrow".to_owned(),
        _ if day.year() == today.year() => day.format("%A %-d %B").to_string(),
        _ => day.format("%A %-d %B %Y").to_string(),
    }
}

fn when_in<Tz: TimeZone>(tz: &Tz, at: DateTime<Utc>, now: DateTime<Utc>) -> String
where
    Tz::Offset: std::fmt::Display,
{
    let local = at.with_timezone(tz);
    let (day, today) = (local.date_naive(), now.with_timezone(tz).date_naive());
    let time = local.format("%H:%M");
    match (day - today).num_days() {
        0 => format!("today at {time}"),
        1 => format!("tomorrow at {time}"),
        _ if day.year() == today.year() => format!("{} at {time}", day.format("%a %-d %b")),
        _ => format!("{} at {time}", day.format("%a %-d %b %Y")),
    }
}

fn from_input_in<Tz: TimeZone>(tz: &Tz, value: &str) -> Option<DateTime<Utc>> {
    let naive = NaiveDateTime::parse_from_str(value.trim(), "%Y-%m-%dT%H:%M").ok()?;
    Some(tz.from_local_datetime(&naive).earliest()?.with_timezone(&Utc))
}

fn end_of_date_in<Tz: TimeZone>(tz: &Tz, value: &str) -> Option<DateTime<Utc>> {
    let day = NaiveDate::parse_from_str(value.trim(), "%Y-%m-%d").ok()?;
    let end = day.and_time(NaiveTime::from_hms_opt(23, 59, 59)?);
    Some(tz.from_local_datetime(&end).latest()?.with_timezone(&Utc))
}

#[cfg(test)]
mod tests {
    use chrono::FixedOffset;

    use super::*;

    fn utc(text: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(text).unwrap().into()
    }

    #[test]
    fn days_are_the_viewers() {
        let tokyo = FixedOffset::east_opt(9 * 3600).unwrap();
        let now = utc("2026-10-20T10:00:00Z");
        // 23:00 UTC is already the next morning in Tokyo.
        assert_eq!(day_heading_in(&Utc, utc("2026-10-20T23:00:00Z"), now), "Today");
        assert_eq!(day_heading_in(&tokyo, utc("2026-10-20T23:00:00Z"), now), "Tomorrow");
        assert_eq!(day_heading_in(&Utc, utc("2026-10-27T09:00:00Z"), now), "Tuesday 27 October");
        assert_eq!(day_heading_in(&Utc, utc("2027-01-05T09:00:00Z"), now), "Tuesday 5 January 2027");
        assert_eq!(clock_in(&tokyo, utc("2026-10-20T09:30:00Z")), "18:30");
        assert_eq!(when_in(&Utc, utc("2026-10-21T18:00:00Z"), now), "tomorrow at 18:00");
        assert_eq!(when_in(&Utc, utc("2026-10-23T18:00:00Z"), now), "Fri 23 Oct at 18:00");
    }

    #[test]
    fn inputs_read_in_the_viewers_zone() {
        let berlin_summer = FixedOffset::east_opt(2 * 3600).unwrap();
        assert_eq!(from_input_in(&berlin_summer, "2026-10-20T18:00"), Some(utc("2026-10-20T16:00:00Z")));
        assert_eq!(from_input_in(&Utc, ""), None);
        assert_eq!(from_input_in(&Utc, "tomorrow"), None);
        assert_eq!(end_of_date_in(&Utc, "2026-12-01"), Some(utc("2026-12-01T23:59:59Z")));
    }
}
