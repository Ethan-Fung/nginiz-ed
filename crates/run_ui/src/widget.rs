use gpui::{App, Context, Entity, FocusHandle, Focusable, IntoElement, ParentElement, Render, SharedString, Styled, Subscription, WeakEntity, Window, div};
use ui::{Button, ContextMenu, Icon, IconButton, IconName, IconSize, Label, PopoverMenu, Tooltip, prelude::*};
use workspace::Workspace;
use zed_actions::Spawn;

use crate::service::{RunService, RunServiceEvent};
use crate::{Debug, EditConfigurations, Run, Stop, Toggle, service_for_id};

/// Title bar control: pick a run configuration, then run, debug or stop it.
pub struct RunWidget {
    workspace: WeakEntity<Workspace>,
    service: Option<Entity<RunService>>,
    focus_handle: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

struct WidgetSnapshot {
    selected: SharedString,
    running: usize,
    has_running_selected: bool,
    has_configurations: bool,
    problem: Option<SharedString>,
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
        let selected_label = service.selected_configuration().cloned();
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
        Some(WidgetSnapshot {
            selected: selected_label.unwrap_or_else(|| i18n::tr!("Add Configuration…")),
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
        let label = snapshot
            .as_ref()
            .map(|snapshot| snapshot.selected.clone())
            .unwrap_or_else(|| i18n::tr!("Add Configuration…"));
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
                Icon::new(IconName::PlayFilled)
                    .size(IconSize::Small)
                    .color(if problem.is_some() {
                        Color::Error
                    } else {
                        Color::Accent
                    }),
            )
            .child(
                PopoverMenu::new("run-widget-configurations")
                    .menu(move |window, cx| {
                        let workspace = workspace.upgrade()?;
                        let service = service_for_id(workspace.entity_id(), cx)?;
                        let (recent, all) = {
                            let service = service.read(cx);
                            (
                                service.recent_configurations(),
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
                                    let display = all
                                        .iter()
                                        .find(|(config_label, _)| *config_label == label)
                                        .map(|(config_label, run_type)| {
                                            SharedString::from(format!(
                                                "{config_label} · {}",
                                                run_type.short_label()
                                            ))
                                        })
                                        .unwrap_or(label);
                                    menu = menu.entry(display, None, move |window, cx| {
                                        window.dispatch_action(
                                            Box::new(crate::SelectConfiguration {
                                                label: label_for_entry.to_string(),
                                            }),
                                            cx,
                                        );
                                    });
                                }
                                menu = menu.separator();
                            }
                            menu = menu.header(i18n::tr!("All Configurations"));
                            for (label, run_type) in all {
                                let label_for_entry = label.clone();
                                let display = SharedString::from(format!(
                                    "{label} · {}",
                                    run_type.short_label()
                                ));
                                menu = menu.entry(display, None, move |window, cx| {
                                    window.dispatch_action(
                                        Box::new(crate::SelectConfiguration {
                                            label: label_for_entry.to_string(),
                                        }),
                                        cx,
                                    );
                                });
                            }
                            menu.separator()
                                .entry(i18n::tr!("Select Task…"), None, |window, cx| {
                                    window.dispatch_action(
                                        Box::new(Spawn::ViaModal { reveal_target: None }),
                                        cx,
                                    );
                                })
                                .entry(i18n::tr!("Edit Configurations…"), None, |window, cx| {
                                    window.dispatch_action(Box::new(EditConfigurations), cx);
                                })
                        }))
                    })
                    .trigger(
                        Button::new("run-widget-configuration-name", label)
                            .label_size(LabelSize::Small)
                            .end_icon(Icon::new(IconName::ChevronDown).size(IconSize::XSmall)),
                    ),
            )
            // Without a configuration there is nothing to run, debug or stop, so
            // those controls appear only once one exists.
            .when(has_configs, |this| {
                this.child(
                    IconButton::new(
                        "run-widget-run",
                        if rerun { IconName::Rerun } else { IconName::PlayFilled },
                    )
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
                        .tooltip(Tooltip::text(i18n::tr!("Debug")))
                        .disabled(!enabled)
                        .on_click(|_, window, cx| {
                            window.dispatch_action(Box::new(Debug), cx)
                        }),
                )
                // Stop only exists while something runs; a disabled stop button in
                // the idle state reads as a broken control rather than a hint.
                .when(running > 0, |this| {
                    this.child(
                        h_flex()
                            .items_center()
                            .gap_0p5()
                            .child(
                                IconButton::new("run-widget-stop", IconName::Stop)
                                    .tooltip(Tooltip::text(i18n::tr!("Stop")))
                                    .on_click(|_, window, cx| {
                                        window.dispatch_action(Box::new(Stop), cx)
                                    }),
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
            })
            .child(
                PopoverMenu::new("run-widget-more")
                    .menu(move |window, cx| {
                        Some(ContextMenu::build(window, cx, |menu, _window, _cx| {
                            menu.separator()
                                .entry(i18n::tr!("Open Run Window"), None, |window, cx| {
                                    window.dispatch_action(Box::new(Toggle), cx);
                                })
                                .entry(i18n::tr!("Run Selected Configuration"), None, |window, cx| {
                                    window.dispatch_action(Box::new(Run), cx);
                                })
                                .entry(i18n::tr!("Edit Configurations…"), None, |window, cx| {
                                    window.dispatch_action(Box::new(EditConfigurations), cx);
                                })
                        }))
                    })
                    .trigger(Button::new("run-widget-more-trigger", "…").label_size(LabelSize::Small)),
            )
            .when_some(problem, |this, problem| {
                this.child(
                    Label::new(problem)
                        .size(LabelSize::XSmall)
                        .color(Color::Error),
                )
            })
            .child(div())
    }
}
