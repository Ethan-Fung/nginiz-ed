use anyhow::Result;
use collections::HashMap;
use gpui::{
    Action, AnyElement, App, AsyncWindowContext, Context, DismissEvent, Entity, EntityId,
    EventEmitter, FocusHandle, Focusable, Global, IntoElement, ParentElement, Pixels, Render,
    SharedString, Styled, Subscription, Task, WeakEntity, Window, div, px, rgb,
};
use gpui::AppContext as _;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use ui::{Button, Icon, IconButton, IconName, IconSize, Label, Tooltip, prelude::*};
use workspace::{
    ModalView, Workspace,
    dock::{DockPosition, Panel, PanelEvent},
};
use zed_actions::Spawn;

use crate::run_icons::{
    RUN_ACTION_ICON_SIDE, RUN_TYPE_TAB_ICON_SIDE, RunActionIcon, icon_size, type_icon,
};

mod config_modal;
mod debug_config_modal;
mod model;
mod run_icons;
mod service;
#[cfg(test)]
mod tests;
mod widget;

pub use model::{InstanceSource, InstanceStatus, RunConfiguration};
pub use service::{RunInstance, RunService, RunServiceEvent, RunTaskHost};
pub use widget::RunWidget;

gpui::actions!(
    run_ui,
    [
        Toggle,
        OpenPanel,
        Run,
        Debug,
        Stop,
        Rerun,
        ClearOutput,
        ScrollToEnd,
        CloseInstance,
        CloseOthers,
        EditConfigurations,
        EditDebugConfigurations,
        Refresh,
    ]
);

#[derive(Clone, PartialEq, Debug, Deserialize, Serialize, JsonSchema, Action)]
#[action(namespace = run_ui)]
pub struct SelectConfiguration {
    pub label: String,
}

#[derive(Default)]
struct RunServices(HashMap<EntityId, Entity<RunService>>);

impl Global for RunServices {}

pub fn service_for_id(workspace_id: EntityId, cx: &App) -> Option<Entity<RunService>> {
    cx.try_global::<RunServices>()?
        .0
        .get(&workspace_id)
        .cloned()
}

pub fn service_for(workspace: &Workspace, cx: &App) -> Option<Entity<RunService>> {
    service_for_id(workspace.weak_handle().entity_id(), cx)
}

pub(crate) fn is_not_found_error(error: &anyhow::Error) -> bool {
    error
        .root_cause()
        .downcast_ref::<std::io::Error>()
        .is_some_and(|error| error.kind() == std::io::ErrorKind::NotFound)
}

