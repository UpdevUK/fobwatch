//! Starting what is due. Each test runs the framework's own `schedule:run`, and a script plays the commands.
#![allow(clippy::unwrap_used, clippy::panic, reason = "a failed unwrap fails the test")]
#![cfg(unix)]

mod support;

use std::time::Duration;

use fobwatch::events::{RunFinished, RunStarted};
use fobwatch::models::{Run, RunKind, RunOutput, RunStatus, Server, Task};
use fobwatch::{Arguments, FobwatchConfig, TaskSettings, Timing, tasks};
use laravel::Application;
use laravel::config::database::{ConnectionConfig, Endpoint};
use laravel::db;
use laravel::event::{self, Event};
use laravel::testing::prelude::*;
use laravel::time::{Timestamp, ToSpan};

support::on_each_database! {
    starts_what_is_due
    starts_each_run_once
    leaves_out_what_overlaps
    uses_a_place_that_becomes_free
    starts_runs_that_another_server_left_behind
    gives_up_on_runs_that_waited_too_long
    checks_again_before_it_starts
    says_once_that_a_timing_is_broken
    skips_a_run_while_the_last_one_waits
}

/// A Thursday in summer.
fn start() -> Timestamp {
    "2026-07-09T08:30:20Z".parse().unwrap()
}

fn clear(description: &str, timing: Timing) -> TaskSettings {
    TaskSettings::new(description, "demo:clear", timing)
}

async fn schedule_run(app: &Application) {
    app.command("schedule:run").await.assert_successful();
}

async fn runs() -> laravel::Result<Vec<Run>> {
    Run::query().order_by(Run::id).get().await
}

/// Adds a run by hand, as another server would.
async fn add(task_id: i64, status: &str, due_at: Timestamp) -> laravel::Result<()> {
    db::query!(
        "INSERT INTO fobwatch_runs (task_id, kind, command, command_line, status, due_at, server_key, created_at, updated_at)
         VALUES ({task_id}, 'scheduled', 'demo:clear', 'demo:clear', {status}, {due_at}, '', {due_at}, {due_at})"
    )
    .insert()
    .await?;

    Ok(())
}

async fn starts_what_is_due(app: Application) -> laravel::Result<()> {
    app.travel_to(start());
    let report = TaskSettings {
        arguments: Arguments::new().with("recipient", "Ada").with("api_token", "t0ps3cret"),
        // 08:30 in London.
        timezone: "Europe/London".into(),
        time_limit_minutes: Some(5),
        ..TaskSettings::new("Report", "demo:report", Timing::cron("30 9 * * *"))
    };
    let report = tasks::create(report, "test").await?;
    tasks::create(clear("Later", Timing::cron("31 * * * *")), "test").await?;
    let off = tasks::create(clear("Off", Timing::every_minutes(1)), "test").await?;
    tasks::disable(off.id, "test").await?;

    let events = event::fake();
    schedule_run(&app).await;

    let runs = runs().await?;
    assert_eq!(runs.len(), 1);
    let run = &runs[0];
    assert_eq!(
        (run.task_id, run.kind, run.status),
        (Some(report.id), RunKind::Scheduled, RunStatus::Succeeded)
    );
    assert_eq!(run.due_at, Some("2026-07-09T08:30:00Z".parse().unwrap()));
    assert_eq!((run.exit_code, run.reason.as_deref()), (Some(0), None));
    assert_eq!(run.time_limit_minutes, Some(5));
    assert!(run.command_line.starts_with("demo:report") && !run.command_line.contains("t0ps3cret"));
    let output = RunOutput::query().first().await?.unwrap();
    assert!(
        output.output.contains("Ada") && output.output.contains("t0ps3cret"),
        "{output:?}"
    );

    let servers = Server::query().get().await?;
    assert_eq!(servers.len(), 1);
    assert_eq!(run.server.as_ref(), Some(&servers[0].name));
    assert_eq!(servers[0].last_seen_at, start());
    events.assert_dispatched_times::<RunStarted>(1);
    events.assert_dispatched_where::<RunFinished>(|event| event.run_id == run.id);

    // The next minute.
    app.travel(1.minute());
    schedule_run(&app).await;
    assert_eq!(self::runs().await?.len(), 2);

    Ok(())
}

