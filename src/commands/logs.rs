use anyhow::{Context, Result, bail};
use clap::{Args, Subcommand};
use colored::Colorize;
use serde::Serialize;
use std::path::PathBuf;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;

use crate::config::ProjectConfig;
use crate::output::{print_data, print_info, OutputFormat, StreamEvent};
use crate::simulator;
use crate::xcode::build::{find_built_app, get_bundle_id, default_derived_data_path};

#[derive(Args)]
pub struct LogsArgs {
    #[command(subcommand)]
    pub command: Option<LogsCommand>,

    /// Project directory
    #[arg(short, long)]
    pub project: Option<String>,

    /// Bundle ID to filter logs (auto-detected if not specified)
    #[arg(short, long)]
    pub bundle_id: Option<String>,

    /// Scheme name (for bundle ID detection)
    #[arg(short, long)]
    pub scheme: Option<String>,

    /// Simulator to stream logs from
    #[arg(short = 'S', long)]
    pub simulator: Option<String>,

    /// Device to stream logs from
    #[arg(short = 'D', long)]
    pub device: Option<String>,

    /// Filter by log level (debug, info, error)
    #[arg(short, long)]
    pub level: Option<String>,

    /// Follow/stream logs continuously
    #[arg(short, long)]
    pub follow: bool,

    /// Include system logs
    #[arg(long)]
    pub system: bool,

    /// Number of recent log entries to show
    #[arg(short = 'n', long)]
    pub lines: Option<u32>,
}

#[derive(Subcommand)]
pub enum LogsCommand {
    /// Stream logs from simulator
    Simulator {
        /// Simulator name or UDID
        name: Option<String>,
    },
    /// Stream logs from device
    Device {
        /// Device name or UDID
        name: Option<String>,
    },
    /// Export crash logs
    Crashes {
        /// Output directory for crash logs
        #[arg(short, long)]
        output: Option<String>,
    },
}

#[allow(dead_code)]
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct LogEntry {
    timestamp: String,
    level: String,
    process: String,
    message: String,
}

pub async fn run(args: LogsArgs, format: OutputFormat) -> Result<()> {
    let project_dir = args.project
        .as_ref()
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::current_dir().unwrap());

    // Load saved config
    let saved_config = ProjectConfig::load(&project_dir)?.unwrap_or_default();

    // Resolve bundle ID for filtering
    let bundle_id = if let Some(id) = args.bundle_id.clone() {
        Some(id)
    } else if let Some(ref scheme) = args.scheme.as_ref().or(saved_config.scheme.as_ref()) {
        let derived_data = saved_config.derived_data_path.clone()
            .map(PathBuf::from)
            .unwrap_or_else(default_derived_data_path);

        find_built_app(&derived_data, scheme, "Debug")
            .and_then(|p| get_bundle_id(&p).ok())
    } else {
        None
    };

    match args.command {
        Some(LogsCommand::Crashes { output }) => {
            export_crashes(output, format).await
        }
        Some(LogsCommand::Simulator { name }) => {
            let sim_name = name.or(args.simulator).or(saved_config.simulator);
            stream_simulator_logs(sim_name, bundle_id.as_deref(), args.follow, args.level.as_deref(), format).await
        }
        Some(LogsCommand::Device { name }) => {
            let dev_name = name.or(args.device).or(saved_config.device);
            stream_device_logs(dev_name, bundle_id.as_deref(), args.follow, args.level.as_deref(), format).await
        }
        None => {
            // Default: stream from simulator if configured
            if let Some(ref sim) = args.simulator.or(saved_config.simulator.clone()) {
                stream_simulator_logs(Some(sim.clone()), bundle_id.as_deref(), args.follow, args.level.as_deref(), format).await
            } else if let Some(ref dev) = args.device.or(saved_config.device.clone()) {
                stream_device_logs(Some(dev.clone()), bundle_id.as_deref(), args.follow, args.level.as_deref(), format).await
            } else {
                bail!("No simulator or device specified. Use --simulator or --device")
            }
        }
    }
}

