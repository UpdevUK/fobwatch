use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use laravel::process::Process;
use laravel::stream::StreamExt;
use tokio::sync::watch;

use super::Order;
use super::tail::Tail;
use crate::models::RunStatus;

/// How long a command has to end by itself after it was asked to.
const GRACE: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 10 });

/// How often to see whether the programs of a stopped command are gone.
#[cfg(unix)]
const LOOK_AGAIN: Duration = Duration::from_millis(100);

/// Gives both kinds of output one pipe, because the order between two pipes gets lost. The words of the command arrive as
/// parameters, so the shell never interprets them. `exec` puts the command in the place of the shell.
const ONE_PIPE: [&str; 3] = ["/bin/sh", "-c", r#"exec "$0" "$@" 2>&1"#];

/// A command of the application, ready to start.
pub(super) struct Child {
    pub(super) binary: PathBuf,
    /// The name of the command and its arguments.
    pub(super) words: Vec<String>,
    pub(super) time_limit: Option<Duration>,
}

/// How a run ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Ending {
    pub(super) status: RunStatus,
    pub(super) reason: Option<String>,
    pub(super) exit_code: Option<i32>,
}

impl Ending {
    pub(super) fn could_not_start(reason: impl Into<String>) -> Self {
        Self {
            status: RunStatus::CouldNotStart,
            reason: Some(reason.into()),
            exit_code: None,
        }
    }
}

impl Child {
    /// Runs the command to its end, or until its time is up or an order stops it.
    pub(super) async fn run(self, tail: Arc<Mutex<Tail>>, mut orders: watch::Receiver<Order>) -> Ending {
        // The shell would report such a file as the output of the command.
        if !is_program(&self.binary) {
            return Ending::could_not_start(format!(
                "The application's binary is no longer at {}.",
                self.binary.display()
            ));
        }

        let started = Process::new(self.line())
            .forever()
            .quietly()
            .on_output(move |output| {
                tail.lock().unwrap_or_else(PoisonError::into_inner).push(output.bytes());
            })
            .start();
        let mut child = match started {
            Ok(child) => child,
            Err(error) => {
                return Ending::could_not_start(format!("The command couldn't be started{}.", system_reason(&error)));
            }
        };

        let mut chunks = child.chunks();
        let ends = async { while chunks.next().await.is_some() {} };
        let time_is_up = async {
            match self.time_limit {
                Some(limit) => tokio::time::sleep(limit).await,
                None => std::future::pending().await,
            }
        };
        let stopped = tokio::select! {
            () = ends => None,
            () = time_is_up => Some(RunStatus::TimedOut),
            () = stop_order(&mut orders) => Some(RunStatus::Stopped),
        };
        // The framework puts each chunk into this stream until it is gone. A command that ignores the order and goes on
        // printing would fill the memory.
        drop(chunks);
        let result = match stopped {
            None => child.wait().await,
            Some(_) => {
                let (group, asked) = (child.id(), Instant::now());
                let result = child.stop(GRACE).await;
                end_the_rest(group, GRACE.saturating_sub(asked.elapsed())).await;
                result
            }
        };

        let exit_code = match result {
            Ok(result) => result.exit_code(),
            Err(error) => {
                return Ending {
                    status: RunStatus::Failed,
                    reason: Some(format!(
                        "The output of the command couldn't be read{}.",
                        system_reason(&error)
                    )),
                    exit_code: None,
                };
            }
        };
        let order = *orders.borrow();
        match stopped {
            Some(status) => Ending {
                reason: match status {
                    RunStatus::TimedOut => self
                        .time_limit
                        .map(|limit| format!("It took longer than {}.", minutes(limit))),
                    _ => order.reason(),
                },
                status,
                exit_code,
            },
            None if exit_code.is_none() && order == Order::Finish => Ending {
                status: RunStatus::Stopped,
                reason: Some("The scheduler was shut down.".to_owned()),
                exit_code,
            },
            None => Ending {
                status: if exit_code == Some(0) {
                    RunStatus::Succeeded
                } else {
                    RunStatus::Failed
                },
                reason: exit_code.is_none().then(|| {
                    "Something outside ended the command, for example the server because it ran out of memory."
                        .to_owned()
                }),
                exit_code,
            },
        }
    }

    fn line(&self) -> Vec<OsString> {
        let mut line: Vec<OsString> = if cfg!(unix) && Path::new(ONE_PIPE[0]).exists() {
            ONE_PIPE.map(OsString::from).to_vec()
        } else {
            Vec::new()
        };
        line.push(self.binary.clone().into_os_string());
        // Nobody is there to answer a question.
        line.push("--no-interaction".into());
        line.extend(self.words.iter().map(OsString::from));

        line
    }
}

/// Ends what a stopped command has left behind. The command itself may have obeyed while a program that it started goes on
/// or needs more time. All of them are in one process group, which has the number of the command.
#[cfg(unix)]
async fn end_the_rest(group: Option<u32>, grace: Duration) {
    use rustix::process::{Pid, Signal, kill_process_group, test_kill_process_group};

    let Some(group) = group.and_then(|id| i32::try_from(id).ok()).and_then(Pid::from_raw) else {
        return;
    };
    let ends = Instant::now() + grace;
    while test_kill_process_group(group).is_ok() {
        if Instant::now() >= ends {
            // It fails if the last one has ended by itself in between.
            let _ = kill_process_group(group, Signal::KILL);
            return;
        }
        tokio::time::sleep(LOOK_AGAIN).await;
    }
}

#[cfg(not(unix))]
async fn end_the_rest(_: Option<u32>, _: Duration) {}

/// Waits for an order that ends the run.
async fn stop_order(orders: &mut watch::Receiver<Order>) {
    if orders.wait_for(|order| order.stops()).await.is_err() {
        // Nobody can give orders any more, so the command runs to its end.
        std::future::pending().await
    }
}

/// Whether the file is there and may be started.
fn is_program(path: &Path) -> bool {
    let Ok(file) = path.metadata() else { return false };
    #[cfg(unix)]
    if std::os::unix::fs::PermissionsExt::mode(&file.permissions()) & 0o111 == 0 {
        return false;
    }

    file.is_file()
}

/// What the operating system says about an error. The framework's own text holds the whole command, with its secrets.
fn system_reason(error: &laravel::Error) -> String {
    error
        .downcast_ref::<std::io::Error>()
        .map(|error| format!(": {}", error.kind()))
        .unwrap_or_default()
}

fn minutes(limit: Duration) -> String {
    match limit.as_secs() / 60 {
        1 => "1 minute".to_owned(),
        minutes => format!("{minutes} minutes"),
    }
}
