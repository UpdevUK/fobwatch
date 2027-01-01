//! Exporting all tasks to a file, and importing them from one.

use std::collections::{BTreeMap, BTreeSet};

use laravel::http::{Download, UploadedFile};
use laravel::lang;
use laravel::prelude::*;
use laravel::view::View;
use serde::Serialize;

use super::layout::Layout;
use super::{DONE, PROBLEM, sender, tasks as list};
use crate::transfer::{self, Action, Change, Choices, Missing, Plan, Problem};

/// The largest file, in bytes.
const MOST_BYTES: u64 = 1024 * 1024;

/// A form has at most 1,000 fields. Each task has one to tick it, and one for each value that is missing.
const MOST_FIELDS: usize = 900;

pub async fn export() -> laravel::Result<Response> {
    Ok(match transfer::export().await? {
        Ok(tasks) => Download::new("fobwatch-tasks.json", tasks).into_response(),
        Err(problem) => redirect!(list::index).with(PROBLEM, problem).into_response(),
    })
}

pub async fn create(request: Request) -> laravel::Result<View> {
    ask(&request, None).await
}

/// The framework only gives files to a struct that says who may send it. The pages have checked that already.
#[laravel::input]
#[validate(anyone)]
pub struct Upload {
    file: Option<UploadedFile>,
}

/// What comes back from the page that shows what would change.
#[laravel::input]
#[derive(Default)]
pub struct ImportForm {
    /// The page brings the text back, because it can be too long for the session.
    text: Option<String>,
    /// What the page showed.
    seen: Option<String>,
    #[serde(default)]
    take: BTreeMap<usize, String>,
    #[serde(default)]
    secrets: BTreeMap<usize, BTreeMap<String, Option<String>>>,
    #[serde(default)]
    slack: BTreeMap<usize, Option<String>>,
    #[serde(default)]
    enable: bool,
}

pub async fn store(request: Request) -> laravel::Result<Response> {
    let form: ImportForm = request.parse()?;
    if let Some(text) = &form.text {
        return save(&request, text, &form).await;
    }

    let Some(upload) = request.validate::<Upload>().await?.file else {
        return refuse(&request, lang::get!("Choose a file.")).await;
    };
    if upload.size() > MOST_BYTES {
        let problem = lang::get!("The file is too large. A file with tasks has at most 1 MB.");
        return refuse(&request, problem).await;
    }
    let bytes = upload.bytes().await?;
    let text = String::from_utf8_lossy(&bytes);
    let file = match transfer::read(&text) {
        Ok(file) => file,
        Err(problem) => return refuse(&request, problem).await,
    };
    let plan = Plan::new(&file, &Choices::default()).await?;
    let fields: usize = plan.0.iter().map(|step| 1 + step.missing.len()).sum();
    if fields > MOST_FIELDS {
        let problem =
            lang::get!("The file has too many tasks for this page. Split it, or use the command fobwatch:import.");
        return refuse(&request, problem).await;
    }

    Ok(show(&request, &text, &plan, &plan, &form, None).await?.into_response())
}

