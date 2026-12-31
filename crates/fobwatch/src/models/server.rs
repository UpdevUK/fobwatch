use laravel::model::model;
use laravel::time::Timestamp;

/// A server whose scheduler starts tasks.
#[model(table = "fobwatch_servers")]
pub struct Server {
    /// Its number.
    pub id: i64,
    /// Its name.
    pub name: String,
    /// When its scheduler last looked for due tasks.
    pub last_seen_at: Timestamp,
}
