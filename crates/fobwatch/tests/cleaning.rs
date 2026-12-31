//! Deleting old runs.
#![allow(clippy::unwrap_used, clippy::panic, reason = "a failed unwrap fails the test")]
#![cfg(unix)]

mod support;

use fobwatch::models::{Run, RunOutput, Server, Task};
use fobwatch::{FobwatchConfig, TaskSettings, Timing, tasks};
use laravel::Application;
use laravel::db;
use laravel::testing::prelude::*;
use laravel::time::{Timestamp, ToSpan};

support::on_each_database! {
    keeps_the_newest_runs
    keeps_runs_for_some_days
    keeps_everything_if_told_to
    never_deletes_what_is_active_or_new
    keeps_a_result_that_took_long
    keeps_a_lost_run_for_a_day
    keeps_a_loss_until_a_result_follows
    keeps_the_last_result_when_newer_runs_were_stopped
    keeps_the_last_result_of_each_server
    deletes_many_at_once
    deletes_old_runs_of_commands_without_a_task
    forgets_a_server_after_a_day
}

fn start() -> Timestamp {
    "2026-07-09T08:30:20Z".parse().unwrap()
}

/// A task that isn't due, with runs that ended this many hours ago. The first run has number 1.
async fn task(app: &Application, keep_runs: Option<u32>, keep_days: Option<u32>, runs: &[(&str, i64)]) -> i64 {
    app.travel_to(start());
    let settings = TaskSettings {
        keep_runs,
        keep_days,
        ..TaskSettings::new("Task", "demo:clear", Timing::cron("0 0 1 1 *"))
    };
    let id = tasks::create(settings, "test").await.unwrap().id;
    for (status, hours) in runs {
        add(Some(id), status, *hours).await;
    }

    id
}

async fn add(task_id: Option<i64>, status: &str, hours: i64) {
    let ended = start() - hours.hours();
    // No two runs of a task are due at the same moment.
    let due = ended - Run::query().count().await.unwrap().cast_signed().milliseconds();
    let lost = (status == "lost").then_some(ended);
    db::query!(
        "INSERT INTO fobwatch_runs
             (task_id, kind, command, command_line, status, due_at, finished_at, lost_at, created_at, updated_at)
         VALUES ({task_id}, 'scheduled', 'demo:clear', 'demo:clear', {status}, {due}, {ended}, {lost}, {ended}, {ended})"
    )
    .insert()
    .await
    .unwrap();
    let id = Run::query().order_by(Run::id.desc()).first().await.unwrap().unwrap().id;
    db::query!("INSERT INTO fobwatch_run_output (run_id, output, truncated) VALUES ({id}, 'text', FALSE)")
        .insert()
        .await
        .unwrap();
}

/// Runs the task once more, which cleans up. Returns the numbers of the runs that are left.
async fn left_after_a_run(app: &Application, task_id: i64) -> Vec<i64> {
    tasks::run_now(task_id, "test").await.unwrap();
    app.command("schedule:run").await.assert_successful();
    let ids: Vec<i64> = Run::query().order_by(Run::id).pluck(Run::id).await.unwrap();
    // Each of them printed something.
    assert_eq!(RunOutput::query().count().await.unwrap(), ids.len() as u64);

    ids
}

async fn keeps_the_newest_runs(app: Application) -> laravel::Result<()> {
    let mut runs = vec![("succeeded", 9), ("failed", 8), ("succeeded", 7), ("stopped", 6)];
    // They have a limit of their own.
    runs.extend((0..25).map(|_| ("skipped", 5)));
    let id = task(&app, Some(3), None, &runs).await;
    let left = left_after_a_run(&app, id).await;
    // The two newest and the new one, and 20 skipped ones.
    assert_eq!(left, [vec![3, 4], (10..=30).collect()].concat());

    Ok(())
}

async fn keeps_runs_for_some_days(app: Application) -> laravel::Result<()> {
    let id = task(
        &app,
        None,
        Some(2),
        &[("succeeded", 49), ("skipped", 49), ("succeeded", 47), ("skipped", 47)],
    )
    .await;
    assert_eq!(left_after_a_run(&app, id).await, [3, 4, 5]);

    Ok(())
}

async fn keeps_everything_if_told_to(app: Application) -> laravel::Result<()> {
    let id = task(&app, None, None, &[("succeeded", 90_000), ("failed", 5)]).await;
    assert_eq!(left_after_a_run(&app, id).await, [1, 2, 3]);

    Ok(())
}

async fn never_deletes_what_is_active_or_new(app: Application) -> laravel::Result<()> {
    let runs = [
        ("running", 200),
        ("succeeded", 200),
        ("succeeded", 2),
        ("succeeded", 0),
        ("skipped", 0),
    ];
    let id = task(&app, Some(1), Some(1), &runs).await;
    // Another server may still ask for the minute of a run that has just ended.
    assert_eq!(left_after_a_run(&app, id).await, [1, 4, 5, 6]);

    Ok(())
}

async fn keeps_a_result_that_took_long(app: Application) -> laravel::Result<()> {
    // The first one started before the others and ended after them.
    let runs = [("failed", 2), ("succeeded", 5), ("succeeded", 4), ("succeeded", 3)];
    let id = task(&app, Some(3), None, &runs).await;
    assert_eq!(left_after_a_run(&app, id).await, [1, 4, 5]);

    Ok(())
}

