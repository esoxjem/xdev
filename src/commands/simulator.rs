use anyhow::{Context, Result, bail};
use clap::{Args, Subcommand};
use colored::Colorize;
use std::path::PathBuf;

use crate::output::{print_data, print_info, print_success, OutputFormat};
use crate::simulator::{self, SimulatorState};

#[derive(Args)]
pub struct SimulatorArgs {
    #[command(subcommand)]
    pub command: SimulatorCommand,
}

#[derive(Subcommand)]
pub enum SimulatorCommand {
    /// List available simulators
    List {
        /// Filter by platform (iOS, watchOS, tvOS, visionOS)
        #[arg(short, long)]
        platform: Option<String>,

        /// Only show available simulators
        #[arg(short, long)]
        available: bool,

        /// Only show booted simulators
        #[arg(short, long)]
        booted: bool,
    },
    /// Boot a simulator
    Boot {
        /// Simulator name or UDID
        name: String,

        /// Open Simulator.app after booting
        #[arg(short, long)]
        open: bool,
    },
    /// Shutdown a simulator
    Shutdown {
        /// Simulator name or UDID (or 'all' for all booted)
        name: String,
    },
    /// Create a new simulator
    Create {
        /// Name for the new simulator
        name: String,

        /// Device type (e.g., "iPhone 15", "iPad Pro")
        #[arg(short = 't', long)]
        device_type: String,

        /// Runtime (e.g., "iOS 17.0", "iOS-17-0")
        #[arg(short, long)]
        runtime: String,
    },
    /// Delete a simulator
    Delete {
        /// Simulator name or UDID
        name: String,

        /// Force delete without confirmation
        #[arg(short, long)]
        force: bool,
    },
    /// Erase simulator content and settings
    Erase {
        /// Simulator name or UDID (or 'all' for all)
        name: String,
    },
    /// Open Simulator.app
    Open,
    /// Set simulator location
    Location {
        /// Simulator name or UDID
        #[arg(short = 'S', long)]
        simulator: Option<String>,

        /// Latitude
        lat: f64,

        /// Longitude
        lon: f64,
    },
    /// Open URL in simulator
    OpenUrl {
        /// URL to open
        url: String,

        /// Simulator name or UDID
        #[arg(short = 'S', long)]
        simulator: Option<String>,
    },
    /// Add media to simulator
    AddMedia {
        /// Path to media file
        path: String,

        /// Simulator name or UDID
        #[arg(short = 'S', long)]
        simulator: Option<String>,
    },
    /// List available device types
    DeviceTypes,
    /// List available runtimes
    Runtimes,
}

pub async fn run(command: SimulatorCommand, format: OutputFormat) -> Result<()> {
    match command {
        SimulatorCommand::List { platform, available, booted } => {
            list_simulators(platform.as_deref(), available, booted, format).await
        }
        SimulatorCommand::Boot { name, open } => {
            boot_simulator(&name, open, format).await
        }
        SimulatorCommand::Shutdown { name } => {
            shutdown_simulator(&name, format).await
        }
        SimulatorCommand::Create { name, device_type, runtime } => {
            create_simulator(&name, &device_type, &runtime, format).await
        }
        SimulatorCommand::Delete { name, force } => {
            delete_simulator(&name, force, format).await
        }
        SimulatorCommand::Erase { name } => {
            erase_simulator(&name, format).await
        }
        SimulatorCommand::Open => {
            simulator::open_simulator_app().await?;
            print_success("Simulator.app opened", format);
            Ok(())
        }
        SimulatorCommand::Location { simulator, lat, lon } => {
            set_location(simulator, lat, lon, format).await
        }
        SimulatorCommand::OpenUrl { url, simulator } => {
            open_url(&url, simulator, format).await
        }
        SimulatorCommand::AddMedia { path, simulator } => {
            add_media(&path, simulator, format).await
        }
        SimulatorCommand::DeviceTypes => {
            list_device_types(format).await
        }
        SimulatorCommand::Runtimes => {
            list_runtimes(format).await
        }
    }
}

