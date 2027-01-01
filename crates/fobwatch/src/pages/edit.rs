//! Creating, changing and deleting a task.

use std::collections::BTreeMap;

use laravel::lang;
use laravel::prelude::*;
use laravel::validation::{InvalidInput, ValidationError};
use laravel::view::View;
use serde::Serialize;

use super::form::{ArgumentsForm, Shown, TaskForm, TimingForm, by_field, show_arguments};
use super::layout::Layout;
use super::{DONE, PROBLEM, sender, task, tasks as list};
use crate::commands::Catalogue;
use crate::models::{Run, Task};
use crate::outlook::{Next, Starts};
use crate::timing::{ClockTime, MINUTE_STEPS, find_zone, time_zones};
use crate::{Arguments, TaskSettings, Timing, moment, tasks};

/// How many of the next runs a form shows.
const PREVIEW: usize = 5;

#[laravel::query]
pub struct Chosen {
    pub(super) command: Option<String>,
}

/// A command to choose, or why it can't be.
#[derive(Debug, Serialize)]
pub(super) struct Choice {
    name: String,
    about: Option<String>,
    problem: Option<String>,
}

/// First the command, because the rest of the form depends on it.
pub async fn create(Query(chosen): Query<Chosen>, request: Request) -> laravel::Result<View> {
    let Some(command) = chosen.command else {
        let address = route!(create)?;
        return choose(&request, "tasks", address, route!(list::index)?).await;
    };
    let settings = blank(command);

    Page::new(&request, &settings).show(None).await
}

pub async fn store(request: Request) -> laravel::Result<Response> {
    let form: TaskForm = request.parse()?;
    let saved = blank(form.command.clone().unwrap_or_default());
    let result = match form.read(&saved).await {
        Ok(settings) => tasks::create(settings, sender(&request)).await,
        Err(refused) => Err(refused),
    };

    Page::new(&request, &saved).answer(form, result).await
}

/// Another command for a task.
pub async fn command(Params(task): Params<i64>, request: Request) -> laravel::Result<View> {
    let task = Task::find_or_fail(task).await?;
    let address = route!(edit, task.id)?;

    choose(&request, "tasks", address.clone(), address).await
}

pub async fn edit(Params(task): Params<i64>, Query(chosen): Query<Chosen>, request: Request) -> laravel::Result<View> {
    let task = Task::find_or_fail(task).await?;
    let (mut settings, notes) = readable(&task);
    if let Some(command) = chosen.command
        && command != settings.command
    {
        settings.command = command;
        settings.arguments = Arguments::new();
    }

    Page::new(&request, &settings).of(&task, notes).show(None).await
}

pub async fn update(Params(task): Params<i64>, request: Request) -> laravel::Result<Response> {
    let task = Task::find_or_fail(task).await?;
    let form: TaskForm = request.parse()?;
    let (saved, notes) = readable(&task);
    let result = match form.read(&saved).await {
        // Somebody else was quicker. The form shows it, and saves if it is sent again.
        Ok(_) if form.seen.as_ref().is_some_and(|seen| *seen != tasks::state(&task)) => Err(tasks::changed()),
        Ok(settings) => tasks::update_seen(&task, settings, sender(&request)).await,
        Err(refused) => Err(refused),
    };

    Page::new(&request, &saved).of(&task, notes).answer(form, result).await
}

/// Asks before a task goes, because its history goes with it.
pub async fn confirm(Params(task): Params<i64>, request: Request) -> laravel::Result<View> {
    let task = Task::find_or_fail(task).await?;
    let runs = Run::query().filter(Run::task_id.eq(task.id)).count().await?;

    Ok(view(
        "fobwatch::tasks.delete",
        data! { layout => Layout::load(&request, "tasks").await?, task, runs },
    ))
}

