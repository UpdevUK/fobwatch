//! Saving a form that nobody has changed changes nothing, whatever the arguments of the task are.
#![allow(clippy::unwrap_used, reason = "a failed unwrap fails the test")]
#![cfg(feature = "database-sqlite")]

mod support;

use fobwatch::models::Task;
use fobwatch::{Arguments, TaskSettings, Timing, tasks};
use laravel::Application;
use laravel::testing::MakesHttpRequests;

const TEXTS: [&str; 20] = [
    "",
    "a",
    " a",
    "a ",
    " ",
    "\t",
    "\n",
    "\u{a0}a",
    "a  b",
    "a\nb",
    "a\n\n b\n",
    "\na",
    "a\r\nb",
    "a\rb",
    "\r",
    r#""a""#,
    r#""\t""#,
    r"\t",
    "<b>&amp;'/</b>",
    "</textarea>é",
];

/// What a browser sends for the form of a task, if nobody touches it.
fn sent_by_a_browser(page: &str) -> Vec<(String, String)> {
    // Browsers know only one kind of line break in a page, and send another one.
    let page = page.replace("\r\n", "\n").replace('\r', "\n");
    let form = page
        .split("<form")
        .skip(1)
        .find(|form| form.contains(r#"name="description""#))
        .unwrap();
    let form = &form[..form.find("</form>").unwrap()];
    let mut fields = Vec::new();
    let mut is_first_option = false;
    for (at, _) in form.match_indices('<') {
        let rest = &form[at + 1..];
        let end = end_of_tag(rest);
        let (tag, after) = (&rest[..end], &rest[end + 1..]);
        let value = attribute(tag, "value");
        match tag.split([' ', '\n']).next().unwrap() {
            "input" => {
                let Some(name) = attribute(tag, "name") else { continue };
                let is_tick = matches!(attribute(tag, "type").as_deref(), Some("checkbox" | "radio"));
                if is_tick && !has(tag, "checked") {
                    continue;
                }
                let value = value.unwrap_or_else(|| if is_tick { "on".into() } else { String::new() });
                fields.push((name, value.replace('\n', "")));
            }
            "select" => {
                fields.push((attribute(tag, "name").unwrap(), String::new()));
                is_first_option = true;
            }
            // Without a selected one, the first one counts.
            "option" if is_first_option || has(tag, "selected") => {
                let text = || decoded(after.split('<').next().unwrap().trim());
                fields.last_mut().unwrap().1 = value.unwrap_or_else(text);
                is_first_option = false;
            }
            "textarea" => {
                let text = &after[..after.find("</textarea>").unwrap()];
                // The first line break after the tag isn't part of the text.
                let text = decoded(text.strip_prefix('\n').unwrap_or(text));
                fields.push((attribute(tag, "name").unwrap(), text));
            }
            _ => {}
        }
    }
    for (_, value) in &mut fields {
        *value = value.replace('\n', "\r\n");
    }

    fields
}

/// Where a tag ends. An attribute can contain the character that ends it.
fn end_of_tag(text: &str) -> usize {
    let mut quoted = false;

    text.find(|c| {
        quoted ^= c == '"';
        c == '>' && !quoted
    })
    .unwrap()
}

fn attribute(tag: &str, name: &str) -> Option<String> {
    let start = tag
        .find(&format!("{name}=\""))
        .filter(|start| tag[..*start].ends_with(char::is_whitespace))?;
    let value = &tag[start + name.len() + 2..];

    Some(decoded(&value[..value.find('"').unwrap()]))
}

/// Whether a tag has an attribute without a value.
fn has(tag: &str, name: &str) -> bool {
    let outside: String = tag.split('"').step_by(2).collect::<Vec<_>>().join(" ");

    outside.split_whitespace().any(|word| word == name)
}

fn decoded(text: &str) -> String {
    let escapes = [
        ("&lt;", "<"),
        ("&gt;", ">"),
        ("&quot;", "\""),
        ("&#039;", "'"),
        ("&amp;", "&"),
    ];

    escapes
        .iter()
        .fold(text.to_owned(), |text, (from, to)| text.replace(from, to))
}

fn cases() -> Vec<(&'static str, Arguments)> {
    let report = || Arguments::new().with("recipient", "Ada");
    let mut cases = vec![
        ("demo:report", report().with("days", 3).flag("dry_run")),
        ("demo:backup", Arguments::new().flag("login_token")),
        ("demo:convert", Arguments::new().flag("pack").flag("token_types")),
        ("demo:export", Arguments::new().with("verbose", 2)),
    ];
    for one in TEXTS {
        cases.extend([
            ("demo:report", Arguments::new().with("recipient", one)),
            ("demo:report", report().with("api_token", one)),
            ("demo:backup", Arguments::new().with("prefix", one)),
            ("demo:backup", Arguments::new().with("note", one)),
            ("demo:backup", Arguments::new().with("login_token", one)),
            ("demo:export", Arguments::new().with("line", one)),
        ]);
    }
    let texts = ["", "a", " a", "\t", "a\nb", "a\r\nb", "\"a\""];
    for (one, other) in texts.iter().flat_map(|one| texts.map(|other| (one, other))) {
        cases.push(("demo:export", Arguments::new().with("line", one).with("line", other)));
    }
    for format in ["csv", "excel", "xlsx", "xml", "EXCEL"] {
        cases.push(("demo:export", Arguments::new().with("format", format)));
    }
    for one in ["csv", "excel", "xlsx", "xml"] {
        for other in ["csv", "excel", "xlsx", "xml"] {
            for name in ["also", "key_types", "token_types", "pack"] {
                let command = if name == "also" { "demo:export" } else { "demo:convert" };
                cases.push((command, Arguments::new().with(name, one).with(name, other)));
            }
        }
    }
    for one in [",", "\t", ""] {
        cases.push(("demo:convert", Arguments::new().with("separator", one)));
        for other in [",", "\t", ""] {
            cases.push((
                "demo:convert",
                Arguments::new().with("others", one).with("others", other),
            ));
        }
    }

    cases
}

fn description(fields: &mut [(String, String)]) -> &mut String {
    &mut fields.iter_mut().find(|(name, _)| name == "description").unwrap().1
}

#[tokio::test]
async fn an_unchanged_form_changes_nothing() -> laravel::Result<()> {
    support::run(support::sqlite(), async |app: Application| {
        let (mut tried, mut wrong) = (0, Vec::new());
        for (command, arguments) in cases() {
            let settings = TaskSettings {
                arguments,
                ..TaskSettings::new("Task", command, Timing::every_minutes(5))
            };
            // Not every command takes every text.
            let Ok(task) = tasks::create(settings, "test").await else {
                continue;
            };
            tried += 1;
            let before = Task::find_or_fail(task.id).await?.arguments()?;
            let address = format!("/fobwatch/tasks/{}/edit", task.id);

            for mistake_first in [false, true] {
                let mut fields = sent_by_a_browser(&app.get(&address).await.assert_ok().text());
                if mistake_first {
                    *description(&mut fields) = String::new();
                    let page = app.post(&address).form(fields).await.assert_unprocessable().text();
                    fields = sent_by_a_browser(&page);
                    *description(&mut fields) = "Task".into();
                }
                assert_eq!(description(&mut fields), "Task");
                app.post(&address).form(fields).await.assert_redirect();
                let after = Task::find_or_fail(task.id).await?.arguments()?;
                if after != before {
                    let mistake = if mistake_first { " after a mistake" } else { "" };
                    let [from, to] = [&before, &after].map(|arguments| serde_json::to_string(arguments).unwrap());
                    wrong.push(format!("{command}{mistake}: {from} became {to}"));
                    break;
                }
            }
        }
        assert!(wrong.is_empty(), "{} of {tried}\n{}", wrong.len(), wrong.join("\n"));
        assert!(tried > 200, "only {tried}");

        Ok(())
    })
    .await
}
