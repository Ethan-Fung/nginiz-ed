use std::sync::Arc;

use anyhow::Result;
use collections::HashMap;
use gpui::{
    Action, App, AsyncWindowContext, Context, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement as _, IntoElement, ParentElement, Pixels, Render, SharedString,
    StatefulInteractiveElement as _, Styled, Task, WeakEntity, Window, div, px, rgb,
};
use project::task_inventory::{Inventory, TaskContexts, TaskSourceKind};
use task::{ResolvedTask, TaskId};
use terminal::TaskStatus;
use terminal_view::{TerminalView, terminal_panel::TerminalPanel};
use ui::{Button, Label, prelude::*};
use util::ResultExt;
use workspace::{
    Pane, Workspace,
    dock::{DockPosition, Panel, PanelEvent},
};
use zed_actions::Spawn;

mod config_modal;
mod debug_config_modal;

#[cfg(test)]
mod tests;

gpui::actions!(
    run_ui,
    [Toggle, OpenPanel, Refresh, EditConfigurations, EditDebugConfigurations]
);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum TargetStatus {
    Idle,
    Running,
    Succeeded,
    Failed,
    Unknown,
}

impl TargetStatus {
    fn rank(self) -> u8 {
        match self {
            TargetStatus::Idle => 0,
            TargetStatus::Unknown => 1,
            TargetStatus::Succeeded => 2,
            TargetStatus::Failed => 3,
            TargetStatus::Running => 4,
        }
    }

    fn merge(self, other: TargetStatus) -> TargetStatus {
        if self.rank() >= other.rank() {
            self
        } else {
            other
        }
    }

    fn label(self) -> &'static str {
        match self {
            TargetStatus::Idle => "未运行",
            TargetStatus::Running => "运行中",
            TargetStatus::Succeeded => "已结束",
            TargetStatus::Failed => "失败",
            TargetStatus::Unknown => "未知",
        }
    }

    fn color(self) -> gpui::Rgba {
        match self {
            TargetStatus::Idle => rgb(0x6b7280),
            TargetStatus::Running => rgb(0x2ecc71),
            TargetStatus::Succeeded => rgb(0x60a5fa),
            TargetStatus::Failed => rgb(0xef4444),
            TargetStatus::Unknown => rgb(0xf59e0b),
        }
    }
}

struct Target {
    task_id: TaskId,
    label: String,
    command: String,
}

/// Bottom-docked list of run targets with per-target start/stop/restart controls.
pub struct RunPanel {
    workspace: WeakEntity<Workspace>,
    focus_handle: FocusHandle,
    targets: Vec<Target>,
    selected: Option<TaskId>,
    refreshing: bool,
    error: Option<SharedString>,
    position: DockPosition,
    is_zoomed: bool,
}

impl RunPanel {
    pub fn load(
        workspace: WeakEntity<Workspace>,
        cx: &mut AsyncWindowContext,
    ) -> Task<Result<Entity<Self>>> {
        cx.spawn(async move |cx| {
            workspace.update_in(cx, |workspace, window, cx| RunPanel::new(workspace, window, cx))
        })
    }

    fn new(
        workspace: &Workspace,
        _window: &mut Window,
        cx: &mut Context<Workspace>,
    ) -> Entity<Self> {
        cx.new(|cx| Self {
            workspace: workspace.weak_handle(),
            focus_handle: cx.focus_handle(),
            targets: Vec::new(),
            selected: None,
            refreshing: false,
            error: None,
            position: DockPosition::Bottom,
            is_zoomed: false,
        })
    }

    pub(crate) fn resolve_targets(
        &mut self,
        inventory: Option<Entity<Inventory>>,
        task_contexts: Arc<TaskContexts>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.refreshing {
            return;
        }
        self.refreshing = true;
        self.error = None;
        let Some(inventory) = inventory else {
            self.refreshing = false;
            self.error = Some("任务存储不可用".into());
            cx.notify();
            return;
        };
        let resolved = inventory.update(cx, |inventory, cx| {
            inventory.used_and_current_resolved_tasks(task_contexts, cx)
        });
        cx.spawn_in(window, async move |this, cx| {
            let (used, current) = resolved.await;
            this.update_in(cx, |this, _window, cx| this.set_targets(used, current, cx))
                .log_err();
        })
        .detach();
    }

