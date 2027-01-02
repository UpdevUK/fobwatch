# Your first task

This page creates a task that sends a sales report twice a week, and runs it. The screenshots show the example application from this repository, with some runs added for the pictures. You can follow along in it. It starts with seven tasks and an empty history:

```sh
cargo run -p fobwatch-example
```

## Choose a command

**New task** lists the commands that the application allows, with the descriptions from the code.

![A list of seven commands, such as backups:database and reports:sales, each with its description](images/commands.png)

## Fill in the arguments

The form is built from the command's arguments. These are the ones of `reports:sales`. The rest of the command is in [`examples/shop/src/commands.rs`](../examples/shop/src/commands.rs):

```rust
use laravel::console::clap;

/// Send the sales figures to somebody
#[derive(Debug, clap::Parser)]
#[command(name = "reports:sales")]
struct Sales {
    /// The email address that gets the report
    recipient: String,
    /// How many days to cover
    #[arg(long, default_value_t = 7)]
    days: u32,
    /// How the figures are sent
    #[arg(long)]
    format: Option<Format>,
    /// Only these regions
    #[arg(long)]
    region: Vec<String>,
    /// The key of the sales system
    #[arg(long)]
    api_token: Option<String>,
    /// Do everything except sending it
    #[arg(long)]
    dry_run: bool,
}

#[derive(Debug, Clone, clap::ValueEnum)]
enum Format {
    /// A table in the email
    Table,
    /// An attached spreadsheet
    Spreadsheet,
}
```

The comments become help texts. A `bool` becomes a checkbox, an enum becomes a dropdown, and a `Vec` takes one value per line. Commands that you write as a function with `#[command("reports:sales")]` work in the same way.

![The form for a new task, with a description, a recipient and two regions filled in](images/form-command.png)

The **Description** is the name that everybody will see, so "Send the weekly sales report" is more useful than the name of the command. **More output** is on every form. It stands for `-v`, and 1, 2 or 3 gives `-v`, `-vv` or `-vvv`.

A blank field leaves the option out, so the command uses its default. If the option is a text with a default, you can pass an empty text by ticking **Use an empty value** below the field.

Spaces and tabs at the start and end of what you type are cut off, and so are blank lines in a list. If a task from [your code](code.md) or an [import](import-export.md) has a value that needs them, such as a tab as a separator, the form adds a tick below the field: **Keep the saved value, with the spaces at its start and end**. It is ticked to begin with. Typing something else replaces the value as usual.

Ticked choices keep the order in which they are saved, and new ones go to the end. To change the order, untick them, save, and tick them again.

Arguments with a word such as `token` or `password` in their name are secrets. They are stored encrypted, and the pages never show them again once they are saved. [Access](access.md#secrets) has the full list of words.

## Set the schedule

![The second part of the form, with 09:00 on Monday and Thursday, and the next five runs beside it](images/form-when.png)

The box on the left updates as you fill in the form. It describes the schedule in words and lists the next five runs, so you can spot a mistake before you save. [Schedules](schedules.md) explains all the options.

If you untick **Start it at these times**, the task is saved but only runs when someone starts it.

## Set the limits

The remaining settings have defaults that suit most tasks:

| Setting | Default |
|---|---|
| Never run it twice at the same time | Off |
| Run it on every server | Off |
| Time limit in minutes | 60 |
| How many runs to keep | 100, and every scheduled run of the last hour |
| How many days to keep them | No limit |
| Send a message | After every run, if you enter an address |

A command that takes longer than an hour needs a higher limit, or none. [Runs](runs.md) has more about these settings, and [messages](messages.md) about the addresses.

## Run it now

**Save task** opens the page of the task. Press **Run now** to check that the command works, without waiting for the next Monday or Thursday. The run appears under "Runs", and a click on its time opens it. The scheduler starts the command within a few seconds, and the page of the run shows the output as it is printed. The page of the task doesn't update itself, so reload it to see the result there. This is a command that takes longer:

![A run in progress, with five lines of output, the time it has taken so far and a button to stop it](images/run-live.png)

Scheduled runs are added to the same list. After a few weeks, the page of a task looks like this:

![The page of a task, with a chart of its last run times, its runs and its settings](images/task.png)

**Edit** opens the same form again. If somebody else has saved the task since you opened it, your changes aren't saved at first and the form says so. Save again to replace the other person's settings, or click **Open the task** to see them first.

If you have only just started `schedule:work`, the first run waits for the next full minute. If a run stays at "Waiting" for longer than that, see [troubleshooting](troubleshooting.md#a-run-stays-at-waiting).
