use anyhow::{Context, Result};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Build output parser for xcodebuild
pub struct BuildOutputParser {
    compile_regex: Regex,
    link_regex: Regex,
    error_regex: Regex,
    warning_regex: Regex,
    phase_regex: Regex,
}

impl BuildOutputParser {
    pub fn new() -> Self {
        Self {
            compile_regex: Regex::new(r"^Compiling\s+(\S+)").unwrap(),
            link_regex: Regex::new(r"^Linking\s+(\S+)").unwrap(),
            error_regex: Regex::new(r"(?:error:|fatal error:)\s*(.+)").unwrap(),
            warning_regex: Regex::new(r"warning:\s*(.+)").unwrap(),
            phase_regex: Regex::new(r"^===\s+(.+)\s+===").unwrap(),
        }
    }

    pub fn parse_line(&self, line: &str) -> Option<BuildEvent> {
        if let Some(caps) = self.error_regex.captures(line) {
            return Some(BuildEvent::Error(caps[1].to_string()));
        }

        if let Some(caps) = self.warning_regex.captures(line) {
            return Some(BuildEvent::Warning(caps[1].to_string()));
        }

        if let Some(caps) = self.compile_regex.captures(line) {
            return Some(BuildEvent::Compiling(caps[1].to_string()));
        }

        if let Some(caps) = self.link_regex.captures(line) {
            return Some(BuildEvent::Linking(caps[1].to_string()));
        }

        if let Some(caps) = self.phase_regex.captures(line) {
            return Some(BuildEvent::Phase(caps[1].to_string()));
        }

        if line.contains("BUILD SUCCEEDED") {
            return Some(BuildEvent::Succeeded);
        }

        if line.contains("BUILD FAILED") {
            return Some(BuildEvent::Failed);
        }

        None
    }
}

impl Default for BuildOutputParser {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Debug, Clone)]
pub enum BuildEvent {
    Phase(String),
    Compiling(String),
    Linking(String),
    Warning(String),
    Error(String),
    Succeeded,
    Failed,
}

/// Find the built app path in derived data
pub fn find_built_app(
    derived_data_path: &Path,
    scheme: &str,
    configuration: &str,
) -> Option<PathBuf> {
    // Standard path: DerivedData/Build/Products/{Configuration}-{platform}/{App}.app
    let products_path = derived_data_path.join("Build/Products");

    if !products_path.exists() {
        return None;
    }

    // Look for configuration directory
    if let Ok(entries) = std::fs::read_dir(&products_path) {
        for entry in entries.flatten() {
            let dir_name = entry.file_name();
            let dir_str = dir_name.to_string_lossy();

            if dir_str.starts_with(configuration) {
                let config_dir = entry.path();
                // Look for .app bundle
                if let Ok(apps) = std::fs::read_dir(&config_dir) {
                    for app_entry in apps.flatten() {
                        let app_path = app_entry.path();
                        if app_path.extension().map_or(false, |e| e == "app") {
                            // Prefer matching scheme name
                            let app_name = app_path.file_stem()
                                .and_then(|n| n.to_str())
                                .unwrap_or("");
                            if app_name == scheme {
                                return Some(app_path);
                            }
                        }
                    }
                    // Return first app if no exact match
                    if let Ok(apps) = std::fs::read_dir(&config_dir) {
                        for app_entry in apps.flatten() {
                            let app_path = app_entry.path();
                            if app_path.extension().map_or(false, |e| e == "app") {
                                return Some(app_path);
                            }
                        }
                    }
                }
            }
        }
    }

    None
}

/// Get default derived data path
pub fn default_derived_data_path() -> PathBuf {
    dirs::home_dir()
        .map(|h| h.join("Library/Developer/Xcode/DerivedData"))
        .unwrap_or_else(|| PathBuf::from("/tmp/DerivedData"))
}

/// Get bundle identifier from Info.plist
pub fn get_bundle_id(app_path: &Path) -> Result<String> {
    let info_plist = app_path.join("Info.plist");

    let plist_value = plist::Value::from_file(&info_plist)
        .with_context(|| format!("Failed to read Info.plist: {}", info_plist.display()))?;

    let dict = plist_value.as_dictionary()
        .context("Info.plist is not a dictionary")?;

    let bundle_id = dict.get("CFBundleIdentifier")
        .and_then(|v| v.as_string())
        .context("CFBundleIdentifier not found in Info.plist")?;

    Ok(bundle_id.to_string())
}

/// Build result with app information
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BuildInfo {
    pub app_path: PathBuf,
    pub bundle_id: String,
    pub configuration: String,
    pub scheme: String,
}
