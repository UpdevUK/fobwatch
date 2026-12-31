use laravel::db;
use laravel::model::{create, update};
use laravel::time::{SignedDuration, Timestamp};
use laravel::validation::{ValidationError, invalid};

use super::refused;
use crate::ChangedBy;
use crate::events::{TasksPaused, TasksResumed, tell};
use crate::models::Pause;

/// The longest pause with an end: ten years.
const LONGEST: SignedDuration = SignedDuration::from_hours(10 * 366 * 24);

/// Keeps all tasks from starting when they are due, until a time or until somebody [resumes](resume) them.
///
/// Each task keeps its own switch. Commands that are running go on, and a task can still be run by hand. If the tasks are
/// paused already, only the end changes.
///
/// # Errors
///
/// Refuses a time that has passed or is more than ten years away, under the name `until`, and fails if the database does.
pub async fn pause(until: Option<Timestamp>, by: impl Into<ChangedBy>) -> Result<Pause, ValidationError> {
    let by = by.into();
    let pause = db::transaction(async |_| {
        let now = laravel::now().timestamp();
        if until.is_some_and(|until| until <= now) {
            invalid!(until => "This time has to be in the future.");
        }
        if until.is_some_and(|until| until - now > LONGEST) {
            invalid!(until => "Choose a time within the next ten years, or pause until somebody resumes.");
        }
        let Some(mut pause) = current_pause().await? else {
            return create!(Pause {
                paused_at: now,
                until: until,
                paused_by_id: by.id(),
                paused_by_name: by.name(),
            })
            .await;
        };
        update!(pause {
            until: until,
            paused_by_id: by.id(),
            paused_by_name: by.name(),
        })
        .await?;

        Ok(pause)
    })
    .await
    .map_err(refused)?;
    tell(TasksPaused { until, by }.dispatch().await);

    Ok(pause)
}

/// Ends the pause. Returns false if there is none.
///
/// Runs that are missed during the pause don't start later.
///
/// # Errors
///
/// Fails if the database does.
pub async fn resume(by: impl Into<ChangedBy>) -> laravel::Result<bool> {
    let by = by.into();
    let mut any = false;
    // Two people who paused at the same moment have made two.
    while let Some(mut pause) = current_pause().await? {
        update!(pause {
            resumed_at: laravel::now().timestamp(),
            resumed_by_id: by.id(),
            resumed_by_name: by.name(),
        })
        .await?;
        any = true;
    }
    if any {
        tell(TasksResumed { by }.dispatch().await);
    }

    Ok(any)
}

/// Returns the pause that holds at this moment.
///
/// # Errors
///
/// Fails if the database does.
pub async fn current_pause() -> laravel::Result<Option<Pause>> {
    Pause::query()
        .filter(Pause::resumed_at.is_null())
        .filter(Pause::until.is_null() | Pause::until.gt(laravel::now().timestamp()))
        .order_by(Pause::id.desc())
        .first()
        .await
}
