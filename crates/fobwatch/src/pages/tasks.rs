use std::cmp::Ordering;
use std::collections::HashMap;

use laravel::db::{self, col};
use laravel::lang;
use laravel::pagination::{self, Paginator};
use laravel::prelude::*;
use laravel::time::Timestamp;
use laravel::validation::ValidationError;
use laravel::view::View;
use serde::Serialize;

use super::layout::Layout;
use super::recent::{self, Recent};
use super::{DONE, PROBLEM, sender};
use crate::cleaning::KEEP_SKIPPED;
use crate::models::{Run, RunStatus, Task};
use crate::outlook::{Next, Starts};
use crate::{Catalogue, ChangedBy, FobwatchConfig, moment, tasks, words};

const PER_PAGE: u64 = 20;

#[laravel::query]
pub struct Filter {
    /// What to look for in the description and the command.
    #[default]
    q: String,
    /// `on` or `off`, or anything else for all.
    #[default]
    show: String,
    /// A column, with a `-` in front to turn the order around.
    #[default]
    sort: String,
}

/// The columns that the list can be sorted by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Column {
    Description,
    LastRun,
    Average,
    NextRun,
}

const COLUMNS: [(&str, Column); 4] = [
    ("description", Column::Description),
    ("last", Column::LastRun),
    ("average", Column::Average),
    ("next", Column::NextRun),
];

/// A task with what its runs say about it.
struct Entry {
    task: Task,
    command_line: String,
    last_run: Option<i64>,
    average: Option<f64>,
    next: Option<Next>,
}

/// A line of the list.
#[derive(Debug, Serialize)]
struct Line {
    id: i64,
    description: String,
    command_line: String,
    schedule: String,
    /// The time zone, if it isn't the one that the pages use otherwise.
    timezone: Option<String>,
    enabled: bool,
    last: Option<LastRun>,
    recent: Option<Recent>,
    average: Option<String>,
    next: String,
    skipped: Option<String>,
}

#[derive(Debug, Serialize)]
struct LastRun {
    status: RunStatus,
    label: String,
    time: String,
}

/// The averages that the database works out.
#[derive(db::FromRow)]
struct Summary {
    task_id: i64,
    last_run: i64,
    average: Option<f64>,
}

/// A run that was due while the last one was still going on.
#[derive(db::FromRow)]
struct Skipped {
    id: i64,
    task_id: i64,
}

pub async fn index(Query(filter): Query<Filter>, request: Request) -> laravel::Result<View> {
    let now = laravel::now().timestamp();
    let starts = Starts::new(tasks::current_pause().await?.as_ref(), now);
    let mut entries = entries().await?;
    let total = entries.len();
    entries.retain(|entry| filter.matches(entry));

    let (column, descending) = filter.order();
    if column == Column::NextRun {
        for entry in &mut entries {
            entry.next = Some(starts.next(&entry.task));
        }
    }
    entries.sort_by(|a, b| compare(a, b, column, descending));

    // A page that no longer exists, because tasks were deleted, is the last one.
    let found = entries.len() as u64;
    let page = pagination::current_page().min(found.div_ceil(PER_PAGE)).max(1);
    let shown: Vec<Entry> = entries
        .into_iter()
        .skip(usize::try_from((page - 1) * PER_PAGE).unwrap_or(usize::MAX))
        .take(PER_PAGE as usize)
        .collect();
    let lines = lines(shown, starts).await?;
    let list = Paginator::new(lines, found, PER_PAGE, page).with_query_string();
    let columns: HashMap<&str, _> = COLUMNS
        .into_iter()
        .map(|(name, by)| {
            let sorted = (by == column).then_some(if descending { "descending" } else { "ascending" });
            let next = if by == column && !descending {
                format!("-{name}")
            } else {
                name.to_owned()
            };
            let url = request.full_url_with_query([("sort", next), ("page", "1".to_owned())]);
            (name, data! { sorted, url })
        })
        .collect();

    Ok(view(
        "fobwatch::tasks.index",
        data! {
            layout => Layout::load(&request, "tasks").await?,
            list, columns, total, q => filter.q, show => filter.show, sort => filter.sort,
        },
    )
    // The search asks for the list alone while somebody types.
    .fragment_if(request.ajax(), "results")
    // Without it, a browser that goes back to this address could show the list alone.
    .with_header("vary", "X-Requested-With"))
}

