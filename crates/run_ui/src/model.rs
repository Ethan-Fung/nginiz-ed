use std::path::PathBuf;

use anyhow::bail;
use gpui::{Rgba, SharedString, rgb};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use task::TaskTemplate;
use util::shell::{Shell, ShellKind};

/// Run configurations live next to the other project config files so they can be
/// reviewed and versioned with the code.
pub const RUN_CONFIG_FILE: &str = "run.json";

/// How a run configuration turns its fields into the command that is spawned.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RunType {
    #[default]
    Command,
    Npm,
    SpringBoot,
}

impl RunType {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "command" => Some(Self::Command),
            "npm" => Some(Self::Npm),
            "spring_boot" => Some(Self::SpringBoot),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Command => "command",
            Self::Npm => "npm",
            Self::SpringBoot => "spring_boot",
        }
    }

    /// Full type name, used where there is room for it (menus, form header).
    pub fn label(self) -> SharedString {
        match self {
            Self::Command => i18n::tr!("Command"),
            Self::Npm => i18n::tr!("npm"),
            Self::SpringBoot => i18n::tr!("Spring Boot"),
        }
    }

    /// Short type name for the title bar dropdown and run window tabs.
    pub fn short_label(self) -> SharedString {
        match self {
            Self::Command => i18n::tr!("CMD"),
            Self::Npm => i18n::tr!("npm"),
            Self::SpringBoot => i18n::tr!("Spring Boot"),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NpmPackageManager {
    #[default]
    Npm,
    Pnpm,
    Yarn,
}

impl NpmPackageManager {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "npm" => Some(Self::Npm),
            "pnpm" => Some(Self::Pnpm),
            "yarn" => Some(Self::Yarn),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Npm => "npm",
            Self::Pnpm => "pnpm",
            Self::Yarn => "yarn",
        }
    }

    pub fn label(self) -> SharedString {
        match self {
            Self::Npm => i18n::tr!("npm"),
            Self::Pnpm => i18n::tr!("pnpm"),
            Self::Yarn => i18n::tr!("yarn"),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LaunchMode {
    #[default]
    Maven,
    Jar,
}

impl LaunchMode {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "maven" => Some(Self::Maven),
            "jar" => Some(Self::Jar),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Maven => "maven",
            Self::Jar => "jar",
        }
    }

    pub fn label(self) -> SharedString {
        match self {
            Self::Maven => i18n::tr!("Maven (spring-boot:run)"),
            Self::Jar => i18n::tr!("Packaged JAR (java -jar)"),
        }
    }
}

#[derive(Clone, Debug)]
pub struct RunConfiguration {
    template: TaskTemplate,
    debug: Option<SharedString>,
    run_type: RunType,
}

impl RunConfiguration {
    fn parse(value: &Value) -> anyhow::Result<Self> {
        let raw = value
            .as_object()
            .cloned()
            .ok_or_else(|| anyhow::anyhow!("{}", i18n::tr!("Run configuration must be a JSON object")))?;
        let label = string_field(&raw, "label")?.unwrap_or_default();
        if label.trim().is_empty() {
            bail!("{}", i18n::tr!("Run configuration is missing a label"));
        }
        let run_type = parse_run_type(&raw)?;
        let args = args_field(&raw)?;
        let debug = string_field(&raw, "debug")?
            .filter(|value| !value.trim().is_empty())
            .map(SharedString::from);
        let shell: Shell = match raw.get("shell") {
            None | Some(Value::Null) => Shell::System,
            Some(value) => serde_json::from_value(value.clone())?,
        };
        let (command, cwd) = assemble(run_type, &raw, &args, shell.shell_kind(cfg!(windows)))?;

        // Round-trip through the task template so fields the form does not know
        // about (reveal target, hooks, tags) keep their task semantics.
        let mut assembled = raw;
        assembled.insert("command".to_string(), json!(command));
        assembled.remove("args");
        match cwd {
            Some(cwd) => {
                assembled.insert("cwd".to_string(), json!(cwd));
            }
            None => {
                assembled.remove("cwd");
            }
        }
        let template: TaskTemplate = serde_json::from_value(Value::Object(assembled))?;
        Ok(Self {
            template,
            debug,
            run_type,
        })
    }

    pub fn label(&self) -> SharedString {
        SharedString::from(self.template.label.clone())
    }

    pub fn command_line(&self) -> String {
        self.template.command.clone()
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

    pub fn run_type(&self) -> RunType {
        self.run_type
    }
}

fn parse_run_type(raw: &Map<String, Value>) -> anyhow::Result<RunType> {
    match raw.get("type") {
        None | Some(Value::Null) => Ok(RunType::Command),
        Some(Value::String(value)) => RunType::parse(value).ok_or_else(|| {
            anyhow::anyhow!(
                "{}",
                i18n::tr!("Unknown run configuration type: {value}", value = value)
            )
        }),
        Some(_) => bail!("{}", i18n::tr!("Run configuration type must be a string")),
    }
}

fn assemble(
    run_type: RunType,
    raw: &Map<String, Value>,
    args: &[String],
    shell_kind: ShellKind,
) -> anyhow::Result<(String, Option<String>)> {
    let before = string_field(raw, "before")?.filter(|value| !value.trim().is_empty());
    let (segments, cwd) = match run_type {
        RunType::Command => command_segments(raw, args)?,
        RunType::Npm => npm_segments(raw, args)?,
        RunType::SpringBoot => spring_boot_segments(raw, args)?,
    };
    let mut joined = Vec::with_capacity(segments.len() + 1);
    if let Some(before) = before {
        joined.push(before.trim().to_string());
    }
    joined.extend(segments);
    Ok((join_command_segments(&joined, shell_kind), cwd))
}

fn join_command_segments(segments: &[String], shell_kind: ShellKind) -> String {
    match shell_kind {
        // PowerShell 5.1 does not support `&&`; keep the fail-fast contract by
        // checking the native exit code after each prerequisite step. Cmdlets
        // leave `$LASTEXITCODE` unset, so only a non-null, non-zero code stops
        // the chain; otherwise a cmdlet `before` step would skip the launch.
        ShellKind::PowerShell => segments.join(
            "; if ($null -ne $LASTEXITCODE -and $LASTEXITCODE -ne 0) { exit $LASTEXITCODE }; ",
        ),
        _ => segments.join(&format!(" {} ", shell_kind.sequential_and_commands_separator())),
    }
}

fn command_segments(
    raw: &Map<String, Value>,
    args: &[String],
) -> anyhow::Result<(Vec<String>, Option<String>)> {
    let command = string_field(raw, "command")?.unwrap_or_default();
    if command.trim().is_empty() {
        bail!(
            "{}",
            i18n::tr!("Run configuration is missing a command")
        );
    }
    let mut line = command.trim().to_string();
    if !args.is_empty() {
        line.push(' ');
        line.push_str(&join_arguments(args));
    }
    let cwd = string_field(raw, "cwd")?.filter(|cwd| !cwd.trim().is_empty());
    Ok((vec![line], cwd))
}

fn npm_segments(
    raw: &Map<String, Value>,
    args: &[String],
) -> anyhow::Result<(Vec<String>, Option<String>)> {
    let package_json = string_field(raw, "package_json")?
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| "package.json".to_string());
    let package_json = package_json.trim().replace('\\', "/");
    let script = string_field(raw, "script")?.unwrap_or_default();
    if script.trim().is_empty() {
        bail!("{}", i18n::tr!("npm run configurations need a script"));
    }
    let package_manager = match string_field(raw, "package_manager")?.as_deref() {
        None | Some("") => NpmPackageManager::Npm,
        Some(value) => NpmPackageManager::parse(value).ok_or_else(|| {
            anyhow::anyhow!(
                "{}",
                i18n::tr!("Unknown package manager: {value}", value = value)
            )
        })?,
    };
    let mut command = format!(
        "{} run {}",
        package_manager.as_str(),
        quote_argument(script.trim())
    );
    if !args.is_empty() {
        command.push_str(" -- ");
        command.push_str(&join_arguments(args));
    }
    let directory = PathBuf::from(&package_json);
    let cwd = match directory.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => Some(format!(
            "$ZED_WORKTREE_ROOT/{}",
            parent.to_string_lossy().replace('\\', "/")
        )),
        _ => Some("$ZED_WORKTREE_ROOT".to_string()),
    };
    Ok((vec![command], cwd))
}

