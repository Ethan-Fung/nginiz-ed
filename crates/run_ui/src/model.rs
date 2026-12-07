use std::path::PathBuf;

use gpui::{Rgba, SharedString, rgb};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use task::TaskTemplate;

/// Run configurations live next to the other project config files so they can be
/// reviewed and versioned with the code.
pub const RUN_CONFIG_FILE: &str = "run.json";

#[derive(Clone, Debug)]
pub struct RunConfiguration {
    pub template: TaskTemplate,
    pub debug: Option<SharedString>,
}

impl RunConfiguration {
    fn parse(value: &Value) -> anyhow::Result<Self> {
        let raw = value
            .as_object()
            .cloned()
            .ok_or_else(|| anyhow::anyhow!("{}", i18n::tr!("Run configuration must be a JSON object")))?;
        let template: TaskTemplate = serde_json::from_value(value.clone())?;
        if template.label.trim().is_empty() {
            anyhow::bail!("{}", i18n::tr!("Run configuration is missing a label"));
        }
        if template.command.trim().is_empty() {
            anyhow::bail!(
                "{}",
                i18n::tr!(
                    "Run configuration {label} is missing a command",
                    label = template.label
                )
            );
        }
        let debug = raw
            .get("debug")
            .and_then(Value::as_str)
            .map(|debug| SharedString::from(debug.to_string()));
        Ok(Self { template, debug })
    }

    pub fn label(&self) -> SharedString {
        SharedString::from(self.template.label.clone())
    }

    pub fn command_line(&self) -> String {
        if self.template.args.is_empty() {
            self.template.command.clone()
        } else {
            format!("{} {}", self.template.command, self.template.args.join(" "))
        }
    }

    pub fn template(&self) -> &TaskTemplate {
        &self.template
    }

    pub fn debug_scenario(&self) -> Option<&SharedString> {
        self.debug.as_ref()
    }

    pub fn allows_concurrent_runs(&self) -> bool {
        self.template.allow_concurrent_runs
    }
}

#[derive(Debug, Default)]
pub struct ParsedRunConfigurations {
    pub configurations: Vec<RunConfiguration>,
    pub error: Option<SharedString>,
    pub warning: Option<SharedString>,
}

pub fn parse_run_configurations(content: &str) -> ParsedRunConfigurations {
    let content = content.trim_start_matches('\u{feff}').trim();
    if content.is_empty() {
        return ParsedRunConfigurations::default();
    }

    let value: Value = match serde_json::from_str(content) {
        Ok(value) => value,
        Err(error) => {
            return ParsedRunConfigurations {
                configurations: Vec::new(),
                error: Some(i18n::tr!(
                    "Run configurations are not valid JSON: {error}",
                    error = error
                )),
                warning: None,
            };
        }
    };

    let Some(entries) = value.as_array() else {
        return ParsedRunConfigurations {
            configurations: Vec::new(),
            error: Some(i18n::tr!("Run configurations must be a JSON array")),
            warning: None,
        };
    };

    let mut configurations: Vec<RunConfiguration> = Vec::new();
    let mut skipped: Vec<String> = Vec::new();
    let mut duplicate: Option<SharedString> = None;
    for entry in entries {
        match RunConfiguration::parse(entry) {
            Ok(configuration) => {
                if configurations
                    .iter()
                    .any(|existing| existing.template.label == configuration.template.label)
                {
                    duplicate.get_or_insert_with(|| {
                        i18n::tr!(
                            "Duplicate run configuration label: {label}",
                            label = configuration.template.label
                        )
                    });
                    continue;
                }
                configurations.push(configuration);
            }
            Err(error) => skipped.push(error.to_string()),
        }
    }

    let warning = duplicate.or_else(|| {
        (!skipped.is_empty()).then(|| {
            i18n::tr!(
                "Skipped {count} run configurations: {first_error}",
                count = skipped.len(),
                first_error = skipped[0]
            )
        })
    });

    ParsedRunConfigurations {
        configurations,
        error: None,
        warning,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InstanceSource {
    Configuration(SharedString),
    Task(SharedString),
}

impl InstanceSource {
    pub fn key(&self) -> SharedString {
        match self {
            InstanceSource::Configuration(label) => {
                SharedString::from(format!("configuration:{label}"))
            }
            InstanceSource::Task(label) => SharedString::from(format!("task:{label}")),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InstanceStatus {
    Running,
    Succeeded,
    Failed,
    Stopped,
    Unknown,
}

impl InstanceStatus {
    pub fn label(self) -> &'static str {
        match self {
            InstanceStatus::Running => "Running",
            InstanceStatus::Succeeded => "Succeeded",
            InstanceStatus::Failed => "Failed",
            InstanceStatus::Stopped => "Stopped",
            InstanceStatus::Unknown => "Unknown",
        }
    }

    pub fn color(self) -> Rgba {
        match self {
            InstanceStatus::Running => rgb(0x2ecc71),
            InstanceStatus::Succeeded => rgb(0x60a5fa),
            InstanceStatus::Failed => rgb(0xef4444),
            InstanceStatus::Stopped => rgb(0x9ca3af),
            InstanceStatus::Unknown => rgb(0xf59e0b),
        }
    }

    pub fn is_running(self) -> bool {
        matches!(self, InstanceStatus::Running)
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct RunUiState {
    pub selected: Option<String>,
    #[serde(default)]
    pub recent: Vec<String>,
}

/// Keys are scoped per project so two checkouts keep separate recents.
pub fn run_state_key(roots: &[PathBuf]) -> String {
    let joined = roots
        .iter()
        .map(|root| root.to_string_lossy())
        .collect::<Vec<_>>()
        .join("|");
    format!("run_ui.state.v1.{joined}")
}