//! A schedule manager for Laravel for Rust, a Rust alternative to Laravel Totem.
//!
//! It adds pages to an application where people decide when its console commands run and see what each run printed.
//! Add the provider in `src/app.rs`, run `laravel migrate`, and open `/fobwatch`:
//!
//! ```
//! use fobwatch::Fobwatch;
//! use laravel::Application;
//!
//! Application::configure().with_providers(|providers| {
//!     providers.add(Fobwatch::new().allow_commands(["reports:*", "backups:database"]));
//! });
//! ```
//!
//! The [guide](https://github.com/UpdevUK/fobwatch#documentation) has screenshots of the pages, and explains access,
//! schedules, messages and deployment. In code, start with these:
//!
//! - [`Fobwatch`] is the provider. It sets which commands can be scheduled, and who can open the pages.
//! - [`FobwatchConfig`] holds the settings from the environment.
//! - [`tasks`] creates, changes and runs tasks, with [`TaskSettings`], [`Timing`] and [`Arguments`].
//! - [`models`] reads the tasks and their history.
//! - [`events`] tells the application what happens, and lets it refuse a change.
//! - [`notifications`] has the message about a run, for tests.

mod changed_by;
mod cleaning;
mod cli;
mod commands;
pub mod events;
mod in_code;
pub mod models;
mod moment;
pub mod notifications;
mod outlook;
mod pages;
mod panics;
mod provider;
mod runner;
mod scheduler;
mod sealed;
mod settings;
pub mod tasks;
pub mod timing;
mod transfer;
mod words;

pub use changed_by::ChangedBy;
pub use commands::Arguments;
use commands::Catalogue;
pub use provider::Fobwatch;
pub use settings::FobwatchConfig;
pub use tasks::{OneOff, TaskSettings};
pub use timing::{Timing, TimingError};
