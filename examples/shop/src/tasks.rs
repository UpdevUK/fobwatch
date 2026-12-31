//! The tasks that the example starts with. People create them on the pages; code can do it as well.

use fobwatch::models::{NotifyOn, Task};
use fobwatch::timing::{ClockTime, Weekday};
use fobwatch::{Arguments, TaskSettings, Timing, tasks};
use laravel::console::clap;

/// Create the tasks of the example, unless there are some
#[derive(Debug, clap::Parser)]
#[command(name = "example:tasks")]
pub(crate) struct Create {}

#[laravel::console::command]
impl Create {
    async fn handle(self) -> laravel::Result<()> {
        if Task::query().exists().await? {
            return Ok(());
        }
        for settings in settings()? {
            tasks::create(settings, "the example").await?;
        }

        Ok(())
    }
}

fn settings() -> laravel::Result<Vec<TaskSettings>> {
    let time = |text: &str| text.parse::<ClockTime>();
    let operations = |settings| TaskSettings {
        prevent_overlap: true,
        notify_on: NotifyOn::Failure,
        email: Some("ops@example.com".into()),
        ..settings
    };

    Ok(vec![
        TaskSettings::new("Fetch new orders", "orders:fetch", Timing::every_minutes(1)),
        operations(TaskSettings {
            arguments: Arguments::new()
                .with("recipient", "sales@example.com")
                .with("region", "North")
                .with("region", "South")
                .with("api_token", "example-token"),
            ..TaskSettings::new(
                "Send the weekly sales report",
                "reports:sales",
                Timing::at([time("09:00")?]).on([Weekday::Monday]),
            )
        }),
        operations(TaskSettings {
            arguments: Arguments::new().with("keep", 14),
            ..TaskSettings::new("Back up the database", "backups:database", Timing::at([time("02:30")?]))
        }),
        operations(TaskSettings::new(
            "Fetch exchange rates",
            "rates:fetch",
            Timing::hourly_at([5]).on_weekdays(),
        )),
        operations(TaskSettings {
            arguments: Arguments::new().with("after", 14),
            ..TaskSettings::new(
                "Remind customers of unpaid invoices",
                "invoices:remind",
                Timing::at([time("08:00")?]).on([Weekday::Monday, Weekday::Thursday]),
            )
        }),
        TaskSettings::new("Delete temporary files", "files:clear", Timing::every_minutes(15)),
        operations(TaskSettings {
            arguments: Arguments::new().with("index", "products"),
            enabled: false,
            ..TaskSettings::new(
                "Rebuild the search index",
                "search:rebuild",
                Timing::at([time("23:00")?]).on_last_day(),
            )
        }),
    ])
}