    fn set_targets(
        &mut self,
        used: Vec<(TaskSourceKind, ResolvedTask)>,
        current: Vec<(TaskSourceKind, ResolvedTask)>,
        cx: &mut Context<Self>,
    ) {
        let mut targets: Vec<Target> = Vec::new();
        for (_, task) in used.into_iter().chain(current) {
            if targets
                .iter()
                .any(|target: &Target| target.task_id == task.id)
            {
                continue;
            }
            targets.push(Target {
                task_id: task.id.clone(),
                label: task.resolved_label.clone(),
                command: task.resolved.command_label.clone(),
            });
        }
        self.targets = targets;
        self.refreshing = false;
        cx.notify();
    }

    fn statuses(&self, cx: &App) -> HashMap<TaskId, TargetStatus> {
        let mut statuses: HashMap<TaskId, TargetStatus> = HashMap::default();
        let Some(workspace) = self.workspace.upgrade() else {
            return statuses;
        };
        let Some(panel) = workspace.read(cx).panel::<TerminalPanel>(cx) else {
            return statuses;
        };
        let panes: Vec<Entity<Pane>> = panel.read(cx).panes().into_iter().cloned().collect();
        for pane in panes {
            let views: Vec<Entity<TerminalView>> =
                pane.read(cx).items_of_type::<TerminalView>().collect();
            for view in views {
                let Some((task_id, status)) = terminal_status(view.read(cx), cx) else {
                    continue;
                };
                statuses
                    .entry(task_id)
                    .and_modify(|existing| *existing = existing.merge(status))
                    .or_insert(status);
            }
        }
        statuses
    }

    fn run_target(&mut self, label: String, window: &mut Window, cx: &mut Context<Self>) {
        window.dispatch_action(
            Box::new(Spawn::ByName {
                task_name: label,
                reveal_target: None,
            }),
            cx,
        );
    }

    fn stop_target(&mut self, task_id: &TaskId, cx: &mut Context<Self>) {
        let Some(workspace) = self.workspace.upgrade() else {
            return;
        };
        let Some(panel) = workspace.read(cx).panel::<TerminalPanel>(cx) else {
            return;
        };
        let panes: Vec<Entity<Pane>> = panel.read(cx).panes().into_iter().cloned().collect();
        let mut stopped = false;
        for pane in panes {
            let views: Vec<Entity<TerminalView>> =
                pane.read(cx).items_of_type::<TerminalView>().collect();
            for view in views {
                let matches = view.read(cx).task_id(cx).as_ref() == Some(task_id);
                if matches {
                    view.update(cx, |view, cx| view.kill_task(cx));
                    stopped = true;
                }
            }
        }
        if stopped {
            cx.notify();
        }
    }

    fn restart_target(
        &mut self,
        task_id: &TaskId,
        label: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.stop_target(task_id, cx);
        self.run_target(label, window, cx);
    }

    fn show_output(&mut self, task_id: &TaskId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(workspace) = self.workspace.upgrade() else {
            return;
        };
        let Some(panel) = workspace.read(cx).panel::<TerminalPanel>(cx) else {
            return;
        };
        let panes: Vec<Entity<Pane>> = panel.read(cx).panes().into_iter().cloned().collect();
        for pane in panes {
            let mut target_index = None;
            for (index, item) in pane.read(cx).items().enumerate() {
                let Some(view) = item.downcast::<TerminalView>() else {
                    continue;
                };
                if view.read(cx).task_id(cx).as_ref() == Some(task_id) {
                    target_index = Some(index);
                    break;
                }
            }
            if let Some(index) = target_index {
                pane.update(cx, |pane, cx| pane.activate_item(index, true, true, window, cx));
                return;
            }
        }
    }
}

