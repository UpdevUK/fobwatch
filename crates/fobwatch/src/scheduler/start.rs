use laravel::time::Timestamp;

use super::{Active, Shift};
use crate::models::{Run, RunKind, RunStatus, Task};
use crate::runner::record::{self, Claimed, Worker};
use crate::runner::{self, Orders};
use crate::tasks;

/// How long a planned run waits for a free slot. Much later, it would do more harm than good.
const PLANNED_MINUTES: i64 = 60;

/// How long a run waits that somebody asked for. Nobody expects it to start hours later.
const ASKED_MINUTES: i64 = 10;

/// Starts as many waiting runs as this server has room for, the oldest first.
///
/// Nobody owns a waiting run. If the server that added it goes away, another one starts it.
pub(super) async fn waiting(shift: &mut Shift, limit: usize) -> laravel::Result<()> {
    let mut runs = Run::query().filter(Run::status.eq(RunStatus::Waiting)).get().await?;
    if runs.is_empty() {
        return Ok(());
    }
    runs.sort_by_key(|run| (waits_since(run), run.id));

    // Other processes on this server may still have commands. Two of them can count at the same moment, so the limit can
    // be exceeded for a while.
    let running = Run::query()
        .filter(Run::status.eq(RunStatus::Running))
        .filter(Run::server.eq(&shift.worker.server))
        .count()
        .await?;
    let mut free = limit.saturating_sub(usize::try_from(running).unwrap_or(usize::MAX));

    let mut failed = None;
    for run in runs {
        let elsewhere = !run.server_key.is_empty() && run.server_key != shift.worker.server;
        let result = if let Some(reason) = expired(&run) {
            skip(shift, &run, &reason).await
        } else if elsewhere || free == 0 {
            Ok(())
        } else {
            start(shift, run).await.map(|started| {
                if let Some(started) = started {
                    shift.active.push(started);
                    free -= 1;
                }
            })
        };
        // The others can still start.
        if let Err(error) = result
            && let Some(error) = failed.replace(error)
        {
            laravel::report(error);
        }
    }

    failed.map_or(Ok(()), Err)
}

/// Starts a run, unless something has changed since it was added.
async fn start(shift: &Shift, run: Run) -> laravel::Result<Option<Active>> {
    let worker = &shift.worker;
    let mut active_key = None;
    if let Some(task_id) = run.task_id {
        // Deleted in the meantime, and its runs with it.
        let Some(task) = Task::find(task_id).await? else {
            return Ok(None);
        };
        if run.kind == RunKind::Scheduled && !task.enabled {
            skip(shift, &run, "The task was switched off before it started.").await?;
            return Ok(None);
        }
        if run.kind == RunKind::Scheduled && tasks::current_pause().await?.is_some() {
            skip(shift, &run, "All tasks were paused before it started.").await?;
            return Ok(None);
        }
        if task.prevent_overlap {
            if is_running(&task, worker).await? {
                skip(shift, &run, OVERLAPS).await?;
                return Ok(None);
            }
            active_key = Some(if task.every_server {
                format!("{task_id}@{}", worker.server)
            } else {
                task_id.to_string()
            });
        }
    }

    match record::claim(run.id, worker, active_key.as_deref()).await? {
        Claimed::Ours(claim) => {
            let (run_id, task_id) = (run.id, run.task_id);
            let (orders, receiver) = Orders::new();
            shift.signals.reach(&orders);
            // In a task of its own, so that a slow query of one doesn't keep the others from starting.
            let handle = laravel::task::spawn(runner::run(run, claim, receiver, shift.mode.real));

            Ok(Some(Active {
                run_id,
                task_id,
                orders,
                handle,
            }))
        }
        Claimed::Gone => Ok(None),
        Claimed::Overlaps => {
            skip(shift, &run, OVERLAPS).await?;
            Ok(None)
        }
    }
}

const OVERLAPS: &str = "An earlier run was still active.";

/// Also finds runs that started before the task was told not to overlap. They have no key.
async fn is_running(task: &Task, worker: &Worker) -> laravel::Result<bool> {
    let mut running = Run::query()
        .filter(Run::task_id.eq(task.id))
        .filter(Run::status.eq(RunStatus::Running));
    if task.every_server {
        running = running.filter(Run::server.eq(&worker.server));
    }

    running.exists().await
}

async fn skip(shift: &Shift, run: &Run, reason: &str) -> laravel::Result<()> {
    if let Some(run) = record::skip(run.id, reason).await? {
        shift.aftermath.of(run);
    }

    Ok(())
}

fn waits_since(run: &Run) -> Timestamp {
    run.due_at.unwrap_or(run.created_at)
}

/// Why it is too late to start the run, if it is.
fn expired(run: &Run) -> Option<String> {
    let minutes = match run.kind {
        RunKind::Scheduled => PLANNED_MINUTES,
        RunKind::Manual | RunKind::OneOff => ASKED_MINUTES,
    };
    let waited = laravel::now().timestamp().as_second() - waits_since(run).as_second();

    (waited > minutes * 60).then(|| format!("It couldn't start within {minutes} minutes."))
}
