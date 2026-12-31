//! A schedule manager for Laravel for Rust, a Rust alternative to Laravel Totem.
//!
//! Fobwatch is being built. So far, it has its provider, [`Fobwatch`], its settings, [`FobwatchConfig`], and its tables,
//! which [`models`] reads. [`Timing`] works out when a task runs, and [`tasks`] creates and changes tasks.

mod changed_by;
mod cleaning;
mod cli;
#[cfg_attr(not(test), expect(dead_code, reason = "the pages will use the rest"))]
mod commands;
pub mod events;
pub mod models;
mod moment;
pub mod notifications;
mod outlook;
mod pages;
mod provider;
mod runner;
mod scheduler;
mod sealed;
mod settings;
pub mod tasks;
pub mod timing;
mod words;

pub use changed_by::ChangedBy;
pub use commands::Arguments;
use commands::Catalogue;
pub use provider::Fobwatch;
pub use settings::FobwatchConfig;
pub use tasks::{OneOff, TaskSettings};
pub use timing::{Timing, TimingError};
