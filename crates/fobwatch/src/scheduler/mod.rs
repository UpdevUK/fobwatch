//! Starts due tasks and whatever people ask for.
//!
//! The framework's `schedule:run` is a new process each minute. Fobwatch adds one callback to it, [`tick`], which adds a
//! run for each due task, starts waiting runs and waits until its commands have ended. Several of them can work at the
//! same time, on one server or on many. The database decides who gets a run.

mod due;
mod silence;
mod start;
mod stop;
mod worker;

use std::future::{Future, poll_fn};
use std::pin::Pin;
use std::task::Poll;
use std::time::Duration;

use laravel::config::app::Environment;
use laravel::db;
use laravel::time::Timestamp;
use tokio::task::JoinHandle;
use tokio::time::Instant;

use self::silence::Watch;
use self::stop::Signals;
pub(crate) use self::worker::minute_of_this_process;
use crate::models::RunStatus::{Lost, Running};
use crate::runner::record::{self, Worker};
use crate::runner::{Order, Orders};
use crate::{FobwatchConfig, cleaning};

/// How often a process shows that it still looks after its runs, and looks after those of others.
const BEAT: Duration = Duration::from_secs(15);

/// How often to look for orders while commands run, if the setting says to look for new runs only once.
const LOOK: Duration = Duration::from_secs(2);

/// The second at which a process stops looking for new runs. The next process takes over at the full minute.
const LAST_SECOND: i64 = 57;

/// A run that this process looks after.
struct Active {
    run_id: i64,
    orders: Orders,
    handle: JoinHandle<()>,
}

/// How this process behaves.
struct Mode {
    /// Whether it is a real `schedule:run`, and not a test or a program that calls the command itself.
    real: bool,
    /// How often it looks for new runs until the minute ends. None to look only once.
    look: Option<Duration>,
}

/// The work of one minute.
pub(crate) async fn tick() -> laravel::Result<()> {
    let mode = Mode::current();
    let minute = worker::minute(mode.real);
    let worker = worker::current();
    let mut signals = stop::listen(mode.real);

    let mut active = Vec::new();
    let result = rounds(&mode, &worker, minute, &mut signals, &mut active).await;
    // Whatever went wrong, the process must not end before its commands have. That would kill them.
    while !active.is_empty() {
        one_ends(&mut active).await;
    }
    signals.nobody_listens_any_more();

    match result {
        Err(_) if tables_are_missing().await => {
            if mode.real {
                return Err(laravel::Error::msg("the tables of Fobwatch are missing; run `migrate`"));
            }
            tracing::warn!("The tables of Fobwatch are missing, so it starts nothing");
            Ok(())
        }
        result => result,
    }
}

impl Mode {
    fn current() -> Self {
        let config = laravel::config();
        let real = is_real();
        let seconds = u64::from(config.section::<FobwatchConfig>().pickup_seconds);

        Self {
            real,
            look: Some(Duration::from_secs(seconds)).filter(|look| real && !look.is_zero()),
        }
    }
}

/// Whether this process was started as `schedule:run`. Only then does it own its signals and its time.
pub(crate) fn is_real() -> bool {
    !matches!(laravel::config().app.env, Environment::Testing)
        && std::env::args_os().skip(1).any(|argument| argument == "schedule:run")
}

