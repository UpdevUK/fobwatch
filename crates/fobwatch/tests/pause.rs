//! Pausing all tasks, and resuming them.
#![allow(clippy::unwrap_used, clippy::panic, reason = "a failed unwrap fails the test")]
#![cfg(unix)]

mod support;

use fobwatch::events::{TasksPaused, TasksResumed};
use fobwatch::models::{Pause, Run, RunStatus, Task};
use fobwatch::{ChangedBy, TaskSettings, Timing, tasks};
use laravel::Application;
use laravel::event;
use laravel::testing::prelude::*;
use laravel::time::{Timestamp, ToSpan};
use laravel::validation::ValidationError;

support::on_each_database! {
    pauses_until_somebody_resumes
    pauses_until_a_time
    changes_the_end_of_a_pause
    refuses_a_time_that_has_passed
    pauses_from_the_command_line
    stops_a_run_that_waits
}

fn start() -> Timestamp {
    "2026-07-09T08:30:20Z".parse().unwrap()
}

async fn every_minute(app: &Application) -> laravel::Result<Task> {
    app.travel_to(start());
    let settings = TaskSettings::new("Task", "demo:clear", Timing::every_minutes(1));

    Ok(tasks::create(settings, "test").await?)
}

/// Runs the scheduler, and returns how many runs there are now.
async fn after_a_minute(app: &Application) -> laravel::Result<u64> {
    app.travel(1.minute());
    app.command("schedule:run").await.assert_successful();

    Run::query().count().await
}

async fn pauses_until_somebody_resumes(app: Application) -> laravel::Result<()> {
    let task = every_minute(&app).await?;
    let events = event::fake();
    let by = ChangedBy::new("Grace Hopper").with_id(12);
    assert!(tasks::current_pause().await?.is_none());
    let pause = tasks::pause(None, &by).await?;
    assert_eq!((pause.paused_at, pause.until), (start(), None));
    assert_eq!(
        (pause.paused_by_id.as_deref(), pause.paused_by_name.as_deref()),
        (Some("12"), Some("Grace Hopper"))
    );
    events.assert_dispatched_where::<TasksPaused>(|event| event.until.is_none() && event.by == by);

    assert_eq!(after_a_minute(&app).await?, 0);
    app.travel(365.days());
    assert_eq!(after_a_minute(&app).await?, 0);
    // Its own switch is as it was.
    assert!(Task::find_or_fail(task.id).await?.enabled);

    assert!(tasks::resume("Ada").await?);
    assert!(!tasks::resume("Ada").await?);
    events.assert_dispatched_times::<TasksResumed>(1);
    assert_eq!(after_a_minute(&app).await?, 1);
    let pause = Pause::query().sole().await?;
    assert_eq!(pause.resumed_by_name.as_deref(), Some("Ada"));
    assert!(pause.resumed_at.is_some());

    Ok(())
}

async fn pauses_until_a_time(app: Application) -> laravel::Result<()> {
    every_minute(&app).await?;
    // 08:33:00. The run of that minute is the first one again.
    tasks::pause(Some("2026-07-09T08:33:00Z".parse()?), "test").await?;
    assert_eq!(after_a_minute(&app).await?, 0);
    assert_eq!(after_a_minute(&app).await?, 0);
    assert_eq!(after_a_minute(&app).await?, 1);
    assert!(tasks::current_pause().await?.is_none());

    Ok(())
}

async fn changes_the_end_of_a_pause(app: Application) -> laravel::Result<()> {
    app.travel_to(start());
    tasks::pause(None, "Grace").await?;
    app.travel(1.minute());
    let until = Some(start() + 2.hours());
    tasks::pause(until, "Ada").await?;

    let pause = Pause::query().sole().await?;
    assert_eq!(
        (pause.paused_at, pause.until, pause.paused_by_name.as_deref()),
        (start(), until, Some("Ada"))
    );

    Ok(())
}

async fn refuses_a_time_that_has_passed(app: Application) -> laravel::Result<()> {
    app.travel_to(start());
    for until in [start(), start() - 1.second()] {
        let Err(ValidationError::Invalid(found)) = tasks::pause(Some(until), "test").await else {
            panic!("this time has passed");
        };
        assert_eq!(found.errors().keys().collect::<Vec<_>>(), ["until"]);
    }
    // At the end of the calendar, no next run could be found.
    let far = "9999-12-01T09:00:00Z".parse::<Timestamp>()?;
    assert!(tasks::pause(Some(far), "test").await.is_err());
    assert_eq!(Pause::query().count().await?, 0);

    Ok(())
}

fn fobwatch_time(moment: Timestamp) -> String {
    moment.strftime("%-d %b %Y, %H:%M (UTC)").to_string()
}

async fn pauses_from_the_command_line(app: Application) -> laravel::Result<()> {
    app.travel_to(start());
    let run = async |line: &str| app.command(line).await;
    run("fobwatch:resume")
        .await
        .assert_successful()
        .assert_error_output_contains("aren't paused");
    run("fobwatch:pause")
        .await
        .assert_successful()
        .assert_error_output_contains("fobwatch:resume");
    run("fobwatch:pause --until '2026-07-09 12:00'")
        .await
        .assert_successful()
        .assert_error_output_contains("9 Jul 2026, 12:00 (UTC)");
    run("fobwatch:pause --until '2026-07-09 12:00 America/New_York'")
        .await
        .assert_successful()
        .assert_error_output_contains("9 Jul 2026, 16:00 (UTC)");
    run("fobwatch:pause --until '+30 minutes'")
        .await
        .assert_successful()
        .assert_error_output_contains(&fobwatch_time(start() + 30.minutes()));
    let pause = tasks::current_pause().await?.unwrap();
    assert_eq!(pause.paused_by_name.as_deref(), Some("the command line"));

    run("fobwatch:pause --until soon")
        .await
        .assert_failed()
        .assert_error_output_contains("2026-10-08 09:00");
    run("fobwatch:pause --until '2020-01-01 00:00'")
        .await
        .assert_failed()
        .assert_error_output_contains("future");
    run("fobwatch:resume").await.assert_successful();
    assert!(tasks::current_pause().await?.is_none());

    Ok(())
}

async fn stops_a_run_that_waits(app: Application) -> laravel::Result<()> {
    let id = every_minute(&app).await?.id;
    let due = start() - 1.minute();
    laravel::db::query!(
        "INSERT INTO fobwatch_runs (task_id, kind, command, command_line, status, due_at, server_key, created_at, updated_at)
         VALUES ({id}, 'scheduled', 'demo:clear', 'demo:clear', 'waiting', {due}, '', {due}, {due})"
    )
    .insert()
    .await?;
    tasks::pause(None, "test").await?;
    after_a_minute(&app).await?;
    let run = Run::query().sole().await?;
    assert_eq!(run.status, RunStatus::Skipped);
    assert_eq!(run.reason.as_deref(), Some("All tasks were paused before it started."));

    Ok(())
}
