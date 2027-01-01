use std::fmt;

use laravel::console::clap::error::{ContextKind, ContextValue, ErrorKind};
use laravel::console::clap::parser::ValueSource;
use laravel::console::clap::{self, ArgAction};

use super::fields::{self, FieldKind, kind, listed, option};
use super::{AllowedCommand, Arguments, rules};

/// What people see instead of a secret.
const HIDDEN: &str = "(hidden)";

/// Everything that is wrong with the arguments of a command.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct ArgumentProblems(Vec<ArgumentProblem>);

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ArgumentProblem {
    /// The argument's name and label, unless the problem is about all of them.
    pub(crate) argument: Option<(String, String)>,
    pub(crate) message: String,
}

impl ArgumentProblems {
    pub(crate) fn iter(&self) -> impl Iterator<Item = &ArgumentProblem> {
        self.0.iter()
    }

    /// Adds a problem, unless the argument has one already. The first one says the most.
    fn add(&mut self, argument: Option<&clap::Arg>, message: impl Into<String>) {
        let argument = argument.map(|argument| (argument.get_id().to_string(), fields::label(argument)));
        if self.0.iter().all(|problem| problem.argument != argument) {
            self.0.push(ArgumentProblem {
                argument,
                message: message.into(),
            });
        }
    }
}

/// In one line, for the reason that a run gets.
impl fmt::Display for ArgumentProblems {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (index, problem) in self.0.iter().enumerate() {
            let space = if index == 0 { "" } else { " " };
            match &problem.argument {
                Some((_, label)) => write!(f, "{space}{label}: {}", problem.message)?,
                None => write!(f, "{space}{}", problem.message)?,
            }
        }

        Ok(())
    }
}

