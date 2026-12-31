//! The part of a form that says when a task runs.

use std::str::FromStr;

use laravel::validation::InvalidInput;
use serde::Serialize;

use crate::timing::{ClockTime, Days, Every, MonthDays, Rule, Timing, TimingError, Weekday, Window};

/// What the fields hold, as people type it. The fields of the choices that aren't taken are there too, and don't count.
#[laravel::input]
#[derive(Debug, Clone, Serialize)]
pub struct TimingForm {
    /// `minutes`, `hour`, `day` or `cron`.
    every: Option<String>,
    minutes: Option<String>,
    hour_at: Option<String>,
    times: Option<String>,
    cron: Option<String>,
    /// `all`, `week` or `month`.
    days: Option<String>,
    #[serde(default)]
    weekdays: Vec<String>,
    month_days: Option<String>,
    #[serde(default)]
    last_day: bool,
    #[serde(default)]
    last_weekday: bool,
    #[serde(default)]
    months: Vec<String>,
    /// `all`, `between` or `outside`.
    window: Option<String>,
    start: Option<String>,
    end: Option<String>,
}

impl Default for TimingForm {
    fn default() -> Self {
        Self {
            every: Some("day".to_owned()),
            minutes: Some("5".to_owned()),
            hour_at: Some("0".to_owned()),
            times: Some("09:00".to_owned()),
            cron: None,
            days: Some("all".to_owned()),
            weekdays: Vec::new(),
            month_days: None,
            last_day: false,
            last_weekday: false,
            months: Vec::new(),
            window: Some("all".to_owned()),
            start: None,
            end: None,
        }
    }
}

impl From<&Timing> for TimingForm {
    fn from(timing: &Timing) -> Self {
        let mut form = Self::default();
        match &timing.rule {
            Rule::Parts { every, days, months } => {
                form.fill_every(every);
                form.fill_days(days);
                form.months = months.iter().map(ToString::to_string).collect();
            }
            Rule::Cron { expression } => {
                form.every = Some("cron".to_owned());
                form.cron = Some(expression.clone());
            }
        }
        if let Some(window) = timing.window {
            form.window = Some(if window.outside { "outside" } else { "between" }.to_owned());
            form.start = Some(window.start.to_string());
            form.end = Some(window.end.to_string());
        }

        form
    }
}

impl TimingForm {
    fn fill_every(&mut self, every: &Every) {
        let name = match every {
            Every::Minutes(minutes) => {
                self.minutes = Some(minutes.to_string());
                "minutes"
            }
            Every::HourAt(minutes) => {
                self.hour_at = Some(joined(minutes));
                "hour"
            }
            Every::DayAt(times) => {
                self.times = Some(joined(times));
                "day"
            }
        };
        self.every = Some(name.to_owned());
    }

    fn fill_days(&mut self, days: &Days) {
        let name = match days {
            Days::All => "all",
            Days::Week(days) => {
                self.weekdays = days.iter().map(|day| weekday_name(*day)).collect();
                "week"
            }
            Days::Month(month) => {
                self.month_days = Some(joined(&month.days)).filter(|days| !days.is_empty());
                self.last_day = month.last_day;
                self.last_weekday = month.last_weekday;
                "month"
            }
        };
        self.days = Some(name.to_owned());
    }

    /// Reads the fields. Every mistake goes to the field that it is in, and without a timing there is at least one.
    pub(crate) fn read(&self, problems: &mut InvalidInput) -> Option<Timing> {
        let before = problems.errors().len();
        let rule = self.rule(problems);
        let window = self.window(problems);
        let timing = Timing { rule: rule?, window };
        // The zone has a field of its own, and it makes no difference here.
        if let Err(problem) = timing.plan("UTC") {
            add(problems, &problem);
        }

        (problems.errors().len() == before).then_some(timing)
    }

