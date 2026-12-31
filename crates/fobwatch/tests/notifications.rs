//! Sending the results of runs.
#![allow(clippy::unwrap_used, clippy::panic, reason = "a failed unwrap fails the test")]
#![cfg(unix)]

mod support;

use fobwatch::models::{NotifyOn, RunStatus};
use fobwatch::notifications::RunReport;
use fobwatch::{Arguments, OneOff, TaskSettings, Timing, tasks};
use laravel::Application;
use laravel::db;
use laravel::notification::{self, NotificationFake, Slack};
use laravel::testing::prelude::*;
use laravel::time::Timestamp;

support::on_each_database! {
    sends_a_result_to_everybody
    tells_what_went_wrong
    sends_every_result_unless_told_otherwise
    sends_failures_and_the_first_success
    says_nothing_about_other_runs
    leaves_out_a_slack_address_that_cannot_be_read
    leaves_the_result_alone_if_a_message_fails
    shows_the_end_of_a_long_output
}

fn settings(command: &str, arguments: Arguments, notify_on: NotifyOn) -> TaskSettings {
    TaskSettings {
        arguments,
        notify_on,
        email: Some("ops@example.com".into()),
        ..TaskSettings::new("Nightly report", command, Timing::cron("0 0 1 1 *"))
    }
}

async fn run(app: &Application, task_id: i64) {
    tasks::run_now(task_id, "Ada").await.unwrap();
    app.command("schedule:run").await.assert_successful();
}

/// The subjects of all emails that were sent.
fn subjects(notifications: &NotificationFake) -> Vec<String> {
    notifications
        .sent::<RunReport>()
        .iter()
        .map(|sent| sent.mail().unwrap().subject().to_owned())
        .collect()
}

async fn sends_a_result_to_everybody(app: Application) -> laravel::Result<()> {
    app.travel_to("2026-07-09T08:30:20Z".parse::<Timestamp>()?);
    let arguments = Arguments::new()
        .with("recipient", "<b>Ada</b>")
        .with("api_token", "t0ps3cret");
    let task = tasks::create(
        TaskSettings {
            timezone: "Europe/London".into(),
            phone: Some("+44 7700 900123".into()),
            slack_webhook: Some("https://hooks.slack.com/services/T0/B0/x".into()),
            ..settings("demo:report", arguments, NotifyOn::EveryRun)
        },
        "test",
    )
    .await?;
    let notifications = notification::fake();
    run(&app, task.id).await;

    let sent = notifications.sent::<RunReport>();
    assert_eq!(sent.len(), 1);
    assert!(sent[0].queued());
    assert_eq!(
        (sent[0].notification().task_id, sent[0].notification().run.status),
        (task.id, RunStatus::Succeeded)
    );

    let mail = sent[0].mail().unwrap();
    assert_eq!(mail.subject(), "Nightly report succeeded");
    let (html, text) = (mail.html().unwrap(), mail.text().unwrap());
    assert!(html.contains("&lt;b&gt;Ada") && !html.contains("<b>Ada"), "{html}");
    for part in [
        "demo:report",
        "9 Jul 2026, 09:30 (Europe/London)",
        "Started by",
        "Ada",
        "Report: ",
    ] {
        assert!(text.contains(part), "{part} is missing in:\n{text}");
    }
    assert!(!text.contains("(only the end)"));

    let sms = sent[0].sms().unwrap();
    assert_eq!(
        (sms.to().to_string(), sms.text()),
        ("+447700900123".into(), "Laravel: Nightly report succeeded.")
    );

    let link = format!("http://localhost/fobwatch/runs/{}", sent[0].notification().run.id);
    assert!(html.contains(&link) && text.contains(&link), "{text}");
    let slack = sent[0].message::<Slack>().unwrap();
    assert_eq!(slack.text(), "Nightly report succeeded");
    let slack = serde_json::to_string(slack)?;
    assert!(
        slack.contains("*Nightly report succeeded*") && slack.contains("demo:report"),
        "{slack}"
    );
    assert!(slack.contains(&link), "{slack}");
    assert!(!slack.contains("t0ps3cret") && !slack.contains("Report: "), "{slack}");

    Ok(())
}

async fn tells_what_went_wrong(app: Application) -> laravel::Result<()> {
    let arguments = Arguments::new().with("code", 3);
    let settings = TaskSettings {
        phone: Some("+447700900123".into()),
        ..settings("demo:exit", arguments, NotifyOn::Failure)
    };
    let id = tasks::create(settings, "test").await?.id;
    let notifications = notification::fake();
    run(&app, id).await;

    let sent = notifications.sent::<RunReport>();
    let mail = sent[0].mail().unwrap();
    assert_eq!(mail.subject(), "Nightly report failed");
    let text = mail.text().unwrap();
    assert!(
        text.contains("The command ended with exit code 3.") && text.contains("It printed nothing."),
        "{text}"
    );
    assert_eq!(
        sent[0].sms().unwrap().text(),
        "Laravel: Nightly report failed. The command ended with exit code 3."
    );

    Ok(())
}

