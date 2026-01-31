use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Project template types
#[derive(Debug, Clone, Copy)]
pub enum ProjectTemplate {
    SwiftUiApp,
    UiKitApp,
    MacOsApp,
    VisionOsApp,
    CommandLineTool,
}

/// Create a new Xcode project
pub fn create_project(
    name: &str,
    bundle_id: &str,
    platforms: &[&str],
    path: &Path,
) -> Result<PathBuf> {
    let project_dir = path.join(name);
    std::fs::create_dir_all(&project_dir)
        .with_context(|| format!("Failed to create project directory: {}", project_dir.display()))?;

    // Create Package.swift for SwiftPM-based project
    let swift_version = "6.0";
    let ios_target = "17.0";
    let macos_target = "14.0";
    let visionos_target = "1.0";

    let mut platform_targets = Vec::new();
    for platform in platforms {
        match *platform {
            "ios" => platform_targets.push(format!(".iOS(.v{})", ios_target.replace('.', "_"))),
            "macos" => platform_targets.push(format!(".macOS(.v{})", macos_target.replace('.', "_"))),
            "visionos" => platform_targets.push(format!(".visionOS(.v{})", visionos_target.replace('.', "_"))),
            _ => {}
        }
    }

    // Create main Swift file
    let sources_dir = project_dir.join("Sources").join(name);
    std::fs::create_dir_all(&sources_dir)?;

    let app_swift = format!(
        r#"import SwiftUI

@main
struct {}App: App {{
    var body: some Scene {{
        WindowGroup {{
            ContentView()
        }}
    }}
}}
"#,
        name
    );
    std::fs::write(sources_dir.join("App.swift"), app_swift)?;

    let content_view = r#"import SwiftUI

struct ContentView: View {
    var body: some View {
        VStack {
            Image(systemName: "globe")
                .imageScale(.large)
                .foregroundStyle(.tint)
            Text("Hello, world!")
        }
        .padding()
    }
}

#Preview {
    ContentView()
}
"#;
    std::fs::write(sources_dir.join("ContentView.swift"), content_view)?;

    // Create Package.swift
    let package_swift = format!(
        r#"// swift-tools-version:{}
import PackageDescription

let package = Package(
    name: "{}",
    platforms: [
        {}
    ],
    products: [
        .library(name: "{}", targets: ["{}"])
    ],
    targets: [
        .target(name: "{}", path: "Sources/{}")
    ]
)
"#,
        swift_version,
        name,
        platform_targets.join(",\n        "),
        name,
        name,
        name,
        name
    );
    std::fs::write(project_dir.join("Package.swift"), &package_swift)?;

    // Create Xcode project using xcodegen or swift package generate-xcodeproj
    // For simplicity, we'll create a minimal xcodeproj structure
    create_xcodeproj(&project_dir, name, bundle_id, platforms)?;

    Ok(project_dir)
}

fn create_xcodeproj(
    project_dir: &Path,
    name: &str,
    bundle_id: &str,
    _platforms: &[&str],
) -> Result<()> {
    let xcodeproj_dir = project_dir.join(format!("{}.xcodeproj", name));
    std::fs::create_dir_all(&xcodeproj_dir)?;

    // Create a minimal project.pbxproj
    let project_id = generate_xcode_id();
    let main_group_id = generate_xcode_id();
    let target_id = generate_xcode_id();
    let sources_group_id = generate_xcode_id();
    let build_config_list_id = generate_xcode_id();
    let debug_config_id = generate_xcode_id();
    let release_config_id = generate_xcode_id();

    let pbxproj = format!(
        r#"// !$*UTF8*$!
{{
    archiveVersion = 1;
    classes = {{
    }};
    objectVersion = 56;
    objects = {{
        {project_id} /* Project object */ = {{
            isa = PBXProject;
            buildConfigurationList = {build_config_list_id};
            compatibilityVersion = "Xcode 14.0";
            developmentRegion = en;
            hasScannedForEncodings = 0;
            knownRegions = (en, Base);
            mainGroup = {main_group_id};
            productRefGroup = {main_group_id};
            projectDirPath = "";
            projectRoot = "";
            targets = ({target_id});
        }};
        {main_group_id} = {{
            isa = PBXGroup;
            children = ({sources_group_id});
            sourceTree = "<group>";
        }};
        {sources_group_id} = {{
            isa = PBXGroup;
            children = ();
            path = Sources;
            sourceTree = "<group>";
        }};
        {target_id} = {{
            isa = PBXNativeTarget;
            buildConfigurationList = {build_config_list_id};
            buildPhases = ();
            buildRules = ();
            dependencies = ();
            name = {name};
            productName = {name};
            productType = "com.apple.product-type.application";
        }};
        {build_config_list_id} = {{
            isa = XCConfigurationList;
            buildConfigurations = ({debug_config_id}, {release_config_id});
            defaultConfigurationIsVisible = 0;
            defaultConfigurationName = Release;
        }};
        {debug_config_id} = {{
            isa = XCBuildConfiguration;
            buildSettings = {{
                PRODUCT_BUNDLE_IDENTIFIER = "{bundle_id}";
                PRODUCT_NAME = "$(TARGET_NAME)";
                SWIFT_VERSION = 5.0;
            }};
            name = Debug;
        }};
        {release_config_id} = {{
            isa = XCBuildConfiguration;
            buildSettings = {{
                PRODUCT_BUNDLE_IDENTIFIER = "{bundle_id}";
                PRODUCT_NAME = "$(TARGET_NAME)";
                SWIFT_VERSION = 5.0;
            }};
            name = Release;
        }};
    }};
    rootObject = {project_id};
}}
"#
    );

    std::fs::write(xcodeproj_dir.join("project.pbxproj"), pbxproj)?;

    Ok(())
}

