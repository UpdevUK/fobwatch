use laravel::db;
use laravel::model::create;
use laravel::time::Timestamp;

use super::worker;
use crate::commands::{Arguments, Catalogue};
use crate::models::{Run, RunKind, RunStatus, Task};
use crate::runner::{self, record::Worker};
use crate::{sealed, tasks};

/// How late a run may still be added. Later than this, the row that proves that another server had it may be gone.
const LATEST_SECONDS: i64 = 5 * 60;

/// Adds a waiting run for each task that is due in this minute.
///
/// All servers try it, and the database takes each run once. Calling it again for the same minute changes nothing.
pub(super) async fn add(worker: &Worker, minute: Timestamp) -> laravel::Result<()> {
    worker::sign_in(worker).await?;
    if laravel::now().timestamp().as_second() - minute.as_second() > LATEST_SECONDS {
        tracing::warn!("The scheduler came too late to start the tasks of {minute}");
        return Ok(());
    }

    if tasks::current_pause().await?.is_some() {
        return Ok(());
    }

    let tasks = Task::query()
        .filter(Task::enabled.eq(true))
        .order_by(Task::id)
        .get()
        .await?;
    // Building the whole console is only worth it if something is due.
    let mut catalogue = None;
    for task in tasks {
        let plan = match task.timing() {
            Ok(timing) => timing.plan(&task.timezone).map_err(|error| error.to_string()),
            Err(error) => Err(format!("Its timing can't be read: {error}.")),
        };
        let (status, reason) = match plan {
            Ok(plan) if plan.due_at(minute).is_none() => continue,
            Ok(_) if waits_already(&task, worker, minute).await? => (
                RunStatus::Skipped,
                Some("The run before it was still waiting for its turn.".to_owned()),
            ),
            Ok(_) => (RunStatus::Waiting, None),
            Err(reason) => {
                // It would be the same in each minute. Once is enough.
                if reported_before(&task, &reason).await? {
                    continue;
                }
                (RunStatus::CouldNotStart, Some(reason))
            }
        };
        let catalogue = catalogue.get_or_insert_with(Catalogue::current);
        let line = command_line(catalogue, &task);
        let added = add_run(&task, worker, minute, line, status, reason).await?;
        if let Some(run) = added.filter(|run| !run.status.is_active()) {
            runner::tell_finished(&run).await;
        }
    }

    Ok(())
}

/// Returns None if another server was faster.
async fn add_run(
    task: &Task,
    worker: &Worker,
    minute: Timestamp,
    command_line: String,
    status: RunStatus,
    reason: Option<String>,
) -> laravel::Result<Option<Run>> {
    let over = (!status.is_active()).then(|| laravel::now().timestamp());
    // The refused row ends a transaction on PostgreSQL. It has to be this one, and not one around it.
    let added = db::transaction(async |_| {
        create!(Run {
            task_id: task.id,
            kind: RunKind::Scheduled,
            command: &task.command,
            sealed_arguments: task.sealed_arguments.clone().filter(|_| status.is_active()),
            command_line: command_line,
            time_limit_minutes: task.time_limit_minutes,
            due_at: minute,
            server_key: server_key(task, worker),
            status: status,
            reason: reason,
            finished_at: over,
        })
        .await
    })
    .await;

    match added {
        Ok(run) => Ok(Some(run)),
        Err(error) if db::is_unique_violation(&error) => Ok(None),
        Err(error) => Err(error),
    }
}

/// The server that has to run it. Empty if any server can.
fn server_key<'a>(task: &Task, worker: &'a Worker) -> &'a str {
    if task.every_server { &worker.server } else { "" }
}

/// Whether an earlier planned run of the task hasn't even started. Another one would only make the queue longer.
async fn waits_already(task: &Task, worker: &Worker, minute: Timestamp) -> laravel::Result<bool> {
    Run::query()
        .filter(Run::task_id.eq(task.id))
        .filter(Run::kind.eq(RunKind::Scheduled))
        .filter(Run::status.eq(RunStatus::Waiting))
        .filter(Run::server_key.eq(server_key(task, worker)))
        .filter(Run::due_at.lt(minute))
        .exists()
        .await
}

async fn reported_before(task: &Task, reason: &str) -> laravel::Result<bool> {
    let last = Run::query()
        .filter(Run::task_id.eq(task.id))
        .order_by(Run::id.desc())
        .first()
        .await?;

    Ok(last.is_some_and(|run| run.reason.as_deref() == Some(reason)))
}

fn command_line(catalogue: &Catalogue, task: &Task) -> String {
    let arguments = match task.sealed_arguments.as_deref().map(sealed::open::<Arguments>) {
        None => Arguments::new(),
        Some(Ok(arguments)) => arguments,
        // The run itself will say so.
        Some(Err(_)) => return task.command.clone(),
    };

    catalogue.command_line(&task.command, &arguments)
}
