//! Creating, changing and deleting a task on the pages.
#![allow(clippy::unwrap_used, clippy::panic, reason = "a failed unwrap fails the test")]

mod support;

use fobwatch::events::TaskSaving;
use fobwatch::models::{NotifyOn, Run, RunKind, RunStatus, Task};
use fobwatch::timing::{ClockTime, Weekday};
use fobwatch::{Arguments, TaskSettings, Timing, tasks};
use laravel::Application;
use laravel::db;
use laravel::event::Event;
use laravel::model::create;
use laravel::testing::prelude::*;
use laravel::time::Timestamp;
use laravel::validation::invalid;

support::on_each_database! {
    asks_for_the_command_first
    shows_the_fields_of_the_command
    creates_a_task
    marks_each_mistake
    never_shows_a_secret
    keeps_replaces_and_removes_a_secret
    keeps_a_secret_that_an_option_can_do_without
    replaces_choices_that_are_secret
    keeps_choices_that_an_option_can_do_without
    keeps_choices_of_white_space
    keeps_a_text_that_is_empty
    offers_an_empty_text_again_after_a_mistake
    keeps_values_that_it_does_not_offer
    offers_a_saved_value_again_after_a_mistake
    keeps_the_order_of_ticked_choices
    keeps_a_list_that_lines_cannot_show
    keeps_the_spaces_around_a_text
    shows_a_flag_that_can_be_repeated
    says_when_somebody_else_was_quicker
    shows_what_is_saved
    changes_a_task
    gives_a_task_another_command
    repairs_what_cannot_be_read
    keeps_a_task_whose_command_is_gone
    shows_the_next_runs_while_filling_in
    says_that_messages_only_reach_the_log
    asks_before_it_deletes
}

const NEW: &str = "/fobwatch/tasks/new";

fn time(text: &str) -> ClockTime {
    text.parse().unwrap()
}

fn now() -> Timestamp {
    "2026-07-09T08:30:20Z".parse().unwrap()
}

/// What a browser sends for a task that is filled in correctly.
fn filled_in() -> Vec<(&'static str, &'static str)> {
    vec![
        ("command", "demo:report"),
        ("description", "Weekly report"),
        ("arguments[values][recipient]", "Ada"),
        ("arguments[values][days]", ""),
        ("arguments[values][api_token]", ""),
        ("timing[every]", "day"),
        ("timing[times]", "8:30, 17:00"),
        ("timing[hour_at]", "0"),
        ("timing[minutes]", "5"),
        ("timing[cron]", ""),
        ("timing[days]", "week"),
        ("timing[weekdays][]", "monday"),
        ("timing[weekdays][]", "friday"),
        ("timing[month_days]", ""),
        ("timing[window]", "all"),
        ("timing[start]", ""),
        ("timing[end]", ""),
        ("timezone", "Europe/London"),
        ("enabled", "on"),
        ("time_limit_minutes", "60"),
        ("keep_runs", "100"),
        ("keep_days", ""),
        ("notify_on", "failure"),
        ("email", "ada@example.com"),
        ("phone", ""),
        ("slack_webhook", ""),
    ]
}

/// The same, with other values. A field that isn't there yet is added.
fn with(changes: &[(&'static str, &'static str)]) -> Vec<(&'static str, &'static str)> {
    let mut fields = filled_in();
    for (name, value) in changes {
        fields.retain(|(field, _)| field != name);
        fields.push((name, value));
    }

    fields
}

/// A task with a secret and a Slack webhook URL.
async fn saved() -> laravel::Result<Task> {
    let settings = TaskSettings {
        arguments: Arguments::new()
            .with("recipient", "Ada")
            .with("days", 3)
            .with("api_token", "t0ps3cret"),
        timezone: "Europe/London".into(),
        prevent_overlap: true,
        keep_days: Some(30),
        slack_webhook: Some("https://hooks.slack.com/services/hidden".into()),
        ..TaskSettings::new(
            "Weekly report",
            "demo:report",
            Timing::at([time("08:30")]).on([Weekday::Monday]),
        )
    };

    Ok(tasks::create(settings, "test").await?)
}

