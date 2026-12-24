use std::{
    future::Future,
    path::{Path, PathBuf},
    pin::Pin,
    sync::Arc,
    sync::Mutex,
    time::{Duration, SystemTime},
};

use gpui::{
    AppContext as _, Entity, Focusable as _, Modifiers, SharedString, TestAppContext,
    VisualTestContext, point, px, size,
};
use editor::{HighlightKey, RowExt as _};
use project::{FakeFs, Fs as _, Project, task_store::TaskStore};
use serde_json::json;
use task::{SpawnInTerminal, TaskContext, TaskVariables, VariableName};
use terminal::{
    TerminalBuilder,
    terminal_settings::{AlternateScroll, CursorShape},
};
use util::path;
use util::paths::PathStyle;
use workspace::{AppState, MultiWorkspace, Workspace};

use crate::config_modal::{
    ConfigIo, ConfigStorage, RunConfigForm, grouped_entry_indices, next_selection_after_delete,
    strip_copy_suffix, unique_copy_label, write_lane_is_registered_for_test,
};
use crate::debug_config_modal::DebugConfigModal;
use crate::log_view::RunLogView;
use crate::model::{InstanceStatus, JdkInstallation, RunType, parse_run_configurations};

fn parse_one(value: serde_json::Value) -> crate::model::RunConfiguration {
    let content = serde_json::to_string(&vec![value]).expect("json should serialize");
    let parsed = parse_run_configurations(&content);
    assert!(parsed.error.is_none());
    assert!(
        parsed.warning.is_none(),
        "unexpected warning: {:?}",
        parsed.warning
    );
    assert_eq!(parsed.configurations.len(), 1);
    parsed.configurations.into_iter().next().expect("one config")
}

#[test]
fn parses_run_configurations_from_a_project_file() {
    let content = serde_json::to_string(&json!([
        {
            "label": "backend",
            "command": "java",
            "args": ["-jar", "app.jar"],
            "cwd": "server",
            "debug": "backend attach",
            "allow_concurrent_runs": true
        }
    ]))
    .expect("json should serialize");

    let parsed = parse_run_configurations(&content);
    assert!(parsed.error.is_none());
    assert_eq!(parsed.configurations.len(), 1);
    let configuration = &parsed.configurations[0];
    assert_eq!(configuration.label().as_ref(), "backend");
    assert_eq!(
        configuration.debug_scenario().map(|label| label.as_ref()),
        Some("backend attach")
    );
    assert!(configuration.allows_concurrent_runs());
}

#[test]
fn rejects_missing_command_and_reports_warning() {
    let parsed = parse_run_configurations("[{\"label\":\"broken\"}]");
    assert!(parsed.configurations.is_empty());
    assert!(parsed.warning.is_some());
}

#[test]
fn keeps_first_duplicate_and_warns() {
    let content = serde_json::to_string(&json!([
        { "label": "same", "command": "one" },
        { "label": "same", "command": "two" }
    ]))
    .expect("json should serialize");

    let parsed = parse_run_configurations(&content);
    assert_eq!(parsed.configurations.len(), 1);
    assert_eq!(parsed.configurations[0].command_line(), "one");
    assert!(parsed.warning.is_some());
}

#[test]
fn reports_invalid_json() {
    let parsed = parse_run_configurations("{ not json");
    assert!(parsed.configurations.is_empty());
    assert!(parsed.error.is_some());
}

#[test]
fn empty_file_is_a_valid_empty_list() {
    let parsed = parse_run_configurations("   ");
    assert!(parsed.configurations.is_empty());
    assert!(parsed.error.is_none());
}

#[test]
fn state_keys_follow_the_project_roots() {
    let first = crate::model::run_state_key(&[std::path::PathBuf::from("/projects/one")]);
    let second = crate::model::run_state_key(&[std::path::PathBuf::from("/projects/two")]);
    assert_ne!(first, second);
    assert!(first.starts_with("run_ui.state.v1."));
}

#[test]
fn legacy_configuration_keeps_its_command_line() {
    let configuration = parse_one(json!({
        "label": "backend",
        "command": "java",
        "args": ["-jar", "app.jar"],
        "cwd": "server"
    }));

    assert_eq!(configuration.run_type(), RunType::Command);
    assert_eq!(configuration.command_line(), "java -jar app.jar");
    assert_eq!(configuration.template().cwd.as_deref(), Some("server"));
}

#[test]
fn quotes_arguments_that_contain_spaces() {
    let configuration = parse_one(json!({
        "label": "backend",
        "command": "java",
        "args": ["-Dpath=C:\\Program Files\\app"]
    }));

    assert_eq!(
        configuration.command_line(),
        "java \"-Dpath=C:\\Program Files\\app\""
    );
}

#[test]
fn npm_configuration_assembles_script_and_arguments() {
    let configuration = parse_one(json!({
        "label": "web",
        "type": "npm",
        "package_json": "ext-platform-web/package.json",
        "script": "dev",
        "args": ["--port", "17886"]
    }));

    assert_eq!(configuration.run_type(), RunType::Npm);
    assert_eq!(configuration.command_line(), "npm run dev -- --port 17886");
    assert_eq!(
        configuration.template().cwd.as_deref(),
        Some("$ZED_WORKTREE_ROOT/ext-platform-web")
    );
}

#[test]
fn npm_configuration_supports_other_package_managers_and_before_commands() {
    let configuration = parse_one(json!({
        "label": "web",
        "type": "npm",
        "package_manager": "pnpm",
        "script": "dev",
        "before": "pnpm install",
        "shell": { "program": "sh" }
    }));

    assert_eq!(configuration.command_line(), "pnpm install && pnpm run dev");
    assert_eq!(
        configuration.template().cwd.as_deref(),
        Some("$ZED_WORKTREE_ROOT")
    );
}

#[test]
fn quotes_dotted_maven_properties_for_powershell() {
    let configuration = parse_one(json!({
        "label": "backend",
        "command": "java",
        "args": ["-Dspring-boot.run.profiles=dev", "-Xmx1g"]
    }));

    assert_eq!(
        configuration.command_line(),
        "java \"-Dspring-boot.run.profiles=dev\" -Xmx1g"
    );
}

#[test]
fn spring_boot_maven_without_a_module_lets_spring_boot_run_compile_the_root_project() {
    let configuration = parse_one(json!({
        "label": "backend",
        "type": "spring_boot",
        "profiles": "dev",
        "build_before_run": true,
        "shell": { "program": "sh" }
    }));

    assert_eq!(
        configuration.command_line(),
        "mvn \"-Dmaven.test.skip=true\" spring-boot:run \"-Dspring-boot.run.profiles=dev\""
    );
}

#[test]
fn spring_boot_maven_without_a_module_skips_the_extra_build_when_not_requested() {
    let configuration = parse_one(json!({
        "label": "backend",
        "type": "spring_boot",
        "profiles": "dev",
        "shell": { "program": "sh" }
    }));

    assert_eq!(
        configuration.command_line(),
        "mvn spring-boot:run \"-Dspring-boot.run.profiles=dev\""
    );
}

#[test]
fn spring_boot_maven_configuration_assembles_maven_command() {
    let configuration = parse_one(json!({
        "label": "backend",
        "type": "spring_boot",
        "maven_root": "ext-platform-server",
        "module": "jonter-admin",
        "profiles": "dev",
        "jvm_options": "-Xmx1g -Dfoo=bar",
        "args": ["--file.encoding=UTF-8"],
        "build_before_run": true,
        "shell": { "program": "sh" }
    }));

    assert_eq!(configuration.run_type(), RunType::SpringBoot);
    assert_eq!(
        configuration.command_line(),
        "mvn -pl jonter-admin -am -pl '!jonter-admin' -pl . \"-Dmaven.test.skip=true\" \"-Dspring-boot.repackage.skip=true\" install && mvn \"-Dmaven.test.skip=true\" -f jonter-admin/pom.xml spring-boot:run \"-Dspring-boot.run.profiles=dev\" \"-Dspring-boot.run.jvmArguments=-Xmx1g -Dfoo=bar\" \"-Dspring-boot.run.arguments=--file.encoding=UTF-8\""
    );
    assert_eq!(
        configuration.template().cwd.as_deref(),
        Some("$ZED_WORKTREE_ROOT/ext-platform-server")
    );
}

#[test]
fn spring_boot_maven_module_build_quotes_properties_and_excluded_module_for_powershell() {
    let configuration = parse_one(json!({
        "label": "backend",
        "type": "spring_boot",
        "module": "jonter-admin",
        "build_before_run": true,
        "shell": { "program": "powershell" }
    }));

    assert_eq!(
        configuration.command_line(),
        "mvn -pl jonter-admin -am -pl \"!jonter-admin\" -pl . \"-Dmaven.test.skip=true\" \"-Dspring-boot.repackage.skip=true\" install; if ($null -ne $LASTEXITCODE -and $LASTEXITCODE -ne 0) { exit $LASTEXITCODE }; mvn \"-Dmaven.test.skip=true\" -f jonter-admin/pom.xml spring-boot:run"
    );
}

#[test]
fn spring_boot_maven_module_without_build_only_runs_from_the_module_pom() {
    let configuration = parse_one(json!({
        "label": "backend",
        "type": "spring_boot",
        "module": "jonter-admin",
        "shell": { "program": "sh" }
    }));

    assert_eq!(
        configuration.command_line(),
        "mvn -f jonter-admin/pom.xml spring-boot:run"
    );
}

#[test]
fn spring_boot_maven_module_build_quotes_module_paths_with_spaces_and_bang() {
    let configuration = parse_one(json!({
        "label": "backend",
        "type": "spring_boot",
        "module": "services/my app!",
        "build_before_run": true,
        "shell": { "program": "sh" }
    }));

    assert_eq!(
        configuration.command_line(),
        "mvn -pl 'services/my app!' -am -pl '!services/my app!' -pl . \"-Dmaven.test.skip=true\" \"-Dspring-boot.repackage.skip=true\" install && mvn \"-Dmaven.test.skip=true\" -f 'services/my app!/pom.xml' spring-boot:run"
    );
}

fn spring_boot_temp_root(name: &str) -> PathBuf {
    let unique = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .expect("system clock should be after the epoch")
        .as_nanos();
    let root = std::env::temp_dir().join(format!(
        "nginiz-run-ui-{name}-{}-{unique}",
        std::process::id()
    ));
    std::fs::create_dir_all(&root).expect("temporary project root should be created");
    root
}

fn write_spring_boot_project_file(root: &Path, relative_path: &str, content: &str) {
    let path = root.join(relative_path);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).expect("parent directory should be created");
    }
    std::fs::write(path, content).expect("project file should be written");
}

fn await_next_file_timestamp() {
    // NTFS timestamps are coarse enough that consecutive writes in a test can
    // otherwise land in the same tick as the build outputs they follow.
    std::thread::sleep(Duration::from_millis(30));
}

#[test]
fn spring_boot_maven_launch_reuses_up_to_date_root_outputs() {
    let root = spring_boot_temp_root("root-fresh");
    write_spring_boot_project_file(&root, "pom.xml", "<project/>");
    write_spring_boot_project_file(&root, "src/main/java/App.java", "class App {}");
    await_next_file_timestamp();
    write_spring_boot_project_file(&root, "target/classes/App.class", "built");
    let configuration = parse_one(json!({
        "label": "backend",
        "type": "spring_boot",
        "before": "echo preparing",
        "build_before_run": true,
        "shell": { "program": "sh" }
    }));

    let fresh = configuration.template_for_launch(&root);
    assert_eq!(
        fresh.command,
        "echo preparing && mvn \"-Dmaven.test.skip=true\" \"-Dmaven.main.skip=true\" spring-boot:run"
    );

    await_next_file_timestamp();
    write_spring_boot_project_file(&root, "src/main/java/App.java", "class App { int value; }");
    let stale = configuration.template_for_launch(&root);
    assert_eq!(
        stale.command,
        "echo preparing && mvn \"-Dmaven.test.skip=true\" spring-boot:run"
    );

    await_next_file_timestamp();
    write_spring_boot_project_file(&root, "target/classes/App.class", "rebuilt");
    await_next_file_timestamp();
    std::fs::remove_file(root.join("src/main/java/App.java"))
        .expect("source file should be removable");
    let deleted_source = configuration.template_for_launch(&root);
    assert_eq!(
        deleted_source.command,
        "echo preparing && mvn \"-Dmaven.test.skip=true\" spring-boot:run"
    );
    std::fs::remove_dir_all(&root).expect("temporary project should be removed");
}

#[test]
fn spring_boot_maven_module_launch_skips_only_fresh_build_stages() {
    let root = spring_boot_temp_root("module-fresh");
    write_spring_boot_project_file(&root, "server/pom.xml", "<project/>");
    write_spring_boot_project_file(
        &root,
        "server/parent/pom.xml",
        "<project><packaging>pom</packaging></project>",
    );
    write_spring_boot_project_file(&root, "server/lib/pom.xml", "<project/>");
    write_spring_boot_project_file(&root, "server/lib/src/main/java/Lib.java", "class Lib {}");
    write_spring_boot_project_file(&root, "server/app/pom.xml", "<project/>");
    write_spring_boot_project_file(&root, "server/app/src/main/java/App.java", "class App {}");
    await_next_file_timestamp();
    write_spring_boot_project_file(&root, "server/lib/target/lib.jar", "installed");
    write_spring_boot_project_file(&root, "server/app/target/classes/App.class", "built");
    let configuration = parse_one(json!({
        "label": "backend",
        "type": "spring_boot",
        "maven_root": "server",
        "module": "app",
        "build_before_run": true,
        "shell": { "program": "sh" }
    }));

    let fresh = configuration.template_for_launch(&root);
    assert_eq!(
        fresh.command,
        "mvn \"-Dmaven.test.skip=true\" \"-Dmaven.main.skip=true\" -f app/pom.xml spring-boot:run"
    );

    await_next_file_timestamp();
    write_spring_boot_project_file(
        &root,
        "server/app/src/main/java/App.java",
        "class App { int value; }",
    );
    let app_stale = configuration.template_for_launch(&root);
    assert_eq!(
        app_stale.command,
        "mvn \"-Dmaven.test.skip=true\" -f app/pom.xml spring-boot:run"
    );

    await_next_file_timestamp();
    write_spring_boot_project_file(&root, "server/app/target/classes/App.class", "rebuilt");
    await_next_file_timestamp();
    write_spring_boot_project_file(
        &root,
        "server/lib/src/main/java/Lib.java",
        "class Lib { int value; }",
    );
    let upstream_stale = configuration.template_for_launch(&root);
    assert_eq!(
        upstream_stale.command,
        "mvn -pl app -am -pl '!app' -pl . \"-Dmaven.test.skip=true\" \"-Dspring-boot.repackage.skip=true\" install && mvn \"-Dmaven.test.skip=true\" -f app/pom.xml spring-boot:run"
    );
    std::fs::remove_dir_all(&root).expect("temporary project should be removed");
}

#[test]
fn spring_boot_jar_launch_reuses_up_to_date_jar_and_rebuilds_after_source_change() {
    let root = spring_boot_temp_root("jar-fresh");
    write_spring_boot_project_file(&root, "pom.xml", "<project/>");
    write_spring_boot_project_file(&root, "src/main/java/App.java", "class App {}");
    await_next_file_timestamp();
    write_spring_boot_project_file(&root, "target/app.jar", "packaged");
    let configuration = parse_one(json!({
        "label": "backend",
        "type": "spring_boot",
        "launch_mode": "jar",
        "jar_path": "target/app.jar",
        "build_before_run": true,
        "shell": { "program": "sh" }
    }));

    let fresh = configuration.template_for_launch(&root);
    assert_eq!(
        fresh.command,
        "java -jar \"$ZED_WORKTREE_ROOT/target/app.jar\""
    );

    await_next_file_timestamp();
    write_spring_boot_project_file(&root, "src/main/java/App.java", "class App { int value; }");
    let stale = configuration.template_for_launch(&root);
    assert_eq!(
        stale.command,
        "mvn \"-Dmaven.test.skip=true\" package && java -jar \"$ZED_WORKTREE_ROOT/target/app.jar\""
    );
    std::fs::remove_dir_all(&root).expect("temporary project should be removed");
}

#[test]
fn spring_boot_jar_configuration_builds_then_runs() {
    let configuration = parse_one(json!({
        "label": "backend",
        "type": "spring_boot",
        "launch_mode": "jar",
        "module": "jonter-admin",
        "jar_path": "ext-platform-server/jonter-admin/target/ext-platform.jar",
        "profiles": "dev",
        "build_before_run": true,
        "shell": { "program": "sh" }
    }));

    assert_eq!(
        configuration.command_line(),
        "mvn -pl jonter-admin -am \"-Dmaven.test.skip=true\" package && java -jar \"$ZED_WORKTREE_ROOT/ext-platform-server/jonter-admin/target/ext-platform.jar\" --spring.profiles.active=dev"
    );
}

#[test]
fn spring_boot_jar_path_is_relative_to_worktree_root_when_maven_root_is_set() {
    let configuration = parse_one(json!({
        "label": "backend",
        "type": "spring_boot",
        "launch_mode": "jar",
        "maven_root": "ext-platform-server",
        "module": "jonter-admin",
        "jar_path": "ext-platform-server/jonter-admin/target/app.jar",
        "build_before_run": true,
        "shell": { "program": "sh" }
    }));

    assert_eq!(
        configuration.template().cwd.as_deref(),
        Some("$ZED_WORKTREE_ROOT/ext-platform-server")
    );
    assert_eq!(
        configuration.command_line(),
        "mvn -pl jonter-admin -am \"-Dmaven.test.skip=true\" package && java -jar \"$ZED_WORKTREE_ROOT/ext-platform-server/jonter-admin/target/app.jar\""
    );
}

#[test]
fn spring_boot_jar_path_keeps_absolute_paths_unchanged() {
    let configuration = parse_one(json!({
        "label": "backend",
        "type": "spring_boot",
        "launch_mode": "jar",
        "maven_root": "ext-platform-server",
        "jar_path": "/opt/apps/ext-platform.jar"
    }));

    assert_eq!(
        configuration.command_line(),
        "java -jar /opt/apps/ext-platform.jar"
    );
}

#[test]
fn before_commands_use_sequential_checks_for_windows_powershell() {
    let configuration = parse_one(json!({
        "label": "web",
        "type": "npm",
        "package_manager": "pnpm",
        "script": "dev",
        "before": "pnpm install",
        "shell": { "program": "powershell" }
    }));

    assert_eq!(
        configuration.command_line(),
        "pnpm install; if ($null -ne $LASTEXITCODE -and $LASTEXITCODE -ne 0) { exit $LASTEXITCODE }; pnpm run dev"
    );
}

#[test]
fn sequential_commands_follow_each_shell_syntax() {
    let parse_with_shell = |program: &str| {
        parse_one(json!({
            "label": "web",
            "type": "npm",
            "package_manager": "pnpm",
            "script": "dev",
            "before": "pnpm install",
            "shell": { "program": program }
        }))
        .command_line()
    };

    assert_eq!(parse_with_shell("pwsh"), "pnpm install && pnpm run dev");
    assert_eq!(parse_with_shell("cmd"), "pnpm install && pnpm run dev");
    assert_eq!(parse_with_shell("sh"), "pnpm install && pnpm run dev");
    assert_eq!(parse_with_shell("nu"), "pnpm install ; pnpm run dev");
}

#[test]
fn resolved_commands_keep_shell_checks_and_worktree_jar_root() {
    let mut task_variables = TaskVariables::default();
    task_variables.insert(
        VariableName::WorktreeRoot,
        "/worktrees/sample".to_string(),
    );
    let context = TaskContext {
        cwd: Some(std::path::PathBuf::from("/worktrees/sample")),
        task_variables,
        project_env: Default::default(),
    };
    let configuration = parse_one(json!({
        "label": "backend",
        "type": "spring_boot",
        "launch_mode": "jar",
        "maven_root": "ext-platform-server",
        "module": "jonter-admin",
        "jar_path": "ext-platform-server/jonter-admin/target/app.jar",
        "build_before_run": true,
        "shell": { "program": "powershell" }
    }));
    let resolved = configuration
        .template()
        .resolve_task("run", &context)
        .expect("the run configuration should resolve");
    assert_eq!(
        resolved.resolved.command.as_deref(),
        Some(
            "mvn -pl jonter-admin -am \"-Dmaven.test.skip=true\" package; if ($null -ne $LASTEXITCODE -and $LASTEXITCODE -ne 0) { exit $LASTEXITCODE }; java -jar \"/worktrees/sample/ext-platform-server/jonter-admin/target/app.jar\""
        )
    );
    assert_eq!(
        resolved.resolved.cwd.as_deref(),
        Some(std::path::Path::new("/worktrees/sample/ext-platform-server"))
    );
}

fn command_with_prerequisite(shell_program: &str, before: &str, command: &str) -> String {
    parse_one(json!({
        "label": "probe",
        "before": before,
        "command": command,
        "shell": { "program": shell_program }
    }))
    .command_line()
}

