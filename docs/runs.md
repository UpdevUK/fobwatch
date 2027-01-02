# Runs

A run is one execution of a command. **History** lists the runs of all tasks, and the page of a task lists its own.

![The history, limited to runs that didn't work](images/history.png)

The filter **Didn't work** finds the runs that failed, took too long, couldn't start or were lost. Skipped and stopped runs have their own filters.

## Results

| Result | Meaning |
|---|---|
| Waiting | It starts as soon as the scheduler has a free slot |
| Running | The command is running |
| Succeeded | The command ended with exit code 0 |
| Failed | It ended with another exit code, or something killed it |
| Took too long | It was stopped at its time limit |
| Stopped | Somebody stopped it, or it ended together with the scheduler, for example because the server shut down. The page of the run says which |
| Couldn't start | For example because the command isn't allowed any more. The page of the run has the reason |
| Skipped | It didn't start, because an earlier run was still running or waiting, the task was switched off or paused in the meantime, or no slot became free in time |
| Lost | The server that ran it hasn't answered for 45 seconds |

If the server of a lost run comes back, the run gets its real result. Lost runs stay in the history for at least a day, so there is time for that.

The average time of a task covers all of its runs in the history, including those that failed or were stopped.

## Output

The page of a run shows the command's stdout and stderr together, and updates itself while the command runs.

![A run that failed, with its output and the exit code](images/run-failed.png)

Laravel writes its log to stderr by default, so log messages of the command are part of the output too.

The last 256 KB are kept. If a command prints more, the beginning is cut off, and the page has a note about it. `FOBWATCH_OUTPUT_KB` changes the limit.

Commands run with `--no-interaction`. A prompt gets its default answer, and a command fails if its prompt has no default. If the command has an option to skip the prompt, such as `--force`, use it.

## Run now

**Run now** starts a task within a few seconds, even if it's switched off or all tasks are paused. The run shows who started it. This guide calls these manual runs, and the ones that the schedule starts scheduled runs.

If a task must never run twice at the same time and is already running, the page shows a message and starts nothing. A task that also runs on every server is an exception: the run is added, and skipped if the server that picks it up is still busy with the task.

## Run a command once

For something that isn't worth a task, press **Run a command** in the history. It has the same commands and fields as a task, but no schedule.

![The form that runs a command once, with a field for its argument](images/once.png)

These one-off runs are deleted after 90 days. `FOBWATCH_KEEP_ONE_OFF_DAYS` changes that.

## Stop a run

**Stop run** sends the command `SIGTERM`. If it's still running after 10 seconds, it's killed. A command that needs to clean up can handle the signal with `console.trap_shutdown()`.

Programs that the command has started, such as `pg_dump`, get the same signal and the same 10 seconds. The time limit stops a run in the same way.

## Overlapping runs

By default, a scheduled run starts even if the previous one is still running. For commands where that causes problems, such as a backup or an import, tick **Never run it twice at the same time**. A run that would overlap is then skipped, and the history says why.

## Time limit

A new task has a time limit of 60 minutes. Without a limit, a command that hangs would hold its slot for good. If the task must never run twice at the same time, it would block every later run too. Raise the limit for commands that take longer.

## Commands at the same time

Each server runs up to 10 commands at once, and the rest wait for a free slot. A scheduled run waits for up to 60 minutes and a manual run for up to 10, and then it's skipped. `FOBWATCH_MAX_PARALLEL` changes the number of slots.

If a task is due again while its previous scheduled run is still waiting, the new run is skipped.

## How long runs are kept

Each task keeps its last 100 runs with their output. You can change the number, set a number of days, or do both, in which case a run is deleted as soon as it exceeds either limit. Scheduled runs stay for at least an hour, so a task that runs every minute and keeps 10 runs still shows about 60. The last result of a task stays too, however old it is.

Old runs are deleted after each run of the task. The last 20 skipped runs are kept separately, so they don't push out real results.

## Pause all tasks

**Pause all tasks** keeps tasks from starting on their schedule, for example during a release or an incident. The switch of each task stays as it is.

![The page for pausing, with a choice of 15 minutes to 24 hours, until somebody resumes, or until a time](images/pause.png)

Commands that are already running continue, and people can still start tasks by hand. Scheduled runs that are waiting for a slot are skipped. While tasks are paused, every page shows a notice with a button to resume them. Runs that are missed during a pause don't start later.

A pause doesn't affect tasks that your application schedules in code.
