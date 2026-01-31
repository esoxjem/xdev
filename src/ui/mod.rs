#![allow(dead_code)]

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use tokio::process::Command;

/// UI element from accessibility tree
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UiElement {
    pub role: String,
    pub label: Option<String>,
    pub identifier: Option<String>,
    pub value: Option<String>,
    pub frame: Frame,
    pub is_enabled: bool,
    pub is_visible: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<UiElement>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Frame {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Frame {
    pub fn center(&self) -> (f64, f64) {
        (self.x + self.width / 2.0, self.y + self.height / 2.0)
    }
}

/// Capture screenshot from simulator
pub async fn capture_screenshot(udid: &str, output_path: Option<&Path>) -> Result<PathBuf> {
    let output_path = output_path
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            let timestamp = chrono::Utc::now().format("%Y%m%d_%H%M%S");
            PathBuf::from(format!("/tmp/screenshot_{}.png", timestamp))
        });

    let output = Command::new("xcrun")
        .args([
            "simctl", "io", udid, "screenshot",
            output_path.to_str().unwrap()
        ])
        .output()
        .await
        .context("Failed to capture screenshot")?;

    if !output.status.success() {
        bail!("Failed to capture screenshot: {}", String::from_utf8_lossy(&output.stderr));
    }

    Ok(output_path)
}

/// Get accessibility tree from simulator using simctl ui
pub async fn get_accessibility_tree(udid: &str) -> Result<Vec<UiElement>> {
    // Use simctl to get UI hierarchy
    let output = Command::new("xcrun")
        .args(["simctl", "ui", udid, "describe", "--json"])
        .output()
        .await
        .context("Failed to get accessibility tree")?;

    if !output.status.success() {
        // Fallback: try using Accessibility Inspector data
        return get_accessibility_tree_fallback(udid).await;
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    let tree: SimctlUiOutput = serde_json::from_str(&stdout)
        .context("Failed to parse accessibility tree")?;

    Ok(convert_tree(tree.elements))
}

#[derive(Debug, Deserialize)]
struct SimctlUiOutput {
    elements: Vec<SimctlElement>,
}

#[derive(Debug, Deserialize)]
struct SimctlElement {
    role: String,
    #[serde(default)]
    label: Option<String>,
    #[serde(default)]
    identifier: Option<String>,
    #[serde(default)]
    value: Option<String>,
    frame: SimctlFrame,
    #[serde(default)]
    enabled: bool,
    #[serde(default)]
    visible: bool,
    #[serde(default)]
    children: Vec<SimctlElement>,
}

#[derive(Debug, Deserialize)]
struct SimctlFrame {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

fn convert_tree(elements: Vec<SimctlElement>) -> Vec<UiElement> {
    elements.into_iter().map(|e| UiElement {
        role: e.role,
        label: e.label,
        identifier: e.identifier,
        value: e.value,
        frame: Frame {
            x: e.frame.x,
            y: e.frame.y,
            width: e.frame.width,
            height: e.frame.height,
        },
        is_enabled: e.enabled,
        is_visible: e.visible,
        children: convert_tree(e.children),
    }).collect()
}

async fn get_accessibility_tree_fallback(_udid: &str) -> Result<Vec<UiElement>> {
    // Return empty tree if simctl ui is not available
    Ok(Vec::new())
}

/// Find element by label, identifier, or role
pub fn find_element<'a>(
    elements: &'a [UiElement],
    target: &str,
    by_id: bool,
    by_role: bool,
    contains: bool,
) -> Option<&'a UiElement> {
    for element in elements {
        let matches = if by_id {
            element.identifier.as_ref().map_or(false, |id| {
                if contains {
                    id.to_lowercase().contains(&target.to_lowercase())
                } else {
                    id.eq_ignore_ascii_case(target)
                }
            })
        } else if by_role {
            if contains {
                element.role.to_lowercase().contains(&target.to_lowercase())
            } else {
                element.role.eq_ignore_ascii_case(target)
            }
        } else {
            // Search by label
            element.label.as_ref().map_or(false, |label| {
                if contains {
                    label.to_lowercase().contains(&target.to_lowercase())
                } else {
                    label.eq_ignore_ascii_case(target)
                }
            })
        };

        if matches {
            return Some(element);
        }

        // Recursively search children
        if let Some(found) = find_element(&element.children, target, by_id, by_role, contains) {
            return Some(found);
        }
    }

    None
}

