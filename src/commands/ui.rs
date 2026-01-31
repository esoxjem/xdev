use anyhow::{Context, Result, bail};
use clap::{Args, Subcommand};
use colored::Colorize;

use crate::config::ProjectConfig;
use crate::output::{print_data, print_info, print_success, OutputFormat};
use crate::simulator;
use crate::ui as ui_module;

#[derive(Args)]
pub struct UiArgs {
    #[command(subcommand)]
    pub command: UiCommand,
}

#[derive(Subcommand)]
pub enum UiCommand {
    /// Take a screenshot
    Screenshot {
        /// Output file path
        #[arg(short, long)]
        output: Option<String>,

        /// Simulator name or UDID
        #[arg(short = 'S', long)]
        simulator: Option<String>,

        /// Device name or UDID
        #[arg(short = 'D', long)]
        device: Option<String>,

        /// Capture format (png, jpeg)
        #[arg(short, long, default_value = "png")]
        format: String,
    },
    /// Record screen video
    Record {
        /// Output file path
        output: String,

        /// Simulator name or UDID
        #[arg(short = 'S', long)]
        simulator: Option<String>,

        /// Device name or UDID
        #[arg(short = 'D', long)]
        device: Option<String>,

        /// Video format (mp4, mov)
        #[arg(short, long, default_value = "mp4")]
        format: String,

        /// Recording duration in seconds (default: until Ctrl+C)
        #[arg(short, long)]
        duration: Option<u32>,
    },
    /// Get UI element tree (accessibility hierarchy)
    Hierarchy {
        /// Simulator name or UDID
        #[arg(short = 'S', long)]
        simulator: Option<String>,

        /// Bundle ID of app to inspect
        #[arg(short, long)]
        bundle_id: Option<String>,
    },
    /// Interact with UI elements
    Tap {
        /// X coordinate
        x: u32,

        /// Y coordinate
        y: u32,

        /// Simulator name or UDID
        #[arg(short = 'S', long)]
        simulator: Option<String>,
    },
    /// Type text
    Type {
        /// Text to type
        text: String,

        /// Simulator name or UDID
        #[arg(short = 'S', long)]
        simulator: Option<String>,
    },
    /// Press hardware button
    Button {
        /// Button name (home, lock, volumeUp, volumeDown)
        name: String,

        /// Simulator name or UDID
        #[arg(short = 'S', long)]
        simulator: Option<String>,
    },
    /// Record accessibility audit
    Audit {
        /// Output file path for audit report
        #[arg(short, long)]
        output: Option<String>,

        /// Simulator name or UDID
        #[arg(short = 'S', long)]
        simulator: Option<String>,

        /// Bundle ID of app to audit
        #[arg(short, long)]
        bundle_id: Option<String>,
    },
}

pub async fn run(command: UiCommand, format: OutputFormat) -> Result<()> {
    // Load config for defaults
    let project_dir = std::env::current_dir()?;
    let saved_config = ProjectConfig::load(&project_dir)?.unwrap_or_default();

    match command {
        UiCommand::Screenshot { output, simulator, device, format: img_format } => {
            take_screenshot(
                output,
                simulator.or(saved_config.simulator),
                device.or(saved_config.device),
                &img_format,
                format,
            ).await
        }
        UiCommand::Record { output, simulator, device, format: vid_format, duration } => {
            record_screen(
                &output,
                simulator.or(saved_config.simulator),
                device.or(saved_config.device),
                &vid_format,
                duration,
                format,
            ).await
        }
        UiCommand::Hierarchy { simulator, bundle_id } => {
            get_hierarchy(simulator.or(saved_config.simulator), bundle_id, format).await
        }
        UiCommand::Tap { x, y, simulator } => {
            tap_screen(x, y, simulator.or(saved_config.simulator), format).await
        }
        UiCommand::Type { text, simulator } => {
            do_type_text(&text, simulator.or(saved_config.simulator), format).await
        }
        UiCommand::Button { name, simulator } => {
            press_button(&name, simulator.or(saved_config.simulator), format).await
        }
        UiCommand::Audit { output, simulator, bundle_id } => {
            accessibility_audit(output, simulator.or(saved_config.simulator), bundle_id, format).await
        }
    }
}

async fn take_screenshot(
    output: Option<String>,
    sim_name: Option<String>,
    dev_name: Option<String>,
    img_format: &str,
    format: OutputFormat,
) -> Result<()> {
    let output_path = output.unwrap_or_else(|| {
        format!("screenshot_{}.{}", chrono::Utc::now().format("%Y%m%d_%H%M%S"), img_format)
    });

    if let Some(sim) = sim_name {
        let simulator = simulator::find_simulator(&sim).await?
            .context(format!("Simulator '{}' not found", sim))?;

        print_info(&format!("Taking screenshot from {}...", simulator.name.cyan()), format);

        ui_module::screenshot_simulator(&simulator.udid, &output_path).await?;

        print_success(&format!("Screenshot saved to {}", output_path), format);
    } else if let Some(dev) = dev_name {
        print_info(&format!("Taking screenshot from device {}...", dev.cyan()), format);

        ui_module::screenshot_device(&dev, &output_path).await?;

        print_success(&format!("Screenshot saved to {}", output_path), format);
    } else {
        // Try booted simulator first
        if let Some(sim) = simulator::get_booted_simulators().await?.into_iter().next() {
            print_info(&format!("Taking screenshot from {}...", sim.name.cyan()), format);
            ui_module::screenshot_simulator(&sim.udid, &output_path).await?;
            print_success(&format!("Screenshot saved to {}", output_path), format);
        } else {
            bail!("No simulator or device specified");
        }
    }

    if format == OutputFormat::Json {
        print_data("SCREENSHOT", serde_json::json!({
            "path": output_path,
        }), None, format);
    }

    Ok(())
}

