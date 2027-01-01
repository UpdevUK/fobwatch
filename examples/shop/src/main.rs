//! The back office of a shop that doesn't exist, with Fobwatch in it.
//!
//! `cargo run -p fobwatch-example` prepares a database with a few tasks, and starts the pages and the scheduler. With
//! arguments, it is the console of the application: `cargo run -p fobwatch-example -- fobwatch:list`.

mod commands;
mod start;
mod tasks;

use std::process::ExitCode;

use fobwatch::Fobwatch;
use laravel::Application;
use laravel::foundation::ApplicationBuilder;

fn main() -> ExitCode {
    let result = if std::env::args().len() == 1 {
        start::everything()
    } else {
        start::environment().map(|environment| configure().with_envs(environment).run())
    };

    result.unwrap_or_else(|error| {
        eprintln!("The example can't start: {error}");
        ExitCode::FAILURE
    })
}

fn configure() -> ApplicationBuilder {
    Application::configure()
        .with_providers(|providers| {
            providers.add(Fobwatch::new().allow_commands([
                "backups:*",
                "files:*",
                "invoices:*",
                "orders:*",
                "rates:*",
                "reports:*",
                "search:*",
            ]));
        })
        .with_commands(|commands, _| commands::add(commands))
        .with_schedule(|schedule, _| {
            // Tasks in code and tasks on the pages work side by side.
            schedule
                .command("cache:prune")
                .name("Delete expired cache entries")
                .daily_at("03:30");
        })
}

#[cfg(test)]
mod tests {
    use fobwatch::models::Task;
    use laravel::testing::prelude::*;

    /// Without this, a change of Fobwatch could break the example, and nobody would see it before a newcomer does.
    #[tokio::test]
    async fn the_example_creates_its_tasks_once() {
        let app = super::configure()
            .for_testing(env!("CARGO_MANIFEST_DIR"))
            .with_env("DB_CONNECTION", "sqlite")
            .with_env("DATABASE_URL", "sqlite::memory:")
            .create();
        app.command("migrate").await.assert_successful();
        for _ in 0..2 {
            app.command("example:tasks").await.assert_successful();
        }

        app.scope(async || assert_eq!(Task::query().count().await.unwrap_or_default(), 7))
            .await;
        app.command("orders:fetch").await.assert_successful();
    }
}
