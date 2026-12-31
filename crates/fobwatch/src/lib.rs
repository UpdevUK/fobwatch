//! A schedule manager for Laravel for Rust, a Rust alternative to Laravel Totem.
//!
//! Fobwatch is being built. So far, it has its provider, [`Fobwatch`], and works out when a task runs, with [`Timing`].

mod provider;
pub mod timing;

pub use provider::Fobwatch;
pub use timing::{Timing, TimingError};
