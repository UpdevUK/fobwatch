//! The pages of a task and of its runs.
#![allow(clippy::unwrap_used, clippy::panic, reason = "a failed unwrap fails the test")]

mod support;

use fobwatch::models::{NotifyOn, Run, RunKind, RunOutput, RunStatus, Task};
use fobwatch::{Arguments, OneOff, TaskSettings, Timing, tasks};
use laravel::model::{create, update};
use laravel::testing::prelude::*;
use laravel::time::{Timestamp, ToSpan};
use laravel::{Application, db};

support::on_each_database! {
    shows_what_a_task_does
    says_what_keeps_a_task_from_working
    lists_the_runs_of_a_task
    shows_when_a_task_runs_after_a_pause
    compares_how_long_the_runs_took
    shows_a_run
    follows_a_run
    stops_a_run
    says_why_a_run_never_started
    shows_the_history
    runs_something_once
}

fn start() -> Timestamp {
    "2026-07-09T08:30:20Z".parse().unwrap()
}

async fn task(description: &str) -> laravel::Result<Task> {
    let settings = TaskSettings {
        arguments: Arguments::new().with("recipient", "Ada").with("api_token", "t0ps3cret"),
        timezone: "Europe/London".into(),
        notify_on: NotifyOn::Failure,
        email: Some("ada@example.com".into()),
        slack_webhook: Some("https://hooks.slack.com/services/hidden".into()),
        ..TaskSettings::new(description, "demo:report", Timing::hourly_at([15]))
    };

    Ok(tasks::create(settings, "Grace").await?)
}

/// Adds a run that started a number of minutes after the start.
async fn run(task: Option<&Task>, minute: i64, status: RunStatus) -> laravel::Result<Run> {
    let at = start() + minute.minutes();
    let over = !status.is_active();

    create!(Run {
        task_id: task.map(|task| task.id),
        kind: if task.is_some() {
            RunKind::Scheduled
        } else {
            RunKind::OneOff
        },
        command: "demo:report",
        command_line: "demo:report --api-token=(hidden) Ada",
        due_at: task.map(|_| at),
        status: status,
        server: "web-1",
        started_at: at,
        finished_at: over.then(|| at + 90.seconds()),
        duration_ms: over.then_some(90_000),
        created_at: at,
    })
    .await
}

async fn shows_what_a_task_does(app: Application) -> laravel::Result<()> {
    app.travel_to(start());
    let task = task("Weekly report").await?;
    let address = format!("/fobwatch/tasks/{}", task.id);
    app.get("/fobwatch").await.assert_see_html(&address);
    app.get(&address)
        .await
        .assert_ok()
        .assert_view_is("fobwatch::tasks.show")
        .assert_see("Weekly report")
        .assert_see("demo:report --api-token=(hidden) Ada")
        .assert_view_has("next.0", "9 Jul 2026, 10:15")
        .assert_view_has("next.2", "9 Jul 2026, 12:15")
        .assert_view_has("told", "ada@example.com, a Slack channel, when a run fails")
        .assert_view_has("created", "9 Jul 2026, 09:30 by Grace")
        .assert_see("It hasn't run yet.")
        .assert_dont_see("t0ps3cret")
        .assert_dont_see("services/hidden");

    tasks::disable(task.id, "Ada").await?;
    app.get(&address)
        .await
        .assert_view_has("next.0", "Not while it is off")
        .assert_view_has("updated", "9 Jul 2026, 09:30 by Ada");
    app.get("/fobwatch/tasks/999").await.assert_not_found();

    Ok(())
}

async fn says_what_keeps_a_task_from_working(app: Application) -> laravel::Result<()> {
    let id = task("Weekly report").await?.id;
    let address = format!("/fobwatch/tasks/{id}");
    let problems = async || {
        let page = app.get(&address).await;
        let problems = page.assert_ok().view_data("problems").unwrap();
        problems.as_array().unwrap().len()
    };
    assert_eq!(problems().await, 0);

    db::query!("UPDATE fobwatch_tasks SET command = 'demo:gone' WHERE id = {id}")
        .update()
        .await?;
    app.get(&address).await.assert_see("demo:gone");
    assert_eq!(problems().await, 1);

    db::query!(
        "UPDATE fobwatch_tasks SET arguments = 'broken', slack_webhook = 'broken', timing = '{{}}' WHERE id = {id}"
    )
    .update()
    .await?;
    app.get(&address)
        .await
        .assert_see("Its arguments can't be read")
        .assert_see("Its schedule can't be read")
        .assert_see("Its Slack webhook URL can't be read");
    assert_eq!(problems().await, 3);

    let timing = db::Json(Timing::every_minutes(5));
    db::query!(
        "UPDATE fobwatch_tasks SET command = 'demo:clear', arguments = NULL, slack_webhook = NULL,
             timing = {timing}, timezone = 'Mars/Olympus' WHERE id = {id}"
    )
    .update()
    .await?;
    app.get(&address).await.assert_see("Mars/Olympus");
    assert_eq!(problems().await, 1);

    Ok(())
}