#[cfg(windows)]
#[test]
fn windows_powershell_prerequisites_run_in_order_and_short_circuit() {
    use std::process::Command;

    let success = command_with_prerequisite(
        "powershell",
        "cmd /c echo before",
        "cmd /c echo main",
    );
    let output = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", &success])
        .output()
        .expect("Windows PowerShell should start");
    assert!(
        output.status.success(),
        "successful command exited with {:?}: {}",
        output.status.code(),
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    let before_index = stdout
        .find("before")
        .unwrap_or_else(|| panic!("before step should run, got: {stdout:?}"));
    let main_index = stdout
        .find("main")
        .unwrap_or_else(|| panic!("main command should run, got: {stdout:?}"));
    assert!(before_index < main_index, "stdout was: {stdout:?}");

    let failure = command_with_prerequisite("powershell", "cmd /c exit 7", "cmd /c echo skipped");
    let output = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", &failure])
        .output()
        .expect("Windows PowerShell should start");
    assert_eq!(output.status.code(), Some(7));
    assert!(
        !String::from_utf8_lossy(&output.stdout).contains("skipped"),
        "a failed prerequisite should stop the chain"
    );

    // Cmdlets do not set `$LASTEXITCODE`; they must still allow the launch.
    let cmdlet = command_with_prerequisite("powershell", "Write-Output before", "Write-Output main");
    let output = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", &cmdlet])
        .output()
        .expect("Windows PowerShell should start");
    assert!(
        output.status.success(),
        "cmdlet steps exited with {:?}: {}",
        output.status.code(),
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("before"), "stdout was: {stdout:?}");
    assert!(stdout.contains("main"), "stdout was: {stdout:?}");
}

#[cfg(windows)]
#[test]
fn windows_cmd_and_pwsh_prerequisites_run_in_order_and_short_circuit() {
    use std::process::Command;

    let success = command_with_prerequisite("cmd", "echo before", "echo main");
    let output = Command::new("cmd.exe")
        .args(["/S", "/C", &success])
        .output()
        .expect("cmd should start");
    assert!(
        output.status.success(),
        "cmd exited with {:?}: {}",
        output.status.code(),
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    let before_index = stdout
        .find("before")
        .unwrap_or_else(|| panic!("before step should run, got: {stdout:?}"));
    let main_index = stdout
        .find("main")
        .unwrap_or_else(|| panic!("main command should run, got: {stdout:?}"));
    assert!(before_index < main_index, "stdout was: {stdout:?}");

    let failure = command_with_prerequisite("cmd", "cmd /c exit 7", "echo skipped");
    let output = Command::new("cmd.exe")
        .args(["/S", "/C", &failure])
        .output()
        .expect("cmd should start");
    assert_eq!(output.status.code(), Some(7));
    assert!(
        !String::from_utf8_lossy(&output.stdout).contains("skipped"),
        "a failed cmd prerequisite should stop the chain"
    );

    let pwsh_available = Command::new("pwsh")
        .args(["-NoProfile", "-NonInteractive", "-Command", "$PSVersionTable.PSVersion.Major"])
        .output()
        .is_ok_and(|output| output.status.success());
    if !pwsh_available {
        return;
    }
    let success = command_with_prerequisite("pwsh", "cmd /c echo before", "cmd /c echo main");
    let output = Command::new("pwsh")
        .args(["-NoProfile", "-NonInteractive", "-Command", &success])
        .output()
        .expect("pwsh should start");
    assert!(
        output.status.success(),
        "pwsh exited with {:?}: {}",
        output.status.code(),
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    let before_index = stdout
        .find("before")
        .unwrap_or_else(|| panic!("before step should run, got: {stdout:?}"));
    let main_index = stdout
        .find("main")
        .unwrap_or_else(|| panic!("main command should run, got: {stdout:?}"));
    assert!(before_index < main_index, "stdout was: {stdout:?}");

    let failure = command_with_prerequisite("pwsh", "cmd /c exit 7", "cmd /c echo skipped");
    let output = Command::new("pwsh")
        .args(["-NoProfile", "-NonInteractive", "-Command", &failure])
        .output()
        .expect("pwsh should start");
    assert!(!output.status.success());
    assert!(
        !String::from_utf8_lossy(&output.stdout).contains("skipped"),
        "a failed pwsh prerequisite should stop the chain"
    );
}

#[cfg(not(windows))]
#[test]
fn posix_shell_prerequisites_run_in_order_and_short_circuit() {
    use std::process::Command;

    let success = command_with_prerequisite("sh", "echo before", "echo main");
    let output = Command::new("sh")
        .args(["-c", &success])
        .output()
        .expect("sh should start");
    assert!(
        output.status.success(),
        "sh exited with {:?}: {}",
        output.status.code(),
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    let before_index = stdout
        .find("before")
        .unwrap_or_else(|| panic!("before step should run, got: {stdout:?}"));
    let main_index = stdout
        .find("main")
        .unwrap_or_else(|| panic!("main command should run, got: {stdout:?}"));
    assert!(before_index < main_index, "stdout was: {stdout:?}");

    let failure = command_with_prerequisite("sh", "exit 7", "echo skipped");
    let output = Command::new("sh")
        .args(["-c", &failure])
        .output()
        .expect("sh should start");
    assert_eq!(output.status.code(), Some(7));
    assert!(
        !String::from_utf8_lossy(&output.stdout).contains("skipped"),
        "a failed sh prerequisite should stop the chain"
    );
}

#[test]
fn spring_boot_jar_without_a_path_is_skipped() {
    let parsed = parse_run_configurations(
        "[{\"label\":\"backend\",\"type\":\"spring_boot\",\"launch_mode\":\"jar\"}]",
    );
    assert!(parsed.configurations.is_empty());
    assert!(parsed.warning.is_some());
}

#[test]
fn unknown_type_is_skipped_with_warning() {
    let parsed = parse_run_configurations("[{\"label\":\"x\",\"type\":\"docker\"}]");
    assert!(parsed.configurations.is_empty());
    assert!(parsed.warning.is_some());
}

#[test]
fn npm_configuration_requires_a_script() {
    let parsed = parse_run_configurations("[{\"label\":\"web\",\"type\":\"npm\"}]");
    assert!(parsed.configurations.is_empty());
    assert!(parsed.warning.is_some());
}

#[test]
fn environment_is_carried_into_the_template() {
    let configuration = parse_one(json!({
        "label": "web",
        "type": "npm",
        "script": "dev",
        "env": { "NODE_ENV": "development" }
    }));

    assert_eq!(
        configuration
            .template()
            .env
            .get("NODE_ENV")
            .map(String::as_str),
        Some("development")
    );
}

fn init_test(cx: &mut TestAppContext) -> Arc<AppState> {
    cx.update(|cx| {
        let state = AppState::test(cx);
        crate::init(cx);
        tasks_ui::init(cx);
        editor::init(cx);
        TaskStore::init(None);
        state
    })
}

#[gpui::test]
async fn run_log_view_keeps_editor_scrollbar_width(cx: &mut TestAppContext) {
    init_test(cx);
    let style = cx.update(|cx| RunLogView::editor_style_for_test(cx));
    assert_eq!(
        style.scrollbar_width,
        ui::EDITOR_SCROLLBAR_WIDTH,
        "the run console must give its editor the standard scrollbar lane so vertical and horizontal scrollbars can be laid out"
    );
}

#[gpui::test]
async fn run_log_idle_redraw_does_not_rescan_terminal_history(cx: &mut TestAppContext) {
    init_test(cx);

    let mut terminal_for_test = None;
    let (log_view, cx) = cx.add_window_view(|window, cx| {
        let terminal = cx.new(|cx| {
            TerminalBuilder::new_display_only(
                CursorShape::default(),
                AlternateScroll::On,
                Some(1_000),
                0,
                cx.background_executor(),
                PathStyle::local(),
            )
            .subscribe(cx)
        });
        terminal.update(cx, |terminal, cx| {
            let output = (0..160)
                .map(|index| format!("idle-line-{index:03} filler filler filler\r\n"))
                .collect::<String>();
            terminal.write_output(output.as_bytes(), cx);
        });
        terminal_for_test = Some(terminal.clone());
        RunLogView::new(terminal, true, window, cx)
    });
    cx.run_until_parked();

    let initial_scans = log_view.read_with(cx, |log_view, _| log_view.full_history_scan_count());
    assert!(initial_scans > 0, "initial render must extract terminal output");

    let editor = log_view.read_with(cx, |log_view, _| log_view.editor().clone());
    editor.update_in(cx, |editor, window, cx| {
        let _was_scrolled = editor.set_scroll_position(point(0., 40.), window, cx);
    });
    cx.run_until_parked();
    log_view.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    assert_eq!(
        log_view.read_with(cx, |log_view, _| log_view.full_history_scan_count()),
        initial_scans,
        "scroll and an idle redraw must reuse the extracted log"
    );

    for bounds in [
        size(px(900.), px(600.)),
        size(px(1_000.), px(600.)),
        size(px(1_000.), px(700.)),
    ] {
        cx.simulate_resize(bounds);
        cx.run_until_parked();
        assert_eq!(
            log_view.read_with(cx, |log_view, _| log_view.full_history_scan_count()),
            initial_scans,
            "panel width and height changes must not rescan unchanged terminal history"
        );
    }

    assert!(
        log_view
            .read_with(cx, |log_view, cx| log_view.editor().read(cx).text(cx))
            .contains("idle-line-159"),
        "skipping idle extraction must preserve the final line"
    );

    let terminal = terminal_for_test.expect("test terminal should be available");
    terminal.update(cx, |terminal, cx| {
        terminal.write_output(b"new-line-after-idle\r\n", cx);
    });
    cx.run_until_parked();
    assert!(
        log_view
            .read_with(cx, |log_view, cx| log_view.editor().read(cx).text(cx))
            .contains("new-line-after-idle"),
        "terminal output events must refresh the cached editor text"
    );
    assert_eq!(
        log_view.read_with(cx, |log_view, _| log_view.full_history_scan_count()),
        initial_scans + 1,
        "one output event must cause one history extraction"
    );
}

#[gpui::test]
async fn run_log_streaming_updates_extract_only_changed_rows(cx: &mut TestAppContext) {
    init_test(cx);

    let history_limit = 48;
    let mut terminal_for_test = None;
    let (log_view, cx) = cx.add_window_view(|window, cx| {
        let terminal = cx.new(|cx| {
            TerminalBuilder::new_display_only(
                CursorShape::default(),
                AlternateScroll::On,
                Some(history_limit),
                0,
                cx.background_executor(),
                PathStyle::local(),
            )
            .subscribe(cx)
        });
        terminal.update(cx, |terminal, cx| {
            let seed = (0..30)
                .map(|index| format!("seed-line-{index:03} {}\r\n", "s".repeat(40)))
                .collect::<String>();
            terminal.write_output(seed.as_bytes(), cx);
        });
        terminal_for_test = Some(terminal.clone());
        RunLogView::new(terminal, true, window, cx)
    });
    cx.run_until_parked();

    let screen_lines = terminal_for_test
        .as_ref()
        .expect("terminal exists")
        .read_with(cx, |terminal, _| terminal.viewport_lines());
    let row_budget = screen_lines * 2 + 16;
    let mut previous_extracted =
        log_view.read_with(cx, |log_view, _| log_view.extracted_row_count());
    assert!(previous_extracted > 0);

    let terminal = terminal_for_test.expect("terminal exists");
    let mut largest_update = 0;
    for index in 0..120 {
        let line = format!(
            "\x1b[31mstream-line-{index:03}\x1b[0m {}\r\n",
            "x".repeat(30)
        );
        terminal.update(cx, |terminal, cx| {
            terminal.write_output(line.as_bytes(), cx);
        });
        cx.run_until_parked();
        let extracted = log_view.read_with(cx, |log_view, _| log_view.extracted_row_count());
        largest_update = largest_update.max(extracted.saturating_sub(previous_extracted));
        previous_extracted = extracted;
    }
    assert!(
        largest_update <= row_budget,
        "each streaming update should only extract changed rows (largest {largest_update}, budget {row_budget})"
    );

    let text = log_view
        .read_with(cx, |log_view, cx| log_view.editor().read(cx).text(cx));
    assert!(text.contains("stream-line-119"));
    assert!(!text.contains("seed-line-000"));
    assert!(text.lines().count() <= history_limit + screen_lines + 2);

    terminal.update(cx, |terminal, cx| {
        terminal.write_output(b"tail-draft", cx);
    });
    cx.run_until_parked();
    terminal.update(cx, |terminal, cx| {
        terminal.write_output(b"\rtail-done\r\n", cx);
    });
    cx.run_until_parked();
    let text = log_view
        .read_with(cx, |log_view, cx| log_view.editor().read(cx).text(cx));
    assert!(text.contains("tail-done"));
    assert!(!text.contains("tail-draft"));

    let columns = terminal.read_with(cx, |terminal, _| {
        terminal.last_content().terminal_bounds.num_columns()
    });
    let wrapped_line = "w".repeat(columns * 2 + 3);
    let wide_line = format!("{}界", "a".repeat(columns - 1));
    terminal.update(cx, |terminal, cx| {
        terminal.write_output(
            format!("\r\n{wide_line}\r\n{wrapped_line}\r\n").as_bytes(),
            cx,
        );
    });
    cx.run_until_parked();
    let text = log_view
        .read_with(cx, |log_view, cx| log_view.editor().read(cx).text(cx));
    assert!(text.lines().any(|line| line == wrapped_line));
    assert!(text.lines().any(|line| line == wide_line));
    log_view.read_with(cx, |log_view, cx| {
        assert!(log_view.editor().read(cx).read_only(cx));
    });

    log_view.update_in(cx, |log_view, window, cx| {
        log_view.clear(window, cx);
    });
    cx.run_until_parked();
    assert_eq!(
        log_view.read_with(cx, |log_view, cx| log_view.editor().read(cx).text(cx)),
        "",
        "clearing must remove all retained log text"
    );
    terminal.update(cx, |terminal, cx| {
        terminal.write_output(b"after-clear\r\n", cx);
    });
    cx.run_until_parked();
    let text = log_view
        .read_with(cx, |log_view, cx| log_view.editor().read(cx).text(cx));
    assert!(text.contains("after-clear"));
    assert!(!text.contains("stream-line-119"));
}

#[gpui::test]
async fn run_log_streaming_reuses_highlight_layers_and_prunes_stale_ranges(
    cx: &mut TestAppContext,
) {
    init_test(cx);

    let history_limit = 16;
    let mut terminal_for_test = None;
    let (log_view, cx) = cx.add_window_view(|window, cx| {
        let terminal = cx.new(|cx| {
            TerminalBuilder::new_display_only(
                CursorShape::default(),
                AlternateScroll::On,
                Some(history_limit),
                0,
                cx.background_executor(),
                PathStyle::local(),
            )
            .subscribe(cx)
        });
        terminal.update(cx, |terminal, cx| {
            terminal.write_output(b"\x1b[31mred-alert\x1b[0m\r\n", cx);
        });
        terminal_for_test = Some(terminal.clone());
        RunLogView::new(terminal, true, window, cx)
    });
    cx.run_until_parked();

    let (keys, live_ranges, red_color) = log_view.read_with(cx, |log_view, cx| {
        let style = log_view
            .editor()
            .read(cx)
            .text_highlights(HighlightKey::ConsoleAnsiHighlight(0), cx)
            .map(|(style, ranges)| (style.color, ranges.len()));
        (
            log_view.highlight_key_count(),
            log_view.highlight_count(),
            style,
        )
    });
    assert_eq!(keys, 1, "red spans should share one highlight layer");
    assert_eq!(live_ranges, 1);
    assert!(red_color.is_some_and(|(color, len)| color.is_some() && len == 1));

    let terminal = terminal_for_test.expect("terminal exists");
    let screen_lines = terminal.read_with(cx, |terminal, _| terminal.viewport_lines());
    let target_spans = 3000 + 4 * (history_limit + screen_lines + 2);
    let mut emitted_spans = 0;
    let mut batch = 0;
    while emitted_spans < target_spans {
        let mut output = String::new();
        for line in 0..10 {
            let index = batch * 10 + line;
            output.push_str(&format!(
                "\x1b[31mred-stream-{index:04}\x1b[0m {}\r\n",
                "x".repeat(20)
            ));
        }
        terminal.update(cx, |terminal, cx| {
            terminal.write_output(output.as_bytes(), cx);
        });
        cx.run_until_parked();
        emitted_spans += 10;
        batch += 1;
    }
    terminal.update(cx, |terminal, cx| {
        terminal.write_output(b"\x1b[32;44mgreen-on-blue\x1b[0m\r\n", cx);
    });
    cx.run_until_parked();

    let (keys, live_ranges, styled_ranges_in_editor, has_background) =
        log_view.read_with(cx, |log_view, cx| {
            let editor = log_view.editor().read(cx);
            let styled_ranges = (0..log_view.highlight_key_count())
                .filter_map(|index| {
                    editor
                        .text_highlights(HighlightKey::ConsoleAnsiHighlight(index), cx)
                        .map(|(_, ranges)| ranges.len())
                })
                .sum::<usize>();
            let has_background = (0..log_view.highlight_key_count()).any(|index| {
                editor
                    .text_highlights(HighlightKey::ConsoleAnsiHighlight(index), cx)
                    .is_some_and(|(style, _)| style.background_color.is_some())
            });
            (
                log_view.highlight_key_count(),
                log_view.highlight_count(),
                styled_ranges,
                has_background,
            )
    });
    assert!(
        (2..=4).contains(&keys),
        "distinct ANSI styles should reuse bounded history/tail highlight layers (got {keys})"
    );
    assert!(
        live_ranges > 0 && live_ranges <= history_limit + screen_lines + 2,
        "live highlight ranges should track only retained lines (got {live_ranges})"
    );
    assert!(
        styled_ranges_in_editor < emitted_spans,
        "stale collapsed highlight anchors must be pruned (got {styled_ranges_in_editor} after {emitted_spans} emitted spans)"
    );
    assert!(
        styled_ranges_in_editor <= live_ranges * 2 + 1300,
        "pruning must keep retained highlight ranges near the live bound (live {live_ranges}, stored {styled_ranges_in_editor})"
    );
    assert!(
        has_background,
        "ANSI background colors must be carried by the grouped text highlight"
    );
}

/// Runs a configuration the way the run window does and expects the terminal
/// to be spawned. The configuration command is a bare program name plus
/// arguments, exactly like `mvn ...` in `.zed/run.json`: the run service has to
/// hand a shell-wrapped spawn to the terminal, not the whole line.
#[gpui::test]
async fn run_configuration_starts_through_the_shell(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    init_test(cx);

    let fs = FakeFs::new(cx.executor());
    let worktree_root = path!("/worktrees/sample");
    let run_json = serde_json::to_string(&json!([{
        "label": "probe",
        "command": "zed-run-config-probe",
        "args": ["--version"],
        "cwd": std::env::temp_dir().to_string_lossy(),
    }]))
    .expect("run.json should serialize");
    fs.insert_tree(
        &worktree_root,
        json!({
            ".zed": {
                "run.json": run_json,
            },
        }),
    )
    .await;

    let project = Project::test(fs, [worktree_root.as_ref()], cx).await;
    let (multi_workspace, cx) =
        cx.add_window_view(|window, cx| MultiWorkspace::test_new(project, window, cx));
    let workspace = multi_workspace.read_with(cx, |multi_workspace, _| {
        multi_workspace.workspace().clone()
    });
    let service = workspace
        .read_with(cx, |workspace, cx| crate::service_for(workspace, cx))
        .expect("run service is registered when the workspace is created");

    let mut loaded = false;
    for _ in 0..250 {
        cx.run_until_parked();
        if service.read_with(cx, |service, _| service.configurations().len()) == 1 {
            loaded = true;
            break;
        }
        cx.background_executor
            .timer(Duration::from_millis(20))
            .await;
    }
    assert!(
        loaded,
        "run configuration should load from .zed/run.json, warning: {:?}",
        service.read_with(cx, |service, _| service.configurations_warning().cloned())
    );

    service.update_in(cx, |service, window, cx| {
        service.run_configuration(SharedString::from("probe"), window, cx)
    });

    let mut started = false;
    for _ in 0..250 {
        cx.run_until_parked();
        if service.read_with(cx, |service, _| {
            service.configurations_warning().is_some() || !service.instances().is_empty()
        }) {
            started = true;
            break;
        }
        cx.background_executor
            .timer(Duration::from_millis(20))
            .await;
    }
    assert!(started, "run configuration start should finish");

    let (warning, error) = service.read_with(cx, |service, _| {
        (
            service.configurations_warning().cloned(),
            service.configurations_error().cloned(),
        )
    });
    assert!(
        warning.is_none(),
        "run configuration failed to start: {warning:?}"
    );
    assert!(
        error.is_none(),
        "run configuration could not be resolved: {error:?}"
    );
    assert_eq!(
        service.read_with(cx, |service, _| service.instances().len()),
        1,
        "a started configuration should create one run instance"
    );
}

#[test]
fn copy_names_strip_previous_suffixes_and_stay_unique() {
    assert_eq!(strip_copy_suffix("alpha (2)"), "alpha");
    assert_eq!(strip_copy_suffix("alpha"), "alpha");
    assert_eq!(strip_copy_suffix("alpha (x)"), "alpha (x)");
    assert_eq!(strip_copy_suffix(" (2)"), " (2)");

    let existing = ["alpha", "alpha (2)"];
    assert_eq!(
        unique_copy_label("alpha", existing.iter().copied()),
        "alpha (3)"
    );
    assert_eq!(
        unique_copy_label("beta", existing.iter().copied()),
        "beta (2)"
    );
}

#[test]
fn entries_group_by_type_in_file_order() {
    let kinds = [
        RunType::SpringBoot,
        RunType::Command,
        RunType::Npm,
        RunType::Command,
    ];
    assert_eq!(
        grouped_entry_indices(kinds.into_iter()),
        vec![
            (RunType::Command, vec![1, 3]),
            (RunType::Npm, vec![2]),
            (RunType::SpringBoot, vec![0]),
        ]
    );
}

#[test]
fn delete_selection_follows_grouped_visual_order() {
    use RunType::{Command, Npm};

    // Grouped display is Command A / npm B / npm C even though the file order is
    // npm B, Command A, npm C; deleting A should select the next visible entry B.
    assert_eq!(next_selection_after_delete(&[Npm, Command, Npm], 1), 0);
    assert_eq!(next_selection_after_delete(&[Command, Npm, Npm], 2), 1);
    assert_eq!(next_selection_after_delete(&[Command], 0), 0);
}

#[gpui::test]
async fn run_config_form_ignores_outside_click_and_closes_on_cancel(
    cx: &mut TestAppContext,
) {
    cx.executor().allow_parking();
    init_test(cx);

    let fs = FakeFs::new(cx.executor());
    let worktree_root = path!("/worktrees/sample");
    let run_json = serde_json::to_string(&json!([
        { "label": "alpha", "command": "echo", "args": ["hi"] }
    ]))
    .expect("run.json should serialize");
    fs.insert_tree(
        &worktree_root,
        json!({
            ".zed": {
                "run.json": run_json,
            },
        }),
    )
    .await;

    let project = Project::test(fs.clone(), [worktree_root.as_ref()], cx).await;
    let (multi_workspace, cx) =
        cx.add_window_view(|window, cx| MultiWorkspace::test_new(project, window, cx));
    let workspace = multi_workspace.read_with(cx, |multi_workspace, _| {
        multi_workspace.workspace().clone()
    });
    let service = workspace
        .read_with(cx, |workspace, cx| crate::service_for(workspace, cx))
        .expect("run service is registered");
    workspace.update_in(cx, |workspace, window, cx| {
        RunConfigForm::show(workspace, service, None, window, cx);
    });

    let mut opened = false;
    for _ in 0..100 {
        cx.run_until_parked();
        if workspace.read_with(cx, |workspace, cx| {
            workspace.active_modal::<RunConfigForm>(cx).is_some()
        }) {
            opened = true;
            break;
        }
        cx.background_executor
            .timer(Duration::from_millis(20))
            .await;
    }
    assert!(opened, "the run config dialog should open");

    cx.simulate_click(point(px(10.), px(5.)), Modifiers::none());
    cx.run_until_parked();
    assert!(
        workspace.read_with(cx, |workspace, cx| workspace
            .active_modal::<RunConfigForm>(cx)
            .is_some()),
        "the dialog should stay open after an outside click"
    );

    workspace.update_in(cx, |_workspace, window, cx| {
        window.dispatch_action(Box::new(menu::Cancel), cx);
    });
    cx.run_until_parked();
    assert!(
        workspace.read_with(cx, |workspace, cx| workspace
            .active_modal::<RunConfigForm>(cx)
            .is_none()),
        "Escape should close the dialog"
    );
}

#[gpui::test]
async fn run_config_form_applies_without_closing_and_confirm_closes(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    init_test(cx);

    let fs = FakeFs::new(cx.executor());
    let worktree_root = path!("/worktrees/sample");
    let run_json = serde_json::to_string(&json!([
        { "label": "alpha", "command": "echo", "args": ["hi"] }
    ]))
    .expect("run.json should serialize");
    fs.insert_tree(
        &worktree_root,
        json!({
            ".zed": {
                "run.json": run_json,
            },
        }),
    )
    .await;

    let project = Project::test(fs.clone(), [worktree_root.as_ref()], cx).await;
    let (multi_workspace, cx) =
        cx.add_window_view(|window, cx| MultiWorkspace::test_new(project, window, cx));
    let workspace = multi_workspace.read_with(cx, |multi_workspace, _| {
        multi_workspace.workspace().clone()
    });
    let service = workspace
        .read_with(cx, |workspace, cx| crate::service_for(workspace, cx))
        .expect("run service is registered");
    workspace.update_in(cx, |workspace, window, cx| {
        RunConfigForm::show(workspace, service, None, window, cx);
    });
    cx.run_until_parked();
    for _ in 0..100 {
        if workspace.read_with(cx, |workspace, cx| {
            workspace.active_modal::<RunConfigForm>(cx).is_some()
        }) {
            break;
        }
        cx.run_until_parked();
        cx.background_executor
            .timer(Duration::from_millis(20))
            .await;
    }

    let form = workspace
        .read_with(cx, |workspace, cx| workspace.active_modal::<RunConfigForm>(cx))
        .expect("the dialog should be open");
    assert!(!form.read_with(cx, |form, cx| form.has_unsaved_changes(cx)));
    form.update_in(cx, |form, window, cx| {
        form.duplicate_selected(window, cx);
    });
    assert!(
        form.read_with(cx, |form, cx| form.has_unsaved_changes(cx)),
        "duplicating a configuration should mark the form as changed"
    );

    form.update_in(cx, |form, window, cx| form.apply(window, cx));
    cx.run_until_parked();
    assert!(
        !form.read_with(cx, |form, cx| form.has_unsaved_changes(cx)),
        "apply should clear the changed marker"
    );
    assert!(
        workspace.read_with(cx, |workspace, cx| workspace
            .active_modal::<RunConfigForm>(cx)
            .is_some()),
        "apply should keep the dialog open"
    );
    let content = fs
        .read_file_sync("/worktrees/sample/.zed/run.json")
        .expect("apply should write the run config file");
    let values: Vec<serde_json::Value> =
        serde_json::from_slice(&content).expect("the written file should be valid JSON");
    assert_eq!(values.len(), 2);
    assert_eq!(values[1]["label"], "alpha (2)");

    form.update_in(cx, |form, window, cx| form.confirm(window, cx));
    cx.run_until_parked();
    assert!(
        workspace.read_with(cx, |workspace, cx| workspace
            .active_modal::<RunConfigForm>(cx)
            .is_none()),
        "confirm should close the dialog"
    );
}

#[gpui::test]
async fn run_config_form_cancel_discards_changes(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    init_test(cx);

    let fs = FakeFs::new(cx.executor());
    let worktree_root = path!("/worktrees/sample");
    let run_json = serde_json::to_string(&json!([
        { "label": "alpha", "command": "echo" }
    ]))
    .expect("run.json should serialize");
    fs.insert_tree(
        &worktree_root,
        json!({
            ".zed": {
                "run.json": run_json,
            },
        }),
    )
    .await;

    let project = Project::test(fs.clone(), [worktree_root.as_ref()], cx).await;
    let (multi_workspace, cx) =
        cx.add_window_view(|window, cx| MultiWorkspace::test_new(project, window, cx));
    let workspace = multi_workspace.read_with(cx, |multi_workspace, _| {
        multi_workspace.workspace().clone()
    });
    let service = workspace
        .read_with(cx, |workspace, cx| crate::service_for(workspace, cx))
        .expect("run service is registered");
    workspace.update_in(cx, |workspace, window, cx| {
        RunConfigForm::show(workspace, service, None, window, cx);
    });
    cx.run_until_parked();
    for _ in 0..100 {
        if workspace.read_with(cx, |workspace, cx| {
            workspace.active_modal::<RunConfigForm>(cx).is_some()
        }) {
            break;
        }
        cx.run_until_parked();
        cx.background_executor
            .timer(Duration::from_millis(20))
            .await;
    }

    let form = workspace
        .read_with(cx, |workspace, cx| workspace.active_modal::<RunConfigForm>(cx))
        .expect("the dialog should be open");
    form.update_in(cx, |form, window, cx| {
        form.duplicate_selected(window, cx);
    });
    form.update(cx, |form, cx| form.dismiss(cx));
    cx.run_until_parked();
    assert!(
        workspace.read_with(cx, |workspace, cx| workspace
            .active_modal::<RunConfigForm>(cx)
            .is_none()),
        "cancel should close the dialog"
    );
    assert_eq!(
        fs.write_count_for_path("/worktrees/sample/.zed/run.json"),
        0,
        "cancel should not write the run config file"
    );
}

#[gpui::test]
async fn closing_tab_button_keeps_selection_on_a_live_tab(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    init_test(cx);

    let fs = FakeFs::new(cx.executor());
    let worktree_root = path!("/worktrees/sample");
    let run_json = serde_json::to_string(&json!([{
        "label": "probe",
        "command": "zed-run-config-probe",
        "args": ["--version"],
        "cwd": std::env::temp_dir().to_string_lossy(),
        "allow_concurrent_runs": true
    }]))
    .expect("run.json should serialize");
    fs.insert_tree(
        &worktree_root,
        json!({
            ".zed": {
                "run.json": run_json,
            },
        }),
    )
    .await;

    let project = Project::test(fs, [worktree_root.as_ref()], cx).await;
    let (multi_workspace, cx) =
        cx.add_window_view(|window, cx| MultiWorkspace::test_new(project, window, cx));
    let workspace = multi_workspace.read_with(cx, |multi_workspace, _| {
        multi_workspace.workspace().clone()
    });
    let service = workspace
        .read_with(cx, |workspace, cx| crate::service_for(workspace, cx))
        .expect("run service is registered");

    for _ in 0..250 {
        cx.run_until_parked();
        if service.read_with(cx, |service, _| service.configurations().len()) == 1 {
            break;
        }
        cx.background_executor
            .timer(Duration::from_millis(20))
            .await;
    }
    assert_eq!(
        service.read_with(cx, |service, _| service.configurations().len()),
        1
    );

    workspace.update_in(cx, |workspace, window, cx| {
        let service = crate::service_for(workspace, cx).expect("run service is registered");
        let panel = crate::RunPanel::new(workspace, service, window, cx);
        workspace.add_panel(panel, window, cx);
        workspace.open_panel::<crate::RunPanel>(window, cx);
    });
    cx.run_until_parked();

    for _ in 0..2 {
        let expected = service.read_with(cx, |service, _| service.instances().len()) + 1;
        service.update_in(cx, |service, window, cx| {
            service.run_configuration(SharedString::from("probe"), window, cx)
        });
        for _ in 0..250 {
            cx.run_until_parked();
            if service.read_with(cx, |service, _| service.instances().len()) == expected {
                break;
            }
            cx.background_executor
                .timer(Duration::from_millis(20))
                .await;
        }
        assert_eq!(
            service.read_with(cx, |service, _| service.instances().len()),
            expected
        );
    }

    let instance_ids = service.read_with(cx, |service, _| {
        service
            .instances()
            .iter()
            .map(|instance| instance.id)
            .collect::<Vec<_>>()
    });
    assert_eq!(instance_ids.len(), 2);
    service.update(cx, |service, cx| {
        for id in &instance_ids {
            service.stop_instance(*id, cx);
        }
        service.select_instance(Some(instance_ids[1]), cx);
    });
    cx.run_until_parked();

    let close_first = cx
        .debug_bounds("run-tab-close-0")
        .expect("the first tab close control should be laid out");
    cx.simulate_click(close_first.center(), Modifiers::none());
    cx.run_until_parked();

    service.read_with(cx, |service, _| {
        let remaining = service
            .instances()
            .iter()
            .map(|instance| instance.id)
            .collect::<Vec<_>>();
        assert_eq!(remaining, vec![instance_ids[1]]);
        assert_eq!(service.selected_instance_id(), Some(instance_ids[1]));
        assert!(service.selected_instance().is_some());
    });

    let close_last = cx
        .debug_bounds("run-tab-close-0")
        .expect("the remaining tab close control should be laid out");
    cx.simulate_click(close_last.center(), Modifiers::none());
    cx.run_until_parked();

    service.read_with(cx, |service, _| {
        assert!(service.instances().is_empty());
        assert_eq!(service.selected_instance_id(), None);
        assert!(service.selected_instance().is_none());
    });
}

#[gpui::test]
async fn debug_attach_restarts_a_finished_configuration(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    init_test(cx);

    let fs = FakeFs::new(cx.executor());
    let worktree_root = path!("/worktrees/sample");
    let run_json = serde_json::to_string(&json!([{
        "label": "probe",
        "command": "zed-run-config-probe",
        "args": ["--version"],
        "cwd": std::env::temp_dir().to_string_lossy(),
        "debug": "probe attach"
    }]))
    .expect("run.json should serialize");
    let debug_json = serde_json::to_string(&json!([{
        "adapter": "Java",
        "label": "probe attach",
        "request": "attach"
    }]))
    .expect("debug.json should serialize");
    fs.insert_tree(
        &worktree_root,
        json!({
            ".zed": {
                "run.json": run_json,
                "debug.json": debug_json,
            },
        }),
    )
    .await;

    let project = Project::test(fs, [worktree_root.as_ref()], cx).await;
    let (multi_workspace, cx) =
        cx.add_window_view(|window, cx| MultiWorkspace::test_new(project, window, cx));
    let workspace = multi_workspace.read_with(cx, |multi_workspace, _| {
        multi_workspace.workspace().clone()
    });
    let service = workspace
        .read_with(cx, |workspace, cx| crate::service_for(workspace, cx))
        .expect("run service is registered");

    for _ in 0..250 {
        cx.run_until_parked();
        if service.read_with(cx, |service, _| service.configurations().len()) == 1 {
            break;
        }
        cx.background_executor
            .timer(Duration::from_millis(20))
            .await;
    }
    assert_eq!(
        service.read_with(cx, |service, _| service.configurations().len()),
        1
    );

    service.update_in(cx, |service, window, cx| {
        service.run_configuration(SharedString::from("probe"), window, cx)
    });
    for _ in 0..250 {
        cx.run_until_parked();
        if service.read_with(cx, |service, _| service.instances().len()) == 1 {
            break;
        }
        cx.background_executor
            .timer(Duration::from_millis(20))
            .await;
    }
    let (instance_id, old_terminal_id) = service.read_with(cx, |service, _| {
        let instance = service.instances().first().expect("instance should exist");
        (instance.id, instance.terminal.entity_id())
    });
    service.update(cx, |service, cx| {
        service.stop_instance(instance_id, cx);
    });
    assert_eq!(
        service.read_with(cx, |service, _| service
            .instances()
            .first()
            .map(|instance| instance.status)),
        Some(InstanceStatus::Stopped)
    );

    service.update_in(cx, |service, window, cx| {
        service.debug_configuration(SharedString::from("probe"), window, cx)
    });
    for _ in 0..250 {
        cx.run_until_parked();
        let restarted = service.read_with(cx, |service, _| {
            service.instances().iter().any(|instance| {
                instance.id == instance_id
                    && (instance.status != InstanceStatus::Stopped
                        || instance.terminal.entity_id() != old_terminal_id)
            })
        });
        if restarted {
            break;
        }
        cx.background_executor
            .timer(Duration::from_millis(20))
            .await;
    }
    service.read_with(cx, |service, _| {
        let instance = service
            .instances()
            .iter()
            .find(|instance| instance.id == instance_id)
            .expect("configuration instance should still exist");
        assert_ne!(
            instance.status,
            InstanceStatus::Stopped,
            "debug attach should restart a stopped configuration"
        );
        assert_ne!(
            instance.terminal.entity_id(),
            old_terminal_id,
            "debug attach should spawn a fresh terminal"
        );
    });
}

async fn open_test_workspace<'a>(
    cx: &'a mut TestAppContext,
    fs: Arc<FakeFs>,
) -> (
    Entity<MultiWorkspace>,
    Entity<Workspace>,
    Entity<crate::RunService>,
    &'a mut VisualTestContext,
) {
    let worktree_root = path!("/worktrees/sample");
    let project = Project::test(fs, [worktree_root.as_ref()], cx).await;
    let (multi_workspace, cx) =
        cx.add_window_view(|window, cx| MultiWorkspace::test_new(project, window, cx));
    let workspace = multi_workspace.read_with(cx, |multi_workspace, _| {
        multi_workspace.workspace().clone()
    });
    let service = workspace
        .read_with(cx, |workspace, cx| crate::service_for(workspace, cx))
        .expect("run service is registered");
    (multi_workspace, workspace, service, cx)
}

async fn wait_for_run_config_form(
    cx: &mut VisualTestContext,
    workspace: &Entity<Workspace>,
) -> Entity<RunConfigForm> {
    for _ in 0..250 {
        cx.run_until_parked();
        if let Some(form) = workspace.read_with(cx, |workspace, cx| {
            workspace.active_modal::<RunConfigForm>(cx)
        }) {
            return form;
        }
        cx.background_executor
            .timer(Duration::from_millis(20))
            .await;
    }
    panic!("the run config dialog should open");
}

async fn wait_for_debug_config_modal(
    cx: &mut VisualTestContext,
    workspace: &Entity<Workspace>,
) -> Entity<DebugConfigModal> {
    for _ in 0..250 {
        cx.run_until_parked();
        if let Some(modal) = workspace.read_with(cx, |workspace, cx| {
            workspace.active_modal::<DebugConfigModal>(cx)
        }) {
            return modal;
        }
        cx.background_executor
            .timer(Duration::from_millis(20))
            .await;
    }
    panic!("the debug config dialog should open");
}

async fn wait_until(
    cx: &mut VisualTestContext,
    mut condition: impl FnMut(&mut VisualTestContext) -> bool,
) {
    for _ in 0..250 {
        cx.run_until_parked();
        if condition(cx) {
            return;
        }
        cx.background_executor
            .timer(Duration::from_millis(20))
            .await;
    }
    panic!("condition was not met before the test timeout");
}

async fn pump_background_tasks(cx: &mut VisualTestContext) {
    for _ in 0..5 {
        cx.run_until_parked();
        cx.background_executor
            .timer(Duration::from_millis(10))
            .await;
    }
    cx.run_until_parked();
}

fn open_run_config_form_entity(
    cx: &mut VisualTestContext,
    workspace: &Entity<Workspace>,
    service: Entity<crate::RunService>,
    storage: Arc<dyn ConfigStorage>,
    content: &str,
) -> Entity<RunConfigForm> {
    let root = PathBuf::from("/worktrees/sample");
    let path = root.join(".zed").join("run.json");
    let content = content.to_string();
    workspace.update_in(cx, |_workspace, window, cx| {
        cx.new(|cx| {
            RunConfigForm::new_for_test(
                path.clone(),
                root.clone(),
                storage.clone(),
                service.clone(),
                content.clone(),
                None,
                window,
                cx,
            )
        })
    })
}

struct TestGate<T> {
    state: Mutex<TestGateState<T>>,
}

struct TestGateState<T> {
    value: Option<T>,
    wakers: Vec<std::task::Waker>,
}

impl<T> TestGate<T> {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(TestGateState {
                value: None,
                wakers: Vec::new(),
            }),
        })
    }

    fn release(&self, value: T) {
        let wakers = {
            let mut state = self.state.lock().expect("test gate lock");
            state.value = Some(value);
            std::mem::take(&mut state.wakers)
        };
        for waker in wakers {
            waker.wake();
        }
    }

    fn wait(self: &Arc<Self>) -> GateFuture<T> {
        GateFuture { gate: self.clone() }
    }
}

