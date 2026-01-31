#![allow(dead_code)]

pub mod build;
pub mod project;
pub mod schemes;

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;

/// Check if xcodebuild is available
pub async fn check_xcodebuild() -> Result<()> {
    let output = Command::new("xcodebuild")
        .arg("-version")
        .output()
        .await
        .context("Failed to run xcodebuild. Is Xcode installed?")?;

    if !output.status.success() {
        bail!("xcodebuild failed. Please ensure Xcode command line tools are installed.");
    }

    Ok(())
}

/// Get Xcode version
pub async fn get_xcode_version() -> Result<XcodeVersion> {
    let output = Command::new("xcodebuild")
        .arg("-version")
        .output()
        .await
        .context("Failed to get Xcode version")?;

    if !output.status.success() {
        bail!("Failed to get Xcode version");
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    let lines: Vec<&str> = stdout.lines().collect();

    // Parse "Xcode 15.0" and "Build version 15A240d"
    let version = lines.first()
        .and_then(|l| l.strip_prefix("Xcode "))
        .unwrap_or("unknown")
        .to_string();

    let build = lines.get(1)
        .and_then(|l| l.strip_prefix("Build version "))
        .unwrap_or("unknown")
        .to_string();

    Ok(XcodeVersion { version, build })
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct XcodeVersion {
    pub version: String,
    pub build: String,
}

/// Run xcodebuild command with streaming output
pub struct XcodeBuildCommand {
    workspace: Option<PathBuf>,
    scheme: Option<String>,
    configuration: Option<String>,
    destination: Option<String>,
    derived_data_path: Option<PathBuf>,
    action: XcodeBuildAction,
    extra_args: Vec<String>,
    env_vars: HashMap<String, String>,
}

#[derive(Debug, Clone)]
pub enum XcodeBuildAction {
    Build,
    Test,
    TestWithoutBuilding,
    Clean,
    Archive,
}

impl XcodeBuildAction {
    fn as_str(&self) -> &'static str {
        match self {
            Self::Build => "build",
            Self::Test => "test",
            Self::TestWithoutBuilding => "test-without-building",
            Self::Clean => "clean",
            Self::Archive => "archive",
        }
    }
}

impl XcodeBuildCommand {
    pub fn new(action: XcodeBuildAction) -> Self {
        Self {
            workspace: None,
            scheme: None,
            configuration: None,
            destination: None,
            derived_data_path: None,
            action,
            extra_args: Vec::new(),
            env_vars: HashMap::new(),
        }
    }

    pub fn workspace(mut self, path: impl AsRef<Path>) -> Self {
        self.workspace = Some(path.as_ref().to_path_buf());
        self
    }

    pub fn scheme(mut self, scheme: impl Into<String>) -> Self {
        self.scheme = Some(scheme.into());
        self
    }

    pub fn configuration(mut self, config: impl Into<String>) -> Self {
        self.configuration = Some(config.into());
        self
    }

    pub fn destination(mut self, destination: impl Into<String>) -> Self {
        self.destination = Some(destination.into());
        self
    }

    pub fn derived_data_path(mut self, path: impl AsRef<Path>) -> Self {
        self.derived_data_path = Some(path.as_ref().to_path_buf());
        self
    }

    pub fn extra_arg(mut self, arg: impl Into<String>) -> Self {
        self.extra_args.push(arg.into());
        self
    }

    pub fn env(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.env_vars.insert(key.into(), value.into());
        self
    }

    pub fn build_args(&self) -> Vec<String> {
        let mut args = Vec::new();

        if let Some(ref workspace) = self.workspace {
            let ext = workspace.extension().and_then(|e| e.to_str());
            match ext {
                Some("xcworkspace") => {
                    args.push("-workspace".to_string());
                    args.push(workspace.display().to_string());
                }
                Some("xcodeproj") => {
                    args.push("-project".to_string());
                    args.push(workspace.display().to_string());
                }
                _ => {}
            }
        }

        if let Some(ref scheme) = self.scheme {
            args.push("-scheme".to_string());
            args.push(scheme.clone());
        }

        if let Some(ref config) = self.configuration {
            args.push("-configuration".to_string());
            args.push(config.clone());
        }

        if let Some(ref destination) = self.destination {
            args.push("-destination".to_string());
            args.push(destination.clone());
        }

        if let Some(ref path) = self.derived_data_path {
            args.push("-derivedDataPath".to_string());
            args.push(path.display().to_string());
        }

        args.push(self.action.as_str().to_string());

        args.extend(self.extra_args.clone());

        args
    }

    /// Execute the command and stream output
    pub async fn execute<F>(&self, mut on_line: F) -> Result<XcodeBuildResult>
    where
        F: FnMut(&str),
    {
        let args = self.build_args();

        let mut cmd = Command::new("xcodebuild");
        cmd.args(&args)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        for (key, value) in &self.env_vars {
            cmd.env(key, value);
        }

        let mut child = cmd.spawn()
            .context("Failed to spawn xcodebuild")?;

        let stdout = child.stdout.take().expect("stdout not captured");
        let stderr = child.stderr.take().expect("stderr not captured");

        let stdout_reader = BufReader::new(stdout);
        let stderr_reader = BufReader::new(stderr);

        let mut stdout_lines = stdout_reader.lines();
        let mut stderr_lines = stderr_reader.lines();

        let mut all_output = String::new();

        loop {
            tokio::select! {
                line = stdout_lines.next_line() => {
                    match line {
                        Ok(Some(line)) => {
                            on_line(&line);
                            all_output.push_str(&line);
                            all_output.push('\n');
                        }
                        Ok(None) => break,
                        Err(e) => {
                            eprintln!("Error reading stdout: {}", e);
                            break;
                        }
                    }
                }
                line = stderr_lines.next_line() => {
                    match line {
                        Ok(Some(line)) => {
                            on_line(&line);
                            all_output.push_str(&line);
                            all_output.push('\n');
                        }
                        Ok(None) => {}
                        Err(e) => {
                            eprintln!("Error reading stderr: {}", e);
                        }
                    }
                }
            }
        }

        let status = child.wait().await
            .context("Failed to wait for xcodebuild")?;

        Ok(XcodeBuildResult {
            success: status.success(),
            exit_code: status.code().unwrap_or(-1),
            output: all_output,
        })
    }
}

#[derive(Debug)]
pub struct XcodeBuildResult {
    pub success: bool,
    pub exit_code: i32,
    pub output: String,
}

impl XcodeBuildResult {
    /// Find the built app path from build output
    pub fn find_app_path(&self) -> Option<PathBuf> {
        // Look for "BUILD SUCCEEDED" and parse the path
        for line in self.output.lines() {
            if line.contains("Touch ") && line.contains(".app") {
                if let Some(start) = line.find('/') {
                    let path = &line[start..];
                    if path.ends_with(".app") {
                        return Some(PathBuf::from(path));
                    }
                }
            }
        }
        None
    }
}

/// Destination string for xcodebuild
pub fn build_destination(platform: &Platform, identifier: &str) -> String {
    match platform {
        Platform::IosSimulator => format!("platform=iOS Simulator,name={}", identifier),
        Platform::IosDevice => format!("platform=iOS,id={}", identifier),
        Platform::MacOs => "platform=macOS".to_string(),
        Platform::MacCatalyst => "platform=macOS,variant=Mac Catalyst".to_string(),
        Platform::TvOsSimulator => format!("platform=tvOS Simulator,name={}", identifier),
        Platform::WatchOsSimulator => format!("platform=watchOS Simulator,name={}", identifier),
        Platform::VisionOsSimulator => format!("platform=visionOS Simulator,name={}", identifier),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Platform {
    IosSimulator,
    IosDevice,
    MacOs,
    MacCatalyst,
    TvOsSimulator,
    WatchOsSimulator,
    VisionOsSimulator,
}

impl Platform {
    pub fn from_destination(simulator: Option<&str>, device: Option<&str>) -> Self {
        if let Some(device) = device {
            if device.eq_ignore_ascii_case("My Mac") || device.eq_ignore_ascii_case("none") {
                return Platform::MacOs;
            }
            if device.eq_ignore_ascii_case("My Mac Catalyst") {
                return Platform::MacCatalyst;
            }
            return Platform::IosDevice;
        }

        if let Some(sim) = simulator {
            if sim.eq_ignore_ascii_case("none") {
                return Platform::MacOs;
            }
            // Could detect tvOS/watchOS/visionOS from simulator name
            return Platform::IosSimulator;
        }

        Platform::IosSimulator
    }
}
