#![allow(clippy::unwrap_used, clippy::panic, reason = "a failed unwrap fails the test")]

use std::collections::BTreeMap;

use laravel::Application;
use laravel::config::Env;
use laravel::console::{Console, clap};

use super::fields::{Field, FieldKind};
use super::{Arguments, Catalogue, CommandProblem};
use crate::Fobwatch;

#[derive(Debug, Clone, Copy, clap::ValueEnum)]
enum Format {
    /// A spreadsheet
    Csv,
    /// A document
    Pdf,
}

/// Send the sales report
#[derive(Debug, clap::Parser)]
#[command(name = "demo:report")]
struct Report {
    /// Who receives it
    recipient: String,
    /// A second person
    copy_to: Option<String>,
    /// More people
    others: Vec<String>,
    /// How many days to cover
    #[arg(long, default_value_t = 7)]
    days: u32,
    /// Hours to add
    #[arg(long, allow_negative_numbers = true)]
    offset: Option<i32>,
    #[arg(short = 'x')]
    short_only: Option<String>,
    #[arg(short = 'z')]
    zip: bool,
    #[arg(long, value_enum)]
    format: Option<Format>,
    /// Only pretend
    #[arg(long, conflicts_with = "force")]
    dry_run: bool,
    #[arg(long)]
    force: bool,
    #[arg(long = "tag")]
    tags: Vec<String>,
    #[arg(long)]
    api_token: Option<String>,
    #[arg(long)]
    keyboard: Option<String>,
    #[arg(long)]
    pin: Option<u32>,
    #[arg(short = 'l', action = clap::ArgAction::Count)]
    loudness: u8,
    #[arg(long, hide = true)]
    internal: bool,
}

#[derive(Debug, clap::Parser)]
#[command(name = "demo:last")]
struct Last {
    first: Option<String>,
    #[arg(last = true)]
    rest: Vec<String>,
}

#[derive(Debug, clap::Parser)]
#[command(name = "demo:odd")]
struct Odd {
    #[arg(long, value_delimiter = ',')]
    ids: Vec<String>,
    #[arg(long, num_args = 0..=1, default_missing_value = "always")]
    color: Option<String>,
    #[arg(long, require_equals = true)]
    strict: Option<String>,
    #[arg(long = "no-mail", action = clap::ArgAction::SetFalse)]
    mail: bool,
    #[arg(long, num_args = 1..)]
    many: Vec<String>,
}

#[derive(Debug, clap::Parser)]
#[command(name = "demo:pass")]
struct Pass {
    #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
    words: Vec<String>,
}

#[derive(Debug, clap::Parser)]
#[command(name = "demo:pair")]
struct Pair {
    #[arg(long, num_args = 2)]
    range: Vec<u32>,
}

#[derive(Debug, clap::Parser)]
#[command(name = "demo:nested")]
struct Nested {
    #[command(subcommand)]
    inner: Inner,
}

#[derive(Debug, clap::Subcommand)]
enum Inner {
    One,
}

#[derive(Debug, clap::Parser)]
#[command(name = "demo:login")]
struct Login {
    password: String,
    #[arg(long, value_enum)]
    secret_format: Option<Format>,
}

#[derive(Debug, clap::Parser)]
#[command(name = "demo:hidden", hide = true)]
struct Hidden {}

macro_rules! prints {
    ($($command:ident),*) => {
        $(#[laravel::console::command]
        impl $command {
            async fn handle(self, console: &mut Console) -> laravel::Result<()> {
                console.line(format!("{self:?}"));
                Ok(())
            }
        })*
    };
}
prints!(Report, Last, Odd, Pass, Pair, Nested, Login, Hidden);

fn application(fobwatch: Fobwatch) -> Application {
    Application::configure()
        .replace_env(Env::from_iter([("APP_ENV", "testing"), ("DB_URL", "sqlite::memory:")]))
        .with_providers(move |providers| {
            providers.add(fobwatch);
        })
        .with_commands(|commands, _| {
            commands
                .add::<Report>()
                .add::<Last>()
                .add::<Odd>()
                .add::<Pass>()
                .add::<Pair>()
                .add::<Nested>()
                .add::<Login>()
                .add::<Hidden>();
        })
        .create()
}

/// Runs a check with all the demo commands.
async fn with_commands(check: impl FnOnce(&Catalogue)) {
    let fobwatch = Fobwatch::new().allow_commands(["*"]).secret_arguments(["PIN"]);
    application(fobwatch).scope(async || check(&Catalogue::current())).await;
}

