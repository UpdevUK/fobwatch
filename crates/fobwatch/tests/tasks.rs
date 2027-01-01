//! Creating, changing and deleting tasks from code.
#![allow(clippy::unwrap_used, clippy::panic, reason = "a failed unwrap fails the test")]

mod support;

use fobwatch::events::{TaskCreated, TaskDeleted, TaskDeleting, TaskDisabled, TaskEnabled, TaskSaving, TaskUpdated};
use fobwatch::models::{NotifyOn, Run, Task};
use fobwatch::timing::ClockTime;
use fobwatch::{Arguments, ChangedBy, Fobwatch, TaskSettings, Timing, tasks};
use laravel::Application;
use laravel::db;
use laravel::event::{self, Event};
use laravel::prelude::StatusCode;
use laravel::validation::{ValidationError, invalid};

support::on_each_database! {
    creates_a_task
    keeps_secrets_encrypted
    names_every_mistake
    tidies_what_people_type
    refuses_a_timing_that_never_runs
    replaces_all_settings
    switches_a_task_on_and_off
    deletes_a_task_with_its_runs
    says_that_a_task_is_missing
    tells_the_application
}

fn report() -> TaskSettings {
    TaskSettings {
        arguments: Arguments::new().with("recipient", "Ada").with("api_token", "t0ps3cret"),
        ..TaskSettings::new("Daily report", "demo:report", Timing::every_minutes(5))
    }
}

/// The message for each field.
fn messages(result: Result<Task, ValidationError>) -> Vec<(String, String)> {
    let Err(ValidationError::Invalid(found)) = result else {
        panic!("{result:?}");
    };

    found
        .errors()
        .iter()
        .map(|(field, messages)| (field.clone(), messages.join(" ")))
        .collect()
}

async fn creates_a_task(_: Application) -> laravel::Result<()> {
    let by = ChangedBy::new("Grace Hopper").with_id(12);
    let created = tasks::create(report(), &by).await?;

    let task = Task::find_or_fail(created.id).await?;
    assert_eq!(serde_json::to_value(&task)?, serde_json::to_value(&created)?);
    assert_eq!(task.settings()?, report());
    assert_eq!(
        (task.description.as_str(), task.command.as_str()),
        ("Daily report", "demo:report")
    );
    assert!(task.enabled && !task.prevent_overlap && !task.every_server && !task.has_slack());
    assert_eq!(
        (task.time_limit_minutes, task.keep_runs, task.keep_days),
        (Some(60), Some(100), None)
    );
    assert_eq!((task.notify_on, task.timezone.as_str()), (NotifyOn::EveryRun, "UTC"));
    for (id, name) in [
        (&task.created_by_id, &task.created_by_name),
        (&task.updated_by_id, &task.updated_by_name),
    ] {
        assert_eq!((id.as_deref(), name.as_deref()), (Some("12"), Some("Grace Hopper")));
    }

    Ok(())
}

async fn keeps_secrets_encrypted(_: Application) -> laravel::Result<()> {
    let address = "https://hooks.slack.com/services/T0/B0/t0ps3cret";
    let settings = TaskSettings {
        slack_webhook: Some(address.into()),
        ..report()
    };
    let shown = format!("{settings:?}");
    let task = tasks::create(settings, "setup").await?;

    let stored: Vec<(String, String)> = db::query!("SELECT arguments, slack_webhook FROM fobwatch_tasks")
        .select_as()
        .await?;
    for text in [&stored[0].0, &stored[0].1, &shown, &serde_json::to_string(&task)?] {
        assert!(!text.contains("t0ps3cret") && !text.contains("Ada"), "{text}");
    }
    assert!(task.has_slack());
    assert_eq!(task.settings()?.slack_webhook.as_deref(), Some(address));

    Ok(())
}

async fn names_every_mistake(_: Application) -> laravel::Result<()> {
    let settings = TaskSettings {
        description: "  ".into(),
        arguments: Arguments::new().with("days", "many").with("gone", 1),
        timing: Timing::cron("99 * * * *"),
        time_limit_minutes: Some(0),
        keep_runs: Some(4_000_000_000),
        email: Some("nobody".into()),
        phone: Some("07700 900123".into()),
        slack_webhook: Some("http://hooks.slack.com/services/1".into()),
        ..report()
    };
    let found = messages(tasks::create(settings, "test").await);
    let fields: Vec<_> = found.iter().map(|(field, _)| field.as_str()).collect();
    assert_eq!(
        fields,
        [
            "description",
            "arguments",
            "arguments.recipient",
            "arguments.days",
            "timing",
            "time_limit_minutes",
            "keep_runs",
            "phone",
            "email",
            "slack_webhook",
        ]
    );
    let message = |field| &found.iter().find(|(name, _)| name == field).unwrap().1;
    assert_eq!(message("arguments.recipient"), "Fill this in.");
    assert_eq!(
        message("time_limit_minutes"),
        "Enter a whole number from 1 to 527040, or leave it blank."
    );
    assert_eq!(message("email"), "This isn't an email address.");

    let found = messages(
        tasks::create(
            TaskSettings {
                command: String::new(),
                ..report()
            },
            "test",
        )
        .await,
    );
    assert_eq!(found, [("command".into(), "Choose a command.".into())]);
    let settings = TaskSettings {
        command: "migrate:fresh".into(),
        timezone: "Europe/Londn".into(),
        ..report()
    };
    let found = messages(tasks::create(settings, "test").await);
    assert_eq!(
        found,
        [
            (
                "command".into(),
                "The command migrate:fresh isn't allowed here. A developer can allow it.".into()
            ),
            ("timezone".into(), "There is no time zone called Europe/Londn.".into()),
        ]
    );
    assert_eq!(Task::query().count().await?, 0);

    Ok(())
}

