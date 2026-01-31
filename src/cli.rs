use clap::{Parser, Subcommand};

use crate::commands::{
    apps::AppsArgs, build::BuildArgs, clean::CleanArgs, context::ContextArgs,
    device::DeviceCommand, init::InitArgs, logs::LogsArgs, project::ProjectCommand,
    run::RunArgs, simulator::SimulatorCommand, stop::StopArgs, test::TestArgs,
    ui::UiCommand,
};

/// iOS/macOS development CLI - replaces xcodebuild, simctl, and devicectl
#[derive(Parser)]
#[command(name = "xdev")]
#[command(author, version, about, long_about = None)]
#[command(after_help = "Type 'xdev <command> --help' for detailed help.\nFull documentation: https://github.com/example/xdev")]
pub struct Cli {
    /// Output as JSON (NDJSON for streaming)
    #[arg(short, long, global = true)]
    pub json: bool,

    /// Path to JSON config file with project settings
    #[arg(short, long, global = true)]
    pub config: Option<String>,

    #[command(subcommand)]
    pub command: Commands,
}

#[derive(Subcommand)]
pub enum Commands {
    /// Save project settings (workspace, scheme, target)
    Init(InitArgs),

    /// Show workspace, schemes, simulators, and build configs
    Context(ContextArgs),

    /// Build the project for simulator, device, or macOS
    Build(BuildArgs),

    /// Build and launch the app on simulator, device, or macOS
    Run(RunArgs),

    /// Run unit and UI tests
    Test(TestArgs),

    /// Clean build artifacts and Xcode caches
    Clean(CleanArgs),

    /// Stop a running app
    Stop(StopArgs),

    /// Stream real-time logs from a running app
    Logs(LogsArgs),

    /// List running apps launched by xdev
    Apps(AppsArgs),

    /// Manage simulators (list, boot, create, delete, runtime)
    #[command(subcommand)]
    Simulator(SimulatorCommand),

    /// Manage physical devices (list, install, uninstall, launch)
    #[command(subcommand)]
    Device(DeviceCommand),

    /// Project tools (create, schemes, configs, packages)
    #[command(subcommand)]
    Project(ProjectCommand),

    /// UI automation (iOS simulator)
    #[command(subcommand)]
    Ui(UiCommand),
}