async fn lists_the_runs_of_a_task(app: Application) -> laravel::Result<()> {
    let (one, other) = (task("One").await?, task("Other").await?);
    for minute in 0..21 {
        run(Some(&one), minute, RunStatus::Succeeded).await?;
    }
    run(Some(&other), 30, RunStatus::Failed).await?;

    let address = format!("/fobwatch/tasks/{}", one.id);
    let page = app.get(&address).await;
    page.assert_ok()
        .assert_view_has("runs.total", 21)
        .assert_view_has("runs.data.0.time", "9 Jul 2026, 09:50")
        .assert_view_has("runs.data.0.took", "1 min 30 s")
        .assert_view_has("average", "1 min 30 s")
        .assert_see("Page 1 of 2")
        .assert_dont_see("Failed");
    app.get(format!("{address}?page=2"))
        .await
        .assert_view_has("runs.data.0.time", "9 Jul 2026, 09:30");
    // Runs get deleted while somebody looks at them.
    app.get(format!("{address}?page=9"))
        .await
        .assert_see("Page 2 of 2")
        .assert_dont_see("It hasn't run yet.");
    app.get("/fobwatch/runs?page=9")
        .await
        .assert_see("Page 2 of 2")
        .assert_dont_see("No run matches.");

    Ok(())
}

async fn shows_when_a_task_runs_after_a_pause(app: Application) -> laravel::Result<()> {
    let task = task("Weekly report").await?;
    let address = format!("/fobwatch/tasks/{}", task.id);
    let next = async || {
        let page = app.get(&address).await;
        page.assert_ok().view_data("next").unwrap().clone()
    };
    let all = next().await;
    let times = all.as_array().unwrap();
    assert_eq!(times.len(), 3);

    // The pause ends when the second run is due.
    let plan = task.timing()?.plan(&task.timezone).unwrap();
    let second = plan.upcoming(laravel::now().timestamp()).nth(1).unwrap();
    tasks::pause(Some(second.at), "test").await?;
    assert_eq!(next().await.as_array().unwrap()[..2], times[1..]);

    Ok(())
}

async fn compares_how_long_the_runs_took(app: Application) -> laravel::Result<()> {
    app.travel_to(start());
    let reports = task("Reports").await?;
    let address = format!("/fobwatch/tasks/{}", reports.id);
    let lasted = async |task: &Task, minute, status, milliseconds: Option<i64>| {
        let mut run = run(Some(task), minute, status).await?;
        update!(run {
            duration_ms: milliseconds
        })
        .await?;
        Ok::<_, laravel::Error>(run.id)
    };

    // One run has nothing to be compared with, and a skipped one took no time.
    lasted(&reports, 1, RunStatus::Succeeded, Some(1000)).await?;
    lasted(&reports, 2, RunStatus::Skipped, None).await?;
    app.get(&address)
        .await
        .assert_ok()
        .assert_view_has("times", json!(null));

    let hung = lasted(&reports, 3, RunStatus::TimedOut, Some(3_600_000)).await?;
    let last = lasted(&reports, 4, RunStatus::Succeeded, Some(2000)).await?;
    // The runs of other tasks don't count.
    lasted(&task("Other").await?, 5, RunStatus::Succeeded, Some(9000)).await?;

    app.get(&address)
        .await
        .assert_view_has("times.missing", 27)
        .assert_view_has("times.first", "9 Jul 2026, 09:31")
        .assert_view_has("times.last", "9 Jul 2026, 09:34")
        // The run that hung doesn't push the others to the ground.
        .assert_view_has("times.longest", "2.0 s")
        .assert_view_has("times.bars.0.height", 10)
        .assert_view_has("times.bars.0.over", false)
        .assert_view_has("times.bars.1.id", hung)
        .assert_view_has("times.bars.1.height", 20)
        .assert_view_has("times.bars.1.over", true)
        .assert_view_has("times.bars.2.id", last)
        .assert_view_has("times.bars.2.about", "9 Jul 2026, 09:34 · Succeeded · 2.0 s")
        .assert_view_missing("times.bars.3")
        .assert_see_html(&format!("/fobwatch/runs/{last}"));

    Ok(())
}

