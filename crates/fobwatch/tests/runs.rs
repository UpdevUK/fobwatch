//! Running tasks and commands because somebody asks for it, and stopping them.
#![allow(clippy::unwrap_used, clippy::panic, reason = "a failed unwrap fails the test")]
#![cfg(unix)]

mod support;

use std::time::Duration;

use fobwatch::events::RunFinished;
use fobwatch::models::{Run, RunKind, RunOutput, RunStatus, Task};
use fobwatch::{Arguments, ChangedBy, FobwatchConfig, OneOff, TaskSettings, Timing, tasks};
use laravel::Application;
use laravel::db;
use laravel::event;
use laravel::testing::prelude::*;
use laravel::validation::ValidationError;

support::on_each_database! {
    runs_a_task_now
    refuses_to_run_what_is_no_longer_valid
    refuses_a_second_run_if_they_must_not_overlap
    runs_a_command_once
    keeps_a_command_line_of_any_length
    names_every_mistake_of_a_one_off_run
    stops_a_run_that_waits
    stops_a_command
    leaves_a_run_that_is_over
    says_that_something_is_missing
}

/// A task that isn't due for months.
async fn task(command: &str, arguments: Arguments, prevent_overlap: bool) -> laravel::Result<Task> {
    let settings = TaskSettings {
        arguments,
        prevent_overlap,
        ..TaskSettings::new("Task", command, Timing::cron("0 0 1 1 *"))
    };

    Ok(tasks::create(settings, "test").await?)
}

fn mistakes<T: std::fmt::Debug>(result: Result<T, ValidationError>) -> Vec<(String, String)> {
    let Err(ValidationError::Invalid(found)) = result else {
        panic!("{result:?}");
    };

    found
        .errors()
        .iter()
        .map(|(field, messages)| (field.clone(), messages.join(" ")))
        .collect()
}

async fn runs_a_task_now(app: Application) -> laravel::Result<()> {
    app.travel_to("2026-07-09T08:30:20Z".parse::<laravel::time::Timestamp>()?);
    let arguments = Arguments::new().with("recipient", "Ada").with("api_token", "t0ps3cret");
    let task = task("demo:report", arguments, true).await?;
    // Neither keeps people from running it by hand.
    tasks::disable(task.id, "test").await?;
    tasks::pause(None, "test").await?;

    let run = tasks::run_now(task.id, ChangedBy::new("Grace").with_id(12)).await?;
    assert_eq!(
        (run.kind, run.status, run.due_at),
        (RunKind::Manual, RunStatus::Waiting, None)
    );
    assert_eq!(
        (run.requested_by_id.as_deref(), run.requested_by_name.as_deref()),
        (Some("12"), Some("Grace"))
    );
    assert!(run.command_line.contains("Ada") && !run.command_line.contains("t0ps3cret"));
    assert!(!serde_json::to_string(&run)?.contains("t0ps3cret"));

    app.command("schedule:run").await.assert_successful();
    let run = Run::find_or_fail(run.id).await?;
    assert_eq!(
        (run.status, run.task_id, run.time_limit_minutes),
        (RunStatus::Succeeded, Some(task.id), Some(60))
    );
    assert!(RunOutput::query().sole().await?.output.contains("Ada"));

    Ok(())
}

async fn refuses_to_run_what_is_no_longer_valid(_: Application) -> laravel::Result<()> {
    let id = task("demo:clear", Arguments::new(), false).await?.id;
    db::query!("UPDATE fobwatch_tasks SET command = 'demo:gone' WHERE id = {id}")
        .update()
        .await?;
    let found = mistakes(tasks::run_now(id, "test").await);
    assert_eq!(
        found,
        [(
            "command".to_owned(),
            "The application has no command called demo:gone.".to_owned()
        )]
    );

    db::query!("UPDATE fobwatch_tasks SET arguments = 'broken' WHERE id = {id}")
        .update()
        .await?;
    let found = mistakes(tasks::run_now(id, "test").await);
    assert!(
        found[0].0 == "arguments" && found[0].1.contains("a different application key"),
        "{found:?}"
    );
    assert_eq!(Run::query().count().await?, 0);

    Ok(())
}

async fn refuses_a_second_run_if_they_must_not_overlap(_: Application) -> laravel::Result<()> {
    let careful = task("demo:clear", Arguments::new(), true).await?;
    tasks::run_now(careful.id, "test").await?;
    let found = mistakes(tasks::run_now(careful.id, "test").await);
    assert!(found[0].0 == "task" && found[0].1.contains("still active"), "{found:?}");

    let careless = task("demo:clear", Arguments::new(), false).await?;
    tasks::run_now(careless.id, "test").await?;
    tasks::run_now(careless.id, "test").await?;

    Ok(())
}

async fn runs_a_command_once(app: Application) -> laravel::Result<()> {
    let one_off = OneOff {
        arguments: Arguments::new().with("recipient", "Ada"),
        time_limit_minutes: None,
        ..OneOff::new("demo:report")
    };
    let run = tasks::run_once(one_off, "Grace").await?;
    assert_eq!(
        (run.kind, run.task_id, run.time_limit_minutes),
        (RunKind::OneOff, None, None)
    );

    app.command("schedule:run").await.assert_successful();
    let run = Run::find_or_fail(run.id).await?;
    assert_eq!((run.status, run.exit_code), (RunStatus::Succeeded, Some(0)));
    assert_eq!(run.requested_by_name.as_deref(), Some("Grace"));
    assert!(RunOutput::query().sole().await?.output.contains("Ada"));

    Ok(())
}