fn words(catalogue: &Catalogue, command: &str, arguments: &Arguments) -> Vec<String> {
    catalogue.find(command).unwrap().words(arguments).unwrap()
}

/// The messages, by argument. An empty name stands for the whole command.
fn problems(catalogue: &Catalogue, command: &str, arguments: &Arguments) -> BTreeMap<String, String> {
    let problems = catalogue.find(command).unwrap().words(arguments).unwrap_err();
    problems
        .iter()
        .map(|problem| {
            let name = problem.argument.as_ref().map(|(name, _)| name.clone());
            (name.unwrap_or_default(), problem.message.clone())
        })
        .collect()
}

fn field(catalogue: &Catalogue, command: &str, name: &str, arguments: &Arguments) -> Field {
    let fields = catalogue.find(command).unwrap().fields(arguments);
    fields.into_iter().find(|field| field.name == name).unwrap()
}

/// The names of the commands that rules let through.
async fn allowed(fobwatch: Fobwatch) -> Vec<String> {
    let mut names = Vec::new();
    application(fobwatch)
        .scope(async || {
            let catalogue = Catalogue::current();
            for command in catalogue.allowed() {
                names.push(match command {
                    Ok(command) => command.name().to_owned(),
                    Err(CommandProblem::Unsupported { name, .. }) => name,
                    Err(problem) => panic!("{problem}"),
                });
            }
        })
        .await;

    names
}

#[tokio::test]
async fn no_command_is_allowed_at_first() {
    assert!(allowed(Fobwatch::new()).await.is_empty());
}

#[tokio::test]
async fn patterns_decide_which_commands_are_allowed() {
    let names = allowed(Fobwatch::new().allow_commands(["demo:p*", "cache:clear"])).await;
    assert_eq!(names, ["cache:clear", "demo:pair", "demo:pass"]);

    let names = allowed(Fobwatch::new().allow_commands(["demo:*"]).except_commands(["demo:p*"])).await;
    assert_eq!(
        names,
        ["demo:last", "demo:login", "demo:nested", "demo:odd", "demo:report"]
    );

    // Upper and lower case differ, and a name is not a pattern for longer names.
    assert!(
        allowed(Fobwatch::new().allow_commands(["DEMO:*", "demo", "cache"]))
            .await
            .is_empty()
    );
}

#[tokio::test]
async fn a_pattern_never_allows_commands_that_make_no_sense_in_a_task() {
    let names = allowed(Fobwatch::new().allow_commands(["*"])).await;
    for refused in [
        "serve",
        "list",
        "help",
        "schedule:run",
        "schedule:work",
        "queue:work",
        "demo:hidden",
    ] {
        assert!(!names.iter().any(|name| name == refused), "{refused}");
    }
    assert!(names.iter().any(|name| name == "migrate"));

    let names = allowed(Fobwatch::new().allow_commands(["queue:work", "demo:hidden", "serve", "schedule:run"])).await;
    assert_eq!(names, ["demo:hidden", "queue:work"]);

    let app = application(Fobwatch::new().allow_commands(["*", "serve"]));
    app.scope(async || {
        assert_eq!(
            Catalogue::current().find("serve").err().unwrap().to_string(),
            "The command serve makes no sense in a task, so nobody can allow it."
        );
    })
    .await;
}

#[tokio::test]
async fn says_why_a_command_cannot_be_used() {
    let app = application(Fobwatch::new().allow_commands(["demo:n*", "demo:p*"]));
    app.scope(async || {
        let catalogue = Catalogue::current();
        let problem = |name| catalogue.find(name).err().unwrap().to_string();

        assert_eq!(problem("demo:gone"), "The application has no command called demo:gone.");
        assert_eq!(
            problem("demo:report"),
            "The command demo:report isn't allowed here. A developer can allow it."
        );
        assert_eq!(
            problem("demo:nested"),
            "The command demo:nested can't be scheduled: it has subcommands."
        );
        assert_eq!(
            problem("demo:pair"),
            "The command demo:pair can't be scheduled: its option --range takes several values at a time."
        );
    })
    .await;
}

#[tokio::test]
async fn a_worker_needs_an_end() {
    let app = application(Fobwatch::new().allow_commands(["queue:work"]));
    app.scope(async || {
        let catalogue = Catalogue::current();
        let found = problems(&catalogue, "queue:work", &Arguments::new());
        assert!(found[""].contains("Stop when empty"), "{found:?}");
        let found = problems(&catalogue, "queue:work", &Arguments::new().with("max_jobs", 5));
        assert!(found[""].contains("Max time"), "{found:?}");
        assert_eq!(
            words(&catalogue, "queue:work", &Arguments::new().flag("stop_when_empty")),
            ["--stop-when-empty"]
        );
        assert_eq!(
            words(&catalogue, "queue:work", &Arguments::new().with("max_time", 50)),
            ["--max-time=50"]
        );
    })
    .await;
}

