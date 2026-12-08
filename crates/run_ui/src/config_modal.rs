use std::collections::hash_map::Entry;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use editor::Editor;
use gpui::{
    App, Context, DismissEvent, Entity, EventEmitter, FocusHandle, Focusable, IntoElement,
    ParentElement, PathPromptOptions, Render, SharedString, StatefulInteractiveElement as _,
    Styled, Subscription, Window, div, px,
};
use project::Fs;
use serde_json::{Map, Value, json};
use theme::ActiveTheme;
use ui::{
    Button, ContextMenu, IconButton, IconName, Label, PopoverMenu, Tooltip, prelude::*,
};
use util::ResultExt;
use workspace::{ModalView, Workspace};

use crate::RunService;
use crate::model::{LaunchMode, NpmPackageManager, RunType};

pub struct RunConfigForm {
    load_error: Option<SharedString>,
    entries: Vec<RunConfigEntry>,
    selected: usize,
    debug_labels: Vec<SharedString>,
    scripts: Vec<SharedString>,
    scripts_error: Option<SharedString>,
    scripts_cache: HashMap<String, Vec<SharedString>>,
    modules: Vec<SharedString>,
    modules_error: Option<SharedString>,
    modules_cache: HashMap<String, Vec<SharedString>>,
    root: PathBuf,
    error: Option<SharedString>,
    path: PathBuf,
    fs: Arc<dyn Fs>,
    service: Entity<RunService>,
    focus_handle: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

#[derive(Clone, Copy)]
enum PickerTarget {
    MavenRoot,
    JarPath,
    MainClass,
    PackageJson,
}

struct RunConfigEntry {    kind: RunType,
    label: Entity<Editor>,
    command: Entity<Editor>,
    args: Entity<Editor>,
    cwd: Entity<Editor>,
    env: Entity<Editor>,
    debug: Entity<Editor>,
    before: Entity<Editor>,
    package_json: Entity<Editor>,
    package_manager: NpmPackageManager,
    script: Entity<Editor>,
    maven_root: Entity<Editor>,
    module: Entity<Editor>,
    main_class: Entity<Editor>,
    profiles: Entity<Editor>,
    jvm_options: Entity<Editor>,
    launch_mode: LaunchMode,
    jar_path: Entity<Editor>,
    build_before_run: bool,
    allow_concurrent_runs: bool,
    raw: Map<String, Value>,
}

const KNOWN_KEYS: [&str; 20] = [
    "label",
    "command",
    "args",
    "cwd",
    "env",
    "debug",
    "before",
    "allow_concurrent_runs",
    "type",
    "package_json",
    "package_manager",
    "script",
    "maven_root",
    "module",
    "main_class",
    "profiles",
    "jvm_options",
    "launch_mode",
    "jar_path",
    "build_before_run",
];

fn text_field(value: &Value, key: &str) -> String {
    value
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

fn bool_field(value: &Value, key: &str) -> bool {
    value.get(key).and_then(Value::as_bool).unwrap_or(false)
}

fn args_text(value: &Value) -> String {
    value
        .get("args")
        .and_then(Value::as_array)
        .map(|args| {
            args.iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join("\n")
        })
        .unwrap_or_default()
}

fn env_text(value: &Value) -> String {
    value
        .get("env")
        .and_then(Value::as_object)
        .map(|env| {
            env.iter()
                .filter_map(|(key, value)| value.as_str().map(|value| format!("{key}={value}")))
                .collect::<Vec<_>>()
                .join("\n")
        })
        .unwrap_or_default()
}

impl RunConfigEntry {
    fn new(
        value: &Value,
        window: &mut Window,
        cx: &mut Context<RunConfigForm>,
    ) -> Self {
        let object = value.as_object().cloned().unwrap_or_default();
        let kind = object
            .get("type")
            .and_then(Value::as_str)
            .and_then(RunType::parse)
            .unwrap_or(RunType::Command);
        let package_manager = object
            .get("package_manager")
            .and_then(Value::as_str)
            .and_then(NpmPackageManager::parse)
            .unwrap_or(NpmPackageManager::Npm);
        let launch_mode = object
            .get("launch_mode")
            .and_then(Value::as_str)
            .and_then(LaunchMode::parse)
            .unwrap_or(LaunchMode::Maven);
        let mut raw = object;
        for key in KNOWN_KEYS {
            raw.remove(key);
        }

        Self {
            kind,
            label: editor(text_field(value, "label"), "Name", false, window, cx),
            command: editor(text_field(value, "command"), "Command", false, window, cx),
            args: editor(
                args_text(value),
                "Arguments, one per line",
                true,
                window,
                cx,
            ),
            cwd: editor(text_field(value, "cwd"), "Working Directory", false, window, cx),
            env: editor(
                env_text(value),
                "KEY=VALUE, one per line",
                true,
                window,
                cx,
            ),
            debug: editor(
                text_field(value, "debug"),
                "Debug scenario name (optional)",
                false,
                window,
                cx,
            ),
            before: editor(
                text_field(value, "before"),
                "Command to run before launch (optional)",
                false,
                window,
                cx,
            ),
            package_json: editor(
                text_field(value, "package_json"),
                "package.json",
                false,
                window,
                cx,
            ),
            package_manager,
            script: editor(text_field(value, "script"), "Script", false, window, cx),
            maven_root: editor(
                text_field(value, "maven_root"),
                "Maven root, e.g. ext-platform-server",
                false,
                window,
                cx,
            ),
            module: editor(
                text_field(value, "module"),
                "Module, e.g. jonter-admin",
                false,
                window,
                cx,
            ),
            main_class: editor(
                text_field(value, "main_class"),
                "Main class (optional)",
                false,
                window,
                cx,
            ),
            profiles: editor(
                text_field(value, "profiles"),
                "Profiles, comma separated",
                false,
                window,
                cx,
            ),
            jvm_options: editor(
                text_field(value, "jvm_options"),
                "JVM options",
                false,
                window,
                cx,
            ),
            launch_mode,
            jar_path: editor(
                text_field(value, "jar_path"),
                "Path to the packaged JAR",
                false,
                window,
                cx,
            ),
            build_before_run: bool_field(value, "build_before_run"),
            allow_concurrent_runs: bool_field(value, "allow_concurrent_runs"),
            raw,
        }
    }

    fn to_value(&self, cx: &mut App) -> anyhow::Result<Value> {
        let label = self.label.read(cx).text(cx);
        if label.trim().is_empty() {
            anyhow::bail!("{}", i18n::tr!("Name is required"));
        }
        let mut object = self.raw.clone();
        object.insert("label".to_string(), json!(label.trim()));

        let mut environment = Map::new();
        for line in self.env.read(cx).text(cx).lines() {
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                anyhow::bail!(
                    "{}",
                    i18n::tr!("Environment variables must use KEY=VALUE, one per line")
                );
            };
            let key = key.trim();
            if key.is_empty() {
                anyhow::bail!("{}", i18n::tr!("Environment variable names cannot be empty"));
            }
            environment.insert(key.to_string(), json!(value.trim()));
        }
        if environment.is_empty() {
            object.remove("env");
        } else {
            object.insert("env".to_string(), Value::Object(environment));
        }

        let args = self
            .args
            .read(cx)
            .text(cx)
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .map(str::to_string)
            .collect::<Vec<_>>();
        if args.is_empty() {
            object.remove("args");
        } else {
            object.insert("args".to_string(), json!(args));
        }

        let debug = self.debug.read(cx).text(cx);
        if debug.trim().is_empty() {
            object.remove("debug");
        } else {
            object.insert("debug".to_string(), json!(debug.trim()));
        }

        let before = self.before.read(cx).text(cx);
        if before.trim().is_empty() {
            object.remove("before");
        } else {
            object.insert("before".to_string(), json!(before.trim()));
        }

        if self.allow_concurrent_runs {
            object.insert("allow_concurrent_runs".to_string(), json!(true));
        } else {
            object.remove("allow_concurrent_runs");
        }

        match self.kind {
            RunType::Command => {
                let command = self.command.read(cx).text(cx);
                if command.trim().is_empty() {
                    anyhow::bail!("{}", i18n::tr!("Command is required"));
                }
                object.remove("type");
                object.insert("command".to_string(), json!(command.trim()));
                let cwd = self.cwd.read(cx).text(cx);
                if cwd.trim().is_empty() {
                    object.remove("cwd");
                } else {
                    object.insert("cwd".to_string(), json!(cwd.trim()));
                }
            }
            RunType::Npm => {
                let script = self.script.read(cx).text(cx);
                if script.trim().is_empty() {
                    anyhow::bail!("{}", i18n::tr!("npm configurations need a script"));
                }
                let package_json = self.package_json.read(cx).text(cx);
                object.insert("type".to_string(), json!(RunType::Npm.as_str()));
                object.insert(
                    "package_json".to_string(),
                    json!(if package_json.trim().is_empty() {
                        "package.json"
                    } else {
                        package_json.trim()
                    }),
                );
                object.insert(
                    "package_manager".to_string(),
                    json!(self.package_manager.as_str()),
                );
                object.insert("script".to_string(), json!(script.trim()));
                object.remove("cwd");
            }
            RunType::SpringBoot => {
                let jar_path = self.jar_path.read(cx).text(cx);
                if self.launch_mode == LaunchMode::Jar && jar_path.trim().is_empty() {
                    anyhow::bail!("{}", i18n::tr!("Packaged JAR runs need a JAR path"));
                }
                object.insert("type".to_string(), json!(RunType::SpringBoot.as_str()));
                object.insert(
                    "maven_root".to_string(),
                    json!(self.maven_root.read(cx).text(cx).trim()),
                );
                object.insert(
                    "module".to_string(),
                    json!(self.module.read(cx).text(cx).trim()),
                );
                object.insert(
                    "main_class".to_string(),
                    json!(self.main_class.read(cx).text(cx).trim()),
                );
                object.insert(
                    "profiles".to_string(),
                    json!(self.profiles.read(cx).text(cx).trim()),
                );
                object.insert(
                    "jvm_options".to_string(),
                    json!(self.jvm_options.read(cx).text(cx).trim()),
                );
                object.insert(
                    "launch_mode".to_string(),
                    json!(self.launch_mode.as_str()),
                );
                object.insert("jar_path".to_string(), json!(jar_path.trim()));
                object.insert(
                    "build_before_run".to_string(),
                    json!(self.build_before_run),
                );
                object.remove("cwd");
            }
        }

        Ok(Value::Object(object))
    }
}

fn editor(
    text: String,
    placeholder: impl Into<SharedString>,
    multiline: bool,
    window: &mut Window,
    cx: &mut Context<RunConfigForm>,
) -> Entity<Editor> {
    let placeholder = placeholder.into();
    cx.new(|cx| {
        let mut editor = if multiline {
            Editor::multi_line(window, cx)
        } else {
            Editor::single_line(window, cx)
        };
        if multiline {
            editor.set_show_gutter(false, cx);
            editor.set_show_line_numbers(false, cx);
        }
        editor.set_placeholder_text(&placeholder, window, cx);
        editor.set_text(text, window, cx);
        editor
    })
}

fn npm_package_json(value: &Value) -> Option<String> {
    let object = value.as_object()?;
    if object.get("type").and_then(Value::as_str) != Some(RunType::Npm.as_str()) {
        return None;
    }
    Some(
        object
            .get("package_json")
            .and_then(Value::as_str)
            .unwrap_or("package.json")
            .to_string(),
    )
}

fn parse_scripts(content: &str) -> Vec<SharedString> {
    serde_json::from_str::<Value>(content)
        .ok()
        .and_then(|value| {
            value
                .get("scripts")
                .and_then(Value::as_object)
                .map(|scripts| {
                    scripts
                        .keys()
                        .map(|script| SharedString::from(script.clone()))
                        .collect()
                })
        })
        .unwrap_or_default()
}

fn labeled_field(
    label: SharedString,
    editor: Entity<Editor>,
    multiline: bool,
    cx: &App,
) -> impl IntoElement {
    let height = if multiline { px(40.) } else { px(30.) };
    v_flex()
        .gap_1()
        .flex_1()
        .child(Label::new(label).size(LabelSize::Small).color(Color::Muted))
        .child(
            div()
                .w_full()
                .h(height)
                .px_2()
                .py_1()
                .rounded_md()
                .border_1()
                .border_color(cx.theme().colors().border)
                .bg(cx.theme().colors().editor_background)
                .child(editor),
        )
}

fn toggle_row(
    id: &'static str,
    label: SharedString,
    selected: bool,
    on_click: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
    cx: &App,
) -> impl IntoElement {
    h_flex()
        .id(id)
        .items_center()
        .gap_2()
        .cursor_pointer()
        .child(
            div()
                .flex()
                .items_center()
                .justify_center()
                .size(px(18.))
                .rounded_sm()
                .border_1()
                .border_color(Color::Muted.color(cx))
                .when(selected, |this| {
                    this.child(
                        div()
                            .size(px(10.))
                            .rounded_sm()
                            .bg(Color::Accent.color(cx)),
                    )
                }),
        )
        .child(Label::new(label).size(LabelSize::Small))
        .on_click(on_click)
}

fn editor_chrome(
    editor: Entity<Editor>,
    height: gpui::Pixels,
    cx: &App,
) -> impl IntoElement {
    div()
        .flex_1()
        .h(height)
        .px_2()
        .py_1()
        .rounded_md()
        .border_1()
        .border_color(cx.theme().colors().border)
        .bg(cx.theme().colors().editor_background)
        .child(editor)
}

fn labeled_pick_field(
    label: SharedString,
    editor: Entity<Editor>,
    pick_id: &'static str,
    icon: IconName,
    on_pick: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
    cx: &App,
) -> impl IntoElement {
    v_flex()
        .gap_1()
        .flex_1()
        .child(Label::new(label).size(LabelSize::Small).color(Color::Muted))
        .child(
            h_flex()
                .gap_1()
                .items_center()
                .child(
                    div()
                        .flex_1()
                        .h(px(30.))
                        .px_2()
                        .py_1()
                        .rounded_md()
                        .border_1()
                        .border_color(cx.theme().colors().border)
                        .bg(cx.theme().colors().editor_background)
                        .child(editor),
                )
                .child(
                    IconButton::new(pick_id, icon)
                        .tooltip(Tooltip::text(i18n::tr!("Browse")))
                        .on_click(on_pick),
                ),
        )
}

/// Lists one-level Maven modules (directories with a pom.xml) under the
/// configured Maven root. Runs on the background executor, never on the UI thread.
fn scan_maven_modules(root: &std::path::Path, maven_root: &str) -> Vec<SharedString> {
    let base = if maven_root.trim().is_empty() {
        root.to_path_buf()
    } else {
        root.join(maven_root.trim())
    };
    let Ok(entries) = std::fs::read_dir(&base) else {
        return Vec::new();
    };
    let mut modules = entries
        .flatten()
        .filter(|entry| entry.file_type().map(|kind| kind.is_dir()).unwrap_or(false))
        .filter(|entry| entry.path().join("pom.xml").is_file())
        .filter_map(|entry| entry.file_name().to_str().map(SharedString::from))
        .collect::<Vec<_>>();
    modules.sort();
    modules
}

fn read_main_class(path: &std::path::Path) -> Option<String> {
    let content = std::fs::read_to_string(path).ok()?;
    let package = content.lines().find_map(|line| {
        let line = line.trim();
        line.strip_prefix("package ")
            .map(|rest| rest.trim_end_matches(';').trim().to_string())
    });
    let stem = path.file_stem()?.to_str()?;
    Some(match package {
        Some(package) if !package.is_empty() => format!("{package}.{stem}"),
        _ => stem.to_string(),
    })
}

fn path_for_config(root: &std::path::Path, path: &std::path::Path) -> String {
    path.strip_prefix(root)
        .map(|relative| relative.to_string_lossy().replace('\\', "/"))
        .unwrap_or_else(|_| path.to_string_lossy().replace('\\', "/"))
}

struct RunConfigFormInit {
    path: PathBuf,
    root: PathBuf,
    fs: Arc<dyn Fs>,
    service: Entity<RunService>,
    content: String,
    debug_content: Option<String>,
    scripts_cache: HashMap<String, Vec<SharedString>>,
    modules_cache: HashMap<String, Vec<SharedString>>,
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
            let mut scripts_cache = HashMap::default();
            let mut modules_cache = HashMap::default();
            if let Ok(values) = serde_json::from_str::<Vec<Value>>(&content) {
                for value in &values {
                    if let Some(package_json) = npm_package_json(value) {
                        if let Entry::Vacant(slot) = scripts_cache.entry(package_json) {
                            let package_json = slot.key().clone();
                            let package_path = root.join(&package_json);
                            if let Ok(package_content) = fs.load(&package_path).await {
                                slot.insert(parse_scripts(&package_content));
                            }
                        }
                    }
                    if value.get("type").and_then(Value::as_str)
                        == Some(RunType::SpringBoot.as_str())
                    {
                        let maven_root = value
                            .get("maven_root")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_string();
                        if let Entry::Vacant(slot) = modules_cache.entry(maven_root) {
                            let scan_root = root.clone();
                            let scan_maven_root = slot.key().clone();
                            let modules = cx
                                .background_spawn(async move {
                                    scan_maven_modules(&scan_root, &scan_maven_root)
                                })
                                .await;
                            slot.insert(modules);
                        }
                    }
                }
            }
            workspace
                .update_in(cx, |workspace, window, cx| {
                    workspace.toggle_modal(window, cx, |window, cx| {
                        RunConfigForm::new(
                            RunConfigFormInit {
                                path: path.clone(),
                                root: root.clone(),
                                fs: fs.clone(),
                                service: service.clone(),
                                content: content.clone(),
                                debug_content: debug_content.clone(),
                                scripts_cache: scripts_cache.clone(),
                                modules_cache: modules_cache.clone(),
                            },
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
        init: RunConfigFormInit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let RunConfigFormInit {
            path,
            root,
            fs,
            service,
            content,
            debug_content,
            scripts_cache,
            modules_cache,
        } = init;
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
        let mut this = Self {
            load_error,
            entries,
            selected: 0,
            debug_labels,
            scripts: Vec::new(),
            scripts_error: None,
            scripts_cache,
            modules: Vec::new(),
            modules_error: None,
            modules_cache,
            root,
            error: None,
            path,
            fs,
            service,
            focus_handle: cx.focus_handle(),
            _subscriptions: Vec::new(),
        };
        this.refresh_scripts_from_cache(cx);
        this.refresh_modules_from_cache(cx);
        this
    }

    fn refresh_modules_from_cache(&mut self, cx: &App) {
        let key = self
            .entries
            .get(self.selected)
            .map(|entry| entry.maven_root.read(cx).text(cx).trim().to_string())
            .unwrap_or_default();
        self.modules = self.modules_cache.get(&key).cloned().unwrap_or_default();
    }

    fn reload_modules(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(entry) = self.entries.get(self.selected) else {
            return;
        };
        let key = entry.maven_root.read(cx).text(cx).trim().to_string();
        let scan_root = self.root.clone();
        let key_for_update = key.clone();
        self.modules_error = None;
        cx.spawn_in(window, async move |this, cx| {
            let modules = cx
                .background_spawn(async move { scan_maven_modules(&scan_root, &key_for_update) })
                .await;
            let key_for_update = key.clone();
            this.update_in(cx, |this, _window, cx| {
                this.modules_cache.insert(key_for_update, modules.clone());
                this.modules = modules;
                this.modules_error = None;
                cx.notify();
            })
            .log_err();
        })
        .detach();
    }

    fn pick_path(
        &mut self,
        index: usize,
        target: PickerTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (files, directories, prompt) = match target {
            PickerTarget::MavenRoot => (false, true, i18n::tr!("Select Maven root")),
            PickerTarget::JarPath => (true, false, i18n::tr!("Select JAR file")),
            PickerTarget::MainClass => (true, false, i18n::tr!("Select main class")),
            PickerTarget::PackageJson => (true, false, i18n::tr!("Select package.json")),
        };
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files,
            directories,
            multiple: false,
            prompt: Some(prompt),
        });
        let root = self.root.clone();
        cx.spawn_in(window, async move |this, cx| {
            let picked = match receiver.await {
                Ok(Ok(Some(paths))) => paths.into_iter().next(),
                _ => None,
            };
            let Some(path) = picked else {
                return;
            };
            let value = match target {
                PickerTarget::MainClass => {
                    let class_path = path.clone();
                    cx.background_spawn(async move { read_main_class(&class_path) })
                        .await
                        .unwrap_or_else(|| path_for_config(&root, &path))
                }
                _ => path_for_config(&root, &path),
            };
            this.update_in(cx, |this, window, cx| {
                let Some(entry) = this.entries.get_mut(index) else {
                    return;
                };
                let editor = match target {
                    PickerTarget::MavenRoot => entry.maven_root.clone(),
                    PickerTarget::JarPath => entry.jar_path.clone(),
                    PickerTarget::MainClass => entry.main_class.clone(),
                    PickerTarget::PackageJson => entry.package_json.clone(),
                };
                editor.update(cx, |editor, cx| {
                    editor.set_text(value, window, cx);
                });
                match target {
                    PickerTarget::MavenRoot => this.reload_modules(window, cx),
                    PickerTarget::PackageJson => this.reload_scripts(window, cx),
                    _ => {}
                }
                cx.notify();
            })
            .log_err();
        })
        .detach();
    }

    fn refresh_scripts_from_cache(&mut self, cx: &App) {
        let key = self
            .entries
            .get(self.selected)
            .map(|entry| entry.package_json.read(cx).text(cx).trim().to_string())
            .unwrap_or_default();
        self.scripts = self.scripts_cache.get(&key).cloned().unwrap_or_default();
    }

    fn add_entry(
        &mut self,
        kind: RunType,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut value = json!({});
        match kind {
            RunType::Command => {}
            RunType::Npm => {
                value = json!({
                    "type": RunType::Npm.as_str(),
                    "package_json": "package.json",
                    "package_manager": NpmPackageManager::Npm.as_str(),
                });
            }
            RunType::SpringBoot => {
                value = json!({ "type": RunType::SpringBoot.as_str() });
            }
        }
        self.entries.push(RunConfigEntry::new(&value, window, cx));
        self.selected = self.entries.len() - 1;
        self.refresh_scripts_from_cache(cx);
        self.error = None;
        if kind == RunType::Npm {
            self.reload_scripts(window, cx);
        }
        cx.notify();
    }

    fn set_type(&mut self, index: usize, kind: RunType, cx: &mut Context<Self>) {
        if let Some(entry) = self.entries.get_mut(index) {
            entry.kind = kind;
            if kind == RunType::SpringBoot && entry.launch_mode == LaunchMode::Jar {
                entry.build_before_run = true;
            }
        }
        self.refresh_scripts_from_cache(cx);
        cx.notify();
    }

    fn reload_scripts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(entry) = self.entries.get(self.selected) else {
            return;
        };
        let key = entry.package_json.read(cx).text(cx).trim().to_string();
        if key.is_empty() {
            return;
        }
        let path = self.root.join(&key);
        let fs = self.fs.clone();
        self.scripts_error = None;
        cx.spawn_in(window, async move |this, cx| {
            let loaded = fs.load(&path).await;
            let key_for_update = key.clone();
            this.update_in(cx, |this, _window, cx| {
                match loaded {
                    Ok(content) => {
                        let scripts = parse_scripts(&content);
                        this.scripts_cache.insert(key_for_update, scripts.clone());
                        this.scripts = scripts;
                        this.scripts_error = None;
                    }
                    Err(error) => {
                        this.scripts_error = Some(i18n::tr!(
                            "Failed to read package.json: {error}",
                            error = error
                        ));
                    }
                }
                cx.notify();
            })
            .log_err();
        })
        .detach();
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
        let mut error: Option<SharedString> = None;
        for entry in &self.entries {
            match entry.to_value(cx) {
                Ok(value) => {
                    let label = value
                        .get("label")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string();
                    if labels.contains(&label) {
                        error = Some(i18n::tr!(
                            "Duplicate run configuration label: {label}",
                            label = label
                        ));
                        break;
                    }
                    labels.push(label);
                    values.push(value);
                }
                Err(entry_error) => {
                    error = Some(SharedString::from(entry_error.to_string()));
                    break;
                }
            }
        }
        if let Some(error) = error {
            self.error = Some(error);
            cx.notify();
            return;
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
        let entity = cx.entity();
        let selected = self.selected.min(self.entries.len().saturating_sub(1));

        let mut entry_buttons = v_flex()
            .id("run-config-entries")
            .gap_1()
            .w(px(240.))
            .max_h(px(520.))
            .overflow_y_scroll();
        for (index, entry) in self.entries.iter().enumerate() {
            let label = SharedString::from(format!(
                "{} · {}",
                entry.kind.short_label(),
                entry.label.read(cx).text(cx)
            ));
            entry_buttons = entry_buttons.child(
                Button::new(SharedString::from(format!("run-config-entry-{index}")), label)
                    .label_size(LabelSize::Small)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.selected = index;
                        this.refresh_scripts_from_cache(cx);
                        this.refresh_modules_from_cache(cx);
                        cx.notify();
                    })),
            );
        }