struct GateFuture<T> {
    gate: Arc<TestGate<T>>,
}

impl<T> Unpin for GateFuture<T> {}

impl<T> Future for GateFuture<T> {
    type Output = T;

    fn poll(self: Pin<&mut Self>, cx: &mut std::task::Context<'_>) -> std::task::Poll<T> {
        let mut state = self.gate.state.lock().expect("test gate lock");
        if let Some(value) = state.value.take() {
            std::task::Poll::Ready(value)
        } else {
            state.wakers.push(cx.waker().clone());
            std::task::Poll::Pending
        }
    }
}

type LoadReply = anyhow::Result<String>;
type ScanReply = anyhow::Result<Vec<SharedString>>;
type WriteReply = anyhow::Result<()>;

struct ControlledStorage {
    fs: Arc<FakeFs>,
    loads: Mutex<Vec<(String, Arc<TestGate<LoadReply>>)>>,
    scans: Mutex<Vec<(String, Arc<TestGate<ScanReply>>)>>,
    writes: Mutex<Vec<(String, Vec<u8>, Arc<TestGate<WriteReply>>)>>,
}

impl ControlledStorage {
    fn new(fs: Arc<FakeFs>) -> Arc<Self> {
        Arc::new(Self {
            fs,
            loads: Mutex::new(Vec::new()),
            scans: Mutex::new(Vec::new()),
            writes: Mutex::new(Vec::new()),
        })
    }

