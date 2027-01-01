//! The pages with the next runs and with the state of the scheduler.
#![allow(clippy::unwrap_used, clippy::panic, reason = "a failed unwrap fails the test")]

mod support;

use fobwatch::models::{Run, RunKind, RunStatus, Server, Task};
use fobwatch::timing::ClockTime;
use fobwatch::{TaskSettings, Timing, tasks};
use laravel::Application;
use laravel::model::create;
use laravel::process::{self, ProcessFake};
use laravel::schedule::Schedule;
use laravel::testing::prelude::*;
use laravel::time::{Timestamp, ToSpan};
use serde_json::Value;

support::on_each_database! {
    lists_the_next_runs
    moves_from_day_to_day
    sums_up_tasks_that_run_often
    leaves_out_paused_tasks
    says_whether_the_scheduler_runs
}

/// A Thursday.
fn start() -> Timestamp {
    "2026-07-09T08:30:20Z".parse().unwrap()
}

fn at(hour: u8, minute: u8) -> Timing {
    Timing::at([ClockTime::new(hour, minute).unwrap()])
}

/// Plays an application without tasks in its code.
fn nothing_in_code() -> ProcessFake {
    process::fake()
        .with("*schedule:list --json", "[]\n")
        .prevent_stray_processes()
}

async fn task(description: &str, timing: Timing, timezone: &str) -> laravel::Result<Task> {
    let settings = TaskSettings {
        timezone: timezone.into(),
        ..TaskSettings::new(description, "demo:clear", timing)
    };

    Ok(tasks::create(settings, "Grace").await?)
}

async fn lists_the_next_runs(app: Application) -> laravel::Result<()> {
    app.travel_to(start());
    let _processes = nothing_in_code();
    let report = task("Weekly report", at(12, 15), "Europe/London").await?;
    task("Backup", at(11, 15), "UTC").await?;
    // It ran today already.
    task("Early bird", at(6, 0), "UTC").await?;
    let off = task("Switched off", at(12, 0), "UTC").await?;
    tasks::disable(off.id, "Grace").await?;

    app.get("/fobwatch/upcoming")
        .await
        .assert_ok()
        .assert_view_is("fobwatch::upcoming.index")
        .assert_view_has("list.0.title", "Thursday, 9 July 2026")
        .assert_view_has("list.0.often", json!([]))
        .assert_view_has(
            "list.0.hours",
            json!([{
                "label": "11:00",
                // Within a minute, they are in the order of their names.
                "runs": [
                    {"time": "11:15", "what": {"id": report.id + 1, "name": "Backup"}, "note": null},
                    {"time": "11:15", "what": {"id": report.id, "name": "Weekly report"}, "note": "12:15 in Europe/London"},
                ],
            }]),
        )
        .assert_see_html(&format!("/fobwatch/tasks/{}\"", report.id))
        .assert_dont_see("Early bird")
        .assert_dont_see("Switched off");
    app.travel(8.hours());
    app.get("/fobwatch/upcoming")
        .await
        .assert_see("Nothing else runs today.");

    Ok(())
}

