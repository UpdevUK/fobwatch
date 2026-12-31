//! Runs the command of one run, and records how it went.

mod child;
pub(crate) mod record;
mod tail;
#[cfg(test)]
mod tests;

use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use laravel::time::Timestamp;
use tokio::sync::{Notify, watch};

use self::child::{Child, Ending};
use self::record::Claim;
use self::tail::Tail;
use crate::commands::{Arguments, Catalogue};
use crate::events::{RunFinished, RunStarted, tell};
use crate::models::{Run, RunStatus};
use crate::{FobwatchConfig, cleaning, notifications, panics, sealed};

/// How often the output of a running command is saved. More often at first, because somebody may be waiting for it.
const SAVE_EVERY: Duration = Duration::from_secs(5);
const FIRST_SAVE: Duration = Duration::from_secs(1);

/// How long to wait before saving a result again.
const TRY_AGAIN_AFTER: Duration = Duration::from_secs(2);

/// The same in a test, where nobody wants to wait for a database that is gone.
const IN_TESTS: [Duration; 2] = [Duration::from_secs(1), Duration::from_millis(50)];

/// How long a result is worth another try when the database can't be reached.
const KEEP_TRYING: Duration = Duration::from_secs(600);

/// How commands are started. The developer can change it for tests.
#[derive(Debug, Clone, Default)]
pub(crate) struct RunnerOptions {
    /// The program of the application, if it isn't the one that runs now.
    pub(crate) binary: Option<PathBuf>,
}

/// What a running command is told.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Order {
    /// Nothing special.
    Run,
    /// The scheduler stops as soon as its commands have ended.
    Finish,
    /// Somebody stopped the run.
    Stop,
    /// Somebody interrupted the scheduler.
    Interrupt,
    /// The task was deleted.
    Deleted,
}

impl Order {
    const fn stops(self) -> bool {
        !matches!(self, Self::Run | Self::Finish)
    }

    fn reason(self) -> Option<String> {
        match self {
            // The run already says who stopped it.
            Self::Run | Self::Finish | Self::Stop => None,
            Self::Interrupt => Some("The scheduler was interrupted.".to_owned()),
            Self::Deleted => Some("The task was deleted.".to_owned()),
        }
    }
}

/// Gives orders to a running command.
#[derive(Clone)]
pub(crate) struct Orders(watch::Sender<Order>);

impl Orders {
    pub(crate) fn new() -> (Self, watch::Receiver<Order>) {
        let (sender, receiver) = watch::channel(Order::Run);

        (Self(sender), receiver)
    }

    /// Gives an order. The first one that stops the command stays, because it is the reason.
    pub(crate) fn give(&self, order: Order) {
        self.0.send_if_modified(|current| {
            let changes = !current.stops() && *current != order;
            if changes {
                *current = order;
            }
            changes
        });
    }

    /// Whether the command still listens.
    pub(crate) fn are_heard(&self) -> bool {
        !self.0.is_closed()
    }
}

/// Runs the command of a run that this process has claimed.
///
/// Never fails: whatever goes wrong is the result of the run. `patient` is false in tests.
pub(crate) async fn run(run: Run, claim: Claim, orders: watch::Receiver<Order>, patient: bool) {
    let output_kb = laravel::config().section::<FobwatchConfig>().output_kb as usize;
    let tail = Arc::new(Mutex::new(Tail::new(output_kb * 1024)));
    let mut began = Instant::now();
    let (ending, duration) = match prepare(&run) {
        Err(ending) => (ending, began.elapsed()),
        Ok(child) => {
            tell(panics::catch(RunStarted::new(&run).dispatch()).await);
            began = Instant::now();
            let over = Notify::new();
            let (ended, ()) = tokio::join!(
                async {
                    // In a task of its own, so that a panic is a result as well.
                    let ended = laravel::task::spawn(child.run(Arc::clone(&tail), orders)).await;
                    let duration = began.elapsed();
                    over.notify_one();
                    let ending = ended.unwrap_or_else(|error| Ending {
                        status: RunStatus::Failed,
                        reason: Some(format!("The scheduler lost the command: {error}.")),
                        exit_code: None,
                    });

                    (ending, duration)
                },
                save_output_until(&over, run.id, &tail),
            );
            ended
        }
    };
    let [keep_trying, try_again_after] = if patient {
        [KEEP_TRYING, TRY_AGAIN_AFTER]
    } else {
        IN_TESTS
    };

    let (output, truncated) = tail.lock().unwrap_or_else(PoisonError::into_inner).text();
    let finished = loop {
        match record::finish(&run, &claim, &ending, duration, &output, truncated).await {
            Ok(finished) => break finished,
            Err(error) => {
                laravel::report(error);
                if began.elapsed() > duration + keep_trying {
                    return;
                }
                tokio::time::sleep(try_again_after).await;
            }
        }
    };
    // Without a row, the task was deleted while the command ran.
    if let Some(finished) = finished {
        follow_up(&finished.run, finished.lost_at).await;
    }
}

