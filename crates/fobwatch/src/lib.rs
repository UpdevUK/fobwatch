//! A schedule manager for Laravel for Rust, a Rust alternative to Laravel Totem.
//!
//! Fobwatch is being built. So far, it has its provider, [`Fobwatch`], its settings, [`FobwatchConfig`], and its tables,
//! which [`models`] reads. [`Timing`] works out when a task runs, and [`tasks`] creates and changes tasks.

mod changed_by;
#[cfg_attr(not(test), expect(dead_code, reason = "the pages and the runner will use the rest"))]
mod commands;
pub mod events;
pub mod models;
mod provider;
#[cfg_attr(not(test), expect(dead_code, reason = "the scheduler will use it"))]
mod runner;
mod sealed;
mod settings;
pub mod tasks;
pub mod timing;

pub use changed_by::ChangedBy;
pub use commands::Arguments;
pub use provider::Fobwatch;
pub use settings::FobwatchConfig;
pub use tasks::TaskSettings;
pub use timing::{Timing, TimingError};
