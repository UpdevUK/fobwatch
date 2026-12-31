use std::fmt;

use crate::models::{NotifyOn, Task};
use crate::{Arguments, Timing, sealed};

/// Everything about a task that people can set.
#[derive(Clone, PartialEq, Eq)]
pub struct TaskSettings {
    /// What people call it.
    pub description: String,
    /// The name of the command, such as `reports:daily`. The developer has to allow it.
    pub command: String,
    /// The arguments of the command.
    pub arguments: Arguments,
    /// When it runs.
    pub timing: Timing,
    /// The time zone of the timing, such as `Europe/London`.
    pub timezone: String,
    /// Whether it runs when it is due.
    pub enabled: bool,
    /// Whether a due run is skipped while an earlier one is still active.
    pub prevent_overlap: bool,
    /// Whether each server runs it, instead of one of them.
    pub every_server: bool,
    /// After how many minutes a run is stopped. None for no limit.
    pub time_limit_minutes: Option<u32>,
    /// How many runs are kept. None for no limit.
    pub keep_runs: Option<u32>,
    /// For how many days runs are kept. None for no limit.
    pub keep_days: Option<u32>,
    /// Which results are sent to the addresses below.
    pub notify_on: NotifyOn,
    /// Where results are emailed.
    pub email: Option<String>,
    /// The number that gets results as a text message, with its country code.
    pub phone: Option<String>,
    /// The address of an incoming webhook of Slack.
    pub slack_webhook: Option<String>,
}

impl TaskSettings {
    /// Whether anybody gets the results.
    pub(crate) fn has_address(&self) -> bool {
        self.email.is_some() || self.phone.is_some() || self.slack_webhook.is_some()
    }

    /// An enabled task without arguments, in the time zone of the settings. Its runs are stopped after 60 minutes, and
    /// the last 100 are kept.
    ///
    /// # Panics
    ///
    /// Panics outside a request, a command, or an application scope, because it reads the settings.
    #[must_use]
    pub fn new(description: impl Into<String>, command: impl Into<String>, timing: Timing) -> Self {
        Self {
            description: description.into(),
            command: command.into(),
            arguments: Arguments::new(),
            timing,
            timezone: laravel::config().section::<crate::FobwatchConfig>().timezone.clone(),
            enabled: true,
            prevent_overlap: false,
            every_server: false,
            time_limit_minutes: Some(60),
            keep_runs: Some(100),
            keep_days: None,
            notify_on: NotifyOn::EveryRun,
            email: None,
            phone: None,
            slack_webhook: None,
        }
    }
}

/// Leaves out the addresses, because whoever has the one of Slack can write to the channel.
impl fmt::Debug for TaskSettings {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TaskSettings")
            .field("description", &self.description)
            .field("command", &self.command)
            .field("arguments", &self.arguments)
            .field("timing", &self.timing)
            .field("timezone", &self.timezone)
            .field("enabled", &self.enabled)
            .field("prevent_overlap", &self.prevent_overlap)
            .field("every_server", &self.every_server)
            .field("time_limit_minutes", &self.time_limit_minutes)
            .field("keep_runs", &self.keep_runs)
            .field("keep_days", &self.keep_days)
            .field("notify_on", &self.notify_on)
            .finish_non_exhaustive()
    }
}

impl Task {
    /// Reads all its settings, for [`update`](crate::tasks::update()).
    ///
    /// # Errors
    ///
    /// Fails if the arguments or the Slack webhook URL were encrypted with a key that the application no longer has.
    pub fn settings(&self) -> laravel::Result<TaskSettings> {
        Ok(self.settings_with(self.arguments()?, self.timing()?, self.slack_webhook()?))
    }

    /// Its settings, with these in place of the ones that can be unreadable.
    pub(crate) fn settings_with(
        &self,
        arguments: Arguments,
        timing: Timing,
        slack_webhook: Option<String>,
    ) -> TaskSettings {
        TaskSettings {
            description: self.description.clone(),
            command: self.command.clone(),
            arguments,
            timing,
            timezone: self.timezone.clone(),
            enabled: self.enabled,
            prevent_overlap: self.prevent_overlap,
            every_server: self.every_server,
            time_limit_minutes: from_column(self.time_limit_minutes),
            keep_runs: from_column(self.keep_runs),
            keep_days: from_column(self.keep_days),
            notify_on: self.notify_on,
            email: self.email.clone(),
            phone: self.phone.clone(),
            slack_webhook,
        }
    }

    /// Opens the arguments.
    ///
    /// # Errors
    ///
    /// Fails if they were encrypted with a key that the application no longer has.
    pub fn arguments(&self) -> laravel::Result<Arguments> {
        self.sealed_arguments
            .as_deref()
            .map_or_else(|| Ok(Arguments::new()), sealed::open)
    }

    /// Opens the Slack webhook URL.
    pub(crate) fn slack_webhook(&self) -> laravel::Result<Option<String>> {
        self.sealed_slack_webhook.as_deref().map(sealed::open).transpose()
    }
}

fn from_column(value: Option<i32>) -> Option<u32> {
    value.and_then(|value| u32::try_from(value).ok())
}
