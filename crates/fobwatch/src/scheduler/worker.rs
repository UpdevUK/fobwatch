use std::sync::OnceLock;

use laravel::db;
use laravel::time::{Timestamp, ToSpan};

use crate::FobwatchConfig;
use crate::runner::record::Worker;
use crate::settings::SERVER_LENGTH;

/// For how long a server that has stopped looking for tasks is listed.
const FORGET_AFTER_HOURS: i64 = 24;

/// The minute in which this process started. The framework chose its own due tasks for the same one.
static STARTED: OnceLock<Timestamp> = OnceLock::new();

/// Remembers when this process started. Other providers and tasks may take their time before our turn comes, and the
/// minute could be over by then.
pub(crate) fn minute_of_this_process() {
    if super::is_real() {
        STARTED.get_or_init(|| laravel::now().timestamp());
    }
}

/// The minute that this process works for.
pub(super) fn minute(real: bool) -> Timestamp {
    let started = STARTED.get().copied().filter(|_| real);
    let started = started.unwrap_or_else(|| laravel::now().timestamp());

    Timestamp::from_second(started.as_second().div_euclid(60) * 60).unwrap_or(started)
}

/// This process, on this server.
pub(super) fn current() -> Worker {
    Worker {
        owner: laravel::str::uuid7().to_string(),
        server: server_name(),
    }
}

/// The name of this server: the setting, or what the machine calls itself. In lower case, because MySQL takes `Web-1`
/// and `web-1` for the same.
fn server_name() -> String {
    let name = laravel::config().section::<FobwatchConfig>().server.clone();
    let name = name.unwrap_or_else(|| gethostname::gethostname().to_string_lossy().into_owned());
    let name: String = name.trim().to_lowercase().chars().take(SERVER_LENGTH).collect();

    if name.is_empty() { "unnamed".to_owned() } else { name }
}

/// Shows that the scheduler of this server works, and forgets servers that haven't done so for a day.
pub(super) async fn sign_in(worker: &Worker) -> laravel::Result<()> {
    let (name, now) = (&worker.server, laravel::now().timestamp());
    let known = db::query!("UPDATE fobwatch_servers SET last_seen_at = {now} WHERE name = {name}")
        .update()
        .await?;
    if known == 0 {
        let added = db::transaction(async |_| {
            db::query!("INSERT INTO fobwatch_servers (name, last_seen_at) VALUES ({name}, {now})")
                .insert()
                .await
        })
        .await;
        // MySQL doesn't count a row that already had this time.
        if let Err(error) = added
            && !db::is_unique_violation(&error)
        {
            return Err(error);
        }
    }
    let old = now - FORGET_AFTER_HOURS.hours();
    db::query!("DELETE FROM fobwatch_servers WHERE last_seen_at < {old}")
        .delete()
        .await?;

    Ok(())
}
