use std::path::PathBuf;
use std::sync::Arc;

use editor::Editor;
use gpui::{
    App, Context, DismissEvent, Entity, EventEmitter, FocusHandle, Focusable, IntoElement,
    ParentElement, Render, SharedString, Styled, Subscription, Window, div, px,
};
use project::Fs;
use serde_json::{Map, Value, json};
use theme::ActiveTheme;
use ui::{Button, Checkbox, ContextMenu, Label, PopoverMenu, ToggleState, prelude::*};
use util::ResultExt;
use workspace::{ModalView, Workspace};

use crate::RunService;

pub struct RunConfigForm {
    load_error: Option<SharedString>,
    entries: Vec<RunConfigEntry>,
    selected: usize,
    debug_labels: Vec<SharedString>,
    error: Option<SharedString>,
    path: PathBuf,
    fs: Arc<dyn Fs>,
    service: Entity<RunService>,
    focus_handle: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

struct RunConfigEntry {
    label: Entity<Editor>,
    command: Entity<Editor>,
    args: Entity<Editor>,
    cwd: Entity<Editor>,
    env: Entity<Editor>,
    debug: Entity<Editor>,
    allow_concurrent_runs: bool,
    raw: Map<String, Value>,
}

impl RunConfigEntry {
    fn new(value: &Value, window: &mut Window, cx: &mut Context<RunConfigForm>) -> Self {
        let object = value.as_object().cloned().unwrap_or_default();
        let text = |key: &str| {
            object
                .get(key)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string()
        };
        // Round-trip through JSON so arguments containing spaces survive a save.
        let args_text = object
            .get("args")
            .and_then(|args| serde_json::to_string(args).ok())
            .filter(|text| text != "[]")
            .unwrap_or_default();
        let env_text = object
            .get("env")
            .and_then(Value::as_object)
            .map(|env| {
                env.iter()
                    .filter_map(|(key, value)| {
                        value.as_str().map(|value| format!("{key}={value}"))
                    })
                    .collect::<Vec<_>>()
                    .join("\n")
            })
            .unwrap_or_default();
        let debug_text = text("debug");
        let label_text = text("label");
        let command_text = text("command");
        let cwd_text = text("cwd");
        let allow_concurrent_runs = object
            .get("allow_concurrent_runs")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let mut raw = object;
        for key in [
            "label",
            "command",
            "args",
            "cwd",
            "env",
            "debug",
            "allow_concurrent_runs",
        ] {
            raw.remove(key);
        }

        Self {
            label: SingleLineField::new(label_text, i18n::tr!("Name"), window, cx).editor,
            command: SingleLineField::new(command_text, i18n::tr!("Command"), window, cx).editor,
            args: SingleLineField::new(args_text, i18n::tr!("Arguments (JSON array)"), window, cx).editor,
            cwd: SingleLineField::new(cwd_text, i18n::tr!("Working Directory"), window, cx).editor,
            env: SingleLineField::new(env_text, i18n::tr!("KEY=VALUE, one per line"), window, cx).editor,
            debug: SingleLineField::new(debug_text, i18n::tr!("Debug scenario name (optional)"), window, cx).editor,
            allow_concurrent_runs,
            raw,
        }
    }

    fn to_value(&self, cx: &mut Context<RunConfigForm>) -> Option<Value> {
        let label = self.label.read(cx).text(cx);
        let command = self.command.read(cx).text(cx);
        if label.trim().is_empty() || command.trim().is_empty() {
            return None;
        }
        let mut object = self.raw.clone();
        object.insert("label".to_string(), json!(label.trim()));
        object.insert("command".to_string(), json!(command.trim()));

        let args = self.args.read(cx).text(cx);
        if args.trim().is_empty() {
            object.remove("args");
        } else {
            let Ok(values) = serde_json::from_str::<Vec<Value>>(args.trim()) else {
                return None;
            };
            if values.iter().any(|value| !value.is_string()) {
                return None;
            }
            object.insert("args".to_string(), Value::Array(values));
        }

        let cwd = self.cwd.read(cx).text(cx);
        if cwd.trim().is_empty() {
            object.remove("cwd");
        } else {
            object.insert("cwd".to_string(), json!(cwd.trim()));
        }

        let env = self.env.read(cx).text(cx);
        let mut env_values = Map::new();
        for line in env.lines() {
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                return None;
            };
            env_values.insert(key.trim().to_string(), json!(value.trim()));
        }
        if env_values.is_empty() {
            object.remove("env");
        } else {
            object.insert("env".to_string(), Value::Object(env_values));
        }

        let debug = self.debug.read(cx).text(cx);
        if debug.trim().is_empty() {
            object.remove("debug");
        } else {
            object.insert("debug".to_string(), json!(debug.trim()));
        }

