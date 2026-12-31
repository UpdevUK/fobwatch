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
    /// The ticks for keeping saved values that lose their first or last characters on the way.
    #[serde(default)]
    exact: BTreeMap<String, Value>,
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
    /// Whether the saved values stay as they are, with the spaces and blank lines around them. None if there are none.
    exact: Option<bool>,
}

impl ArgumentsForm {
    /// Reads the fields of a command. A value that nobody has changed stays exactly as it is saved, also if its field can't
    /// show or send all of it.
    pub(crate) fn read(&self, command: &AllowedCommand<'_>, saved: &Arguments) -> Arguments {
        let mut arguments = Arguments::new();
        for field in command.fields(&Arguments::new()) {
            let name = field.name.as_str();
            let typed = self.read_field(&field);
            // An option with a tick is only given with the tick.
            let left_out = field.value_optional && typed.is_none();
            let values = match saved.get(name) {
                Some(saved) if !left_out && self.keeps(&field, typed.as_deref(), saved) => Some(saved.to_vec()),
                Some(saved) if !field.secret && !field.choices.is_empty() => {
                    typed.map(|ticked| in_saved_order(saved, ticked))
                }
                _ => typed,
            };
            if let Some(values) = values {
                arguments.set(name, values);
            }
        }

        arguments
    }

    /// Whether the field was sent back as the page showed it, so that the saved values stay.
    fn keeps(&self, field: &Field, typed: Option<&[String]>, saved: &[String]) -> bool {
        let name = &field.name;
        if field.secret {
            return typed.is_none_or(<[String]>::is_empty) && !self.remove.contains_key(name);
        }
        let sent = self.values.get(name).and_then(text).unwrap_or_default();
        // Another tick says whether a text is empty.
        if !is_text(field) || is_empty_text(field.kind, saved) || (sent.is_empty() && self.empty.contains_key(name)) {
            return false;
        }

        !saved.is_empty()
            && as_sent(&sent) == as_sent(&saved.join("\n"))
            && (!loses_its_ends(field.kind, saved) || self.exact.contains_key(name))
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
        let is_choice = field.kind == FieldKind::Choice || !field.choices.is_empty();
        let typed: Vec<String> = typed
            .into_iter()
            .filter(|value| !value.is_empty())
            .map(|value| if is_choice { Choice::value_of(value) } else { value })
            .collect();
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
        .map(|field| {
            let saved = saved.get(&field.name).unwrap_or_default();
            (with_its_values(field, saved), saved)
        })
        .map(|(field, saved)| Shown {
            empty: offers_empty(&field, saved).then(|| is_empty_text(field.kind, &field.values)),
            exact: (is_text(&field) && loses_its_ends(field.kind, saved))
                .then(|| typed.is_none_or(|typed| typed.exact.contains_key(&field.name))),
            remove: typed.is_some_and(|typed| typed.remove.contains_key(&field.name)),
            // A flag that is given without a number is given once.
            text: if field.kind == FieldKind::Count && field.given && field.values.is_empty() {
                "1".to_owned()
            } else {
                field.values.join("\n")
            },
            saved: field.secret && !saved.is_empty(),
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
fn with_its_values(mut field: Field, saved: &[String]) -> Field {
    if !field.secret && (field.kind == FieldKind::Choice || !field.choices.is_empty()) {
        for value in saved.iter().chain(&field.values) {
            if field.choices.iter().all(|choice| choice.value != *value) {
                field.choices.push(Choice::new(value.clone(), value.clone()));
            }
        }
    }

    field
}

/// Whether an empty text could mean something else than leaving the field blank.
fn offers_empty(field: &Field, saved: &[String]) -> bool {
    let is_empty = is_empty_text(field.kind, &field.values) || is_empty_text(field.kind, saved);

    field.kind == FieldKind::Text && !field.secret && (field.default.is_some() || is_empty)
}

fn is_empty_text(kind: FieldKind, values: &[String]) -> bool {
    kind == FieldKind::Text && values.len() == 1 && values[0].is_empty()
}

/// Whether people type the values, and see them.
fn is_text(field: &Field) -> bool {
    !field.secret && field.choices.is_empty() && matches!(field.kind, FieldKind::Text | FieldKind::List)
}

/// What arrives of a text that nobody has changed. Browsers send each line break as two characters, and the framework
/// cuts white space off both ends.
fn as_sent(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n").trim().to_owned()
}

/// Whether these values arrive without their first or last characters, or not at all. Then only a tick can tell whether
/// somebody wants to keep them.
fn loses_its_ends(kind: FieldKind, values: &[String]) -> bool {
    let text = values.join("\n");

    text != text.trim() || (kind == FieldKind::List && !values.is_empty() && text.is_empty())
}

/// The ticked choices. The ones that were saved stay in their order and number, which can matter to the command.
fn in_saved_order(saved: &[String], ticked: Vec<String>) -> Vec<String> {
    let kept = saved.iter().filter(|value| ticked.contains(value)).cloned();
    let new = ticked.iter().filter(|value| !saved.contains(value)).cloned();

    kept.chain(new).collect()
}
