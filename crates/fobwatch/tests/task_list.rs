//! The list of the tasks, and what people do from there.
#![allow(clippy::unwrap_used, clippy::panic, reason = "a failed unwrap fails the test")]

mod support;

use fobwatch::models::{Run, RunKind, RunStatus, Server, Task};
use fobwatch::{TaskSettings, Timing, tasks};
use laravel::model::create;
use laravel::testing::prelude::*;
use laravel::time::{Timestamp, ToSpan};
use laravel::{Application, db};

support::on_each_database! {
    explains_what_a_task_is
    shows_what_each_task_does
    shows_how_the_last_run_went
    shows_the_recent_runs
    searches_and_filters
    sorts_by_each_column
    splits_a_long_list
    sends_the_list_alone_to_the_search
    switches_a_task_off_and_on
    runs_a_task_now
    pauses_and_resumes
    names_the_mistake_in_a_pause
    warns_when_no_scheduler_runs
    remembers_the_colours
}

fn start() -> Timestamp {
    "2026-07-09T08:30:20Z".parse().unwrap()
}

async fn task(description: &str, command: &str, timing: Timing) -> laravel::Result<Task> {
    Ok(tasks::create(TaskSettings::new(description, command, timing), "test").await?)
}

/// Adds a run that ended, a number of minutes after the start.
async fn run(task: &Task, minute: i64, status: RunStatus, duration: i64) -> laravel::Result<Run> {
    let at = start() + minute.minutes();
    let started = (status != RunStatus::Skipped).then_some(at);

    create!(Run {
        task_id: task.id,
        kind: RunKind::Scheduled,
        command: &task.command,
        command_line: &task.command,
        due_at: at,
        status: status,
        started_at: started,
        finished_at: at,
        duration_ms: started.map(|_| duration),
    })
    .await
}

/// The descriptions in the list, in their order.
async fn listed(app: &Application, address: &str) -> Vec<String> {
    let page = app.get(address).await;
    let lines = page.assert_ok().view_data("list").unwrap()["data"].as_array().unwrap();

    lines
        .iter()
        .map(|line| line["description"].as_str().unwrap().to_owned())
        .collect()
}

async fn explains_what_a_task_is(app: Application) -> laravel::Result<()> {
    app.get("/fobwatch")
        .await
        .assert_ok()
        .assert_view_is("fobwatch::tasks.index")
        .assert_see("There are no tasks yet")
        .assert_dont_see("Pause all tasks");

    Ok(())
}

async fn shows_what_each_task_does(app: Application) -> laravel::Result<()> {
    app.travel_to(start());
    let settings = TaskSettings {
        timezone: "Europe/London".into(),
        arguments: fobwatch::Arguments::new()
            .with("recipient", "Ada")
            .with("api_token", "t0ps3cret"),
        ..TaskSettings::new(
            "Report <b>for</b> the board",
            "demo:report",
            Timing::at(["10:00".parse()?]),
        )
    };
    let report = tasks::create(settings, "test").await?;
    let off = task("Clear", "demo:clear", Timing::every_minutes(5)).await?;
    tasks::disable(off.id, "test").await?;

    let page = app.get("/fobwatch").await;
    page.assert_ok()
        .assert_view_has("list.data.0.next", "Not while it is off")
        .assert_view_has("list.data.0.schedule", "Every 5 minutes")
        .assert_view_has("list.data.0.enabled", false)
        .assert_view_has("list.data.1.id", report.id)
        .assert_view_has("list.data.1.next", "9 Jul 2026, 10:00")
        .assert_view_has("list.data.1.schedule", "At 10:00, every day")
        .assert_view_has("list.data.1.timezone", "Europe/London")
        .assert_see("Report <b>for</b> the board")
        .assert_see("Ada")
        .assert_dont_see("t0ps3cret");
    assert!(!page.text().contains("<b>for</b>"));

    // The clocks go forward at 01:00, so half past one doesn't come.
    app.travel_to("2026-03-28T12:00:00Z".parse::<Timestamp>()?);
    let mut settings = Task::find_or_fail(report.id).await?.settings()?;
    settings.timing = Timing::at(["01:30".parse()?]);
    tasks::update(report.id, settings, "test").await?;
    app.get("/fobwatch").await.assert_view_has(
        "list.data.1.next",
        "29 Mar 2026, 02:30 (UTC+01), moved from 01:30 because the clocks change",
    );

    Ok(())
}