fn spring_boot_segments(
    raw: &Map<String, Value>,
    args: &[String],
) -> anyhow::Result<(Vec<String>, Option<String>)> {
    let launch_mode = match string_field(raw, "launch_mode")?.as_deref() {
        None | Some("") => LaunchMode::Maven,
        Some(value) => LaunchMode::parse(value).ok_or_else(|| {
            anyhow::anyhow!(
                "{}",
                i18n::tr!("Unknown launch mode: {value}", value = value)
            )
        })?,
    };
    let maven_root = string_field(raw, "maven_root")?
        .unwrap_or_default()
        .trim()
        .replace('\\', "/");
    let module = string_field(raw, "module")?
        .unwrap_or_default()
        .trim()
        .replace('\\', "/");
    let profiles = string_field(raw, "profiles")?.unwrap_or_default();
    let main_class = string_field(raw, "main_class")?.unwrap_or_default();
    let jvm_options = string_field(raw, "jvm_options")?.unwrap_or_default();
    let jar_path = string_field(raw, "jar_path")?.unwrap_or_default();
    let build_before_run = bool_field(raw, "build_before_run")?.unwrap_or(false);

    let cwd = if maven_root.is_empty() {
        "$ZED_WORKTREE_ROOT".to_string()
    } else {
        format!("$ZED_WORKTREE_ROOT/{maven_root}")
    };

    let mut segments = Vec::new();
    match launch_mode {
        LaunchMode::Maven => {
            // A configured module means a multi-module reactor. Install the
            // module and its siblings first, then run the module's own POM:
            // the `spring-boot` prefix only resolves in a project that
            // declares the plugin, and `-am` would apply the run goal to
            // every selected reactor project instead of just this module.
            let module_pom = (!module.is_empty()).then(|| format!("{module}/pom.xml"));
            if build_before_run {
                let mut build = vec!["mvn".to_string()];
                build.extend(maven_project_args(&module));
                build.push("-DskipTests".to_string());
                build.push(
                    if module_pom.is_some() {
                        "install"
                    } else {
                        "compile"
                    }
                    .to_string(),
                );
                segments.push(build.join(" "));
            }
            let mut run = vec!["mvn".to_string()];
            if let Some(module_pom) = &module_pom {
                run.push("-f".to_string());
                run.push(quote_argument(module_pom));
            }
            run.push("spring-boot:run".to_string());
            if !profiles.trim().is_empty() {
                run.push(quote_argument(&format!(
                    "-Dspring-boot.run.profiles={}",
                    profiles.trim()
                )));
            }
            if !main_class.trim().is_empty() {
                run.push(quote_argument(&format!(
                    "-Dspring-boot.run.main-class={}",
                    main_class.trim()
                )));
            }
            if !jvm_options.trim().is_empty() {
                run.push(quote_argument(&format!(
                    "-Dspring-boot.run.jvmArguments={}",
                    jvm_options.trim()
                )));
            }
            if !args.is_empty() {
                run.push(quote_argument(&format!(
                    "-Dspring-boot.run.arguments={}",
                    join_arguments(args)
                )));
            }
            segments.push(run.join(" "));
        }
        LaunchMode::Jar => {
            if jar_path.trim().is_empty() {
                bail!(
                    "{}",
                    i18n::tr!("Packaged JAR runs need a JAR path")
                );
            }
            if build_before_run {
                let mut build = vec!["mvn".to_string()];
                build.extend(maven_project_args(&module));
                build.push("-DskipTests".to_string());
                build.push("package".to_string());
                segments.push(build.join(" "));
            }
            let mut run = vec!["java".to_string()];
            if !jvm_options.trim().is_empty() {
                run.push(jvm_options.trim().to_string());
            }
            run.push("-jar".to_string());
            let jar_path = jar_path.trim();
            let jar_argument = if is_absolute_path(jar_path)
                || jar_path.starts_with("$ZED_WORKTREE_ROOT")
                || jar_path.starts_with("${ZED_WORKTREE_ROOT}")
            {
                jar_path.to_string()
            } else {
                format!(
                    "$ZED_WORKTREE_ROOT/{}",
                    jar_path.trim_start_matches("./").replace('\\', "/")
                )
            };
            run.push(quote_argument(&jar_argument));
            if !profiles.trim().is_empty() {
                run.push(quote_argument(&format!(
                    "--spring.profiles.active={}",
                    profiles.trim()
                )));
            }
            run.extend(args.iter().map(|argument| quote_argument(argument)));
            segments.push(run.join(" "));
        }
    }
    Ok((segments, Some(cwd)))
}