    fn pending_load(&self, path_suffix: &str) -> Arc<TestGate<LoadReply>> {
        let mut loads = self.loads.lock().expect("loads lock");
        let position = loads
            .iter()
            .position(|(path, _)| path.ends_with(path_suffix))
            .unwrap_or_else(|| {
                panic!(
                    "no pending load for {path_suffix}: {:?}",
                    loads.iter().map(|(path, _)| path).collect::<Vec<_>>()
                )
            });
        loads.remove(position).1
    }

    fn has_pending_scan(&self, maven_root: &str) -> bool {
        self.scans
            .lock()
            .expect("scans lock")
            .iter()
            .any(|(key, _)| key == maven_root)
    }

    fn pending_scan(&self, maven_root: &str) -> Arc<TestGate<ScanReply>> {
        let mut scans = self.scans.lock().expect("scans lock");
        let position = scans
            .iter()
            .position(|(key, _)| key == maven_root)
            .unwrap_or_else(|| {
                panic!(
                    "no pending scan for {maven_root}: {:?}",
                    scans.iter().map(|(key, _)| key).collect::<Vec<_>>()
                )
            });
        scans.remove(position).1
    }

    fn pending_write(&self, index: usize) -> Arc<TestGate<WriteReply>> {
        let writes = self.writes.lock().expect("writes lock");
        writes
            .get(index)
            .map(|(_, _, gate)| gate.clone())
            .expect("write request should have been recorded")
    }

    fn write_request_count(&self) -> usize {
        self.writes.lock().expect("writes lock").len()
    }
}

impl ConfigStorage for ControlledStorage {
    fn load(&self, path: PathBuf) -> ConfigIo<String> {
        let gate = TestGate::new();
        let future = gate.wait();
        self.loads
            .lock()
            .expect("loads lock")
            .push((path.display().to_string(), gate));
        Box::pin(async move { future.await })
    }

    fn write(&self, path: PathBuf, content: Vec<u8>) -> ConfigIo<()> {
        let gate = TestGate::new();
        let future = gate.wait();
        self.writes.lock().expect("writes lock").push((
            path.display().to_string(),
            content.clone(),
            gate,
        ));
        let fs = self.fs.clone();
        Box::pin(async move {
            future.await?;
            fs.write(&path, &content).await
        })
    }

    fn scan_modules(&self, _root: PathBuf, maven_root: String) -> ConfigIo<Vec<SharedString>> {
        let gate = TestGate::new();
        let future = gate.wait();
        self.scans
            .lock()
            .expect("scans lock")
            .push((maven_root, gate));
        Box::pin(async move { future.await })
    }
}

#[gpui::test]
async fn run_panel_tracks_focus_and_toggles_back_to_the_center(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    init_test(cx);

    let fs = FakeFs::new(cx.executor());
    let (_multi_workspace, workspace, service, cx) = open_test_workspace(cx, fs).await;
    let panel = workspace.update_in(cx, |workspace, window, cx| {
        let panel = crate::RunPanel::new(workspace, service.clone(), window, cx);
        workspace.add_panel(panel.clone(), window, cx);
        panel
    });
    cx.run_until_parked();

    cx.dispatch_action(crate::Toggle);
    cx.run_until_parked();
    workspace.update_in(cx, |workspace, window, cx| {
        assert!(
            workspace.bottom_dock().read(cx).is_open(),
            "the run panel should open when toggled"
        );
        assert!(
            panel.read(cx).focus_handle(cx).contains_focused(window, cx),
            "the run panel root must track its focus handle"
        );
    });

    cx.dispatch_action(crate::Toggle);
    cx.run_until_parked();
    let pane = workspace.read_with(cx, |workspace, _| workspace.active_pane().clone());
    workspace.update_in(cx, |_workspace, window, cx| {
        assert!(
            !panel.read(cx).focus_handle(cx).contains_focused(window, cx),
            "toggling again should leave the run panel"
        );
        assert!(
            pane.read(cx).focus_handle(cx).contains_focused(window, cx),
            "toggling again should return focus to the center pane"
        );
    });
}

fn long_running_task() -> SpawnInTerminal {
    long_running_task_with_label("run-ui-long-task")
}

fn long_running_task_with_label(label: &str) -> SpawnInTerminal {
    let (command, args) = if cfg!(windows) {
        (
            "cmd.exe".to_string(),
            vec![
                "/C".to_string(),
                "ping".to_string(),
                "-n".to_string(),
                "30".to_string(),
                "127.0.0.1".to_string(),
            ],
        )
    } else {
        ("sleep".to_string(), vec!["30".to_string()])
    };
    SpawnInTerminal {
        id: task::TaskId(format!("{label}-task")),
        full_label: label.to_string(),
        label: label.to_string(),
        command: Some(command),
        args,
        cwd: Some(std::env::temp_dir()),
        ..SpawnInTerminal::default()
    }
}

fn echoing_task(label: &str, marker: &str) -> SpawnInTerminal {
    let (command, args) = if cfg!(windows) {
        (
            "pwsh".to_string(),
            vec![
                "-NoProfile".to_string(),
                "-Command".to_string(),
                format!("Write-Output '{marker}'; Start-Sleep -Seconds 30"),
            ],
        )
    } else {
        (
            "sh".to_string(),
            vec![
                "-c".to_string(),
                format!("printf '%s\\n' '{marker}'; sleep 30"),
            ],
        )
    };
    SpawnInTerminal {
        id: task::TaskId(format!("{label}-task")),
        full_label: label.to_string(),
        label: label.to_string(),
        command: Some(command),
        args,
        cwd: Some(std::env::temp_dir()),
        ..SpawnInTerminal::default()
    }
}

fn open_run_panel(
    cx: &mut VisualTestContext,
    workspace: &Entity<Workspace>,
    service: &Entity<crate::RunService>,
) {
    workspace.update_in(cx, |workspace, window, cx| {
        let panel = crate::RunPanel::new(workspace, service.clone(), window, cx);
        workspace.add_panel(panel, window, cx);
        workspace.open_panel::<crate::RunPanel>(window, cx);
    });
}

fn log_view_for(
    cx: &mut VisualTestContext,
    service: &Entity<crate::RunService>,
    instance_id: u64,
) -> Option<Entity<RunLogView>> {
    service.read_with(cx, |service, _| {
        service
            .instances()
            .iter()
            .find(|instance| instance.id == instance_id)
            .map(|instance| instance.log_view.clone())
    })
}

fn log_text_for(
    cx: &mut VisualTestContext,
    service: &Entity<crate::RunService>,
    instance_id: u64,
) -> Option<String> {
    let log_view = log_view_for(cx, service, instance_id)?;
    Some(log_view.read_with(cx, |log_view, cx| {
        log_view.editor().read(cx).text(cx)
    }))
}

fn word_wrap_for(
    cx: &mut VisualTestContext,
    service: &Entity<crate::RunService>,
    instance_id: u64,
) -> Option<bool> {
    let log_view = log_view_for(cx, service, instance_id)?;
    Some(log_view.read_with(cx, |log_view, _| log_view.word_wrap()))
}

fn soft_wrap_for(
    cx: &mut VisualTestContext,
    service: &Entity<crate::RunService>,
    instance_id: u64,
) -> Option<bool> {
    let log_view = log_view_for(cx, service, instance_id)?;
    Some(
        log_view.read_with(cx, |log_view, cx| {
            matches!(
                log_view.editor().read(cx).soft_wrap_mode(cx),
                editor::SoftWrap::EditorWidth
            )
        }),
    )
}

fn editor_for(
    cx: &mut VisualTestContext,
    service: &Entity<crate::RunService>,
    instance_id: u64,
) -> Option<Entity<editor::Editor>> {
    let log_view = log_view_for(cx, service, instance_id)?;
    Some(log_view.read_with(cx, |log_view, _| log_view.editor().clone()))
}

fn editor_scroll_state(
    cx: &mut VisualTestContext,
    editor: &Entity<editor::Editor>,
) -> (f64, bool) {
    editor.update_in(cx, |editor, window, cx| {
        let scroll_position = editor.scroll_position(cx);
        let max_row = editor
            .snapshot(window, cx)
            .display_snapshot
            .max_point()
            .row()
            .as_f64();
        let visible_lines = editor.visible_line_count().unwrap_or(0.);
        let max_scroll_top = (max_row - visible_lines + 1.).max(0.);
        (
            scroll_position.y,
            editor.is_empty(cx) || scroll_position.y >= max_scroll_top - 0.01,
        )
    })
}

fn instance_id_for_label(
    cx: &mut VisualTestContext,
    service: &Entity<crate::RunService>,
    label: &str,
) -> u64 {
    service.read_with(cx, |service, _| {
        service
            .instances()
            .iter()
            .find(|instance| instance.label == label)
            .unwrap_or_else(|| panic!("running instance {label} should exist"))
            .id
    })
}

async fn click_service_tab(
    cx: &mut VisualTestContext,
    service: &Entity<crate::RunService>,
    instance_id: u64,
) {
    let selector: &'static str = service.read_with(cx, |service, _| {
        let index = service
            .instances()
            .iter()
            .position(|instance| instance.id == instance_id)
            .expect("the service tab should still exist");
        match index {
            0 => "run-tab-0",
            1 => "run-tab-1",
            _ => panic!("unexpected tab index {index}"),
        }
    });
    wait_until(cx, |cx| cx.debug_bounds(selector).is_some()).await;
    let bounds = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} should be laid out"));
    cx.simulate_click(bounds.center(), Modifiers::none());
    cx.run_until_parked();
}

#[gpui::test]
async fn run_panel_without_instances_exposes_only_hide_and_no_toolbar(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    init_test(cx);

    let fs = FakeFs::new(cx.executor());
    let (_multi_workspace, workspace, service, cx) = open_test_workspace(cx, fs).await;
    open_run_panel(cx, &workspace, &service);
    cx.run_until_parked();

    assert!(
        service.read_with(cx, |service, _| service.configurations().is_empty()),
        "the workspace should start without any run configurations"
    );
    for selector in [
        "run-refresh",
        "run-add-config",
        "run-select-task",
        "run-rerun",
        "run-stop",
        "run-clear",
        "run-close-others",
        "run-edit-config",
    ] {
        assert!(
            cx.debug_bounds(selector).is_none(),
            "legacy title bar action {selector} must be removed from RunPanel"
        );
    }
    assert!(
        cx.debug_bounds("panel-hide-button").is_some(),
        "the dock shell should still append the only title bar action: Hide"
    );
    assert!(
        cx.debug_bounds("panel-title-bar").is_some(),
        "the dock shell should still render the shared title bar"
    );
    assert!(
        cx.debug_bounds("run-title-status").is_none(),
        "zero running instances must not render a count or an empty title status placeholder"
    );
    assert!(cx.debug_bounds("run-service-toolbar").is_none());
    assert!(cx.debug_bounds("run-log-view").is_none());
}

#[gpui::test]
async fn task_tab_toolbar_orders_service_then_log_groups_left_of_read_only_log(
    cx: &mut TestAppContext,
) {
    cx.executor().allow_parking();
    init_test(cx);

    let fs = FakeFs::new(cx.executor());
    let (_multi_workspace, workspace, service, cx) = open_test_workspace(cx, fs).await;
    open_run_panel(cx, &workspace, &service);
    cx.run_until_parked();
    let spawned_task = service.update_in(cx, |service, window, cx| {
        service.spawn_task(
            long_running_task(),
            SharedString::from("run-ui-long-task"),
            window,
            cx,
        )
    });
    wait_until(cx, |cx| {
        service.read_with(cx, |service, _| {
            service.running_instance_count() == 1 && service.configurations().is_empty()
        })
    })
    .await;
    wait_until(cx, |cx| {
        cx.debug_bounds("run-title-status").is_some()
            && cx.debug_bounds("run-tab-clear").is_some()
    })
    .await;

    let toolbar = cx
        .debug_bounds("run-service-toolbar")
        .expect("the selected service toolbar should be laid out");
    let log_view = cx
        .debug_bounds("run-log-view")
        .expect("the selected service read-only log should be laid out");
    assert!(
        toolbar.origin.x + toolbar.size.width <= log_view.origin.x,
        "the vertical toolbar must sit to the left of the log view"
    );

    let title_bar = cx
        .debug_bounds("panel-title-bar")
        .expect("the shared dock title bar should be laid out");
    let title_status = cx
        .debug_bounds("run-title-status")
        .expect("a running instance should surface the count in the title bar");
    let hide_button = cx
        .debug_bounds("panel-hide-button")
        .expect("the dock shell keeps the hide button");
    assert!(
        title_status.origin.y >= title_bar.origin.y
            && title_status.origin.y + title_status.size.height
                <= title_bar.origin.y + title_bar.size.height + px(0.5),
        "the running count must sit inside the title bar row instead of its own body row"
    );
    assert!(
        title_status.origin.x > title_bar.origin.x + px(24.),
        "the secondary status should follow the primary panel title"
    );
    assert!(
        title_status.origin.x + title_status.size.width <= hide_button.origin.x,
        "the status must stay left of the title bar action buttons"
    );

    let ordered_selectors = [
        "run-tab-rerun",
        "run-tab-stop",
        "run-tab-config",
        "run-service-divider",
        "run-tab-word-wrap",
        "run-tab-scroll-to-end",
        "run-tab-clear",
    ];
    let mut previous_bottom = toolbar.origin.y;
    for selector in ordered_selectors {
        let bounds = cx
            .debug_bounds(selector)
            .unwrap_or_else(|| panic!("{selector} should be laid out"));
        assert!(
            bounds.origin.y >= previous_bottom - px(0.5),
            "{selector} should appear below the previous toolbar item"
        );
        previous_bottom = bounds.origin.y + bounds.size.height;
        assert!(
            bounds.origin.x >= toolbar.origin.x
                && bounds.origin.x + bounds.size.width
                    <= toolbar.origin.x + toolbar.size.width + px(0.5),
            "{selector} should stay inside the toolbar column"
        );
    }
    let rerun_button = cx
        .debug_bounds("run-tab-rerun")
        .expect("the rerun button should be laid out");
    let first_button_top_gap = rerun_button.origin.y - toolbar.origin.y;
    assert!(
        first_button_top_gap >= px(3.5) && first_button_top_gap <= px(4.5),
        "the toolbar must anchor to the top padding (about 4px), not center vertically; gap was {first_button_top_gap:?}"
    );

    for selector in [
        "run-tab-stop",
        "run-tab-config",
        "run-tab-word-wrap",
        "run-tab-scroll-to-end",
        "run-tab-clear",
    ] {
        let bounds = cx
            .debug_bounds(selector)
            .unwrap_or_else(|| panic!("{selector} should be laid out"));
        assert!(
            bounds.size.width >= rerun_button.size.width - px(0.5)
                && bounds.size.width <= rerun_button.size.width + px(0.5)
                && bounds.size.height >= rerun_button.size.height - px(0.5)
                && bounds.size.height <= rerun_button.size.height + px(0.5),
            "{selector} ({:?}x{:?}) should match the top action buttons ({:?}x{:?})",
            bounds.size.width,
            bounds.size.height,
            rerun_button.size.width,
            rerun_button.size.height
        );
        assert!(
            bounds.origin.x >= rerun_button.origin.x - px(0.5)
                && bounds.origin.x <= rerun_button.origin.x + px(0.5),
            "{selector} should share the same vertical axis as the top action buttons"
        );
    }

    let divider = cx
        .debug_bounds("run-service-divider")
        .expect("the solid divider should be laid out");
    assert!(
        divider.size.width < toolbar.size.width
            && divider.origin.x > toolbar.origin.x
            && divider.origin.x + divider.size.width < toolbar.origin.x + toolbar.size.width,
        "the divider must be a short inset line rather than a full-width border"
    );
    assert!(
        divider.size.height >= px(1.5) && divider.size.height <= px(2.5),
        "the divider must be 2px thick instead of the old 1px hairline; height was {:?}",
        divider.size.height
    );
    let divider_center = divider.origin.x + divider.size.width / 2.;
    let toolbar_center = toolbar.origin.x + toolbar.size.width / 2.;
    assert!(
        divider_center >= toolbar_center - px(0.5)
            && divider_center <= toolbar_center + px(0.5),
        "the divider should remain horizontally centered inside the toolbar"
    );
    assert!(cx.debug_bounds("run-stop").is_none());
    assert!(cx.debug_bounds("run-tab-stop").is_some());
    let selected_id = service.read_with(cx, |service, _| {
        service
            .selected_instance_id()
            .expect("one selected instance")
    });
    let log_view_entity = log_view_for(cx, &service, selected_id).expect("log view exists");
    log_view_entity.read_with(cx, |log_view, cx| {
        assert!(log_view.editor().read(cx).read_only(cx));
        assert!(log_view.word_wrap());
    });
    let (columns, rows) = service.read_with(cx, |service, cx| {
        let terminal_bounds = service
            .instances()
            .iter()
            .find(|instance| instance.id == selected_id)
            .expect("selected instance exists")
            .terminal
            .read(cx)
            .last_content()
            .terminal_bounds;
        (terminal_bounds.num_columns(), terminal_bounds.num_lines())
    });
    assert!(
        (columns, rows) != (100, 6) && rows > 6,
        "the log view layout must resize the process terminal instead of leaving its 100x6 default"
    );

    service.update(cx, |service, cx| {
        service.stop_instance(selected_id, cx);
    });
    wait_until(cx, |cx| {
        service.read_with(cx, |service, _| service.running_instance_count() == 0)
            && cx.debug_bounds("run-title-status").is_none()
    })
    .await;
    assert!(cx.debug_bounds("run-tab-stop").is_some());
    assert!(
        cx.debug_bounds("panel-title-bar").is_some(),
        "stopping the last instance hides only the status, not the title bar"
    );
    assert_eq!(word_wrap_for(cx, &service, selected_id), Some(true));
    drop(spawned_task);
}

#[gpui::test]
async fn stop_from_run_panel_title_bar_targets_the_selected_service_tab(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    init_test(cx);

    let fs = FakeFs::new(cx.executor());
    let worktree_root = path!("/worktrees/sample");
    let (command, args) = if cfg!(windows) {
        ("cmd.exe", vec!["/C", "ping -n 30 127.0.0.1"])
    } else {
        ("sleep", vec!["30"])
    };
    let run_json = serde_json::to_string(&json!([
        {
            "label": "service-a",
            "command": command,
            "args": args,
            "cwd": std::env::temp_dir().to_string_lossy(),
        },
        {
            "label": "service-b",
            "command": command,
            "args": args,
            "cwd": std::env::temp_dir().to_string_lossy(),
        },
    ]))
    .expect("run.json should serialize");
    fs.insert_tree(
        &worktree_root,
        json!({
            ".zed": {
                "run.json": run_json,
            },
        }),
    )
    .await;

    let (_multi_workspace, workspace, service, cx) = open_test_workspace(cx, fs).await;
    open_run_panel(cx, &workspace, &service);
    wait_until(cx, |cx| {
        service.read_with(cx, |service, _| service.configurations().len() == 2)
    })
    .await;

    for label in ["service-a", "service-b"] {
        service.update_in(cx, |service, window, cx| {
            service.run_configuration(SharedString::from(label), window, cx);
        });
    }
    wait_until(cx, |cx| {
        service.read_with(cx, |service, _| {
            service.instances().len() == 2 && service.running_instance_count() == 2
        })
    })
    .await;

    let (service_a_id, service_b_id) = service.read_with(cx, |service, _| {
        let id_for = |label: &str| {
            service
                .instances()
                .iter()
                .find(|instance| {
                    instance.source
                        == crate::InstanceSource::Configuration(SharedString::from(label))
                })
                .expect("the running service should be attached")
                .id
        };
        (id_for("service-a"), id_for("service-b"))
    });
    click_service_tab(cx, &service, service_a_id).await;
    assert_eq!(
        service.read_with(cx, |service, _| service.selected_instance_id()),
        Some(service_a_id),
        "clicking the first tab should select service A"
    );
    assert!(
        service.read_with(cx, |service, _| service.selected_configuration().cloned())
            == Some(SharedString::from("service-b")),
        "the top configuration selection should still be service B"
    );
    assert!(
        cx.debug_bounds("run-stop").is_none(),
        "the old title bar stop button must be gone so it cannot target service B"
    );
    let stop_button = cx
        .debug_bounds("run-tab-stop")
        .expect("the selected service tab stop control should be laid out");
    cx.simulate_click(stop_button.center(), Modifiers::none());
    cx.run_until_parked();

    let (service_a_running, service_b_running) = service.update(cx, |service, cx| {
        let is_running = |id: u64| {
            service
                .instances()
                .iter()
                .find(|instance| instance.id == id)
                .is_some_and(|instance| instance.status == InstanceStatus::Running)
        };
        let result = (is_running(service_a_id), is_running(service_b_id));
        service.stop_instance(service_a_id, cx);
        service.stop_instance(service_b_id, cx);
        result
    });
    assert!(
        !service_a_running,
        "stopping from the selected service A tab should stop service A"
    );
    assert!(
        service_b_running,
        "service B should keep running when service A is the selected tab"
    );
}