        if self.allow_concurrent_runs {
            object.insert("allow_concurrent_runs".to_string(), json!(true));
        } else {
            object.remove("allow_concurrent_runs");
        }

        Some(Value::Object(object))
    }
}

struct SingleLineField {
    editor: Entity<Editor>,
}

impl SingleLineField {
    fn new(
        text: String,
        placeholder: impl Into<SharedString>,
        window: &mut Window,
        cx: &mut Context<RunConfigForm>,
    ) -> Self {
        let placeholder = placeholder.into();
        let editor = cx.new(|cx| {
            let mut editor = Editor::single_line(window, cx);
            editor.set_placeholder_text(&placeholder, window, cx);
            editor.set_text(text, window, cx);
            editor
        });
        Self { editor }
    }
}

impl RunConfigForm {
    pub fn show(
        workspace: &mut Workspace,
        service: Entity<RunService>,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) {
        let project = workspace.project().clone();
        let fs = project.read(cx).fs().clone();
        let Some(root) = project
            .read(cx)
            .worktrees(cx)
            .next()
            .and_then(|worktree| worktree.read(cx).root_dir().map(|dir| dir.to_path_buf()))
        else {
            return;
        };
        let path = root.join(".zed").join(crate::model::RUN_CONFIG_FILE);
        let debug_path = root.join(".zed").join("debug.json");
        cx.spawn_in(window, async move |workspace, cx| {
            let content = fs.load(&path).await.unwrap_or_else(|_| "[]".to_string());
            let debug_content = fs.load(&debug_path).await.ok();
            workspace
                .update_in(cx, |workspace, window, cx| {
                    workspace.toggle_modal(window, cx, |window, cx| {
                        RunConfigForm::new(
                            path.clone(),
                            fs.clone(),
                            service.clone(),
                            content.clone(),
                            debug_content.clone(),
                            window,
                            cx,
                        )
                    });
                })
                .log_err();
        })
        .detach();
    }

    fn new(
        path: PathBuf,
        fs: Arc<dyn Fs>,
        service: Entity<RunService>,
        content: String,
        debug_content: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (values, load_error) = if content.trim().is_empty() {
            (Vec::new(), None)
        } else {
            match serde_json::from_str::<Vec<Value>>(&content) {
                Ok(values) => (values, None),
                Err(error) => (
                    Vec::new(),
                    Some(i18n::tr!(
                        "Run configurations are not valid JSON; saving would overwrite the file, so saving is disabled: {error}",
                        error = error
                    )),
                ),
            }
        };
        let mut entries = values
            .iter()
            .map(|value| RunConfigEntry::new(value, window, cx))
            .collect::<Vec<_>>();
        if entries.is_empty() {
            entries.push(RunConfigEntry::new(&Value::Null, window, cx));
        }
        let debug_labels = debug_content
            .and_then(|content| serde_json::from_str::<Vec<task::DebugScenario>>(&content).ok())
            .map(|scenarios| {
                scenarios
                    .into_iter()
                    .map(|scenario| scenario.label)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        Self {
            load_error,
            entries,
            selected: 0,
            debug_labels,
            error: None,
            path,
            fs,
            service,
            focus_handle: cx.focus_handle(),
            _subscriptions: Vec::new(),
        }
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.load_error.is_some() {
            self.error = Some(i18n::tr!(
                "The file is not valid JSON; fix the file before saving"
            ));
            cx.notify();
            return;
        }
        let mut values = Vec::new();
        let mut labels: Vec<String> = Vec::new();
        for entry in &self.entries {
            match entry.to_value(cx) {
                Some(value) => {
                    let label = value
                        .get("label")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string();
                    if labels.contains(&label) {
                        self.error = Some(i18n::tr!(
                            "Duplicate run configuration label: {label}",
                            label = label
                        ));
                        cx.notify();
                        return;
                    }
                    labels.push(label);
                    values.push(value);
                }
                None => {
                    self.error = Some(i18n::tr!(
                        "Name and command are required; arguments or environment variables are malformed"
                    ));
                    cx.notify();
                    return;
                }
            }
        }
        let content = serde_json::to_string_pretty(&values).unwrap_or_else(|_| "[]".to_string());
        let fs = self.fs.clone();
        let path = self.path.clone();
        let service = self.service.clone();
        self.error = None;
        cx.spawn_in(window, async move |this, cx| {
            let result = fs.write(&path, content.as_bytes()).await;
            this.update_in(cx, |this, _window, cx| match result {
                Ok(()) => {
                    service.update(cx, |service, cx| service.reload(cx));
                    cx.emit(DismissEvent);
                }
                Err(error) => {
                    this.error = Some(i18n::tr!("Failed to save: {error}", error = error));
                    cx.notify();
                }
            })
            .log_err();
        })
        .detach();
    }
}

impl EventEmitter<DismissEvent> for RunConfigForm {}

impl Focusable for RunConfigForm {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl ModalView for RunConfigForm {}

impl Render for RunConfigForm {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut entry_buttons = v_flex().gap_1().w(px(240.));
        for (index, entry) in self.entries.iter().enumerate() {
            let label = entry.label.read(cx).text(cx);
            entry_buttons = entry_buttons.child(
                Button::new(SharedString::from(format!("run-config-entry-{index}")), label)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.selected = index;
                        cx.notify();
                    })),
            );
        }

