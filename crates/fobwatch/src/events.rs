//! What Fobwatch tells the application.
//!
//! Listen to these as to any other event. All but [`TaskSaving`] and [`TaskDeleting`], which can refuse something, also
//! take listeners on the queue:
//!
//! ```
//! use fobwatch::events::TaskDeleted;
//! use laravel::event::{Event, listener};
//!
//! #[listener]
//! async fn note_deletion(event: Event<TaskDeleted>) {
//!     println!("{} deleted {}", event.by, event.description);
//! }
//! # fn main() {}
//! ```
//!
//! No event holds output, addresses or arguments, because those can be private. A listener that needs them can load the
//! [`Task`](crate::models::Task) or the [`Run`].

use laravel::event::Event;
use laravel::queue::Queueable;
use laravel::time::Timestamp;

use crate::ChangedBy;
use crate::models::{Run, RunKind, RunStatus};

/// A task is about to be created or changed.
///
/// A listener that returns an error refuses it, and nothing is saved. Use `invalid!` for a message that the page shows
/// beside the field:
///
/// ```
/// use fobwatch::events::TaskSaving;
/// use laravel::event::{Event, listener};
/// use laravel::validation::invalid;
///
/// #[listener]
/// async fn keep_backups_on(event: Event<TaskSaving>) -> laravel::Result<()> {
///     if event.command == "backup:run" && !event.enabled {
///         invalid!(enabled => "The backup has to stay on.");
///     }
///
///     Ok(())
/// }
/// # fn main() {}
/// ```
#[derive(Debug, Clone, Event)]
#[event(at_dispatch)]
pub struct TaskSaving {
    /// The task's number. None for a new one.
    pub task_id: Option<i64>,
    /// The new description.
    pub description: String,
    /// The new command.
    pub command: String,
    /// Whether the task will run when it is due.
    pub enabled: bool,
    /// Who does it.
    pub by: ChangedBy,
}

/// A task is about to be deleted, with all its runs. A listener that returns an error keeps it.
#[derive(Debug, Clone, Event)]
#[event(at_dispatch)]
pub struct TaskDeleting {
    /// The task's number.
    pub task_id: i64,
    /// What people call it.
    pub description: String,
    /// Its command.
    pub command: String,
    /// Who does it.
    pub by: ChangedBy,
}

macro_rules! task_events {
    ($($(#[$about:meta])* $name:ident),* $(,)?) => {
        $($(#[$about])*
        #[derive(Debug, Clone, Event, Queueable)]
        pub struct $name {
            /// The task's number.
            pub task_id: i64,
            /// What people call it.
            pub description: String,
            /// Its command.
            pub command: String,
            /// Who did it.
            pub by: ChangedBy,
        }

        impl $name {
            pub(crate) fn new(task: &crate::models::Task, by: &ChangedBy) -> Self {
                Self {
                    task_id: task.id,
                    description: task.description.clone(),
                    command: task.command.clone(),
                    by: by.clone(),
                }
            }
        })*
    };
}

task_events! {
    /// Somebody created a task.
    TaskCreated,
    /// Somebody changed a task.
    TaskUpdated,
    /// Somebody deleted a task.
    TaskDeleted,
    /// Somebody switched a task on.
    TaskEnabled,
    /// Somebody switched a task off.
    TaskDisabled,
}

/// Somebody paused all tasks, or changed until when they are paused.
#[derive(Debug, Clone, Event, Queueable)]
pub struct TasksPaused {
    /// When the pause ends on its own. None if somebody has to resume the tasks.
    pub until: Option<Timestamp>,
    /// Who did it.
    pub by: ChangedBy,
}

/// Somebody ended a pause. Nothing tells of a pause that ends by itself.
#[derive(Debug, Clone, Event, Queueable)]
pub struct TasksResumed {
    /// Who did it.
    pub by: ChangedBy,
}

/// The command of a run is about to start. A run whose command or arguments are no longer valid only sends
/// [`RunFinished`].
#[derive(Debug, Clone, Event, Queueable)]
pub struct RunStarted {
    /// The run's number.
    pub run_id: i64,
    /// The task that it belongs to. None for a command that was run once without a task.
    pub task_id: Option<i64>,
    /// Why it runs.
    pub kind: RunKind,
    /// The name of the command.
    pub command: String,
}

impl RunStarted {
    pub(crate) fn new(run: &Run) -> Self {
        Self {
            run_id: run.id,
            task_id: run.task_id,
            kind: run.kind,
            command: run.command.clone(),
        }
    }
}

/// A run is over, with whatever result. That includes runs that were skipped.
///
/// A run that counts as [`Lost`](RunStatus::Lost) can get its real result later, if its server was only out of reach. It
/// is announced again then. Its output is in [`RunOutput`](crate::models::RunOutput).
#[derive(Debug, Clone, Event, Queueable)]
pub struct RunFinished {
    /// The run's number.
    pub run_id: i64,
    /// The task that it belongs to. None for a command that was run once without a task.
    pub task_id: Option<i64>,
    /// Why it ran.
    pub kind: RunKind,
    /// The name of the command.
    pub command: String,
    /// How it went.
    pub status: RunStatus,
    /// The exit code of the command. None if it didn't end by itself.
    pub exit_code: Option<i32>,
    /// How long the command took, in milliseconds.
    pub duration_ms: Option<i64>,
}

impl RunFinished {
    pub(crate) fn new(run: &Run) -> Self {
        Self {
            run_id: run.id,
            task_id: run.task_id,
            kind: run.kind,
            command: run.command.clone(),
            status: run.status,
            exit_code: run.exit_code,
            duration_ms: run.duration_ms,
        }
    }
}

/// Reports what a listener returned. By now the change is saved, and a listener that fails can't undo it.
pub(crate) fn tell(listeners: laravel::Result<()>) {
    if let Err(error) = listeners {
        laravel::report(error);
    }
}
