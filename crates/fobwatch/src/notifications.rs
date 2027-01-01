//! Messages about runs, by email, as a text message and to Slack.
//!
//! Each task says who gets them and for which results. They go through the queue of the application, so they need a
//! [worker](laravel::queue), and use its settings for mail and text messages. A test can look for them:
//!
//! ```
//! use fobwatch::notifications::RunReport;
//! use laravel::notification;
//!
//! # async fn example() {
//! let notifications = notification::fake();
//! // Run the task...
//! notifications.assert_sent_where::<RunReport>(|sent| {
//!     sent.mail().is_some_and(|mail| mail.subject() == "Nightly report failed")
//! });
//! # }
//! ```

use std::time::Duration;

use laravel::lang;
use laravel::mail::{Address, Message};
use laravel::notification::{ReceivesMail, ReceivesSlack, ReceivesSms};
use laravel::slack::{self, Button, Route, Section};
use laravel::sms::PhoneNumber;
use laravel::view::{data, view};
use laravel::{db, notification};

use crate::models::RunStatus::{Running, Skipped, Stopped, Waiting};
use crate::models::{NotifyOn, Run, RunKind, RunOutput, Task};
use crate::{moment, pages, words};

/// How much output an email shows. Mail services hide the rest of an email that is larger than 100 kilobytes.
const OUTPUT_IN_MAIL: usize = 50_000;

/// How long the scheduler waits. It takes a moment to put a message in the queue, but an application can have the queue
/// send it at once.
const PATIENCE: Duration = Duration::from_secs(20);

/// Who gets the messages of a task.
#[derive(Debug, Clone)]
pub struct Recipient {
    email: Option<String>,
    phone: Option<String>,
    slack: Option<Route>,
}

impl ReceivesMail for Recipient {
    fn mail_address(&self) -> Option<Address> {
        self.email.as_deref().map(Address::new)
    }
}

impl ReceivesSms for Recipient {
    fn sms_number(&self) -> Option<PhoneNumber> {
        self.phone.as_deref().map(PhoneNumber::new)
    }
}

impl ReceivesSlack for Recipient {
    fn slack_route(&self) -> Option<Route> {
        self.slack.clone()
    }
}

/// Says how a run of a task ended.
#[derive(Debug, Clone)]
pub struct RunReport {
    /// The task's number.
    pub task_id: i64,
    /// The run.
    pub run: Run,
    headline: String,
    /// The address of the page about the run.
    link: String,
    started: Option<String>,
    output: String,
    truncated: bool,
}

#[notification]
impl RunReport {
    fn mail(&self, _: &Recipient) -> Message {
        let took = self.run.duration_ms.map(words::duration);
        let data = data! {
            run => self.run, headline => self.headline, reason => words::reason(&self.run), started => self.started,
            link => self.link, took, output => self.output, truncated => self.truncated,
        };

        Message::new()
            .subject(&self.headline)
            .view(view("fobwatch::mail.run", data))
    }

    // Output stays out of the two others, because it can be private and long.
    fn sms(&self, _: &Recipient) -> String {
        let app = laravel::config().app.name.clone();
        let text = match words::reason(&self.run) {
            Some(reason) => format!("{app}: {}. {reason}", self.headline),
            None => format!("{app}: {}.", self.headline),
        };

        // Each 160 characters cost another message.
        words::shorten(&text, 300)
    }

    fn slack(&self, _: &Recipient) -> slack::Message {
        let mut text = slack::markdown!("*{}*", self.headline);
        if let Some(reason) = words::reason(&self.run) {
            text = slack::markdown!("{}\n{}", text, words::shorten(&reason, 1000));
        }
        // Slack refuses fields of more than 2000 characters, after it has escaped some of them.
        let mut section = Section::new(text).field(lang::get!("Command"), words::shorten(&self.run.command_line, 400));
        if let Some(took) = self.run.duration_ms.map(words::duration) {
            section = section.field(lang::get!("Took"), took);
        }
        if let Some(server) = &self.run.server {
            section = section.field(lang::get!("Server"), server);
        }

        slack::Message::new(&self.headline)
            .section(section)
            .actions([Button::link(lang::get!("Open the run"), &self.link)])
            .context([laravel::config().app.name.clone()])
    }
}

