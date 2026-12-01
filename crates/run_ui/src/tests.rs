use std::{sync::Arc, vec::Vec};

use gpui::TestAppContext;
use project::{FakeFs, Project, task_store::TaskStore};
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
    let task_contexts = workspace
        .update_in(cx, |workspace, window, cx| {
            tasks_ui::task_contexts(workspace, window, cx)
        })
        .await;
    panel.update_in(cx, |panel, window, cx| {
        panel.refresh(Arc::new(task_contexts), window, cx);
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
