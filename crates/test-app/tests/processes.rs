//! What happens around a real `schedule:run`: its commands, its end, signals, and other processes.
#![allow(clippy::unwrap_used, reason = "a failed unwrap fails the test")]
#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use fobwatch::models::{Run, RunOutput, RunStatus};
use fobwatch::{Arguments, OneOff, TaskSettings, Timing, tasks};
use laravel::Application;
use laravel::testing::prelude::*;
use tokio::process::{Child, Command};
use tokio::time::Instant;

/// Only for these tests.
const KEY: &str = "base64:AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";

/// A folder and a database for one test.
struct Place {
    folder: PathBuf,
    app: Application,
}

impl Place {
    async fn new(test: &str) -> Self {
        let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join(test);
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let mut place = Self {
            app: Application::configure().create(),
            folder,
        };
        place.app = fobwatch_test_app::configure()
            .for_testing(&place.folder)
            .with_env("APP_KEY", KEY)
            .with_env("DATABASE_URL", place.database())
            .create();
        place.app.command("migrate").await.assert_successful();

        place
    }

    fn database(&self) -> String {
        format!("sqlite://{}/app.sqlite?mode=rwc", self.folder.display())
    }

    /// Starts `schedule:run` as cron does, on a server with this name.
    fn schedule_run(&self, server: &str, pickup: &str) -> Child {
        self.command(server, pickup).spawn().unwrap()
    }

    fn command(&self, server: &str, pickup: &str) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_fobwatch-test-app"));
        command
            .arg("schedule:run")
            .current_dir(&self.folder)
            .env("APP_ENV", "local")
            .env("APP_KEY", KEY)
            .env("DATABASE_URL", self.database())
            .env("FOBWATCH_SERVER", server)
            .env("FOBWATCH_PICKUP_SECONDS", pickup)
            .stdout(Stdio::null())
            .kill_on_drop(true);

