//! What an import would do, and doing it.

use std::collections::{BTreeMap, HashMap};
use std::hash::{DefaultHasher, Hash, Hasher};

use laravel::db;
use laravel::str::Uuid;
use laravel::validation::{InvalidInput, ValidationError};
use serde::Serialize;

use super::file::{FileTask, Unreadable};
use crate::commands::{Catalogue, Field, FieldKind};
use crate::events::{TaskCreated, tell};
use crate::models::Task;
use crate::{Arguments, ChangedBy, TaskSettings, tasks, words};

/// What somebody decides about the tasks of a file. They go by their places in it.
#[derive(Debug, Default)]
pub(crate) struct Choices {
    /// Values for the arguments that the file leaves out, by the names of the arguments.
    pub(crate) secrets: BTreeMap<usize, BTreeMap<String, String>>,
    pub(crate) slack_webhooks: BTreeMap<usize, String>,
    /// Whether new tasks that are on in the file start by themselves here, too.
    pub(crate) enable: bool,
}

/// What an import would do with each task of the file.
#[derive(Debug)]
pub(crate) struct Plan(pub(crate) Vec<Step>);

/// What an import would do with one task.
#[derive(Debug, Serialize)]
pub(crate) struct Step {
    /// Its place in the file.
    pub(crate) place: usize,
    pub(crate) name: String,
    pub(crate) action: Action,
    pub(crate) changes: Vec<Change>,
    pub(crate) missing: Vec<Missing>,
    pub(crate) problems: Vec<Problem>,
    /// Checked, unless there are problems.
    #[serde(skip)]
    settings: Option<TaskSettings>,
    #[serde(skip)]
    uuid: Option<Uuid>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Action {
    Create,
    /// It has this number here.
    Update(i64),
    /// It is here already, and the same.
    Keep,
    /// The file can't be read at this place.
    Nothing,
}

/// A setting that gets another value. A new task only has the second one.
#[derive(Debug, Hash, Serialize)]
pub(crate) struct Change {
    pub(crate) what: String,
    pub(crate) from: Option<String>,
    pub(crate) to: String,
}

/// A value that the file leaves out, and that isn't here either.
#[derive(Debug, Serialize)]
pub(crate) struct Missing {
    /// The argument, or None for the address of Slack.
    pub(crate) argument: Option<String>,
    pub(crate) label: String,
    pub(crate) list: bool,
    pub(crate) required: bool,
}

/// Something that keeps a task from being saved.
#[derive(Debug, Hash, Serialize)]
pub(crate) struct Problem {
    pub(crate) argument: Option<String>,
    pub(crate) message: String,
}

/// A task that an import has saved.
enum Saved {
    Created(Task),
    Replaced(tasks::Replaced),
}

/// How many tasks an import has created and changed.
#[derive(Debug, Default)]
pub(crate) struct Done {
    pub(crate) created: usize,
    pub(crate) updated: usize,
}

impl Plan {
    pub(crate) async fn new(file: &[Result<FileTask, Unreadable>], choices: &Choices) -> laravel::Result<Self> {
        let uuids: Vec<Uuid> = file.iter().flatten().map(|task| task.uuid).collect();
        let mut here: HashMap<Uuid, Task> = Task::query()
            .filter(Task::uuid.is_in(&uuids))
            .get()
            .await?
            .into_iter()
            .map(|task| (task.uuid, task))
            .collect();
        let catalogue = Catalogue::current();

        let mut steps = Vec::new();
        for (place, task) in file.iter().enumerate() {
            steps.push(match task {
                Ok(task) => Step::new(place, task, here.remove(&task.uuid), choices, &catalogue).await?,
                Err(unreadable) => Step {
                    place,
                    name: unreadable.name.clone(),
                    action: Action::Nothing,
                    changes: Vec::new(),
                    missing: Vec::new(),
                    problems: vec![Problem {
                        argument: None,
                        message: unreadable.problem.clone(),
                    }],
                    settings: None,
                    uuid: None,
                },
            });
        }

        Ok(Self(steps))
    }

    /// The plan as it is now, and whether it still does what this one says. Somebody can think about a plan for a while,
    /// and only what they have seen should be saved.
    pub(crate) async fn renewed(
        &self,
        file: &[Result<FileTask, Unreadable>],
        choices: &Choices,
    ) -> laravel::Result<(Self, bool)> {
        let plan = Self::new(file, choices).await?;
        let same = plan.fingerprint() == self.fingerprint();

        Ok((plan, same))
    }

    /// Changes when the import would do something else than before.
    pub(crate) fn fingerprint(&self) -> String {
        let mut hasher = DefaultHasher::new();
        for step in &self.0 {
            (&step.name, step.action, &step.changes, &step.problems).hash(&mut hasher);
        }

        format!("{:016x}", hasher.finish())
    }

