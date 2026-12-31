#![allow(clippy::unwrap_used, reason = "a failed unwrap fails the test")]
#![cfg(all(unix, feature = "database-sqlite"))]

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use laravel::Application;
use laravel::config::database::ConnectionConfig;
use laravel::console::clap;
use laravel::db;
use laravel::event;
use laravel::notification::{self, NotificationFake};
use laravel::testing::MakesConsoleRequests;
use laravel::time::ToSpan;
use tokio::sync::watch;

use super::child::{Child, Ending};
use super::record::{Claim, Claimed, Worker, claim, finish, lose};
use super::tail::Tail;
use super::{Order, finished, run, sealed};
use crate::events::{RunFinished, RunStarted};
use crate::models::{NotifyOn, Run, RunOutput, RunStatus};
use crate::notifications::RunReport;
use crate::{Arguments, Fobwatch, TaskSettings, Timing, tasks};

macro_rules! commands {
    ($($type:ident $name:literal { $($field:tt)* })*) => {
        $(#[derive(Debug, clap::Parser)]
        #[command(name = $name)]
        struct $type { $($field)* }

        #[laravel::console::command]
        impl $type {
            async fn handle(self) -> laravel::Result<()> {
                unreachable!("the script plays the command")
            }
        })*

        fn application(binary: PathBuf) -> Application {
            Application::configure()
                .for_testing(env!("CARGO_MANIFEST_DIR"))
                .with_providers(|providers| {
                    providers.add(Fobwatch::new().allow_commands(["demo:*"]).binary(binary));
                })
                .with_commands(|commands, _| {
                    $(commands.add::<$type>();)*
                })
                .with_config(|config, _| {
                    let mut connection = ConnectionConfig::new("sqlite::memory:");
                    connection.max_connections = 1;
                    config.database.default = "app".into();
                    config.database.add_connection("app", connection);
                })
                .create()
        }
    };
}
commands! {
    Say "demo:say" { words: Vec<String> }
    Exit "demo:exit" { code: u8 }
    Slow "demo:slow" {}
    Killed "demo:killed" {}
}

fn script() -> PathBuf {
    PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/app.sh"))
}

fn child(words: &[&str]) -> Child {
    Child {
        binary: script(),
        words: words.iter().map(ToString::to_string).collect(),
        time_limit: None,
    }
}

