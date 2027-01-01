//! Exporting tasks to a file, importing them from one, and listing them.
#![allow(clippy::unwrap_used, clippy::panic, reason = "a failed unwrap fails the test")]

mod support;

use fobwatch::events::{TaskCreated, TaskSaving, TaskUpdated};
use fobwatch::models::{NotifyOn, Task};
use fobwatch::timing::{ClockTime, Weekday};
use fobwatch::{Arguments, TaskSettings, Timing, tasks};
use laravel::Application;
use laravel::console::{Console, clap};
use laravel::db;
use laravel::event::{self, Event};
use laravel::http::client::Attachment;
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use laravel::validation::invalid;
use serde_json::Value;

support::on_each_database! {
    exports_tasks_without_their_secrets
    imports_into_an_empty_database
    changes_nothing_the_second_time
    keeps_what_belongs_to_this_environment
    names_what_would_change
    knows_equal_schedules
    shows_a_file_before_it_saves
    starts_over_if_the_tasks_change_meanwhile
    imports_from_the_command_line
    lists_the_tasks
}

fn report() -> TaskSettings {
    TaskSettings {
        arguments: Arguments::new()
            .with("recipient", "Ada")
            .with("api_token", "t0ps3cret")
            .flag("dry_run"),
        timezone: "Europe/London".into(),
        prevent_overlap: true,
        time_limit_minutes: None,
        keep_runs: None,
        keep_days: Some(30),
        notify_on: NotifyOn::FailureAndRecovery,
        email: Some("ada@example.com".into()),
        phone: Some("+447700900123".into()),
        slack_webhook: Some("https://hooks.slack.com/services/hidden".into()),
        ..TaskSettings::new(
            "Weekly report",
            "demo:report",
            Timing::at([ClockTime::new(8, 0).unwrap()]).on_weekdays(),
        )
    }
}

fn clear() -> TaskSettings {
    TaskSettings::new("Clear old files", "demo:clear", Timing::every_minutes(5))
}

/// The file that the page exports.
async fn exported(app: &Application) -> Value {
    let file = app.get("/fobwatch/export").await;
    file.assert_ok().assert_download("fobwatch-tasks.json");

    serde_json::from_str(&file.text()).unwrap()
}

async fn delete_all() -> laravel::Result<()> {
    for task in Task::all().await? {
        tasks::delete(task.id, "Ada").await?;
    }

    Ok(())
}

/// Sends a file to the page.
async fn upload(app: &Application, file: &Value) -> TestResponse {
    app.post("/fobwatch/import")
        .attach("file", Attachment::from_data(file.to_string(), "tasks.json"))
        .await
}

/// Sends the page back that shows a file, with more fields.
async fn confirm(app: &Application, page: &TestResponse, fields: &[(&str, &str)]) -> TestResponse {
    let hidden = |name: &str| page.view_data(name).and_then(Value::as_str).unwrap().to_owned();
    let (text, seen) = (hidden("text"), hidden("seen"));
    let mut form = vec![("text", text.as_str()), ("seen", seen.as_str())];
    form.extend(fields);

    app.post("/fobwatch/import").form(form).await
}

async fn exports_tasks_without_their_secrets(app: Application) -> laravel::Result<()> {
    let task = tasks::create(report(), "Grace").await?;
    tasks::create(clear(), "Grace").await?;

    let file = exported(&app).await;
    assert_eq!(file["fobwatch"], 1);
    assert_eq!(file["tasks"].as_array().unwrap().len(), 2);
    assert_eq!(
        file["tasks"][0],
        json!({
            "uuid": task.uuid,
            "description": "Weekly report",
            "command": "demo:report",
            "arguments": {"dry_run": [], "recipient": ["Ada"]},
            "timing": {"rule": {
                "kind": "parts",
                "every": {"day_at": ["08:00"]},
                "days": {"week": ["monday", "tuesday", "wednesday", "thursday", "friday"]},
            }},
            "timezone": "Europe/London",
            "enabled": true,
            "prevent_overlap": true,
            "every_server": false,
            "time_limit_minutes": null,
            "keep_runs": null,
            "keep_days": 30,
            "notify_on": "failure_and_recovery",
            "email": "ada@example.com",
            "phone": "+447700900123",
            "left_out": {"arguments": ["api_token"], "slack_webhook": true},
        })
    );
    assert_eq!(file["tasks"][1].get("left_out"), None);
    let text = file.to_string();
    assert!(!text.contains("t0ps3cret") && !text.contains("hooks.slack.com"));
    // Nothing in it changes unless a task does.
    assert_eq!(exported(&app).await, file);

    Ok(())
}