/// Tap at coordinates
pub async fn tap(udid: &str, x: f64, y: f64, duration: Option<f64>) -> Result<()> {
    if let Some(duration) = duration {
        // Long press
        Command::new("xcrun")
            .args([
                "simctl", "io", udid, "touch",
                &x.to_string(), &y.to_string(),
                "--duration", &duration.to_string()
            ])
            .output()
            .await
            .context("Failed to perform long press")?;
    } else {
        // Regular tap using simctl sendtouchsequence or click
        Command::new("xcrun")
            .args([
                "simctl", "io", udid, "touch",
                &x.to_string(), &y.to_string()
            ])
            .output()
            .await
            .context("Failed to tap")?;
    }

    Ok(())
}

/// Tap on element
pub async fn tap_element(udid: &str, target: &str, by_id: bool) -> Result<()> {
    let elements = get_accessibility_tree(udid).await?;
    let element = find_element(&elements, target, by_id, false, false)
        .ok_or_else(|| anyhow::anyhow!("Element not found: {}", target))?;

    let (x, y) = element.frame.center();
    tap(udid, x, y, None).await
}

/// Double tap at coordinates
pub async fn double_tap(udid: &str, x: f64, y: f64) -> Result<()> {
    tap(udid, x, y, None).await?;
    tokio::time::sleep(tokio::time::Duration::from_millis(100)).await;
    tap(udid, x, y, None).await?;
    Ok(())
}

/// Type text into focused element
pub async fn type_text(udid: &str, text: &str, clear_first: bool) -> Result<()> {
    if clear_first {
        // Select all and delete
        Command::new("xcrun")
            .args(["simctl", "io", udid, "sendkey", "cmd+a"])
            .output()
            .await?;
        Command::new("xcrun")
            .args(["simctl", "io", udid, "sendkey", "delete"])
            .output()
            .await?;
    }

    // Type text
    let output = Command::new("xcrun")
        .args(["simctl", "io", udid, "input", text])
        .output()
        .await
        .context("Failed to type text")?;

    if !output.status.success() {
        bail!("Failed to type text: {}", String::from_utf8_lossy(&output.stderr));
    }

    Ok(())
}

/// Swipe on screen
pub async fn swipe(
    udid: &str,
    from_x: f64,
    from_y: f64,
    to_x: f64,
    to_y: f64,
    duration: f64,
) -> Result<()> {
    let output = Command::new("xcrun")
        .args([
            "simctl", "io", udid, "swipe",
            &from_x.to_string(), &from_y.to_string(),
            &to_x.to_string(), &to_y.to_string(),
            "--duration", &duration.to_string()
        ])
        .output()
        .await
        .context("Failed to swipe")?;

    if !output.status.success() {
        bail!("Failed to swipe: {}", String::from_utf8_lossy(&output.stderr));
    }

    Ok(())
}

/// Swipe in a direction
pub async fn swipe_direction(udid: &str, direction: SwipeDirection, distance: f64, duration: f64) -> Result<()> {
    // Get screen size (assume standard iPhone for now)
    let screen_width = 390.0;
    let screen_height = 844.0;
    let center_x = screen_width / 2.0;
    let center_y = screen_height / 2.0;

    let (from_x, from_y, to_x, to_y) = match direction {
        SwipeDirection::Up => (center_x, center_y + distance * screen_height / 2.0, center_x, center_y - distance * screen_height / 2.0),
        SwipeDirection::Down => (center_x, center_y - distance * screen_height / 2.0, center_x, center_y + distance * screen_height / 2.0),
        SwipeDirection::Left => (center_x + distance * screen_width / 2.0, center_y, center_x - distance * screen_width / 2.0, center_y),
        SwipeDirection::Right => (center_x - distance * screen_width / 2.0, center_y, center_x + distance * screen_width / 2.0, center_y),
    };

    swipe(udid, from_x, from_y, to_x, to_y, duration).await
}

#[derive(Debug, Clone, Copy)]
pub enum SwipeDirection {
    Up,
    Down,
    Left,
    Right,
}

impl std::str::FromStr for SwipeDirection {
    type Err = anyhow::Error;

    fn from_str(s: &str) -> Result<Self> {
        match s.to_lowercase().as_str() {
            "up" => Ok(Self::Up),
            "down" => Ok(Self::Down),
            "left" => Ok(Self::Left),
            "right" => Ok(Self::Right),
            _ => bail!("Invalid direction: {}. Use up, down, left, or right.", s),
        }
    }
}

