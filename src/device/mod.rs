use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::path::Path;
use tokio::process::Command;

/// Physical device information
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Device {
    pub udid: String,
    pub name: String,
    pub platform: String,
    pub os_version: String,
    pub connection_type: ConnectionType,
    pub is_available: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ConnectionType {
    Usb,
    Network,
    Unknown,
}

/// List connected physical devices using devicectl
pub async fn list_devices(platform: Option<&str>, available_only: bool) -> Result<Vec<Device>> {
    // Try devicectl first (Xcode 15+)
    if let Ok(devices) = list_devices_devicectl(platform, available_only).await {
        return Ok(devices);
    }

    // Fallback to ios-deploy or instruments
    list_devices_fallback(platform, available_only).await
}

async fn list_devices_devicectl(platform: Option<&str>, available_only: bool) -> Result<Vec<Device>> {
    let output = Command::new("xcrun")
        .args(["devicectl", "list", "devices", "--json-output", "-"])
        .output()
        .await
        .context("Failed to run devicectl")?;

    if !output.status.success() {
        bail!("devicectl failed: {}", String::from_utf8_lossy(&output.stderr));
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    let data: DevicectlOutput = serde_json::from_str(&stdout)
        .context("Failed to parse devicectl output")?;

    let mut devices = Vec::new();

    for device in data.result.devices {
        let device_platform = &device.hardware.platform;

        // Filter by platform
        if let Some(filter) = platform {
            if !device_platform.eq_ignore_ascii_case(filter) {
                continue;
            }
        }

        // Filter unavailable
        if available_only && device.connection_properties.tunnel_state != "connected" {
            continue;
        }

        let connection_type = match device.connection_properties.transport_type.as_str() {
            "wired" | "usb" => ConnectionType::Usb,
            "localNetwork" | "network" => ConnectionType::Network,
            _ => ConnectionType::Unknown,
        };

        devices.push(Device {
            udid: device.hardware.udid,
            name: device.device_properties.name,
            platform: device_platform.clone(),
            os_version: device.device_properties.os_version_number,
            connection_type,
            is_available: device.connection_properties.tunnel_state == "connected",
            model: Some(device.hardware.product_type),
        });
    }

    Ok(devices)
}

#[derive(Debug, Deserialize)]
struct DevicectlOutput {
    result: DevicectlResult,
}

#[derive(Debug, Deserialize)]
struct DevicectlResult {
    devices: Vec<DevicectlDevice>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct DevicectlDevice {
    hardware: DeviceHardware,
    device_properties: DeviceProperties,
    connection_properties: ConnectionProperties,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct DeviceHardware {
    udid: String,
    platform: String,
    product_type: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct DeviceProperties {
    name: String,
    os_version_number: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ConnectionProperties {
    transport_type: String,
    tunnel_state: String,
}

async fn list_devices_fallback(_platform: Option<&str>, _available_only: bool) -> Result<Vec<Device>> {
    // Try using system_profiler as a fallback
    let output = Command::new("system_profiler")
        .args(["SPUSBDataType", "-json"])
        .output()
        .await?;

    if !output.status.success() {
        return Ok(Vec::new());
    }

    // Parse USB devices looking for Apple devices
    // This is a simplified fallback - full implementation would parse the JSON
    Ok(Vec::new())
}

/// Install app on device using devicectl
pub async fn install_app(udid: &str, app_path: &Path) -> Result<()> {
    let output = Command::new("xcrun")
        .args([
            "devicectl",
            "device",
            "install",
            "app",
            "--device", udid,
            app_path.to_str().unwrap()
        ])
        .output()
        .await
        .context("Failed to install app")?;

    if !output.status.success() {
        bail!("Failed to install app: {}", String::from_utf8_lossy(&output.stderr));
    }

    Ok(())
}

/// Uninstall app from device
pub async fn uninstall_app(udid: &str, bundle_id: &str) -> Result<()> {
    let output = Command::new("xcrun")
        .args([
            "devicectl",
            "device",
            "uninstall",
            "app",
            "--device", udid,
            bundle_id
        ])
        .output()
        .await
        .context("Failed to uninstall app")?;

    if !output.status.success() {
        bail!("Failed to uninstall app: {}", String::from_utf8_lossy(&output.stderr));
    }

    Ok(())
}

/// Launch app on device
pub async fn launch_app(udid: &str, bundle_id: &str, args: &[String], wait_for_debugger: bool) -> Result<u32> {
    let mut cmd_args = vec![
        "devicectl".to_string(),
        "device".to_string(),
        "process".to_string(),
        "launch".to_string(),
        "--device".to_string(),
        udid.to_string(),
    ];

    if wait_for_debugger {
        cmd_args.push("--wait-for-debugger".to_string());
    }

    cmd_args.push(bundle_id.to_string());
    cmd_args.extend(args.iter().cloned());

    let output = Command::new("xcrun")
        .args(&cmd_args)
        .output()
        .await
        .context("Failed to launch app")?;

    if !output.status.success() {
        bail!("Failed to launch app: {}", String::from_utf8_lossy(&output.stderr));
    }

    // Parse PID from output
    let stdout = String::from_utf8_lossy(&output.stdout);
    let pid = stdout.lines()
        .find(|l| l.contains("pid"))
        .and_then(|l| {
            l.split_whitespace()
                .find(|w| w.parse::<u32>().is_ok())
                .and_then(|w| w.parse().ok())
        })
        .unwrap_or(0);

    Ok(pid)
}

/// Terminate app on device
pub async fn terminate_app(udid: &str, bundle_id: &str) -> Result<()> {
    let _output = Command::new("xcrun")
        .args([
            "devicectl",
            "device",
            "process",
            "terminate",
            "--device", udid,
            bundle_id
        ])
        .output()
        .await
        .context("Failed to terminate app")?;

    // Don't fail if app wasn't running
    Ok(())
}

/// Find device by name or UDID
pub async fn find_device(identifier: &str) -> Result<Option<Device>> {
    let devices = list_devices(None, false).await?;

    // Check for "My Mac" special identifier
    if identifier.eq_ignore_ascii_case("My Mac") || identifier.eq_ignore_ascii_case("none") {
        return Ok(Some(Device {
            udid: "local".to_string(),
            name: "My Mac".to_string(),
            platform: "macOS".to_string(),
            os_version: get_macos_version(),
            connection_type: ConnectionType::Unknown,
            is_available: true,
            model: None,
        }));
    }

    // Exact UDID match
    if let Some(device) = devices.iter().find(|d| d.udid == identifier) {
        return Ok(Some(device.clone()));
    }

    // Name match
    if let Some(device) = devices.iter().find(|d| d.name.eq_ignore_ascii_case(identifier)) {
        return Ok(Some(device.clone()));
    }

    // Partial name match
    if let Some(device) = devices.iter().find(|d| d.name.to_lowercase().contains(&identifier.to_lowercase())) {
        return Ok(Some(device.clone()));
    }

    Ok(None)
}

fn get_macos_version() -> String {
    std::process::Command::new("sw_vers")
        .arg("-productVersion")
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .map(|s| s.trim().to_string())
        .unwrap_or_else(|| "Unknown".to_string())
}