#[tokio::test]
async fn describes_the_fields_of_a_form() {
    with_commands(|catalogue| {
        let none = Arguments::new();
        let kind = |name| field(catalogue, "demo:report", name, &none).kind;
        assert_eq!(kind("recipient"), FieldKind::Text);
        assert_eq!(kind("others"), FieldKind::List);
        assert_eq!(kind("days"), FieldKind::Number);
        assert_eq!(kind("offset"), FieldKind::Number);
        assert_eq!(kind("format"), FieldKind::Choice);
        assert_eq!(kind("dry_run"), FieldKind::Tick);
        assert_eq!(kind("tags"), FieldKind::List);
        assert_eq!(kind("loudness"), FieldKind::Count);

        let about = catalogue.find("demo:report").unwrap().about();
        assert_eq!(about.as_deref(), Some("Send the sales report"));

        let recipient = field(catalogue, "demo:report", "recipient", &none);
        assert!(recipient.required && !recipient.given);
        assert_eq!(recipient.label, "Recipient");
        assert_eq!(recipient.help.as_deref(), Some("Who receives it"));
        assert_eq!(field(catalogue, "demo:report", "dry_run", &none).label, "Dry run");
        assert_eq!(
            field(catalogue, "demo:report", "days", &none).default.as_deref(),
            Some("7")
        );

        let format = field(catalogue, "demo:report", "format", &none);
        let choices: Vec<_> = format
            .choices
            .iter()
            .map(|choice| (choice.value.as_str(), choice.label.as_str()))
            .collect();
        assert_eq!(choices, [("csv", "A spreadsheet"), ("pdf", "A document")]);

        assert!(field(catalogue, "demo:odd", "color", &none).value_optional);
        assert_eq!(field(catalogue, "demo:report", "verbose", &none).label, "More output");
        let fields = catalogue.find("demo:report").unwrap().fields(&none);
        for left_out in ["internal", "help", "quiet", "no-interaction"] {
            assert!(fields.iter().all(|field| field.name != left_out), "{left_out}");
        }
    })
    .await;
}

#[tokio::test]
async fn builds_the_words_of_a_command() {
    with_commands(|catalogue| {
        let arguments = Arguments::new()
            .with("recipient", "Ada Lovelace")
            .with("copy_to", "--force")
            .with("others", "-x")
            .with("others", "")
            .with("days", 30)
            .with("offset", -2)
            .with("short_only", "a=b")
            .flag("zip")
            .with("format", "pdf")
            .flag("dry_run")
            .with("tags", "one two")
            .with("tags", "--two")
            .with("loudness", 3);
        assert_eq!(
            words(catalogue, "demo:report", &arguments),
            [
                "--days=30",
                "--offset=-2",
                "-x=a=b",
                "-z",
                "--format=pdf",
                "--dry-run",
                "--tag=one two",
                "--tag=--two",
                "-l",
                "-l",
                "-l",
                "--",
                "Ada Lovelace",
                "--force",
                "-x",
                "",
            ]
        );

        assert_eq!(
            words(
                catalogue,
                "demo:pass",
                &Arguments::new().with("words", "--help").with("words", "-n")
            ),
            ["--", "--help", "-n"]
        );
        let last = Arguments::new()
            .with("first", "a")
            .with("rest", "--b")
            .with("rest", "c");
        assert_eq!(words(catalogue, "demo:last", &last), ["a", "--", "--b", "c"]);
        assert_eq!(
            words(catalogue, "demo:last", &Arguments::new().with("rest", "c")),
            ["--", "c"]
        );
    })
    .await;
}

#[tokio::test]
async fn builds_the_words_of_unusual_options() {
    with_commands(|catalogue| {
        let odd = |arguments: Arguments| words(catalogue, "demo:odd", &arguments);
        assert_eq!(
            odd(Arguments::new().with("ids", "1,2").with("ids", 3)),
            ["--ids=1,2", "--ids=3"]
        );
        assert_eq!(odd(Arguments::new().with("color", "never")), ["--color=never"]);
        assert_eq!(odd(Arguments::new().flag("color")), ["--color"]);
        assert_eq!(odd(Arguments::new().with("strict", "")), ["--strict="]);
        assert_eq!(odd(Arguments::new().flag("mail")), ["--no-mail"]);
        assert_eq!(
            odd(Arguments::new().with("many", "a").with("many", "-b")),
            ["--many=a", "--many=-b"]
        );
        assert_eq!(odd(Arguments::new().with("verbose", 2)), ["--verbose", "--verbose"]);
    })
    .await;
}