async fn imports_into_an_empty_database(app: Application) -> laravel::Result<()> {
    let before = tasks::create(report(), "Grace").await?;
    tasks::create(clear(), "Grace").await?;
    let file = exported(&app).await;
    delete_all().await?;

    let events = event::fake();
    let page = upload(&app, &file).await;
    page.assert_ok()
        .assert_view_has("lines.0.new", true)
        .assert_view_has("lines.0.ticked", true)
        .assert_view_has(
            "lines.0.missing",
            json!([
                {"argument": "api_token", "label": "Api token", "list": false, "required": false},
                {"argument": null, "label": "Slack webhook URL", "list": false, "required": false},
            ]),
        )
        .assert_see("Weekly report")
        .assert_see("At 08:00, Monday to Friday (Europe/London)");
    assert_eq!(Task::query().count().await?, 0);
    confirm(
        &app,
        &page,
        &[
            ("take[0]", "on"),
            ("take[1]", "on"),
            ("secrets[0][api_token]", "0ther"),
            ("slack[0]", "https://hooks.slack.com/services/other"),
        ],
    )
    .await
    .assert_redirect_to("/fobwatch")
    .assert_session_has("fobwatch_done", "Import finished. Created: 2. Changed: 0.");
    events.assert_dispatched_times::<TaskCreated>(2);

    let task = Task::query().filter(Task::uuid.eq(before.uuid)).sole().await?;
    assert_eq!(task.created_by_name.as_deref(), Some("Grace"));
    assert_eq!(
        task.settings()?,
        TaskSettings {
            arguments: Arguments::new()
                .with("recipient", "Ada")
                .with("api_token", "0ther")
                .flag("dry_run"),
            slack_webhook: Some("https://hooks.slack.com/services/other".into()),
            // Somebody should look at it before it starts.
            enabled: false,
            ..report()
        }
    );

    Ok(())
}

async fn changes_nothing_the_second_time(app: Application) -> laravel::Result<()> {
    tasks::create(report(), "Grace").await?;
    tasks::create(clear(), "Grace").await?;
    let file = exported(&app).await;

    let events = event::fake();
    upload(&app, &file)
        .await
        .assert_view_has("lines", json!([]))
        .assert_view_has("same", json!(["Weekly report", "Clear old files"]))
        .assert_see("Nothing would change");
    delete_all().await?;
    for created in ["2 tasks created, 0 changed.", ""] {
        std::fs::write(path(&app), file.to_string())?;
        let import = app.command(&format!("fobwatch:import {}", path(&app))).await;
        import.assert_successful();
        if created.is_empty() {
            import.assert_error_output_contains("There is nothing to import.");
        } else {
            import.assert_error_output_contains(created);
        }
    }
    events.assert_dispatched_times::<TaskCreated>(2);
    events.assert_not_dispatched::<TaskUpdated>();

    Ok(())
}

