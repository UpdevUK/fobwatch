//! The application's own commands: which of them a task may run, and with which arguments.

mod arguments;
mod fields;
mod line;
mod rules;
#[cfg(test)]
mod tests;

use laravel::console::clap;

pub use self::arguments::Arguments;
pub(crate) use self::fields::{Choice, Field, FieldKind};
pub(crate) use self::rules::CommandRules;

/// The commands of the application, as they are now. Fetching them builds the whole console, so do it once for a page.
pub(crate) struct Catalogue {
    console: clap::Command,
    rules: CommandRules,
}

/// A command that a task may run.
pub(crate) struct AllowedCommand<'a> {
    console: &'a clap::Command,
    definition: &'a clap::Command,
    rules: &'a CommandRules,
}

/// Why a task can't run a command.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub(crate) enum CommandProblem {
    #[error("The application has no command called {0}.")]
    Missing(String),
    #[error("The command {0} isn't allowed here. A developer can allow it.")]
    NotAllowed(String),
    #[error("The command {0} makes no sense in a task, so nobody can allow it.")]
    Never(String),
    #[error("The command {name} can't be scheduled: {reason}.")]
    Unsupported { name: String, reason: String },
}

impl CommandProblem {
    /// The name of the command.
    pub(crate) fn command(&self) -> &str {
        match self {
            Self::Missing(name) | Self::NotAllowed(name) | Self::Never(name) | Self::Unsupported { name, .. } => name,
        }
    }
}

impl Catalogue {
    pub(crate) fn current() -> Self {
        Self {
            console: laravel::console::commands(),
            rules: laravel::config().section::<CommandRules>().clone(),
        }
    }

    /// The commands that the developer allows, by name. The ones that can't be scheduled come with the reason.
    pub(crate) fn allowed(&self) -> Vec<Result<AllowedCommand<'_>, CommandProblem>> {
        let mut commands: Vec<&clap::Command> = self
            .console
            .get_subcommands()
            .filter(|command| self.rules.allow(command))
            .collect();
        commands.sort_by_key(|command| command.get_name());

        commands
            .into_iter()
            .map(|command| self.find(command.get_name()))
            .collect()
    }

    pub(crate) fn find(&self, name: &str) -> Result<AllowedCommand<'_>, CommandProblem> {
        // `find_subcommand` also takes aliases. The rules are about names.
        let definition = self
            .console
            .get_subcommands()
            .find(|command| command.get_name() == name)
            .ok_or_else(|| CommandProblem::Missing(name.to_owned()))?;
        if rules::is_never_allowed(name) {
            return Err(CommandProblem::Never(name.to_owned()));
        }
        if !self.rules.allow(definition) {
            return Err(CommandProblem::NotAllowed(name.to_owned()));
        }
        if let Some(reason) = fields::unsupported(definition) {
            return Err(CommandProblem::Unsupported {
                name: name.to_owned(),
                reason,
            });
        }

        Ok(AllowedCommand {
            console: &self.console,
            definition,
            rules: &self.rules,
        })
    }

    /// The command and its arguments for people, without the secrets.
    pub(crate) fn command_line(&self, name: &str, arguments: &Arguments) -> String {
        match self.find(name) {
            Ok(command) => command.command_line(arguments),
            // Without the definition, nobody can tell which of the values is a secret.
            Err(_) => name.to_owned(),
        }
    }
}

impl AllowedCommand<'_> {
    pub(crate) fn name(&self) -> &str {
        self.definition.get_name()
    }

    /// What the command does, in the words of its developer.
    pub(crate) fn about(&self) -> Option<String> {
        self.definition.get_about().map(ToString::to_string)
    }
}
