use anyhow::Result;
use clap::Args;
use colored::Colorize;
use serde::Serialize;
use std::path::PathBuf;

use crate::config::ProjectConfig;
use crate::output::{print_data, print_info, print_success, OutputFormat};
use crate::xcode::{XcodeBuildAction, XcodeBuildCommand};
use crate::xcode::build::default_derived_data_path;

#[derive(Args)]
pub struct CleanArgs {
    /// Project directory
    #[arg(short, long)]
    pub project: Option<String>,

    /// Path to workspace (.xcworkspace) or project (.xcodeproj)
    #[arg(short, long)]
    pub workspace: Option<String>,

    /// Scheme name
    #[arg(short, long)]
    pub scheme: Option<String>,

    /// Also delete derived data folder
    #[arg(long)]
    pub derived_data: bool,

    /// Delete all caches (derived data, SPM, Carthage)
    #[arg(long)]
    pub all: bool,

    /// Show verbose output
    #[arg(short, long)]
    pub verbose: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct CleanResult {
    success: bool,
    derived_data_deleted: bool,
    spm_cache_deleted: bool,
    carthage_deleted: bool,
}

pub async fn run(args: CleanArgs, format: OutputFormat) -> Result<()> {
    let project_dir = args.project
        .as_ref()
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::current_dir().unwrap());

    // Load saved config
    let saved_config = ProjectConfig::load(&project_dir)?.unwrap_or_default();

    let workspace = args.workspace
        .or(saved_config.workspace);
    let scheme = args.scheme
        .or(saved_config.scheme);

    let mut result = CleanResult {
        success: true,
        derived_data_deleted: false,
        spm_cache_deleted: false,
        carthage_deleted: false,
    };

    // Clean via xcodebuild if we have workspace and scheme
    if let (Some(ref ws), Some(ref sch)) = (&workspace, &scheme) {
        print_info(&format!("Cleaning {} ({})...", sch.cyan(), ws), format);

        let cmd = XcodeBuildCommand::new(XcodeBuildAction::Clean)
            .workspace(ws)
            .scheme(sch);

        let clean_result = cmd.execute(|line| {
            if args.verbose && format == OutputFormat::Human {
                println!("{}", line);
            }
        }).await?;

        if !clean_result.success {
            result.success = false;
        }
    }

    // Delete derived data if requested
    if args.derived_data || args.all {
        let derived_data = saved_config.derived_data_path
            .map(PathBuf::from)
            .unwrap_or_else(default_derived_data_path);

        if derived_data.exists() {
            print_info(&format!("Deleting derived data: {}", derived_data.display()), format);
            if let Err(e) = std::fs::remove_dir_all(&derived_data) {
                if format == OutputFormat::Human {
                    eprintln!("  {} Failed to delete derived data: {}", "!".yellow(), e);
                }
            } else {
                result.derived_data_deleted = true;
            }
        }
    }

    // Delete SPM cache if --all
    if args.all {
        // SPM cache locations
        let spm_caches: Vec<PathBuf> = [
            Some(project_dir.join(".build")),
            Some(project_dir.join("Package.resolved")),
            dirs::cache_dir().map(|d| d.join("org.swift.swiftpm")),
        ].into_iter().flatten().collect();

        for cache in &spm_caches {
            if cache.exists() {
                print_info(&format!("Deleting SPM cache: {}", cache.display()), format);
                if cache.is_dir() {
                    let _ = std::fs::remove_dir_all(cache);
                } else {
                    let _ = std::fs::remove_file(cache);
                }
                result.spm_cache_deleted = true;
            }
        }

        // Carthage
        let carthage_dir = project_dir.join("Carthage");
        if carthage_dir.exists() {
            print_info(&format!("Deleting Carthage build: {}", carthage_dir.display()), format);
            let _ = std::fs::remove_dir_all(carthage_dir);
            result.carthage_deleted = true;
        }
    }

    match format {
        OutputFormat::Human => {
            if result.success {
                print_success("Clean completed", format);
            } else {
                eprintln!("{} Clean completed with warnings", "!".yellow());
            }
        }
        OutputFormat::Json => {
            print_data("CLEAN", result, Some("Clean completed"), format);
        }
    }

    Ok(())
}
