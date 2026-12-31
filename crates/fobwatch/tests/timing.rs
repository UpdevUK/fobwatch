//! When tasks run, checked against a calculation that shares no code with the plugin.

#![allow(clippy::unwrap_used, reason = "a failed unwrap fails the test")]

use fobwatch::timing::{Change, ClockTime, Weekday, time_zones};
use fobwatch::{Timing, TimingError};
use laravel::time::civil::{self, DateTime};
use laravel::time::tz::{AmbiguousOffset, TimeZone};
use laravel::time::{Timestamp, ToSpan};

fn time(text: &str) -> ClockTime {
    text.parse().unwrap()
}

fn at(text: &str) -> Timestamp {
    text.parse().unwrap()
}

/// A timing, and the same rule written by hand for a time on the wall clock.
struct Case {
    timing: Timing,
    planned: fn(DateTime) -> bool,
    /// Whether it runs both times when an hour comes twice.
    twice: bool,
    /// Whether a run that the clocks moved may start at this time.
    allowed: fn(DateTime) -> bool,
}

fn case(timing: Timing, twice: bool, planned: fn(DateTime) -> bool) -> Case {
    Case {
        timing,
        planned,
        twice,
        allowed: |_| true,
    }
}

fn minute_of_day(t: DateTime) -> i32 {
    i32::from(t.hour()) * 60 + i32::from(t.minute())
}

fn is_weekday(date: civil::Date) -> bool {
    !matches!(date.weekday(), civil::Weekday::Saturday | civil::Weekday::Sunday)
}

fn last_weekday(date: civil::Date) -> civil::Date {
    let mut last = date.last_of_month();
    while !is_weekday(last) {
        last = last.yesterday().unwrap();
    }
    last
}

/// The weekday nearest to a day, in the same month.
fn nearest_weekday(day: civil::Date) -> civil::Date {
    let candidates = [0, -1, 1, 2, -2].map(|days| day.checked_add(days.days()).unwrap());
    let nearest = candidates
        .into_iter()
        .find(|date| is_weekday(*date) && date.month() == day.month());
    nearest.unwrap()
}

