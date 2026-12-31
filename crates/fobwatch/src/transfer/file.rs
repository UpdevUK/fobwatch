//! The file that holds tasks on their way to another database.

use laravel::lang;
use laravel::str::Uuid;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::commands::Catalogue;
use crate::models::{NotifyOn, Task};
use crate::{Arguments, Timing};

/// Goes up when older versions would misread the file.
const FORMAT: u32 = 1;

/// The part of the file that every version has.
#[derive(Deserialize)]
struct Version {
    fobwatch: u32,
}

#[derive(Serialize, Deserialize)]
struct File<T> {
    /// The version of the format. It also says whose file this is.
    fobwatch: u32,
    tasks: Vec<T>,
}

/// A task in the file.
///
/// A field that this version doesn't know makes it unreadable. Otherwise a setting could get lost without a word.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct FileTask {
    pub(super) uuid: Uuid,
    pub(super) description: String,
    pub(super) command: String,
    #[serde(default, skip_serializing_if = "Arguments::is_empty")]
    pub(super) arguments: Arguments,
    pub(super) timing: Timing,
    pub(super) timezone: String,
    pub(super) enabled: bool,
    pub(super) prevent_overlap: bool,
    pub(super) every_server: bool,
    pub(super) time_limit_minutes: Option<u32>,
    pub(super) keep_runs: Option<u32>,
    pub(super) keep_days: Option<u32>,
    pub(super) notify_on: NotifyOn,
    pub(super) email: Option<String>,
    pub(super) phone: Option<String>,
    #[serde(default, skip_serializing_if = "LeftOut::is_nothing")]
    pub(super) left_out: LeftOut,
}

/// What the task has, but the file doesn't tell.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct LeftOut {
    /// The names of the arguments with a secret.
    pub(super) arguments: Vec<String>,
    pub(super) slack_webhook: bool,
}

impl LeftOut {
    fn is_nothing(&self) -> bool {
        self.arguments.is_empty() && !self.slack_webhook
    }
}

/// A task that the file holds, but that can't be read.
#[derive(Debug, Clone)]
pub(crate) struct Unreadable {
    pub(super) name: String,
    pub(super) problem: String,
}

/// Writes all tasks of this database. The order never changes, so a file under version control shows what did.
pub(crate) async fn export() -> laravel::Result<Result<String, String>> {
    let catalogue = Catalogue::current();
    let mut tasks = Vec::new();
    for task in Task::query().order_by(Task::id.asc()).get().await? {
        let Ok(settings) = task.settings() else {
            return Ok(Err(lang::get!(
                "“:task” can't be exported, because part of it can't be read. Edit the task to repair it.",
                task = task.description
            )));
        };
        let (arguments, secrets) = apart(&catalogue, &settings.command, &settings.arguments);
        tasks.push(FileTask {
            uuid: task.uuid,
            description: settings.description,
            command: settings.command,
            arguments,
            timing: settings.timing,
            timezone: settings.timezone,
            enabled: settings.enabled,
            prevent_overlap: settings.prevent_overlap,
            every_server: settings.every_server,
            time_limit_minutes: settings.time_limit_minutes,
            keep_runs: settings.keep_runs,
            keep_days: settings.keep_days,
            notify_on: settings.notify_on,
            email: settings.email,
            phone: settings.phone,
            left_out: LeftOut {
                arguments: secrets,
                slack_webhook: settings.slack_webhook.is_some(),
            },
        });
    }

    Ok(Ok(serde_json::to_string_pretty(&File {
        fobwatch: FORMAT,
        tasks,
    })? + "\n"))
}

/// The arguments that everybody may read, and the names of the others.
fn apart(catalogue: &Catalogue, command: &str, arguments: &Arguments) -> (Arguments, Vec<String>) {
    let fields = catalogue.find(command).map(|command| command.fields(&Arguments::new()));
    let mut open = Arguments::new();
    let mut secrets = Vec::new();
    for name in arguments.names() {
        let values = arguments.get(name).unwrap_or_default();
        // Without the definition of the command, nobody can tell which of the values is a secret.
        let secret = fields.as_ref().map_or(true, |fields| {
            fields.iter().all(|field| field.name != name || field.secret)
        });
        if secret && !values.is_empty() {
            secrets.push(name.to_owned());
        } else {
            open.set(name, values.to_vec());
        }
    }

    (open, secrets)
}

/// Reads a file. If one task is broken, the others can still be used.
pub(crate) fn read(text: &str) -> Result<Vec<Result<FileTask, Unreadable>>, String> {
    let text = text.trim_start_matches('\u{feff}');
    let foreign = |_| lang::get!("This isn't a file that Fobwatch exported.");
    let version: Version = serde_json::from_str(text).map_err(foreign)?;
    // The rest can look different by then.
    if version.fobwatch > FORMAT {
        return Err(lang::get!(
            "This file was exported by a newer version of Fobwatch. Update Fobwatch here first."
        ));
    }
    let file: File<Value> = serde_json::from_str(text).map_err(foreign)?;
    if file.tasks.is_empty() {
        return Err(lang::get!("There are no tasks in this file."));
    }

    let mut seen: Vec<Uuid> = Vec::new();
    let tasks = file.tasks.into_iter().enumerate().map(|(position, task)| {
        let name = match task.get("description").and_then(Value::as_str) {
            Some(name) if !name.trim().is_empty() => name.to_owned(),
            _ => lang::get!("Task :number in the file", number = position + 1),
        };
        let task: FileTask = serde_json::from_value(task).map_err(|error| {
            let error = error.to_string();
            // The list of everything that could stand there helps nobody.
            let reason = error
                .split_once(", expected one of")
                .map_or(error.as_str(), |(reason, _)| reason);
            Unreadable {
                name: name.clone(),
                problem: lang::get!("It can't be read: :reason.", reason = reason),
            }
        })?;
        if seen.contains(&task.uuid) {
            return Err(Unreadable {
                name,
                problem: lang::get!("The same task is in the file twice."),
            });
        }
        seen.push(task.uuid);

        Ok(task)
    });

    Ok(tasks.collect())
}
