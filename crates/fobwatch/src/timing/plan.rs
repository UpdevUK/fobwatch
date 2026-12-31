use cronexpr::Crontab;
use laravel::time::civil::{self, DateTime};
use laravel::time::tz::TimeZone;
use laravel::time::{Timestamp, ToSpan};

use super::{Days, Every, MINUTE_STEPS, Rule, Timing, TimingError, Window};

const MINUTE: i64 = 60;
const DAY: i64 = 24 * 60 * MINUTE;
/// How far ahead `cronexpr` looks. It covers every 29 February but those on a given day of the week.
const HORIZON: i64 = 4 * 366 * DAY;

/// A checked [`Timing`] in a time zone. It answers when the task is due and when it runs next.
///
/// Days when the clocks change follow two rules:
///
/// - A time that doesn't exist, because the clocks skip it, comes later by as much as they skip: 01:30 becomes 02:30.
/// - When the clocks go back and an hour comes twice, set times such as "at 01:30" run once, the first time.
///   Whatever runs all through the day, such as "every 5 minutes", keeps running.
///
/// # How it works
///
/// Cron expressions are matched on the clock on the wall, written as if it were UTC, so that `cronexpr` never sees a
/// clock change. The time zone splits time into periods with one offset each, and in each period a wall clock time is
/// one instant.
#[derive(Debug, Clone)]
pub struct Plan {
    rules: Vec<CronRule>,
    window: Option<Window>,
    zone: TimeZone,
    /// Whether it also runs the second time that an hour comes.
    runs_twice: bool,
}

/// One run of a [`Plan`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct Occurrence {
    /// The minute when it starts.
    pub at: Timestamp,
    /// What the clocks did to it, on a day when they change.
    pub change: Option<Change>,
}

/// What a clock change did to a run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Change {
    /// It was planned for this time, which the clocks skipped.
    MovedFrom(DateTime),
    /// The clocks went back, and this is the second time that they show this time.
    SecondTime,
}

/// The time between two clock changes. All values are seconds since 1970, of the instant or of the wall clock.
struct Period {
    offset: i64,
    /// When it began, and the offset until then. It is missing if the zone had no change before.
    began: Option<(i64, i64)>,
    ends: i64,
}

impl Plan {
    pub(super) fn new(timing: &Timing, zone: TimeZone) -> Result<Self, TimingError> {
        if timing.window.is_some_and(|window| window.start == window.end) {
            return Err(TimingError::EmptyWindow);
        }

        let (rules, runs_twice) = match &timing.rule {
            Rule::Parts { every, days, months } => (
                parts(every, days, months)?,
                matches!(every, Every::Minutes(_) | Every::HourAt(_)),
            ),
            Rule::Cron { expression } => expression_rules(expression)?,
        };

        Ok(Self {
            rules,
            window: timing.window,
            zone,
            runs_twice,
        })
    }

    /// The time zone that it follows.
    #[must_use]
    pub fn zone(&self) -> &TimeZone {
        &self.zone
    }

    /// Returns the run of the minute that `now` is in, if there is one.
    #[must_use]
    pub fn due_at(&self, now: Timestamp) -> Option<Occurrence> {
        let minute = start_of_minute(now);
        let before = Timestamp::from_second(minute - MINUTE).ok()?;

        self.next_after(before).filter(|run| run.at.as_second() == minute)
    }

    /// Returns the first run after the minute that `now` is in, or `None` if there is none in the next four years.
    #[must_use]
    pub fn next_after(&self, now: Timestamp) -> Option<Occurrence> {
        let mut from = start_of_minute(now) + MINUTE;
        let horizon = from + HORIZON;
        // The search for a cron expression looks as far ahead again, and the calendar ends in the year 9999.
        if horizon + 2 * HORIZON > Timestamp::MAX.as_second() {
            return None;
        }

        while from <= horizon {
            let mut period = self.period(from)?;
            // Without it, a timing that never runs would be searched for until the end of time.
            period.ends = period.ends.min(horizon + MINUTE);
            // A moved run and a planned one can fall on the same minute. That is one run, and the planned one describes
            // it, so it comes first.
            let runs = [self.planned_in(&period, from), self.moved_into(&period, from)];
            if let Some(run) = runs.into_iter().flatten().min_by_key(|run| run.at) {
                return Some(run);
            }
            from = period.ends;
        }

        None
    }

