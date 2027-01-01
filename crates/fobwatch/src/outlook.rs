//! What runs next, with the pause and the switches taken into account.

use laravel::time::{Timestamp, ToSpan};

use crate::models::{Pause, Task};
use crate::timing::Occurrence;

/// From when on tasks start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Starts {
    /// Runs after this minute take place.
    After(Timestamp),
    /// Nothing starts until somebody resumes the tasks.
    WhenResumed,
}

/// Why a task has no next run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Next {
    At(Occurrence),
    Off,
    Paused,
    /// Its timing has no run in the next four years.
    Never,
    /// Its timing can't be read.
    Unknown,
}

impl Starts {
    pub(crate) fn new(pause: Option<&Pause>, now: Timestamp) -> Self {
        match pause {
            None => Self::After(now),
            Some(Pause { until: None, .. }) => Self::WhenResumed,
            // The scheduler looks a moment after the minute begins. A pause that ends with a full minute lets that
            // minute's runs through, and any other end is after that look.
            Some(Pause { until: Some(until), .. }) => Self::After(now.max(*until - 1.second())),
        }
    }

    pub(crate) fn next(self, task: &Task) -> Next {
        match self.several(task, 1) {
            Ok(runs) => runs.into_iter().next().map_or(Next::Never, Next::At),
            Err(none) => none,
        }
    }

    /// The next runs, or why there are none.
    pub(crate) fn several(self, task: &Task, most: usize) -> Result<Vec<Occurrence>, Next> {
        if !task.enabled {
            return Err(Next::Off);
        }
        let Self::After(moment) = self else {
            return Err(Next::Paused);
        };
        let plan = task.timing().ok().and_then(|timing| timing.plan(&task.timezone).ok());
        let runs: Vec<Occurrence> = plan.ok_or(Next::Unknown)?.upcoming(moment).take(most).collect();

        if runs.is_empty() { Err(Next::Never) } else { Ok(runs) }
    }
}
