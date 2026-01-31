use anyhow::{Result, bail};
use clap::Args;
use colored::Colorize;
use serde::Serialize;
use std::path::PathBuf;
use std::time::Instant;

use crate::config::{BuildSettings, ProjectConfig};
use crate::output::{print_data, print_info, print_success, OutputFormat, ProgressIndicator, StreamEvent};
use crate::simulator;
use crate::xcode::{build_destination, Platform, XcodeBuildAction, XcodeBuildCommand};
use crate::xcode::build::{BuildOutputParser, find_built_app, get_bundle_id, default_derived_data_path};

#[derive(Args)]
pub struct BuildArgs {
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

    /// Show build output in console
    #[arg(short, long)]
    pub verbose: bool,

    /// Extra xcodebuild arguments
    #[arg(long)]
    pub xcodebuild_options: Option<String>,

    /// Xcodebuild environment variables
    #[arg(long)]
    pub xcodebuild_env: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct BuildResult {
    success: bool,
    duration_seconds: f64,
    app_path: Option<String>,
    bundle_id: Option<String>,
    scheme: String,
    configuration: String,
    platform: String,
}

pub async fn run(args: BuildArgs, format: OutputFormat) -> Result<()> {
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

    // Validate required settings
    let workspace = settings.workspace
        .ok_or_else(|| anyhow::anyhow!("No workspace specified. Run 'xdev init' or use --workspace"))?;
    let scheme = settings.scheme
        .ok_or_else(|| anyhow::anyhow!("No scheme specified. Run 'xdev init' or use --scheme"))?;
    let configuration = settings.configuration.unwrap_or_else(|| "Debug".to_string());

    // Determine platform and destination
    let platform = Platform::from_destination(settings.simulator.as_deref(), settings.device.as_deref());

    let destination = match platform {
        Platform::MacOs => "platform=macOS".to_string(),
        Platform::MacCatalyst => "platform=macOS,variant=Mac Catalyst".to_string(),
        Platform::IosDevice => {
            let device_id = settings.device.as_ref()
                .ok_or_else(|| anyhow::anyhow!("No device specified"))?;
            build_destination(&platform, device_id)
        }
        Platform::IosSimulator => {
            let sim_name = settings.simulator.as_ref()
                .ok_or_else(|| anyhow::anyhow!("No simulator specified. Run 'xdev init -S \"iPhone 16\"' or use --simulator"))?;

            // Resolve simulator name to UDID if needed
            if let Some(sim) = simulator::find_simulator(sim_name).await? {
                // Boot simulator if needed
                if sim.state != simulator::SimulatorState::Booted {
                    print_info(&format!("Booting simulator {}...", sim.name), format);
                    simulator::boot_simulator(&sim.udid).await?;
                }
                build_destination(&platform, &sim.name)
            } else {
                build_destination(&platform, sim_name)
            }
        }
        _ => build_destination(&platform, ""),
    };

    // Setup derived data path
    let derived_data_path = settings.derived_data_path
        .map(PathBuf::from)
        .unwrap_or_else(default_derived_data_path);

    // Build command
    let mut cmd = XcodeBuildCommand::new(XcodeBuildAction::Build)
        .workspace(&workspace)
        .scheme(&scheme)
        .configuration(&configuration)
        .destination(&destination)
        .derived_data_path(&derived_data_path);

    // Add extra xcodebuild options
    if let Some(ref opts) = args.xcodebuild_options {
        for opt in opts.split_whitespace() {
            cmd = cmd.extra_arg(opt);
        }
    }

    // Add environment variables
    if let Some(ref env) = args.xcodebuild_env {
        for pair in env.split_whitespace() {
            if let Some((key, value)) = pair.split_once('=') {
                cmd = cmd.env(key, value);
            }
        }
    }

    // Emit build start event for JSON
    if format == OutputFormat::Json {
        crate::output::print_json(&StreamEvent::BuildStart {
            scheme: scheme.clone(),
            configuration: configuration.clone(),
        });
    }

    let progress = ProgressIndicator::new(&format!("Building {} ({})", scheme, configuration), format);
    let parser = BuildOutputParser::new();
    let start = Instant::now();

    let result = cmd.execute(|line| {
        if args.verbose && format == OutputFormat::Human {
            println!("{}", line);
        } else if format == OutputFormat::Json {
            if let Some(event) = parser.parse_line(line) {
                match event {
                    crate::xcode::build::BuildEvent::Compiling(file) => {
                        crate::output::print_json(&StreamEvent::BuildProgress {
                            message: format!("Compiling {}", file),
                            percent: None,
                        });
                    }
                    crate::xcode::build::BuildEvent::Error(msg) => {
                        crate::output::print_json(&StreamEvent::Log {
                            level: crate::output::LogLevel::Error,
                            message: msg,
                            source: None,
                        });
                    }
                    crate::xcode::build::BuildEvent::Warning(msg) => {
                        crate::output::print_json(&StreamEvent::Log {
                            level: crate::output::LogLevel::Warning,
                            message: msg,
                            source: None,
                        });
                    }
                    _ => {}
                }
            }
        } else if let Some(event) = parser.parse_line(line) {
            match event {
                crate::xcode::build::BuildEvent::Compiling(file) => {
                    progress.set_message(&format!("Compiling {}", file));
                }
                crate::xcode::build::BuildEvent::Linking(target) => {
                    progress.set_message(&format!("Linking {}", target));
                }
                crate::xcode::build::BuildEvent::Phase(phase) => {
                    progress.set_message(&phase);
                }
                _ => {}
            }
        }
    }).await?;

    let duration = start.elapsed().as_secs_f64();
    progress.finish();

    // Find built app
    let app_path = find_built_app(&derived_data_path, &scheme, &configuration);
    let bundle_id = app_path.as_ref().and_then(|p| get_bundle_id(p).ok());

    let build_result = BuildResult {
        success: result.success,
        duration_seconds: duration,
        app_path: app_path.as_ref().map(|p| p.display().to_string()),
        bundle_id,
        scheme: scheme.clone(),
        configuration: configuration.clone(),
        platform: format!("{:?}", platform),
    };

    match format {
        OutputFormat::Human => {
            if result.success {
                print_success(&format!("Build succeeded in {:.1}s", duration), format);
                if let Some(ref path) = build_result.app_path {
                    println!("  {} {}", "App:".dimmed(), path);
                }
            } else {
                eprintln!("{} Build failed after {:.1}s", "✗".red(), duration);
                if args.verbose {
                    // Errors already printed
                } else {
                    eprintln!("{}", "Run with --verbose to see full output".dimmed());
                }
                std::process::exit(1);
            }
        }
        OutputFormat::Json => {
            crate::output::print_json(&StreamEvent::BuildComplete {
                success: result.success,
                duration_seconds: duration,
                app_path: build_result.app_path.clone(),
            });
            print_data("BUILD", build_result, None, format);
        }
    }

    if !result.success {
        bail!("Build failed");
    }

    Ok(())
}
