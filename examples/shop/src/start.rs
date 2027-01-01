//! Starts the example with one command. A real application has its `.env` file, a web server and a line in the crontab
//! instead.

use std::path::PathBuf;
use std::process::{Command, ExitCode};
use std::{env, fs, io};

/// Where the pages are.
const PORT: &str = "8090";

/// What the `.env` file of a real application says.
pub(crate) fn environment() -> io::Result<Vec<(&'static str, String)>> {
    let folder = folder()?;
    let mut environment = vec![
        ("APP_NAME", "Shop".to_owned()),
        ("APP_ENV", "local".to_owned()),
        ("APP_URL", format!("http://localhost:{PORT}")),
        ("DB_CONNECTION", "sqlite".to_owned()),
        (
            "DATABASE_URL",
            format!("sqlite://{}/database.sqlite?mode=rwc", folder.display()),
        ),
        // Messages go to the log, and at once, because no queue worker is running.
        ("MAIL_MAILER", "log".to_owned()),
        ("QUEUE_CONNECTION", "sync".to_owned()),
        ("FOBWATCH_TIMEZONE", "Europe/London".to_owned()),
    ];
    if let Ok(key) = fs::read_to_string(folder.join("key")) {
        environment.push(("APP_KEY", key.trim().to_owned()));
    }

    Ok(environment)
}

/// Where the example keeps its database and its key: beside the program, in `target`.
fn folder() -> io::Result<PathBuf> {
    Ok(env::current_exe()?.with_file_name("fobwatch-example-data"))
}

/// Prepares the database, and runs the scheduler and the web server until somebody presses Ctrl-C.
pub(crate) fn everything() -> io::Result<ExitCode> {
    let program = env::current_exe()?;
    let folder = folder()?;
    fs::create_dir_all(&folder)?;
    let key = folder.join("key");
    if !key.exists() {
        let made = Command::new(&program).args(["key:generate", "--show"]).output()?;
        fs::write(&key, made.stdout)?;
    }
    for preparation in ["migrate", "example:tasks"] {
        let result = Command::new(&program).args([preparation, "--quiet"]).status()?;
        if !result.success() {
            return Err(io::Error::other(format!("`{preparation}` failed")));
        }
    }

    println!("The tasks are at http://localhost:{PORT}/fobwatch. Press Ctrl-C to stop.");
    let mut scheduler = Command::new(&program).args(["schedule:work", "--quiet"]).spawn()?;
    let served = Command::new(&program)
        .args(["serve", "--port", PORT, "--quiet"])
        .status();
    // After Ctrl-C it has ended already.
    let _ = scheduler.kill();
    scheduler.wait()?;

    Ok(if served?.success() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}
