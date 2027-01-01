//! Who may open the pages, and which name goes with what they do.
#![allow(clippy::unwrap_used, reason = "a failed unwrap fails the test")]

mod support;

use fobwatch::models::Task;
use fobwatch::{Fobwatch, FobwatchConfig, TaskSettings, Timing, tasks};
use laravel::Application;
use laravel::auth::{Authenticatable, UserProvider, policy};
use laravel::foundation::ApplicationBuilder;
use laravel::hash::PasswordHash;
use laravel::http::{Next, Request, Response, StatusCode, middleware};
use laravel::testing::prelude::*;

/// Every address of the pages, with the way to call it.
const PAGES: [(&str, &str); 29] = [
    ("GET", "/fobwatch"),
    ("GET", "/fobwatch/tasks/new"),
    ("GET", "/fobwatch/tasks/new?command=demo:clear"),
    ("POST", "/fobwatch/tasks/new"),
    ("POST", "/fobwatch/tasks/preview"),
    ("GET", "/fobwatch/tasks/1"),
    ("GET", "/fobwatch/tasks/1/edit"),
    ("POST", "/fobwatch/tasks/1/edit"),
    ("GET", "/fobwatch/tasks/1/command"),
    ("GET", "/fobwatch/tasks/1/delete"),
    ("DELETE", "/fobwatch/tasks/1"),
    ("POST", "/fobwatch/tasks/1/run"),
    ("POST", "/fobwatch/tasks/1/enable"),
    ("POST", "/fobwatch/tasks/1/disable"),
    ("GET", "/fobwatch/runs"),
    ("GET", "/fobwatch/runs/new"),
    ("GET", "/fobwatch/runs/new?command=demo:clear"),
    ("POST", "/fobwatch/runs/new"),
    ("GET", "/fobwatch/runs/1"),
    ("POST", "/fobwatch/runs/1/stop"),
    ("GET", "/fobwatch/export"),
    ("GET", "/fobwatch/import"),
    ("POST", "/fobwatch/import"),
    ("GET", "/fobwatch/upcoming"),
    ("GET", "/fobwatch/scheduler"),
    ("GET", "/fobwatch/pause"),
    ("POST", "/fobwatch/pause"),
    ("DELETE", "/fobwatch/pause"),
    ("POST", "/fobwatch/theme"),
];

#[derive(Clone)]
struct Staff {
    id: i64,
    admin: bool,
}

impl Authenticatable for Staff {
    type Id = i64;

    fn auth_id(&self) -> i64 {
        self.id
    }

    fn auth_password(&self) -> Option<&PasswordHash> {
        None
    }

    fn remember_token(&self) -> Option<&str> {
        None
    }
}

struct People;

impl UserProvider for People {
    type User = Staff;

    async fn find(&self, _: &i64) -> laravel::Result<Option<Staff>> {
        Ok(None)
    }

    async fn find_for_login(&self, _: &str) -> laravel::Result<Option<Staff>> {
        Ok(None)
    }

    async fn update_password(&self, _: &Staff, _: &PasswordHash) -> laravel::Result<()> {
        Ok(())
    }

    async fn update_remember_token(&self, _: &Staff, _: &str) -> laravel::Result<()> {
        Ok(())
    }
}

struct SchedulePolicy;

#[policy]
impl SchedulePolicy {
    fn manage(user: &Staff) -> bool {
        user.admin
    }
}

#[middleware]
async fn marks(request: Request, next: Next) -> Response {
    let mut response = next.run(request).await;
    response.headers_mut().insert("x-marked", "yes".parse().unwrap());

    response
}

fn builder(provider: Fobwatch) -> ApplicationBuilder {
    builder_in(env!("CARGO_MANIFEST_DIR"), provider)
}

/// An application whose files are in this folder.
fn builder_in(folder: &str, provider: Fobwatch) -> ApplicationBuilder {
    Application::configure()
        .for_testing(folder)
        .with_providers(move |providers| {
            providers.add(provider.allow_commands(["demo:*"]));
        })
        .with_commands(|commands, _| support::commands::add(commands))
        .with_config(|config, _| {
            config.database.default = "app".into();
            config.database.add_connection("app", support::sqlite());
        })
}

fn with_login(provider: Fobwatch) -> ApplicationBuilder {
    builder(provider)
        .with_services(|services| {
            services.instance(People);
        })
        .with_auth(|auth, _| {
            auth.session::<People>();
        })
}

/// An application with one task.
async fn start(builder: ApplicationBuilder) -> Application {
    let app = builder.create();
    app.command("migrate").await.assert_successful();
    app.scope(async || {
        let settings = TaskSettings::new("Task", "demo:clear", Timing::every_minutes(1));
        tasks::create(settings, "test").await.unwrap();
    })
    .await;

    app
}

async fn status(app: &Application, method: &str, address: &str, user: Option<&Staff>) -> StatusCode {
    let request = match method {
        "GET" => app.get(address),
        "DELETE" => app.delete(address),
        _ => app.post(address),
    };
    let response = match user {
        Some(user) => request.acting_as(user).await,
        None => request.await,
    };

    response.status()
}