#[gpui::test]
async fn word_wrap_is_per_service_tab_and_survives_same_tab_rerun(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    init_test(cx);

    let fs = FakeFs::new(cx.executor());
    let (_multi_workspace, workspace, service, cx) = open_test_workspace(cx, fs).await;
    open_run_panel(cx, &workspace, &service);
    let task_a = service.update_in(cx, |service, window, cx| {
        service.spawn_task(
            long_running_task_with_label("wrap-a"),
            SharedString::from("wrap-a"),
            window,
            cx,
        )
    });
    let task_b = service.update_in(cx, |service, window, cx| {
        service.spawn_task(
            long_running_task_with_label("wrap-b"),
            SharedString::from("wrap-b"),
            window,
            cx,
        )
    });
    wait_until(cx, |cx| {
        service.read_with(cx, |service, _| {
            service.instances().len() == 2 && service.running_instance_count() == 2
        })
    })
    .await;
    let service_a_id = instance_id_for_label(cx, &service, "wrap-a");
    let service_b_id = instance_id_for_label(cx, &service, "wrap-b");
    click_service_tab(cx, &service, service_a_id).await;

    assert_eq!(word_wrap_for(cx, &service, service_a_id), Some(true));
    assert_eq!(word_wrap_for(cx, &service, service_b_id), Some(true));
    assert_eq!(soft_wrap_for(cx, &service, service_a_id), Some(true));
    assert_eq!(soft_wrap_for(cx, &service, service_b_id), Some(true));

    let wrap_button = cx
        .debug_bounds("run-tab-word-wrap")
        .expect("word wrap toolbar button should be laid out");
    cx.simulate_click(wrap_button.center(), Modifiers::none());
    cx.run_until_parked();
    assert_eq!(word_wrap_for(cx, &service, service_a_id), Some(false));
    assert_eq!(soft_wrap_for(cx, &service, service_a_id), Some(false));
    assert_eq!(word_wrap_for(cx, &service, service_b_id), Some(true));
    assert_eq!(soft_wrap_for(cx, &service, service_b_id), Some(true));

    click_service_tab(cx, &service, service_b_id).await;
    assert_eq!(word_wrap_for(cx, &service, service_b_id), Some(true));

    click_service_tab(cx, &service, service_a_id).await;
    assert_eq!(word_wrap_for(cx, &service, service_a_id), Some(false));

    let old_terminal_id = service.read_with(cx, |service, _| {
        service
            .instances()
            .iter()
            .find(|instance| instance.id == service_a_id)
            .expect("service A exists")
            .terminal
            .entity_id()
    });
    let service_b_terminal_id = service.read_with(cx, |service, _| {
        service
            .instances()
            .iter()
            .find(|instance| instance.id == service_b_id)
            .expect("service B exists")
            .terminal
            .entity_id()
    });
    let rerun_button = cx
        .debug_bounds("run-tab-rerun")
        .expect("rerun toolbar button should be laid out");
    cx.simulate_click(rerun_button.center(), Modifiers::none());
    wait_until(cx, |cx| {
        service.read_with(cx, |service, _| {
            service.instances().iter().any(|instance| {
                instance.id == service_a_id
                    && instance.status == InstanceStatus::Running
                    && instance.terminal.entity_id() != old_terminal_id
            })
        })
    })
    .await;
    assert_eq!(word_wrap_for(cx, &service, service_a_id), Some(false));
    assert_eq!(soft_wrap_for(cx, &service, service_a_id), Some(false));
    assert_eq!(word_wrap_for(cx, &service, service_b_id), Some(true));
    assert_eq!(soft_wrap_for(cx, &service, service_b_id), Some(true));
    assert!(service.read_with(cx, |service, _| {
        service
            .instances()
            .iter()
            .find(|instance| instance.id == service_b_id)
            .is_some_and(|instance| {
                instance.status == InstanceStatus::Running
                    && instance.terminal.entity_id() == service_b_terminal_id
            })
    }));

    service.update(cx, |service, cx| {
        service.stop_instance(service_a_id, cx);
        service.stop_instance(service_b_id, cx);
    });
    drop(task_a);
    drop(task_b);
}

#[gpui::test]
async fn clear_only_clears_selected_service_log_and_keeps_process_running(
    cx: &mut TestAppContext,
) {
    cx.executor().allow_parking();
    init_test(cx);

    let fs = FakeFs::new(cx.executor());
    let (_multi_workspace, workspace, service, cx) = open_test_workspace(cx, fs).await;
    open_run_panel(cx, &workspace, &service);
    let task_a = service.update_in(cx, |service, window, cx| {
        service.spawn_task(
            echoing_task("clear-a", "marker-A"),
            SharedString::from("clear-a"),
            window,
            cx,
        )
    });
    let task_b = service.update_in(cx, |service, window, cx| {
        service.spawn_task(
            echoing_task("clear-b", "marker-B"),
            SharedString::from("clear-b"),
            window,
            cx,
        )
    });
    wait_until(cx, |cx| {
        service.read_with(cx, |service, _| {
            service.instances().len() == 2 && service.running_instance_count() == 2
        })
    })
    .await;
    let service_a_id = instance_id_for_label(cx, &service, "clear-a");
    let service_b_id = instance_id_for_label(cx, &service, "clear-b");
    wait_until(cx, |cx| {
        service.read_with(cx, |service, cx| {
            service
                .instances()
                .iter()
                .find(|instance| instance.id == service_b_id)
                .is_some_and(|instance| {
                    instance.terminal.read(cx).get_content().contains("marker-B")
                })
        })
    })
    .await;
    click_service_tab(cx, &service, service_a_id).await;
    wait_until(cx, |cx| {
        log_text_for(cx, &service, service_a_id)
            .is_some_and(|text| text.contains("marker-A"))
    })
    .await;

    let clear_button = cx
        .debug_bounds("run-tab-clear")
        .expect("clear all toolbar button should be laid out");
    cx.simulate_click(clear_button.center(), Modifiers::none());
    cx.run_until_parked();
    assert_eq!(log_text_for(cx, &service, service_a_id).as_deref(), Some(""));
    assert!(service.read_with(cx, |service, _| {
        service
            .instances()
            .iter()
            .find(|instance| instance.id == service_a_id)
            .is_some_and(|instance| instance.status == InstanceStatus::Running)
    }));
    assert!(service.read_with(cx, |service, cx| {
        service
            .instances()
            .iter()
            .find(|instance| instance.id == service_b_id)
            .is_some_and(|instance| instance.terminal.read(cx).get_content().contains("marker-B"))
    }));

    let terminal_a = service.read_with(cx, |service, _| {
        service
            .instances()
            .iter()
            .find(|instance| instance.id == service_a_id)
            .expect("service A exists")
            .terminal
            .clone()
    });
    terminal_a.update(cx, |terminal, cx| {
        terminal.write_output(b"after-clear\r\n", cx);
    });
    wait_until(cx, |cx| {
        log_text_for(cx, &service, service_a_id)
            .is_some_and(|text| text.contains("after-clear"))
    })
    .await;
    assert!(
        !log_text_for(cx, &service, service_a_id)
            .unwrap_or_default()
            .contains("marker-A")
    );

    click_service_tab(cx, &service, service_b_id).await;
    wait_until(cx, |cx| {
        log_text_for(cx, &service, service_b_id)
            .is_some_and(|text| text.contains("marker-B"))
    })
    .await;
    let text_b = log_text_for(cx, &service, service_b_id).unwrap_or_default();
    assert!(!text_b.contains("after-clear"));
    assert!(service.read_with(cx, |service, cx| {
        service
            .instances()
            .iter()
            .find(|instance| instance.id == service_b_id)
            .is_some_and(|instance| instance.terminal.read(cx).get_content().contains("marker-B"))
    }));

    service.update(cx, |service, cx| {
        service.stop_instance(service_a_id, cx);
        service.stop_instance(service_b_id, cx);
    });
    drop(task_a);
    drop(task_b);
}

#[gpui::test]
async fn scroll_to_end_only_moves_selected_log_and_resumes_following(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    init_test(cx);

    let fs = FakeFs::new(cx.executor());
    let (_multi_workspace, workspace, service, cx) = open_test_workspace(cx, fs).await;
    open_run_panel(cx, &workspace, &service);
    let task_a = service.update_in(cx, |service, window, cx| {
        service.spawn_task(
            long_running_task_with_label("scroll-a"),
            SharedString::from("scroll-a"),
            window,
            cx,
        )
    });
    let task_b = service.update_in(cx, |service, window, cx| {
        service.spawn_task(
            long_running_task_with_label("scroll-b"),
            SharedString::from("scroll-b"),
            window,
            cx,
        )
    });
    wait_until(cx, |cx| {
        service.read_with(cx, |service, _| {
            service.instances().len() == 2 && service.running_instance_count() == 2
        })
    })
    .await;
    let service_a_id = instance_id_for_label(cx, &service, "scroll-a");
    let service_b_id = instance_id_for_label(cx, &service, "scroll-b");
    click_service_tab(cx, &service, service_a_id).await;

    let terminal_a = service.read_with(cx, |service, _| {
        service
            .instances()
            .iter()
            .find(|instance| instance.id == service_a_id)
            .expect("service A exists")
            .terminal
            .clone()
    });
    let numbered_lines = |prefix: &str| {
        (0..80)
            .map(|index| format!("{prefix}-{index:02}\r\n"))
            .collect::<String>()
    };
    terminal_a.update(cx, |terminal, cx| {
        terminal.write_output(numbered_lines("alpha").as_bytes(), cx);
    });
    wait_until(cx, |cx| {
        log_text_for(cx, &service, service_a_id)
            .is_some_and(|text| text.contains("alpha-79"))
    })
    .await;
    let editor_a = editor_for(cx, &service, service_a_id).expect("service A editor exists");
    let (bottom_row, at_end) = editor_scroll_state(cx, &editor_a);
    assert!(at_end, "initial output should follow the end of log A");
    assert!(bottom_row > 1.);
    let one_line_up = bottom_row - 1.;
    editor_a.update_in(cx, |editor, window, cx| {
        let _was_scrolled = editor.set_scroll_position(point(0., one_line_up), window, cx);
    });
    cx.run_until_parked();
    let (scroll_top, at_end) = editor_scroll_state(cx, &editor_a);
    assert!(!at_end && scroll_top <= one_line_up + 0.01);
    terminal_a.update(cx, |terminal, cx| {
        terminal.write_output(b"alpha-one-line-up\r\n", cx);
    });
    wait_until(cx, |cx| {
        log_text_for(cx, &service, service_a_id)
            .is_some_and(|text| text.contains("alpha-one-line-up"))
    })
    .await;
    let (scroll_top, at_end) = editor_scroll_state(cx, &editor_a);
    assert!(
        !at_end && scroll_top <= one_line_up + 0.01,
        "scrolling up a single line must also pause following new output"
    );
    editor_a.update_in(cx, |editor, window, cx| {
        let _was_scrolled = editor.set_scroll_position(point(0., 0.), window, cx);
    });
    cx.run_until_parked();
    let (scroll_top, at_end) = editor_scroll_state(cx, &editor_a);
    assert!(!at_end && scroll_top <= 0.01);
    terminal_a.update(cx, |terminal, cx| {
        terminal.write_output(b"alpha-after-scroll\r\n", cx);
    });
    wait_until(cx, |cx| {
        log_text_for(cx, &service, service_a_id)
            .is_some_and(|text| text.contains("alpha-after-scroll"))
    })
    .await;
    let (scroll_top, at_end) = editor_scroll_state(cx, &editor_a);
    assert!(
        !at_end && scroll_top <= 0.01,
        "new output must not pull a user who scrolled up back to the end"
    );

    click_service_tab(cx, &service, service_b_id).await;
    let terminal_b = service.read_with(cx, |service, _| {
        service
            .instances()
            .iter()
            .find(|instance| instance.id == service_b_id)
            .expect("service B exists")
            .terminal
            .clone()
    });
    terminal_b.update(cx, |terminal, cx| {
        terminal.write_output(numbered_lines("beta").as_bytes(), cx);
    });
    wait_until(cx, |cx| {
        log_text_for(cx, &service, service_b_id)
            .is_some_and(|text| text.contains("beta-79"))
    })
    .await;
    let editor_b = editor_for(cx, &service, service_b_id).expect("service B editor exists");
    let (_, at_end) = editor_scroll_state(cx, &editor_b);
    assert!(at_end, "log B should follow its new output");
    editor_b.update_in(cx, |editor, window, cx| {
        let _was_scrolled = editor.set_scroll_position(point(0., 0.), window, cx);
    });
    cx.run_until_parked();
    let (_, at_end) = editor_scroll_state(cx, &editor_b);
    assert!(!at_end);

    click_service_tab(cx, &service, service_a_id).await;
    let scroll_button = cx
        .debug_bounds("run-tab-scroll-to-end")
        .expect("scroll to end toolbar button should be laid out");
    cx.simulate_click(scroll_button.center(), Modifiers::none());
    cx.run_until_parked();
    let (scroll_top, at_end) = editor_scroll_state(cx, &editor_a);
    assert!(
        at_end && scroll_top > 0.01,
        "scroll to end should move log A to the bottom"
    );
    let (scroll_top_b, at_end_b) = editor_scroll_state(cx, &editor_b);
    assert!(
        !at_end_b && scroll_top_b <= 0.01,
        "scrolling service A must not move service B's log"
    );

    terminal_a.update(cx, |terminal, cx| {
        terminal.write_output(b"alpha-tail\r\n", cx);
    });
    wait_until(cx, |cx| {
        log_text_for(cx, &service, service_a_id)
            .is_some_and(|text| text.contains("alpha-tail"))
    })
    .await;
    let (_, at_end) = editor_scroll_state(cx, &editor_a);
    assert!(at_end, "scroll to end should resume following new output");

    service.update(cx, |service, cx| {
        service.stop_instance(service_a_id, cx);
        service.stop_instance(service_b_id, cx);
    });
    drop(task_a);
    drop(task_b);
}

#[gpui::test]
async fn read_only_log_reflows_wrapped_rows_and_preserves_ansi_styles(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    init_test(cx);

    let fs = FakeFs::new(cx.executor());
    let (_multi_workspace, workspace, service, cx) = open_test_workspace(cx, fs).await;
    open_run_panel(cx, &workspace, &service);
    let task = service.update_in(cx, |service, window, cx| {
        service.spawn_task(
            long_running_task_with_label("log-style"),
            SharedString::from("log-style"),
            window,
            cx,
        )
    });
    wait_until(cx, |cx| {
        service.read_with(cx, |service, _| service.running_instance_count() == 1)
    })
    .await;
    let instance_id = instance_id_for_label(cx, &service, "log-style");
    wait_until(cx, |cx| cx.debug_bounds("run-log-view").is_some()).await;
    let terminal = service.read_with(cx, |service, _| {
        service.instances()[0].terminal.clone()
    });
    let columns = service.read_with(cx, |service, cx| {
        service.instances()[0]
            .terminal
            .read(cx)
            .last_content()
            .terminal_bounds
            .num_columns()
    });
    assert!(columns > 1);
    let long_line = "x".repeat(columns * 2 + 17);
    let wide_line = format!("{}界", "a".repeat(columns - 1));
    let payload =
        format!("plain\r\n\x1b[31mred-alert\x1b[0m\r\n{long_line}\r\n{wide_line}\r\n");
    terminal.update(cx, |terminal, cx| {
        terminal.write_output(payload.as_bytes(), cx);
    });
    wait_until(cx, |cx| {
        log_text_for(cx, &service, instance_id)
            .is_some_and(|text| text.contains(&long_line) && text.contains("red-alert"))
    })
    .await;
    let text = log_text_for(cx, &service, instance_id).expect("log text should exist");
    let lines = text.lines().collect::<Vec<_>>();
    assert!(lines.contains(&"plain"));
    assert!(lines.contains(&"red-alert"));
    assert!(
        lines.contains(&long_line.as_str()),
        "terminal-wrapped rows must be rejoined into one logical line"
    );
    assert!(
        lines.contains(&wide_line.as_str()),
        "a leading wide-character spacer at the last column must not become a real space"
    );
    let log_view = log_view_for(cx, &service, instance_id).expect("log view exists");
    log_view.read_with(cx, |log_view, cx| {
        assert!(log_view.editor().read(cx).read_only(cx));
        assert!(log_view.highlight_count() > 0, "red ANSI text should create a style highlight");
    });

    service.update(cx, |service, cx| {
        service.stop_instance(instance_id, cx);
    });
    drop(task);
}

async fn run_json_with_two_services(fs: &FakeFs) {
    let worktree_root = path!("/worktrees/sample");
    let (command, args) = if cfg!(windows) {
        ("cmd.exe", vec!["/C", "ping -n 30 127.0.0.1"])
    } else {
        ("sleep", vec!["30"])
    };
    let run_json = serde_json::to_string(&json!([
        {
            "label": "alpha",
            "command": command,
            "args": args,
            "cwd": std::env::temp_dir().to_string_lossy(),
        },
        {
            "label": "beta",
            "command": command,
            "args": args,
            "cwd": std::env::temp_dir().to_string_lossy(),
        },
    ]))
    .expect("run.json should serialize");
    fs.insert_tree(
        &worktree_root,
        json!({
            ".zed": {
                "run.json": run_json,
            },
        }),
    )
    .await;
}

#[gpui::test]
async fn config_tab_button_preselects_matching_entry(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    init_test(cx);

    let fs = FakeFs::new(cx.executor());
    run_json_with_two_services(&fs).await;
    let (_multi_workspace, workspace, service, cx) = open_test_workspace(cx, fs).await;
    open_run_panel(cx, &workspace, &service);
    wait_until(cx, |cx| {
        service.read_with(cx, |service, _| service.configurations().len() == 2)
    })
    .await;
    service.update_in(cx, |service, window, cx| {
        service.run_configuration(SharedString::from("beta"), window, cx);
    });
    wait_until(cx, |cx| {
        service.read_with(cx, |service, _| service.running_instance_count() == 1)
    })
    .await;
    let instance_id = instance_id_for_label(cx, &service, "beta");
    wait_until(cx, |cx| cx.debug_bounds("run-tab-config").is_some()).await;
    let config_button = cx
        .debug_bounds("run-tab-config")
        .expect("run configuration toolbar button should be laid out");
    cx.simulate_click(config_button.center(), Modifiers::none());
    let form = wait_for_run_config_form(cx, &workspace).await;
    assert_eq!(
        form.read_with(cx, |form, cx| form.selected_label_for_test(cx)),
        Some("beta".to_string()),
        "configuration-backed tab should open the form with its matching entry selected"
    );
    service.update(cx, |service, cx| {
        service.stop_instance(instance_id, cx);
    });
}

#[gpui::test]
async fn task_tab_config_button_opens_general_editor_with_default_selection(
    cx: &mut TestAppContext,
) {
    cx.executor().allow_parking();
    init_test(cx);

    let fs = FakeFs::new(cx.executor());
    run_json_with_two_services(&fs).await;
    let (_multi_workspace, workspace, service, cx) = open_test_workspace(cx, fs).await;
    open_run_panel(cx, &workspace, &service);
    wait_until(cx, |cx| {
        service.read_with(cx, |service, _| service.configurations().len() == 2)
    })
    .await;
    let task = service.update_in(cx, |service, window, cx| {
        service.spawn_task(
            echoing_task("task-config", "task-config-ready"),
            SharedString::from("task-config"),
            window,
            cx,
        )
    });
    wait_until(cx, |cx| {
        service.read_with(cx, |service, _| service.running_instance_count() == 1)
    })
    .await;
    let instance_id = instance_id_for_label(cx, &service, "task-config");
    wait_until(cx, |cx| cx.debug_bounds("run-tab-config").is_some()).await;
    let config_button = cx
        .debug_bounds("run-tab-config")
        .expect("run configuration toolbar button should be laid out");
    cx.simulate_click(config_button.center(), Modifiers::none());
    let form = wait_for_run_config_form(cx, &workspace).await;
    assert_eq!(
        form.read_with(cx, |form, cx| form.selected_label_for_test(cx)),
        Some("alpha".to_string()),
        "task-backed tab should open the general editor instead of selecting by task label"
    );
    service.update(cx, |service, cx| {
        service.stop_instance(instance_id, cx);
    });
    drop(task);
}

