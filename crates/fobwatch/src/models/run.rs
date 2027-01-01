use laravel::model::model;
use laravel::prelude::Enum;
use laravel::time::Timestamp;
use serde::{Deserialize, Serialize};

/// One run of a command.
#[model(table = "fobwatch_runs")]
pub struct Run {
    /// Its number.
    pub id: i64,
    /// The task that it belongs to. None for a command that was run once without a task.
    pub task_id: Option<i64>,
    /// Why it ran.
    pub kind: RunKind,
    /// The name of the command.
    pub command: String,
    /// Encrypted, and dropped when the run is over.
    #[column("arguments")]
    #[serde(skip)]
    pub(crate) sealed_arguments: Option<String>,
    /// The command with its arguments, without the secrets.
    pub command_line: String,
    /// After how many minutes it is stopped. None for no limit.
    pub time_limit_minutes: Option<i32>,
    /// The minute that it was due in, if it was planned.
    pub due_at: Option<Timestamp>,
    #[serde(skip)]
    #[default]
    pub(crate) server_key: String,
    /// How far it is, or how it went.
    pub status: RunStatus,
    /// Why it didn't run or ended as it did, if there is more to say than the status does.
    pub reason: Option<String>,
    #[serde(skip)]
    pub(crate) active_key: Option<String>,
    /// The server that ran it, or that couldn't.
    pub server: Option<String>,
    #[serde(skip)]
    pub(crate) owner: Option<String>,
    #[serde(skip)]
    pub(crate) claim: Option<String>,
    #[serde(skip)]
    #[default]
    pub(crate) beats: i64,
    /// The key of the user who asked for it.
    pub requested_by_id: Option<String>,
    /// The name that this user had then.
    pub requested_by_name: Option<String>,
    /// When somebody asked to stop it.
    pub stop_requested_at: Option<Timestamp>,
    /// The key of the user who did.
    pub stopped_by_id: Option<String>,
    /// The name that this user had then.
    pub stopped_by_name: Option<String>,
    /// When the command started.
    pub started_at: Option<Timestamp>,
    /// When it ended.
    pub finished_at: Option<Timestamp>,
    /// When it was taken for lost. Stays if it gets its real result later.
    #[serde(skip)]
    pub(crate) lost_at: Option<Timestamp>,
    /// How long the command took.
    pub duration_ms: Option<i64>,
    /// The exit code of the command. None if it didn't end by itself.
    pub exit_code: Option<i32>,
    /// When the run was added.
    pub created_at: Timestamp,
    /// When it changed last.
    pub updated_at: Timestamp,
}

/// Why a run exists.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum RunKind {
    /// The task was due.
    Scheduled,
    /// Somebody asked for the task to run now.
    Manual,
    /// Somebody ran a command once, without a task.
    OneOff,
}

/// How far a run is, or how it went.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum RunStatus {
    /// It waits until a server has room for it.
    Waiting,
    /// The command is running.
    Running,
    /// The command ended with exit code 0.
    Succeeded,
    /// The command ended with another exit code, or was killed.
    Failed,
    /// The command took longer than the task allows.
    TimedOut,
    /// Somebody stopped it, or it ended together with its scheduler or its task.
    Stopped,
    /// The command couldn't be started, for example because it no longer exists.
    CouldNotStart,
    /// It was due and didn't run, for example because an earlier run was still active.
    Skipped,
    /// Its server went away while it ran. Nobody knows how it ended, and the command may still be running.
    Lost,
}

impl RunStatus {
    /// Whether the run isn't over yet.
    #[must_use]
    pub const fn is_active(self) -> bool {
        matches!(self, Self::Waiting | Self::Running)
    }

    /// Whether it should have worked and didn't. A run that somebody stopped isn't a failure.
    #[must_use]
    pub const fn is_failure(self) -> bool {
        matches!(self, Self::Failed | Self::TimedOut | Self::CouldNotStart | Self::Lost)
    }
}

/// What a command printed.
#[model(table = "fobwatch_run_output")]
pub struct RunOutput {
    /// Its number.
    pub id: i64,
    /// The run that it belongs to.
    pub run_id: i64,
    /// The end of what the command printed, from both its output and its errors.
    pub output: String,
    /// Whether the command printed more than that.
    #[default]
    pub truncated: bool,
}
