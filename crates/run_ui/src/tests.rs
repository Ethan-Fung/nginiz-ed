use std::{sync::Arc, time::Duration};

use gpui::{SharedString, TestAppContext};
use project::{FakeFs, Project, task_store::TaskStore};
use serde_json::json;
use util::path;
use workspace::{AppState, MultiWorkspace};

use crate::model::{RunType, parse_run_configurations};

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
        "before": "pnpm install"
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
fn spring_boot_maven_without_a_module_builds_and_runs_the_root_project() {
    let configuration = parse_one(json!({
        "label": "backend",
        "type": "spring_boot",
        "profiles": "dev",
        "build_before_run": true
    }));

    assert_eq!(
        configuration.command_line(),
        "mvn -DskipTests compile && mvn spring-boot:run \"-Dspring-boot.run.profiles=dev\""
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
        "build_before_run": true
    }));

    assert_eq!(configuration.run_type(), RunType::SpringBoot);
    assert_eq!(
        configuration.command_line(),
        "mvn -pl jonter-admin -am -DskipTests install && mvn -f jonter-admin/pom.xml spring-boot:run \"-Dspring-boot.run.profiles=dev\" \"-Dspring-boot.run.jvmArguments=-Xmx1g -Dfoo=bar\" \"-Dspring-boot.run.arguments=--file.encoding=UTF-8\""
    );
    assert_eq!(
        configuration.template().cwd.as_deref(),
        Some("$ZED_WORKTREE_ROOT/ext-platform-server")
    );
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
        "build_before_run": true
    }));

    assert_eq!(
        configuration.command_line(),
        "mvn -pl jonter-admin -am -DskipTests package && java -jar ext-platform-server/jonter-admin/target/ext-platform.jar --spring.profiles.active=dev"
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