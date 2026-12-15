use gpui::{App, Context, Entity, FocusHandle, Focusable, IntoElement, ParentElement, Render, SharedString, Styled, Subscription, WeakEntity, Window, div};
use ui::{
    Button, ContextMenu, ContextMenuEntry, Icon, IconButton, IconName, IconSize, Label,
    PopoverMenu, Tooltip, prelude::*,
};
use workspace::Workspace;
use zed_actions::Spawn;

use crate::model::RunConfiguration;
use crate::service::{RunService, RunServiceEvent};
use crate::run_icons::{
    RUN_ACTION_ICON_SIDE, RUN_TYPE_MENU_ICON_SIDE, RUN_TYPE_TITLE_ICON_SIDE, RunActionIcon,
    icon_size, type_icon, type_icon_path,
};
use crate::{Debug, EditConfigurations, Run, Stop, service_for_id};

/// Title bar control: pick a run configuration, then run, debug or stop it.
pub struct RunWidget {
    workspace: WeakEntity<Workspace>,
    service: Option<Entity<RunService>>,
    focus_handle: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

struct WidgetSnapshot {
    selected: SharedString,
    selected_type: Option<crate::model::RunType>,
    running: usize,
    has_running_selected: bool,
    has_configurations: bool,
    problem: Option<SharedString>,
}

/// Drops recent labels that no longer resolve to a current configuration, so
/// the menu neither renders dead entries nor dispatches selections for them.
pub(crate) fn live_recent_configurations(
    recent: Vec<SharedString>,
    configurations: &[RunConfiguration],
) -> Vec<SharedString> {
    recent
        .into_iter()
        .filter(|label| {
            configurations
                .iter()
                .any(|configuration| configuration.label() == *label)
        })
        .collect()
}

fn dispatch_select_configuration(
    workspace: WeakEntity<Workspace>,
    label: SharedString,
    window: &mut Window,
    cx: &mut App,
) {
    let Some(workspace) = workspace.upgrade() else {
        return;
    };
    let Some(service) = service_for_id(workspace.entity_id(), cx) else {
        return;
    };
    let still_exists = service
        .read(cx)
        .configurations()
        .iter()
        .any(|configuration| configuration.label() == label);
    if still_exists {
        window.dispatch_action(
            Box::new(crate::SelectConfiguration {
                label: label.to_string(),
            }),
            cx,
        );
    }
}

impl RunWidget {
    pub fn new(workspace: WeakEntity<Workspace>, cx: &mut Context<Self>) -> Self {
        let mut this = Self {
            workspace,
            service: None,
            focus_handle: cx.focus_handle(),
            _subscriptions: Vec::new(),
        };
        this.ensure_service(cx);
        this
    }

    fn ensure_service(&mut self, cx: &mut Context<Self>) {
        if self.service.is_some() {
            return;
        }
        let Some(service) = service_for_id(self.workspace.entity_id(), cx) else {
            return;
        };
        let subscription = cx.subscribe(&service, |_this, _service, _event: &RunServiceEvent, cx| {
            cx.notify();
        });
        self._subscriptions.push(subscription);
        self.service = Some(service);
    }

    fn snapshot(&self, cx: &App) -> Option<WidgetSnapshot> {
        let service = self.service.as_ref()?;
        let service = service.read(cx);
        let selected_entry = service.selected_configuration_entry();
        let selected_label = selected_entry.map(|configuration| configuration.label());
        let has_running_selected = selected_label.as_ref().is_some_and(|label| {
            service
                .instances()
                .iter()
                .any(|instance| {
                    instance.status.is_running()
                        && instance.source
                            == crate::InstanceSource::Configuration(label.clone())
                })
        });
        let problem = service
            .configurations_error()
            .cloned()
            .or_else(|| service.configurations_warning().cloned())
            .or_else(|| {
                service
                    .instances()
                    .iter()
                    .find(|instance| instance.status == crate::InstanceStatus::Failed)
                    .map(|instance| {
                        i18n::tr!("{label} failed", label = instance.label)
                    })
            });
        let selected_type = selected_entry.map(|configuration| configuration.run_type());
        Some(WidgetSnapshot {
            selected: selected_label.unwrap_or_else(|| i18n::tr!("Add Configuration")),
            selected_type,
            running: service.running_instance_count(),
            has_running_selected,
            has_configurations: !service.configurations().is_empty(),
            problem,
        })
    }