        let mut body = v_flex()
            .id("run-config-body")
            .gap_1()
            .flex_1()
            .max_h(px(400.))
            .overflow_y_scroll();
        if let Some(entry) = self.entries.get(selected) {
            let kind = entry.kind;
            let debug_labels = self.debug_labels.clone();
            let debug_editor = entry.debug.clone();
            let mut type_row = h_flex()
                .items_center()
                .gap_2()
                .child(Label::new(i18n::tr!("Type")));
            for run_type in [RunType::Command, RunType::Npm, RunType::SpringBoot] {
                type_row = type_row.child(
                    Button::new(
                        SharedString::from(format!("run-config-kind-{}", run_type.as_str())),
                        run_type.label(),
                    )
                    .label_size(LabelSize::Small)
                    .disabled(kind == run_type)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.set_type(selected, run_type, cx);
                    })),
                );
            }
            let allow_concurrent = entry.allow_concurrent_runs;
            body = body
                .child(type_row)
                .child(
                    h_flex()
                        .gap_3()
                        .items_end()
                        .child(labeled_field(
                            i18n::tr!("Name"),
                            entry.label.clone(),
                            false,
                            cx,
                        ))
                        .child(toggle_row(
                            "run-config-allow-concurrent",
                            i18n::tr!("Allow multiple instances"),
                            allow_concurrent,
                            cx.listener(|this, _: &gpui::ClickEvent, _, cx| {
                                let selected =
                                    this.selected.min(this.entries.len().saturating_sub(1));
                                if let Some(entry) = this.entries.get_mut(selected) {
                                    entry.allow_concurrent_runs = !entry.allow_concurrent_runs;
                                }
                                cx.notify();
                            }),
                            cx,
                        )),
                )
                .child(
                    h_flex()
                        .gap_2()
                        .items_end()
                        .child(labeled_field(
                            i18n::tr!("Debug Scenario"),
                            entry.debug.clone(),
                            false,
                            cx,
                        ))
                        .child(
                            PopoverMenu::new("run-config-debug-scenarios")
                                .menu(move |window, cx| {
                                    let labels = debug_labels.clone();
                                    let editor = debug_editor.clone();
                                    Some(ContextMenu::build(
                                        window,
                                        cx,
                                        move |mut menu, _window, _cx| {
                                            for label in labels.clone() {
                                                let editor = editor.clone();
                                                let label_for_editor = label.clone();
                                                menu = menu.entry(
                                                    label,
                                                    None,
                                                    move |window, cx| {
                                                        editor.update(cx, |editor, cx| {
                                                            editor.set_text(
                                                                label_for_editor.to_string(),
                                                                window,
                                                                cx,
                                                            );
                                                        });
                                                    },
                                                );
                                            }
                                            menu
                                        },
                                    ))
                                })
                                .trigger(
                                    Button::new("run-config-debug-pick", i18n::tr!("Choose"))
                                        .label_size(LabelSize::Small),
                                ),
                        ),
                )
                .child(
                    h_flex()
                        .gap_3()
                        .items_start()
                        .child(labeled_field(
                            i18n::tr!("Environment Variables"),
                            entry.env.clone(),
                            true,
                            cx,
                        ))
                        .child(labeled_field(
                            i18n::tr!("Before Launch Command"),
                            entry.before.clone(),
                            true,
                            cx,
                        )),
                );

            match kind {
                RunType::Command => {
                    body = body
                        .child(labeled_field(
                            i18n::tr!("Command"),
                            entry.command.clone(),
                            false,
                            cx,
                        ))
                        .child(labeled_field(
                            i18n::tr!("Arguments, one per line"),
                            entry.args.clone(),
                            true,
                            cx,
                        ))
                        .child(labeled_field(
                            i18n::tr!("Working Directory"),
                            entry.cwd.clone(),
                            false,
                            cx,
                        ));
                }
                RunType::Npm => {
                    let script_editor = entry.script.clone();
                    let scripts = self.scripts.clone();
                    let scripts_error = self.scripts_error.clone();
                    let mut script_row = h_flex().items_center().gap_2();
                    script_row = script_row.child(editor_chrome(
                        entry.script.clone(),
                        px(30.),
                        cx,
                    ));
                    if !scripts.is_empty() {
                        script_row = script_row.child(
                            PopoverMenu::new("run-config-scripts")
                                .menu(move |window, cx| {
                                    let scripts = scripts.clone();
                                    let script_editor = script_editor.clone();
                                    Some(ContextMenu::build(
                                        window,
                                        cx,
                                        move |mut menu, _window, _cx| {
                                            for script in scripts.clone() {
                                                let script_editor = script_editor.clone();
                                                let script_for_editor = script.clone();
                                                menu = menu.entry(
                                                    script,
                                                    None,
                                                    move |window, cx| {
                                                        script_editor.update(cx, |editor, cx| {
                                                            editor.set_text(
                                                                script_for_editor.to_string(),
                                                                window,
                                                                cx,
                                                            );
                                                        });
                                                    },
                                                );
                                            }
                                            menu
                                        },
                                    ))
                                })
                                .trigger(
                                    Button::new("run-config-script-pick", i18n::tr!("Select"))
                                        .label_size(LabelSize::Small),
                                ),
                        );
                    }
                    script_row = script_row.child(
                        IconButton::new("run-config-script-refresh", IconName::ArrowCircle)
                            .tooltip(Tooltip::text(i18n::tr!("Refresh Scripts")))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.reload_scripts(window, cx);
                            })),
                    );
                    let manager = entry.package_manager;
                    let entity_for_manager = entity.clone();
                    body = body
                        .child(labeled_pick_field(
                            i18n::tr!("package.json"),
                            entry.package_json.clone(),
                            "run-config-pick-package-json",
                            IconName::FileCode,
                            cx.listener(move |this, _, window, cx| {
                                this.pick_path(
                                    selected,
                                    PickerTarget::PackageJson,
                                    window,
                                    cx,
                                );
                            }),
                            cx,
                        ))
                        .child(
                            h_flex()
                                .items_center()
                                .gap_2()
                                .child(Label::new(i18n::tr!("Package Manager")))
                                .child(
                                    PopoverMenu::new("run-config-package-manager")
                                        .menu(move |window, cx| {
                                            let entity = entity_for_manager.clone();
                                            Some(ContextMenu::build(
                                                window,
                                                cx,
                                                move |mut menu, _window, _cx| {
                                                    for option in [
                                                        NpmPackageManager::Npm,
                                                        NpmPackageManager::Pnpm,
                                                        NpmPackageManager::Yarn,
                                                    ] {
                                                        let entity = entity.clone();
                                                        menu = menu.entry(
                                                            option.label(),
                                                            None,
                                                            move |_window, cx| {
                                                                entity.update(
                                                                    cx,
                                                                    |this, cx| {
                                                                        if let Some(entry) =
                                                                            this.entries
                                                                                .get_mut(selected)
                                                                        {
                                                                            entry.package_manager =
                                                                                option;
                                                                        }
                                                                        cx.notify();
                                                                    },
                                                                );
                                                            },
                                                        );
                                                    }
                                                    menu
                                                },
                                            ))
                                        })
                                        .trigger(
                                            Button::new(
                                                "run-config-package-manager-trigger",
                                                manager.label(),
                                            )
                                            .label_size(LabelSize::Small),
                                        ),
                                ),
                        )
                        .child(
                            v_flex()
                                .gap_1()
                                .child(
                                    Label::new(i18n::tr!("Script"))
                                        .size(LabelSize::Small)
                                        .color(Color::Muted),
                                )
                                .child(script_row),
                        )
                        .child(labeled_field(
                            i18n::tr!("Arguments, one per line"),
                            entry.args.clone(),
                            true,
                            cx,
                        ));
                    if let Some(error) = scripts_error {
                        body = body.child(Label::new(error).color(Color::Error));
                    } else if self.scripts.is_empty() {
                        body = body.child(
                            Label::new(i18n::tr!("No scripts found in package.json"))
                                .size(LabelSize::Small)
                                .color(Color::Muted),
                        );
                    }
                }
                RunType::SpringBoot => {
                    let launch_mode = entry.launch_mode;
                    let entity_for_launch = entity.clone();
                    let mut launch_row = h_flex()
                        .items_center()
                        .gap_2()
                        .child(Label::new(i18n::tr!("Launch Mode")))
                        .child(
                            PopoverMenu::new("run-config-launch-mode")
                                .menu(move |window, cx| {
                                    let entity = entity_for_launch.clone();
                                    Some(ContextMenu::build(
                                        window,
                                        cx,
                                        move |mut menu, _window, _cx| {
                                            for option in [LaunchMode::Maven, LaunchMode::Jar] {
                                                let entity = entity.clone();
                                                menu = menu.entry(
                                                    option.label(),
                                                    None,
                                                    move |_window, cx| {
                                                        entity.update(
                                                            cx,
                                                            |this, cx| {
                                                                if let Some(entry) = this
                                                                    .entries
                                                                    .get_mut(selected)
                                                                {
                                                                    entry.launch_mode = option;
                                                                    if option == LaunchMode::Jar {
                                                                        entry.build_before_run =
                                                                            true;
                                                                    }
                                                                }
                                                                cx.notify();
                                                            },
                                                        );
                                                    },
                                                );
                                            }
                                            menu
                                        },
                                    ))
                                })
                                .trigger(
                                    Button::new(
                                        "run-config-launch-mode-trigger",
                                        launch_mode.label(),
                                    )
                                    .label_size(LabelSize::Small),
                                ),
                        );
                    launch_row = launch_row.child(toggle_row(
                        "run-config-build-before-run",
                        i18n::tr!("Build before launch"),
                        entry.build_before_run,
                        cx.listener(|this, _: &gpui::ClickEvent, _, cx| {
                            let selected = this.selected.min(this.entries.len().saturating_sub(1));
                            if let Some(entry) = this.entries.get_mut(selected) {
                                entry.build_before_run = !entry.build_before_run;
                            }
                            cx.notify();
                        }),
                        cx,
                    ));

                    let modules = self.modules.clone();
                    let modules_error = self.modules_error.clone();
                    let module_editor = entry.module.clone();
                    let mut module_row = h_flex().items_center().gap_1();
                    module_row = module_row.child(editor_chrome(
                        entry.module.clone(),
                        px(30.),
                        cx,
                    ));
                    module_row = module_row.child(
                        PopoverMenu::new("run-config-modules")
                            .menu(move |window, cx| {
                                let modules = modules.clone();
                                let editor = module_editor.clone();
                                Some(ContextMenu::build(
                                    window,
                                    cx,
                                    move |mut menu, _window, _cx| {
                                        let root_editor = editor.clone();
                                        menu = menu.entry(
                                            i18n::tr!("(Maven root)"),
                                            None,
                                            move |window, cx| {
                                                root_editor.update(cx, |editor, cx| {
                                                    editor.set_text(String::new(), window, cx);
                                                });
                                            },
                                        );
                                        for module in modules.clone() {
                                            let editor = editor.clone();
                                            let module_for_editor = module.clone();
                                            menu = menu.entry(
                                                module,
                                                None,
                                                move |window, cx| {
                                                    editor.update(cx, |editor, cx| {
                                                        editor.set_text(
                                                            module_for_editor.to_string(),
                                                            window,
                                                            cx,
                                                        );
                                                    });
                                                },
                                            );
                                        }
                                        menu
                                    },
                                ))
                            })
                            .trigger(
                                Button::new("run-config-module-pick", i18n::tr!("Select"))
                                    .label_size(LabelSize::Small),
                            ),
                    );
                    module_row = module_row.child(
                        IconButton::new("run-config-module-refresh", IconName::ArrowCircle)
                            .tooltip(Tooltip::text(i18n::tr!("Refresh Modules")))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.reload_modules(window, cx);
                            })),
                    );

                    body = body
                        .child(
                            h_flex()
                                .gap_3()
                                .child(labeled_pick_field(
                                    i18n::tr!("Maven Root"),
                                    entry.maven_root.clone(),
                                    "run-config-pick-maven-root",
                                    IconName::FolderOpen,
                                    cx.listener(move |this, _, window, cx| {
                                        this.pick_path(
                                            selected,
                                            PickerTarget::MavenRoot,
                                            window,
                                            cx,
                                        );
                                    }),
                                    cx,
                                ))
                                .child(
                                    v_flex()
                                        .gap_1()
                                        .flex_1()
                                        .child(
                                            Label::new(i18n::tr!("Module"))
                                                .size(LabelSize::Small)
                                                .color(Color::Muted),
                                        )
                                        .child(module_row),
                                ),
                        )
                        .when_some(modules_error, |this, error| {
                            this.child(Label::new(error).color(Color::Error))
                        })
                        .child(
                            h_flex()
                                .gap_3()
                                .child(labeled_pick_field(
                                    i18n::tr!("Main Class"),
                                    entry.main_class.clone(),
                                    "run-config-pick-main-class",
                                    IconName::FileCode,
                                    cx.listener(move |this, _, window, cx| {
                                        this.pick_path(
                                            selected,
                                            PickerTarget::MainClass,
                                            window,
                                            cx,
                                        );
                                    }),
                                    cx,
                                ))
                                .child(labeled_field(
                                    i18n::tr!("Active Profiles"),
                                    entry.profiles.clone(),
                                    false,
                                    cx,
                                )),
                        )
                        .child(
                            h_flex()
                                .gap_3()
                                .child(labeled_field(
                                    i18n::tr!("JVM Options"),
                                    entry.jvm_options.clone(),
                                    false,
                                    cx,
                                ))
                                .child(labeled_pick_field(
                                    i18n::tr!("JAR Path"),
                                    entry.jar_path.clone(),
                                    "run-config-pick-jar",
                                    IconName::FileCode,
                                    cx.listener(move |this, _, window, cx| {
                                        this.pick_path(
                                            selected,
                                            PickerTarget::JarPath,
                                            window,
                                            cx,
                                        );
                                    }),
                                    cx,
                                )),
                        )
                        .child(launch_row)
                        .child(labeled_field(
                            i18n::tr!("Arguments, one per line"),
                            entry.args.clone(),
                            true,
                            cx,
                        ));
                }
            }
        }

        let add_menu = PopoverMenu::new("run-config-add")
            .menu({
                move |window, cx| {
                    let entity = entity.clone();
                    Some(ContextMenu::build(window, cx, move |mut menu, _window, _cx| {
                        for kind in [RunType::Command, RunType::Npm, RunType::SpringBoot] {
                            let entity = entity.clone();
                            menu = menu.entry(
                                i18n::tr!("Add {kind}", kind = kind.label()),
                                None,
                                move |window, cx| {
                                    entity.update(cx, |this, cx| {
                                        this.add_entry(kind, window, cx);
                                    });
                                },
                            );
                        }
                        menu
                    }))
                }
            })
            .trigger(Button::new("run-config-add-trigger", i18n::tr!("Add")));

        v_flex()
            .w(px(960.))
            .max_h(px(800.))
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
                    .child(add_menu)
                    .child(Button::new("run-config-delete", i18n::tr!("Delete")).on_click(
                        cx.listener(|this, _, _, cx| {
                            if this.entries.len() > 1 {
                                this.entries.remove(this.selected);
                                this.selected = this.selected.min(this.entries.len() - 1);
                                this.refresh_scripts_from_cache(cx);
                                this.refresh_modules_from_cache(cx);
                                cx.notify();
                            }
                        }),
                    ))
                    .child(Button::new("run-config-save", i18n::tr!("Save")).on_click(
                        cx.listener(|this, _, window, cx| this.save(window, cx)),
                    ))
                    .child(Button::new("run-config-cancel", i18n::tr!("Cancel")).on_click(
                        cx.listener(|_this, _, _, cx| cx.emit(DismissEvent)),
                    )),
            )
            .when_some(self.error.clone().or_else(|| self.load_error.clone()), |this, error| {
                this.child(Label::new(error).color(Color::Error))
            })
            .child(h_flex().gap_4().items_start().child(entry_buttons).child(body))
    }
}
