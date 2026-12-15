use std::borrow::Cow;
use std::path::PathBuf;
use std::process::ExitStatus;
use std::sync::Arc;
use std::time::Instant;

use anyhow::Result;
use collections::{HashMap, HashSet};
use gpui::{App, AppContext as _, Context, Entity, EventEmitter, SharedString, Subscription, Task, WeakEntity, Window};
use project::{
    Fs, Project, TaskSourceKind,
    trusted_worktrees::TrustedWorktrees,
};
use task::{DebugScenario, SharedTaskContext, SpawnInTerminal};
use terminal_view::{TerminalView, terminal_panel::prepare_task_for_spawn};
use util::ResultExt;
use workspace::{TerminalProvider, Workspace};

use crate::model::{
    InstanceSource, InstanceStatus, ParsedRunConfigurations, RUN_CONFIG_FILE, RunConfiguration,
    RunType, RunUiState, parse_run_configurations, run_state_key,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunServiceEvent {
    ConfigurationsChanged,
    InstancesChanged,
    SelectionChanged,
}

pub struct RunInstance {
    pub id: u64,
    pub source: InstanceSource,
    pub label: SharedString,
    pub status: InstanceStatus,
    pub exit_code: Option<i32>,
    pub terminal: Entity<TerminalView>,
    pub spawn: SpawnInTerminal,
    pub run_type: Option<RunType>,
    pub started_at: Instant,
    token: u64,
}

/// Owns every task terminal the run window shows, and acts as the workspace's
/// task output host. Manual shells stay in the terminal panel.
pub struct RunService {
    workspace: WeakEntity<Workspace>,
    project: Entity<Project>,
    roots: Vec<PathBuf>,
    configurations: Vec<RunConfiguration>,
    configurations_error: Option<SharedString>,
    configurations_warning: Option<SharedString>,
    instances: Vec<RunInstance>,
    selected_configuration: Option<SharedString>,
    selected_instance: Option<u64>,
    recent_configurations: Vec<SharedString>,
    next_instance_id: u64,
    next_token: u64,
    instance_counters: HashMap<SharedString, usize>,
    pending: HashMap<SharedString, u64>,
    cancelled_tokens: HashSet<u64>,
    pub(crate) _subscriptions: Vec<Subscription>,
    _tasks: Vec<Task<Option<Result<ExitStatus>>>>,
}

impl EventEmitter<RunServiceEvent> for RunService {}

impl RunService {
    /// Takes the project and its roots up front so construction never reads the
    /// workspace: this runs inside the workspace's own update when a new
    /// workspace is created, and reading it there is a double lease.
    pub fn new(
        workspace: WeakEntity<Workspace>,
        project: Entity<Project>,
        roots: Vec<PathBuf>,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut this = Self {
            workspace,
            project: project.clone(),
            roots,
            configurations: Vec::new(),
            configurations_error: None,
            configurations_warning: None,
            instances: Vec::new(),
            selected_configuration: None,
            selected_instance: None,
            recent_configurations: Vec::new(),
            next_instance_id: 1,
            next_token: 1,
            instance_counters: HashMap::default(),
            pending: HashMap::default(),
            cancelled_tokens: HashSet::default(),
            _subscriptions: Vec::new(),
            _tasks: Vec::new(),
        };
        this.load_state(cx);
        if !project.read(cx).is_local() {
            this.configurations_warning = Some(i18n::tr!(
                "Run configurations are only available in local projects"
            ));
        }

        this._subscriptions.push(cx.subscribe(
            &project,
                |this, _project, event: &project::Event, cx| {
                    if let project::Event::WorktreeUpdatedEntries(_, changes) = event {
                        let touches_run_config = changes.iter().any(|(path, _, _)| {
                            path.as_std_path()
                                .to_string_lossy()
                                .replace('\\', "/")
                                .ends_with(".zed/run.json")
                        });
                        if touches_run_config {
                            this.reload(cx);
                        }
                    }
            },
        ));

        this.reload(cx);
        this
    }

    pub fn configurations(&self) -> &[RunConfiguration] {
        &self.configurations
    }

    pub fn configurations_error(&self) -> Option<&SharedString> {
        self.configurations_error.as_ref()
    }

    pub fn configurations_warning(&self) -> Option<&SharedString> {
        self.configurations_warning.as_ref()
    }

    pub fn selected_configuration(&self) -> Option<&SharedString> {
        self.selected_configuration.as_ref()
    }

    pub fn selected_configuration_entry(&self) -> Option<&RunConfiguration> {
        let label = self.selected_configuration.as_ref()?;
        self.configurations.iter().find(|entry| &entry.label() == label)
    }

    pub fn recent_configurations(&self) -> Vec<SharedString> {
        self.recent_configurations.clone()
    }

    pub fn instances(&self) -> &[RunInstance] {
        &self.instances
    }

    pub fn selected_instance(&self) -> Option<&RunInstance> {
        let id = self.selected_instance?;
        self.instances.iter().find(|instance| instance.id == id)
    }

    pub fn selected_instance_id(&self) -> Option<u64> {
        self.selected_instance
    }

    pub fn running_instance_count(&self) -> usize {
        self.instances
            .iter()
            .filter(|instance| instance.status.is_running())
            .count()
    }

    pub fn select_configuration(&mut self, label: SharedString, cx: &mut Context<Self>) {
        if self.selected_configuration.as_ref() == Some(&label) {
            return;
        }
        self.selected_configuration = Some(label);
        self.save_state(cx);
        cx.emit(RunServiceEvent::SelectionChanged);
        cx.notify();
    }

    pub fn select_instance(&mut self, id: Option<u64>, cx: &mut Context<Self>) {
        if self.selected_instance == id {
            return;
        }
        self.selected_instance = id;
        cx.emit(RunServiceEvent::SelectionChanged);
        cx.notify();
    }

    pub fn reload(&mut self, cx: &mut Context<Self>) {
        let project = self.project.clone();
        let Some(root) = self.roots.first().cloned() else {
            self.apply_configurations(ParsedRunConfigurations::default(), cx);
            return;
        };
        let path = root.join(".zed").join(RUN_CONFIG_FILE);
        let fs = project.read(cx).fs().clone();
        cx.spawn(async move |this, cx| {
            let content = fs.load(&path).await;
            this.update(cx, |this, cx| match content {
                Ok(content) => {
                    let parsed = parse_run_configurations(&content);
                    if let Some(error) = parsed.error.clone() {
                        this.configurations_error = Some(error);
                        cx.emit(RunServiceEvent::ConfigurationsChanged);
                        cx.notify();
                    } else {
                        this.apply_configurations(parsed, cx);
                    }
                }
                Err(_) => this.apply_configurations(ParsedRunConfigurations::default(), cx),
            })
            .log_err();
        })
        .detach();
    }

    fn apply_configurations(&mut self, parsed: ParsedRunConfigurations, cx: &mut Context<Self>) {
        self.configurations = parsed.configurations;
        self.configurations_error = None;
        self.configurations_warning = parsed.warning;

        if self
            .selected_configuration
            .as_ref()
            .is_some_and(|label| !self.configurations.iter().any(|entry| &entry.label() == label))
        {
            self.selected_configuration = None;
        }
        if self.selected_configuration.is_none() {
            let recent = self
                .recent_configurations
                .iter()
                .find(|label| self.configurations.iter().any(|entry| &&entry.label() == label))
                .cloned();
            self.selected_configuration =
                recent.or_else(|| self.configurations.first().map(|entry| entry.label()));
        }
        cx.emit(RunServiceEvent::ConfigurationsChanged);
        cx.notify();
    }

    pub fn run_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(label) = self.selected_configuration.clone() {
            self.run_configuration(label, window, cx);
        }
    }

    /// Local, trusted projects only. Running a configuration executes commands
    /// from the repository, so an untrusted worktree must not reach this path.
    pub fn can_execute(&self, cx: &mut App) -> Option<SharedString> {
        if !self.project.read(cx).is_local() {
            return Some(i18n::tr!(
                "Run configurations are only available in local projects"
            ));
        }
        let Some(worktree_id) = self
            .project
            .read(cx)
            .worktrees(cx)
            .next()
            .map(|worktree| worktree.read(cx).id())
        else {
            return Some(i18n::tr!("No worktree is open"));
        };
        let worktree_store = self.project.read(cx).worktree_store();
        let trusted = TrustedWorktrees::try_get_global(cx)
            .map(|store| {
                store.update(cx, |store, cx| {
                    store.can_trust(&worktree_store, worktree_id, cx)
                })
            })
            .unwrap_or(true);
        (!trusted).then(|| {
            i18n::tr!("This worktree is not trusted, so running its configurations is disabled")
        })
    }

    pub fn shutdown(&mut self, cx: &mut Context<Self>) {
        let ids: Vec<u64> = self.instances.iter().map(|instance| instance.id).collect();
        for id in ids {
            self.stop_instance(id, cx);
        }
        self.instances.clear();
        self.pending.clear();
        self.cancelled_tokens.clear();
        self._tasks.clear();
        cx.emit(RunServiceEvent::InstancesChanged);
    }

    pub fn run_configuration(
        &mut self,
        label: SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(configuration) = self
            .configurations
            .iter()
            .find(|entry| entry.label() == label)
            .cloned()
        else {
            return;
        };
        if let Some(reason) = self.can_execute(cx) {
            self.configurations_warning = Some(reason);
            cx.notify();
            return;
        }
        let allows_concurrent = configuration.allows_concurrent_runs();
        self.select_configuration(label.clone(), cx);
        self.note_recent(label.clone(), cx);

        let Some(project_path) = self.run_config_path(cx) else {
            return;
        };
        let kind = TaskSourceKind::AbsPath {
            id_base: Cow::Borrowed(RUN_CONFIG_FILE),
            abs_path: project_path,
        };
        let template = configuration.template().clone();
        let run_type = configuration.run_type();
        let workspace = self.workspace.clone();

        cx.spawn_in(window, async move |this, cx| {
            let contexts = workspace
                .update_in(cx, |workspace, window, cx| {
                    tasks_ui::task_contexts(workspace, window, cx)
                })
                .log_err();
            let Some(contexts) = contexts else {
                return;
            };
            let contexts = contexts.await;
            let Some(resolved) = contexts.resolve_task(&kind, &template) else {
                this.update(cx, |this, cx| {
                    this.configurations_error =
                        Some(i18n::tr!("Cannot resolve run configuration"));
                    cx.notify();
                })
                .log_err();
                return;
            };
            this.update_in(cx, |this, window, cx| {
                let task = this.start_spawn_task(
                    resolved.resolved.clone(),
                    InstanceSource::Configuration(label),
                    allows_concurrent,
                    Some(run_type),
                    window,
                    cx,
                );
                this._tasks.push(task);
            })
            .log_err();
        })
        .detach();
    }

    /// Attach scenarios need a live debuggee, so the run command starts first.
    pub fn debug_configuration(
        &mut self,
        label: SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(configuration) = self
            .configurations
            .iter()
            .find(|entry| entry.label() == label)
            .cloned()
        else {
            return;
        };
        if let Some(reason) = self.can_execute(cx) {
            self.configurations_warning = Some(reason);
            cx.notify();
            return;
        }
        self.select_configuration(label.clone(), cx);

        let Some(debug_label) = configuration.debug_scenario().cloned() else {
            self.configurations_warning = Some(i18n::tr!(
                "This run configuration has no debug scenario yet"
            ));
            cx.notify();
            window.dispatch_action(Box::new(crate::EditDebugConfigurations), cx);
            return;
        };

        let workspace = self.workspace.clone();
        let Some(project_path) = self.run_config_path(cx) else {
            return;
        };
        let debug_path = project_path.with_file_name("debug.json");
        let Some(fs) = self.project_fs(cx) else {
            return;
        };
        let template = configuration.template().clone();
        let allows_concurrent = configuration.allows_concurrent_runs();
        let run_type = configuration.run_type();
        let kind = TaskSourceKind::AbsPath {
            id_base: Cow::Borrowed(RUN_CONFIG_FILE),
            abs_path: project_path,
        };
        let pending_key = InstanceSource::Configuration(label.clone()).key();
        let already_running = configuration_is_active(
            self.instances
                .iter()
                .map(|instance| (&instance.source, instance.status)),
            self.pending.contains_key(&pending_key),
            &label,
        );

        cx.spawn_in(window, async move |this, cx| {
            let scenarios = match fs.load(&debug_path).await {
                Ok(content) => serde_json::from_str::<Vec<DebugScenario>>(&content).unwrap_or_default(),
                Err(_) => Vec::new(),
            };
            let matching: Vec<_> = scenarios
                .into_iter()
                .filter(|scenario| scenario.label == debug_label)
                .collect();
            // Ambiguous or missing bindings must not silently pick a scenario.
            let Some(scenario) = (matching.len() == 1).then(|| matching[0].clone()) else {
                this.update_in(cx, |this, _window, cx| {
                    this.configurations_warning = Some(i18n::tr!(
                        "Debug scenario {label} is missing or ambiguous in .zed/debug.json",
                        label = debug_label
                    ));
                    cx.notify();
                    cx.dispatch_action(&crate::EditDebugConfigurations);
                })
                .log_err();
                return;
            };
            let contexts = workspace
                .update_in(cx, |workspace, window, cx| {
                    tasks_ui::task_contexts(workspace, window, cx)
                })
                .log_err();
            let Some(contexts) = contexts else {
                return;
            };
            let contexts = contexts.await;
            let request = scenario
                .config
                .get("request")
                .and_then(|request| request.as_str())
                .unwrap_or("launch")
                .to_string();
            if request == "attach" && !already_running {
                if let Some(resolved) = contexts.resolve_task(&kind, &template) {
                    this.update_in(cx, |this, window, cx| {
                        let task = this.start_spawn_task(
                            resolved.resolved.clone(),
                            InstanceSource::Configuration(label.clone()),
                            allows_concurrent,
                            Some(run_type),
                            window,
                            cx,
                        );
                        this._tasks.push(task);
                    })
                    .log_err();
                }
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(1500))
                    .await;
            }
            let task_context = contexts
                .active_context()
                .cloned()
                .map(SharedTaskContext::from)
                .unwrap_or_default();
            workspace
                .update_in(cx, |workspace, window, cx| {
                    let worktree_id = workspace
                        .project()
                        .read(cx)
                        .worktrees(cx)
                        .next()
                        .map(|worktree| worktree.read(cx).id());
                    workspace.start_debug_session(
                        scenario.clone(),
                        task_context.clone(),
                        None,
                        worktree_id,
                        window,
                        cx,
                    );
                })
                .log_err();
        })
        .detach();
    }

    /// Stops the selected configuration only; the panel button uses the same
    /// action, so a running tab of another configuration is never touched.
    pub fn stop_selected(&mut self, cx: &mut Context<Self>) {
        if let Some(label) = self.selected_configuration.clone() {
            let source = InstanceSource::Configuration(label);
            let key = source.key();
            if let Some(token) = self.pending.get(&key).copied() {
                self.cancelled_tokens.insert(token);
            }
            let ids: Vec<u64> = self
                .instances
                .iter()
                .filter(|instance| instance.source == source && instance.status.is_running())
                .map(|instance| instance.id)
                .collect();
            for id in ids {
                self.stop_instance(id, cx);
            }
            return;
        }
        if let Some(id) = self.selected_instance {
            self.stop_instance(id, cx);
        }
    }

    pub fn stop_instance(&mut self, id: u64, cx: &mut Context<Self>) {
        let Some(instance) = self.instances.iter_mut().find(|instance| instance.id == id) else {
            return;
        };
        if !instance.status.is_running() {
            return;
        }
        instance.terminal.update(cx, |view, cx| view.kill_task(cx));
        instance.status = InstanceStatus::Stopped;
        instance.exit_code = None;
        cx.emit(RunServiceEvent::InstancesChanged);
        cx.notify();
    }

    pub fn remove_instance(&mut self, id: u64, cx: &mut Context<Self>) {
        self.instances.retain(|instance| instance.id != id);
        if self
            .selected_instance
            .is_some_and(|selected| self.instances.iter().all(|instance| instance.id != selected))
        {
            self.selected_instance = self.instances.last().map(|instance| instance.id);
        }
        cx.emit(RunServiceEvent::InstancesChanged);
        cx.notify();
    }

    pub fn close_instance(&mut self, id: u64, cx: &mut Context<Self>) {
        let running = self
            .instances
            .iter()
            .find(|instance| instance.id == id)
            .is_some_and(|instance| instance.status.is_running());
        if running {
            return;
        }
        self.remove_instance(id, cx);
    }

    pub fn close_finished_instances(&mut self, cx: &mut Context<Self>) {
        let selected = self.selected_instance;
        self.instances
            .retain(|instance| instance.status.is_running() || Some(instance.id) == selected);
        cx.emit(RunServiceEvent::InstancesChanged);
        cx.notify();
    }

    pub fn rerun_instance(
        &mut self,
        id: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(instance) = self.instances.iter().find(|instance| instance.id == id) else {
            return;
        };
        if let InstanceSource::Configuration(label) = instance.source.clone() {
            self.run_configuration(label, window, cx);
            return;
        }
        let spawn = instance.spawn.clone();
        let source = instance.source.clone();
        let allows_concurrent = spawn.allow_concurrent_runs;
        if !allows_concurrent {
            self.stop_instance(id, cx);
        }
        let task = self.start_spawn_task(spawn, source, allows_concurrent, None, window, cx);
        self._tasks.push(task);
    }

    /// Entry point for the workspace's task host. The returned task resolves
    /// when the process exits so the scheduler can record the result.
    pub fn spawn_task(
        &mut self,
        spawn: SpawnInTerminal,
        label: SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Task<Option<Result<ExitStatus>>> {
        let allows_concurrent = spawn.allow_concurrent_runs;
        let source = InstanceSource::Task(SharedString::from(format!(
            "{}:{}",
            spawn.full_label, spawn.id.0
        )));
        let _ = label;
        self.start_spawn_task(spawn, source, allows_concurrent, None, window, cx)
    }

    fn start_spawn_task(
        &mut self,
        spawn: SpawnInTerminal,
        source: InstanceSource,
        allows_concurrent: bool,
        run_type: Option<RunType>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Task<Option<Result<ExitStatus>>> {
        let Some(workspace) = self.workspace.upgrade() else {
            return Task::ready(Some(Err(anyhow::anyhow!("workspace is gone"))));
        };
        let project = self.project.clone();
        let workspace_handle = workspace.downgrade();

        let key = source.key();
        // The terminal only exists after the spawn future resolves, so a second
        // click while the first is still starting would otherwise start a second
        // process for a configuration that allows a single instance.
        if !allows_concurrent && self.pending.contains_key(&key) {
            return Task::ready(None);
        }
        let replace_index = if allows_concurrent {
            None
        } else {
            self.instances
                .iter()
                .position(|instance| instance.source == source)
        };

        if let Some(index) = replace_index {
            if self.instances[index].status.is_running() {
                let terminal = self.instances[index].terminal.clone();
                terminal.update(cx, |view, cx| view.kill_task(cx));
            }
        }

        let label = if allows_concurrent {
            let counter = self.instance_counters.entry(key).or_insert(0);
            *counter += 1;
            if *counter == 1 {
                spawn.label.clone()
            } else {
                format!("{} ({})", spawn.label, *counter)
            }
        } else {
            spawn.label.clone()
        };
        let label = SharedString::from(label);
        let instance_id = match replace_index {
            Some(index) => self.instances[index].id,
            None => {
                let id = self.next_instance_id;
                self.next_instance_id += 1;
                id
            }
        };
        let spawn_for_instance = spawn.clone();
        // Tasks are defined as command lines; the terminal executes a program
        // plus arguments, so the line has to be wrapped in the system shell
        // first. This mirrors what the terminal panel does for every task.
        let is_windows = self.project.read(cx).path_style(cx).is_windows();
        let spawn_for_terminal = prepare_task_for_spawn(&spawn, &spawn.shell, is_windows);
        let key_for_pending = source.key();
        let token = self.next_token;
        self.next_token += 1;
        self.pending.insert(source.key(), token);

        cx.spawn_in(window, async move |this, cx| {
            let terminal = project
                .update(cx, |project, cx| {
                    project.create_terminal_task(spawn_for_terminal.clone(), cx)
                })
                .await;
            let terminal = match terminal {
                Ok(terminal) => terminal,
                Err(error) => {
                    this.update(cx, |this, cx| {
                        this.pending.remove(&key_for_pending);
                        this.configurations_warning =
                            Some(i18n::tr!("Failed to start: {error}", error = error));
                        cx.notify();
                    })
                    .log_err();
                    return Some(Err(error));
                }
            };

            let view = workspace_handle
                .update_in(cx, |workspace, window, cx| {
                    cx.new(|cx| {
                        TerminalView::new(
                            terminal.clone(),
                            workspace.weak_handle(),
                            workspace.database_id(),
                            workspace.project().downgrade(),
                            window,
                            cx,
                        )
                    })
                })
                .log_err();
            let Some(view) = view else {
                return Some(Err(anyhow::anyhow!("failed to create the terminal view")));
            };

            this.update(cx, |this, cx| {
                this.attach_instance(
                    instance_id,
                    replace_index,
                    label.clone(),
                    source,
                    spawn_for_instance,
                    run_type,
                    view,
                    token,
                    key_for_pending,
                    cx,
                )
            })
            .log_err();

            let exit_task = terminal.read_with(cx, |terminal, cx| {
                terminal.wait_for_completed_task(cx)
            });
            let status = exit_task.await;
            this.update(cx, |this, cx| this.finish_instance(instance_id, token, status, cx))
                .log_err();
            status.map(Ok)
        })
    }

    fn attach_instance(
        &mut self,
        id: u64,
        replace_index: Option<usize>,
        label: SharedString,
        source: InstanceSource,
        spawn: SpawnInTerminal,
        run_type: Option<RunType>,
        terminal: Entity<TerminalView>,
        token: u64,
        pending_key: SharedString,
        cx: &mut Context<Self>,
    ) {
        let instance = RunInstance {
            id,
            source,
            label,
            status: InstanceStatus::Running,
            exit_code: None,
            terminal,
            spawn,
            run_type,
            started_at: Instant::now(),
            token,
        };
        self.pending.remove(&pending_key);
        let was_cancelled = self.cancelled_tokens.remove(&token);
        let replaces_matching = replace_index.is_some_and(|index| {
            index < self.instances.len() && self.instances[index].source == instance.source
        });
        if replaces_matching {
            if let Some(index) = replace_index {
                self.instances[index] = instance;
            }
        } else {
            self.instances.push(instance);
        }
        self.selected_instance = Some(id);
        if was_cancelled {
            if let Some(instance) = self.instances.iter_mut().find(|instance| instance.id == id) {
                instance.terminal.update(cx, |view, cx| view.kill_task(cx));
                instance.status = InstanceStatus::Stopped;
            }
        }
        cx.emit(RunServiceEvent::InstancesChanged);
        cx.notify();
    }

    fn finish_instance(
        &mut self,
        id: u64,
        token: u64,
        status: Option<ExitStatus>,
        cx: &mut Context<Self>,
    ) {
        let Some(instance) = self.instances.iter_mut().find(|instance| instance.id == id) else {
            return;
        };
        // A rerun replaces the terminal but keeps the tab, so a late exit from the
        // previous process must not overwrite the new instance's state.
        if instance.token != token {
            return;
        }
        if instance.status == InstanceStatus::Stopped {
            // A stopped process still reports how it ended; keep the code but
            // never flip the state back to running/succeeded.
            if instance.exit_code.is_none() {
                instance.exit_code = status.and_then(|status| status.code());
            }
            cx.notify();
            return;
        }
        let (status, exit_code) = match status {
            Some(status) if status.success() => (InstanceStatus::Succeeded, status.code()),
            Some(status) => (InstanceStatus::Failed, status.code()),
            None => (InstanceStatus::Unknown, None),
        };
        instance.status = status;
        instance.exit_code = exit_code;
        cx.emit(RunServiceEvent::InstancesChanged);
        cx.notify();
    }

    fn note_recent(&mut self, label: SharedString, cx: &mut Context<Self>) {
        self.recent_configurations.retain(|recent| recent != &label);
        self.recent_configurations.insert(0, label);
        self.recent_configurations.truncate(12);
        self.save_state(cx);
    }

    fn run_config_path(&self, _cx: &App) -> Option<PathBuf> {
        let root = self.roots.first()?;
        Some(root.join(".zed").join(RUN_CONFIG_FILE))
    }

    fn project_fs(&self, cx: &App) -> Option<Arc<dyn Fs>> {
        Some(self.project.read(cx).fs().clone())
    }

    fn state_key(&self, _cx: &App) -> Option<String> {
        Some(run_state_key(&self.roots))
    }

    fn load_state(&mut self, cx: &mut Context<Self>) {
        let Some(key) = self.state_key(cx) else {
            return;
        };
        let kvp = db::kvp::KeyValueStore::global(cx);
        let Ok(Some(json)) = kvp.read_kvp(&key) else {
            return;
        };
        let Ok(state) = serde_json::from_str::<RunUiState>(&json) else {
            return;
        };
        self.selected_configuration = state.selected.map(SharedString::from);
        self.recent_configurations = state
            .recent
            .into_iter()
            .map(SharedString::from)
            .collect();
    }

    fn save_state(&self, cx: &mut Context<Self>) {
        let Some(key) = self.state_key(cx) else {
            return;
        };
        let state = RunUiState {
            selected: self.selected_configuration.as_ref().map(|label| label.to_string()),
            recent: self
                .recent_configurations
                .iter()
                .map(|label| label.to_string())
                .collect(),
        };
        let Ok(json) = serde_json::to_string(&state) else {
            return;
        };
        let kvp = db::kvp::KeyValueStore::global(cx);
        cx.spawn(async move |_this, _cx| {
            kvp.write_kvp(key, json).await.log_err();
        })
        .detach();
    }
}

fn configuration_is_active<'a>(
    instances: impl Iterator<Item = (&'a InstanceSource, InstanceStatus)>,
    has_pending_start: bool,
    label: &SharedString,
) -> bool {
    has_pending_start
        || instances.into_iter().any(|(source, status)| {
            status.is_running()
                && matches!(
                    source,
                    InstanceSource::Configuration(configuration) if configuration == label
                )
        })
}

/// Workspace-level handle that forwards every task spawn to the run service.
pub struct RunTaskHost(pub Entity<RunService>);

impl TerminalProvider for RunTaskHost {
    fn spawn(
        &self,
        task: SpawnInTerminal,
        window: &mut Window,
        cx: &mut App,
    ) -> Task<Option<Result<ExitStatus>>> {
        let label = SharedString::from(task.label.clone());
        self.0
            .update(cx, |service, cx| service.spawn_task(task, label, window, cx))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn configuration_is_active_only_for_running_or_pending_starts() {
        let label = SharedString::from("backend");
        let other = SharedString::from("frontend");
        let source_for = |label: &SharedString| InstanceSource::Configuration(label.clone());
        let instances = [
            (source_for(&label), InstanceStatus::Succeeded),
            (source_for(&label), InstanceStatus::Failed),
            (source_for(&label), InstanceStatus::Stopped),
            (source_for(&label), InstanceStatus::Unknown),
        ];

        assert!(!configuration_is_active(
            instances.iter().map(|(source, status)| (source, *status)),
            false,
            &label,
        ));
        assert!(configuration_is_active(
            instances.iter().map(|(source, status)| (source, *status)),
            true,
            &label,
        ));

        let running = [(source_for(&label), InstanceStatus::Running)];
        assert!(configuration_is_active(
            running.iter().map(|(source, status)| (source, *status)),
            false,
            &label,
        ));
        assert!(!configuration_is_active(
            running.iter().map(|(source, status)| (source, *status)),
            false,
            &other,
        ));
    }
}
