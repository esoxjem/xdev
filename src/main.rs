mod cli;
mod commands;
mod config;
mod device;
mod output;
mod simulator;
mod ui;
mod xcode;

use anyhow::Result;
use clap::Parser;
use cli::{Cli, Commands};

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();
    let output_format = if cli.json {
        output::OutputFormat::Json
    } else {
        output::OutputFormat::Human
    };

    let result = match cli.command {
        Commands::Init(args) => commands::init::run(args, output_format).await,
        Commands::Context(args) => commands::context::run(args, output_format).await,
        Commands::Build(args) => commands::build::run(args, output_format).await,
        Commands::Run(args) => commands::run::run(args, output_format).await,
        Commands::Test(args) => commands::test::run(args, output_format).await,
        Commands::Clean(args) => commands::clean::run(args, output_format).await,
        Commands::Stop(args) => commands::stop::run(args, output_format).await,
        Commands::Logs(args) => commands::logs::run(args, output_format).await,
        Commands::Apps(args) => commands::apps::run(args, output_format).await,
        Commands::Simulator(cmd) => commands::simulator::run(cmd, output_format).await,
        Commands::Device(cmd) => commands::device::run(cmd, output_format).await,
        Commands::Project(cmd) => commands::project::run(cmd, output_format).await,
        Commands::Ui(cmd) => commands::ui::run(cmd, output_format).await,
    };

    if let Err(e) = result {
        output::print_error(&e, output_format);
        std::process::exit(1);
    }

    Ok(())
}
