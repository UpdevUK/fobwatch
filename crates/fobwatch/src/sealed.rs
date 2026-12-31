//! Encrypted columns that are opened by hand.
//!
//! The framework's `Encrypted<T>` opens a value while it loads the row. One value from an older key would then fail the
//! query for all tasks, and nothing would run.

use serde::Serialize;
use serde::de::DeserializeOwned;

pub(crate) fn seal<T: Serialize>(value: &T) -> laravel::Result<String> {
    laravel::crypt::encrypt(value)
}

pub(crate) fn open<T: DeserializeOwned>(sealed: &str) -> laravel::Result<T> {
    laravel::crypt::decrypt(sealed)
}
