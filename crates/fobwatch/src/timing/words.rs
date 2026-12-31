use std::fmt::{self, Formatter};

use super::{ClockTime, Days, Every, MonthDays, Rule, Timing, Weekday};

const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

pub(super) fn describe(timing: &Timing, f: &mut Formatter<'_>) -> fmt::Result {
    match &timing.rule {
        Rule::Parts { every, days, months } => {
            match every {
                Every::Minutes(1) => f.write_str("Every minute")?,
                Every::Minutes(minutes) => write!(f, "Every {minutes} minutes")?,
                Every::HourAt(minutes) if minutes == &[0] => f.write_str("Every hour")?,
                Every::HourAt(minutes) => {
                    let minutes = sorted(minutes).iter().map(|minute| format!(":{minute:02}")).collect();
                    write!(f, "Every hour at {}", and(minutes))?;
                }
                Every::DayAt(times) => {
                    let times = sorted(times).iter().map(ClockTime::to_string).collect();
                    write!(f, "At {}", and(times))?;
                }
            }
            match days {
                Days::All if matches!(every, Every::DayAt(_)) && months.is_empty() => f.write_str(", every day")?,
                Days::All => {}
                Days::Week(days) => write!(f, ", {}", weekdays(&sorted(days)))?,
                Days::Month(days) => write!(f, ", on {}", month_days(days))?,
            }
            if !months.is_empty() {
                let months = sorted(months)
                    .iter()
                    .filter_map(|month| MONTHS.get(usize::from(*month).checked_sub(1)?))
                    .map(ToString::to_string)
                    .collect();
                write!(f, ", in {}", and(months))?;
            }
        }
        Rule::Cron { expression } => write!(f, "Cron: {}", expression.trim())?,
    }
    if let Some(window) = timing.window {
        let not = if window.outside { "not " } else { "" };
        write!(f, ", {not}between {} and {}", window.start, window.end)?;
    }

    Ok(())
}

fn weekdays(days: &[Weekday]) -> String {
    if days == Weekday::ALL {
        "every day".to_owned()
    } else if days == Weekday::MONDAY_TO_FRIDAY {
        "Monday to Friday".to_owned()
    } else {
        and(days.iter().map(Weekday::to_string).collect())
    }
}

fn month_days(month: &MonthDays) -> String {
    let mut days: Vec<String> = sorted(&month.days)
        .iter()
        .map(|day| {
            let ending = match day {
                1 | 21 | 31 => "st",
                2 | 22 => "nd",
                3 | 23 => "rd",
                _ => "th",
            };
            format!("the {day}{ending}")
        })
        .collect();
    if month.last_day {
        days.push("the last day".to_owned());
    }
    if month.last_weekday {
        days.push("the last weekday".to_owned());
    }

    format!("{} of the month", and(days))
}

/// Joins words as in "a, b and c".
fn and(mut words: Vec<String>) -> String {
    match words.pop() {
        Some(last) if words.is_empty() => last,
        Some(last) => format!("{} and {last}", words.join(", ")),
        None => String::new(),
    }
}

fn sorted<T: Ord + Copy>(items: &[T]) -> Vec<T> {
    let mut items = items.to_vec();
    items.sort_unstable();
    items.dedup();

    items
}
