use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JdkInstallation {
    pub path: String,
    pub version: Option<String>,
}

impl JdkInstallation {
    pub fn label(&self) -> SharedString {
        match &self.version {
            Some(version) => format!("JDK {version} · {}", self.path).into(),
            None => SharedString::from(self.path.clone()),
        }
    }
}

pub fn discover_jdks() -> Vec<JdkInstallation> {
    let mut candidates = Vec::new();
    for variable in ["JAVA_HOME", "JDK_HOME"] {
        if let Some(path) = std::env::var_os(variable)
            && !path.is_empty()
        {
            candidates.push(PathBuf::from(path));
        }
    }
    if let Some(java) = java_on_path() {
        candidates.push(java);
    }
    for root in jdk_search_roots() {
        let Ok(entries) = fs::read_dir(&root) else {
            continue;
        };
        let mut paths = entries
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| path.is_dir())
            .collect::<Vec<_>>();
        paths.sort();
        candidates.extend(paths);
    }

    let mut seen = HashSet::new();
    let mut installations = Vec::new();
    for candidate in candidates {
        let Some(home) = jdk_home_from_candidate(&candidate) else {
            continue;
        };
        if !seen.insert(dedupe_key(&home)) {
            continue;
        }
        installations.push(JdkInstallation {
            path: home.to_string_lossy().into_owned(),
            version: read_jdk_version(&home),
        });
    }
    installations
}

fn java_on_path() -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|directory| directory.join(java_executable_name()))
        .find(|candidate| candidate.is_file())
}

fn jdk_search_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if let Some(home) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")) {
        let home = PathBuf::from(home);
        roots.push(home.join(".jdks"));
        roots.push(home.join(".sdkman/candidates/java"));
        roots.push(home.join(".asdf/installs/java"));
        #[cfg(target_os = "macos")]
        roots.push(home.join("Library/Java/JavaVirtualMachines"));
    }
    #[cfg(windows)]
    {
        for variable in ["ProgramFiles", "ProgramFiles(x86)"] {
            if let Some(base) = std::env::var_os(variable) {
                let base = PathBuf::from(base);
                for folder in [
                    "Java",
                    "Eclipse Adoptium",
                    "Microsoft",
                    "Zulu",
                    "BellSoft",
                    "Amazon Corretto",
                    "AdoptOpenJDK",
                    "Semeru",
                ] {
                    roots.push(base.join(folder));
                }
            }
        }
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            let local = PathBuf::from(local);
            roots.push(local.join("Programs/Eclipse Adoptium"));
            roots.push(local.join("Programs/Microsoft"));
        }
    }
    #[cfg(target_os = "macos")]
    {
        roots.push(PathBuf::from("/Library/Java/JavaVirtualMachines"));
        roots.push(PathBuf::from("/System/Library/Java/JavaVirtualMachines"));
        for prefix in ["/opt/homebrew/opt", "/usr/local/opt"] {
            let Ok(entries) = fs::read_dir(prefix) else {
                continue;
            };
            roots.extend(entries.flatten().map(|entry| entry.path()).filter(|path| {
                path.file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.starts_with("openjdk"))
            }));
        }
    }
    #[cfg(target_os = "linux")]
    {
        roots.push(PathBuf::from("/usr/lib/jvm"));
        roots.push(PathBuf::from("/usr/java"));
        roots.push(PathBuf::from("/opt/java"));
        if let Ok(entries) = fs::read_dir("/opt") {
            roots.extend(entries.flatten().map(|entry| entry.path()).filter(|path| {
                path.file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.starts_with("jdk") || name.starts_with("java"))
            }));
        }
    }
    roots
}

fn jdk_home_from_candidate(candidate: &Path) -> Option<PathBuf> {
    if candidate.is_file() {
        if let Some(home) = jdk_home_from_executable(candidate) {
            return Some(home);
        }
        let canonical = fs::canonicalize(candidate).ok()?;
        return jdk_home_from_executable(&canonical).map(strip_verbatim_prefix);
    }
    let homes = [
        candidate.to_path_buf(),
        candidate.join("Contents/Home"),
        candidate.join("libexec/openjdk.jdk/Contents/Home"),
    ];
    homes.into_iter().find(|home| is_jdk_home(home))
}

fn jdk_home_from_executable(executable: &Path) -> Option<PathBuf> {
    if !is_java_executable(executable) {
        return None;
    }
    let bin = executable.parent()?;
    if !bin
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.eq_ignore_ascii_case("bin"))
    {
        return None;
    }
    let home = bin.parent()?;
    is_jdk_home(home).then_some(home.to_path_buf())
}

fn strip_verbatim_prefix(path: PathBuf) -> PathBuf {
    let text = path.to_string_lossy();
    text.strip_prefix(r"\\?\")
        .map(PathBuf::from)
        .unwrap_or(path)
}

fn is_jdk_home(home: &Path) -> bool {
    jdk_executable(home).is_file()
        && (home.join("release").is_file()
            || home.join("lib/modules").is_file()
            || home.join("jre").is_dir()
            || home.join("lib/tools.jar").is_file()
            || home.join("lib/rt.jar").is_file())
}

fn is_java_executable(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| {
            name.eq_ignore_ascii_case("java") || name.eq_ignore_ascii_case("java.exe")
        })
}

fn java_executable_name() -> &'static str {
    if cfg!(windows) { "java.exe" } else { "java" }
}

fn jdk_executable(home: &Path) -> PathBuf {
    home.join("bin").join(java_executable_name())
}

fn dedupe_key(home: &Path) -> String {
    let canonical = fs::canonicalize(home).unwrap_or_else(|_| home.to_path_buf());
    let text = canonical.to_string_lossy().replace('\\', "/");
    let text = text
        .strip_prefix("//?/")
        .map(str::to_string)
        .unwrap_or(text);
    if cfg!(windows) {
        text.to_lowercase()
    } else {
        text
    }
}

fn read_jdk_version(home: &Path) -> Option<String> {
    let release = fs::read_to_string(home.join("release")).ok()?;
    parse_release_java_version(&release)
}

fn parse_release_java_version(content: &str) -> Option<String> {
    content.lines().find_map(|line| {
        let value = line
            .trim()
            .strip_prefix("JAVA_VERSION=")?
            .trim()
            .trim_matches('"');
        (!value.is_empty()).then(|| value.to_string())
    })
}

fn jdk_home_for_value(value: &str) -> PathBuf {
    let path = PathBuf::from(value.trim());
    if is_java_executable(&path)
        && path
            .parent()
            .and_then(|parent| parent.file_name())
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.eq_ignore_ascii_case("bin"))
        && let Some(home) = path.parent().and_then(|parent| parent.parent())
    {
        return home.to_path_buf();
    }
    path
}

fn java_executable_for_jdk(jdk_path: &str) -> PathBuf {
    let path = PathBuf::from(jdk_path.trim());
    if is_java_executable(&path) {
        return path;
    }
    jdk_executable(&jdk_home_for_value(jdk_path))
}

#[derive(Clone, Debug)]
pub struct RunConfiguration {
    template: TaskTemplate,
    debug: Option<SharedString>,
    run_type: RunType,
    spring_boot: Option<SpringBootLaunchSettings>,
}

