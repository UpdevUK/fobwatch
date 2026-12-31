//! Commands of an application that uses Fobwatch.

use laravel::console::{Commands, Console, clap};

/// Send the sales report
#[derive(Debug, clap::Parser)]
#[command(name = "demo:report")]
pub struct Report {
    /// Who receives it
    recipient: String,
    /// How many days to cover
    #[arg(long, default_value_t = 7)]
    days: u32,
    /// Only pretend
    #[arg(long)]
    dry_run: bool,
    /// The key of the sales system
    #[arg(long)]
    api_token: Option<String>,
}

#[laravel::console::command]
impl Report {
    async fn handle(self, console: &mut Console) -> laravel::Result<()> {
        console.line(format!("{self:?}"));
        Ok(())
    }
}

/// Clear old files
#[derive(Debug, clap::Parser)]
#[command(name = "demo:clear")]
pub struct Clear {}

#[laravel::console::command]
impl Clear {
    async fn handle(self, console: &mut Console) -> laravel::Result<()> {
        console.line("Cleared.");
        Ok(())
    }
}

/// Take a while
#[derive(Debug, clap::Parser)]
#[command(name = "demo:slow")]
pub struct Slow {}

#[laravel::console::command]
impl Slow {
    async fn handle(self) -> laravel::Result<()> {
        laravel::task::sleep(std::time::Duration::from_secs(30)).await;
        Ok(())
    }
}

/// End with an exit code
#[derive(Debug, clap::Parser)]
#[command(name = "demo:exit")]
pub struct Exit {
    /// The exit code
    code: u8,
}

#[laravel::console::command]
impl Exit {
    async fn handle(self) -> laravel::Result<()> {
        Err(laravel::Error::msg(format!("exit code {}", self.code)))
    }
}

/// Print a lot
#[derive(Debug, clap::Parser)]
#[command(name = "demo:long")]
pub struct Long {}

#[laravel::console::command]
impl Long {
    async fn handle(self) -> laravel::Result<()> {
        Ok(())
    }
}

pub fn add(commands: &mut Commands) {
    commands
        .add::<Report>()
        .add::<Clear>()
        .add::<Slow>()
        .add::<Exit>()
        .add::<Long>();
}
