//! Adding Fobwatch to an application, with its settings.

mod support;

use fobwatch::{FobwatchConfig, TaskSettings, Timing};
use laravel::foundation::ApplicationBuilder;
use laravel::testing::MakesConsoleRequests;

use crate::support::configure;

fn with_env(settings: &[(&str, &str)]) -> ApplicationBuilder {
    settings
        .iter()
        .fold(configure(support::sqlite()), |app, (name, value)| {
            app.with_env(*name, *value)
        })
}

#[tokio::test]
async fn reads_its_settings_from_the_environment() {
    let app = configure(support::sqlite()).create();
    let config = app.config().section::<FobwatchConfig>();
    assert_eq!((config.path.as_str(), config.timezone.as_str()), ("fobwatch", "UTC"));
    assert_eq!((config.max_parallel, config.output_kb), (10, 256));

    let app = with_env(&[
        ("FOBWATCH_PATH", "/admin/schedule/"),
        ("FOBWATCH_TIMEZONE", "Europe/London"),
        ("FOBWATCH_SERVER", "web-1"),
    ])
    .create();
    let config = app.config().section::<FobwatchConfig>();
    assert_eq!(config.timezone, "Europe/London");
    assert_eq!(config.server.as_deref(), Some("web-1"));
    app.scope(async || {
        let task = TaskSettings::new("Report", "demo:report", Timing::every_minutes(5));
        assert_eq!(task.timezone, "Europe/London");
    })
    .await;
}

#[tokio::test]
async fn an_application_can_change_the_settings_in_code() {
    let app = configure(support::sqlite())
        .with_config(|config, _| config.section_mut::<FobwatchConfig>().max_parallel = 3)
        .create();

    assert_eq!(app.config().section::<FobwatchConfig>().max_parallel, 3);
}

#[tokio::test]
async fn an_application_with_wrong_settings_does_not_start() {
    let app = with_env(&[
        ("FOBWATCH_PATH", "/"),
        ("FOBWATCH_TIMEZONE", "Europe/Londn"),
        ("FOBWATCH_SERVER", " "),
        ("FOBWATCH_MAX_PARALLEL", "0"),
        ("FOBWATCH_PICKUP_SECONDS", "31"),
        ("FOBWATCH_OUTPUT_KB", "0"),
        ("FOBWATCH_KEEP_ONE_OFF_DAYS", "36526"),
    ])
    .create();
    let result = app.command("list").await;

    result.assert_failed();
    let error = format!("{}{}", result.output(), result.error_output());
    println!("{error}");
    for name in [
        "PATH",
        "TIMEZONE",
        "SERVER",
        "MAX_PARALLEL",
        "PICKUP_SECONDS",
        "OUTPUT_KB",
        "KEEP_ONE_OFF_DAYS",
    ] {
        assert!(error.contains(&format!("`FOBWATCH_{name}`")), "{name}: {error}");
    }
}

#[tokio::test]
async fn a_wrong_path_is_named_and_not_only_its_routes() {
    for path in ["admin/schedule?tab=1", "a{b", ":a", "a//b", "../admin", "a/*b"] {
        let result = with_env(&[("FOBWATCH_PATH", path)]).create().command("list").await;
        result.assert_failed();
        let error = format!("{}{}", result.output(), result.error_output());
        assert!(error.contains("`FOBWATCH_PATH` must be a path"), "{path}: {error}");
    }
}
