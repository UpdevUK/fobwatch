//! The tables of Fobwatch on each database.
#![allow(clippy::unwrap_used, reason = "a failed unwrap fails the test")]

mod support;

use fobwatch::Timing;
use fobwatch::models::{NotifyOn, Pause, Run, RunKind, RunOutput, RunStatus, Server, Task};
use laravel::Application;
use laravel::db::{self, Json};
use laravel::testing::MakesConsoleRequests;
use laravel::time::Timestamp;
use serde_json::json;

support::on_each_database! {
    migrations_run_once
    a_new_task_has_safe_defaults
    a_damaged_value_spoils_only_its_own_task
    a_task_has_one_run_for_a_minute_and_a_server
    only_one_run_holds_an_active_key
    deleting_a_task_deletes_its_runs_and_their_output
}

fn at(text: &str) -> Timestamp {
    text.parse().unwrap()
}

/// Adds a task with as little as possible, and returns its number.
async fn add_task() -> i64 {
    let now = laravel::now().timestamp();
    let (uuid, timing, notify) = (
        laravel::str::uuid7(),
        Json(json!({"rule": {"kind": "cron"}})),
        NotifyOn::EveryRun,
    );
    db::query!(
        "INSERT INTO fobwatch_tasks (uuid, description, command, timing, timezone, notify_on, created_at, updated_at)
         VALUES ({uuid}, 'Daily report', 'reports:daily', {timing}, 'UTC', {notify}, {now}, {now})"
    )
    .insert()
    .await
    .unwrap();

    let task = Task::query().order_by(Task::id.desc()).first().await.unwrap().unwrap();
    assert_eq!(task.uuid, uuid);
    task.id
}

async fn add_run(
    task: Option<i64>,
    due_at: Option<Timestamp>,
    server: &str,
    active_key: Option<&str>,
) -> laravel::Result<i64> {
    let now = laravel::now().timestamp();
    db::query!(
        "INSERT INTO fobwatch_runs (task_id, kind, command, command_line, due_at, server_key, status, active_key, created_at, updated_at)
         VALUES ({task}, 'scheduled', 'reports:daily', 'reports:daily', {due_at}, {server}, 'waiting', {active_key}, {now}, {now})"
    )
    .insert()
    .await?;

    Ok(Run::query().order_by(Run::id.desc()).first().await?.unwrap().id)
}

async fn migrations_run_once(app: Application) -> laravel::Result<()> {
    app.command("migrate").await.assert_successful();

    assert_eq!(Task::query().count().await?, 0);
    assert_eq!(Run::query().count().await?, 0);
    assert_eq!(RunOutput::query().count().await?, 0);
    assert_eq!(Pause::query().count().await?, 0);
    assert_eq!(Server::query().count().await?, 0);

    Ok(())
}

async fn a_new_task_has_safe_defaults(_: Application) -> laravel::Result<()> {
    let id = add_task().await;
    let task = Task::find(id).await?.unwrap();

    assert!(task.enabled && !task.prevent_overlap && !task.every_server);
    assert_eq!(
        (task.time_limit_minutes, task.keep_runs, task.keep_days),
        (None, None, None)
    );
    assert!(!task.has_slack());

    Ok(())
}

async fn a_damaged_value_spoils_only_its_own_task(_: Application) -> laravel::Result<()> {
    let (damaged, healthy) = (add_task().await, add_task().await);
    let timing = Json(Timing::every_minutes(5));
    db::query!("UPDATE fobwatch_tasks SET timing = {timing} WHERE id = {healthy}")
        .update()
        .await?;
    db::query!(
        "UPDATE fobwatch_tasks SET slack_webhook = 'not encrypted', arguments = 'nor this' WHERE id = {damaged}"
    )
    .update()
    .await?;

    let tasks = Task::query().order_by(Task::id).get().await?;
    assert!(tasks[0].timing().is_err() && tasks[0].has_slack());
    assert_eq!(tasks[1].timing()?, Timing::every_minutes(5));

    Ok(())
}

async fn a_task_has_one_run_for_a_minute_and_a_server(_: Application) -> laravel::Result<()> {
    let task = add_task().await;
    let minute = Some(at("2027-01-04T08:00:00Z"));

    add_run(Some(task), minute, "", None).await?;
    let error = add_run(Some(task), minute, "", None).await.unwrap_err();
    assert!(db::is_unique_violation(&error), "{error}");

    // Another server, another minute and another task are other runs.
    add_run(Some(task), minute, "web-1", None).await?;
    add_run(Some(task), Some(at("2027-01-04T08:01:00Z")), "", None).await?;
    add_run(Some(add_task().await), minute, "", None).await?;
    // Runs that somebody asked for have no minute, and there can be any number of them.
    for task in [Some(task), Some(task), None, None] {
        add_run(task, None, "", None).await?;
    }

    let run = Run::query().first().await?.unwrap();
    assert_eq!((run.kind, run.status), (RunKind::Scheduled, RunStatus::Waiting));
    assert_eq!(run.due_at, minute);

    Ok(())
}

async fn only_one_run_holds_an_active_key(_: Application) -> laravel::Result<()> {
    let task = add_task().await;

    let first = add_run(Some(task), None, "", Some("1")).await?;
    let error = add_run(Some(task), None, "", Some("1")).await.unwrap_err();
    assert!(db::is_unique_violation(&error), "{error}");

    db::query!("UPDATE fobwatch_runs SET active_key = NULL WHERE id = {first}")
        .update()
        .await?;
    add_run(Some(task), None, "", Some("1")).await?;
    add_run(Some(task), None, "", None).await?;

    Ok(())
}

async fn deleting_a_task_deletes_its_runs_and_their_output(_: Application) -> laravel::Result<()> {
    let task = add_task().await;
    let run = add_run(Some(task), None, "", None).await?;
    let one_off = add_run(None, None, "", None).await?;
    // More than MySQL's `text` holds, with a character of four bytes.
    let output = "🕰".repeat(50_000);
    for run in [run, one_off] {
        db::query!("INSERT INTO fobwatch_run_output (run_id, output) VALUES ({run}, {output})")
            .insert()
            .await?;
    }
    assert_eq!(RunOutput::query().first().await?.unwrap().output, output);

    db::query!("DELETE FROM fobwatch_tasks WHERE id = {task}")
        .delete()
        .await?;

    assert_eq!(Run::query().pluck(Run::id).await?, [one_off]);
    assert_eq!(RunOutput::query().pluck(RunOutput::run_id).await?, [one_off]);

    Ok(())
}
