# Tasks and events in code

You can create, change, run, stop and pause tasks from code, as on the pages. For import and export, use the [console commands](commands.md). The [API documentation](https://docs.rs/fobwatch) describes each type.

## Create a task

Settings that you leave out have the same defaults as in the form:

```rust
use fobwatch::models::{NotifyOn, Task};
use fobwatch::timing::Weekday;
use fobwatch::{Arguments, TaskSettings, Timing, tasks};

async fn weekly_report() -> laravel::Result<Task> {
    let monday_morning = Timing::at(["09:00".parse()?]).on([Weekday::Monday]);
    let task = tasks::create(
        TaskSettings {
            arguments: Arguments::new()
                .with("recipient", "sales@example.com")
                .with("days", 14)
                .flag("dry_run"),
            timezone: "Europe/London".into(),
            prevent_overlap: true,
            email: Some("ops@example.com".into()),
            notify_on: NotifyOn::Failure,
            ..TaskSettings::new("Send the weekly sales report", "reports:sales", monday_morning)
        },
        "the setup command",
    )
    .await?;

    Ok(task)
}
```

Use the command's field names as argument names, such as `dry_run`. For an argument that takes several values, call `with` once per value.

The last parameter is the name that the pages show for whoever made the change. `ChangedBy::new("Amira Khan").with_id(7)` stores the user's ID as well.

The settings are validated as in the form. A command that isn't allowed, an invalid argument or a schedule that never runs returns a `ValidationError` with messages for each field.

## Schedules

```rust
use fobwatch::Timing;
use fobwatch::timing::Weekday;

fn timings() -> Result<Vec<Timing>, fobwatch::TimingError> {
    Ok(vec![
        // Every five minutes in office hours.
        Timing::every_minutes(5).on_weekdays().between("09:00".parse()?, "17:30".parse()?),
        // Twice an hour, but not at night.
        Timing::hourly_at([0, 30]).not_between("22:00".parse()?, "06:00".parse()?),
        // At 17:00 on Fridays in December.
        Timing::at(["17:00".parse()?]).on([Weekday::Friday]).in_months([12]),
        // On the 1st and on the last day of each month.
        Timing::at(["06:00".parse()?]).on_month_days([1]).on_last_day(),
        Timing::cron("0 8 * * MON#1"),
    ])
}
```

To list the next runs of a timing, turn it into a plan for a time zone:

```rust
use fobwatch::Timing;

fn next_five() -> Result<(), fobwatch::TimingError> {
    let plan = Timing::cron("0 8 * * MON-FRI").plan("Europe/London")?;
    for run in plan.upcoming(laravel::now().timestamp()).take(5) {
        println!("{}", run.at);
    }

    Ok(())
}
```

## Change a task

`update` replaces all the settings, so start from the current ones:

```rust
use fobwatch::models::Task;
use fobwatch::tasks;

async fn give_it_more_time(id: i64) -> laravel::Result<()> {
    let mut settings = Task::find_or_fail(id).await?.settings()?;
    settings.time_limit_minutes = Some(180);
    tasks::update(id, settings, "the setup command").await?;

    Ok(())
}
```

## Other functions

| Function in `fobwatch::tasks` | What it does |
|---|---|
| `enable(id, by)`, `disable(id, by)` | Switches a task on or off |
| `delete(id, by)` | Deletes a task and its history, and stops it if it's running |
| `run_now(id, by)` | Adds a manual run. The function returns before the scheduler starts it |
| `run_once(OneOff::new("backups:database"), by)` | Runs a command once, without a task. `OneOff` also has fields for its arguments and its time limit |
| `stop_run(run_id, by)` | Stops a run |
| `pause(until, by)`, `resume(by)`, `current_pause()` | Pauses all tasks, ends the pause, or returns the current one |

## Read the history

`Task`, `Run`, `RunOutput`, `Server` and `Pause` are models. This finds the runs that failed in the last 24 hours:

```rust
use fobwatch::models::{Run, RunStatus};
use laravel::time::ToSpan;

async fn failures() -> laravel::Result<Vec<Run>> {
    let yesterday = laravel::now().timestamp() - 24.hours();

    Run::query()
        .filter(Run::status.is_in([
            RunStatus::Failed,
            RunStatus::TimedOut,
            RunStatus::CouldNotStart,
            RunStatus::Lost,
        ]))
        .filter(Run::created_at.gt(yesterday))
        .order_by(Run::id.desc())
        .get()
        .await
}
```

Use the models only to read. If you write to them directly, nothing is validated and no event is sent.

## Events

| Event | When |
|---|---|
| `TaskSaving`, `TaskDeleting` | Before a task is saved or deleted. A listener can refuse it |
| `TaskCreated`, `TaskUpdated`, `TaskDeleted` | After a task has been created, changed or deleted |
| `TaskEnabled`, `TaskDisabled` | After a task has been switched on or off |
| `TasksPaused`, `TasksResumed` | After somebody has paused or resumed all tasks. A pause that ends on its own sends nothing |
| `RunStarted` | Before the command of a run starts. If the command isn't allowed any more or its arguments are invalid, only `RunFinished` is sent |
| `RunFinished` | When a run has ended, been skipped, or been stopped while it was waiting. If a task is deleted while it runs, this isn't sent |

Put listeners in `src/listeners`, where Laravel discovers them. The ones for runs are called in the process of the scheduler, so what they log goes to [the scheduler's log](deployment.md#logs).

### Send results to another service

```rust
use fobwatch::events::RunFinished;
use fobwatch::models::Run;
use laravel::event::{Event, listener};

#[listener]
async fn tell_the_team(event: Event<RunFinished>) -> laravel::Result<()> {
    if event.status.is_failure() {
        let run = Run::find_or_fail(event.run_id).await?;
        let reason = run.reason.unwrap_or_else(|| match run.exit_code {
            Some(code) => format!("exit code {code}"),
            None => format!("{:?}", run.status),
        });
        tracing::error!("{} failed: {reason}", run.command_line);
    }

    Ok(())
}
```

If the server of a lost run comes back, `RunFinished` is sent a second time with the real result.

The events don't include the output or the arguments, because those can be private. Load the `Run` or its `RunOutput` if you need them.

### Refuse a change

A listener for `TaskSaving` can enforce your own rules. The form shows the message next to the field:

```rust
use fobwatch::events::TaskSaving;
use laravel::event::{Event, listener};
use laravel::validation::invalid;

#[listener]
async fn keep_backups_on(event: Event<TaskSaving>) -> laravel::Result<()> {
    if event.command == "backups:database" && !event.enabled {
        invalid!(enabled => "The backup has to stay on.");
    }

    Ok(())
}
```

## Tests

`notification::fake()` captures messages instead of sending them:

```rust
use fobwatch::notifications::RunReport;
use laravel::notification;

async fn somebody_hears_about_failures() {
    let notifications = notification::fake();

    // Run the task here.

    notifications.assert_sent_where::<RunReport>(|sent| {
        sent.mail()
            .is_some_and(|mail| mail.subject() == "Send the weekly sales report failed")
    });
}
```

Fobwatch runs a command by starting the application's own binary, and in a test that is the test binary. If a test runs `schedule:run` with a due task, point the provider in `src/app.rs` at the real one. Cargo sets this variable for integration tests, in the `tests` folder:

```rust
use fobwatch::Fobwatch;
use laravel::Application;

Application::configure().with_providers(|providers| {
    let mut fobwatch = Fobwatch::new().allow_commands(["reports:*"]);
    if let Some(binary) = std::env::var_os("CARGO_BIN_EXE_your-app") {
        fobwatch = fobwatch.binary(binary);
    }
    providers.add(fobwatch);
});
```

The command then runs for real, in its own process. It reads its settings from the environment and `.env`, not from the test, so make sure that it can't reach a database that matters.