async fn shows_how_the_last_run_went(app: Application) -> laravel::Result<()> {
    app.travel_to(start());
    let task = task("Report", "demo:clear", Timing::every_minutes(1)).await?;
    app.get("/fobwatch")
        .await
        .assert_view_has("list.data.0.last", json!(null));

    run(&task, 0, RunStatus::Skipped, 0).await?;
    run(&task, 1, RunStatus::Succeeded, 1_000).await?;
    run(&task, 2, RunStatus::Failed, 2_000).await?;
    app.get("/fobwatch")
        .await
        .assert_view_has("list.data.0.last.label", "Failed")
        .assert_view_has("list.data.0.last.time", "9 Jul 2026, 08:32")
        .assert_view_has("list.data.0.average", "1.5 s")
        // It was before the last run.
        .assert_view_has("list.data.0.skipped", json!(null));

    // A skipped run isn't one that ran.
    run(&task, 3, RunStatus::Skipped, 0).await?;
    app.get("/fobwatch")
        .await
        .assert_view_has("list.data.0.last.label", "Failed")
        .assert_view_has("list.data.0.average", "1.5 s")
        .assert_view_has("list.data.0.skipped", "Skipped once since");
    run(&task, 4, RunStatus::Skipped, 0).await?;
    app.get("/fobwatch")
        .await
        .assert_view_has("list.data.0.skipped", "Skipped 2 times since");

    Ok(())
}

async fn shows_the_recent_runs(app: Application) -> laravel::Result<()> {
    app.travel_to(start());
    // Their runs come in turns, as they do in the table.
    let often = task("A: often", "demo:clear", Timing::every_minutes(1)).await?;
    let rarely = task("B: rarely", "demo:clear", Timing::every_minutes(5)).await?;
    task("C: never", "demo:clear", Timing::every_minutes(5)).await?;
    for minute in 1..=14 {
        let status = match minute {
            // It is too long ago to show up.
            1 | 2 | 14 => RunStatus::Failed,
            13 => RunStatus::Skipped,
            _ => RunStatus::Succeeded,
        };
        run(&often, minute, status, 100).await?;
        if minute % 5 == 0 {
            run(&rarely, minute, RunStatus::Succeeded, 100).await?;
        }
    }

    app.get("/fobwatch")
        .await
        .assert_ok()
        .assert_view_has("list.data.0.recent.missing", 0)
        .assert_view_has("list.data.0.recent.summary", "1 of the last 12 runs failed.")
        .assert_view_has(
            "list.data.0.recent.bars.0.about",
            "9 Jul 2026, 08:33 · Succeeded · 100 ms",
        )
        .assert_view_has("list.data.0.recent.bars.10.about", "9 Jul 2026, 08:43 · Skipped")
        .assert_view_has("list.data.0.recent.bars.11.status", "failed")
        .assert_view_missing("list.data.0.recent.bars.12")
        .assert_view_has("list.data.1.recent.missing", 10)
        .assert_view_has("list.data.1.recent.summary", "None of the last 2 runs failed.")
        .assert_view_has("list.data.2.recent", json!(null))
        .assert_see_html("aria-label=\"1 of the last 12 runs failed.\"");

    Ok(())
}

