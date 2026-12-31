//! What every page shows around its content.

use laravel::lang;
use laravel::prelude::*;
use laravel::time::{SignedDuration, Timestamp};
use serde::Serialize;

use super::assets;
use crate::models::{Pause, Server};
use crate::{FobwatchConfig, moment, tasks};

/// How long the scheduler may be silent. It looks for due tasks every minute.
const SILENT_AFTER: SignedDuration = SignedDuration::from_mins(3);

/// The data of the layout.
#[derive(Debug, Serialize)]
pub(super) struct Layout {
    css: String,
    js: String,
    icon: String,
    language: String,
    theme: Theme,
    /// Which link of the navigation this page belongs to.
    section: &'static str,
    paused: Option<String>,
    /// What to say if no scheduler is running.
    silent: Option<String>,
    timezone: String,
}

/// The colours of the pages.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Theme {
    Light,
    Dark,
    #[default]
    Browser,
}

impl Theme {
    pub(super) const COOKIE: &'static str = "fobwatch_theme";

    pub(super) fn read(name: &str) -> Option<Self> {
        match name {
            "light" => Some(Self::Light),
            "dark" => Some(Self::Dark),
            "browser" => Some(Self::Browser),
            _ => None,
        }
    }
}

impl Layout {
    pub(super) async fn load(request: &Request, section: &'static str) -> laravel::Result<Self> {
        let timezone = laravel::config().section::<FobwatchConfig>().timezone.clone();
        let paused = tasks::current_pause().await?.map(|pause| paused(&pause, &timezone));

        Ok(Self {
            css: assets::url("fobwatch.css")?,
            js: assets::url("fobwatch.js")?,
            icon: assets::url("icon.svg")?,
            language: lang::locale().replace('_', "-"),
            theme: request
                .cookie(Theme::COOKIE)
                .and_then(|name| Theme::read(&name))
                .unwrap_or_default(),
            section,
            paused,
            silent: silent(&timezone).await?,
            timezone,
        })
    }
}

fn paused(pause: &Pause, timezone: &str) -> String {
    let since = moment::show(pause.paused_at, timezone);
    let since = match &pause.paused_by_name {
        Some(name) => lang::get!(
            "All tasks have been paused since :time by :name.",
            time = since,
            name = name
        ),
        None => lang::get!("All tasks have been paused since :time.", time = since),
    };
    let until = match pause.until {
        Some(until) => lang::get!(
            "They start again by themselves on :time.",
            time = moment::show(until, timezone)
        ),
        None => lang::get!("They stay paused until somebody resumes them."),
    };

    format!("{since} {until}")
}

async fn silent(timezone: &str) -> laravel::Result<Option<String>> {
    let seen: Option<Timestamp> = Server::query().max(Server::last_seen_at).await?;
    let text = match seen {
        None => lang::get!("The scheduler has never run, so no task starts. A developer has to start it."),
        Some(seen) if laravel::now().timestamp() - seen > SILENT_AFTER => lang::get!(
            "The scheduler isn't running, so no task starts. It ran last on :time. A developer has to start it again.",
            time = moment::show(seen, timezone)
        ),
        Some(_) => return Ok(None),
    };

    Ok(Some(text))
}
