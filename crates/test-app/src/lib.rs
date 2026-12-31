//! An application that uses Fobwatch. The tests start it as a process of its own, to see how it reacts to signals, to
//! other processes and to its own end.

use std::time::Duration;

use fobwatch::Fobwatch;
use fobwatch::events::RunFinished;
use fobwatch::models::RunStatus;
use laravel::Application;
use laravel::console::{Console, clap};
use laravel::event::Event;
use laravel::foundation::ApplicationBuilder;

/// The application, ready to run or to be tested.
pub fn configure() -> ApplicationBuilder {
    Application::configure()
        .with_providers(|providers| {
            providers.add(Fobwatch::new().allow_commands(["demo:*"]));
        })
        .with_commands(|commands, _| {
            commands.add::<Count>().add::<Panic>();
        })
        .with_schedule(|schedule, _| {
            // A task of the application's own, next to the one of Fobwatch.
            if let Some(seconds) = std::env::var("CALLBACK_SECONDS")
                .ok()
                .and_then(|value| value.parse().ok())
            {
                schedule
                    .call(move || tokio::time::sleep(Duration::from_secs(seconds)))
                    .name("callback");
            }
        })
        .with_events(|events, _| {
            // A listener that takes its time when a run was skipped.
            if let Some(seconds) = std::env::var("LISTENER_SECONDS")
                .ok()
                .and_then(|value| value.parse().ok())
            {
                events.listen(move |event: Event<RunFinished>| async move {
                    if event.status == RunStatus::Skipped {
                        tokio::time::sleep(Duration::from_secs(seconds)).await;
                    }
                });
            }
        })
}

/// Count slowly
#[derive(Debug, clap::Parser)]
#[command(name = "demo:count")]
struct Count {
    /// The last number
    #[arg(long, default_value_t = 3)]
    to: u32,
    /// The pause between two numbers, in milliseconds
    #[arg(long, default_value_t = 100)]
    pause: u64,
    /// The exit code at the end
    #[arg(long, default_value_t = 0)]
    code: u8,
}

#[laravel::console::command]
impl Count {
    async fn handle(self, console: &mut Console) -> laravel::Result<u8> {
        for number in 1..=self.to {
            console.line(number.to_string());
            if number % 2 == 0 {
                console.error(format!("{number} is even"));
            }
            tokio::time::sleep(Duration::from_millis(self.pause)).await;
        }

        Ok(self.code)
    }
}

/// End badly
#[derive(Debug, clap::Parser)]
#[command(name = "demo:panic")]
struct Panic {}

#[laravel::console::command]
impl Panic {
    async fn handle(self) -> laravel::Result<()> {
        panic!("this command always panics")
    }
}

/// The examples in the README and the guide. They are compiled with the documentation tests, so that they stay right.
#[cfg(doctest)]
mod guide {
    macro_rules! compile {
        ($($page:ident $file:literal),* $(,)?) => {
            $(#[doc = include_str!($file)] struct $page;)*
        };
    }

    compile! {
        Readme "../../../README.md",
        Access "../../../docs/access.md",
        Code "../../../docs/code.md",
        Commands "../../../docs/commands.md",
        Deployment "../../../docs/deployment.md",
        FirstTask "../../../docs/first-task.md",
        FromTotem "../../../docs/from-totem.md",
        ImportExport "../../../docs/import-export.md",
        Installation "../../../docs/installation.md",
        Messages "../../../docs/messages.md",
        Runs "../../../docs/runs.md",
        Schedules "../../../docs/schedules.md",
        Settings "../../../docs/settings.md",
        Troubleshooting "../../../docs/troubleshooting.md",
    }
}