#[derive(Clone, Debug)]
struct SpringBootLaunchSettings {
    raw: Map<String, Value>,
    args: Vec<String>,
    shell_kind: ShellKind,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct SpringBootBuildSkips {
    upstream_install: bool,
    app_compile: bool,
    package_jar: bool,
}

impl RunConfiguration {
    fn parse(value: &Value) -> anyhow::Result<Self> {
        let raw = value.as_object().cloned().ok_or_else(|| {
            anyhow::anyhow!("{}", i18n::tr!("Run configuration must be a JSON object"))
        })?;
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
        let shell_kind = shell.shell_kind(cfg!(windows));
        let (command, cwd) = assemble(run_type, &raw, &args, shell_kind)?;
        let spring_boot = (run_type == RunType::SpringBoot).then(|| SpringBootLaunchSettings {
            raw: raw.clone(),
            args: args.clone(),
            shell_kind,
        });
        let spring_boot_jdk = if run_type == RunType::SpringBoot {
            string_field(&raw, "jdk_path")?
                .map(|path| path.trim().to_string())
                .filter(|path| !path.is_empty())
        } else {
            None
        };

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
        let mut template: TaskTemplate = serde_json::from_value(Value::Object(assembled))?;
        if let Some(jdk_path) = spring_boot_jdk {
            template.env.insert(
                "JAVA_HOME".to_string(),
                jdk_home_for_value(&jdk_path).to_string_lossy().into_owned(),
            );
        }
        Ok(Self {
            template,
            debug,
            run_type,
            spring_boot,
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

    /// Returns the template with build steps omitted when every affected Maven
    /// output is already newer than its inputs.
    pub(crate) fn template_for_launch(&self, root: &Path) -> TaskTemplate {
        let Some(settings) = &self.spring_boot else {
            return self.template.clone();
        };
        let skips = spring_boot_build_skips(settings, root);
        if skips == SpringBootBuildSkips::default() {
            return self.template.clone();
        }
        match assemble_with_spring_boot_skips(
            RunType::SpringBoot,
            &settings.raw,
            &settings.args,
            settings.shell_kind,
            skips,
        ) {
            Ok((command, _)) => {
                let mut template = self.template.clone();
                template.command = command;
                template
            }
            Err(_) => self.template.clone(),
        }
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
    assemble_with_spring_boot_skips(
        run_type,
        raw,
        args,
        shell_kind,
        SpringBootBuildSkips::default(),
    )
}

fn assemble_with_spring_boot_skips(
    run_type: RunType,
    raw: &Map<String, Value>,
    args: &[String],
    shell_kind: ShellKind,
    skips: SpringBootBuildSkips,
) -> anyhow::Result<(String, Option<String>)> {
    let before = string_field(raw, "before")?.filter(|value| !value.trim().is_empty());
    let (segments, cwd) = match run_type {
        RunType::Command => command_segments(raw, args, shell_kind)?,
        RunType::Npm => npm_segments(raw, args, shell_kind)?,
        RunType::SpringBoot => spring_boot_segments(raw, args, shell_kind, skips)?,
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
        _ => segments.join(&format!(
            " {} ",
            shell_kind.sequential_and_commands_separator()
        )),
    }
}

fn command_segments(
    raw: &Map<String, Value>,
    args: &[String],
    shell_kind: ShellKind,
) -> anyhow::Result<(Vec<String>, Option<String>)> {
    let command = string_field(raw, "command")?.unwrap_or_default();
    if command.trim().is_empty() {
        bail!("{}", i18n::tr!("Run configuration is missing a command"));
    }
    let mut line = command.trim().to_string();
    if !args.is_empty() {
        line.push(' ');
        line.push_str(&join_arguments(args, shell_kind));
    }
    let cwd = string_field(raw, "cwd")?.filter(|cwd| !cwd.trim().is_empty());
    Ok((vec![line], cwd))
}

fn npm_segments(
    raw: &Map<String, Value>,
    args: &[String],
    shell_kind: ShellKind,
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
        quote_argument(script.trim(), shell_kind)
    );
    if !args.is_empty() {
        command.push_str(" -- ");
        command.push_str(&join_arguments(args, shell_kind));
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
    shell_kind: ShellKind,
    skips: SpringBootBuildSkips,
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
    let jdk_path = string_field(raw, "jdk_path")?.unwrap_or_default();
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
            // module's siblings first, then run the module's own POM: the
            // `spring-boot` prefix only resolves in a project that declares the
            // plugin, and `-am` would apply the run goal to every selected
            // reactor project instead of just this module. The module itself
            // is excluded because `spring-boot:run` already compiles it; only
            // the sibling artifacts need to be installed for its POM.
            let module_pom = (!module.is_empty()).then(|| format!("{module}/pom.xml"));
            if build_before_run && module_pom.is_some() && !skips.upstream_install {
                let mut build = vec!["mvn".to_string()];
                build.extend(maven_project_args(&module, shell_kind));
                build.push("-pl".to_string());
                build.push(quote_argument(&format!("!{module}"), shell_kind));
                // Keep the root selected when it is only an aggregator and the
                // module has no other reactor dependencies; otherwise excluding
                // the module would leave Maven with no project to build.
                build.push("-pl".to_string());
                build.push(".".to_string());
                build.push(quote_argument("-Dmaven.test.skip=true", shell_kind));
                build.push(quote_argument(
                    "-Dspring-boot.repackage.skip=true",
                    shell_kind,
                ));
                build.push("install".to_string());
                segments.push(build.join(" "));
            }
            let mut run = vec!["mvn".to_string()];
            // spring-boot:run executes test-compile itself, so compiling
            // separately would repeat the work. Skip test compilation on this
            // and the sibling install above when a pre-launch build is asked
            // for; tests are never executed by either command.
            if build_before_run {
                run.push(quote_argument("-Dmaven.test.skip=true", shell_kind));
                if skips.app_compile {
                    run.push(quote_argument("-Dmaven.main.skip=true", shell_kind));
                }
            }
            if let Some(module_pom) = &module_pom {
                run.push("-f".to_string());
                run.push(quote_argument(module_pom, shell_kind));
            }
            run.push("spring-boot:run".to_string());
            if !profiles.trim().is_empty() {
                run.push(quote_argument(
                    &format!("-Dspring-boot.run.profiles={}", profiles.trim()),
                    shell_kind,
                ));
            }
            if !main_class.trim().is_empty() {
                run.push(quote_argument(
                    &format!("-Dspring-boot.run.main-class={}", main_class.trim()),
                    shell_kind,
                ));
            }
            if !jvm_options.trim().is_empty() {
                run.push(quote_argument(
                    &format!("-Dspring-boot.run.jvmArguments={}", jvm_options.trim()),
                    shell_kind,
                ));
            }
            if !args.is_empty() {
                let maven_arguments = args
                    .iter()
                    .map(|argument| quote_maven_argument(argument))
                    .collect::<Vec<_>>()
                    .join(" ");
                run.push(quote_argument(
                    &format!("-Dspring-boot.run.arguments={maven_arguments}"),
                    shell_kind,
                ));
            }
            segments.push(run.join(" "));
        }
        LaunchMode::Jar => {
            if jar_path.trim().is_empty() {
                bail!("{}", i18n::tr!("Packaged JAR runs need a JAR path"));
            }
            if build_before_run && !skips.package_jar {
                let mut build = vec!["mvn".to_string()];
                build.extend(maven_project_args(&module, shell_kind));
                build.push(quote_argument("-Dmaven.test.skip=true", shell_kind));
                build.push("package".to_string());
                segments.push(build.join(" "));
            }
            let java = if jdk_path.trim().is_empty() {
                "java".to_string()
            } else {
                java_executable_for_jdk(jdk_path.trim())
                    .to_string_lossy()
                    .into_owned()
            };
            let mut run = vec![quote_argument(&java, shell_kind)];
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
            run.push(quote_argument(&jar_argument, shell_kind));
            if !profiles.trim().is_empty() {
                run.push(quote_argument(
                    &format!("--spring.profiles.active={}", profiles.trim()),
                    shell_kind,
                ));
            }
            run.extend(
                args.iter()
                    .map(|argument| quote_argument(argument, shell_kind)),
            );
            segments.push(run.join(" "));
        }
    }
    Ok((segments, Some(cwd)))
}

fn spring_boot_build_skips(
    settings: &SpringBootLaunchSettings,
    root: &Path,
) -> SpringBootBuildSkips {
    let raw = &settings.raw;
    let Ok(Some(true)) = bool_field(raw, "build_before_run") else {
        return SpringBootBuildSkips::default();
    };
    let launch_mode = string_field(raw, "launch_mode")
        .ok()
        .flatten()
        .as_deref()
        .and_then(LaunchMode::parse)
        .unwrap_or_default();
    let maven_root = string_field(raw, "maven_root")
        .ok()
        .flatten()
        .unwrap_or_default()
        .trim()
        .replace('\\', "/");
    let module = string_field(raw, "module")
        .ok()
        .flatten()
        .unwrap_or_default()
        .trim()
        .replace('\\', "/");
    let base = if maven_root.is_empty() {
        root.to_path_buf()
    } else {
        root.join(&maven_root)
    };
    if !base.is_dir() {
        return SpringBootBuildSkips::default();
    }

    match launch_mode {
        LaunchMode::Maven => {
            let app_dir = if module.is_empty() {
                base.clone()
            } else {
                base.join(&module)
            };
            if !app_dir.is_dir() {
                return SpringBootBuildSkips::default();
            }
            let root_inputs = newest_maven_root_inputs(&base);
            let app_fresh =
                module_output_is_fresh(&app_dir, &app_dir.join("target/classes"), &root_inputs);
            if module.is_empty() {
                return SpringBootBuildSkips {
                    app_compile: app_fresh,
                    ..Default::default()
                };
            }
            let upstream_fresh = upstream_modules_are_fresh(&base, &app_dir, &root_inputs);
            SpringBootBuildSkips {
                upstream_install: upstream_fresh,
                app_compile: app_fresh && upstream_fresh,
                package_jar: false,
            }
        }
        LaunchMode::Jar => {
            let configured_jar_path = string_field(raw, "jar_path")
                .ok()
                .flatten()
                .unwrap_or_default();
            let jar_path = resolve_jar_path(&configured_jar_path, root);
            SpringBootBuildSkips {
                package_jar: jar_build_is_fresh(&base, &jar_path),
                ..Default::default()
            }
        }
    }
}

fn newest_maven_root_inputs(base: &Path) -> io::Result<Option<SystemTime>> {
    let mut newest = None;
    let maven_config = base.join(".mvn");
    if maven_config.exists() {
        newest = later_time(
            newest,
            newest_tree_mtime(&maven_config, TreeScan::BuildInputs)?,
        );
    }
    for entry in fs::read_dir(base)? {
        let entry = entry?;
        if entry.file_type()?.is_file() {
            newest = later_time(newest, Some(entry.metadata()?.modified()?));
        }
    }
    let mut pending = vec![base.to_path_buf()];
    while let Some(directory) = pending.pop() {
        let pom = directory.join("pom.xml");
        if pom.is_file() {
            newest = later_time(newest, Some(fs::metadata(&pom)?.modified()?));
        }
        for entry in fs::read_dir(&directory)? {
            let entry = entry?;
            let name = entry.file_name();
            if entry.file_type()?.is_dir()
                && name.to_str() != Some("src")
                && !is_ignored_build_input_dir(&name)
            {
                pending.push(entry.path());
            }
        }
    }
    Ok(newest)
}

fn module_output_is_fresh(
    module_dir: &Path,
    output_path: &Path,
    root_inputs: &io::Result<Option<SystemTime>>,
) -> bool {
    let Ok(root_inputs) = root_inputs else {
        return false;
    };
    let root_inputs = *root_inputs;
    let Ok(Some(input_time)) = newest_tree_mtime(module_dir, TreeScan::BuildInputs) else {
        return false;
    };
    let input_time = later_time(Some(input_time), root_inputs).unwrap_or(input_time);
    let Ok(Some(output_time)) = newest_tree_mtime(output_path, TreeScan::AllEntries) else {
        return false;
    };
    input_time <= output_time
}

fn upstream_modules_are_fresh(
    base: &Path,
    app_dir: &Path,
    root_inputs: &io::Result<Option<SystemTime>>,
) -> bool {
    if root_inputs.is_err() {
        return false;
    }
    let Ok(modules) = maven_module_dirs(base, app_dir) else {
        return false;
    };
    modules.iter().all(|module| {
        module_uses_pom_packaging(module)
            || module_output_is_fresh(module, &module.join("target"), root_inputs)
    })
}

fn maven_module_dirs(base: &Path, app_dir: &Path) -> io::Result<Vec<PathBuf>> {
    let mut modules = Vec::new();
    let mut pending = vec![base.to_path_buf()];
    while let Some(directory) = pending.pop() {
        for entry in fs::read_dir(&directory)? {
            let entry = entry?;
            let file_type = entry.file_type()?;
            let name = entry.file_name();
            if !file_type.is_dir()
                || name.to_str() == Some("src")
                || is_ignored_build_input_dir(&name)
            {
                continue;
            }
            let child = entry.path();
            if child == app_dir {
                continue;
            }
            if child.join("pom.xml").is_file() {
                modules.push(child.clone());
            }
            pending.push(child);
        }
    }
    Ok(modules)
}

fn module_uses_pom_packaging(module_dir: &Path) -> bool {
    let Ok(pom) = fs::read_to_string(module_dir.join("pom.xml")) else {
        return false;
    };
    pom.split("<packaging>")
        .nth(1)
        .and_then(|rest| rest.split("</packaging>").next())
        .is_some_and(|packaging| packaging.trim() == "pom")
}

fn jar_build_is_fresh(base: &Path, jar_path: &Path) -> bool {
    let Ok(metadata) = fs::metadata(jar_path) else {
        return false;
    };
    if !metadata.is_file() {
        return false;
    }
    let Ok(jar_time) = metadata.modified() else {
        return false;
    };
    let Ok(Some(input_time)) = newest_tree_mtime(base, TreeScan::BuildInputs) else {
        return false;
    };
    input_time <= jar_time
}

fn resolve_jar_path(jar_path: &str, root: &Path) -> PathBuf {
    let jar_path = jar_path.trim();
    if let Some(relative) = jar_path
        .strip_prefix("$ZED_WORKTREE_ROOT")
        .or_else(|| jar_path.strip_prefix("${ZED_WORKTREE_ROOT}"))
    {
        return root.join(relative.trim_start_matches(['/', '\\']));
    }
    if is_absolute_path(jar_path) {
        PathBuf::from(jar_path)
    } else {
        root.join(jar_path.trim_start_matches("./"))
    }
}

#[derive(Clone, Copy)]
enum TreeScan {
    BuildInputs,
    AllEntries,
}

fn newest_tree_mtime(path: &Path, mode: TreeScan) -> io::Result<Option<SystemTime>> {
    let mut newest = None;
    let mut pending = vec![path.to_path_buf()];
    while let Some(current) = pending.pop() {
        let metadata = fs::symlink_metadata(&current)?;
        newest = later_time(newest, Some(metadata.modified()?));
        if !metadata.is_dir() {
            continue;
        }
        for entry in fs::read_dir(&current)? {
            let entry = entry?;
            let file_type = entry.file_type()?;
            if file_type.is_dir() {
                if matches!(mode, TreeScan::BuildInputs)
                    && is_ignored_build_input_dir(&entry.file_name())
                {
                    continue;
                }
                pending.push(entry.path());
            } else {
                let metadata = fs::symlink_metadata(entry.path())?;
                newest = later_time(newest, Some(metadata.modified()?));
            }
        }
    }
    Ok(newest)
}

fn is_ignored_build_input_dir(name: &std::ffi::OsStr) -> bool {
    matches!(
        name.to_str(),
        Some(
            "target" | ".git" | ".idea" | ".vscode" | ".zed" | ".agents" | "node_modules" | "logs"
        )
    )
}

fn later_time(left: Option<SystemTime>, right: Option<SystemTime>) -> Option<SystemTime> {
    match (left, right) {
        (Some(left), Some(right)) => Some(left.max(right)),
        (left, None) => left,
        (None, right) => right,
    }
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

fn maven_project_args(module: &str, shell_kind: ShellKind) -> Vec<String> {
    if module.is_empty() {
        Vec::new()
    } else {
        vec![
            "-pl".to_string(),
            quote_argument(module, shell_kind),
            "-am".to_string(),
        ]
    }
}

fn join_arguments(args: &[String], shell_kind: ShellKind) -> String {
    args.iter()
        .map(|argument| quote_argument(argument, shell_kind))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Encodes one argument for the target shell so that the spawned process receives
/// it as a single argv element without wildcard, variable, or command expansion.
/// Simple arguments (and plain words that only need grouping) keep the familiar
/// double-quoted spelling; anything the shell interprets inside double quotes is
/// escaped using that shell's own literal quoting syntax.
fn quote_argument(argument: &str, shell_kind: ShellKind) -> String {
    if argument.is_empty() {
        return "\"\"".to_string();
    }
    // PowerShell splits an unquoted single-dash argument at the first dot
    // (`-Dfoo.bar=baz` loses its `.bar`), so Maven-style dotted switches are
    // quoted on every shell to keep the generated command portable.
    let dotted_switch = argument.starts_with("-D") && argument.contains('.');
    let needs_quotes = dotted_switch
        || !argument
            .chars()
            .all(|character| is_unquoted_safe(character, shell_kind));
    if !needs_quotes {
        return argument.to_string();
    }
    match shell_kind {
        ShellKind::Posix => quote_for_posix(argument),
        ShellKind::PowerShell => quote_for_windows_powershell(argument),
        ShellKind::Pwsh => quote_for_pwsh(argument),
        ShellKind::Cmd => quote_for_cmd(argument),
        ShellKind::Fish => quote_single_quoted_for_fish(argument),
        ShellKind::Csh | ShellKind::Tcsh => ShellKind::quote_csh(argument)
            .map(|quoted| quoted.into_owned())
            .unwrap_or_else(|| quote_single_quoted(argument)),
        ShellKind::Nushell => ShellKind::quote_nushell(argument)
            .map(|quoted| quoted.into_owned())
            .unwrap_or_else(|| "\"\"".to_string()),
        ShellKind::Xonsh => quote_python_single_quoted(argument),
        ShellKind::Rc | ShellKind::Elvish => quote_with_doubled_single_quotes(argument),
    }
}

fn is_unquoted_safe(character: char, shell_kind: ShellKind) -> bool {
    if character.is_ascii_alphanumeric() {
        return true;
    }
    match shell_kind {
        ShellKind::Cmd | ShellKind::PowerShell | ShellKind::Pwsh => {
            matches!(character, '-' | '_' | '.' | '/' | '\\' | ':' | '+' | '=')
        }
        ShellKind::Posix
        | ShellKind::Fish
        | ShellKind::Csh
        | ShellKind::Tcsh
        | ShellKind::Rc
        | ShellKind::Xonsh
        | ShellKind::Elvish
        | ShellKind::Nushell => matches!(
            character,
            '-' | '_' | '.' | '/' | ':' | '+' | '=' | '@' | '%' | ','
        ),
    }
}

/// Zed task variables such as `$ZED_WORKTREE_ROOT` are substituted before the
/// shell runs. Their `$` must not force literal single quoting, otherwise the
/// resolved path would lose the plain double-quoted form users and tests expect.
fn is_zed_template_variable(argument: &str, dollar_index: usize) -> bool {
    let rest = &argument[dollar_index + 1..];
    let name = if let Some(braced) = rest.strip_prefix('{') {
        let Some(end) = braced.find('}') else {
            return false;
        };
        &braced[..end]
    } else {
        let end = rest
            .find(|character: char| {
                !(character.is_ascii_uppercase() || character.is_ascii_digit() || character == '_')
            })
            .unwrap_or(rest.len());
        &rest[..end]
    };
    name.starts_with("ZED_") && name.len() > 4
}

fn has_only_template_variable_dollars(argument: &str) -> bool {
    argument
        .char_indices()
        .filter(|(_, character)| *character == '$')
        .all(|(index, _)| is_zed_template_variable(argument, index))
}

fn quote_for_posix(argument: &str) -> String {
    // Inside double quotes a POSIX shell still expands `$`, backticks, `!`
    // (interactive history), and treats `"` as a delimiter. Backslash is only
    // special before those characters, a backslash, or a newline.
    // Git Bash (MSYS) rewrites consecutive backslashes in double-quoted native
    // arguments, so any argument with `\\` goes through literal single quotes.
    let double_quote_safe = !argument.contains(['`', '"', '!', '\n', '\r'])
        && !argument.contains("\\\\")
        && has_only_template_variable_dollars(argument);
    if !double_quote_safe {
        return quote_single_quoted(argument);
    }
    let mut escaped = String::with_capacity(argument.len() + 2);
    escaped.push('"');
    let mut characters = argument.chars().peekable();
    while let Some(character) = characters.next() {
        if character == '\\' {
            let special_next = matches!(
                characters.peek(),
                None | Some('\\') | Some('$') | Some('`') | Some('"') | Some('\n')
            );
            if special_next {
                escaped.push('\\');
            }
            escaped.push('\\');
        } else {
            escaped.push(character);
        }
    }
    escaped.push('"');
    escaped
}

fn quote_single_quoted(argument: &str) -> String {
    let mut quoted = String::with_capacity(argument.len() + 2);
    quoted.push('\'');
    for character in argument.chars() {
        if character == '\'' {
            quoted.push_str("'\\''");
        } else {
            quoted.push(character);
        }
    }
    quoted.push('\'');
    quoted
}

fn quote_with_doubled_single_quotes(argument: &str) -> String {
    format!("'{}'", argument.replace('\'', "''"))
}

fn quote_python_single_quoted(argument: &str) -> String {
    let mut quoted = String::with_capacity(argument.len() + 2);
    quoted.push('\'');
    for character in argument.chars() {
        if matches!(character, '\\' | '\'') {
            quoted.push('\\');
        }
        quoted.push(character);
    }
    quoted.push('\'');
    quoted
}

fn quote_single_quoted_for_fish(argument: &str) -> String {
    let mut quoted = String::with_capacity(argument.len() + 2);
    quoted.push('\'');
    for character in argument.chars() {
        if matches!(character, '\\' | '\'') {
            quoted.push('\\');
        }
        quoted.push(character);
    }
    quoted.push('\'');
    quoted
}

fn is_double_quote_safe_for_powershell(argument: &str) -> bool {
    if argument.contains(['`', '"', '\n', '\r']) {
        return false;
    }
    argument
        .char_indices()
        .filter(|(_, character)| *character == '$')
        .all(|(index, _)| is_zed_template_variable(argument, index))
}

fn quote_for_pwsh(argument: &str) -> String {
    if is_double_quote_safe_for_powershell(argument) {
        return format!("\"{argument}\"");
    }
    // PowerShell 7 quotes native arguments itself; a single-quoted script
    // string carries the value through unchanged.
    quote_with_doubled_single_quotes(argument)
}

fn quote_for_windows_powershell(argument: &str) -> String {
    let has_whitespace = argument.chars().any(char::is_whitespace);
    let plain_double_quotes = is_double_quote_safe_for_powershell(argument)
        && !(has_whitespace && argument.ends_with('\\'));
    if plain_double_quotes {
        return format!("\"{argument}\"");
    }
    // Windows PowerShell 5.1 joins native arguments itself: it wraps values
    // whose quotes are balanced up to a space in `"..."`, but never escapes
    // embedded quotes or trailing backslashes. Build the value it should place
    // inside (or pass outside) those quotes.
    let value = legacy_powershell_native_argument(argument);
    quote_with_doubled_single_quotes(&value)
}

/// Returns the script-string value Windows PowerShell 5.1 must receive so its
/// native argument marshalling hands `argument` to the child process intact.
fn legacy_powershell_native_argument(argument: &str) -> String {
    if argument.is_empty() {
        return String::new();
    }
    let has_whitespace = argument.chars().any(char::is_whitespace);
    let mut encoded = String::with_capacity(argument.len() + 8);
    if !has_whitespace {
        // PowerShell emits values without whitespace as-is; only Escape quotes so
        // the child CRT parser restores them literally.
        let mut characters = argument.chars().peekable();
        while let Some(character) = characters.next() {
            if character == '\\' {
                let mut backslashes = 1;
                while characters.peek() == Some(&'\\') {
                    characters.next();
                    backslashes += 1;
                }
                if characters.peek() == Some(&'"') {
                    characters.next();
                    for _ in 0..(backslashes * 2 + 1) {
                        encoded.push('\\');
                    }
                    encoded.push('"');
                } else {
                    for _ in 0..backslashes {
                        encoded.push('\\');
                    }
                }
            } else if character == '"' {
                encoded.push_str("\\\"");
            } else {
                encoded.push(character);
            }
        }
        return encoded;
    }

    // PowerShell wraps a whitespace-containing value when the number of `"`
    // characters before its first whitespace is even. Inside those outer quotes,
    // backslash runs before a quote are doubled plus one, and trailing
    // backslashes are doubled. A literal quote can also be encoded as an even
    // backslash run followed by `""`; that contributes two raw quotes and lets
    // us keep the balance even when the plain encoding would leave it odd.
    let first_whitespace = argument
        .char_indices()
        .find_map(|(index, character)| character.is_whitespace().then_some(index))
        .unwrap_or(argument.len());
    let quotes_before_whitespace = argument[..first_whitespace].matches('"').count();
    let flip_parity_at = if quotes_before_whitespace % 2 == 1 {
        argument[..first_whitespace].find('"')
    } else {
        None
    };
    let mut characters = argument.char_indices().peekable();
    while let Some((index, character)) = characters.next() {
        if character == '\\' {
            let mut backslashes = 1;
            while characters.peek().is_some_and(|(_, next)| *next == '\\') {
                characters.next();
                backslashes += 1;
            }
            match characters.peek() {
                Some((quote_index, '"')) => {
                    let quote_index = *quote_index;
                    let double_quote_encoding = flip_parity_at == Some(quote_index);
                    characters.next();
                    if double_quote_encoding {
                        for _ in 0..(backslashes * 2) {
                            encoded.push('\\');
                        }
                        encoded.push_str("\"\"");
                    } else {
                        for _ in 0..(backslashes * 2 + 1) {
                            encoded.push('\\');
                        }
                        encoded.push('"');
                    }
                }
                None => {
                    for _ in 0..(backslashes * 2) {
                        encoded.push('\\');
                    }
                }
                Some(_) => {
                    for _ in 0..backslashes {
                        encoded.push('\\');
                    }
                }
            }
        } else if character == '"' {
            if flip_parity_at == Some(index) {
                encoded.push_str("\"\"");
            } else {
                encoded.push_str("\\\"");
            }
        } else {
            encoded.push(character);
        }
    }
    encoded
}

fn quote_for_cmd(argument: &str) -> String {
    if argument.is_empty() {
        return "\"\"".to_string();
    }
    // cmd expands `%VAR%` even inside double quotes, but a caret placed outside
    // quotes prevents the percent from being recognised as a variable reference.
    // Double-quote all other characters; embedded quotes are written as `""`,
    // which both keeps cmd's own quote state balanced and the child CRT parser
    // yields a literal quote. Backslashes before an embedded quote are emitted
    // in pairs, and trailing backslashes are doubled before the closing quote.
    let mut quoted = String::with_capacity(argument.len() + 8);
    let mut in_quotes = false;
    let mut characters = argument.chars().peekable();
    while let Some(character) = characters.next() {
        match character {
            '%' => {
                if in_quotes {
                    quoted.push('"');
                    in_quotes = false;
                }
                quoted.push_str("^%");
            }
            '\\' => {
                let mut backslashes = 1;
                while characters.peek() == Some(&'\\') {
                    characters.next();
                    backslashes += 1;
                }
                if characters.peek() == Some(&'"') {
                    characters.next();
                    if !in_quotes {
                        quoted.push('"');
                        in_quotes = true;
                    }
                    for _ in 0..(backslashes * 2) {
                        quoted.push('\\');
                    }
                    quoted.push_str("\"\"");
                } else if characters.peek().is_none() {
                    let count = if in_quotes {
                        backslashes * 2
                    } else {
                        backslashes
                    };
                    for _ in 0..count {
                        quoted.push('\\');
                    }
                } else {
                    for _ in 0..backslashes {
                        quoted.push('\\');
                    }
                }
            }
            '"' => {
                if !in_quotes {
                    quoted.push('"');
                    in_quotes = true;
                }
                quoted.push_str("\"\"");
            }
            character => {
                if !in_quotes {
                    quoted.push('"');
                    in_quotes = true;
                }
                quoted.push(character);
            }
        }
    }
    if in_quotes {
        quoted.push('"');
    }
    quoted
}

/// Maven's `spring-boot.run.arguments` is a single property parsed again by
/// Plexus `CommandLineUtils.translateCommandline`: whitespace splits, and single
/// or double quotes group text with no backslash escapes. Keep plain arguments
/// bare (matching the previous output), and otherwise wrap them in single quotes,
/// alternating with a double-quoted quote for embedded single quotes.
fn quote_maven_argument(argument: &str) -> String {
    if argument.is_empty() {
        return "''".to_string();
    }
    let needs_quotes = argument
        .chars()
        .any(|character| character.is_whitespace() || matches!(character, '\'' | '"'));
    if !needs_quotes {
        return argument.to_string();
    }
    let mut quoted = String::with_capacity(argument.len() + 2);
    quoted.push('\'');
    for character in argument.chars() {
        if character == '\'' {
            quoted.push_str("'\"'\"'");
        } else {
            quoted.push(character);
        }
    }
    quoted.push('\'');
    quoted
}

fn string_field(raw: &Map<String, Value>, key: &str) -> anyhow::Result<Option<String>> {
    match raw.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(value)) => Ok(Some(value.clone())),
        Some(_) => bail!("{}", i18n::tr!("{field} must be a string", field = key)),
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

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_one(value: serde_json::Value) -> RunConfiguration {
        let content = serde_json::to_string(&vec![value]).expect("json should serialize");
        let parsed = parse_run_configurations(&content);
        assert!(parsed.error.is_none());
        assert!(
            parsed.warning.is_none(),
            "unexpected warning: {:?}",
            parsed.warning
        );
        assert_eq!(parsed.configurations.len(), 1);
        parsed
            .configurations
            .into_iter()
            .next()
            .expect("one config")
    }

    #[test]
    fn parses_jdk_release_version_from_the_release_file() {
        assert_eq!(
            parse_release_java_version("JAVA_VERSION=\"21.0.9\"\n").as_deref(),
            Some("21.0.9")
        );
        assert_eq!(parse_release_java_version("OS_NAME=\"Windows\"\n"), None);
    }

    #[test]
    fn finds_a_jdk_home_from_a_candidate_directory_or_java_executable() {
        let root =
            std::env::temp_dir().join(format!("run-ui-jdk-discovery-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let home = root.join("jdk-21");
        fs::create_dir_all(home.join("bin")).expect("jdk bin dir should be creatable");
        let java = jdk_executable(&home);
        fs::write(&java, b"").expect("dummy java executable should be creatable");
        fs::write(home.join("release"), "JAVA_VERSION=\"21.0.9\"\n")
            .expect("release file should be creatable");

        assert_eq!(jdk_home_from_candidate(&home), Some(home.clone()));
        assert_eq!(jdk_home_from_candidate(&java), Some(home.clone()));
        assert_eq!(
            jdk_home_from_candidate(&home.join("missing")),
            None,
            "a plain directory without a JDK layout must not be listed"
        );
        assert_eq!(read_jdk_version(&home).as_deref(), Some("21.0.9"));
        assert_eq!(
            jdk_home_for_value(&java.to_string_lossy()),
            home,
            "a selected java executable normalizes back to its JDK home"
        );

        fs::remove_dir_all(&root).expect("temporary JDK directory should be removable");
    }

    #[test]
    fn spring_boot_jdk_path_applies_to_maven_and_jar_launches() {
        let maven = parse_one(json!({
            "label": "backend",
            "type": "spring_boot",
            "jdk_path": "/opt/jdk-17",
            "profiles": "dev",
            "shell": { "program": "sh" }
        }));
        assert_eq!(
            maven.template().env.get("JAVA_HOME").map(String::as_str),
            Some("/opt/jdk-17")
        );
        assert_eq!(
            maven.command_line(),
            "mvn spring-boot:run \"-Dspring-boot.run.profiles=dev\""
        );

        let jdk_path = std::env::temp_dir()
            .join("jdk test 21")
            .to_string_lossy()
            .into_owned();
        let jar = parse_one(json!({
            "label": "backend",
            "type": "spring_boot",
            "launch_mode": "jar",
            "jar_path": "target/app.jar",
            "jdk_path": jdk_path,
            "shell": { "program": "sh" }
        }));
        assert_eq!(
            jar.template().env.get("JAVA_HOME").map(String::as_str),
            Some(jdk_path.as_str())
        );
        let java = java_executable_for_jdk(&jdk_path);
        assert_eq!(
            jar.command_line(),
            format!(
                "{} -jar \"$ZED_WORKTREE_ROOT/target/app.jar\"",
                quote_argument(&java.to_string_lossy(), ShellKind::Posix)
            )
        );
    }

    #[test]
    fn posix_quoting_keeps_metacharacters_literal() {
        let quote = |argument: &str| quote_argument(argument, ShellKind::Posix);
        assert_eq!(quote("dev"), "dev");
        assert_eq!(quote("--port"), "--port");
        assert_eq!(quote("hello world"), "\"hello world\"");
        assert_eq!(
            quote("-Dpath=C:\\Program Files\\app"),
            "\"-Dpath=C:\\Program Files\\app\""
        );
        assert_eq!(quote("C:\\app\\"), "\"C:\\app\\\\\"");
        assert_eq!(quote("$HOME"), "'$HOME'");
        assert_eq!(quote("${PATH}"), "'${PATH}'");
        assert_eq!(quote("$(echo injected)"), "'$(echo injected)'");
        assert_eq!(quote("`whoami`"), "'`whoami`'");
        assert_eq!(quote("a!b"), "'a!b'");
        assert_eq!(quote("a'b"), "\"a'b\"");
        assert_eq!(quote("*.rs"), "\"*.rs\"");
        assert_eq!(quote("~"), "\"~\"");
        assert_eq!(quote("#comment"), "\"#comment\"");
        assert_eq!(quote("a\"b"), "'a\"b'");
        assert_eq!(
            quote("-Dspring-boot.run.profiles=dev"),
            "\"-Dspring-boot.run.profiles=dev\""
        );
        // Zed template variables are substituted before the shell runs.
        assert_eq!(
            quote("$ZED_WORKTREE_ROOT/ext-platform-server/target/app.jar"),
            "\"$ZED_WORKTREE_ROOT/ext-platform-server/target/app.jar\""
        );
    }

    #[test]
    fn windows_shell_quoting_keeps_metacharacters_literal() {
        let powershell = |argument: &str| quote_argument(argument, ShellKind::PowerShell);
        assert_eq!(powershell("hello world"), "\"hello world\"");
        assert_eq!(
            powershell("-Dspring-boot.run.profiles=dev"),
            "\"-Dspring-boot.run.profiles=dev\""
        );
        assert_eq!(powershell("$HOME"), "'$HOME'");
        assert_eq!(powershell("`whoami`"), "'`whoami`'");
        assert_eq!(powershell("*.rs"), "\"*.rs\"");
        assert_eq!(powershell("%PATH%"), "\"%PATH%\"");
        assert_eq!(powershell("a&b|c"), "\"a&b|c\"");
        assert_eq!(powershell("it's"), "\"it's\"");
        assert_eq!(
            powershell("$ZED_WORKTREE_ROOT/ext-platform-server"),
            "\"$ZED_WORKTREE_ROOT/ext-platform-server\""
        );

        let pwsh = |argument: &str| quote_argument(argument, ShellKind::Pwsh);
        assert_eq!(pwsh("hello world"), "\"hello world\"");
        assert_eq!(pwsh("$HOME"), "'$HOME'");
        assert_eq!(pwsh("a\"b"), "'a\"b'");
        assert_eq!(pwsh("*.rs"), "\"*.rs\"");

        let cmd = |argument: &str| quote_argument(argument, ShellKind::Cmd);
        assert_eq!(cmd("dev"), "dev");
        assert_eq!(cmd("hello world"), "\"hello world\"");
        assert_eq!(cmd("*.rs"), "\"*.rs\"");
        assert_eq!(cmd("%PATH%"), "^%\"PATH\"^%");
        assert_eq!(cmd("a %PATH% b"), "\"a \"^%\"PATH\"^%\" b\"");
        assert_eq!(cmd("\""), "\"\"\"\"");
        assert_eq!(cmd("C:\\app\\"), "C:\\app\\");
    }

    #[test]
    fn spring_boot_arguments_are_quoted_for_maven_and_shell() {
        let configuration = parse_one(json!({
            "label": "backend",
            "type": "spring_boot",
            "args": ["--message=hello world", "--home=$HOME", "--quote=it's"],
            "shell": { "program": "sh" }
        }));
        let line = configuration.command_line();
        assert!(
            line.starts_with("mvn spring-boot:run "),
            "line was {line:?}"
        );
        let token = line
            .strip_prefix("mvn spring-boot:run ")
            .expect("mvn prefix");
        // sh cannot put single quotes inside double quotes literally, so a token
        // containing them must be single-quoted with the standard close/escape dance.
        assert!(token.starts_with('\''), "token was {token:?}");
        assert!(
            token.contains("--message=hello world"),
            "token was {token:?}"
        );
        assert!(token.contains("$HOME"), "token was {token:?}");
    }

    /// Mirrors Plexus `CommandLineUtils.translateCommandline` used by Spring
    /// Boot's `RunArguments`: only spaces outside quotes split, single and
    /// double quotes toggle grouping, and there are no backslash escapes.
    fn translate_maven_command_line(input: &str) -> Vec<String> {
        let mut arguments = Vec::new();
        let mut current = String::new();
        let mut in_single = false;
        let mut in_double = false;
        for character in input.chars() {
            if in_single {
                if character == '\'' {
                    in_single = false;
                } else {
                    current.push(character);
                }
            } else if in_double {
                if character == '"' {
                    in_double = false;
                } else {
                    current.push(character);
                }
            } else {
                match character {
                    '\'' => in_single = true,
                    '"' => in_double = true,
                    ' ' => {
                        if !current.is_empty() {
                            arguments.push(std::mem::take(&mut current));
                        }
                    }
                    other => current.push(other),
                }
            }
        }
        if !current.is_empty() {
            arguments.push(current);
        }
        assert!(!in_single && !in_double, "unbalanced quotes in {input:?}");
        arguments
    }

    #[test]
    fn maven_argument_quoting_round_trips_through_plexus_parser() {
        let arguments = [
            "--file.encoding=UTF-8",
            "hello world",
            "it's",
            "say \"hi\"",
            "both ' and \"",
            "$HOME",
            "%PATH%",
            "a\\b",
            "C:\\Program Files\\app\\",
            "--spring.profiles.active=dev",
            "a&b|c",
            "*.rs",
            "~",
            "'",
            "\"",
        ];
        let encoded = arguments
            .iter()
            .map(|argument| quote_maven_argument(argument))
            .collect::<Vec<_>>()
            .join(" ");
        assert_eq!(translate_maven_command_line(&encoded), arguments);
        // Plain arguments keep the existing bare spelling.
        assert_eq!(
            quote_maven_argument("--file.encoding=UTF-8"),
            "--file.encoding=UTF-8"
        );
    }

    const ARGV_MATRIX: &[&str] = &[
        "plain",
        "hello world",
        "two  spaces",
        "it's",
        "say \"hi\"",
        "both ' and \"",
        "$HOME",
        "${PATH}",
        "$(echo injected)",
        "`echo injected`",
        "$env:PATH",
        "100%",
        "%PATH%",
        "%TEMP%",
        "a %PATH% b",
        "%PATH% with space",
        "!PATH!",
        "a&b",
        "a|b",
        "a<b",
        "a>b",
        "(a)",
        "a;b",
        "a,b",
        "a=b",
        "*.rs",
        "file?.txt",
        "[abc]",
        "~",
        "~user",
        "#comment",
        "a^b",
        "a!b",
        "C:\\Program Files\\app",
        "C:\\Program Files\\app\\",
        "C:\\app\\",
        "a\\\\b",
        "a\"b",
        "a\\\"b",
        "a\\\\\"b",
        "\"leading",
        "trailing\"",
        "\"",
        "'",
        "\\",
        "%",
        "%%",
        "a \"b c\" d",
        "--file.encoding=UTF-8",
        "-Dspring-boot.run.profiles=dev",
        "-Xmx1g",
    ];

    /// Compiles a tiny native probe that prints its argv NUL-separated. Unlike
    /// a shell's own echo builtin or a script host, a native executable shows
    /// exactly what programs such as java or mvn receive from each shell.
    #[cfg(windows)]
    fn compile_argv_probe(label: &str) -> Option<(PathBuf, String)> {
        let rustc = std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
        let directory =
            std::env::temp_dir().join(format!("run-ui-argv-probe-{}-{label}", std::process::id(),));
        std::fs::create_dir_all(&directory).ok()?;
        let source = directory.join("argv_probe.rs");
        std::fs::write(
            &source,
            "use std::io::Write;\nfn main() {\n    let stdout = std::io::stdout();\n    let mut out = stdout.lock();\n    for arg in std::env::args().skip(1) {\n        out.write_all(arg.as_bytes()).unwrap();\n        out.write_all(&[0]).unwrap();\n    }\n}\n",
        )
        .ok()?;
        let binary = directory.join(if cfg!(windows) {
            "argv_probe.exe"
        } else {
            "argv_probe"
        });
        let status = std::process::Command::new(rustc)
            .args(["--edition=2021", "-o"])
            .arg(&binary)
            .arg(&source)
            .status()
            .ok()?;
        if !status.success() {
            return None;
        }
        let binary_string = binary.to_string_lossy().into_owned();
        let command_prefix = if binary_string.chars().any(char::is_whitespace) {
            format!("\"{binary_string}\"")
        } else {
            binary_string
        };
        Some((directory, command_prefix))
    }

    #[cfg(windows)]
    fn decode_nul_separated_argv(stdout: &[u8]) -> Vec<String> {
        let entries: Vec<String> = stdout
            .split(|byte| *byte == 0)
            .map(|bytes| String::from_utf8_lossy(bytes).into_owned())
            .collect();
        entries[..entries.len().saturating_sub(1)].to_vec()
    }

    #[cfg(windows)]
    fn run_shell_argv_probe(
        shell_kind: ShellKind,
        command_prefix: &str,
        quoted_arguments: &str,
    ) -> Vec<String> {
        use std::os::windows::process::CommandExt as _;
        use std::process::Command;

        let normalized_prefix = if shell_kind == ShellKind::Posix {
            command_prefix.replace('\\', "/")
        } else {
            command_prefix.to_string()
        };
        let command_line = if quoted_arguments.is_empty() {
            normalized_prefix
        } else {
            format!("{normalized_prefix} {quoted_arguments}")
        };
        let output = match shell_kind {
            ShellKind::Cmd => Command::new("cmd.exe")
                .raw_arg("/S")
                .raw_arg("/C")
                .raw_arg(format!("\"{command_line}\""))
                .output(),
            ShellKind::PowerShell => Command::new("powershell.exe")
                .args(["-NoProfile", "-NonInteractive", "-C", &command_line])
                .output(),
            ShellKind::Pwsh => Command::new("pwsh")
                .args(["-NoProfile", "-NonInteractive", "-C", &command_line])
                .output(),
            ShellKind::Posix => {
                let Some(bash) = util::shell::get_windows_bash() else {
                    return Vec::new();
                };
                Command::new(bash)
                    .env("MSYS2_ARG_CONV_EXCL", "*")
                    .env("MSYS_NO_PATHCONV", "1")
                    .args(["-c", &command_line])
                    .output()
            }
            other => panic!("unsupported live probe shell {other:?}"),
        }
        .unwrap_or_else(|error| panic!("failed to start {shell_kind:?}: {error}"));
        assert!(
            output.status.success(),
            "{shell_kind:?} probe failed with {:?}: command={command_line:?} stderr={}",
            output.status.code(),
            String::from_utf8_lossy(&output.stderr)
        );
        decode_nul_separated_argv(&output.stdout)
    }

    #[cfg(windows)]
    #[test]
    fn shell_quoting_preserves_argv_across_windows_shells() {
        let Some((directory, command_prefix)) = compile_argv_probe("matrix") else {
            return;
        };
        let mut failures = Vec::new();
        let shells = [
            (ShellKind::Cmd, "cmd"),
            (ShellKind::PowerShell, "powershell"),
            (ShellKind::Pwsh, "pwsh"),
            (ShellKind::Posix, "bash"),
        ];
        for (shell_kind, program) in shells {
            if shell_kind == ShellKind::Pwsh
                && !std::process::Command::new("pwsh")
                    .args(["-NoProfile", "-NonInteractive", "-Command", "exit 0"])
                    .output()
                    .is_ok_and(|output| output.status.success())
            {
                continue;
            }
            let mut arguments = ARGV_MATRIX.to_vec();
            // Windows PowerShell 5.1 drops empty native arguments before the
            // child process is started; that shell limitation is outside what
            // quoting can express.
            if shell_kind != ShellKind::PowerShell {
                arguments.push("");
            }
            if shell_kind == ShellKind::Posix {
                // Git Bash's MSYS runtime collapses `\\` pairs when it builds
                // the Windows command line for a native child; real POSIX
                // shells (covered by the non-Windows test) preserve them.
                arguments.retain(|argument| *argument != "a\\\\b");
            }
            let quoted = arguments
                .iter()
                .map(|argument| quote_argument(argument, shell_kind))
                .collect::<Vec<_>>()
                .join(" ");
            let actual = run_shell_argv_probe(shell_kind, &command_prefix, &quoted);
            if actual.len() != arguments.len() {
                failures.push(format!(
                    "{program}: expected {} argv entries, got {}: {actual:?}\ncommand: {quoted}",
                    arguments.len(),
                    actual.len()
                ));
                continue;
            }
            for (index, (expected, actual)) in arguments.iter().zip(actual.iter()).enumerate() {
                if expected != actual {
                    failures.push(format!(
                        "{program}: argument {index} expected {expected:?}, got {actual:?}\ncommand: {quoted}"
                    ));
                }
            }
            // Parsed configuration output must use the same quoting as the helper.
            let configuration = parse_one(json!({
                "label": "probe",
                "command": command_prefix,
                "args": arguments,
                "shell": { "program": program },
            }));
            let parsed_quoted = configuration
                .command_line()
                .strip_prefix(&format!("{command_prefix} "))
                .unwrap_or_else(|| {
                    panic!(
                        "command prefix missing in {:?}",
                        configuration.command_line()
                    )
                })
                .to_string();
            if parsed_quoted != quoted {
                failures.push(format!(
                    "{program}: command_line quoting differs from quote_argument:\nparsed: {parsed_quoted}\nexpected: {quoted}"
                ));
            }
        }
        let _ = std::fs::remove_dir_all(&directory);
        assert!(
            failures.is_empty(),
            "argv mismatches:\n{}",
            failures.join("\n\n")
        );
    }

    #[cfg(windows)]
    #[test]
    fn maven_nested_arguments_reach_argv_intact_across_windows_shells() {
        let Some((directory, command_prefix)) = compile_argv_probe("maven") else {
            return;
        };
        let arguments = [
            "--file.encoding=UTF-8",
            "hello world",
            "it's",
            "say \"hi\"",
            "both ' and \"",
            "$HOME",
            "%PATH%",
            "C:\\Program Files\\app\\",
            "a&b|c",
            "*.rs",
            "~",
        ];
        let encoded = arguments
            .iter()
            .map(|argument| quote_maven_argument(argument))
            .collect::<Vec<_>>()
            .join(" ");
        let token = format!("-Dspring-boot.run.arguments={encoded}");
        let mut failures = Vec::new();
        let shells = [
            (ShellKind::Cmd, "cmd"),
            (ShellKind::PowerShell, "powershell"),
            (ShellKind::Pwsh, "pwsh"),
            (ShellKind::Posix, "bash"),
        ];
        for (shell_kind, program) in shells {
            if shell_kind == ShellKind::Pwsh
                && !std::process::Command::new("pwsh")
                    .args(["-NoProfile", "-NonInteractive", "-Command", "exit 0"])
                    .output()
                    .is_ok_and(|output| output.status.success())
            {
                continue;
            }
            let quoted = quote_argument(&token, shell_kind);
            let actual = run_shell_argv_probe(shell_kind, &command_prefix, &quoted);
            if actual.len() != 1 {
                failures.push(format!(
                    "{program}: maven token should stay one argv entry, got {actual:?}\ncommand: {quoted}"
                ));
                continue;
            }
            let Some(value) = actual[0].strip_prefix("-Dspring-boot.run.arguments=") else {
                failures.push(format!("{program}: unexpected maven argv {:?}", actual[0]));
                continue;
            };
            let decoded = translate_maven_command_line(value);
            if decoded != arguments {
                failures.push(format!(
                    "{program}: maven decoded {decoded:?}, expected {arguments:?}\nargv: {:?}",
                    actual[0]
                ));
            }
        }
        let _ = std::fs::remove_dir_all(&directory);
        assert!(
            failures.is_empty(),
            "maven argv mismatches:\n{}",
            failures.join("\n\n")
        );
    }

    #[cfg(not(windows))]
    #[test]
    fn shell_quoting_preserves_argv_across_posix_shells() {
        use std::process::Command;

        let probe_prefix = "sh -c 'printf \"%s\\0\" \"$@\"' sh";
        let quoted = ARGV_MATRIX
            .iter()
            .copied()
            .chain(std::iter::once(""))
            .map(|argument| quote_argument(argument, ShellKind::Posix))
            .collect::<Vec<_>>()
            .join(" ");
        let command_line = format!("{probe_prefix} {quoted}");
        let output = Command::new("sh")
            .args(["-c", &command_line])
            .output()
            .expect("sh should start");
        assert!(
            output.status.success(),
            "sh probe failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let expected: Vec<String> = ARGV_MATRIX
            .iter()
            .map(|argument| argument.to_string())
            .chain(std::iter::once(String::new()))
            .collect();
        let actual: Vec<String> = output
            .stdout
            .split(|byte| *byte == 0)
            .map(|bytes| String::from_utf8_lossy(bytes).into_owned())
            .collect();
        let actual = &actual[..actual.len().saturating_sub(1)];
        assert_eq!(actual, expected.as_slice());

        let arguments = [
            "--file.encoding=UTF-8",
            "hello world",
            "it's",
            "say \"hi\"",
            "both ' and \"",
            "$HOME",
            "%PATH%",
            "C:\\Program Files\\app\\",
            "a&b|c",
            "*.rs",
            "~",
        ];
        let encoded = arguments
            .iter()
            .map(|argument| quote_maven_argument(argument))
            .collect::<Vec<_>>()
            .join(" ");
        let token = format!("-Dspring-boot.run.arguments={encoded}");
        let command_line = format!(
            "{probe_prefix} {}",
            quote_argument(&token, ShellKind::Posix)
        );
        let output = Command::new("sh")
            .args(["-c", &command_line])
            .output()
            .expect("sh should start");
        assert!(output.status.success());
        let actual: Vec<String> = output
            .stdout
            .split(|byte| *byte == 0)
            .map(|bytes| String::from_utf8_lossy(bytes).into_owned())
            .collect();
        let actual = &actual[..actual.len().saturating_sub(1)];
        assert_eq!(
            actual.len(),
            1,
            "maven token should stay one argv entry: {actual:?}"
        );
        let value = actual[0]
            .strip_prefix("-Dspring-boot.run.arguments=")
            .expect("maven property prefix");
        assert_eq!(translate_maven_command_line(value), arguments);
    }
}