async fn moves_from_day_to_day(app: Application) -> laravel::Result<()> {
    app.travel_to(start());
    let _processes = nothing_in_code();
    task("At midnight", at(0, 0), "UTC").await?;

    app.get("/fobwatch/upcoming?days=3")
        .await
        .assert_view_has("list.0.hours", json!([]))
        // Midnight belongs to the day that begins.
        .assert_view_has("list.1.title", "Friday, 10 July 2026")
        .assert_view_has("list.1.hours.0.runs.0.time", "00:00")
        .assert_view_missing("list.1.hours.1")
        .assert_view_has("list.2.hours.0.runs.0.time", "00:00")
        .assert_view_missing("list.3")
        .assert_view_has("earlier", json!(null))
        .assert_view_has("later", "2026-07-12");
    app.get("/fobwatch/upcoming?start=2026-07-11&days=3")
        .await
        .assert_view_has("list.0.title", "Saturday, 11 July 2026")
        // Before today, there is nothing to show.
        .assert_view_has("earlier", "2026-07-09")
        .assert_view_has("later", "2026-07-14")
        .assert_see_html("value=\"2026-07-11\"");
    // Days that are over, and words that aren't days.
    for start in ["2026-07-08", "1999-01-01", "tomorrow", "2026-02-31", ""] {
        app.get(format!("/fobwatch/upcoming?start={start}&days=2"))
            .await
            .assert_ok()
            .assert_view_has("start", "2026-07-09")
            .assert_view_missing("list.1");
    }
    app.get("/fobwatch/upcoming?start=9999-12-31")
        .await
        .assert_view_has("start", "2027-07-09")
        .assert_view_has("later", json!(null));
    // The script asks for the list only.
    app.get("/fobwatch/upcoming?start=2026-07-10")
        .header("x-requested-with", "XMLHttpRequest")
        .await
        .assert_see("Friday, 10 July 2026")
        .assert_dont_see("<h1>");

    Ok(())
}

async fn sums_up_tasks_that_run_often(app: Application) -> laravel::Result<()> {
    app.travel_to(start());
    let _processes = nothing_in_code();
    let often = task("Rates", Timing::every_minutes(10), "UTC").await?;
    task(
        "Twelve times",
        Timing::hourly_at([5]).between(ClockTime::new(9, 0).unwrap(), ClockTime::new(20, 59).unwrap()),
        "UTC",
    )
    .await?;

    app.get("/fobwatch/upcoming")
        .await
        .assert_view_has(
            "list.0.often",
            json!([{"what": {"id": often.id, "name": "Rates"}, "runs": "92 runs, from 08:40 to 23:50"}]),
        )
        .assert_view_has("list.0.hours.11.runs.0.time", "20:05")
        .assert_view_missing("list.0.hours.12");

    Ok(())
}

async fn leaves_out_paused_tasks(app: Application) -> laravel::Result<()> {
    app.travel_to(start());
    let _processes = process::fake().with(
        "*schedule:list --json",
        r#"[{"expression":"0 12 * * *","command":"app cache:prune","description":null,"repeat_seconds":null}]"#,
    );
    task("Hourly", Timing::hourly_at([0]), "UTC").await?;

    tasks::pause(Some(start() + 13.hours()), "Grace").await?;
    app.get("/fobwatch/upcoming")
        .await
        .assert_view_has("held", false)
        .assert_view_has("list.0.hours.0.runs.0.what", json!({"id": null, "name": "cache:prune"}))
        .assert_view_has("list.0.hours.1.label", "22:00")
        .assert_view_has("list.0.hours.2.label", "23:00")
        .assert_view_missing("list.0.hours.3");
    tasks::resume("Grace").await?;
    tasks::pause(None, "Grace").await?;
    app.get("/fobwatch/upcoming")
        .await
        .assert_see(
            "Tasks from these pages are left out until somebody resumes them. Tasks scheduled in code still run.",
        )
        .assert_view_has("list.0.hours.0.runs.0.what.name", "cache:prune")
        .assert_view_missing("list.0.hours.1");

    Ok(())
}

