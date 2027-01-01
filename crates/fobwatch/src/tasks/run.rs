use laravel::db;
use laravel::model::create;
use laravel::validation::{InvalidInput, ValidationError, invalid};

use super::{check, refused};
use crate::models::RunStatus::{Running, Stopped, Waiting};
use crate::models::{Run, RunKind, Task};
use crate::{Arguments, ChangedBy, runner, sealed};

/// A command to run once, without a task.
///
/// ```no_run
/// use fobwatch::{Arguments, OneOff, tasks};
///
/// # async fn example() -> laravel::Result<()> {
/// let import = OneOff {
///     arguments: Arguments::new().with("file", "customers.csv"),
///     time_limit_minutes: None,
///     ..OneOff::new("customers:import")
/// };
/// let run = tasks::run_once(import, "Ada").await?;
/// # Ok(())
/// # }
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OneOff {
    /// The name of the command. The developer has to allow it.
    pub command: String,
    /// Its arguments.
    pub arguments: Arguments,
    /// After how many minutes it is stopped. None for no limit.
    pub time_limit_minutes: Option<u32>,
}

impl OneOff {
    /// A command without arguments. It is stopped after 60 minutes.
    #[must_use]
    pub fn new(command: impl Into<String>) -> Self {
        Self {
            command: command.into(),
            arguments: Arguments::new(),
            time_limit_minutes: Some(60),
        }
    }
}

/// Runs a task now, whether it is due or not. That also works for a task that is switched off, and during a pause.
///
/// The scheduler starts it when it next looks for runs, every `FOBWATCH_PICKUP_SECONDS`. It doesn't look in the last
/// seconds of a minute, and if all its places are taken, the run waits. A run that no scheduler has started within ten
/// minutes is skipped.
///
/// # Errors
///
/// Fails with a 404 if there is no such task. Refuses it if the command or its arguments are no longer valid, and if an
/// earlier run is still active and the task doesn't allow two.
pub async fn run_now(task_id: i64, by: impl Into<ChangedBy>) -> Result<Run, ValidationError> {
    let by = by.into();
    db::transaction(async |_| {
        let task = Task::find_or_fail(task_id).await?;
        let Ok(arguments) = task.arguments() else {
            invalid!(arguments => "Its arguments can't be read, because they were saved with a different application key. Enter them again.");
        };
        let mut problems = InvalidInput::new();
        let command_line = check::command(&task.command, &arguments, &mut problems);
        if !problems.is_empty() {
            return Err(problems.into());
        }
        let active = Run::query()
            .filter(Run::task_id.eq(task_id))
            .filter(Run::status.is_in([Waiting, Running]));
        if task.prevent_overlap && !task.every_server && active.exists().await? {
            invalid!(task => "An earlier run is still active. Wait until it ends, or stop it.");
        }

        create!(Run {
            task_id: task_id,
            kind: RunKind::Manual,
            command: &task.command,
            sealed_arguments: task.sealed_arguments,
            command_line: command_line,
            time_limit_minutes: task.time_limit_minutes,
            status: Waiting,
            requested_by_id: by.id(),
            requested_by_name: by.name(),
        })
        .await
    })
    .await
    .map_err(refused)
}

/// Runs a command once, without a task. The scheduler starts it as it does for [`run_now`].
///
/// # Errors
///
/// [`ValidationError::Invalid`] says what is wrong with each field of [`OneOff`]; an argument is `arguments.` and its name.
pub async fn run_once(one_off: OneOff, by: impl Into<ChangedBy>) -> Result<Run, ValidationError> {
    let by = by.into();
    let mut problems = InvalidInput::new();
    let command_line = check::command(&one_off.command, &one_off.arguments, &mut problems);
    check::time_limit(one_off.time_limit_minutes, &mut problems);
    if !problems.is_empty() {
        return Err(ValidationError::Invalid(problems));
    }
    let arguments = sealed::unless_empty(&one_off.arguments).map_err(ValidationError::Failed)?;

    create!(Run {
        kind: RunKind::OneOff,
        command: &one_off.command,
        sealed_arguments: arguments,
        command_line: command_line,
        time_limit_minutes: check::column(one_off.time_limit_minutes),
        status: Waiting,
        requested_by_id: by.id(),
        requested_by_name: by.name(),
    })
    .await
    .map_err(ValidationError::Failed)
}

/// Stops a run. One that still waits never starts. A command that is running is asked to end, and killed after ten
/// seconds if it doesn't. A run that is over stays as it is.
///
/// Returns the run as it is now. It takes the scheduler a moment to stop the command.
///
/// # Errors
///
/// Fails with a 404 if there is no such run, and if the database does.
pub async fn stop_run(run_id: i64, by: impl Into<ChangedBy>) -> laravel::Result<Run> {
    let by = by.into();
    let (id, name, now) = (by.id(), by.name(), laravel::now().timestamp());
    let (waiting, running, stopped) = (Waiting, Running, Stopped);

    // First as if it waited. If a scheduler starts it at this moment, one of the two finds the row changed.
    let ended = db::query!(
        "UPDATE fobwatch_runs
         SET status = {stopped}, stop_requested_at = {now}, stopped_by_id = {id}, stopped_by_name = {name},
             finished_at = {now}, updated_at = {now}, arguments = NULL
         WHERE id = {run_id} AND status = {waiting}"
    )
    .update()
    .await?;
    if ended == 0 {
        db::query!(
            "UPDATE fobwatch_runs
             SET stop_requested_at = {now}, stopped_by_id = {id}, stopped_by_name = {name}, updated_at = {now}
             WHERE id = {run_id} AND status = {running} AND stop_requested_at IS NULL"
        )
        .update()
        .await?;
    }
    let run = Run::find_or_fail(run_id).await?;
    if ended > 0 {
        runner::finished(&run).await;
    }

    Ok(run)
}
