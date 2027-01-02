# Access

Anyone who can open the pages can run every command you allow, with any arguments. Treat access to them like shell access to the server.

## Users of the application

`access` takes a method of a policy. This one expects an `is_admin` column in your `users` table and in your `User` model, which a new application doesn't have. The second argument returns the name to show for the person, for example in "by Amira Khan":

```rust,ignore
use crate::models::User;
use fobwatch::Fobwatch;
use laravel::auth::policy;

pub struct SchedulePolicy;

#[policy]
impl SchedulePolicy {
    pub fn manage(user: &User) -> bool {
        user.is_admin
    }
}

let fobwatch = Fobwatch::new()
    .allow_commands(["reports:*"])
    .access(SchedulePolicy::manage, |user: &User| user.name.clone());
```

A migration like this one adds the column:

```rust,ignore
use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .alter("users", |table| {
            table.boolean("is_admin").default(false);
        })
        .await
}
```

In the model, put `#[default]` above the field. Without it, code that creates users has to set `is_admin` every time.

```rust,ignore
#[default]
pub is_admin: bool,
```

Nobody is an admin yet, so set the first one in the database:

```sql
update users set is_admin = true where email = 'amira@example.com';
```

The policy can live in `src/policies` or in `src/app.rs`. `Fobwatch::new()` goes into `with_providers`, as in the [installation](installation.md#register-it).

Guests are redirected to your login page, which is the handler marked with `#[laravel::auth::page(login)]`. If there is none, they get a 401. Users that the policy refuses get a 403.

There is only one level of access: anyone who can see the tasks can also change them.

## Behind an authenticating proxy

If a proxy in front of the application logs people in, use `access_when`. The function returns the person's name, or `None` to refuse the request:

```rust
use fobwatch::Fobwatch;

let fobwatch = Fobwatch::new()
    .allow_commands(["reports:*"])
    .access_when(|request| request.header("x-forwarded-user").map(str::to_owned));
```

This is only safe if the proxy strips the header from incoming requests, and if nobody can reach the application without going through the proxy.

If the proxy only forwards certain paths, it needs `/vendor/fobwatch` as well as `/fobwatch`. The stylesheet and the script are there, whatever `FOBWATCH_PATH` is.

## Password confirmation

`middleware` puts your own middleware in front of all the pages. This one asks signed-in users for their password before the pages open, and then not again for three hours:

```rust
use fobwatch::Fobwatch;
use laravel::auth::RequirePassword;

let fobwatch = Fobwatch::new()
    .allow_commands(["reports:*"])
    .middleware(RequirePassword::default());
```

Your application needs a page for it, marked with `#[laravel::auth::page(confirm_password)]`, or the pages answer with a 423. [Laravel's documentation](https://laravel.com/rust/docs/authentication#password-confirmation) shows how to write one.

Middleware runs before the access check, so you still need `access` or `access_when`.

## Default access

If you set neither `access` nor `access_when`, the pages open in the `local` environment and answer with a 403 everywhere else. Changes made this way are recorded as "a developer".

## Commands

No command can be scheduled until you allow it. `*` is a wildcard for any characters:

```rust
use fobwatch::Fobwatch;

// Every command of the application except these.
let fobwatch = Fobwatch::new()
    .allow_commands(["*"])
    .except_commands(["migrate*", "db:*", "key:*"]);
```

It's safer to name the commands that people need. With `*`, every command that somebody adds later is allowed too.

Some commands have their own rules:

- Commands that are hidden from `list` aren't matched by a pattern. Allow them by their full name.
- `queue:work` needs its full name too. Its task must set `stop_when_empty` or `max_time`, because the command would never end otherwise.
- `serve`, `reverb:start`, `list`, `help`, `schedule:*` and Fobwatch's own commands can't be allowed, whatever the patterns say.
- Commands with subcommands can't be scheduled, and neither can commands with an option that takes several values at a time, such as `--range 1 5`.

If you stop allowing a command, its tasks stay but no longer start. Each attempt is in the history, with the reason.

## Secrets

An argument is a secret if one of the words in its name is `password`, `passwd`, `passphrase`, `secret`, `token`, `key`, `apikey`, `credential`, `credentials` or `webhook`. That includes `--api-key`, but not `--keyboard`. You can add words with `secret_arguments`:

```rust
use fobwatch::Fobwatch;

let fobwatch = Fobwatch::new()
    .allow_commands(["payments:*"])
    .secret_arguments(["pin"]);
```

This covers `--pin` and `--card-pin`.

Secrets are shown as `(hidden)` on the pages, in messages and in `fobwatch:list`, and exports leave them out.

The arguments of a task are encrypted in the database with your `APP_KEY`. The history also stores the command line of each run, and that isn't encrypted. It has every value except the secrets, so if an argument holds something like a customer's address, add its name to `secret_arguments` before you use it.

Fobwatch can't hide a secret from the server's process list, where other users can see a command's arguments while it runs, or from the output if the command prints it.