async fn keeps_a_lost_run_for_a_day(app: Application) -> laravel::Result<()> {
    // Its server may still have the command, and come back with the result.
    let runs = [("lost", 25), ("lost", 23), ("succeeded", 5), ("succeeded", 4)];
    let id = task(&app, Some(1), None, &runs).await;
    assert_eq!(left_after_a_run(&app, id).await, [2, 5]);

    Ok(())
}

async fn keeps_a_loss_until_a_result_follows(app: Application) -> laravel::Result<()> {
    for every_server in [false, true] {
        let runs = [("stopped", 50), ("succeeded", 40), ("stopped", 30), ("stopped", 4)];
        let id = task(&app, Some(1), None, &runs).await;
        let ids = Run::query()
            .filter(Run::task_id.eq(id))
            .order_by(Run::id)
            .pluck(Run::id)
            .await?;
        // The first and the third one were lost before somebody stopped them.
        let (first, third) = (ids[0], ids[2]);
        db::query!("UPDATE fobwatch_tasks SET every_server = {every_server} WHERE id = {id}")
            .update()
            .await?;
        db::query!(
            "UPDATE fobwatch_runs
             SET server = 'one', lost_at = CASE WHEN id IN ({first}, {third}) THEN finished_at END
             WHERE task_id = {id}"
        )
        .update()
        .await?;
        let run = tasks::run_now(id, "test").await?;
        tasks::stop_run(run.id, "test").await?;
        let left: Vec<i64> = Run::query()
            .filter(Run::task_id.eq(id))
            .order_by(Run::id)
            .pluck(Run::id)
            .await?;
        assert_eq!(left, [ids[1], third, run.id], "{every_server}");
    }

    Ok(())
}

async fn keeps_the_last_result_when_newer_runs_were_stopped(app: Application) -> laravel::Result<()> {
    let id = task(&app, Some(1), None, &[("succeeded", 6), ("failed", 5), ("stopped", 4)]).await;
    let run = tasks::run_now(id, "test").await?;
    let task = Task::find_or_fail(id).await?;
    // It ends without a command, as if somebody stopped it while it waited.
    tasks::stop_run(run.id, "test").await?;
    let left: Vec<i64> = Run::query().order_by(Run::id).pluck(Run::id).await?;
    assert_eq!((task.keep_runs, left), (Some(1), vec![2, 4]));

    Ok(())
}

async fn keeps_the_last_result_of_each_server(app: Application) -> laravel::Result<()> {
    // On the first server, the run that started first ended last.
    let id = task(
        &app,
        Some(1),
        None,
        &[("failed", 2), ("succeeded", 3), ("failed", 4), ("succeeded", 5)],
    )
    .await;
    db::query!("UPDATE fobwatch_tasks SET every_server = TRUE")
        .update()
        .await?;
    db::query!("UPDATE fobwatch_runs SET server = CASE WHEN id < 3 THEN 'one' ELSE 'two' END")
        .update()
        .await?;
    assert_eq!(left_after_a_run(&app, id).await, [1, 3, 5]);

    Ok(())
}

async fn deletes_many_at_once(app: Application) -> laravel::Result<()> {
    let id = task(&app, Some(1), None, &[]).await;
    let old = start() - 5.hours();
    let rows: Vec<i64> = (0..1200).collect();
    for part in rows.chunks(400) {
        let runs: Vec<(i64, String)> = part.iter().map(|_| (id, "demo:clear".to_owned())).collect();
        db::transaction(async |_| {
            for (id, command) in &runs {
                db::query!(
                    "INSERT INTO fobwatch_runs (task_id, kind, command, command_line, status, finished_at, created_at, updated_at)
                     VALUES ({id}, 'manual', {command}, {command}, 'succeeded', {old}, {old}, {old})"
                )
                .insert()
                .await?;
            }
            Ok(())
        })
        .await?;
    }
    assert_eq!(left_after_a_run(&app, id).await, [1201]);

    Ok(())
}

async fn deletes_old_runs_of_commands_without_a_task(app: Application) -> laravel::Result<()> {
    app.travel_to(start());
    for (status, days) in [("succeeded", 91), ("succeeded", 89), ("running", 91)] {
        add(None, status, days * 24).await;
    }
    app.command("schedule:run").await.assert_successful();
    let left: Vec<i64> = Run::query().order_by(Run::id).pluck(Run::id).await?;
    assert_eq!(left, [2, 3]);

    Ok(())
}

#[tokio::test]
async fn keeps_runs_of_commands_without_a_task_for_ever() -> laravel::Result<()> {
    let app = support::configure(support::sqlite())
        .with_config(|config, _| config.section_mut::<FobwatchConfig>().keep_one_off_days = 0)
        .create();
    app.command("migrate").await.assert_successful();
    app.scope(async || {
        app.travel_to(start());
        add(None, "succeeded", 5000 * 24).await;
        app.command("schedule:run").await.assert_successful();
        assert_eq!(Run::query().count().await.unwrap(), 1);
    })
    .await;

    Ok(())
}

async fn forgets_a_server_after_a_day(app: Application) -> laravel::Result<()> {
    app.travel_to(start());
    for (name, hours) in [("gone", 25), ("away", 23)] {
        let seen = start() - hours.hours();
        db::query!("INSERT INTO fobwatch_servers (name, last_seen_at) VALUES ({name}, {seen})")
            .insert()
            .await?;
    }
    app.command("schedule:run").await.assert_successful();
    let names: Vec<String> = Server::query().order_by(Server::id).pluck(Server::name).await?;
    // The second one is this machine.
    assert_eq!((names.len(), names[0].as_str()), (2, "away"));

    Ok(())
}