    fn has_configurations(&self, cx: &App) -> bool {
        self.service
            .as_ref()
            .is_some_and(|service| !service.read(cx).configurations().is_empty())
    }
}

impl Focusable for RunWidget {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for RunWidget {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.ensure_service(cx);
        let snapshot = self.snapshot(cx);
        let enabled = snapshot.is_some() && self.has_configurations(cx);
        let running = snapshot.as_ref().map(|snapshot| snapshot.running).unwrap_or(0);
        let rerun = snapshot
            .as_ref()
            .map(|snapshot| snapshot.has_running_selected)
            .unwrap_or(false);
        let selected_type = snapshot.as_ref().and_then(|snapshot| snapshot.selected_type);
        let label = snapshot
            .as_ref()
            .map(|snapshot| snapshot.selected.clone())
            .unwrap_or_else(|| i18n::tr!("Add Configuration"));
        let problem = snapshot.as_ref().and_then(|snapshot| snapshot.problem.clone());
        let has_configs = snapshot
            .as_ref()
            .map(|snapshot| snapshot.has_configurations)
            .unwrap_or(false);
        let workspace = self.workspace.clone();

        h_flex()
            .gap_1()
            .items_center()
            .child(
                PopoverMenu::new("run-widget-configurations")
                    .menu(move |window, cx| {
                        let workspace = workspace.upgrade()?;
                        let service = service_for_id(workspace.entity_id(), cx)?;
                        let (recent, all) = {
                            let service = service.read(cx);
                            (
                                live_recent_configurations(
                                    service.recent_configurations(),
                                    service.configurations(),
                                ),
                                service
                                    .configurations()
                                    .iter()
                                    .map(|configuration| {
                                        (configuration.label(), configuration.run_type())
                                    })
                                    .collect::<Vec<_>>(),
                            )
                        };
                        Some(ContextMenu::build(window, cx, move |mut menu, _window, _cx| {
                            if !recent.is_empty() {
                                menu = menu.header(i18n::tr!("Recent Configurations"));
                                for label in recent {
                                    let label_for_entry = label.clone();
                                    let workspace_for_click = workspace.downgrade();
                                    let run_type = all
                                        .iter()
                                        .find(|(config_label, _)| *config_label == label)
                                        .map(|(_, run_type)| *run_type);
                                    let entry = if let Some(run_type) = run_type {
                                        ContextMenuEntry::new(label)
                                            .custom_icon_path(type_icon_path(run_type))
                                            .icon_size(icon_size(RUN_TYPE_MENU_ICON_SIDE))
                                    } else {
                                        ContextMenuEntry::new(label)
                                    };
                                    menu = menu.item(entry.handler(move |window, cx| {
                                        dispatch_select_configuration(
                                            workspace_for_click.clone(),
                                            label_for_entry.clone(),
                                            window,
                                            cx,
                                        );
                                    }));
                                }
                                menu = menu.separator();
                            }
                            menu = menu.header(i18n::tr!("All Configurations"));
                            for (label, run_type) in all {
                                let label_for_entry = label.clone();
                                let workspace_for_click = workspace.downgrade();
                                menu = menu.item(
                                    ContextMenuEntry::new(label)
                                        .custom_icon_path(type_icon_path(run_type))
                                        .icon_size(icon_size(RUN_TYPE_MENU_ICON_SIDE))
                                        .handler(move |window, cx| {
                                            dispatch_select_configuration(
                                                workspace_for_click.clone(),
                                                label_for_entry.clone(),
                                                window,
                                                cx,
                                            );
                                        }),
                                );
                            }
                            menu.separator()
                                .entry(i18n::tr!("Select Task"), None, |window, cx| {
                                    window.dispatch_action(
                                        Box::new(Spawn::ViaModal { reveal_target: None }),
                                        cx,
                                    );
                                })
                                .entry(i18n::tr!("Edit Configurations"), None, |window, cx| {
                                    window.dispatch_action(Box::new(EditConfigurations), cx);
                                })
                        }))
                    })
                    .trigger(
                        Button::new("run-widget-configuration-name", label)
                            .label_size(LabelSize::Small)
                            .start_icon(
                                selected_type
                                    .map(|run_type| type_icon(run_type, RUN_TYPE_TITLE_ICON_SIDE)),
                            )
                            .end_icon(Icon::new(IconName::ChevronDown).size(IconSize::XSmall)),
                    ),
            )
            // Run and Debug need a configuration; Stop only needs something
            // running, including tasks launched without any run.json.
            .when(has_configs, |this| {
                let run_action = if rerun {
                    RunActionIcon::Rerun
                } else {
                    RunActionIcon::Run
                };
                this.child(
                    IconButton::new(
                        "run-widget-run",
                        if rerun { IconName::Rerun } else { IconName::PlayFilled },
                    )
                    .polychrome_icon(run_action.path())
                    .icon_size(icon_size(RUN_ACTION_ICON_SIDE))
                    .tooltip(Tooltip::text(if rerun {
                        i18n::tr!("Rerun")
                    } else {
                        i18n::tr!("Run")
                    }))
                    .disabled(!enabled)
                    .on_click(|_, window, cx| window.dispatch_action(Box::new(Run), cx)),
                )
                .child(
                    IconButton::new("run-widget-debug", IconName::Debug)
                        .polychrome_icon(RunActionIcon::Debug.path())
                        .icon_size(icon_size(RUN_ACTION_ICON_SIDE))
                        .tooltip(Tooltip::text(i18n::tr!("Debug")))
                        .disabled(!enabled)
                    .on_click(|_, window, cx| {
                        window.dispatch_action(Box::new(Debug), cx)
                    }),
                )
            })
            // Stop only exists while something runs; a disabled stop button in
            // the idle state reads as a broken control rather than a hint.
            .when(running > 0, |this| {
                this.child(
                    h_flex()
                        .items_center()
                        .gap_0p5()
                        .child(
                            div()
                                .debug_selector(|| "run-widget-stop".into())
                                .child(
                                    IconButton::new("run-widget-stop", IconName::Stop)
                                        .polychrome_icon(RunActionIcon::Stop.path())
                                        .icon_size(icon_size(RUN_ACTION_ICON_SIDE))
                                        .tooltip(Tooltip::text(i18n::tr!("Stop")))
                                        .on_click(|_, window, cx| {
                                            window.dispatch_action(Box::new(Stop), cx)
                                        }),
                                ),
                        )
                        .when(running > 1, |this| {
                            this.child(
                                Label::new(SharedString::from(running.to_string()))
                                    .size(LabelSize::XSmall)
                                    .color(Color::Muted),
                            )
                        }),
                )
            })
            .when_some(problem, |this, problem| {
                // The title bar has no room for a full failure message; the
                // text lives in the run window content and a tooltip instead.
                this.child(
                    IconButton::new("run-widget-problem", IconName::XCircleFilled)
                        .icon_size(IconSize::XSmall)
                        .icon_color(Color::Error)
                        .tooltip(Tooltip::text(problem))
                        .on_click(|_, window, cx| {
                            window.dispatch_action(Box::new(crate::OpenPanel), cx)
                        }),
                )
            })
            .child(div())
    }
}
