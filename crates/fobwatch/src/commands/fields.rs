use std::any::TypeId;

use laravel::console::clap::{self, ArgAction};
use serde::Serialize;

use super::{AllowedCommand, Arguments};

/// What a form shows for one argument of a command.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct Field {
    /// The name that [`Arguments`] uses.
    pub(crate) name: String,
    pub(crate) label: String,
    /// What the developer wrote about it.
    pub(crate) help: Option<String>,
    pub(crate) kind: FieldKind,
    pub(crate) required: bool,
    /// Whether it can be given without a value, which means something else than leaving it out.
    pub(crate) value_optional: bool,
    pub(crate) choices: Vec<Choice>,
    /// What the command uses if the field is left blank.
    pub(crate) default: Option<String>,
    pub(crate) secret: bool,
    /// Whether it is given.
    pub(crate) given: bool,
    /// Its values, but none of a secret.
    pub(crate) values: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum FieldKind {
    Text,
    Number,
    Choice,
    Tick,
    /// Any number of values.
    List,
    /// How often a flag is given, as in `-vvv`.
    Count,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct Choice {
    pub(crate) value: String,
    /// What a page sends for it.
    sent: String,
    pub(crate) label: String,
}

impl Choice {
    /// The framework cuts white space off everything that a page sends, so a value that would lose some goes in quotes.
    pub(crate) fn new(value: String, label: String) -> Self {
        let sent = if value.is_empty() || value.trim() != value || value.starts_with('"') {
            serde_json::Value::from(value.as_str()).to_string()
        } else {
            value.clone()
        };
        // Nobody could see or hear a blank one.
        let label = if label.trim().is_empty() { sent.clone() } else { label };

        Self { value, sent, label }
    }

    /// The value of the choice for which a page sent this.
    pub(crate) fn value_of(sent: String) -> String {
        serde_json::from_str(&sent).unwrap_or(sent)
    }
}

/// The option of every command for more output.
const VERBOSE: &str = "verbose";

/// The arguments that people can fill in.
pub(super) fn listed(command: &clap::Command) -> impl Iterator<Item = &clap::Arg> {
    command.get_arguments().filter(|argument| {
        let name = argument.get_id().as_str();
        (!argument.is_global_set() || name == VERBOSE)
            && !argument.is_hide_set()
            && !["help", "version"].contains(&name)
    })
}

/// Why no form could hold the command's arguments, if that is so.
pub(super) fn unsupported(command: &clap::Command) -> Option<String> {
    if command.get_subcommands().any(|inner| inner.get_name() != "help") {
        return Some("it has subcommands".to_owned());
    }

    listed(command)
        .find(|argument| {
            let values = argument.get_num_args().unwrap_or_default();
            !argument.is_positional() && argument.get_action().takes_values() && values.min_values() > 1
        })
        .map(|argument| format!("its option {} takes several values at a time", option(argument)))
}

/// An option as people type it.
pub(super) fn option(argument: &clap::Arg) -> String {
    match (argument.get_long(), argument.get_short()) {
        (Some(long), _) => format!("--{long}"),
        (None, Some(short)) => format!("-{short}"),
        (None, None) => String::new(),
    }
}

/// Whether it stands for one of the whole number types.
fn is_number(argument: &clap::Arg) -> bool {
    let parsed = argument.get_value_parser().type_id();
    [
        TypeId::of::<u8>(),
        TypeId::of::<u16>(),
        TypeId::of::<u32>(),
        TypeId::of::<u64>(),
        TypeId::of::<usize>(),
        TypeId::of::<i8>(),
        TypeId::of::<i16>(),
        TypeId::of::<i32>(),
        TypeId::of::<i64>(),
        TypeId::of::<isize>(),
    ]
    .iter()
    .any(|number| parsed == *number)
}

pub(super) fn kind(argument: &clap::Arg) -> FieldKind {
    let several = argument.get_num_args().is_some_and(|values| values.max_values() > 1);
    match argument.get_action() {
        ArgAction::SetTrue | ArgAction::SetFalse => FieldKind::Tick,
        ArgAction::Count => FieldKind::Count,
        ArgAction::Append => FieldKind::List,
        _ if several => FieldKind::List,
        _ if !argument.get_possible_values().is_empty() => FieldKind::Choice,
        _ if is_number(argument) => FieldKind::Number,
        _ => FieldKind::Text,
    }
}

/// The name of the field for people: `dry_run` becomes "Dry run".
pub(super) fn label(argument: &clap::Arg) -> String {
    if argument.is_global_set() {
        return "More output".to_owned();
    }
    let words = argument.get_id().as_str().replace(['_', '-', '.'], " ");
    let mut letters = words.trim().chars();

    letters
        .next()
        .map(|first| first.to_uppercase().chain(letters).collect())
        .unwrap_or_default()
}

impl AllowedCommand<'_> {
    /// The fields of a form, filled with the given values.
    pub(crate) fn fields(&self, arguments: &Arguments) -> Vec<Field> {
        listed(self.definition)
            .map(|argument| {
                let name = argument.get_id().as_str();
                let kind = kind(argument);
                let secret = self.rules.is_secret(argument) && !matches!(kind, FieldKind::Tick | FieldKind::Count);
                let values = arguments.get(name);
                let default: Vec<_> = argument
                    .get_default_values()
                    .iter()
                    .map(|value| value.to_string_lossy())
                    .collect();

                Field {
                    name: name.to_owned(),
                    label: label(argument),
                    help: argument.get_help().map(ToString::to_string),
                    kind,
                    required: argument.is_required_set(),
                    value_optional: !argument.is_positional()
                        && argument.get_action().takes_values()
                        && argument.get_num_args().is_some_and(|values| values.min_values() == 0),
                    choices: match kind {
                        FieldKind::Choice | FieldKind::List => choices(argument),
                        _ => Vec::new(),
                    },
                    default: (!default.is_empty() && !matches!(kind, FieldKind::Tick | FieldKind::Count))
                        .then(|| default.join(", ")),
                    secret,
                    given: values.is_some(),
                    values: if secret {
                        Vec::new()
                    } else {
                        values.unwrap_or_default().to_vec()
                    },
                }
            })
            .collect()
    }
}

fn choices(argument: &clap::Arg) -> Vec<Choice> {
    argument
        .get_possible_values()
        .iter()
        .filter(|value| !value.is_hide_set())
        .map(|value| {
            let name = value.get_name().to_owned();
            let label = value.get_help().map_or_else(|| name.clone(), ToString::to_string);
            Choice::new(name, label)
        })
        .collect()
}
