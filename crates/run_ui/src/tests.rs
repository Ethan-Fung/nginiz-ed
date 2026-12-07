use serde_json::json;

use crate::model::parse_run_configurations;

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