impl AllowedCommand<'_> {
    /// Checks the arguments and returns the words that follow the command's name.
    ///
    /// The command's own rules decide, and the words are read back to see that each argument gets exactly its values.
    /// Messages never repeat a value, because it may be a secret.
    pub(crate) fn words(&self, arguments: &Arguments) -> Result<Vec<String>, ArgumentProblems> {
        let mut problems = ArgumentProblems::default();
        for name in arguments.names() {
            if !listed(self.definition).any(|argument| argument.get_id().as_str() == name) {
                problems.add(None, format!("This command has no argument called {name}."));
            }
        }
        self.check_order(arguments, &mut problems);
        self.check_each(arguments, &mut problems);

        let words = line(self.definition, arguments);
        if words.iter().map(String::len).sum::<usize>() > MOST_BYTES {
            let length = |argument: &&clap::Arg| -> usize {
                let values = arguments.get(argument.get_id().as_str()).unwrap_or_default();
                values.iter().map(String::len).sum()
            };
            problems.add(
                listed(self.definition).max_by_key(length),
                "This is too long. All arguments together can have about 100,000 characters.",
            );
        }
        match self.parse(&words) {
            Err(error) => {
                let mut named = blamed(self.definition, &error).peekable();
                if named.peek().is_none() && problems.0.is_empty() {
                    problems.add(None, "The command doesn't accept these arguments together.");
                }
                for argument in named {
                    problems.add(Some(argument), self.message(&error, argument));
                }
            }
            Ok(matches) => {
                let differs = |argument: &&clap::Arg| !reads_back(argument, arguments, &matches);
                if let Some(argument) = listed(self.definition).find(differs)
                    && problems.0.is_empty()
                {
                    problems.add(Some(argument), "The command would read this as something else.");
                }
            }
        }
        if rules::never_ends(self.definition, |name| arguments.get(name).is_some()) {
            problems.add(
                None,
                "A worker in a task needs an end: tick “Stop when empty” or fill in “Max time”.",
            );
        }

        if problems.0.is_empty() {
            Ok(words)
        } else {
            Err(problems)
        }
    }

    /// The command and its arguments for people, without the secrets.
    pub(crate) fn command_line(&self, arguments: &Arguments) -> String {
        let mut shown = arguments.clone();
        for argument in listed(self.definition).filter(|argument| self.rules.is_secret(argument)) {
            let name = argument.get_id().as_str();
            if arguments.get(name).is_some_and(|values| !values.is_empty()) && argument.get_action().takes_values() {
                shown.set(name, vec![HIDDEN.to_owned()]);
            }
        }

        let words = line(self.definition, &shown);
        std::iter::once(self.name().to_owned())
            .chain(words.into_iter().filter(|word| word != "--").map(quoted))
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// A value takes the first free place on the line, so a blank before it would give it to the wrong argument.
    fn check_order(&self, arguments: &Arguments, problems: &mut ArgumentProblems) {
        let places = positionals(self.definition);
        let filled = |argument: &clap::Arg| {
            arguments
                .get(argument.get_id().as_str())
                .is_some_and(|values| !values.is_empty())
        };
        // What follows `--` has a place of its own.
        let last = places
            .iter()
            .rposition(|argument| filled(argument) && !argument.is_last_set());
        for blank in places
            .iter()
            .take(last.unwrap_or(0))
            .filter(|argument| !filled(argument))
        {
            problems.add(Some(blank), "Fill this in too, because a later argument is filled in.");
        }
    }

    /// Tries each option alone. The command itself would stop at the first mistake, and people want to see them all.
    fn check_each(&self, arguments: &Arguments, problems: &mut ArgumentProblems) {
        for argument in listed(self.definition) {
            let Some(values) = arguments.get(argument.get_id().as_str()) else {
                if argument.is_required_set() {
                    problems.add(Some(argument), "Fill this in.");
                }
                continue;
            };
            if kind(argument) == FieldKind::Tick && !values.is_empty() {
                // Otherwise a `false` would switch it on.
                problems.add(Some(argument), "This is a switch, so it takes no value.");
            }
            if values.is_empty() && argument.is_required_set() && argument.is_positional() {
                problems.add(Some(argument), "Fill this in.");
            }
            if kind(argument) == FieldKind::Count && count(values).is_none() {
                problems.add(Some(argument), format!("Enter a whole number from 0 to {MOST_FLAGS}."));
            }
            if values.iter().any(|value| value.contains('\0')) {
                problems.add(Some(argument), "This has a character that no command can receive.");
            }
            if !argument.is_positional()
                && let Err(error) = self.parse(&words(argument, values))
                && error.kind() != ErrorKind::MissingRequiredArgument
            {
                problems.add(Some(argument), self.message(&error, argument));
            }
        }
    }

    fn parse(&self, words: &[String]) -> Result<clap::ArgMatches, clap::Error> {
        let line = ["app", self.name()].into_iter().chain(words.iter().map(String::as_str));
        let mut matches = self.console.clone().try_get_matches_from(line)?;

        Ok(matches
            .remove_subcommand()
            .map(|(_, matches)| matches)
            .unwrap_or_default())
    }

    /// Our own words for what clap says. Its text is for developers and repeats the value.
    fn message(&self, error: &clap::Error, argument: &clap::Arg) -> String {
        match error.kind() {
            ErrorKind::MissingRequiredArgument => "Fill this in.".to_owned(),
            ErrorKind::InvalidValue if !argument.get_possible_values().is_empty() => {
                let values: Vec<_> = argument
                    .get_possible_values()
                    .iter()
                    .filter(|value| !value.is_hide_set())
                    .map(|value| value.get_name().to_owned())
                    .collect();
                format!("Choose one of these: {}.", values.join(", "))
            }
            ErrorKind::ArgumentConflict => "This can't be combined with another argument that is filled in.".to_owned(),
            ErrorKind::ValueValidation if self.rules.is_secret(argument) => {
                "The command doesn't accept this value.".to_owned()
            }
            ErrorKind::ValueValidation => match std::error::Error::source(error).map(ToString::to_string) {
                Some(reason) if reason.contains("invalid digit") => "Enter a whole number.".to_owned(),
                Some(reason) => format!(
                    "The command doesn't accept this value: {}.",
                    reason.trim_end_matches('.')
                ),
                None => "The command doesn't accept this value.".to_owned(),
            },
            _ => "The command doesn't accept this value.".to_owned(),
        }
    }
}

/// How long the words of a command line can be together. Linux starts no program with a word of more than 128 kilobytes.
const MOST_BYTES: usize = 100_000;

/// How often a flag can be repeated. More makes no sense, and `4000000000` would fill the memory.
const MOST_FLAGS: usize = 9;

