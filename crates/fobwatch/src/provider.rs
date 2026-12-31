use std::path::PathBuf;

use laravel::auth::{Ability, Authenticatable};
use laravel::config::{Config, Env};
use laravel::container::{Container, Registrar};
use laravel::foundation::ServiceProvider;
use laravel::http::{IntoMiddleware, MiddlewareGroup, Request};

use crate::commands::CommandRules;
use crate::pages::{self, access};
use crate::runner::RunnerOptions;
use crate::{FobwatchConfig, cli, in_code, scheduler};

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
    access: Option<MiddlewareGroup>,
    middleware: Vec<MiddlewareGroup>,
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
    /// hidden from `list`, and `queue:work`, which also needs an option that ends it. `serve`, `reverb:start`,
    /// `schedule:*`, `list`, `help` and the commands of Fobwatch can't be allowed.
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

    /// Opens the pages to the users that a policy method allows. Guests are sent to the login.
    ///
    /// The second argument returns what to call a user on the pages, which say who changed or ran something.
    ///
    /// ```
    /// # use laravel::auth::{Authenticatable, policy};
    /// # #[derive(Clone, serde::Serialize)]
    /// # pub struct User { pub id: i64, pub name: String, pub is_admin: bool }
    /// # impl Authenticatable for User {
    /// #     type Id = i64;
    /// #     fn auth_id(&self) -> i64 { self.id }
    /// #     fn auth_password(&self) -> Option<&laravel::hash::PasswordHash> { None }
    /// #     fn remember_token(&self) -> Option<&str> { None }
    /// # }
    /// use fobwatch::Fobwatch;
    ///
    /// pub struct SchedulePolicy;
    ///
    /// #[policy]
    /// impl SchedulePolicy {
    ///     pub fn manage(user: &User) -> bool {
    ///         user.is_admin
    ///     }
    /// }
    ///
    /// Fobwatch::new().access(SchedulePolicy::manage, |user: &User| user.name.clone());
    /// ```
    ///
    /// Until this or [`access_when`](Self::access_when) is called, the pages open in the `local` environment only.
    /// Whoever may open them can run every command that is allowed.
    #[must_use]
    pub fn access<U, M>(
        mut self,
        ability: impl Ability<U, (), M> + 'static,
        name: impl Fn(&U) -> String + Send + Sync + 'static,
    ) -> Self
    where
        U: Authenticatable,
        M: 'static,
    {
        self.access = Some(access::by_policy(ability, name));
        self
    }

    /// Opens the pages without a login of the application, for example behind a proxy that knows the person.
    ///
    /// The function returns the person's name, or `None` to refuse the request.
    ///
    /// ```
    /// use fobwatch::Fobwatch;
    ///
    /// Fobwatch::new().access_when(|request| request.header("x-forwarded-user").map(str::to_owned));
    /// ```
    ///
    /// A header like this one is only worth something if the proxy removes it from what a visitor sends.
    #[must_use]
    pub fn access_when(mut self, name: impl Fn(&Request) -> Option<String> + Send + Sync + 'static) -> Self {
        self.access = Some(access::when(name));
        self
    }

    /// Adds middleware to the pages, such as one that confirms the password. It runs before the check of who may open
    /// them, and doesn't replace it.
    #[must_use]
    pub fn middleware(mut self, middleware: impl IntoMiddleware) -> Self {
        self.middleware.push(middleware.into_group());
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
        app.routing().assets("fobwatch", laravel::embed!("resources/public"));
        pages::register(
            app,
            self.middleware.clone(),
            self.access.clone().unwrap_or_else(access::only_locally),
        );
        cli::add(app.commands());
        app.schedule().call(scheduler::tick).name(in_code::TICK).every_minute();
    }

    async fn boot(&self, app: &Container) -> laravel::Result<()> {
        scheduler::minute_of_this_process();

        app.config().section::<FobwatchConfig>().check()
    }
}
