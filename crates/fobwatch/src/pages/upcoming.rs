//! What runs in the next days.

use laravel::lang;
use laravel::prelude::*;
use laravel::time::civil::Date;
use laravel::time::tz::TimeZone;
use laravel::time::{Timestamp, ToSpan};
use laravel::view::View;
use serde::Serialize;

use super::layout::Layout;
use crate::models::Task;
use crate::outlook::Starts;
use crate::timing::{Occurrence, Plan, find_zone};
use crate::{FobwatchConfig, in_code, moment, tasks};

/// A task that runs more often than this on a day gets one line for all of its runs.
const OFTEN: usize = 12;

#[laravel::query]
pub struct Range {
    /// The first day, such as `2026-10-08`. Without one, or with one that is over, today.
    #[default]
    start: String,
    /// `3`, or anything else for one day.
    #[default]
    days: String,
}

/// A task that starts by itself.
struct Source {
    what: What,
    plan: Plan,
    /// Its time zone, if it isn't the one of the page.
    timezone: Option<String>,
    /// Its runs count after this minute.
    after: Timestamp,
}

#[derive(Debug, Clone, Serialize)]
struct What {
    /// None for a task in the code.
    id: Option<i64>,
    name: String,
}

#[derive(Debug, Serialize)]
struct Day {
    title: String,
    often: Vec<Often>,
    hours: Vec<Hour>,
}

/// A task that runs all through the day.
#[derive(Debug, Serialize)]
struct Often {
    what: What,
    runs: String,
}

#[derive(Debug, Serialize)]
struct Hour {
    label: String,
    runs: Vec<Planned>,
}

#[derive(Debug, Serialize)]
struct Planned {
    time: String,
    what: What,
    note: Option<String>,
}

pub async fn index(Query(range): Query<Range>, request: Request) -> laravel::Result<View> {
    let timezone = laravel::config().section::<FobwatchConfig>().timezone.clone();
    let zone = find_zone(&timezone).unwrap_or(TimeZone::UTC);
    let now = laravel::now().timestamp();
    let today = zone.to_datetime(now).date();
    let latest = today.checked_add(1.year()).unwrap_or(today);
    let start = range.start.parse::<Date>().unwrap_or(today).clamp(today, latest);
    let days: i64 = if range.days == "3" { 3 } else { 1 };

    let starts = Starts::new(tasks::current_pause().await?.as_ref(), now);
    let mut sources = Vec::new();
    if let Starts::After(after) = starts {
        for task in Task::query().filter(Task::enabled.eq(true)).get().await? {
            let Some(plan) = task.timing().ok().and_then(|timing| timing.plan(&task.timezone).ok()) else {
                continue;
            };
            sources.push(Source {
                what: What {
                    id: Some(task.id),
                    name: task.description,
                },
                plan,
                timezone: (task.timezone != timezone).then_some(task.timezone),
                after,
            });
        }
    }
    let in_code = in_code::tasks().await;
    let unread = in_code.is_none();
    for task in in_code
        .unwrap_or_default()
        .into_iter()
        .filter(in_code::InCode::runs_here)
    {
        // A pause doesn't hold for them, and the framework reads their times in UTC.
        let Ok(plan) = task.timing.plan("UTC") else { continue };
        sources.push(Source {
            what: What {
                id: None,
                name: task.name,
            },
            plan,
            timezone: (timezone != "UTC").then(|| "UTC".to_owned()),
            after: now,
        });
    }
    sources.sort_by_key(|source| source.what.name.to_lowercase());

    let list: Vec<Day> = (0..days)
        .filter_map(|number| day(start.checked_add(number.days()).ok()?, &sources, &zone))
        .collect();
    let earlier = start.checked_sub(days.days()).unwrap_or(today).max(today);
    let later = start.checked_add(days.days()).unwrap_or(latest);
    let held = starts == Starts::WhenResumed;

    Ok(view(
        "fobwatch::upcoming.index",
        data! {
            layout => Layout::load(&request, "upcoming").await?,
            start => start.to_string(),
            today => today.to_string(),
            earlier => (start > today).then(|| earlier.to_string()),
            later => (later <= latest).then(|| later.to_string()),
            days, list, held, unread,
        },
    )
    .fragment_if(request.ajax(), "results")
    .with_header("vary", "X-Requested-With"))
}

/// The runs of a day on the clocks of a zone.
fn day(date: Date, sources: &[Source], zone: &TimeZone) -> Option<Day> {
    let start = zone.to_timestamp(date.at(0, 0, 0, 0)).ok()?;
    let end = zone.to_timestamp(date.tomorrow().ok()?.at(0, 0, 0, 0)).ok()?;
    // Midnight belongs to the day, and a plan looks for runs after a minute.
    let before = start.checked_sub(1.second()).ok()?;

    let mut often = Vec::new();
    let mut planned: Vec<(Occurrence, &Source)> = Vec::new();
    for source in sources {
        let runs: Vec<Occurrence> = source
            .plan
            .upcoming(source.after.max(before))
            .take_while(|run| run.at < end)
            .collect();
        match runs.as_slice() {
            [first, .., last] if runs.len() > OFTEN => often.push(Often {
                what: source.what.clone(),
                runs: lang::get!(
                    ":count runs, from :first to :last",
                    count = runs.len(),
                    first = clock(first.at, zone),
                    last = clock(last.at, zone)
                ),
            }),
            _ => planned.extend(runs.into_iter().map(|run| (run, source))),
        }
    }
    // The sources are in the order of their names, and stay so within a minute.
    planned.sort_by_key(|(run, _)| run.at);

    // On a day when the clocks change, an hour can come twice.
    let changes = zone.to_offset(start) != zone.to_offset(end);
    let mut hours: Vec<Hour> = Vec::new();
    for (run, source) in planned {
        let offset = if changes {
            format!(" (UTC{})", zone.to_offset(run.at))
        } else {
            String::new()
        };
        let label = zone.to_datetime(run.at).strftime("%H:00").to_string() + &offset;
        let planned = Planned {
            time: clock(run.at, zone) + &offset,
            what: source.what.clone(),
            note: note(&run, source, zone),
        };
        match hours.last_mut() {
            Some(last) if last.label == label => last.runs.push(planned),
            _ => hours.push(Hour {
                label,
                runs: vec![planned],
            }),
        }
    }

    Some(Day {
        title: date.strftime("%A, %-d %B %Y").to_string(),
        often,
        hours,
    })
}

fn clock(at: Timestamp, zone: &TimeZone) -> String {
    zone.to_datetime(at).strftime("%H:%M").to_string()
}

/// What else there is to know about the time of a run.
fn note(run: &Occurrence, source: &Source, zone: &TimeZone) -> Option<String> {
    let elsewhere = source.timezone.as_ref().and_then(|name| {
        let time = clock(run.at, &find_zone(name).ok()?);
        (time != clock(run.at, zone)).then(|| lang::get!(":time in :zone", time = time, zone = name))
    });
    let notes: Vec<String> = elsewhere.into_iter().chain(moment::change(run)).collect();

    (!notes.is_empty()).then(|| notes.join(", "))
}