fn count(values: &[String]) -> Option<usize> {
    match values {
        [] => Some(1),
        [count] => count.parse().ok().filter(|count| *count <= MOST_FLAGS),
        _ => None,
    }
}

/// The words for the arguments, in an order that the command reads correctly.
fn line(command: &clap::Command, arguments: &Arguments) -> Vec<String> {
    let given = |argument: &&clap::Arg| arguments.get(argument.get_id().as_str()).is_some();
    let words_of =
        |argument: &clap::Arg| words(argument, arguments.get(argument.get_id().as_str()).unwrap_or_default());

    let mut line: Vec<String> = listed(command)
        .filter(|argument| !argument.is_positional())
        .filter(given)
        .flat_map(words_of)
        .collect();
    let places = positionals(command);
    let (after, before): (Vec<_>, Vec<_>) = places.iter().copied().partition(|argument| argument.is_last_set());
    let before: Vec<String> = before.into_iter().flat_map(words_of).collect();
    if after.is_empty() {
        // Without `--`, a value that starts with a dash would be read as an option.
        if !before.is_empty() {
            line.push("--".to_owned());
            line.extend(before);
        }
    } else {
        // Such a command needs the `--` for what comes last.
        line.extend(before);
        let after: Vec<String> = after.into_iter().flat_map(words_of).collect();
        if !after.is_empty() {
            line.push("--".to_owned());
            line.extend(after);
        }
    }

    line
}

fn words(argument: &clap::Arg, values: &[String]) -> Vec<String> {
    let option = option(argument);
    match argument.get_action() {
        ArgAction::SetTrue | ArgAction::SetFalse => vec![option],
        ArgAction::Count => vec![option; count(values).unwrap_or(0)],
        _ if argument.is_positional() => values.to_vec(),
        _ if values.is_empty() => vec![option],
        _ => values.iter().map(|value| format!("{option}={value}")).collect(),
    }
}

/// The arguments without a name on the line, in their order.
fn positionals(command: &clap::Command) -> Vec<&clap::Arg> {
    let mut positionals: Vec<_> = listed(command).filter(|argument| argument.is_positional()).collect();
    positionals.sort_by_key(|argument| argument.get_index());

    positionals
}

/// Whether the command gets what was asked for. A line can be valid and still mean something else.
fn reads_back(argument: &clap::Arg, arguments: &Arguments, matches: &clap::ArgMatches) -> bool {
    let name = argument.get_id().as_str();
    let given = matches.value_source(name) == Some(ValueSource::CommandLine);
    let wanted = arguments.get(name);
    match argument.get_action() {
        ArgAction::SetTrue | ArgAction::SetFalse => given == wanted.is_some(),
        ArgAction::Count => {
            usize::from(matches.get_count(name)) == wanted.map_or(0, |values| count(values).unwrap_or(0))
        }
        _ => {
            let Some(wanted) = wanted else { return !given };
            if wanted.is_empty() {
                // Given without a value, unless it is a list on the line that has nothing in it.
                return given != argument.is_positional();
            }
            let wanted: Vec<&str> = match argument.get_value_delimiter() {
                Some(delimiter) => wanted.iter().flat_map(|value| value.split(delimiter)).collect(),
                None => wanted.iter().map(String::as_str).collect(),
            };
            let read: Vec<_> = matches.get_raw(name).into_iter().flatten().collect();
            given && read == wanted
        }
    }
}

/// The arguments that an error is about.
fn blamed<'a>(command: &'a clap::Command, error: &clap::Error) -> impl Iterator<Item = &'a clap::Arg> {
    let names = match error.get(ContextKind::InvalidArg) {
        Some(ContextValue::String(name)) => vec![name.clone()],
        Some(ContextValue::Strings(names)) => names.clone(),
        _ => Vec::new(),
    };

    listed(command).filter(move |argument| {
        let shown = argument.to_string();
        names
            .iter()
            .any(|name| *name == shown || name.starts_with(&format!("{shown} ")))
    })
}

/// In quotes if it wouldn't be read as one word otherwise.
fn quoted(word: String) -> String {
    if word.is_empty() || word.contains(char::is_whitespace) {
        format!("\"{word}\"")
    } else {
        word
    }
}