pub fn init(cx: &mut App) {
    cx.observe_new(|workspace: &mut Workspace, _: Option<&mut Window>, _: &mut Context<Workspace>| {
        workspace
            .register_action(|workspace: &mut Workspace, _: &Toggle, window, cx| {
                if workspace.toggle_panel_focus::<RunPanel>(window, cx) {
                    refresh_panel(workspace, window, cx);
                } else {
                    workspace.close_panel::<RunPanel>(window, cx);
                }
            })
            .register_action(|workspace: &mut Workspace, _: &OpenPanel, window, cx| {
                workspace.open_panel::<RunPanel>(window, cx);
                refresh_panel(workspace, window, cx);
            })
            .register_action(|workspace: &mut Workspace, _: &Refresh, window, cx| {
                refresh_panel(workspace, window, cx);
            })
            .register_action(|workspace: &mut Workspace, _: &EditConfigurations, window, cx| {
                config_modal::TaskConfigModal::show(workspace, window, cx);
            })
            .register_action(
                |workspace: &mut Workspace, _: &EditDebugConfigurations, window, cx| {
                    debug_config_modal::DebugConfigModal::show(workspace, window, cx);
                },
            );
    })
    .detach();
}

fn refresh_panel(workspace: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>) {
    if workspace.panel::<RunPanel>(cx).is_none() {
        return;
    }
    let task_contexts = tasks_ui::task_contexts(workspace, window, cx);
    let inventory = workspace
        .project()
        .read(cx)
        .task_store()
        .read(cx)
        .task_inventory()
        .cloned();
    cx.spawn_in(window, async move |workspace, cx| {
        let task_contexts = Arc::new(task_contexts.await);
        workspace
            .update_in(cx, |workspace, window, cx| {
                let Some(panel) = workspace.panel::<RunPanel>(cx) else {
                    return;
                };
                panel.update(cx, |panel, cx| {
                    panel.resolve_targets(inventory, task_contexts, window, cx);
                });
            })
            .log_err();
    })
    .detach();
}

fn terminal_status(view: &TerminalView, cx: &App) -> Option<(TaskId, TargetStatus)> {
    let terminal = view.terminal().read(cx);
    let task = terminal.task()?;
    let status = match task.status {
        TaskStatus::Running => TargetStatus::Running,
        TaskStatus::Completed { success: true } => TargetStatus::Succeeded,
        TaskStatus::Completed { success: false } => TargetStatus::Failed,
        TaskStatus::Unknown => TargetStatus::Unknown,
    };
    Some((task.spawned_task.id.clone(), status))
}

impl EventEmitter<PanelEvent> for RunPanel {}

impl Focusable for RunPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Panel for RunPanel {
    fn persistent_name() -> &'static str {
        "RunPanel"
    }

    fn panel_key() -> &'static str {
        "RunPanel"
    }

    fn position(&self, _window: &Window, _cx: &App) -> DockPosition {
        self.position
    }

    fn position_is_valid(&self, _position: DockPosition) -> bool {
        true
    }

    fn set_position(
        &mut self,
        position: DockPosition,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.position = position;
        cx.notify();
    }

    fn default_size(&self, _window: &Window, _cx: &App) -> Pixels {
        match self.position {
            DockPosition::Left | DockPosition::Right => px(320.),
            DockPosition::Bottom => px(220.),
        }
    }

    fn icon(&self, _window: &Window, _cx: &App) -> Option<ui::IconName> {
        Some(ui::IconName::PlayFilled)
    }

    fn icon_tooltip(&self, _window: &Window, _cx: &App) -> Option<&'static str> {
        Some("Run Panel")
    }

    fn toggle_action(&self) -> Box<dyn Action> {
        Box::new(Toggle)
    }

    fn activation_priority(&self) -> u32 {
        6
    }

    fn starts_open(&self, _window: &Window, _cx: &App) -> bool {
        false
    }

    fn is_zoomed(&self, _window: &Window, _cx: &App) -> bool {
        self.is_zoomed
    }

    fn set_zoomed(&mut self, zoomed: bool, _window: &mut Window, cx: &mut Context<Self>) {
        self.is_zoomed = zoomed;
        cx.notify();
    }
}