async fn who_changed_it(app: &Application) -> (bool, Option<String>, Option<String>) {
    app.scope(async || {
        let task = Task::query().sole().await.unwrap();
        (task.enabled, task.updated_by_id, task.updated_by_name)
    })
    .await
}

#[tokio::test]
async fn are_closed_until_somebody_opens_them() {
    for provider in [
        Fobwatch::new(),
        // More middleware is not a decision about who may enter.
        Fobwatch::new().middleware(marks),
        Fobwatch::new().access_when(|_| None),
        Fobwatch::new().middleware(marks).access_when(|_| None),
    ] {
        let app = start(builder(provider)).await;
        for (method, address) in PAGES {
            assert_eq!(status(&app, method, address, None).await, 403, "{method} {address}");
        }
        assert!(who_changed_it(&app).await.0);
    }
}

#[tokio::test]
async fn are_open_on_the_machine_of_a_developer() {
    let app = start(builder(Fobwatch::new()).with_env("APP_ENV", "local")).await;
    app.get("/fobwatch").await.assert_ok();
    app.post("/fobwatch/tasks/1/disable").await.assert_redirect();
    assert_eq!(who_changed_it(&app).await, (false, None, Some("a developer".into())));

    // A decision holds everywhere.
    let app = start(builder(Fobwatch::new().access_when(|_| None)).with_env("APP_ENV", "local")).await;
    app.get("/fobwatch").await.assert_forbidden();
}

#[tokio::test]
async fn open_to_whom_the_policy_allows() {
    let provider = Fobwatch::new()
        .middleware(marks)
        .access(SchedulePolicy::manage, |user: &Staff| format!("Number {}", user.id));
    let app = start(with_login(provider)).await;
    let (admin, other) = (Staff { id: 7, admin: true }, Staff { id: 8, admin: false });
    for (method, address) in PAGES {
        assert_eq!(
            status(&app, method, address, Some(&other)).await,
            403,
            "{method} {address}"
        );
        // To the login.
        assert_ne!(status(&app, method, address, None).await, 200, "{method} {address}");
    }
    assert_eq!(who_changed_it(&app).await, (true, None, Some("test".into())));

    app.get("/fobwatch")
        .acting_as(&admin)
        .await
        .assert_ok()
        .assert_header("x-marked", "yes");
    app.post("/fobwatch/tasks/1/disable")
        .acting_as(&admin)
        .await
        .assert_redirect();
    assert_eq!(
        who_changed_it(&app).await,
        (false, Some("7".into()), Some("Number 7".into()))
    );
}

#[tokio::test]
async fn open_without_a_login() {
    let provider = Fobwatch::new().access_when(|request| request.header("x-person").map(str::to_owned));
    let app = start(builder(provider)).await;
    app.post("/fobwatch/tasks/1/disable").await.assert_forbidden();
    app.post("/fobwatch/tasks/1/disable")
        .header("x-person", "Grace")
        .await
        .assert_redirect();
    assert_eq!(who_changed_it(&app).await, (false, None, Some("Grace".into())));
}

#[tokio::test]
async fn refuse_a_form_from_another_site() {
    let app = start(builder(Fobwatch::new().access_when(|_| Some("Grace".into()))).with_env("APP_ENV", "local")).await;
    app.post("/fobwatch/tasks/1/disable")
        .header("sec-fetch-site", "cross-site")
        .header("origin", "https://elsewhere.example")
        .await
        .assert_client_error();
    assert!(who_changed_it(&app).await.0);
}

#[tokio::test]
async fn have_the_address_from_the_configuration() {
    let provider = Fobwatch::new().access_when(|_| Some("Grace".into()));
    let app = start(builder(provider).with_config(|config, _| {
        config.section_mut::<FobwatchConfig>().path = "/admin/schedule/".into();
    }))
    .await;
    app.get("/fobwatch").await.assert_not_found();
    let page = app.get("/admin/schedule").await;
    page.assert_ok()
        .assert_see_html("/admin/schedule/pause")
        .assert_see_html("/vendor/fobwatch/fobwatch.css?id=");
}

#[tokio::test]
async fn serve_their_style_without_a_session() {
    // They say nothing about the tasks, so nobody has to be let in.
    let app = builder(Fobwatch::new()).create();
    for (file, kind) in [
        ("fobwatch.css", "text/css"),
        ("fobwatch.js", "text/javascript"),
        ("icon.svg", "image/svg+xml"),
    ] {
        app.get(format!("/vendor/fobwatch/{file}"))
            .await
            .assert_ok()
            .assert_header_contains("content-type", kind)
            .assert_header_missing("set-cookie");
    }
}

#[tokio::test]
async fn can_be_replaced_by_the_application() {
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/replaced");
    let provider = Fobwatch::new().access_when(|_| Some("Grace".into()));
    let app = start(builder_in(folder, provider)).await;
    app.get("/fobwatch").await.assert_ok().assert_see("Our own list of 1");
}