async fn shows_a_run(app: Application) -> laravel::Result<()> {
    let task = task("Weekly report").await?;
    let mut failed = run(Some(&task), 0, RunStatus::Failed).await?;
    update!(failed { exit_code: 3 }).await?;
    create!(RunOutput {
        run_id: failed.id,
        output: "Line one\n<script>alert(1)</script>\n",
        truncated: true
    })
    .await?;
    app.get(format!("/fobwatch/runs/{}", failed.id))
        .await
        .assert_ok()
        .assert_header("cache-control", "no-store")
        .assert_view_has("headline", "Weekly report failed")
        .assert_view_has("reason", "The command ended with exit code 3.")
        .assert_view_has("started", "9 Jul 2026, 09:30")
        .assert_view_has("timezone", "Europe/London")
        .assert_view_has("took", "1 min 30 s")
        .assert_see("Line one")
        .assert_see_html("&lt;script&gt;")
        .assert_see("This is the end of its output.")
        .assert_see("web-1")
        .assert_dont_see("Stop run");

    // The run of a task that is gone, or of none.
    let once = run(None, 0, RunStatus::Succeeded).await?;
    app.get(format!("/fobwatch/runs/{}", once.id))
        .await
        .assert_ok()
        .assert_view_has("headline", "demo:report succeeded")
        .assert_view_has("started", "9 Jul 2026, 08:30")
        .assert_view_has("timezone", "UTC")
        .assert_see("It printed nothing.")
        .assert_dont_see("Open the task");
    app.get("/fobwatch/runs/999").await.assert_not_found();

    Ok(())
}

