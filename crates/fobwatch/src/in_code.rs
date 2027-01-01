//! The tasks that the application schedules in its own code.
//!
//! The framework tells nobody but its command `schedule:list` which they are, so that command is asked.

use std::time::Duration;

use laravel::lang;
use laravel::process::Process;
use serde::Deserialize;

use crate::timing::Timing;
use crate::{moment, runner};

/// The name of the callback that Fobwatch adds to the schedule itself.
pub(crate) const TICK: &str = "fobwatch";

/// How long the command may take. It only starts the application and prints a list.
const PATIENCE: Duration = Duration::from_secs(10);

/// A task in the code. People can see it, but only a developer can change it.
#[derive(Debug, Clone)]
pub(crate) struct InCode {
    pub(crate) name: String,
    pub(crate) timing: Timing,
    /// How often it runs within each of its minutes, if more than once.
    pub(crate) every_seconds: Option<u8>,
    /// Where it runs. Everywhere if it is empty.
    pub(crate) environments: Vec<String>,
    pub(crate) one_server: bool,
}

/// What the command prints about a task. The rest of it isn't needed.
#[derive(Debug, Deserialize)]
struct Listed {
    expression: String,
    command: String,
    description: Option<String>,
    repeat_seconds: Option<u8>,
    #[serde(default)]
    environments: Vec<String>,
    #[serde(default)]
    on_one_server: bool,
}

impl InCode {
    /// When it runs next, on the clocks of a time zone.
    pub(crate) fn next(&self, timezone: &str) -> String {
        if !self.runs_here() {
            return lang::get!("Not in this environment");
        }

        let now = laravel::now().timestamp();
        // The framework reads the times in UTC.
        let next = self.timing.plan("UTC").ok().and_then(|plan| plan.next_after(now));
        next.map_or_else(
            || lang::get!("Not in the next four years"),
            |run| moment::on_clock(run.at, timezone),
        )
    }

    /// Whether it runs in the environment of this application.
    pub(crate) fn runs_here(&self) -> bool {
        let config = laravel::config();

        self.environments.is_empty() || self.environments.iter().any(|name| name == config.app.env.as_str())
    }
}

/// Returns the tasks in the code, or `None` if they can't be read. The log then says why.
pub(crate) async fn tasks() -> Option<Vec<InCode>> {
    match listed().await {
        Ok(tasks) => Some(
            tasks
                .into_iter()
                .filter(|task| task.description.as_deref() != Some(TICK))
                .map(InCode::from)
                .collect(),
        ),
        Err(error) => {
            tracing::warn!(%error, "Fobwatch couldn't read the tasks that the application schedules in code");
            None
        }
    }
}

async fn listed() -> laravel::Result<Vec<Listed>> {
    let binary = runner::binary()?;
    let listing = Process::new([binary.as_os_str(), "schedule:list".as_ref(), "--json".as_ref()])
        .timeout(PATIENCE)
        .run()
        .await?
        .ensure_successful()?;
    let output = listing.output();
    // Whatever the application prints while it starts comes before the list.
    let list = output
        .lines()
        .rev()
        .find(|line| !line.trim().is_empty())
        .unwrap_or_default();

    Ok(serde_json::from_str(list)?)
}

impl From<Listed> for InCode {
    fn from(task: Listed) -> Self {
        Self {
            name: task.description.unwrap_or_else(|| short(&task.command)),
            timing: Timing::from_cron(&task.expression),
            every_seconds: task.repeat_seconds,
            environments: task.environments,
            one_server: task.on_one_server,
        }
    }
}

/// What a task without a name is called. Its arguments can hold secrets, so they are left out.
fn short(command: &str) -> String {
    let command = command.strip_prefix("app ").unwrap_or(command);
    match command.split_once(' ') {
        _ if command.split(' ').next().is_some_and(|word| word.contains('=')) => lang::get!("A shell command"),
        Some((program, _)) => format!("{program} …"),
        None => command.to_owned(),
    }
}
