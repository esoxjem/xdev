use anyhow::{Context, Result};
use clap::Args;
use colored::Colorize;
use serde::Serialize;
use std::path::PathBuf;

use crate::config::{find_workspace, ProjectConfig};
use crate::output::{print_data, print_info, print_success, OutputFormat};
use crate::simulator;
use crate::xcode::schemes::get_schemes;

#[derive(Args)]
pub struct InitArgs {
    /// Project directory (defaults to current)
    #[arg(short, long)]
    pub project: Option<String>,

    /// Path to .xcworkspace or .xcodeproj
    #[arg(short, long)]
    pub workspace: Option<String>,

    /// Scheme name
    #[arg(short, long)]
    pub scheme: Option<String>,

    /// Build configuration (Debug/Release)
    #[arg(short = 'C', long)]
    pub configuration: Option<String>,

    /// Simulator name or UDID
    #[arg(short = 'S', long)]
    pub simulator: Option<String>,

    /// Device name or UDID (use 'My Mac' for macOS)
    #[arg(short = 'D', long)]
    pub device: Option<String>,

    /// Re-initialize even if already configured
    #[arg(short, long)]
    pub force: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct InitResult {
    config_path: String,
    workspace: Option<String>,
    scheme: Option<String>,
    configuration: Option<String>,
    simulator: Option<String>,
    device: Option<String>,
}

pub async fn run(args: InitArgs, format: OutputFormat) -> Result<()> {
    let project_dir = args.project
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::current_dir().unwrap());

    // Check if already initialized
    if ProjectConfig::exists(&project_dir) && !args.force {
        if format == OutputFormat::Human {
            println!(
                "{} Project already initialized. Use {} to re-initialize.",
                "!".yellow(),
                "--force".cyan()
            );
        }
        return Ok(());
    }

    print_info("Initializing project...", format);

    // Discover or use provided workspace
    let workspace = if let Some(ws) = &args.workspace {
        Some(ws.clone())
    } else {
        find_workspace(&project_dir)?
            .map(|p| p.display().to_string())
    };

    // Discover or use provided scheme
    let scheme = if let Some(s) = &args.scheme {
        Some(s.clone())
    } else if let Some(ref ws) = workspace {
        let schemes = get_schemes(&PathBuf::from(ws)).await?;
        schemes.first().map(|s| s.name.clone())
    } else {
        None
    };

    // Resolve simulator if provided by name
    let simulator = if let Some(sim_name) = &args.simulator {
        if let Some(sim) = simulator::find_simulator(sim_name).await? {
            Some(sim.udid)
        } else {
            Some(sim_name.clone())
        }
    } else {
        None
    };

    // Build config
    let config = ProjectConfig {
        workspace: workspace.clone(),
        scheme: scheme.clone(),
        configuration: args.configuration.clone().or(Some("Debug".to_string())),
        simulator: simulator.clone(),
        device: args.device.clone(),
        derived_data_path: None,
        updated_at: Some(chrono::Utc::now().to_rfc3339()),
    };

    // Save config
    let config_path = config.save(&project_dir)
        .context("Failed to save project config")?;

    let result = InitResult {
        config_path: config_path.display().to_string(),
        workspace,
        scheme,
        configuration: config.configuration,
        simulator,
        device: args.device,
    };

    match format {
        OutputFormat::Human => {
            print_success(&format!("Project initialized: {}", config_path.display()), format);

            if let Some(ref ws) = result.workspace {
                println!("  {} {}", "Workspace:".dimmed(), ws);
            }
            if let Some(ref s) = result.scheme {
                println!("  {} {}", "Scheme:".dimmed(), s);
            }
            if let Some(ref c) = result.configuration {
                println!("  {} {}", "Configuration:".dimmed(), c);
            }
            if let Some(ref sim) = result.simulator {
                println!("  {} {}", "Simulator:".dimmed(), sim);
            }
            if let Some(ref dev) = result.device {
                println!("  {} {}", "Device:".dimmed(), dev);
            }

            println!("\n{}", "You can now run:".dimmed());
            println!("  {} - Build the project", "xdev build".cyan());
            println!("  {} - Build and run on simulator/device", "xdev run".cyan());
            println!("  {} - Run tests", "xdev test".cyan());
        }
        OutputFormat::Json => {
            print_data("INIT", result, Some("Project initialized"), format);
        }
    }

    Ok(())
}
