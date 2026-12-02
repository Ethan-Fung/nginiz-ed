use std::{sync::Arc, vec::Vec};

use gpui::{AppContext as _, TestAppContext};
use project::{FakeFs, Project, TaskContexts, TaskSourceKind, task_store::TaskStore};
use serde_json::json;
use util::path;
use workspace::{AppState, MultiWorkspace};

use crate::RunPanel;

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

async fn panel_target_labels(
    cx: &mut TestAppContext,
    tasks_json: serde_json::Value,
) -> Vec<String> {
    let fs = FakeFs::new(cx.executor());
    let worktree_root = path!("/worktrees/sample");
    let tasks_content = serde_json::to_string(&tasks_json).expect("tasks json should serialize");
    fs.insert_tree(
        worktree_root,
        json!({
            ".zed": {
                "tasks.json": tasks_content,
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

    let panel = workspace.update_in(cx, |workspace, window, cx| {
        RunPanel::new(workspace, window, cx)
    });
    let inventory = workspace.update_in(cx, |workspace, _, cx| {
        workspace
            .project()
            .read(cx)
            .task_store()
            .read(cx)
            .task_inventory()
            .cloned()
    });
    let task_contexts = workspace
        .update_in(cx, |workspace, window, cx| {
            tasks_ui::task_contexts(workspace, window, cx)
        })
        .await;
    panel.update_in(cx, |panel, window, cx| {
        panel.resolve_targets(inventory, Arc::new(task_contexts), window, cx);
    });
    cx.run_until_parked();

    panel.read_with(cx, |panel, _| {
        panel
            .targets
            .iter()
            .map(|target| target.label.clone())
            .collect::<Vec<_>>()
    })
}

#[gpui::test]
async fn lists_tasks_from_project_tasks_json(cx: &mut TestAppContext) {
    init_test(cx);
    let labels = panel_target_labels(
        cx,
        json!([
            { "label": "build backend", "command": "echo" },
            { "label": "run frontend", "command": "echo" },
        ]),
    )
    .await;
    assert_eq!(labels.len(), 2, "labels: {labels:?}");
    assert!(labels.iter().any(|label| label.contains("build backend")));
    assert!(labels.iter().any(|label| label.contains("run frontend")));
}

#[gpui::test]
async fn empty_tasks_json_lists_no_targets(cx: &mut TestAppContext) {
    init_test(cx);
    let labels = panel_target_labels(cx, json!([])).await;
    assert!(labels.is_empty(), "labels: {labels:?}");
}
#[gpui::test]
async fn run_panel_reports_running_and_stopped_task(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    init_test(cx);

    let fs = FakeFs::new(cx.executor());
    let worktree_root = path!("/worktrees/sample");
    fs.insert_tree(
        worktree_root,
        json!({
            ".zed": {
                "tasks.json": "[]",
            },
        }),
    )
    .await;

    let project = Project::test(fs, [worktree_root.as_ref()], cx).await;
    let window_handle = cx.add_window(|window, cx| MultiWorkspace::test_new(project, window, cx));
    let workspace = window_handle
        .update(cx, |multi_workspace, _, _| multi_workspace.workspace().clone())
        .expect("workspace should be readable");
    let cx = &mut gpui::VisualTestContext::from_window(window_handle.into(), cx);

    workspace.update_in(cx, |workspace, window, cx| {
        let terminal_panel = cx.new(|cx| {
            terminal_view::terminal_panel::TerminalPanel::new(workspace, window, cx)
        });
        workspace.add_panel(terminal_panel, window, cx);
    });

    let (command, args) = if cfg!(windows) {
        ("cmd.exe".to_string(), vec!["/C".to_string(), "echo".to_string()])
    } else {
        ("echo".to_string(), Vec::new())
    };
    let template = task::TaskTemplate {
        label: "echo task".to_string(),
        command,
        args,
        cwd: Some(std::env::temp_dir().to_string_lossy().into_owned()),
        ..Default::default()
    };
    let kind = TaskSourceKind::AbsPath {
        id_base: "test tasks".into(),
        abs_path: "C:/test/tasks.json".into(),
    };
    let resolved = TaskContexts::default()
        .resolve_task(&kind, &template)
        .expect("test task should resolve");
    let task_id = resolved.resolved.id.clone();

    let terminal_panel = workspace
        .read_with(cx, |workspace, cx| workspace.panel::<terminal_view::terminal_panel::TerminalPanel>(cx))
        .expect("terminal panel should be registered");
    terminal_panel
        .update_in(cx, |terminal_panel, window, cx| {
            terminal_panel.add_terminal_task(
                resolved.resolved.clone(),
                task::RevealStrategy::Never,
                window,
                cx,
            )
        })
        .await
        .expect("task terminal should spawn");
    cx.run_until_parked();

    let run_panel = workspace.update_in(cx, |workspace, window, cx| {
        crate::RunPanel::new(workspace, window, cx)
    });
    let status = run_panel.read_with(cx, |panel, cx| panel.statuses(cx).get(&task_id).copied());
    assert_eq!(status, Some(crate::TargetStatus::Running));

    run_panel.update_in(cx, |panel, _window, cx| panel.stop_target(&task_id, cx));
    let mut status = run_panel.read_with(cx, |panel, cx| panel.statuses(cx).get(&task_id).copied());
    for _ in 0..100 {
        if status != Some(crate::TargetStatus::Running) {
            break;
        }
        cx.background_executor
            .timer(std::time::Duration::from_millis(20))
            .await;
        cx.run_until_parked();
        status = run_panel.read_with(cx, |panel, cx| panel.statuses(cx).get(&task_id).copied());
    }
    assert_ne!(status, Some(crate::TargetStatus::Running));
}
