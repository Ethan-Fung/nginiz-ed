use std::{path::PathBuf, sync::Arc};

use editor::Editor;
use gpui::{
    App, Context, DismissEvent, Entity, EventEmitter, FocusHandle, Focusable, IntoElement,
    ParentElement, Render, SharedString, Styled, Subscription, Window, div, px,
};
use project::Fs;
use serde_json::{Map, Value, json};
use theme::ActiveTheme;
use ui::{Button, Label, prelude::*};
use util::ResultExt;
use workspace::{ModalView, Workspace};

pub struct TaskConfigModal {
    entries: Vec<TaskEntry>,
    selected: usize,
    error: Option<SharedString>,
    path: PathBuf,
    fs: Arc<dyn Fs>,
    focus_handle: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

struct TaskEntry {
    label: Entity<Editor>,
    command: Entity<Editor>,
    args: Entity<Editor>,
    cwd: Entity<Editor>,
    env: Entity<Editor>,
    extra: Map<String, Value>,
}

impl TaskEntry {
    fn new(
        value: &Value,
        window: &mut Window,
        cx: &mut Context<TaskConfigModal>,
    ) -> Self {
        let object = value.as_object().cloned().unwrap_or_default();
        let text = |key: &str| {
            object
                .get(key)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string()
        };
        let args_text = object
            .get("args")
            .map(|args| match args {
                Value::Array(values) => values
                    .iter()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join(" "),
                Value::String(text) => text.clone(),
                _ => String::new(),
            })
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

        let label_text = text("label");
        let command_text = text("command");
        let cwd_text = text("cwd");
        let mut extra = object;
        for key in ["label", "command", "args", "cwd", "env"] {
            extra.remove(key);
        }

        Self {
            label: SingleLineField::new(label_text, "任务名", window, cx).editor,
            command: SingleLineField::new(command_text, "命令", window, cx).editor,
            args: SingleLineField::new(args_text, "参数（空格分隔）", window, cx).editor,
            cwd: SingleLineField::new(cwd_text, "工作目录（可选）", window, cx).editor,
            env: SingleLineField::new(env_text, "环境变量（每行 KEY=VALUE）", window, cx)
                .editor,
            extra,
        }
    }

