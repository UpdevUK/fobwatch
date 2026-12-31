use std::time::Duration;

use laravel::db;
use laravel::time::Timestamp;

use super::child::Ending;
use crate::models::Run;
use crate::models::RunStatus::{CouldNotStart, Lost, Running, Skipped, Waiting};

/// The process that runs commands.
#[derive(Debug, Clone)]
pub(crate) struct Worker {
    /// Different for each process.
    pub(crate) owner: String,
    pub(crate) server: String,
}

/// Proves that this process may write the result of a run. Each attempt to start one has its own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Claim(String);

/// What became of the attempt to start a run.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Claimed {
    Ours(Claim),
    /// Another process was faster, or the run was stopped or deleted.
    Gone,
    /// An earlier run of the task is still active, and the task doesn't allow two.
    Overlaps,
}

/// A run with its result.
#[derive(Debug)]
pub(super) struct Finished {
    pub(super) run: Run,
    /// When others took it for lost, if they did.
    pub(super) lost_at: Option<Timestamp>,
}

/// Tries to turn a waiting run into one that this process runs.
///
/// `active_key` is set for a task that doesn't allow two runs at a time. The database refuses the same key twice.
pub(crate) async fn claim(run_id: i64, worker: &Worker, active_key: Option<&str>) -> laravel::Result<Claimed> {
    let claim = laravel::str::uuid7().to_string();
    let now = laravel::now().timestamp();
    let (owner, server) = (&worker.owner, &worker.server);
    let (waiting, running) = (Waiting, Running);
    let changed = db::query!(
        "UPDATE fobwatch_runs
         SET status = {running}, owner = {owner}, claim = {claim}, server = {server}, active_key = {active_key},
             beats = 1, started_at = {now}, updated_at = {now}
         WHERE id = {run_id} AND status = {waiting}"
    )
    .update()
    .await;

    match changed {
        Ok(0) => {
            // The framework repeats a write whose answer got lost. Then the first one has done it.
            let holder = db::query!("SELECT claim FROM fobwatch_runs WHERE id = {run_id}")
                .scalar::<Option<String>>()
                .await?;
            if holder.flatten().as_deref() == Some(&claim) {
                Ok(Claimed::Ours(Claim(claim)))
            } else {
                Ok(Claimed::Gone)
            }
        }
        Ok(_) => Ok(Claimed::Ours(Claim(claim))),
        Err(error) if db::is_unique_violation(&error) => Ok(Claimed::Overlaps),
        Err(error) => Err(error),
    }
}

pub(super) async fn save_output(run_id: i64, output: &str, truncated: bool) -> laravel::Result<()> {
    let changed =
        db::query!("UPDATE fobwatch_run_output SET output = {output}, truncated = {truncated} WHERE run_id = {run_id}")
            .update()
            .await?;
    if changed == 0 {
        let added = db::query!(
            "INSERT INTO fobwatch_run_output (run_id, output, truncated)
             SELECT id, {output}, {truncated} FROM fobwatch_runs WHERE id = {run_id}"
        )
        .insert()
        .await;
        // MySQL doesn't count a row that already had this text.
        if let Err(error) = added
            && !db::is_unique_violation(&error)
        {
            return Err(error);
        }
    }

    Ok(())
}

