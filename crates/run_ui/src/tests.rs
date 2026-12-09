use std::{sync::Arc, time::Duration};

use gpui::{Modifiers, SharedString, TestAppContext, point, px};
use project::{FakeFs, Project, task_store::TaskStore};
use serde_json::json;
use util::path;
use workspace::{AppState, MultiWorkspace};

use crate::config_modal::{
    RunConfigForm, grouped_entry_indices, next_selection_after_delete, strip_copy_suffix,
    unique_copy_label,
};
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
        RunConfigForm::show(workspace, service, window, cx);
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
        RunConfigForm::show(workspace, service, window, cx);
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
        RunConfigForm::show(workspace, service, window, cx);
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