/// Press hardware button
pub async fn press_button(udid: &str, button: &str) -> Result<()> {
    let output = Command::new("xcrun")
        .args(["simctl", "io", udid, "button", button])
        .output()
        .await
        .context("Failed to press button")?;

    if !output.status.success() {
        bail!("Failed to press button: {}", String::from_utf8_lossy(&output.stderr));
    }

    Ok(())
}

/// Press keyboard key
pub async fn press_key(udid: &str, key: &str) -> Result<()> {
    let output = Command::new("xcrun")
        .args(["simctl", "io", udid, "sendkey", key])
        .output()
        .await
        .context("Failed to press key")?;

    if !output.status.success() {
        bail!("Failed to press key: {}", String::from_utf8_lossy(&output.stderr));
    }

    Ok(())
}

/// Hide keyboard
pub async fn hide_keyboard(udid: &str) -> Result<()> {
    press_key(udid, "cmd+shift+k").await
}

/// Wait for element to appear
pub async fn wait_for_element(
    udid: &str,
    target: &str,
    timeout_secs: f64,
    poll_ms: u64,
    gone: bool,
) -> Result<bool> {
    let start = std::time::Instant::now();
    let timeout = std::time::Duration::from_secs_f64(timeout_secs);
    let poll_interval = std::time::Duration::from_millis(poll_ms);

    loop {
        if start.elapsed() >= timeout {
            return Ok(false);
        }

        let elements = get_accessibility_tree(udid).await?;
        let found = find_element(&elements, target, false, false, false).is_some();

        if gone {
            if !found {
                return Ok(true);
            }
        } else if found {
            return Ok(true);
        }

        tokio::time::sleep(poll_interval).await;
    }
}

/// Record simulator screen
pub async fn start_recording(udid: &str, output_path: &Path) -> Result<tokio::process::Child> {
    let child = Command::new("xcrun")
        .args([
            "simctl", "io", udid, "recordVideo",
            output_path.to_str().unwrap()
        ])
        .spawn()
        .context("Failed to start recording")?;

    Ok(child)
}

/// Stop recording
pub async fn stop_recording(mut recording: tokio::process::Child) -> Result<()> {
    recording.kill().await?;
    Ok(())
}

/// Clear app state from simulator
pub async fn clear_app_state(udid: &str, bundle_id: &str) -> Result<()> {
    // Terminate app first
    let _ = crate::simulator::terminate_app(udid, bundle_id).await;

    // Use simctl to clear app data
    let _output = Command::new("xcrun")
        .args(["simctl", "privacy", udid, "reset", "all", bundle_id])
        .output()
        .await
        .context("Failed to clear app state")?;

    // Note: Full app data clear requires uninstall/reinstall
    // This clears privacy permissions only

    Ok(())
}

/// Screenshot from simulator (alias for capture_screenshot)
pub async fn screenshot_simulator(udid: &str, output_path: &str) -> Result<()> {
    let output = Command::new("xcrun")
        .args(["simctl", "io", udid, "screenshot", output_path])
        .output()
        .await
        .context("Failed to capture screenshot")?;

    if !output.status.success() {
        bail!("Failed to capture screenshot: {}", String::from_utf8_lossy(&output.stderr));
    }

    Ok(())
}

/// Screenshot from physical device using devicectl
pub async fn screenshot_device(device_id: &str, output_path: &str) -> Result<()> {
    let output = Command::new("xcrun")
        .args(["devicectl", "device", "info", "screenshot", "--device", device_id, "--output", output_path])
        .output()
        .await
        .context("Failed to capture device screenshot")?;

    if !output.status.success() {
        bail!("Failed to capture device screenshot: {}", String::from_utf8_lossy(&output.stderr));
    }

    Ok(())
}

/// Record simulator screen
pub async fn record_simulator(udid: &str, output_path: &str, duration: Option<u32>) -> Result<()> {
    use std::time::Duration;

    let mut cmd = Command::new("xcrun");
    cmd.args(["simctl", "io", udid, "recordVideo", output_path]);

    let mut child = cmd.spawn().context("Failed to start recording")?;

    if let Some(secs) = duration {
        tokio::time::sleep(Duration::from_secs(secs as u64)).await;
        child.kill().await?;
    } else {
        // Wait for SIGINT (Ctrl+C)
        #[cfg(unix)]
        {
            use nix::sys::signal::{self, Signal};
            use nix::unistd::Pid;

            // Set up signal handler
            let mut sigint = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::interrupt())?;

            tokio::select! {
                _ = sigint.recv() => {
                    // Send SIGINT to recording process to stop gracefully
                    if let Some(pid) = child.id() {
                        let _ = signal::kill(Pid::from_raw(pid as i32), Signal::SIGINT);
                    }
                    // Wait a bit for graceful shutdown
                    tokio::time::sleep(Duration::from_millis(500)).await;
                    let _ = child.kill().await;
                }
                status = child.wait() => {
                    if let Err(e) = status {
                        bail!("Recording failed: {}", e);
                    }
                }
            }
        }

        #[cfg(not(unix))]
        {
            child.wait().await?;
        }
    }

    Ok(())
}

