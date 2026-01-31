use anyhow::{Context, Result};
use clap::{Args, Subcommand};
use colored::Colorize;
use serde::Serialize;
use std::path::PathBuf;

use crate::config::{find_workspace, ProjectConfig};
use crate::output::{print_data, print_info, print_success, OutputFormat};
use crate::xcode::project::{create_project, get_package_dependencies, PackageDependency};
use crate::xcode::schemes::{get_configurations, get_schemes, Scheme};

#[derive(Args)]
pub struct ProjectArgs {
    #[command(subcommand)]
    pub command: ProjectCommand,
}

#[derive(Subcommand)]
pub enum ProjectCommand {
    /// List schemes in the project
    Schemes {
        /// Project directory
        #[arg(short, long)]
        project: Option<String>,

        /// Workspace path
        #[arg(short, long)]
        workspace: Option<String>,
    },
    /// List build configurations
    Configs {
        /// Project directory
        #[arg(short, long)]
        project: Option<String>,

        /// Workspace path
        #[arg(short, long)]
        workspace: Option<String>,
    },
    /// Create a new Xcode project
    Create {
        /// Project name
        name: String,

        /// Bundle identifier
        #[arg(short, long)]
        bundle_id: Option<String>,

        /// Target platforms (ios, macos, visionos)
        #[arg(short, long, default_value = "ios")]
        platforms: String,

        /// Output directory
        #[arg(short, long)]
        output: Option<String>,
    },
    /// List Swift package dependencies
    Dependencies {
        /// Project directory
        #[arg(short, long)]
        project: Option<String>,
    },
    /// Show derived data info
    DerivedData {
        /// Project directory
        #[arg(short, long)]
        project: Option<String>,

        /// Clean derived data
        #[arg(long)]
        clean: bool,
    },
    /// Open project in Xcode
    Open {
        /// Project directory
        #[arg(short, long)]
        project: Option<String>,
    },
}

#[allow(dead_code)]
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ProjectInfo {
    workspace: Option<String>,
    schemes: Vec<Scheme>,
    configurations: Vec<String>,
    dependencies: Vec<PackageDependency>,
}

pub async fn run(command: ProjectCommand, format: OutputFormat) -> Result<()> {
    match command {
        ProjectCommand::Schemes { project, workspace } => {
            list_schemes(project, workspace, format).await
        }
        ProjectCommand::Configs { project, workspace } => {
            list_configs(project, workspace, format).await
        }
        ProjectCommand::Create { name, bundle_id, platforms, output } => {
            create_new_project(&name, bundle_id, &platforms, output, format).await
        }
        ProjectCommand::Dependencies { project } => {
            list_dependencies(project, format).await
        }
        ProjectCommand::DerivedData { project, clean } => {
            derived_data_info(project, clean, format).await
        }
        ProjectCommand::Open { project } => {
            open_in_xcode(project, format).await
        }
    }
}

async fn list_schemes(
    project: Option<String>,
    workspace: Option<String>,
    format: OutputFormat,
) -> Result<()> {
    let project_dir = project
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::current_dir().unwrap());

    let ws_path = if let Some(ws) = workspace {
        PathBuf::from(ws)
    } else {
        find_workspace(&project_dir)?
            .context("No workspace or project found")?
    };

    let schemes = get_schemes(&ws_path).await?;

    match format {
        OutputFormat::Human => {
            println!("\n{}", "SCHEMES".bold());
            println!("{}", "═".repeat(40));
            for scheme in &schemes {
                println!("  {} {}", "•".blue(), scheme.name);
            }
            println!();
        }
        OutputFormat::Json => {
            print_data("SCHEMES", schemes, None, format);
        }
    }

    Ok(())
}

async fn list_configs(
    project: Option<String>,
    workspace: Option<String>,
    format: OutputFormat,
) -> Result<()> {
    let project_dir = project
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::current_dir().unwrap());

    let ws_path = if let Some(ws) = workspace {
        PathBuf::from(ws)
    } else {
        find_workspace(&project_dir)?
            .context("No workspace or project found")?
    };

    let configs = get_configurations(&ws_path).await?;

    match format {
        OutputFormat::Human => {
            println!("\n{}", "BUILD CONFIGURATIONS".bold());
            println!("{}", "═".repeat(40));
            for config in &configs {
                println!("  {} {}", "•".blue(), config);
            }
            println!();
        }
        OutputFormat::Json => {
            print_data("CONFIGURATIONS", configs, None, format);
        }
    }

    Ok(())
}