pub async fn destroy(Params(task): Params<i64>, request: Request) -> laravel::Result<Redirect> {
    let description = Task::find_or_fail(task).await?.description;
    match tasks::delete(task, sender(&request)).await {
        Ok(()) => Ok(redirect!(list::index).with(
            DONE,
            lang::get!("“:task” and its history are deleted.", task = description),
        )),
        // A listener of the application can refuse it.
        Err(ValidationError::Invalid(problems)) => {
            Ok(redirect!(confirm, task).with(PROBLEM, tasks::in_words(&problems)))
        }
        Err(ValidationError::Failed(error)) => Err(error),
    }
}

#[laravel::input]
pub struct Preview {
    #[serde(default)]
    timing: TimingForm,
    timezone: Option<String>,
}

/// Shows when a task would run, while somebody fills in the form.
pub async fn preview(request: Request) -> laravel::Result<View> {
    let input: Preview = request.parse()?;
    let zone = input.timezone.unwrap_or_default();
    let mut problems = InvalidInput::new();
    let timing = input.timing.read(&mut problems);
    let plan = match &timing {
        Some(timing) => timing
            .plan(&zone)
            .map_err(|problem| {
                problems.add("timezone", problem.to_string());
            })
            .ok(),
        None => None,
    };
    let runs: Vec<String> = plan
        .iter()
        .flat_map(|plan| plan.upcoming(laravel::now().timestamp()).take(PREVIEW))
        .map(|run| moment::of_run(&run, &zone))
        .collect();

    Ok(view(
        "fobwatch::tasks.preview",
        data! {
            schedule => timing.map(|timing| timing.to_string()),
            zone, runs, problem => tasks::in_words(&problems),
        },
    ))
}

/// The settings that a new task starts with.
fn blank(command: String) -> TaskSettings {
    TaskSettings::new("", command, Timing::at(ClockTime::new(9, 0)))
}

/// The settings of a task, with a note for everything that can't be read. Without it, nobody could repair the task.
fn readable(task: &Task) -> (TaskSettings, Vec<String>) {
    let mut notes = Vec::new();
    let arguments = task.arguments().unwrap_or_else(|_| {
        notes.push(lang::get!(
            "The saved arguments can't be read, because the application key has changed. Enter them again."
        ));
        Arguments::new()
    });
    let slack = task.slack_webhook().unwrap_or_else(|_| {
        notes.push(lang::get!(
            "The saved Slack webhook URL can't be read, because the application key has changed. Enter it again."
        ));
        None
    });
    let timing = task.timing().unwrap_or_else(|_| {
        notes.push(lang::get!("The saved schedule can't be read. Set it again."));
        Timing::at([])
    });

    (task.settings_with(arguments, timing, slack), notes)
}

pub(super) async fn choose(
    request: &Request,
    section: &'static str,
    address: String,
    back: String,
) -> laravel::Result<View> {
    Ok(view(
        "fobwatch::tasks.commands",
        data! {
            layout => Layout::load(request, section).await?,
            commands => choices(), address, back,
        },
    ))
}

/// The commands that somebody can choose from.
pub(super) fn choices() -> Vec<Choice> {
    let catalogue = Catalogue::current();

    catalogue
        .allowed()
        .into_iter()
        .map(|command| match command {
            Ok(command) => Choice {
                name: command.name().to_owned(),
                about: command.about(),
                problem: None,
            },
            Err(problem) => Choice {
                name: problem.command().to_owned(),
                about: None,
                problem: Some(problem.to_string()),
            },
        })
        .collect()
}

/// The page with the form.
struct Page<'a> {
    request: &'a Request,
    saved: &'a TaskSettings,
    task: Option<&'a Task>,
    notes: Vec<String>,
}

impl<'a> Page<'a> {
    fn new(request: &'a Request, saved: &'a TaskSettings) -> Self {
        Self {
            request,
            saved,
            task: None,
            notes: Vec::new(),
        }
    }

    fn of(mut self, task: &'a Task, notes: Vec<String>) -> Self {
        self.task = Some(task);
        self.notes = notes;
        self
    }

