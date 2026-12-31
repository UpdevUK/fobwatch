# Console commands

| Command | What it does |
|---|---|
| `fobwatch:list` | Lists all tasks with their next run, including the ones scheduled in code |
| `fobwatch:pause` | [Pauses all tasks](runs.md#pause-all-tasks) except the ones scheduled in code |
| `fobwatch:resume` | Ends the pause |
| `fobwatch:export` | Writes all tasks to a file, or prints them |
| `fobwatch:import` | Creates and updates tasks from such a file |

Laravel's own `schedule:list` only shows a single line for Fobwatch, `fobwatch`, which runs every minute and starts the tasks. Use `fobwatch:list` to see the tasks.

## fobwatch:pause

```sh
laravel fobwatch:pause
laravel fobwatch:pause --until "+30 minutes"
laravel fobwatch:pause --until "2027-03-08 09:00"
laravel fobwatch:pause --until "2027-03-08 09:00 America/New_York"
```

Without `--until`, tasks stay paused until somebody resumes them. A time from now starts with `+`, as in `+2 hours` or `+1 day`. Any other time needs a full date, and is in `FOBWATCH_TIMEZONE` unless you add another time zone. The longest pause with an end is ten years.

In a release script, pause the tasks at the start and resume them at the end. With `--until`, they start again even if the script fails halfway.

## fobwatch:import

```sh
laravel fobwatch:import tasks.json
```

| Option | What it does |
|---|---|
| `--dry-run` | Only shows what would change |
| `--enable` | Switches on the new tasks that are on in the file. A task with a missing secret stays off |
| `--skip-problems` | Leaves out tasks that can't be saved and imports the rest. Without it, one problem stops the whole import. A task that a [listener](code.md#refuse-a-change) refuses always does |

In a terminal, the command shows the changes and asks before it saves them. If somebody changes a task before you answer, it shows the new changes and asks again. In a script or with `--no-interaction`, it saves them without asking, so use `--dry-run` there if you only want to see them.
