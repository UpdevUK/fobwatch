//! Deletes old runs, with their output.

use laravel::db;
use laravel::time::{Timestamp, ToSpan};

use crate::FobwatchConfig;
use crate::models::RunStatus::{Running, Skipped, Waiting};
use crate::models::{Run, Task};

/// The row of a planned run proves that this minute had its run. A server whose clock is late can still ask for it, so it
/// stays this long, whatever the task says.
const PROOF_HOURS: i64 = 1;

/// How many skipped runs a task keeps. They have a limit of their own, or a long run would push out all real results
/// while others are skipped because of it.
pub(crate) const KEEP_SKIPPED: i64 = 20;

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
    let proof = now - PROOF_HOURS.hours();
    let oldest = task.keep_days.map(|days| now - (i64::from(days) * 24).hours());
    let oldest_run = match task.keep_runs {
        Some(keep) => nth_newest(task_id, i64::from(keep), false).await?,
        None => None,
    };
    let oldest_skipped = nth_newest(task_id, KEEP_SKIPPED, true).await?;
    let (waiting, running, skipped) = (Waiting, Running, Skipped);

    for _ in 0..BATCHES {
        let ids: Vec<i64> = db::query!(
            "SELECT id FROM fobwatch_runs
             WHERE task_id = {task_id} AND status NOT IN ({waiting}, {running}) AND (due_at IS NULL OR due_at < {proof})
               AND (finished_at < {oldest}
                 OR (status <> {skipped} AND id < {oldest_run})
                 OR (status = {skipped} AND id < {oldest_skipped}))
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

/// The number of the oldest run to keep if a task keeps `count`. None if it has fewer.
async fn nth_newest(task_id: i64, count: i64, are_skipped: bool) -> laravel::Result<Option<i64>> {
    let (waiting, running, skipped) = (Waiting, Running, Skipped);
    let before = count - 1;
    let ids: Vec<i64> = if are_skipped {
        db::query!(
            "SELECT id FROM fobwatch_runs WHERE task_id = {task_id} AND status = {skipped}
             ORDER BY id DESC LIMIT 1 OFFSET {before}"
        )
        .select_as()
        .await?
    } else {
        db::query!(
            "SELECT id FROM fobwatch_runs WHERE task_id = {task_id} AND status NOT IN ({waiting}, {running}, {skipped})
             ORDER BY id DESC LIMIT 1 OFFSET {before}"
        )
        .select_as()
        .await?
    };

    Ok(ids.first().copied())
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