async fn keeps_what_belongs_to_this_environment(app: Application) -> laravel::Result<()> {
    let task = tasks::create(report(), "Grace").await?;
    let other = tasks::create(clear(), "Grace").await?;
    let mut file = exported(&app).await;
    file["tasks"].as_array_mut().unwrap().remove(1);
    file["tasks"][0]["description"] = json!("Report for everybody");
    file["tasks"][0]["timing"]["rule"]["every"]["day_at"] = json!(["09:30"]);
    file["tasks"][0]["arguments"]["days"] = json!(["14"]);
    // It is on in the file, and off here.
    tasks::disable(task.id, "Grace").await?;

    let page = upload(&app, &file).await;
    page.assert_view_has("lines.0.new", false)
        // What is saved here isn't missing.
        .assert_view_has("lines.0.missing", json!([]))
        .assert_view_has(
            "lines.0.changes",
            json!([
                {"what": "Description", "from": "Weekly report", "to": "Report for everybody"},
                {
                    "what": "Command",
                    "from": "demo:report --dry-run --api-token=(hidden) Ada",
                    "to": "demo:report --days=14 --dry-run --api-token=(hidden) Ada",
                },
                {
                    "what": "Schedule",
                    "from": "At 08:00, Monday to Friday (Europe/London)",
                    "to": "At 09:30, Monday to Friday (Europe/London)",
                },
            ]),
        );
    confirm(&app, &page, &[("take[0]", "on"), ("enable", "1")])
        .await
        .assert_session_has("fobwatch_done", "Import finished. Created: 0. Changed: 1.");

    let settings = Task::find_or_fail(task.id).await?.settings()?;
    assert_eq!(settings.description, "Report for everybody");
    assert_eq!(settings.arguments, report().arguments.with("days", 14));
    assert_eq!(settings.slack_webhook, report().slack_webhook);
    assert!(!settings.enabled);
    // The file doesn't have this one, so it stays.
    assert_eq!(Task::find_or_fail(other.id).await?.settings()?, clear());

    Ok(())
}

async fn names_what_would_change(app: Application) -> laravel::Result<()> {
    let settings = TaskSettings {
        timing: Timing::at([ClockTime::new(8, 0).unwrap()]).on([Weekday::Friday, Weekday::Monday]),
        email: None,
        phone: None,
        slack_webhook: None,
        ..report()
    };
    tasks::create(settings, "Grace").await?;
    let file = exported(&app).await;
    // The same days in another order are the same schedule.
    assert_eq!(
        file["tasks"][0]["timing"]["rule"]["days"]["week"],
        json!(["monday", "friday"])
    );
    let mut other = file.clone();
    other["tasks"][0]["timing"]["rule"]["days"]["week"] = json!(["friday", "monday", "friday"]);
    upload(&app, &other)
        .await
        .assert_view_has("same", json!(["Weekly report"]));

    // Nobody gets messages, but the setting is there.
    other["tasks"][0]["notify_on"] = json!("failure");
    upload(&app, &other).await.assert_view_has(
        "lines.0.changes",
        json!([{"what": "Send a message", "from": "When a run fails, and when it works again", "to": "When a run fails"}]),
    );

    // Somebody has added the secret to the file, and left its name in the list.
    let mut other = file.clone();
    other["tasks"][0]["arguments"]["api_token"] = json!(["an0ther"]);
    let page = upload(&app, &other).await;
    page.assert_view_has("lines.0.changes.0.what", "Hidden values")
        .assert_dont_see("t0ps3cret");
    // Another change beside it doesn't hide that.
    let mut both = other.clone();
    both["tasks"][0]["arguments"]["days"] = json!(["14"]);
    upload(&app, &both)
        .await
        .assert_view_has("lines.0.changes.0.what", "Command")
        .assert_view_has("lines.0.changes.1.what", "Hidden values");
    confirm(&app, &page, &[("take[0]", "on")]).await.assert_redirect();
    let task = Task::query().sole().await?;
    assert_eq!(task.arguments()?.get("api_token"), Some(&["an0ther".to_owned()][..]));

    Ok(())
}

async fn knows_equal_schedules(app: Application) -> laravel::Result<()> {
    let task = tasks::create(clear(), "Grace").await?;
    let days = json!({"kind": "parts", "every": {"day_at": ["08:00"]}});
    let mut week = days.clone();
    week["days"] = json!({"week": Weekday::ALL});
    let cron = |expression: &str| json!({"kind": "cron", "expression": expression});
    for (here, there) in [
        (week.clone(), days.clone()),
        (days, week),
        (cron(" 0  9 * * 1"), cron("0 9 * * 1 ")),
    ] {
        let id = task.id;
        // As an earlier version may have saved it.
        let saved = json!({"rule": here}).to_string();
        db::query!("UPDATE fobwatch_tasks SET timing = {saved} WHERE id = {id}")
            .update()
            .await?;
        let mut file = exported(&app).await;
        file["tasks"][0]["timing"]["rule"] = there;
        upload(&app, &file)
            .await
            .assert_view_has("same", json!(["Clear old files"]));
    }

    Ok(())
}

