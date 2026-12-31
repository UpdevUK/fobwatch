//! One task: what it does, when, and how its runs went.

use laravel::lang;
use laravel::prelude::*;
use laravel::view::View;

use super::layout::Layout;
use super::recent;
use super::runs::{Line, PER_PAGE};
use crate::models::{Run, Task};
use crate::outlook::{Next, Starts};
use crate::{Catalogue, moment, tasks, words};

/// How many of the next runs the page shows.
const NEXT: usize = 3;

pub async fn show(Params(task): Params<i64>, request: Request) -> laravel::Result<View> {
    let task = Task::find_or_fail(task).await?;
    let now = laravel::now().timestamp();
    let next = Starts::new(tasks::current_pause().await?.as_ref(), now).next(&task);
    let next = match (&next, task.timing()) {
        (Next::At(_), Ok(timing)) => timing.plan(&task.timezone).map_or_else(
            |_| Vec::new(),
            |plan| {
                plan.upcoming(now)
                    .take(NEXT)
                    .map(|run| moment::of_run(&run, &task.timezone))
                    .collect()
            },
        ),
        _ => vec![words::next(&next, &task.timezone)],
    };
    let average: Option<f64> = Run::query()
        .filter(Run::task_id.eq(task.id))
        .avg(Run::duration_ms)
        .await?;
    let runs = Run::query()
        .filter(Run::task_id.eq(task.id))
        .order_by(Run::id.desc())
        .paginate(PER_PAGE)
        .await?
        .with_query_string()
        .map(|run| Line::new(run, None, &task.timezone));

    let schedule = task.timing().ok().map(|timing| timing.to_string());
    let command_line = match task.arguments() {
        Ok(arguments) => Catalogue::current().command_line(&task.command, &arguments),
        Err(_) => task.command.clone(),
    };
    #[expect(clippy::cast_possible_truncation, reason = "nobody notices half a millisecond")]
    let average = average.map(|average| words::duration(average.round() as i64));

    Ok(view(
        "fobwatch::tasks.show",
        data! {
            layout => Layout::load(&request, "tasks").await?,
            problems => problems(&task),
            told => words::told(task.notify_on, task.email.as_deref(), task.phone.as_deref(), task.has_slack()),
            times => recent::times(task.id, &task.timezone).await?,
            created => changed(task.created_at, task.created_by_name.as_deref(), &task.timezone),
            updated => changed(task.updated_at, task.updated_by_name.as_deref(), &task.timezone),
            schedule, command_line, next, average, runs, task,
        },
    ))
}

/// Everything that keeps the task from working, so that somebody notices before it is due.
fn problems(task: &Task) -> Vec<String> {
    let mut problems = Vec::new();
    match task.arguments() {
        Ok(arguments) => problems.extend(tasks::cannot_run(&task.command, &arguments)),
        Err(_) => problems.push(lang::get!(
            "Its arguments can't be read, because the key of the application has changed. Edit the task to fill them in again."
        )),
    }
    if task.timing().is_err() {
        problems.push(lang::get!(
            "Its schedule can't be read. Edit the task to choose again when it runs."
        ));
    }
    if task.slack_webhook().is_err() {
        problems.push(lang::get!(
            "Its Slack address can't be read, because the key of the application has changed. Edit the task to fill it in again."
        ));
    }

    problems
}

fn changed(at: laravel::time::Timestamp, by: Option<&str>, timezone: &str) -> String {
    let time = moment::on_clock(at, timezone);
    match by {
        Some(name) => lang::get!(":time by :name", time = time, name = name),
        None => time,
    }
}
