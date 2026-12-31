//! The part of a form that holds the arguments of a command.

use std::collections::BTreeMap;

use serde::Serialize;
use serde_json::Value;

use crate::Arguments;
use crate::commands::{AllowedCommand, Choice, Field, FieldKind};

/// What the fields hold, by the names of the arguments.
#[laravel::input]
#[derive(Clone, Default)]
pub struct ArgumentsForm {
    /// Text, or a list of the ticked choices.
    #[serde(default)]
    values: BTreeMap<String, Value>,
    /// The ticks of options that can be given without a value.
    #[serde(default)]
    given: BTreeMap<String, Value>,
    /// The ticks for giving a text that is empty, which a blank field alone can't say.
    #[serde(default)]
    empty: BTreeMap<String, Value>,
    /// The ticks for removing a saved secret.
    #[serde(default)]
    remove: BTreeMap<String, Value>,
}

/// A field with what a page has to know beside its value.
#[derive(Debug, Serialize)]
pub(crate) struct Shown {
    #[serde(flatten)]
    field: Field,
    /// What goes into a field for text. Several values have a line each.
    text: String,
    /// Whether a secret is saved, which the page never shows.
    saved: bool,
    /// Whether somebody just typed a secret that has to be typed again.
    again: bool,
    /// Whether somebody just ticked that the saved secret goes.
    remove: bool,
    /// Whether the field offers to give an empty text. None if there is no reason to.
    empty: Option<bool>,
}

impl ArgumentsForm {
    /// Reads the fields of a command. What a field can't show stays as it is saved, unless somebody changes the field: a
    /// secret, and a list with a value that is empty or has several lines.
    pub(crate) fn read(&self, command: &AllowedCommand<'_>, saved: &Arguments) -> Arguments {
        let mut arguments = Arguments::new();
        for field in command.fields(&Arguments::new()) {
            let name = field.name.as_str();
            let typed = self.read_field(&field);
            let blank = typed.as_ref().is_none_or(Vec::is_empty);
            // An option with a tick is only given with the tick.
            let left_out = field.value_optional && typed.is_none();
            let is_unchanged = |values: &[String]| {
                if field.secret {
                    blank && !self.remove.contains_key(name)
                } else {
                    let is_text = field.kind == FieldKind::List && field.choices.is_empty() && !values.is_empty();
                    is_text && typed.as_deref().unwrap_or_default() == lines(&values.join("\n"))
                }
            };
            if !left_out && let Some(values) = saved.get(name).filter(|values| is_unchanged(values)) {
                arguments.set(name, values.to_vec());
            } else if let Some(values) = typed {
                arguments.set(name, values);
            }
        }

        arguments
    }

    /// The values of an argument, or `None` if it isn't given.
    fn read_field(&self, field: &Field) -> Option<Vec<String>> {
        let typed = match self.values.get(&field.name) {
            Some(Value::Array(ticked)) => ticked.iter().filter_map(text).collect(),
            Some(value) => match (text(value), field.kind) {
                (Some(text), FieldKind::List) => lines(&text),
                // Browsers send line breaks as two characters.
                (Some(text), _) => vec![text.replace("\r\n", "\n")],
                (None, _) => Vec::new(),
            },
            None => Vec::new(),
        };
        let typed: Vec<String> = typed.into_iter().filter(|value| !value.is_empty()).collect();
        if field.kind == FieldKind::Tick {
            return (!typed.is_empty()).then(Vec::new);
        }
        if typed.is_empty() && field.kind == FieldKind::Text && !field.secret && self.empty.contains_key(&field.name) {
            return Some(vec![String::new()]);
        }

        (!typed.is_empty() || self.given.contains_key(&field.name)).then_some(typed)
    }
}

/// The values of a list. Each has a line, and blank lines don't count.
fn lines(text: &str) -> Vec<String> {
    let lines = text.lines().map(|line| line.trim().to_owned());

    lines.filter(|line| !line.is_empty()).collect()
}

fn text(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text.clone()),
        Value::Number(number) => Some(number.to_string()),
        Value::Bool(true) => Some("on".to_owned()),
        _ => None,
    }
}

/// The fields of a command, filled with the arguments of a task or with what somebody typed.
pub(crate) fn show(
    command: &AllowedCommand<'_>,
    arguments: &Arguments,
    saved: &Arguments,
    typed: Option<&ArgumentsForm>,
) -> Vec<Shown> {
    command
        .fields(arguments)
        .into_iter()
        .map(with_its_values)
        .map(|field| Shown {
            empty: offers_empty(&field).then(|| is_empty_text(&field)),
            remove: typed.is_some_and(|typed| typed.remove.contains_key(&field.name)),
            text: field.values.join("\n"),
            saved: field.secret && saved.get(&field.name).is_some_and(|values| !values.is_empty()),
            again: field.secret
                && typed
                    .and_then(|typed| typed.read_field(&field))
                    .is_some_and(|values| !values.is_empty()),
            field,
        })
        .collect()
}

/// A command can take more than it offers: hidden values, older names, capital letters. If such a value is saved, the
/// field offers it too, or the next person who saves the form would remove it without knowing.
fn with_its_values(mut field: Field) -> Field {
    if field.kind == FieldKind::Choice || !field.choices.is_empty() {
        for value in &field.values {
            if field.choices.iter().all(|choice| choice.value != *value) {
                field.choices.push(Choice {
                    value: value.clone(),
                    label: value.clone(),
                });
            }
        }
    }

    field
}

/// Whether an empty text could mean something else than leaving the field blank.
fn offers_empty(field: &Field) -> bool {
    field.kind == FieldKind::Text && !field.secret && (field.default.is_some() || is_empty_text(field))
}

fn is_empty_text(field: &Field) -> bool {
    field.values.len() == 1 && field.values[0].is_empty()
}
