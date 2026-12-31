//! What the shop does on a schedule. The commands only pretend, so that they can run anywhere.

use std::time::Duration;

use laravel::console::{Commands, Console, clap};
use tokio::time::sleep;

pub(crate) fn add(commands: &mut Commands) {
    commands
        .add::<Backup>()
        .add::<Clear>()
        .add::<Orders>()
        .add::<Rates>()
        .add::<Remind>()
        .add::<Sales>()
        .add::<Search>()
        .add::<crate::tasks::Create>();
}

/// Send the sales figures to somebody
#[derive(Debug, clap::Parser)]
#[command(name = "reports:sales")]
struct Sales {
    /// The email address that gets the report
    recipient: String,
    /// How many days to cover
    #[arg(long, default_value_t = 7)]
    days: u32,
    /// How the figures are sent
    #[arg(long, value_enum)]
    format: Option<Format>,
    /// Only these regions
    #[arg(long)]
    region: Vec<String>,
    /// The key of the sales system
    #[arg(long)]
    api_token: Option<String>,
    /// Do everything except sending it
    #[arg(long)]
    dry_run: bool,
}

#[derive(Debug, Clone, clap::ValueEnum)]
enum Format {
    /// A table in the email
    Table,
    /// An attached spreadsheet
    Spreadsheet,
}

#[laravel::console::command]
impl Sales {
    async fn handle(self, console: &mut Console) -> laravel::Result<()> {
        let system = if self.api_token.is_some() {
            "the sales system"
        } else {
            "the archive"
        };
        console.line(format!("Reading the last {} days from {system}...", self.days));
        let regions = if self.region.is_empty() {
            ["North", "East", "South", "West"].map(str::to_owned).to_vec()
        } else {
            self.region
        };
        for region in regions {
            sleep(Duration::from_secs(2)).await;
            console.line(format!("{region}: {} orders", region.len() * 37 % 23 + 4));
        }
        let format = match self.format {
            Some(Format::Spreadsheet) => "a spreadsheet",
            _ => "a table",
        };
        if self.dry_run {
            console.info(format!("{} would get {format}.", self.recipient));
        } else {
            console.success(format!("Sent {format} to {}.", self.recipient));
        }

        Ok(())
    }
}

/// Back up the database and upload it
#[derive(Debug, clap::Parser)]
#[command(name = "backups:database")]
struct Backup {
    /// How many backups to keep
    #[arg(long, default_value_t = 7)]
    keep: u32,
}

#[laravel::console::command]
impl Backup {
    async fn handle(self, console: &mut Console) -> laravel::Result<()> {
        console.line("Dumping 48 tables...");
        sleep(Duration::from_secs(6)).await;
        console.line("Compressed 3.1 GB to 412 MB.");
        sleep(Duration::from_secs(3)).await;
        console.line("Uploaded to the backup storage.");
        console.line(format!("Kept the last {} backups and deleted 1.", self.keep));

        Ok(())
    }
}

/// Delete temporary files that nobody uses any more
#[derive(Debug, clap::Parser)]
#[command(name = "files:clear")]
struct Clear {}

#[laravel::console::command]
impl Clear {
    async fn handle(self, console: &mut Console) -> laravel::Result<()> {
        console.line("Deleted 14 files.");

        Ok(())
    }
}

/// Fetch new orders from the shop
#[derive(Debug, clap::Parser)]
#[command(name = "orders:fetch")]
struct Orders {}

#[laravel::console::command]
impl Orders {
    async fn handle(self, console: &mut Console) -> laravel::Result<()> {
        let minute = i32::from(laravel::now().minute());
        console.line(format!("Fetched {} new orders.", minute * 7 % 5));

        Ok(())
    }
}

/// Fetch the exchange rates of the day
#[derive(Debug, clap::Parser)]
#[command(name = "rates:fetch")]
struct Rates {}

#[laravel::console::command]
impl Rates {
    async fn handle(self, console: &mut Console) -> laravel::Result<()> {
        console.line("Asking the bank...");
        sleep(Duration::from_secs(1)).await;

        // So that there is a failure to look at.
        Err(laravel::Error::msg("The bank didn't answer."))
    }
}

/// Email customers whose invoices are late
#[derive(Debug, clap::Parser)]
#[command(name = "invoices:remind")]
struct Remind {
    /// Only invoices that are this many days late
    #[arg(long, default_value_t = 7)]
    after: u32,
}

#[laravel::console::command]
impl Remind {
    async fn handle(self, console: &mut Console) -> laravel::Result<()> {
        console.line(format!(
            "Found 23 invoices that are more than {} days late.",
            self.after
        ));
        sleep(Duration::from_secs(2)).await;
        console.line("Queued 23 emails.");

        Ok(())
    }
}

/// Build the search index again
#[derive(Debug, clap::Parser)]
#[command(name = "search:rebuild")]
struct Search {
    /// What to index
    index: String,
}

#[laravel::console::command]
impl Search {
    async fn handle(self, console: &mut Console) -> laravel::Result<()> {
        for part in 1..=10 {
            sleep(Duration::from_secs(3)).await;
            console.line(format!("Indexed {},000 {}.", part * 2, self.index));
        }

        Ok(())
    }
}