async fn follows_a_run(app: Application) -> laravel::Result<()> {
    app.travel_to(start() + 65.seconds());
    let task = task("Weekly report").await?;
    let mut active = run(Some(&task), 0, RunStatus::Running).await?;
    let mut output = create!(RunOutput {
        run_id: active.id,
        output: "Line one\n"
    })
    .await?;
    let address = format!("/fobwatch/runs/{}", active.id);
    app.get(&address)
        .await
        .assert_view_has("took", "1 min 5 s so far")
        // For browsers without JavaScript.
        .assert_see_html(r#"<noscript><meta http-equiv="refresh" content="5"></noscript>"#);

    let ask = async || app.get(&address).header("x-requested-with", "XMLHttpRequest").await;
    ask()
        .await
        .assert_ok()
        .assert_header_contains("vary", "X-Requested-With")
        .assert_see("Line one")
        .assert_see_html("data-active")
        .assert_see("Stop run")
        // Only what changes.
        .assert_dont_see("Open the task")
        .assert_dont_see_html("<html");

    update!(output {
        output: "Line one\nLine two\n"
    })
    .await?;
    update!(active {
        status: RunStatus::Succeeded,
        duration_ms: 66_000
    })
    .await?;
    let last = ask().await;
    last.assert_see("Line two").assert_dont_see_html("data-active");

    Ok(())
}

async fn stops_a_run(app: Application) -> laravel::Result<()> {
    let task = task("Weekly report").await?;
    let active = run(Some(&task), 0, RunStatus::Running).await?;
    let address = format!("/fobwatch/runs/{}", active.id);
    app.post(format!("{address}/stop")).await.assert_redirect_to(&address);
    let run = Run::find_or_fail(active.id).await?;
    assert_eq!(
        (run.status, run.stopped_by_name.as_deref()),
        (RunStatus::Running, Some("Grace"))
    );
    assert!(run.stop_requested_at.is_some());
    app.get(&address)
        .await
        .assert_see("It is being stopped by Grace.")
        .assert_dont_see("Stop run");

    // Nothing has to end if it hasn't started.
    let waiting = tasks::run_now(task.id, "Ada").await?;
    app.post(format!("/fobwatch/runs/{}/stop", waiting.id))
        .await
        .assert_redirect();
    assert_eq!(Run::find_or_fail(waiting.id).await?.status, RunStatus::Stopped);
    app.get(format!("/fobwatch/runs/{}", waiting.id))
        .await
        .assert_view_has("headline", "Weekly report was stopped")
        .assert_see("It never started.");
    app.post("/fobwatch/runs/999/stop").await.assert_not_found();

    Ok(())
}

async fn says_why_a_run_never_started(app: Application) -> laravel::Result<()> {
    let task = task("Weekly report").await?;
    let mut skipped = run(Some(&task), 0, RunStatus::Skipped).await?;
    let nothing: Option<Timestamp> = None;
    update!(skipped {
        reason: "An earlier run was still active.",
        started_at: nothing
    })
    .await?;
    app.get(format!("/fobwatch/runs/{}", skipped.id))
        .await
        .assert_view_has("reason", "An earlier run was still active.")
        .assert_view_has("due", "9 Jul 2026, 09:30")
        .assert_see("It never started.");

    Ok(())
}

async fn shows_the_history(app: Application) -> laravel::Result<()> {
    app.get("/fobwatch/runs")
        .await
        .assert_ok()
        .assert_see("Nothing has run yet");

    let (one, other) = (task("One").await?, task("Other").await?);
    run(Some(&one), 0, RunStatus::Succeeded).await?;
    run(Some(&other), 1, RunStatus::TimedOut).await?;
    run(Some(&one), 2, RunStatus::Lost).await?;
    run(None, 3, RunStatus::Running).await?;
    run(Some(&one), 24 * 60, RunStatus::Skipped).await?;

    let listed = async |query: &str| -> Vec<String> {
        let page = app.get(format!("/fobwatch/runs{query}")).await;
        let list = page.assert_ok().view_data("list").unwrap();
        let lines = list["data"].as_array().unwrap();

        lines
            .iter()
            .map(|line| {
                let text = |name: &str| line[name].as_str().unwrap().to_owned();
                format!("{} {}", text("title"), text("status"))
            })
            .collect()
    };
    assert_eq!(
        listed("").await,
        [
            "One skipped",
            "demo:report running",
            "One lost",
            "Other timed_out",
            "One succeeded"
        ]
    );
    assert_eq!(listed("?result=failure").await, ["One lost", "Other timed_out"]);
    assert_eq!(listed("?result=active").await, ["demo:report running"]);
    assert_eq!(listed("?result=succeeded").await, ["One succeeded"]);
    assert_eq!(listed("?task=none").await, ["demo:report running"]);
    assert_eq!(listed(&format!("?task={}&result=failure", one.id)).await, ["One lost"]);
    assert_eq!(listed("?date=2026-07-10").await, ["One skipped"]);
    assert_eq!(listed("?date=2026-07-08").await, [""; 0]);
    // One that started after midnight counts for the day that the list shows.
    let (created, started) = (start() - 32.hours() - 45.minutes(), start() - 32.hours());
    db::query!(
        "UPDATE fobwatch_runs SET created_at = {created}, due_at = NULL, started_at = {started} WHERE task_id IS NULL"
    )
    .update()
    .await?;
    assert_eq!(listed("?date=2026-07-07").await, [""; 0]);
    assert_eq!(listed("?date=2026-07-08").await, ["demo:report running"]);
    // What nobody can choose filters nothing.
    assert_eq!(listed("?result=odd&task=odd&date=odd").await.len(), 5);

    app.get("/fobwatch/runs?date=2026-07-01")
        .await
        .assert_see("No run matches.");
    app.get("/fobwatch/runs?result=active")
        .header("x-requested-with", "XMLHttpRequest")
        .await
        .assert_see("1 run")
        .assert_dont_see_html("<html");

    Ok(())
}

async fn runs_something_once(app: Application) -> laravel::Result<()> {
    let address = "/fobwatch/runs/new";
    app.get(address)
        .await
        .assert_ok()
        .assert_view_is("fobwatch::tasks.commands")
        .assert_see_html("/fobwatch/runs/new?command=demo%3Areport");
    app.get(format!("{address}?command=demo:report"))
        .await
        .assert_ok()
        .assert_view_has("fields.0.name", "recipient")
        .assert_view_has("time_limit_minutes", "60");

    let form = [
        ("command", "demo:report"),
        ("arguments[values][recipient]", ""),
        ("arguments[values][api_token]", "t0ps3cret"),
        ("time_limit_minutes", "soon"),
    ];
    app.post(address)
        .form(form)
        .await
        .assert_unprocessable()
        .assert_view_has("time_limit_minutes", "soon")
        .assert_see("Enter a whole number")
        .assert_dont_see("t0ps3cret");
    let form = [("command", "demo:report"), ("time_limit_minutes", "5")];
    app.post(address)
        .form(form)
        .await
        .assert_unprocessable()
        .assert_see("Fill this in.");
    let form = [("command", "migrate"), ("time_limit_minutes", "")];
    app.post(address).form(form).await.assert_unprocessable();
    assert_eq!(Run::query().count().await?, 0);

    let form = [
        ("command", "demo:report"),
        ("arguments[values][recipient]", "Ada"),
        ("arguments[values][api_token]", "t0ps3cret"),
        ("time_limit_minutes", ""),
    ];
    let answer = app.post(address).form(form).await;
    let run = Run::query().sole().await?;
    answer.assert_redirect_to(format!("/fobwatch/runs/{}", run.id));
    assert_eq!(
        (run.kind, run.status, run.time_limit_minutes),
        (RunKind::OneOff, RunStatus::Waiting, None)
    );
    assert_eq!(run.requested_by_name.as_deref(), Some("Grace"));
    assert_eq!(run.command_line, "demo:report --api-token=(hidden) Ada");
    app.get(format!("/fobwatch/runs/{}", run.id))
        .await
        .assert_see("It hasn't started yet.")
        .assert_dont_see("t0ps3cret");

    // The same from code.
    tasks::run_once(OneOff::new("demo:clear"), "Ada").await?;
    app.get("/fobwatch/runs?task=none")
        .await
        .assert_view_has("list.total", 2);

    Ok(())
}