async fn list_simulators(
    platform: Option<&str>,
    available_only: bool,
    booted_only: bool,
    format: OutputFormat,
) -> Result<()> {
    let mut simulators = simulator::list_simulators(platform, available_only).await?;

    if booted_only {
        simulators.retain(|s| s.state == SimulatorState::Booted);
    }

    match format {
        OutputFormat::Human => {
            println!("\n{}", "SIMULATORS".bold());
            println!("{}", "═".repeat(60));

            let mut current_runtime = String::new();
            for sim in &simulators {
                let runtime = sim.os_version.as_deref().unwrap_or("Unknown");
                if runtime != current_runtime {
                    println!("\n{}", runtime.cyan().bold());
                    current_runtime = runtime.to_string();
                }

                let state_str = match sim.state {
                    SimulatorState::Booted => "(Booted)".green(),
                    SimulatorState::Booting => "(Booting)".yellow(),
                    SimulatorState::ShuttingDown => "(Shutting Down)".yellow(),
                    _ => "".normal(),
                };

                let avail = if sim.is_available { "" } else { " (unavailable)" };

                println!("  {} {} {}{}",
                    if sim.state == SimulatorState::Booted { "●".green() } else { "○".dimmed() },
                    sim.name,
                    state_str,
                    avail.dimmed()
                );
            }
            println!();
        }
        OutputFormat::Json => {
            print_data("SIMULATORS", simulators, None, format);
        }
    }

    Ok(())
}

async fn boot_simulator(name: &str, open_app: bool, format: OutputFormat) -> Result<()> {
    let sim = simulator::find_simulator(name).await?
        .context(format!("Simulator '{}' not found", name))?;

    if sim.state == SimulatorState::Booted {
        print_info(&format!("{} is already booted", sim.name), format);
        return Ok(());
    }

    print_info(&format!("Booting {}...", sim.name.cyan()), format);

    simulator::boot_simulator(&sim.udid).await?;

    if open_app {
        simulator::open_simulator_app().await?;
    }

    print_success(&format!("Booted {}", sim.name), format);

    if format == OutputFormat::Json {
        print_data("BOOT", serde_json::json!({
            "udid": sim.udid,
            "name": sim.name,
        }), None, format);
    }

    Ok(())
}

async fn shutdown_simulator(name: &str, format: OutputFormat) -> Result<()> {
    if name.eq_ignore_ascii_case("all") {
        let booted = simulator::get_booted_simulators().await?;
        for sim in booted {
            print_info(&format!("Shutting down {}...", sim.name), format);
            simulator::shutdown_simulator(&sim.udid).await?;
        }
        print_success("All simulators shut down", format);
    } else {
        let sim = simulator::find_simulator(name).await?
            .context(format!("Simulator '{}' not found", name))?;

        print_info(&format!("Shutting down {}...", sim.name.cyan()), format);
        simulator::shutdown_simulator(&sim.udid).await?;
        print_success(&format!("Shut down {}", sim.name), format);
    }

    Ok(())
}

async fn create_simulator(name: &str, device_type: &str, runtime: &str, format: OutputFormat) -> Result<()> {
    print_info(&format!("Creating simulator '{}'...", name.cyan()), format);

    let udid = simulator::create_simulator(name, device_type, runtime).await?;

    print_success(&format!("Created simulator: {}", udid), format);

    if format == OutputFormat::Json {
        print_data("CREATE", serde_json::json!({
            "udid": udid,
            "name": name,
            "deviceType": device_type,
            "runtime": runtime,
        }), None, format);
    }

    Ok(())
}

async fn delete_simulator(name: &str, force: bool, format: OutputFormat) -> Result<()> {
    let sim = simulator::find_simulator(name).await?
        .context(format!("Simulator '{}' not found", name))?;

    if !force && format == OutputFormat::Human {
        println!("Delete simulator {} ({})? This cannot be undone.", sim.name, sim.udid);
        println!("Use --force to skip this confirmation.");
        return Ok(());
    }

    print_info(&format!("Deleting {}...", sim.name.cyan()), format);

    // Shutdown first if booted
    if sim.state == SimulatorState::Booted {
        simulator::shutdown_simulator(&sim.udid).await?;
    }

    simulator::delete_simulator(&sim.udid).await?;

    print_success(&format!("Deleted {}", sim.name), format);

    Ok(())
}