fn cases() -> Vec<Case> {
    vec![
        case(Timing::every_minutes(1), true, |_| true),
        case(Timing::every_minutes(5), true, |t| t.minute() % 5 == 0),
        case(
            Timing::every_minutes(20)
                .on_weekdays()
                .between(time("09:00"), time("17:30")),
            true,
            |t| t.minute() % 20 == 0 && is_weekday(t.date()) && (540..=1050).contains(&minute_of_day(t)),
        ),
        // Past midnight, over every clock change of the zones below but Apia's.
        case(
            Timing::every_minutes(10).between(time("22:00"), time("02:30")),
            true,
            |t| t.minute() % 10 == 0 && (minute_of_day(t) >= 1320 || minute_of_day(t) <= 150),
        ),
        Case {
            allowed: |t| !(120..=240).contains(&minute_of_day(t)),
            ..case(
                Timing::at([time("01:30"), time("02:30"), time("05:00")]).not_between(time("02:00"), time("04:00")),
                false,
                |t| [90, 300].contains(&minute_of_day(t)),
            )
        },
        case(Timing::hourly_at([0]), true, |t| t.minute() == 0),
        case(
            Timing::hourly_at([45, 15]).on([Weekday::Sunday, Weekday::Monday]),
            true,
            |t| {
                [15, 45].contains(&t.minute()) && matches!(t.weekday(), civil::Weekday::Sunday | civil::Weekday::Monday)
            },
        ),
        case(Timing::at([time("01:30")]), false, |t| minute_of_day(t) == 90),
        case(Timing::at([time("00:00"), time("02:15"), time("23:30")]), false, |t| {
            [0, 135, 1410].contains(&minute_of_day(t))
        }),
        case(Timing::at([time("9:00"), time("17:30")]), false, |t| {
            [540, 1050].contains(&minute_of_day(t))
        }),
        case(
            Timing::at([time("02:30")]).on([Weekday::Sunday]).in_months([3, 10, 11]),
            false,
            |t| minute_of_day(t) == 150 && t.weekday() == civil::Weekday::Sunday && [3, 10, 11].contains(&t.month()),
        ),
        case(
            Timing::at([time("00:30")]).on_month_days([31, 1]).on_last_day(),
            false,
            |t| minute_of_day(t) == 30 && ([1, 31].contains(&t.day()) || t.date() == t.date().last_of_month()),
        ),
        case(Timing::at([time("01:45")]).on_last_weekday(), false, |t| {
            minute_of_day(t) == 105 && t.date() == last_weekday(t.date())
        }),
        case(Timing::cron("@daily"), false, |t| minute_of_day(t) == 0),
        case(Timing::cron("0 */1 * * *"), true, |t| t.minute() == 0),
        case(Timing::cron("*/30 1 * * *"), true, |t| {
            t.hour() == 1 && t.minute() % 30 == 0
        }),
        case(Timing::cron("0,30 1 * * *"), false, |t| {
            t.hour() == 1 && t.minute() % 30 == 0
        }),
        case(Timing::cron("15 2 ? mar-nov sun"), false, |t| {
            minute_of_day(t) == 135 && t.weekday() == civil::Weekday::Sunday && (3..=11).contains(&t.month())
        }),
        // Odd days and Mondays: with both day fields set, a day that matches either of them counts.
        case(Timing::cron("0 */2 */2 * 1"), false, |t| {
            t.minute() == 0 && t.hour() % 2 == 0 && (t.day() % 2 == 1 || t.weekday() == civil::Weekday::Monday)
        }),
        case(Timing::cron("0 9 10,LW * *"), false, |t| {
            minute_of_day(t) == 540 && (t.day() == 10 || t.date() == last_weekday(t.date()))
        }),
        case(Timing::cron("0 9 LW * 6"), false, |t| {
            minute_of_day(t) == 540 && (t.weekday() == civil::Weekday::Saturday || t.date() == last_weekday(t.date()))
        }),
        case(Timing::cron("0 0 L * *"), false, |t| {
            minute_of_day(t) == 0 && t.date() == t.date().last_of_month()
        }),
        case(Timing::cron("30 1 * * MON#1"), false, |t| {
            minute_of_day(t) == 90 && t.weekday() == civil::Weekday::Monday && t.day() <= 7
        }),
        case(Timing::cron("30 1 * * 5l"), false, |t| {
            minute_of_day(t) == 90
                && t.weekday() == civil::Weekday::Friday
                && t.date().last_of_month().day() - t.day() < 7
        }),
        case(Timing::cron("0 8 15W * *"), false, |t| {
            let middle = t.date().first_of_month().checked_add(14.days()).unwrap();
            minute_of_day(t) == 480 && t.date() == nearest_weekday(middle)
        }),
    ]
}

/// The clock changes that differ most, and what is special about them.
const ZONES: [(&str, i16); 12] = [
    ("UTC", 2026),
    ("Europe/London", 2026),
    ("America/New_York", 2026),
    // Half an hour.
    ("Australia/Lord_Howe", 2026),
    // At midnight.
    ("America/Santiago", 2026),
    ("Africa/Cairo", 2026),
    // Two hours.
    ("Antarctica/Troll", 2026),
    // At 02:45.
    ("Pacific/Chatham", 2026),
    // Around Ramadan.
    ("Africa/Casablanca", 2026),
    // Never, with an offset of half an hour.
    ("Asia/Kolkata", 2026),
    ("America/Havana", 2026),
    // It left out 30 December 2011.
    ("Pacific/Apia", 2011),
];

