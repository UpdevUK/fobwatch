# Troubleshooting

## Nothing runs

Look at the top right corner of any page. If it says "Scheduler not running", no server has run `schedule:run` in the last three minutes. Run it by hand on the server, as the user who owns the crontab:

```sh
cd /path/to/your-app && ./your-app schedule:run
```

This starts the tasks that are due. If all is well, it prints nothing until the minute is nearly over and its commands have finished. Ctrl-C ends it earlier, and stops those commands too.

If you see an error, such as a database that can't be reached, that's what cron was hiding. If it works by hand, there is a mistake in the crontab line, or it's in another user's crontab.

If the scheduler is running, check the task's switch in the **On** column of the list. If all tasks are paused, a notice at the top of every page says so.

## A run stays at "Waiting"

The page of a task doesn't update itself. Reload it, or open the run, whose page does.

If the run is still waiting, either the scheduler isn't running, or it has no free slot because 10 commands are already running on the server. Click "Scheduler running" to see how many commands each server is running. The filter **Waiting or running** in the history shows which ones. `FOBWATCH_MAX_PARALLEL` allows more.

With `FOBWATCH_PICKUP_SECONDS=0`, a manual run can take up to a minute to start. The same goes for the first run after you start `schedule:work`.

## A command is missing or can't be chosen

- It isn't in `allow_commands`, or `except_commands` excludes it. Rebuild and restart the application after a change.
- It's hidden, or it's `queue:work`. Add its full name to `allow_commands`.
- It has subcommands, or an option that takes several values at a time. Such a command is listed, with the reason why it can't be scheduled.
- It can never be allowed, such as `serve` or `schedule:run`. [Access](access.md#commands) lists these.

## The pages answer with 403 or 404

A 403 means that you don't have access. Outside the `local` environment, nobody does until you set [`access`](access.md).

A 404 means that the provider isn't registered in `src/app.rs`, that the application hasn't been restarted since you added it, or that `FOBWATCH_PATH` isn't what you expect.

## "Couldn't start"

The page of the run has the reason. Common ones are:

- **The command isn't allowed here.** It was removed from `allow_commands`.
- **The application has no command called …** It was removed or renamed in a release. If you have only just added it, wait for the next full minute and run it again, because until then the scheduler uses the old build.
- **Its arguments can't be read.** [`APP_KEY` has changed](deployment.md#the-application-key).
- An argument is missing or invalid, because the command has changed. Edit the task and fix it.

## "Lost"

The server or the process that ran the command disappeared, for example because of a restart, a killed container or too little memory. The command may still be running, so check before you start it again if it must never run twice.

If runs are lost at every release, the container needs a longer [grace period](deployment.md#containers).

## A task runs at the wrong hour

Check its time zone. New tasks use `FOBWATCH_TIMEZONE`, which is UTC unless you set it. The form shows the next runs before you save.

## No messages arrive

1. If the application only writes messages to its log, the form of the task shows a note below the address. Set `MAIL_MAILER` or `SMS_SENDER`.
2. Check that a queue worker is running: `./your-app queue:work`.
3. Run `./your-app queue:failed` to list the messages that couldn't be sent. The reason is in the log of the queue worker, and in the column `error` of the table `failed_jobs`.
4. Check whether the task only sends messages about failures.

## The output is empty or late

If the page of the run says "It printed nothing", the command wrote nothing to the terminal. Perhaps it only wrote to a file, or `LOG_CHANNEL` sends its log to one. Print something with `console.line(..)`.

Programs that your command starts often buffer their output when it doesn't go to a terminal. Many have an option to turn that off, such as `python3 -u`.

## A command works in the terminal but not as a task

Tasks run as another user and with another `PATH`, see [cron](deployment.md#cron). They also run without a terminal, so nobody can answer a [prompt](runs.md#output).
