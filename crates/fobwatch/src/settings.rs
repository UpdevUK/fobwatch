use laravel::config::Section;

use crate::timing::find_zone;

/// The settings of Fobwatch. They come from the environment, and [`with_config`] can change them.
///
/// ```
/// use fobwatch::{Fobwatch, FobwatchConfig};
/// use laravel::Application;
///
/// Application::configure()
///     .with_providers(|providers| {
///         providers.add(Fobwatch::new());
///     })
///     .with_config(|config, _| {
///         config.section_mut::<FobwatchConfig>().path = "admin/schedule".into();
///     });
/// ```
///
/// [`with_config`]: https://docs.rs/laravel-rust/0.7.0/laravel/foundation/struct.ApplicationBuilder.html#method.with_config
#[derive(Debug, Clone, Section)]
#[non_exhaustive]
pub struct FobwatchConfig {
    /// `FOBWATCH_PATH`: where the pages are, without the first slash.
    #[env("FOBWATCH_PATH", default = "fobwatch")]
    pub path: String,

    /// `FOBWATCH_TIMEZONE`: the time zone that new tasks start with, and that pages use for times that don't belong to a
    /// task.
    #[env("FOBWATCH_TIMEZONE", default = "UTC")]
    pub timezone: String,

    /// `FOBWATCH_SERVER`: the name of this server. Without it, the name of the machine is used. Set it if two machines
    /// have the same name. Capital letters don't count.
    #[env("FOBWATCH_SERVER")]
    pub server: Option<String>,

    /// `FOBWATCH_MAX_PARALLEL`: how many commands one server runs at the same time. The others wait.
    #[env("FOBWATCH_MAX_PARALLEL", default = 10)]
    pub max_parallel: u32,

    /// `FOBWATCH_PICKUP_SECONDS`: how often the scheduler looks for runs that somebody asked for. With 0 it looks once a
    /// minute, and `schedule:run` ends when its commands have. If another process is running commands, on this server or
    /// another, it stays about 15 seconds longer to see that they are alive, and about 45 if one of them is silent.
    #[env("FOBWATCH_PICKUP_SECONDS", default = 2)]
    pub pickup_seconds: u32,

    /// `FOBWATCH_OUTPUT_KB`: how much of a command's output is kept, in kilobytes. Longer output loses its beginning.
    #[env("FOBWATCH_OUTPUT_KB", default = 256)]
    pub output_kb: u32,

    /// `FOBWATCH_KEEP_ONE_OFF_DAYS`: for how many days the runs of commands without a task are kept. With 0 they are
    /// kept for ever.
    #[env("FOBWATCH_KEEP_ONE_OFF_DAYS", default = 90)]
    pub keep_one_off_days: u32,
}

/// The longest name of a server that the tables hold.
pub(crate) const SERVER_LENGTH: usize = 100;

/// A hundred years, the longest time for which runs can be kept. The calendar doesn't go back for ever.
pub(crate) const MOST_DAYS: u32 = 36_525;

/// MariaDB refuses more than 16 megabytes at once, unless it is told to accept it.
const MOST_OUTPUT_KB: u32 = 8 * 1024;

impl FobwatchConfig {
    /// The path of the pages, without slashes around it. The default if the setting can't be one: then the application
    /// doesn't start, and [`check`](Self::check) can say why instead of the router.
    pub(crate) fn valid_path(&self) -> &str {
        if self.has_valid_path() {
            self.path.trim_matches('/')
        } else {
            "fobwatch"
        }
    }

    fn has_valid_path(&self) -> bool {
        self.path.trim_matches('/').split('/').all(|part| {
            !matches!(part, "" | "." | "..")
                && !part.starts_with([':', '*'])
                && !part.contains(['{', '}', '?', '#', '%', '\\', ' '])
                && !part.contains(char::is_control)
        })
    }

    /// Refuses values that would only fail later, when nobody is looking.
    pub(crate) fn check(&self) -> laravel::Result<()> {
        let mut problems = Vec::new();
        if !self.has_valid_path() {
            problems.push(format!(
                "`FOBWATCH_PATH` must be a path such as `fobwatch`, not `{}`",
                self.path
            ));
        }
        if find_zone(&self.timezone).is_err() {
            problems.push(format!(
                "`FOBWATCH_TIMEZONE` must be a time zone such as `Europe/London`, not `{}`",
                self.timezone
            ));
        }
        if let Some(server) = &self.server
            && (server.trim().is_empty() || server.chars().count() > SERVER_LENGTH)
        {
            problems.push(format!("`FOBWATCH_SERVER` must have 1 to {SERVER_LENGTH} characters"));
        }
        if self.max_parallel == 0 {
            problems.push("`FOBWATCH_MAX_PARALLEL` must be at least 1, or nothing would run".to_owned());
        }
        if self.pickup_seconds > 30 {
            problems.push("`FOBWATCH_PICKUP_SECONDS` must be at most 30, or 0 to look once a minute".to_owned());
        }
        if !(1..=MOST_OUTPUT_KB).contains(&self.output_kb) {
            problems.push(format!("`FOBWATCH_OUTPUT_KB` must be from 1 to {MOST_OUTPUT_KB}"));
        }
        if self.keep_one_off_days > MOST_DAYS {
            problems.push(format!(
                "`FOBWATCH_KEEP_ONE_OFF_DAYS` must be at most {MOST_DAYS}, or 0 to keep the runs for ever"
            ));
        }
        if problems.is_empty() {
            return Ok(());
        }

        Err(laravel::Error::msg(format!(
            "the settings of Fobwatch are invalid:\n  - {}",
            problems.join("\n  - ")
        )))
    }
}