pub fn init(cx: &mut App) {
    if !cx.has_global::<RunServices>() {
        cx.set_global(RunServices::default());
    }
    cx.observe_new(
        |workspace: &mut Workspace, _window: Option<&mut Window>, cx: &mut Context<Workspace>| {
            let project = workspace.project().clone();
            let roots: Vec<std::path::PathBuf> = project
                .read(cx)
                .worktrees(cx)
                .map(|worktree| worktree.read(cx).abs_path().to_path_buf())
                .collect();
            let is_local = project.read(cx).is_local();
            let service = cx.new(|cx| {
                RunService::new(workspace.weak_handle(), project, roots, cx)
            });
            let workspace_id = cx.entity_id();
            cx.update_global::<RunServices, _>(|services, _| {
                services.0.insert(workspace_id, service.clone());
            });
            if is_local {
                workspace.set_task_terminal_host(RunTaskHost(service.clone()));
            }

            let service_for_release = service.clone();
            let release_subscription = cx.on_release(move |_workspace, cx| {
                service_for_release.update(cx, |service, cx| service.shutdown(cx));
                cx.update_global::<RunServices, _>(|services, _| {
                    services.0.remove(&workspace_id);
                });
            });
            service.update(cx, |service, _| {
                service._subscriptions.push(release_subscription);
            });

            workspace
                .register_action(|workspace: &mut Workspace, _: &Toggle, window, cx| {
                    if !workspace.toggle_panel_focus::<RunPanel>(window, cx) {
                        workspace.close_panel::<RunPanel>(window, cx);
                    }
                })
                .register_action(|workspace: &mut Workspace, _: &OpenPanel, window, cx| {
                    workspace.open_panel::<RunPanel>(window, cx);
                })
                .register_action(|workspace: &mut Workspace, _: &Refresh, _window, cx| {
                    if let Some(service) = service_for(workspace, cx) {
                        service.update(cx, |service, cx| service.reload(cx));
                    }
                })
                .register_action(|workspace: &mut Workspace, _: &Run, window, cx| {
                    if let Some(service) = service_for(workspace, cx) {
                        workspace.open_panel::<RunPanel>(window, cx);
                        service.update(cx, |service, cx| service.run_selected(window, cx));
                    }
                })
                .register_action(|workspace: &mut Workspace, _: &Debug, window, cx| {
                    let Some(service) = service_for(workspace, cx) else {
                        return;
                    };
                    let label = service.read(cx).selected_configuration().cloned();
                    workspace.open_panel::<RunPanel>(window, cx);
                    match label {
                        Some(label) => service.update(cx, |service, cx| {
                            service.debug_configuration(label, window, cx)
                        }),
                        None => window.dispatch_action(Box::new(EditDebugConfigurations), cx),
                    }
                })
                .register_action(|workspace: &mut Workspace, _: &Stop, _window, cx| {
                    if let Some(service) = service_for(workspace, cx) {
                        service.update(cx, |service, cx| service.stop_selected(cx));
                    }
                })
                .register_action(|workspace: &mut Workspace, _: &Rerun, window, cx| {
                    let Some(service) = service_for(workspace, cx) else {
                        return;
                    };
                    let id = service.read(cx).selected_instance_id();
                    workspace.open_panel::<RunPanel>(window, cx);
                    if let Some(id) = id {
                        service.update(cx, |service, cx| service.rerun_instance(id, window, cx));
                    }
                })
                .register_action(|workspace: &mut Workspace, _: &ClearOutput, _window, cx| {
                    let Some(service) = service_for(workspace, cx) else {
                        return;
                    };
                    let terminal = service
                        .read(cx)
                        .selected_instance()
                        .map(|instance| instance.terminal.read(cx).terminal().clone());
                    if let Some(terminal) = terminal {
                        terminal.update(cx, |terminal, cx| {
                            terminal.clear();
                            cx.notify();
                        });
                    }
                })
                .register_action(|workspace: &mut Workspace, _: &ScrollToEnd, _window, cx| {
                    let Some(service) = service_for(workspace, cx) else {
                        return;
                    };
                    let terminal = service
                        .read(cx)
                        .selected_instance()
                        .map(|instance| instance.terminal.read(cx).terminal().clone());
                    if let Some(terminal) = terminal {
                        terminal.update(cx, |terminal, cx| {
                            terminal.scroll_to_bottom();
                            cx.notify();
                        });
                    }
                })
                .register_action(|workspace: &mut Workspace, _: &CloseInstance, window, cx| {
                    let Some(service) = service_for(workspace, cx) else {
                        return;
                    };
                    let selected = service.read(cx).selected_instance().map(|instance| {
                        (
                            instance.id,
                            instance.label.clone(),
                            instance.status.is_running(),
                        )
                    });
                    let Some((id, label, running)) = selected else {
                        return;
                    };
                    if running {
                        let service = service.clone();
                        workspace.toggle_modal(window, cx, |window, cx| {
                            ConfirmClose::new(service, id, label, window, cx)
                        });
                    } else {
                        service.update(cx, |service, cx| service.close_instance(id, cx));
                    }
                })
                .register_action(|workspace: &mut Workspace, _: &CloseOthers, _window, cx| {
                    if let Some(service) = service_for(workspace, cx) {
                        service.update(cx, |service, cx| service.close_finished_instances(cx));
                    }
                })
                .register_action(
                    |workspace: &mut Workspace, action: &SelectConfiguration, _window, cx| {
                        let Some(service) = service_for(workspace, cx) else {
                            return;
                        };
                        let label = SharedString::from(action.label.clone());
                        service.update(cx, |service, cx| service.select_configuration(label, cx));
                    },
                )
                .register_action(|workspace: &mut Workspace, _: &EditConfigurations, window, cx| {
                    let Some(service) = service_for(workspace, cx) else {
                        return;
                    };
                    config_modal::RunConfigForm::show(workspace, service, window, cx);
                })
                .register_action(
                    |workspace: &mut Workspace, _: &EditDebugConfigurations, window, cx| {
                        debug_config_modal::DebugConfigModal::show(workspace, window, cx);
                    },
                );
        },
    )
    .detach();
}

