# Changelog

Before 1.0, a minor version can change the API. New versions bring migrations for the tables if they need them, so run `migrate` after every update.

## 0.1.0

The first release.

- Pages to create, change, pause and run tasks, with a form for the arguments of each command.
- Schedules at set times, in intervals or as cron expressions, each in its own time zone.
- A history of all runs with their output, which also shows the output of a command while it runs.
- Time limits, a button to stop a run, and runs that never overlap.
- Messages about results by email, text message and Slack.
- Import and export with a preview.
- `fobwatch:list`, `fobwatch:pause`, `fobwatch:resume`, `fobwatch:export` and `fobwatch:import`.
- Several servers on one database: SQLite, PostgreSQL, MySQL or MariaDB.
