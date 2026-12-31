# Fobwatch

A schedule manager for [Laravel for Rust](https://crates.io/crates/laravel-rust), and a Rust alternative to [Laravel Totem](https://github.com/always-open/laravel-totem). It adds pages to your application where people decide when its console commands run and see what each run printed, so a schedule can change without a deployment.

![The list of tasks, each with its next run, its last result and the time it takes on average](https://raw.githubusercontent.com/UpdevUK/fobwatch/main/docs/images/tasks.png)

- You choose which commands can be scheduled. The form for a task has a field for each argument of its command.
- Tasks run at set times, every hour, every few minutes or on a cron expression, each in its own time zone.
- The history shows each run's output, exit code, duration and server. While a command runs, its output appears as it is printed.
- Results can be sent by email, text message or Slack, after every run or only after failures.
- You can pause all tasks at once, for an hour or until somebody resumes them.
- Tasks can be exported from staging and imported into production, with a preview of what would change.

> **This is a beta.** The API can change before version 1.0, and so can the framework it's built on.

## Quick start

Add the package to an application that has a database:

```sh
cargo add fobwatch
```

To use the version in this repository, which may be ahead of crates.io, run `cargo add fobwatch --git https://github.com/UpdevUK/fobwatch`.

Register it in `src/app.rs` with the commands that people can schedule. `*` is a wildcard for any characters:

```rust
use fobwatch::Fobwatch;
use laravel::Application;

Application::configure().with_providers(|providers| {
    providers.add(Fobwatch::new().allow_commands(["reports:*", "backups:database"]));
});
```

Create the tables, then start the scheduler and the application in two terminals:

```sh
laravel migrate
laravel schedule:work
```

```sh
laravel dev
```

The pages are at `/fobwatch`. They only open in the `local` environment until you [decide who can use them](https://github.com/UpdevUK/fobwatch/blob/main/docs/access.md).

On a server, add the crontab line for Laravel's scheduler, if it isn't there yet. Fobwatch needs no other:

```cron
* * * * * cd /path/to/your-app && ./your-app schedule:run >> /dev/null 2>&1
```

## Example application

The repository includes a small application with seven tasks. To start it at http://localhost:8090/fobwatch:

```sh
git clone https://github.com/UpdevUK/fobwatch
cd fobwatch
cargo run -p fobwatch-example
```

## Documentation

Getting started:

- [Installation](https://github.com/UpdevUK/fobwatch/blob/main/docs/installation.md)
- [Your first task](https://github.com/UpdevUK/fobwatch/blob/main/docs/first-task.md), with screenshots of each step
- [Access](https://github.com/UpdevUK/fobwatch/blob/main/docs/access.md): who can open the pages, and which commands they can run
- [Deployment](https://github.com/UpdevUK/fobwatch/blob/main/docs/deployment.md): cron, containers and several servers

Using it:

- [Schedules](https://github.com/UpdevUK/fobwatch/blob/main/docs/schedules.md): times, cron expressions, time zones and clock changes
- [Runs](https://github.com/UpdevUK/fobwatch/blob/main/docs/runs.md): output, results, limits, one-off commands and pausing
- [Messages](https://github.com/UpdevUK/fobwatch/blob/main/docs/messages.md) by email, text message and Slack
- [Import and export](https://github.com/UpdevUK/fobwatch/blob/main/docs/import-export.md)
- [Troubleshooting](https://github.com/UpdevUK/fobwatch/blob/main/docs/troubleshooting.md)

Reference:

- [Settings](https://github.com/UpdevUK/fobwatch/blob/main/docs/settings.md)
- [Console commands](https://github.com/UpdevUK/fobwatch/blob/main/docs/commands.md)
- [Tasks and events in code](https://github.com/UpdevUK/fobwatch/blob/main/docs/code.md)
- [Coming from Totem](https://github.com/UpdevUK/fobwatch/blob/main/docs/from-totem.md): what things are called here, and what works differently

## Requirements

- Rust 1.99 and `laravel-rust` 0.7
- SQLite, PostgreSQL, MySQL or MariaDB
- Linux or macOS

## Name

A fob watch is a watch on a short chain, carried in a waistcoat pocket or pinned to a nurse's uniform.

Laravel Totem was made by Roshan Gautam and its contributors. Fobwatch isn't affiliated with them, or with Laravel.

## Licence

MIT. See [LICENSE.md](https://github.com/UpdevUK/fobwatch/blob/main/LICENSE.md).
