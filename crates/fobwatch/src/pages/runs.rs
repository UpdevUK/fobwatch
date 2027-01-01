//! What ran, and what it printed.

use std::collections::HashMap;

use laravel::db::Builder;
use laravel::lang;
use laravel::pagination::Paginator;
use laravel::prelude::*;
use laravel::time::{SignedDuration, Timestamp, civil};
use laravel::view::View;
use serde::Serialize;

use super::layout::Layout;
use super::sender;
use crate::models::{Run, RunKind, RunOutput, RunStatus, Task};
use crate::timing::find_zone;
use crate::{FobwatchConfig, moment, tasks, words};

pub(super) const PER_PAGE: u64 = 20;

/// The statuses that have a filter of their own, beside "didn't work" and "not over yet".
const FILTERS: [(&str, RunStatus); 3] = [
    ("succeeded", RunStatus::Succeeded),
    ("stopped", RunStatus::Stopped),
    ("skipped", RunStatus::Skipped),
];

#[laravel::query]
pub struct Filter {
    /// `failure`, `active` or a status, or anything else for all.
    #[default]
    result: String,
    /// The number of a task, or `none` for commands that ran without one.
    #[default]
    task: String,
    /// A day, such as `2026-10-08`.
    #[default]
    date: String,
}

/// A line of a list of runs.
#[derive(Debug, Serialize)]
pub(super) struct Line {
    id: i64,
    /// What ran, unless the page is about one task.
    title: Option<String>,
    command_line: String,
    status: RunStatus,
    label: String,
    reason: Option<String>,
    time: String,
    took: Option<String>,
    server: Option<String>,
    /// Who asked for it, if it wasn't due.
    by: Option<String>,
}

impl Line {
    pub(super) fn new(run: Run, title: Option<String>, timezone: &str) -> Self {
        Self {
            id: run.id,
            title,
            status: run.status,
            label: words::status(run.status),
            reason: words::reason(&run),
            time: moment::on_clock(moment::stands_for(run.started_at, run.due_at, run.created_at), timezone),
            took: run.duration_ms.map(words::duration),
            by: (run.kind != RunKind::Scheduled).then(|| by(&run)),
            command_line: run.command_line,
            server: run.server,
        }
    }
}

fn by(run: &Run) -> String {
    match &run.requested_by_name {
        Some(name) => lang::get!("by :name", name = name),
        None => lang::get!("by somebody"),
    }
}

/// The history of all tasks, and of the commands that ran without one.
pub async fn index(Query(filter): Query<Filter>, request: Request) -> laravel::Result<View> {
    let timezone = laravel::config().section::<FobwatchConfig>().timezone.clone();
    let mut names: Vec<(i64, String)> = Task::all()
        .await?
        .into_iter()
        .map(|task| (task.id, task.description))
        .collect();
    names.sort_by_key(|(_, name)| name.to_lowercase());

    let mut query = Run::query();
    query = match filter.result.as_str() {
        "failure" => query.filter(Run::status.is_in([
            RunStatus::Failed,
            RunStatus::TimedOut,
            RunStatus::CouldNotStart,
            RunStatus::Lost,
        ])),
        "active" => query.filter(Run::status.is_in([RunStatus::Waiting, RunStatus::Running])),
        name => match FILTERS.into_iter().find(|(known, _)| *known == name) {
            Some((_, status)) => query.filter(Run::status.eq(status)),
            None => query,
        },
    };
    query = match filter.task.as_str() {
        "none" => query.filter(Run::task_id.is_null()),
        number => match number.parse::<i64>() {
            Ok(task) => query.filter(Run::task_id.eq(task)),
            Err(_) => query,
        },
    };
    if let Some((start, end)) = day(&filter.date, &timezone) {
        // The day of the time that the list shows.
        query = query.filter(
            (Run::started_at.ge(start) & Run::started_at.lt(end))
                | (Run::started_at.is_null() & Run::due_at.ge(start) & Run::due_at.lt(end))
                | (Run::started_at.is_null()
                    & Run::due_at.is_null()
                    & Run::created_at.ge(start)
                    & Run::created_at.lt(end)),
        );
    }
    let runs = page_of(query).await?;
    let any = runs.items().is_empty() && Run::query().exists().await?;

    let titles: HashMap<i64, &String> = names.iter().map(|(id, name)| (*id, name)).collect();
    let list: Paginator<Line> = runs.map(|run| {
        let title = match run.task_id {
            Some(task) => titles.get(&task).map(|name| (*name).clone()),
            None => None,
        };
        let title = title.unwrap_or_else(|| run.command.clone());
        Line::new(run, Some(title), &timezone)
    });
    let results: Vec<(&str, String)> = [
        ("", lang::get!("All results")),
        ("failure", lang::get!("Didn't work")),
        ("active", lang::get!("Waiting or running")),
    ]
    .into_iter()
    .chain(FILTERS.map(|(name, status)| (name, words::status(status))))
    .collect();

    Ok(view(
        "fobwatch::runs.index",
        data! {
            layout => Layout::load(&request, "history").await?,
            list, results, tasks => names, any,
            result => filter.result, task => filter.task, date => filter.date,
        },
    )
    .fragment_if(request.ajax(), "results")
    .with_header("vary", "X-Requested-With"))
}