    fn to_value(&self, cx: &mut Context<TaskConfigModal>) -> Option<Value> {
        let label = self.label.read(cx).text(cx);
        let command = self.command.read(cx).text(cx);
        if label.trim().is_empty() || command.trim().is_empty() {
            return None;
        }
        let mut object = self.extra.clone();
        object.insert("label".to_string(), json!(label.trim()));
        object.insert("command".to_string(), json!(command.trim()));

        let args = self.args.read(cx).text(cx);
        let args = if args.trim().is_empty() {
            None
        } else {
            Some(parse_args(args.trim()))
        };
        match args {
            Some(Some(args)) => {
                object.insert("args".to_string(), Value::Array(args));
            }
            Some(None) => return None,
            None => {
                object.remove("args");
            }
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

        Some(Value::Object(object))
    }
}

struct SingleLineField {
    editor: Entity<Editor>,
}

impl SingleLineField {
    fn new(
        text: String,
        placeholder: &str,
        window: &mut Window,
        cx: &mut Context<TaskConfigModal>,
    ) -> Self {
        let editor = cx.new(|cx| {
            let mut editor = Editor::single_line(window, cx);
            editor.set_placeholder_text(placeholder, window, cx);
            editor.set_text(text, window, cx);
            editor
        });
        Self { editor }
    }
}

fn parse_args(text: &str) -> Option<Vec<Value>> {
    if let Ok(values) = serde_json::from_str::<Vec<Value>>(text) {
        return Some(values);
    }
    let values = text
        .split_whitespace()
        .map(|value| Value::String(value.to_string()))
        .collect::<Vec<_>>();
    Some(values)
}

impl TaskConfigModal {
    pub fn show(
        workspace: &mut Workspace,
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
        let path = root.join(".zed").join("tasks.json");
        cx.spawn_in(window, async move |workspace, cx| {
            let content = fs.load(&path).await.unwrap_or_default();
            workspace
                .update_in(cx, |workspace, window, cx| {
                    workspace.toggle_modal(window, cx, |window, cx| {
                        TaskConfigModal::new(
                            path.clone(),
                            fs.clone(),
                            content.clone(),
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
        content: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let values = serde_json::from_str::<Vec<Value>>(&content).unwrap_or_default();
        let mut entries = values
            .iter()
            .map(|value| TaskEntry::new(value, window, cx))
            .collect::<Vec<_>>();
        if entries.is_empty() {
            entries.push(TaskEntry::new(&Value::Null, window, cx));
        }
        Self {
            entries,
            selected: 0,
            error: None,
            path,
            fs,
            focus_handle: cx.focus_handle(),
            _subscriptions: Vec::new(),
        }
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut values = Vec::new();
        for entry in &self.entries {
            match entry.to_value(cx) {
                Some(value) => values.push(value),
                None => {
                    self.error = Some("任务名与命令必填；参数或环境变量格式不正确".into());
                    cx.notify();
                    return;
                }
            }
        }
        let content =
            serde_json::to_string_pretty(&values).unwrap_or_else(|_| "[]".to_string());
        let fs = self.fs.clone();
        let path = self.path.clone();
        self.error = None;
        cx.spawn_in(window, async move |this, cx| {
            let result = fs.write(&path, content.as_bytes()).await;
            this.update_in(cx, |this, window, cx| {
                match result {
                    Ok(()) => {
                        cx.emit(DismissEvent);
                        window.dispatch_action(Box::new(crate::Refresh), cx);
                    }
                    Err(error) => {
                        this.error = Some(format!("保存失败：{error}").into());
                        cx.notify();
                    }
                }
            })
            .log_err();
        })
        .detach();
    }
}

impl EventEmitter<DismissEvent> for TaskConfigModal {}

impl Focusable for TaskConfigModal {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl ModalView for TaskConfigModal {}

impl Render for TaskConfigModal {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut entry_buttons = v_flex().gap_1().w(px(240.));
        for (ix, entry) in self.entries.iter().enumerate() {
            let label = entry.label.read(cx).text(cx);
            entry_buttons = entry_buttons.child(
                Button::new(SharedString::from(format!("task-config-entry-{ix}")), label)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.selected = ix;
                        cx.notify();
                    })),
            );
        }

        let selected = self.selected.min(self.entries.len().saturating_sub(1));
        let mut form = v_flex().gap_2().flex_1();
        if let Some(entry) = self.entries.get(selected) {
            form = form
                .child(Label::new("任务名"))
                .child(entry.label.clone())
                .child(Label::new("命令"))
                .child(entry.command.clone())
                .child(Label::new("参数"))
                .child(entry.args.clone())
                .child(Label::new("工作目录"))
                .child(entry.cwd.clone())
                .child(Label::new("环境变量"))
                .child(entry.env.clone());
        }

        v_flex()
            .w(px(760.))
            .max_h(px(680.))
            .gap_3()
            .p_4()
            .bg(cx.theme().colors().elevated_surface_background)
            .rounded_md()
            .child(
                h_flex()
                    .items_center()
                    .gap_2()
                    .child(Label::new("运行配置"))
                    .child(div().flex_1())
                    .child(
                        Button::new(SharedString::from("task-config-add"), "新增").on_click(
                            cx.listener(|this, _, window, cx| {
                                this.entries.push(TaskEntry::new(&Value::Null, window, cx));
                                this.selected = this.entries.len() - 1;
                                cx.notify();
                            }),
                        ),
                    )
                    .child(
                        Button::new(SharedString::from("task-config-delete"), "删除").on_click(
                            cx.listener(|this, _, _, cx| {
                                if this.entries.len() > 1 {
                                    this.entries.remove(this.selected);
                                    this.selected = this.selected.min(this.entries.len() - 1);
                                    cx.notify();
                                }
                            }),
                        ),
                    )
                    .child(
                        Button::new(SharedString::from("task-config-save"), "保存").on_click(
                            cx.listener(|this, _, window, cx| this.save(window, cx)),
                        ),
                    )
                    .child(
                        Button::new(SharedString::from("task-config-cancel"), "取消").on_click(
                            cx.listener(|_, _, _, cx| cx.emit(DismissEvent)),
                        ),
                    ),
            )
            .when_some(self.error.clone(), |this, error| {
                this.child(Label::new(error))
            })
            .child(h_flex().gap_4().items_start().child(entry_buttons).child(form))
    }
}