    /// The runs after the minute that `now` is in, one after the other.
    pub fn upcoming(&self, now: Timestamp) -> impl Iterator<Item = Occurrence> {
        std::iter::successors(self.next_after(now), |run| self.next_after(run.at))
    }

    /// The first run from `from` on whose time the wall clock shows in this period.
    fn planned_in(&self, period: &Period, from: i64) -> Option<Occurrence> {
        let repeated = |wall: i64| period.began.is_some_and(|(began, before)| wall < began + before);
        let mut first = from + period.offset;
        if let Some((began, before)) = period.began
            && !self.runs_twice
        {
            // The clock already showed the times before this one in the last period.
            first = first.max(began + before);
        }
        let wall = self.next_wall(first, period.ends + period.offset)?;

        Some(Occurrence {
            at: Timestamp::from_second(wall - period.offset).ok()?,
            change: repeated(wall).then_some(Change::SecondTime),
        })
    }

    /// The first run from `from` on whose time the clocks skipped when this period began.
    fn moved_into(&self, period: &Period, from: i64) -> Option<Occurrence> {
        let (began, before) = period.began?;
        let mut first = (began + before).max(from + before);
        loop {
            let wall = self.next_wall(first, began + period.offset)?;
            let at = wall - before;
            // "Not between 02:00 and 04:00" also holds for what the clock really shows.
            let allowed = self
                .window
                .is_none_or(|window| !window.outside || window.allows(at + period.offset));
            if allowed && at < period.ends {
                return Some(Occurrence {
                    at: Timestamp::from_second(at).ok()?,
                    change: Some(Change::MovedFrom(wall_time(wall)?)),
                });
            }
            first = wall + MINUTE;
        }
    }

    /// The first minute on the wall clock that the rules and the window allow, from `first` to before `end`.
    fn next_wall(&self, mut first: i64, end: i64) -> Option<i64> {
        while first < end {
            let before = Timestamp::from_second(first - MINUTE).ok()?;
            let wall = self.rules.iter().filter_map(|rule| rule.next_after(before)).min()?;
            if wall >= end {
                return None;
            }
            match self.window {
                // Going to where the window opens saves stepping through every minute while it is closed.
                Some(window) if !window.allows(wall) => first = window.opens_after(wall),
                _ => return Some(wall),
            }
        }

        None
    }

    fn period(&self, instant: i64) -> Option<Period> {
        let at = Timestamp::from_second(instant).ok()?;
        let offset = |at: Timestamp| i64::from(self.zone.to_offset(at).seconds());

        Some(Period {
            offset: offset(at),
            began: self
                .zone
                .preceding(at.checked_add(1.second()).ok()?)
                .next()
                .and_then(|change| {
                    let began = change.timestamp();
                    Some((began.as_second(), offset(began.checked_sub(1.second()).ok()?)))
                }),
            ends: self
                .zone
                .following(at)
                .next()
                .map_or(i64::MAX, |change| change.timestamp().as_second()),
        })
    }
}

impl Window {
    fn allows(self, wall: i64) -> bool {
        let minute = wall.rem_euclid(DAY) / MINUTE;
        let (start, end) = (self.start.of_day(), self.end.of_day());
        let inside = if start < end {
            (start..=end).contains(&minute)
        } else {
            minute >= start || minute <= end
        };

        inside != self.outside
    }

