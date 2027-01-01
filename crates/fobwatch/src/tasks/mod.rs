//! Creates and changes tasks from code, runs them, and pauses them.
//!
//! The pages use the same functions, so the same rules hold everywhere.
//!
//! ```no_run
//! use fobwatch::{Arguments, TaskSettings, Timing, tasks};
//!
//! # async fn example() -> laravel::Result<()> {
//! let settings = TaskSettings {
//!     arguments: Arguments::new().with("days", 7),
//!     timezone: "Europe/London".into(),
//!     email: Some("sales@example.com".into()),
//!     ..TaskSettings::new("Weekly sales report", "reports:sales", Timing::cron("0 8 * * MON"))
//! };
//! let task = tasks::create(settings, "setup").await?;
//!
//! let mut settings = task.settings()?;
//! settings.keep_runs = Some(20);
//! tasks::update(task.id, settings, "setup").await?;
//! # Ok(())
//! # }
//! ```

mod check;
mod pause;
mod run;
mod settings;

use std::hash::{DefaultHasher, Hash, Hasher};

use laravel::db;
use laravel::model::{create, update};
use laravel::str::Uuid;
use laravel::validation::{InvalidInput, ValidationError};

pub use self::pause::{current_pause, pause, resume};
pub use self::run::{OneOff, run_now, run_once, stop_run};
pub use self::settings::TaskSettings;
use crate::events::{TaskCreated, TaskDeleted, TaskDeleting, TaskDisabled, TaskEnabled, TaskSaving, TaskUpdated, tell};
use crate::models::Task;
use crate::sealed;
use crate::{Arguments, ChangedBy};

/// Checks and tidies settings without saving them.
pub(crate) async fn check(settings: TaskSettings) -> Result<TaskSettings, ValidationError> {
    check::settings(settings).await
}

/// Why a command can't run with these arguments, or no longer can, in one line.
pub(crate) fn cannot_run(command: &str, arguments: &Arguments) -> Option<String> {
    let mut problems = InvalidInput::new();
    check::command(command, arguments, &mut problems);

    Some(in_words(&problems)).filter(|words| !words.is_empty())
}

/// All messages about what was refused, one after the other. Away from its field, the message about an argument has to
/// name it.
pub(crate) fn in_words(problems: &InvalidInput) -> String {
    let messages: Vec<String> = problems
        .errors()
        .iter()
        .flat_map(|(field, messages)| {
            let argument = field.strip_prefix("arguments.");
            messages.iter().map(move |message| {
                let message = laravel::lang::get!(message.as_str());
                match argument {
                    Some(name) => format!("{name}: {message}"),
                    None => message,
                }
            })
        })
        .collect();

    messages.join(" ")
}

/// Creates a task.
///
/// # Errors
///
/// [`ValidationError::Invalid`] says for each field what is wrong with it, under the names of the fields of
/// [`TaskSettings`]; an argument is `arguments.` and its name. [`ValidationError::Failed`] holds anything else, such as
/// a database that can't be reached.
pub async fn create(settings: TaskSettings, by: impl Into<ChangedBy>) -> Result<Task, ValidationError> {
    let by = by.into();
    let settings = check::settings(settings).await?;
    let task = db::transaction(async |_| insert(laravel::str::uuid7(), &settings, &by).await)
        .await
        .map_err(refused)?;
    tell(TaskCreated::new(&task, &by).dispatch().await);

    Ok(task)
}

/// Saves a new task with settings that are checked. The caller opens the transaction and tells the application.
pub(crate) async fn insert(uuid: Uuid, settings: &TaskSettings, by: &ChangedBy) -> laravel::Result<Task> {
    let (arguments, slack) = sealed_values(settings)?;
    let timing = serde_json::to_value(&settings.timing)?;
    saving(None, settings, by).dispatch().await?;

    create!(Task {
        uuid: uuid,
        description: &settings.description,
        command: &settings.command,
        sealed_arguments: arguments,
        stored_timing: timing,
        timezone: &settings.timezone,
        enabled: settings.enabled,
        prevent_overlap: settings.prevent_overlap,
        every_server: settings.every_server,
        time_limit_minutes: check::column(settings.time_limit_minutes),
        keep_runs: check::column(settings.keep_runs),
        keep_days: check::column(settings.keep_days),
        notify_on: settings.notify_on,
        email: &settings.email,
        phone: &settings.phone,
        sealed_slack_webhook: slack,
        created_by_id: by.id(),
        created_by_name: by.name(),
        updated_by_id: by.id(),
        updated_by_name: by.name(),
    })
    .await
}