async fn asks_for_the_command_first(app: Application) -> laravel::Result<()> {
    app.get(NEW)
        .await
        .assert_ok()
        .assert_view_is("fobwatch::tasks.commands")
        .assert_see("Send the sales report")
        .assert_see_html(r#"href="http://localhost/fobwatch/tasks/new?command=demo%3Areport""#)
        // Not allowed.
        .assert_dont_see("migrate");
    app.get("/fobwatch").await.assert_see("New task");

    Ok(())
}

async fn shows_the_fields_of_the_command(app: Application) -> laravel::Result<()> {
    app.get(format!("{NEW}?command=demo:report"))
        .await
        .assert_ok()
        .assert_view_is("fobwatch::tasks.edit")
        .assert_view_has("fields.0.name", "recipient")
        .assert_view_has("fields.0.required", true)
        .assert_view_has("form.timing.times", "09:00")
        .assert_view_has("form.enabled", true)
        .assert_see("Who receives it")
        .assert_see("If you leave it blank, the command uses 7.");
    app.get(format!("{NEW}?command=migrate"))
        .await
        .assert_ok()
        .assert_see("isn't allowed");

    Ok(())
}

async fn creates_a_task(app: Application) -> laravel::Result<()> {
    app.travel_to(now());
    let answer = app.post(NEW).form(filled_in()).await;
    answer.assert_redirect_to("/fobwatch/tasks/1").assert_session_has(
        "fobwatch_done",
        "Saved. “Weekly report” runs next on 10 Jul 2026, 08:30, Europe/London.",
    );

    let task = Task::query().sole().await?;
    assert_eq!(task.created_by_name.as_deref(), Some("Grace"));
    assert_eq!(
        task.settings()?,
        TaskSettings {
            arguments: Arguments::new().with("recipient", "Ada"),
            timezone: "Europe/London".into(),
            notify_on: NotifyOn::Failure,
            email: Some("ada@example.com".into()),
            ..TaskSettings::new(
                "Weekly report",
                "demo:report",
                Timing::at([time("08:30"), time("17:00")]).on([Weekday::Monday, Weekday::Friday]),
            )
        }
    );

    let fields = with(&[
        ("arguments[values][dry_run]", "on"),
        ("timing[every]", "cron"),
        ("timing[cron]", "0 9 * * 1"),
    ]);
    let fields: Vec<_> = fields.into_iter().filter(|(name, _)| *name != "enabled").collect();
    app.post(NEW).form(fields).await.assert_session_has(
        "fobwatch_done",
        "Saved. “Weekly report” is off, so it doesn't start on its schedule.",
    );
    let task = Task::query().filter(Task::enabled.eq(false)).sole().await?;
    assert_eq!(
        task.arguments()?,
        Arguments::new().with("recipient", "Ada").flag("dry_run")
    );
    assert_eq!(task.timing()?, Timing::cron("0 9 * * 1"));

    Ok(())
}

async fn marks_each_mistake(app: Application) -> laravel::Result<()> {
    let fields = with(&[
        ("description", ""),
        ("arguments[values][recipient]", ""),
        ("arguments[values][days]", "many"),
        ("arguments[values][api_token]", "t0ps3cret"),
        ("timing[times]", "9 am"),
        ("timezone", "Europe/Atlantis"),
        ("keep_runs", "all"),
        ("email", "ada"),
        ("slack_webhook", "http://example.com/hidden"),
    ]);
    let page = app.post(NEW).form(fields).await;
    page.assert_unprocessable()
        .assert_view_is("fobwatch::tasks.edit")
        .assert_see("Nothing has been saved.")
        // What somebody typed is still there, wrong or not.
        .assert_view_has("form.timing.times", "9 am")
        .assert_view_has("form.keep_runs", "all")
        .assert_view_has("form.email", "ada")
        .assert_view_has("fields.1.text", "many")
        .assert_see_html("Europe/Atlantis")
        // But not what nobody may read.
        .assert_see("Enter it again.")
        .assert_dont_see("t0ps3cret")
        .assert_dont_see("example.com/hidden");
    let problems = page.view_data("problems").unwrap();
    let fields: Vec<&String> = problems.as_object().unwrap().keys().collect();
    assert_eq!(
        fields,
        [
            "arguments.days",
            "arguments.recipient",
            "description",
            "email",
            "keep_runs",
            "slack_webhook",
            "timezone",
            "timing.times",
        ]
    );
    assert_eq!(Task::query().count().await?, 0);

    // A form that something else than the page has sent.
    app.post(NEW).await.assert_unprocessable();
    app.post(NEW)
        .form(with(&[("command", "migrate")]))
        .await
        .assert_unprocessable();
    app.post(NEW)
        .form(with(&[("timing[days]", "month")]))
        .await
        .assert_unprocessable();
    app.post(NEW)
        .form(with(&[("notify_on", "never")]))
        .await
        .assert_unprocessable();
    assert_eq!(Task::query().count().await?, 0);

    Ok(())
}

async fn never_shows_a_secret(app: Application) -> laravel::Result<()> {
    let task = saved().await?;
    app.get(format!("/fobwatch/tasks/{}/edit", task.id))
        .await
        .assert_ok()
        .assert_see("A value is saved. Leave this blank to keep it.")
        .assert_see("Remove the saved value")
        .assert_dont_see("t0ps3cret")
        .assert_dont_see("services/hidden");

    Ok(())
}

async fn keeps_replaces_and_removes_a_secret(app: Application) -> laravel::Result<()> {
    let task = saved().await?;
    let address = format!("/fobwatch/tasks/{}/edit", task.id);
    let secrets = async || -> laravel::Result<_> {
        let settings = Task::find(task.id).await?.unwrap().settings()?;
        let token = settings.arguments.get("api_token").map(<[String]>::to_vec);
        Ok((token, settings.slack_webhook))
    };

    app.post(&address)
        .form(filled_in())
        .await
        .assert_redirect_to(format!("/fobwatch/tasks/{}", task.id));
    assert_eq!(
        secrets().await?,
        (
            Some(vec!["t0ps3cret".into()]),
            Some("https://hooks.slack.com/services/hidden".into())
        )
    );

    let fields = with(&[
        ("arguments[values][api_token]", "an0ther"),
        // What is typed wins.
        ("arguments[remove][api_token]", "on"),
        ("slack_webhook", "https://hooks.slack.com/services/new"),
    ]);
    app.post(&address).form(fields).await.assert_redirect();
    assert_eq!(
        secrets().await?,
        (
            Some(vec!["an0ther".into()]),
            Some("https://hooks.slack.com/services/new".into())
        )
    );

    let fields = with(&[("arguments[remove][api_token]", "on"), ("remove_slack_webhook", "on")]);
    app.post(&address).form(fields).await.assert_redirect();
    assert_eq!(secrets().await?, (None, None));

    Ok(())
}

/// Saves a task for `demo:backup`, and returns the address of its form.
async fn backup(arguments: Arguments) -> laravel::Result<(i64, String)> {
    let settings = TaskSettings {
        arguments,
        ..TaskSettings::new("Backup", "demo:backup", Timing::at([time("08:30")]))
    };
    let id = tasks::create(settings, "test").await?.id;

    Ok((id, format!("/fobwatch/tasks/{id}/edit")))
}

/// What a browser sends for such a task.
fn backup_form(changes: &[(&'static str, &'static str)]) -> Vec<(&'static str, &'static str)> {
    let mut fields = with(&[
        ("command", "demo:backup"),
        ("arguments[values][prefix]", ""),
        ("arguments[values][login_token]", ""),
        ("arguments[values][note]", ""),
    ]);
    fields.extend(changes);

    fields
}

async fn keeps_a_secret_that_an_option_can_do_without(app: Application) -> laravel::Result<()> {
    let (id, address) = backup(Arguments::new().with("login_token", "t0ps3cret")).await?;
    let token = async || -> laravel::Result<_> {
        let arguments = Task::find_or_fail(id).await?.arguments()?;
        Ok(arguments.get("login_token").map(<[String]>::to_vec))
    };
    let given = ("arguments[given][login_token]", "on");
    app.get(&address)
        .await
        .assert_view_has("fields.1.given", true)
        .assert_see("A value is saved. Leave this blank to keep it.");
    app.post(&address).form(backup_form(&[given])).await.assert_redirect();
    assert_eq!(token().await?, Some(vec!["t0ps3cret".into()]));

    // With a mistake somewhere else, the page still knows what was ticked.
    let remove = ("arguments[remove][login_token]", "on");
    app.post(&address)
        .form(backup_form(&[given, remove, ("keep_runs", "all")]))
        .await
        .assert_unprocessable()
        .assert_view_has("fields.1.remove", true)
        .assert_dont_see("Enter it again.");
    app.post(&address)
        .form(backup_form(&[given, remove]))
        .await
        .assert_redirect();
    assert_eq!(token().await?, Some(Vec::new()));
    app.post(&address).form(backup_form(&[])).await.assert_redirect();
    assert_eq!(token().await?, None);

    Ok(())
}

/// Saves a task for `demo:convert`, sends its form, and returns what is saved then.
async fn convert(
    app: &Application,
    saved: Arguments,
    sent: &[(&'static str, &'static str)],
) -> laravel::Result<Arguments> {
    let settings = TaskSettings {
        arguments: saved,
        ..TaskSettings::new("Convert", "demo:convert", Timing::at([time("08:30")]))
    };
    let id = tasks::create(settings, "test").await?.id;
    let mut fields = with(&[("command", "demo:convert")]);
    fields.extend(sent);
    app.post(format!("/fobwatch/tasks/{id}/edit"))
        .form(fields)
        .await
        .assert_redirect();

    Task::find_or_fail(id).await?.arguments()
}

async fn replaces_choices_that_are_secret(app: Application) -> laravel::Result<()> {
    let csv = Arguments::new().with("key_types", "csv");
    let ticked = ("arguments[values][key_types][]", "excel");
    let remove = ("arguments[remove][key_types]", "on");
    for (sent, left) in [
        (&[][..], csv.clone()),
        (&[ticked], Arguments::new().with("key_types", "excel")),
        (&[ticked, remove], Arguments::new().with("key_types", "excel")),
        (&[remove], Arguments::new()),
    ] {
        assert_eq!(convert(&app, csv.clone(), sent).await?, left, "{sent:?}");
    }

    Ok(())
}

async fn keeps_choices_that_an_option_can_do_without(app: Application) -> laravel::Result<()> {
    app.get(format!("{NEW}?command=demo:convert"))
        .await
        .assert_see_html(r#"name="arguments[given][token_types]"> Use this option"#)
        .assert_see_html(r#"name="arguments[given][pack]"> Use this option"#);
    let given = ("arguments[given][pack]", "on");
    let secret = ("arguments[given][token_types]", "on");
    let pack = Arguments::new().flag("pack");
    let tokens = Arguments::new().with("token_types", "csv");
    assert_eq!(convert(&app, pack.clone(), &[given]).await?, pack);
    assert_eq!(convert(&app, pack, &[]).await?, Arguments::new());
    assert_eq!(convert(&app, tokens.clone(), &[secret]).await?, tokens);

    Ok(())
}

async fn keeps_choices_of_white_space(app: Application) -> laravel::Result<()> {
    // The framework would cut a tab off.
    app.get(format!("{NEW}?command=demo:convert"))
        .await
        .assert_view_has("fields.3.choices.0.sent", ",")
        .assert_view_has("fields.3.choices.1.sent", r#""\t""#)
        .assert_view_has("fields.3.choices.2.sent", r#""""#)
        // The label shows it too.
        .assert_see_html(r#"<option value="&quot;\t&quot;">&quot;\t&quot;</option>"#);
    for (sent, value) in [(",", ","), (r#""\t""#, "\t"), (r#""""#, "")] {
        let one = ("arguments[values][separator]", sent);
        let several = ("arguments[values][others][]", sent);
        let left = Arguments::new().with("separator", value).with("others", value);
        assert_eq!(convert(&app, left.clone(), &[one, several]).await?, left, "{value:?}");
        assert_eq!(
            convert(&app, Arguments::new(), &[one, several]).await?,
            left,
            "{value:?}"
        );
    }

    Ok(())
}

async fn offers_an_empty_text_again_after_a_mistake(app: Application) -> laravel::Result<()> {
    let empty = Arguments::new().with("note", "");
    let (id, address) = backup(empty.clone()).await?;
    app.get(&address).await.assert_view_has("fields.2.empty", true);
    let mut fields = backup_form(&[("description", "")]);
    fields.retain(|(name, _)| *name != "arguments[values][note]");
    fields.push(("arguments[values][note]", "new"));
    app.post(&address)
        .form(fields)
        .await
        .assert_unprocessable()
        .assert_view_has("fields.2.empty", false);
    app.post(&address)
        .form(backup_form(&[("arguments[empty][note]", "on")]))
        .await
        .assert_redirect();
    assert_eq!(Task::find_or_fail(id).await?.arguments()?, empty);

    Ok(())
}

async fn keeps_a_text_that_is_empty(app: Application) -> laravel::Result<()> {
    let arguments = Arguments::new().with("prefix", "").with("note", "one\ntwo");
    let (id, address) = backup(arguments.clone()).await?;
    app.get(&address)
        .await
        .assert_view_has("fields.0.empty", true)
        .assert_view_has("fields.2.empty", None::<bool>);
    let note = ("arguments[values][note]", "one\r\ntwo");
    app.post(&address)
        .form(backup_form(&[("arguments[empty][prefix]", "on"), note]))
        .await
        .assert_redirect();
    assert_eq!(Task::find_or_fail(id).await?.arguments()?, arguments);

    // Without the tick, the command uses its own value.
    app.post(&address).form(backup_form(&[])).await.assert_redirect();
    assert_eq!(Task::find_or_fail(id).await?.arguments()?, Arguments::new());

    Ok(())
}

/// Saves a task for `demo:export`, and returns its number and the address of its form.
async fn export(arguments: Arguments) -> laravel::Result<(i64, String)> {
    let settings = TaskSettings {
        arguments,
        ..TaskSettings::new("Export", "demo:export", Timing::at([time("08:30")]))
    };
    let id = tasks::create(settings, "test").await?.id;

    Ok((id, format!("/fobwatch/tasks/{id}/edit")))
}

async fn keeps_values_that_it_does_not_offer(app: Application) -> laravel::Result<()> {
    // An older name, a hidden value, and one in capital letters.
    for (format, also) in [("xlsx", "xml"), ("xml", "xlsx"), ("CSV", "excel")] {
        let arguments = Arguments::new()
            .with("format", format)
            .with("also", "csv")
            .with("also", also);
        let (id, address) = export(arguments.clone()).await?;
        app.get(&address)
            .await
            .assert_see_html(&format!(r#"<option value="{format}" selected>{format}</option>"#))
            .assert_see_html(&format!(r#"value="{also}" checked"#));

        let fields = with(&[
            ("command", "demo:export"),
            ("arguments[values][format]", format),
            ("arguments[values][also][]", "csv"),
            ("arguments[values][line]", ""),
        ]);
        let ticked = [fields, vec![("arguments[values][also][]", also)]].concat();
        app.post(&address).form(ticked).await.assert_redirect();
        assert_eq!(Task::find_or_fail(id).await?.arguments()?, arguments, "{format}");
    }
    // A new task only gets the choices that the command offers.
    app.get(format!("{NEW}?command=demo:export"))
        .await
        .assert_view_has("fields.0.choices.1.value", "excel")
        .assert_view_missing("fields.0.choices.2");

    Ok(())
}

/// What the form of a task for `demo:export` sends back.
fn export_form(changes: &[(&'static str, &'static str)]) -> Vec<(&'static str, &'static str)> {
    let mut fields = with(&[
        ("command", "demo:export"),
        ("arguments[values][format]", ""),
        ("arguments[values][line]", ""),
        ("arguments[values][verbose]", ""),
    ]);
    fields.retain(|(name, _)| changes.iter().all(|(changed, _)| name != changed));
    fields.extend(changes);

    fields
}

async fn offers_a_saved_value_again_after_a_mistake(app: Application) -> laravel::Result<()> {
    let (_, address) = export(Arguments::new().with("format", "xml").with("also", "xml")).await?;
    app.post(&address)
        .form(export_form(&[
            ("arguments[values][format]", "csv"),
            ("description", ""),
        ]))
        .await
        .assert_unprocessable()
        .assert_see_html(r#"<option value="csv" selected>"#)
        .assert_see_html(r#"<option value="xml">xml</option>"#)
        .assert_see_html(r#"value="xml"> xml"#);

    Ok(())
}

async fn keeps_the_order_of_ticked_choices(app: Application) -> laravel::Result<()> {
    let also = |values: &[&str]| {
        values
            .iter()
            .fold(Arguments::new(), |all, value| all.with("also", value))
    };
    // A browser sends the ticks in the order of the page.
    for (saved, ticked, left) in [
        (&["excel", "csv"][..], &["csv", "excel"][..], &["excel", "csv"][..]),
        (&["csv", "csv"], &["csv"], &["csv", "csv"]),
        (&["xml", "excel", "csv"], &["csv", "xml"], &["xml", "csv"]),
        (&["excel"], &["csv", "excel"], &["excel", "csv"]),
    ] {
        let (id, address) = export(also(saved)).await?;
        let ticks: Vec<_> = ticked
            .iter()
            .map(|value| ("arguments[values][also][]", *value))
            .collect();
        app.post(&address).form(export_form(&ticks)).await.assert_redirect();
        assert_eq!(Task::find_or_fail(id).await?.arguments()?, also(left), "{saved:?}");
    }

    Ok(())
}

async fn keeps_a_list_that_lines_cannot_show(app: Application) -> laravel::Result<()> {
    let line = |values: &[&str]| {
        values
            .iter()
            .fold(Arguments::new(), |all, value| all.with("line", value))
    };
    // What is saved, whether the form asks about its ends, what comes back, and what is saved then with and without that
    // tick.
    for (saved, asks, sent, ticked, unticked) in [
        (
            &["a", "", "b\nc", "  d"][..],
            false,
            "a\r\n\r\nb\r\nc\r\n  d",
            &["a", "", "b\nc", "  d"][..],
            None,
        ),
        (&["a", "", "b"], false, "a\r\nb", &["a", "b"], None),
        (&["a", "  b"], false, "a\r\nb", &["a", "b"], None),
        (&["a\r\nb", "c"], false, "a\r\nb\r\nc", &["a\r\nb", "c"], None),
        (&["", "a"], true, "\r\na", &["", "a"], Some(&["a"][..])),
        (&["", "a"], true, "b", &["b"], Some(&["b"])),
        (&["a", " "], true, "a\r\n ", &["a", " "], Some(&["a"])),
        (&[""], true, "", &[""], Some(&[])),
        (&["", ""], true, "\r\n", &["", ""], Some(&[])),
    ] {
        for (tick, left) in [(true, Some(ticked)), (false, unticked)] {
            let Some(left) = left else { continue };
            let (id, address) = export(line(saved)).await?;
            app.get(&address)
                .await
                .assert_view_has("fields.2.exact", asks.then_some(true));
            let mut fields = export_form(&[("arguments[values][line]", sent)]);
            if tick && asks {
                fields.push(("arguments[exact][line]", "on"));
            }
            app.post(&address).form(fields).await.assert_redirect();
            let case = format!("{saved:?}, {sent:?}, {tick}");
            assert_eq!(Task::find_or_fail(id).await?.arguments()?, line(left), "{case}");
        }
    }

    // Browsers leave out the line break after the start of the field.
    let (_, address) = export(line(&["", "a"])).await?;
    app.get(&address).await.assert_see_html(">\n\na</textarea>");
    // The tick is still there after a mistake, as somebody left it.
    app.post(&address)
        .form(export_form(&[("arguments[values][line]", "a"), ("description", "")]))
        .await
        .assert_unprocessable()
        .assert_view_has("fields.2.exact", false);

    Ok(())
}

async fn keeps_the_spaces_around_a_text(app: Application) -> laravel::Result<()> {
    let prefix = |value: &str| Arguments::new().with("prefix", value);
    for (saved, sent, unticked) in [
        ("\t", "\t", Arguments::new()),
        ("  a ", "  a ", prefix("a")),
        ("a\n", "a\r\n", prefix("a")),
    ] {
        for (tick, left) in [(true, prefix(saved)), (false, unticked)] {
            let (id, address) = backup(prefix(saved)).await?;
            app.get(&address).await.assert_view_has("fields.0.exact", true);
            let mut fields = backup_form(&[("arguments[values][prefix]", sent)]);
            if tick {
                fields.push(("arguments[exact][prefix]", "on"));
            }
            app.post(&address).form(fields).await.assert_redirect();
            assert_eq!(Task::find_or_fail(id).await?.arguments()?, left, "{saved:?}, {tick}");
        }
    }

    // What somebody types or ticks beside it wins.
    let (id, address) = backup(prefix("\t")).await?;
    let exact = ("arguments[exact][prefix]", "on");
    app.post(&address)
        .form(backup_form(&[exact, ("arguments[empty][prefix]", "on")]))
        .await
        .assert_redirect();
    assert_eq!(Task::find_or_fail(id).await?.arguments()?, prefix(""));
    let (id, address) = backup(prefix("\t")).await?;
    let mut fields = backup_form(&[exact]);
    fields.retain(|(name, _)| *name != "arguments[values][prefix]");
    fields.push(("arguments[values][prefix]", ";"));
    app.post(&address).form(fields).await.assert_redirect();
    assert_eq!(Task::find_or_fail(id).await?.arguments()?, prefix(";"));

    Ok(())
}

async fn shows_a_flag_that_can_be_repeated(app: Application) -> laravel::Result<()> {
    let (id, address) = export(Arguments::new().flag("verbose")).await?;
    app.get(&address).await.assert_view_has("fields.3.text", "1");
    app.post(&address)
        .form(export_form(&[("arguments[values][verbose]", "1")]))
        .await
        .assert_redirect();
    assert_eq!(
        Task::find_or_fail(id).await?.arguments()?,
        Arguments::new().with("verbose", 1)
    );

    Ok(())
}

async fn says_when_somebody_else_was_quicker(app: Application) -> laravel::Result<()> {
    let task = saved().await?;
    let address = format!("/fobwatch/tasks/{}/edit", task.id);
    let seen = |page: &laravel::testing::TestResponse| -> &'static str {
        page.view_data("seen").unwrap().as_str().unwrap().to_owned().leak()
    };
    let mine = seen(&app.get(&address).await);
    tasks::disable(task.id, "Grace").await?;

    // A mistake in the form doesn't hide it.
    let page = app
        .post(&address)
        .form(with(&[("seen", mine), ("keep_runs", "all")]))
        .await;
    page.assert_unprocessable();
    assert_eq!(seen(&page), mine);
    let page = app.post(&address).form(with(&[("seen", mine)])).await;
    page.assert_unprocessable()
        .assert_see("Somebody else has changed this task")
        .assert_view_has("form.email", "ada@example.com");
    assert!(!Task::find_or_fail(task.id).await?.enabled);

    // Now they know.
    let form = with(&[("seen", seen(&page))]);
    app.post(&address).form(form).await.assert_redirect();
    let task = Task::find_or_fail(task.id).await?;
    assert_eq!((task.enabled, task.email.as_deref()), (true, Some("ada@example.com")));

    Ok(())
}

async fn shows_what_is_saved(app: Application) -> laravel::Result<()> {
    let task = saved().await?;
    app.get(format!("/fobwatch/tasks/{}/edit", task.id))
        .await
        .assert_ok()
        .assert_view_has("form.description", "Weekly report")
        .assert_view_has("form.timezone", "Europe/London")
        .assert_view_has("form.timing.every", "day")
        .assert_view_has("form.timing.times", "08:30")
        .assert_view_has("form.timing.days", "week")
        .assert_view_has("form.timing.weekdays.0", "monday")
        .assert_view_has("form.prevent_overlap", true)
        .assert_view_has("form.keep_days", "30")
        .assert_view_has("fields.0.text", "Ada")
        .assert_view_has("fields.1.text", "3");
    app.get("/fobwatch/tasks/999/edit").await.assert_not_found();

    Ok(())
}

async fn changes_a_task(app: Application) -> laravel::Result<()> {
    let task = saved().await?;
    let address = format!("/fobwatch/tasks/{}/edit", task.id);
    app.post(&address)
        .form(with(&[("description", "")]))
        .await
        .assert_unprocessable()
        .assert_view_has("form.email", "ada@example.com");
    assert_eq!(Task::find(task.id).await?.unwrap().description, "Weekly report");

    app.post(&address)
        .form(with(&[("description", "Daily report"), ("timing[days]", "all")]))
        .await
        .assert_redirect_to(format!("/fobwatch/tasks/{}", task.id));
    let task = Task::query().sole().await?;
    assert_eq!(task.description, "Daily report");
    assert_eq!(task.timing()?, Timing::at([time("08:30"), time("17:00")]));
    assert!(!task.prevent_overlap);
    assert_eq!(task.updated_by_name.as_deref(), Some("Grace"));

    app.post("/fobwatch/tasks/999/edit")
        .form(filled_in())
        .await
        .assert_not_found();

    Ok(())
}

async fn gives_a_task_another_command(app: Application) -> laravel::Result<()> {
    let task = saved().await?;
    let address = format!("/fobwatch/tasks/{}/edit", task.id);
    app.get(format!("/fobwatch/tasks/{}/command", task.id))
        .await
        .assert_ok()
        .assert_see_html(&format!("{address}?command=demo%3Aexit"));
    app.get(format!("{address}?command=demo:exit"))
        .await
        .assert_ok()
        .assert_view_has("command.name", "demo:exit")
        .assert_view_has("fields.0.name", "code")
        .assert_view_has("form.description", "Weekly report");

    app.post(&address)
        .form(with(&[("command", "demo:exit"), ("arguments[values][code]", "3")]))
        .await
        .assert_redirect();
    let task = Task::query().sole().await?;
    assert_eq!(task.command, "demo:exit");
    // The secret of the other command is gone.
    assert_eq!(task.arguments()?, Arguments::new().with("code", 3));

    Ok(())
}

async fn repairs_what_cannot_be_read(app: Application) -> laravel::Result<()> {
    let task = saved().await?;
    let id = task.id;
    let address = format!("/fobwatch/tasks/{id}/edit");
    db::query!(
        "UPDATE fobwatch_tasks SET arguments = 'broken', slack_webhook = 'broken', timing = '{{}}' WHERE id = {id}"
    )
    .statement()
    .await?;

    app.get(&address)
        .await
        .assert_ok()
        .assert_see("The saved arguments can't be read")
        .assert_see("The saved Slack webhook URL can't be read")
        .assert_see("The saved schedule can't be read")
        .assert_view_has("form.timing.times", "");
    app.post(&address)
        .form(filled_in())
        .await
        .assert_redirect_to(format!("/fobwatch/tasks/{}", task.id));
    let settings = Task::query().sole().await?.settings()?;
    assert_eq!(settings.arguments, Arguments::new().with("recipient", "Ada"));
    assert_eq!(settings.slack_webhook, None);

    Ok(())
}

async fn keeps_a_task_whose_command_is_gone(app: Application) -> laravel::Result<()> {
    let id = saved().await?.id;
    db::query!("UPDATE fobwatch_tasks SET command = 'demo:gone' WHERE id = {id}")
        .statement()
        .await?;
    app.get(format!("/fobwatch/tasks/{id}/edit"))
        .await
        .assert_ok()
        .assert_view_has("command.name", "demo:gone")
        .assert_see("Choose another command")
        .assert_dont_see("t0ps3cret");

    Ok(())
}

async fn shows_the_next_runs_while_filling_in(app: Application) -> laravel::Result<()> {
    app.travel_to(now());
    let address = "/fobwatch/tasks/preview";
    let page = app.post(address).form(filled_in()).await;
    page.assert_ok()
        .assert_view_has("runs.0", "10 Jul 2026, 08:30")
        .assert_view_has("runs.1", "10 Jul 2026, 17:00")
        .assert_view_has("runs.2", "13 Jul 2026, 08:30")
        .assert_see("Europe/London");
    assert_eq!(page.view_data("runs").unwrap().as_array().unwrap().len(), 5);

    app.post(address)
        .form(with(&[("timing[times]", "")]))
        .await
        .assert_ok()
        .assert_see("Give at least one time.");
    app.post(address)
        .form(with(&[("timezone", "Europe/Atlantis")]))
        .await
        .assert_ok()
        .assert_see("Europe/Atlantis");

    Ok(())
}

async fn says_that_messages_only_reach_the_log(app: Application) -> laravel::Result<()> {
    app.get(format!("{NEW}?command=demo:clear"))
        .await
        .assert_view_has("only_logged.phone", true)
        .assert_see("only writes text messages to its log");

    Ok(())
}

async fn asks_before_it_deletes(app: Application) -> laravel::Result<()> {
    let task = saved().await?;
    let page = format!("/fobwatch/tasks/{}/delete", task.id);
    let address = format!("/fobwatch/tasks/{}", task.id);
    app.get(&page).await.assert_ok().assert_see("It has never run.");
    for minute in 0..2 {
        create!(Run {
            task_id: task.id,
            kind: RunKind::Manual,
            command: &task.command,
            command_line: &task.command,
            due_at: now() + laravel::time::SignedDuration::from_mins(minute),
            status: RunStatus::Succeeded,
            finished_at: now(),
        })
        .await?;
    }
    app.get(&page)
        .await
        .assert_ok()
        .assert_see("Delete “Weekly report”?")
        .assert_see("2 runs with their output");
    assert_eq!(Task::query().count().await?, 1);

    app.delete(&address)
        .await
        .assert_redirect_to("/fobwatch")
        .assert_session_has("fobwatch_done", "“Weekly report” and its history are deleted.");
    assert_eq!((Task::query().count().await?, Run::query().count().await?), (0, 0));
    app.delete(&address).await.assert_not_found();

    Ok(())
}

/// The other fields show their messages the same way. A tick has no rule of its own, so only a listener refuses one.
#[tokio::test]
async fn shows_what_a_listener_says_about_a_tick() -> laravel::Result<()> {
    let app = support::configure(support::sqlite())
        .with_events(|events, _| {
            events.listen(async |event: Event<TaskSaving>| {
                if !event.enabled {
                    invalid!(enabled => "The report has to stay on.");
                }
                Ok(())
            });
        })
        .create();
    app.command("migrate").await.assert_successful();

    app.scope(async || {
        let mut fields = filled_in();
        fields.retain(|(name, _)| *name != "enabled");
        app.post(NEW)
            .form(fields)
            .await
            .assert_unprocessable()
            .assert_see_html(r#"aria-describedby="enabled-help enabled-problem""#)
            .assert_see_html(r#"<p class="problem" id="enabled-problem">The report has to stay on.</p>"#);
        assert_eq!(Task::query().count().await?, 0);

        Ok(())
    })
    .await
}
