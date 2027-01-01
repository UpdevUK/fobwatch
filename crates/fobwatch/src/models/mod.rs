//! What Fobwatch keeps in the database.
//!
//! Read these as you like, for example for a page or a check of your own. Write only through the functions of this
//! crate: they check a change and dispatch its events.

mod pause;
mod run;
mod server;
mod task;

pub use self::pause::Pause;
pub use self::run::{Run, RunKind, RunOutput, RunStatus};
pub use self::server::Server;
pub use self::task::{NotifyOn, Task};