    /// Saves the steps at these places, or none of them. Returns the place of the one that a listener refused.
    pub(crate) async fn carry_out(
        &self,
        places: &[usize],
        by: &ChangedBy,
    ) -> laravel::Result<Result<Done, (usize, Vec<Problem>)>> {
        let mut refused = None;
        let saved = db::transaction(async |_| {
            let mut saved = Vec::new();
            for step in self.0.iter().filter(|step| places.contains(&step.place)) {
                let (Some(settings), Some(uuid)) = (&step.settings, step.uuid) else {
                    continue;
                };
                let result = match step.action {
                    Action::Create => tasks::insert(uuid, settings, by).await.map(Saved::Created),
                    Action::Update(id) => tasks::replace(id, settings, by).await.map(Saved::Replaced),
                    Action::Keep | Action::Nothing => continue,
                };
                match result.map_err(tasks::refused) {
                    Ok(task) => saved.push(task),
                    Err(ValidationError::Invalid(problems)) => {
                        refused = Some((step.place, in_words(&problems)));
                        return Err(laravel::Error::msg("A listener refused a task of the import"));
                    }
                    Err(ValidationError::Failed(error)) => return Err(error),
                }
            }

            Ok(saved)
        })
        .await;
        let saved = match (saved, refused) {
            (Ok(saved), _) => saved,
            (Err(_), Some(refused)) => return Ok(Err(refused)),
            (Err(error), None) => return Err(error),
        };

        let mut done = Done::default();
        for saved in saved {
            match saved {
                Saved::Created(task) => {
                    done.created += 1;
                    tell(TaskCreated::new(&task, by).dispatch().await);
                }
                Saved::Replaced(replaced) => {
                    done.updated += 1;
                    replaced.tell(by).await;
                }
            }
        }

        Ok(Ok(done))
    }
}

impl Step {
    async fn new(
        place: usize,
        task: &FileTask,
        here: Option<Task>,
        choices: &Choices,
        catalogue: &Catalogue,
    ) -> laravel::Result<Self> {
        let current = here.as_ref().map(|task| {
            // What can't be read here any more counts as blank, so that an import can repair it.
            let mut timing = task.timing().unwrap_or_else(|_| crate::Timing::at([]));
            timing.tidy();
            task.settings_with(
                task.arguments().unwrap_or_default(),
                timing,
                task.slack_webhook().unwrap_or_default(),
            )
        });
        let (arguments, mut missing) = arguments(place, task, current.as_ref(), choices, catalogue);
        let slack_webhook = task
            .left_out
            .slack_webhook
            .then(|| {
                let typed = choices.slack_webhooks.get(&place).cloned();
                typed.or_else(|| current.as_ref()?.slack_webhook.clone())
            })
            .flatten();
        if task.left_out.slack_webhook && slack_webhook.is_none() {
            missing.push(Missing {
                argument: None,
                label: laravel::lang::get!("Slack webhook URL"),
                list: false,
                required: false,
            });
        }
        let settings = TaskSettings {
            description: task.description.clone(),
            command: task.command.clone(),
            arguments,
            timing: task.timing.clone(),
            timezone: task.timezone.clone(),
            enabled: match &current {
                // Each environment switches its tasks on and off by itself.
                Some(current) => current.enabled,
                // Without its secrets, a task would fail.
                None => choices.enable && task.enabled && missing.is_empty(),
            },
            prevent_overlap: task.prevent_overlap,
            every_server: task.every_server,
            time_limit_minutes: task.time_limit_minutes,
            keep_runs: task.keep_runs,
            keep_days: task.keep_days,
            notify_on: task.notify_on,
            email: task.email.clone(),
            phone: task.phone.clone(),
            slack_webhook,
        };

        let mut step = Self {
            place,
            name: task.description.clone(),
            action: here.map_or(Action::Create, |task| Action::Update(task.id)),
            changes: Vec::new(),
            missing,
            problems: Vec::new(),
            settings: None,
            uuid: Some(task.uuid),
        };
        if current.as_ref() == Some(&settings) {
            step.action = Action::Keep;
            return Ok(step);
        }
        match tasks::check(settings.clone()).await {
            Ok(settings) if current.as_ref() == Some(&settings) => step.action = Action::Keep,
            Ok(settings) => {
                step.changes = changes(current.as_ref(), &settings, catalogue);
                step.settings = Some(settings);
            }
            Err(ValidationError::Invalid(problems)) => {
                step.changes = changes(current.as_ref(), &settings, catalogue);
                step.problems = in_words(&problems);
            }
            Err(ValidationError::Failed(error)) => return Err(error),
        }

        Ok(step)
    }

    /// Whether an import can save it as it is.
    pub(crate) fn is_ready(&self) -> bool {
        self.settings.is_some()
    }

