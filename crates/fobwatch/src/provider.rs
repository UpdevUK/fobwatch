use std::path::PathBuf;

use laravel::config::{Config, Env};
use laravel::container::{Container, Registrar};
use laravel::foundation::ServiceProvider;

use crate::commands::CommandRules;
use crate::runner::RunnerOptions;
use crate::{FobwatchConfig, cli, scheduler};

laravel::db::migrations!(fn migrations = "database/migrations");

/// Adds Fobwatch to an application.
///
/// ```
/// use fobwatch::Fobwatch;
/// use laravel::Application;
///
/// Application::configure().with_providers(|providers| {
///     providers.add(Fobwatch::new().allow_commands(["reports:*", "cache:prune"]));
/// });
/// ```
///
/// `migrate` then creates its tables.
#[derive(Debug, Default)]
pub struct Fobwatch {
    commands: CommandRules,
    runner: RunnerOptions,
}

impl Fobwatch {
    /// Creates the provider. No command can be scheduled until [`allow_commands`](Self::allow_commands) allows it.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Lets tasks run these commands. A `*` stands for any characters, so `reports:*` allows all commands that start
    /// with `reports:`, and `*` allows everything.
    ///
    /// Whoever may open the pages can run these commands with any arguments. Think twice about commands such as
    /// `migrate:fresh`, which deletes the whole database.
    ///
    /// Some commands need their full name here, because a pattern shouldn't let them in by accident: the ones that are
    /// hidden from `list`, and `queue:work`, which also needs an option that ends it. `serve`, `schedule:*` and the
    /// commands of Fobwatch can't be allowed.
    #[must_use]
    pub fn allow_commands(mut self, patterns: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.commands.allowed.extend(patterns.into_iter().map(Into::into));
        self
    }

    /// Leaves out commands that [`allow_commands`](Self::allow_commands) allows.
    ///
    /// ```
    /// use fobwatch::Fobwatch;
    ///
    /// Fobwatch::new().allow_commands(["*"]).except_commands(["migrate*", "db:*"]);
    /// ```
    #[must_use]
    pub fn except_commands(mut self, patterns: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.commands.refused.extend(patterns.into_iter().map(Into::into));
        self
    }

    /// Treats more arguments as secrets, by their name or a word in it: with `pin`, also `--card-pin`.
    ///
    /// The value of a secret is never shown again. Arguments with one of these words are secrets anyway: `password`,
    /// `passwd`, `passphrase`, `secret`, `token`, `key`, `apikey`, `credential`, `credentials` and `webhook`.
    #[must_use]
    pub fn secret_arguments(mut self, names: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.commands.secret.extend(names.into_iter().map(Into::into));
        self
    }

    /// Starts commands with this program instead of the one that runs now.
    ///
    /// A test that runs due tasks needs this, because the program that runs a test is the test itself.
    #[must_use]
    pub fn binary(mut self, path: impl Into<PathBuf>) -> Self {
        self.runner.binary = Some(path.into());
        self
    }
}

impl ServiceProvider for Fobwatch {
    fn config(&self, config: &mut Config, env: &Env) {
        config
            .discover(env!("CARGO_CRATE_NAME"), env)
            .set(self.commands.clone())
            .set(self.runner.clone());
    }

    fn register(&self, app: &mut Registrar) {
        app.migrations().add(migrations());
        app.views().namespace("fobwatch", laravel::embed!("resources/views"));
        cli::add(app.commands());
        app.schedule().call(scheduler::tick).name("fobwatch").every_minute();
    }

    async fn boot(&self, app: &Container) -> laravel::Result<()> {
        scheduler::minute_of_this_process();

        app.config().section::<FobwatchConfig>().check()
    }
}
