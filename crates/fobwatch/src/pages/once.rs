//! Running a command once, without a task.

use std::collections::BTreeMap;

use laravel::prelude::*;
use laravel::validation::ValidationError;
use laravel::view::View;

use super::edit::{Chosen, choose, describe};
use super::form::{ArgumentsForm, by_field, number};
use super::layout::Layout;
use super::{runs, sender};
use crate::commands::Catalogue;
use crate::{Arguments, OneOff, tasks};

#[laravel::input]
#[derive(Default)]
pub struct Form {
    command: Option<String>,
    #[serde(default)]
    arguments: ArgumentsForm,
    time_limit_minutes: Option<String>,
}

pub async fn create(Query(chosen): Query<Chosen>, request: Request) -> laravel::Result<View> {
    let Some(command) = chosen.command else {
        return choose(&request, "history", route!(create)?, route!(runs::index)?).await;
    };
    let blank = OneOff::new(command);
    let form = Form {
        time_limit_minutes: blank.time_limit_minutes.map(|minutes| minutes.to_string()),
        command: Some(blank.command),
        ..Form::default()
    };

    page(&request, &form, None).await
}

pub async fn store(request: Request) -> laravel::Result<Response> {
    let form: Form = request.parse()?;
    let mut problems = laravel::validation::InvalidInput::new();
    let one_off = OneOff {
        time_limit_minutes: number("time_limit_minutes", form.time_limit_minutes.as_deref(), &mut problems),
        arguments: form.arguments(),
        ..OneOff::new(form.command.clone().unwrap_or_default())
    };
    let result = if problems.is_empty() {
        tasks::run_once(one_off, sender(&request)).await
    } else {
        Err(ValidationError::Invalid(problems))
    };

    match result {
        Ok(run) => Ok(redirect!(runs::show, run.id).into_response()),
        Err(ValidationError::Invalid(problems)) => Ok(page(&request, &form, Some(by_field(&problems)))
            .await?
            .with_status(422)
            .into_response()),
        Err(ValidationError::Failed(error)) => Err(error),
    }
}

impl Form {
    fn arguments(&self) -> Arguments {
        Catalogue::current()
            .find(self.command.as_deref().unwrap_or_default())
            .map(|command| self.arguments.read(&command, &Arguments::new()))
            .unwrap_or_default()
    }
}

async fn page(request: &Request, form: &Form, problems: Option<BTreeMap<String, String>>) -> laravel::Result<View> {
    let name = form.command.clone().unwrap_or_default();
    let typed = problems.is_some().then_some(&form.arguments);
    let (about, problem, fields) = describe(&name, &form.arguments(), &Arguments::new(), typed);

    Ok(view(
        "fobwatch::runs.once",
        data! {
            layout => Layout::load(request, "history").await?,
            command => data! { name, about, problem },
            time_limit_minutes => form.time_limit_minutes,
            problems => problems.unwrap_or_default(),
            fields,
        },
    ))
}
