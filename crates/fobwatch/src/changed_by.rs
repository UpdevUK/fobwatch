use std::fmt;

use serde::{Deserialize, Serialize};

/// Who changes a task, asks for a run or pauses everything.
///
/// Every change needs one, so that the pages can always say who it was. A name is enough:
///
/// ```no_run
/// # async fn example() -> laravel::Result<()> {
/// fobwatch::tasks::disable(7, "deploy script").await?;
/// # Ok(())
/// # }
/// ```
///
/// The pages use the user that is logged in. In an application without users, a middleware can put a `ChangedBy` into
/// the request's extensions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChangedBy {
    id: Option<String>,
    name: String,
}

impl ChangedBy {
    /// Somebody or something with this name.
    #[must_use]
    pub fn new(name: impl Into<String>) -> Self {
        let name: String = name.into();
        Self {
            id: None,
            // As long as the column.
            name: name.chars().take(255).collect(),
        }
    }

    /// Adds the key of the user, which stays the same when the name changes.
    #[must_use]
    pub fn with_id(mut self, id: impl fmt::Display) -> Self {
        self.id = Some(id.to_string().chars().take(255).collect());
        self
    }

    /// The key of the user.
    #[must_use]
    pub fn id(&self) -> Option<&str> {
        self.id.as_deref()
    }

    /// The name to show.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }
}

impl From<&str> for ChangedBy {
    fn from(name: &str) -> Self {
        Self::new(name)
    }
}

impl From<String> for ChangedBy {
    fn from(name: String) -> Self {
        Self::new(name)
    }
}

impl From<&Self> for ChangedBy {
    fn from(changed_by: &Self) -> Self {
        changed_by.clone()
    }
}

impl fmt::Display for ChangedBy {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.name)
    }
}