    /// The next minute at which it lets runs through, if it doesn't at `wall`.
    fn opens_after(self, wall: i64) -> i64 {
        let opens = if self.outside {
            (self.end.of_day() + 1) * MINUTE % DAY
        } else {
            self.start.of_day() * MINUTE
        };
        let today = wall - wall.rem_euclid(DAY) + opens;

        if today > wall { today } else { today + DAY }
    }
}

/// A cron expression on the wall clock.
#[derive(Debug, Clone)]
struct CronRule {
    crontab: Crontab,
    /// Whether only the month's last day from Monday to Friday counts. Cron has no sign for it that `cronexpr` reads.
    last_weekday: bool,
}

impl CronRule {
    fn next_after(&self, mut before: Timestamp) -> Option<i64> {
        loop {
            let next = self.crontab.find_next(before).ok()?;
            if !self.last_weekday || is_last_weekday(next.date()) {
                return Some(next.timestamp().as_second());
            }
            before = next.timestamp();
        }
    }
}

/// Whether it is the last day of its month from Monday to Friday.
fn is_last_weekday(date: civil::Date) -> bool {
    let left = date.days_in_month() - date.day();
    match date.weekday() {
        civil::Weekday::Saturday | civil::Weekday::Sunday => false,
        civil::Weekday::Friday => left <= 2,
        _ => left == 0,
    }
}

/// One rule for each group of times and days that a single cron expression can hold. Cron combines every minute with
/// every hour, so 09:00 and 17:30 need two.
fn parts(every: &Every, days: &Days, months: &[u8]) -> Result<Vec<CronRule>, TimingError> {
    let clocks: Vec<(String, String)> = match every {
        Every::Minutes(1) => vec![("*".into(), "*".into())],
        Every::Minutes(step) if MINUTE_STEPS.contains(step) => vec![(format!("*/{step}"), "*".into())],
        Every::Minutes(_) => return Err(TimingError::Minutes),
        Every::HourAt(minutes) => vec![(list(minutes, 0, 59).ok_or(TimingError::MinuteOfHour)?, "*".into())],
        Every::DayAt(times) if times.is_empty() => return Err(TimingError::NoTimes),
        Every::DayAt(times) => {
            let mut minutes: Vec<u8> = times.iter().map(|time| time.minute()).collect();
            minutes.sort_unstable();
            minutes.dedup();
            minutes
                .into_iter()
                .filter_map(|minute| {
                    let hours: Vec<u8> = times
                        .iter()
                        .filter(|time| time.minute() == minute)
                        .map(|time| time.hour())
                        .collect();
                    Some((minute.to_string(), list(&hours, 0, 23)?))
                })
                .collect()
        }
    };
    let month = if months.is_empty() {
        "*".to_owned()
    } else {
        list(months, 1, 12).ok_or(TimingError::Months)?
    };
    // The day of the month, the day of the week, and whether only the last weekday counts.
    let days: Vec<(String, String, bool)> = match days {
        Days::All => vec![("*".into(), "*".into(), false)],
        Days::Week(days) => {
            let days: Vec<u8> = days.iter().map(|day| day.cron()).collect();
            let days = list(&days, 1, 7).ok_or(TimingError::NoWeekdays)?;
            vec![("*".into(), days, false)]
        }
        Days::Month(month) => {
            let mut days = Vec::new();
            if !month.days.is_empty() {
                days.push((
                    list(&month.days, 1, 31).ok_or(TimingError::MonthDays)?,
                    "*".into(),
                    false,
                ));
            }
            if month.last_day {
                days.push(("L".into(), "*".into(), false));
            }
            if month.last_weekday {
                days.push((LAST_WEEKDAYS.into(), "*".into(), true));
            }
            if days.is_empty() {
                return Err(TimingError::MonthDays);
            }
            days
        }
    };

    let mut rules = Vec::new();
    for (minute, hour) in &clocks {
        for (day, weekday, last_weekday) in &days {
            rules.push(rule([minute, hour, day, &month, weekday], *last_weekday)?);
        }
    }

    Ok(rules)
}