    fn rule(&self, problems: &mut InvalidInput) -> Option<Rule> {
        let every = match self.every.as_deref() {
            Some("minutes") => match numbers(self.minutes.as_deref())[..] {
                [Some(minutes)] => Every::Minutes(minutes),
                _ => return refuse(problems, &TimingError::Minutes),
            },
            Some("hour") => match numbers(self.hour_at.as_deref()).into_iter().collect() {
                Some(minutes) => Every::HourAt(minutes),
                None => return refuse(problems, &TimingError::MinuteOfHour),
            },
            Some("cron") => {
                let expression = self.cron.clone().unwrap_or_default();
                return Some(Rule::Cron { expression });
            }
            Some("day") => match words(self.times.as_deref()).map(ClockTime::from_str).collect() {
                Ok(times) => Every::DayAt(times),
                Err(problem) => return refuse(problems, &problem),
            },
            _ => {
                problems.add("timing.every", "Choose how often it runs.");
                return None;
            }
        };
        let days = self.days(problems)?;
        let Some(months) = numbers_of(&self.months) else {
            return refuse(problems, &TimingError::Months);
        };

        Some(Rule::Parts { every, days, months })
    }

    fn days(&self, problems: &mut InvalidInput) -> Option<Days> {
        match self.days.as_deref() {
            Some("week") => {
                let days = self.weekdays.iter().map(|name| weekday(name)).collect();
                match days {
                    Some(days) => Some(Days::Week(days)),
                    None => refuse(problems, &TimingError::NoWeekdays),
                }
            }
            Some("month") => match numbers(self.month_days.as_deref()).into_iter().collect() {
                Some(days) => Some(Days::Month(MonthDays {
                    days,
                    last_day: self.last_day,
                    last_weekday: self.last_weekday,
                })),
                None => refuse(problems, &TimingError::MonthDays),
            },
            _ => Some(Days::All),
        }
    }

    fn window(&self, problems: &mut InvalidInput) -> Option<Window> {
        let outside = match self.window.as_deref() {
            Some("between") => false,
            Some("outside") => true,
            _ => return None,
        };
        let time = |text: &Option<String>| text.as_deref().unwrap_or_default().parse();
        match (time(&self.start), time(&self.end)) {
            (Ok(start), Ok(end)) => Some(Window { start, end, outside }),
            (Err(problem), _) | (_, Err(problem)) => {
                let _: Option<()> = refuse_at(problems, "timing.window", &problem);
                None
            }
        }
    }
}

fn refuse<T>(problems: &mut InvalidInput, problem: &TimingError) -> Option<T> {
    add(problems, problem);
    None
}

fn refuse_at<T>(problems: &mut InvalidInput, field: &str, problem: &TimingError) -> Option<T> {
    problems.add(field, problem.to_string());
    None
}

fn add(problems: &mut InvalidInput, problem: &TimingError) {
    let field = match problem {
        TimingError::Minutes => "timing.minutes",
        TimingError::MinuteOfHour => "timing.hour_at",
        TimingError::NoTimes | TimingError::ClockTime => "timing.times",
        TimingError::NoWeekdays => "timing.weekdays",
        TimingError::MonthDays => "timing.month_days",
        TimingError::Months => "timing.months",
        TimingError::EmptyWindow => "timing.window",
        TimingError::CronFields | TimingError::Cron(_) => "timing.cron",
        TimingError::Zone(_) => "timezone",
    };
    problems.add(field, problem.to_string());
}

/// What people type into one field for several values.
fn words(text: Option<&str>) -> impl Iterator<Item = &str> {
    text.unwrap_or_default()
        .split(|character: char| character == ',' || character == ';' || character.is_whitespace())
        .filter(|word| !word.is_empty())
}

fn numbers(text: Option<&str>) -> Vec<Option<u8>> {
    words(text).map(|word| word.parse().ok()).collect()
}

fn numbers_of(texts: &[String]) -> Option<Vec<u8>> {
    texts.iter().map(|text| text.parse().ok()).collect()
}

fn joined<T: ToString>(items: &[T]) -> String {
    let items: Vec<String> = items.iter().map(ToString::to_string).collect();

    items.join(", ")
}

fn weekday(name: &str) -> Option<Weekday> {
    Weekday::ALL.into_iter().find(|day| weekday_name(*day) == name)
}

