use anyhow::{Result, bail};
use clap::Args;
use colored::Colorize;
use serde::Serialize;
use std::path::PathBuf;
use std::time::Instant;

use crate::config::{BuildSettings, ProjectConfig};
use crate::output::{print_data, print_info, print_success, OutputFormat, StreamEvent};
use crate::simulator;
use crate::xcode::{build_destination, Platform, XcodeBuildAction, XcodeBuildCommand};
use crate::xcode::build::{default_derived_data_path, BuildOutputParser};

#[derive(Args)]
pub struct TestArgs {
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

    /// Simulator name/UDID for testing
    #[arg(short = 'S', long)]
    pub simulator: Option<String>,

    /// Physical device name or UDID
    #[arg(short = 'D', long)]
    pub device: Option<String>,

    /// Derived data path
    #[arg(short = 'd', long)]
    pub derived_data_path: Option<String>,

    /// Only run tests matching this filter
    #[arg(short, long)]
    pub filter: Option<String>,

    /// Run tests without building first
    #[arg(long)]
    pub without_building: bool,

    /// Show test output in console
    #[arg(short, long)]
    pub verbose: bool,

    /// Only list available test targets
    #[arg(long)]
    pub list: bool,

    /// Maximum parallel test runners
    #[arg(long)]
    pub parallel_testing_workers: Option<u32>,

    /// Result bundle path for detailed output
    #[arg(long)]
    pub result_bundle_path: Option<String>,

    /// Extra xcodebuild arguments
    #[arg(long)]
    pub xcodebuild_options: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct TestResult {
    success: bool,
    duration_seconds: f64,
    tests_passed: u32,
    tests_failed: u32,
    tests_skipped: u32,
    scheme: String,
    platform: String,
}

#[derive(Debug, Default)]
struct TestStats {
    passed: u32,
    failed: u32,
    skipped: u32,
}

pub async fn run(args: TestArgs, format: OutputFormat) -> Result<()> {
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
        Platform::IosDevice => {
            let device_id = settings.device.as_ref()
                .ok_or_else(|| anyhow::anyhow!("No device specified"))?;
            build_destination(&platform, device_id)
        }
        Platform::IosSimulator => {
            let sim_name = settings.simulator.as_ref()
                .unwrap_or(&"iPhone 16".to_string())
                .clone();

            if let Some(sim) = simulator::find_simulator(&sim_name).await? {
                if sim.state != simulator::SimulatorState::Booted {
                    print_info(&format!("Booting simulator {}...", sim.name), format);
                    simulator::boot_simulator(&sim.udid).await?;
                }
                build_destination(&platform, &sim.name)
            } else {
                build_destination(&platform, &sim_name)
            }
        }
        _ => build_destination(&platform, ""),
    };

    let derived_data_path = settings.derived_data_path
        .map(PathBuf::from)
        .unwrap_or_else(default_derived_data_path);

    // List tests if requested
    if args.list {
        return list_tests(&workspace, &scheme, &destination, format).await;
    }

    // Build test command
    let action = if args.without_building {
        XcodeBuildAction::TestWithoutBuilding
    } else {
        XcodeBuildAction::Test
    };

    let mut cmd = XcodeBuildCommand::new(action)
        .workspace(&workspace)
        .scheme(&scheme)
        .configuration(&configuration)
        .destination(&destination)
        .derived_data_path(&derived_data_path);

    // Add test filter
    if let Some(ref filter) = args.filter {
        cmd = cmd.extra_arg(&format!("-only-testing:{}", filter));
    }

    // Add parallel workers
    if let Some(workers) = args.parallel_testing_workers {
        cmd = cmd.extra_arg("-parallel-testing-enabled").extra_arg("YES");
        cmd = cmd.extra_arg(&format!("-parallel-testing-worker-count:{}", workers));
    }

    // Add result bundle
    if let Some(ref bundle_path) = args.result_bundle_path {
        cmd = cmd.extra_arg("-resultBundlePath").extra_arg(bundle_path);
    }

