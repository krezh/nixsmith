use clap::{Args, Parser, Subcommand};
use nixsmith_core::PushName;

/// Look at builds, start them, and push finished results.
#[derive(Parser)]
#[command(
    name = "nixsmith",
    version,
    after_help = "Set NIXSMITH_TOKEN to use a push token instead of a login, such as in CI.\n\
                  The exit code is 1 if a build that was waited for did not succeed, and 2 for \
                  other problems."
)]
pub struct Arguments {
    /// The address of the server. Without it, the one of the last login
    #[arg(long, global = true, env = "NIXSMITH_SERVER", value_name = "ADDRESS")]
    pub server: Option<String>,
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Subcommand)]
pub enum Command {
    /// Log in with your browser
    Login {
        /// Such as https://ci.example.org. Without it, the server of the last login
        address: Option<String>,
        /// Only print the address, without opening the browser
        #[arg(long)]
        no_browser: bool,
    },
    /// End the login on this machine
    Logout,
    /// List the repos and their newest builds
    Repos {
        #[command(flatten)]
        format: Format,
    },
    /// List the caches and what was pushed to them
    Caches {
        #[command(flatten)]
        format: Format,
    },
    /// List builds, newest first
    Builds {
        #[command(flatten)]
        filter: Filter,
        #[command(flatten)]
        format: Format,
    },
    /// Show a build and its outputs
    Show {
        build: i64,
        /// Wait until it has ended
        #[arg(long)]
        wait: bool,
        #[command(flatten)]
        format: Format,
    },
    /// Print a log
    Log {
        build: i64,
        /// An output such as laptop, a .drv file, or "evaluation". Without it, the first that failed
        output: Option<String>,
        /// Print new lines until it is finished
        #[arg(long, short)]
        follow: bool,
    },
    /// Build a branch or commit that is already pushed
    Start {
        repo: String,
        /// Without it, the default branch
        reference: Option<String>,
        /// Wait until it has ended
        #[arg(long)]
        wait: bool,
        #[command(flatten)]
        format: Format,
    },
    /// Stop a build
    Cancel {
        build: i64,
        #[command(flatten)]
        format: Format,
    },
    /// Try a build again that failed or was cancelled
    Retry {
        build: i64,
        /// Wait until it has ended
        #[arg(long)]
        wait: bool,
        #[command(flatten)]
        format: Format,
    },
    /// Send finished results to a cache, with everything they refer to. Never builds anything
    Push(Push),
}

#[derive(Args)]
pub struct Format {
    /// Print what the server says as JSON
    #[arg(long)]
    pub json: bool,
}

#[derive(Args)]
pub struct Filter {
    #[arg(long)]
    pub repo: Option<String>,
    #[arg(long)]
    pub branch: Option<String>,
    #[arg(long, value_name = "NUMBER")]
    pub pull_request: Option<u64>,
    /// One or several of queued, evaluating, building, succeeded, failed, cancelled, not_allowed
    #[arg(long, value_delimiter = ',')]
    pub state: Vec<String>,
    /// In the title, the commit or the branch
    #[arg(long, value_name = "TEXT")]
    pub search: Option<String>,
    /// At most 100
    #[arg(long, default_value_t = 20)]
    pub limit: u16,
    /// Only builds that are older than this one
    #[arg(long, value_name = "BUILD")]
    pub before: Option<i64>,
}

#[derive(Args)]
pub struct Push {
    pub cache: String,
    /// Paths such as ./result, or flake outputs such as .#hello
    #[arg(required_unless_present = "forget")]
    pub results: Vec<String>,
    /// Clean-up always keeps the newest push of a name
    #[arg(long)]
    pub name: Option<PushName>,
    /// Push nothing, and let clean-up remove what was pushed with this name
    #[arg(long, value_name = "NAME", conflicts_with_all = ["results", "name", "json"])]
    pub forget: Option<PushName>,
    /// Print the result as JSON
    #[arg(long)]
    pub json: bool,
}