/// The runs that the rule gives between two times on the wall clock, minute by minute.
fn expected(case: &Case, zone: &TimeZone, from: DateTime, to: DateTime) -> Vec<(Timestamp, Option<Change>)> {
    let mut runs: Vec<(Timestamp, Option<Change>)> = Vec::new();
    let mut wall = from;
    while wall < to {
        if (case.planned)(wall) {
            let ambiguous = zone.to_ambiguous_timestamp(wall);
            match ambiguous.offset() {
                AmbiguousOffset::Unambiguous { .. } => runs.push((ambiguous.compatible().unwrap(), None)),
                AmbiguousOffset::Gap { .. } => {
                    let moved = ambiguous.later().unwrap();
                    if (case.allowed)(zone.to_datetime(moved)) {
                        runs.push((moved, Some(Change::MovedFrom(wall))));
                    }
                }
                AmbiguousOffset::Fold { .. } => {
                    runs.push((ambiguous.earlier().unwrap(), None));
                    if case.twice {
                        runs.push((ambiguous.later().unwrap(), Some(Change::SecondTime)));
                    }
                }
            }
        }
        wall = wall.checked_add(1.minute()).unwrap();
    }
    // A run that was planned for a minute comes before one that was moved to it.
    runs.sort_by_key(|(at, change)| (*at, change.is_some()));
    runs.dedup_by_key(|(at, _)| *at);
    let (first, last) = (zone.to_timestamp(from).unwrap(), zone.to_timestamp(to).unwrap());

    runs.retain(|(at, _)| (first..last).contains(at));
    runs
}

fn compare(spans: impl Fn(&TimeZone, i16) -> Vec<(DateTime, DateTime)> + Sync) {
    std::thread::scope(|threads| {
        for (name, year) in ZONES {
            let spans = &spans;
            threads.spawn(move || {
                for case in cases() {
                    let plan = case.timing.plan(name).unwrap();
                    for (from, to) in spans(plan.zone(), year) {
                        compare_span(&case, name, from, to);
                    }
                }
            });
        }
    });
}

fn compare_span(case: &Case, zone: &str, from: DateTime, to: DateTime) {
    let plan = case.timing.plan(zone).unwrap();
    let first = plan.zone().to_timestamp(from).unwrap();
    let last = plan.zone().to_timestamp(to).unwrap();
    let mut runs = plan
        .upcoming(first.checked_sub(1.minute()).unwrap())
        .take_while(|run| run.at < last);

    for (at, change) in expected(case, plan.zone(), from, to) {
        let run = runs.next().map(|run| (run.at, run.change));
        assert_eq!(run, Some((at, change)), "{} in {zone}", case.timing);
    }
    assert_eq!(runs.next(), None, "{} in {zone}", case.timing);
}

#[test]
fn runs_match_the_rules_around_every_clock_change() {
    compare(|zone, year| {
        let start = civil::date(year, 1, 1).at(0, 0, 0, 0);
        let end = zone.to_timestamp(start.checked_add(2.years()).unwrap()).unwrap();
        let mut spans: Vec<_> = zone
            .following(zone.to_timestamp(start).unwrap())
            .take_while(|change| change.timestamp() < end)
            .map(|change| {
                let day = zone.to_datetime(change.timestamp());
                (day.checked_sub(2.days()).unwrap(), day.checked_add(2.days()).unwrap())
            })
            .collect();
        // A month without a change, with 29 February in a leap year.
        spans.push((
            civil::date(2028, 2, 1).at(0, 0, 0, 0),
            civil::date(2028, 3, 2).at(0, 0, 0, 0),
        ));
        spans
    });
}

#[test]
#[ignore = "takes about a minute; GitHub runs it with the tests of every database"]
fn runs_match_the_rules_in_every_minute_of_two_years() {
    compare(|_, year| {
        let start = civil::date(year, 1, 1).at(0, 0, 0, 0);
        vec![(start, start.checked_add(2.years()).unwrap())]
    });
}

#[test]
fn is_due_all_through_the_minute_and_in_no_other() {
    let plan = Timing::at([time("17:00")])
        .between(time("09:00"), time("17:00"))
        .plan("Europe/London")
        .unwrap();

    for due in ["2026-07-01T16:00:00Z", "2026-07-01T16:00:59.999Z"] {
        assert_eq!(plan.due_at(at(due)).unwrap().at, at("2026-07-01T16:00:00Z"));
    }
    for not_due in ["2026-07-01T15:59:59Z", "2026-07-01T16:01:00Z", "2026-07-01T17:00:00Z"] {
        assert_eq!(plan.due_at(at(not_due)), None);
    }
}