/// Saves the result, and returns the run with it. None if the run is gone or belongs to somebody else.
///
/// A run that others took for lost gets its result as well: this process knows better. The arguments are dropped, because
/// nobody needs them any more and they may hold secrets. A command that couldn't start has no start and no duration.
pub(super) async fn finish(
    run: &Run,
    claim: &Claim,
    ending: &Ending,
    duration: Duration,
    output: &str,
    truncated: bool,
) -> laravel::Result<Option<Finished>> {
    let save = async || {
        if output.is_empty() {
            return Ok(());
        }
        save_output(run.id, output, truncated).await
    };
    // The result has to get through even if the output doesn't, for example because the disk is almost full. Until then,
    // the task may not be able to run again.
    let saved = save().await;

    let (id, claim) = (run.id, &claim.0);
    let (running, lost) = (Running, Lost);
    let now = laravel::now().timestamp();
    let Ending {
        status,
        reason,
        exit_code,
    } = ending;
    let never_started = *status == CouldNotStart;
    let duration = i64::try_from(duration.as_millis()).ok().filter(|_| !never_started);
    let mut lost_at = None;
    for from in [running, lost] {
        if from == lost {
            // The time of the result takes its place.
            let ended: Vec<Option<Timestamp>> = db::query!(
                "SELECT finished_at FROM fobwatch_runs WHERE id = {id} AND claim = {claim} AND status = {lost}"
            )
            .select_as()
            .await?;
            lost_at = ended.first().map(|ended| ended.unwrap_or(now));
        }
        let changed = db::query!(
            "UPDATE fobwatch_runs
             SET status = {status}, reason = {reason}, exit_code = {exit_code}, duration_ms = {duration},
                 started_at = CASE WHEN {never_started} THEN NULL ELSE started_at END,
                 finished_at = {now}, updated_at = {now}, active_key = NULL, arguments = NULL
             WHERE id = {id} AND claim = {claim} AND status = {from}"
        )
        .update()
        .await?;
        if changed > 0 {
            break;
        }
    }
    // The database took the result, so it may take the output now.
    if saved.is_err()
        && let Err(error) = save().await
    {
        laravel::report(error);
    }

    // Also after a repeated write, which changes nothing.
    Ok(Run::find(id)
        .await?
        .filter(|run| run.claim.as_ref() == Some(claim) && !run.status.is_active())
        .map(|run| Finished { run, lost_at }))
}

/// Shows that this process still looks after a run. Also after one that others took for lost, so that nobody is told so
/// again.
///
/// One at a time and by its number: MySQL locks every row that it has to look at, and the results of other processes
/// would run into those locks.
pub(crate) async fn beat(run_id: i64, worker: &Worker) -> laravel::Result<()> {
    let owner = &worker.owner;
    let (running, lost) = (Running, Lost);
    db::query!(
        "UPDATE fobwatch_runs SET beats = beats + 1
         WHERE id = {run_id} AND owner = {owner} AND status IN ({running}, {lost})"
    )
    .update()
    .await?;

    Ok(())
}

/// Ends a run that nobody has started. None if somebody has, or if it is gone.
pub(crate) async fn skip(run_id: i64, reason: &str) -> laravel::Result<Option<Run>> {
    let now = laravel::now().timestamp();
    let (skipped, waiting) = (Skipped, Waiting);
    let changed = db::query!(
        "UPDATE fobwatch_runs
         SET status = {skipped}, reason = {reason}, finished_at = {now}, updated_at = {now}, arguments = NULL
         WHERE id = {run_id} AND status = {waiting}"
    )
    .update()
    .await?;

    if changed == 0 {
        Ok(None)
    } else {
        Run::find(run_id).await
    }
}

/// Gives up on a run whose process has been silent since `beats`. None if there was a sign of life after all.
///
/// The task may run again from now on, although the command may still be running somewhere.
pub(crate) async fn lose(run_id: i64, beats: i64) -> laravel::Result<Option<Run>> {
    let now = laravel::now().timestamp();
    let (lost, running) = (Lost, Running);
    let reason = "The server that ran it stopped answering. The command may still be running there.";
    let changed = db::query!(
        "UPDATE fobwatch_runs
         SET status = {lost}, reason = {reason}, finished_at = {now}, updated_at = {now}, active_key = NULL,
             arguments = NULL
         WHERE id = {run_id} AND status = {running} AND beats = {beats}"
    )
    .update()
    .await?;

    if changed == 0 {
        Ok(None)
    } else {
        Run::find(run_id).await
    }
}
