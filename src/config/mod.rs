#![allow(dead_code)]

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

const CONFIG_FILENAME: &str = ".xdev.json";

/// Project configuration saved by `xdev init`
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ProjectConfig {
    /// Path to .xcworkspace or .xcodeproj
    pub workspace: Option<String>,

    /// Scheme name
    pub scheme: Option<String>,

    /// Build configuration (Debug/Release)
    pub configuration: Option<String>,

    /// Simulator name or UDID
    pub simulator: Option<String>,

    /// Device name or UDID
    pub device: Option<String>,

    /// Derived data path
    pub derived_data_path: Option<String>,

    /// Last updated timestamp
    pub updated_at: Option<String>,
}

impl ProjectConfig {
    /// Load config from project directory
    pub fn load(project_dir: &Path) -> Result<Option<Self>> {
        let config_path = project_dir.join(CONFIG_FILENAME);
        if !config_path.exists() {
            return Ok(None);
        }

        let content = std::fs::read_to_string(&config_path)
            .with_context(|| format!("Failed to read config file: {}", config_path.display()))?;

        let config: Self = serde_json::from_str(&content)
            .with_context(|| format!("Failed to parse config file: {}", config_path.display()))?;

        Ok(Some(config))
    }

    /// Save config to project directory
    pub fn save(&self, project_dir: &Path) -> Result<PathBuf> {
        let config_path = project_dir.join(CONFIG_FILENAME);

        let content = serde_json::to_string_pretty(self)
            .context("Failed to serialize config")?;

        std::fs::write(&config_path, content)
            .with_context(|| format!("Failed to write config file: {}", config_path.display()))?;

        Ok(config_path)
    }

    /// Check if config exists in project directory
    pub fn exists(project_dir: &Path) -> bool {
        project_dir.join(CONFIG_FILENAME).exists()
    }

    /// Merge with command-line arguments (CLI args take precedence)
    pub fn merge_with_args(&self, args: &BuildSettings) -> BuildSettings {
        BuildSettings {
            workspace: args.workspace.clone().or_else(|| self.workspace.clone()),
            scheme: args.scheme.clone().or_else(|| self.scheme.clone()),
            configuration: args.configuration.clone().or_else(|| self.configuration.clone()),
            simulator: args.simulator.clone().or_else(|| self.simulator.clone()),
            device: args.device.clone().or_else(|| self.device.clone()),
            derived_data_path: args.derived_data_path.clone().or_else(|| self.derived_data_path.clone()),
        }
    }
}

/// Common build settings used across build/run/test commands
#[derive(Debug, Clone, Default)]
pub struct BuildSettings {
    pub workspace: Option<String>,
    pub scheme: Option<String>,
    pub configuration: Option<String>,
    pub simulator: Option<String>,
    pub device: Option<String>,
    pub derived_data_path: Option<String>,
}

/// CLI config file (passed via --config)
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CliConfig {
    pub workspace: Option<String>,
    pub scheme: Option<String>,
    pub configuration: Option<String>,
    pub simulator: Option<String>,
    pub device: Option<String>,
    pub derived_data_path: Option<String>,
    pub xcodebuild_options: Option<Vec<String>>,
    pub xcodebuild_env: Option<std::collections::HashMap<String, String>>,
}

impl CliConfig {
    pub fn load(path: &Path) -> Result<Self> {
        let content = std::fs::read_to_string(path)
            .with_context(|| format!("Failed to read config file: {}", path.display()))?;

        let config: Self = serde_json::from_str(&content)
            .with_context(|| format!("Failed to parse config file: {}", path.display()))?;

        Ok(config)
    }
}

/// Find the project directory (containing .xcworkspace or .xcodeproj)
pub fn find_project_dir(start_dir: &Path) -> Option<PathBuf> {
    let mut current = start_dir.to_path_buf();

    loop {
        // Check for Xcode project files
        if let Ok(entries) = std::fs::read_dir(&current) {
            for entry in entries.flatten() {
                let path = entry.path();
                if let Some(ext) = path.extension() {
                    if ext == "xcworkspace" || ext == "xcodeproj" {
                        return Some(current);
                    }
                }
            }
        }

        // Check for config file
        if current.join(CONFIG_FILENAME).exists() {
            return Some(current);
        }

        // Go up one level
        if !current.pop() {
            return None;
        }
    }
}

/// Find workspace or project file in directory
pub fn find_workspace(dir: &Path) -> Result<Option<PathBuf>> {
    let mut workspaces = Vec::new();
    let mut projects = Vec::new();

    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if let Some(ext) = path.extension() {
                if ext == "xcworkspace" {
                    workspaces.push(path);
                } else if ext == "xcodeproj" {
                    projects.push(path);
                }
            }
        }
    }

    // Prefer workspace over project
    if !workspaces.is_empty() {
        // Filter out Pods workspace if there's a main one
        workspaces.sort();
        let main_workspace = workspaces.iter()
            .find(|w| !w.file_stem().map_or(false, |s| s == "Pods"))
            .cloned();
        return Ok(main_workspace.or_else(|| workspaces.first().cloned()));
    }

    Ok(projects.first().cloned())
}