/// Runs a command, gives it an order as soon as it prints something, and returns its result and output.
async fn run_child(child: Child, order: Order) -> (Ending, String) {
    let mut result = None;
    application(script())
        .scope(async || {
            let tail = Arc::new(Mutex::new(Tail::new(1000)));
            let (orders, receiver) = watch::channel(Order::Run);
            let (ending, ()) = tokio::join!(child.run(Arc::clone(&tail), receiver), async {
                while order != Order::Run && tail.lock().unwrap().seen() == 0 {
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
                orders.send_replace(order);
            });
            let text = tail.lock().unwrap().text().0;
            result = Some((ending, text));
        })
        .await;

    result.unwrap()
}

fn ending(status: RunStatus, reason: Option<&str>, exit_code: Option<i32>) -> Ending {
    Ending {
        status,
        reason: reason.map(ToOwned::to_owned),
        exit_code,
    }
}

#[test]
fn starts_the_new_version_after_a_deployment() {
    for (running, installed) in [
        ("/srv/app/bin/app", "/srv/app/bin/app"),
        ("/srv/app/bin/app (deleted)", "/srv/app/bin/app"),
        ("/srv/app (deleted)/app", "/srv/app (deleted)/app"),
    ] {
        assert_eq!(super::as_installed(running.into()), PathBuf::from(installed));
    }
}

#[tokio::test]
async fn words_reach_the_command_as_they_are() {
    let words = [
        "demo:say",
        "$(id)",
        "; exit 3",
        "a  b",
        "\"'\\",
        "*",
        "",
        "--no-interaction",
    ];
    let (result, output) = run_child(child(&words), Order::Run).await;
    assert_eq!(result, ending(RunStatus::Succeeded, None, Some(0)));
    assert_eq!(output, words[1..].join("\n") + "\n");
}

#[tokio::test]
async fn both_kinds_of_output_stay_in_order() {
    let (_, output) = run_child(child(&["demo:both"]), Order::Run).await;
    let expected: String = (1..=9).map(|number| format!("out {number}\nerr {number}\n")).collect();
    assert_eq!(output, expected);
}

#[tokio::test]
async fn only_exit_code_0_is_a_success() {
    let (result, _) = run_child(child(&["demo:exit", "--", "7"]), Order::Run).await;
    assert_eq!(result, ending(RunStatus::Failed, None, Some(7)));

    let (result, output) = run_child(child(&["demo:killed"]), Order::Run).await;
    assert_eq!((result.status, result.exit_code), (RunStatus::Failed, None));
    assert!(result.reason.unwrap().contains("outside"));
    assert_eq!(output, "ready\n");
}

#[tokio::test]
async fn a_command_ends_when_its_time_is_up() {
    let mut slow = child(&["demo:slow"]);
    slow.time_limit = Some(Duration::from_millis(300));
    let began = Instant::now();
    let (result, output) = run_child(slow, Order::Run).await;
    assert_eq!(result.status, RunStatus::TimedOut);
    assert!(result.reason.unwrap().starts_with("It took longer than"));
    assert_eq!(output, "ready\n");
    assert!(began.elapsed() < Duration::from_secs(5));
}

#[tokio::test]
async fn an_order_ends_a_command() {
    for (order, reason) in [
        (Order::Stop, None),
        (Order::Interrupt, Some("The scheduler was interrupted.")),
        (Order::Deleted, Some("The task was deleted.")),
    ] {
        let (result, output) = run_child(child(&["demo:slow"]), order).await;
        assert_eq!(result, ending(RunStatus::Stopped, reason, None));
        assert_eq!(output, "ready\n");
    }
}

#[tokio::test]
async fn a_command_that_ignores_the_order_is_killed() {
    let (result, output) = run_child(child(&["demo:stubborn"]), Order::Stop).await;
    assert_eq!(result, ending(RunStatus::Stopped, None, None));
    // What it said in the meantime is kept.
    assert!(output.starts_with("ready\n") && output.contains("not now"), "{output}");
}

#[tokio::test]
async fn nothing_that_a_stopped_command_started_goes_on() {
    let began = Instant::now();
    let (result, output) = run_child(child(&["demo:parent"]), Order::Stop).await;
    assert_eq!(result.status, RunStatus::Stopped);
    // It had the same time to end by itself as the command.
    assert!(began.elapsed() >= Duration::from_secs(1));

    let started = output.lines().next().unwrap_or_default();
    assert!(started.parse::<u32>().is_ok(), "{output}");
    for _ in 0..50 {
        let alive = std::process::Command::new("kill")
            .args(["-0", started])
            .output()
            .unwrap();
        if !alive.status.success() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("the program {started} is still there");
}

#[tokio::test]
async fn a_scheduler_that_ends_lets_its_commands_finish() {
    let (result, _) = run_child(child(&["demo:say", "hello"]), Order::Finish).await;
    assert_eq!(result.status, RunStatus::Succeeded);

    // The system told the command as well, so it isn't its fault that it ended.
    let (result, _) = run_child(child(&["demo:killed"]), Order::Finish).await;
    assert_eq!(
        result,
        ending(RunStatus::Stopped, Some("The scheduler was shut down."), None)
    );
}

#[tokio::test]
async fn a_missing_program_is_a_result() {
    let mut missing = child(&["demo:say"]);
    missing.binary = "/nowhere/app".into();
    let (result, _) = run_child(missing, Order::Run).await;
    assert_eq!(result.status, RunStatus::CouldNotStart);
    assert!(result.reason.unwrap().contains("/nowhere/app"));

    // A file that isn't a program.
    let mut missing = child(&["demo:say", "t0ps3cret"]);
    missing.binary = concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml").into();
    let (result, _) = run_child(missing, Order::Run).await;
    assert_eq!(result.status, RunStatus::CouldNotStart);

    // The framework's message has the whole command in it.
    let mut result = None;
    application(script())
        .scope(async || {
            let _nothing_starts = laravel::process::fake().prevent_stray_processes();
            let (_orders, receiver) = watch::channel(Order::Run);
            let tail = Arc::new(Mutex::new(Tail::new(1000)));
            result = Some(child(&["demo:say", "t0ps3cret"]).run(tail, receiver).await);
        })
        .await;
    let result = result.unwrap();
    assert_eq!(result.status, RunStatus::CouldNotStart);
    assert!(!result.reason.unwrap().contains("t0ps3cret"));
}

/// Adds a waiting run.
async fn add(command: &str, arguments: &Arguments, active_key: Option<&str>) -> i64 {
    let now = laravel::now().timestamp();
    let arguments = sealed::seal(arguments).unwrap();
    db::query!(
        "INSERT INTO fobwatch_runs (kind, command, arguments, command_line, status, active_key, created_at, updated_at)
         VALUES ('one_off', {command}, {arguments}, {command}, 'waiting', {active_key}, {now}, {now})"
    )
    .insert()
    .await
    .unwrap();

    Run::query().order_by(Run::id.desc()).first().await.unwrap().unwrap().id
}

fn worker(server: &str) -> Worker {
    Worker {
        owner: laravel::str::uuid7().to_string(),
        server: server.into(),
    }
}

/// Claims and runs a run, and returns it with its output.
async fn run_to_its_end(id: i64) -> (Run, Option<RunOutput>) {
    let Claimed::Ours(claim) = claim(id, &worker("one"), None).await.unwrap() else {
        panic!("the run is free");
    };
    let started = Run::find_or_fail(id).await.unwrap();
    assert_eq!(
        (started.status, started.server.as_deref()),
        (RunStatus::Running, Some("one"))
    );
    assert!(started.started_at.is_some());
    let (_orders, receiver) = watch::channel(Order::Run);
    run(started, claim, receiver, false).await;

    let output = RunOutput::query()
        .filter(RunOutput::run_id.eq(id))
        .first()
        .await
        .unwrap();
    (Run::find_or_fail(id).await.unwrap(), output)
}

#[tokio::test]
async fn records_how_a_run_went() {
    let app = application(script());
    app.command("migrate").await.assert_successful();
    app.scope(async || {
        let events = event::fake();
        let words = Arguments::new().with("words", "hello").with("words", "--you");
        let (run, output) = run_to_its_end(add("demo:say", &words, None).await).await;
        assert_eq!(
            (run.status, run.exit_code, run.reason),
            (RunStatus::Succeeded, Some(0), None)
        );
        assert!(run.duration_ms.is_some() && run.finished_at >= run.started_at);
        assert!(run.sealed_arguments.is_none());
        let output = output.unwrap();
        assert_eq!((output.output.as_str(), output.truncated), ("hello\n--you\n", false));
        events.assert_dispatched_where::<RunStarted>(|event| event.run_id == run.id);
        events.assert_dispatched_where::<RunFinished>(|event| event.status == RunStatus::Succeeded);

        let (run, output) = run_to_its_end(add("demo:exit", &Arguments::new().with("code", 3), None).await).await;
        assert_eq!((run.status, run.exit_code), (RunStatus::Failed, Some(3)));
        // Nothing printed, nothing stored.
        assert!(output.is_none());
    })
    .await;
}

#[tokio::test]
async fn records_why_a_command_could_not_start() {
    let app = application(script());
    app.command("migrate").await.assert_successful();
    app.scope(async || {
        let events = event::fake();
        let none = Arguments::new();
        let reason = async |id| {
            let (run, output) = run_to_its_end(id).await;
            assert_eq!((run.status, run.exit_code), (RunStatus::CouldNotStart, None));
            assert_eq!((run.started_at, run.duration_ms), (None, None));
            assert!(output.is_none());
            run.reason.unwrap()
        };
        assert_eq!(
            reason(add("demo:gone", &none, None).await).await,
            "The application has no command called demo:gone."
        );
        assert_eq!(
            reason(add("migrate", &none, None).await).await,
            "The command migrate isn't allowed here. A developer can allow it."
        );
        assert_eq!(reason(add("demo:exit", &none, None).await).await, "Code: Fill this in.");

        let id = add("demo:say", &none, None).await;
        db::query!("UPDATE fobwatch_runs SET arguments = 'broken' WHERE id = {id}")
            .update()
            .await
            .unwrap();
        assert!(reason(id).await.contains("a different application key"));
        events.assert_not_dispatched::<RunStarted>();
        events.assert_dispatched_times::<RunFinished>(4);
    })
    .await;
}

#[tokio::test]
async fn a_result_counts_even_if_the_output_cannot_be_saved() {
    let app = application(script());
    app.command("migrate").await.assert_successful();
    app.scope(async || {
        db::query!(
            "CREATE TRIGGER full BEFORE INSERT ON fobwatch_run_output
             BEGIN SELECT RAISE(ABORT, 'the disk is full'); END"
        )
        .statement()
        .await
        .unwrap();
        let words = Arguments::new().with("words", "hello");
        let (run, output) = run_to_its_end(add("demo:say", &words, None).await).await;
        assert_eq!((run.status, run.exit_code), (RunStatus::Succeeded, Some(0)));
        assert!(output.is_none());
    })
    .await;
}

#[tokio::test]
async fn only_one_process_gets_a_run() {
    let app = application(script());
    app.command("migrate").await.assert_successful();
    app.scope(async || {
        let none = Arguments::new();
        let (first, second) = (add("demo:say", &none, None).await, add("demo:say", &none, None).await);
        assert!(matches!(
            claim(first, &worker("one"), Some("7")).await.unwrap(),
            Claimed::Ours(_)
        ));
        assert_eq!(claim(first, &worker("two"), Some("7")).await.unwrap(), Claimed::Gone);
        assert_eq!(
            claim(second, &worker("two"), Some("7")).await.unwrap(),
            Claimed::Overlaps
        );
        assert_eq!(claim(99, &worker("two"), None).await.unwrap(), Claimed::Gone);
        assert_eq!(Run::find_or_fail(second).await.unwrap().status, RunStatus::Waiting);
    })
    .await;
}

#[tokio::test]
async fn a_late_result_replaces_lost_but_not_the_result_of_others() {
    let app = application(script());
    app.command("migrate").await.assert_successful();
    app.scope(async || {
        for (status, ends_as) in [("lost", RunStatus::Succeeded), ("stopped", RunStatus::Stopped)] {
            let id = add("demo:say", &Arguments::new(), None).await;
            let Claimed::Ours(claim) = claim(id, &worker("one"), None).await.unwrap() else {
                panic!("the run is free");
            };
            let started = Run::find_or_fail(id).await.unwrap();
            db::query!("UPDATE fobwatch_runs SET status = {status} WHERE id = {id}")
                .update()
                .await
                .unwrap();
            let (_orders, receiver) = watch::channel(Order::Run);
            run(started, claim, receiver, false).await;
            assert_eq!(Run::find_or_fail(id).await.unwrap().status, ends_as);
        }
    })
    .await;
}

/// A task that keeps one run, and tells people when it fails and when it works again.
async fn say() -> i64 {
    let settings = TaskSettings {
        keep_runs: Some(1),
        email: Some("ops@example.com".into()),
        notify_on: NotifyOn::FailureAndRecovery,
        ..TaskSettings::new("Say", "demo:say", Timing::every_minutes(1))
    };

    tasks::create(settings, "test").await.unwrap().id
}

/// A run of the task that this process has claimed.
async fn started(task_id: i64) -> (Run, Claim) {
    let id = tasks::run_now(task_id, "test").await.unwrap().id;
    let Claimed::Ours(claim) = claim(id, &worker("one"), None).await.unwrap() else {
        panic!("the run is free");
    };

    (Run::find_or_fail(id).await.unwrap(), claim)
}

async fn runs_with(order: Order, (started, claim): (Run, Claim)) -> RunStatus {
    let id = started.id;
    let (_orders, receiver) = watch::channel(order);
    run(started, claim, receiver, false).await;

    Run::find_or_fail(id).await.unwrap().status
}

/// What other processes do when they hear nothing of a run.
async fn is_lost(run: &Run) {
    let lost = lose(run.id, 1).await.unwrap().unwrap();
    finished(&lost).await;
}

fn subjects(notifications: &NotificationFake) -> Vec<String> {
    let sent = notifications.sent::<RunReport>();

    sent.iter()
        .map(|sent| sent.mail().unwrap().subject().to_owned())
        .collect()
}

#[tokio::test]
async fn people_hear_once_that_a_task_works_after_a_loss() {
    let app = application(script());
    app.command("migrate").await.assert_successful();
    app.scope(async || {
        // The lost run was stopped, and so was the next one.
        for order in [Order::Interrupt, Order::Stop] {
            let notifications = notification::fake();
            let task = say().await;
            assert_eq!(runs_with(Order::Run, started(task).await).await, RunStatus::Succeeded);
            let lost = started(task).await;
            is_lost(&lost.0).await;
            assert_eq!(runs_with(order, lost).await, RunStatus::Stopped);
            assert_eq!(runs_with(order, started(task).await).await, RunStatus::Stopped);
            for _ in 0..2 {
                assert_eq!(runs_with(Order::Run, started(task).await).await, RunStatus::Succeeded);
            }
            assert_eq!(
                subjects(&notifications),
                ["Say was lost", "Say works again"],
                "{order:?}"
            );
        }

        let ending = Ending {
            status: RunStatus::Succeeded,
            reason: None,
            exit_code: Some(0),
        };
        let took = Duration::from_secs(1);
        let save =
            async |(run, claim): &(Run, Claim)| finish(run, claim, &ending, took, "", false).await.unwrap().unwrap();

        // Its result had to be saved again, because the answer of the database got lost.
        let notifications = notification::fake();
        let task = say().await;
        let lost = started(task).await;
        is_lost(&lost.0).await;
        save(&lost).await;
        finished(&save(&lost).await).await;
        assert_eq!(subjects(&notifications), ["Say was lost", "Say works again"]);

        // The answer to the loss itself got lost, so the framework sent the same write again. A later one is not the same.
        let notifications = notification::fake();
        let task = say().await;
        let (run, claim) = started(task).await;
        app.freeze_time();
        assert!(lose(run.id, 1).await.unwrap().is_some());
        is_lost(&run).await;
        app.travel(1.second());
        assert!(lose(run.id, 1).await.unwrap().is_none());
        finished(&save(&(run, claim)).await).await;
        assert_eq!(subjects(&notifications), ["Say was lost", "Say works again"]);

        // Its result comes while listeners are still busy with a newer one.
        let notifications = notification::fake();
        let task = say().await;
        let lost = started(task).await;
        is_lost(&lost.0).await;
        let newer = save(&started(task).await).await;
        finished(&save(&lost).await).await;
        finished(&newer).await;
        assert_eq!(subjects(&notifications), ["Say was lost", "Say works again"]);
    })
    .await;
}

#[tokio::test]
async fn people_hear_of_a_recovery_more_than_a_day_after_a_loss() {
    let app = application(script());
    app.command("migrate").await.assert_successful();
    app.scope(async || {
        let notifications = notification::fake();
        let task = say().await;
        let lost = started(task).await;
        is_lost(&lost.0).await;
        assert_eq!(runs_with(Order::Stop, lost).await, RunStatus::Stopped);
        for order in [Order::Stop, Order::Run, Order::Run] {
            app.travel(25.hours());
            runs_with(order, started(task).await).await;
        }
        assert_eq!(subjects(&notifications), ["Say was lost", "Say works again"]);
        // The task keeps one run, and the loss is no longer needed.
        assert_eq!(Run::query().count().await.unwrap(), 1);
    })
    .await;
}

#[tokio::test]
async fn people_hear_once_of_a_recovery_if_the_clock_of_a_server_is_late() {
    let app = application(script());
    app.command("migrate").await.assert_successful();
    app.scope(async || {
        for (order, heard) in [(Order::Run, 2), (Order::Stop, 1)] {
            let notifications = notification::fake();
            let task = say().await;
            let lost = started(task).await;
            is_lost(&lost.0).await;
            // Another server has recorded the loss. The clock of this one is three minutes behind.
            app.travel(-3.minutes());
            runs_with(order, lost).await;
            assert_eq!(subjects(&notifications).len(), heard, "{order:?}");
            for _ in 0..4 {
                app.travel(1.minute());
                runs_with(Order::Run, started(task).await).await;
                assert_eq!(
                    subjects(&notifications),
                    ["Say was lost", "Say works again"],
                    "{order:?}"
                );
            }
        }
    })
    .await;
}

#[tokio::test]
async fn people_hear_that_a_lost_run_worked() {
    let app = application(script());
    app.command("migrate").await.assert_successful();
    app.scope(async || {
        // How another run of the task ended, how many minutes after this one was lost, and who hears of it.
        for (other, minutes, is_told) in [
            (None, 0, true),
            (Some("succeeded"), -1, true),
            (Some("lost"), 1, true),
            (Some("failed"), 1, true),
            // People already know from this one that the task works.
            (Some("succeeded"), 1, false),
        ] {
            let task_id = say().await;
            let (started, claim) = started(task_id).await;
            let id = started.id;
            let lost = laravel::now().timestamp() - 5.minutes();
            db::query!(
                "UPDATE fobwatch_runs SET status = 'lost', finished_at = {lost}, lost_at = {lost} WHERE id = {id}"
            )
            .update()
            .await
            .unwrap();
            if let Some(other) = other {
                let ended = lost + minutes.minutes();
                let lost = (other == "lost").then_some(ended);
                db::query!(
                    "INSERT INTO fobwatch_runs
                         (task_id, kind, command, command_line, status, finished_at, lost_at, created_at, updated_at)
                     VALUES ({task_id}, 'manual', 'demo:say', 'demo:say', {other}, {ended}, {lost}, {ended}, {ended})"
                )
                .insert()
                .await
                .unwrap();
            }

            let notifications = notification::fake();
            let (_orders, receiver) = watch::channel(Order::Run);
            run(started, claim, receiver, false).await;
            let case = format!("{other:?} after {minutes} minutes");
            assert_eq!(
                Run::find_or_fail(id).await.unwrap().status,
                RunStatus::Succeeded,
                "{case}"
            );
            if is_told {
                notifications
                    .assert_sent_where::<RunReport>(|sent| sent.mail().unwrap().subject() == "Say works again");
            } else {
                notifications.assert_nothing_sent();
            }
        }
    })
    .await;
}

#[tokio::test]
async fn a_deleted_run_gets_no_result() {
    let app = application(script());
    app.command("migrate").await.assert_successful();
    app.scope(async || {
        let id = add("demo:say", &Arguments::new().with("words", "a"), None).await;
        let Claimed::Ours(claim) = claim(id, &worker("one"), None).await.unwrap() else {
            panic!("the run is free");
        };
        let started = Run::find_or_fail(id).await.unwrap();
        db::query!("DELETE FROM fobwatch_runs WHERE id = {id}")
            .delete()
            .await
            .unwrap();
        let events = event::fake();
        let (_orders, receiver) = watch::channel(Order::Run);
        run(started, claim, receiver, false).await;
        events.assert_not_dispatched::<RunFinished>();
        assert_eq!(RunOutput::query().count().await.unwrap(), 0);
    })
    .await;
}