async fn says_whether_the_scheduler_runs(app: Application) -> laravel::Result<()> {
    app.travel_to(start());
    let _processes = nothing_in_code();
    app.get("/fobwatch/scheduler")
        .await
        .assert_ok()
        .assert_view_is("fobwatch::scheduler.show")
        .assert_see("No scheduler has run yet")
        .assert_see("Scheduler not running")
        .assert_see("The application schedules nothing in its code.");

    for (name, seen) in [("web-2", start() - 1.hour()), ("web-1", start())] {
        create!(Server {
            name: name,
            last_seen_at: seen,
        })
        .await?;
    }
    for (server, status) in [
        (Some("web-1"), RunStatus::Running),
        (Some("web-1"), RunStatus::Running),
        (Some("web-1"), RunStatus::Succeeded),
        (None, RunStatus::Waiting),
    ] {
        create!(Run {
            kind: RunKind::OneOff,
            command: "demo:clear",
            command_line: "demo:clear",
            status: status,
            server: server,
            created_at: start(),
        })
        .await?;
    }
    app.get("/fobwatch/scheduler")
        .await
        .assert_view_has(
            "servers",
            json!([
                {"name": "web-1", "seen": "9 Jul 2026, 08:30", "silent": false, "running": 2},
                {"name": "web-2", "seen": "9 Jul 2026, 07:30", "silent": true, "running": 0},
            ]),
        )
        .assert_see("Scheduler running");
    app.travel(4.minutes());
    app.get("/fobwatch/scheduler")
        .await
        .assert_view_has("servers.0.silent", true)
        .assert_see("Scheduler not running");

    Ok(())
}

/// The tasks in the code of an application.
fn schedule(schedule: &mut Schedule) {
    schedule.call(async || {}).name("Warm up the cache").hourly_at(17);
    schedule
        .call(async || {})
        .name("Check the payments")
        .daily_at("14:00")
        .environments(["production"])
        .on_one_runner();
    schedule.call(async || {}).name("Ping").every_ten_seconds();
    schedule
        .command("demo:report")
        .args(["Ada", "--api-token", "t0ps3cret"])
        .cron("0 9 1-7 * 1");
    schedule.exec("API_KEY=t0ps3cret curl example.com").daily_at("15:00");
}

/// Runs a test with these tasks, on the clocks of London. What the command of the framework prints about them comes
/// from the framework itself, so that a change of its format fails the tests.
async fn with_tasks_in_code(test: impl AsyncFnOnce(Application) -> laravel::Result<()>) -> laravel::Result<()> {
    let app = support::configure(support::sqlite())
        .with_env("FOBWATCH_TIMEZONE", "Europe/London")
        .with_schedule(|add, _| schedule(add))
        .create();
    app.command("migrate").await.assert_successful();
    app.travel_to(start());
    let listing = app.command("schedule:list --json").await;
    listing.assert_successful();
    let output = format!("The application is starting.\n{}", listing.output());

    app.scope(async || {
        let _processes = process::fake().with("*schedule:list --json", output);
        test(app.clone()).await
    })
    .await
}

#[tokio::test]
async fn lists_tasks_in_the_code() -> laravel::Result<()> {
    with_tasks_in_code(async |app| {
        app.get("/fobwatch/upcoming")
            .await
            .assert_view_has("unread", false)
            .assert_view_has(
                "list.0.often.0",
                json!({"what": {"id": null, "name": "Ping"}, "runs": "869 runs, from 09:31 to 23:59"}),
            )
            .assert_view_has("list.0.often.1.what.name", "Warm up the cache")
            .assert_view_has(
                "list.0.hours",
                json!([{
                    "label": "16:00",
                    "runs": [{"time": "16:00", "what": {"id": null, "name": "A shell command"}, "note": "15:00 in UTC"}],
                }]),
            )
            .assert_see("In code")
            // It only runs in production.
            .assert_dont_see("Check the payments")
            .assert_dont_see("t0ps3cret");
        let lines: Vec<Vec<String>> = app
            .get("/fobwatch/scheduler")
            .await
            .assert_dont_see("t0ps3cret")
            .assert_dont_see("fobwatch</span>")
            .view_data("in_code")
            .and_then(Value::as_array)
            .unwrap()
            .iter()
            .map(|line| {
                ["name", "schedule", "next"]
                    .iter()
                    .map(|key| line[*key].as_str().unwrap().to_owned())
                    .chain([line["notes"].to_string()])
                    .collect()
            })
            .collect();
        assert_eq!(
            lines,
            [
                ["Warm up the cache", "Every hour at :17 (UTC)", "9 Jul 2026, 10:17", "[]"],
                [
                    "Check the payments",
                    "At 14:00, every day (UTC)",
                    "Not in this environment",
                    r#"["Only in production","On one server"]"#
                ],
                [
                    "Ping",
                    "Every minute (UTC)",
                    "9 Jul 2026, 09:31",
                    r#"["Every 10 seconds within the minute"]"#
                ],
                ["demo:report …", "Cron: 0 9 1-7 * 1 (UTC)", "13 Jul 2026, 10:00", "[]"],
                ["A shell command", "At 15:00, every day (UTC)", "9 Jul 2026, 16:00", "[]"],
            ]
        );

        Ok(())
    })
    .await
}

