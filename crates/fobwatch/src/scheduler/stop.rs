use std::time::Duration;

use tokio::sync::watch;

use crate::runner::Order;

/// How long a process takes to end when nothing is left to do.
const A_MOMENT: Duration = Duration::from_secs(1);

/// What the system tells this process.
pub(super) struct Signals {
    orders: watch::Receiver<Order>,
    /// Whether somebody still acts on a signal.
    listening: watch::Sender<bool>,
    /// Keeps the channel open if no task listens.
    _silent: watch::Sender<Order>,
}

/// Starts to listen for the signals that end a process.
///
/// Without this, `SIGTERM` would end the process at once, and take its commands with it. Only a real `schedule:run` may
/// do it, because it changes how the whole process reacts.
pub(super) fn listen(real: bool) -> Signals {
    let (sender, orders) = watch::channel(Order::Run);
    let (listening, still_listening) = watch::channel(true);
    if real {
        tokio::spawn(pass_on(sender.clone(), still_listening));
    }

    Signals {
        orders,
        listening,
        _silent: sender,
    }
}

impl Signals {
    /// What this process was told last.
    pub(super) fn order(&self) -> Order {
        *self.orders.borrow()
    }

    /// Waits for the next signal.
    pub(super) async fn next(&mut self) -> Order {
        if self.orders.changed().await.is_err() {
            std::future::pending::<()>().await;
        }

        *self.orders.borrow_and_update()
    }

    /// From now on, a signal ends the process at once, as it does without Fobwatch. Other tasks of the application may
    /// still be running in it.
    pub(super) fn nobody_listens_any_more(&self) {
        self.listening.send_replace(false);
    }
}

async fn pass_on(orders: watch::Sender<Order>, mut listening: watch::Receiver<bool>) {
    let Some(mut signals) = Listener::new() else { return };
    loop {
        tokio::select! {
            order = signals.next() => { orders.send_replace(order); }
            _ = listening.wait_for(|listening| !listening) => break,
        }
    }

    let mut order = *orders.borrow();
    if order == Order::Run {
        order = signals.next().await;
    } else {
        // The signal came while there was work left. If nothing else runs in this process, it ends by itself now.
        tokio::time::sleep(A_MOMENT).await;
    }
    // What a shell reports for a process that the signal has ended.
    std::process::exit(if order == Order::Interrupt { 130 } else { 143 });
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
