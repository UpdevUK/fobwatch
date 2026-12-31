//! When a task runs: [`Timing`] and what it is made of.

mod clock;
mod plain;
mod plan;
mod words;
mod zone;

use std::fmt;

use serde::{Deserialize, Serialize};

pub use self::clock::{ClockTime, Weekday};
pub use self::plan::{Change, Occurrence, Plan};
pub(crate) use self::zone::find as find_zone;
pub use self::zone::time_zones;

/// When a task runs, in the task's own time zone.
///
/// ```
/// use fobwatch::Timing;
/// use fobwatch::timing::Weekday;
///
/// // Every five minutes in office hours.
/// Timing::every_minutes(5).on_weekdays().between("09:00".parse()?, "17:30".parse()?);
/// // The first and the last day of the month.
/// Timing::at(["06:00".parse()?]).on_month_days([1]).on_last_day();
/// // Two times on a Friday.
/// Timing::at(["09:00".parse()?, "17:30".parse()?]).on([Weekday::Friday]);
/// Timing::cron("0 8 * * MON#1");
/// # Ok::<(), fobwatch::TimingError>(())
/// ```
///
/// Building one checks nothing. [`plan`](Self::plan) does, and every way to save a task calls it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Timing {
    pub(crate) rule: Rule,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) window: Option<Window>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Rule {
    /// Every combination of the parts.
    Parts {
        every: Every,
        #[serde(default, skip_serializing_if = "Days::is_all")]
        days: Days,
        /// None for every month.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        months: Vec<u8>,
    },
    Cron {
        expression: String,
    },
}

/// How often on a day.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Every {
    /// Every this many minutes, counted from the hour.
    Minutes(u8),
    /// Every hour, at these minutes.
    HourAt(Vec<u8>),
    /// At these times.
    DayAt(Vec<ClockTime>),
}

/// On which days.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Days {
    #[default]
    All,
    Week(Vec<Weekday>),
    Month(MonthDays),
}

impl Days {
    fn is_all(&self) -> bool {
        *self == Self::All
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct MonthDays {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(crate) days: Vec<u8>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub(crate) last_day: bool,
    /// The last one from Monday to Friday, a usual day for wages.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub(crate) last_weekday: bool,
}

/// A part of the day. Both ends belong to it, to the minute, and it can go past midnight.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Window {
    pub(crate) start: ClockTime,
    pub(crate) end: ClockTime,
    /// Whether the task only runs outside it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) outside: bool,
}

/// The steps that divide an hour evenly. With another step, the last gap of each hour would be shorter.
pub(crate) const MINUTE_STEPS: [u8; 11] = [1, 2, 3, 4, 5, 6, 10, 12, 15, 20, 30];

impl Timing {
    /// Every this many minutes, counted from the full hour: 1, 2, 3, 4, 5, 6, 10, 12, 15, 20 or 30.
    #[must_use]
    pub fn every_minutes(minutes: u8) -> Self {
        Self::parts(Every::Minutes(minutes))
    }

    /// Every hour, at these minutes.
    #[must_use]
    pub fn hourly_at(minutes: impl IntoIterator<Item = u8>) -> Self {
        Self::parts(Every::HourAt(minutes.into_iter().collect()))
    }

    /// Every day, at these times.
    #[must_use]
    pub fn at(times: impl IntoIterator<Item = ClockTime>) -> Self {
        Self::parts(Every::DayAt(times.into_iter().collect()))
    }

    /// As a cron expression with five fields says.
    ///
    /// Besides the usual signs it takes names (`MON`, `JAN`), `L` for the last day of the month, `LW` for its last day
    /// from Monday to Friday, `15W` for the weekday nearest to the 15th, `MON#1` for the first Monday, `5L` for the last
    /// Friday, and `@hourly`, `@daily`, `@weekly`, `@monthly` and `@yearly`. If both day fields are set, a day that
    /// matches either of them counts.
    #[must_use]
    pub fn cron(expression: impl Into<String>) -> Self {
        Self {
            rule: Rule::Cron {
                expression: expression.into(),
            },
            window: None,
        }
    }

    /// Only on these days of the week. It replaces an earlier choice of days, and does nothing for a cron expression.
    #[must_use]
    pub fn on(self, days: impl IntoIterator<Item = Weekday>) -> Self {
        self.with_days(|current| *current = Days::Week(days.into_iter().collect()))
    }

    /// Only from Monday to Friday.
    #[must_use]
    pub fn on_weekdays(self) -> Self {
        self.on(Weekday::MONDAY_TO_FRIDAY)
    }

    /// Only on these days of the month. A month without such a day is left out. It replaces days of the week, and does
    /// nothing for a cron expression.
    #[must_use]
    pub fn on_month_days(self, days: impl IntoIterator<Item = u8>) -> Self {
        self.with_days(|current| current.month().days = days.into_iter().collect())
    }

    /// On the last day of the month, together with the days of [`on_month_days`](Self::on_month_days) if there are any.
    /// It replaces days of the week, and does nothing for a cron expression.
    #[must_use]
    pub fn on_last_day(self) -> Self {
        self.with_days(|current| current.month().last_day = true)
    }