async fn shows_a_file_before_it_saves(app: Application) -> laravel::Result<()> {
    tasks::create(report(), "Grace").await?;
    tasks::create(clear(), "Grace").await?;
    let mut file = exported(&app).await;
    delete_all().await?;
    let wrong = file["tasks"][1].clone();
    for (field, value) in [
        ("command", json!("orders:sync")),
        ("timezone", json!("Europe/Londn")),
        ("colour", json!("red")),
        ("description", json!("The same number twice")),
    ] {
        let mut task = wrong.clone();
        task[field] = value;
        if field != "description" {
            task["uuid"] = json!(laravel::str::uuid7());
        }
        file["tasks"].as_array_mut().unwrap().push(task);
    }

    let page = upload(&app, &file).await;
    page.assert_ok()
        .assert_view_has("lines.0.blocked", false)
        .assert_view_has("lines.1.blocked", false)
        .assert_view_has("lines.2.blocked", true)
        .assert_view_has("lines.2.ticked", false)
        .assert_see("The application has no command called orders:sync.")
        .assert_view_has("lines.3.blocked", true)
        .assert_see("It can't be read: unknown field `colour`.")
        .assert_see("The same task is in the file twice.");
    // Nothing is ticked, or something that can't be saved.
    confirm(&app, &page, &[])
        .await
        .assert_unprocessable()
        .assert_see("Tick the tasks that you want.");
    confirm(&app, &page, &[("take[1]", "on"), ("take[2]", "on")])
        .await
        .assert_unprocessable()
        .assert_see("Please correct the fields marked below, or untick those tasks.")
        .assert_view_has("lines.0.ticked", false)
        .assert_view_has("lines.1.ticked", true);
    let wrong = [
        ("take[0]", "on"),
        ("secrets[0][api_token]", "0ther"),
        ("slack[0]", "example.com"),
    ];
    let again = confirm(&app, &page, &wrong).await;
    again
        .assert_unprocessable()
        .assert_see("Enter the whole address of the webhook.")
        // It can be typed again. What was typed isn't sent back.
        .assert_view_has("lines.0.blocked", false)
        .assert_view_has("lines.0.missing.0.argument", "api_token")
        .assert_view_has("lines.0.missing.1.label", "Slack webhook URL")
        .assert_see("Enter it again.")
        .assert_dont_see("0ther")
        .assert_dont_see("example.com/")
        .assert_view_has("seen", page.view_data("seen").unwrap().clone());
    assert_eq!(Task::query().count().await?, 0);

    confirm(&app, &page, &[("take[1]", "on"), ("enable", "1")])
        .await
        .assert_redirect_to("/fobwatch");
    let task = Task::query().sole().await?;
    assert_eq!(task.settings()?, clear());

    Ok(())
}

async fn starts_over_if_the_tasks_change_meanwhile(app: Application) -> laravel::Result<()> {
    let task = tasks::create(clear(), "Grace").await?;
    let mut file = exported(&app).await;
    file["tasks"][0]["keep_runs"] = json!(5);
    let page = upload(&app, &file).await;

    let mut settings = clear();
    settings.time_limit_minutes = Some(1);
    tasks::update(task.id, settings.clone(), "Ada").await?;
    let again = confirm(&app, &page, &[("take[0]", "on")]).await;
    again
        .assert_unprocessable()
        .assert_see("somebody has changed the tasks here in the meantime.")
        .assert_view_has("lines.0.changes.0.what", "Time limit");
    assert_eq!(Task::find_or_fail(task.id).await?.settings()?, settings);
    confirm(&app, &again, &[("take[0]", "on")])
        .await
        .assert_redirect_to("/fobwatch");
    assert_eq!(Task::find_or_fail(task.id).await?.settings()?.keep_runs, Some(5));

    Ok(())
}