/// The page of runs that somebody asked for, the newest first. The last one if there are no longer as many.
pub(super) async fn page_of(runs: Builder<Run>) -> laravel::Result<Paginator<Run>> {
    let runs = runs.order_by(Run::id.desc());
    let mut page = runs.paginate(PER_PAGE).await?;
    if page.items().is_empty() && page.total() > 0 {
        page = runs.paginate(PER_PAGE).page(page.last_page()).await?;
    }

    Ok(page.with_query_string())
}

/// The first moment of a day, and that of the next one.
fn day(text: &str, timezone: &str) -> Option<(Timestamp, Timestamp)> {
    let day: civil::Date = text.trim().parse().ok()?;
    let zone = find_zone(timezone).ok()?;
    let start = |day: civil::Date| zone.to_timestamp(day.at(0, 0, 0, 0)).ok();

    Some((start(day)?, start(day.tomorrow().ok()?)?))
}

/// One run. While it goes on, the page asks for the part that changes again and again.
pub async fn show(Params(run): Params<i64>, request: Request) -> laravel::Result<View> {
    let run = Run::find_or_fail(run).await?;
    let task = match run.task_id {
        Some(task) => Task::find(task).await?,
        None => None,
    };
    let output = RunOutput::query().filter(RunOutput::run_id.eq(run.id)).first().await?;
    let timezone = match &task {
        Some(task) => task.timezone.clone(),
        None => laravel::config().section::<FobwatchConfig>().timezone.clone(),
    };
    let show = |moment: Option<Timestamp>| moment.map(|moment| moment::on_clock(moment, &timezone));
    let title = task
        .as_ref()
        .map_or_else(|| run.command.clone(), |task| task.description.clone());
    let took = match (run.duration_ms, run.started_at) {
        (Some(took), _) => Some(words::duration(took)),
        (None, Some(started)) if run.status == RunStatus::Running => {
            // Another server can be a second ahead.
            let so_far = (laravel::now().timestamp() - started).max(SignedDuration::ZERO);
            Some(lang::get!(
                ":time so far",
                time = words::duration(so_far.as_secs() * 1000)
            ))
        }
        _ => None,
    };

    Ok(view(
        "fobwatch::runs.show",
        data! {
            layout => Layout::load(&request, "history").await?,
            label => words::status(run.status),
            headline => words::headline(&title, run.status),
            reason => words::reason(&run),
            active => run.status.is_active(),
            due => show(run.due_at),
            started => show(run.started_at),
            finished => show(run.finished_at),
            stopping => run.status.is_active() && run.stop_requested_at.is_some(),
            // An output that is empty is as good as none.
            output => output.filter(|output| !output.output.is_empty()),
            title, took, timezone, task, run,
        },
    )
    .fragment_if(request.ajax(), "live")
    .with_header("vary", "X-Requested-With")
    // The output can be private.
    .with_header("cache-control", "no-store"))
}

pub async fn stop(Params(run): Params<i64>, request: Request) -> laravel::Result<Redirect> {
    let run = tasks::stop_run(run, sender(&request)).await?;

    // The page itself says how far it is.
    Ok(redirect!(show, run.id))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "a failed unwrap fails the test")]

    use super::day;

    #[test]
    fn a_day_on_the_clocks_of_a_place() {
        let hours = |text, zone| day(text, zone).map(|(start, end)| (start.to_string(), (end - start).as_hours()));
        assert_eq!(hours("2026-10-08", "UTC"), Some(("2026-10-08T00:00:00Z".into(), 24)));
        assert_eq!(
            hours("2026-10-08", "Europe/London"),
            Some(("2026-10-07T23:00:00Z".into(), 24))
        );
        // The clocks change on these.
        assert_eq!(hours("2026-03-29", "Europe/London").unwrap().1, 23);
        assert_eq!(hours("2026-10-25", "Europe/London").unwrap().1, 25);
        for text in ["", "yesterday", "2026-02-30"] {
            assert_eq!(day(text, "UTC"), None, "{text}");
        }
    }
}
