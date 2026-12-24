use std::collections::hash_map::Entry;
use std::collections::HashMap;
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::{Arc, Mutex, OnceLock};

use editor::{Editor, EditorEvent};
use gpui::{
    App, Context, DismissEvent, Entity, EntityId, EventEmitter, FocusHandle, Focusable, IntoElement,
    ParentElement, PathPromptOptions, Render, SharedString, StatefulInteractiveElement as _,
    Styled, Subscription, Window, div, px,
};
use project::Fs;
use serde_json::{Map, Value, json};
use theme::ActiveTheme;
use ui::{
    Button, ContextMenu, ContextMenuEntry, IconButton, IconName, Label, PopoverMenu,
    Tooltip, prelude::*,
};
use util::ResultExt;
use workspace::{ModalView, Workspace};

use crate::RunService;
use crate::model::{JdkInstallation, LaunchMode, NpmPackageManager, RunType, discover_jdks};
use crate::run_icons::{
    RUN_TYPE_ENTRY_ICON_SIDE, RUN_TYPE_GROUP_ICON_SIDE, RUN_TYPE_MENU_ICON_SIDE, icon_size,
    type_icon, type_icon_path,
};

pub(crate) type ConfigIo<T> =
    Pin<Box<dyn Future<Output = anyhow::Result<T>> + Send + 'static>>;

/// The asynchronous file operations the configuration dialog depends on. It is
/// a narrow seam so tests can hold reads, scans and writes in flight; production
/// always goes through the project filesystem.
pub(crate) trait ConfigStorage: Send + Sync + 'static {
    fn load(&self, path: PathBuf) -> ConfigIo<String>;
    fn write(&self, path: PathBuf, content: Vec<u8>) -> ConfigIo<()>;
    fn scan_modules(&self, root: PathBuf, maven_root: String) -> ConfigIo<Vec<SharedString>>;
}

struct FsStorage {
    fs: Arc<dyn Fs>,
}

impl ConfigStorage for FsStorage {
    fn load(&self, path: PathBuf) -> ConfigIo<String> {
        let fs = self.fs.clone();
        Box::pin(async move { fs.load(&path).await })
    }

    fn write(&self, path: PathBuf, content: Vec<u8>) -> ConfigIo<()> {
        let fs = self.fs.clone();
        Box::pin(async move { fs.write(&path, &content).await })
    }

    fn scan_modules(&self, root: PathBuf, maven_root: String) -> ConfigIo<Vec<SharedString>> {
        Box::pin(async move { Ok(scan_maven_modules(&root, &maven_root)) })
    }
}

struct WriteTurn {
    state: Mutex<WriteTurnState>,
}

struct WriteTurnState {
    completed: bool,
    wakers: Vec<std::task::Waker>,
}

impl WriteTurn {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(WriteTurnState {
                completed: false,
                wakers: Vec::new(),
            }),
        })
    }

    fn complete(&self) {
        let wakers = {
            let mut state = self.state.lock().expect("write queue turn lock");
            if state.completed {
                return;
            }
            state.completed = true;
            std::mem::take(&mut state.wakers)
        };
        for waker in wakers {
            waker.wake();
        }
    }

    fn wait(self: &Arc<Self>) -> WriteTurnFuture {
        WriteTurnFuture {
            turn: Arc::clone(self),
        }
    }
}

struct WriteTurnFuture {
    turn: Arc<WriteTurn>,
}

impl Future for WriteTurnFuture {
    type Output = ();

    fn poll(self: Pin<&mut Self>, cx: &mut std::task::Context<'_>) -> std::task::Poll<()> {
        let mut state = self.turn.state.lock().expect("write queue turn lock");
        if state.completed {
            std::task::Poll::Ready(())
        } else {
            state.wakers.push(cx.waker().clone());
            std::task::Poll::Pending
        }
    }
}

struct WriteTurnGuard {
    lane: WriteLane,
    turn: Arc<WriteTurn>,
}

impl Drop for WriteTurnGuard {
    fn drop(&mut self) {
        self.turn.complete();
        let Some(lanes) = WRITE_LANES.get() else {
            return;
        };
        let mut lanes = lanes.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if lanes
            .get(&self.lane)
            .is_some_and(|current| Arc::ptr_eq(current, &self.turn))
        {
            lanes.remove(&self.lane);
        }
    }
}

pub(crate) type WriteLane = (std::thread::ThreadId, EntityId);

static WRITE_LANES: OnceLock<Mutex<HashMap<WriteLane, Arc<WriteTurn>>>> = OnceLock::new();

/// Chains each save behind the previous save for the same workspace. A form
/// that was cancelled can be reopened while its old write is still running,
/// and the replacement's save must not race or get overwritten by it.
fn enqueue_write_turn(lane: WriteLane) -> (Option<Arc<WriteTurn>>, WriteTurnGuard) {
    let new_turn = WriteTurn::new();
    let lanes = WRITE_LANES.get_or_init(|| Mutex::new(HashMap::new()));
    let previous = {
        let mut lanes = lanes.lock().expect("write lanes lock");
        lanes.insert(lane, Arc::clone(&new_turn))
    };
    (
        previous,
        WriteTurnGuard {
            lane,
            turn: new_turn,
        },
    )
}

#[cfg(test)]
pub(crate) fn write_lane_is_registered_for_test(service: &Entity<RunService>) -> bool {
    let lane = (std::thread::current().id(), service.entity_id());
    WRITE_LANES.get().is_some_and(|lanes| {
        lanes
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .contains_key(&lane)
    })
}

pub struct RunConfigForm {
    load_error: Option<SharedString>,
    entries: Vec<RunConfigEntry>,
    selected: usize,
    baseline: FormSnapshot,
    debug_labels: Vec<SharedString>,
    scripts: Vec<SharedString>,
    scripts_key: String,
    scripts_error: Option<SharedString>,
    scripts_cache: HashMap<String, Vec<SharedString>>,
    scripts_generation: u64,
    modules: Vec<SharedString>,
    modules_key: String,
    modules_error: Option<SharedString>,
    modules_cache: HashMap<String, Vec<SharedString>>,
    modules_generation: u64,
    jdks: Vec<JdkInstallation>,
    root: PathBuf,
    error: Option<SharedString>,
    saving: bool,
    save_generation: u64,
    path: PathBuf,
    storage: Arc<dyn ConfigStorage>,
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
    JdkPath,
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
    jdk_path: Entity<Editor>,
    jvm_options: Entity<Editor>,
    launch_mode: LaunchMode,
    jar_path: Entity<Editor>,
    build_before_run: bool,
    allow_concurrent_runs: bool,
    raw: Map<String, Value>,
}

