//! The last runs of a task as a row of bars, the newest on the right.

use std::collections::HashMap;

use laravel::db;
use laravel::lang;
use laravel::time::Timestamp;
use serde::Serialize;

use crate::models::{Run, RunStatus};
use crate::{moment, words};

/// How many runs the list of tasks shows for each.
const IN_LIST: usize = 12;
/// How many runs the page of a task compares.
const IN_CHART: usize = 30;
/// The heights that a bar can have. The style sheet has a class for each.
const STEPS: i64 = 20;

#[derive(Debug, Serialize)]
struct Bar {
    id: i64,
    status: RunStatus,
    /// What it stands for, in words.
    about: String,
    /// From 1 to 20.
    height: i64,
    /// Whether it took longer than the chart is high.
    over: bool,
}

/// How the last runs of a task went.
#[derive(Debug, Serialize)]
pub(super) struct Recent {
    /// For people who don't see the bars.
    summary: String,
    bars: Vec<Bar>,
    /// How many places stay empty because it hasn't run often enough.
    missing: usize,
}

/// How long the last runs of a task took.
#[derive(Debug, Serialize)]
pub(super) struct Times {
    bars: Vec<Bar>,
    missing: usize,
    /// The longest run that worked, or of all if none did. The chart is that high.
    longest: String,
    /// When the first and the last of them were.
    first: String,
    last: String,
}

#[derive(db::FromRow)]
struct Row {
    id: i64,
    task_id: i64,
    status: RunStatus,
    duration_ms: Option<i64>,
    started_at: Option<Timestamp>,
    due_at: Option<Timestamp>,
    created_at: Timestamp,
}

/// The last runs of each task, for the list. Tasks that never ran aren't in it.
pub(super) async fn of_tasks(zones: &HashMap<i64, String>) -> laravel::Result<HashMap<i64, Recent>> {
    let ids: Vec<i64> = zones.keys().copied().collect();
    if ids.is_empty() {
        return Ok(HashMap::new());
    }
    let before = IN_LIST - 1;
    let before = i64::try_from(before).unwrap_or(i64::MAX);
    // A task with fewer runs has no run in that place, so all of them count.
    let rows: Vec<Row> = db::query!(
        "SELECT runs.id, runs.task_id, runs.status, runs.duration_ms,
                runs.started_at, runs.due_at, runs.created_at
         FROM fobwatch_tasks tasks
         JOIN fobwatch_runs runs ON runs.task_id = tasks.id AND runs.id >= COALESCE(
             (SELECT older.id FROM fobwatch_runs older WHERE older.task_id = tasks.id
              ORDER BY older.id DESC LIMIT 1 OFFSET {before}), 0)
         WHERE tasks.id IN ({...ids})
         ORDER BY runs.id"
    )
    .select_as()
    .await?;

    let mut tasks: HashMap<i64, Vec<Row>> = HashMap::new();
    for row in rows {
        tasks.entry(row.task_id).or_default().push(row);
    }

    Ok(tasks
        .into_iter()
        .map(|(task, rows)| {
            let zone = zones.get(&task).map_or("UTC", String::as_str);
            let failed = rows.iter().filter(|row| row.status.is_failure()).count();
            let recent = Recent {
                summary: summary(rows.len(), failed),
                missing: IN_LIST.saturating_sub(rows.len()),
                bars: rows
                    .iter()
                    .map(|row| {
                        let at = moment::stands_for(row.started_at, row.due_at, row.created_at);
                        bar(row.id, row.status, at, row.duration_ms, 1, zone)
                    })
                    .collect(),
            };
            (task, recent)
        })
        .collect())
}

/// How long the last runs of a task took. None if there is nothing to compare.
pub(super) async fn times(task: i64, zone: &str) -> laravel::Result<Option<Times>> {
    let mut runs: Vec<Run> = Run::query()
        .filter(Run::task_id.eq(task) & Run::duration_ms.is_not_null())
        .order_by(Run::id.desc())
        .limit(IN_CHART as u64)
        .get()
        .await?;
    runs.reverse();
    let (Some(first), Some(last)) = (runs.first(), runs.last()) else {
        return Ok(None);
    };
    if runs.len() < 2 {
        return Ok(None);
    }
    let when = |run: &Run| moment::stands_for(run.started_at, run.due_at, run.created_at);
    // A run that hung until its time limit would make all the others look alike.
    let longest = |all: bool| {
        runs.iter()
            .filter(|run| all || run.status == RunStatus::Succeeded)
            .filter_map(|run| run.duration_ms)
            .max()
    };
    let longest = longest(false).or_else(|| longest(true)).unwrap_or(0);

    Ok(Some(Times {
        missing: IN_CHART - runs.len(),
        longest: words::duration(longest),
        first: moment::on_clock(when(first), zone),
        last: moment::on_clock(when(last), zone),
        bars: runs
            .iter()
            .map(|run| bar(run.id, run.status, when(run), run.duration_ms, longest, zone))
            .collect(),
    }))
}

fn bar(id: i64, status: RunStatus, at: Timestamp, took: Option<i64>, longest: i64, zone: &str) -> Bar {
    let mut about = vec![moment::on_clock(at, zone), words::status(status)];
    about.extend(took.map(words::duration));

    Bar {
        id,
        status,
        about: about.join(" · "),
        height: height(took.unwrap_or(0), longest),
        over: took.unwrap_or(0) > longest,
    }
}

/// The step that comes closest. Even the shortest run has a bar.
fn height(took: i64, longest: i64) -> i64 {
    let longest = longest.max(1);

    ((took * STEPS + longest / 2) / longest).clamp(1, STEPS)
}

fn summary(runs: usize, failed: usize) -> String {
    match failed {
        0 => lang::choice!(
            runs,
            "The last run didn't fail.",
            "None of the last :count runs failed."
        ),
        _ => lang::get!(":failed of the last :count runs failed.", failed = failed, count = runs),
    }
}

#[cfg(test)]
mod tests {
    use super::height;

    #[test]
    fn heights() {
        for (took, longest, expected) in [
            (0, 0, 1),
            (0, 100, 1),
            (1, 1000, 1),
            (500, 1000, 10),
            (980, 1000, 20),
            (1000, 1000, 20),
            (9000, 1000, 20),
        ] {
            assert_eq!(height(took, longest), expected, "{took} of {longest}");
        }
    }
}
