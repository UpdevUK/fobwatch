//! Runs each test on SQLite, PostgreSQL, MySQL and MariaDB.
#![allow(
    dead_code,
    unused_imports,
    unused_macros,
    reason = "each test binary uses a part of it"
)]

pub mod commands;

use std::hash::{DefaultHasher, Hash, Hasher};

use fobwatch::Fobwatch;
use laravel::Application;
use laravel::config::database::{ConnectionConfig, Database};
use laravel::db::{AssertSqlSafe, DatabaseManager};
use laravel::foundation::ApplicationBuilder;
use laravel::testing::MakesConsoleRequests;

/// Turns test functions into one test per database. Each gets an application with an empty database of its own, in which
/// the migrations have run.
///
/// The servers come from `LARAVEL_TEST_POSTGRES_URL`, `LARAVEL_TEST_MYSQL_URL` and `LARAVEL_TEST_MARIADB_URL`. Their
/// tests are ignored by default, so that `cargo test` works without a server. The tests create and drop databases
/// whose names start with `fobwatch_test_`.
macro_rules! on_each_database {
    ($($test:ident)*) => {
        mod sqlite {
            $(
                #[tokio::test]
                async fn $test() -> laravel::Result<()> {
                    $crate::support::run($crate::support::sqlite(), super::$test).await
                }
            )*
        }

        $crate::support::on_each_database!(
            @server postgres "database-postgres" "LARAVEL_TEST_POSTGRES_URL" "requires a PostgreSQL server" $($test)*);
        $crate::support::on_each_database!(
            @server mysql "database-mysql" "LARAVEL_TEST_MYSQL_URL" "requires a MySQL server" $($test)*);
        $crate::support::on_each_database!(
            @server mariadb "database-mysql" "LARAVEL_TEST_MARIADB_URL" "requires a MariaDB server" $($test)*);
    };
    (@server $module:ident $feature:literal $variable:literal $reason:literal $($test:ident)*) => {
        #[cfg(feature = $feature)]
        mod $module {
            $(
                #[tokio::test]
                #[ignore = $reason]
                async fn $test() -> laravel::Result<()> {
                    let test = concat!(module_path!(), "::", stringify!($test));
                    let connection = $crate::support::empty_database($variable, test).await?;
                    $crate::support::run(connection, super::$test).await
                }
            )*
        }
    };
}
pub(crate) use on_each_database;

/// A script that plays the program of the application. The commands of a run start it.
pub const PROGRAM: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/app.sh");

pub async fn run(
    connection: ConnectionConfig,
    test: impl AsyncFnOnce(Application) -> laravel::Result<()>,
) -> laravel::Result<()> {
    let app = configure(connection).create();
    app.command("migrate").await.assert_successful();

    app.scope(async || test(app.clone()).await).await
}

pub fn configure(connection: ConnectionConfig) -> ApplicationBuilder {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_providers(|providers| {
            providers.add(
                Fobwatch::new()
                    .allow_commands(["demo:*"])
                    .binary(PROGRAM)
                    .access_when(|_| Some("Grace".into())),
            );
        })
        .with_commands(|commands, _| commands::add(commands))
        .with_config(move |config, _| {
            config.database.default = "app".into();
            config.database.add_connection("app", connection);
        })
}

pub fn sqlite() -> ConnectionConfig {
    let mut connection = ConnectionConfig::new("sqlite::memory:");
    // Each connection to it would open another empty database.
    connection.max_connections = 1;

    connection
}

/// Creates an empty database for a test, on the server that an environment variable names.
pub async fn empty_database(variable: &str, test: &str) -> laravel::Result<ConnectionConfig> {
    let url = std::env::var(variable).unwrap_or_else(|_| panic!("{variable} must name a server for tests"));
    let mut hasher = DefaultHasher::new();
    test.hash(&mut hasher);
    let name = format!("fobwatch_test_{:016x}", hasher.finish());

    let server = DatabaseManager::new(&Database::default(), "/tmp").connect(ConnectionConfig::new(url.clone()))?;
    for sql in [
        format!("DROP DATABASE IF EXISTS {name}"),
        format!("CREATE DATABASE {name}"),
    ] {
        server.query(AssertSqlSafe(sql)).statement().await?;
    }
    server.close().await;

    let (server, _) = url.rsplit_once('/').expect("the URL names a database");
    Ok(ConnectionConfig::new(format!("{server}/{name}")))
}
