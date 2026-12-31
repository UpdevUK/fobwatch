use laravel::console::clap;
use laravel::str::Str;

/// Which commands a task may run, and which arguments are secret. The developer says so when adding the provider.
#[derive(Debug, Clone, Default)]
pub(crate) struct CommandRules {
    pub(crate) allowed: Vec<String>,
    pub(crate) refused: Vec<String>,
    pub(crate) secret: Vec<String>,
}

/// Commands that make no sense in a task: they never end, belong to the scheduler itself, or only print help.
const NEVER: [&str; 6] = ["serve", "schedule:*", "reverb:start", "fobwatch:*", "list", "help"];

/// The worker only makes sense with an option that ends it, so a pattern such as `queue:*` doesn't include it.
const WORKER: &str = "queue:work";
/// `max_jobs` isn't enough, because the worker waits for ever while the queue is empty.
const WORKER_LIMITS: [&str; 2] = ["stop_when_empty", "max_time"];

/// Words in the name of an argument that make it a secret.
const SECRET: [&str; 10] = [
    "password",
    "passwd",
    "passphrase",
    "secret",
    "token",
    "key",
    "apikey",
    "credential",
    "credentials",
    "webhook",
];

impl CommandRules {
    pub(super) fn allow(&self, command: &clap::Command) -> bool {
        let name = command.get_name();
        let matches = |patterns: &[String]| patterns.iter().any(|pattern| name.resembles(pattern));
        if is_never_allowed(name) || matches(&self.refused) {
            return false;
        }

        // What a developer hides from the list of commands has to be meant.
        if name == WORKER || command.is_hide_set() {
            self.allowed.iter().any(|allowed| allowed == name)
        } else {
            matches(&self.allowed)
        }
    }

    /// Whether an argument holds something that nobody should read again. Only whole words count, so that `--keyboard`
    /// isn't one.
    pub(super) fn is_secret(&self, argument: &clap::Arg) -> bool {
        let names = [Some(argument.get_id().as_str()), argument.get_long()];
        names.into_iter().flatten().any(|name| {
            let name = name.to_ascii_lowercase();
            self.secret.iter().any(|secret| secret.to_ascii_lowercase() == name)
                || name.split(['-', '_', '.', ':']).any(|word| {
                    SECRET.contains(&word) || self.secret.iter().any(|secret| secret.eq_ignore_ascii_case(word))
                })
        })
    }
}

pub(super) fn is_never_allowed(name: &str) -> bool {
    NEVER.iter().any(|pattern| name.resembles(pattern))
}

/// Whether it is the queue worker without anything that ends it.
pub(super) fn never_ends(command: &clap::Command, given: impl Fn(&str) -> bool) -> bool {
    command.get_name() == WORKER && !WORKER_LIMITS.iter().any(|limit| given(limit))
}
