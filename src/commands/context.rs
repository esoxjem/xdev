use anyhow::Result;
use clap::Args;
use colored::Colorize;
use serde::Serialize;
use std::path::PathBuf;

use crate::config::{find_workspace, ProjectConfig};
use crate::output::{print_data, print_info, OutputFormat};
use crate::simulator::{self, Simulator};
use crate::xcode::schemes::{get_configurations, get_schemes, Scheme};

#[derive(Args)]
pub struct ContextArgs {
    /// Project directory
    #[arg(short, long)]
    pub project: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ContextResult {
    project_dir: String,
    workspace: Option<String>,
    schemes: Vec<Scheme>,
    configurations: Vec<String>,
    simulators: Vec<Simulator>,
    saved_config: Option<ProjectConfig>,
}

pub async fn run(args: ContextArgs, format: OutputFormat) -> Result<()> {
    let project_dir = args.project
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::current_dir().unwrap());

    print_info("Discovering project context...", format);

    // Find workspace
    let workspace = find_workspace(&project_dir)?;

    // Get schemes
    let schemes = if let Some(ref ws) = workspace {
        get_schemes(ws).await.unwrap_or_default()
    } else {
        Vec::new()
    };

    // Get configurations
    let configurations = if let Some(ref ws) = workspace {
        get_configurations(ws).await.unwrap_or_default()
    } else {
        vec!["Debug".to_string(), "Release".to_string()]
    };

    // Get simulators
    let simulators = simulator::list_simulators(Some("iOS"), true).await
        .unwrap_or_default();

    // Load saved config
    let saved_config = ProjectConfig::load(&project_dir)?;

    let result = ContextResult {
        project_dir: project_dir.display().to_string(),
        workspace: workspace.map(|w| w.display().to_string()),
        schemes,
        configurations,
        simulators,
        saved_config,
    };

    match format {
        OutputFormat::Human => {
            println!("\n{}", "PROJECT CONTEXT".bold());
            println!("{}", "═".repeat(50));

            println!("\n{}", "Directory:".dimmed());
            println!("  {}", result.project_dir);

            if let Some(ref ws) = result.workspace {
                println!("\n{}", "Workspace:".dimmed());
                println!("  {}", ws);
            }

            if !result.schemes.is_empty() {
                println!("\n{}", "Schemes:".dimmed());
                for scheme in &result.schemes {
                    println!("  {} {}", "•".blue(), scheme.name);
                }
            }

            println!("\n{}", "Configurations:".dimmed());
            for config in &result.configurations {
                println!("  {} {}", "•".blue(), config);
            }

            if !result.simulators.is_empty() {
                println!("\n{}", "iOS Simulators (available):".dimmed());
                for sim in result.simulators.iter().take(10) {
                    let state = match sim.state {
                        crate::simulator::SimulatorState::Booted => "(booted)".green(),
                        _ => "".normal(),
                    };
                    println!("  {} {} {} {}", "•".blue(), sim.name, sim.os_version.as_deref().unwrap_or(""), state);
                }
                if result.simulators.len() > 10 {
                    println!("  {} more...", format!("+ {}", result.simulators.len() - 10).dimmed());
                }
            }

            if let Some(ref config) = result.saved_config {
                println!("\n{}", "Saved Configuration (.xdev.json):".dimmed());
                if let Some(ref ws) = config.workspace {
                    println!("  {} {}", "Workspace:".dimmed(), ws);
                }
                if let Some(ref s) = config.scheme {
                    println!("  {} {}", "Scheme:".dimmed(), s);
                }
                if let Some(ref c) = config.configuration {
                    println!("  {} {}", "Configuration:".dimmed(), c);
                }
                if let Some(ref sim) = config.simulator {
                    println!("  {} {}", "Simulator:".dimmed(), sim);
                }
                if let Some(ref dev) = config.device {
                    println!("  {} {}", "Device:".dimmed(), dev);
                }
            } else {
                println!("\n{} No saved configuration. Run {} to save settings.",
                    "!".yellow(),
                    "xdev init".cyan()
                );
            }

            println!();
        }
        OutputFormat::Json => {
            print_data("CONTEXT", result, None, format);
        }
    }

    Ok(())
}
