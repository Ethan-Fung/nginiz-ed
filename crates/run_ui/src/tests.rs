use serde_json::json;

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
fn spring_boot_maven_configuration_assembles_maven_command() {
    let configuration = parse_one(json!({
        "label": "backend",
        "type": "spring_boot",
        "maven_root": "ext-platform-server",
        "module": "jonter-admin",
        "profiles": "dev",
        "jvm_options": "-Xmx1g -Dfoo=bar",
        "args": ["--file.encoding=UTF-8"]
    }));

    assert_eq!(configuration.run_type(), RunType::SpringBoot);
    assert_eq!(
        configuration.command_line(),
        "mvn -pl jonter-admin -am spring-boot:run -Dspring-boot.run.profiles=dev \"-Dspring-boot.run.jvmArguments=-Xmx1g -Dfoo=bar\" -Dspring-boot.run.arguments=--file.encoding=UTF-8"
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