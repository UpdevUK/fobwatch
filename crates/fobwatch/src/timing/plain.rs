use super::{ClockTime, Days, Every, MINUTE_STEPS, MonthDays, Rule, Timing, Weekday};

/// With more times than this, the expression says it better.
const MOST_TIMES: usize = 6;

impl Timing {
    /// The same as [`cron`](Self::cron), but as minutes, times and days if the expression is simple enough. People can
    /// read that.
    pub(crate) fn from_cron(expression: &str) -> Self {
        parts(expression).map_or_else(|| Self::cron(expression), |rule| Self { rule, window: None })
    }
}

fn parts(expression: &str) -> Option<Rule> {
    let fields: Vec<&str> = expression.split_whitespace().collect();
    let [minute, hour, day, month, weekday] = fields.as_slice() else {
        return None;
    };

    let every = match (minute, hour) {
        (&"*", &"*") => Every::Minutes(1),
        (minute, &"*") => match minute.strip_prefix("*/") {
            Some(step) => Every::Minutes(step.parse().ok().filter(|step| MINUTE_STEPS.contains(step))?),
            None => Every::HourAt(numbers(minute, 0, 59)?),
        },
        (minute, hour) => {
            let minutes = numbers(minute, 0, 59)?;
            let hours = numbers(hour, 0, 23)?;
            let times: Vec<ClockTime> = hours
                .iter()
                .flat_map(|hour| minutes.iter().filter_map(|minute| ClockTime::new(*hour, *minute)))
                .collect();
            Every::DayAt(times).within_reason()?
        }
    };
    let days = match (day, weekday) {
        (&"*", &"*") => Days::All,
        (&"*", weekday) => {
            let numbers = numbers(weekday, 0, 7)?;
            // Both 0 and 7 are a Sunday.
            let all = Weekday::ALL.into_iter().zip(1..);
            Days::Week(
                all.filter(|(_, number)| numbers.contains(number) || (*number == 7 && numbers.contains(&0)))
                    .map(|(day, _)| day)
                    .collect(),
            )
        }
        (&"L", &"*") => Days::Month(MonthDays {
            last_day: true,
            ..MonthDays::default()
        }),
        (day, &"*") => Days::Month(MonthDays {
            days: numbers(day, 1, 31)?,
            ..MonthDays::default()
        }),
        // Either of them counts, which these parts can't say.
        _ => return None,
    };
    let months = match month {
        &"*" => Vec::new(),
        month => numbers(month, 1, 12)?,
    };

    Some(Rule::Parts { every, days, months })
}

impl Every {
    fn within_reason(self) -> Option<Self> {
        match &self {
            Self::DayAt(times) if times.len() > MOST_TIMES => None,
            _ => Some(self),
        }
    }
}

/// The numbers of a list such as `1,3-5`.
fn numbers(list: &str, least: u8, most: u8) -> Option<Vec<u8>> {
    let mut numbers = Vec::new();
    for part in list.split(',') {
        let (first, last) = part.split_once('-').unwrap_or((part, part));
        let (first, last): (u8, u8) = (first.parse().ok()?, last.parse().ok()?);
        if first < least || last > most || first > last {
            return None;
        }
        numbers.extend(first..=last);
    }

    Some(numbers)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "a failed unwrap fails the test")]

    use laravel::time::Timestamp;

    use super::Timing;

    #[test]
    fn says_simple_expressions_in_words_and_means_the_same() {
        let start: Timestamp = "2027-02-26T12:00:00Z".parse().unwrap();
        for (expression, words) in [
            ("* * * * *", "Every minute"),
            ("*/15 * * * *", "Every 15 minutes"),
            ("0 * * * *", "Every hour"),
            ("5,35 * * * *", "Every hour at :05 and :35"),
            ("0 0 * * *", "At 00:00, every day"),
            ("30 9,17 * * 1-5", "At 09:30 and 17:30, Monday to Friday"),
            ("0 8 * * 0,6", "At 08:00, Saturday and Sunday"),
            ("0 8 * * 7", "At 08:00, Sunday"),
            (
                "0 0 1 1,4,7,10 *",
                "At 00:00, on the 1st of the month, in January, April, July and October",
            ),
            ("0 0 L * *", "At 00:00, on the last day of the month"),
            // These stay as they are.
            ("*/7 * * * *", "Cron: */7 * * * *"),
            ("0 */2 * * *", "Cron: 0 */2 * * *"),
            ("0 0 1 * 1", "Cron: 0 0 1 * 1"),
            ("0 0 * * MON", "Cron: 0 0 * * MON"),
        ] {
            let timing = Timing::from_cron(expression);
            assert_eq!(timing.to_string(), words);

            let next = |timing: &Timing| timing.plan("UTC").unwrap().upcoming(start).take(50).collect::<Vec<_>>();
            assert_eq!(next(&timing), next(&Timing::cron(expression)), "{expression}");
        }
    }
}
