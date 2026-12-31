use laravel::console::{Console, clap};

use crate::commands::Catalogue;
use crate::models::Task;
use crate::outlook::Starts;
use crate::{FobwatchConfig, in_code, moment, tasks, words};

/// List all tasks, also the ones that the application schedules in code
#[derive(Debug, clap::Parser)]
#[command(name = "fobwatch:list")]
pub(super) struct List {}

#[laravel::console::command]
impl List {
    async fn handle(self, console: &mut Console) -> laravel::Result<()> {
        let now = laravel::now().timestamp();
        let pause = tasks::current_pause().await?;
        let starts = Starts::new(pause.as_ref(), now);
        let catalogue = Catalogue::current();
        let mut rows: Vec<[String; 5]> = Vec::new();
        for task in Task::query().order_by(Task::id.asc()).get().await? {
            let command = task.arguments().map_or_else(
                |_| task.command.clone(),
                |arguments| catalogue.command_line(&task.command, &arguments),
            );
            let schedule = task
                .timing()
                .map_or_else(|_| "Unknown".to_owned(), |timing| timing.to_string());
            rows.push([
                task.id.to_string(),
                words::next(&starts.next(&task), &task.timezone),
                format!("{schedule} ({})", task.timezone),
                command,
                task.description,
            ]);
        }

        let timezone = laravel::config().section::<FobwatchConfig>().timezone.clone();
        let in_code = in_code::tasks().await;
        if in_code.is_none() {
            console.warn(
                "The tasks scheduled in code are missing, because `schedule:list` failed. The log has the reason.",
            );
        }
        for task in in_code.unwrap_or_default() {
            rows.push([
                "code".to_owned(),
                task.next(&timezone),
                format!("{} (UTC)", task.timing),
                String::new(),
                task.name,
            ]);
        }

        if rows.is_empty() {
            console.info("There are no tasks yet.");
        } else {
            console.table(["Task", "Next run", "Schedule", "Command", "Description"], rows);
        }
        if let Some(pause) = pause {
            console.warn(match pause.until {
                Some(until) => format!("All tasks are paused until {}.", moment::show(until, &timezone)),
                None => "All tasks are paused until you run `fobwatch:resume`.".to_owned(),
            });
        }

        Ok(())
    }
}
