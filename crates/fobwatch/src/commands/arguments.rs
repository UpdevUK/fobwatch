use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};

/// The arguments that a task gives its command.
///
/// They go by the names of the fields in the command's struct, such as `dry_run` for `--dry-run`. All values are text,
/// as on a command line, and the command reads them as it always does.
///
/// ```
/// use fobwatch::Arguments;
///
/// Arguments::new()
///     .with("recipient", "sales@example.com")
///     .with("days", 7)
///     // A list gets one value at a time.
///     .with("tag", "monthly")
///     .with("tag", "finance")
///     .flag("dry_run");
/// ```
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Arguments(BTreeMap<String, Vec<String>>);

impl Arguments {
    /// No arguments.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Gives an argument a value, after the ones that it has.
    #[must_use]
    #[expect(
        clippy::needless_pass_by_value,
        reason = "`with(\"days\", 7)` reads better than `with(\"days\", &7)`"
    )]
    pub fn with(mut self, name: impl Into<String>, value: impl ToString) -> Self {
        self.0.entry(name.into()).or_default().push(value.to_string());
        self
    }

    /// Gives an argument without a value, such as `--force`.
    #[must_use]
    pub fn flag(mut self, name: impl Into<String>) -> Self {
        self.0.entry(name.into()).or_default();
        self
    }

    /// The values of an argument, or `None` if it isn't given. A flag has no values.
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&[String]> {
        self.0.get(name).map(Vec::as_slice)
    }

    /// Whether there are none.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The names of the arguments that are given.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.0.keys().map(String::as_str)
    }

    pub(crate) fn set(&mut self, name: &str, values: Vec<String>) {
        self.0.insert(name.to_owned(), values);
    }
}

/// Shows only the names. A value can be a password.
impl fmt::Debug for Arguments {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Arguments")
            .field(&self.names().collect::<Vec<_>>())
            .finish()
    }
}