#[test]
fn says_what_a_clock_change_did_to_a_run() {
    let plan = Timing::at([time("01:30")]).plan("Europe/London").unwrap();
    let spring = plan.due_at(at("2026-03-29T01:30:00Z")).unwrap();
    assert_eq!(
        spring.change,
        Some(Change::MovedFrom(civil::date(2026, 3, 29).at(1, 30, 0, 0)))
    );
    // The first 01:30 of the day in autumn, and not the second.
    assert_eq!(plan.due_at(at("2026-10-25T00:30:00Z")).unwrap().change, None);
    assert_eq!(plan.due_at(at("2026-10-25T01:30:00Z")), None);

    let plan = Timing::every_minutes(30).plan("Europe/London").unwrap();
    let again = plan.due_at(at("2026-10-25T01:30:00Z")).unwrap();
    assert_eq!(again.change, Some(Change::SecondTime));
}

#[test]
fn finds_a_run_that_is_years_away_and_none_that_never_comes() {
    let leap_day = Timing::at([time("12:00")]).on_month_days([29]).in_months([2]);
    let next = leap_day
        .plan("UTC")
        .unwrap()
        .next_after(at("2028-03-01T00:00:00Z"))
        .unwrap();
    assert_eq!(next.at, at("2032-02-29T12:00:00Z"));

    for never in [
        Timing::at([time("12:00")]).on_month_days([30, 31]).in_months([2]),
        Timing::hourly_at([30]).between(time("09:00"), time("09:15")),
        Timing::cron("0 0 31 4 *"),
    ] {
        let plan = never.plan("UTC").unwrap();
        assert_eq!(plan.next_after(at("2026-01-01T00:00:00Z")), None, "{never}");
    }
}

#[test]
fn ends_with_the_calendar() {
    let zone = time_zones().into_iter().next_back().unwrap();
    for timing in [
        Timing::every_minutes(5),
        Timing::at([time("08:00")]).on_last_day(),
        Timing::cron("0 0 1 1 *"),
        Timing::cron("0 0 30 2 *"),
    ] {
        for zone in ["UTC", "Pacific/Kiritimati", &zone] {
            let plan = timing.plan(zone).unwrap();
            for years in 0..15 {
                // Whether there is one doesn't matter that far away, as long as nothing panics.
                let moment = Timestamp::MAX - (years * 366 * 24).hours();
                let _ = (
                    plan.due_at(moment),
                    plan.next_after(moment),
                    plan.upcoming(moment).nth(3),
                );
            }
            assert_eq!(plan.next_after(Timestamp::MAX), None);
            let _ = (plan.due_at(Timestamp::MIN), plan.next_after(Timestamp::MIN));
        }
    }
}

#[test]
fn refuses_what_it_cannot_read() {
    let noon = || Timing::at([time("12:00")]);
    for (timing, error) in [
        (Timing::every_minutes(7), TimingError::Minutes),
        (Timing::every_minutes(0), TimingError::Minutes),
        (Timing::hourly_at([]), TimingError::MinuteOfHour),
        (Timing::hourly_at([60]), TimingError::MinuteOfHour),
        (Timing::at([]), TimingError::NoTimes),
        (noon().on([]), TimingError::NoWeekdays),
        (noon().on_month_days([]), TimingError::MonthDays),
        (noon().on_month_days([32]), TimingError::MonthDays),
        (noon().in_months([13]), TimingError::Months),
        (noon().between(time("09:00"), time("09:00")), TimingError::EmptyWindow),
        (Timing::cron(""), TimingError::CronFields),
        (Timing::cron("* * * *"), TimingError::CronFields),
        (Timing::cron("0 * * * * *"), TimingError::CronFields),
        (Timing::cron("* * * * * UTC"), TimingError::CronFields),
    ] {
        assert_eq!(timing.plan("UTC").unwrap_err(), error, "{timing}");
    }
    for text in ["", "9", "24:00", "09:60", "9:5", "+9:00", "09:00:00", "09.00"] {
        assert_eq!(text.parse::<ClockTime>(), Err(TimingError::ClockTime), "{text}");
    }
}

