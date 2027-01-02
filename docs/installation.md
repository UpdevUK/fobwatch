# Installation

You need an application built with Laravel for Rust 0.7 and a database: SQLite, PostgreSQL, MySQL or MariaDB. The scheduler has to run on Linux or macOS.

The commands in this guide use the `laravel` CLI. If you don't have it, use `cargo run --` instead, as in `cargo run -- migrate`. The exception is `laravel dev`, which starts several things at once: run `cargo run` for the application and, if your tasks send messages, `cargo run -- queue:work` in another terminal.

## Add the package

```sh
cargo add fobwatch
```

Or use the version in the repository, which may be ahead of crates.io:

```sh
cargo add fobwatch --git https://github.com/UpdevUK/fobwatch
```

You don't need any of the features that `cargo add` lists. Fobwatch uses the database that your application has chosen for `laravel-rust`.

## Register it

Add the provider in `src/app.rs`, with the commands that people can schedule:

```rust
use fobwatch::Fobwatch;
use laravel::Application;

Application::configure().with_providers(|providers| {
    providers.add(Fobwatch::new().allow_commands(["reports:*", "backups:database"]));
});
```

Replace the two patterns with the names of your own commands, which `laravel list` shows. Without `allow_commands`, or if no command matches, nobody can create a task. [Access](access.md#commands) explains the patterns, and which commands are better left out.

## Create the tables

```sh
laravel migrate
```

This creates five tables: `fobwatch_tasks`, `fobwatch_runs`, `fobwatch_run_output`, `fobwatch_pauses` and `fobwatch_servers`. The migrations are part of the package, so there is nothing to copy into your application.

## Start the scheduler

Tasks are started by Laravel's scheduler. On your own computer, keep it running in a second terminal:

```sh
laravel schedule:work
```

On a server, it needs one line in the crontab. If your application already schedules tasks in code, the line is there:

```cron
* * * * * cd /path/to/your-app && ./your-app schedule:run >> /dev/null 2>&1
```

[Deployment](deployment.md) covers containers, several servers and new releases.

## Open the pages

Start the application with `laravel dev` and open `/fobwatch`. The top right corner says "Scheduler running" once the scheduler has begun its first full minute.

The pages open in the `local` environment. In any other environment they answer with a 403 until you [decide who can use them](access.md).

There are no assets to publish or build, because the stylesheet and the script come with the package. The pages load nothing from other hosts.

They follow the light or dark theme of your system, and you can override it in the footer. On a phone, the table of tasks becomes a list.

![The list of tasks in the dark theme](images/tasks-dark.png)

<img src="images/phone.png" width="300" alt="The list of tasks on a phone, one below the other">

Next: [your first task](first-task.md).
