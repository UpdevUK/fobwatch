//! Dates and times as people write and read them.

use laravel::lang;
use laravel::time::tz::TimeZone;
use laravel::time::{Span, Timestamp, civil};

use crate::timing::{Change, Occurrence, find_zone};

/// Reads a date and time such as `2026-10-08 09:00`. A time zone may follow; otherwise it is in `zone`.
pub(crate) fn read(text: &str, zone: &str) -> Result<Timestamp, &'static str> {
    const UNREADABLE: &str = "Write a date and a time, such as 2026-10-08 09:00.";

    let text = text.trim();
    // With an offset, as programs write it.
    if let Ok(moment) = text.parse() {
        return Ok(moment);
    }
    let (text, zone) = match text.rsplit_once(' ') {
        Some((rest, name)) if name.starts_with(char::is_alphabetic) => (rest.trim_end(), name),
        _ => (text, zone),
    };
    let time: civil::DateTime = text.parse().map_err(|_| UNREADABLE)?;
    let zone = find_zone(zone).map_err(|_| "This time zone is unknown. Write it as in Europe/London.")?;

    zone.to_timestamp(time).map_err(|_| UNREADABLE)
}

/// Reads a time from now on, such as `+30 minutes`, `+2h` or `+1 day`. None if the text doesn't start with a `+`.
pub(crate) fn read_ahead(text: &str, now: Timestamp, zone: &str) -> Option<Result<Timestamp, &'static str>> {
    let ahead = text.trim().strip_prefix('+')?;
    // A day isn't always 24 hours long.
    let zone = find_zone(zone).unwrap_or(TimeZone::UTC);
    let moment = ahead.trim().parse::<Span>().ok().and_then(|ahead| {
        let end = now.to_zoned_datetime(zone).checked_add(ahead).ok()?;
        Some(end.timestamp())
    });

    Some(moment.ok_or("Write a time from now such as +30 minutes, +2 hours or +1 day."))
}

/// Writes a date and time for people, in a time zone, which it names.
pub(crate) fn show(moment: Timestamp, zone: &str) -> String {
    match find_zone(zone) {
        Ok(_) => format!("{} ({zone})", on_clock(moment, zone)),
        Err(_) => format!("{} (UTC)", on_clock(moment, zone)),
    }
}

/// The same without the name of the zone, for places that already say it.
pub(crate) fn on_clock(moment: Timestamp, zone: &str) -> String {
    // A stored name can be unknown to a newer version. UTC is always right.
    let zone = find_zone(zone).unwrap_or(TimeZone::UTC);

    zone.to_datetime(moment).strftime("%-d %b %Y, %H:%M").to_string()
}

/// When a run starts. On a day when the clocks change, it says what they did to it.
pub(crate) fn of_run(run: &Occurrence, zone: &str) -> String {
    let time = on_clock(run.at, zone);
    let Some(change) = change(run) else {
        return time;
    };
    // The time alone could mean two moments.
    let clock = find_zone(zone).unwrap_or(TimeZone::UTC);

    format!("{time} (UTC{}), {change}", clock.to_offset(run.at))
}

/// What the clocks did to a run, on a day when they change.
pub(crate) fn change(run: &Occurrence) -> Option<String> {
    Some(match run.change? {
        Change::MovedFrom(planned) => lang::get!(
            "moved from :planned because the clocks change",
            planned = planned.strftime("%H:%M")
        ),
        Change::SecondTime => lang::get!("for the second time because the clocks change"),
    })
}

/// The time that stands for a run: when it started, or when it should have.
pub(crate) fn stands_for(started: Option<Timestamp>, due: Option<Timestamp>, created: Timestamp) -> Timestamp {
    started.or(due).unwrap_or(created)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "a failed unwrap fails the test")]

    use super::{read, read_ahead, show};

    #[test]
    fn reads_what_people_write() {
        for (text, expected) in [
            ("2026-10-08 09:00", "2026-10-08T08:00:00Z"),
            (" 2026-10-08 09:00:30 ", "2026-10-08T08:00:30Z"),
            // From a field in a page.
            ("2026-10-08T09:00", "2026-10-08T08:00:00Z"),
            ("2026-10-08", "2026-10-07T23:00:00Z"),
            ("2026-10-08 09:00 America/New_York", "2026-10-08T13:00:00Z"),
            ("2026-10-08T09:00:00+02:00", "2026-10-08T07:00:00Z"),
            // The clocks skip this time.
            ("2026-03-29 01:30", "2026-03-29T01:30:00Z"),
        ] {
            assert_eq!(read(text, "Europe/London").unwrap().to_string(), expected, "{text}");
        }
        for text in ["", "soon", "2026-13-01 09:00", "09:00", "2026-10-08 25:00"] {
            assert!(read(text, "UTC").unwrap_err().contains("2026-10-08"), "{text}");
        }
        assert!(
            read("2026-10-08 09:00 Mars/Olympus", "UTC")
                .unwrap_err()
                .contains("zone")
        );
    }

    #[test]
    fn a_time_zone_is_only_blamed_after_a_time() {
        for text in ["+30 minutes", "in an hour", "2026-10-08 9am", "tomorrow 09:00"] {
            assert!(read(text, "UTC").unwrap_err().contains("2026-10-08"), "{text}");
        }
    }

    #[test]
    fn reads_a_time_from_now_on() {
        let now = "2026-10-24T12:00:00Z".parse().unwrap();
        for (text, expected) in [
            ("+30 minutes", "2026-10-24T12:30:00Z"),
            (" + 1h 30m", "2026-10-24T13:30:00Z"),
            ("+2 hours", "2026-10-24T14:00:00Z"),
            // The clocks go back in this night.
            ("+1 day", "2026-10-25T13:00:00Z"),
        ] {
            let moment = read_ahead(text, now, "Europe/London").unwrap().unwrap();
            assert_eq!(moment.to_string(), expected, "{text}");
        }
        for text in ["+", "+30", "+soon", "+99999 years"] {
            assert!(
                read_ahead(text, now, "UTC")
                    .unwrap()
                    .unwrap_err()
                    .contains("+30 minutes"),
                "{text}"
            );
        }
        assert_eq!(read_ahead("2026-10-08 09:00", now, "UTC"), None);
    }

    #[test]
    fn shows_the_time_with_its_zone() {
        let moment = "2026-10-08T08:00:00Z".parse().unwrap();
        assert_eq!(show(moment, "Europe/London"), "8 Oct 2026, 09:00 (Europe/London)");
        assert_eq!(show(moment, "Mars/Olympus"), "8 Oct 2026, 08:00 (UTC)");
    }
}