async fn starts_each_run_once(app: Application) -> laravel::Result<()> {
    app.travel_to(start());
    for number in 0..5 {
        tasks::create(clear(&format!("Task {number}"), Timing::every_minutes(1)), "test").await?;
    }

    // Four processes at the same moment, and one that comes later in the same minute.
    let run = || app.command("schedule:run");
    let (a, b, c, d) = tokio::join!(run(), run(), run(), run());
    for result in [a, b, c, d] {
        result.assert_successful();
    }
    schedule_run(&app).await;

    let runs = runs().await?;
    assert_eq!(runs.len(), 5);
    assert!(runs.iter().all(|run| run.status == RunStatus::Succeeded), "{runs:?}");

    Ok(())
}

async fn leaves_out_what_overlaps(app: Application) -> laravel::Result<()> {
    app.travel_to(start());
    let settings = |overlap| TaskSettings {
        prevent_overlap: overlap,
        ..clear("Task", Timing::every_minutes(1))
    };
    let careful = tasks::create(settings(true), "test").await?;
    let careless = tasks::create(settings(false), "test").await?;
    for task in [&careful, &careless] {
        add(task.id, "running", start() - 10.minutes()).await?;
    }

    schedule_run(&app).await;
    let result = |task: &Task| {
        Run::query()
            .filter(Run::task_id.eq(task.id))
            .filter(Run::status.ne(RunStatus::Running))
            .sole()
    };
    let skipped = result(&careful).await?;
    assert_eq!(skipped.status, RunStatus::Skipped);
    assert_eq!(skipped.reason.as_deref(), Some("An earlier run was still active."));
    assert!(skipped.started_at.is_none() && skipped.finished_at.is_some());
    assert_eq!(result(&careless).await?.status, RunStatus::Succeeded);

    Ok(())
}

async fn uses_a_place_that_becomes_free(app: Application) -> laravel::Result<()> {
    app.travel_to(start());
    // More than the ten that may run at the same time.
    for number in 0..13 {
        tasks::create(clear(&format!("Task {number}"), Timing::every_minutes(1)), "test").await?;
    }
    schedule_run(&app).await;

    let runs = runs().await?;
    assert_eq!(runs.len(), 13);
    assert!(runs.iter().all(|run| run.status == RunStatus::Succeeded), "{runs:?}");

    Ok(())
}

async fn starts_runs_that_another_server_left_behind(app: Application) -> laravel::Result<()> {
    app.travel_to(start());
    let task = tasks::create(clear("Task", Timing::cron("0 0 1 1 *")), "test").await?;
    add(task.id, "waiting", start() - 7.minutes()).await?;
    // Only this server may run it.
    add(task.id, "waiting", start() - 6.minutes()).await?;
    db::query!("UPDATE fobwatch_runs SET server_key = 'elsewhere' WHERE id = 2")
        .update()
        .await?;

    schedule_run(&app).await;
    let runs = runs().await?;
    assert_eq!(
        (runs[0].status, runs[1].status),
        (RunStatus::Succeeded, RunStatus::Waiting)
    );

    Ok(())
}

async fn gives_up_on_runs_that_waited_too_long(app: Application) -> laravel::Result<()> {
    app.travel_to(start());
    let task = tasks::create(clear("Task", Timing::cron("0 0 1 1 *")), "test").await?;
    add(task.id, "waiting", start() - 61.minutes()).await?;
    add(task.id, "waiting", start() - 62.minutes()).await?;
    db::query!("UPDATE fobwatch_runs SET server_key = 'elsewhere' WHERE id = 2")
        .update()
        .await?;
    // Somebody asked for it, so it isn't worth as long a wait.
    add(task.id, "waiting", start() - 11.minutes()).await?;
    db::query!("UPDATE fobwatch_runs SET kind = 'manual', due_at = NULL WHERE id = 3")
        .update()
        .await?;

    schedule_run(&app).await;
    for run in runs().await? {
        assert_eq!(run.status, RunStatus::Skipped);
        assert!(run.reason.unwrap().starts_with("It couldn't start within"));
    }

    Ok(())
}

async fn checks_again_before_it_starts(app: Application) -> laravel::Result<()> {
    app.travel_to(start());
    let task = tasks::create(clear("Task", Timing::every_minutes(1)), "test").await?;
    add(task.id, "waiting", start() - 1.minute()).await?;
    add(task.id, "waiting", start() - 1.minute() - 1.second()).await?;
    db::query!("UPDATE fobwatch_runs SET kind = 'manual', due_at = NULL WHERE id = 2")
        .update()
        .await?;
    tasks::disable(task.id, "test").await?;

    schedule_run(&app).await;
    let runs = runs().await?;
    assert_eq!(runs[0].status, RunStatus::Skipped);
    assert_eq!(
        runs[0].reason.as_deref(),
        Some("The task was switched off before it started.")
    );
    // Somebody may still want to run it by hand.
    assert_eq!(runs[1].status, RunStatus::Succeeded);

    Ok(())
}

