//! What people type into the form of a task, and how it becomes the settings of the task.

mod arguments;
mod timing;

use std::collections::BTreeMap;

use laravel::validation::{InvalidInput, ValidationError};
use serde::Serialize;

pub(super) use self::arguments::{ArgumentsForm, Shown, show as show_arguments};
pub(super) use self::timing::TimingForm;
use crate::commands::Catalogue;
use crate::models::NotifyOn;
use crate::{Arguments, TaskSettings, Timing, tasks};

#[laravel::input]
#[derive(Default, Serialize)]
pub struct TaskForm {
    pub(super) command: Option<String>,
    description: Option<String>,
    /// The page shows them another way, because of the secrets.
    #[serde(default, skip_serializing)]
    pub(super) arguments: ArgumentsForm,
    #[serde(default)]
    pub(super) timing: TimingForm,
    pub(super) timezone: Option<String>,
    #[serde(default)]
    enabled: bool,
    #[serde(default)]
    prevent_overlap: bool,
    #[serde(default)]
    every_server: bool,
    time_limit_minutes: Option<String>,
    keep_runs: Option<String>,
    keep_days: Option<String>,
    notify_on: Option<String>,
    email: Option<String>,
    phone: Option<String>,
    /// Never sent back, like a secret argument.
    #[serde(default, skip_serializing)]
    pub(super) slack_webhook: Option<String>,
    #[serde(default)]
    remove_slack_webhook: bool,
    /// Which state of the task the form was filled with.
    #[serde(default, skip_serializing)]
    pub(super) seen: Option<String>,
}

impl From<&TaskSettings> for TaskForm {
    fn from(settings: &TaskSettings) -> Self {
        let number = |value: Option<u32>| value.map(|value| value.to_string());

        Self {
            command: Some(settings.command.clone()),
            description: Some(settings.description.clone()).filter(|text| !text.is_empty()),
            arguments: ArgumentsForm::default(),
            timing: TimingForm::from(&settings.timing),
            timezone: Some(settings.timezone.clone()),
            enabled: settings.enabled,
            prevent_overlap: settings.prevent_overlap,
            every_server: settings.every_server,
            time_limit_minutes: number(settings.time_limit_minutes),
            keep_runs: number(settings.keep_runs),
            keep_days: number(settings.keep_days),
            notify_on: Some(notify_name(settings.notify_on).to_owned()),
            email: settings.email.clone(),
            phone: settings.phone.clone(),
            slack_webhook: None,
            remove_slack_webhook: false,
            seen: None,
        }
    }
}

impl TaskForm {
    /// Reads the settings, and checks them. The saved ones are where secrets that are left blank come from.
    ///
    /// Reports all mistakes at once, whether they are in what somebody typed or in what it means.
    pub(super) async fn read(&self, saved: &TaskSettings) -> Result<TaskSettings, ValidationError> {
        let mut problems = InvalidInput::new();
        let command = self.command.clone().unwrap_or_default();
        let timing = self.timing.read(&mut problems);
        let readable = timing.is_some();
        let settings = TaskSettings {
            description: self.description.clone().unwrap_or_default(),
            arguments: self.read_arguments(&command, saved),
            command,
            // Something has to stand here to check the rest.
            timing: timing.unwrap_or_else(|| Timing::every_minutes(1)),
            timezone: self.timezone.clone().unwrap_or_default(),
            enabled: self.enabled,
            prevent_overlap: self.prevent_overlap,
            every_server: self.every_server,
            time_limit_minutes: number("time_limit_minutes", self.time_limit_minutes.as_deref(), &mut problems),
            keep_runs: number("keep_runs", self.keep_runs.as_deref(), &mut problems),
            keep_days: number("keep_days", self.keep_days.as_deref(), &mut problems),
            notify_on: self.notify_on(&mut problems),
            email: self.email.clone(),
            phone: self.phone.clone(),
            slack_webhook: match &self.slack_webhook {
                Some(address) => Some(address.clone()),
                None if self.remove_slack_webhook => None,
                None => saved.slack_webhook.clone(),
            },
        };

        match tasks::check(settings).await {
            Ok(settings) if problems.is_empty() => return Ok(settings),
            Ok(_) => {}
            Err(ValidationError::Invalid(found)) => {
                for (field, messages) in found.errors() {
                    // What is wrong with the time that only stands in says nothing.
                    let known = problems.errors().iter().any(|(known, _)| known == field);
                    if let Some(message) = messages.first()
                        && !known
                        && (readable || field != "timing")
                    {
                        problems.add(field, message);
                    }
                }
            }
            Err(failed) => return Err(failed),
        }

        Err(ValidationError::Invalid(problems))
    }

    pub(super) fn read_arguments(&self, command: &str, saved: &TaskSettings) -> Arguments {
        let nothing = Arguments::new();
        // The secret of one command isn't for another one, even if its argument has the same name.
        let saved = if saved.command == command {
            &saved.arguments
        } else {
            &nothing
        };

        Catalogue::current()
            .find(command)
            .map(|command| self.arguments.read(&command, saved))
            .unwrap_or_default()
    }

    fn notify_on(&self, problems: &mut InvalidInput) -> NotifyOn {
        let choices = [NotifyOn::EveryRun, NotifyOn::Failure, NotifyOn::FailureAndRecovery];
        let chosen = self.notify_on.as_deref();
        match choices.into_iter().find(|choice| Some(notify_name(*choice)) == chosen) {
            Some(choice) => choice,
            None => {
                problems.add("notify_on", "Choose which results are sent.");
                NotifyOn::default()
            }
        }
    }
}

const fn notify_name(notify_on: NotifyOn) -> &'static str {
    match notify_on {
        NotifyOn::EveryRun => "every_run",
        NotifyOn::Failure => "failure",
        NotifyOn::FailureAndRecovery => "failure_and_recovery",
    }
}

pub(super) fn number(field: &str, text: Option<&str>, problems: &mut InvalidInput) -> Option<u32> {
    let number = text?.parse().ok();
    if number.is_none() {
        problems.add(field, "Enter a whole number, or leave it blank.");
    }

    number
}

/// The first message for each field, for the page.
pub(super) fn by_field(problems: &InvalidInput) -> BTreeMap<String, String> {
    problems
        .errors()
        .iter()
        .filter_map(|(field, messages)| Some((field.clone(), messages.first()?.clone())))
        .collect()
}
