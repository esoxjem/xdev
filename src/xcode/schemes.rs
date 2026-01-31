use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::path::Path;
use tokio::process::Command;

/// Scheme information
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Scheme {
    pub name: String,
    pub container: String,
}

/// Get all schemes for a workspace/project
pub async fn get_schemes(workspace_path: &Path) -> Result<Vec<Scheme>> {
    let ext = workspace_path.extension().and_then(|e| e.to_str());
    let arg = match ext {
        Some("xcworkspace") => "-workspace",
        Some("xcodeproj") => "-project",
        _ => return Ok(Vec::new()),
    };

    let output = Command::new("xcodebuild")
        .arg(arg)
        .arg(workspace_path)
        .arg("-list")
        .arg("-json")
        .output()
        .await
        .context("Failed to list schemes")?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        anyhow::bail!("Failed to list schemes: {}", stderr);
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    let data: SchemeListOutput = serde_json::from_str(&stdout)
        .context("Failed to parse scheme list")?;

    let container = workspace_path.file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("unknown")
        .to_string();

    let schemes = if let Some(workspace) = data.workspace {
        workspace.schemes.into_iter()
            .map(|name| Scheme { name, container: container.clone() })
            .collect()
    } else if let Some(project) = data.project {
        project.schemes.into_iter()
            .map(|name| Scheme { name, container: container.clone() })
            .collect()
    } else {
        Vec::new()
    };

    Ok(schemes)
}

#[derive(Debug, Deserialize)]
struct SchemeListOutput {
    workspace: Option<WorkspaceInfo>,
    project: Option<ProjectInfo>,
}

#[derive(Debug, Deserialize)]
struct WorkspaceInfo {
    name: String,
    schemes: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct ProjectInfo {
    name: String,
    schemes: Vec<String>,
    configurations: Option<Vec<String>>,
    targets: Option<Vec<String>>,
}

/// Get build configurations
pub async fn get_configurations(workspace_path: &Path) -> Result<Vec<String>> {
    let ext = workspace_path.extension().and_then(|e| e.to_str());
    let arg = match ext {
        Some("xcworkspace") => "-workspace",
        Some("xcodeproj") => "-project",
        _ => return Ok(vec!["Debug".to_string(), "Release".to_string()]),
    };

    let output = Command::new("xcodebuild")
        .arg(arg)
        .arg(workspace_path)
        .arg("-list")
        .arg("-json")
        .output()
        .await
        .context("Failed to list configurations")?;

    if !output.status.success() {
        return Ok(vec!["Debug".to_string(), "Release".to_string()]);
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    if let Ok(data) = serde_json::from_str::<SchemeListOutput>(&stdout) {
        if let Some(project) = data.project {
            if let Some(configs) = project.configurations {
                return Ok(configs);
            }
        }
    }

    Ok(vec!["Debug".to_string(), "Release".to_string()])
}
