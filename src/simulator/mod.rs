use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::path::Path;
use tokio::process::Command;

/// Simulator information
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Simulator {
    pub udid: String,
    pub name: String,
    pub device_type: String,
    pub runtime: String,
    pub state: SimulatorState,
    pub is_available: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub os_version: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SimulatorState {
    Shutdown,
    Booted,
    Creating,
    Booting,
    ShuttingDown,
}

/// List all simulators
pub async fn list_simulators(platform: Option<&str>, available_only: bool) -> Result<Vec<Simulator>> {
    let output = Command::new("xcrun")
        .args(["simctl", "list", "devices", "-j"])
        .output()
        .await
        .context("Failed to list simulators")?;

    if !output.status.success() {
        bail!("simctl list failed: {}", String::from_utf8_lossy(&output.stderr));
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    let data: SimctlDeviceList = serde_json::from_str(&stdout)
        .context("Failed to parse simctl output")?;

    let mut simulators = Vec::new();

    for (runtime, devices) in data.devices {
        // Parse runtime: com.apple.CoreSimulator.SimRuntime.iOS-17-0 -> iOS 17.0
        let os_version = parse_runtime(&runtime);
        let platform_str = os_version.as_ref()
            .map(|v| v.split_whitespace().next().unwrap_or(""))
            .unwrap_or("");

        // Filter by platform if specified
        if let Some(filter) = platform {
            if !platform_str.eq_ignore_ascii_case(filter) {
                continue;
            }
        }

        for device in devices {
            if available_only && !device.is_available.unwrap_or(false) {
                continue;
            }

            simulators.push(Simulator {
                udid: device.udid,
                name: device.name,
                device_type: device.device_type_identifier.unwrap_or_default(),
                runtime: runtime.clone(),
                state: parse_state(&device.state),
                is_available: device.is_available.unwrap_or(false),
                os_version: os_version.clone(),
            });
        }
    }

    // Sort by name
    simulators.sort_by(|a, b| a.name.cmp(&b.name));

    Ok(simulators)
}

fn parse_runtime(runtime: &str) -> Option<String> {
    // com.apple.CoreSimulator.SimRuntime.iOS-17-0 -> iOS 17.0
    let parts: Vec<&str> = runtime.rsplitn(2, '.').collect();
    if parts.len() == 2 {
        let name = parts[0];
        let os_parts: Vec<&str> = name.split('-').collect();
        if os_parts.len() >= 2 {
            let os_name = os_parts[0];
            let version = os_parts[1..].join(".");
            return Some(format!("{} {}", os_name, version));
        }
    }
    None
}

fn parse_state(state: &str) -> SimulatorState {
    match state.to_lowercase().as_str() {
        "booted" => SimulatorState::Booted,
        "shutdown" => SimulatorState::Shutdown,
        "creating" => SimulatorState::Creating,
        "booting" => SimulatorState::Booting,
        "shuttingdown" | "shutting down" => SimulatorState::ShuttingDown,
        _ => SimulatorState::Shutdown,
    }
}

#[derive(Debug, Deserialize)]
struct SimctlDeviceList {
    devices: std::collections::HashMap<String, Vec<SimctlDevice>>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SimctlDevice {
    udid: String,
    name: String,
    state: String,
    is_available: Option<bool>,
    device_type_identifier: Option<String>,
}

/// Boot a simulator
pub async fn boot_simulator(udid: &str) -> Result<()> {
    let output = Command::new("xcrun")
        .args(["simctl", "boot", udid])
        .output()
        .await
        .context("Failed to boot simulator")?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        // Ignore "already booted" error
        if !stderr.contains("current state: Booted") {
            bail!("Failed to boot simulator: {}", stderr);
        }
    }

    Ok(())
}

/// Shutdown a simulator
pub async fn shutdown_simulator(udid: &str) -> Result<()> {
    let output = Command::new("xcrun")
        .args(["simctl", "shutdown", udid])
        .output()
        .await
        .context("Failed to shutdown simulator")?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        // Ignore "already shutdown" error
        if !stderr.contains("current state: Shutdown") {
            bail!("Failed to shutdown simulator: {}", stderr);
        }
    }

    Ok(())
}

/// Create a new simulator
pub async fn create_simulator(name: &str, device_type: &str, runtime: &str) -> Result<String> {
    // Convert friendly names to identifiers
    let device_type_id = resolve_device_type(device_type).await?;
    let runtime_id = resolve_runtime(runtime).await?;

    let output = Command::new("xcrun")
        .args(["simctl", "create", name, &device_type_id, &runtime_id])
        .output()
        .await
        .context("Failed to create simulator")?;

    if !output.status.success() {
        bail!("Failed to create simulator: {}", String::from_utf8_lossy(&output.stderr));
    }

    let udid = String::from_utf8_lossy(&output.stdout).trim().to_string();
    Ok(udid)
}

/// Delete a simulator
pub async fn delete_simulator(udid: &str) -> Result<()> {
    let output = Command::new("xcrun")
        .args(["simctl", "delete", udid])
        .output()
        .await
        .context("Failed to delete simulator")?;

    if !output.status.success() {
        bail!("Failed to delete simulator: {}", String::from_utf8_lossy(&output.stderr));
    }

    Ok(())
}

/// Erase simulator content and settings
pub async fn erase_simulator(udid: &str) -> Result<()> {
    let output = Command::new("xcrun")
        .args(["simctl", "erase", udid])
        .output()
        .await
        .context("Failed to erase simulator")?;

    if !output.status.success() {
        bail!("Failed to erase simulator: {}", String::from_utf8_lossy(&output.stderr));
    }

    Ok(())
}

/// Open Simulator.app
pub async fn open_simulator_app() -> Result<()> {
    Command::new("open")
        .arg("-a")
        .arg("Simulator")
        .output()
        .await
        .context("Failed to open Simulator.app")?;

    Ok(())
}

/// Install app on simulator
pub async fn install_app(udid: &str, app_path: &Path) -> Result<()> {
    let output = Command::new("xcrun")
        .args(["simctl", "install", udid, app_path.to_str().unwrap()])
        .output()
        .await
        .context("Failed to install app")?;

    if !output.status.success() {
        bail!("Failed to install app: {}", String::from_utf8_lossy(&output.stderr));
    }

    Ok(())
}

/// Launch app on simulator
pub async fn launch_app(udid: &str, bundle_id: &str, args: &[String], _env: &[(String, String)]) -> Result<u32> {
    let mut cmd = Command::new("xcrun");
    cmd.args(["simctl", "launch", udid, bundle_id]);

    // Add launch arguments
    for arg in args {
        cmd.arg(arg);
    }

    let output = cmd.output().await
        .context("Failed to launch app")?;

    if !output.status.success() {
        bail!("Failed to launch app: {}", String::from_utf8_lossy(&output.stderr));
    }

    // Parse PID from output: "com.example.app: 12345"
    let stdout = String::from_utf8_lossy(&output.stdout);
    let pid = stdout.split(':')
        .last()
        .and_then(|p| p.trim().parse::<u32>().ok())
        .unwrap_or(0);

    Ok(pid)
}

/// Terminate app on simulator
pub async fn terminate_app(udid: &str, bundle_id: &str) -> Result<()> {
    let _output = Command::new("xcrun")
        .args(["simctl", "terminate", udid, bundle_id])
        .output()
        .await
        .context("Failed to terminate app")?;

    // Don't fail if app wasn't running
    Ok(())
}

/// Set simulator location
pub async fn set_location(udid: &str, latitude: f64, longitude: f64) -> Result<()> {
    let output = Command::new("xcrun")
        .args([
            "simctl", "location", udid, "set",
            &latitude.to_string(),
            &longitude.to_string()
        ])
        .output()
        .await
        .context("Failed to set location")?;

    if !output.status.success() {
        bail!("Failed to set location: {}", String::from_utf8_lossy(&output.stderr));
    }

    Ok(())
}

/// Add media to simulator
pub async fn add_media(udid: &str, media_path: &Path) -> Result<()> {
    let output = Command::new("xcrun")
        .args(["simctl", "addmedia", udid, media_path.to_str().unwrap()])
        .output()
        .await
        .context("Failed to add media")?;

    if !output.status.success() {
        bail!("Failed to add media: {}", String::from_utf8_lossy(&output.stderr));
    }

    Ok(())
}

/// Open URL in simulator
pub async fn open_url(udid: &str, url: &str) -> Result<()> {
    let output = Command::new("xcrun")
        .args(["simctl", "openurl", udid, url])
        .output()
        .await
        .context("Failed to open URL")?;

    if !output.status.success() {
        bail!("Failed to open URL: {}", String::from_utf8_lossy(&output.stderr));
    }

    Ok(())
}

/// Find simulator by name or UDID
pub async fn find_simulator(identifier: &str) -> Result<Option<Simulator>> {
    let simulators = list_simulators(None, false).await?;

    // First try exact UDID match
    if let Some(sim) = simulators.iter().find(|s| s.udid == identifier) {
        return Ok(Some(sim.clone()));
    }

    // Then try name match
    if let Some(sim) = simulators.iter().find(|s| s.name.eq_ignore_ascii_case(identifier)) {
        return Ok(Some(sim.clone()));
    }

    // Partial name match
    if let Some(sim) = simulators.iter().find(|s| s.name.to_lowercase().contains(&identifier.to_lowercase())) {
        return Ok(Some(sim.clone()));
    }

    Ok(None)
}

/// Get booted simulators
pub async fn get_booted_simulators() -> Result<Vec<Simulator>> {
    let simulators = list_simulators(None, false).await?;
    Ok(simulators.into_iter().filter(|s| s.state == SimulatorState::Booted).collect())
}

/// Resolve device type name to identifier
async fn resolve_device_type(name: &str) -> Result<String> {
    let output = Command::new("xcrun")
        .args(["simctl", "list", "devicetypes", "-j"])
        .output()
        .await?;

    if output.status.success() {
        let stdout = String::from_utf8_lossy(&output.stdout);
        if let Ok(data) = serde_json::from_str::<DeviceTypeList>(&stdout) {
            // Exact match first
            if let Some(dt) = data.device_types.iter().find(|d| d.name.eq_ignore_ascii_case(name)) {
                return Ok(dt.identifier.clone());
            }
            // Partial match
            if let Some(dt) = data.device_types.iter().find(|d| d.name.to_lowercase().contains(&name.to_lowercase())) {
                return Ok(dt.identifier.clone());
            }
        }
    }

    // Return as-is if not found (might be an identifier already)
    Ok(name.to_string())
}

/// Resolve runtime name to identifier
async fn resolve_runtime(name: &str) -> Result<String> {
    let output = Command::new("xcrun")
        .args(["simctl", "list", "runtimes", "-j"])
        .output()
        .await?;

    if output.status.success() {
        let stdout = String::from_utf8_lossy(&output.stdout);
        if let Ok(data) = serde_json::from_str::<RuntimeList>(&stdout) {
            // Try matching "iOS 17.0" or "iOS-17-0" or "iOS-17.0"
            let normalized = name.replace('-', " ").replace('.', " ");
            for runtime in &data.runtimes {
                let rt_normalized = runtime.name.replace('-', " ").replace('.', " ");
                if rt_normalized.eq_ignore_ascii_case(&normalized) {
                    return Ok(runtime.identifier.clone());
                }
            }
            // Partial match
            if let Some(rt) = data.runtimes.iter().find(|r| r.name.to_lowercase().contains(&name.to_lowercase())) {
                return Ok(rt.identifier.clone());
            }
        }
    }

    // Return as-is if not found
    Ok(name.to_string())
}

#[derive(Debug, Deserialize)]
struct DeviceTypeList {
    #[serde(rename = "devicetypes")]
    device_types: Vec<DeviceType>,
}

#[derive(Debug, Deserialize)]
struct DeviceType {
    name: String,
    identifier: String,
}

#[derive(Debug, Deserialize)]
struct RuntimeList {
    runtimes: Vec<Runtime>,
}

#[derive(Debug, Deserialize)]
struct Runtime {
    name: String,
    identifier: String,
}

/// List available device types
pub async fn list_device_types() -> Result<Vec<DeviceTypeInfo>> {
    let output = Command::new("xcrun")
        .args(["simctl", "list", "devicetypes", "-j"])
        .output()
        .await?;

    if !output.status.success() {
        bail!("Failed to list device types");
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    let data: DeviceTypeList = serde_json::from_str(&stdout)?;

    Ok(data.device_types.into_iter().map(|d| DeviceTypeInfo {
        name: d.name,
        identifier: d.identifier,
    }).collect())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeviceTypeInfo {
    pub name: String,
    pub identifier: String,
}

/// List installed runtimes
pub async fn list_runtimes() -> Result<Vec<RuntimeInfo>> {
    let output = Command::new("xcrun")
        .args(["simctl", "list", "runtimes", "-j"])
        .output()
        .await?;

    if !output.status.success() {
        bail!("Failed to list runtimes");
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    let data: RuntimeListFull = serde_json::from_str(&stdout)?;

    Ok(data.runtimes.into_iter().map(|r| RuntimeInfo {
        name: r.name,
        identifier: r.identifier,
        version: r.version,
        is_available: r.is_available,
    }).collect())
}

#[derive(Debug, Deserialize)]
struct RuntimeListFull {
    runtimes: Vec<RuntimeFull>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RuntimeFull {
    name: String,
    identifier: String,
    version: String,
    is_available: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeInfo {
    pub name: String,
    pub identifier: String,
    pub version: String,
    pub is_available: bool,
}
