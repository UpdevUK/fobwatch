//! What Fobwatch tells the application.
//!
//! Listen to these as to any other event, also on the queue:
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
//! [`Task`](crate::models::Task) or the [`Run`](crate::models::Run).

use laravel::event::Event;
use laravel::queue::Queueable;

use crate::ChangedBy;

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