#[gpui::test]
async fn run_widget_shows_stop_for_a_running_task_without_configurations(
    cx: &mut TestAppContext,
) {
    cx.executor().allow_parking();
    init_test(cx);

    let fs = FakeFs::new(cx.executor());
    let (_multi_workspace, workspace, service, cx) = open_test_workspace(cx, fs).await;
    let mut widget_context = cx.cx.clone();
    let (_widget, widget_cx) = widget_context.add_window_view(|_window, cx| {
        crate::RunWidget::new(workspace.downgrade(), cx)
    });
    widget_cx.run_until_parked();
    assert!(service.read_with(widget_cx, |service, _| {
        service.configurations().is_empty()
    }));
    assert!(
        widget_cx.debug_bounds("run-widget-stop").is_none(),
        "the title bar stop control is hidden while nothing runs"
    );

    let spawned_task = service.update_in(cx, |service, window, cx| {
        service.spawn_task(
            long_running_task(),
            SharedString::from("run-ui-long-task"),
            window,
            cx,
        )
    });
    wait_until(cx, |cx| {
        service.read_with(cx, |service, _| {
            service.running_instance_count() == 1 && service.configurations().is_empty()
        })
    })
    .await;

    let mut stop_visible = false;
    for _ in 0..50 {
        widget_cx.run_until_parked();
        if widget_cx.debug_bounds("run-widget-stop").is_some() {
            stop_visible = true;
            break;
        }
        widget_cx
            .background_executor
            .timer(Duration::from_millis(20))
            .await;
    }
    assert!(
        stop_visible,
        "the title bar should expose stop for a running task even without run configurations"
    );
    service.update(cx, |service, cx| {
        let ids: Vec<u64> = service.instances().iter().map(|instance| instance.id).collect();
        for id in ids {
            service.stop_instance(id, cx);
        }
    });
    cx.run_until_parked();
    drop(spawned_task);
}

#[test]
fn invalid_recent_configurations_are_not_offered() {
    let alpha = parse_one(json!({ "label": "alpha", "command": "echo" }));
    let beta = parse_one(json!({ "label": "beta", "command": "echo" }));
    let recent = vec![
        SharedString::from("deleted"),
        SharedString::from("beta"),
        SharedString::from("alpha"),
    ];
    let live = crate::widget::live_recent_configurations(recent, &[alpha, beta]);
    assert_eq!(
        live,
        vec![SharedString::from("beta"), SharedString::from("alpha")]
    );
}

#[gpui::test]
async fn invalid_environment_input_stays_dirty_and_confirm_reports_an_error(
    cx: &mut TestAppContext,
) {
    cx.executor().allow_parking();
    init_test(cx);

    let fs = FakeFs::new(cx.executor());
    let worktree_root = path!("/worktrees/sample");
    let original = serde_json::to_string(&json!([
        { "label": "alpha", "command": "echo" }
    ]))
    .expect("run.json should serialize");
    fs.insert_tree(
        &worktree_root,
        json!({ ".zed": { "run.json": original.clone() } }),
    )
    .await;
    let (_multi_workspace, workspace, service, cx) = open_test_workspace(cx, fs.clone()).await;
    wait_until(cx, |cx| {
        service.read_with(cx, |service, _| service.configurations().len() == 1)
    })
    .await;
    workspace.update_in(cx, |workspace, window, cx| {
        RunConfigForm::show(workspace, service.clone(), None, window, cx);
    });
    let form = wait_for_run_config_form(cx, &workspace).await;
    form.read_with(cx, |form, cx| {
        assert!(!form.has_unsaved_changes(cx));
    });

    for invalid_input in ["FOO", "=bar"] {
        form.update_in(cx, |form, window, cx| {
            form.set_env_text_for_test(invalid_input, window, cx);
        });
        cx.run_until_parked();
        form.read_with(cx, |form, cx| {
            assert!(
                form.has_unsaved_changes(cx),
                "invalid environment input {invalid_input:?} must mark the form dirty"
            );
        });
        form.update_in(cx, |form, window, cx| form.confirm(window, cx));
        cx.run_until_parked();
        assert!(
            workspace.read_with(cx, |workspace, cx| {
                workspace.active_modal::<RunConfigForm>(cx).is_some()
            }),
            "confirm must keep the dialog open for {invalid_input:?}"
        );
        form.read_with(cx, |form, _| {
            assert!(
                form.displayed_error().is_some(),
                "confirm must surface the environment validation error for {invalid_input:?}"
            );
        });
    }
    assert_eq!(
        fs.write_count_for_path("/worktrees/sample/.zed/run.json"),
        0,
        "invalid environment input must never be written"
    );
    assert_eq!(
        fs.read_file_sync("/worktrees/sample/.zed/run.json")
            .expect("run.json should remain readable"),
        original.as_bytes()
    );
}

#[gpui::test]
async fn corrupt_run_json_keeps_the_form_open_on_confirm(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    init_test(cx);

    let fs = FakeFs::new(cx.executor());
    let worktree_root = path!("/worktrees/sample");
    let original = "[{ not valid json".to_string();
    fs.insert_tree(
        &worktree_root,
        json!({ ".zed": { "run.json": original.clone() } }),
    )
    .await;
    let (_multi_workspace, workspace, service, cx) = open_test_workspace(cx, fs.clone()).await;
    workspace.update_in(cx, |workspace, window, cx| {
        RunConfigForm::show(workspace, service.clone(), None, window, cx);
    });
    let form = wait_for_run_config_form(cx, &workspace).await;
    form.read_with(cx, |form, _| {
        assert!(form.load_error_message().is_some());
        assert_eq!(form.entry_count(), 0);
    });

    form.update_in(cx, |form, window, cx| form.confirm(window, cx));
    cx.run_until_parked();
    assert!(
        workspace.read_with(cx, |workspace, cx| {
            workspace.active_modal::<RunConfigForm>(cx).is_some()
        }),
        "confirm on a corrupt run.json must not dismiss the dialog"
    );
    form.read_with(cx, |form, _| {
        assert!(
            form.displayed_error().is_some(),
            "the parse error must stay visible after confirm"
        );
    });
    form.update_in(cx, |form, window, cx| form.apply(window, cx));
    cx.run_until_parked();
    assert!(
        workspace.read_with(cx, |workspace, cx| {
            workspace.active_modal::<RunConfigForm>(cx).is_some()
        }),
        "apply must keep the dialog open when saving is blocked"
    );
    assert_eq!(
        fs.write_count_for_path("/worktrees/sample/.zed/run.json"),
        0
    );
    assert_eq!(
        fs.read_file_sync("/worktrees/sample/.zed/run.json")
            .expect("run.json should still exist"),
        original.as_bytes()
    );
}

#[gpui::test]
async fn unreadable_run_json_blocks_saving_but_a_missing_file_is_an_empty_template(
    cx: &mut TestAppContext,
) {
    cx.executor().allow_parking();
    init_test(cx);

    let fs = FakeFs::new(cx.executor());
    let worktree_root = path!("/worktrees/sample");
    fs.insert_tree(&worktree_root, json!({ ".zed": { "run.json": null } }))
        .await;
    let (_multi_workspace, workspace, service, cx) = open_test_workspace(cx, fs.clone()).await;
    workspace.update_in(cx, |workspace, window, cx| {
        RunConfigForm::show(workspace, service.clone(), None, window, cx);
    });
    let form = wait_for_run_config_form(cx, &workspace).await;
    form.read_with(cx, |form, _| {
        let error = form
            .load_error_message()
            .expect("a read failure must surface its error");
        assert!(
            error.as_ref().contains("run.json"),
            "read error should identify the file: {error}"
        );
        assert_eq!(form.entry_count(), 0);
    });
    form.update_in(cx, |form, window, cx| form.confirm(window, cx));
    cx.run_until_parked();
    assert!(
        workspace.read_with(cx, |workspace, cx| {
            workspace.active_modal::<RunConfigForm>(cx).is_some()
        }),
        "confirm must keep the dialog open after a read failure"
    );
    form.update_in(cx, |form, window, cx| form.apply(window, cx));
    cx.run_until_parked();
    assert_eq!(
        fs.write_count_for_path("/worktrees/sample/.zed/run.json"),
        0,
        "an unreadable run.json must never be overwritten"
    );
    // Close the modal before checking the NotFound case in a fresh workspace.
    form.update(cx, |form, cx| form.dismiss(cx));
    cx.run_until_parked();
    assert!(workspace.read_with(cx, |workspace, cx| {
        workspace.active_modal::<RunConfigForm>(cx).is_none()
    }));
    drop(_multi_workspace);
    drop(workspace);
    drop(service);

    let fs = FakeFs::new(cx.executor());
    fs.insert_tree(&worktree_root, json!({ ".zed": {} })).await;
    let (_multi_workspace, workspace, service, cx) = open_test_workspace(cx, fs.clone()).await;
    wait_until(cx, |cx| {
        service.read_with(cx, |service, _| service.configurations().is_empty())
    })
    .await;
    workspace.update_in(cx, |workspace, window, cx| {
        RunConfigForm::show(workspace, service.clone(), None, window, cx);
    });
    let form = wait_for_run_config_form(cx, &workspace).await;
    form.read_with(cx, |form, _| {
        assert!(
            form.load_error_message().is_none(),
            "only NotFound should be treated as an empty run.json"
        );
        assert_eq!(form.entry_count(), 0);
    });
    form.update_in(cx, |form, window, cx| {
        form.add_entry(RunType::Command, window, cx);
        form.set_label_and_command_for_test("fresh", "echo", window, cx);
        form.confirm(window, cx);
    });
    wait_until(cx, |cx| {
        workspace.read_with(cx, |workspace, cx| {
            workspace.active_modal::<RunConfigForm>(cx).is_none()
        })
    })
    .await;
    let content = fs
        .read_file_sync("/worktrees/sample/.zed/run.json")
        .expect("a missing run.json should become writable");
    let values: Vec<serde_json::Value> =
        serde_json::from_slice(&content).expect("saved run.json should be valid JSON");
    assert_eq!(values.len(), 1);
    assert_eq!(values[0]["label"], "fresh");
}

#[gpui::test]
async fn debug_config_modal_rejects_corrupt_json_and_preserves_the_file(
    cx: &mut TestAppContext,
) {
    cx.executor().allow_parking();
    init_test(cx);

    let fs = FakeFs::new(cx.executor());
    let worktree_root = path!("/worktrees/sample");
    let original = "[{ not valid json".to_string();
    fs.insert_tree(
        &worktree_root,
        json!({ ".zed": { "debug.json": original.clone() } }),
    )
    .await;
    let (_multi_workspace, workspace, _service, cx) = open_test_workspace(cx, fs.clone()).await;
    workspace.update_in(cx, |workspace, window, cx| {
        DebugConfigModal::show(workspace, window, cx);
    });
    let modal = wait_for_debug_config_modal(cx, &workspace).await;
    modal.read_with(cx, |modal, _| {
        assert!(modal.load_error_message().is_some());
        assert!(modal.displayed_error().is_some());
        assert_eq!(modal.entry_count(), 0);
    });
    modal.update_in(cx, |modal, window, cx| modal.save_for_test(window, cx));
    cx.run_until_parked();
    assert!(
        workspace.read_with(cx, |workspace, cx| {
            workspace.active_modal::<DebugConfigModal>(cx).is_some()
        }),
        "the modal must stay open after refusing to save"
    );
    assert_eq!(
        fs.write_count_for_path("/worktrees/sample/.zed/debug.json"),
        0
    );
    assert_eq!(
        fs.read_file_sync("/worktrees/sample/.zed/debug.json")
            .expect("debug.json should still exist"),
        original.as_bytes()
    );
}

#[gpui::test]
async fn debug_config_modal_rejects_non_array_json(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    init_test(cx);

    let fs = FakeFs::new(cx.executor());
    let worktree_root = path!("/worktrees/sample");
    let original = "{\"label\":\"not-an-array\"}".to_string();
    fs.insert_tree(
        &worktree_root,
        json!({ ".zed": { "debug.json": original.clone() } }),
    )
    .await;
    let (_multi_workspace, workspace, _service, cx) = open_test_workspace(cx, fs.clone()).await;
    workspace.update_in(cx, |workspace, window, cx| {
        DebugConfigModal::show(workspace, window, cx);
    });
    let modal = wait_for_debug_config_modal(cx, &workspace).await;
    modal.read_with(cx, |modal, _| {
        assert!(modal.load_error_message().is_some());
        assert_eq!(modal.entry_count(), 0);
    });
    modal.update_in(cx, |modal, window, cx| modal.save_for_test(window, cx));
    cx.run_until_parked();
    assert_eq!(
        fs.write_count_for_path("/worktrees/sample/.zed/debug.json"),
        0
    );
    assert_eq!(
        fs.read_file_sync("/worktrees/sample/.zed/debug.json")
            .expect("debug.json should still exist"),
        original.as_bytes()
    );
}

#[gpui::test]
async fn debug_config_modal_blocks_unreadable_file_and_allows_a_missing_one(
    cx: &mut TestAppContext,
) {
    cx.executor().allow_parking();
    init_test(cx);

    let fs = FakeFs::new(cx.executor());
    let worktree_root = path!("/worktrees/sample");
    fs.insert_tree(&worktree_root, json!({ ".zed": { "debug.json": null } }))
        .await;
    let (_multi_workspace, workspace, _service, cx) = open_test_workspace(cx, fs.clone()).await;
    workspace.update_in(cx, |workspace, window, cx| {
        DebugConfigModal::show(workspace, window, cx);
    });
    let modal = wait_for_debug_config_modal(cx, &workspace).await;
    modal.read_with(cx, |modal, _| {
        let error = modal
            .load_error_message()
            .expect("a read failure must be reported");
        assert!(
            error.as_ref().contains("debug.json"),
            "read error should identify the file: {error}"
        );
        assert_eq!(modal.entry_count(), 0);
    });
    modal.update_in(cx, |modal, window, cx| modal.save_for_test(window, cx));
    cx.run_until_parked();
    assert!(
        workspace.read_with(cx, |workspace, cx| {
            workspace.active_modal::<DebugConfigModal>(cx).is_some()
        }),
        "the modal must stay open after refusing to save"
    );
    assert_eq!(
        fs.write_count_for_path("/worktrees/sample/.zed/debug.json"),
        0
    );

    modal.update_in(cx, |modal, window, cx| {
        modal.close_for_test(window, cx);
    });
    cx.run_until_parked();
    // A different workspace whose debug.json is simply absent still opens with
    // the empty template entry.
    let missing_fs = FakeFs::new(cx.executor());
    let missing_root = path!("/worktrees/missing-debug");
    missing_fs
        .insert_tree(&missing_root, json!({ ".zed": {} }))
        .await;
    let project = Project::test(missing_fs, [missing_root.as_ref()], cx).await;
    let (missing_workspace_window, missing_cx) =
        cx.add_window_view(|window, cx| MultiWorkspace::test_new(project, window, cx));
    let missing_workspace = missing_workspace_window.read_with(missing_cx, |multi, _| {
        multi.workspace().clone()
    });
    missing_workspace.update_in(missing_cx, |workspace, window, cx| {
        DebugConfigModal::show(workspace, window, cx);
    });
    let modal = wait_for_debug_config_modal(missing_cx, &missing_workspace).await;
    modal.read_with(missing_cx, |modal, _| {
        assert!(modal.load_error_message().is_none());
        assert_eq!(modal.entry_count(), 1);
    });
}