#[test]
fn explains_a_wrong_cron_expression_in_one_line() {
    for expression in [
        "61 * * * *",
        "* 25 * * *",
        "* * * FOO *",
        "5-1 * * * *",
        "*/60 * * * *",
        "* * LW-3 * *",
        "a b c d e",
    ] {
        let error = Timing::cron(expression).plan("UTC").unwrap_err();
        println!("{expression}: {error}");
        assert!(matches!(error, TimingError::Cron(_)), "{expression}: {error:?}");
        assert!(
            !error.to_string().contains('\n') && !error.to_string().contains("UTC"),
            "{error}"
        );
    }
}

#[test]
fn knows_the_time_zones_by_name() {
    let zones = time_zones();
    assert_eq!(zones.first().map(String::as_str), Some("UTC"));
    assert!(zones.len() > 300, "{}", zones.len());
    for zone in ["Europe/London", "America/Argentina/Buenos_Aires", "Asia/Kolkata"] {
        assert!(zones.iter().any(|name| name == zone), "{zone}");
    }
    for zone in &zones {
        Timing::every_minutes(1).plan(zone).unwrap();
    }

    for wrong in [
        "",
        "Europe/Londn",
        "posixrules",
        "Factory",
        "Etc/Unknown",
        "+01:00",
        "../UTC",
    ] {
        assert_eq!(
            Timing::every_minutes(1).plan(wrong).unwrap_err(),
            TimingError::Zone(wrong.to_owned())
        );
    }
}

#[test]
fn describes_itself_in_words() {
    for (timing, words) in [
        (Timing::every_minutes(1), "Every minute"),
        (
            Timing::every_minutes(5)
                .on_weekdays()
                .between(time("09:00"), time("17:30")),
            "Every 5 minutes, Monday to Friday, between 09:00 and 17:30",
        ),
        (Timing::hourly_at([0]), "Every hour"),
        (
            Timing::hourly_at([45, 5]).not_between(time("22:00"), time("06:00")),
            "Every hour at :05 and :45, not between 22:00 and 06:00",
        ),
        (
            Timing::at([time("17:30"), time("09:00")]),
            "At 09:00 and 17:30, every day",
        ),
        (
            Timing::at([time("08:00")]).on([Weekday::Friday, Weekday::Monday, Weekday::Wednesday]),
            "At 08:00, Monday, Wednesday and Friday",
        ),
        (
            Timing::at([time("06:00")])
                .on_month_days([15, 1, 22, 3])
                .on_last_day()
                .in_months([12, 6]),
            "At 06:00, on the 1st, the 3rd, the 15th, the 22nd and the last day of the month, in June and December",
        ),
        (
            Timing::at([time("06:00")]).on_last_weekday(),
            "At 06:00, on the last weekday of the month",
        ),
        (Timing::cron(" 0 8 * * MON#1 "), "Cron: 0 8 * * MON#1"),
    ] {
        assert_eq!(timing.to_string(), words);
    }
}

#[test]
fn is_stored_as_json_that_refuses_what_it_does_not_know() {
    for case in cases() {
        let json = serde_json::to_string(&case.timing).unwrap();
        assert_eq!(serde_json::from_str::<Timing>(&json).unwrap(), case.timing, "{json}");
    }
    let timing = Timing::every_minutes(5)
        .on_weekdays()
        .between(time("09:00"), time("17:30"));
    assert_eq!(
        serde_json::to_value(&timing).unwrap(),
        serde_json::json!({
            "rule": {
                "kind": "parts",
                "every": {"minutes": 5},
                "days": {"week": ["monday", "tuesday", "wednesday", "thursday", "friday"]},
            },
            "window": {"start": "09:00", "end": "17:30"},
        })
    );

    for json in [
        r#"{"rule": {"kind": "parts", "every": {"minutes": 5}, "day": "all"}}"#,
        r#"{"rule": {"kind": "sometimes"}}"#,
        r#"{"rule": {"kind": "cron", "expression": "* * * * *"}, "windows": null}"#,
        r#"{"rule": {"kind": "parts", "every": {"day_at": ["25:00"]}}}"#,
    ] {
        assert!(serde_json::from_str::<Timing>(json).is_err(), "{json}");
    }
}
