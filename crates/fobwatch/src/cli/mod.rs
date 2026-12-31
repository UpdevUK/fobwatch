//! The commands of Fobwatch itself.

mod list;
mod pause;
mod transfer;

use laravel::console::Commands;

use crate::ChangedBy;

pub(crate) fn add(commands: &mut Commands) {
    commands
        .add::<list::List>()
        .add::<pause::Pause>()
        .add::<pause::Resume>()
        .add::<transfer::Export>()
        .add::<transfer::Import>();
}

/// Who changes something from here. There is no login, so nobody knows more.
fn operator() -> ChangedBy {
    ChangedBy::new("the command line")
}

/// The first message of what was refused, or the error itself.
fn in_words(error: laravel::validation::ValidationError) -> laravel::Error {
    use laravel::validation::ValidationError::{Failed, Invalid};

    match error {
        Failed(error) => error,
        Invalid(input) => {
            let messages = input.errors().iter().flat_map(|(_, messages)| messages.iter().cloned());
            laravel::Error::msg(messages.collect::<Vec<_>>().join(" "))
        }
    }
}
