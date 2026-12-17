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
use crate::run_icons::{
    RUN_ACTION_ICON_SIDE, RUN_TYPE_TAB_ICON_SIDE, RunActionIcon, icon_size, type_icon,
};

mod config_modal;
mod debug_config_modal;
mod log_view;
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
        EditConfigurations,
        EditDebugConfigurations,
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
                    config_modal::RunConfigForm::show(workspace, service, None, window, cx);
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

struct SelectedServiceSnapshot {
    id: u64,
    is_running: bool,
    word_wrap: bool,
    config_label: Option<SharedString>,
    log_view: Entity<crate::log_view::RunLogView>,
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
            let subscription = cx.subscribe(&service, |_this, _service, event, cx| {
                if matches!(event, crate::RunServiceEvent::InstancesChanged) {
                    cx.emit(PanelEvent::TitleChanged);
                }
                cx.notify();
            });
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
        _cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        Vec::new()
    }

    fn render_title_bar_status(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let running = self.service.read(cx).running_instance_count();
        if running == 0 {
            return None;
        }
        Some(
            div()
                .debug_selector(|| "run-title-status".into())
                .w_full()
                .min_w(px(0.))
                .overflow_hidden()
                .child(
                    Label::new(i18n::tr!("{count} running", count = running))
                        .size(LabelSize::XSmall)
                        .color(Color::Muted)
                        .truncate(),
                )
                .into_any_element(),
        )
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
        let (tabs_snapshot, selected_id, selected_service, error, warning, configuration_count) = {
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
            let selected_service = service.selected_instance().map(|instance| {
                SelectedServiceSnapshot {
                    id: instance.id,
                    is_running: instance.status.is_running(),
                    word_wrap: instance.log_view.read(cx).word_wrap(),
                    config_label: match &instance.source {
                        InstanceSource::Configuration(label) => Some(label.clone()),
                        InstanceSource::Task(_) => None,
                    },
                    log_view: instance.log_view.clone(),
                }
            });
            (
                tabs,
                service.selected_instance_id(),
                selected_service,
                service.configurations_error().cloned(),
                service.configurations_warning().cloned(),
                service.configurations().len(),
            )
        };
        let has_instances = !tabs_snapshot.is_empty();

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
                    .debug_selector(move || format!("run-tab-{index}"))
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

        let content = match selected_service {
            Some(selected) => h_flex()
                .flex_1()
                .min_h(px(0.))
                .w_full()
                .overflow_hidden()
                .child(render_service_toolbar(
                    selected.id,
                    selected.is_running,
                    selected.word_wrap,
                    selected.config_label,
                    cx,
                ))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .min_h(px(0.))
                        .h_full()
                        .overflow_hidden()
                        .child(selected.log_view),
                )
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

fn render_service_toolbar(
    instance_id: u64,
    is_running: bool,
    word_wrap: bool,
    config_label: Option<SharedString>,
    cx: &mut Context<RunPanel>,
) -> AnyElement {
    let rerun_icon = if is_running {
        RunActionIcon::Rerun
    } else {
        RunActionIcon::Run
    };
    let rerun_icon_name = if is_running {
        IconName::Rerun
    } else {
        IconName::PlayFilled
    };
    let rerun_label = if is_running {
        i18n::tr!("Rerun")
    } else {
        i18n::tr!("Run")
    };
    let word_wrap_label = i18n::tr!("Word Wrap");
    let border = cx.theme().colors().border;
    let divider = div()
        .debug_selector(|| "run-service-divider".into())
        .my_1()
        .h(px(2.))
        .w(px(20.))
        .rounded_full()
        .bg(border);

    v_flex()
        .debug_selector(|| "run-service-toolbar".into())
        .flex_none()
        .w(px(32.))
        .h_full()
        .items_center()
        .justify_start()
        .pt_1()
        .pb_1()
        .gap_0p5()
        .child(
            div()
                .debug_selector(|| "run-tab-rerun".into())
                .child(
                    IconButton::new("run-tab-rerun", rerun_icon_name)
                        .polychrome_icon(rerun_icon.path())
                        .icon_size(icon_size(RUN_ACTION_ICON_SIDE))
                        .aria_label(rerun_label.clone())
                        .tooltip(Tooltip::text(rerun_label))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.service.update(cx, |service, cx| {
                                service.rerun_instance(instance_id, window, cx)
                            });
                        })),
                ),
        )
        .child(
            div()
                .debug_selector(|| "run-tab-stop".into())
                .child(
                    IconButton::new("run-tab-stop", IconName::Stop)
                        .polychrome_icon(RunActionIcon::Stop.path())
                        .icon_size(icon_size(RUN_ACTION_ICON_SIDE))
                        .disabled(!is_running)
                        .aria_label(i18n::tr!("Stop"))
                        .tooltip(Tooltip::text(i18n::tr!("Stop")))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.service.update(cx, |service, cx| {
                                service.stop_instance(instance_id, cx)
                            });
                        })),
                ),
        )
        .child(
            div()
                .debug_selector(|| "run-tab-config".into())
                .child(
                    IconButton::new("run-tab-config", IconName::Settings)
                        .icon_size(icon_size(RUN_ACTION_ICON_SIDE))
                        .aria_label(i18n::tr!("Run Configurations"))
                        .tooltip(Tooltip::text(i18n::tr!("Run Configurations")))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            let Some(workspace) = this.workspace.upgrade() else {
                                return;
                            };
                            let service = this.service.clone();
                            let initial_label = config_label.clone();
                            workspace.update(cx, |workspace, cx| {
                                config_modal::RunConfigForm::show(
                                    workspace,
                                    service,
                                    initial_label,
                                    window,
                                    cx,
                                );
                            });
                        })),
                ),
        )
        .child(divider)
        .child(
            div()
                .debug_selector(|| "run-tab-word-wrap".into())
                .child(
                    IconButton::new(
                        "run-tab-word-wrap",
                        if word_wrap {
                            IconName::TextWrap
                        } else {
                            IconName::TextUnwrap
                        },
                    )
                    .icon_size(icon_size(RUN_ACTION_ICON_SIDE))
                    .toggle_state(word_wrap)
                    .aria_label(word_wrap_label.clone())
                    .tooltip(Tooltip::text(word_wrap_label))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.service.update(cx, |service, cx| {
                            service.toggle_instance_word_wrap(instance_id, window, cx)
                        });
                    })),
                ),
        )
        .child(
            div()
                .debug_selector(|| "run-tab-scroll-to-end".into())
                .child(
                    IconButton::new("run-tab-scroll-to-end", IconName::ArrowDown)
                        .icon_size(icon_size(RUN_ACTION_ICON_SIDE))
                        .aria_label(i18n::tr!("Scroll to End"))
                        .tooltip(Tooltip::text(i18n::tr!("Scroll to End")))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.service.update(cx, |service, cx| {
                                service.scroll_instance_to_end(instance_id, window, cx)
                            });
                        })),
                ),
        )
        .child(
            div()
                .debug_selector(|| "run-tab-clear".into())
                .child(
                    IconButton::new("run-tab-clear", IconName::Eraser)
                        .icon_size(icon_size(RUN_ACTION_ICON_SIDE))
                        .aria_label(i18n::tr!("Clear All"))
                        .tooltip(Tooltip::text(i18n::tr!("Clear All")))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.service.update(cx, |service, cx| {
                                service.clear_instance_log(instance_id, window, cx)
                            });
                        })),
                ),
        )
        .into_any_element()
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