async fn searches_and_filters(app: Application) -> laravel::Result<()> {
    app.travel_to(start());
    task("Send the Report", "demo:clear", Timing::every_minutes(1)).await?;
    let old = task("Old files", "demo:clear", Timing::every_minutes(1)).await?;
    task("Slow things", "demo:slow", Timing::every_minutes(1)).await?;
    tasks::disable(old.id, "test").await?;

    for (address, expected) in [
        ("/fobwatch", &["Old files", "Send the Report", "Slow things"][..]),
        ("/fobwatch?q=report", &["Send the Report"]),
        // In any order, in the description or the command.
        ("/fobwatch?q=clear+OLD", &["Old files"]),
        ("/fobwatch?q=demo:slow", &["Slow things"]),
        ("/fobwatch?q=%25", &[]),
        ("/fobwatch?show=on", &["Send the Report", "Slow things"]),
        ("/fobwatch?show=off", &["Old files"]),
        ("/fobwatch?show=off&q=report", &[]),
        (
            "/fobwatch?show=whatever&sort=nothing&page=x",
            &["Old files", "Send the Report", "Slow things"],
        ),
    ] {
        assert_eq!(listed(&app, address).await, expected, "{address}");
    }
    app.get("/fobwatch?q=nothing")
        .await
        .assert_see("No task matches.")
        .assert_dont_see("There are no tasks yet");

    Ok(())
}

async fn sorts_by_each_column(app: Application) -> laravel::Result<()> {
    app.travel_to(start());
    let b = task("B", "demo:clear", Timing::cron("0 9 * * *")).await?;
    let a = task("a", "demo:clear", Timing::cron("0 12 * * *")).await?;
    let c = task("C", "demo:clear", Timing::cron("0 10 * * *")).await?;
    let off = task("Off", "demo:clear", Timing::every_minutes(1)).await?;
    tasks::disable(off.id, "test").await?;
    run(&a, 1, RunStatus::Succeeded, 500).await?;
    run(&c, 2, RunStatus::Succeeded, 100).await?;
    run(&b, 3, RunStatus::Succeeded, 300).await?;

    for (sort, expected) in [
        ("description", ["a", "B", "C", "Off"]),
        ("-description", ["Off", "C", "B", "a"]),
        ("last", ["a", "C", "B", "Off"]),
        // A task without a value comes last both ways.
        ("-last", ["B", "C", "a", "Off"]),
        ("average", ["C", "B", "a", "Off"]),
        ("-average", ["a", "B", "C", "Off"]),
        ("next", ["B", "C", "a", "Off"]),
        ("-next", ["a", "C", "B", "Off"]),
    ] {
        assert_eq!(
            listed(&app, &format!("/fobwatch?sort={sort}")).await,
            expected,
            "{sort}"
        );
    }
    let page = app.get("/fobwatch?sort=last&q=demo").await;
    page.assert_view_has("columns.last.sorted", "ascending")
        .assert_view_has("columns.next.sorted", json!(null))
        .assert_view_where("columns.last.url", |url: String| {
            url.contains("sort=-last") && url.contains("q=demo")
        });

    Ok(())
}

async fn splits_a_long_list(app: Application) -> laravel::Result<()> {
    app.travel_to(start());
    for number in 1..=21 {
        task(&format!("Task {number:02}"), "demo:clear", Timing::every_minutes(1)).await?;
    }
    assert_eq!(listed(&app, "/fobwatch").await.len(), 20);
    assert_eq!(listed(&app, "/fobwatch?page=2").await, ["Task 21"]);
    // The last page can disappear while somebody looks at it.
    assert_eq!(listed(&app, "/fobwatch?page=9").await, ["Task 21"]);
    app.get("/fobwatch?q=task&sort=-description")
        .await
        .assert_see("21 tasks")
        .assert_see("Page 1 of 2")
        .assert_view_where("list.next_page_url", |url: String| {
            url.contains("page=2") && url.contains("q=task") && url.contains("sort=-description")
        });

    Ok(())
}