/// Bottom-docked run window: one tab per process, each tab a terminal view.
pub struct RunPanel {
    workspace: WeakEntity<Workspace>,
    service: Entity<RunService>,
    focus_handle: FocusHandle,
    position: DockPosition,
    is_zoomed: bool,
    _subscriptions: Vec<Subscription>,
}

struct TabSnapshot {
    id: u64,
    label: SharedString,
    status: InstanceStatus,
    exit_code: Option<i32>,
    run_type: Option<crate::model::RunType>,
}

impl RunPanel {
    pub fn load(
        workspace: WeakEntity<Workspace>,
        cx: &mut AsyncWindowContext,
    ) -> Task<Result<Entity<Self>>> {
        cx.spawn(async move |cx| {
            workspace.update_in(cx, |workspace, window, cx| {
                let service = service_for(workspace, cx)
                    .expect("run service is registered when the workspace is created");
                RunPanel::new(workspace, service, window, cx)
            })
        })
    }

    pub fn new(
        workspace: &Workspace,
        service: Entity<RunService>,
        _window: &mut Window,
        cx: &mut Context<Workspace>,
    ) -> Entity<Self> {
        cx.new(|cx| {
            let focus_handle = cx.focus_handle();
            let subscription = cx.subscribe(&service, |_this, _service, _event, cx| cx.notify());
            Self {
                workspace: workspace.weak_handle(),
                service,
                focus_handle,
                position: DockPosition::Bottom,
                is_zoomed: false,
                _subscriptions: vec![subscription],
            }
        })
    }

    pub fn service(&self) -> Entity<RunService> {
        self.service.clone()
    }
}

impl EventEmitter<PanelEvent> for RunPanel {}

impl Focusable for RunPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Panel for RunPanel {
    fn panel_title(&self, _cx: &App) -> SharedString {
        i18n::tr!("Run")
    }

