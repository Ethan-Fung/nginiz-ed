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

pub struct DebugConfigModal {
    entries: Vec<DebugEntry>,
    selected: usize,
    error: Option<SharedString>,
    load_error: Option<SharedString>,
    path: PathBuf,
    fs: Arc<dyn Fs>,
    focus_handle: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

struct DebugEntry {
    label: Entity<Editor>,
    adapter: Entity<Editor>,
    request: Entity<Editor>,
    extra: Entity<Editor>,
}

fn single_line(
    text: String,
    placeholder: &str,
    window: &mut Window,
    cx: &mut Context<DebugConfigModal>,
) -> Entity<Editor> {
    cx.new(|cx| {
        let mut editor = Editor::single_line(window, cx);
        editor.set_placeholder_text(placeholder, window, cx);
        editor.set_text(text, window, cx);
        editor
    })
}

fn multi_line(
    text: String,
    placeholder: &str,
    window: &mut Window,
    cx: &mut Context<DebugConfigModal>,
) -> Entity<Editor> {
    cx.new(|cx| {
        let mut editor = Editor::multi_line(window, cx);
        editor.set_placeholder_text(placeholder, window, cx);
        editor.set_text(text, window, cx);
        editor
    })
}

impl DebugEntry {
    fn new(
        value: &Value,
        window: &mut Window,
        cx: &mut Context<DebugConfigModal>,
    ) -> Self {
        let mut object = value.as_object().cloned().unwrap_or_default();
        let label = object
            .remove("label")
            .and_then(|value| value.as_str().map(str::to_string))
            .unwrap_or_default();
        let adapter = object
            .remove("adapter")
            .and_then(|value| value.as_str().map(str::to_string))
            .unwrap_or_default();
        let request = object
            .remove("request")
            .and_then(|value| value.as_str().map(str::to_string))
            .unwrap_or_default();
        let extra_text = if object.is_empty() {
            String::new()
        } else {
            serde_json::to_string_pretty(&Value::Object(object)).unwrap_or_default()
        };
        Self {
            label: single_line(label, "配置名", window, cx),
            adapter: single_line(adapter, "适配器（如 Java）", window, cx),
            request: single_line(request, "launch 或 attach", window, cx),
            extra: multi_line(extra_text, "其余字段（JSON 对象）", window, cx),
        }
    }

    fn to_value(&self, cx: &mut Context<DebugConfigModal>) -> Option<Value> {
        let label = self.label.read(cx).text(cx).trim().to_string();
        let adapter = self.adapter.read(cx).text(cx).trim().to_string();
        let request = self.request.read(cx).text(cx).trim().to_string();
        if label.is_empty() || adapter.is_empty() {
            return None;
        }
        let extra_text = self.extra.read(cx).text(cx);
        let mut object = if extra_text.trim().is_empty() {
            Map::new()
        } else {
            match serde_json::from_str::<Value>(&extra_text) {
                Ok(Value::Object(object)) => object,
                _ => return None,
            }
        };
        object.insert("label".to_string(), json!(label));
        object.insert("adapter".to_string(), json!(adapter));
        if !request.is_empty() {
            object.insert("request".to_string(), json!(request));
        }
        Some(Value::Object(object))
    }
}

impl DebugConfigModal {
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
        let path = root.join(".zed").join("debug.json");
        cx.spawn_in(window, async move |workspace, cx| {
            let content = match fs.load(&path).await {
                Ok(content) => Ok(content),
                Err(error) if crate::is_not_found_error(&error) => Ok(String::new()),
                Err(error) => Err(i18n::tr!(
                    "Failed to read debug configurations from {path}: {error}",
                    path = path.display(),
                    error = error
                )),
            };
            workspace
                .update_in(cx, |workspace, window, cx| {
                    workspace.toggle_modal(window, cx, |window, cx| {
                        DebugConfigModal::new(path.clone(), fs.clone(), content.clone(), window, cx)
                    });
                })
                .log_err();
        })
        .detach();
    }

