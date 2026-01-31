use anyhow::{Context, Result, bail};
use clap::{Args, Subcommand};
use colored::Colorize;
use serde::Serialize;
use std::path::PathBuf;
use tokio::process::Command;

use crate::config::ProjectConfig;
use crate::device;
use crate::output::{print_data, print_info, print_success, OutputFormat};
use crate::simulator;

#[derive(Args)]
pub struct AppsArgs {
    #[command(subcommand)]
    pub command: AppsCommand,
}

#[derive(Subcommand)]
pub enum AppsCommand {
    /// List installed apps
    List {
        /// Simulator name or UDID
        #[arg(short = 'S', long)]
        simulator: Option<String>,

        /// Device name or UDID
        #[arg(short = 'D', long)]
        device: Option<String>,
    },
    /// Install an app
    Install {
        /// Path to .app bundle
        app_path: String,

        /// Simulator name or UDID
        #[arg(short = 'S', long)]
        simulator: Option<String>,

        /// Device name or UDID
        #[arg(short = 'D', long)]
        device: Option<String>,
    },
    /// Uninstall an app
    Uninstall {
        /// Bundle ID of app to uninstall
        bundle_id: String,

        /// Simulator name or UDID
        #[arg(short = 'S', long)]
        simulator: Option<String>,

        /// Device name or UDID
        #[arg(short = 'D', long)]
        device: Option<String>,
    },
    /// Launch an installed app
    Launch {
        /// Bundle ID to launch
        bundle_id: String,

        /// Simulator name or UDID
        #[arg(short = 'S', long)]
        simulator: Option<String>,

        /// Device name or UDID
        #[arg(short = 'D', long)]
        device: Option<String>,

        /// Wait for debugger to attach
        #[arg(long)]
        wait_for_debugger: bool,

        /// Launch arguments
        #[arg(long)]
        args: Option<String>,
    },
    /// Get app container paths
    Container {
        /// Bundle ID
        bundle_id: String,

        /// Simulator name or UDID
        #[arg(short = 'S', long)]
        simulator: Option<String>,

        /// Container type (app, data, groups)
        #[arg(short, long, default_value = "data")]
        container_type: String,
    },
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct InstalledApp {
    bundle_id: String,
    name: String,
    version: Option<String>,
}

pub async fn run(args: AppsArgs, format: OutputFormat) -> Result<()> {
    // Load config for defaults
    let project_dir = std::env::current_dir()?;
    let saved_config = ProjectConfig::load(&project_dir)?.unwrap_or_default();

    match args.command {
        AppsCommand::List { simulator, device } => {
            list_apps(simulator.or(saved_config.simulator), device.or(saved_config.device), format).await
        }
        AppsCommand::Install { app_path, simulator, device } => {
            install_app(&app_path, simulator.or(saved_config.simulator), device.or(saved_config.device), format).await
        }
        AppsCommand::Uninstall { bundle_id, simulator, device } => {
            uninstall_app(&bundle_id, simulator.or(saved_config.simulator), device.or(saved_config.device), format).await
        }
        AppsCommand::Launch { bundle_id, simulator, device, wait_for_debugger, args: launch_args } => {
            launch_app(&bundle_id, simulator.or(saved_config.simulator), device.or(saved_config.device), wait_for_debugger, launch_args, format).await
        }
        AppsCommand::Container { bundle_id, simulator, container_type } => {
            get_container(&bundle_id, simulator.or(saved_config.simulator), &container_type, format).await
        }
    }
}

async fn list_apps(
    simulator: Option<String>,
    device: Option<String>,
    format: OutputFormat,
) -> Result<()> {
    if let Some(sim_name) = simulator {
        let sim = simulator::find_simulator(&sim_name).await?
            .context(format!("Simulator '{}' not found", sim_name))?;

        print_info(&format!("Apps on {}", sim.name.cyan()), format);

        let output = Command::new("xcrun")
            .args(["simctl", "listapps", &sim.udid])
            .output()
            .await?;

        if output.status.success() {
            // Parse plist output
            let stdout = String::from_utf8_lossy(&output.stdout);
            let apps = parse_app_list(&stdout);

            match format {
                OutputFormat::Human => {
                    for app in &apps {
                        println!("  {} {}", "•".blue(), app.bundle_id);
                        if let Some(ref name) = app.version {
                            println!("    {} {}", "Version:".dimmed(), name);
                        }
                    }
                }
                OutputFormat::Json => {
                    print_data("APPS", apps, None, format);
                }
            }
        }
    } else if let Some(dev_name) = device {
        let dev = device::find_device(&dev_name).await?
            .context(format!("Device '{}' not found", dev_name))?;

        print_info(&format!("Apps on {}", dev.name.cyan()), format);

        let output = Command::new("xcrun")
            .args(["devicectl", "device", "info", "apps", "--device", &dev.udid])
            .output()
            .await?;

        if output.status.success() {
            let stdout = String::from_utf8_lossy(&output.stdout);
            println!("{}", stdout);
        }
    } else {
        bail!("Specify --simulator or --device");
    }

    Ok(())
}

async fn install_app(
    app_path: &str,
    simulator: Option<String>,
    device: Option<String>,
    format: OutputFormat,
) -> Result<()> {
    let path = PathBuf::from(app_path);
    if !path.exists() {
        bail!("App not found: {}", app_path);
    }

    if let Some(sim_name) = simulator {
        let sim = simulator::find_simulator(&sim_name).await?
            .context(format!("Simulator '{}' not found", sim_name))?;

        print_info(&format!("Installing on {}...", sim.name.cyan()), format);

        simulator::install_app(&sim.udid, &path).await?;

        print_success(&format!("Installed on {}", sim.name), format);
    } else if let Some(dev_name) = device {
        let dev = device::find_device(&dev_name).await?
            .context(format!("Device '{}' not found", dev_name))?;

        print_info(&format!("Installing on {}...", dev.name.cyan()), format);

        device::install_app(&dev.udid, &path).await?;

        print_success(&format!("Installed on {}", dev.name), format);
    } else {
        bail!("Specify --simulator or --device");
    }

    Ok(())
}

async fn uninstall_app(
    bundle_id: &str,
    simulator: Option<String>,
    device: Option<String>,
    format: OutputFormat,
) -> Result<()> {
    if let Some(sim_name) = simulator {
        let sim = simulator::find_simulator(&sim_name).await?
            .context(format!("Simulator '{}' not found", sim_name))?;

        print_info(&format!("Uninstalling {} from {}...", bundle_id.cyan(), sim.name), format);

        let output = Command::new("xcrun")
            .args(["simctl", "uninstall", &sim.udid, bundle_id])
            .output()
            .await?;

        if !output.status.success() {
            bail!("Failed to uninstall: {}", String::from_utf8_lossy(&output.stderr));
        }

        print_success(&format!("Uninstalled {} from {}", bundle_id, sim.name), format);
    } else if let Some(dev_name) = device {
        let dev = device::find_device(&dev_name).await?
            .context(format!("Device '{}' not found", dev_name))?;

        print_info(&format!("Uninstalling {} from {}...", bundle_id.cyan(), dev.name), format);

        device::uninstall_app(&dev.udid, bundle_id).await?;

        print_success(&format!("Uninstalled {} from {}", bundle_id, dev.name), format);
    } else {
        bail!("Specify --simulator or --device");
    }

    Ok(())
}

async fn launch_app(
    bundle_id: &str,
    simulator: Option<String>,
    device: Option<String>,
    wait_for_debugger: bool,
    launch_args: Option<String>,
    format: OutputFormat,
) -> Result<()> {
    let args: Vec<String> = launch_args
        .map(|a| a.split_whitespace().map(String::from).collect())
        .unwrap_or_default();

    if let Some(sim_name) = simulator {
        let sim = simulator::find_simulator(&sim_name).await?
            .context(format!("Simulator '{}' not found", sim_name))?;

        // Boot if needed
        if sim.state != simulator::SimulatorState::Booted {
            simulator::boot_simulator(&sim.udid).await?;
        }

        print_info(&format!("Launching {} on {}...", bundle_id.cyan(), sim.name), format);

        let pid = simulator::launch_app(&sim.udid, bundle_id, &args, &[]).await?;

        print_success(&format!("Launched {} (PID: {})", bundle_id, pid), format);
    } else if let Some(dev_name) = device {
        let dev = device::find_device(&dev_name).await?
            .context(format!("Device '{}' not found", dev_name))?;

        print_info(&format!("Launching {} on {}...", bundle_id.cyan(), dev.name), format);

        let pid = device::launch_app(&dev.udid, bundle_id, &args, wait_for_debugger).await?;

        print_success(&format!("Launched {} (PID: {})", bundle_id, pid), format);
    } else {
        bail!("Specify --simulator or --device");
    }

    Ok(())
}

async fn get_container(
    bundle_id: &str,
    simulator: Option<String>,
    container_type: &str,
    format: OutputFormat,
) -> Result<()> {
    let sim_name = simulator.context("--simulator required for container lookup")?;

    let sim = simulator::find_simulator(&sim_name).await?
        .context(format!("Simulator '{}' not found", sim_name))?;

    let output = Command::new("xcrun")
        .args(["simctl", "get_app_container", &sim.udid, bundle_id, container_type])
        .output()
        .await?;

    if !output.status.success() {
        bail!("Failed to get container: {}", String::from_utf8_lossy(&output.stderr));
    }

    let path = String::from_utf8_lossy(&output.stdout).trim().to_string();

    match format {
        OutputFormat::Human => {
            println!("{}", path);
        }
        OutputFormat::Json => {
            print_data("CONTAINER", serde_json::json!({
                "bundleId": bundle_id,
                "containerType": container_type,
                "path": path,
            }), None, format);
        }
    }

    Ok(())
}

fn parse_app_list(plist_content: &str) -> Vec<InstalledApp> {
    // Simple parser for simctl listapps output
    // In production, use a proper plist parser
    let mut apps = Vec::new();

    for line in plist_content.lines() {
        if line.contains("CFBundleIdentifier") {
            if let Some(start) = line.find("= ") {
                let bundle_id = line[start + 2..].trim().trim_matches('"').trim_matches(';').to_string();
                apps.push(InstalledApp {
                    bundle_id,
                    name: String::new(),
                    version: None,
                });
            }
        }
    }

    apps
}
