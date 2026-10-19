mod chunk;
mod cli;
mod downloader;
mod gui;
mod state;

use clap::Parser;
use cli::Cli;
use downloader::{DownloadOptions, Downloader};
use std::io::Write;

fn main() -> anyhow::Result<()> {
    // Enable ANSI terminal colors on Windows
    #[cfg(windows)]
    let _ = console::set_colors_enabled(true);

    let cli = Cli::parse();

    // Launch GUI if explicitly requested OR when launched without URL (double-clicked)
    if cli.gui || (cli.url.is_none() && !cli.cli) {
        if let Err(e) = gui::launch_gui() {
            eprintln!("Failed to launch GUI: {:#}", e);
        }
        return Ok(());
    }

    // Otherwise, run CLI mode inside Tokio runtime
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;

    rt.block_on(run_cli(cli))
}

async fn run_cli(cli: Cli) -> anyhow::Result<()> {
    print_banner();

    let is_interactive = cli.url.is_none();

    let url = match cli.url {
        Some(u) => u,
        None => {
            println!("\x1b[1;33m[?] Paste the download URL:\x1b[0m");
            print!("> ");
            let _ = std::io::stdout().flush();
            let mut input = String::new();
            std::io::stdin().read_line(&mut input)?;
            let trimmed = input.trim().trim_matches('"').trim_matches('\'').to_string();
            if trimmed.is_empty() {
                println!("\x1b[1;31m[!] No URL entered. Exiting...\x1b[0m");
                return Ok(());
            }
            trimmed
        }
    };

    let connections = if is_interactive {
        println!("\x1b[1;33m[?] Number of connections [1-32] (Press Enter for 8):\x1b[0m");
        print!("> ");
        let _ = std::io::stdout().flush();
        let mut input = String::new();
        std::io::stdin().read_line(&mut input)?;
        let trimmed = input.trim();
        if trimmed.is_empty() {
            8
        } else {
            trimmed.parse::<usize>().unwrap_or(8)
        }
    } else {
        cli.connections
    };

    let downloader = Downloader::new()?;

    let options = DownloadOptions {
        url,
        output: cli.output,
        connections,
        resume: cli.resume,
        show_chunks: cli.parts,
    };

    let result = downloader.start_download(options).await;
    if let Err(ref e) = result {
        println!("\x1b[1;31m[!] Download failed: {:?}\x1b[0m", e);
    }

    if is_interactive {
        println!("\x1b[1;32mPress Enter to close this window...\x1b[0m");
        let mut exit_buf = String::new();
        let _ = std::io::stdin().read_line(&mut exit_buf);
    }

    result
}

fn print_banner() {
    println!(
        "\x1b[1;36m
  ____             _ _ _____  __  __ 
 |  _ \\           (_) |  __ \\|  \\/  |
 | |_) | __ _ ___  _| | |  | | \\  / |
 |  _ < / _` / __| | | |  | | |\\/| |
 | |_) | (_| \\__ \\ | | |__| | |  | |
 |____/ \\__,_|___/_|_|_____/|_|  |_|
 \x1b[0m\x1b[1;33m>>> Basil Download Manager v0.1 (Rust Accelerator) <<<\x1b[0m\n"
    );
}