async fn erase_simulator(name: &str, format: OutputFormat) -> Result<()> {
    if name.eq_ignore_ascii_case("all") {
        let sims = simulator::list_simulators(None, false).await?;
        for sim in sims {
            print_info(&format!("Erasing {}...", sim.name), format);
            let _ = simulator::erase_simulator(&sim.udid).await;
        }
        print_success("All simulators erased", format);
    } else {
        let sim = simulator::find_simulator(name).await?
            .context(format!("Simulator '{}' not found", name))?;

        // Shutdown first
        if sim.state == SimulatorState::Booted {
            simulator::shutdown_simulator(&sim.udid).await?;
        }

        print_info(&format!("Erasing {}...", sim.name.cyan()), format);
        simulator::erase_simulator(&sim.udid).await?;
        print_success(&format!("Erased {}", sim.name), format);
    }

    Ok(())
}

async fn set_location(sim_name: Option<String>, lat: f64, lon: f64, format: OutputFormat) -> Result<()> {
    let sim = if let Some(name) = sim_name {
        simulator::find_simulator(&name).await?
            .context(format!("Simulator '{}' not found", name))?
    } else {
        simulator::get_booted_simulators().await?
            .into_iter()
            .next()
            .context("No booted simulator found")?
    };

    simulator::set_location(&sim.udid, lat, lon).await?;

    print_success(&format!("Location set to ({}, {}) on {}", lat, lon, sim.name), format);

    Ok(())
}

async fn open_url(url: &str, sim_name: Option<String>, format: OutputFormat) -> Result<()> {
    let sim = if let Some(name) = sim_name {
        simulator::find_simulator(&name).await?
            .context(format!("Simulator '{}' not found", name))?
    } else {
        simulator::get_booted_simulators().await?
            .into_iter()
            .next()
            .context("No booted simulator found")?
    };

    simulator::open_url(&sim.udid, url).await?;

    print_success(&format!("Opened {} on {}", url, sim.name), format);

    Ok(())
}

async fn add_media(path: &str, sim_name: Option<String>, format: OutputFormat) -> Result<()> {
    let media_path = PathBuf::from(path);
    if !media_path.exists() {
        bail!("File not found: {}", path);
    }

    let sim = if let Some(name) = sim_name {
        simulator::find_simulator(&name).await?
            .context(format!("Simulator '{}' not found", name))?
    } else {
        simulator::get_booted_simulators().await?
            .into_iter()
            .next()
            .context("No booted simulator found")?
    };

    simulator::add_media(&sim.udid, &media_path).await?;

    print_success(&format!("Added media to {}", sim.name), format);

    Ok(())
}

async fn list_device_types(format: OutputFormat) -> Result<()> {
    let types = simulator::list_device_types().await?;

    match format {
        OutputFormat::Human => {
            println!("\n{}", "DEVICE TYPES".bold());
            for dt in &types {
                println!("  {} {}", "•".blue(), dt.name);
            }
        }
        OutputFormat::Json => {
            print_data("DEVICE_TYPES", types, None, format);
        }
    }

    Ok(())
}

async fn list_runtimes(format: OutputFormat) -> Result<()> {
    let runtimes = simulator::list_runtimes().await?;

    match format {
        OutputFormat::Human => {
            println!("\n{}", "RUNTIMES".bold());
            for rt in &runtimes {
                let avail = if rt.is_available { "".to_string() } else { " (unavailable)".dimmed().to_string() };
                println!("  {} {} v{}{}",
                    if rt.is_available { "●".green() } else { "○".dimmed() },
                    rt.name,
                    rt.version,
                    avail
                );
            }
        }
        OutputFormat::Json => {
            print_data("RUNTIMES", runtimes, None, format);
        }
    }

    Ok(())
}