pub async fn run(Params(task): Params<i64>, request: Request) -> laravel::Result<Redirect> {
    let result = start(task, sender(&request)).await;

    back_with(task, result, |task, why| {
        lang::get!("“:task” can't start. :why", task = task, why = why)
    })
    .await
}

async fn start(task: i64, by: ChangedBy) -> Result<String, ValidationError> {
    tasks::run_now(task, by).await?;
    let description = Task::find_or_fail(task)
        .await
        .map_err(ValidationError::Failed)?
        .description;

    Ok(lang::get!("“:task” starts in a moment.", task = description))
}

pub async fn enable(Params(task): Params<i64>, request: Request) -> laravel::Result<Redirect> {
    let result = tasks::enable(task, sender(&request)).await;

    let done = result.map(|task| lang::get!("“:task” is on.", task = task.description));

    back_with(task, done, |task, why| {
        lang::get!("“:task” can't be switched on. :why", task = task, why = why)
    })
    .await
}

pub async fn disable(Params(task): Params<i64>, request: Request) -> laravel::Result<Redirect> {
    let result = tasks::disable(task, sender(&request)).await;

    let done = result.map(|task| {
        lang::get!(
            "“:task” is off and no longer starts on its schedule.",
            task = task.description
        )
    });

    back_with(task, done, |task, why| {
        lang::get!("“:task” can't be switched off. :why", task = task, why = why)
    })
    .await
}

/// Goes back to the page that the request came from, and says there what happened. `refused` puts the name of the task
/// and the problems into a sentence.
async fn back_with(
    task: i64,
    result: Result<String, ValidationError>,
    refused: impl FnOnce(String, String) -> String,
) -> laravel::Result<Redirect> {
    match result {
        Ok(done) => Ok(Redirect::back().with(DONE, done)),
        Err(ValidationError::Invalid(problems)) => {
            let task = Task::find_or_fail(task).await?;
            let sentence = refused(task.description, tasks::in_words(&problems));

            Ok(Redirect::back().with(PROBLEM, sentence))
        }
        Err(ValidationError::Failed(error)) => Err(error),
    }
}

impl Filter {
    fn matches(&self, entry: &Entry) -> bool {
        let on = match self.show.as_str() {
            "on" => entry.task.enabled,
            "off" => !entry.task.enabled,
            _ => true,
        };
        let words = self.q.to_lowercase();
        let text = format!("{} {}", entry.task.description, entry.command_line).to_lowercase();

        on && words.split_whitespace().all(|word| text.contains(word))
    }

    fn order(&self) -> (Column, bool) {
        let (name, descending) = match self.sort.strip_prefix('-') {
            Some(name) => (name, true),
            None => (self.sort.as_str(), false),
        };
        let column = COLUMNS.into_iter().find(|(known, _)| *known == name);

        column.map_or((Column::Description, false), |(_, column)| (column, descending))
    }
}

/// All tasks. There are hundreds at most, and only the program itself knows what runs next, so it also sorts and
/// searches them.
async fn entries() -> laravel::Result<Vec<Entry>> {
    let summaries: Vec<Summary> = db::table("fobwatch_runs")
        .select((
            "task_id",
            col("id").max().alias("last_run"),
            col("duration_ms").avg().alias("average"),
        ))
        // The others never ran.
        .filter(col("started_at").is_not_null() & col("task_id").is_not_null())
        .group_by(["task_id"])
        .get()
        .await?;
    let mut summaries: HashMap<i64, Summary> = summaries
        .into_iter()
        .map(|summary| (summary.task_id, summary))
        .collect();
    let catalogue = Catalogue::current();

    Ok(Task::all()
        .await?
        .into_iter()
        .map(|task| {
            let summary = summaries.remove(&task.id);
            Entry {
                command_line: match task.arguments() {
                    Ok(arguments) => catalogue.command_line(&task.command, &arguments),
                    Err(_) => task.command.clone(),
                },
                last_run: summary.as_ref().map(|summary| summary.last_run),
                average: summary.and_then(|summary| summary.average),
                next: None,
                task,
            }
        })
        .collect())
}