#[derive(Clone, PartialEq)]
struct EntrySnapshot {
    editors: Vec<String>,
    kind: RunType,
    package_manager: NpmPackageManager,
    launch_mode: LaunchMode,
    build_before_run: bool,
    allow_concurrent_runs: bool,
    raw: Map<String, Value>,
}

#[derive(Clone, Default, PartialEq)]
struct FormSnapshot {
    entries: Vec<EntrySnapshot>,
}

const KNOWN_KEYS: [&str; 21] = [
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
    "jdk_path",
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
            label: editor(
                text_field(value, "label"),
                i18n::tr!("Name"),
                false,
                window,
                cx,
            ),
            command: editor(
                text_field(value, "command"),
                i18n::tr!("Command"),
                false,
                window,
                cx,
            ),
            args: editor(
                args_text(value),
                i18n::tr!("Arguments, one per line"),
                true,
                window,
                cx,
            ),
            cwd: editor(
                text_field(value, "cwd"),
                i18n::tr!("Working Directory"),
                false,
                window,
                cx,
            ),
            env: editor(
                env_text(value),
                i18n::tr!("KEY=VALUE, one per line"),
                true,
                window,
                cx,
            ),
            debug: editor(
                text_field(value, "debug"),
                i18n::tr!("Debug scenario name (optional)"),
                false,
                window,
                cx,
            ),
            before: editor(
                text_field(value, "before"),
                i18n::tr!("Command to run before launch (optional)"),
                false,
                window,
                cx,
            ),
            package_json: editor(
                text_field(value, "package_json"),
                i18n::tr!("package.json"),
                false,
                window,
                cx,
            ),
            package_manager,
            script: editor(
                text_field(value, "script"),
                i18n::tr!("Script"),
                false,
                window,
                cx,
            ),
            maven_root: editor(
                text_field(value, "maven_root"),
                i18n::tr!("Maven root, e.g. ext-platform-server"),
                false,
                window,
                cx,
            ),
            module: editor(
                text_field(value, "module"),
                i18n::tr!("Module, e.g. jonter-admin"),
                false,
                window,
                cx,
            ),
            main_class: editor(
                text_field(value, "main_class"),
                i18n::tr!("Main class (optional)"),
                false,
                window,
                cx,
            ),
            profiles: editor(
                text_field(value, "profiles"),
                i18n::tr!("Profiles, comma separated"),
                false,
                window,
                cx,
            ),
            jdk_path: editor(
                text_field(value, "jdk_path"),
                i18n::tr!("System default (JAVA_HOME / PATH)"),
                false,
                window,
                cx,
            ),
            jvm_options: editor(
                text_field(value, "jvm_options"),
                i18n::tr!("JVM options"),
                false,
                window,
                cx,
            ),
            launch_mode,
            jar_path: editor(
                text_field(value, "jar_path"),
                i18n::tr!("Path to the packaged JAR"),
                false,
                window,
                cx,
            ),
            build_before_run: bool_field(value, "build_before_run"),
            allow_concurrent_runs: bool_field(value, "allow_concurrent_runs"),
            raw,
        }
    }

    fn editors(&self) -> [&Entity<Editor>; 16] {
        [
            &self.label,
            &self.command,
            &self.args,
            &self.cwd,
            &self.env,
            &self.debug,
            &self.before,
            &self.package_json,
            &self.script,
            &self.maven_root,
            &self.module,
            &self.main_class,
            &self.profiles,
            &self.jdk_path,
            &self.jvm_options,
            &self.jar_path,
        ]
    }

    fn snapshot(&self, cx: &App) -> EntrySnapshot {
        EntrySnapshot {
            editors: self
                .editors()
                .into_iter()
                .map(|editor| editor.read(cx).text(cx))
                .collect(),
            kind: self.kind,
            package_manager: self.package_manager,
            launch_mode: self.launch_mode,
            build_before_run: self.build_before_run,
            allow_concurrent_runs: self.allow_concurrent_runs,
            raw: self.raw.clone(),
        }
    }

    fn to_value(&self, cx: &App) -> anyhow::Result<Value> {
        self.build_value(true, cx)
    }

    /// Serializes the form without rejecting incomplete entries, so an entry can
    /// be duplicated before it is valid.
    fn to_value_lenient(&self, cx: &App) -> Value {
        self.build_value(false, cx)
            .unwrap_or_else(|_| Value::Object(self.raw.clone()))
    }

    fn build_value(&self, validate: bool, cx: &App) -> anyhow::Result<Value> {
        let label = self.label.read(cx).text(cx);
        if validate && label.trim().is_empty() {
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
                if validate {
                    anyhow::bail!(
                        "{}",
                        i18n::tr!("Environment variables must use KEY=VALUE, one per line")
                    );
                }
                continue;
            };
            let key = key.trim();
            if key.is_empty() {
                if validate {
                    anyhow::bail!("{}", i18n::tr!("Environment variable names cannot be empty"));
                }
                continue;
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
                if validate && command.trim().is_empty() {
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
                if validate && script.trim().is_empty() {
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
                if validate && self.launch_mode == LaunchMode::Jar && jar_path.trim().is_empty() {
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
                    "jdk_path".to_string(),
                    json!(self.jdk_path.read(cx).text(cx).trim()),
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

pub(crate) fn strip_copy_suffix(name: &str) -> &str {
    let Some(index) = name.rfind(" (") else {
        return name;
    };
    let Some(digits) = name[index + 2..].strip_suffix(')') else {
        return name;
    };
    if index == 0 || digits.is_empty() || !digits.chars().all(|c| c.is_ascii_digit()) {
        return name;
    }
    &name[..index]
}

pub(crate) fn unique_copy_label<'a>(base: &str, existing: impl Iterator<Item = &'a str>) -> String {
    let existing = existing.collect::<Vec<_>>();
    let mut sequence = 2;
    loop {
        let candidate = format!("{base} ({sequence})");
        if !existing.contains(&candidate.as_str()) {
            return candidate;
        }
        sequence += 1;
    }
}

pub(crate) fn grouped_entry_indices(
    kinds: impl Iterator<Item = RunType>,
) -> Vec<(RunType, Vec<usize>)> {
    let kinds = kinds.collect::<Vec<_>>();
    [RunType::Command, RunType::Npm, RunType::SpringBoot]
        .into_iter()
        .filter_map(|kind| {
            let indices = kinds
                .iter()
                .enumerate()
                .filter(|(_, entry_kind)| **entry_kind == kind)
                .map(|(index, _)| index)
                .collect::<Vec<_>>();
            if indices.is_empty() {
                None
            } else {
                Some((kind, indices))
            }
        })
        .collect()
}

fn visual_order(kinds: impl Iterator<Item = RunType>) -> Vec<usize> {
    grouped_entry_indices(kinds)
        .into_iter()
        .flat_map(|(_, indices)| indices)
        .collect()
}

/// Returns the entry that should stay selected after removing `removed_index`:
/// the next entry in the grouped visual order, or the previous one at the end.
pub(crate) fn next_selection_after_delete(kinds: &[RunType], removed_index: usize) -> usize {
    let position = visual_order(kinds.iter().copied())
        .iter()
        .position(|index| *index == removed_index)
        .unwrap_or(0);
    let remaining = kinds
        .iter()
        .enumerate()
        .filter(|(index, _)| *index != removed_index)
        .map(|(_, kind)| *kind);
    let remaining_order = visual_order(remaining);
    if remaining_order.is_empty() {
        0
    } else {
        remaining_order[position.min(remaining_order.len() - 1)]
    }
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
        .child(Label::new(label).size(LabelSize::Small))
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
    disabled: bool,
    on_pick: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
    cx: &App,
) -> impl IntoElement {
    v_flex()
        .gap_1()
        .flex_1()
        .child(Label::new(label).size(LabelSize::Small))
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
                        .disabled(disabled)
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
    storage: Arc<dyn ConfigStorage>,
    service: Entity<RunService>,
    content: Result<String, SharedString>,
    debug_content: Option<String>,
    initial_label: Option<SharedString>,
    scripts_cache: HashMap<String, Vec<SharedString>>,
    modules_cache: HashMap<String, Vec<SharedString>>,
    jdks: Vec<JdkInstallation>,
}

impl RunConfigForm {
    pub fn show(
        workspace: &mut Workspace,
        service: Entity<RunService>,
        initial_label: Option<SharedString>,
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
            let content: Result<String, SharedString> = match fs.load(&path).await {
                Ok(content) => Ok(content),
                Err(error) if crate::is_not_found_error(&error) => Ok(String::new()),
                Err(error) => Err(i18n::tr!(
                    "Failed to read run configurations from {path}: {error}",
                    path = path.display(),
                    error = error
                )),
            };
            let debug_content = fs.load(&debug_path).await.ok();
            let jdks = cx.background_spawn(async move { discover_jdks() }).await;
            let mut scripts_cache = HashMap::default();
            let mut modules_cache = HashMap::default();
            if let Ok(content) = &content {
                if let Ok(values) = serde_json::from_str::<Vec<Value>>(content) {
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
            }
            workspace
                .update_in(cx, |workspace, window, cx| {
                    workspace.toggle_modal(window, cx, |window, cx| {
                        RunConfigForm::new(
                            RunConfigFormInit {
                                path: path.clone(),
                                root: root.clone(),
                                storage: Arc::new(FsStorage { fs: fs.clone() }),
                                service: service.clone(),
                                content: content.clone(),
                                debug_content: debug_content.clone(),
                                initial_label: initial_label.clone(),
                                scripts_cache: scripts_cache.clone(),
                                modules_cache: modules_cache.clone(),
                                jdks: jdks.clone(),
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
            storage,
            service,
            content,
            debug_content,
            initial_label,
            scripts_cache,
            modules_cache,
            jdks,
        } = init;
        let (values, load_error) = match content {
            Ok(content) if content.trim().is_empty() => (Vec::new(), None),
            Ok(content) => match serde_json::from_str::<Vec<Value>>(&content) {
                Ok(values) => (values, None),
                Err(error) => (
                    Vec::new(),
                    Some(i18n::tr!(
                        "Run configurations are not valid JSON; saving would overwrite the file, so saving is disabled: {error}",
                        error = error
                    )),
                ),
            },
            Err(error) => (Vec::new(), Some(error)),
        };
        let entries = if load_error.is_some() {
            Vec::new()
        } else {
            values
                .iter()
                .map(|value| RunConfigEntry::new(value, window, cx))
                .collect::<Vec<_>>()
        };
        let debug_labels = debug_content
            .and_then(|content| serde_json::from_str::<Vec<task::DebugScenario>>(&content).ok())
            .map(|scenarios| {
                scenarios
                    .into_iter()
                    .map(|scenario| scenario.label)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let selected = initial_label
            .and_then(|label| {
                entries
                    .iter()
                    .position(|entry| entry.label.read(cx).text(cx) == label.as_ref())
            })
            .unwrap_or(0);
        let mut this = Self {
            load_error,
            entries,
            selected,
            baseline: FormSnapshot::default(),
            debug_labels,
            scripts: Vec::new(),
            scripts_key: String::new(),
            scripts_error: None,
            scripts_cache,
            scripts_generation: 0,
            modules: Vec::new(),
            modules_key: String::new(),
            modules_error: None,
            modules_cache,
            modules_generation: 0,
            jdks,
            root,
            error: None,
            saving: false,
            save_generation: 0,
            path,
            storage,
            service,
            focus_handle: cx.focus_handle(),
            _subscriptions: Vec::new(),
        };
        this.refresh_scripts_from_cache(cx);
        this.refresh_modules_from_cache(cx);
        this.baseline = this.snapshot(cx);
        this.subscribe_editor_changes(cx);
        this
    }

    fn snapshot(&self, cx: &App) -> FormSnapshot {
        FormSnapshot {
            entries: self
                .entries
                .iter()
                .map(|entry| entry.snapshot(cx))
                .collect(),
        }
    }

    fn subscribe_editor_changes(&mut self, cx: &mut Context<Self>) {
        for entry in &self.entries {
            for editor in entry.editors() {
                let subscription = cx.subscribe(editor, |_, _, event: &EditorEvent, cx| {
                    if matches!(event, EditorEvent::BufferEdited) {
                        cx.notify();
                    }
                });
                self._subscriptions.push(subscription);
            }
        }
    }

    pub(crate) fn has_unsaved_changes(&self, cx: &App) -> bool {
        self.snapshot(cx) != self.baseline
    }

    fn refresh_modules_from_cache(&mut self, cx: &App) {
        let key = self
            .entries
            .get(self.selected)
            .map(|entry| entry.maven_root.read(cx).text(cx).trim().to_string())
            .unwrap_or_default();
        self.modules = self.modules_cache.get(&key).cloned().unwrap_or_default();
        self.modules_key = key;
    }

    pub(crate) fn reload_modules(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving {
            return;
        }
        let Some(entry) = self.entries.get(self.selected) else {
            return;
        };
        let key = entry.maven_root.read(cx).text(cx).trim().to_string();
        let index = self.selected;
        self.modules_generation = self.modules_generation.wrapping_add(1);
        let generation = self.modules_generation;
        let scan_root = self.root.clone();
        let storage = self.storage.clone();
        let key_for_scan = key.clone();
        self.modules_error = None;
        self.refresh_modules_from_cache(cx);
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let scanned = cx
                .background_spawn(async move {
                    storage.scan_modules(scan_root, key_for_scan).await
                })
                .await;
            this.update_in(cx, |this, _window, cx| {
                let is_current = generation == this.modules_generation
                    && this.selected == index
                    && this.entries.get(index).is_some_and(|entry| {
                        entry.maven_root.read(cx).text(cx).trim() == key.as_str()
                    });
                if !is_current {
                    return;
                }
                match scanned {
                    Ok(modules) => {
                        this.modules_cache.insert(key.clone(), modules.clone());
                        this.modules = modules;
                        this.modules_key = key.clone();
                        this.modules_error = None;
                    }
                    Err(error) => {
                        this.modules_cache.remove(&key);
                        this.modules = Vec::new();
                        this.modules_key = key.clone();
                        this.modules_error = Some(i18n::tr!(
                            "Failed to scan Maven modules: {error}",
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

    fn pick_path(
        &mut self,
        index: usize,
        target: PickerTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.saving {
            return;
        }
        let (files, directories, prompt) = match target {
            PickerTarget::MavenRoot => (false, true, i18n::tr!("Select Maven root")),
            PickerTarget::JarPath => (true, false, i18n::tr!("Select JAR file")),
            PickerTarget::MainClass => (true, false, i18n::tr!("Select main class")),
            PickerTarget::PackageJson => (true, false, i18n::tr!("Select package.json")),
            PickerTarget::JdkPath => (false, true, i18n::tr!("Select JDK folder")),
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
                PickerTarget::JdkPath => path.to_string_lossy().into_owned(),
                _ => path_for_config(&root, &path),
            };
            this.update_in(cx, |this, window, cx| {
                if this.saving {
                    return;
                }
                let Some(entry) = this.entries.get_mut(index) else {
                    return;
                };
                let editor = match target {
                    PickerTarget::MavenRoot => entry.maven_root.clone(),
                    PickerTarget::JarPath => entry.jar_path.clone(),
                    PickerTarget::MainClass => entry.main_class.clone(),
                    PickerTarget::PackageJson => entry.package_json.clone(),
                    PickerTarget::JdkPath => entry.jdk_path.clone(),
                };
                editor.update(cx, |editor, cx| {
                    editor.set_text(value, window, cx);
                });
                if index == this.selected {
                    match target {
                        PickerTarget::MavenRoot => this.reload_modules(window, cx),
                        PickerTarget::PackageJson => this.reload_scripts(window, cx),
                        _ => {}
                    }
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
        self.scripts_key = key;
    }

    fn scripts_menu_candidates(
        &self,
        entry: &RunConfigEntry,
        cx: &App,
    ) -> Option<Vec<SharedString>> {
        if self.saving || self.scripts_error.is_some() || self.scripts.is_empty() {
            return None;
        }
        let key = entry.package_json.read(cx).text(cx).trim().to_string();
        (key == self.scripts_key).then(|| self.scripts.clone())
    }

    fn modules_menu_candidates(
        &self,
        entry: &RunConfigEntry,
        cx: &App,
    ) -> Option<Vec<SharedString>> {
        if self.saving || self.modules_error.is_some() || self.modules.is_empty() {
            return None;
        }
        let key = entry.maven_root.read(cx).text(cx).trim().to_string();
        (key == self.modules_key).then(|| self.modules.clone())
    }

    fn invalidate_async_lookups(&mut self) {
        self.scripts_generation = self.scripts_generation.wrapping_add(1);
        self.modules_generation = self.modules_generation.wrapping_add(1);
        self.scripts_error = None;
        self.modules_error = None;
    }

    fn set_editors_read_only(&mut self, read_only: bool, cx: &mut Context<Self>) {
        for entry in &self.entries {
            for editor in entry.editors() {
                let editor = editor.clone();
                editor.update(cx, |editor, _cx| editor.set_read_only(read_only));
            }
        }
    }

    pub(crate) fn select_entry(&mut self, index: usize, cx: &mut Context<Self>) {
        if self.saving || index >= self.entries.len() || index == self.selected {
            return;
        }
        self.selected = index;
        self.invalidate_async_lookups();
        self.refresh_scripts_from_cache(cx);
        self.refresh_modules_from_cache(cx);
        cx.notify();
    }

    pub(crate) fn add_entry(
        &mut self,
        kind: RunType,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.saving {
            return;
        }
        self.push_new_entry(kind, window, cx);
    }

    fn push_new_entry(&mut self, kind: RunType, window: &mut Window, cx: &mut Context<Self>) {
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
        self.invalidate_async_lookups();
        self.refresh_scripts_from_cache(cx);
        self.refresh_modules_from_cache(cx);
        self.error = None;
        if kind == RunType::Npm {
            self.reload_scripts(window, cx);
        }
        cx.notify();
    }

    pub(crate) fn delete_selected(&mut self, cx: &mut Context<Self>) {
        if self.saving || self.entries.is_empty() {
            return;
        }
        let index = self.selected.min(self.entries.len() - 1);
        let kinds = self
            .entries
            .iter()
            .map(|entry| entry.kind)
            .collect::<Vec<_>>();
        let next = next_selection_after_delete(&kinds, index);
        self.entries.remove(index);
        self.selected = next;
        self.invalidate_async_lookups();
        self.refresh_scripts_from_cache(cx);
        self.refresh_modules_from_cache(cx);
        self.error = None;
        cx.notify();
    }

    pub(crate) fn duplicate_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving {
            return;
        }
        let Some(entry) = self.entries.get(self.selected) else {
            return;
        };
        let value = entry.to_value_lenient(cx);
        let label = entry.label.read(cx).text(cx);
        let existing = self
            .entries
            .iter()
            .map(|entry| entry.label.read(cx).text(cx).trim().to_string())
            .collect::<Vec<_>>();
        let stem = strip_copy_suffix(label.trim());
        let stem = if stem.is_empty() {
            entry.kind.label().to_string()
        } else {
            stem.to_string()
        };
        let label = unique_copy_label(&stem, existing.iter().map(String::as_str));
        let mut object = value.as_object().cloned().unwrap_or_default();
        object.insert("label".to_string(), json!(label));
        let copy = RunConfigEntry::new(&Value::Object(object), window, cx);
        let index = self.selected.min(self.entries.len() - 1) + 1;
        self.entries.insert(index, copy);
        self.selected = index;
        self.invalidate_async_lookups();
        self.refresh_scripts_from_cache(cx);
        self.refresh_modules_from_cache(cx);
        self.error = None;
        cx.notify();
    }

    pub(crate) fn dismiss(&mut self, cx: &mut Context<Self>) {
        cx.emit(DismissEvent);
    }

    pub(crate) fn apply(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.save(window, cx, false);
    }

    pub(crate) fn confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(load_error) = self.load_error.clone() {
            self.error = Some(load_error);
            cx.notify();
            return;
        }
        if self.saving {
            return;
        }
        if self.has_unsaved_changes(cx) {
            self.save(window, cx, true);
        } else {
            cx.emit(DismissEvent);
        }
    }

    pub(crate) fn reload_scripts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving {
            return;
        }
        let Some(entry) = self.entries.get(self.selected) else {
            return;
        };
        let key = entry.package_json.read(cx).text(cx).trim().to_string();
        let index = self.selected;
        self.scripts_generation = self.scripts_generation.wrapping_add(1);
        let generation = self.scripts_generation;
        self.scripts_error = None;
        self.refresh_scripts_from_cache(cx);
        cx.notify();
        if key.is_empty() {
            return;
        }
        let path = self.root.join(&key);
        let storage = self.storage.clone();
        cx.spawn_in(window, async move |this, cx| {
            let loaded = storage.load(path).await;
            this.update_in(cx, |this, _window, cx| {
                let is_current = generation == this.scripts_generation
                    && this.selected == index
                    && this.entries.get(index).is_some_and(|entry| {
                        entry.package_json.read(cx).text(cx).trim() == key.as_str()
                    });
                if !is_current {
                    return;
                }
                match loaded {
                    Ok(content) => {
                        let scripts = parse_scripts(&content);
                        this.scripts_cache.insert(key.clone(), scripts.clone());
                        this.scripts = scripts;
                        this.scripts_key = key.clone();
                        this.scripts_error = None;
                    }
                    Err(error) => {
                        this.scripts_cache.remove(&key);
                        this.scripts = Vec::new();
                        this.scripts_key = key.clone();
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

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>, close_after: bool) {
        if let Some(load_error) = self.load_error.clone() {
            self.error = Some(load_error);
            cx.notify();
            return;
        }
        if self.saving {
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
        let saved_snapshot = self.snapshot(cx);
        let values = Value::Array(values);
        let content = serde_json::to_string_pretty(&values).unwrap_or_else(|_| "[]".to_string());
        let storage = self.storage.clone();
        let path = self.path.clone();
        let service = self.service.clone();
        let write_lane = (std::thread::current().id(), service.entity_id());
        let (previous_write, write_turn) = enqueue_write_turn(write_lane);
        self.error = None;
        self.saving = true;
        self.set_editors_read_only(true, cx);
        self.save_generation = self.save_generation.wrapping_add(1);
        let generation = self.save_generation;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            if let Some(previous_write) = previous_write {
                previous_write.wait().await;
            }
            let result = storage.write(path, content.into_bytes()).await;
            drop(write_turn);
            let succeeded = result.is_ok();
            let save_error = result
                .err()
                .map(|error| i18n::tr!("Failed to save: {error}", error = error));
            this.update_in(cx, |this, _window, cx| {
                if this.save_generation != generation {
                    return;
                }
                this.saving = false;
                this.set_editors_read_only(false, cx);
                match save_error {
                    Some(error) => {
                        this.error = Some(error);
                        cx.notify();
                    }
                    None => {
                        let modified_during_save = this.snapshot(cx) != saved_snapshot;
                        this.baseline = saved_snapshot;
                        if close_after && !modified_during_save {
                            cx.emit(DismissEvent);
                        } else {
                            cx.notify();
                        }
                    }
                }
            })
            .log_err();
            // Reload through the service's own strong handle: the write may
            // finish after the modal was cancelled and its entity released.
            if succeeded {
                service.update(cx, |service, cx| service.reload(cx));
            }
        })
        .detach();
    }

    #[cfg(test)]
    pub(crate) fn new_for_test(
        path: PathBuf,
        root: PathBuf,
        storage: Arc<dyn ConfigStorage>,
        service: Entity<RunService>,
        content: String,
        debug_content: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::new_for_test_with_jdks(
            path,
            root,
            storage,
            service,
            content,
            debug_content,
            Vec::new(),
            window,
            cx,
        )
    }

    #[cfg(test)]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new_for_test_with_jdks(
        path: PathBuf,
        root: PathBuf,
        storage: Arc<dyn ConfigStorage>,
        service: Entity<RunService>,
        content: String,
        debug_content: Option<String>,
        jdks: Vec<JdkInstallation>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::new(
            RunConfigFormInit {
                path,
                root,
                storage,
                service,
                content: Ok(content),
                debug_content,
                initial_label: None,
                scripts_cache: HashMap::default(),
                modules_cache: HashMap::default(),
                jdks,
            },
            window,
            cx,
        )
    }

    #[cfg(test)]
    pub(crate) fn show_for_test(
        workspace: &mut Workspace,
        service: Entity<RunService>,
        storage: Arc<dyn ConfigStorage>,
        path: PathBuf,
        root: PathBuf,
        content: String,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) {
        workspace.toggle_modal(window, cx, |window, cx| {
            RunConfigForm::new(
                RunConfigFormInit {
                    path,
                    root,
                    storage,
                    service,
                    content: Ok(content),
                    debug_content: None,
                    initial_label: None,
                    scripts_cache: HashMap::default(),
                    modules_cache: HashMap::default(),
                    jdks: Vec::new(),
                },
                window,
                cx,
            )
        });
    }

    #[cfg(test)]
    pub(crate) fn is_saving(&self) -> bool {
        self.saving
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
    pub(crate) fn selected_label_for_test(&self, cx: &App) -> Option<String> {
        self.entries
            .get(self.selected)
            .map(|entry| entry.label.read(cx).text(cx))
    }

    #[cfg(test)]
    pub(crate) fn set_env_text_for_test(
        &mut self,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(entry) = self.entries.get(self.selected) {
            let editor = entry.env.clone();
            editor.update(cx, |editor, cx| editor.set_text(text, window, cx));
        }
    }

    #[cfg(test)]
    pub(crate) fn set_label_and_command_for_test(
        &mut self,
        label: &str,
        command: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(entry) = self.entries.get(self.selected) {
            let label_editor = entry.label.clone();
            let command_editor = entry.command.clone();
            label_editor.update(cx, |editor, cx| editor.set_text(label, window, cx));
            command_editor.update(cx, |editor, cx| editor.set_text(command, window, cx));
        }
    }

    #[cfg(test)]
    pub(crate) fn placeholder_texts_for_test(&self, cx: &mut App) -> Vec<String> {
        self.entries
            .first()
            .map(|entry| {
                entry
                    .editors()
                    .into_iter()
                    .map(|editor| {
                        let editor = editor.clone();
                        editor.update(cx, |editor, cx| {
                            editor.placeholder_text(cx).unwrap_or_default()
                        })
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    #[cfg(test)]
    pub(crate) fn scripts_for_test(&self) -> &[SharedString] {
        &self.scripts
    }

    #[cfg(test)]
    pub(crate) fn modules_for_test(&self) -> &[SharedString] {
        &self.modules
    }

    #[cfg(test)]
    pub(crate) fn scripts_error_for_test(&self) -> Option<&SharedString> {
        self.scripts_error.as_ref()
    }

    #[cfg(test)]
    pub(crate) fn modules_error_for_test(&self) -> Option<&SharedString> {
        self.modules_error.as_ref()
    }

    #[cfg(test)]
    pub(crate) fn jdks_for_test(&self) -> &[JdkInstallation] {
        &self.jdks
    }

    #[cfg(test)]
    pub(crate) fn set_jdk_path_text_for_test(
        &mut self,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(entry) = self.entries.get(self.selected) {
            let editor = entry.jdk_path.clone();
            editor.update(cx, |editor, cx| editor.set_text(text, window, cx));
        }
    }

    #[cfg(test)]
    pub(crate) fn selected_jdk_path_for_test(&self, cx: &App) -> Option<String> {
        self.entries
            .get(self.selected)
            .map(|entry| entry.jdk_path.read(cx).text(cx))
    }

    #[cfg(test)]
    pub(crate) fn selected_script_and_module_text_for_test(&self, cx: &App) -> (String, String) {
        self.entries
            .get(self.selected)
            .map(|entry| {
                (
                    entry.script.read(cx).text(cx),
                    entry.module.read(cx).text(cx),
                )
            })
            .unwrap_or_default()
    }

    #[cfg(test)]
    pub(crate) fn set_package_json_text_for_test(
        &mut self,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(entry) = self.entries.get(self.selected) {
            let editor = entry.package_json.clone();
            editor.update(cx, |editor, cx| editor.set_text(text, window, cx));
        }
    }

    #[cfg(test)]
    pub(crate) fn set_maven_root_text_for_test(
        &mut self,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(entry) = self.entries.get(self.selected) {
            let editor = entry.maven_root.clone();
            editor.update(cx, |editor, cx| editor.set_text(text, window, cx));
        }
    }

    #[cfg(test)]
    pub(crate) fn edit_env_during_save_for_test(
        &mut self,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(entry) = self.entries.get(self.selected) {
            let editor = entry.env.clone();
            editor.update(cx, |editor, cx| {
                let was_read_only = editor.read_only(cx);
                editor.set_read_only(false);
                editor.set_text(text, window, cx);
                editor.set_read_only(was_read_only);
            });
        }
    }

    #[cfg(test)]
    pub(crate) fn append_entry_during_save_for_test(
        &mut self,
        kind: RunType,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.push_new_entry(kind, window, cx);
    }

    #[cfg(test)]
    pub(crate) fn entry_labels_for_test(&self, cx: &App) -> Vec<String> {
        self.entries
            .iter()
            .map(|entry| entry.label.read(cx).text(cx))
            .collect()
    }

    #[cfg(test)]
    pub(crate) fn entry_env_texts_for_test(&self, cx: &App) -> Vec<String> {
        self.entries
            .iter()
            .map(|entry| entry.env.read(cx).text(cx))
            .collect()
    }

    #[cfg(test)]
    pub(crate) fn selected_env_read_only_for_test(&self, cx: &App) -> bool {
        self.entries
            .get(self.selected)
            .is_some_and(|entry| entry.env.read(cx).read_only(cx))
    }
}

impl EventEmitter<DismissEvent> for RunConfigForm {}

impl Focusable for RunConfigForm {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl ModalView for RunConfigForm {
    fn dismiss_on_outside_click(&self) -> bool {
        false
    }

    fn dismiss_on_focus_lost(&self) -> bool {
        false
    }
}

impl Render for RunConfigForm {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let entity = cx.entity();
        let selected = self.selected.min(self.entries.len().saturating_sub(1));
        let has_entries = !self.entries.is_empty();
        let has_selection = has_entries;

        let mut entry_list = v_flex()
            .id("run-config-entries")
            .flex_1()
            .min_h_0()
            .gap_0p5()
            .overflow_y_scroll();
        if has_entries {
            for (kind, indices) in
                grouped_entry_indices(self.entries.iter().map(|entry| entry.kind))
            {
                entry_list = entry_list.child(
                    h_flex()
                        .items_center()
                        .gap_2()
                        .px_2()
                        .py_1()
                        .child(type_icon(kind, RUN_TYPE_GROUP_ICON_SIDE))
                        .child(Label::new(kind.label()).size(LabelSize::Small)),
                );
                for index in indices {
                    let entry = &self.entries[index];
                    let name = entry.label.read(cx).text(cx);
                    let name = if name.trim().is_empty() {
                        i18n::tr!("Unnamed")
                    } else {
                        SharedString::from(name.trim().to_string())
                    };
                    let selected_background = cx.theme().colors().element_selected;
                    let hover_background = cx.theme().colors().element_hover;
                    let is_selected = index == selected;
                    entry_list = entry_list.child(
                        h_flex()
                            .id(SharedString::from(format!("run-config-entry-{index}")))
                            .items_center()
                            .gap_2()
                            .pl_6()
                            .pr_2()
                            .py_1()
                            .rounded_sm()
                            .cursor_pointer()
                            .when(is_selected, |this| this.bg(selected_background))
                            .hover(move |this| this.bg(hover_background))
                            .child(type_icon(entry.kind, RUN_TYPE_ENTRY_ICON_SIDE))
                            .child(Label::new(name).size(LabelSize::Small))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.select_entry(index, cx);
                            })),
                    );
                }
            }
        } else {
            entry_list = entry_list.child(
                v_flex()
                    .gap_1()
                    .px_2()
                    .py_2()
                    .child(
                        Label::new(i18n::tr!("No run configurations yet")).size(LabelSize::Small),
                    )
                    .child(
                        Label::new(i18n::tr!("Click + to create one"))
                            .size(LabelSize::Small)
                            .color(Color::Muted),
                    ),
            );
        }

        let add_menu = PopoverMenu::new("run-config-add")
            .menu({
                let entity = entity.clone();
                move |window, cx| {
                    let entity = entity.clone();
                    Some(ContextMenu::build(window, cx, move |mut menu, _window, _cx| {
                        for kind in [RunType::Command, RunType::Npm, RunType::SpringBoot] {
                            let entity = entity.clone();
                            menu = menu.item(
                                ContextMenuEntry::new(i18n::tr!(
                                    "Add {kind}",
                                    kind = kind.label()
                                ))
                                .custom_icon_path(type_icon_path(kind))
                                .icon_size(icon_size(RUN_TYPE_MENU_ICON_SIDE))
                                .handler(move |window, cx| {
                                    entity.update(cx, |this, cx| {
                                        this.add_entry(kind, window, cx);
                                    });
                                }),
                            );
                        }
                        menu
                    }))
                }
            })
            .trigger(
                IconButton::new("run-config-add", IconName::Plus)
                    .disabled(self.saving)
                    .tooltip(Tooltip::text(i18n::tr!("Add"))),
            );

        let toolbar = h_flex()
            .items_center()
            .gap_1()
            .child(add_menu)
            .child(
                IconButton::new("run-config-delete", IconName::Trash)
                    .disabled(self.saving || !has_selection)
                    .tooltip(Tooltip::text(i18n::tr!("Delete")))
                    .on_click(cx.listener(|this, _, _, cx| this.delete_selected(cx))),
            )
            .child(
                IconButton::new("run-config-copy", IconName::Copy)
                    .disabled(self.saving || !has_selection)
                    .tooltip(Tooltip::text(i18n::tr!("Copy")))
                    .on_click(
                        cx.listener(|this, _, window, cx| this.duplicate_selected(window, cx)),
                    ),
            );

        let left_column = v_flex()
            .w(px(240.))
            .h_full()
            .gap_1()
            .child(toolbar)
            .child(entry_list);

        let mut body = v_flex()
            .id("run-config-body")
            .gap_1()
            .flex_1()
            .min_h_0()
            .max_h(px(420.))
            .overflow_y_scroll();
        if let Some(entry) = self.entries.get(selected) {
            let kind = entry.kind;
            let debug_labels = self.debug_labels.clone();
            let debug_editor = entry.debug.clone();
            let allow_concurrent = entry.allow_concurrent_runs;
            body = body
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
                                if this.saving {
                                    return;
                                }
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
                                        .label_size(LabelSize::Small)
                                        .disabled(self.saving),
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
                    let scripts_menu = self.scripts_menu_candidates(entry, cx);
                    let scripts_error = self.scripts_error.clone();
                    let mut script_row = h_flex().items_center().gap_2();
                    script_row = script_row.child(editor_chrome(
                        entry.script.clone(),
                        px(30.),
                        cx,
                    ));
                    if let Some(scripts) = scripts_menu {
                        script_row = script_row.child(
                            div()
                                .debug_selector(|| "run-config-script-menu".into())
                                .child(
                                    PopoverMenu::new("run-config-scripts")
                                        .menu(move |window, cx| {
                                            let scripts = scripts.clone();
                                            let script_editor = script_editor.clone();
                                            Some(ContextMenu::build(
                                                window,
                                                cx,
                                                move |mut menu, _window, _cx| {
                                                    for script in scripts.clone() {
                                                        let script_editor =
                                                            script_editor.clone();
                                                        let script_for_editor = script.clone();
                                                        menu = menu.entry(
                                                            script,
                                                            None,
                                                            move |window, cx| {
                                                                script_editor.update(
                                                                    cx,
                                                                    |editor, cx| {
                                                                        editor.set_text(
                                                                            script_for_editor
                                                                                .to_string(),
                                                                            window,
                                                                            cx,
                                                                        );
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
                                                "run-config-script-pick",
                                                i18n::tr!("Select"),
                                            )
                                            .label_size(LabelSize::Small),
                                        ),
                                ),
                        );
                    }
                    script_row = script_row.child(
                        IconButton::new("run-config-script-refresh", IconName::ArrowCircle)
                            .disabled(self.saving)
                            .tooltip(Tooltip::text(i18n::tr!("Refresh Scripts")))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.reload_scripts(window, cx);
                            })),
                    );
                    let manager = entry.package_manager;
                    let entity_for_manager = entity;
                    body = body
                        .child(labeled_pick_field(
                            i18n::tr!("package.json"),
                            entry.package_json.clone(),
                            "run-config-pick-package-json",
                            IconName::FileCode,
                            self.saving,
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
                                                                        if this.saving {
                                                                            return;
                                                                        }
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
                                            .label_size(LabelSize::Small)
                                            .disabled(self.saving),
                                        ),
                                ),
                        )
                        .child(
                            v_flex()
                                .gap_1()
                                .child(
                                    Label::new(i18n::tr!("Script")).size(LabelSize::Small),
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
                                                                if this.saving {
                                                                    return;
                                                                }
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
                                    .label_size(LabelSize::Small)
                                    .disabled(self.saving),
                                ),
                        );
                    launch_row = launch_row.child(toggle_row(
                        "run-config-build-before-run",
                        i18n::tr!("Build before launch"),
                        entry.build_before_run,
                        cx.listener(|this, _: &gpui::ClickEvent, _, cx| {
                            if this.saving {
                                return;
                            }
                            let selected = this.selected.min(this.entries.len().saturating_sub(1));
                            if let Some(entry) = this.entries.get_mut(selected) {
                                entry.build_before_run = !entry.build_before_run;
                            }
                            cx.notify();
                        }),
                        cx,
                    ));

                    let modules_menu = self.modules_menu_candidates(entry, cx);
                    let modules_error = self.modules_error.clone();
                    let module_editor = entry.module.clone();
                    let mut module_row = h_flex().items_center().gap_1();
                    module_row = module_row.child(editor_chrome(
                        entry.module.clone(),
                        px(30.),
                        cx,
                    ));
                    if let Some(modules) = modules_menu {
                        module_row = module_row.child(
                            div()
                                .debug_selector(|| "run-config-module-menu".into())
                                .child(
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
                                                            root_editor
                                                                .update(cx, |editor, cx| {
                                                                    editor.set_text(
                                                                        String::new(),
                                                                        window,
                                                                        cx,
                                                                    );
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
                                                                        module_for_editor
                                                                            .to_string(),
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
                                            Button::new(
                                                "run-config-module-pick",
                                                i18n::tr!("Select"),
                                            )
                                            .label_size(LabelSize::Small),
                                        ),
                                ),
                        );
                    }
                    module_row = module_row.child(
                        IconButton::new("run-config-module-refresh", IconName::ArrowCircle)
                            .disabled(self.saving)
                            .tooltip(Tooltip::text(i18n::tr!("Refresh Modules")))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.reload_modules(window, cx);
                            })),
                    );

                    let jdks = self.jdks.clone();
                    let jdk_editor = entry.jdk_path.clone();
                    let jdk_entity = entity;
                    let jdk_picker = div()
                        .debug_selector(|| "run-config-jdk-picker".into())
                        .child(
                            PopoverMenu::new("run-config-jdk-menu")
                                .menu(move |window, cx| {
                                    let jdks = jdks.clone();
                                    let editor = jdk_editor.clone();
                                    let entity = jdk_entity.clone();
                                    Some(ContextMenu::build(
                                        window,
                                        cx,
                                        move |mut menu, _window, _cx| {
                                            let default_editor = editor.clone();
                                            let default_entity = entity.clone();
                                            menu = menu.entry(
                                                i18n::tr!(
                                                    "System default (JAVA_HOME / PATH)"
                                                ),
                                                None,
                                                move |window, cx| {
                                                    default_editor.update(
                                                        cx,
                                                        |editor, cx| {
                                                            editor.set_text(
                                                                String::new(),
                                                                window,
                                                                cx,
                                                            );
                                                        },
                                                    );
                                                    default_entity.update(cx, |_, cx| {
                                                        cx.notify();
                                                    });
                                                },
                                            );
                                            for jdk in &jdks {
                                                let editor = editor.clone();
                                                let entity = entity.clone();
                                                let path = jdk.path.clone();
                                                menu = menu.entry(
                                                    jdk.label(),
                                                    None,
                                                    move |window, cx| {
                                                        editor.update(
                                                            cx,
                                                            |editor, cx| {
                                                                editor.set_text(
                                                                    path.clone(),
                                                                    window,
                                                                    cx,
                                                                );
                                                            },
                                                        );
                                                        entity.update(cx, |_, cx| {
                                                            cx.notify();
                                                        });
                                                    },
                                                );
                                            }
                                            menu
                                        },
                                    ))
                                })
                                .trigger(
                                    Button::new(
                                        "run-config-jdk-menu-trigger",
                                        i18n::tr!("Select"),
                                    )
                                    .label_size(LabelSize::Small)
                                    .disabled(self.saving),
                                ),
                        );
                    let jdk_row = h_flex()
                        .items_center()
                        .gap_1()
                        .child(editor_chrome(entry.jdk_path.clone(), px(30.), cx))
                        .child(jdk_picker)
                        .child(
                            IconButton::new("run-config-jdk-browse", IconName::FolderOpen)
                                .disabled(self.saving)
                                .tooltip(Tooltip::text(i18n::tr!("Browse")))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.pick_path(
                                        selected,
                                        PickerTarget::JdkPath,
                                        window,
                                        cx,
                                    );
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
                                    self.saving,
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
                                                .size(LabelSize::Small),
                                        )
                                        .child(module_row),
                                ),
                        )
                        .when_some(modules_error, |this, error| {
                            this.child(Label::new(error).color(Color::Error))
                        })
                        .child(
                            v_flex()
                                .gap_1()
                                .child(
                                    Label::new(i18n::tr!("JVM (JDK)"))
                                        .size(LabelSize::Small),
                                )
                                .child(jdk_row),
                        )
                        .child(
                            h_flex()
                                .gap_3()
                                .child(labeled_pick_field(
                                    i18n::tr!("Main Class"),
                                    entry.main_class.clone(),
                                    "run-config-pick-main-class",
                                    IconName::FileCode,
                                    self.saving,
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
                                    self.saving,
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
        } else {
            body = body.child(
                v_flex()
                    .h_full()
                    .justify_center()
                    .items_center()
                    .gap_1()
                    .child(Label::new(i18n::tr!("No run configurations yet")))
                    .child(
                        Label::new(i18n::tr!("Click + to create one")).color(Color::Muted),
                    ),
            );
        }

        let footer = h_flex()
            .justify_end()
            .gap_2()
            .child(
                Button::new("run-config-confirm", i18n::tr!("OK"))
                    .style(ButtonStyle::Filled)
                    .disabled(self.saving)
                    .on_click(cx.listener(|this, _, window, cx| this.confirm(window, cx))),
            )
            .child(
                Button::new("run-config-cancel", i18n::tr!("Cancel"))
                    .on_click(cx.listener(|this, _, _, cx| this.dismiss(cx))),
            )
            .child(
                Button::new("run-config-apply", i18n::tr!("Apply"))
                    .disabled(self.saving || !self.has_unsaved_changes(cx))
                    .on_click(cx.listener(|this, _, window, cx| this.apply(window, cx))),
            );

        v_flex()
            .w(px(960.))
            .max_h(px(800.))
            .gap_3()
            .p_4()
            .bg(cx.theme().colors().elevated_surface_background)
            .rounded_md()
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(|this, _: &menu::Cancel, _window, cx| this.dismiss(cx)))
            .on_action(cx.listener(|this, _: &editor::actions::Cancel, _window, cx| {
                this.dismiss(cx)
            }))
            .child(
                h_flex()
                    .items_center()
                    .gap_2()
                    .child(Label::new(i18n::tr!("Run Configurations"))),
            )
            .when_some(self.error.clone().or_else(|| self.load_error.clone()), |this, error| {
                this.child(Label::new(error).color(Color::Error))
            })
            .child(
                h_flex()
                    .gap_4()
                    .items_start()
                    .h(px(480.))
                    .child(left_column)
                    .child(body),
            )
            .child(footer)
    }
}