async fn tidies_what_people_type(_: Application) -> laravel::Result<()> {
    let settings = TaskSettings {
        description: " Report ".into(),
        timezone: "europe/london".into(),
        email: Some(" sales@example.com ".into()),
        slack_webhook: Some(" ".into()),
        ..report()
    };
    let mut task = tasks::create(settings, "test").await?;
    assert_eq!(
        (task.description.as_str(), task.timezone.as_str()),
        ("Report", "Europe/London")
    );
    assert_eq!(task.email.as_deref(), Some("sales@example.com"));
    assert!(!task.has_slack());

    // Totem wants the digits only, and people write numbers in many ways.
    for typed in ["447700900123", "+44 7700 900123", "0044 (7700) 900-123"] {
        let settings = TaskSettings {
            phone: Some(typed.into()),
            ..report()
        };
        task = tasks::update(task.id, settings, "test").await?;
        assert_eq!(task.phone.as_deref(), Some("+447700900123"), "{typed}");
    }

    Ok(())
}

async fn refuses_a_timing_that_never_runs(_: Application) -> laravel::Result<()> {
    let noon = ClockTime::new(12, 0).unwrap();
    let never = Timing::at([noon]).on_month_days([30]).in_months([2]);
    let found = messages(
        tasks::create(
            TaskSettings {
                timing: never,
                ..report()
            },
            "test",
        )
        .await,
    );
    assert_eq!(
        found,
        [(
            "timing".into(),
            "With these settings it wouldn't run in the next four years.".into()
        )]
    );

    Ok(())
}

async fn replaces_all_settings(_: Application) -> laravel::Result<()> {
    let first = tasks::create(report(), "Ada").await?;
    let settings = TaskSettings {
        prevent_overlap: true,
        time_limit_minutes: None,
        keep_days: Some(14),
        notify_on: NotifyOn::Failure,
        ..TaskSettings::new("Clean up", "demo:clear", Timing::cron("0 3 * * *"))
    };
    tasks::update(first.id, settings.clone(), ChangedBy::new("Grace").with_id(2)).await?;

    let task = Task::find_or_fail(first.id).await?;
    assert_eq!(task.settings()?, settings);
    assert!(task.arguments()?.is_empty());
    assert_eq!((task.uuid, task.created_at), (first.uuid, first.created_at));
    assert_eq!(
        (task.created_by_name.as_deref(), task.created_by_id.as_deref()),
        (Some("Ada"), None)
    );
    assert_eq!(
        (task.updated_by_name.as_deref(), task.updated_by_id.as_deref()),
        (Some("Grace"), Some("2"))
    );

    Ok(())
}

async fn switches_a_task_on_and_off(_: Application) -> laravel::Result<()> {
    let id = tasks::create(report(), "Ada").await?.id;
    assert!(!tasks::disable(id, "Grace").await?.enabled);
    let task = Task::find_or_fail(id).await?;
    assert_eq!((task.enabled, task.updated_by_name.as_deref()), (false, Some("Grace")));
    assert!(tasks::enable(id, "Ada").await?.enabled);

    // The command is gone since, and the arguments come from an older key.
    db::query!("UPDATE fobwatch_tasks SET command = 'demo:gone' WHERE id = {id}")
        .update()
        .await?;
    assert!(!tasks::disable(id, "Ada").await?.enabled);
    let found = messages(tasks::enable(id, "Ada").await);
    assert_eq!(found[0].1, "The application has no command called demo:gone.");
    db::query!("UPDATE fobwatch_tasks SET arguments = 'broken' WHERE id = {id}")
        .update()
        .await?;
    let found = messages(tasks::enable(id, "Ada").await);
    assert_eq!(found[0].0, "enabled");
    assert!(found[0].1.contains("can't be read"), "{found:?}");
    assert!(!Task::find_or_fail(id).await?.enabled);

    Ok(())
}