#[gpui::test]
async fn stale_script_and_module_results_do_not_overwrite_the_new_selection(
    cx: &mut TestAppContext,
) {
    cx.executor().allow_parking();
    init_test(cx);

    let fs = FakeFs::new(cx.executor());
    let (_multi_workspace, workspace, service, cx) = open_test_workspace(cx, fs.clone()).await;
    let storage = ControlledStorage::new(fs.clone());

    let scripts_content = serde_json::to_string(&json!([
        {
            "label": "alpha",
            "type": "npm",
            "package_json": "alpha/package.json",
            "script": "dev"
        },
        {
            "label": "beta",
            "type": "npm",
            "package_json": "beta/package.json",
            "script": "build"
        }
    ]))
    .expect("run.json should serialize");
    let form = open_run_config_form_entity(
        cx,
        &workspace,
        service.clone(),
        storage.clone(),
        &scripts_content,
    );
    form.update_in(cx, |form, window, cx| {
        form.reload_scripts(window, cx);
    });
    cx.run_until_parked();
    let alpha_load = storage.pending_load("alpha/package.json");
    form.update(cx, |form, cx| form.select_entry(1, cx));
    alpha_load.release(Ok(
        r#"{"scripts":{"alpha-only":"echo alpha","other":"echo other"}}"#.to_string(),
    ));
    pump_background_tasks(cx).await;
    form.read_with(cx, |form, _| {
        assert!(
            form.scripts_for_test().is_empty(),
            "a late result for the previous configuration must be ignored"
        );
        assert!(form.scripts_error_for_test().is_none());
    });

    form.update_in(cx, |form, window, cx| {
        form.reload_scripts(window, cx);
    });
    cx.run_until_parked();
    let beta_load = storage.pending_load("beta/package.json");
    beta_load.release(Ok(r#"{"scripts":{"build":"echo build"}}"#.to_string()));
    wait_until(cx, |cx| {
        form.read_with(cx, |form, _| {
            form.scripts_for_test()
                .iter()
                .any(|script| script.as_ref() == "build")
        })
    })
    .await;

    // Two refreshes in the same configuration: only the newest generation may land.
    form.update_in(cx, |form, window, cx| form.reload_scripts(window, cx));
    cx.run_until_parked();
    let older_beta_load = storage.pending_load("beta/package.json");
    form.update_in(cx, |form, window, cx| form.reload_scripts(window, cx));
    cx.run_until_parked();
    let newer_beta_load = storage.pending_load("beta/package.json");
    older_beta_load.release(Ok(r#"{"scripts":{"stale":"echo stale"}}"#.to_string()));
    pump_background_tasks(cx).await;
    form.read_with(cx, |form, _| {
        let scripts: Vec<&str> = form
            .scripts_for_test()
            .iter()
            .map(|script| script.as_ref())
            .collect();
        assert_eq!(scripts, vec!["build"]);
    });
    newer_beta_load.release(Ok(r#"{"scripts":{"fresh":"echo fresh"}}"#.to_string()));
    wait_until(cx, |cx| {
        form.read_with(cx, |form, _| {
            form.scripts_for_test()
                .iter()
                .any(|script| script.as_ref() == "fresh")
        })
    })
    .await;
    form.read_with(cx, |form, _| {
        let scripts: Vec<&str> = form
            .scripts_for_test()
            .iter()
            .map(|script| script.as_ref())
            .collect();
        assert_eq!(scripts, vec!["fresh"]);
    });
    form.update(cx, |form, cx| form.dismiss(cx));
    cx.run_until_parked();

    let modules_content = serde_json::to_string(&json!([
        {
            "label": "alpha",
            "type": "spring_boot",
            "maven_root": "alpha-svc"
        },
        {
            "label": "beta",
            "type": "spring_boot",
            "maven_root": "beta-svc"
        }
    ]))
    .expect("run.json should serialize");
    let form = open_run_config_form_entity(
        cx,
        &workspace,
        service.clone(),
        storage.clone(),
        &modules_content,
    );
    form.update_in(cx, |form, window, cx| form.reload_modules(window, cx));
    wait_until(cx, |cx| {
        cx.run_until_parked();
        storage.has_pending_scan("alpha-svc")
    })
    .await;
    let alpha_scan = storage.pending_scan("alpha-svc");
    form.update(cx, |form, cx| form.select_entry(1, cx));
    alpha_scan.release(Ok(vec![SharedString::from("alpha-module")]));
    pump_background_tasks(cx).await;
    form.read_with(cx, |form, _| {
        assert!(
            form.modules_for_test().is_empty(),
            "a late module scan for the previous configuration must be ignored"
        );
        assert!(form.modules_error_for_test().is_none());
    });

    form.update_in(cx, |form, window, cx| form.reload_modules(window, cx));
    wait_until(cx, |cx| {
        cx.run_until_parked();
        storage.has_pending_scan("beta-svc")
    })
    .await;
    let beta_scan = storage.pending_scan("beta-svc");
    beta_scan.release(Ok(vec![SharedString::from("beta-module")]));
    wait_until(cx, |cx| {
        form.read_with(cx, |form, _| {
            form.modules_for_test()
                .iter()
                .any(|module| module.as_ref() == "beta-module")
        })
    })
    .await;
    form.read_with(cx, |form, _| {
        let modules: Vec<&str> = form
            .modules_for_test()
            .iter()
            .map(|module| module.as_ref())
            .collect();
        assert_eq!(modules, vec!["beta-module"]);
    });
    form.update(cx, |form, cx| form.dismiss(cx));
    cx.run_until_parked();
}

#[gpui::test]
async fn run_config_form_serializes_saves_while_a_write_is_in_flight(
    cx: &mut TestAppContext,
) {
    cx.executor().allow_parking();
    init_test(cx);

    let fs = FakeFs::new(cx.executor());
    let worktree_root = path!("/worktrees/sample");
    let original = serde_json::to_string(&json!([
        { "label": "alpha", "command": "echo" }
    ]))
    .expect("run.json should serialize");
    fs.insert_tree(
        &worktree_root,
        json!({ ".zed": { "run.json": original.clone() } }),
    )
    .await;
    let (_multi_workspace, workspace, service, cx) = open_test_workspace(cx, fs.clone()).await;
    wait_until(cx, |cx| {
        service.read_with(cx, |service, _| service.configurations().len() == 1)
    })
    .await;
    let storage = ControlledStorage::new(fs.clone());
    let form = open_run_config_form_entity(
        cx,
        &workspace,
        service.clone(),
        storage.clone(),
        &original,
    );
    form.update_in(cx, |form, window, cx| {
        form.duplicate_selected(window, cx);
        form.apply(window, cx);
    });
    cx.run_until_parked();
    assert!(form.read_with(cx, |form, _| form.is_saving()));
    assert_eq!(storage.write_request_count(), 1);
    assert!(
        write_lane_is_registered_for_test(&service),
        "the write lane must be registered while the save is in flight"
    );

    form.update_in(cx, |form, window, cx| {
        form.apply(window, cx);
        form.confirm(window, cx);
    });
    cx.run_until_parked();
    assert_eq!(
        storage.write_request_count(),
        1,
        "apply and confirm must not start another write while one is in flight"
    );
    assert!(form.read_with(cx, |form, _| form.is_saving()));
    assert_eq!(
        fs.write_count_for_path("/worktrees/sample/.zed/run.json"),
        0
    );

    storage.pending_write(0).release(Ok(()));
    wait_until(cx, |cx| {
        form.read_with(cx, |form, _| !form.is_saving())
    })
    .await;
    assert!(
        !write_lane_is_registered_for_test(&service),
        "the write lane must be removed after the completed save"
    );
    form.read_with(cx, |form, cx| {
        assert!(!form.has_unsaved_changes(cx));
    });
    let content = fs
        .read_file_sync("/worktrees/sample/.zed/run.json")
        .expect("the first save should write run.json");
    let values: Vec<serde_json::Value> =
        serde_json::from_slice(&content).expect("saved run.json should be valid JSON");
    assert_eq!(values.len(), 2);
    assert_eq!(values[1]["label"], "alpha (2)");
    assert_eq!(storage.write_request_count(), 1);

    form.update_in(cx, |form, window, cx| {
        form.duplicate_selected(window, cx);
        form.confirm(window, cx);
    });
    cx.run_until_parked();
    assert_eq!(storage.write_request_count(), 2);
    assert!(form.read_with(cx, |form, _| form.is_saving()));
    assert!(write_lane_is_registered_for_test(&service));
    storage.pending_write(1).release(Ok(()));
    wait_until(cx, |cx| {
        form.read_with(cx, |form, _| !form.is_saving())
    })
    .await;
    assert!(
        !write_lane_is_registered_for_test(&service),
        "the second completed save must also release its write lane"
    );
    let content = fs
        .read_file_sync("/worktrees/sample/.zed/run.json")
        .expect("the second save should write run.json");
    let values: Vec<serde_json::Value> =
        serde_json::from_slice(&content).expect("saved run.json should be valid JSON");
    assert_eq!(values.len(), 3);
    form.read_with(cx, |form, cx| {
        assert!(!form.has_unsaved_changes(cx));
    });
    form.update(cx, |form, cx| form.dismiss(cx));
    cx.run_until_parked();
}

#[gpui::test]
async fn save_finishing_after_cancel_still_reloads_the_service(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    init_test(cx);

    let fs = FakeFs::new(cx.executor());
    let worktree_root = path!("/worktrees/sample");
    let original = serde_json::to_string(&json!([
        { "label": "alpha", "command": "echo" }
    ]))
    .expect("run.json should serialize");
    fs.insert_tree(
        &worktree_root,
        json!({ ".zed": { "run.json": original.clone() } }),
    )
    .await;
    let (_multi_workspace, workspace, service, cx) = open_test_workspace(cx, fs.clone()).await;
    wait_until(cx, |cx| {
        service.read_with(cx, |service, _| service.configurations().len() == 1)
    })
    .await;
    let storage = ControlledStorage::new(fs.clone());
    let form = open_run_config_form_entity(
        cx,
        &workspace,
        service.clone(),
        storage.clone(),
        &original,
    );
    form.update_in(cx, |form, window, cx| {
        form.duplicate_selected(window, cx);
        form.apply(window, cx);
    });
    cx.run_until_parked();
    assert!(form.read_with(cx, |form, _| form.is_saving()));
    assert_eq!(storage.write_request_count(), 1);

    form.update(cx, |form, cx| form.dismiss(cx));
    drop(form);
    cx.run_until_parked();

    // Keep file-watcher events out of this assertion so it only passes when the
    // save completion itself reloads the service through its strong handle.
    fs.pause_events();
    storage.pending_write(0).release(Ok(()));
    wait_until(cx, |cx| {
        service.read_with(cx, |service, _| service.configurations().len() == 2)
    })
    .await;
    service.read_with(cx, |service, _| {
        let labels: Vec<String> = service
            .configurations()
            .iter()
            .map(|configuration| configuration.label().to_string())
            .collect();
        assert_eq!(labels, vec!["alpha", "alpha (2)"]);
    });
    let content = fs
        .read_file_sync("/worktrees/sample/.zed/run.json")
        .expect("the write should have completed");
    let values: Vec<serde_json::Value> =
        serde_json::from_slice(&content).expect("saved run.json should be valid JSON");
    assert_eq!(values.len(), 2);
}

#[gpui::test]
async fn run_config_placeholders_use_translated_text(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    init_test(cx);
    let _ = i18n::init("zh-CN");

    let fs = FakeFs::new(cx.executor());
    let worktree_root = path!("/worktrees/sample");
    fs.insert_tree(&worktree_root, json!({ ".zed": { "run.json": "[]" } }))
        .await;
    let (_multi_workspace, workspace, service, cx) = open_test_workspace(cx, fs.clone()).await;
    workspace.update_in(cx, |workspace, window, cx| {
        RunConfigForm::show(workspace, service.clone(), None, window, cx);
    });
    let form = wait_for_run_config_form(cx, &workspace).await;
    form.update_in(cx, |form, window, cx| {
        form.add_entry(RunType::Command, window, cx);
    });
    cx.run_until_parked();
    let placeholders = form.update(cx, |form, cx| form.placeholder_texts_for_test(cx));
    let expected = vec![
        i18n::tr!("Name").to_string(),
        i18n::tr!("Command").to_string(),
        i18n::tr!("Arguments, one per line").to_string(),
        i18n::tr!("Working Directory").to_string(),
        i18n::tr!("KEY=VALUE, one per line").to_string(),
        i18n::tr!("Debug scenario name (optional)").to_string(),
        i18n::tr!("Command to run before launch (optional)").to_string(),
        i18n::tr!("package.json").to_string(),
        i18n::tr!("Script").to_string(),
        i18n::tr!("Maven root, e.g. ext-platform-server").to_string(),
        i18n::tr!("Module, e.g. jonter-admin").to_string(),
        i18n::tr!("Main class (optional)").to_string(),
        i18n::tr!("Profiles, comma separated").to_string(),
        i18n::tr!("System default (JAVA_HOME / PATH)").to_string(),
        i18n::tr!("JVM options").to_string(),
        i18n::tr!("Path to the packaged JAR").to_string(),
    ];
    assert_eq!(placeholders, expected);
    assert_eq!(placeholders[0], "名称");
    assert_eq!(placeholders[1], "命令");
    form.update(cx, |form, cx| form.dismiss(cx));
    cx.run_until_parked();
}

#[gpui::test]
async fn run_config_form_persists_the_selected_spring_boot_jdk(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    init_test(cx);

    let fs = FakeFs::new(cx.executor());
    let worktree_root = path!("/worktrees/sample");
    let run_json_path = "/worktrees/sample/.zed/run.json";
    let original = serde_json::to_string(&json!([{
        "label": "backend",
        "type": "spring_boot",
        "maven_root": "server",
        "module": "app",
        "jdk_path": "/opt/jdks/jdk-21",
        "jvm_options": "-Xmx1g"
    }]))
    .expect("run.json should serialize");
    fs.insert_tree(
        &worktree_root,
        json!({ ".zed": { "run.json": original.clone() } }),
    )
    .await;
    let (_multi_workspace, workspace, service, cx) =
        open_test_workspace(cx, fs.clone()).await;
    let storage = ControlledStorage::new(fs.clone());
    let root = PathBuf::from("/worktrees/sample");
    let path = PathBuf::from(run_json_path);
    workspace.update_in(cx, |workspace, window, cx| {
        RunConfigForm::show_for_test(
            workspace,
            service.clone(),
            storage.clone(),
            path.clone(),
            root.clone(),
            original.clone(),
            window,
            cx,
        );
    });
    let form = wait_for_run_config_form(cx, &workspace).await;
    cx.run_until_parked();
    form.read_with(cx, |form, cx| {
        assert_eq!(
            form.selected_jdk_path_for_test(cx).as_deref(),
            Some("/opt/jdks/jdk-21")
        );
    });

    form.update_in(cx, |form, window, cx| {
        form.set_jdk_path_text_for_test(" /opt/jdks/jdk-17 ", window, cx);
    });
    cx.run_until_parked();
    form.read_with(cx, |form, cx| {
        assert!(form.has_unsaved_changes(cx));
    });
    form.update_in(cx, |form, window, cx| {
        form.confirm(window, cx);
    });
    cx.run_until_parked();
    let write = storage.pending_write(0);
    write.release(Ok(()));
    wait_until(cx, |_| fs.write_count_for_path(run_json_path) == 1).await;
    let saved: Vec<serde_json::Value> = serde_json::from_slice(
        &fs.read_file_sync(run_json_path)
            .expect("saved run.json should be readable"),
    )
    .expect("saved run.json should be valid JSON");
    assert_eq!(saved[0]["jdk_path"], "/opt/jdks/jdk-17");
    assert_eq!(saved[0]["jvm_options"], "-Xmx1g");
    assert_eq!(saved[0]["module"], "app");
}

#[gpui::test]
async fn run_config_form_offers_discovered_jdks_and_applies_the_choice(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    init_test(cx);

    let fs = FakeFs::new(cx.executor());
    let (_multi_workspace, workspace, service, cx) =
        open_test_workspace(cx, fs.clone()).await;
    let storage = ControlledStorage::new(fs.clone());
    let root = PathBuf::from("/worktrees/sample");
    let path = root.join(".zed").join("run.json");
    let content = serde_json::to_string(&json!([{
        "label": "backend",
        "type": "spring_boot"
    }]))
    .expect("run.json should serialize");
    let jdks = vec![
        JdkInstallation {
            path: "/opt/jdks/jdk-21".to_string(),
            version: Some("21.0.9".to_string()),
        },
        JdkInstallation {
            path: "/opt/jdks/jdk-17".to_string(),
            version: None,
        },
    ];
    workspace.update_in(cx, |workspace, window, cx| {
        workspace.toggle_modal(window, cx, |window, cx| {
            RunConfigForm::new_for_test_with_jdks(
                path.clone(),
                root.clone(),
                storage.clone(),
                service.clone(),
                content.clone(),
                None,
                jdks.clone(),
                window,
                cx,
            )
        });
    });
    let form = wait_for_run_config_form(cx, &workspace).await;
    cx.run_until_parked();
    form.read_with(cx, |form, _| {
        assert_eq!(form.jdks_for_test().len(), 2);
        assert_eq!(
            form.jdks_for_test()[0].label().as_ref(),
            "JDK 21.0.9 · /opt/jdks/jdk-21"
        );
    });
    assert!(
        cx.debug_bounds("run-config-jdk-picker").is_some(),
        "the Spring Boot form should show the JDK picker"
    );
    let picker = cx
        .debug_bounds("run-config-jdk-picker")
        .expect("JDK picker should be laid out");
    cx.simulate_click(picker.center(), Modifiers::none());
    wait_until(cx, |cx| {
        cx.debug_bounds("MENU_ITEM-JDK 21.0.9 · /opt/jdks/jdk-21")
            .is_some()
    })
    .await;
    let entry = cx
        .debug_bounds("MENU_ITEM-JDK 21.0.9 · /opt/jdks/jdk-21")
        .expect("discovered JDKs should be listed in the menu");
    cx.simulate_click(entry.center(), Modifiers::none());
    cx.run_until_parked();
    form.read_with(cx, |form, cx| {
        assert_eq!(
            form.selected_jdk_path_for_test(cx).as_deref(),
            Some("/opt/jdks/jdk-21")
        );
    });
    form.update(cx, |form, cx| form.dismiss(cx));
    cx.run_until_parked();
}

#[gpui::test]
async fn reload_scripts_clears_old_candidates_for_changed_key_and_on_failure(
    cx: &mut TestAppContext,
) {
    cx.executor().allow_parking();
    init_test(cx);

    let fs = FakeFs::new(cx.executor());
    let (_multi_workspace, workspace, service, cx) = open_test_workspace(cx, fs.clone()).await;
    let storage = ControlledStorage::new(fs.clone());
    let root = PathBuf::from("/worktrees/sample");
    let path = root.join(".zed").join("run.json");
    let content = serde_json::to_string(&json!([
        {
            "label": "alpha",
            "type": "npm",
            "package_json": "alpha/package.json",
            "script": "alpha-dev"
        },
        {
            "label": "beta",
            "type": "npm",
            "package_json": "beta/package.json",
            "script": "build"
        }
    ]))
    .expect("run.json should serialize");
    workspace.update_in(cx, |workspace, window, cx| {
        RunConfigForm::show_for_test(
            workspace,
            service.clone(),
            storage.clone(),
            path.clone(),
            root.clone(),
            content.clone(),
            window,
            cx,
        );
    });
    let form = wait_for_run_config_form(cx, &workspace).await;
    cx.run_until_parked();
    form.read_with(cx, |form, _| {
        assert!(form.scripts_for_test().is_empty());
    });
    assert!(cx.debug_bounds("run-config-script-menu").is_none());

    form.update_in(cx, |form, window, cx| form.reload_scripts(window, cx));
    cx.run_until_parked();
    let alpha_load = storage.pending_load("alpha/package.json");
    alpha_load.release(Ok(
        r#"{"scripts":{"alpha-dev":"echo alpha"}}"#.to_string(),
    ));
    wait_until(cx, |cx| {
        let loaded = form.read_with(cx, |form, _| {
            form.scripts_for_test()
                .iter()
                .any(|script| script.as_ref() == "alpha-dev")
        });
        loaded && cx.debug_bounds("run-config-script-menu").is_some()
    })
    .await;
    form.read_with(cx, |form, _| {
        assert!(form.scripts_error_for_test().is_none());
    });

    form.update(cx, |form, cx| form.select_entry(1, cx));
    cx.run_until_parked();
    form.read_with(cx, |form, cx| {
        assert!(
            form.scripts_for_test().is_empty(),
            "switching to beta must clear alpha scripts"
        );
        assert!(form.scripts_error_for_test().is_none());
        assert_eq!(
            form.selected_script_and_module_text_for_test(cx).0,
            "build"
        );
    });
    assert!(
        cx.debug_bounds("run-config-script-menu").is_none(),
        "the candidate menu must not render for beta before its scripts are loaded"
    );

    form.update_in(cx, |form, window, cx| form.reload_scripts(window, cx));
    cx.run_until_parked();
    let beta_load = storage.pending_load("beta/package.json");
    pump_background_tasks(cx).await;
    form.read_with(cx, |form, cx| {
        assert!(
            form.scripts_for_test().is_empty(),
            "a pending load must not resurrect alpha scripts"
        );
        assert!(form.scripts_error_for_test().is_none());
        assert_eq!(
            form.selected_script_and_module_text_for_test(cx).0,
            "build"
        );
    });
    assert!(
        cx.debug_bounds("run-config-script-menu").is_none(),
        "the candidate menu stays hidden while beta is loading"
    );

    beta_load.release(Err(anyhow::anyhow!("beta package.json is unreadable")));
    wait_until(cx, |cx| {
        form.read_with(cx, |form, _| form.scripts_error_for_test().is_some())
    })
    .await;
    cx.run_until_parked();
    form.read_with(cx, |form, cx| {
        assert!(
            form.scripts_for_test().is_empty(),
            "a failed load must leave no alpha candidates behind"
        );
        assert!(form.scripts_error_for_test().is_some());
        assert_eq!(
            form.selected_script_and_module_text_for_test(cx).0,
            "build",
            "stale alpha candidates must never be selected into beta"
        );
    });
    assert!(
        cx.debug_bounds("run-config-script-menu").is_none(),
        "the error state must hide the candidates menu"
    );
    form.update(cx, |form, cx| form.dismiss(cx));
    cx.run_until_parked();
}

#[gpui::test]
async fn reload_modules_clears_old_candidates_for_changed_key_and_on_failure(
    cx: &mut TestAppContext,
) {
    cx.executor().allow_parking();
    init_test(cx);

    let fs = FakeFs::new(cx.executor());
    let (_multi_workspace, workspace, service, cx) = open_test_workspace(cx, fs.clone()).await;
    let storage = ControlledStorage::new(fs.clone());
    let root = PathBuf::from("/worktrees/sample");
    let path = root.join(".zed").join("run.json");
    let content = serde_json::to_string(&json!([
        {
            "label": "alpha",
            "type": "spring_boot",
            "maven_root": "alpha-svc",
            "module": "alpha-existing"
        },
        {
            "label": "beta",
            "type": "spring_boot",
            "maven_root": "beta-svc",
            "module": "beta-existing"
        }
    ]))
    .expect("run.json should serialize");
    workspace.update_in(cx, |workspace, window, cx| {
        RunConfigForm::show_for_test(
            workspace,
            service.clone(),
            storage.clone(),
            path.clone(),
            root.clone(),
            content.clone(),
            window,
            cx,
        );
    });
    let form = wait_for_run_config_form(cx, &workspace).await;
    cx.run_until_parked();
    form.read_with(cx, |form, _| {
        assert!(form.modules_for_test().is_empty());
    });
    assert!(cx.debug_bounds("run-config-module-menu").is_none());

    form.update_in(cx, |form, window, cx| form.reload_modules(window, cx));
    wait_until(cx, |cx| {
        cx.run_until_parked();
        storage.has_pending_scan("alpha-svc")
    })
    .await;
    let alpha_scan = storage.pending_scan("alpha-svc");
    alpha_scan.release(Ok(vec![SharedString::from("alpha-module")]));
    wait_until(cx, |cx| {
        let loaded = form.read_with(cx, |form, _| {
            form.modules_for_test()
                .iter()
                .any(|module| module.as_ref() == "alpha-module")
        });
        loaded && cx.debug_bounds("run-config-module-menu").is_some()
    })
    .await;
    form.read_with(cx, |form, _| {
        assert!(form.modules_error_for_test().is_none());
    });

    form.update(cx, |form, cx| form.select_entry(1, cx));
    cx.run_until_parked();
    form.read_with(cx, |form, cx| {
        assert!(
            form.modules_for_test().is_empty(),
            "switching to beta must clear alpha modules"
        );
        assert!(form.modules_error_for_test().is_none());
        assert_eq!(
            form.selected_script_and_module_text_for_test(cx).1,
            "beta-existing"
        );
    });
    assert!(
        cx.debug_bounds("run-config-module-menu").is_none(),
        "the module menu must not render for beta before its modules are loaded"
    );

    form.update_in(cx, |form, window, cx| form.reload_modules(window, cx));
    wait_until(cx, |cx| {
        cx.run_until_parked();
        storage.has_pending_scan("beta-svc")
    })
    .await;
    let beta_scan = storage.pending_scan("beta-svc");
    pump_background_tasks(cx).await;
    form.read_with(cx, |form, cx| {
        assert!(
            form.modules_for_test().is_empty(),
            "a pending scan must not resurrect alpha modules"
        );
        assert!(form.modules_error_for_test().is_none());
        assert_eq!(
            form.selected_script_and_module_text_for_test(cx).1,
            "beta-existing"
        );
    });
    assert!(
        cx.debug_bounds("run-config-module-menu").is_none(),
        "the module menu stays hidden while beta is scanning"
    );

    beta_scan.release(Err(anyhow::anyhow!("beta module scan failed")));
    wait_until(cx, |cx| {
        form.read_with(cx, |form, _| form.modules_error_for_test().is_some())
    })
    .await;
    cx.run_until_parked();
    form.read_with(cx, |form, cx| {
        assert!(
            form.modules_for_test().is_empty(),
            "a failed scan must leave no alpha modules behind"
        );
        assert!(form.modules_error_for_test().is_some());
        assert_eq!(
            form.selected_script_and_module_text_for_test(cx).1,
            "beta-existing",
            "stale alpha modules must never be selected into beta"
        );
    });
    assert!(
        cx.debug_bounds("run-config-module-menu").is_none(),
        "the error state must hide the module menu"
    );
    form.update(cx, |form, cx| form.dismiss(cx));
    cx.run_until_parked();
}

#[gpui::test]
async fn reload_scripts_clears_cached_candidates_when_the_selected_key_changes_and_fails(
    cx: &mut TestAppContext,
) {
    cx.executor().allow_parking();
    init_test(cx);

    let fs = FakeFs::new(cx.executor());
    let (_multi_workspace, workspace, service, cx) = open_test_workspace(cx, fs.clone()).await;
    let storage = ControlledStorage::new(fs.clone());
    let root = PathBuf::from("/worktrees/sample");
    let path = root.join(".zed").join("run.json");
    let content = serde_json::to_string(&json!([{
        "label": "alpha",
        "type": "npm",
        "package_json": "alpha/package.json",
        "script": "alpha-dev"
    }]))
    .expect("run.json should serialize");
    workspace.update_in(cx, |workspace, window, cx| {
        RunConfigForm::show_for_test(
            workspace,
            service.clone(),
            storage.clone(),
            path.clone(),
            root.clone(),
            content.clone(),
            window,
            cx,
        );
    });
    let form = wait_for_run_config_form(cx, &workspace).await;
    cx.run_until_parked();

    form.update_in(cx, |form, window, cx| form.reload_scripts(window, cx));
    cx.run_until_parked();
    let alpha_load = storage.pending_load("alpha/package.json");
    alpha_load.release(Ok(
        r#"{"scripts":{"alpha-dev":"echo alpha","alpha-other":"echo other"}}"#.to_string(),
    ));
    wait_until(cx, |cx| {
        let loaded = form.read_with(cx, |form, _| {
            form.scripts_for_test()
                .iter()
                .any(|script| script.as_ref() == "alpha-dev")
        });
        loaded && cx.debug_bounds("run-config-script-menu").is_some()
    })
    .await;
    assert!(storage.loads.lock().expect("loads lock").is_empty());

    // Change the selected entry's non-empty package.json key without reloading
    // yet: the cached alpha candidates no longer belong to this key.
    form.update_in(cx, |form, window, cx| {
        form.set_package_json_text_for_test("beta/package.json", window, cx);
    });
    cx.run_until_parked();
    assert!(
        cx.debug_bounds("run-config-script-menu").is_none(),
        "cached scripts for the old key must not offer a menu for the new key"
    );

    form.update_in(cx, |form, window, cx| form.reload_scripts(window, cx));
    cx.run_until_parked();
    let beta_load = storage.pending_load("beta/package.json");
    form.read_with(cx, |form, cx| {
        assert!(
            form.scripts_for_test().is_empty(),
            "starting a load for the new non-empty key must drop the cached alpha list"
        );
        assert!(form.scripts_error_for_test().is_none());
        assert_eq!(
            form.selected_script_and_module_text_for_test(cx).0,
            "alpha-dev"
        );
    });
    assert!(
        cx.debug_bounds("run-config-script-menu").is_none(),
        "no candidate menu may render while the new key is loading"
    );
    pump_background_tasks(cx).await;
    form.read_with(cx, |form, _| {
        assert!(form.scripts_for_test().is_empty());
    });

    beta_load.release(Err(anyhow::anyhow!("beta package.json is unreadable")));
    wait_until(cx, |cx| {
        form.read_with(cx, |form, _| form.scripts_error_for_test().is_some())
    })
    .await;
    cx.run_until_parked();
    form.read_with(cx, |form, cx| {
        assert!(
            form.scripts_for_test().is_empty(),
            "a failed reload for the new key must stay empty"
        );
        assert!(form.scripts_error_for_test().is_some());
        assert_eq!(
            form.selected_script_and_module_text_for_test(cx).0,
            "alpha-dev",
            "old alpha candidates must never be written into the beta-keyed field"
        );
    });
    assert!(
        cx.debug_bounds("run-config-script-menu").is_none(),
        "the failed reload must not resurrect the old candidates menu"
    );
    form.update(cx, |form, cx| form.dismiss(cx));
    cx.run_until_parked();
}

#[gpui::test]
async fn reload_modules_clears_cached_candidates_when_the_selected_key_changes_and_fails(
    cx: &mut TestAppContext,
) {
    cx.executor().allow_parking();
    init_test(cx);

    let fs = FakeFs::new(cx.executor());
    let (_multi_workspace, workspace, service, cx) = open_test_workspace(cx, fs.clone()).await;
    let storage = ControlledStorage::new(fs.clone());
    let root = PathBuf::from("/worktrees/sample");
    let path = root.join(".zed").join("run.json");
    let content = serde_json::to_string(&json!([{
        "label": "alpha",
        "type": "spring_boot",
        "maven_root": "alpha-svc",
        "module": "alpha-existing"
    }]))
    .expect("run.json should serialize");
    workspace.update_in(cx, |workspace, window, cx| {
        RunConfigForm::show_for_test(
            workspace,
            service.clone(),
            storage.clone(),
            path.clone(),
            root.clone(),
            content.clone(),
            window,
            cx,
        );
    });
    let form = wait_for_run_config_form(cx, &workspace).await;
    cx.run_until_parked();

    form.update_in(cx, |form, window, cx| form.reload_modules(window, cx));
    wait_until(cx, |cx| {
        cx.run_until_parked();
        storage.has_pending_scan("alpha-svc")
    })
    .await;
    let alpha_scan = storage.pending_scan("alpha-svc");
    alpha_scan.release(Ok(vec![SharedString::from("alpha-module")]));
    wait_until(cx, |cx| {
        let loaded = form.read_with(cx, |form, _| {
            form.modules_for_test()
                .iter()
                .any(|module| module.as_ref() == "alpha-module")
        });
        loaded && cx.debug_bounds("run-config-module-menu").is_some()
    })
    .await;

    // Change the selected entry's maven_root without reloading yet: the cached
    // alpha modules no longer belong to this key.
    form.update_in(cx, |form, window, cx| {
        form.set_maven_root_text_for_test("beta-svc", window, cx);
    });
    cx.run_until_parked();
    assert!(
        cx.debug_bounds("run-config-module-menu").is_none(),
        "cached modules for the old maven_root must not offer a menu for the new one"
    );

    form.update_in(cx, |form, window, cx| form.reload_modules(window, cx));
    wait_until(cx, |cx| {
        cx.run_until_parked();
        storage.has_pending_scan("beta-svc")
    })
    .await;
    let beta_scan = storage.pending_scan("beta-svc");
    pump_background_tasks(cx).await;
    form.read_with(cx, |form, cx| {
        assert!(
            form.modules_for_test().is_empty(),
            "starting a scan for the new key must drop the cached alpha modules"
        );
        assert!(form.modules_error_for_test().is_none());
        assert_eq!(
            form.selected_script_and_module_text_for_test(cx).1,
            "alpha-existing"
        );
    });
    assert!(
        cx.debug_bounds("run-config-module-menu").is_none(),
        "no module menu may render while the new key is scanning"
    );

    beta_scan.release(Err(anyhow::anyhow!("beta module scan failed")));
    wait_until(cx, |cx| {
        form.read_with(cx, |form, _| form.modules_error_for_test().is_some())
    })
    .await;
    cx.run_until_parked();
    form.read_with(cx, |form, cx| {
        assert!(
            form.modules_for_test().is_empty(),
            "a failed scan for the new key must stay empty"
        );
        assert!(form.modules_error_for_test().is_some());
        assert_eq!(
            form.selected_script_and_module_text_for_test(cx).1,
            "alpha-existing",
            "old alpha modules must never be written into the beta-keyed field"
        );
    });
    assert!(
        cx.debug_bounds("run-config-module-menu").is_none(),
        "the failed scan must not resurrect the old module menu"
    );
    form.update(cx, |form, cx| form.dismiss(cx));
    cx.run_until_parked();
}

#[gpui::test]
async fn editing_and_adding_during_a_save_keeps_the_new_changes_and_the_form_open(
    cx: &mut TestAppContext,
) {
    cx.executor().allow_parking();
    init_test(cx);

    let fs = FakeFs::new(cx.executor());
    let (_multi_workspace, workspace, service, cx) = open_test_workspace(cx, fs.clone()).await;
    let storage = ControlledStorage::new(fs.clone());
    let root = PathBuf::from("/worktrees/sample");
    let run_json_path = "/worktrees/sample/.zed/run.json";
    let path = PathBuf::from(run_json_path);
    let original = serde_json::to_string(&json!([
        { "label": "alpha", "command": "echo" }
    ]))
    .expect("run.json should serialize");
    fs.insert_tree(
        &root,
        json!({ ".zed": { "run.json": original.clone() } }),
    )
    .await;
    workspace.update_in(cx, |workspace, window, cx| {
        RunConfigForm::show_for_test(
            workspace,
            service.clone(),
            storage.clone(),
            path.clone(),
            root.clone(),
            original.clone(),
            window,
            cx,
        );
    });
    let form = wait_for_run_config_form(cx, &workspace).await;
    cx.run_until_parked();

    form.update_in(cx, |form, window, cx| {
        form.set_env_text_for_test("FIRST=1", window, cx);
        form.confirm(window, cx);
    });
    cx.run_until_parked();
    assert!(form.read_with(cx, |form, _| form.is_saving()));
    form.read_with(cx, |form, cx| {
        assert!(
            form.selected_env_read_only_for_test(cx),
            "editors must be read-only while the save is in flight"
        );
    });
    // Normal form mutations are rejected while saving.
    form.update_in(cx, |form, window, cx| {
        form.add_entry(RunType::Command, window, cx);
        form.duplicate_selected(window, cx);
        form.delete_selected(cx);
    });
    cx.run_until_parked();
    form.read_with(cx, |form, _| {
        assert_eq!(form.entry_count(), 1);
        assert!(form.is_saving());
    });

    // Simulate input and an add racing in after the save started (for example
    // an already-queued edit event). The completion must not discard or close it.
    form.update_in(cx, |form, window, cx| {
        form.edit_env_during_save_for_test("LATE=1", window, cx);
        form.append_entry_during_save_for_test(RunType::Command, window, cx);
        form.set_label_and_command_for_test("beta-new", "echo beta", window, cx);
    });
    cx.run_until_parked();
    form.read_with(cx, |form, cx| {
        assert_eq!(form.entry_count(), 2);
        assert_eq!(form.entry_labels_for_test(cx), vec!["alpha", "beta-new"]);
        assert_eq!(form.entry_env_texts_for_test(cx), vec!["LATE=1", ""]);
    });
    assert_eq!(storage.write_request_count(), 1);
    let first_write = storage.pending_write(0);
    first_write.release(Ok(()));
    wait_until(cx, |cx| {
        form.read_with(cx, |form, _| !form.is_saving())
    })
    .await;
    cx.run_until_parked();

    let active = workspace
        .read_with(cx, |workspace, cx| workspace.active_modal::<RunConfigForm>(cx))
        .expect("late edits must keep the form open instead of dismissing it");
    assert_eq!(active.entity_id(), form.entity_id());
    form.read_with(cx, |form, cx| {
        assert!(
            form.has_unsaved_changes(cx),
            "the edits made during the save must remain marked dirty"
        );
        assert_eq!(form.entry_count(), 2);
        assert_eq!(form.entry_labels_for_test(cx), vec!["alpha", "beta-new"]);
        assert_eq!(form.entry_env_texts_for_test(cx), vec!["LATE=1", ""]);
        assert!(
            !form.selected_env_read_only_for_test(cx),
            "editors must become editable again once the write completes"
        );
    });
    let first_saved: Vec<serde_json::Value> = serde_json::from_slice(
        &fs.read_file_sync(run_json_path)
            .expect("the first write should have landed"),
    )
    .expect("saved run.json should be valid JSON");
    assert_eq!(
        first_saved.len(),
        1,
        "the in-flight write only contains the snapshot captured before the late edits"
    );
    assert_eq!(first_saved[0]["label"], "alpha");
    assert_eq!(first_saved[0]["env"]["FIRST"], "1");
    assert!(first_saved[0]["env"].get("LATE").is_none());

    // The preserved V2 edits can now be saved; this write closes the form once clean.
    form.update_in(cx, |form, window, cx| form.confirm(window, cx));
    wait_until(cx, |_| storage.write_request_count() == 2).await;
    let second_write = storage.pending_write(1);
    second_write.release(Ok(()));
    wait_until(cx, |cx| {
        workspace.read_with(cx, |workspace, cx| {
            workspace.active_modal::<RunConfigForm>(cx).is_none()
        })
    })
    .await;
    let final_values: Vec<serde_json::Value> = serde_json::from_slice(
        &fs.read_file_sync(run_json_path)
            .expect("the second write should have landed"),
    )
    .expect("saved run.json should be valid JSON");
    assert_eq!(final_values.len(), 2);
    assert_eq!(final_values[0]["label"], "alpha");
    assert_eq!(final_values[0]["env"]["LATE"], "1");
    assert!(final_values[0]["env"].get("FIRST").is_none());
    assert_eq!(final_values[1]["label"], "beta-new");
    assert_eq!(final_values[1]["command"], "echo beta");
}

#[gpui::test]
async fn cancel_and_immediate_reopen_serializes_writes_without_out_of_order_overwrite(
    cx: &mut TestAppContext,
) {
    cx.executor().allow_parking();
    init_test(cx);

    let fs = FakeFs::new(cx.executor());
    let worktree_root = path!("/worktrees/sample");
    let run_json_path = "/worktrees/sample/.zed/run.json";
    let original = serde_json::to_string(&json!([
        { "label": "alpha", "command": "echo" }
    ]))
    .expect("run.json should serialize");
    fs.insert_tree(
        &worktree_root,
        json!({ ".zed": { "run.json": original.clone() } }),
    )
    .await;
    let (_multi_workspace, workspace, service, cx) = open_test_workspace(cx, fs.clone()).await;
    wait_until(cx, |cx| {
        service.read_with(cx, |service, _| service.configurations().len() == 1)
    })
    .await;
    let storage = ControlledStorage::new(fs.clone());
    let root = PathBuf::from("/worktrees/sample");
    let path = PathBuf::from(run_json_path);

    workspace.update_in(cx, |workspace, window, cx| {
        RunConfigForm::show_for_test(
            workspace,
            service.clone(),
            storage.clone(),
            path.clone(),
            root.clone(),
            original.clone(),
            window,
            cx,
        );
    });
    let first_form = wait_for_run_config_form(cx, &workspace).await;
    first_form.update_in(cx, |form, window, cx| {
        form.duplicate_selected(window, cx);
        form.confirm(window, cx);
    });
    cx.run_until_parked();
    assert!(first_form.read_with(cx, |form, _| form.is_saving()));
    assert_eq!(storage.write_request_count(), 1);
    assert!(write_lane_is_registered_for_test(&service));
    let first_write = storage.pending_write(0);

    // Cancel while the first write is still gated, then reopen immediately.
    first_form.update(cx, |form, cx| form.dismiss(cx));
    cx.run_until_parked();
    assert!(
        workspace
            .read_with(cx, |workspace, cx| workspace.active_modal::<RunConfigForm>(cx))
            .is_none(),
        "cancel should dismiss the first form"
    );
    drop(first_form);
    cx.run_until_parked();

    workspace.update_in(cx, |workspace, window, cx| {
        RunConfigForm::show_for_test(
            workspace,
            service.clone(),
            storage.clone(),
            path.clone(),
            root.clone(),
            original.clone(),
            window,
            cx,
        );
    });
    let second_form = wait_for_run_config_form(cx, &workspace).await;
    assert!(!second_form.read_with(cx, |form, _| form.is_saving()));
    second_form.update_in(cx, |form, window, cx| {
        form.set_label_and_command_for_test("beta-v2", "echo v2", window, cx);
        form.confirm(window, cx);
    });
    cx.run_until_parked();
    assert!(second_form.read_with(cx, |form, _| form.is_saving()));
    pump_background_tasks(cx).await;
    assert_eq!(
        storage.write_request_count(),
        1,
        "the reopened form's save must wait behind the in-flight write instead of starting concurrently"
    );
    assert_eq!(fs.write_count_for_path(run_json_path), 0);

    // Let the cancelled form's write finish first; only then may the new save start.
    first_write.release(Ok(()));
    wait_until(cx, |_| storage.write_request_count() == 2).await;
    assert!(
        write_lane_is_registered_for_test(&service),
        "the queued replacement save still owns its lane turn"
    );
    let second_write = storage.pending_write(1);
    wait_until(cx, |_| fs.write_count_for_path(run_json_path) == 1 && {
        let first_landed: Vec<serde_json::Value> = serde_json::from_slice(
            &fs.read_file_sync(run_json_path)
                .expect("first write should be readable"),
        )
        .expect("first write should be valid JSON");
        first_landed.len() == 2
    })
    .await;
    second_form.read_with(cx, |form, _| {
        assert!(
            form.is_saving(),
            "the reopened form is still waiting for its own write"
        );
    });
    assert!(
        workspace
            .read_with(cx, |workspace, cx| workspace.active_modal::<RunConfigForm>(cx))
            .is_some(),
        "the old form's completion must not dismiss the reopened form"
    );

    second_write.release(Ok(()));
    wait_until(cx, |cx| {
        workspace.read_with(cx, |workspace, cx| {
            workspace.active_modal::<RunConfigForm>(cx).is_none()
        })
    })
    .await;
    assert!(
        !write_lane_is_registered_for_test(&service),
        "the lane entry must be removed once the replacement save finishes"
    );
    let final_values: Vec<serde_json::Value> = serde_json::from_slice(
        &fs.read_file_sync(run_json_path)
            .expect("final write should be readable"),
    )
    .expect("final run.json should be valid JSON");
    assert_eq!(
        final_values.len(),
        1,
        "the newer form's snapshot must overwrite the cancelled form's older write"
    );
    assert_eq!(final_values[0]["label"], "beta-v2");
    assert_eq!(final_values[0]["command"], "echo v2");
    wait_until(cx, |cx| {
        service.read_with(cx, |service, _| {
            let labels: Vec<String> = service
                .configurations()
                .iter()
                .map(|configuration| configuration.label().to_string())
                .collect();
            labels == vec!["beta-v2"]
        })
    })
    .await;
}

#[gpui::test]
async fn write_lane_is_removed_after_a_failed_save_and_a_successful_retry(
    cx: &mut TestAppContext,
) {
    cx.executor().allow_parking();
    init_test(cx);

    let fs = FakeFs::new(cx.executor());
    let worktree_root = path!("/worktrees/sample");
    let run_json_path = "/worktrees/sample/.zed/run.json";
    let original = serde_json::to_string(&json!([
        { "label": "alpha", "command": "echo" }
    ]))
    .expect("run.json should serialize");
    fs.insert_tree(
        &worktree_root,
        json!({ ".zed": { "run.json": original.clone() } }),
    )
    .await;
    let (_multi_workspace, workspace, service, cx) = open_test_workspace(cx, fs.clone()).await;
    wait_until(cx, |cx| {
        service.read_with(cx, |service, _| service.configurations().len() == 1)
    })
    .await;
    let storage = ControlledStorage::new(fs.clone());
    let form = open_run_config_form_entity(
        cx,
        &workspace,
        service.clone(),
        storage.clone(),
        &original,
    );
    form.update_in(cx, |form, window, cx| {
        form.set_env_text_for_test("V=1", window, cx);
        form.confirm(window, cx);
    });
    cx.run_until_parked();
    assert!(form.read_with(cx, |form, _| form.is_saving()));
    assert!(write_lane_is_registered_for_test(&service));
    let failed_write = storage.pending_write(0);
    failed_write.release(Err(anyhow::anyhow!("disk full")));
    wait_until(cx, |cx| {
        form.read_with(cx, |form, _| !form.is_saving())
    })
    .await;
    cx.run_until_parked();
    form.read_with(cx, |form, cx| {
        assert!(form.displayed_error().is_some());
        assert!(
            form.has_unsaved_changes(cx),
            "a failed write must keep the form dirty for retry"
        );
    });
    assert!(
        !write_lane_is_registered_for_test(&service),
        "a failed write must remove its lane entry"
    );
    assert_eq!(fs.write_count_for_path(run_json_path), 0);

    form.update_in(cx, |form, window, cx| form.confirm(window, cx));
    wait_until(cx, |_| storage.write_request_count() == 2).await;
    assert!(
        write_lane_is_registered_for_test(&service),
        "the retry must register a fresh lane entry"
    );
    let retry_write = storage.pending_write(1);
    retry_write.release(Ok(()));
    wait_until(cx, |cx| {
        form.read_with(cx, |form, _| !form.is_saving())
    })
    .await;
    assert!(
        !write_lane_is_registered_for_test(&service),
        "the successful retry must also remove its lane entry"
    );
    let saved: Vec<serde_json::Value> = serde_json::from_slice(
        &fs.read_file_sync(run_json_path)
            .expect("the retry should have written run.json"),
    )
    .expect("saved run.json should be valid JSON");
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0]["env"]["V"], "1");
    form.update(cx, |form, cx| form.dismiss(cx));
    cx.run_until_parked();
}
