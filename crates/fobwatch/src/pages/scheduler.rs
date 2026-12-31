//! Whether the scheduler runs, on which servers, and what the application starts by itself.

use std::collections::HashMap;

use laravel::db;
use laravel::lang;
use laravel::prelude::*;
use laravel::view::View;
use serde::Serialize;

use super::layout::{Layout, is_silent};
use crate::in_code::{self, InCode};
use crate::models::{RunStatus, Server};
use crate::{FobwatchConfig, moment};

#[derive(Debug, Serialize)]
struct ServerLine {
    name: String,
    seen: String,
    silent: bool,
    /// How many commands it runs now.
    running: i64,
}

#[derive(Debug, Serialize)]
struct CodeLine {
    name: String,
    schedule: String,
    next: String,
    notes: Vec<String>,
}

impl CodeLine {
    fn new(task: InCode, timezone: &str) -> Self {
        let next = if task.runs_here() {
            let now = laravel::now().timestamp();
            let next = task.timing.plan("UTC").ok().and_then(|plan| plan.next_after(now));
            next.map_or_else(
                || lang::get!("Not in the next four years"),
                |run| moment::on_clock(run.at, timezone),
            )
        } else {
            lang::get!("Not in this environment")
        };
        let mut notes = Vec::new();
        if let Some(seconds) = task.every_seconds {
            notes.push(lang::get!("Every :count seconds within the minute", count = seconds));
        }
        if !task.environments.is_empty() {
            notes.push(lang::get!("Only in :names", names = task.environments.join(", ")));
        }
        if task.one_server {
            notes.push(lang::get!("On one server"));
        }

        Self {
            name: task.name,
            schedule: format!("{} (UTC)", task.timing),
            next,
            notes,
        }
    }
}

pub async fn show(request: Request) -> laravel::Result<View> {
    let timezone = laravel::config().section::<FobwatchConfig>().timezone.clone();
    let status = RunStatus::Running;
    let running: HashMap<String, i64> =
        db::query!("SELECT server, COUNT(*) FROM fobwatch_runs WHERE status = {status} GROUP BY server")
            .select_as::<(Option<String>, i64)>()
            .await?
            .into_iter()
            .filter_map(|(server, count)| Some((server?, count)))
            .collect();
    let servers: Vec<ServerLine> = Server::query()
        .order_by(Server::name.asc())
        .get()
        .await?
        .into_iter()
        .map(|server| ServerLine {
            seen: moment::on_clock(server.last_seen_at, &timezone),
            silent: is_silent(server.last_seen_at),
            running: running.get(&server.name).copied().unwrap_or(0),
            name: server.name,
        })
        .collect();
    let in_code: Option<Vec<CodeLine>> = in_code::tasks()
        .await
        .map(|tasks| tasks.into_iter().map(|task| CodeLine::new(task, &timezone)).collect());

    Ok(view(
        "fobwatch::scheduler.show",
        data! {
            layout => Layout::load(&request, "scheduler").await?,
            servers, in_code,
        },
    ))
}
