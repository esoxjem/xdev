use anyhow::{Context, Result, bail};
use clap::Args;
use colored::Colorize;
use serde::Serialize;
use std::path::PathBuf;

use crate::config::{BuildSettings, ProjectConfig};
use crate::device;
use crate::output::{print_data, print_info, print_success, OutputFormat, StreamEvent};
use crate::simulator;
use crate::xcode::build::{find_built_app, get_bundle_id, default_derived_data_path};
use crate::xcode::Platform;

#[derive(Args)]
pub struct RunArgs {
    /// Project directory
    #[arg(short, long)]
    pub project: Option<String>,

    /// Path to workspace (.xcworkspace) or project (.xcodeproj)
    #[arg(short, long)]
    pub workspace: Option<String>,

    /// Scheme name
    #[arg(short, long)]
    pub scheme: Option<String>,

    /// Build configuration (Debug/Release)
    #[arg(short = 'C', long)]
    pub configuration: Option<String>,

    /// Simulator name/UDID, or 'none' for macOS
    #[arg(short = 'S', long)]
    pub simulator: Option<String>,

    /// Physical device name or UDID
    #[arg(short = 'D', long)]
    pub device: Option<String>,

    /// Derived data path
    #[arg(short = 'd', long)]
    pub derived_data_path: Option<String>,

    /// Show app console output
    #[arg(short, long)]
    pub verbose: bool,

    /// Wait for debugger to attach before app starts
    #[arg(long)]
    pub wait_for_debugger: bool,

    /// Stream logs after launch
    #[arg(short, long)]
    pub log: bool,

    /// Skip build step and launch existing app
    #[arg(long)]
    pub no_build: bool,

    /// App launch arguments
    #[arg(long)]
    pub launch_options: Option<String>,

    /// App launch environment variables
    #[arg(long)]
    pub launch_env: Option<String>,

    /// Extra xcodebuild arguments
    #[arg(long)]
    pub xcodebuild_options: Option<String>,

    /// Xcodebuild environment variables
    #[arg(long)]
    pub xcodebuild_env: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct RunResult {
    bundle_id: String,
    pid: u32,
    platform: String,
    simulator_udid: Option<String>,
    device_udid: Option<String>,
}

pub async fn run(args: RunArgs, format: OutputFormat) -> Result<()> {
    let project_dir = args.project
        .as_ref()
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::current_dir().unwrap());

    // Load saved config and merge with args
    let saved_config = ProjectConfig::load(&project_dir)?.unwrap_or_default();
    let settings = saved_config.merge_with_args(&BuildSettings {
        workspace: args.workspace.clone(),
        scheme: args.scheme.clone(),
        configuration: args.configuration.clone(),
        simulator: args.simulator.clone(),
        device: args.device.clone(),
        derived_data_path: args.derived_data_path.clone(),
    });

    let scheme = settings.scheme
        .ok_or_else(|| anyhow::anyhow!("No scheme specified. Run 'xdev init' or use --scheme"))?;
    let configuration = settings.configuration.unwrap_or_else(|| "Debug".to_string());
    let derived_data_path = settings.derived_data_path
        .map(PathBuf::from)
        .unwrap_or_else(default_derived_data_path);

    // Build first unless --no-build
    if !args.no_build {
        print_info("Building...", format);

        let build_args = crate::commands::build::BuildArgs {
            project: args.project.clone(),
            workspace: args.workspace.clone(),
            scheme: args.scheme.clone(),
            configuration: args.configuration.clone(),
            simulator: args.simulator.clone(),
            device: args.device.clone(),
            derived_data_path: args.derived_data_path.clone(),
            verbose: args.verbose,
            xcodebuild_options: args.xcodebuild_options.clone(),
            xcodebuild_env: args.xcodebuild_env.clone(),
        };

        crate::commands::build::run(build_args, format).await?;
    }

    // Find built app
    let app_path = find_built_app(&derived_data_path, &scheme, &configuration)
        .ok_or_else(|| anyhow::anyhow!("Built app not found. Run without --no-build to build first."))?;

    let bundle_id = get_bundle_id(&app_path)
        .context("Failed to get bundle ID from app")?;

    // Parse launch arguments
    let launch_args: Vec<String> = args.launch_options
        .as_ref()
        .map(|opts| opts.split_whitespace().map(String::from).collect())
        .unwrap_or_default();

    let launch_env: Vec<(String, String)> = args.launch_env
        .as_ref()
        .map(|env| {
            env.split_whitespace()
                .filter_map(|pair| {
                    pair.split_once('=').map(|(k, v)| (k.to_string(), v.to_string()))
                })
                .collect()
        })
        .unwrap_or_default();

    // Determine platform and launch
    let platform = Platform::from_destination(settings.simulator.as_deref(), settings.device.as_deref());

