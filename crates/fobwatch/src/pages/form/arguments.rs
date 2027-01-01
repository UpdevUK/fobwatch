//! The part of a form that holds the arguments of a command.

use std::collections::BTreeMap;

use serde::Serialize;
use serde_json::Value;

use crate::Arguments;
use crate::commands::{AllowedCommand, Field, FieldKind};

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
}

impl ArgumentsForm {
    /// Reads the fields of a command. A secret that is left blank keeps its saved value.
    pub(crate) fn read(&self, command: &AllowedCommand<'_>, saved: &Arguments) -> Arguments {
        let mut arguments = Arguments::new();
        for field in command.fields(&Arguments::new()) {
            let name = field.name.as_str();
            if let Some(values) = self.read_field(&field) {
                arguments.set(name, values);
            } else if field.secret
                && !self.remove.contains_key(name)
                && let Some(values) = saved.get(name)
            {
                arguments.set(name, values.to_vec());
            }
        }

        arguments
    }

    /// The values of an argument, or `None` if it isn't given.
    fn read_field(&self, field: &Field) -> Option<Vec<String>> {
        let typed = match self.values.get(&field.name) {
            Some(Value::Array(ticked)) => ticked.iter().filter_map(text).collect(),
            Some(value) => match (text(value), field.kind) {
                (Some(text), FieldKind::List) => text.lines().map(|line| line.trim().to_owned()).collect(),
                (Some(text), _) => vec![text],
                (None, _) => Vec::new(),
            },
            None => Vec::new(),
        };
        let typed: Vec<String> = typed.into_iter().filter(|value| !value.is_empty()).collect();
        if field.kind == FieldKind::Tick {
            return (!typed.is_empty()).then(Vec::new);
        }

        (!typed.is_empty() || self.given.contains_key(&field.name)).then_some(typed)
    }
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
        .map(|field| Shown {
            text: field.values.join("\n"),
            saved: field.secret && saved.get(&field.name).is_some_and(|values| !values.is_empty()),
            again: field.secret && typed.is_some_and(|typed| typed.read_field(&field).is_some()),
            field,
        })
        .collect()
}
