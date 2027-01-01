# Coming from Totem

This page compares Fobwatch with version 13.6 of [Laravel Totem](https://github.com/always-open/laravel-totem). Fobwatch does the same job but isn't a port, so its pages, tables and API names are different.

## What things are called

| In Totem | In Fobwatch |
|---|---|
| `/totem` | `/fobwatch` |
| `Totem::auth(..)` | [`access` or `access_when`](access.md) on the provider |
| `command_filter` with `whitelist` | `allow_commands` and `except_commands`, [with a difference](#commands) |
| Parameters as text, `name=john --force` | A field for each argument |
| Frequencies | How often, and on which days |
| Don't Overlap | Never run it twice at the same time |
| Run on a single server | The default. Tick **Run it on every server** to change it |
| Run in the background | Always |
| Run in maintenance mode | None. [Tasks also start during a deployment](#times) |
| Auto Cleanup | How many runs to keep, and how many days to keep them |
| Execute | Run now |
| Run once | Run a command, in the history |
| Pause All | Pause all tasks |
| `totem:pause`, `totem:resume` | `fobwatch:pause`, `fobwatch:resume`. `--until` takes a full date and time or a time from now such as `+30 minutes`. Totem also accepts `09:00` |
| `schedule:list` | `fobwatch:list` |
| `totem:assets` | None. There is nothing to publish |
| `Creating`, `Updating` | `TaskSaving` |
| `Deleting` | `TaskDeleting` |
| `Created`, `Updated`, `Deleted` | `TaskCreated`, `TaskUpdated`, `TaskDeleted` |
| `Activated`, `Deactivated` | `TaskEnabled`, `TaskDisabled` |
| `Executing`, `Executed` | `RunStarted`, `RunFinished`. They have the IDs of the run and the task, not the task itself. They are also sent for one-off runs, and `RunFinished` for [skipped runs](code.md#events) too |

### Settings

| In Totem | In Fobwatch |
|---|---|
| `TOTEM_WEB_ROUTE_PREFIX` | `FOBWATCH_PATH` |
| `TOTEM_WEB_MIDDLEWARE` | `.middleware(..)` on the provider |
| `app.timezone` of Laravel | `FOBWATCH_TIMEZONE`, which is UTC unless you set it |
| `TOTEM_TABLE_PREFIX`, `TOTEM_DATABASE_CONNECTION` | None. The tables start with `fobwatch_` and are on the default connection, so [each application needs its own database](deployment.md#several-servers) |
| `TOTEM_CACHE_STORE` | None. Fobwatch reads the tasks from the database each time |
| `TOTEM_BROADCASTING_ENABLED`, `TOTEM_BROADCASTING_CHANNEL` | None. Your own [listener](code.md#events) can broadcast |
| `TOTEM_THEME_STORAGE_KEY` | None. The theme is stored in a cookie |

## Move your tasks

Totem's export files have a different format and can't be imported. The commands in your new application may also have other names and arguments. Create the tasks again on the pages, or in a console command if there are many:

```rust
use fobwatch::{Arguments, TaskSettings, Timing, tasks};

async fn move_tasks() -> laravel::Result<()> {
    // In Totem: "Prune old logs", logs:prune, --days=30, cron 0 3 * * *, Europe/London, Don't Overlap
    let prune = TaskSettings {
        arguments: Arguments::new().with("days", 30),
        timezone: "Europe/London".into(),
        prevent_overlap: true,
        ..TaskSettings::new("Prune old logs", "logs:prune", Timing::cron("0 3 * * *"))
    };
    tasks::create(prune, "the move from Totem").await?;

    Ok(())
}
```

An export from Totem has all the settings of each task. Besides the description, the command, the parameters and the times, carry over these:

| In the export | In `TaskSettings` | If you leave it out |
|---|---|---|
| `timezone` | `timezone` | The time zone in `FOBWATCH_TIMEZONE` |
| `is_active` | `enabled` | The task is on |
| `dont_overlap` | `prevent_overlap` | Runs can overlap |
| `auto_cleanup_num`, `auto_cleanup_type` | `keep_runs` or `keep_days` | The last 100 runs are kept |
| `notification_email_address` | `email` | No email |
| `notification_phone_number` | `phone` | No text message |
| `notification_slack_webhook` | `slack_webhook` | No Slack message |

Totem has no time limit, so set `time_limit_minutes` for commands that take longer than an hour.

The results of earlier runs stay in Totem's tables. Fobwatch starts with an empty history.

## What works differently

### Commands

- No command can be scheduled until you allow it. In Totem, all of them can be, unless `command_filter` excludes them.
- The list of allowed commands applies to every run, so a task whose command is no longer allowed can't start. In Totem, `command_filter` only affects the list in the form and **Run once**.
- `*` is the only wildcard. `?` and `[abc]` from `fnmatch` don't work. Hidden commands must be allowed by their full names.
- An option with an empty value, such as `--prefix=''` in Totem's parameters, is the tick **Use an empty value** below its field. The tick is there if the option has a default. Without one, a blank field leaves the option out.
- Artisan's `--env` option doesn't exist in Laravel for Rust, so leave it out of the parameters.
- A command with an option that takes several values at a time can't be scheduled. Neither can `serve`, `schedule:*` and a few others. `queue:work` must be allowed by its full name and needs `--stop-when-empty` or `--max-time`. [Access](access.md#commands) has all the rules.
- **Run now** and **Run a command** leave the start to the scheduler, which takes a few seconds. If no scheduler is running, the run is skipped after 10 minutes. In Totem, both run inside the web request.

### Times

- The frequencies are fixed, while Totem's configuration can add more. Use a cron expression for anything else.
- **Between** has no effect in Totem 13.6: such a task runs all day. In Fobwatch, **Only at some times of the day** works, so a task that you copy with its hours can run less often than before.
- Cron expressions with a range that goes backwards, such as `5-1`, or a step that is too large for its field, such as `0 */24 * * *`, are rejected. Write `0 0 * * *` instead.
- An expression that never comes up, such as `0 0 31 2 *`, can't be saved. For a task that only runs by hand, enter any time and untick **Start it at these times**.
- Tasks that are due in the same minute run side by side. In Totem, each one waits for the one before, unless **Run in the background** is ticked. If one task needs the result of another, turn them into one command.
- When the clocks change, a task with set times [still runs once](schedules.md#when-the-clocks-change). In Totem, a task scheduled in that hour doesn't run at all on that day in spring, and runs twice in autumn.
- Laravel for Rust has no maintenance mode, so tasks also start during a deployment. To prevent that, run `fobwatch:pause` before it and `fobwatch:resume` after it.

### Runs

- Commands always run in the background, up to 10 at a time on each server.
- A new task has a time limit of 60 minutes and keeps 100 runs. Totem limits neither.
- The last 256 KB of the output are kept. Totem keeps all of it.
- One-off runs are deleted after 90 days. Totem keeps them for ever.
- **Run now** respects "Never run it twice at the same time".

### Servers

- With several servers, each run happens on one of them. In Totem you tick a box for that, and it needs a shared cache.

### Messages

- A task can send a message after every run, after failures, or after failures and recoveries. Totem sends one after every run.
- Every message says whether the run worked. Totem's only says that the task has finished.
- The email has the last 50 KB of the output. Totem's has all of it.
- Text messages go through Telnyx instead of Vonage.

### Import and export

- New tasks from a file start switched off, unless you tick **Switch on the new tasks that are on in the file**. Existing tasks stay on or off as they are. In Totem, the file decides.
- Tasks are matched by an ID that is the same in every database. Totem matches them by their number, which can belong to a different task in another database.
- Secret arguments and Slack webhook URLs aren't in the file.

## What Totem doesn't have

- Whether each run worked, with its exit code, its server, and the reason if it didn't start
- The tasks that your application schedules in code, on the page with the upcoming runs
- A page about the scheduler and its servers
- The output of a command while it runs, and a button to stop it
- A preview of the next runs in the form, and of the changes before an import
- Time limits and encrypted arguments
- The name of the person who changed, ran or stopped a task. Totem only records it for **Run once**
