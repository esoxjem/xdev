#![allow(dead_code)]

use anyhow::Error;
use chrono::Utc;
use colored::Colorize;
use serde::{Deserialize, Serialize};
use std::io::{self, Write};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputFormat {
    Human,
    Json,
}

/// Standard JSON output wrapper for all commands
#[derive(Debug, Serialize, Deserialize)]
pub struct JsonOutput<T: Serialize> {
    pub success: bool,
    pub operation: String,
    #[serde(rename = "type")]
    pub output_type: String,
    pub message: Option<String>,
    pub data: Option<T>,
    pub timestamp: String,
}

impl<T: Serialize> JsonOutput<T> {
    pub fn success(operation: &str, data: T, message: Option<&str>) -> Self {
        Self {
            success: true,
            operation: operation.to_string(),
            output_type: "result".to_string(),
            message: message.map(String::from),
            data: Some(data),
            timestamp: Utc::now().to_rfc3339(),
        }
    }

    pub fn error(operation: &str, message: &str) -> JsonOutput<ErrorData> {
        JsonOutput {
            success: false,
            operation: operation.to_string(),
            output_type: "result".to_string(),
            message: Some(message.to_string()),
            data: Some(ErrorData {
                error: ErrorInfo {
                    code: "ERROR".to_string(),
                    message: message.to_string(),
                    recoverable: false,
                    suggestions: vec![],
                },
            }),
            timestamp: Utc::now().to_rfc3339(),
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub struct ErrorData {
    pub error: ErrorInfo,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct ErrorInfo {
    pub code: String,
    pub message: String,
    pub recoverable: bool,
    pub suggestions: Vec<String>,
}

/// Event types for streaming output during builds/tests
#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum StreamEvent {
    #[serde(rename = "build_start")]
    BuildStart { scheme: String, configuration: String },

    #[serde(rename = "build_progress")]
    BuildProgress { message: String, percent: Option<u8> },

    #[serde(rename = "build_complete")]
    BuildComplete {
        success: bool,
        duration_seconds: f64,
        app_path: Option<String>,
    },

    #[serde(rename = "test_start")]
    TestStart {
        target: String,
        test_count: Option<usize>,
        scheme: Option<String>,
        filter: Option<String>,
    },

    #[serde(rename = "test_progress")]
    TestProgress { message: String, current: Option<usize>, total: Option<usize> },

    #[serde(rename = "test_case")]
    TestCase {
        target: String,
        class: String,
        method: String,
        status: TestStatus,
        duration_seconds: f64,
        failure_message: Option<String>,
    },

    #[serde(rename = "test_complete")]
    TestComplete {
        success: bool,
        passed: usize,
        failed: usize,
        skipped: usize,
        duration_seconds: f64,
    },

    #[serde(rename = "app_launch")]
    AppLaunch {
        bundle_id: String,
        pid: u32,
        platform: String,
    },

    #[serde(rename = "log")]
    Log {
        level: LogLevel,
        message: String,
        source: Option<String>,
    },
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TestStatus {
    Passed,
    Failed,
    Skipped,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LogLevel {
    Debug,
    Info,
    Warning,
    Error,
}

/// Print success message
pub fn print_success(message: &str, format: OutputFormat) {
    match format {
        OutputFormat::Human => {
            println!("{} {}", "✓".green(), message);
        }
        OutputFormat::Json => {
            // For JSON, success messages are part of structured output
        }
    }
}

/// Print info message
pub fn print_info(message: &str, format: OutputFormat) {
    match format {
        OutputFormat::Human => {
            println!("{} {}", "→".blue(), message);
        }
        OutputFormat::Json => {
            // For JSON, info is part of structured output
        }
    }
}

/// Print warning message
pub fn print_warning(message: &str, format: OutputFormat) {
    match format {
        OutputFormat::Human => {
            println!("{} {}", "⚠".yellow(), message);
        }
        OutputFormat::Json => {
            let event = StreamEvent::Log {
                level: LogLevel::Warning,
                message: message.to_string(),
                source: None,
            };
            print_json(&event);
        }
    }
}

/// Print error
pub fn print_error(error: &Error, format: OutputFormat) {
    match format {
        OutputFormat::Human => {
            eprintln!("{} {}", "✗".red(), error);
            for cause in error.chain().skip(1) {
                eprintln!("  {} {}", "caused by:".dimmed(), cause);
            }
        }
        OutputFormat::Json => {
            let output = JsonOutput::<ErrorData>::error("ERROR", &error.to_string());
            print_json(&output);
        }
    }
}

/// Print JSON to stdout with newline (NDJSON format)
pub fn print_json<T: Serialize>(value: &T) {
    if let Ok(json) = serde_json::to_string(value) {
        let mut stdout = io::stdout().lock();
        let _ = writeln!(stdout, "{}", json);
        let _ = stdout.flush();
    }
}

/// Print structured data
pub fn print_data<T: Serialize>(operation: &str, data: T, message: Option<&str>, format: OutputFormat) {
    match format {
        OutputFormat::Human => {
            if let Some(msg) = message {
                println!("{}", msg);
            }
            // For human format, caller should handle specific display
        }
        OutputFormat::Json => {
            let output = JsonOutput::success(operation, data, message);
            print_json(&output);
        }
    }
}

/// Progress indicator for human output
pub struct ProgressIndicator {
    spinner: Option<indicatif::ProgressBar>,
}

impl ProgressIndicator {
    pub fn new(message: &str, format: OutputFormat) -> Self {
        match format {
            OutputFormat::Human => {
                let spinner = indicatif::ProgressBar::new_spinner();
                spinner.set_style(
                    indicatif::ProgressStyle::default_spinner()
                        .template("{spinner:.blue} {msg}")
                        .unwrap()
                );
                spinner.set_message(message.to_string());
                spinner.enable_steady_tick(std::time::Duration::from_millis(100));
                Self { spinner: Some(spinner) }
            }
            OutputFormat::Json => Self { spinner: None },
        }
    }

    pub fn set_message(&self, message: &str) {
        if let Some(ref spinner) = self.spinner {
            spinner.set_message(message.to_string());
        }
    }

    pub fn finish_with_message(&self, message: &str) {
        if let Some(ref spinner) = self.spinner {
            spinner.finish_with_message(message.to_string());
        }
    }

    pub fn finish(&self) {
        if let Some(ref spinner) = self.spinner {
            spinner.finish_and_clear();
        }
    }
}