fn generate_xcode_id() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    format!("{:024X}", timestamp % (1u128 << 96))
}

/// Get Swift package dependencies from Package.swift
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PackageDependency {
    pub name: String,
    pub url: String,
    pub version: Option<String>,
    pub branch: Option<String>,
}

pub async fn get_package_dependencies(project_dir: &Path) -> Result<Vec<PackageDependency>> {
    let package_path = project_dir.join("Package.swift");
    if !package_path.exists() {
        // Try Package.resolved for workspace-based projects
        let resolved_path = project_dir.join("Package.resolved");
        if resolved_path.exists() {
            return parse_package_resolved(&resolved_path);
        }
        return Ok(Vec::new());
    }

    // Use swift package dump-package for accurate parsing
    let output = tokio::process::Command::new("swift")
        .args(["package", "dump-package"])
        .current_dir(project_dir)
        .output()
        .await
        .context("Failed to dump package info")?;

    if !output.status.success() {
        return Ok(Vec::new());
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    let package: serde_json::Value = serde_json::from_str(&stdout)?;

    let mut deps = Vec::new();
    if let Some(dependencies) = package.get("dependencies").and_then(|d| d.as_array()) {
        for dep in dependencies {
            if let Some(url) = dep.get("url").and_then(|u| u.as_str()) {
                let name = url.split('/').last()
                    .and_then(|n| n.strip_suffix(".git"))
                    .unwrap_or(url)
                    .to_string();

                deps.push(PackageDependency {
                    name,
                    url: url.to_string(),
                    version: None,
                    branch: None,
                });
            }
        }
    }

    Ok(deps)
}

fn parse_package_resolved(path: &Path) -> Result<Vec<PackageDependency>> {
    let content = std::fs::read_to_string(path)?;
    let resolved: serde_json::Value = serde_json::from_str(&content)?;

    let mut deps = Vec::new();

    // Handle both v1 and v2 Package.resolved formats
    if let Some(pins) = resolved.get("pins").and_then(|p| p.as_array()) {
        // v2 format
        for pin in pins {
            if let (Some(identity), Some(location)) = (
                pin.get("identity").and_then(|i| i.as_str()),
                pin.get("location").and_then(|l| l.as_str()),
            ) {
                let version = pin.get("state")
                    .and_then(|s| s.get("version"))
                    .and_then(|v| v.as_str())
                    .map(String::from);

                let branch = pin.get("state")
                    .and_then(|s| s.get("branch"))
                    .and_then(|b| b.as_str())
                    .map(String::from);

                deps.push(PackageDependency {
                    name: identity.to_string(),
                    url: location.to_string(),
                    version,
                    branch,
                });
            }
        }
    } else if let Some(object) = resolved.get("object").and_then(|o| o.get("pins")).and_then(|p| p.as_array()) {
        // v1 format
        for pin in object {
            if let (Some(package), Some(url)) = (
                pin.get("package").and_then(|p| p.as_str()),
                pin.get("repositoryURL").and_then(|u| u.as_str()),
            ) {
                let version = pin.get("state")
                    .and_then(|s| s.get("version"))
                    .and_then(|v| v.as_str())
                    .map(String::from);

                deps.push(PackageDependency {
                    name: package.to_string(),
                    url: url.to_string(),
                    version,
                    branch: None,
                });
            }
        }
    }

    Ok(deps)
}