fn weekday_name(day: Weekday) -> String {
    day.to_string().to_lowercase()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "a failed unwrap fails the test")]

    use laravel::validation::InvalidInput;

    use super::TimingForm;
    use crate::Timing;
    use crate::timing::{ClockTime, Weekday};

    fn time(text: &str) -> ClockTime {
        text.parse().unwrap()
    }

    #[test]
    fn a_saved_timing_survives_the_form() {
        for timing in [
            Timing::every_minutes(5),
            Timing::hourly_at([0, 30]),
            Timing::at([time("08:30"), time("17:00")]).on_weekdays(),
            Timing::at([time("08:30")])
                .on([Weekday::Sunday])
                .in_months([1, 4, 7, 10]),
            Timing::at([time("06:00")]).on_month_days([1, 15]).on_last_day(),
            Timing::at([time("06:00")]).on_last_weekday(),
            Timing::every_minutes(15).between(time("22:00"), time("06:00")),
            Timing::hourly_at([5]).not_between(time("12:00"), time("13:00")),
            Timing::cron("0 8 * * MON#1"),
        ] {
            let mut problems = InvalidInput::new();
            let read = TimingForm::from(&timing).read(&mut problems);
            assert_eq!(read, Some(timing), "{problems:?}");
        }
    }

    #[test]
    fn each_mistake_goes_to_its_field() {
        let form = TimingForm::default();
        let some = |text: &str| Some(text.to_owned());
        let cases = [
            (
                TimingForm {
                    every: None,
                    ..form.clone()
                },
                "timing.every",
            ),
            (
                TimingForm {
                    every: some("minutes"),
                    minutes: some("7"),
                    ..form.clone()
                },
                "timing.minutes",
            ),
            (
                TimingForm {
                    every: some("minutes"),
                    minutes: None,
                    ..form.clone()
                },
                "timing.minutes",
            ),
            (
                TimingForm {
                    every: some("hour"),
                    hour_at: some("0, 60"),
                    ..form.clone()
                },
                "timing.hour_at",
            ),
            (
                TimingForm {
                    every: some("hour"),
                    hour_at: some("half"),
                    ..form.clone()
                },
                "timing.hour_at",
            ),
            (
                TimingForm {
                    times: some("9 am"),
                    ..form.clone()
                },
                "timing.times",
            ),
            (
                TimingForm {
                    times: None,
                    ..form.clone()
                },
                "timing.times",
            ),
            (
                TimingForm {
                    every: some("cron"),
                    cron: None,
                    ..form.clone()
                },
                "timing.cron",
            ),
            (
                TimingForm {
                    every: some("cron"),
                    cron: some("0 25 * * *"),
                    ..form.clone()
                },
                "timing.cron",
            ),
            (
                TimingForm {
                    days: some("week"),
                    ..form.clone()
                },
                "timing.weekdays",
            ),
            (
                TimingForm {
                    days: some("month"),
                    ..form.clone()
                },
                "timing.month_days",
            ),
            (
                TimingForm {
                    days: some("month"),
                    month_days: some("32"),
                    ..form.clone()
                },
                "timing.month_days",
            ),
            (
                TimingForm {
                    months: vec!["13".to_owned()],
                    ..form.clone()
                },
                "timing.months",
            ),
            (
                TimingForm {
                    window: some("between"),
                    start: some("9:00"),
                    ..form.clone()
                },
                "timing.window",
            ),
            (
                TimingForm {
                    window: some("outside"),
                    start: some("9:00"),
                    end: some("09:00"),
                    ..form.clone()
                },
                "timing.window",
            ),
        ];
        for (form, field) in cases {
            let mut problems = InvalidInput::new();
            assert_eq!(form.read(&mut problems), None, "{form:?}");
            let fields: Vec<&String> = problems.errors().iter().map(|(field, _)| field).collect();
            assert_eq!(fields, [field], "{form:?}");
        }
    }

    #[test]
    fn the_other_choices_do_not_count() {
        let form = TimingForm {
            every: Some("cron".to_owned()),
            cron: Some("0 9 * * *".to_owned()),
            times: Some("nonsense".to_owned()),
            days: Some("week".to_owned()),
            ..TimingForm::default()
        };
        assert_eq!(form.read(&mut InvalidInput::new()), Some(Timing::cron("0 9 * * *")));
    }
}