async fn create_new_project(
    name: &str,
    bundle_id: Option<String>,
    platforms: &str,
    output: Option<String>,
    format: OutputFormat,
) -> Result<()> {
    let output_dir = output
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::current_dir().unwrap());

    let bundle = bundle_id.unwrap_or_else(|| format!("com.example.{}", name.to_lowercase()));

    let platform_list: Vec<&str> = platforms.split(',').map(|s| s.trim()).collect();

    print_info(&format!("Creating project '{}'...", name.cyan()), format);

    let project_path = create_project(name, &bundle, &platform_list, &output_dir)?;

    print_success(&format!("Created project at {}", project_path.display()), format);

    if format == OutputFormat::Json {
        print_data("CREATE", serde_json::json!({
            "name": name,
            "bundleId": bundle,
            "path": project_path.display().to_string(),
            "platforms": platform_list,
        }), None, format);
    }

    Ok(())
}

async fn list_dependencies(project: Option<String>, format: OutputFormat) -> Result<()> {
    let project_dir = project
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::current_dir().unwrap());

    let deps = get_package_dependencies(&project_dir).await?;

    match format {
        OutputFormat::Human => {
            println!("\n{}", "SWIFT PACKAGE DEPENDENCIES".bold());
            println!("{}", "═".repeat(50));

            if deps.is_empty() {
                println!("  {} No dependencies found", "!".yellow());
            } else {
                for dep in &deps {
                    println!("  {} {}", "📦".blue(), dep.name.bold());
                    println!("    {} {}", "URL:".dimmed(), dep.url);
                    if let Some(ref v) = dep.version {
                        println!("    {} {}", "Version:".dimmed(), v);
                    }
                    if let Some(ref b) = dep.branch {
                        println!("    {} {}", "Branch:".dimmed(), b);
                    }
                }
            }
            println!();
        }
        OutputFormat::Json => {
            print_data("DEPENDENCIES", deps, None, format);
        }
    }

    Ok(())
}

async fn derived_data_info(project: Option<String>, clean: bool, format: OutputFormat) -> Result<()> {
    let project_dir = project
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::current_dir().unwrap());

    let config = ProjectConfig::load(&project_dir)?;

    let derived_data = config
        .and_then(|c| c.derived_data_path.map(PathBuf::from))
        .unwrap_or_else(crate::xcode::build::default_derived_data_path);

    if clean {
        if derived_data.exists() {
            print_info(&format!("Deleting {}", derived_data.display()), format);
            std::fs::remove_dir_all(&derived_data)?;
            print_success("Derived data deleted", format);
        } else {
            print_info("Derived data directory does not exist", format);
        }
        return Ok(());
    }

    // Calculate size
    let size = if derived_data.exists() {
        calculate_dir_size(&derived_data)
    } else {
        0
    };

    match format {
        OutputFormat::Human => {
            println!("\n{}", "DERIVED DATA".bold());
            println!("{}", "═".repeat(50));
            println!("  {} {}", "Path:".dimmed(), derived_data.display());
            println!("  {} {}", "Size:".dimmed(), format_size(size));
            println!("  {} {}", "Exists:".dimmed(), derived_data.exists());

            if derived_data.exists() {
                println!("\n  {} Use {} to clean", "Tip:".dimmed(), "xdev project derived-data --clean".cyan());
            }
        }
        OutputFormat::Json => {
            print_data("DERIVED_DATA", serde_json::json!({
                "path": derived_data.display().to_string(),
                "sizeBytes": size,
                "exists": derived_data.exists(),
            }), None, format);
        }
    }

    Ok(())
}

async fn open_in_xcode(project: Option<String>, format: OutputFormat) -> Result<()> {
    let project_dir = project
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::current_dir().unwrap());

    let ws_path = find_workspace(&project_dir)?
        .context("No workspace or project found")?;

    print_info(&format!("Opening {}...", ws_path.display()), format);

    tokio::process::Command::new("open")
        .arg(&ws_path)
        .output()
        .await?;

    print_success("Opened in Xcode", format);

    Ok(())
}

fn calculate_dir_size(path: &PathBuf) -> u64 {
    let mut size = 0;
    if let Ok(entries) = std::fs::read_dir(path) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                size += calculate_dir_size(&path);
            } else if let Ok(meta) = path.metadata() {
                size += meta.len();
            }
        }
    }
    size
}

fn format_size(bytes: u64) -> String {
    const KB: u64 = 1024;
    const MB: u64 = KB * 1024;
    const GB: u64 = MB * 1024;

    if bytes >= GB {
        format!("{:.2} GB", bytes as f64 / GB as f64)
    } else if bytes >= MB {
        format!("{:.2} MB", bytes as f64 / MB as f64)
    } else if bytes >= KB {
        format!("{:.2} KB", bytes as f64 / KB as f64)
    } else {
        format!("{} bytes", bytes)
    }
}
