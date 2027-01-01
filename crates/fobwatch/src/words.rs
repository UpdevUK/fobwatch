//! What people read about a run, in the language of the application.

use laravel::lang;

use crate::commands::Catalogue;
use crate::models::{NotifyOn, Run, RunStatus};
use crate::outlook::Next;
use crate::{TaskSettings, moment};

/// How a run of a task ended, as a sentence without its full stop: "Nightly report failed".
pub(crate) fn headline(task: &str, status: RunStatus) -> String {
    match status {
        RunStatus::Waiting => lang::get!(":task is waiting", task = task),
        RunStatus::Running => lang::get!(":task is running", task = task),
        RunStatus::Succeeded => lang::get!(":task succeeded", task = task),
        RunStatus::Failed => lang::get!(":task failed", task = task),
        RunStatus::TimedOut => lang::get!(":task took too long", task = task),
        RunStatus::Stopped => lang::get!(":task was stopped", task = task),
        RunStatus::CouldNotStart => lang::get!(":task couldn't start", task = task),
        RunStatus::Skipped => lang::get!(":task was skipped", task = task),
        RunStatus::Lost => lang::get!(":task was lost", task = task),
    }
}

/// How far a run is, or how it went, in a word or two.
pub(crate) fn status(status: RunStatus) -> String {
    match status {
        RunStatus::Waiting => lang::get!("Waiting"),
        RunStatus::Running => lang::get!("Running"),
        RunStatus::Succeeded => lang::get!("Succeeded"),
        RunStatus::Failed => lang::get!("Failed"),
        RunStatus::TimedOut => lang::get!("Took too long"),
        RunStatus::Stopped => lang::get!("Stopped"),
        RunStatus::CouldNotStart => lang::get!("Couldn't start"),
        RunStatus::Skipped => lang::get!("Skipped"),
        RunStatus::Lost => lang::get!("Lost"),
    }
}

/// When a task runs next, in its time zone.
pub(crate) fn next(next: &Next, timezone: &str) -> String {
    match next {
        Next::At(run) => moment::of_run(run, timezone),
        Next::Off => lang::get!("Not while it is off"),
        Next::Paused => lang::get!("When the tasks are resumed"),
        Next::Never => lang::get!("Not in the next four years"),
        Next::Unknown => lang::get!("Unknown"),
    }
}

/// Why a run ended as it did. None if there is nothing to add.
pub(crate) fn reason(run: &Run) -> Option<String> {
    match (&run.reason, run.exit_code) {
        // The reasons are stored in English, because nobody knows who will read them.
        (Some(reason), _) => Some(lang::get!(reason)),
        (None, Some(code)) if code != 0 => Some(lang::get!("The command ended with exit code :code.", code = code)),
        _ => None,
    }
}

/// The settings of a task, each with its name. Secrets stay hidden.
pub(crate) fn settings(settings: &TaskSettings, catalogue: &Catalogue) -> Vec<(String, String)> {
    let none = || lang::get!("None");
    let count = |limit: Option<u32>| limit.map(i64::from);

    vec![
        (lang::get!("Description"), settings.description.clone()),
        (
            lang::get!("Command"),
            catalogue.command_line(&settings.command, &settings.arguments),
        ),
        (
            lang::get!("Schedule"),
            format!("{} ({})", settings.timing, settings.timezone),
        ),
        (
            lang::get!("Time limit"),
            count(settings.time_limit_minutes).map_or_else(none, |minutes| {
                lang::choice!(minutes, ":count minute", ":count minutes")
            }),
        ),
        (
            lang::get!("Still running"),
            if settings.prevent_overlap {
                lang::get!("The next run is skipped")
            } else {
                lang::get!("The next run starts alongside it")
            },
        ),
        (
            lang::get!("Runs on"),
            if settings.every_server {
                lang::get!("Every server")
            } else {
                lang::get!("One server")
            },
        ),
        (
            lang::get!("Messages"),
            told(
                settings.notify_on,
                settings.email.as_deref(),
                settings.phone.as_deref(),
                settings.slack_webhook.is_some(),
            )
            .unwrap_or_else(|| lang::get!("None")),
        ),
        (
            lang::get!("History kept"),
            match (count(settings.keep_runs), count(settings.keep_days)) {
                (None, None) => lang::get!("All runs"),
                (runs, days) => [
                    runs.map(|runs| lang::choice!(runs, "The last run", "The last :count runs")),
                    days.map(|days| lang::choice!(days, "for one day", "for :count days")),
                ]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join(", "),
            },
        ),
    ]
}

/// When messages are sent.
pub(crate) fn when_told(notify_on: NotifyOn) -> String {
    match notify_on {
        NotifyOn::EveryRun => lang::get!("After every run"),
        NotifyOn::Failure => lang::get!("When a run fails"),
        NotifyOn::FailureAndRecovery => lang::get!("When a run fails, and when it works again"),
    }
}

/// Who gets the results, and when. None if nobody does.
pub(crate) fn told(notify_on: NotifyOn, email: Option<&str>, phone: Option<&str>, slack: bool) -> Option<String> {
    let who: Vec<String> = [
        email.map(str::to_owned),
        phone.map(str::to_owned),
        slack.then(|| lang::get!("a Slack channel")),
    ]
    .into_iter()
    .flatten()
    .collect();
    let who = Some(who.join(", ")).filter(|who| !who.is_empty())?;

    Some(match notify_on {
        NotifyOn::EveryRun => lang::get!(":who, after every run", who = who),
        NotifyOn::Failure => lang::get!(":who, when a run fails", who = who),
        NotifyOn::FailureAndRecovery => lang::get!(":who, when a run fails and when it works again", who = who),
    })
}

/// How long something took: "450 ms", "12.3 s", "4 min 5 s" or "2 h 10 min".
pub(crate) fn duration(milliseconds: i64) -> String {
    let seconds = milliseconds / 1000;
    if seconds < 1 {
        lang::get!(":count ms", count = milliseconds)
    } else if seconds < 60 {
        let tenths = milliseconds / 100;
        lang::get!(":count s", count = format!("{}.{}", tenths / 10, tenths % 10))
    } else if seconds < 3600 {
        lang::get!(
            ":minutes min :seconds s",
            minutes = seconds / 60,
            seconds = seconds % 60
        )
    } else {
        lang::get!(
            ":hours h :minutes min",
            hours = seconds / 3600,
            minutes = seconds % 3600 / 60
        )
    }
}

/// The first characters of a text, with a sign that there was more.
pub(crate) fn shorten(text: &str, most: usize) -> String {
    if text.chars().count() <= most {
        return text.to_owned();
    }

    let start: String = text.chars().take(most - 1).collect();
    format!("{}…", start.trim_end())
}

#[cfg(test)]
mod tests {
    use super::{duration, shorten};

    #[tokio::test]
    async fn durations() {
        let app = laravel::Application::configure().create();
        app.scope(async || {
            for (milliseconds, expected) in [
                (0, "0 ms"),
                (999, "999 ms"),
                (1000, "1.0 s"),
                (59_999, "59.9 s"),
                (60_000, "1 min 0 s"),
                (3_599_999, "59 min 59 s"),
                (7_800_000, "2 h 10 min"),
                (360_000_000, "100 h 0 min"),
            ] {
                assert_eq!(duration(milliseconds), expected);
            }
        })
        .await;
    }

    #[test]
    fn long_texts() {
        assert_eq!(shorten("Größe", 5), "Größe");
        assert_eq!(shorten("Große Größe", 7), "Große…");
    }
}