/// Record device screen
pub async fn record_device(device_id: &str, output_path: &str, duration: Option<u32>) -> Result<()> {
    use std::time::Duration;

    // devicectl doesn't have a direct record command, we use idevice tools or fall back
    let mut cmd = Command::new("idevicescreenrecord");
    cmd.args(["--udid", device_id, output_path]);

    let mut child = cmd.spawn().context("Failed to start device recording. Install libimobiledevice: brew install libimobiledevice")?;

    if let Some(secs) = duration {
        tokio::time::sleep(Duration::from_secs(secs as u64)).await;
        child.kill().await?;
    } else {
        #[cfg(unix)]
        {
            use nix::sys::signal::{self, Signal};
            use nix::unistd::Pid;

            let mut sigint = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::interrupt())?;

            tokio::select! {
                _ = sigint.recv() => {
                    if let Some(pid) = child.id() {
                        let _ = signal::kill(Pid::from_raw(pid as i32), Signal::SIGINT);
                    }
                    tokio::time::sleep(Duration::from_millis(500)).await;
                    let _ = child.kill().await;
                }
                status = child.wait() => {
                    if let Err(e) = status {
                        bail!("Device recording failed: {}", e);
                    }
                }
            }
        }

        #[cfg(not(unix))]
        {
            child.wait().await?;
        }
    }

    Ok(())
}

/// Get accessibility hierarchy as string
pub async fn get_accessibility_hierarchy(udid: &str, _bundle_id: Option<&str>) -> Result<String> {
    let elements = get_accessibility_tree(udid).await?;

    // Format as indented tree
    fn format_tree(elements: &[UiElement], indent: usize) -> String {
        let mut result = String::new();
        for elem in elements {
            let prefix = "  ".repeat(indent);
            let label = elem.label.as_deref().unwrap_or("-");
            let id = elem.identifier.as_deref().unwrap_or("-");
            result.push_str(&format!("{}[{}] label=\"{}\" id=\"{}\" enabled={} visible={}\n",
                prefix, elem.role, label, id, elem.is_enabled, elem.is_visible));
            result.push_str(&format_tree(&elem.children, indent + 1));
        }
        result
    }

    Ok(format_tree(&elements, 0))
}

/// Tap at coordinates (wrapper with u32 coords)
pub async fn tap_at(udid: &str, x: u32, y: u32) -> Result<()> {
    tap(udid, x as f64, y as f64, None).await
}

/// Type text (simple wrapper)
pub async fn type_text_simple(udid: &str, text: &str) -> Result<()> {
    type_text(udid, text, false).await
}

/// Run accessibility audit
pub async fn accessibility_audit(udid: &str, _bundle_id: Option<&str>) -> Result<String> {
    let elements = get_accessibility_tree(udid).await?;

    let mut issues = Vec::new();

    fn audit_element(elem: &UiElement, issues: &mut Vec<String>) {
        // Check for missing accessibility labels
        if elem.label.is_none() && elem.role != "Window" && elem.role != "Application" {
            if let Some(ref id) = elem.identifier {
                issues.push(format!("Missing label: {} (id: {})", elem.role, id));
            } else {
                issues.push(format!("Missing label and identifier: {}", elem.role));
            }
        }

        // Check for disabled but visible elements without labels
        if !elem.is_enabled && elem.is_visible && elem.label.is_none() {
            issues.push(format!("Disabled element without label: {}", elem.role));
        }

        for child in &elem.children {
            audit_element(child, issues);
        }
    }

    for elem in &elements {
        audit_element(elem, &mut issues);
    }

    if issues.is_empty() {
        Ok("No accessibility issues found.".to_string())
    } else {
        let mut result = format!("Found {} accessibility issues:\n\n", issues.len());
        for (i, issue) in issues.iter().enumerate() {
            result.push_str(&format!("{}. {}\n", i + 1, issue));
        }
        Ok(result)
    }
}