/// Imports the ticked tasks. If that doesn't work, the page comes again with the reasons.
async fn save(request: &Request, text: &str, form: &ImportForm) -> laravel::Result<Response> {
    let file = match transfer::read(text) {
        Ok(file) => file,
        Err(problem) => return refuse(request, problem).await,
    };
    let given = |text: &Option<String>| text.clone().filter(|text| !text.is_empty());
    let choices = Choices {
        secrets: form
            .secrets
            .iter()
            .map(|(place, secrets)| {
                let secrets = secrets
                    .iter()
                    .filter_map(|(name, text)| Some((name.clone(), given(text)?)));
                (*place, secrets.collect())
            })
            .collect(),
        slack_webhooks: form
            .slack
            .iter()
            .filter_map(|(place, text)| Some((*place, given(text)?)))
            .collect(),
        enable: form.enable,
    };

    // What somebody typed doesn't count as a change of the tasks here.
    let untouched = Plan::new(&file, &Choices::default()).await?;
    let again = async |plan: &Plan, problem: String| {
        Ok(show(request, text, &untouched, plan, form, Some(problem))
            .await?
            .with_status(422)
            .into_response())
    };
    if form.seen.as_deref() != Some(&untouched.fingerprint()) {
        let problem = lang::get!(
            "Nothing is imported yet. Somebody has changed the tasks here in the meantime. Please check the list again."
        );
        return again(&untouched, problem).await;
    }

    let mut plan = Plan::new(&file, &choices).await?;
    let places: BTreeSet<usize> = form.take.keys().copied().collect();
    let chosen = plan
        .0
        .iter()
        .filter(|step| places.contains(&step.place) && step.does_something());
    if chosen.clone().next().is_none() {
        return again(
            &plan,
            lang::get!("Nothing is imported yet. Tick the tasks that you want."),
        )
        .await;
    }
    if chosen.clone().any(|step| !step.is_ready()) {
        let problem =
            lang::get!("Nothing is imported yet. Please correct what is marked below, or untick those tasks.");
        return again(&plan, problem).await;
    }

    let places: Vec<usize> = places.into_iter().collect();
    match plan.carry_out(&places, &sender(request)).await? {
        Ok(done) => Ok(redirect!(list::index)
            .with(
                DONE,
                lang::get!(
                    "The import is done. Created: :created. Changed: :updated.",
                    created = done.created,
                    updated = done.updated
                ),
            )
            .into_response()),
        Err((place, problems)) => {
            plan.0[place].problems = problems;
            let problem = lang::get!("Nothing is imported yet. The application refuses a task, which is marked below.");
            again(&plan, problem).await
        }
    }
}

async fn refuse(request: &Request, problem: String) -> laravel::Result<Response> {
    Ok(ask(request, Some(problem)).await?.with_status(422).into_response())
}

/// Asks for the file.
async fn ask(request: &Request, problem: Option<String>) -> laravel::Result<View> {
    Ok(view(
        "fobwatch::transfer.create",
        data! { layout => Layout::load(request, "tasks").await?, problem },
    ))
}

/// A task of the file on the page.
#[derive(Debug, Serialize)]
struct Line<'a> {
    place: usize,
    name: &'a str,
    new: bool,
    changes: &'a [Change],
    problems: &'a [Problem],
    /// What the page asks for, whether or not somebody has typed it already.
    missing: &'a [Missing],
    /// Whether nothing on this page can solve its problems.
    blocked: bool,
    ticked: bool,
    /// Whether somebody typed a secret, which the page doesn't send back.
    again: bool,
}

/// Shows what an import would do. With a problem, it shows what somebody chose before. The untouched plan is the one
/// without the values that somebody typed.
async fn show(
    request: &Request,
    text: &str,
    untouched: &Plan,
    plan: &Plan,
    form: &ImportForm,
    problem: Option<String>,
) -> laravel::Result<View> {
    let first = problem.is_none();
    let filled = |text: &Option<String>| text.as_ref().is_some_and(|text| !text.is_empty());
    let typed = |place: &usize| {
        form.slack.get(place).is_some_and(filled)
            || form
                .secrets
                .get(place)
                .is_some_and(|secrets| secrets.values().any(filled))
    };
    let same: Vec<&str> = plan
        .0
        .iter()
        .filter(|step| step.action == Action::Keep)
        .map(|step| step.name.as_str())
        .collect();
    let lines: Vec<Line<'_>> = plan
        .0
        .iter()
        .zip(&untouched.0)
        .filter(|(step, _)| step.action != Action::Keep)
        .map(|(step, untouched)| {
            let blocked = !untouched.problems.is_empty() && !untouched.needs_values();
            Line {
                new: step.action == Action::Create,
                ticked: if first {
                    !blocked
                } else {
                    form.take.contains_key(&step.place)
                },
                again: typed(&step.place),
                blocked,
                place: step.place,
                name: &step.name,
                changes: &step.changes,
                problems: &step.problems,
                missing: &untouched.missing,
            }
        })
        .collect();
    let enable = form.enable;
    let seen = untouched.fingerprint();

    Ok(view(
        "fobwatch::transfer.preview",
        data! {
            layout => Layout::load(request, "tasks").await?,
            lines, same, problem, text, seen, enable, first,
        },
    ))
}
