# Import and export

You can set up tasks in one environment and move them to another, for example from staging to production.

## Export

**Export all tasks**, below the list of tasks, downloads them as a JSON file. You can't export a single task. From the command line:

```sh
laravel fobwatch:export tasks.json
```

The file has the settings of every task, except:

- the values of [secret arguments](access.md#secrets)
- the Slack webhook URLs

The history isn't in it either. You can keep the file in version control, but it does contain email addresses and phone numbers.

## Import

**Import tasks** reads the file and shows what would change. Nothing is saved until you confirm:

![The preview of an import: one task with changes, old values struck through, and one new task](images/import.png)

- Tasks are matched by an ID in the file, so importing a later export updates the same tasks, even if their descriptions have changed. The settings in the file replace the ones here.
- New tasks are switched off, so that you can check them first. Tick **Switch on the new tasks that are on in the file** if you don't need that.
- Existing tasks stay on or off as they are.
- Tasks that aren't in the file don't change. An import never deletes anything.
- If a secret is missing, the preview has a field for it. An existing task keeps the value it has. A new task can't be imported without the value if its command needs it. If the command doesn't, the task is imported but stays off.

The import saves all the ticked tasks or none of them. If somebody changes a task while you're reading the preview, you get a new preview before anything is saved. The command does the same and asks again.

From the command line:

```sh
laravel fobwatch:import tasks.json --dry-run
laravel fobwatch:import tasks.json
```

[Console commands](commands.md#fobwatchimport) lists the options.

The page accepts files of up to 1 MB. If a file has several hundred tasks, the preview may need more fields than the page allows, and it asks you to split the file or use the command. The command has no limit.

Files from Laravel Totem have a different format and can't be imported. [Coming from Totem](from-totem.md#move-your-tasks) shows another way.
