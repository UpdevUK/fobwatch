//! The pages, on which people see and change the tasks.

pub(crate) mod access;
mod edit;
mod form;
mod layout;
mod once;
mod pause;
mod recent;
pub(crate) mod runs;
mod scheduler;
mod task;
mod tasks;
mod theme;
mod transfer;
mod upcoming;

use laravel::container::Registrar;
use laravel::http::MiddlewareGroup;
use laravel::prelude::*;
use laravel::validation::{InvalidInput, ValidationError};

use self::access::sender;
use crate::FobwatchConfig;

/// The names under which the session keeps what the next page says.
const DONE: &str = "fobwatch_done";
const PROBLEM: &str = "fobwatch_problem";

/// Adds the pages. The access check runs after the other middleware, and always.
pub(crate) fn register(app: &mut Registrar, middleware: Vec<MiddlewareGroup>, access: MiddlewareGroup) {
    let path = app
        .config()
        .section::<FobwatchConfig>()
        .path
        .trim_matches('/')
        .to_owned();

    app.routing().web(move |route| {
        let mut group = route.prefix(&path);
        for middleware in &middleware {
            group = group.middleware(middleware.clone());
        }
        group.middleware(access.clone()).group(|route| {
            route.get("/", tasks::index);
            route.get("/tasks/new", edit::create);
            route.post("/tasks/new", edit::store);
            route.post("/tasks/preview", edit::preview);
            route.get("/tasks/{task}", task::show);
            route.get("/tasks/{task}/edit", edit::edit);
            route.post("/tasks/{task}/edit", edit::update);
            route.get("/tasks/{task}/command", edit::command);
            route.get("/tasks/{task}/delete", edit::confirm);
            route.delete("/tasks/{task}", edit::destroy);
            route.post("/tasks/{task}/run", tasks::run);
            route.post("/tasks/{task}/enable", tasks::enable);
            route.post("/tasks/{task}/disable", tasks::disable);
            route.get("/export", transfer::export);
            route.get("/import", transfer::create);
            route.post("/import", transfer::store);
            route.get("/runs", runs::index);
            route.get("/runs/new", once::create);
            route.post("/runs/new", once::store);
            route.get("/runs/{run}", runs::show);
            route.post("/runs/{run}/stop", runs::stop);
            route.get("/upcoming", upcoming::index);
            route.get("/scheduler", scheduler::show);
            route.get("/pause", pause::show);
            route.post("/pause", pause::store);
            route.delete("/pause", pause::destroy);
            route.post("/theme", theme::store);
        });
    });
}

/// Goes back to the page that the request came from, and says there what happened.
fn back_with(result: Result<String, ValidationError>) -> laravel::Result<Redirect> {
    match result {
        Ok(done) => Ok(Redirect::back().with(DONE, done)),
        Err(ValidationError::Invalid(problems)) => Ok(Redirect::back().with(PROBLEM, in_words(&problems))),
        Err(ValidationError::Failed(error)) => Err(error),
    }
}

/// All messages of what was refused, one after the other.
fn in_words(problems: &InvalidInput) -> String {
    let messages: Vec<&str> = problems
        .errors()
        .iter()
        .flat_map(|(_, messages)| messages.iter().map(String::as_str))
        .collect();

    messages.join(" ")
}
