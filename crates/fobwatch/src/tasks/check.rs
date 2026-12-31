use laravel::validation::{InvalidInput, Validate, ValidationError};

use super::TaskSettings;
use crate::commands::{Arguments, Catalogue};
use crate::settings::MOST_DAYS;
use crate::timing;

/// The longest time limit: a year.
const MOST_MINUTES: u32 = 366 * 24 * 60;
const MOST_RUNS: u32 = 1_000_000;

/// What the framework's own rules check.
#[derive(Validate)]
struct Addresses {
    #[validate(
        email.message("This isn't an email address."),
        max_length(255).message("Use at most 255 characters.")
    )]
    email: Option<String>,
    #[validate(
        url("https").message("Enter the whole address of the webhook. It starts with https://."),
        max_length(2000).message("Use at most 2000 characters.")
    )]
    slack_webhook: Option<String>,
}

/// Checks everything that can be known before saving, and tidies what people type.
///
/// Reports all problems at once, with one message for each field.
pub(super) async fn settings(mut settings: TaskSettings) -> Result<TaskSettings, ValidationError> {
    let mut problems = InvalidInput::new();
    settings.description = settings.description.trim().to_owned();
    for text in [&mut settings.email, &mut settings.phone, &mut settings.slack_webhook] {
        *text = text
            .take()
            .map(|text| text.trim().to_owned())
            .filter(|text| !text.is_empty());
    }

    if settings.description.is_empty() {
        problems.add("description", "Say what this task does.");
    } else if settings.description.chars().count() > 255 {
        problems.add("description", "Use at most 255 characters.");
    } else if settings.description.contains(char::is_control) {
        // It becomes the subject of emails.
        problems.add("description", "Write it in one line, without control characters.");
    }
    command(&settings.command, &settings.arguments, &mut problems);
    timing(&mut settings, &mut problems);
    time_limit(settings.time_limit_minutes, &mut problems);
    limit("keep_runs", settings.keep_runs, MOST_RUNS, &mut problems);
    limit("keep_days", settings.keep_days, MOST_DAYS, &mut problems);
    if let Some(phone) = &settings.phone {
        match phone_number(phone) {
            Some(phone) => settings.phone = Some(phone),
            None => {
                problems.add(
                    "phone",
                    "Enter the number with its country code and without a 0 before the area code, such as +44 7700 900123.",
                );
            }
        }
    }
    let addresses = Addresses {
        email: settings.email.clone(),
        slack_webhook: settings.slack_webhook.clone(),
    };
    match addresses.validate().await {
        Ok(()) => {}
        Err(ValidationError::Invalid(found)) => {
            for (field, messages) in found.errors() {
                if let Some(message) = messages.first() {
                    problems.add(field, message);
                }
            }
        }
        Err(failed) => return Err(failed),
    }

    if problems.is_empty() {
        Ok(settings)
    } else {
        Err(ValidationError::Invalid(problems))
    }
}

/// Checks a command and its arguments, and returns the line that people see.
pub(super) fn command(name: &str, arguments: &Arguments, problems: &mut InvalidInput) -> String {
    if name.is_empty() {
        problems.add("command", "Choose a command.");
        return String::new();
    }

    let catalogue = Catalogue::current();
    match catalogue.find(name) {
        Err(problem) => {
            problems.add("command", problem.to_string());
            name.to_owned()
        }
        Ok(command) => {
            if let Err(found) = command.words(arguments) {
                for problem in found.iter() {
                    let field = match &problem.argument {
                        Some((name, _)) => format!("arguments.{name}"),
                        None => "arguments".to_owned(),
                    };
                    problems.add(field, &problem.message);
                }
            }
            command.command_line(arguments)
        }
    }
}

pub(super) fn time_limit(minutes: Option<u32>, problems: &mut InvalidInput) {
    limit("time_limit_minutes", minutes, MOST_MINUTES, problems);
}

fn limit(field: &str, value: Option<u32>, most: u32, problems: &mut InvalidInput) {
    if value.is_some_and(|value| value == 0 || value > most) {
        problems.add(
            field,
            format!("Enter a whole number from 1 to {most}, or leave it blank."),
        );
    }
}

fn timing(settings: &mut TaskSettings, problems: &mut InvalidInput) {
    settings.timing.tidy();
    // The server's list of zones spells them in its own way. Saving that spelling keeps comparisons simple.
    match timing::find_zone(&settings.timezone) {
        Ok(zone) => {
            if let Some(name) = zone.iana_name() {
                name.clone_into(&mut settings.timezone);
            }
        }
        Err(problem) => {
            problems.add("timezone", problem.to_string());
            return;
        }
    }

    match settings.timing.plan(&settings.timezone) {
        Err(problem) => {
            problems.add("timing", problem.to_string());
        }
        Ok(plan) => {
            if plan.next_after(laravel::now().timestamp()).is_none() {
                problems.add("timing", "With these settings it wouldn't run in the next four years.");
            }
        }
    }
}

/// A phone number as the text message services want it: a `+`, the country code and the rest, without spaces.
fn phone_number(typed: &str) -> Option<String> {
    let number: String = typed
        .chars()
        .filter(|character| !matches!(character, ' ' | '-' | '.' | '(' | ')' | '/'))
        .collect();
    let digits = number
        .strip_prefix('+')
        .or_else(|| number.strip_prefix("00"))
        .unwrap_or(&number);
    let valid = (7..=15).contains(&digits.len())
        && digits.bytes().all(|byte| byte.is_ascii_digit())
        && !digits.starts_with('0');

    valid.then(|| format!("+{digits}"))
}

/// A limit as the database holds it. The checks above keep it far below the largest value.
pub(super) fn column(limit: Option<u32>) -> Option<i32> {
    limit.and_then(|limit| i32::try_from(limit).ok())
}