    /// On the last day of the month that is a Monday to Friday, together with the days of
    /// [`on_month_days`](Self::on_month_days) if there are any. It replaces days of the week, and does nothing for a cron
    /// expression.
    #[must_use]
    pub fn on_last_weekday(self) -> Self {
        self.with_days(|current| current.month().last_weekday = true)
    }

    /// Only in these months, from 1 to 12. It does nothing for a cron expression.
    #[must_use]
    pub fn in_months(mut self, only: impl IntoIterator<Item = u8>) -> Self {
        if let Rule::Parts { months, .. } = &mut self.rule {
            *months = only.into_iter().collect();
        }
        self
    }

    /// Only between these times of the day. Both ends count, and the end can be after midnight.
    #[must_use]
    pub fn between(self, start: ClockTime, end: ClockTime) -> Self {
        self.with_window(start, end, false)
    }

    /// Not between these times of the day. Both ends count, and the end can be after midnight.
    #[must_use]
    pub fn not_between(self, start: ClockTime, end: ClockTime) -> Self {
        self.with_window(start, end, true)
    }

    /// Checks the timing and prepares it for a time zone, for example `Europe/London`.
    ///
    /// A timing that never runs, such as 30 February, is still a valid one here. [`Plan::next_after`] tells.
    ///
    /// # Errors
    ///
    /// Fails if a part is out of range or missing, or if the cron expression or the time zone can't be read.
    pub fn plan(&self, zone: &str) -> Result<Plan, TimingError> {
        Plan::new(self, find_zone(zone)?)
    }

    /// Brings equal timings into the same form. The same times in another order aren't another timing, and seven days of
    /// the week are every day.
    pub(crate) fn tidy(&mut self) {
        fn sort<T: Ord>(list: &mut Vec<T>) {
            list.sort_unstable();
            list.dedup();
        }

        match &mut self.rule {
            Rule::Parts { every, days, months } => {
                match every {
                    Every::HourAt(minutes) => sort(minutes),
                    Every::DayAt(times) => sort(times),
                    Every::Minutes(_) => {}
                }
                match days {
                    Days::Week(week) => {
                        sort(week);
                        if week.len() == 7 {
                            *days = Days::All;
                        }
                    }
                    Days::Month(month) => sort(&mut month.days),
                    Days::All => {}
                }
                sort(months);
            }
            Rule::Cron { expression } => *expression = expression.split_whitespace().collect::<Vec<_>>().join(" "),
        }
    }

    fn parts(every: Every) -> Self {
        Self {
            rule: Rule::Parts {
                every,
                days: Days::All,
                months: Vec::new(),
            },
            window: None,
        }
    }

    fn with_days(mut self, change: impl FnOnce(&mut Days)) -> Self {
        if let Rule::Parts { days, .. } = &mut self.rule {
            change(days);
        }
        self
    }

    fn with_window(mut self, start: ClockTime, end: ClockTime, outside: bool) -> Self {
        self.window = Some(Window { start, end, outside });
        self
    }
}

impl Days {
    /// The days of the month, in place of any other choice.
    fn month(&mut self) -> &mut MonthDays {
        if !matches!(self, Self::Month(_)) {
            *self = Self::Month(MonthDays::default());
        }
        match self {
            Self::Month(days) => days,
            Self::All | Self::Week(_) => unreachable!("it was just set"),
        }
    }
}

/// Describes the timing in words, for example "Every 5 minutes, Monday to Friday, between 09:00 and 17:30".
impl fmt::Display for Timing {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        words::describe(self, f)
    }
}

/// Why a [`Timing`] can't be used. The messages are written for the people who fill in the form.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum TimingError {
    /// The number of minutes doesn't divide an hour.
    #[error("Choose 1, 2, 3, 4, 5, 6, 10, 12, 15, 20 or 30 minutes.")]
    Minutes,
    /// A minute of the hour isn't from 0 to 59, or there is none.
    #[error("Give at least one minute from 0 to 59.")]
    MinuteOfHour,
    /// There is no time of the day.
    #[error("Give at least one time.")]
    NoTimes,
    /// Text isn't a time such as `17:30`.
    #[error("Write the time as hours and minutes, for example 17:30.")]
    ClockTime,
    /// There is no day of the week.
    #[error("Choose at least one day of the week.")]
    NoWeekdays,
    /// A day of the month isn't from 1 to 31, or there is none.
    #[error("Choose at least one day of the month, from 1 to 31.")]
    MonthDays,
    /// A month isn't from 1 to 12.
    #[error("Choose months from 1 to 12.")]
    Months,
    /// A window starts and ends at the same time.
    #[error("The start and the end can't be the same time.")]
    EmptyWindow,
    /// A cron expression doesn't have five fields.
    #[error("A cron expression has five parts: minute, hour, day of the month, month, day of the week.")]
    CronFields,
    /// A cron expression can't be read.
    #[error("This cron expression can't be read: {0}.")]
    Cron(String),
    /// There is no such time zone.
    #[error("There is no time zone called {0}.")]
    Zone(String),
}