/// Replaces all settings of a task. Start from [`Task::settings`] to change only some.
///
/// # Errors
///
/// As [`create()`], and fails with a 404 if there is no such task.
pub async fn update(id: i64, settings: TaskSettings, by: impl Into<ChangedBy>) -> Result<Task, ValidationError> {
    let by = by.into();
    let settings = check::settings(settings).await?;
    let replaced = db::transaction(async |_| replace(id, &settings, &by).await)
        .await
        .map_err(refused)?;
    replaced.tell(&by).await;

    Ok(replaced.task)
}

/// The field that a page looks for if [`changed()`] refused something.
pub(crate) const CHANGED: &str = "changed";

/// As [`update()`], but refuses it if somebody has changed the task since it was read.
pub(crate) async fn update_seen(
    seen: &Task,
    settings: TaskSettings,
    by: impl Into<ChangedBy>,
) -> Result<Task, ValidationError> {
    let by = by.into();
    let settings = check::settings(settings).await?;
    let replaced = db::transaction(async |_| {
        let now = Task::query()
            .filter(Task::id.eq(seen.id))
            .lock_for_update()
            .first_or_fail()
            .await?;
        if state(&now) != state(seen) {
            return Err(changed().into());
        }

        replace(seen.id, &settings, &by).await
    })
    .await
    .map_err(refused)?;
    replaced.tell(&by).await;

    Ok(replaced.task)
}

/// Says that somebody else was quicker.
pub(crate) fn changed() -> ValidationError {
    let mut problems = InvalidInput::new();
    problems.add(
        CHANGED,
        "Somebody else has changed this task since you opened this page. Nothing of yours has been saved. If you save again, your settings replace theirs.",
    );

    ValidationError::Invalid(problems)
}

/// Stands for the settings of a task as they are saved. A page can show it, because the secrets go in encrypted.
pub(crate) fn state(task: &Task) -> String {
    let mut hasher = DefaultHasher::new();
    (
        (&task.description, &task.command, &task.sealed_arguments, &task.timezone),
        task.stored_timing.to_string(),
        (task.enabled, task.prevent_overlap, task.every_server),
        (task.time_limit_minutes, task.keep_runs, task.keep_days),
        serde_json::to_string(&task.notify_on).ok(),
        (&task.email, &task.phone, &task.sealed_slack_webhook),
    )
        .hash(&mut hasher);

    format!("{:016x}", hasher.finish())
}

/// A task that got new settings.
pub(crate) struct Replaced {
    pub(crate) task: Task,
    /// Whether it was switched on or off with them.
    switched: bool,
}

impl Replaced {
    /// Tells the application, once the change is saved.
    pub(crate) async fn tell(&self, by: &ChangedBy) {
        tell(TaskUpdated::new(&self.task, by).dispatch().await);
        if self.switched {
            tell_switched(&self.task, by).await;
        }
    }
}

/// Saves settings that are checked over the ones of a task. The caller opens the transaction and tells the application.
pub(crate) async fn replace(id: i64, settings: &TaskSettings, by: &ChangedBy) -> laravel::Result<Replaced> {
    let (arguments, slack) = sealed_values(settings)?;
    let timing = serde_json::to_value(&settings.timing)?;
    let mut task = Task::find_or_fail(id).await?;
    let switched = task.enabled != settings.enabled;
    saving(Some(id), settings, by).dispatch().await?;
    update!(task {
        description: &settings.description,
        command: &settings.command,
        sealed_arguments: arguments,
        stored_timing: timing,
        timezone: &settings.timezone,
        enabled: settings.enabled,
        prevent_overlap: settings.prevent_overlap,
        every_server: settings.every_server,
        time_limit_minutes: check::column(settings.time_limit_minutes),
        keep_runs: check::column(settings.keep_runs),
        keep_days: check::column(settings.keep_days),
        notify_on: settings.notify_on,
        email: &settings.email,
        phone: &settings.phone,
        sealed_slack_webhook: slack,
        updated_by_id: by.id(),
        updated_by_name: by.name(),
    })
    .await?;

    Ok(Replaced { task, switched })
}