async fn says_once_that_a_timing_is_broken(app: Application) -> laravel::Result<()> {
    app.travel_to(start());
    let broken = tasks::create(clear("Broken", Timing::every_minutes(1)), "test").await?;
    let id = broken.id;
    db::query!("UPDATE fobwatch_tasks SET timezone = 'Mars/Olympus' WHERE id = {id}")
        .update()
        .await?;
    tasks::create(clear("Fine", Timing::every_minutes(1)), "test").await?;

    for _ in 0..3 {
        schedule_run(&app).await;
        app.travel(1.minute());
    }
    let (broken, fine): (Vec<_>, Vec<_>) = runs().await?.into_iter().partition(|run| run.task_id == Some(id));
    assert_eq!((broken.len(), fine.len()), (1, 3));
    assert_eq!(broken[0].status, RunStatus::CouldNotStart);
    let reason = broken[0].reason.as_deref().unwrap();
    assert!(reason.contains("Mars/Olympus") && !reason.contains(".."), "{reason}");

    Ok(())
}

async fn skips_a_run_while_the_last_one_waits(app: Application) -> laravel::Result<()> {
    app.travel_to(start());
    let task = tasks::create(clear("Task", Timing::every_minutes(1)), "test").await?;
    add(task.id, "waiting", start() - 2.minutes()).await?;

    schedule_run(&app).await;
    let runs = runs().await?;
    assert_eq!(
        (runs[0].status, runs[1].status),
        (RunStatus::Succeeded, RunStatus::Skipped)
    );
    assert_eq!(
        runs[1].reason.as_deref(),
        Some("The run before it was still waiting for its turn.")
    );

    Ok(())
}

/// An application on its own server, with a database that others share.
fn server(name: &str, file: &str) -> Application {
    let name = name.to_owned();
    let app = support::configure(ConnectionConfig::new(format!("sqlite://{file}?mode=rwc")))
        .with_config(move |config, _| config.section_mut::<FobwatchConfig>().server = Some(name))
        .create();
    app.travel_to(start());

    app
}

#[tokio::test]
async fn runs_a_task_on_each_server() -> laravel::Result<()> {
    let file = new_file("two_servers");
    // Capital letters don't make another server, because MySQL ignores them.
    let (one, two) = (server("One", &file), server("two", &file));
    one.command("migrate").await.assert_successful();
    one.scope(async || {
        let everywhere = TaskSettings {
            every_server: true,
            prevent_overlap: true,
            ..clear("Everywhere", Timing::every_minutes(1))
        };
        tasks::create(everywhere, "test").await.unwrap();
        tasks::create(clear("Anywhere", Timing::every_minutes(1)), "test")
            .await
            .unwrap();
    })
    .await;

    schedule_run(&one).await;
    schedule_run(&two).await;
    one.scope(async || {
        let runs = runs().await.unwrap();
        let on = |id| -> Vec<_> {
            let runs = runs.iter().filter(|run| run.task_id == Some(id));
            runs.map(|run| run.server.as_deref().unwrap()).collect()
        };
        assert_eq!((on(1), on(2)), (vec!["one", "two"], vec!["one"]));
        assert_eq!(Server::query().count().await.unwrap(), 2);
    })
    .await;

    Ok(())
}

/// The path of a new database file.
fn new_file(name: &str) -> String {
    let file = format!("{}/{name}.sqlite", env!("CARGO_TARGET_TMPDIR"));
    for old in [file.clone(), format!("{file}-wal"), format!("{file}-shm")] {
        let _ = std::fs::remove_file(old);
    }

    file
}

#[tokio::test]
async fn reads_what_has_just_been_written() {
    // A replica that never gets the changes.
    let (writer, replica) = (new_file("writer"), new_file("replica"));
    let url = |file: &str| format!("sqlite://{file}?mode=rwc");
    let migrated = support::configure(ConnectionConfig::new(url(&replica))).create();
    migrated.command("migrate").await.assert_successful();
    let mut connection = ConnectionConfig::new(url(&writer));
    connection.read = Some(Endpoint::new(url(&replica)));
    connection.sticky = false;
    let app = support::configure(connection).create();
    app.command("migrate").await.assert_successful();
    app.travel_to(start());
    app.scope(async || {
        tasks::create(clear("Task", Timing::every_minutes(1)), "test")
            .await
            .unwrap();
    })
    .await;

    schedule_run(&app).await;
    app.scope(async || {
        let run = Run::query().use_write_connection().sole().await.unwrap();
        assert_eq!((run.status, run.reason), (RunStatus::Succeeded, None));
        // The rest of the application still reads from the replica.
        assert_eq!(Run::query().count().await.unwrap(), 0);
    })
    .await;
}