async fn deletes_a_task_with_its_runs(_: Application) -> laravel::Result<()> {
    let (gone, kept) = (
        tasks::create(report(), "Ada").await?.id,
        tasks::create(report(), "Ada").await?.id,
    );
    let now = laravel::now().timestamp();
    for id in [gone, kept] {
        db::query!(
            "INSERT INTO fobwatch_runs (task_id, kind, command, command_line, status, created_at, updated_at)
             VALUES ({id}, 'manual', 'demo:report', 'demo:report', 'succeeded', {now}, {now})"
        )
        .insert()
        .await?;
    }

    tasks::delete(gone, "Ada").await?;

    let left: Vec<_> = Task::query().get().await?.iter().map(|task| task.id).collect();
    assert_eq!(left, [kept]);
    let runs: Vec<_> = Run::query().get().await?.iter().map(|run| run.task_id).collect();
    assert_eq!(runs, [Some(kept)]);

    Ok(())
}

async fn says_that_a_task_is_missing(_: Application) -> laravel::Result<()> {
    for result in [
        tasks::update(99, report(), "Ada").await.map(drop),
        tasks::enable(99, "Ada").await.map(drop),
        tasks::disable(99, "Ada").await.map(drop),
        tasks::delete(99, "Ada").await,
    ] {
        let Err(ValidationError::Failed(error)) = result else {
            panic!("{result:?}");
        };
        assert_eq!(error.status(), StatusCode::NOT_FOUND);
    }

    Ok(())
}

async fn tells_the_application(_: Application) -> laravel::Result<()> {
    let events = event::fake();
    let id = tasks::create(report(), "Ada").await?.id;
    tasks::update(
        id,
        TaskSettings {
            keep_runs: None,
            ..report()
        },
        "Grace",
    )
    .await?;
    tasks::disable(id, "Ada").await?;
    // Nothing changes, so there is nothing to tell.
    tasks::disable(id, "Ada").await?;
    tasks::enable(id, "Ada").await?;
    // The form switches tasks on and off with all the other settings.
    let off = TaskSettings {
        enabled: false,
        ..report()
    };
    tasks::update(id, off, "Grace").await?;
    tasks::delete(id, "Ada").await?;

    events.assert_dispatched_times::<TaskSaving>(5);
    assert_eq!(events.dispatched::<TaskSaving>()[0].task_id, None);
    events.assert_dispatched_where::<TaskCreated>(|event| event.task_id == id && event.by.name() == "Ada");
    events.assert_dispatched_where::<TaskUpdated>(|event| event.by.name() == "Grace");
    events.assert_dispatched_times::<TaskUpdated>(2);
    events.assert_dispatched_times::<TaskDisabled>(2);
    events.assert_dispatched_where::<TaskDisabled>(|event| event.by.name() == "Grace");
    events.assert_dispatched_times::<TaskEnabled>(1);
    events.assert_dispatched_times::<TaskDeleting>(1);
    events.assert_dispatched_where::<TaskDeleted>(|event| event.description == "Daily report");

    Ok(())
}

/// An application whose listeners refuse some changes and fail after others.
fn strict() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_providers(|providers| {
            providers.add(Fobwatch::new().allow_commands(["demo:*"]));
        })
        .with_commands(|commands, _| support::commands::add(commands))
        .with_config(|config, _| {
            config.database.default = "app".into();
            config.database.add_connection("app", support::sqlite());
        })
        .with_events(|events, _| {
            events.listen(async |event: Event<TaskSaving>| {
                if event.command == "demo:report" && !event.enabled {
                    invalid!(enabled => "The report has to stay on.");
                }
                Ok(())
            });
            events.listen(async |_: Event<TaskDeleting>| -> laravel::Result<()> {
                Err(laravel::Error::msg("Nothing is deleted here."))
            });
            events.listen(async |_: Event<TaskCreated>| -> laravel::Result<()> {
                Err(laravel::Error::msg("The audit log is full."))
            });
        })
        .create()
}

#[tokio::test]
async fn a_listener_can_refuse_a_change() -> laravel::Result<()> {
    let app = strict();
    laravel::testing::MakesConsoleRequests::command(&app, "migrate")
        .await
        .assert_successful();
    app.scope(async || {
        // The listener of `TaskCreated` fails, but by then the task is saved.
        let id = tasks::create(report(), "Ada").await?.id;

        let found = messages(tasks::disable(id, "Ada").await);
        assert_eq!(found, [("enabled".into(), "The report has to stay on.".into())]);
        let found = messages(
            tasks::create(
                TaskSettings {
                    enabled: false,
                    ..report()
                },
                "Ada",
            )
            .await,
        );
        assert_eq!(found[0].0, "enabled");
        let refused = tasks::delete(id, "Ada").await;
        assert!(matches!(&refused, Err(ValidationError::Failed(error)) if error.to_string().contains("Nothing")));

        let tasks = Task::query().get().await?;
        assert!(tasks.len() == 1 && tasks[0].enabled);
        Ok(())
    })
    .await
}