async fn sends_the_list_alone_to_the_search(app: Application) -> laravel::Result<()> {
    app.travel_to(start());
    task("Report", "demo:clear", Timing::every_minutes(1)).await?;
    let list = app
        .get("/fobwatch?q=rep")
        .header("x-requested-with", "XMLHttpRequest")
        .await;
    list.assert_ok()
        .assert_fragment_is("results")
        .assert_header("vary", "X-Requested-With")
        .assert_see("Report");
    assert!(!list.text().contains("<html"));
    assert!(app.get("/fobwatch?q=rep").await.text().contains("<html"));

    Ok(())
}

async fn switches_a_task_off_and_on(app: Application) -> laravel::Result<()> {
    app.travel_to(start());
    let task = task("Report", "demo:clear", Timing::every_minutes(1)).await?;
    app.post(format!("/fobwatch/tasks/{}/disable", task.id))
        .from("/fobwatch?q=rep")
        .await
        .assert_redirect_back()
        .assert_session_has("fobwatch_done", "“Report” is off and no longer starts on its schedule.");
    let changed = Task::find_or_fail(task.id).await?;
    assert_eq!(
        (changed.enabled, changed.updated_by_name.as_deref()),
        (false, Some("Grace"))
    );

    app.post(format!("/fobwatch/tasks/{}/enable", task.id))
        .from("/fobwatch")
        .follow_redirects()
        .await
        .assert_ok()
        .assert_see("“Report” is on.");
    assert!(Task::find_or_fail(task.id).await?.enabled);
    app.post("/fobwatch/tasks/999/enable").await.assert_not_found();

    // Whoever switches on a task that can't be read learns why it stays off.
    tasks::disable(task.id, "test").await?;
    let id = task.id;
    db::query!("UPDATE fobwatch_tasks SET arguments = 'broken' WHERE id = {id}")
        .update()
        .await?;
    app.post(format!("/fobwatch/tasks/{id}/enable"))
        .from("/fobwatch")
        .follow_redirects()
        .await
        .assert_see("“Report” can't be switched on. Some of its settings can't be read.");

    Ok(())
}

async fn runs_a_task_now(app: Application) -> laravel::Result<()> {
    app.travel_to(start());
    let settings = TaskSettings {
        prevent_overlap: true,
        ..TaskSettings::new("Report", "demo:clear", Timing::every_minutes(1))
    };
    let task = tasks::create(settings, "test").await?;
    let address = format!("/fobwatch/tasks/{}/run", task.id);
    app.post(&address)
        .from("/fobwatch")
        .follow_redirects()
        .await
        .assert_see("“Report” starts in a moment.");
    let run = Run::query().sole().await?;
    assert_eq!(
        (run.kind, run.requested_by_name.as_deref()),
        (RunKind::Manual, Some("Grace"))
    );

    // It says why not, on the page where somebody asked.
    app.post(&address)
        .from("/fobwatch")
        .await
        .assert_redirect_back()
        .assert_session_present("fobwatch_problem");
    assert_eq!(Run::query().count().await?, 1);

    // The command has a new argument that it can't do without.
    let id = task.id;
    db::query!("UPDATE fobwatch_tasks SET command = 'demo:report' WHERE id = {id}")
        .update()
        .await?;
    app.post(&address)
        .from("/fobwatch")
        .await
        .assert_session_has("fobwatch_problem", "“Report” can't start. recipient: Fill this in.");

    Ok(())
}