    fn render_title_bar_actions(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let (has_instances, running, configuration_count) = {
            let service = self.service.read(cx);
            (
                !service.instances().is_empty(),
                service.running_instance_count(),
                service.configurations().len(),
            )
        };
        let mut actions = Vec::new();
        if has_instances {
            actions.push(
                div()
                    .debug_selector(|| "run-rerun".into())
                    .child(
                        IconButton::new("run-rerun", IconName::Rerun)
                            .polychrome_icon(RunActionIcon::Rerun.path())
                            .icon_size(icon_size(RUN_ACTION_ICON_SIDE))
                            .tooltip(Tooltip::text(i18n::tr!("Rerun")))
                            .on_click(|_, window, cx| window.dispatch_action(Box::new(Rerun), cx)),
                    )
                    .into_any_element(),
            );
            if running > 0 {
                actions.push(
                    div()
                        .debug_selector(|| "run-stop".into())
                        .child(
                            IconButton::new("run-stop", IconName::Stop)
                                .polychrome_icon(RunActionIcon::Stop.path())
                                .icon_size(icon_size(RUN_ACTION_ICON_SIDE))
                                .tooltip(Tooltip::text(i18n::tr!("Stop")))
                                .on_click(|_, window, cx| {
                                    window.dispatch_action(Box::new(Stop), cx)
                                }),
                        )
                        .into_any_element(),
                );
            }
            actions.push(
                div()
                    .debug_selector(|| "run-clear".into())
                    .child(
                        IconButton::new("run-clear", IconName::Eraser)
                            .icon_size(IconSize::Small)
                            .tooltip(Tooltip::text(i18n::tr!("Clear")))
                            .on_click(|_, window, cx| {
                                window.dispatch_action(Box::new(ClearOutput), cx)
                            }),
                    )
                    .into_any_element(),
            );
            actions.push(
                div()
                    .debug_selector(|| "run-close-others".into())
                    .child(
                        IconButton::new("run-close-others", IconName::ListX)
                            .icon_size(IconSize::Small)
                            .tooltip(Tooltip::text(i18n::tr!("Close Others")))
                            .on_click(|_, window, cx| {
                                window.dispatch_action(Box::new(CloseOthers), cx)
                            }),
                    )
                    .into_any_element(),
            );
        }
        actions.push(
            div()
                .debug_selector(|| "run-refresh".into())
                .child(
                    IconButton::new("run-refresh", IconName::ArrowCircle)
                        .icon_size(IconSize::Small)
                        .tooltip(Tooltip::text(i18n::tr!("Reload Run Configurations")))
                        .on_click(|_, window, cx| window.dispatch_action(Box::new(Refresh), cx)),
                )
                .into_any_element(),
        );
        if configuration_count == 0 {
            actions.push(
                div()
                    .debug_selector(|| "run-add-config".into())
                    .child(
                        IconButton::new("run-add-config", IconName::Plus)
                            .icon_size(IconSize::Small)
                            .tooltip(Tooltip::text(i18n::tr!("Add Configuration")))
                            .on_click(|_, window, cx| {
                                window.dispatch_action(Box::new(EditConfigurations), cx)
                            }),
                    )
                    .into_any_element(),
            );
            actions.push(
                div()
                    .debug_selector(|| "run-select-task".into())
                    .child(
                        IconButton::new("run-select-task", IconName::ListTodo)
                            .icon_size(IconSize::Small)
                            .tooltip(Tooltip::text(i18n::tr!("Select Task")))
                            .on_click(|_, window, cx| {
                                window.dispatch_action(
                                    Box::new(Spawn::ViaModal {
                                        reveal_target: None,
                                    }),
                                    cx,
                                )
                            }),
                    )
                    .into_any_element(),
            );
        } else {
            actions.push(
                div()
                    .debug_selector(|| "run-edit-config".into())
                    .child(
                        IconButton::new("run-edit-config", IconName::Settings)
                            .icon_size(IconSize::Small)
                            .tooltip(Tooltip::text(i18n::tr!("Configure")))
                            .on_click(|_, window, cx| {
                                window.dispatch_action(Box::new(EditConfigurations), cx)
                            }),
                    )
                    .into_any_element(),
            );
        }
        actions
    }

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
            DockPosition::Left | DockPosition::Right => px(360.),
            DockPosition::Bottom => px(260.),
        }
    }

    fn icon(&self, _window: &Window, _cx: &App) -> Option<IconName> {
        Some(IconName::PlayFilled)
    }

    fn icon_tooltip(&self, _window: &Window, _cx: &App) -> Option<&'static str> {
        Some("Run")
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
        let (tabs_snapshot, selected_id, running, error, warning, configuration_count) = {
            let service = self.service.read(cx);
            let tabs = service
                .instances()
                .iter()
                .map(|instance| TabSnapshot {
                    id: instance.id,
                    label: instance.label.clone(),
                    status: instance.status,
                    exit_code: instance.exit_code,
                    run_type: instance.run_type,
                })
                .collect::<Vec<_>>();
            (
                tabs,
                service.selected_instance_id(),
                service.running_instance_count(),
                service.configurations_error().cloned(),
                service.configurations_warning().cloned(),
                service.configurations().len(),
            )
        };
        let selected_terminal = self
            .service
            .read(cx)
            .selected_instance()
            .map(|instance| instance.terminal.clone());
        let has_instances = !tabs_snapshot.is_empty();

        let header = h_flex().items_center().gap_2().px_2().py_1().child(
            Label::new(i18n::tr!("{count} running", count = running))
                .size(LabelSize::Small)
                .color(Color::Muted),
        );

        let notice = error
            .map(|message| (Color::Error, IconName::XCircle, message))
            .or_else(|| warning.map(|message| (Color::Warning, IconName::Warning, message)));

        let mut tabs = h_flex().items_center().gap_1().px_2().pb_1().overflow_hidden();
        for (index, tab) in tabs_snapshot.into_iter().enumerate() {
            let selected = selected_id == Some(tab.id);
            let is_running = tab.status.is_running();
            let id = tab.id;
            let label = tab.label.clone();
            let close_label = tab.label.clone();
            tabs = tabs.child(
                h_flex()
                    .id(SharedString::from(format!("run-tab-{index}")))
                    .items_center()
                    .gap_1()
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .cursor_pointer()
                    .when(selected, |tab| tab.bg(rgb(0x2f3540)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.service.update(cx, |service, cx| {
                            service.select_instance(Some(id), cx)
                        });
                    }))
                    .child(div().size(px(8.)).rounded_full().bg(tab.status.color()))
                    .when_some(tab.run_type, |tab, run_type| {
                        tab.child(type_icon(run_type, RUN_TYPE_TAB_ICON_SIDE))
                    })
                    .child(Label::new(label).size(LabelSize::Small))
                    .when_some(tab.exit_code, |tab, code| {
                        tab.child(
                            Label::new(i18n::tr!("exit {code}", code = code))
                                .size(LabelSize::Small)
                                .color(Color::Muted),
                        )
                    })
                    .child(
                        div()
                            .id(SharedString::from(format!("run-tab-close-{index}")))
                            .debug_selector(move || format!("run-tab-close-{index}"))
                            .cursor_pointer()
                            .child(ui::Icon::new(IconName::Close).size(ui::IconSize::XSmall))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                if is_running {
                                    let service = this.service.clone();
                                    let Some(workspace) = this.workspace.upgrade() else {
                                        return;
                                    };
                                    workspace.update(cx, |workspace, cx| {
                                        workspace.toggle_modal(window, cx, |window, cx| {
                                            ConfirmClose::new(
                                                service,
                                                id,
                                                close_label.clone(),
                                                window,
                                                cx,
                                            )
                                        });
                                    });
                                } else {
                                    this.service.update(cx, |service, cx| {
                                        service.close_instance(id, cx)
                                    });
                                }
                            })),
                    ),
            );
        }

        let content = match selected_terminal {
            Some(terminal) => div()
                .flex_1()
                .min_h(px(0.))
                .overflow_hidden()
                .child(terminal)
                .into_any_element(),
            None if has_instances => div()
                .flex_1()
                .child(Label::new(i18n::tr!("Select a tab to view output")).color(Color::Muted))
                .into_any_element(),
            None if configuration_count == 0 => v_flex()
                .flex_1()
                .items_center()
                .justify_center()
                .gap_1()
                .child(Label::new(i18n::tr!("No run configurations yet")).color(Color::Muted))
                .child(
                    Label::new(i18n::tr!("Add one to start, or run a task from the list"))
                        .size(LabelSize::Small)
                        .color(Color::Muted),
                )
                .into_any_element(),
            None => v_flex()
                .flex_1()
                .items_center()
                .justify_center()
                .gap_1()
                .child(Label::new(i18n::tr!("No running targets")).color(Color::Muted))
                .child(
                    Label::new(i18n::tr!("Pick a configuration above and press Run"))
                        .size(LabelSize::Small)
                        .color(Color::Muted),
                )
                .into_any_element(),
        };

        v_flex()
            .size_full()
            .key_context("RunPanel")
            .track_focus(&self.focus_handle)
            .child(header)
            .child(tabs)
            .when_some(notice, |this, (color, icon, message)| {
                // A failure can carry a whole command line; give it the full
                // width and let it wrap instead of clipping it into the header.
                this.child(
                    h_flex()
                        .flex_none()
                        .w_full()
                        .min_w_0()
                        .items_start()
                        .gap_2()
                        .px_2()
                        .py_2()
                        .border_b_1()
                        .border_color(cx.theme().colors().border)
                        .bg(cx.theme().colors().element_background)
                        .child(Icon::new(icon).size(IconSize::Small).color(color))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(Label::new(message).size(LabelSize::Small)),
                        ),
                )
            })
            .child(content)
    }
}

