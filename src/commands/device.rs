use anyhow::{Context, Result, bail};
use clap::{Args, Subcommand};
use colored::Colorize;
use std::path::PathBuf;

use crate::device::{self, Device, ConnectionType};
use crate::output::{print_data, print_info, print_success, OutputFormat};

#[derive(Args)]
pub struct DeviceArgs {
    #[command(subcommand)]
    pub command: DeviceCommand,
}

#[derive(Subcommand)]
pub enum DeviceCommand {
    /// List connected devices
    List {
        /// Filter by platform (iOS, watchOS, tvOS, visionOS)
        #[arg(short, long)]
        platform: Option<String>,

        /// Only show available/connected devices
        #[arg(short, long)]
        available: bool,
    },
    /// Pair a device
    Pair {
        /// Device name or UDID
        name: String,
    },
    /// Unpair a device
    Unpair {
        /// Device name or UDID
        name: String,
    },
    /// Install an app on device
    Install {
        /// Path to .app or .ipa
        app_path: String,

        /// Device name or UDID
        #[arg(short = 'D', long)]
        device: Option<String>,
    },
    /// Uninstall an app from device
    Uninstall {
        /// Bundle ID
        bundle_id: String,

        /// Device name or UDID
        #[arg(short = 'D', long)]
        device: Option<String>,
    },
    /// Launch app on device
    Launch {
        /// Bundle ID
        bundle_id: String,

        /// Device name or UDID
        #[arg(short = 'D', long)]
        device: Option<String>,

        /// Wait for debugger
        #[arg(long)]
        wait_for_debugger: bool,

        /// Launch arguments
        #[arg(long)]
        args: Option<String>,
    },
    /// Take a screenshot
    Screenshot {
        /// Output file path
        #[arg(short, long)]
        output: Option<String>,

        /// Device name or UDID
        #[arg(short = 'D', long)]
        device: Option<String>,
    },
    /// Record screen
    Record {
        /// Output file path
        output: String,

        /// Device name or UDID
        #[arg(short = 'D', long)]
        device: Option<String>,

        /// Recording duration in seconds
        #[arg(short, long)]
        duration: Option<u32>,
    },
    /// Get device info
    Info {
        /// Device name or UDID
        name: Option<String>,
    },
}

pub async fn run(command: DeviceCommand, format: OutputFormat) -> Result<()> {
    match command {
        DeviceCommand::List { platform, available } => {
            list_devices(platform.as_deref(), available, format).await
        }
        DeviceCommand::Pair { name } => {
            pair_device(&name, format).await
        }
        DeviceCommand::Unpair { name } => {
            unpair_device(&name, format).await
        }
        DeviceCommand::Install { app_path, device } => {
            install_app(&app_path, device, format).await
        }
        DeviceCommand::Uninstall { bundle_id, device } => {
            uninstall_app(&bundle_id, device, format).await
        }
        DeviceCommand::Launch { bundle_id, device, wait_for_debugger, args } => {
            launch_app(&bundle_id, device, wait_for_debugger, args, format).await
        }
        DeviceCommand::Screenshot { output, device } => {
            take_screenshot(output, device, format).await
        }
        DeviceCommand::Record { output, device, duration } => {
            record_screen(&output, device, duration, format).await
        }
        DeviceCommand::Info { name } => {
            device_info(name, format).await
        }
    }
}

async fn list_devices(
    platform: Option<&str>,
    available_only: bool,
    format: OutputFormat,
) -> Result<()> {
    let devices = device::list_devices(platform, available_only).await?;

    match format {
        OutputFormat::Human => {
            println!("\n{}", "CONNECTED DEVICES".bold());
            println!("{}", "═".repeat(60));

            if devices.is_empty() {
                println!("\n  {} No devices connected", "!".yellow());
                println!("  Connect a device via USB or enable wireless debugging");
            } else {
                for dev in &devices {
                    let connection = match dev.connection_type {
                        ConnectionType::Usb => "USB".cyan(),
                        ConnectionType::Network => "WiFi".blue(),
                        ConnectionType::Unknown => "".normal(),
                    };

                    let avail = if dev.is_available {
                        "●".green()
                    } else {
                        "○".dimmed()
                    };

                    println!("\n  {} {} {}", avail, dev.name.bold(), connection);
                    println!("    {} {}", "Platform:".dimmed(), dev.platform);
                    println!("    {} {}", "OS:".dimmed(), dev.os_version);
                    if let Some(ref model) = dev.model {
                        println!("    {} {}", "Model:".dimmed(), model);
                    }
                    println!("    {} {}", "UDID:".dimmed(), dev.udid.dimmed());
                }
            }
            println!();
        }
        OutputFormat::Json => {
            print_data("DEVICES", devices, None, format);
        }
    }

    Ok(())
}

async fn pair_device(name: &str, format: OutputFormat) -> Result<()> {
    print_info(&format!("Pairing device {}...", name.cyan()), format);

    let output = tokio::process::Command::new("xcrun")
        .args(["devicectl", "device", "pair", "--device", name])
        .output()
        .await?;

    if !output.status.success() {
        bail!("Failed to pair: {}", String::from_utf8_lossy(&output.stderr));
    }

    print_success(&format!("Paired with {}", name), format);
    Ok(())
}

