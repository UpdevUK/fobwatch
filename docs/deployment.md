# Deployment

## Cron

One line in the crontab runs the scheduler every minute:

```cron
* * * * * cd /path/to/your-app && ./your-app schedule:run >> /dev/null 2>&1
```

Tasks run as the user who owns this crontab, with its environment. Cron usually sets a short `PATH`. If a command calls a program such as `pg_dump`, use its full path or set `PATH` at the top of the crontab.

Each `schedule:run` picks up manual runs until just before the next minute, then waits for its commands to finish. It's normal to see several of these processes at once.

### Logs

By default, Laravel writes its log to stderr. For a command that a task runs, those lines end up in the output of the run, not in the log of your server or container. The errors of the scheduler itself, such as a database that can't be reached, go to `/dev/null` with the line above. Set `LOG_CHANNEL=daily` to write both to a file.

## Containers

A container usually runs one process, so give the scheduler its own container with `./your-app schedule:work`.

When the container is stopped, `schedule:work` starts no new minute. It finishes the current one, in which it can still start manual runs, and exits when all its commands have ended. That includes the tasks that your application schedules in code. Two settings matter for that:

- **The grace period.** Docker kills a stopping container after 10 seconds, Kubernetes after 30. Make it at least a minute longer than your longest command takes, with `stop_grace_period` in Docker Compose or `terminationGracePeriodSeconds` in Kubernetes. Runs that are killed show up as "Lost".
- **`FOBWATCH_PICKUP_SECONDS=0`**, if a stop shouldn't take up to a minute. The scheduler then exits as soon as its commands have ended. In return, manual runs can take up to a minute to start. If another scheduler process is running commands, on this server or another, the scheduler may stay about 45 seconds longer to check that the process is still alive.

Without `FOBWATCH_SERVER`, the pages show the container's host name, which is a random ID in Docker. Set a readable name if you run a single scheduler container. If you run several copies, leave it unset, because each one needs a different name.

On Laravel Cloud, turn on the scheduler of the environment. It runs `schedule:run` every minute.

### systemd and Supervisor

If one of these runs `schedule:work`, it needs a long grace period too: `TimeoutStopSec` in systemd, `stopwaitsecs` in Supervisor. With systemd, also set `KillMode=mixed`. Otherwise the signal goes to the running commands as well, and they end as "Stopped".

## Several servers

Add the crontab line to every server. The servers coordinate through the database, so each run happens only once, and if one server is down, the others run its tasks.

- All servers need the same database and the same `APP_KEY`, and each needs its own name.
- Two different applications can't use the same database. Each would see and run the other's tasks.
- They also need the same version of the application, because any of them can pick up a run. A command that a server doesn't have yet ends there as "Couldn't start".
- If the database connection has read replicas, the scheduler reads from the primary, because a replica may not have the newest runs yet.
- Their clocks must agree to within a few seconds. Any NTP service takes care of that.
- A task with **Run it on every server** runs on each of them when it's due, for example to clear a local folder. **Run now** only runs it on one.
- `FOBWATCH_MAX_PARALLEL` applies to each server.

"Scheduler running" in the top right corner of every page links to a list of the servers, with the time each was last seen. A server that has been silent for a day is removed from the list.

![The page Scheduler, with one server that is running a command, and a task that is scheduled in code](images/scheduler.png)

## New releases

1. Put the new binary next to the old one, for example as `your-app-new`, and run `./your-app-new migrate --force`. The migrations are compiled into the binary, so the old one doesn't have the new ones.
2. Replace the binary with `mv your-app-new your-app`. Commands that are already running keep using the old one.
3. Restart the application, and `schedule:work` and `queue:work` if you use them. Cron starts the new binary from the next minute.

If a release changes tables that the tasks use, pause the tasks first:

```sh
./your-app fobwatch:pause --until "2027-03-08 09:30"
```

Commands that are already running continue, so wait until the filter **Waiting or running** in the history shows nothing. A pause doesn't stop manual runs or the tasks that your application schedules in code. After the release, `fobwatch:resume` ends the pause early.

## The application key

Arguments and Slack webhook URLs are encrypted with `APP_KEY`. If you change it, keep the old key in `APP_PREVIOUS_KEYS`, and everything stays readable. A task keeps its old encryption until somebody edits and saves it. Switching it off and on isn't enough. Only remove the old key once every task with arguments or a Slack webhook URL has been saved again.

If the old key is lost, tasks with arguments can't start any more, and each attempt is in the history as "Couldn't start". Tasks that only have a Slack webhook URL still run, but their messages don't reach Slack. The page of each affected task says what's wrong. Edit the task and enter the values again. Until all of them are repaired, you can't export tasks.

## Backups

All tasks and their history are in the five tables that start with `fobwatch_`. The output of the runs, in `fobwatch_run_output`, takes up most of the space.

A backup of these tables is only complete with the `APP_KEY`, because arguments and Slack webhook URLs can't be read without it. Store the key separately from the backups. To back up only the tasks, [export them](import-export.md). Secrets and Slack webhook URLs aren't in that file.