    /// Goes to the task if everything is saved, and shows the form again if not.
    ///
    /// It isn't a redirect, because everything that somebody typed would have to fit in the session.
    async fn answer(self, form: TaskForm, result: Result<Task, ValidationError>) -> laravel::Result<Response> {
        match result {
            Ok(task) => Ok(redirect!(task::show, task.id)
                .with(DONE, runs_next(&task).await?)
                .into_response()),
            Err(ValidationError::Invalid(problems)) => Ok(self
                .show(Some((form, by_field(&problems))))
                .await?
                .with_status(422)
                .into_response()),
            Err(ValidationError::Failed(error)) => Err(error),
        }
    }

    /// Fills the form from what is saved or from what somebody typed, and never from both.
    async fn show(self, typed: Option<(TaskForm, BTreeMap<String, String>)>) -> laravel::Result<View> {
        let saved = self.saved;
        let (form, problems, arguments) = match typed {
            Some((form, problems)) => {
                let command = form.command.clone().unwrap_or_default();
                let arguments = form.read_arguments(&command, saved);
                (form, problems, arguments)
            }
            None => (TaskForm::from(saved), BTreeMap::new(), saved.arguments.clone()),
        };
        let posted = !problems.is_empty();
        // A form with mistakes still has to say later that somebody else was quicker.
        let seen = match &form.seen {
            Some(seen) if posted && !problems.contains_key(tasks::CHANGED) => Some(seen.clone()),
            _ => self.task.map(tasks::state),
        };
        let name = form.command.clone().unwrap_or_default();
        let nothing = Arguments::new();
        let kept = if saved.command == name {
            &saved.arguments
        } else {
            &nothing
        };
        let (about, problem, fields) = describe(&name, &arguments, kept, posted.then_some(&form.arguments));

        let mut zones = time_zones();
        if let Some(zone) = &form.timezone
            && !zones.contains(zone)
        {
            zones.insert(0, zone.clone());
        }
        let config = laravel::config();
        let address = match self.task {
            Some(task) => route!(edit, task.id)?,
            None => route!(create)?,
        };

        Ok(view(
            "fobwatch::tasks.edit",
            data! {
                layout => Layout::load(self.request, "tasks").await?,
                task => self.task,
                notes => self.notes,
                command => data! { name, about, problem },
                slack => data! {
                    saved => saved.slack_webhook.is_some(),
                    again => form.slack_webhook.is_some(),
                },
                // Nothing arrives if the application only writes messages to its log.
                only_logged => data! { email => config.mail.default == "log", phone => config.sms.default == "log" },
                minute_steps => MINUTE_STEPS,
                form, fields, problems, zones, address, seen,
            },
        ))
    }
}

/// What the page says about a command, and its fields.
pub(super) fn describe(
    name: &str,
    arguments: &Arguments,
    saved: &Arguments,
    typed: Option<&ArgumentsForm>,
) -> (Option<String>, Option<String>, Vec<Shown>) {
    match Catalogue::current().find(name) {
        Ok(command) => (command.about(), None, show_arguments(&command, arguments, saved, typed)),
        Err(problem) => (None, Some(problem.to_string()), Vec::new()),
    }
}

/// Says when a task that was just saved runs.
async fn runs_next(task: &Task) -> laravel::Result<String> {
    let pause = tasks::current_pause().await?;
    let next = Starts::new(pause.as_ref(), laravel::now().timestamp()).next(task);
    let name = &task.description;

    Ok(match next {
        Next::At(run) => {
            let time = moment::of_run(&run, &task.timezone);
            let zone = find_zone(&task.timezone).map_or_else(|_| "UTC".to_owned(), |_| task.timezone.clone());
            lang::get!(
                "Saved. “:task” runs next on :time, :zone.",
                task = name,
                time = time,
                zone = zone
            )
        }
        Next::Paused => lang::get!("Saved. “:task” runs again when the tasks are resumed.", task = name),
        Next::Off => lang::get!(
            "Saved. “:task” is off, so it doesn't start on its schedule.",
            task = name
        ),
        Next::Never | Next::Unknown => lang::get!("Saved."),
    })
}
