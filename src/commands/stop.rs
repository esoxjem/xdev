use anyhow::{Context, Result};
use clap::Args;
use colored::Colorize;
use serde::Serialize;
use std::path::PathBuf;

use crate::config::ProjectConfig;
use crate::device;
use crate::output::{print_data, print_info, print_success, OutputFormat};
use crate::simulator;
use crate::xcode::build::{find_built_app, get_bundle_id, default_derived_data_path};

#[derive(Args)]
pub struct StopArgs {
    /// Project directory
    #[arg(short, long)]
    pub project: Option<String>,

    /// Bundle ID to stop (auto-detected if not specified)
    #[arg(short, long)]
    pub bundle_id: Option<String>,

    /// Scheme name (for bundle ID detection)
    #[arg(short, long)]
    pub scheme: Option<String>,

    /// Simulator to stop app on
    #[arg(short = 'S', long)]
    pub simulator: Option<String>,

    /// Device to stop app on
    #[arg(short = 'D', long)]
    pub device: Option<String>,

    /// Stop on all running simulators/devices
    #[arg(long)]
    pub all: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct StopResult {
    bundle_id: String,
    stopped_on: Vec<String>,
}

pub async fn run(args: StopArgs, format: OutputFormat) -> Result<()> {
    let project_dir = args.project
        .as_ref()
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::current_dir().unwrap());

    // Load saved config
    let saved_config = ProjectConfig::load(&project_dir)?.unwrap_or_default();

    // Get bundle ID
    let bundle_id = if let Some(id) = args.bundle_id {
        id
    } else {
        // Try to detect from built app
        let scheme = args.scheme
            .or(saved_config.scheme)
            .context("No scheme specified for bundle ID detection")?;

        let derived_data = saved_config.derived_data_path
            .map(PathBuf::from)
            .unwrap_or_else(default_derived_data_path);

        let app_path = find_built_app(&derived_data, &scheme, "Debug")
            .or_else(|| find_built_app(&derived_data, &scheme, "Release"))
            .context("Could not find built app. Specify --bundle-id")?;

        get_bundle_id(&app_path)
            .context("Could not read bundle ID from app")?
    };

    print_info(&format!("Stopping {}...", bundle_id.cyan()), format);

    let mut stopped_on = Vec::new();

    // Stop on specific or all simulators
    if args.all || args.simulator.is_some() {
        let sims = if args.all {
            simulator::get_booted_simulators().await?
        } else if let Some(ref sim_name) = args.simulator {
            simulator::find_simulator(sim_name).await?
                .map(|s| vec![s])
                .unwrap_or_default()
        } else {
            Vec::new()
        };

        for sim in sims {
            match simulator::terminate_app(&sim.udid, &bundle_id).await {
                Ok(_) => {
                    stopped_on.push(format!("Simulator: {}", sim.name));
                    if format == OutputFormat::Human {
                        println!("  {} Stopped on {}", "✓".green(), sim.name);
                    }
                }
                Err(_) => {
                    if format == OutputFormat::Human {
                        println!("  {} {} (may not be running)", "!".yellow(), sim.name);
                    }
                }
            }
        }
    }

    // Stop on specific or all devices
    if args.all || args.device.is_some() {
        let devices = if args.all {
            device::list_devices(None, true).await?
        } else if let Some(ref dev_name) = args.device {
            device::find_device(dev_name).await?
                .map(|d| vec![d])
                .unwrap_or_default()
        } else if let Some(ref saved_device) = saved_config.device {
            device::find_device(saved_device).await?
                .map(|d| vec![d])
                .unwrap_or_default()
        } else {
            Vec::new()
        };

        for dev in devices {
            match device::terminate_app(&dev.udid, &bundle_id).await {
                Ok(_) => {
                    stopped_on.push(format!("Device: {}", dev.name));
                    if format == OutputFormat::Human {
                        println!("  {} Stopped on {}", "✓".green(), dev.name);
                    }
                }
                Err(_) => {
                    if format == OutputFormat::Human {
                        println!("  {} {} (may not be running)", "!".yellow(), dev.name);
                    }
                }
            }
        }
    }

    // If no specific target, use saved config
    if !args.all && args.simulator.is_none() && args.device.is_none() {
        if let Some(ref sim_id) = saved_config.simulator {
            if let Some(sim) = simulator::find_simulator(sim_id).await? {
                let _ = simulator::terminate_app(&sim.udid, &bundle_id).await;
                stopped_on.push(format!("Simulator: {}", sim.name));
            }
        }
        if let Some(ref dev_id) = saved_config.device {
            if let Some(dev) = device::find_device(dev_id).await? {
                let _ = device::terminate_app(&dev.udid, &bundle_id).await;
                stopped_on.push(format!("Device: {}", dev.name));
            }
        }
    }

    let result = StopResult {
        bundle_id: bundle_id.clone(),
        stopped_on: stopped_on.clone(),
    };

    match format {
        OutputFormat::Human => {
            if stopped_on.is_empty() {
                println!("{} App may not be running on any target", "!".yellow());
            } else {
                print_success(&format!("Stopped {}", bundle_id), format);
            }
        }
        OutputFormat::Json => {
            print_data("STOP", result, Some("App stopped"), format);
        }
    }

    Ok(())
}
