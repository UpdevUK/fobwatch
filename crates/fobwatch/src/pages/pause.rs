use laravel::lang;
use laravel::prelude::*;
use laravel::time::{Timestamp, ToSpan};
use laravel::validation::{InvalidInput, ValidationError};
use laravel::view::View;

use super::layout::Layout;
use super::{DONE, in_words, sender, tasks as list};
use crate::{FobwatchConfig, moment, tasks};

/// How long a pause can last, in minutes.
const DURATIONS: [i64; 4] = [15, 60, 240, 1440];

#[laravel::input]
#[derive(Default)]
pub struct NewPause {
    /// One of the durations, `open`, or `until` for the time in the other field.
    how: Option<String>,
    until: Option<String>,
}

pub async fn show(request: Request) -> laravel::Result<View> {
    let empty = NewPause {
        how: Some("60".to_owned()),
        until: None,
    };

    form(&request, &empty, None).await
}

pub async fn store(request: Request) -> laravel::Result<Response> {
    let input: NewPause = request.parse()?;
    let paused = match input.ends() {
        Ok(until) => tasks::pause(until, sender(&request)).await,
        Err(problem) => {
            let mut problems = InvalidInput::new();
            problems.add("until", problem);
            Err(ValidationError::Invalid(problems))
        }
    };
    match paused {
        Ok(_) => Ok(redirect!(list::index)
            // The notice of the pause says the rest.
            .with(DONE, lang::get!("All tasks are paused."))
            .into_response()),
        Err(ValidationError::Invalid(problems)) => {
            let page = form(&request, &input, Some(in_words(&problems))).await?;
            Ok(page.with_status(422).into_response())
        }
        Err(ValidationError::Failed(error)) => Err(error),
    }
}

pub async fn destroy(request: Request) -> laravel::Result<Redirect> {
    tasks::resume(sender(&request)).await?;

    Ok(Redirect::back().with(DONE, lang::get!("The tasks start again when they are due.")))
}

impl NewPause {
    fn ends(&self) -> Result<Option<Timestamp>, String> {
        let how = self.how.as_deref().unwrap_or_default();
        if how == "open" {
            return Ok(None);
        }
        if how == "until" {
            let zone = laravel::config().section::<FobwatchConfig>().timezone.clone();
            let until = self.until.as_deref().unwrap_or_default();
            return moment::read(until, &zone)
                .map(Some)
                .map_err(|problem| lang::get!(problem));
        }
        let minutes = how.parse().ok().filter(|minutes| DURATIONS.contains(minutes));

        minutes
            .map(|minutes| Some(laravel::now().timestamp() + minutes.minutes()))
            .ok_or_else(|| lang::get!("Choose how long the tasks are paused."))
    }
}

async fn form(request: &Request, input: &NewPause, problem: Option<String>) -> laravel::Result<View> {
    Ok(view(
        "fobwatch::pause.show",
        data! {
            layout => Layout::load(request, "tasks").await?,
            how => &input.how,
            until => &input.until,
            problem,
        },
    ))
}