/// Does what follows when a run is over, whatever its result. A failure here doesn't change the result.
pub(crate) async fn finished(run: &Run) {
    follow_up(run, None).await;
}

async fn follow_up(run: &Run, lost_at: Option<Timestamp>) {
    tell(panics::catch(RunFinished::new(run).dispatch()).await);
    notifications::send(run, lost_at).await;
    if let Err(error) = cleaning::after(run).await {
        laravel::report(error);
    }
}

/// Turns the stored command into words, with the rules and the arguments as they are now.
fn prepare(run: &Run) -> Result<Child, Ending> {
    let arguments = match run.sealed_arguments.as_deref().map(sealed::open::<Arguments>) {
        None => Arguments::new(),
        Some(Ok(arguments)) => arguments,
        Some(Err(error)) => {
            laravel::report(error);
            return Err(Ending::could_not_start(
                "Its arguments can't be read, because they were saved with a different application key. Enter them again.",
            ));
        }
    };
    let catalogue = Catalogue::current();
    let command = catalogue
        .find(&run.command)
        .map_err(|problem| Ending::could_not_start(problem.to_string()))?;
    let mut words = vec![run.command.clone()];
    words.extend(
        command
            .words(&arguments)
            .map_err(|problems| Ending::could_not_start(problems.to_string()))?,
    );

    Ok(Child {
        binary: binary()
            .map_err(|error| Ending::could_not_start(format!("The application's binary can't be found: {error}.")))?,
        words,
        time_limit: run
            .time_limit_minutes
            .and_then(|minutes| u64::try_from(minutes).ok())
            .map(|minutes| Duration::from_secs(minutes * 60)),
    })
}

/// The program to start commands with.
pub(crate) fn binary() -> std::io::Result<PathBuf> {
    if let Some(binary) = &laravel::config().section::<RunnerOptions>().binary {
        return Ok(binary.clone());
    }

    Ok(as_installed(std::env::current_exe()?))
}

/// Linux adds a word to the path when a new version has replaced the program. The new one is the right one to start.
fn as_installed(running: PathBuf) -> PathBuf {
    let replaced = running.to_str().and_then(|path| path.strip_suffix(" (deleted)"));

    replaced.map_or_else(|| running.clone(), PathBuf::from)
}

/// Saves new output from time to time, so that people can follow it.
async fn save_output_until(over: &Notify, run_id: i64, tail: &Mutex<Tail>) {
    let mut saved = 0;
    let mut pause = FIRST_SAVE;
    loop {
        tokio::select! {
            () = over.notified() => return,
            () = tokio::time::sleep(pause) => {}
        }
        pause = SAVE_EVERY.min(pause * 2);

        let (seen, (output, truncated)) = {
            let tail = tail.lock().unwrap_or_else(PoisonError::into_inner);
            if tail.seen() == saved {
                continue;
            }
            (tail.seen(), tail.text())
        };
        match record::save_output(run_id, &output, truncated).await {
            Ok(()) => saved = seen,
            Err(error) => laravel::report(error),
        }
    }
}