impl Render for RunPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let statuses = self.statuses(cx);
        let selected_stop = self.selected.clone();
        let selected_output = self.selected.clone();
        let selected_restart = self.selected.clone().and_then(|id| {
            self.targets
                .iter()
                .find(|target| target.task_id == id)
                .map(|target| (target.task_id.clone(), target.label.clone()))
        });
        let mut content = v_flex().size_full().gap_1().p_2().key_context("RunPanel");

        content = content.child(
            h_flex()
                .items_center()
                .gap_2()
                .child(Label::new("运行目标"))
                .child(div().flex_1())
                .child(
                    Button::new(SharedString::from("run-stop-selected"), "停止").on_click(
                        cx.listener(move |this, _, _, cx| {
                            if let Some(task_id) = selected_stop.clone() {
                                this.stop_target(&task_id, cx);
                            }
                        }),
                    ),
                )
                .child(
                    Button::new(SharedString::from("run-restart-selected"), "重启").on_click(
                        cx.listener(move |this, _, window, cx| {
                            if let Some((task_id, label)) = selected_restart.clone() {
                                this.restart_target(&task_id, label, window, cx);
                            }
                        }),
                    ),
                )
                .child(
                    Button::new(SharedString::from("run-output-selected"), "输出").on_click(
                        cx.listener(move |this, _, window, cx| {
                            if let Some(task_id) = selected_output.clone() {
                                this.show_output(&task_id, window, cx);
                            }
                        }),
                    ),
                )
                .child(
                    Button::new(SharedString::from("run-edit-config"), "配置").on_click(
                        |_, window, cx| {
                            window.dispatch_action(Box::new(EditConfigurations), cx);
                        },
                    ),
                )
                .child(
                    Button::new(SharedString::from("run-edit-debug-config"), "调试配置").on_click(
                        |_, window, cx| {
                            window.dispatch_action(Box::new(EditDebugConfigurations), cx);
                        },
                    ),
                )
                .child(
                    Button::new(SharedString::from("run-refresh"), "刷新").on_click(
                        |_, window, cx| {
                            window.dispatch_action(Box::new(Refresh), cx);
                        },
                    ),
                ),
        );

        if let Some(error) = &self.error {
            content = content.child(Label::new(error.clone()));
        }

        if self.targets.is_empty() {
            let message = if self.refreshing {
                "正在读取运行目标…"
            } else {
                "暂无运行目标"
            };
            return content.child(
                v_flex()
                    .gap_1()
                    .child(Label::new(message))
                    .child(Label::new(i18n::tr!("在 .zed/tasks.json 中配置，或点「刷新」重新读取。"))),
            );
        }

        let mut rows = v_flex().w_full().gap_1();
        for index in 0..self.targets.len() {
            let task_id = self.targets[index].task_id.clone();
            let label = self.targets[index].label.clone();
            let command = self.targets[index].command.clone();
            let status = statuses
                .get(&task_id)
                .copied()
                .unwrap_or(TargetStatus::Idle);
            let selected = self.selected.as_ref() == Some(&task_id);

            let row_task_id = task_id.clone();
            let row_label = label.clone();

            rows = rows.child(
                h_flex()
                    .id(SharedString::from(format!("run-target-{index}")))
                    .gap_2()
                    .items_center()
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .when(selected, |row| row.bg(rgb(0x2f3540)))
                    .on_click(cx.listener(move |this, _: &gpui::ClickEvent, window, cx| {
                        this.selected = Some(row_task_id.clone());
                        cx.notify();
                        window.dispatch_action(
                            Box::new(Spawn::ByName {
                                task_name: row_label.clone(),
                                reveal_target: None,
                            }),
                            cx,
                        );
                    }))
                    .child(div().size(px(8.)).rounded_full().bg(status.color()))
                    .child(Label::new(SharedString::from(label.clone())))
                    .child(Label::new(SharedString::from(command.clone())))
                    .child(div().flex_1())
                    .child(Label::new(status.label())),
            );
        }

        content.child(rows)
    }
}
