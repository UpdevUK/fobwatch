//! A schedule manager for Laravel for Rust, a Rust alternative to Laravel Totem.
//!
//! Fobwatch is being built. So far, it has its provider, [`Fobwatch`], its settings, [`FobwatchConfig`], and its tables,
//! which [`models`] reads. [`Timing`] works out when a task runs.

#[cfg_attr(not(test), expect(dead_code, reason = "saving and running tasks will use it"))]
mod commands;
pub mod models;
mod provider;
mod settings;
pub mod timing;

pub use commands::Arguments;
pub use provider::Fobwatch;
pub use settings::FobwatchConfig;
pub use timing::{Timing, TimingError};