        command
    }

    async fn task(&self, command: &str, arguments: Arguments) {
        self.app
            .scope(async || {
                let settings = TaskSettings {
                    arguments,
                    ..TaskSettings::new("Task", command, Timing::every_minutes(1))
                };
                tasks::create(settings, "test").await.unwrap();
            })
            .await;
    }

    async fn runs(&self) -> Vec<Run> {
        let mut runs = Vec::new();
        self.app
            .scope(async || runs = Run::query().order_by(Run::id).get().await.unwrap())
            .await;

        runs
    }

    /// Waits until the last run has this status.
    async fn wait_for(&self, status: RunStatus) -> Run {
        let began = Instant::now();
        loop {
            let last = self.runs().await.pop();
            if let Some(run) = last.as_ref().filter(|run| run.status == status) {
                return run.clone();
            }
            assert!(
                began.elapsed() < Duration::from_secs(100),
                "waiting for {status:?}: {last:?}"
            );
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    async fn output(&self) -> String {
        let mut text = String::new();
        self.app
            .scope(async || {
                if let Some(output) = RunOutput::query().first().await.unwrap() {
                    text = output.output;
                }
            })
            .await;

        text
    }
}

fn send(signal: &str, process: &Child) {
    let id = process.id().unwrap().to_string();
    let sent = std::process::Command::new("kill").args([signal, &id]).status().unwrap();
    assert!(sent.success());
}

/// Waits for the end of a process, and returns its exit code.
async fn ends_within(seconds: u64, mut process: Child) -> Option<i32> {
    let ended = tokio::time::timeout(Duration::from_secs(seconds), process.wait()).await;

    ended.expect("the process ends in time").unwrap().code()
}

#[tokio::test]
async fn a_minute_from_start_to_end() {
    let place = Place::new("a_minute_from_start_to_end").await;
    place.task("demo:count", Arguments::new().with("to", 4)).await;
    let exit_code = ends_within(20, place.schedule_run("one", "0")).await;
    assert_eq!(exit_code, Some(0));

    let runs = place.runs().await;
    assert_eq!(
        (runs.len(), runs[0].status, runs[0].exit_code),
        (1, RunStatus::Succeeded, Some(0))
    );
    let output = place.output().await;
    let numbers: Vec<_> = output
        .split_whitespace()
        .filter(|word| word.parse::<u32>().is_ok())
        .collect();
    // Errors come where they belong.
    assert_eq!(numbers, ["1", "2", "2", "3", "4", "4"], "{output}");
}

#[tokio::test]
async fn a_command_that_panics_has_failed() {
    let place = Place::new("a_command_that_panics_has_failed").await;
    place.task("demo:panic", Arguments::new()).await;
    ends_within(20, place.schedule_run("one", "0")).await;

    let runs = place.runs().await;
    assert_eq!(runs[0].status, RunStatus::Failed);
    assert!(place.output().await.contains("always panics"));
}

#[tokio::test]
async fn it_starts_what_people_ask_for_within_the_minute() {
    let place = Place::new("it_starts_what_people_ask_for_within_the_minute").await;
    // It stops looking at second 57.
    let second = laravel::time::Timestamp::now().as_second().rem_euclid(60);
    if second > 45 {
        tokio::time::sleep(Duration::from_secs(u64::try_from(60 - second).unwrap())).await;
    }
    let process = place.schedule_run("one", "1");
    tokio::time::sleep(Duration::from_secs(1)).await;

    let ask = async |to: i64| {
        let one_off = OneOff {
            arguments: Arguments::new().with("to", to),
            ..OneOff::new("demo:count")
        };
        tasks::run_once(one_off, "test").await.unwrap().id
    };
    place.app.scope(async || assert!(ask(1).await > 0)).await;
    place.wait_for(RunStatus::Succeeded).await;

    // And it stops them.
    place
        .app
        .scope(async || {
            let id = ask(1000).await;
            while Run::find_or_fail(id).await.unwrap().status == RunStatus::Waiting {
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            tasks::stop_run(id, "test").await.unwrap();
        })
        .await;
    place.wait_for(RunStatus::Stopped).await;
    send("-TERM", &process);
    assert_eq!(ends_within(3, process).await, Some(0));
}

#[tokio::test]
async fn told_to_stop_it_lets_its_commands_finish() {
    let place = Place::new("told_to_stop_it_lets_its_commands_finish").await;
    place.task("demo:count", Arguments::new().with("to", 20)).await;
    let process = place.schedule_run("one", "1");
    place.wait_for(RunStatus::Running).await;
    send("-TERM", &process);

    assert_eq!(ends_within(20, process).await, Some(0));
    assert_eq!(place.runs().await[0].status, RunStatus::Succeeded);
}

#[tokio::test]
async fn interrupted_it_stops_its_commands() {
    let place = Place::new("interrupted_it_stops_its_commands").await;
    place.task("demo:count", Arguments::new().with("to", 1000)).await;
    let process = place.schedule_run("one", "1");
    place.wait_for(RunStatus::Running).await;
    send("-INT", &process);
    ends_within(15, process).await;

    let run = place.runs().await.remove(0);
    assert_eq!(run.status, RunStatus::Stopped);
    assert_eq!(run.reason.as_deref(), Some("The scheduler was interrupted."));
}

#[tokio::test]
async fn it_leaves_signals_alone_once_its_work_is_done() {
    let place = Place::new("it_leaves_signals_alone_once_its_work_is_done").await;
    place.task("demo:count", Arguments::new().with("to", 1)).await;
    // A task of the application goes on after Fobwatch has finished.
    let process = place.command("one", "0").env("CALLBACK_SECONDS", "40").spawn().unwrap();
    place.wait_for(RunStatus::Succeeded).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    send("-TERM", &process);
    assert_eq!(ends_within(2, process).await, Some(143));

    // The same if the signal comes while a command is still running.
    let place = Place::new("it_leaves_signals_alone_afterwards").await;
    place.task("demo:count", Arguments::new().with("to", 10)).await;
    let process = place.command("one", "0").env("CALLBACK_SECONDS", "40").spawn().unwrap();
    place.wait_for(RunStatus::Running).await;
    send("-TERM", &process);
    assert_eq!(ends_within(6, process).await, Some(143));
    assert_eq!(place.runs().await[0].status, RunStatus::Succeeded);
}

#[tokio::test]
#[ignore = "takes up to two minutes"]
async fn another_server_notices_that_one_is_gone() {
    let place = Place::new("another_server_notices_that_one_is_gone").await;
    place.task("demo:count", Arguments::new().with("to", 1200)).await;
    let mut process = place.schedule_run("one", "1");
    place.wait_for(RunStatus::Running).await;
    // Its output is saved while it runs.
    tokio::time::sleep(Duration::from_secs(2)).await;
    process.kill().await.unwrap();
    let stop_the_task = async || drop(tasks::disable(1, "test").await.unwrap());
    place.app.scope(stop_the_task).await;

    // It needs 45 seconds to be sure, so it has to start with the minute, as cron does.
    let second = laravel::time::Timestamp::now().as_second().rem_euclid(60);
    tokio::time::sleep(Duration::from_secs(u64::try_from(60 - second).unwrap())).await;
    ends_within(58, place.schedule_run("two", "0")).await;

    let run = place.runs().await.remove(0);
    assert_eq!((run.status, run.server.as_deref()), (RunStatus::Lost, Some("one")));
    // The output so far is still there.
    assert!(place.output().await.starts_with('1'));
}