async fn pauses_and_resumes(app: Application) -> laravel::Result<()> {
    app.travel_to(start());
    task("Report", "demo:clear", Timing::every_minutes(1)).await?;
    app.get("/fobwatch/pause").await.assert_ok().assert_see("For how long?");

    app.post("/fobwatch/pause")
        .form([("how", "240"), ("until", "")])
        .follow_redirects()
        .await
        .assert_see("All tasks have been paused since 9 Jul 2026, 08:30 (UTC) by Grace.")
        .assert_see("They start again automatically on 9 Jul 2026, 12:30 (UTC).")
        .assert_view_has("list.data.0.next", "9 Jul 2026, 12:31");
    app.post("/fobwatch/pause")
        .form([("how", "until"), ("until", "2026-07-10T09:00")])
        .await
        .assert_redirect_to("/fobwatch");
    assert_eq!(
        tasks::current_pause().await?.unwrap().until,
        Some("2026-07-10T09:00:00Z".parse()?)
    );
    // The scheduler starts what is due in the minute in which the pause ends.
    app.get("/fobwatch")
        .await
        .assert_view_has("list.data.0.next", "10 Jul 2026, 09:00");
    app.post("/fobwatch/pause")
        .form([("how", "open")])
        .await
        .assert_redirect();
    app.get("/fobwatch")
        .await
        .assert_see("They stay paused until somebody resumes them.")
        .assert_view_has("list.data.0.next", "When the tasks are resumed");

    app.delete("/fobwatch/pause")
        .from("/fobwatch")
        .follow_redirects()
        .await
        .assert_see("The tasks start again when they are due.")
        .assert_dont_see("All tasks have been paused")
        .assert_view_has("list.data.0.next", "9 Jul 2026, 08:31");
    assert!(tasks::current_pause().await?.is_none());

    Ok(())
}

async fn names_the_mistake_in_a_pause(app: Application) -> laravel::Result<()> {
    app.travel_to(start());
    for (how, until, problem) in [
        ("until", "2026-07-09T08:00", "This time has to be in the future."),
        ("until", "", "Write a date and a time, such as 2026-10-08 09:00."),
        ("until", "soon", "Write a date and a time, such as 2026-10-08 09:00."),
        ("7", "", "Choose how long the tasks are paused."),
        ("", "", "Choose how long the tasks are paused."),
    ] {
        app.post("/fobwatch/pause")
            .form([("how", how), ("until", until)])
            .await
            .assert_unprocessable()
            .assert_view_is("fobwatch::pause.show")
            .assert_view_has("problem", problem);
    }
    // What was typed is still there.
    app.post("/fobwatch/pause")
        .form([("how", "until"), ("until", "2026-07-09T08:00")])
        .await
        .assert_view_has("until", "2026-07-09T08:00")
        .assert_view_has("how", "until");
    assert!(tasks::current_pause().await?.is_none());

    Ok(())
}

async fn warns_when_no_scheduler_runs(app: Application) -> laravel::Result<()> {
    app.travel_to(start());
    app.get("/fobwatch").await.assert_see("The scheduler has never run");
    create!(Server {
        name: "web-1",
        last_seen_at: start(),
    })
    .await?;
    app.travel(3.minutes());
    app.get("/fobwatch").await.assert_view_has("layout.silent", json!(null));
    app.travel(1.minute());
    app.get("/fobwatch/pause")
        .await
        .assert_see("The scheduler isn't running, so no task starts. It last ran on 9 Jul 2026, 08:30 (UTC).");

    Ok(())
}

async fn remembers_the_colours(app: Application) -> laravel::Result<()> {
    app.get("/fobwatch").await.assert_view_has("layout.theme", "browser");
    app.post("/fobwatch/theme")
        .from("/fobwatch/pause")
        .form([("theme", "dark")])
        .await
        .assert_redirect_back()
        .assert_cookie("fobwatch_theme", "dark");
    let page = app.get("/fobwatch").cookie("fobwatch_theme", "dark").await;
    assert!(page.text().contains("data-theme=\"dark\""));

    app.post("/fobwatch/theme")
        .form([("theme", "\"><script>")])
        .await
        .assert_redirect()
        .assert_cookie_missing("fobwatch_theme");
    app.get("/fobwatch")
        .cookie("fobwatch_theme", "\"><script>")
        .await
        .assert_view_has("layout.theme", "browser");

    Ok(())
}