        let selected = self.selected.min(self.entries.len().saturating_sub(1));
        let debug_labels = self.debug_labels.clone();
        let debug_editor = self.entries.get(selected).map(|entry| entry.debug.clone());
        let mut form = v_flex().gap_2().flex_1();
        if let Some(entry) = self.entries.get(selected) {
            form = form
                .child(Label::new(i18n::tr!("Name")))
                .child(entry.label.clone())
                .child(Label::new(i18n::tr!("Command")))
                .child(entry.command.clone())
                .child(Label::new(i18n::tr!("Arguments")))
                .child(entry.args.clone())
                .child(Label::new(i18n::tr!("Working Directory")))
                .child(entry.cwd.clone())
                .child(Label::new(i18n::tr!("Environment Variables")))
                .child(entry.env.clone())
                .child(
                    h_flex()
                        .items_center()
                        .gap_2()
                        .child(Label::new(i18n::tr!("Debug Scenario")))
                        .child(entry.debug.clone())
                        .child(
                            PopoverMenu::new("run-config-debug-scenarios")
                                .menu(move |window, cx| {
                                    let labels = debug_labels.clone();
                                    let editor = debug_editor.clone();
                                    Some(ContextMenu::build(window, cx, move |mut menu, _window, _cx| {
                                        for label in labels {
                                            let editor = editor.clone();
                                            let label_for_editor = label.clone();
                                            menu = menu.entry(label, None, move |window, cx| {
                                                let Some(editor) = editor.as_ref() else {
                                                    return;
                                                };
                                                editor.update(cx, |editor, cx| {
                                                    editor.set_text(
                                                        label_for_editor.to_string(),
                                                        window,
                                                        cx,
                                                    );
                                                });
                                            });
                                        }
                                        menu
                                    }))
                                })
                                .trigger(Button::new("run-config-debug-pick", i18n::tr!("Select…")).label_size(LabelSize::Small)),
                        ),
                )
                .child(
                    Checkbox::new(
                        "run-config-allow-concurrent",
                        if entry.allow_concurrent_runs {
                            ToggleState::Selected
                        } else {
                            ToggleState::Unselected
                        },
                    )
                    .label(i18n::tr!("Allow multiple instances to run at once"))
                    .on_click(cx.listener(|this, _state: &ToggleState, _, cx| {
                        let selected = this.selected.min(this.entries.len().saturating_sub(1));
                        if let Some(entry) = this.entries.get_mut(selected) {
                            entry.allow_concurrent_runs = !entry.allow_concurrent_runs;
                        }
                        cx.notify();
                    })),
                );
        }

        v_flex()
            .w(px(820.))
            .max_h(px(720.))
            .gap_3()
            .p_4()
            .bg(cx.theme().colors().elevated_surface_background)
            .rounded_md()
            .child(
                h_flex()
                    .items_center()
                    .gap_2()
                    .child(Label::new(i18n::tr!("Run Configurations")))
                    .child(div().flex_1())
                    .child(Button::new("run-config-add", i18n::tr!("Add")).on_click(cx.listener(
                        |this, _, window, cx| {
                            this.entries
                                .push(RunConfigEntry::new(&Value::Null, window, cx));
                            this.selected = this.entries.len() - 1;
                            cx.notify();
                        },
                    )))
                    .child(Button::new("run-config-delete", i18n::tr!("Delete")).on_click(cx.listener(
                        |this, _, _, cx| {
                            if this.entries.len() > 1 {
                                this.entries.remove(this.selected);
                                this.selected = this.selected.min(this.entries.len() - 1);
                                cx.notify();
                            }
                        },
                    )))
                    .child(Button::new("run-config-save", i18n::tr!("Save")).on_click(cx.listener(
                        |this, _, window, cx| this.save(window, cx),
                    )))
                    .child(Button::new("run-config-cancel", i18n::tr!("Cancel")).on_click(cx.listener(
                        |_this, _, _, cx| cx.emit(DismissEvent),
                    ))),
            )
            .when_some(self.error.clone().or_else(|| self.load_error.clone()), |this, error| {
                this.child(Label::new(error).color(Color::Error))
            })
            .child(h_flex().gap_4().items_start().child(entry_buttons).child(form))
    }
}