#[tokio::test]
async fn reports_every_mistake_at_once() {
    with_commands(|catalogue| {
        let found = problems(
            catalogue,
            "demo:report",
            &Arguments::new()
                .with("days", "many")
                .with("format", "word")
                .with("loudness", 4_000_000_000_u64)
                .with("gone", 1),
        );
        assert_eq!(found["recipient"], "Fill this in.");
        assert_eq!(found["days"], "Enter a whole number.");
        assert_eq!(found["format"], "Choose one of these: csv, pdf.");
        assert_eq!(found["loudness"], "Enter a whole number from 0 to 9.");
        assert_eq!(found[""], "This command has no argument called gone.");

        let found = problems(catalogue, "demo:report", &Arguments::new().with("recipient", "a\0b"));
        assert_eq!(found["recipient"], "This has a character that no command can receive.");

        // It would switch the flag on.
        let wrong = Arguments::new().with("recipient", "a").with("dry_run", false);
        let found = problems(catalogue, "demo:report", &wrong);
        assert_eq!(found["dry_run"], "This is a switch, so it takes no value.");

        let long = |count| {
            Arguments::new()
                .with("recipient", "a")
                .with("api_token", "x".repeat(count))
        };
        assert_eq!(words(catalogue, "demo:report", &long(99_000)).len(), 3);
        let found = problems(catalogue, "demo:report", &long(100_000));
        assert!(found["api_token"].starts_with("This is too long."), "{found:?}");

        let together = Arguments::new().with("recipient", "a").flag("dry_run").flag("force");
        let found = problems(catalogue, "demo:report", &together);
        assert!(
            found.values().any(|message| message.contains("can't be combined")),
            "{found:?}"
        );
    })
    .await;
}

#[tokio::test]
async fn a_blank_before_a_value_is_a_mistake() {
    with_commands(|catalogue| {
        let arguments = Arguments::new().with("recipient", "a").with("others", "c");
        let found = problems(catalogue, "demo:report", &arguments);
        assert_eq!(found.keys().collect::<Vec<_>>(), ["copy_to"]);
    })
    .await;
}

#[tokio::test]
async fn never_shows_a_secret() {
    with_commands(|catalogue| {
        let arguments = Arguments::new()
            .with("recipient", "a b")
            .with("api_token", "t0ps3cret")
            .with("pin", "t0ps3cret")
            .with("keyboard", "qwerty");
        for name in ["api_token", "pin"] {
            let field = field(catalogue, "demo:report", name, &arguments);
            assert!(field.secret && field.given && field.values.is_empty(), "{name}");
        }
        assert_eq!(
            field(catalogue, "demo:report", "keyboard", &arguments).values,
            ["qwerty"]
        );

        let shown = catalogue.command_line("demo:report", &arguments);
        assert_eq!(
            shown,
            "demo:report --api-token=\"(hidden)\" --keyboard=qwerty --pin=\"(hidden)\" \"a b\""
                .replace("\"(hidden)\"", "(hidden)")
        );
        // The value of `pin` isn't a number, and the message must not repeat it.
        let found = problems(catalogue, "demo:report", &arguments);
        assert_eq!(found["pin"], "The command doesn't accept this value.");
        assert!(!format!("{arguments:?} {found:?}").contains("t0ps3cret"));

        let login = Arguments::new()
            .with("password", "t0ps3cret")
            .with("secret_format", "t0ps3cret");
        assert_eq!(
            catalogue.command_line("demo:login", &login),
            "demo:login --secret-format=(hidden) (hidden)"
        );
        // Nobody can tell what was secret in a command that is gone.
        assert_eq!(catalogue.command_line("demo:gone", &login), "demo:gone");
    })
    .await;
}

#[tokio::test]
async fn keeps_arguments_as_a_map() {
    let arguments = Arguments::new().with("tags", "a").with("tags", "b").flag("force");
    let stored = serde_json::to_string(&arguments).unwrap();
    assert_eq!(stored, r#"{"force":[],"tags":["a","b"]}"#);
    assert_eq!(serde_json::from_str::<Arguments>(&stored).unwrap(), arguments);
}
