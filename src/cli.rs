use clap::Parser;
use std::path::PathBuf;

#[derive(Parser, Debug)]
#[command(
    name = "basildm",
    author = "BasilDM Team",
    version = "0.1.0",
    about = "BasilDM: High-Performance Multi-Connection Download Accelerator in Rust (Inspired by IDM)"
)]
pub struct Cli {
    /// The URL of the file to download (optional: prompts if omitted)
    #[arg(required = false)]
    pub url: Option<String>,

    /// Output file or destination directory
    #[arg(short, long)]
    pub output: Option<PathBuf>,

    /// Number of concurrent connection threads (1-32)
    #[arg(short = 'c', long, default_value_t = 8)]
    pub connections: usize,

    /// Resume partially downloaded file if session exists
    #[arg(short, long, default_value_t = true)]
    pub resume: bool,

    /// Show detailed progress bars for each connection part
    #[arg(short = 'p', long, default_value_t = true)]
    pub parts: bool,

    /// Force terminal CLI mode
    #[arg(long)]
    pub cli: bool,

    /// Launch Graphical User Interface window
    #[arg(long)]
    pub gui: bool,
}