fn compare(a: &Entry, b: &Entry, column: Column, descending: bool) -> Ordering {
    let by_name = || {
        let name = |entry: &Entry| (entry.task.description.to_lowercase(), entry.task.id);
        name(a).cmp(&name(b))
    };
    let next = |entry: &Entry| match entry.next {
        Some(Next::At(run)) => Some(run.at),
        _ => None,
    };
    let order = match column {
        Column::Description => by_name(),
        // Runs have rising numbers.
        Column::LastRun => return missing_last(a.last_run, b.last_run, descending, i64::cmp).then_with(by_name),
        Column::Average => return missing_last(a.average, b.average, descending, f64::total_cmp).then_with(by_name),
        Column::NextRun => return missing_last(next(a), next(b), descending, Timestamp::cmp).then_with(by_name),
    };

    if descending { order.reverse() } else { order }
}

/// Puts tasks without a value at the end, whichever way the others are sorted.
fn missing_last<T>(a: Option<T>, b: Option<T>, descending: bool, compare: impl Fn(&T, &T) -> Ordering) -> Ordering {
    match (a, b) {
        (Some(a), Some(b)) if descending => compare(&b, &a),
        (Some(a), Some(b)) => compare(&a, &b),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    }
}

async fn lines(entries: Vec<Entry>, starts: Starts) -> laravel::Result<Vec<Line>> {
    let last_runs: Vec<i64> = entries.iter().filter_map(|entry| entry.last_run).collect();
    let mut last_runs: HashMap<i64, Run> = Run::query()
        .filter(Run::id.is_in(&last_runs))
        .get()
        .await?
        .into_iter()
        .map(|run| (run.id, run))
        .collect();
    let ids: Vec<i64> = entries.iter().map(|entry| entry.task.id).collect();
    let skipped: Vec<Skipped> = db::table("fobwatch_runs")
        .select(["id", "task_id"])
        .filter(col("task_id").is_in(&ids) & col("status").eq(RunStatus::Skipped))
        .get()
        .await?;
    let zones: HashMap<i64, String> = entries
        .iter()
        .map(|entry| (entry.task.id, entry.task.timezone.clone()))
        .collect();
    let mut recent = recent::of_tasks(&zones).await?;
    let timezone = laravel::config().section::<FobwatchConfig>().timezone.clone();

    Ok(entries
        .into_iter()
        .map(|entry| {
            let Entry {
                task,
                command_line,
                last_run,
                average,
                next,
            } = entry;
            let since = last_run.unwrap_or(0);
            Line {
                id: task.id,
                command_line,
                schedule: match task.timing() {
                    Ok(timing) => timing.to_string(),
                    Err(_) => lang::get!("Its schedule can't be read."),
                },
                timezone: (task.timezone != timezone).then(|| task.timezone.clone()),
                enabled: task.enabled,
                last: last_run.and_then(|id| last_runs.remove(&id)).map(|run| LastRun {
                    status: run.status,
                    label: words::status(run.status),
                    time: moment::on_clock(
                        moment::stands_for(run.started_at, run.due_at, run.created_at),
                        &task.timezone,
                    ),
                }),
                recent: recent.remove(&task.id),
                #[expect(clippy::cast_possible_truncation, reason = "nobody notices half a millisecond")]
                average: average.map(|average| words::duration(average.round() as i64)),
                next: words::next(&next.unwrap_or_else(|| starts.next(&task)), &task.timezone),
                skipped: skips(
                    skipped
                        .iter()
                        .filter(|run| run.task_id == task.id && run.id > since)
                        .count(),
                ),
                description: task.description,
            }
        })
        .collect())
}

/// Says how many runs were skipped since the last one.
fn skips(count: usize) -> Option<String> {
    let count = i64::try_from(count).unwrap_or(i64::MAX);
    match count {
        0 => None,
        // The older ones are deleted.
        KEEP_SKIPPED.. => Some(lang::get!("Skipped :count times or more since", count = count)),
        _ => Some(lang::choice!(count, "Skipped once since", "Skipped :count times since")),
    }
}
