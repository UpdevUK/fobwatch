use std::time::Duration;

use laravel::db;

use super::child::Ending;
use crate::models::Run;
use crate::models::RunStatus::{Lost, Running, Waiting};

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
/// nobody needs them any more and they may hold secrets.
pub(super) async fn finish(
    run: &Run,
    claim: &Claim,
    ending: &Ending,
    duration: Duration,
    output: &str,
    truncated: bool,
) -> laravel::Result<Option<Run>> {
    if !output.is_empty() {
        save_output(run.id, output, truncated).await?;
    }

    let (id, claim) = (run.id, &claim.0);
    let (running, lost) = (Running, Lost);
    let now = laravel::now().timestamp();
    let duration = i64::try_from(duration.as_millis()).unwrap_or(i64::MAX);
    let Ending {
        status,
        reason,
        exit_code,
    } = ending;
    db::query!(
        "UPDATE fobwatch_runs
         SET status = {status}, reason = {reason}, exit_code = {exit_code}, duration_ms = {duration}, finished_at = {now},
             updated_at = {now}, active_key = NULL, arguments = NULL
         WHERE id = {id} AND claim = {claim} AND status IN ({running}, {lost})"
    )
    .update()
    .await?;

    // Also after a repeated write, which changes nothing.
    Ok(Run::find(id)
        .await?
        .filter(|run| run.claim.as_ref() == Some(claim) && !run.status.is_active()))
}