/// A file for one test. Each has a database of its own, whose name makes the file's name unique.
fn path(_: &Application) -> String {
    let test = std::thread::current().name().unwrap_or("test").replace("::", "-");

    format!("{}/{test}.json", env!("CARGO_TARGET_TMPDIR"))
}

async fn imports_from_the_command_line(app: Application) -> laravel::Result<()> {
    let path = path(&app);
    tasks::create(report(), "Grace").await?;
    let off = tasks::create(clear(), "Grace").await?;
    tasks::disable(off.id, "Grace").await?;
    tasks::create(clear(), "Grace").await?;
    app.command(&format!("fobwatch:export {path}"))
        .await
        .assert_successful();
    let printed = app.command("fobwatch:export").await;
    printed.assert_successful();
    assert_eq!(printed.output(), std::fs::read_to_string(&path)?);
    delete_all().await?;

    app.command(&format!("fobwatch:import {path} --dry-run"))
        .await
        .assert_successful()
        .assert_output_contains("New      Weekly report")
        .assert_output_contains("The file leaves out a value: Api token")
        .assert_error_output_contains("3 tasks would be imported.");
    app.command(&format!("fobwatch:import {path}"))
        .expects_confirmation("Import 3 tasks?", false)
        .await
        .assert_successful()
        .assert_error_output_contains("Nothing is imported.");
    assert_eq!(Task::query().count().await?, 0);

    let mut file: Value = serde_json::from_str(&std::fs::read_to_string(&path)?)?;
    let mut wrong = file["tasks"][1].clone();
    wrong["uuid"] = json!(laravel::str::uuid7());
    wrong["command"] = json!("orders:sync");
    file["tasks"].as_array_mut().unwrap().push(wrong);
    std::fs::write(&path, file.to_string())?;
    app.command(&format!("fobwatch:import {path}"))
        .await
        .assert_failed()
        .assert_output_contains("The application has no command called orders:sync.")
        .assert_error_output_contains("Nothing was imported, because 1 task can't be saved.");
    assert_eq!(Task::query().count().await?, 0);
    app.command(&format!("fobwatch:import {path} --skip-problems --enable"))
        .expects_confirmation("Import 3 tasks?", true)
        .await
        .assert_successful()
        .assert_error_output_contains("3 tasks created, 0 changed.");
    let imported = Task::query().order_by(Task::id.asc()).get().await?;
    // The first lacks its secrets, and the second was off before.
    assert_eq!(
        imported.iter().map(|task| task.enabled).collect::<Vec<_>>(),
        [false, false, true]
    );
    assert_eq!(imported[0].created_by_name.as_deref(), Some("the command line"));

    app.command("fobwatch:import nowhere.json")
        .await
        .assert_failed()
        .assert_error_output_contains("nowhere.json can't be read");

    Ok(())
}

async fn lists_the_tasks(app: Application) -> laravel::Result<()> {
    app.travel_to("2026-07-09T08:30:20Z".parse::<laravel::time::Timestamp>().unwrap());
    let _processes = laravel::process::fake().with(
        "*schedule:list --json",
        r#"[{"expression":"0 12 * * *","command":"app cache:prune","description":"Prune the cache","repeat_seconds":null}]"#,
    );
    let report = tasks::create(report(), "Grace").await?;
    let clear = tasks::create(clear(), "Grace").await?;
    tasks::disable(clear.id, "Grace").await?;

    let list = app.command("fobwatch:list").await;
    list.assert_successful().assert_output_missing("t0ps3cret");
    let rows: Vec<Vec<String>> = list
        .output()
        .lines()
        .filter(|line| line.starts_with('│'))
        .map(|line| {
            line.trim_matches('│')
                .split('┆')
                .map(|cell| cell.trim().to_owned())
                .collect()
        })
        .collect();
    let all = format!("{rows:?}");
    for text in [
        report.id.to_string(),
        "10 Jul 2026, 08:00".to_owned(),
        "Weekly report".to_owned(),
        "Not while it is off".to_owned(),
        "Prune the cache".to_owned(),
    ] {
        assert!(all.contains(&text), "{text} is missing in {all}");
    }
    tasks::pause(None, "Grace").await?;
    app.command("fobwatch:list")
        .await
        .assert_error_output_contains("All tasks are paused until you run `fobwatch:resume`.");

    Ok(())
}