async fn record_screen(
    output: &str,
    sim_name: Option<String>,
    dev_name: Option<String>,
    _vid_format: &str,
    duration: Option<u32>,
    format: OutputFormat,
) -> Result<()> {
    if let Some(sim) = sim_name {
        let simulator = simulator::find_simulator(&sim).await?
            .context(format!("Simulator '{}' not found", sim))?;

        print_info(&format!("Recording {} (Ctrl+C to stop)...", simulator.name.cyan()), format);

        ui_module::record_simulator(&simulator.udid, output, duration).await?;

        print_success(&format!("Recording saved to {}", output), format);
    } else if let Some(dev) = dev_name {
        print_info(&format!("Recording device {} (Ctrl+C to stop)...", dev.cyan()), format);

        ui_module::record_device(&dev, output, duration).await?;

        print_success(&format!("Recording saved to {}", output), format);
    } else {
        // Try booted simulator
        if let Some(sim) = simulator::get_booted_simulators().await?.into_iter().next() {
            print_info(&format!("Recording {} (Ctrl+C to stop)...", sim.name.cyan()), format);
            ui_module::record_simulator(&sim.udid, output, duration).await?;
            print_success(&format!("Recording saved to {}", output), format);
        } else {
            bail!("No simulator or device specified");
        }
    }

    Ok(())
}

async fn get_hierarchy(sim_name: Option<String>, bundle_id: Option<String>, format: OutputFormat) -> Result<()> {
    let sim = if let Some(name) = sim_name {
        simulator::find_simulator(&name).await?
            .context(format!("Simulator '{}' not found", name))?
    } else {
        simulator::get_booted_simulators().await?
            .into_iter()
            .next()
            .context("No booted simulator found")?
    };

    print_info(&format!("Getting UI hierarchy from {}...", sim.name.cyan()), format);

    let hierarchy = ui_module::get_accessibility_hierarchy(&sim.udid, bundle_id.as_deref()).await?;

    match format {
        OutputFormat::Human => {
            println!("\n{}", "UI HIERARCHY".bold());
            println!("{}", "═".repeat(60));
            println!("{}", hierarchy);
        }
        OutputFormat::Json => {
            print_data("HIERARCHY", serde_json::json!({
                "simulator": sim.name,
                "hierarchy": hierarchy,
            }), None, format);
        }
    }

    Ok(())
}

async fn tap_screen(x: u32, y: u32, sim_name: Option<String>, format: OutputFormat) -> Result<()> {
    let sim = if let Some(name) = sim_name {
        simulator::find_simulator(&name).await?
            .context(format!("Simulator '{}' not found", name))?
    } else {
        simulator::get_booted_simulators().await?
            .into_iter()
            .next()
            .context("No booted simulator found")?
    };

    ui_module::tap_at(&sim.udid, x, y).await?;

    print_success(&format!("Tapped at ({}, {}) on {}", x, y, sim.name), format);

    Ok(())
}

async fn do_type_text(text: &str, sim_name: Option<String>, format: OutputFormat) -> Result<()> {
    let sim = if let Some(name) = sim_name {
        simulator::find_simulator(&name).await?
            .context(format!("Simulator '{}' not found", name))?
    } else {
        simulator::get_booted_simulators().await?
            .into_iter()
            .next()
            .context("No booted simulator found")?
    };

    ui_module::type_text_simple(&sim.udid, text).await?;

    print_success(&format!("Typed text on {}", sim.name), format);

    Ok(())
}

async fn press_button(button: &str, sim_name: Option<String>, format: OutputFormat) -> Result<()> {
    let sim = if let Some(name) = sim_name {
        simulator::find_simulator(&name).await?
            .context(format!("Simulator '{}' not found", name))?
    } else {
        simulator::get_booted_simulators().await?
            .into_iter()
            .next()
            .context("No booted simulator found")?
    };

    ui_module::press_button(&sim.udid, button).await?;

    print_success(&format!("Pressed {} on {}", button, sim.name), format);

    Ok(())
}

async fn accessibility_audit(
    output: Option<String>,
    sim_name: Option<String>,
    bundle_id: Option<String>,
    format: OutputFormat,
) -> Result<()> {
    let sim = if let Some(name) = sim_name {
        simulator::find_simulator(&name).await?
            .context(format!("Simulator '{}' not found", name))?
    } else {
        simulator::get_booted_simulators().await?
            .into_iter()
            .next()
            .context("No booted simulator found")?
    };

    print_info(&format!("Running accessibility audit on {}...", sim.name.cyan()), format);

    let audit_result = ui_module::accessibility_audit(&sim.udid, bundle_id.as_deref()).await?;

    // Save to file if output specified
    if let Some(ref path) = output {
        std::fs::write(path, &audit_result)?;
        print_success(&format!("Audit report saved to {}", path), format);
    }

    match format {
        OutputFormat::Human => {
            println!("\n{}", "ACCESSIBILITY AUDIT".bold());
            println!("{}", "═".repeat(60));
            println!("{}", audit_result);
        }
        OutputFormat::Json => {
            print_data("AUDIT", serde_json::json!({
                "simulator": sim.name,
                "report": audit_result,
            }), None, format);
        }
    }

    Ok(())
}
