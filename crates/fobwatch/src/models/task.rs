use laravel::model::model;
use laravel::prelude::Enum;
use laravel::str::Uuid;
use laravel::time::Timestamp;
use serde::{Deserialize, Serialize};

use crate::Timing;

/// A command that runs on a schedule.
#[model(table = "fobwatch_tasks")]
pub struct Task {
    /// Its number in this database.
    pub id: i64,
    /// Identifies the same task in every environment.
    pub uuid: Uuid,
    /// What people call it.
    pub description: String,
    /// The name of the command, such as `reports:daily`.
    pub command: String,
    /// Encrypted.
    #[column("arguments")]
    #[serde(skip)]
    pub(crate) sealed_arguments: Option<String>,
    /// As stored. One value that can't be read must not keep the other tasks from loading.
    #[column("timing")]
    #[serde(skip)]
    pub(crate) stored_timing: serde_json::Value,
    /// The time zone of its timing, such as `Europe/London`.
    pub timezone: String,
    /// Whether it runs when it is due.
    pub enabled: bool,
    /// Whether a due run is skipped while an earlier one is still active.
    pub prevent_overlap: bool,
    /// Whether each server runs it, instead of one of them.
    pub every_server: bool,
    /// After how many minutes a run is stopped. None for no limit.
    pub time_limit_minutes: Option<i32>,
    /// How many runs are kept. None for no limit.
    pub keep_runs: Option<i32>,
    /// For how many days runs are kept. None for no limit.
    pub keep_days: Option<i32>,
    /// Which results are sent.
    pub notify_on: NotifyOn,
    /// Where results are emailed.
    pub email: Option<String>,
    /// The number that gets results as a text message.
    pub phone: Option<String>,
    /// Encrypted. Whoever has the address can write to the channel.
    #[column("slack_webhook")]
    #[serde(skip)]
    pub(crate) sealed_slack_webhook: Option<String>,
    /// The key of the user who created it.
    pub created_by_id: Option<String>,
    /// The name that this user had then.
    pub created_by_name: Option<String>,
    /// The key of the user who changed it last.
    pub updated_by_id: Option<String>,
    /// The name that this user had then.
    pub updated_by_name: Option<String>,
    /// When it was created.
    pub created_at: Timestamp,
    /// When it was changed last.
    pub updated_at: Timestamp,
}

impl Task {
    /// Reads when it runs.
    ///
    /// # Errors
    ///
    /// Fails if something else than this version of Fobwatch wrote it.
    pub fn timing(&self) -> laravel::Result<Timing> {
        Ok(serde_json::from_value(self.stored_timing.clone())?)
    }

    /// Whether it sends its results to a Slack channel.
    #[must_use]
    pub fn has_slack(&self) -> bool {
        self.sealed_slack_webhook.is_some()
    }
}

/// Which results a task sends.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum NotifyOn {
    /// All of them.
    #[default]
    EveryRun,
    /// Only those of runs that didn't work.
    Failure,
    /// Those of runs that didn't work, and of the first one that works again.
    FailureAndRecovery,
}