#[tokio::test]
async fn one_task_that_cannot_be_added_does_not_hold_up_the_others() {
    let app = support::configure(support::sqlite()).create();
    app.command("migrate").await.assert_successful();
    app.travel_to(start());
    app.scope(async || {
        for number in 1..=3 {
            tasks::create(clear(&format!("Task {number}"), Timing::every_minutes(1)), "test")
                .await
                .unwrap();
        }
        db::query!(
            "CREATE TRIGGER broken BEFORE INSERT ON fobwatch_runs WHEN NEW.task_id = 1
             BEGIN SELECT RAISE(ABORT, 'not this one'); END"
        )
        .statement()
        .await
        .unwrap();
        // A test sees the error. A real scheduler reports it, and tries again.
        app.command("schedule:run").await.assert_failed();
        let due: Vec<Option<i64>> = Run::query().order_by(Run::id).pluck(Run::task_id).await.unwrap();
        assert_eq!(due, [Some(2), Some(3)]);

        db::query!("DROP TRIGGER broken").statement().await.unwrap();
        schedule_run(&app).await;
        let runs = runs().await.unwrap();
        assert_eq!(runs.len(), 3);
        assert!(runs.iter().all(|run| run.status == RunStatus::Succeeded), "{runs:?}");
    })
    .await;
}

#[tokio::test]
async fn a_listener_that_panics_harms_nothing() {
    let app = support::configure(support::sqlite())
        .with_events(|events, _| {
            events.listen(async |_: Event<RunStarted>| -> laravel::Result<()> { panic!("started") });
            events.listen(async |_: Event<RunFinished>| -> laravel::Result<()> { panic!("finished") });
        })
        .create();
    app.command("migrate").await.assert_successful();
    app.travel_to(start());
    app.scope(async || {
        let task = tasks::create(clear("Task", Timing::every_minutes(1)), "test")
            .await
            .unwrap();
        // This one is too old, and gets skipped.
        add(task.id, "waiting", start() - 61.minutes()).await.unwrap();
        schedule_run(&app).await;
        let results: Vec<RunStatus> = Run::query().order_by(Run::id).pluck(Run::status).await.unwrap();
        assert_eq!(results.len(), 2);
        assert_eq!(results[0], RunStatus::Skipped);
        // The panic doesn't keep the older runs from being cleaned up either.
        app.travel(1.minute());
        schedule_run(&app).await;
        let last = Run::query().order_by(Run::id.desc()).first().await.unwrap().unwrap();
        assert_eq!(last.status, RunStatus::Succeeded);
    })
    .await;
}

#[tokio::test]
async fn a_result_outlives_a_database_that_is_away() {
    let app = support::configure(support::sqlite())
        .with_events(|events, _| {
            events.listen(async |_: Event<RunStarted>| -> laravel::Result<()> {
                db::query!("ALTER TABLE fobwatch_runs RENAME TO away")
                    .statement()
                    .await?;
                laravel::task::spawn(async {
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    db::query!("ALTER TABLE away RENAME TO fobwatch_runs")
                        .statement()
                        .await
                        .unwrap();
                });
                Ok(())
            });
        })
        .create();
    app.command("migrate").await.assert_successful();
    app.travel_to(start());
    app.scope(async || {
        tasks::create(clear("Task", Timing::every_minutes(1)), "test")
            .await
            .unwrap();
        // It may report what failed, but it doesn't give up.
        let _ = app.command("schedule:run").await;
        let run = Run::query().sole().await.unwrap();
        assert_eq!((run.status, run.exit_code), (RunStatus::Succeeded, Some(0)));
    })
    .await;
}

#[tokio::test]
async fn an_application_without_the_tables_can_test_its_own_schedule() {
    let app = support::configure(support::sqlite()).create();
    schedule_run(&app).await;
}

#[tokio::test]
async fn adds_one_task_to_the_schedule() {
    let app = support::configure(support::sqlite()).create();
    let list = app.command("schedule:list").await;
    list.assert_successful();
    assert!(list.output().contains("fobwatch"), "{}", list.output());
}