    // Add extra options
    if let Some(ref opts) = args.xcodebuild_options {
        for opt in opts.split_whitespace() {
            cmd = cmd.extra_arg(opt);
        }
    }

    // Emit test start event
    if format == OutputFormat::Json {
        crate::output::print_json(&StreamEvent::TestStart {
            target: scheme.clone(),
            test_count: None,
            scheme: Some(scheme.clone()),
            filter: args.filter.clone(),
        });
    }

    print_info(&format!("Running tests for {} ({})", scheme.cyan(), configuration), format);

    let _parser = BuildOutputParser::new();
    let mut stats = TestStats::default();
    let start = Instant::now();

    let result = cmd.execute(|line| {
        // Parse test output
        if line.contains("Test Case") && line.contains("passed") {
            stats.passed += 1;
            if args.verbose && format == OutputFormat::Human {
                println!("  {} {}", "✓".green(), extract_test_name(line));
            }
        } else if line.contains("Test Case") && line.contains("failed") {
            stats.failed += 1;
            if format == OutputFormat::Human {
                println!("  {} {}", "✗".red(), extract_test_name(line));
            }
        } else if line.contains("skipped") {
            stats.skipped += 1;
        }

        if format == OutputFormat::Json {
            if line.contains("Test Case") {
                crate::output::print_json(&StreamEvent::TestProgress {
                    message: extract_test_name(line),
                    current: None,
                    total: None,
                });
            }
        } else if args.verbose {
            println!("{}", line);
        }
    }).await?;

    let duration = start.elapsed().as_secs_f64();

    let test_result = TestResult {
        success: result.success && stats.failed == 0,
        duration_seconds: duration,
        tests_passed: stats.passed,
        tests_failed: stats.failed,
        tests_skipped: stats.skipped,
        scheme: scheme.clone(),
        platform: format!("{:?}", platform),
    };

    match format {
        OutputFormat::Human => {
            println!();
            if test_result.success {
                print_success(&format!(
                    "Tests passed: {} passed, {} failed, {} skipped in {:.1}s",
                    stats.passed, stats.failed, stats.skipped, duration
                ), format);
            } else {
                eprintln!(
                    "{} Tests failed: {} passed, {} failed, {} skipped in {:.1}s",
                    "✗".red(), stats.passed, stats.failed, stats.skipped, duration
                );
            }
        }
        OutputFormat::Json => {
            crate::output::print_json(&StreamEvent::TestComplete {
                success: test_result.success,
                passed: stats.passed as usize,
                failed: stats.failed as usize,
                skipped: stats.skipped as usize,
                duration_seconds: duration,
            });
            print_data("TEST", test_result, None, format);
        }
    }

    if !result.success || stats.failed > 0 {
        bail!("Tests failed");
    }

    Ok(())
}

fn extract_test_name(line: &str) -> String {
    // Parse: "Test Case '-[FooTests testBar]' passed"
    if let Some(start) = line.find("'") {
        if let Some(end) = line.rfind("'") {
            if start < end {
                return line[start+1..end].to_string();
            }
        }
    }
    line.to_string()
}

async fn list_tests(workspace: &str, scheme: &str, destination: &str, format: OutputFormat) -> Result<()> {
    let cmd = XcodeBuildCommand::new(XcodeBuildAction::Build)
        .workspace(workspace)
        .scheme(scheme)
        .destination(destination)
        .extra_arg("-showTestPlans");

    let mut tests = Vec::new();

    cmd.execute(|line| {
        if line.contains("Test target") || line.contains("Test case") {
            tests.push(line.trim().to_string());
        }
    }).await?;

    match format {
        OutputFormat::Human => {
            println!("\n{}", "Available Tests:".bold());
            for test in &tests {
                println!("  {}", test);
            }
        }
        OutputFormat::Json => {
            print_data("TEST_LIST", tests, None, format);
        }
    }

    Ok(())
}