/// The runs that the page lists for a day, without those of the tasks in the code.
async fn own_runs(app: &Application, day: &str) -> Vec<String> {
    let page = app.get(format!("/fobwatch/upcoming?start={day}")).await;
    let hours = page.view_data("list").unwrap()[0]["hours"].as_array().unwrap();

    hours
        .iter()
        .flat_map(|hour| hour["runs"].as_array().unwrap())
        .filter(|run| !run["what"]["id"].is_null())
        .map(|run| {
            let note = run["note"].as_str().map(|note| format!(", {note}")).unwrap_or_default();
            format!(
                "{} {}{note}",
                run["time"].as_str().unwrap(),
                run["what"]["name"].as_str().unwrap()
            )
        })
        .collect()
}

#[tokio::test]
async fn marks_times_when_the_clocks_change() -> laravel::Result<()> {
    with_tasks_in_code(async |app| {
        for (name, hour, minute) in [("Night", 1, 30), ("Morning", 3, 0)] {
            task(name, at(hour, minute), "Europe/London").await?;
        }
        task(
            "Every half hour",
            Timing::hourly_at([0, 30]).between(ClockTime::new(1, 0).unwrap(), ClockTime::new(1, 59).unwrap()),
            "Europe/London",
        )
        .await?;

        // The clocks go back at 02:00, so the hour from 01:00 comes twice.
        assert_eq!(
            own_runs(&app, "2026-10-25").await,
            [
                "01:00 (UTC+01) Every half hour",
                "01:30 (UTC+01) Every half hour",
                "01:30 (UTC+01) Night",
                "01:00 (UTC+00) Every half hour, for the second time because the clocks change",
                "01:30 (UTC+00) Every half hour, for the second time because the clocks change",
                "03:00 (UTC+00) Morning",
            ]
        );
        // They go forward at 01:00, so the hour from 01:00 is missing.
        app.travel_to("2027-03-01T08:00:00Z".parse::<Timestamp>().unwrap());
        assert_eq!(
            own_runs(&app, "2027-03-28").await,
            [
                "02:00 (UTC+01) Every half hour, moved from 01:00 because the clocks change",
                "02:30 (UTC+01) Every half hour, moved from 01:30 because the clocks change",
                "02:30 (UTC+01) Night, moved from 01:30 because the clocks change",
                "03:00 (UTC+01) Morning",
            ]
        );
        assert_eq!(
            own_runs(&app, "2027-03-29").await.first().unwrap(),
            "01:00 Every half hour"
        );

        Ok(())
    })
    .await
}

#[tokio::test]
async fn goes_on_without_the_tasks_in_the_code() -> laravel::Result<()> {
    support::run(support::sqlite(), async |app| {
        app.travel_to(start());
        task("Backup", at(11, 15), "UTC").await?;
        for listing in [
            process::result().error_output("No database").exit_code(1),
            process::result().output("Not a list\n"),
            process::result(),
        ] {
            let _processes = process::fake().with("*schedule:list --json", listing);
            app.get("/fobwatch/upcoming")
                .await
                .assert_ok()
                .assert_see("Backup")
                .assert_see("The tasks that the application schedules in code are missing here");
            app.get("/fobwatch/scheduler")
                .await
                .assert_ok()
                .assert_see("These tasks couldn't be read.");
        }

        Ok(())
    })
    .await
}
