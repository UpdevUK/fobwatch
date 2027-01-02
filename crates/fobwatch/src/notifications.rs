//! Messages about runs, by email, as a text message and to Slack.
//!
//! Each task says who gets them and for which results. They go through the queue of the application, so they need a
//! [worker], and use its settings for mail and text messages. A test can look for them:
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
//!
//! [worker]: https://docs.rs/laravel-rust/0.7.0/laravel/queue/

use std::time::Duration;

use laravel::lang;
use laravel::mail::{Address, Message};
use laravel::notification;
use laravel::notification::{ReceivesMail, ReceivesSlack, ReceivesSms};
use laravel::slack::{self, Button, Route, Section};
use laravel::sms::PhoneNumber;
use laravel::view::{data, view};

use crate::models::RunStatus::{CouldNotStart, Failed, Lost, Skipped, Stopped, Succeeded, TimedOut};
use crate::models::{NotifyOn, Run, RunKind, RunOutput, RunStatus, Task};
use crate::{moment, pages, panics, words};

/// How much output an email shows, counted as HTML. Mail services hide the rest of an email that is larger than 100
/// kilobytes.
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

        // Each 160 characters cost another message. With a single `…` in the text, it would be each 70.
        words::shorten(&text, 298).replace('…', "...")
    }

    fn slack(&self, _: &Recipient) -> slack::Message {
        // In a code span, Slack leaves stars and underscores alone. A backtick would end it, so one that looks the same
        // takes its place. Fields can't have more than 2000 characters, after some of them were escaped.
        let command = words::shorten(&self.run.command_line, 400)
            .replace('`', "\u{2cb}")
            .replace(char::is_control, " ");
        let mut section = Section::new(words::reason(&self.run).map_or_else(
            || words::status(self.run.status),
            |reason| words::shorten(&reason, 1000),
        ))
        .field(lang::get!("Command"), slack::markdown!("`{command}`"));
        if let Some(took) = self.run.duration_ms.map(words::duration) {
            section = section.field(lang::get!("Took"), took);
        }
        if let Some(server) = &self.run.server {
            section = section.field(lang::get!("Server"), server);
        }

        slack::Message::new(&self.headline)
            // The most that Slack takes.
            .header(words::shorten(&self.headline, 150))
            .section(section)
            .actions([Button::link(lang::get!("Open the run"), &self.link)])
            .context([laravel::config().app.name.clone()])
    }
}

/// Sends the result of a run to whoever wants to know. Failures are reported, because the run is over anyway.
pub(crate) async fn send(run: &Run) {
    let (recipients, report) = match panics::catch(prepare(run)).await {
        Ok(Some(prepared)) => prepared,
        Ok(None) => return,
        Err(error) => return laravel::report(error),
    };
    // Each on its own. If the mail server is down, the others still get their message.
    for recipient in recipients {
        let queued = panics::catch(async { notification::to(&recipient).queue(report.clone()).await });
        match tokio::time::timeout(PATIENCE, queued).await {
            Ok(Ok(())) => {}
            Ok(Err(error)) => laravel::report(error),
            Err(_) => laravel::report(laravel::Error::msg(format!(
                "it took too long to send the result of run {}",
                run.id
            ))),
        }
    }
}

async fn prepare(run: &Run) -> laravel::Result<Option<(Vec<Recipient>, RunReport)>> {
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
        && works_again(&task, run).await?;
    let wanted = match task.notify_on {
        NotifyOn::EveryRun => true,
        NotifyOn::Failure => run.status.is_failure(),
        NotifyOn::FailureAndRecovery => run.status.is_failure() || recovered,
    };
    if !wanted {
        return Ok(None);
    }

    let nobody = Recipient {
        email: None,
        phone: None,
        slack: None,
    };
    // The page of the task says that the address can't be read. The others still get their message.
    let slack = task.slack_webhook().unwrap_or_else(|error| {
        laravel::report(error);
        None
    });
    let recipients = [
        task.email.clone().map(|email| Recipient {
            email: Some(email),
            ..nobody.clone()
        }),
        task.phone.clone().map(|phone| Recipient {
            phone: Some(phone),
            ..nobody.clone()
        }),
        slack.map(|address| Recipient {
            slack: Some(Route::webhook(address)),
            ..nobody
        }),
    ];
    // The same task can work on one server and fail on another.
    let name = match &run.server {
        Some(server) if task.every_server => {
            lang::get!(":task on :server", task = task.description, server = server)
        }
        _ => task.description,
    };
    let headline = if recovered {
        lang::get!(":task works again", task = name)
    } else {
        words::headline(&name, run.status)
    };
    let output = if task.email.is_some() {
        RunOutput::query().filter(RunOutput::run_id.eq(run.id)).first().await?
    } else {
        None
    };
    let (output, truncated) = output.map_or_else(Default::default, |output| {
        let end = end(&output.output, OUTPUT_IN_MAIL);
        (end.to_owned(), output.truncated || end.len() < output.output.len())
    });

    Ok(Some((
        recipients.into_iter().flatten().collect(),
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

/// The results that say something about a task. Nobody learns from a run that was skipped or stopped whether it works.
const RESULTS: [RunStatus; 5] = [Succeeded, Failed, TimedOut, CouldNotStart, Lost];

/// Whether a run that worked ends a time in which the task didn't.
///
/// Runs can overlap, so what counts is the order in which they ended. That is the order in which people heard of them.
async fn works_again(task: &Task, run: &Run) -> laravel::Result<bool> {
    let Some(ended) = run.finished_at else { return Ok(false) };
    let runs = || {
        let runs = Run::query().filter(Run::task_id.eq(task.id));
        if task.every_server {
            runs.filter(Run::server.eq(run.server.clone()))
        } else {
            runs
        }
    };
    let before = runs()
        .filter(Run::status.is_in(RESULTS))
        .filter(Run::finished_at.lt(ended) | (Run::finished_at.eq(ended) & Run::id.lt(run.id)))
        .order_by(Run::finished_at.desc())
        .order_by(Run::id.desc())
        .first()
        .await?;
    // People heard of each loss, whatever became of the run later. It can be this one.
    let lost = runs()
        .filter(Run::lost_at.le(ended))
        .order_by(Run::lost_at.desc())
        .first()
        .await?;

    Ok(match (before, lost) {
        (Some(before), _) if before.status.is_failure() => true,
        (Some(before), Some(lost)) => lost.id != before.id && lost.lost_at >= before.finished_at,
        (None, Some(_)) => true,
        (_, None) => false,
    })
}

/// The end of a text, from the start of a line if that is near. `most` limits what it takes as HTML.
fn end(text: &str, most: usize) -> &str {
    let mut taken = 0;
    let start = text
        .char_indices()
        .rev()
        .take_while(|(_, character)| {
            taken += match character {
                '"' | '\'' | '/' => 6,
                '&' => 5,
                '<' | '>' => 4,
                _ => character.len_utf8(),
            };
            taken <= most
        })
        .last()
        .map_or(text.len(), |(start, _)| start);
    let (before, end) = text.split_at(start);
    let is_whole_line = before.is_empty() || before.ends_with('\n');

    match end.find('\n') {
        Some(line) if !is_whole_line && line < 1000 => &end[line + 1..],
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
        // In an email, `<b>` takes 9 bytes.
        assert_eq!(end("one\n<b>\n<b>\n", 20), "<b>\n<b>\n");
        assert_eq!(end("one\n<b>\n<b>\n", 19), "<b>\n");
    }
}
