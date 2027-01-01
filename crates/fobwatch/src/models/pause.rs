use laravel::model::model;
use laravel::time::Timestamp;

/// A time in which no task starts by itself.
#[model(table = "fobwatch_pauses")]
pub struct Pause {
    /// Its number.
    pub id: i64,
    /// When it began.
    pub paused_at: Timestamp,
    /// When it ends by itself. None if it lasts until somebody resumes.
    pub until: Option<Timestamp>,
    /// When somebody ended it.
    pub resumed_at: Option<Timestamp>,
    /// The key of the user who began it, or who changed last how long it lasts.
    pub paused_by_id: Option<String>,
    /// The name that this user had then.
    pub paused_by_name: Option<String>,
    /// The key of the user who ended it.
    pub resumed_by_id: Option<String>,
    /// The name that this user had then.
    pub resumed_by_name: Option<String>,
}