fn is_absolute_path(path: &str) -> bool {
    if PathBuf::from(path).is_absolute() || path.starts_with('/') || path.starts_with("\\\\") {
        return true;
    }
    let bytes = path.as_bytes();
    bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && matches!(bytes[2], b'/' | b'\\')
}

fn maven_project_args(module: &str) -> Vec<String> {
    if module.is_empty() {
        Vec::new()
    } else {
        vec![
            "-pl".to_string(),
            quote_argument(module),
            "-am".to_string(),
        ]
    }
}

fn join_arguments(args: &[String]) -> String {
    args.iter()
        .map(|argument| quote_argument(argument))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Quotes a single argument when the shell would otherwise split or interpret it.
/// The quote style is deliberately plain double quotes: tasks run through the
/// system shell on all platforms, and cmd/PowerShell/sh all accept this for the
/// common cases (spaces, `=`, `:`). PowerShell additionally splits an unquoted
/// single-dash argument at the first dot (`-Dfoo.bar=baz` loses its `.bar`), so
/// dotted switches such as Maven `-D` properties need quotes too. Values
/// containing embedded quotes are escaped with a backslash, which cmd does not
/// honour; such values should be written directly in the `before` command instead.
fn quote_argument(argument: &str) -> String {
    let dotted_switch = argument.starts_with("-D") && argument.contains('.');
    let needs_quotes = argument.is_empty()
        || dotted_switch
        || argument.chars().any(|character| {
            character.is_whitespace()
                || matches!(
                    character,
                    '"' | '\'' | '`' | '$' | '&' | '|' | '<' | '>' | '(' | ')' | ';'
                )
        });
    if needs_quotes {
        format!("\"{}\"", argument.replace('"', "\\\""))
    } else {
        argument.to_string()
    }
}

fn string_field(raw: &Map<String, Value>, key: &str) -> anyhow::Result<Option<String>> {
    match raw.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(value)) => Ok(Some(value.clone())),
        Some(_) => bail!(
            "{}",
            i18n::tr!("{field} must be a string", field = key)
        ),
    }
}

fn bool_field(raw: &Map<String, Value>, key: &str) -> anyhow::Result<Option<bool>> {
    match raw.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Bool(value)) => Ok(Some(*value)),
        Some(_) => bail!(
            "{}",
            i18n::tr!("{field} must be true or false", field = key)
        ),
    }
}

fn args_field(raw: &Map<String, Value>) -> anyhow::Result<Vec<String>> {
    match raw.get("args") {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::Array(values)) => values
            .iter()
            .map(|value| {
                value.as_str().map(str::to_string).ok_or_else(|| {
                    anyhow::anyhow!("{}", i18n::tr!("Configuration arguments must be strings"))
                })
            })
            .collect(),
        Some(_) => bail!(
            "{}",
            i18n::tr!("Configuration arguments must be a JSON array")
        ),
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