async fn unpair_device(name: &str, format: OutputFormat) -> Result<()> {
    print_info(&format!("Unpairing device {}...", name.cyan()), format);

    let output = tokio::process::Command::new("xcrun")
        .args(["devicectl", "device", "unpair", "--device", name])
        .output()
        .await?;

    if !output.status.success() {
        bail!("Failed to unpair: {}", String::from_utf8_lossy(&output.stderr));
    }

    print_success(&format!("Unpaired {}", name), format);
    Ok(())
}

async fn install_app(app_path: &str, device_name: Option<String>, format: OutputFormat) -> Result<()> {
    let path = PathBuf::from(app_path);
    if !path.exists() {
        bail!("App not found: {}", app_path);
    }

    let dev = get_device(device_name).await?;

    print_info(&format!("Installing on {}...", dev.name.cyan()), format);

    device::install_app(&dev.udid, &path).await?;

    print_success(&format!("Installed on {}", dev.name), format);
    Ok(())
}

async fn uninstall_app(bundle_id: &str, device_name: Option<String>, format: OutputFormat) -> Result<()> {
    let dev = get_device(device_name).await?;

    print_info(&format!("Uninstalling {} from {}...", bundle_id.cyan(), dev.name), format);

    device::uninstall_app(&dev.udid, bundle_id).await?;

    print_success(&format!("Uninstalled {} from {}", bundle_id, dev.name), format);
    Ok(())
}

async fn launch_app(
    bundle_id: &str,
    device_name: Option<String>,
    wait_for_debugger: bool,
    launch_args: Option<String>,
    format: OutputFormat,
) -> Result<()> {
    let dev = get_device(device_name).await?;

    let args: Vec<String> = launch_args
        .map(|a| a.split_whitespace().map(String::from).collect())
        .unwrap_or_default();

    print_info(&format!("Launching {} on {}...", bundle_id.cyan(), dev.name), format);

    let pid = device::launch_app(&dev.udid, bundle_id, &args, wait_for_debugger).await?;

    print_success(&format!("Launched {} (PID: {})", bundle_id, pid), format);

    if format == OutputFormat::Json {
        print_data("LAUNCH", serde_json::json!({
            "bundleId": bundle_id,
            "pid": pid,
            "device": dev.name,
        }), None, format);
    }

    Ok(())
}

async fn take_screenshot(output: Option<String>, device_name: Option<String>, format: OutputFormat) -> Result<()> {
    let dev = get_device(device_name).await?;

    let output_path = output.unwrap_or_else(|| {
        format!("screenshot_{}.png", chrono::Utc::now().format("%Y%m%d_%H%M%S"))
    });

    print_info(&format!("Taking screenshot from {}...", dev.name.cyan()), format);

    let result = tokio::process::Command::new("xcrun")
        .args([
            "devicectl",
            "device",
            "info",
            "screenshot",
            "--device", &dev.udid,
            "--output", &output_path,
        ])
        .output()
        .await?;

    if !result.status.success() {
        bail!("Failed to take screenshot: {}", String::from_utf8_lossy(&result.stderr));
    }

    print_success(&format!("Screenshot saved to {}", output_path), format);

    if format == OutputFormat::Json {
        print_data("SCREENSHOT", serde_json::json!({
            "path": output_path,
            "device": dev.name,
        }), None, format);
    }

    Ok(())
}

async fn record_screen(
    output: &str,
    device_name: Option<String>,
    duration: Option<u32>,
    format: OutputFormat,
) -> Result<()> {
    let dev = get_device(device_name).await?;

    print_info(&format!("Recording screen from {} (Ctrl+C to stop)...", dev.name.cyan()), format);

    let mut cmd_args = vec![
        "devicectl".to_string(),
        "device".to_string(),
        "info".to_string(),
        "screenrecord".to_string(),
        "--device".to_string(),
        dev.udid.clone(),
        "--output".to_string(),
        output.to_string(),
    ];

    if let Some(dur) = duration {
        cmd_args.push("--time".to_string());
        cmd_args.push(dur.to_string());
    }

    let result = tokio::process::Command::new("xcrun")
        .args(&cmd_args)
        .output()
        .await?;

    if !result.status.success() {
        bail!("Failed to record: {}", String::from_utf8_lossy(&result.stderr));
    }

    print_success(&format!("Recording saved to {}", output), format);

    Ok(())
}

async fn device_info(name: Option<String>, format: OutputFormat) -> Result<()> {
    let dev = get_device(name).await?;

    match format {
        OutputFormat::Human => {
            println!("\n{}", "DEVICE INFO".bold());
            println!("{}", "═".repeat(40));
            println!("  {} {}", "Name:".dimmed(), dev.name);
            println!("  {} {}", "UDID:".dimmed(), dev.udid);
            println!("  {} {}", "Platform:".dimmed(), dev.platform);
            println!("  {} {}", "OS Version:".dimmed(), dev.os_version);
            if let Some(ref model) = dev.model {
                println!("  {} {}", "Model:".dimmed(), model);
            }
            println!("  {} {:?}", "Connection:".dimmed(), dev.connection_type);
            println!("  {} {}", "Available:".dimmed(), dev.is_available);
        }
        OutputFormat::Json => {
            print_data("DEVICE_INFO", dev, None, format);
        }
    }

    Ok(())
}

async fn get_device(name: Option<String>) -> Result<Device> {
    if let Some(n) = name {
        device::find_device(&n).await?
            .context(format!("Device '{}' not found", n))
    } else {
        // Get first available device
        let devices = device::list_devices(None, true).await?;
        devices.into_iter().next()
            .context("No connected devices found")
    }
}