/// The days that can be the last weekday of a month.
const LAST_WEEKDAYS: &str = "26-31";

/// Sorts numbers into a cron list, or returns `None` if there are none or one is out of range.
fn list(numbers: &[u8], first: u8, last: u8) -> Option<String> {
    let mut numbers = numbers.to_vec();
    numbers.sort_unstable();
    numbers.dedup();
    let valid = !numbers.is_empty() && numbers.iter().all(|number| (first..=last).contains(number));

    valid.then(|| numbers.iter().map(u8::to_string).collect::<Vec<_>>().join(","))
}

fn rule(fields: [&str; 5], last_weekday: bool) -> Result<CronRule, TimingError> {
    let crontab = cronexpr::parse_crontab(&format!("{} UTC", fields.join(" "))).map_err(|error| {
        // The lines before it repeat the expression, with the time zone that was added here.
        let message = error.to_string();
        let reason = message.lines().last().unwrap_or_default();
        let reason = reason.trim_matches(['^', '-', ' ', '.']);
        TimingError::Cron(match reason {
            "malformed expression" => "one of its parts isn't valid".to_owned(),
            reason => reason.to_owned(),
        })
    })?;

    Ok(CronRule { crontab, last_weekday })
}

/// The rules of a cron expression, and whether it runs all through the day.
fn expression_rules(expression: &str) -> Result<(Vec<CronRule>, bool), TimingError> {
    let expression = expression.trim().to_ascii_uppercase();
    let expression = match expression.as_str() {
        "@HOURLY" => "0 * * * *",
        "@DAILY" | "@MIDNIGHT" => "0 0 * * *",
        "@WEEKLY" => "0 0 * * 0",
        "@MONTHLY" => "0 0 1 * *",
        "@YEARLY" | "@ANNUALLY" => "0 0 1 1 *",
        other => other,
    };
    let fields: Vec<&str> = expression.split_whitespace().collect();
    let [minute, hour, day, month, weekday] = fields[..] else {
        return Err(TimingError::CronFields);
    };
    // Other cron versions write `?` in a day field that doesn't matter.
    let any = |field| if field == "?" { "*" } else { field };
    let (day, weekday) = (any(day), any(weekday));

    let (last_weekday_days, other_days): (Vec<&str>, Vec<&str>) = day.split(',').partition(|day| *day == "LW");
    let other_days = other_days.join(",");
    let mut rules = Vec::new();
    if !last_weekday_days.is_empty() {
        rules.push(rule([minute, hour, LAST_WEEKDAYS, month, "*"], true)?);
    }
    if weekday == "*" {
        if !other_days.is_empty() {
            rules.push(rule([minute, hour, &other_days, month, weekday], false)?);
        }
    } else {
        // A day counts if either field matches, as in the framework's own scheduler. With `*/2` in one of the fields,
        // `cronexpr` would want both.
        if !other_days.is_empty() && other_days != "*" {
            rules.push(rule([minute, hour, &other_days, month, "*"], false)?);
        }
        rules.push(rule([minute, hour, "*", month, weekday], false)?);
    }

    let every_hour = rule(["0", hour, "*", "*", "*"], false)?;
    let all_day = (0..24).all(|hour| every_hour.next_after(clock_before(hour)) == Some(hour * 60 * MINUTE));

    Ok((rules, all_day || minute.contains(['*', '/'])))
}

/// The minute before an hour of the first day of 1970.
fn clock_before(hour: i64) -> Timestamp {
    Timestamp::from_second(hour * 60 * MINUTE - MINUTE).unwrap_or(Timestamp::UNIX_EPOCH)
}

fn start_of_minute(at: Timestamp) -> i64 {
    at.as_second().div_euclid(MINUTE) * MINUTE
}

fn wall_time(wall: i64) -> Option<DateTime> {
    Some(TimeZone::UTC.to_datetime(Timestamp::from_second(wall).ok()?))
}
