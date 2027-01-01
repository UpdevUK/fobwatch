//! What people read about a run, in the language of the application.

use laravel::lang;

use crate::models::{Run, RunStatus};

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

/// Why a run ended as it did. None if there is nothing to add.
pub(crate) fn reason(run: &Run) -> Option<String> {
    match (&run.reason, run.exit_code) {
        // The reasons are stored in English, because nobody knows who will read them.
        (Some(reason), _) => Some(lang::get!(reason)),
        (None, Some(code)) if code != 0 => Some(lang::get!("The command ended with exit code :code.", code = code)),
        _ => None,
    }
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
