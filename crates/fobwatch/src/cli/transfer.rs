use std::path::PathBuf;

use laravel::console::{Console, clap};

use super::operator;
use crate::transfer::{self, Action, Choices, Plan, Step};

/// Write all tasks to a file, to import them in another environment
#[derive(Debug, clap::Parser)]
#[command(name = "fobwatch:export")]
pub(super) struct Export {
    /// The file to write. Without it, the tasks are printed
    file: Option<PathBuf>,
}

#[laravel::console::command]
impl Export {
    async fn handle(self, console: &mut Console) -> laravel::Result<()> {
        let tasks = transfer::export().await?.map_err(laravel::Error::msg)?;
        let Some(file) = self.file else {
            console.line(tasks.trim_end());
            return Ok(());
        };
        tokio::fs::write(&file, tasks)
            .await
            .map_err(|error| laravel::Error::msg(format!("{} can't be written: {error}.", file.display())))?;
        console.success(format!("The tasks are in {}.", file.display()));

        Ok(())
    }
}

/// Create and change tasks as a file from `fobwatch:export` says
///
/// It shows what will change first. Then it saves all of it, or nothing. New tasks stay off, and tasks that are here
/// already stay on or off as they are. Tasks that aren't in the file stay as they are.
#[derive(Debug, clap::Parser)]
#[command(name = "fobwatch:import")]
pub(super) struct Import {
    /// The file to read
    file: PathBuf,
    /// Switch new tasks on if they were on where the file comes from. One that lacks a secret stays off
    #[arg(long)]
    enable: bool,
    /// Leave out the tasks that can't be saved, and import the others
    #[arg(long)]
    skip_problems: bool,
    /// Only show what would change
    #[arg(long)]
    dry_run: bool,
}

#[laravel::console::command]
impl Import {
    async fn handle(self, console: &mut Console) -> laravel::Result<()> {
        let text = tokio::fs::read_to_string(&self.file)
            .await
            .map_err(|error| laravel::Error::msg(format!("{} can't be read: {error}.", self.file.display())))?;
        let file = transfer::read(&text).map_err(laravel::Error::msg)?;
        let choices = Choices {
            enable: self.enable,
            ..Choices::default()
        };
        let mut plan = Plan::new(&file, &choices).await?;
        let ready = loop {
            let Some(ready) = self.ask(&plan, console).await? else {
                return Ok(());
            };
            let (renewed, same) = plan.renewed(&file, &choices).await?;
            plan = renewed;
            if same {
                break ready;
            }
            console.new_line();
            console.warn("Somebody has changed tasks in the meantime. The import would now do this:");
        };

        match plan.carry_out(&ready, &operator()).await? {
            Ok(done) => console.success(format!("{} created, {} changed.", tasks(done.created), done.updated)),
            Err((place, problems)) => {
                let messages: Vec<&str> = problems.iter().map(|problem| problem.message.as_str()).collect();
                return Err(laravel::Error::msg(format!(
                    "Nothing was imported, because the application refused “{}”: {}",
                    plan.0[place].name,
                    messages.join(" ")
                )));
            }
        }

        Ok(())
    }
}

impl Import {
    /// Shows a plan, and returns the places of the tasks to import. None if there is nothing to do or nobody wants it.
    async fn ask(&self, plan: &Plan, console: &mut Console) -> laravel::Result<Option<Vec<usize>>> {
        for step in &plan.0 {
            describe(step, console);
        }

        let broken = plan.0.iter().filter(|step| !step.problems.is_empty()).count();
        let ready: Vec<usize> = plan
            .0
            .iter()
            .filter(|step| step.is_ready())
            .map(|step| step.place)
            .collect();
        console.new_line();
        if broken > 0 && !self.skip_problems {
            return Err(laravel::Error::msg(format!(
                "Nothing was imported, because {} can't be saved. Fix the problems above, import the file on the page to fill in secrets, or leave these tasks out with --skip-problems.",
                tasks(broken)
            )));
        }
        if ready.is_empty() {
            console.info("There is nothing to import.");
            return Ok(None);
        }
        if self.dry_run {
            console.info(format!("{} would be imported.", tasks(ready.len())));
            return Ok(None);
        }
        let wanted = console
            .confirm(format!("Import {}?", tasks(ready.len())))
            .default(true)
            .await?;
        if !wanted {
            console.info("Nothing is imported.");
        }

        Ok(wanted.then_some(ready))
    }
}

/// Says what an import would do with a task.
fn describe(step: &Step, console: &mut Console) {
    let action = match step.action {
        _ if !step.problems.is_empty() => "Problem",
        Action::Create => "New",
        Action::Update(_) => "Change",
        Action::Keep => "Same",
        Action::Nothing => return,
    };
    console.line(format!("{action:<8} {}", step.name));
    for problem in &step.problems {
        console.line(match &problem.argument {
            Some(argument) => format!("         {argument}: {}", problem.message),
            None => format!("         {}", problem.message),
        });
    }
    if step.problems.is_empty() {
        for change in &step.changes {
            match &change.from {
                Some(from) => console.line(format!("         {}: {from} → {}", change.what, change.to)),
                // The name of a new task is there already.
                None if change.to == step.name => continue,
                None => console.line(format!("         {}: {}", change.what, change.to)),
            };
        }
        for missing in &step.missing {
            console.line(format!("         The file leaves out a value: {}", missing.label));
        }
    }
}

fn tasks(count: usize) -> String {
    if count == 1 {
        "1 task".to_owned()
    } else {
        format!("{count} tasks")
    }
}