async fn sends_every_result_unless_told_otherwise(app: Application) -> laravel::Result<()> {
    let every = tasks::create(settings("demo:clear", Arguments::new(), NotifyOn::default()), "test").await?;
    let failures = tasks::create(settings("demo:clear", Arguments::new(), NotifyOn::Failure), "test").await?;
    let notifications = notification::fake();
    run(&app, every.id).await;
    run(&app, failures.id).await;
    assert_eq!(subjects(&notifications), ["Nightly report succeeded"]);

    Ok(())
}

async fn sends_failures_and_the_first_success(app: Application) -> laravel::Result<()> {
    let exit = |code: i64| {
        settings(
            "demo:exit",
            Arguments::new().with("code", code),
            NotifyOn::FailureAndRecovery,
        )
    };
    let id = tasks::create(exit(0), "test").await?.id;
    let notifications = notification::fake();
    for code in [0, 1, 1, 0, 0] {
        tasks::update(id, exit(code), "test").await?;
        run(&app, id).await;
    }
    assert_eq!(
        subjects(&notifications),
        [
            "Nightly report failed",
            "Nightly report failed",
            "Nightly report works again"
        ]
    );

    // One that was skipped or stopped in between says nothing about the task.
    tasks::update(id, exit(1), "test").await?;
    run(&app, id).await;
    let waiting = tasks::run_now(id, "Ada").await?;
    tasks::stop_run(waiting.id, "Ada").await?;
    tasks::update(id, exit(0), "test").await?;
    run(&app, id).await;
    assert_eq!(
        subjects(&notifications)[3..],
        ["Nightly report failed", "Nightly report works again"]
    );

    Ok(())
}

async fn says_nothing_about_other_runs(app: Application) -> laravel::Result<()> {
    let notifications = notification::fake();
    // Nobody to tell.
    let nobody = TaskSettings {
        email: None,
        ..settings("demo:clear", Arguments::new(), NotifyOn::EveryRun)
    };
    let id = tasks::create(nobody, "test").await?.id;
    run(&app, id).await;
    // No task.
    tasks::run_once(OneOff::new("demo:clear"), "Ada").await?;
    app.command("schedule:run").await.assert_successful();
    // Never started.
    let id = tasks::create(settings("demo:clear", Arguments::new(), NotifyOn::EveryRun), "test")
        .await?
        .id;
    let waiting = tasks::run_now(id, "Ada").await?;
    tasks::stop_run(waiting.id, "Ada").await?;
    notifications.assert_nothing_sent();

    Ok(())
}

async fn leaves_out_a_slack_address_that_cannot_be_read(app: Application) -> laravel::Result<()> {
    let id = tasks::create(settings("demo:clear", Arguments::new(), NotifyOn::EveryRun), "test")
        .await?
        .id;
    db::query!("UPDATE fobwatch_tasks SET slack_webhook = 'broken' WHERE id = {id}")
        .update()
        .await?;
    let notifications = notification::fake();
    run(&app, id).await;
    let sent = notifications.sent::<RunReport>();
    assert!(sent[0].mail().is_some() && sent[0].message::<Slack>().is_none());

    Ok(())
}

async fn leaves_the_result_alone_if_a_message_fails(app: Application) -> laravel::Result<()> {
    let id = tasks::create(settings("demo:clear", Arguments::new(), NotifyOn::EveryRun), "test")
        .await?
        .id;
    // Something else than Fobwatch wrote this.
    db::query!("UPDATE fobwatch_tasks SET email = 'nobody' WHERE id = {id}")
        .update()
        .await?;
    run(&app, id).await;
    assert_eq!(
        fobwatch::models::Run::query().sole().await?.status,
        RunStatus::Succeeded
    );

    Ok(())
}

async fn shows_the_end_of_a_long_output(app: Application) -> laravel::Result<()> {
    let id = tasks::create(settings("demo:long", Arguments::new(), NotifyOn::EveryRun), "test")
        .await?
        .id;
    let notifications = notification::fake();
    run(&app, id).await;
    let sent = notifications.sent::<RunReport>();
    let text = sent[0].mail().unwrap().text().unwrap().to_owned();
    assert!(text.contains("(only the end)") && text.contains("line 9000") && !text.contains("line 1000\n"));
    assert!((40_000..60_000).contains(&text.len()), "{}", text.len());

    Ok(())
}