    fn new(
        path: PathBuf,
        fs: Arc<dyn Fs>,
        content: Result<String, SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (values, load_error) = match content {
            Ok(content) if content.trim().is_empty() => (Vec::new(), None),
            Ok(content) => match settings::parse_json_with_comments::<Vec<Value>>(&content) {
                Ok(values) => (values, None),
                Err(error) => (
                    Vec::new(),
                    Some(i18n::tr!(
                        "Debug configurations are not valid JSON; saving would overwrite the file, so saving is disabled: {error}",
                        error = error
                    )),
                ),
            },
            Err(error) => (Vec::new(), Some(error)),
        };
        let mut entries = if load_error.is_some() {
            Vec::new()
        } else {
            values
                .iter()
                .map(|value| DebugEntry::new(value, window, cx))
                .collect::<Vec<_>>()
        };
        if load_error.is_none() && entries.is_empty() {
            entries.push(DebugEntry::new(&Value::Null, window, cx));
        }
        Self {
            entries,
            selected: 0,
            error: None,
            load_error,
            path,
            fs,
            focus_handle: cx.focus_handle(),
            _subscriptions: Vec::new(),
        }
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(load_error) = self.load_error.clone() {
            self.error = Some(load_error);
            cx.notify();
            return;
        }
        let mut values = Vec::new();
        for entry in &self.entries {
            match entry.to_value(cx) {
                Some(value) => values.push(value),
                None => {
                    self.error =
                        Some("配置名与适配器必填；其余字段必须是合法 JSON 对象".into());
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
            this.update_in(cx, |this, _window, cx| match result {
                Ok(()) => cx.emit(DismissEvent),
                Err(error) => {
                    this.error = Some(format!("保存失败：{error}").into());
                    cx.notify();
                }
            })
            .log_err();
        })
        .detach();
    }

    #[cfg(test)]
    pub(crate) fn load_error_message(&self) -> Option<&SharedString> {
        self.load_error.as_ref()
    }

    #[cfg(test)]
    pub(crate) fn displayed_error(&self) -> Option<&SharedString> {
        self.error.as_ref().or(self.load_error.as_ref())
    }

    #[cfg(test)]
    pub(crate) fn entry_count(&self) -> usize {
        self.entries.len()
    }

    #[cfg(test)]
    pub(crate) fn save_for_test(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.save(window, cx);
    }

    #[cfg(test)]
    pub(crate) fn close_for_test(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        cx.emit(DismissEvent);
    }
}

impl EventEmitter<DismissEvent> for DebugConfigModal {}

impl Focusable for DebugConfigModal {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl ModalView for DebugConfigModal {}

impl Render for DebugConfigModal {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut entry_buttons = v_flex().gap_1().w(px(240.));
        for (ix, entry) in self.entries.iter().enumerate() {
            let label = entry.label.read(cx).text(cx);
            entry_buttons = entry_buttons.child(
                Button::new(SharedString::from(format!("debug-config-entry-{ix}")), label)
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
                .child(Label::new("配置名"))
                .child(entry.label.clone())
                .child(Label::new("适配器"))
                .child(entry.adapter.clone())
                .child(Label::new("请求类型"))
                .child(entry.request.clone())
                .child(Label::new(i18n::tr!("其余字段（JSON 对象）")))
                .child(entry.extra.clone());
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
                    .child(Label::new("调试配置"))
                    .child(div().flex_1())
                    .child(
                        Button::new(SharedString::from("debug-config-add"), "新增").on_click(
                            cx.listener(|this, _, window, cx| {
                                this.entries.push(DebugEntry::new(&Value::Null, window, cx));
                                this.selected = this.entries.len() - 1;
                                cx.notify();
                            }),
                        )
                        .disabled(self.load_error.is_some()),
                    )
                    .child(
                        Button::new(SharedString::from("debug-config-delete"), "删除")
                            .disabled(
                                self.load_error.is_some() || self.entries.len() <= 1,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                if this.entries.len() > 1 {
                                    this.entries.remove(this.selected);
                                    this.selected = this.selected.min(this.entries.len() - 1);
                                    cx.notify();
                                }
                            })),
                    )
                    .child(
                        div()
                            .debug_selector(|| "debug-config-save".into())
                            .child(
                                Button::new(SharedString::from("debug-config-save"), "保存")
                                    .disabled(self.load_error.is_some())
                                    .on_click(
                                        cx.listener(|this, _, window, cx| this.save(window, cx)),
                                    ),
                            ),
                    )
                    .child(
                        Button::new(SharedString::from("debug-config-cancel"), "取消").on_click(
                            cx.listener(|_, _, _, cx| cx.emit(DismissEvent)),
                        ),
                    ),
            )
            .when_some(self.error.clone().or_else(|| self.load_error.clone()), |this, error| {
                this.child(Label::new(error))
            })
            .child(h_flex().gap_4().items_start().child(entry_buttons).child(form))
    }
}