    let (pid, simulator_udid, device_udid) = match platform {
        Platform::MacOs => {
            print_info("Launching on macOS...", format);

            // Launch native macOS app
            let output = tokio::process::Command::new("open")
                .arg(&app_path)
                .args(&launch_args)
                .output()
                .await?;

            if !output.status.success() {
                bail!("Failed to launch app: {}", String::from_utf8_lossy(&output.stderr));
            }

            // Get PID of launched app
            let pid = get_macos_app_pid(&bundle_id).await.unwrap_or(0);

            (pid, None, None)
        }
        Platform::IosSimulator => {
            let sim_name = settings.simulator.as_ref()
                .ok_or_else(|| anyhow::anyhow!("No simulator specified"))?;

            let sim = simulator::find_simulator(sim_name).await?
                .ok_or_else(|| anyhow::anyhow!("Simulator not found: {}", sim_name))?;

            // Boot simulator if needed
            if sim.state != simulator::SimulatorState::Booted {
                print_info(&format!("Booting simulator {}...", sim.name), format);
                simulator::boot_simulator(&sim.udid).await?;
                simulator::open_simulator_app().await?;
            }

            // Install app
            print_info("Installing app on simulator...", format);
            simulator::install_app(&sim.udid, &app_path).await?;

            // Launch app
            print_info(&format!("Launching {} on {}...", bundle_id, sim.name), format);
            let pid = simulator::launch_app(&sim.udid, &bundle_id, &launch_args, &launch_env).await?;

            (pid, Some(sim.udid), None)
        }
        Platform::IosDevice => {
            let device_id = settings.device.as_ref()
                .ok_or_else(|| anyhow::anyhow!("No device specified"))?;

            let dev = device::find_device(device_id).await?
                .ok_or_else(|| anyhow::anyhow!("Device not found: {}", device_id))?;

            // Install app
            print_info("Installing app on device...", format);
            device::install_app(&dev.udid, &app_path).await?;

            // Launch app
            print_info(&format!("Launching {} on {}...", bundle_id, dev.name), format);
            let pid = device::launch_app(&dev.udid, &bundle_id, &launch_args, args.wait_for_debugger).await?;

            (pid, None, Some(dev.udid))
        }
        _ => bail!("Unsupported platform"),
    };

    let result = RunResult {
        bundle_id: bundle_id.clone(),
        pid,
        platform: format!("{:?}", platform),
        simulator_udid,
        device_udid,
    };

    match format {
        OutputFormat::Human => {
            print_success(&format!("App launched (PID: {})", pid), format);

            if args.wait_for_debugger {
                println!("{}", "Waiting for debugger to attach...".yellow());
            }
        }
        OutputFormat::Json => {
            crate::output::print_json(&StreamEvent::AppLaunch {
                bundle_id: bundle_id.clone(),
                pid,
                platform: format!("{:?}", platform),
            });
            let sim_udid = result.simulator_udid.clone();
            print_data("RUN", result, Some("App launched"), format);

            // Stream logs if requested
            if args.log {
                stream_logs(&bundle_id, sim_udid.as_deref(), format).await?;
            }
            return Ok(());
        }
    }

    // Stream logs if requested (Human format path)
    if args.log {
        stream_logs(&bundle_id, result.simulator_udid.as_deref(), format).await?;
    }

    Ok(())
}

async fn get_macos_app_pid(bundle_id: &str) -> Option<u32> {
    let output = tokio::process::Command::new("pgrep")
        .arg("-f")
        .arg(bundle_id)
        .output()
        .await
        .ok()?;

    String::from_utf8_lossy(&output.stdout)
        .lines()
        .next()
        .and_then(|pid| pid.parse().ok())
}

async fn stream_logs(bundle_id: &str, simulator_udid: Option<&str>, format: OutputFormat) -> Result<()> {
    use tokio::io::{AsyncBufReadExt, BufReader};
    use tokio::process::Command;

    print_info("Streaming logs (Ctrl+C to stop)...", format);

    let mut cmd = if let Some(udid) = simulator_udid {
        // Use simctl for simulator logs
        let mut c = Command::new("xcrun");
        c.args(["simctl", "spawn", udid, "log", "stream",
            "--predicate", &format!("subsystem == '{}'", bundle_id)]);
        c
    } else {
        // Use log command for macOS
        let mut c = Command::new("log");
        c.args(["stream", "--predicate", &format!("subsystem == '{}'", bundle_id)]);
        c
    };

    let mut child = cmd
        .stdout(std::process::Stdio::piped())
        .spawn()?;

    let stdout = child.stdout.take().expect("stdout not captured");
    let reader = BufReader::new(stdout);
    let mut lines = reader.lines();

    while let Ok(Some(line)) = lines.next_line().await {
        match format {
            OutputFormat::Human => {
                println!("{}", line);
            }
            OutputFormat::Json => {
                crate::output::print_json(&StreamEvent::Log {
                    level: crate::output::LogLevel::Info,
                    message: line,
                    source: Some(bundle_id.to_string()),
                });
            }
        }
    }

    Ok(())
}
