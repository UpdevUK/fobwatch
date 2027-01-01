use laravel::config::{Config, Env};
use laravel::container::{Container, Registrar};
use laravel::foundation::ServiceProvider;

use crate::FobwatchConfig;

laravel::db::migrations!(fn migrations = "database/migrations");

/// Adds Fobwatch to an application.
///
/// ```
/// use fobwatch::Fobwatch;
/// use laravel::Application;
///
/// Application::configure().with_providers(|providers| {
///     providers.add(Fobwatch::new());
/// });
/// ```
///
/// `migrate` then creates its tables.
#[derive(Debug, Default)]
pub struct Fobwatch {}

impl Fobwatch {
    /// Creates the provider.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }
}

impl ServiceProvider for Fobwatch {
    fn config(&self, config: &mut Config, env: &Env) {
        config.discover(env!("CARGO_CRATE_NAME"), env);
    }

    fn register(&self, app: &mut Registrar) {
        app.migrations().add(migrations());
    }

    async fn boot(&self, app: &Container) -> laravel::Result<()> {
        app.config().section::<FobwatchConfig>().check()
    }
}