async fn keeps_a_command_line_of_any_length(app: Application) -> laravel::Result<()> {
    // MySQL's `text` ends after 65,535 bytes.
    let long = "ä".repeat(40_000);
    let once = OneOff {
        arguments: Arguments::new().with("recipient", &long),
        ..OneOff::new("demo:report")
    };
    let run = tasks::run_once(once, "test").await?;
    app.command("schedule:run").await.assert_successful();

    let run = Run::find_or_fail(run.id).await?;
    assert_eq!(run.command_line, format!("demo:report {long}"));
    assert_eq!(run.status, RunStatus::Succeeded);

    let once = OneOff {
        arguments: Arguments::new().with("recipient", "x".repeat(200_000)),
        ..OneOff::new("demo:report")
    };
    let found = mistakes(tasks::run_once(once, "test").await);
    assert_eq!(found[0].0, "arguments.recipient");
    assert!(found[0].1.starts_with("This is too long."), "{found:?}");

    Ok(())
}

#[tokio::test]
async fn keeps_as_much_output_as_the_settings_say() -> laravel::Result<()> {
    let app = support::configure(support::sqlite())
        .with_config(|config, _| config.section_mut::<FobwatchConfig>().output_kb = 2)
        .create();
    app.command("migrate").await.assert_successful();
    app.scope(async || {
        tasks::run_once(OneOff::new("demo:long"), "test").await.unwrap();
        app.command("schedule:run").await.assert_successful();
        let kept = RunOutput::query().sole().await.unwrap();
        assert!(kept.truncated && kept.output.ends_with("line 9000\n"));
        assert!((1900..=2048).contains(&kept.output.len()), "{}", kept.output.len());
    })
    .await;

    Ok(())
}

async fn names_every_mistake_of_a_one_off_run(_: Application) -> laravel::Result<()> {
    let one_off = OneOff {
        arguments: Arguments::new().with("days", "many"),
        time_limit_minutes: Some(0),
        ..OneOff::new("demo:report")
    };
    let mut fields: Vec<_> = mistakes(tasks::run_once(one_off, "test").await)
        .into_iter()
        .map(|(field, _)| field)
        .collect();
    fields.sort();
    assert_eq!(fields, ["arguments.days", "arguments.recipient", "time_limit_minutes"]);

    let found = mistakes(tasks::run_once(OneOff::new("migrate:fresh"), "test").await);
    assert!(
        found[0].0 == "command" && found[0].1.contains("isn't allowed"),
        "{found:?}"
    );
    assert_eq!(Run::query().count().await?, 0);

    Ok(())
}

async fn stops_a_run_that_waits(app: Application) -> laravel::Result<()> {
    let run = tasks::run_once(OneOff::new("demo:clear"), "Grace").await?;
    let events = event::fake();
    let stopped = tasks::stop_run(run.id, ChangedBy::new("Ada").with_id(7)).await?;
    assert_eq!(stopped.status, RunStatus::Stopped);
    assert_eq!(
        (stopped.stopped_by_id.as_deref(), stopped.stopped_by_name.as_deref()),
        (Some("7"), Some("Ada"))
    );
    assert!(stopped.started_at.is_none() && stopped.finished_at.is_some());
    events.assert_dispatched_where::<RunFinished>(|event| event.status == RunStatus::Stopped);

    app.command("schedule:run").await.assert_successful();
    assert_eq!(Run::find_or_fail(run.id).await?.status, RunStatus::Stopped);

    Ok(())
}

async fn stops_a_command(app: Application) -> laravel::Result<()> {
    let run = tasks::run_once(OneOff::new("demo:slow"), "Grace").await?;
    let scheduler = async {
        app.command("schedule:run").await.assert_successful();
    };
    let somebody = async {
        // By then the command has printed something.
        while RunOutput::query().count().await? == 0 {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        let run = tasks::stop_run(run.id, "Ada").await?;
        assert_eq!(
            (run.status, run.stopped_by_name.as_deref()),
            (RunStatus::Running, Some("Ada"))
        );
        assert!(run.stop_requested_at.is_some());
        // Whoever asks again changes nothing.
        let run = tasks::stop_run(run.id, "Grace").await?;
        assert_eq!(run.stopped_by_name.as_deref(), Some("Ada"));

        Ok::<_, laravel::Error>(())
    };
    let ((), result) = tokio::join!(scheduler, somebody);
    result?;

    let run = Run::find_or_fail(run.id).await?;
    assert_eq!(
        (run.status, run.reason, run.exit_code),
        (RunStatus::Stopped, None, None)
    );
    assert_eq!(RunOutput::query().sole().await?.output, "ready\n");

    Ok(())
}

async fn leaves_a_run_that_is_over(app: Application) -> laravel::Result<()> {
    let run = tasks::run_once(OneOff::new("demo:clear"), "Grace").await?;
    app.command("schedule:run").await.assert_successful();
    let events = event::fake();
    let run = tasks::stop_run(run.id, "Ada").await?;
    assert_eq!((run.status, run.stopped_by_name), (RunStatus::Succeeded, None));
    events.assert_not_dispatched::<RunFinished>();

    Ok(())
}

async fn says_that_something_is_missing(_: Application) -> laravel::Result<()> {
    let Err(ValidationError::Failed(error)) = tasks::run_now(99, "test").await else {
        panic!("there is no such task");
    };
    assert_eq!(error.status(), StatusCode::NOT_FOUND);
    assert_eq!(
        tasks::stop_run(99, "test").await.unwrap_err().status(),
        StatusCode::NOT_FOUND
    );

    Ok(())
}
