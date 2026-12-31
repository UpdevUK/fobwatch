//! Deletes old runs, with their output.

use laravel::db;
use laravel::time::{Timestamp, ToSpan};

use crate::FobwatchConfig;
use crate::models::RunStatus::{Running, Skipped, Stopped, Waiting};
use crate::models::{Run, Task};

/// The row of a planned run proves that this minute had its run. A server whose clock is late can still ask for it, so it
/// stays this long, whatever the task says.
const PROOF_HOURS: i64 = 1;

/// How many skipped runs a task keeps. They have a limit of their own, or a long run would push out all real results
/// while others are skipped because of it.
pub(crate) const KEEP_SKIPPED: i64 = 20;

/// A lost run stays this long, whatever the task says. Its command may still be running, and its server may come back with
/// the real result.
const LOST_HOURS: i64 = 24;

/// How many runs are deleted at once, and how often in a row. The rest follows next time, because the scheduler has other
/// things to do.
const BATCH: i64 = 500;
const BATCHES: usize = 20;

/// Deletes the runs of a task that its settings don't keep. Called after each of its runs.
pub(crate) async fn after(run: &Run) -> laravel::Result<()> {
    let Some(task_id) = run.task_id else { return Ok(()) };
    let Some(task) = Task::find(task_id).await? else {
        return Ok(());
    };

    let now = laravel::now().timestamp();
    let (proof, long_lost) = (now - PROOF_HOURS.hours(), now - LOST_HOURS.hours());
    let oldest = task.keep_days.map(|days| now - (i64::from(days) * 24).hours());
    // The newest are those that ended last. A run that took long may have started before all others, and its result is the
    // news.
    let (kept, kept_id) = match task.keep_runs {
        Some(keep) => nth_newest(task_id, i64::from(keep), false).await?.unzip(),
        None => (None, None),
    };
    let (kept_skipped, kept_skipped_id) = nth_newest(task_id, KEEP_SKIPPED, true).await?.unzip();
    let (waiting, running, skipped, stopped) = (Waiting, Running, Skipped, Stopped);
    // A later run is compared with the last result, to tell people that the task works again.
    let mut never: Vec<i64> = if task.every_server {
        db::query!(
            "SELECT id FROM (
               SELECT id, ROW_NUMBER() OVER (PARTITION BY server ORDER BY finished_at DESC, id DESC) AS place
               FROM fobwatch_runs
               WHERE task_id = {task_id} AND status NOT IN ({waiting}, {running}, {skipped}, {stopped})
             ) AS results
             WHERE place = 1"
        )
        .select_as()
        .await?
    } else {
        db::query!(
            "SELECT id FROM fobwatch_runs
             WHERE task_id = {task_id} AND status NOT IN ({waiting}, {running}, {skipped}, {stopped})
             ORDER BY finished_at DESC, id DESC LIMIT 1"
        )
        .select_as()
        .await?
    };
    // The same for a loss that no result has followed. The lost run may have ended as stopped.
    let every_server = task.every_server;
    let losses: Vec<i64> = db::query!(
        "SELECT lost.id FROM fobwatch_runs AS lost
         WHERE lost.task_id = {task_id} AND lost.lost_at IS NOT NULL
           AND NOT EXISTS (
             SELECT 1 FROM fobwatch_runs AS result
             WHERE result.task_id = {task_id} AND result.status NOT IN ({waiting}, {running}, {skipped}, {stopped})
               AND result.finished_at > lost.lost_at AND (result.server = lost.server OR NOT {every_server}))"
    )
    .select_as()
    .await?;
    never.extend(losses);
    never.push(run.id);

    for _ in 0..BATCHES {
        let ids: Vec<i64> = db::query!(
            "SELECT id FROM fobwatch_runs
             WHERE task_id = {task_id} AND status NOT IN ({waiting}, {running}) AND (due_at IS NULL OR due_at < {proof})
               AND id NOT IN ({...never}) AND (lost_at IS NULL OR lost_at < {long_lost})
               AND (finished_at < {oldest}
                 OR (status <> {skipped} AND (finished_at < {kept} OR (finished_at = {kept} AND id < {kept_id})))
                 OR (status = {skipped}
                   AND (finished_at < {kept_skipped} OR (finished_at = {kept_skipped} AND id < {kept_skipped_id}))))
             ORDER BY id LIMIT {BATCH}"
        )
        .select_as()
        .await?;
        if !delete(&ids).await? {
            break;
        }
    }

    Ok(())
}

/// Deletes old runs of commands without a task.
pub(crate) async fn one_off_runs() -> laravel::Result<()> {
    let days = laravel::config().section::<FobwatchConfig>().keep_one_off_days;
    if days == 0 {
        return Ok(());
    }

    let oldest: Timestamp = laravel::now().timestamp() - (i64::from(days) * 24).hours();
    let (waiting, running) = (Waiting, Running);
    for _ in 0..BATCHES {
        let ids: Vec<i64> = db::query!(
            "SELECT id FROM fobwatch_runs
             WHERE task_id IS NULL AND status NOT IN ({waiting}, {running}) AND finished_at < {oldest}
             ORDER BY id LIMIT {BATCH}"
        )
        .select_as()
        .await?;
        if !delete(&ids).await? {
            break;
        }
    }

    Ok(())
}

/// When the oldest run ended that is kept if a task keeps `count`, and its number. None if it has fewer.
async fn nth_newest(task_id: i64, count: i64, are_skipped: bool) -> laravel::Result<Option<(Timestamp, i64)>> {
    let (waiting, running, skipped) = (Waiting, Running, Skipped);
    let before = count - 1;
    let runs: Vec<(Timestamp, i64)> = if are_skipped {
        db::query!(
            "SELECT finished_at, id FROM fobwatch_runs WHERE task_id = {task_id} AND status = {skipped}
             ORDER BY finished_at DESC, id DESC LIMIT 1 OFFSET {before}"
        )
        .select_as()
        .await?
    } else {
        db::query!(
            "SELECT finished_at, id FROM fobwatch_runs
             WHERE task_id = {task_id} AND status NOT IN ({waiting}, {running}, {skipped})
             ORDER BY finished_at DESC, id DESC LIMIT 1 OFFSET {before}"
        )
        .select_as()
        .await?
    };

    Ok(runs.first().copied())
}

/// Returns whether there may be more. The rows go by their numbers, because MySQL locks all rows that a condition has to
/// look at.
async fn delete(ids: &[i64]) -> laravel::Result<bool> {
    if ids.is_empty() {
        return Ok(false);
    }
    db::query!("DELETE FROM fobwatch_runs WHERE id IN ({...ids})")
        .delete()
        .await?;

    Ok(ids.len() as i64 == BATCH)
}
