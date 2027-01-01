# Settings

Set these in the `.env` file or in the environment of the server:

| Variable | Default | What it does |
|---|---|---|
| `FOBWATCH_PATH` | `fobwatch` | The path of the pages |
| `FOBWATCH_TIMEZONE` | `UTC` | The time zone of new tasks, and of all times that don't belong to a single task. Use a name such as `Europe/London` |
| `FOBWATCH_SERVER` | The host name | The name of this server on the pages. Two servers must not have the same name, and capital letters make no difference |
| `FOBWATCH_MAX_PARALLEL` | `10` | How many commands one server runs at the same time |
| `FOBWATCH_PICKUP_SECONDS` | `2` | How often the scheduler checks for manual runs, up to 30. With `0` it checks once a minute, see [containers](deployment.md#containers) |
| `FOBWATCH_OUTPUT_KB` | `256` | How much output is kept for each run, up to 8192. The beginning of longer output is cut off |
| `FOBWATCH_KEEP_ONE_OFF_DAYS` | `90` | How many days one-off runs stay in the history. `0` keeps them for ever |

If a value is invalid, the application stops at startup with a message that names the setting. If `FOBWATCH_PATH` is already the path of another page, the message says that a route is registered twice.

You can also set them in code, which overrides the environment:

```rust
use fobwatch::{Fobwatch, FobwatchConfig};
use laravel::Application;

Application::configure()
    .with_providers(|providers| {
        providers.add(Fobwatch::new().allow_commands(["reports:*"]));
    })
    .with_config(|config, _| {
        config.section_mut::<FobwatchConfig>().path = "admin/schedule".into();
    });
```

The allowed commands and the access to the pages are set on the provider, as described in [Access](access.md).

Fobwatch also uses these settings of your application:

- `APP_KEY` encrypts arguments and Slack webhook URLs. [Deployment](deployment.md#the-application-key) explains what to do when it changes.
- `APP_URL` is the start of the links in messages.
- `APP_LOCALE` sets the language. The pages are in English. Most of their text goes through Laravel's translations, so your application can add other languages in its `lang` folder. Schedules in words, dates and the output of the console commands are always in English. The layout always runs from left to right, so it doesn't suit languages such as Arabic.