    /// Whether only values that the file leaves out keep it from being saved.
    pub(crate) fn needs_values(&self) -> bool {
        !self.problems.is_empty()
            && self.problems.iter().all(|problem| {
                self.missing.iter().any(|missing| {
                    missing.required && missing.argument.is_some() && missing.argument == problem.argument
                })
            })
    }

    pub(crate) fn does_something(&self) -> bool {
        matches!(self.action, Action::Create | Action::Update(_))
    }
}

/// Puts the arguments together from the file, from what somebody typed, and from what is saved here.
fn arguments(
    place: usize,
    task: &FileTask,
    current: Option<&TaskSettings>,
    choices: &Choices,
    catalogue: &Catalogue,
) -> (Arguments, Vec<Missing>) {
    let fields = catalogue
        .find(&task.command)
        .map(|command| command.fields(&Arguments::new()))
        .unwrap_or_default();
    // The secret of one command isn't for another one, even if its argument has the same name.
    let saved = current
        .filter(|current| current.command == task.command)
        .map(|current| &current.arguments);
    let typed = choices.secrets.get(&place);

    let mut arguments = task.arguments.clone();
    let mut missing = Vec::new();
    // Somebody who edits the file can add a value and forget that its name is still in the list.
    let left_out = task.left_out.arguments.iter();
    for name in left_out.filter(|name| task.arguments.get(name).is_none()) {
        let field = fields.iter().find(|field| field.name == *name);
        let list = field.is_some_and(|field| field.kind == FieldKind::List);
        let typed: Vec<String> = match typed.and_then(|typed| typed.get(name)) {
            Some(value) if list => value.lines().map(|line| line.trim().to_owned()).collect(),
            Some(value) => vec![value.clone()],
            None => Vec::new(),
        };
        let typed: Vec<String> = typed.into_iter().filter(|value| !value.is_empty()).collect();
        if !typed.is_empty() {
            arguments.set(name, typed);
        } else if let Some(values) = saved.and_then(|saved| saved.get(name)) {
            arguments.set(name, values.to_vec());
        } else {
            missing.push(Missing {
                argument: Some(name.clone()),
                label: field.map_or_else(|| name.clone(), |field| field.label.clone()),
                list,
                required: field.is_some_and(|field| field.required),
            });
        }
    }

    (arguments, missing)
}

fn in_words(problems: &InvalidInput) -> Vec<Problem> {
    problems
        .errors()
        .iter()
        .flat_map(|(field, messages)| {
            let argument = field.strip_prefix("arguments.").map(str::to_owned);
            messages.iter().map(move |message| Problem {
                argument: argument.clone(),
                message: message.clone(),
            })
        })
        .collect()
}

/// What somebody should see before a task is saved: everything about a new one, and the differences of another one.
fn changes(from: Option<&TaskSettings>, to: &TaskSettings, catalogue: &Catalogue) -> Vec<Change> {
    let after = words::settings(to, catalogue);
    let Some(from) = from else {
        return after
            .into_iter()
            .map(|(what, to)| Change { what, from: None, to })
            .collect();
    };

    let mut before = words::settings(from, catalogue);
    let mut after = after;
    if from.notify_on != to.notify_on && !(from.has_address() && to.has_address()) {
        // The line about the messages doesn't say when they are sent if nobody gets them.
        let what = laravel::lang::get!("Send a message");
        before.push((what.clone(), words::when_told(from.notify_on)));
        after.push((what, words::when_told(to.notify_on)));
    }
    let mut changes: Vec<Change> = before
        .into_iter()
        .zip(after)
        .filter(|((_, from), (_, to))| from != to)
        .map(|((what, from), (_, to))| Change {
            what,
            from: Some(from),
            to,
        })
        .collect();
    if hides(from, to, catalogue) {
        changes.push(Change {
            what: laravel::lang::get!("Hidden values"),
            from: Some(laravel::lang::get!("as saved")),
            to: laravel::lang::get!("as typed"),
        });
    }

    changes
}

/// Whether something is different that nobody may read, so that no other line tells.
fn hides(from: &TaskSettings, to: &TaskSettings, catalogue: &Catalogue) -> bool {
    let line = |settings: &TaskSettings| catalogue.command_line(&settings.command, &settings.arguments);
    let slack = from.slack_webhook != to.slack_webhook && from.slack_webhook.is_some() && to.slack_webhook.is_some();
    // Another argument can be different as well. Then the line about the command is there, but it hides both secrets.
    let another_secret = |field: &Field| {
        let values = |settings: &TaskSettings| settings.arguments.get(&field.name).map(<[String]>::to_vec);
        field.secret && matches!((values(from), values(to)), (Some(from), Some(to)) if from != to)
    };
    let secrets = || {
        let fields = catalogue
            .find(&to.command)
            .map(|command| command.fields(&Arguments::new()));
        from.command == to.command && fields.unwrap_or_default().iter().any(another_secret)
    };

    slack || (from.arguments != to.arguments && (line(from) == line(to) || secrets()))
}