/// Sends the result of a run to whoever wants to know. Failures are reported, because the run is over anyway.
///
/// `corrected` says that the run counted as lost before.
pub(crate) async fn send(run: &Run, corrected: bool) {
    let sent = tokio::time::timeout(PATIENCE, async {
        let Some((recipient, report)) = prepare(run, corrected).await? else {
            return Ok(());
        };
        notification::to(&recipient).queue(report).await
    });
    match sent.await {
        Ok(Ok(())) => {}
        Ok(Err(error)) => laravel::report(error),
        Err(_) => laravel::report(laravel::Error::msg(format!(
            "it took too long to send the result of run {}",
            run.id
        ))),
    }
}

async fn prepare(run: &Run, corrected: bool) -> laravel::Result<Option<(Recipient, RunReport)>> {
    let never_ran = run.status == Skipped || (run.status == Stopped && run.started_at.is_none());
    let Some(task_id) = run.task_id.filter(|_| run.kind != RunKind::OneOff && !never_ran) else {
        return Ok(None);
    };
    let Some(task) = Task::find(task_id).await? else {
        return Ok(None);
    };
    if task.email.is_none() && task.phone.is_none() && !task.has_slack() {
        return Ok(None);
    }
    let recovered = !run.status.is_failure()
        && run.status != Stopped
        && task.notify_on == NotifyOn::FailureAndRecovery
        && (corrected || failed_before(task_id, run.id).await?);
    let wanted = match task.notify_on {
        NotifyOn::EveryRun => true,
        NotifyOn::Failure => run.status.is_failure(),
        NotifyOn::FailureAndRecovery => run.status.is_failure() || recovered,
    };
    if !wanted {
        return Ok(None);
    }

    let recipient = Recipient {
        email: task.email.clone(),
        phone: task.phone.clone(),
        // The page of the task says that the address can't be read. The others still get their message.
        slack: task
            .slack_webhook()
            .unwrap_or_else(|error| {
                laravel::report(error);
                None
            })
            .map(Route::webhook),
    };
    let headline = if recovered {
        lang::get!(":task works again", task = task.description)
    } else {
        words::headline(&task.description, run.status)
    };
    let output = if recipient.email.is_some() {
        RunOutput::query().filter(RunOutput::run_id.eq(run.id)).first().await?
    } else {
        None
    };
    let (output, truncated) = output.map_or_else(Default::default, |output| {
        let end = end(&output.output, OUTPUT_IN_MAIL);
        (end.to_owned(), output.truncated || end.len() < output.output.len())
    });

    Ok(Some((
        recipient,
        RunReport {
            task_id,
            run: run.clone(),
            headline,
            link: laravel::prelude::route!(pages::runs::show, run.id)?,
            started: run.started_at.map(|started| moment::show(started, &task.timezone)),
            output,
            truncated,
        },
    )))
}

/// Whether the last run before this one that says something about the task was a failure.
async fn failed_before(task_id: i64, run_id: i64) -> laravel::Result<bool> {
    let (waiting, running, skipped, stopped) = (Waiting, Running, Skipped, Stopped);
    let status = db::query!(
        "SELECT status FROM fobwatch_runs
         WHERE task_id = {task_id} AND id < {run_id} AND status NOT IN ({waiting}, {running}, {skipped}, {stopped})
         ORDER BY id DESC LIMIT 1"
    )
    .scalar::<crate::models::RunStatus>()
    .await?;

    Ok(status.is_some_and(crate::models::RunStatus::is_failure))
}

/// The end of a text, from the start of a line if that is near.
fn end(text: &str, most: usize) -> &str {
    if text.len() <= most {
        return text;
    }

    let mut start = text.len() - most;
    while !text.is_char_boundary(start) {
        start += 1;
    }
    let end = &text[start..];

    match end.find('\n') {
        Some(line) if line < 1000 => &end[line + 1..],
        _ => end,
    }
}

#[cfg(test)]
mod tests {
    use super::end;

    #[test]
    fn the_end_of_a_text() {
        assert_eq!(end("one\ntwo\n", 8), "one\ntwo\n");
        assert_eq!(end("one\ntwo\n", 7), "two\n");
        assert_eq!(end("ööö", 3), "ö");
        assert_eq!(end("", 3), "");
    }
}