#[tokio::test]
async fn refuses_other_files() -> laravel::Result<()> {
    support::run(support::sqlite(), async |app| {
        app.post("/fobwatch/import")
            .await
            .assert_unprocessable()
            .assert_see("Choose a file.");
        for (text, message) in [
            ("", "This isn't a file that Fobwatch exported."),
            ("PNG", "This isn't a file that Fobwatch exported."),
            // What Totem exports.
            (
                r#"[{"id":1,"description":"Task","command":"inspire"}]"#,
                "This isn't a file that Fobwatch exported.",
            ),
            (
                r#"{"fobwatch":2,"tasks":[{}]}"#,
                "This file was exported by a newer version of Fobwatch.",
            ),
            (
                r#"{"fobwatch":3,"version":"3.0","tasks":{"daily":[]}}"#,
                "This file was exported by a newer version of Fobwatch.",
            ),
            (r#"{"fobwatch":1,"tasks":[]}"#, "There are no tasks in this file."),
        ] {
            app.post("/fobwatch/import")
                .attach("file", Attachment::from_data(text.to_owned(), "tasks.json"))
                .await
                .assert_unprocessable()
                .assert_see(message);
        }
        app.post("/fobwatch/import")
            .attach("file", Attachment::fake("tasks.json", 1025))
            .await
            .assert_unprocessable()
            .assert_see("The file is too large.");

        Ok(())
    })
    .await
}

#[tokio::test]
async fn takes_large_files_through_both_steps() -> laravel::Result<()> {
    support::run(support::sqlite(), async |app| {
        tasks::create(report(), "Grace").await?;
        let task = exported(&app).await["tasks"][0].clone();
        delete_all().await?;
        let many = |count: usize| {
            let tasks = (0..count).map(|_| {
                let mut task = task.clone();
                task["uuid"] = json!(laravel::str::uuid7());
                task["arguments"]["recipient"] = json!(["\"é".repeat(700)]);
                task
            });
            json!({"fobwatch": 1, "tasks": tasks.collect::<Vec<_>>()})
        };

        let file = many(300);
        assert!(file.to_string().len() > 900_000);
        let page = upload(&app, &file).await;
        page.assert_ok();
        let hidden = |name: &str| page.view_data(name).and_then(Value::as_str).unwrap().to_owned();
        let mut form = vec![("text".to_owned(), hidden("text")), ("seen".to_owned(), hidden("seen"))];
        form.extend((0..300).map(|place| (format!("take[{place}]"), "on".to_owned())));
        form.extend((0..300).map(|place| (format!("secrets[{place}][api_token]"), String::new())));
        form.extend((0..300).map(|place| (format!("slack[{place}]"), String::new())));
        app.post("/fobwatch/import")
            .form(form)
            // The page sends its form like this, too.
            .attach("nothing", Attachment::from_data("", "nothing"))
            .await
            .assert_session_has("fobwatch_done", "Import finished. Created: 300. Changed: 0.");
        assert_eq!(Task::query().count().await?, 300);

        let mut file = many(301);
        for task in file["tasks"].as_array_mut().unwrap() {
            task["arguments"] = json!({"recipient": ["Ada"]});
        }
        upload(&app, &file)
            .await
            .assert_unprocessable()
            .assert_see("The file has too many tasks for this page.");

        Ok(())
    })
    .await
}

/// Connect to a partner
#[derive(Debug, clap::Parser)]
#[command(name = "demo:connect")]
struct Connect {
    /// The password of the partner
    password: String,
}

#[laravel::console::command]
impl Connect {
    async fn handle(self, console: &mut Console) -> laravel::Result<()> {
        console.line(self.password);
        Ok(())
    }
}

/// An application with a command that needs a secret, and with listeners that refuse and fail.
async fn strict(test: impl AsyncFnOnce(Application) -> laravel::Result<()>) -> laravel::Result<()> {
    let app = support::configure(support::sqlite())
        .with_commands(|commands, _| {
            commands.add::<Connect>();
        })
        .with_events(|events, _| {
            events.listen(async |event: Event<TaskSaving>| {
                if event.description.contains("forbidden") {
                    invalid!(description => "Choose another name.");
                }
                Ok(())
            });
            events.listen(async |_: Event<TaskCreated>| -> laravel::Result<()> {
                Err(laravel::Error::msg("The audit log is full."))
            });
        })
        .create();
    app.command("migrate").await.assert_successful();

    app.scope(async || test(app.clone()).await).await
}

#[tokio::test]
async fn asks_for_a_secret_that_a_task_needs() -> laravel::Result<()> {
    strict(async |app| {
        let settings = TaskSettings {
            arguments: Arguments::new().with("password", "t0ps3cret"),
            ..TaskSettings::new("Connect", "demo:connect", Timing::every_minutes(5))
        };
        tasks::create(settings.clone(), "Grace").await?;
        let file = exported(&app).await;
        delete_all().await?;

        let page = upload(&app, &file).await;
        page.assert_view_has("lines.0.missing.0.required", true)
            .assert_view_has("lines.0.blocked", false)
            .assert_view_has("lines.0.ticked", true)
            // It is no mistake yet.
            .assert_dont_see("class=\"problem\"");
        let again = confirm(&app, &page, &[("take[0]", "on"), ("secrets[0][password]", "")]).await;
        again.assert_unprocessable().assert_see("class=\"problem\"");
        confirm(
            &app,
            &again,
            &[("take[0]", "on"), ("secrets[0][password]", "0ther"), ("enable", "1")],
        )
        .await
        .assert_redirect_to("/fobwatch");
        let task = Task::query().sole().await?;
        assert_eq!(
            task.settings()?,
            TaskSettings {
                arguments: Arguments::new().with("password", "0ther"),
                ..settings
            }
        );

        // The command line has no way to give it.
        delete_all().await?;
        let path = path(&app);
        std::fs::write(&path, file.to_string())?;
        app.command(&format!("fobwatch:import {path}"))
            .await
            .assert_failed()
            .assert_error_output_contains("import the file on the page to fill in secrets");

        Ok(())
    })
    .await
}

#[tokio::test]
async fn saves_all_tasks_or_none() -> laravel::Result<()> {
    strict(async |app| {
        for name in ["First", "Second", "Third"] {
            let settings = TaskSettings {
                description: name.into(),
                ..clear()
            };
            tasks::create(settings, "Grace").await?;
        }
        let mut file = exported(&app).await;
        delete_all().await?;
        file["tasks"][1]["description"] = json!("Second, forbidden");

        let page = upload(&app, &file).await;
        let all = [("take[0]", "on"), ("take[1]", "on"), ("take[2]", "on")];
        let again = confirm(&app, &page, &all).await;
        again
            .assert_unprocessable()
            .assert_see("The application refused the task marked below.")
            .assert_view_has("lines.1.problems.0.message", "Choose another name.")
            .assert_see("Choose another name.");
        assert_eq!(Task::query().count().await?, 0);
        let path = path(&app);
        std::fs::write(&path, file.to_string())?;
        app.command(&format!("fobwatch:import {path}"))
            .await
            .assert_failed()
            .assert_error_output_contains(
                "Nothing was imported, because the application refused “Second, forbidden”: Choose another name.",
            );
        assert_eq!(Task::query().count().await?, 0);

        // A listener that fails after the save doesn't undo it.
        confirm(&app, &again, &[("take[0]", "on"), ("take[2]", "on")])
            .await
            .assert_session_has("fobwatch_done", "Import finished. Created: 2. Changed: 0.");
        assert_eq!(Task::query().count().await?, 2);

        Ok(())
    })
    .await
}