/// Deletes a task and all its runs. A run that is still active is stopped.
///
/// # Errors
///
/// Fails with a 404 if there is no such task, and if a listener of [`TaskDeleting`] or the database refuses.
pub async fn delete(id: i64, by: impl Into<ChangedBy>) -> Result<(), ValidationError> {
    let by = by.into();
    let deleted = db::transaction(async |_| {
        let task = Task::find_or_fail(id).await?;
        TaskDeleting {
            task_id: id,
            description: task.description.clone(),
            command: task.command.clone(),
            by: by.clone(),
        }
        .dispatch()
        .await?;
        let deleted = TaskDeleted::new(&task, &by);
        task.delete().await?;

        Ok(deleted)
    })
    .await
    .map_err(refused)?;
    tell(deleted.dispatch().await);

    Ok(())
}

/// Lets a task run when it is due.
///
/// # Errors
///
/// As [`update()`]. The settings are checked again, because the command may have changed since.
pub async fn enable(id: i64, by: impl Into<ChangedBy>) -> Result<Task, ValidationError> {
    let by = by.into();
    let task = Task::find_or_fail(id).await.map_err(ValidationError::Failed)?;
    let Ok(mut settings) = task.settings() else {
        let mut problems = InvalidInput::new();
        problems.add(
            "enabled",
            "Some of its settings can't be read. Edit the task to enter them again.",
        );

        return Err(ValidationError::Invalid(problems));
    };
    settings.enabled = true;
    check::settings(settings).await?;

    switch(task, true, &by).await
}

/// Keeps a task from running when it is due. A run that is active goes on.
///
/// # Errors
///
/// Fails with a 404 if there is no such task, and if a listener of [`TaskSaving`] or the database refuses.
pub async fn disable(id: i64, by: impl Into<ChangedBy>) -> Result<Task, ValidationError> {
    // Whatever is wrong with the task, it must be possible to switch it off.
    let task = Task::find_or_fail(id).await.map_err(ValidationError::Failed)?;

    switch(task, false, &by.into()).await
}

async fn switch(mut task: Task, enabled: bool, by: &ChangedBy) -> Result<Task, ValidationError> {
    if task.enabled == enabled {
        return Ok(task);
    }

    let task = db::transaction(async |_| {
        TaskSaving {
            task_id: Some(task.id),
            description: task.description.clone(),
            command: task.command.clone(),
            enabled,
            by: by.clone(),
        }
        .dispatch()
        .await?;
        update!(task {
            enabled: enabled,
            updated_by_id: by.id(),
            updated_by_name: by.name(),
        })
        .await?;

        Ok(task)
    })
    .await
    .map_err(refused)?;
    tell_switched(&task, by).await;

    Ok(task)
}

async fn tell_switched(task: &Task, by: &ChangedBy) {
    tell(if task.enabled {
        TaskEnabled::new(task, by).dispatch().await
    } else {
        TaskDisabled::new(task, by).dispatch().await
    });
}

fn saving(task_id: Option<i64>, settings: &TaskSettings, by: &ChangedBy) -> TaskSaving {
    TaskSaving {
        task_id,
        description: settings.description.clone(),
        command: settings.command.clone(),
        enabled: settings.enabled,
        by: by.clone(),
    }
}

/// The arguments and the Slack webhook URL, encrypted. None instead of nothing.
fn sealed_values(settings: &TaskSettings) -> laravel::Result<(Option<String>, Option<String>)> {
    let arguments = sealed::unless_empty(&settings.arguments)?;
    let slack = settings.slack_webhook.as_ref().map(sealed::seal).transpose()?;

    Ok((arguments, slack))
}

/// Finds the messages for the fields in what a listener returned.
pub(crate) fn refused(error: laravel::Error) -> ValidationError {
    match error.downcast_ref::<InvalidInput>() {
        Some(messages) => ValidationError::Invalid(messages.clone()),
        None => ValidationError::Failed(error),
    }
}