async fn rounds(
    mode: &Mode,
    worker: &Worker,
    minute: Timestamp,
    signals: &mut Signals,
    active: &mut Vec<Active>,
) -> laravel::Result<()> {
    let limit = laravel::config().section::<FobwatchConfig>().max_parallel as usize;
    let ends = Instant::now() + until_second(minute, LAST_SECOND);
    let mut due_added = false;
    // Whether to look for runs even if this process should look only once: at first, and when a place becomes free.
    let mut may_start = true;
    let mut watch = Watch::default();
    let mut next_beat = Instant::now();
    let mut cleaned = false;

    loop {
        let open = signals.order() == Order::Run && (may_start || (mode.look.is_some() && Instant::now() < ends));

        if open && !due_added {
            match due::add(worker, minute).await {
                Ok(()) => due_added = true,
                Err(error) if !mode.real => return Err(error),
                Err(error) => {
                    // Without its tables, it would fail in the same way until the minute ends.
                    if tables_are_missing().await {
                        return Err(error);
                    }
                    laravel::report(error);
                }
            }
        }
        if open {
            note(mode, start::waiting(worker, limit, active, mode.real).await)?;
        }
        if due_added && !cleaned {
            cleaned = true;
            note(mode, cleaning::one_off_runs().await)?;
        }
        if Instant::now() >= next_beat {
            next_beat = Instant::now() + BEAT;
            for run in active.iter() {
                note(mode, record::beat(run.run_id, worker).await)?;
            }
            if mode.real {
                note(mode, watch.look(worker).await)?;
            }
        }
        if !active.is_empty() {
            note(mode, pass_on_orders(worker, active).await)?;
        }

        // Looking only once, it could never tell whether a silent run is lost. So it stays until it knows.
        let stays =
            signals.order() == Order::Run && Instant::now() < ends && (mode.look.is_some() || watch.is_unsure());
        if active.is_empty() && !stays {
            return Ok(());
        }

        may_start = false;
        let mut wake = next_beat.min(Instant::now() + mode.look.unwrap_or(LOOK));
        if stays {
            wake = wake.min(ends);
        }
        tokio::select! {
            () = tokio::time::sleep_until(wake) => {}
            () = one_ends(active) => may_start = Instant::now() < ends,
            order = signals.next() => for run in active.iter() {
                run.orders.give(order);
            }
        }
    }
}

/// Whether nobody has run `migrate` yet. False if the database doesn't answer.
async fn tables_are_missing() -> bool {
    let found = db::transaction(async |tx| tx.schema().has_table("fobwatch_tasks").await).await;

    matches!(found, Ok(false))
}

/// Waits until one of the runs is over, and takes it off the list. Never ends without any.
async fn one_ends(active: &mut Vec<Active>) {
    let result = poll_fn(|context| {
        let ended =
            active
                .iter_mut()
                .enumerate()
                .find_map(|(index, run)| match Pin::new(&mut run.handle).poll(context) {
                    Poll::Ready(result) => Some((index, result)),
                    Poll::Pending => None,
                });
        let Some((index, result)) = ended else {
            return Poll::Pending;
        };
        active.swap_remove(index);

        Poll::Ready(result)
    });
    if let Err(error) = result.await {
        laravel::report(laravel::Error::from(error));
    }
}

/// A failed look isn't the end: the database may be back at the next one. In a test, nobody would see the error.
fn note(mode: &Mode, result: laravel::Result<()>) -> laravel::Result<()> {
    match result {
        Err(error) if mode.real => {
            laravel::report(error);
            Ok(())
        }
        result => result,
    }
}

/// Tells the commands of this process what people did to their runs.
async fn pass_on_orders(worker: &Worker, active: &[Active]) -> laravel::Result<()> {
    let owner = &worker.owner;
    let (running, lost) = (Running, Lost);
    let runs: Vec<(i64, Option<Timestamp>)> = db::query!(
        "SELECT id, stop_requested_at FROM fobwatch_runs WHERE owner = {owner} AND status IN ({running}, {lost})"
    )
    .select_as()
    .await?;

    for run in active {
        match runs.iter().find(|(id, _)| *id == run.run_id) {
            Some((_, None)) => {}
            Some((_, Some(_))) => run.orders.give(Order::Stop),
            // Its task was deleted. A run that has just ended is missing as well, and doesn't listen any more.
            None => run.orders.give(Order::Deleted),
        }
    }

    Ok(())
}

/// The time from now until a second of the minute, measured on this server's clock.
fn until_second(minute: Timestamp, second: i64) -> Duration {
    let left = minute.as_second() + second - laravel::now().timestamp().as_second();

    Duration::from_secs(u64::try_from(left).unwrap_or(0))
}
