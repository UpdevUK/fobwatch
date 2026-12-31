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

/// Back up the files
#[derive(Debug, clap::Parser)]
#[command(name = "demo:backup")]
pub struct Backup {
    /// What the names of the files start with
    #[arg(long, default_value = "backup-")]
    prefix: String,
    /// Sign in, with another token than the usual one if you like
    #[arg(long, num_args = 0..=1)]
    login_token: Option<Option<String>>,
    /// What it is for
    #[arg(long)]
    note: Option<String>,
}

#[laravel::console::command]
impl Backup {
    async fn handle(self) -> laravel::Result<()> {
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, clap::ValueEnum)]
pub enum Format {
    Csv,
    #[value(alias = "xlsx")]
    Excel,
    #[value(hide = true)]
    Xml,
}

/// Write the orders to files
#[derive(Debug, clap::Parser)]
#[command(name = "demo:export")]
pub struct Export {
    /// The kind of file
    #[arg(long, value_enum, ignore_case = true)]
    format: Option<Format>,
    /// Other kinds beside it
    #[arg(long, value_enum)]
    also: Vec<Format>,
    /// The first lines of each file
    #[arg(long)]
    line: Vec<String>,
}

#[laravel::console::command]
impl Export {
    async fn handle(self) -> laravel::Result<()> {
        Ok(())
    }
}

/// Convert the files
#[derive(Debug, clap::Parser)]
#[command(name = "demo:convert")]
pub struct Convert {
    /// The kinds of keys to look for
    #[arg(long, value_enum)]
    key_types: Vec<Format>,
    /// Look for tokens, or only for some kinds
    #[arg(long, value_enum, num_args = 0..)]
    token_types: Option<Vec<Format>>,
    /// Pack the files, or only some kinds
    #[arg(long, value_enum, num_args = 0..)]
    pack: Option<Vec<Format>>,
    /// What stands between the columns
    #[arg(long, value_parser = [",", "\t", ""], default_value = ",")]
    separator: String,
    /// What else can stand there
    #[arg(long, value_parser = [",", "\t", ""])]
    others: Vec<String>,
}

#[laravel::console::command]
impl Convert {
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
        .add::<Long>()
        .add::<Backup>()
        .add::<Export>()
        .add::<Convert>();
}