async fn stream_simulator_logs(
    sim_name: Option<String>,
    bundle_id: Option<&str>,
    follow: bool,
    level: Option<&str>,
    format: OutputFormat,
) -> Result<()> {
    let sim = if let Some(name) = sim_name {
        simulator::find_simulator(&name).await?
            .context(format!("Simulator '{}' not found", name))?
    } else {
        // Use first booted simulator
        simulator::get_booted_simulators().await?
            .into_iter()
            .next()
            .context("No booted simulators found")?
    };

    print_info(&format!("Streaming logs from {} (Ctrl+C to stop)", sim.name.cyan()), format);

    // Build predicate for filtering
    let mut predicate_parts = Vec::new();
    if let Some(bundle) = bundle_id {
        predicate_parts.push(format!("processImagePath CONTAINS \"{}\"", bundle));
    }
    if let Some(lvl) = level {
        let level_type = match lvl.to_lowercase().as_str() {
            "debug" => "debug",
            "info" => "info",
            "error" | "fault" => "error",
            _ => "debug",
        };
        predicate_parts.push(format!("messageType == {}", level_type));
    }

    let mut cmd_args = vec![
        "simctl".to_string(),
        "spawn".to_string(),
        sim.udid.clone(),
        "log".to_string(),
        "stream".to_string(),
        "--style".to_string(),
        "compact".to_string(),
    ];

    if !predicate_parts.is_empty() {
        cmd_args.push("--predicate".to_string());
        cmd_args.push(predicate_parts.join(" AND "));
    }

    let mut child = Command::new("xcrun")
        .args(&cmd_args)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .context("Failed to start log streaming")?;

    let stdout = child.stdout.take().unwrap();
    let mut reader = BufReader::new(stdout).lines();

    while let Some(line) = reader.next_line().await? {
        match format {
            OutputFormat::Human => {
                // Colorize based on level
                if line.contains("Error") || line.contains("error") {
                    println!("{}", line.red());
                } else if line.contains("Warning") || line.contains("warning") {
                    println!("{}", line.yellow());
                } else if line.contains("Debug") || line.contains("debug") {
                    println!("{}", line.dimmed());
                } else {
                    println!("{}", line);
                }
            }
            OutputFormat::Json => {
                crate::output::print_json(&StreamEvent::Log {
                    level: crate::output::LogLevel::Info,
                    message: line,
                    source: Some(sim.name.clone()),
                });
            }
        }

        if !follow {
            break;
        }
    }

    Ok(())
}

async fn stream_device_logs(
    dev_name: Option<String>,
    bundle_id: Option<&str>,
    follow: bool,
    _level: Option<&str>,
    format: OutputFormat,
) -> Result<()> {
    let dev_id = dev_name.context("No device specified")?;

    print_info(&format!("Streaming logs from device {} (Ctrl+C to stop)", dev_id.cyan()), format);

    let cmd_args = vec![
        "devicectl".to_string(),
        "device".to_string(),
        "info".to_string(),
        "syslog".to_string(),
        "--device".to_string(),
        dev_id.clone(),
    ];

    let mut child = Command::new("xcrun")
        .args(&cmd_args)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .context("Failed to start device log streaming")?;

    let stdout = child.stdout.take().unwrap();
    let mut reader = BufReader::new(stdout).lines();

    while let Some(line) = reader.next_line().await? {
        // Filter by bundle ID if specified
        if let Some(bundle) = bundle_id {
            if !line.contains(bundle) {
                continue;
            }
        }

        match format {
            OutputFormat::Human => {
                println!("{}", line);
            }
            OutputFormat::Json => {
                crate::output::print_json(&StreamEvent::Log {
                    level: crate::output::LogLevel::Info,
                    message: line,
                    source: Some(dev_id.clone()),
                });
            }
        }

        if !follow {
            break;
        }
    }

    Ok(())
}

async fn export_crashes(output: Option<String>, format: OutputFormat) -> Result<()> {
    let output_dir = output
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::current_dir().unwrap().join("CrashLogs"));

    std::fs::create_dir_all(&output_dir)?;

    // Find crash logs
    let crash_dirs = [
        dirs::home_dir().map(|h| h.join("Library/Logs/DiagnosticReports")),
        Some(PathBuf::from("/Library/Logs/DiagnosticReports")),
    ];

    let mut exported = 0;

    for crash_dir in crash_dirs.iter().flatten() {
        if crash_dir.exists() {
            if let Ok(entries) = std::fs::read_dir(crash_dir) {
                for entry in entries.flatten() {
                    let path = entry.path();
                    if path.extension().map_or(false, |e| e == "crash" || e == "ips") {
                        let dest = output_dir.join(path.file_name().unwrap());
                        if std::fs::copy(&path, &dest).is_ok() {
                            exported += 1;
                            if format == OutputFormat::Human {
                                println!("  {} {}", "Exported:".dimmed(), path.file_name().unwrap().to_string_lossy());
                            }
                        }
                    }
                }
            }
        }
    }

    match format {
        OutputFormat::Human => {
            println!("\n{} Exported {} crash logs to {}",
                "✓".green(),
                exported,
                output_dir.display()
            );
        }
        OutputFormat::Json => {
            print_data("CRASHES", serde_json::json!({
                "exported": exported,
                "outputDir": output_dir.display().to_string(),
            }), Some("Crash logs exported"), format);
        }
    }

    Ok(())
}