struct ConfirmClose {
    service: Entity<RunService>,
    instance_id: u64,
    label: SharedString,
    focus_handle: FocusHandle,
}

impl ConfirmClose {
    fn new(
        service: Entity<RunService>,
        instance_id: u64,
        label: SharedString,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            service,
            instance_id,
            label,
            focus_handle: cx.focus_handle(),
        }
    }
}

impl EventEmitter<DismissEvent> for ConfirmClose {}
impl ModalView for ConfirmClose {}

impl Focusable for ConfirmClose {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for ConfirmClose {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .w(px(420.))
            .gap_3()
            .p_4()
            .bg(cx.theme().colors().elevated_surface_background)
            .rounded_md()
            .child(Label::new(i18n::tr!(
                "Stop and Close {label}?",
                label = self.label
            )))
            .child(
                Label::new(i18n::tr!("The process will be terminated and its output will be removed with the tab.")).color(Color::Muted),
            )
            .child(
                h_flex()
                    .justify_end()
                    .gap_2()
                    .child(Button::new("confirm-close-cancel", i18n::tr!("Cancel")).on_click(cx.listener(
                        |_this, _, _, cx| cx.emit(DismissEvent),
                    )))
                    .child(Button::new("confirm-close-stop", i18n::tr!("Stop and Close")).on_click(
                        cx.listener(|this, _, _, cx| {
                            let id = this.instance_id;
                            this.service.update(cx, |service, cx| {
                                service.stop_instance(id, cx);
                                service.remove_instance(id, cx);
                            });
                            cx.emit(DismissEvent);
                        }),
                    )),
            )
    }
}
