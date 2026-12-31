# Schedules

The form asks how often a task runs, on which days, and in which time zone. **Daily**, **Weekly**, **Monthly**, **Quarterly** and **Yearly** fill it in with a common schedule that you can then change.

![The options for the schedule of a task: set times, hourly, every few minutes or cron, and below them the days](images/form-when.png)

## How often

| Option | What you enter | Example |
|---|---|---|
| At set times | One or more times of the day | `08:30, 17:00` |
| Every hour | The minutes of the hour | `0, 30` runs on the hour and at half past |
| Every few minutes | 1, 2, 3, 4, 5, 6, 10, 12, 15, 20 or 30 | 15 runs at :00, :15, :30 and :45 |
| With a cron expression | Five fields | `0 8 * * MON-FRI` |

**Every few minutes** only takes numbers that divide an hour evenly. For "every 45 minutes", list the times under **At set times**: `00:00, 00:45, 01:30` and so on to `23:15`. The cron step `*/45` doesn't do it, because it starts again every hour.

## Which days

Choose days of the week or days of the month, for example 1 and 15. There are two more options for the end of a month, **The last day** and **The last day from Monday to Friday**, which you can combine with other days.

A month without the chosen day is skipped, so a task on the 31st doesn't run in April.

**Only in some months** and **Only at some times of the day** narrow the schedule further. "Between 09:00 and 17:30" includes both times, and the end can be after midnight, as in "between 22:00 and 04:00". **Not between** is the opposite. Use it to keep a task away from a nightly backup, for example.

## Cron expressions

The five fields are minute, hour, day of the month, month and day of the week. Numbers, `*`, lists, ranges and steps work as usual. These work as well:

| Expression | Runs |
|---|---|
| `0 8 * JAN,JUL MON` | At 08:00 on Mondays in January and July |
| `0 6 L * *` | At 06:00 on the last day of the month |
| `0 6 LW * *` | At 06:00 on the last day of the month from Monday to Friday |
| `0 6 15W * *` | At 06:00 on the weekday nearest to the 15th |
| `0 6 * * MON#1` | At 06:00 on the first Monday of the month |
| `0 6 * * 5L` | At 06:00 on the last Friday of the month |
| `@hourly`, `@daily`, `@weekly`, `@monthly`, `@yearly` | At the start of each hour, day, week (Sunday), month or year |

If both the day of the month and the day of the week are set, the task runs on days that match either one, as in cron itself. `0 8 1 * MON` runs on the first of the month and on every Monday.

A `?` in one of the two day fields means the same as `*`. Some things that other tools accept aren't supported:

- seconds as a sixth field
- ranges that go backwards, such as `5-1` or `FRI-MON`
- steps that are too large for their field, such as `*/24` for the hours. Write `0 0 * * *` instead of `0 */24 * * *`.

## Time zones

Every task has its own time zone. New tasks start with the one in `FOBWATCH_TIMEZONE`, which is UTC unless you set it.

The list of tasks, the page of a task and the page of a run show times in the task's time zone, and name it if it differs from `FOBWATCH_TIMEZONE`. **History** and **Upcoming** list many tasks together, so they use `FOBWATCH_TIMEZONE` for all of them. **Upcoming** adds the task's own time where it differs.

### When the clocks change

- In spring, the clocks skip an hour. A run scheduled in that hour moves forward by the same amount: in London, 01:30 becomes 02:30 that day.
- In autumn, one hour repeats. A task with set times runs only the first time. A task that runs every hour or every few minutes keeps running through both.

The lists of next runs mark these, for example with "moved from 01:30 because the clocks change".

## Schedules that never run

A task can't be saved if its schedule has no run in the next four years, which catches dates such as 30 February. For a task that you only want to run by hand, enter any time and untick **Start it at these times**.

## Upcoming runs

**Upcoming** in the menu shows what will run on a day, or over three days:

![The page Upcoming runs for one day, with frequent tasks grouped at the top and the others by hour](images/upcoming.png)

A task with more than 12 runs a day gets a single line. Tasks that your application schedules in code are listed too, marked "In code". You can't change those on the pages.

## Missed runs

If the scheduler was stopped when a task was due, that run is missed and doesn't start later. The task runs again at its next scheduled time. After an outage, open the tasks that matter and press **Run now**.
