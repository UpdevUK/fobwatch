use std::sync::{Arc, Mutex, PoisonError};

use tokio::sync::watch;

use crate::runner::{Order, Orders};

/// What the system tells this process.
///
/// The framework hears the same signals. It starts no more tasks then, and waits for those that run. So the process ends
/// when the last of them has, whether it belongs to Fobwatch or to the application.
pub(super) struct Signals {
    orders: watch::Receiver<Order>,
    runs: Runs,
    /// Keeps the channel open if no task listens.
    _silent: watch::Sender<Order>,
}

/// The commands that have to hear of a signal.
type Runs = Arc<Mutex<Vec<Orders>>>;

/// Starts to listen for the signals that end a process. Only a real `schedule:run` may do it, because it changes how the
/// whole process reacts.
pub(super) fn listen(real: bool) -> Signals {
    let (sender, orders) = watch::channel(Order::Run);
    let runs = Runs::default();
    // Listens from this moment on, and not when the new task has its first turn.
    if let Some(signals) = real.then(Listener::new).flatten() {
        tokio::spawn(pass_on(signals, sender.clone(), Arc::clone(&runs)));
    }

    Signals {
        orders,
        runs,
        _silent: sender,
    }
}

impl Signals {
    /// What this process was told.
    pub(super) fn order(&self) -> Order {
        *self.orders.borrow()
    }

    /// Waits for the next signal.
    pub(super) async fn next(&mut self) {
        if self.orders.changed().await.is_err() {
            std::future::pending::<()>().await;
        }
    }

    /// Lets a command hear of each signal at once, even while the scheduler waits for the database.
    pub(super) fn reach(&self, run: &Orders) {
        let mut runs = self.runs.lock().unwrap_or_else(PoisonError::into_inner);
        runs.retain(Orders::are_heard);
        runs.push(run.clone());
        drop(runs);
        // One may have come before the command was on the list.
        run.give(self.order());
    }
}

async fn pass_on(mut signals: Listener, orders: watch::Sender<Order>, runs: Runs) {
    loop {
        let order = signals.next().await;
        orders.send_if_modified(|current| {
            // An interrupt stays one, whatever comes after it.
            let changes = *current != order && *current != Order::Interrupt;
            if changes {
                *current = order;
            }
            changes
        });
        for run in runs.lock().unwrap_or_else(PoisonError::into_inner).iter() {
            run.give(order);
        }
    }
}

#[cfg(unix)]
struct Listener {
    terminate: tokio::signal::unix::Signal,
    interrupt: tokio::signal::unix::Signal,
}

#[cfg(unix)]
impl Listener {
    fn new() -> Option<Self> {
        use tokio::signal::unix::{SignalKind, signal};

        let listener = signal(SignalKind::terminate())
            .and_then(|terminate| {
                Ok(Self {
                    terminate,
                    interrupt: signal(SignalKind::interrupt())?,
                })
            })
            .map_err(|error| laravel::report(laravel::Error::from(error)));

        listener.ok()
    }

    async fn next(&mut self) -> Order {
        tokio::select! {
            _ = self.terminate.recv() => Order::Finish,
            _ = self.interrupt.recv() => Order::Interrupt,
        }
    }
}

#[cfg(not(unix))]
struct Listener;

#[cfg(not(unix))]
impl Listener {
    fn new() -> Option<Self> {
        Some(Self)
    }

    async fn next(&mut self) -> Order {
        if tokio::signal::ctrl_c().await.is_err() {
            std::future::pending::<()>().await;
        }

        Order::Interrupt
    }
}
