use laravel::console::{Console, clap};

use super::{in_words, operator};
use crate::{FobwatchConfig, moment, tasks};

/// Keep all tasks from starting when they are due
#[derive(Debug, clap::Parser)]
#[command(name = "fobwatch:pause")]
pub(super) struct Pause {
    /// When they start again on their own, such as "+30 minutes" or "2026-10-08 09:00". Add a time zone to a date if it
    /// isn't FOBWATCH_TIMEZONE
    #[arg(long)]
    until: Option<String>,
}

#[laravel::console::command]
impl Pause {
    async fn handle(self, console: &mut Console) -> laravel::Result<()> {
        let zone = laravel::config().section::<FobwatchConfig>().timezone.clone();
        let until = self
            .until
            .map(|until| {
                let now = laravel::now().timestamp();
                moment::read_ahead(&until, now, &zone).unwrap_or_else(|| moment::read(&until, &zone))
            })
            .transpose()
            .map_err(laravel::Error::msg)?;
        let pause = tasks::pause(until, operator()).await.map_err(in_words)?;
        console.success(match pause.until {
            Some(until) => format!("All tasks are paused until {}.", moment::show(until, &zone)),
            None => "All tasks are paused until you run `fobwatch:resume`.".to_owned(),
        });

        Ok(())
    }
}

/// Let all tasks start again when they are due
#[derive(Debug, clap::Parser)]
#[command(name = "fobwatch:resume")]
pub(super) struct Resume {}

#[laravel::console::command]
impl Resume {
    async fn handle(self, console: &mut Console) -> laravel::Result<()> {
        if tasks::resume(operator()).await? {
            console.success("The tasks start again when they are due.");
        } else {
            console.info("The tasks aren't paused.");
        }

        Ok(())
    }
}
