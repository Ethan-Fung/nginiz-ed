use std::borrow::Cow;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpStream, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::process::ExitStatus;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::Result;
use collections::{HashMap, HashSet};
use gpui::{
    App, AppContext as _, AsyncWindowContext, Context, Entity, EventEmitter, SharedString,
    Subscription, Task, WeakEntity, Window,
};
use project::{
    Fs, Project, TaskContexts, TaskSourceKind, WorktreeId, trusted_worktrees::TrustedWorktrees,
};
use task::{
    DebugScenario, ResolvedTask, SharedTaskContext, SpawnInTerminal, TaskContext, TaskTemplate,
    TaskVariables, VariableName,
};
use terminal::Terminal;
use terminal_view::terminal_panel::prepare_task_for_spawn;
use util::ResultExt;
use workspace::{TerminalProvider, Workspace};

use crate::log_view::RunLogView;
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
    pub terminal: Entity<Terminal>,
    pub(crate) log_view: Entity<RunLogView>,
    pub spawn: SpawnInTerminal,
    pub run_type: Option<RunType>,
    pub started_at: Instant,
    token: u64,
    attach_failed: bool,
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
    /// Tokens of starts that have not attached a terminal yet, grouped by source.
    pending: HashMap<SharedString, Vec<u64>>,
    cancelled_tokens: HashSet<u64>,
    /// Latest debounced run request per configuration source.
    run_debounce: HashMap<SharedString, u64>,
    /// Debug requests in flight per configuration, so a double click cannot
    /// launch two debug sessions for the same configuration.
    pending_debug_requests: HashMap<SharedString, u64>,
    /// The worktree that owns the `.zed/run.json` this service reads.
    config_worktree_id: Option<WorktreeId>,
    reload_generation: u64,
    pending_state_write: Option<(String, String)>,
    state_write_in_progress: bool,
    attach_ready_timeout: Duration,
    attach_fallback_settle_delay: Duration,
    #[cfg(test)]
    debug_session_start_times: Vec<Instant>,
    pub(crate) _subscriptions: Vec<Subscription>,
    _tasks: Vec<Task<Option<Result<ExitStatus>>>>,
}

const RUN_DEBOUNCE: Duration = Duration::from_millis(300);
const ATTACH_READY_TIMEOUT: Duration = Duration::from_secs(60);
const ATTACH_READY_POLL_INTERVAL: Duration = Duration::from_millis(50);
const ATTACH_FALLBACK_SETTLE_DELAY: Duration = Duration::from_millis(1500);

struct AttachDebugSession {
    scenario: DebugScenario,
    task_context: SharedTaskContext,
    worktree_id: Option<WorktreeId>,
    target: AttachTarget,
    pending_request_key: SharedString,
    pending_request_token: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct AttachEndpoint {
    host: String,
    port: u16,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum AttachTarget {
    NoPort,
    Port(AttachEndpoint),
    Invalid(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AttachReadiness {
    Ready,
    Cancelled,
    ProcessExited,
    TimedOut,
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
        let config_root = roots.first().cloned();
        let config_worktree_id = config_root.as_ref().and_then(|root| {
            let project = project.read(cx);
            project.worktrees(cx).find_map(|worktree| {
                let worktree = worktree.read(cx);
                (worktree.abs_path().as_os_str() == root.as_os_str()).then(|| worktree.id())
            })
        });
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
            run_debounce: HashMap::default(),
            pending_debug_requests: HashMap::default(),
            config_worktree_id,
            reload_generation: 0,
            pending_state_write: None,
            state_write_in_progress: false,
            attach_ready_timeout: ATTACH_READY_TIMEOUT,
            attach_fallback_settle_delay: ATTACH_FALLBACK_SETTLE_DELAY,
            #[cfg(test)]
            debug_session_start_times: Vec::new(),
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
        self.configurations
            .iter()
            .find(|entry| &entry.label() == label)
    }

    pub fn recent_configurations(&self) -> Vec<SharedString> {
        self.recent_configurations
            .iter()
            .filter(|label| {
                self.configurations
                    .iter()
                    .any(|entry| &entry.label() == *label)
            })
            .cloned()
            .collect()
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
        if !self
            .configurations
            .iter()
            .any(|entry| entry.label() == label)
        {
            return;
        }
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
        self.reload_generation = self.reload_generation.wrapping_add(1);
        let generation = self.reload_generation;
        let project = self.project.clone();
        let Some(root) = self.roots.first().cloned() else {
            self.apply_configurations(ParsedRunConfigurations::default(), cx);
            return;
        };
        let path = root.join(".zed").join(RUN_CONFIG_FILE);
        let fs = project.read(cx).fs().clone();
        cx.spawn(async move |this, cx| {
            let content = fs.load(&path).await;
            this.update(cx, |this, cx| {
                this.apply_reload_result(generation, content, &path, cx);
            })
            .log_err();
        })
        .detach();
    }

    fn apply_reload_result(
        &mut self,
        generation: u64,
        content: anyhow::Result<String>,
        path: &Path,
        cx: &mut Context<Self>,
    ) {
        // Only the most recent reload may replace what is displayed; an older
        // read that finishes last must not undo a newer one.
        if self.reload_generation != generation {
            return;
        }
        match content {
            Ok(content) => {
                let parsed = parse_run_configurations(&content);
                if let Some(error) = parsed.error.clone() {
                    self.configurations_error = Some(error);
                    cx.emit(RunServiceEvent::ConfigurationsChanged);
                    cx.notify();
                } else {
                    self.apply_configurations(parsed, cx);
                }
            }
            Err(error) if is_not_found_error(&error) => {
                self.apply_configurations(ParsedRunConfigurations::default(), cx);
            }
            Err(error) => {
                // Keep the last known configurations and block saves by
                // surfacing the read failure instead of treating it as an
                // empty file.
                self.configurations_error = Some(i18n::tr!(
                    "Failed to read run configurations from {path}: {error}",
                    path = path.display(),
                    error = error
                ));
                cx.emit(RunServiceEvent::ConfigurationsChanged);
                cx.notify();
            }
        }
    }

    fn apply_configurations(&mut self, parsed: ParsedRunConfigurations, cx: &mut Context<Self>) {
        self.configurations = parsed.configurations;
        self.configurations_error = None;
        self.configurations_warning = parsed.warning;

        let recent_count_before = self.recent_configurations.len();
        let configurations = &self.configurations;
        self.recent_configurations
            .retain(|label| configurations.iter().any(|entry| &entry.label() == label));
        let recents_changed = self.recent_configurations.len() != recent_count_before;
        let previous_selection = self.selected_configuration.clone();
        if self.selected_configuration.as_ref().is_some_and(|label| {
            !self
                .configurations
                .iter()
                .any(|entry| &entry.label() == label)
        }) {
            self.selected_configuration = None;
        }
        if self.selected_configuration.is_none() {
            let recent = self
                .recent_configurations
                .iter()
                .find(|label| {
                    self.configurations
                        .iter()
                        .any(|entry| &&entry.label() == label)
                })
                .cloned();
            self.selected_configuration =
                recent.or_else(|| self.configurations.first().map(|entry| entry.label()));
        }
        if recents_changed || self.selected_configuration != previous_selection {
            self.save_state(cx);
        }
        cx.emit(RunServiceEvent::ConfigurationsChanged);
        cx.notify();
    }

    fn report_configuration_warning(&mut self, warning: SharedString, cx: &mut Context<Self>) {
        self.configurations_warning = Some(warning);
        cx.emit(RunServiceEvent::ConfigurationsChanged);
        cx.notify();
    }

    fn report_configuration_error(&mut self, error: SharedString, cx: &mut Context<Self>) {
        self.configurations_error = Some(error);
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
        let Some(worktree_id) = self.effective_worktree_id(cx) else {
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
        self.run_debounce.clear();
        self.pending_debug_requests.clear();
        self._tasks.clear();
        cx.emit(RunServiceEvent::InstancesChanged);
    }

    fn effective_worktree_id(&self, cx: &mut App) -> Option<WorktreeId> {
        let project = self.project.read(cx);
        self.config_worktree_id
            .filter(|worktree_id| project.worktree_for_id(*worktree_id, cx).is_some())
            .or_else(|| {
                project
                    .worktrees(cx)
                    .next()
                    .map(|worktree| worktree.read(cx).id())
            })
    }

    pub fn run_configuration(
        &mut self,
        label: SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self
            .configurations
            .iter()
            .any(|entry| entry.label() == label)
        {
            return;
        }
        if let Some(reason) = self.can_execute(cx) {
            self.report_configuration_warning(reason, cx);
            return;
        }
        self.select_configuration(label.clone(), cx);
        self.note_recent(label.clone(), cx);

        let source_key = InstanceSource::Configuration(label.clone()).key();
        let debounce_token = self.next_token;
        self.next_token += 1;
        self.run_debounce.insert(source_key.clone(), debounce_token);
        let workspace = self.workspace.clone();

        cx.spawn_in(window, async move |this, cx| {
            // Coalesce rapid Run triggers for one configuration: only the last
            // trigger inside the 300 ms window is allowed to start.
            cx.background_executor().timer(RUN_DEBOUNCE).await;
            let prepared = this
                .update(cx, |this, cx| {
                    if this.run_debounce.get(&source_key) != Some(&debounce_token) {
                        return None;
                    }
                    this.run_debounce.remove(&source_key);
                    if let Some(reason) = this.can_execute(cx) {
                        this.report_configuration_warning(reason, cx);
                        return None;
                    }
                    let configuration = this
                        .configurations
                        .iter()
                        .find(|entry| entry.label() == label)?
                        .clone();
                    let root = this.roots.first()?.clone();
                    Some((configuration, root, this.config_worktree_id))
                })
                .log_err()
                .flatten();
            let Some((configuration, root, config_worktree_id)) = prepared else {
                return;
            };
            let allows_concurrent = configuration.allows_concurrent_runs();
            let run_type = configuration.run_type();
            let project_path = root.join(".zed").join(RUN_CONFIG_FILE);
            let kind = TaskSourceKind::AbsPath {
                id_base: Cow::Borrowed(RUN_CONFIG_FILE),
                abs_path: project_path,
            };
            let template = {
                let template_root = root.clone();
                cx.background_spawn(
                    async move { configuration.template_for_launch(&template_root) },
                )
                .await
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
            let Some(resolved) =
                resolve_configuration_task(&contexts, &kind, &template, config_worktree_id, &root)
            else {
                this.update(cx, |this, cx| {
                    this.report_configuration_error(
                        SharedString::from(i18n::tr!("Cannot resolve run configuration")),
                        cx,
                    );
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
                    None,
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
            self.report_configuration_warning(reason, cx);
            return;
        }
        self.select_configuration(label.clone(), cx);

        let Some(debug_label) = configuration.debug_scenario().cloned() else {
            self.report_configuration_warning(
                SharedString::from(i18n::tr!(
                    "This run configuration has no debug scenario yet"
                )),
                cx,
            );
            window.dispatch_action(Box::new(crate::EditDebugConfigurations), cx);
            return;
        };

        let workspace = self.workspace.clone();
        let Some(project_path) = self.run_config_path(cx) else {
            return;
        };
        let Some(root) = self.roots.first().cloned() else {
            return;
        };
        let debug_path = project_path.with_file_name("debug.json");
        let Some(fs) = self.project_fs(cx) else {
            return;
        };
        let allows_concurrent = configuration.allows_concurrent_runs();
        let run_type = configuration.run_type();
        let kind = TaskSourceKind::AbsPath {
            id_base: Cow::Borrowed(RUN_CONFIG_FILE),
            abs_path: project_path,
        };
        let pending_key = InstanceSource::Configuration(label.clone()).key();
        // Double-clicking Debug while an earlier debug request for the same
        // configuration is still resolving scenarios, starting the run command,
        // or waiting to attach must not launch a second debug session.
        if self.pending_debug_requests.contains_key(&pending_key) {
            return;
        }
        // Debug supersedes a Run trigger that is still inside its debounce window.
        self.run_debounce.remove(&pending_key);
        let pending_request_token = self.next_token;
        self.next_token += 1;
        self.pending_debug_requests
            .insert(pending_key.clone(), pending_request_token);
        let config_worktree_id = self.config_worktree_id;

        cx.spawn_in(window, async move |this, cx| {
            let template = {
                let template_root = root.clone();
                cx.background_spawn(
                    async move { configuration.template_for_launch(&template_root) },
                )
                .await
            };
            let scenarios = match fs.load(&debug_path).await {
                Ok(content) => {
                    serde_json::from_str::<Vec<DebugScenario>>(&content).unwrap_or_default()
                }
                Err(_) => Vec::new(),
            };
            // Stop may have cancelled this request while debug.json was loading.
            if !this
                .update(cx, |this, _| {
                    this.is_debug_request_current(&pending_key, pending_request_token)
                })
                .unwrap_or(false)
            {
                return;
            }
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
                    this.clear_pending_debug(&pending_key, pending_request_token);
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
                this.update(cx, |this, _| {
                    this.clear_pending_debug(&pending_key, pending_request_token);
                })
                .log_err();
                return;
            };
            let contexts = contexts.await;
            // Stop may also have cancelled this request while task contexts
            // were being gathered; never start a run or session for a stale token.
            if !this
                .update(cx, |this, _| {
                    this.is_debug_request_current(&pending_key, pending_request_token)
                })
                .unwrap_or(false)
            {
                return;
            }
            let request = scenario
                .config
                .get("request")
                .and_then(|request| request.as_str())
                .unwrap_or("launch")
                .to_string();
            let task_context = configuration_debug_context(&contexts, config_worktree_id, &root);
            if request == "attach" {
                let target = attach_target(&scenario);
                let source = InstanceSource::Configuration(label.clone());
                let mut running_instance = this
                    .update(cx, |this, _| {
                        this.instances
                            .iter()
                            .rev()
                            .find(|instance| {
                                instance.source == source && instance.status.is_running()
                            })
                            .map(|instance| (instance.id, instance.token))
                    })
                    .log_err()
                    .flatten();
                if running_instance.is_none()
                    && this
                        .update(cx, |this, _| this.has_pending(&pending_key))
                        .unwrap_or(false)
                {
                    // A run started elsewhere is still pending. Wait for it to
                    // materialize a live instance instead of treating the
                    // pending token as an already-ready debuggee.
                    let executor = cx.background_executor().clone();
                    let pending_wait_timeout = this
                        .update(cx, |this, _| this.attach_ready_timeout)
                        .unwrap_or(ATTACH_READY_TIMEOUT);
                    let deadline = Instant::now() + pending_wait_timeout;
                    loop {
                        let wait_state = this
                            .update(cx, |this, _| {
                                if this.pending_debug_requests.get(&pending_key)
                                    != Some(&pending_request_token)
                                {
                                    return PendingAttachWait::Aborted;
                                }
                                if let Some(instance) =
                                    this.instances.iter().rev().find(|instance| {
                                        instance.source == source && instance.status.is_running()
                                    })
                                {
                                    return PendingAttachWait::Running(instance.id, instance.token);
                                }
                                if !this.has_pending(&pending_key) {
                                    return PendingAttachWait::StartFinished;
                                }
                                PendingAttachWait::Pending
                            })
                            .log_err()
                            .unwrap_or(PendingAttachWait::Aborted);
                        match wait_state {
                            PendingAttachWait::Running(instance_id, token) => {
                                running_instance = Some((instance_id, token));
                                break;
                            }
                            PendingAttachWait::StartFinished => {
                                this.update(cx, |this, _| {
                                    this.clear_pending_debug(&pending_key, pending_request_token);
                                })
                                .log_err();
                                return;
                            }
                            PendingAttachWait::Aborted => return,
                            PendingAttachWait::Pending => {
                                if Instant::now() >= deadline {
                                    this.update(cx, |this, cx| {
                                        this.report_configuration_warning(
                                            attach_retry_warning(&target),
                                            cx,
                                        );
                                        this.clear_pending_debug(
                                            &pending_key,
                                            pending_request_token,
                                        );
                                    })
                                    .log_err();
                                    return;
                                }
                                executor.timer(ATTACH_READY_POLL_INTERVAL).await;
                            }
                        }
                    }
                }
                if let Some((instance_id, token)) = running_instance {
                    // Already running (or just materialized from a pending
                    // start): wait for the debug port before attaching. This
                    // instance was not started by this attach request, so a
                    // timeout only cancels the wait and shows a retry hint: it
                    // must never change the instance state or kill a healthy
                    // process. Stop or a process exit never gets an attach.
                    let readiness = wait_for_attach_readiness(
                        this.clone(),
                        cx,
                        instance_id,
                        token,
                        target.clone(),
                        None,
                    )
                    .await;
                    if !this
                        .update(cx, |this, _| {
                            this.is_debug_request_current(&pending_key, pending_request_token)
                        })
                        .unwrap_or(false)
                    {
                        return;
                    }
                    let started = match readiness {
                        AttachReadiness::Ready => workspace
                            .update_in(cx, |workspace, window, cx| {
                                let worktree_id = config_worktree_id.or_else(|| {
                                    workspace
                                        .project()
                                        .read(cx)
                                        .worktrees(cx)
                                        .next()
                                        .map(|worktree| worktree.read(cx).id())
                                });
                                workspace.start_debug_session(
                                    scenario,
                                    task_context,
                                    None,
                                    worktree_id,
                                    window,
                                    cx,
                                );
                            })
                            .is_ok(),
                        AttachReadiness::TimedOut => {
                            this.update(cx, |this, cx| {
                                if this
                                    .is_debug_request_current(&pending_key, pending_request_token)
                                {
                                    this.report_configuration_warning(
                                        attach_retry_warning(&target),
                                        cx,
                                    );
                                }
                                this.clear_pending_debug(&pending_key, pending_request_token);
                            })
                            .log_err();
                            false
                        }
                        AttachReadiness::Cancelled | AttachReadiness::ProcessExited => false,
                    };
                    this.update(cx, |this, _| {
                        if started {
                            this.note_debug_session_start();
                        }
                        this.clear_pending_debug(&pending_key, pending_request_token);
                    })
                    .log_err();
                    return;
                }
                let Some(resolved) = resolve_configuration_task(
                    &contexts,
                    &kind,
                    &template,
                    config_worktree_id,
                    &root,
                ) else {
                    // Without a resolved spawn there is no debuggee to attach
                    // to; report it and do not open a debug session.
                    this.update(cx, |this, cx| {
                        this.report_configuration_error(
                            SharedString::from(i18n::tr!("Cannot resolve run configuration")),
                            cx,
                        );
                        this.clear_pending_debug(&pending_key, pending_request_token);
                    })
                    .log_err();
                    return;
                };
                let attach = AttachDebugSession {
                    scenario,
                    task_context,
                    worktree_id: config_worktree_id,
                    target,
                    pending_request_key: pending_key.clone(),
                    pending_request_token,
                };
                let started = this
                    .update_in(cx, |this, window, cx| {
                        if !this.is_debug_request_current(&pending_key, pending_request_token) {
                            return;
                        }
                        let task = this.start_spawn_task(
                            resolved.resolved.clone(),
                            InstanceSource::Configuration(label.clone()),
                            allows_concurrent,
                            Some(run_type),
                            Some(attach),
                            window,
                            cx,
                        );
                        this._tasks.push(task);
                    })
                    .log_err();
                if started.is_none() {
                    this.update(cx, |this, _| {
                        this.clear_pending_debug(&pending_key, pending_request_token);
                    })
                    .log_err();
                }
                return;
            }
            let started = workspace
                .update_in(cx, |workspace, window, cx| {
                    let worktree_id = config_worktree_id.or_else(|| {
                        workspace
                            .project()
                            .read(cx)
                            .worktrees(cx)
                            .next()
                            .map(|worktree| worktree.read(cx).id())
                    });
                    workspace.start_debug_session(
                        scenario,
                        task_context.clone(),
                        None,
                        worktree_id,
                        window,
                        cx,
                    );
                })
                .is_ok();
            this.update(cx, |this, _| {
                if started {
                    this.note_debug_session_start();
                }
                this.clear_pending_debug(&pending_key, pending_request_token);
            })
            .log_err();
        })
        .detach();
    }

    /// Stops the top widget's selected configuration only. Tab toolbars stop
    /// their own instance directly through `stop_instance`.
    pub fn stop_selected(&mut self, cx: &mut Context<Self>) {
        if let Some(label) = self.selected_configuration.clone() {
            let source = InstanceSource::Configuration(label);
            let key = source.key();
            self.cancel_pending_for_source(&key);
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
        let Some(source_key) = self
            .instances
            .iter()
            .find(|instance| instance.id == id && instance.status.is_running())
            .map(|instance| instance.source.key())
        else {
            return;
        };
        self.cancel_pending_for_source(&source_key);
        let Some(instance) = self.instances.iter_mut().find(|instance| instance.id == id) else {
            return;
        };
        if !instance.status.is_running() {
            return;
        }
        instance
            .terminal
            .update(cx, |terminal, _| terminal.kill_active_task());
        instance.status = InstanceStatus::Stopped;
        instance.exit_code = None;
        cx.emit(RunServiceEvent::InstancesChanged);
        cx.notify();
    }

    pub fn toggle_instance_word_wrap(
        &mut self,
        id: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(log_view) = self
            .instances
            .iter()
            .find(|instance| instance.id == id)
            .map(|instance| instance.log_view.clone())
        else {
            return;
        };
        let enabled = !log_view.read(cx).word_wrap();
        log_view.update(cx, |log_view, cx| {
            log_view.set_word_wrap(enabled, window, cx);
        });
        cx.notify();
    }

    pub fn scroll_instance_to_end(
        &mut self,
        id: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(log_view) = self
            .instances
            .iter()
            .find(|instance| instance.id == id)
            .map(|instance| instance.log_view.clone())
        else {
            return;
        };
        log_view.update(cx, |log_view, cx| {
            log_view.scroll_to_end(window, cx);
        });
    }

    pub fn clear_instance_log(
        &mut self,
        id: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(log_view) = self
            .instances
            .iter()
            .find(|instance| instance.id == id)
            .map(|instance| instance.log_view.clone())
        else {
            return;
        };
        log_view.update(cx, |log_view, cx| {
            log_view.clear(window, cx);
        });
    }

    pub fn remove_instance(&mut self, id: u64, cx: &mut Context<Self>) {
        self.instances.retain(|instance| instance.id != id);
        if self.selected_instance.is_some_and(|selected| {
            self.instances
                .iter()
                .all(|instance| instance.id != selected)
        }) {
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

    pub fn rerun_instance(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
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
        let task = self.start_spawn_task(spawn, source, allows_concurrent, None, None, window, cx);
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
        self.start_spawn_task(spawn, source, allows_concurrent, None, None, window, cx)
    }

    fn start_spawn_task(
        &mut self,
        spawn: SpawnInTerminal,
        source: InstanceSource,
        allows_concurrent: bool,
        run_type: Option<RunType>,
        attach: Option<AttachDebugSession>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Task<Option<Result<ExitStatus>>> {
        let Some(workspace) = self.workspace.upgrade() else {
            if let Some(attach) = &attach {
                self.clear_pending_debug(&attach.pending_request_key, attach.pending_request_token);
            }
            return Task::ready(Some(Err(anyhow::anyhow!("workspace is gone"))));
        };
        let project = self.project.clone();
        let workspace_handle = workspace.downgrade();

        let key = source.key();
        // The terminal only exists after the spawn future resolves, so a second
        // click while the first is still starting would otherwise start a second
        // process for a configuration that allows a single instance.
        if !allows_concurrent && self.has_pending(&key) {
            if let Some(attach) = &attach {
                self.clear_pending_debug(&attach.pending_request_key, attach.pending_request_token);
            }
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
                terminal.update(cx, |terminal, _| terminal.kill_active_task());
            }
        }
        let replaces_existing = replace_index.is_some();
        let initial_word_wrap = replace_index
            .and_then(|index| self.instances.get(index))
            .map(|instance| instance.log_view.read(cx).word_wrap())
            .unwrap_or(true);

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
        self.pending
            .entry(key_for_pending.clone())
            .or_default()
            .push(token);

        cx.spawn_in(window, async move |this, cx| {
            let terminal = project
                .update(cx, |project, cx| {
                    project.create_terminal_task(spawn_for_terminal.clone(), cx)
                })
                .await;
            let terminal = match terminal {
                Ok(terminal) => terminal,
                Err(error) => {
                    let message =
                        SharedString::from(i18n::tr!("Failed to start: {error}", error = error));
                    this.update(cx, |this, cx| {
                        this.remove_pending_token(&key_for_pending, token);
                        this.cancelled_tokens.remove(&token);
                        if let Some(attach) = &attach {
                            this.clear_pending_debug(
                                &attach.pending_request_key,
                                attach.pending_request_token,
                            );
                        }
                        this.report_configuration_warning(message, cx);
                    })
                    .log_err();
                    return Some(Err(error));
                }
            };

            let log_view = workspace_handle
                .update_in(cx, |_workspace, window, cx| {
                    cx.new(|cx| RunLogView::new(terminal.clone(), initial_word_wrap, window, cx))
                })
                .log_err();
            let Some(log_view) = log_view else {
                let error = anyhow::anyhow!("failed to create the run log view");
                let message =
                    SharedString::from(i18n::tr!("Failed to start: {error}", error = error));
                this.update(cx, |this, cx| {
                    this.remove_pending_token(&key_for_pending, token);
                    this.cancelled_tokens.remove(&token);
                    if let Some(attach) = &attach {
                        this.clear_pending_debug(
                            &attach.pending_request_key,
                            attach.pending_request_token,
                        );
                    }
                    this.report_configuration_warning(message, cx);
                })
                .log_err();
                return Some(Err(error));
            };

            let attached_running = this
                .update(cx, |this, cx| {
                    this.attach_instance(
                        instance_id,
                        replaces_existing,
                        label.clone(),
                        source,
                        spawn_for_instance,
                        run_type,
                        terminal.clone(),
                        log_view,
                        token,
                        key_for_pending,
                        cx,
                    )
                })
                .unwrap_or(false);

            let exit_task =
                terminal.read_with(cx, |terminal, cx| terminal.wait_for_completed_task(cx));
            let mut attach_outcome = None;
            let mut attach_failure_target: Option<AttachTarget> = None;
            let mut pending_finish_cleanup: Option<(SharedString, u64)> = None;
            if let Some(AttachDebugSession {
                scenario,
                task_context,
                worktree_id,
                target,
                pending_request_key,
                pending_request_token,
            }) = attach
            {
                // Only a live instance that was not cancelled while starting
                // can be attached to; failures were already surfaced as a
                // warning and must not open a debug session.
                if attached_running {
                    let readiness = wait_for_attach_readiness(
                        this.clone(),
                        cx,
                        instance_id,
                        token,
                        target.clone(),
                        Some(&exit_task),
                    )
                    .await;
                    attach_outcome = Some(readiness);
                    attach_failure_target = Some(target.clone());
                    match readiness {
                        AttachReadiness::Ready => {
                            let current = this
                                .update(cx, |this, _| {
                                    this.is_debug_request_current(
                                        &pending_request_key,
                                        pending_request_token,
                                    )
                                })
                                .unwrap_or(false);
                            let started = current
                                && workspace_handle
                                    .update_in(cx, |workspace, window, cx| {
                                        workspace.start_debug_session(
                                            scenario,
                                            task_context,
                                            None,
                                            worktree_id,
                                            window,
                                            cx,
                                        );
                                    })
                                    .is_ok();
                            this.update(cx, |this, _| {
                                if started {
                                    this.note_debug_session_start();
                                }
                                this.clear_pending_debug(
                                    &pending_request_key,
                                    pending_request_token,
                                );
                            })
                            .log_err();
                        }
                        AttachReadiness::TimedOut => {
                            this.update(cx, |this, cx| {
                                if this.is_debug_request_current(
                                    &pending_request_key,
                                    pending_request_token,
                                ) {
                                    this.fail_attach_instance(instance_id, token, &target, cx);
                                }
                                this.clear_pending_debug(
                                    &pending_request_key,
                                    pending_request_token,
                                );
                            })
                            .log_err();
                        }
                        AttachReadiness::Cancelled => {
                            this.update(cx, |this, _| {
                                this.clear_pending_debug(
                                    &pending_request_key,
                                    pending_request_token,
                                );
                            })
                            .log_err();
                        }
                        AttachReadiness::ProcessExited => {
                            pending_finish_cleanup =
                                Some((pending_request_key.clone(), pending_request_token));
                        }
                    }
                } else {
                    this.update(cx, |this, _| {
                        this.clear_pending_debug(&pending_request_key, pending_request_token);
                    })
                    .log_err();
                }
            }

            let status = exit_task.await;
            this.update(cx, |this, cx| {
                this.finish_instance(instance_id, token, status, cx);
                if let Some((key, request_token)) = pending_finish_cleanup
                    && this.is_debug_request_current(&key, request_token)
                {
                    if attach_outcome == Some(AttachReadiness::ProcessExited) {
                        if let Some(target) = attach_failure_target.as_ref() {
                            this.report_configuration_warning(attach_retry_warning(target), cx);
                        }
                    }
                    this.clear_pending_debug(&key, request_token);
                }
            })
            .log_err();
            status.map(Ok)
        })
    }

    fn attach_instance(
        &mut self,
        id: u64,
        replace_existing: bool,
        label: SharedString,
        source: InstanceSource,
        spawn: SpawnInTerminal,
        run_type: Option<RunType>,
        terminal: Entity<Terminal>,
        log_view: Entity<RunLogView>,
        token: u64,
        pending_key: SharedString,
        cx: &mut Context<Self>,
    ) -> bool {
        let was_cancelled = self.complete_pending_start(&pending_key, token);
        // Tokens are monotonically increasing. A non-concurrent retry may reuse
        // the same tab id/slot while an older, cancelled start is still creating
        // its terminal. If the newer start already attached, this older terminal
        // must be discarded: overwriting the slot with the stale token would
        // orphan the live process and prevent its debug session from starting.
        let stale_replacement = replace_existing
            && self
                .instances
                .iter()
                .any(|existing| existing.source == source && existing.token > token);
        if stale_replacement {
            terminal.update(cx, |terminal, _| terminal.kill_active_task());
            return false;
        }
        let instance = RunInstance {
            id,
            source,
            label,
            status: InstanceStatus::Running,
            exit_code: None,
            terminal,
            log_view,
            spawn,
            run_type,
            started_at: Instant::now(),
            token,
            attach_failed: false,
        };
        let existing_index = self.instances.iter().position(|existing| {
            existing.id == id || (replace_existing && existing.source == instance.source)
        });
        if let Some(index) = existing_index {
            self.instances[index] = instance;
        } else {
            self.instances.push(instance);
        }
        self.selected_instance = Some(id);
        if was_cancelled {
            if let Some(instance) = self.instances.iter_mut().find(|instance| instance.id == id) {
                instance
                    .terminal
                    .update(cx, |terminal, _| terminal.kill_active_task());
                instance.status = InstanceStatus::Stopped;
            }
        }
        cx.emit(RunServiceEvent::InstancesChanged);
        cx.notify();
        !was_cancelled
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
        if instance.attach_failed {
            if instance.exit_code.is_none() {
                instance.exit_code = status.and_then(|status| status.code());
            }
            instance.status = InstanceStatus::Failed;
            cx.emit(RunServiceEvent::InstancesChanged);
            cx.notify();
            return;
        }
        if instance.status == InstanceStatus::Stopped {
            // A stopped process still reports how it ended; keep the code but
            // never flip the state back to running/succeeded.
            if record_stopped_exit_code(&mut instance.exit_code, status) {
                cx.emit(RunServiceEvent::InstancesChanged);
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

    fn has_pending(&self, key: &SharedString) -> bool {
        self.pending
            .get(key)
            .is_some_and(|tokens| !tokens.is_empty())
    }

    fn remove_pending_token(&mut self, key: &SharedString, token: u64) {
        if let Some(tokens) = self.pending.get_mut(key) {
            tokens.retain(|pending_token| *pending_token != token);
            if tokens.is_empty() {
                self.pending.remove(key);
            }
        }
    }

    /// Called when a pending start attaches its terminal. Only this start's
    /// token is removed; sibling starts of the same source stay pending, and
    /// only this token's cancellation state is consumed.
    fn complete_pending_start(&mut self, key: &SharedString, token: u64) -> bool {
        self.remove_pending_token(key, token);
        self.cancelled_tokens.remove(&token)
    }

    fn cancel_pending_for_source(&mut self, key: &SharedString) {
        self.run_debounce.remove(key);
        // Invalidate an in-flight debug request for this source as well: its
        // async task checks this token after every await and before starting a
        // session, and a new Debug click may immediately claim a fresh token.
        self.pending_debug_requests.remove(key);
        if let Some(tokens) = self.pending.remove(key) {
            for token in tokens {
                self.cancelled_tokens.insert(token);
            }
        }
    }

    /// Marks an instance failed when an attach that *owns* this freshly started
    /// instance cannot reach its debug port in time. Instances that were already
    /// running before the attach request are never passed here: timing out an
    /// attach to them must not kill a healthy process.
    fn fail_attach_instance(
        &mut self,
        id: u64,
        token: u64,
        target: &AttachTarget,
        cx: &mut Context<Self>,
    ) {
        let mut failed = false;
        if let Some(instance) = self
            .instances
            .iter_mut()
            .find(|instance| instance.id == id && instance.token == token)
            && instance.status.is_running()
        {
            instance
                .terminal
                .update(cx, |terminal, _| terminal.kill_active_task());
            instance.attach_failed = true;
            instance.status = InstanceStatus::Failed;
            instance.exit_code = None;
            failed = true;
        }
        if failed {
            cx.emit(RunServiceEvent::InstancesChanged);
            self.report_configuration_warning(attach_retry_warning(target), cx);
        }
    }

    fn note_debug_session_start(&mut self) {
        #[cfg(test)]
        self.debug_session_start_times.push(Instant::now());
    }

    fn clear_pending_debug(&mut self, key: &SharedString, token: u64) {
        if self.pending_debug_requests.get(key) == Some(&token) {
            self.pending_debug_requests.remove(key);
        }
    }

    fn is_debug_request_current(&self, key: &SharedString, token: u64) -> bool {
        self.pending_debug_requests.get(key) == Some(&token)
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
        self.recent_configurations = state.recent.into_iter().map(SharedString::from).collect();
    }

    fn save_state(&mut self, cx: &mut Context<Self>) {
        let Some(key) = self.state_key(cx) else {
            return;
        };
        let state = RunUiState {
            selected: self
                .selected_configuration
                .as_ref()
                .map(|label| label.to_string()),
            recent: self
                .recent_configurations
                .iter()
                .map(|label| label.to_string())
                .collect(),
        };
        let Ok(json) = serde_json::to_string(&state) else {
            return;
        };
        self.pending_state_write = Some((key, json));
        self.flush_state_writes(cx);
    }

    /// Serializes key-value writes so two rapid selection changes cannot land
    /// out of order. Only the newest snapshot waits in `pending_state_write`.
    fn flush_state_writes(&mut self, cx: &mut Context<Self>) {
        if self.state_write_in_progress || self.pending_state_write.is_none() {
            return;
        }
        self.state_write_in_progress = true;
        let kvp = db::kvp::KeyValueStore::global(cx);
        cx.spawn(async move |this, cx| {
            loop {
                let next = this
                    .update(cx, |this, _| this.pending_state_write.take())
                    .log_err()
                    .flatten();
                let Some((key, json)) = next else {
                    break;
                };
                kvp.write_kvp(key, json).await.log_err();
            }
            this.update(cx, |this, cx| {
                this.state_write_in_progress = false;
                this.flush_state_writes(cx);
            })
            .log_err();
        })
        .detach();
    }
}

pub(crate) fn is_not_found_error(error: &anyhow::Error) -> bool {
    error.chain().any(|cause| {
        cause
            .downcast_ref::<std::io::Error>()
            .is_some_and(|error| error.kind() == std::io::ErrorKind::NotFound)
    })
}

fn worktree_task_context(
    contexts: &TaskContexts,
    worktree_id: Option<WorktreeId>,
    root: &Path,
) -> TaskContext {
    if let Some(worktree_id) = worktree_id
        && let Some(context) = contexts.task_context_for_worktree_id(worktree_id)
    {
        return context.clone();
    }
    let mut task_variables = TaskVariables::default();
    task_variables.insert(
        VariableName::WorktreeRoot,
        root.to_string_lossy().into_owned(),
    );
    TaskContext {
        cwd: Some(root.to_path_buf()),
        task_variables,
        project_env: Default::default(),
    }
}

fn configuration_debug_context(
    contexts: &TaskContexts,
    worktree_id: Option<WorktreeId>,
    root: &Path,
) -> SharedTaskContext {
    SharedTaskContext::from(worktree_task_context(contexts, worktree_id, root))
}

fn resolve_configuration_task(
    contexts: &TaskContexts,
    kind: &TaskSourceKind,
    template: &TaskTemplate,
    worktree_id: Option<WorktreeId>,
    root: &Path,
) -> Option<ResolvedTask> {
    if let Some(worktree_id) = worktree_id {
        if let Some(resolved) = contexts.resolve_task_for_worktree(kind, template, worktree_id) {
            return Some(resolved);
        }
        if contexts.task_context_for_worktree_id(worktree_id).is_some() {
            return None;
        }
    }
    let context = worktree_task_context(contexts, None, root);
    template.resolve_task(&kind.to_id_base(), &context)
}

fn record_stopped_exit_code(exit_code: &mut Option<i32>, status: Option<ExitStatus>) -> bool {
    if exit_code.is_some() {
        return false;
    }
    let Some(code) = status.and_then(|status| status.code()) else {
        return false;
    };
    *exit_code = Some(code);
    true
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PendingAttachWait {
    Pending,
    Running(u64, u64),
    StartFinished,
    Aborted,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum InstanceWaitState {
    Running,
    Stopped,
    Gone,
}

fn attach_target(scenario: &DebugScenario) -> AttachTarget {
    let Some(port_value) = scenario.config.get("port") else {
        return AttachTarget::NoPort;
    };
    if port_value.is_null() {
        return AttachTarget::NoPort;
    }
    let port = match port_value {
        serde_json::Value::Number(number) => number.as_u64(),
        serde_json::Value::String(text) => text.trim().parse::<u64>().ok(),
        _ => None,
    };
    let Some(port) = port
        .and_then(|port| u16::try_from(port).ok())
        .filter(|port| *port != 0)
    else {
        return AttachTarget::Invalid(format!(
            "invalid debug attach port {port_value}; retry Debug"
        ));
    };
    let host = match scenario
        .config
        .get("hostName")
        .or_else(|| scenario.config.get("hostname"))
        .or_else(|| scenario.config.get("host"))
    {
        None | Some(serde_json::Value::Null) => "127.0.0.1".to_string(),
        Some(serde_json::Value::String(text)) if !text.trim().is_empty() => text.trim().to_string(),
        Some(other) => {
            return AttachTarget::Invalid(format!(
                "invalid debug attach host {other}; retry Debug"
            ));
        }
    };
    AttachTarget::Port(AttachEndpoint { host, port })
}

fn attach_endpoint_addr(endpoint: &AttachEndpoint) -> Option<SocketAddr> {
    let host = endpoint.host.as_str();
    if host.eq_ignore_ascii_case("localhost") {
        return Some(SocketAddr::new(
            IpAddr::V4(Ipv4Addr::LOCALHOST),
            endpoint.port,
        ));
    }
    if let Ok(ip) = host.parse::<IpAddr>() {
        return Some(SocketAddr::new(ip, endpoint.port));
    }
    (host, endpoint.port).to_socket_addrs().ok()?.next()
}

fn attach_retry_warning(target: &AttachTarget) -> SharedString {
    let detail = match target {
        AttachTarget::Port(endpoint) => format!(
            "debug port {}:{} was not ready in time; retry Debug",
            endpoint.host, endpoint.port
        ),
        AttachTarget::Invalid(detail) => detail.clone(),
        AttachTarget::NoPort => "debug target was not ready in time; retry Debug".to_string(),
    };
    SharedString::from(i18n::tr!("Failed to start: {error}", error = detail))
}

/// Waits until the debuggee's debug port accepts connections, or (when the
/// attach scenario has no port) until the process has stayed alive for a short
/// bounded settle delay. A dead or cancelled process aborts immediately.
/// Hostname resolution and TCP probing run on the background executor so a
/// slow DNS lookup or connect never blocks the foreground.
async fn wait_for_attach_readiness(
    this: WeakEntity<RunService>,
    cx: &mut AsyncWindowContext,
    instance_id: u64,
    token: u64,
    target: AttachTarget,
    exit_task: Option<&Task<Option<ExitStatus>>>,
) -> AttachReadiness {
    let (ready_timeout, fallback_delay) = this
        .update(cx, |service, _| {
            (
                service.attach_ready_timeout,
                service.attach_fallback_settle_delay,
            )
        })
        .unwrap_or((ATTACH_READY_TIMEOUT, ATTACH_FALLBACK_SETTLE_DELAY));
    let deadline = Instant::now()
        + match &target {
            AttachTarget::Port(_) => ready_timeout,
            AttachTarget::NoPort => fallback_delay,
            AttachTarget::Invalid(_) => return AttachReadiness::TimedOut,
        };
    let executor = cx.background_executor().clone();
    let mut resolved_address: Option<SocketAddr> = None;
    loop {
        let state = this
            .update(cx, |service, _| {
                match service
                    .instances
                    .iter()
                    .find(|instance| instance.id == instance_id && instance.token == token)
                {
                    Some(instance) if instance.status.is_running() => InstanceWaitState::Running,
                    Some(instance) if instance.status == InstanceStatus::Stopped => {
                        InstanceWaitState::Stopped
                    }
                    _ => InstanceWaitState::Gone,
                }
            })
            .unwrap_or(InstanceWaitState::Gone);
        match state {
            InstanceWaitState::Running => {}
            InstanceWaitState::Stopped => return AttachReadiness::Cancelled,
            InstanceWaitState::Gone => return AttachReadiness::ProcessExited,
        }
        if exit_task.is_some_and(|task| task.is_ready()) {
            return AttachReadiness::ProcessExited;
        }
        match &target {
            AttachTarget::Port(endpoint) => {
                if resolved_address.is_none() {
                    let endpoint = endpoint.clone();
                    resolved_address = executor
                        .spawn(async move { attach_endpoint_addr(&endpoint) })
                        .await;
                }
                if let Some(address) = resolved_address {
                    let connected = executor
                        .spawn(async move {
                            TcpStream::connect_timeout(&address, Duration::from_millis(100)).is_ok()
                        })
                        .await;
                    if connected {
                        let state = this
                            .update(cx, |service, _| {
                                match service.instances.iter().find(|instance| {
                                    instance.id == instance_id && instance.token == token
                                }) {
                                    Some(instance) if instance.status.is_running() => {
                                        InstanceWaitState::Running
                                    }
                                    Some(instance)
                                        if instance.status == InstanceStatus::Stopped =>
                                    {
                                        InstanceWaitState::Stopped
                                    }
                                    _ => InstanceWaitState::Gone,
                                }
                            })
                            .unwrap_or(InstanceWaitState::Gone);
                        return match state {
                            InstanceWaitState::Running => AttachReadiness::Ready,
                            InstanceWaitState::Stopped => AttachReadiness::Cancelled,
                            InstanceWaitState::Gone => AttachReadiness::ProcessExited,
                        };
                    }
                }
                if Instant::now() >= deadline {
                    return AttachReadiness::TimedOut;
                }
            }
            AttachTarget::NoPort => {
                if Instant::now() >= deadline {
                    return AttachReadiness::Ready;
                }
            }
            AttachTarget::Invalid(_) => return AttachReadiness::TimedOut,
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        executor
            .timer(ATTACH_READY_POLL_INTERVAL.min(remaining.max(Duration::from_millis(1))))
            .await;
    }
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
        self.0.update(cx, |service, cx| {
            service.spawn_task(task, label, window, cx)
        })
    }
}

#[cfg(test)]
mod tests {
    use std::net::TcpListener;
    use std::sync::Mutex;
    use std::time::Duration;

    use gpui::{TestAppContext, VisualTestContext};
    use project::{FakeFs, task_store::TaskStore};
    use serde_json::json;
    use util::path;
    use workspace::{AppState, MultiWorkspace};

    use super::*;

    fn init_test(cx: &mut TestAppContext) {
        cx.update(|cx| {
            let _state = AppState::test(cx);
            crate::init(cx);
            tasks_ui::init(cx);
            editor::init(cx);
            TaskStore::init(None);
        });
    }

    async fn open_test_service<'a>(
        cx: &'a mut TestAppContext,
        fs: Arc<FakeFs>,
        roots: Vec<&std::path::Path>,
    ) -> (
        Entity<MultiWorkspace>,
        Entity<Workspace>,
        Entity<RunService>,
        &'a mut VisualTestContext,
    ) {
        let project = Project::test(fs, roots, cx).await;
        let (multi_workspace, cx) =
            cx.add_window_view(|window, cx| MultiWorkspace::test_new(project, window, cx));
        let workspace =
            multi_workspace.read_with(cx, |multi_workspace, _| multi_workspace.workspace().clone());
        let service = workspace
            .read_with(cx, |workspace, cx| crate::service_for(workspace, cx))
            .expect("run service is registered");
        (multi_workspace, workspace, service, cx)
    }

    async fn wait_until(
        cx: &mut VisualTestContext,
        mut condition: impl FnMut(&mut VisualTestContext) -> bool,
    ) {
        for _ in 0..600 {
            cx.run_until_parked();
            if condition(cx) {
                return;
            }
            cx.background_executor
                .timer(Duration::from_millis(20))
                .await;
        }
        panic!("condition was not met before the test timeout");
    }

    fn temp_worktree_root(label: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("run-ui-{label}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).expect("temporary worktree root should be creatable");
        root
    }

    #[cfg(windows)]
    fn long_running_command() -> &'static str {
        "Start-Sleep -Seconds 10"
    }

    #[cfg(not(windows))]
    fn long_running_command() -> &'static str {
        "sleep 10"
    }

    fn free_local_port() -> u16 {
        let listener = TcpListener::bind(("127.0.0.1", 0))
            .expect("an ephemeral local port should be available");
        listener.local_addr().expect("local address").port()
    }

    fn spawn_delayed_listener(
        port: u16,
        delay: Duration,
    ) -> (
        std::thread::JoinHandle<()>,
        Arc<Mutex<Option<Instant>>>,
        Arc<Mutex<Option<TcpListener>>>,
    ) {
        let bound_at = Arc::new(Mutex::new(None));
        let listener_slot = Arc::new(Mutex::new(None));
        let bound_at_thread = bound_at.clone();
        let slot_thread = listener_slot.clone();
        let handle = std::thread::spawn(move || {
            std::thread::sleep(delay);
            let retry_deadline = Instant::now() + Duration::from_secs(1);
            loop {
                match TcpListener::bind(("127.0.0.1", port)) {
                    Ok(listener) => {
                        *bound_at_thread.lock().expect("bound_at lock") = Some(Instant::now());
                        *slot_thread.lock().expect("listener lock") = Some(listener);
                        return;
                    }
                    Err(error) if Instant::now() < retry_deadline => {
                        drop(error);
                        std::thread::sleep(Duration::from_millis(10));
                    }
                    Err(error) => panic!("failed to bind delayed debug port {port}: {error}"),
                }
            }
        });
        (handle, bound_at, listener_slot)
    }

    async fn create_detached_terminal_and_log(
        cx: &mut VisualTestContext,
        workspace: &Entity<Workspace>,
        spawn: SpawnInTerminal,
    ) -> (Entity<Terminal>, Entity<RunLogView>) {
        let project = workspace.read_with(cx, |workspace, _| workspace.project().clone());
        let is_windows = project.read_with(cx, |project, cx| project.path_style(cx).is_windows());
        let prepared = prepare_task_for_spawn(&spawn, &spawn.shell, is_windows);
        let terminal = project
            .update(cx, |project, cx| project.create_terminal_task(prepared, cx))
            .await
            .expect("detached terminal task should start");
        let log_view = workspace.update_in(cx, |_workspace, window, cx| {
            cx.new(|cx| RunLogView::new(terminal.clone(), true, window, cx))
        });
        (terminal, log_view)
    }

    #[test]
    fn attach_target_reads_host_and_port_from_debug_scenario() {
        let scenario = |config: serde_json::Value| DebugScenario {
            adapter: "Java".into(),
            label: "attach".into(),
            build: None,
            config,
            tcp_connection: None,
        };
        assert_eq!(
            attach_target(&scenario(json!({
                "request": "attach",
                "hostName": "localhost",
                "port": 5005
            }))),
            AttachTarget::Port(AttachEndpoint {
                host: "localhost".to_string(),
                port: 5005
            })
        );
        assert_eq!(
            attach_target(&scenario(json!({
                "request": "attach",
                "port": "5006"
            }))),
            AttachTarget::Port(AttachEndpoint {
                host: "127.0.0.1".to_string(),
                port: 5006
            })
        );
        assert_eq!(
            attach_target(&scenario(json!({"request": "attach", "processId": 10}))),
            AttachTarget::NoPort
        );
        assert_eq!(
            attach_target(&scenario(json!({"request": "attach", "port": null}))),
            AttachTarget::NoPort
        );
        for invalid in [
            json!({"request": "attach", "port": 0}),
            json!({"request": "attach", "port": 70000}),
            json!({"request": "attach", "port": "not-a-port"}),
            json!({"request": "attach", "port": 5005, "hostName": 42}),
        ] {
            let target = attach_target(&scenario(invalid));
            assert!(
                matches!(target, AttachTarget::Invalid(_)),
                "expected invalid attach target, got {target:?}"
            );
            let warning = attach_retry_warning(&target).to_string();
            assert!(
                warning.to_lowercase().contains("retry"),
                "invalid target warning should suggest retry: {warning}"
            );
        }
        assert!(
            attach_retry_warning(&AttachTarget::Port(AttachEndpoint {
                host: "127.0.0.1".to_string(),
                port: 5005
            }))
            .to_string()
            .contains("127.0.0.1:5005")
        );
    }

    #[test]
    fn default_attach_timeout_covers_build_and_cold_start() {
        assert!(
            ATTACH_READY_TIMEOUT >= Duration::from_secs(60),
            "production attach readiness timeout must cover build_before_run and slow cold starts"
        );
        assert!(ATTACH_READY_POLL_INTERVAL <= Duration::from_millis(100));
    }

    #[test]
    fn not_found_is_distinguished_from_other_read_errors() {
        let not_found = anyhow::Error::new(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "missing run.json",
        ))
        .context("Failed to read file");
        let permission_denied = anyhow::Error::new(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "access denied",
        ))
        .context("Failed to read file");
        let other = anyhow::anyhow!("not a file");
        assert!(is_not_found_error(&not_found));
        assert!(!is_not_found_error(&permission_denied));
        assert!(!is_not_found_error(&other));
    }

    #[cfg(windows)]
    fn exit_status_with_code(code: i32) -> ExitStatus {
        std::process::Command::new("cmd.exe")
            .args(["/C", &format!("exit {code}")])
            .status()
            .expect("cmd should run")
    }

    #[cfg(not(windows))]
    fn exit_status_with_code(code: i32) -> ExitStatus {
        std::process::Command::new("sh")
            .args(["-c", &format!("exit {code}")])
            .status()
            .expect("sh should run")
    }

    #[test]
    fn stopped_instance_records_a_new_exit_code_only_once() {
        let mut exit_code = None;
        assert!(record_stopped_exit_code(
            &mut exit_code,
            Some(exit_status_with_code(7))
        ));
        assert_eq!(exit_code, Some(7));
        // A second exit report must not overwrite the recorded code or re-emit.
        assert!(!record_stopped_exit_code(
            &mut exit_code,
            Some(exit_status_with_code(9))
        ));
        assert_eq!(exit_code, Some(7));
        let mut stopped_without_status = None;
        assert!(!record_stopped_exit_code(&mut stopped_without_status, None));
        assert_eq!(stopped_without_status, None);
    }

    #[gpui::test]
    async fn pending_starts_are_tracked_per_token_and_stop_cancels_all_of_a_source(
        cx: &mut TestAppContext,
    ) {
        cx.executor().allow_parking();
        init_test(cx);
        let fs = FakeFs::new(cx.executor());
        let root = path!("/worktrees/service-pending");
        let run_json = serde_json::to_string(&json!([
            { "label": "backend", "command": "echo", "args": ["backend"] },
            { "label": "frontend", "command": "echo", "args": ["frontend"] }
        ]))
        .expect("run.json should serialize");
        fs.insert_tree(&root, json!({ ".zed": { "run.json": run_json } }))
            .await;
        let (_multi_workspace, _workspace, service, cx) =
            open_test_service(cx, fs.clone(), vec![root.as_ref()]).await;
        wait_until(cx, |cx| {
            service.read_with(cx, |service, _| service.configurations().len() == 2)
        })
        .await;

        let backend_key = InstanceSource::Configuration(SharedString::from("backend")).key();
        let frontend_key = InstanceSource::Configuration(SharedString::from("frontend")).key();
        service.update(cx, |service, cx| {
            service.pending.insert(backend_key.clone(), vec![101, 102]);
            service.pending.insert(frontend_key.clone(), vec![201]);

            // The first of two concurrent pending starts attaching must only
            // clear its own token; the sibling remains pending and stoppable.
            assert!(!service.complete_pending_start(&backend_key, 101));
            assert_eq!(service.pending.get(&backend_key).cloned(), Some(vec![102]));
            assert!(service.has_pending(&backend_key));
            assert!(!service.cancelled_tokens.contains(&101));
            assert!(service.has_pending(&frontend_key));

            // Stop cancels every pending token of the selected source, not just
            // the most recent one, and leaves other sources alone.
            service.select_configuration(SharedString::from("backend"), cx);
            service.stop_selected(cx);
            assert!(!service.has_pending(&backend_key));
            assert!(service.cancelled_tokens.contains(&102));
            assert!(service.has_pending(&frontend_key));
            assert!(!service.cancelled_tokens.contains(&201));

            // When the cancelled start later attaches, only its own token is
            // consumed as cancelled.
            assert!(service.complete_pending_start(&backend_key, 102));
            assert!(!service.cancelled_tokens.contains(&102));
            assert!(service.has_pending(&frontend_key));
            assert_eq!(service.pending_debug_requests.len(), 0);
        });
    }

    #[gpui::test]
    async fn reload_keeps_configurations_on_read_errors_and_prunes_recents(
        cx: &mut TestAppContext,
    ) {
        cx.executor().allow_parking();
        init_test(cx);
        let fs = FakeFs::new(cx.executor());
        let root = path!("/worktrees/service-reload");
        let run_json_path = Path::new(root).join(".zed").join("run.json");
        let initial = serde_json::to_string(&json!([
            { "label": "alpha", "command": "echo", "args": ["alpha"] },
            { "label": "beta", "command": "echo", "args": ["beta"] }
        ]))
        .expect("run.json should serialize");
        fs.insert_tree(&root, json!({ ".zed": { "run.json": initial } }))
            .await;
        let (_multi_workspace, _workspace, service, cx) =
            open_test_service(cx, fs.clone(), vec![root.as_ref()]).await;
        wait_until(cx, |cx| {
            service.read_with(cx, |service, _| service.configurations().len() == 2)
        })
        .await;
        service.update(cx, |service, cx| {
            service.select_configuration(SharedString::from("beta"), cx);
            service.note_recent(SharedString::from("beta"), cx);
        });

        // A non-NotFound read failure (here run.json became a directory) must
        // keep the last known list and selection and surface the path + reason.
        fs.remove_file(
            &run_json_path,
            project::RemoveOptions {
                recursive: false,
                ignore_if_not_exists: true,
            },
        )
        .await
        .expect("run.json should be removed");
        fs.create_dir(&run_json_path)
            .await
            .expect("run.json should be replaced with a directory");
        service.update(cx, |service, cx| service.reload(cx));
        wait_until(cx, |cx| {
            service.read_with(cx, |service, _| service.configurations_error().is_some())
        })
        .await;
        service.read_with(cx, |service, _| {
            assert_eq!(service.configurations().len(), 2);
            assert_eq!(
                service.selected_configuration().map(|label| label.as_ref()),
                Some("beta")
            );
            let error = service
                .configurations_error()
                .expect("read error should be displayed")
                .to_string();
            assert!(
                error.contains("run.json"),
                "error should name the file: {error}"
            );
        });

        // Only NotFound is treated as an empty configuration list.
        fs.remove_dir(
            &run_json_path,
            project::RemoveOptions {
                recursive: false,
                ignore_if_not_exists: true,
            },
        )
        .await
        .expect("directory at run.json should be removed");
        service.update(cx, |service, cx| service.reload(cx));
        wait_until(cx, |cx| {
            service.read_with(cx, |service, _| {
                service.configurations().is_empty() && service.configurations_error().is_none()
            })
        })
        .await;

        // Invalid JSON still reports an error and keeps the previously loaded
        // configurations instead of replacing them with an empty list.
        let invalid = "{ not json".to_string();
        fs.insert_file(&run_json_path, invalid.into_bytes()).await;
        service.update(cx, |service, cx| service.reload(cx));
        wait_until(cx, |cx| {
            service.read_with(cx, |service, _| service.configurations_error().is_some())
        })
        .await;
        let reduced = serde_json::to_string(&json!([
            { "label": "alpha", "command": "echo", "args": ["alpha"] }
        ]))
        .expect("run.json should serialize");
        fs.insert_file(&run_json_path, reduced.into_bytes()).await;
        service.update(cx, |service, cx| service.reload(cx));
        wait_until(cx, |cx| {
            service.read_with(cx, |service, _| {
                service.configurations().len() == 1 && service.configurations_error().is_none()
            })
        })
        .await;

        service.update(cx, |service, cx| {
            // Configurations that disappeared are removed from the recents and
            // selection is moved to a live configuration.
            assert_eq!(
                service.selected_configuration().map(|label| label.as_ref()),
                Some("alpha")
            );
            assert!(
                service
                    .recent_configurations()
                    .iter()
                    .all(|label| label.as_ref() != "beta"),
                "deleted configuration should be pruned from recents"
            );
            assert!(
                service
                    .recent_configurations
                    .iter()
                    .all(|label| label.as_ref() != "beta"),
                "stored recents should also be pruned"
            );

            // Selecting a missing configuration is rejected, and stale entries
            // are never offered even if they somehow remain in storage.
            service.select_configuration(SharedString::from("ghost"), cx);
            assert_eq!(
                service.selected_configuration().map(|label| label.as_ref()),
                Some("alpha")
            );
            service
                .recent_configurations
                .insert(0, SharedString::from("ghost"));
            assert!(
                service
                    .recent_configurations()
                    .iter()
                    .all(|label| label.as_ref() != "ghost")
            );

            // A slow reload from an older generation must not overwrite the
            // state produced by a newer reload.
            let current_generation = service.reload_generation;
            let stale_content = serde_json::to_string(&json!([
                { "label": "ghost", "command": "echo", "args": ["ghost"] }
            ]))
            .expect("run.json should serialize");
            service.apply_reload_result(
                current_generation.wrapping_sub(1),
                Ok(stale_content.clone()),
                Path::new("/stale/run.json"),
                cx,
            );
            assert_eq!(service.configurations().len(), 1);
            assert_eq!(
                service.configurations()[0].label().as_ref(),
                "alpha",
                "a stale reload must be ignored"
            );
            service.apply_reload_result(
                current_generation,
                Ok(stale_content),
                Path::new("/stale/run.json"),
                cx,
            );
            assert_eq!(
                service.configurations()[0].label().as_ref(),
                "ghost",
                "the current generation reload should still apply"
            );
        });
    }

    #[gpui::test]
    async fn rapid_selection_saves_are_serialized_to_the_latest_snapshot(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        init_test(cx);
        let fs = FakeFs::new(cx.executor());
        let root = path!("/worktrees/service-state");
        let run_json = serde_json::to_string(&json!([
            { "label": "alpha", "command": "echo", "args": ["alpha"] },
            { "label": "beta", "command": "echo", "args": ["beta"] }
        ]))
        .expect("run.json should serialize");
        fs.insert_tree(&root, json!({ ".zed": { "run.json": run_json } }))
            .await;
        let (_multi_workspace, _workspace, service, cx) =
            open_test_service(cx, fs.clone(), vec![root.as_ref()]).await;
        wait_until(cx, |cx| {
            service.read_with(cx, |service, _| service.configurations().len() == 2)
        })
        .await;
        let state_key = service
            .update(cx, |service, cx| service.state_key(cx))
            .expect("state key");
        service.update(cx, |service, cx| {
            service.select_configuration(SharedString::from("beta"), cx);
            service.select_configuration(SharedString::from("alpha"), cx);
            service.select_configuration(SharedString::from("beta"), cx);
            service.select_configuration(SharedString::from("alpha"), cx);
        });
        wait_until(cx, |cx| {
            cx.update(|_, cx| {
                db::kvp::KeyValueStore::global(cx)
                    .read_kvp(&state_key)
                    .ok()
                    .flatten()
                    .and_then(|json| serde_json::from_str::<RunUiState>(&json).ok())
                    .is_some_and(|state| state.selected.as_deref() == Some("alpha"))
            })
        })
        .await;
        // Give any stale write a chance to land late; the newest snapshot must
        // remain the final stored value.
        for _ in 0..5 {
            cx.run_until_parked();
            cx.background_executor
                .timer(Duration::from_millis(10))
                .await;
        }
        let json = cx
            .update(|_, cx| db::kvp::KeyValueStore::global(cx).read_kvp(&state_key))
            .expect("kvp read")
            .expect("state should be stored");
        let state: RunUiState = serde_json::from_str(&json).expect("valid state json");
        assert_eq!(state.selected.as_deref(), Some("alpha"));
    }

    #[gpui::test]
    async fn debug_attach_with_unresolvable_task_reports_error_without_starting(
        cx: &mut TestAppContext,
    ) {
        cx.executor().allow_parking();
        init_test(cx);
        let fs = FakeFs::new(cx.executor());
        let root = path!("/worktrees/service-debug-fail");
        let run_json = serde_json::to_string(&json!([{
            "label": "probe",
            "command": "echo",
            "args": ["$ZED_MISSING_VARIABLE_FOR_TEST"],
            "debug": "probe attach"
        }]))
        .expect("run.json should serialize");
        let debug_json = serde_json::to_string(&json!([{
            "adapter": "Java",
            "label": "probe attach",
            "request": "attach"
        }]))
        .expect("debug.json should serialize");
        fs.insert_tree(
            &root,
            json!({ ".zed": { "run.json": run_json, "debug.json": debug_json } }),
        )
        .await;
        let (_multi_workspace, _workspace, service, cx) =
            open_test_service(cx, fs.clone(), vec![root.as_ref()]).await;
        wait_until(cx, |cx| {
            service.read_with(cx, |service, _| service.configurations().len() == 1)
        })
        .await;
        service.update_in(cx, |service, window, cx| {
            service.debug_configuration(SharedString::from("probe"), window, cx)
        });
        wait_until(cx, |cx| {
            service.read_with(cx, |service, _| service.configurations_error().is_some())
        })
        .await;
        service.read_with(cx, |service, _| {
            assert!(
                service.instances().is_empty(),
                "an unresolvable attach must not start a run instance"
            );
            assert!(
                service.configurations_error().is_some(),
                "the resolution failure must be reported to the user"
            );
            assert!(service.pending_debug_requests.is_empty());
            assert!(service.pending.is_empty());
        });
    }

    #[gpui::test]
    async fn debug_attach_double_click_starts_only_one_instance(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        init_test(cx);
        let fs = FakeFs::new(cx.executor());
        let root = path!("/worktrees/service-debug-dedupe");
        let run_json = serde_json::to_string(&json!([{
            "label": "probe",
            "command": long_running_command(),
            "cwd": std::env::temp_dir().to_string_lossy(),
            "debug": "probe attach",
            "allow_concurrent_runs": true
        }]))
        .expect("run.json should serialize");
        let debug_json = serde_json::to_string(&json!([{
            "adapter": "Java",
            "label": "probe attach",
            "request": "attach"
        }]))
        .expect("debug.json should serialize");
        fs.insert_tree(
            &root,
            json!({ ".zed": { "run.json": run_json, "debug.json": debug_json } }),
        )
        .await;
        let (_multi_workspace, _workspace, service, cx) =
            open_test_service(cx, fs.clone(), vec![root.as_ref()]).await;
        wait_until(cx, |cx| {
            service.read_with(cx, |service, _| service.configurations().len() == 1)
        })
        .await;
        // Two clicks without pumping in between: the second request must merge
        // into the in-flight one even though this configuration allows
        // concurrent runs.
        service.update_in(cx, |service, window, cx| {
            service.debug_configuration(SharedString::from("probe"), window, cx);
            service.debug_configuration(SharedString::from("probe"), window, cx);
        });
        wait_until(cx, |cx| {
            service.read_with(cx, |service, _| {
                service.debug_session_start_times.len() == 1
                    && service.pending_debug_requests.is_empty()
            })
        })
        .await;
        service.read_with(cx, |service, _| {
            assert_eq!(
                service.instances().len(),
                1,
                "double-clicking an attach configuration should only start once"
            );
            assert!(service.pending_debug_requests.is_empty());
            assert!(service.pending.is_empty());
        });
        service.update(cx, |service, cx| service.stop_selected(cx));
        for _ in 0..10 {
            cx.run_until_parked();
            cx.background_executor
                .timer(Duration::from_millis(10))
                .await;
        }
    }

    #[gpui::test]
    async fn configuration_commands_and_debug_context_use_the_owning_worktree_in_a_multi_root_workspace(
        cx: &mut TestAppContext,
    ) {
        cx.executor().allow_parking();
        init_test(cx);
        let fs = FakeFs::new(cx.executor());
        // The terminal runner really spawns a shell in the resolved cwd, so
        // the fake-fs worktree roots must correspond to existing directories.
        let base_dir = std::env::temp_dir().join(format!(
            "run-ui-multiroot-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&base_dir);
        let alpha_root = base_dir.join("alpha");
        let beta_root = base_dir.join("beta");
        std::fs::create_dir_all(alpha_root.join("ext-platform-web"))
            .expect("alpha cwd should be creatable");
        std::fs::create_dir_all(&beta_root).expect("beta cwd should be creatable");
        let run_json = serde_json::to_string(&json!([
            {
                "label": "probe",
                "command": "zed-run-config-probe",
                "args": ["--root", "$ZED_WORKTREE_ROOT"],
                "debug": "probe launch"
            },
            {
                "label": "web",
                "type": "npm",
                "script": "dev",
                "package_json": "ext-platform-web/package.json"
            }
        ]))
        .expect("run.json should serialize");
        let debug_json = serde_json::to_string(&json!([{
            "adapter": "Java",
            "label": "probe launch",
            "request": "launch"
        }]))
        .expect("debug.json should serialize");
        fs.insert_tree(
            &alpha_root,
            json!({ ".zed": { "run.json": run_json, "debug.json": debug_json } }),
        )
        .await;
        fs.insert_tree(&beta_root, json!({ "note.txt": "from beta" }))
            .await;
        let (_multi_workspace, workspace, service, cx) = open_test_service(
            cx,
            fs.clone(),
            vec![alpha_root.as_path(), beta_root.as_path()],
        )
        .await;
        wait_until(cx, |cx| {
            service.read_with(cx, |service, _| service.configurations().len() == 2)
        })
        .await;
        let worktrees: Vec<(WorktreeId, PathBuf)> = workspace.read_with(cx, |workspace, cx| {
            workspace
                .project()
                .read(cx)
                .worktrees(cx)
                .map(|worktree| {
                    let worktree = worktree.read(cx);
                    (worktree.id(), worktree.abs_path().to_path_buf())
                })
                .collect()
        });
        let (alpha_id, alpha_path) = worktrees
            .iter()
            .find(|(_, path)| path.file_name().is_some_and(|name| name == "alpha"))
            .cloned()
            .expect("alpha worktree should exist");
        let beta_id = worktrees
            .iter()
            .find(|(_, path)| path.file_name().is_some_and(|name| name == "beta"))
            .map(|(id, _)| *id)
            .expect("beta worktree should exist");
        assert_eq!(
            service.read_with(cx, |service, _| service.config_worktree_id),
            Some(alpha_id),
            "run configurations belong to the worktree that owns .zed/run.json"
        );

        // Make the beta worktree the active editor context.
        let opened = workspace
            .update_in(cx, |workspace, window, cx| {
                workspace.open_path(
                    (beta_id, util::rel_path::rel_path("note.txt")),
                    None,
                    true,
                    window,
                    cx,
                )
            })
            .await;
        assert!(opened.is_ok(), "beta file should open: {:?}", opened.err());
        cx.run_until_parked();
        let contexts = workspace
            .update_in(cx, |workspace, window, cx| {
                tasks_ui::task_contexts(workspace, window, cx)
            })
            .await;
        assert_eq!(
            contexts.worktree(),
            Some(beta_id),
            "beta editor should be the active context for this test"
        );
        let active_root = contexts
            .active_context()
            .and_then(|context| context.task_variables.get(&VariableName::WorktreeRoot))
            .map(str::to_string);
        assert_eq!(
            active_root.as_deref(),
            Some(beta_root.to_string_lossy().as_ref()),
            "active editor context should point at beta"
        );

        // Running the alpha configuration must use alpha's root for the default
        // cwd and for $ZED_WORKTREE_ROOT, not the active beta editor's context.
        service.update_in(cx, |service, window, cx| {
            service.run_configuration(SharedString::from("probe"), window, cx)
        });
        wait_until(cx, |cx| {
            service.read_with(cx, |service, _| {
                service
                    .instances()
                    .iter()
                    .any(|instance| instance.label.as_ref() == "probe")
            })
        })
        .await;
        service.read_with(cx, |service, _| {
            let instance = service
                .instances()
                .iter()
                .find(|instance| instance.label.as_ref() == "probe")
                .expect("probe instance should exist");
            assert_eq!(instance.spawn.cwd.as_deref(), Some(alpha_path.as_path()));
            let command = instance.spawn.command.as_deref().unwrap_or_default();
            assert!(
                command.contains(alpha_path.to_string_lossy().as_ref()),
                "command should substitute alpha's root, got {command:?}"
            );
            assert!(
                !command.contains(beta_root.to_string_lossy().as_ref()),
                "command must not use the active beta root, got {command:?}"
            );
        });

        service.update_in(cx, |service, window, cx| {
            service.run_configuration(SharedString::from("web"), window, cx)
        });
        wait_until(cx, |cx| {
            service.read_with(cx, |service, _| {
                service
                    .instances()
                    .iter()
                    .any(|instance| instance.label.as_ref() == "web")
            })
        })
        .await;
        service.read_with(cx, |service, _| {
            let web = service
                .instances()
                .iter()
                .find(|instance| instance.label.as_ref() == "web")
                .expect("npm instance should exist");
            assert_eq!(
                web.spawn.cwd.as_deref(),
                Some(alpha_path.join("ext-platform-web").as_path()),
                "npm cwd should resolve $ZED_WORKTREE_ROOT to alpha, not beta"
            );
        });

        // Debug targets use the same bound worktree context as run commands.
        let debug_context = configuration_debug_context(&contexts, Some(alpha_id), &alpha_path);
        assert_eq!(debug_context.cwd.as_deref(), Some(alpha_path.as_path()));
        assert_eq!(
            debug_context
                .task_variables
                .get(&VariableName::WorktreeRoot),
            Some(alpha_path.to_string_lossy().as_ref())
        );
        let kind = TaskSourceKind::AbsPath {
            id_base: Cow::Borrowed(RUN_CONFIG_FILE),
            abs_path: alpha_path.join(".zed").join("run.json"),
        };
        let template = service.read_with(cx, |service, _| {
            service.configurations()[0].template().clone()
        });
        let resolved =
            resolve_configuration_task(&contexts, &kind, &template, Some(alpha_id), &alpha_path)
                .expect("configuration should resolve in alpha");
        assert_eq!(resolved.resolved.cwd.as_deref(), Some(alpha_path.as_path()));
        assert!(
            resolved
                .resolved
                .command
                .as_deref()
                .is_some_and(|command| command.contains(alpha_path.to_string_lossy().as_ref())),
            "debug attach resolves the same spawn as run, pointing at alpha"
        );
        let _ = std::fs::remove_dir_all(&base_dir);
    }

    #[gpui::test]
    async fn debounce_coalesces_rapid_runs_for_one_configuration(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        init_test(cx);
        let fs = FakeFs::new(cx.executor());
        let root = path!("/worktrees/service-debounce");
        let run_json = serde_json::to_string(&json!([
            {
                "label": "probe",
                "command": "zed-run-config-probe",
                "args": ["--version"],
                "cwd": std::env::temp_dir().to_string_lossy(),
                "allow_concurrent_runs": true
            },
            {
                "label": "other",
                "command": "zed-run-config-probe",
                "args": ["--other"],
                "cwd": std::env::temp_dir().to_string_lossy(),
                "allow_concurrent_runs": true
            }
        ]))
        .expect("run.json should serialize");
        fs.insert_tree(&root, json!({ ".zed": { "run.json": run_json } }))
            .await;
        let (_multi_workspace, _workspace, service, cx) =
            open_test_service(cx, fs.clone(), vec![root.as_ref()]).await;
        wait_until(cx, |cx| {
            service.read_with(cx, |service, _| service.configurations().len() == 2)
        })
        .await;

        // Two Run triggers for the same configuration inside 300 ms, even with
        // allow_concurrent_runs enabled, must start only one instance.
        service.update_in(cx, |service, window, cx| {
            service.run_configuration(SharedString::from("probe"), window, cx);
            service.run_configuration(SharedString::from("probe"), window, cx);
        });
        service.read_with(cx, |service, _| {
            assert!(service.instances().is_empty());
            assert_eq!(service.run_debounce.len(), 1);
        });
        wait_until(cx, |cx| {
            service.read_with(cx, |service, _| {
                service
                    .instances()
                    .iter()
                    .any(|instance| instance.label.as_ref() == "probe")
            })
        })
        .await;
        for _ in 0..30 {
            cx.run_until_parked();
            cx.background_executor
                .timer(Duration::from_millis(20))
                .await;
        }
        service.read_with(cx, |service, _| {
            let probe_count = service
                .instances()
                .iter()
                .filter(|instance| instance.label.as_ref() == "probe")
                .count();
            assert_eq!(
                probe_count, 1,
                "rapid triggers for one configuration should coalesce into one run"
            );
            assert!(service.run_debounce.is_empty());
            assert!(service.pending.is_empty());
        });

        // Stop cancels a run that is still inside its debounce window.
        service.update_in(cx, |service, window, cx| {
            service.run_configuration(SharedString::from("other"), window, cx);
            service.stop_selected(cx);
        });
        for _ in 0..30 {
            cx.run_until_parked();
            cx.background_executor
                .timer(Duration::from_millis(20))
                .await;
        }
        service.read_with(cx, |service, _| {
            assert!(
                service
                    .instances()
                    .iter()
                    .all(|instance| instance.label.as_ref() != "other"),
                "Stop should cancel a debounced run before it starts"
            );
            assert!(service.run_debounce.is_empty());
        });

        // A different configuration keeps its own debounce key and still runs.
        service.update_in(cx, |service, window, cx| {
            service.run_configuration(SharedString::from("other"), window, cx);
        });
        wait_until(cx, |cx| {
            service.read_with(cx, |service, _| {
                service
                    .instances()
                    .iter()
                    .any(|instance| instance.label.as_ref() == "other")
            })
        })
        .await;
        service.read_with(cx, |service, _| {
            assert_eq!(
                service
                    .instances()
                    .iter()
                    .filter(|instance| instance.label.as_ref() == "probe")
                    .count(),
                1
            );
            assert_eq!(
                service
                    .instances()
                    .iter()
                    .filter(|instance| instance.label.as_ref() == "other")
                    .count(),
                1
            );
        });
    }

    #[gpui::test]
    async fn attach_waits_for_delayed_debug_port_before_starting_session(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        init_test(cx);
        let fs = FakeFs::new(cx.executor());
        let root = temp_worktree_root("attach-delayed-port");
        let port = free_local_port();
        let run_json = serde_json::to_string(&json!([{
            "label": "probe",
            "command": long_running_command(),
            "debug": "probe attach"
        }]))
        .expect("run.json should serialize");
        let debug_json = serde_json::to_string(&json!([{
            "adapter": "Java",
            "label": "probe attach",
            "request": "attach",
            "hostName": "127.0.0.1",
            "port": port
        }]))
        .expect("debug.json should serialize");
        fs.insert_tree(
            &root,
            json!({ ".zed": { "run.json": run_json, "debug.json": debug_json } }),
        )
        .await;
        let (_multi_workspace, _workspace, service, cx) =
            open_test_service(cx, fs.clone(), vec![root.as_path()]).await;
        wait_until(cx, |cx| {
            service.read_with(cx, |service, _| service.configurations().len() == 1)
        })
        .await;
        let (listener_thread, bound_at, listener_slot) =
            spawn_delayed_listener(port, Duration::from_millis(350));
        service.update_in(cx, |service, window, cx| {
            service.debug_configuration(SharedString::from("probe"), window, cx)
        });
        wait_until(cx, |cx| {
            service.read_with(cx, |service, _| {
                !service.debug_session_start_times.is_empty()
            })
        })
        .await;
        listener_thread
            .join()
            .expect("delayed listener thread should finish");
        let bound_at = bound_at
            .lock()
            .expect("bound_at lock")
            .expect("listener should record when it bound");
        service.read_with(cx, |service, _| {
            assert_eq!(
                service.debug_session_start_times.len(),
                1,
                "attach should start exactly one debug session"
            );
            let started_at = service.debug_session_start_times[0];
            assert!(
                started_at >= bound_at,
                "debug session started before the port was listening: start={started_at:?}, bound={bound_at:?}"
            );
            let instance = service.instances().first().expect("probe instance should exist");
            assert_eq!(instance.status, InstanceStatus::Running);
            assert!(service.pending_debug_requests.is_empty());
            assert!(
                service.configurations_warning().is_none(),
                "unexpected warning: {:?}",
                service.configurations_warning()
            );
        });
        service.update(cx, |service, cx| service.stop_selected(cx));
        for _ in 0..10 {
            cx.run_until_parked();
            cx.background_executor
                .timer(Duration::from_millis(10))
                .await;
        }
        drop(listener_slot);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[gpui::test]
    async fn attach_to_running_instance_waits_for_port_without_duplicate_run(
        cx: &mut TestAppContext,
    ) {
        cx.executor().allow_parking();
        init_test(cx);
        let fs = FakeFs::new(cx.executor());
        let root = temp_worktree_root("attach-existing-port");
        let port = free_local_port();
        let run_json = serde_json::to_string(&json!([{
            "label": "probe",
            "command": long_running_command(),
            "debug": "probe attach"
        }]))
        .expect("run.json should serialize");
        let debug_json = serde_json::to_string(&json!([{
            "adapter": "Java",
            "label": "probe attach",
            "request": "attach",
            "hostName": "127.0.0.1",
            "port": port
        }]))
        .expect("debug.json should serialize");
        fs.insert_tree(
            &root,
            json!({ ".zed": { "run.json": run_json, "debug.json": debug_json } }),
        )
        .await;
        let (_multi_workspace, _workspace, service, cx) =
            open_test_service(cx, fs.clone(), vec![root.as_path()]).await;
        wait_until(cx, |cx| {
            service.read_with(cx, |service, _| service.configurations().len() == 1)
        })
        .await;
        service.update_in(cx, |service, window, cx| {
            service.run_configuration(SharedString::from("probe"), window, cx)
        });
        wait_until(cx, |cx| {
            service.read_with(cx, |service, _| {
                service.instances().iter().any(|instance| {
                    instance.label.as_ref() == "probe" && instance.status.is_running()
                })
            })
        })
        .await;
        let (listener_thread, bound_at, listener_slot) =
            spawn_delayed_listener(port, Duration::from_millis(250));
        service.update_in(cx, |service, window, cx| {
            service.debug_configuration(SharedString::from("probe"), window, cx)
        });
        wait_until(cx, |cx| {
            service.read_with(cx, |service, _| {
                service.debug_session_start_times.len() == 1
            })
        })
        .await;
        listener_thread
            .join()
            .expect("delayed listener thread should finish");
        let bound_at = bound_at
            .lock()
            .expect("bound_at lock")
            .expect("listener should record when it bound");
        service.read_with(cx, |service, _| {
            let started_at = service.debug_session_start_times[0];
            assert!(
                started_at >= bound_at,
                "existing instance must also wait for its debug port before attach"
            );
            assert_eq!(
                service.instances().len(),
                1,
                "attaching to a running instance must not start a duplicate run"
            );
            assert!(service.pending_debug_requests.is_empty());
            assert!(service.configurations_warning().is_none());
        });
        service.update(cx, |service, cx| service.stop_selected(cx));
        for _ in 0..10 {
            cx.run_until_parked();
            cx.background_executor
                .timer(Duration::from_millis(10))
                .await;
        }
        drop(listener_slot);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[gpui::test]
    async fn attach_does_not_start_session_when_process_exits_before_port_ready(
        cx: &mut TestAppContext,
    ) {
        cx.executor().allow_parking();
        init_test(cx);
        let fs = FakeFs::new(cx.executor());
        let root = temp_worktree_root("attach-start-failure");
        let unused_port = free_local_port();
        let run_json = serde_json::to_string(&json!([{
            "label": "probe",
            "command": "zed-run-config-definitely-missing-binary",
            "debug": "probe attach"
        }]))
        .expect("run.json should serialize");
        let debug_json = serde_json::to_string(&json!([{
            "adapter": "Java",
            "label": "probe attach",
            "request": "attach",
            "hostName": "127.0.0.1",
            "port": unused_port
        }]))
        .expect("debug.json should serialize");
        fs.insert_tree(
            &root,
            json!({ ".zed": { "run.json": run_json, "debug.json": debug_json } }),
        )
        .await;
        let (_multi_workspace, _workspace, service, cx) =
            open_test_service(cx, fs.clone(), vec![root.as_path()]).await;
        wait_until(cx, |cx| {
            service.read_with(cx, |service, _| service.configurations().len() == 1)
        })
        .await;
        let started_at = Instant::now();
        service.update_in(cx, |service, window, cx| {
            service.debug_configuration(SharedString::from("probe"), window, cx)
        });
        wait_until(cx, |cx| {
            service.read_with(cx, |service, _| {
                service.instances().iter().any(|instance| {
                    instance.label.as_ref() == "probe" && instance.status == InstanceStatus::Failed
                })
            })
        })
        .await;
        let elapsed = started_at.elapsed();
        service.read_with(cx, |service, _| {
            assert!(
                service.debug_session_start_times.is_empty(),
                "a process that exited before its port was ready must not be attached"
            );
            assert!(service.pending_debug_requests.is_empty());
            let warning = service
                .configurations_warning()
                .expect("failed attach should surface a retry hint")
                .to_string();
            assert!(
                warning.to_lowercase().contains("retry"),
                "warning should suggest retrying Debug: {warning}"
            );
        });
        assert!(
            elapsed < Duration::from_secs(3),
            "a failed process should abort readiness waiting promptly, took {elapsed:?}"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[gpui::test]
    async fn attach_timeout_marks_instance_failed_with_retry_hint(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        init_test(cx);
        let fs = FakeFs::new(cx.executor());
        let root = temp_worktree_root("attach-timeout");
        let unused_port = free_local_port();
        let run_json = serde_json::to_string(&json!([{
            "label": "probe",
            "command": long_running_command(),
            "debug": "probe attach"
        }]))
        .expect("run.json should serialize");
        let debug_json = serde_json::to_string(&json!([{
            "adapter": "Java",
            "label": "probe attach",
            "request": "attach",
            "hostName": "127.0.0.1",
            "port": unused_port
        }]))
        .expect("debug.json should serialize");
        fs.insert_tree(
            &root,
            json!({ ".zed": { "run.json": run_json, "debug.json": debug_json } }),
        )
        .await;
        let (_multi_workspace, _workspace, service, cx) =
            open_test_service(cx, fs.clone(), vec![root.as_path()]).await;
        wait_until(cx, |cx| {
            service.read_with(cx, |service, _| service.configurations().len() == 1)
        })
        .await;
        // Inject a short timeout so the test does not wait the 60s production bound.
        let injected_timeout = Duration::from_millis(300);
        service.update(cx, |service, _| {
            service.attach_ready_timeout = injected_timeout;
        });
        let started_at = Instant::now();
        service.update_in(cx, |service, window, cx| {
            service.debug_configuration(SharedString::from("probe"), window, cx)
        });
        wait_until(cx, |cx| {
            service.read_with(cx, |service, _| {
                service.instances().iter().any(|instance| {
                    instance.label.as_ref() == "probe"
                        && instance.status == InstanceStatus::Failed
                        && instance.attach_failed
                })
            })
        })
        .await;
        let elapsed = started_at.elapsed();
        service.read_with(cx, |service, _| {
            assert!(
                service.debug_session_start_times.is_empty(),
                "a timed-out readiness wait must not open a debug session"
            );
            assert!(service.pending_debug_requests.is_empty());
            let warning = service
                .configurations_warning()
                .expect("timeout should surface a retry hint")
                .to_string();
            assert!(
                warning.to_lowercase().contains("retry"),
                "warning should suggest retrying Debug: {warning}"
            );
            assert!(
                service
                    .instances()
                    .iter()
                    .any(|instance| instance.label.as_ref() == "probe"
                        && instance.status == InstanceStatus::Failed)
            );
        });
        assert!(
            elapsed >= Duration::from_millis(250),
            "readiness wait should honor the injected timeout, elapsed={elapsed:?}"
        );
        assert!(
            elapsed < Duration::from_secs(5),
            "readiness wait should finish quickly with the injected timeout, elapsed={elapsed:?}"
        );
        for _ in 0..10 {
            cx.run_until_parked();
            cx.background_executor
                .timer(Duration::from_millis(20))
                .await;
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    #[gpui::test]
    async fn single_root_run_configuration_resolves_active_file_variables(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        init_test(cx);
        let fs = FakeFs::new(cx.executor());
        let root = temp_worktree_root("file-variables");
        let run_json = serde_json::to_string(&json!([{
            "label": "probe",
            "command": "zed-run-config-probe",
            "args": ["--file", "$ZED_FILE", "--relative", "$ZED_RELATIVE_FILE"]
        }]))
        .expect("run.json should serialize");
        fs.insert_tree(
            &root,
            json!({ ".zed": { "run.json": run_json }, "note.txt": "hello from note" }),
        )
        .await;
        let (_multi_workspace, workspace, service, cx) =
            open_test_service(cx, fs.clone(), vec![root.as_path()]).await;
        wait_until(cx, |cx| {
            service.read_with(cx, |service, _| service.configurations().len() == 1)
        })
        .await;
        let worktree_id = workspace.read_with(cx, |workspace, cx| {
            workspace
                .project()
                .read(cx)
                .worktrees(cx)
                .next()
                .expect("worktree should exist")
                .read(cx)
                .id()
        });
        let opened = workspace
            .update_in(cx, |workspace, window, cx| {
                workspace.open_path(
                    (worktree_id, util::rel_path::rel_path("note.txt")),
                    None,
                    true,
                    window,
                    cx,
                )
            })
            .await;
        assert!(opened.is_ok(), "note.txt should open: {:?}", opened.err());
        cx.run_until_parked();
        service.update_in(cx, |service, window, cx| {
            service.run_configuration(SharedString::from("probe"), window, cx)
        });
        wait_until(cx, |cx| {
            service.read_with(cx, |service, _| {
                service
                    .instances()
                    .iter()
                    .any(|instance| instance.label.as_ref() == "probe")
                    || service.configurations_error().is_some()
                    || service.configurations_warning().is_some()
            })
        })
        .await;
        service.read_with(cx, |service, _| {
            assert!(
                service.configurations_error().is_none(),
                "$ZED_FILE should resolve in a single-root workspace: {:?}",
                service.configurations_error()
            );
            assert!(
                service.configurations_warning().is_none(),
                "unexpected warning: {:?}",
                service.configurations_warning()
            );
            let instance = service
                .instances()
                .iter()
                .find(|instance| instance.label.as_ref() == "probe")
                .expect("probe instance should start");
            let command = instance.spawn.command.as_deref().unwrap_or_default();
            assert!(
                !command.contains("$ZED_FILE") && !command.contains("$ZED_RELATIVE_FILE"),
                "file variables should be substituted, got {command:?}"
            );
            assert!(
                command.contains("note.txt"),
                "command should include the active file path and relative path, got {command:?}"
            );
            assert!(
                command.contains(root.to_string_lossy().as_ref()),
                "command should include the absolute active file path, got {command:?}"
            );
            assert_eq!(instance.spawn.cwd.as_deref(), Some(root.as_path()));
        });
        service.update(cx, |service, cx| service.stop_selected(cx));
        for _ in 0..10 {
            cx.run_until_parked();
            cx.background_executor
                .timer(Duration::from_millis(10))
                .await;
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    #[gpui::test]
    async fn attach_timeout_on_existing_running_instances_keeps_them_running(
        cx: &mut TestAppContext,
    ) {
        cx.executor().allow_parking();
        init_test(cx);
        let fs = FakeFs::new(cx.executor());
        let root = temp_worktree_root("attach-existing-timeout");
        let unused_port = free_local_port();
        let run_json = serde_json::to_string(&json!([{
            "label": "probe",
            "command": long_running_command(),
            "debug": "probe attach",
            "allow_concurrent_runs": true
        }]))
        .expect("run.json should serialize");
        let debug_json = serde_json::to_string(&json!([{
            "adapter": "Java",
            "label": "probe attach",
            "request": "attach",
            "hostName": "127.0.0.1",
            "port": unused_port
        }]))
        .expect("debug.json should serialize");
        fs.insert_tree(
            &root,
            json!({ ".zed": { "run.json": run_json, "debug.json": debug_json } }),
        )
        .await;
        let (_multi_workspace, _workspace, service, cx) =
            open_test_service(cx, fs.clone(), vec![root.as_path()]).await;
        wait_until(cx, |cx| {
            service.read_with(cx, |service, _| service.configurations().len() == 1)
        })
        .await;
        service.update(cx, |service, _| {
            service.attach_ready_timeout = Duration::from_millis(300);
        });

        // Two healthy Running instances started manually, not owned by attach.
        service.update_in(cx, |service, window, cx| {
            service.run_configuration(SharedString::from("probe"), window, cx);
        });
        wait_until(cx, |cx| {
            service.read_with(cx, |service, _| service.running_instance_count() == 1)
        })
        .await;
        service.update_in(cx, |service, window, cx| {
            service.run_configuration(SharedString::from("probe"), window, cx);
        });
        wait_until(cx, |cx| {
            service.read_with(cx, |service, _| service.running_instance_count() == 2)
        })
        .await;
        let ids_before: Vec<u64> = service.read_with(cx, |service, _| {
            service
                .instances()
                .iter()
                .map(|instance| instance.id)
                .collect()
        });
        assert_eq!(ids_before.len(), 2);

        let started_at = Instant::now();
        service.update_in(cx, |service, window, cx| {
            service.debug_configuration(SharedString::from("probe"), window, cx);
        });
        wait_until(cx, |cx| {
            service.read_with(cx, |service, _| {
                service
                    .configurations_warning()
                    .is_some_and(|warning| warning.to_lowercase().contains("retry"))
                    && service.pending_debug_requests.is_empty()
            })
        })
        .await;
        let elapsed = started_at.elapsed();
        assert!(
            elapsed >= Duration::from_millis(250),
            "existing instance should wait for the injected readiness timeout, elapsed={elapsed:?}"
        );
        assert!(
            elapsed < Duration::from_secs(5),
            "existing instance timeout should be bounded, elapsed={elapsed:?}"
        );
        service.read_with(cx, |service, _| {
            assert!(
                service.debug_session_start_times.is_empty(),
                "an unreachable port must not start a debug session"
            );
            assert_eq!(
                service.running_instance_count(),
                2,
                "attach timeout on existing instances must keep them running"
            );
            for instance in service.instances() {
                assert_eq!(instance.status, InstanceStatus::Running);
                assert!(!instance.attach_failed);
            }
        });
        // Give any late kill/finish event a chance to surface.
        for _ in 0..15 {
            cx.run_until_parked();
            cx.background_executor
                .timer(Duration::from_millis(20))
                .await;
        }
        service.read_with(cx, |service, _| {
            assert_eq!(service.running_instance_count(), 2);
            let ids_after: Vec<u64> = service
                .instances()
                .iter()
                .map(|instance| instance.id)
                .collect();
            assert_eq!(ids_after, ids_before);
            for instance in service.instances() {
                assert_eq!(instance.status, InstanceStatus::Running);
                assert!(!instance.attach_failed);
            }
        });
        service.update(cx, |service, cx| service.stop_selected(cx));
        for _ in 0..10 {
            cx.run_until_parked();
            cx.background_executor
                .timer(Duration::from_millis(10))
                .await;
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    #[gpui::test]
    async fn attach_waits_more_than_five_seconds_for_slow_debug_port(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        init_test(cx);
        let fs = FakeFs::new(cx.executor());
        let root = temp_worktree_root("attach-slow-port");
        let port = free_local_port();
        let run_json = serde_json::to_string(&json!([{
            "label": "probe",
            "command": long_running_command(),
            "debug": "probe attach"
        }]))
        .expect("run.json should serialize");
        let debug_json = serde_json::to_string(&json!([{
            "adapter": "Java",
            "label": "probe attach",
            "request": "attach",
            "hostName": "127.0.0.1",
            "port": port
        }]))
        .expect("debug.json should serialize");
        fs.insert_tree(
            &root,
            json!({ ".zed": { "run.json": run_json, "debug.json": debug_json } }),
        )
        .await;
        let (_multi_workspace, _workspace, service, cx) =
            open_test_service(cx, fs.clone(), vec![root.as_path()]).await;
        wait_until(cx, |cx| {
            service.read_with(cx, |service, _| service.configurations().len() == 1)
        })
        .await;
        assert_eq!(
            service.read_with(cx, |service, _| service.attach_ready_timeout),
            ATTACH_READY_TIMEOUT,
            "the service should default to the production readiness bound"
        );
        let slow_delay = Duration::from_millis(5300);
        let (listener_thread, bound_at, listener_slot) = spawn_delayed_listener(port, slow_delay);
        let started_at = Instant::now();
        service.update_in(cx, |service, window, cx| {
            service.debug_configuration(SharedString::from("probe"), window, cx);
        });
        wait_until(cx, |cx| {
            service.read_with(cx, |service, _| {
                service.debug_session_start_times.len() == 1
            })
        })
        .await;
        listener_thread
            .join()
            .expect("slow listener thread should finish");
        let bound_at = bound_at
            .lock()
            .expect("bound_at lock")
            .expect("listener should record when it bound");
        assert!(
            bound_at.saturating_duration_since(started_at) >= Duration::from_secs(5),
            "the port must really bind after more than five seconds, bound={bound_at:?}, started={started_at:?}"
        );
        service.read_with(cx, |service, _| {
            assert_eq!(service.debug_session_start_times.len(), 1);
            let attached_at = service.debug_session_start_times[0];
            assert!(
                attached_at >= bound_at,
                "attach should succeed only after the slow port is listening"
            );
            let instance = service
                .instances()
                .first()
                .expect("probe instance should exist");
            assert_eq!(instance.status, InstanceStatus::Running);
            assert!(
                service.configurations_warning().is_none(),
                "slow port within the production bound should not warn: {:?}",
                service.configurations_warning()
            );
            assert!(service.pending_debug_requests.is_empty());
        });
        service.update(cx, |service, cx| service.stop_selected(cx));
        for _ in 0..10 {
            cx.run_until_parked();
            cx.background_executor
                .timer(Duration::from_millis(10))
                .await;
        }
        drop(listener_slot);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[gpui::test]
    async fn stop_cancels_inflight_debug_request_and_allows_immediate_retry(
        cx: &mut TestAppContext,
    ) {
        cx.executor().allow_parking();
        init_test(cx);
        let fs = FakeFs::new(cx.executor());
        let root = temp_worktree_root("attach-stop-retry");
        let port = free_local_port();
        let run_json = serde_json::to_string(&json!([{
            "label": "probe",
            "command": long_running_command(),
            "debug": "probe attach"
        }]))
        .expect("run.json should serialize");
        let debug_json = serde_json::to_string(&json!([{
            "adapter": "Java",
            "label": "probe attach",
            "request": "attach",
            "hostName": "127.0.0.1",
            "port": port
        }]))
        .expect("debug.json should serialize");
        fs.insert_tree(
            &root,
            json!({ ".zed": { "run.json": run_json, "debug.json": debug_json } }),
        )
        .await;
        let (_multi_workspace, _workspace, service, cx) =
            open_test_service(cx, fs.clone(), vec![root.as_path()]).await;
        wait_until(cx, |cx| {
            service.read_with(cx, |service, _| service.configurations().len() == 1)
        })
        .await;

        // Phase 1: Stop right after Debug was queued, while debug.json and task
        // contexts are still loading. The stale request must not start a run.
        service.update_in(cx, |service, window, cx| {
            service.debug_configuration(SharedString::from("probe"), window, cx);
            service.stop_selected(cx);
        });
        for _ in 0..20 {
            cx.run_until_parked();
            cx.background_executor
                .timer(Duration::from_millis(20))
                .await;
        }
        service.read_with(cx, |service, _| {
            assert!(
                service.instances().is_empty(),
                "Stop should prevent an in-flight debug request from starting a run"
            );
            assert!(service.debug_session_start_times.is_empty());
            assert!(service.pending_debug_requests.is_empty());
            assert!(service.pending.is_empty());
        });

        // Phase 2: Stop while an attach-owned instance is waiting for its port;
        // an immediate Debug retry must be accepted and start one session once
        // the port becomes available.
        service.update_in(cx, |service, window, cx| {
            service.debug_configuration(SharedString::from("probe"), window, cx);
        });
        wait_until(cx, |cx| {
            service.read_with(cx, |service, _| {
                service
                    .instances()
                    .iter()
                    .any(|instance| instance.status.is_running())
            })
        })
        .await;
        service.read_with(cx, |service, _| {
            assert_eq!(service.pending_debug_requests.len(), 1);
            assert!(service.debug_session_start_times.is_empty());
        });
        service.update(cx, |service, cx| service.stop_selected(cx));
        let (listener_thread, bound_at, listener_slot) =
            spawn_delayed_listener(port, Duration::from_millis(200));
        service.update_in(cx, |service, window, cx| {
            service.debug_configuration(SharedString::from("probe"), window, cx);
        });
        wait_until(cx, |cx| {
            service.read_with(cx, |service, _| {
                service.debug_session_start_times.len() == 1
            })
        })
        .await;
        listener_thread
            .join()
            .expect("listener thread should finish");
        let bound_at = bound_at
            .lock()
            .expect("bound_at lock")
            .expect("listener should record when it bound");
        service.read_with(cx, |service, _| {
            assert_eq!(
                service.debug_session_start_times.len(),
                1,
                "immediate retry after Stop should start exactly one debug session"
            );
            assert!(
                service.debug_session_start_times[0] >= bound_at,
                "retry should still wait for the port"
            );
            assert_eq!(
                service
                    .instances()
                    .iter()
                    .filter(|instance| instance.status.is_running())
                    .count(),
                1
            );
            assert!(
                service.configurations_warning().is_none(),
                "retry should not inherit a stale failure: {:?}",
                service.configurations_warning()
            );
            assert!(service.pending_debug_requests.is_empty());
        });
        service.update(cx, |service, cx| service.stop_selected(cx));
        for _ in 0..10 {
            cx.run_until_parked();
            cx.background_executor
                .timer(Duration::from_millis(10))
                .await;
        }
        drop(listener_slot);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[gpui::test]
    async fn stale_cancelled_attach_cannot_overwrite_newer_retry_instance(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        init_test(cx);
        let fs = FakeFs::new(cx.executor());
        let root = temp_worktree_root("attach-stale-retry");
        let port = free_local_port();
        let listener = TcpListener::bind(("127.0.0.1", port)).expect("ready listener should bind");
        let run_json = serde_json::to_string(&json!([{
            "label": "probe",
            "command": long_running_command(),
            "debug": "probe attach"
        }]))
        .expect("run.json should serialize");
        let debug_json = serde_json::to_string(&json!([{
            "adapter": "Java",
            "label": "probe attach",
            "request": "attach",
            "hostName": "127.0.0.1",
            "port": port
        }]))
        .expect("debug.json should serialize");
        fs.insert_tree(
            &root,
            json!({ ".zed": { "run.json": run_json, "debug.json": debug_json } }),
        )
        .await;
        let (_multi_workspace, workspace, service, cx) =
            open_test_service(cx, fs.clone(), vec![root.as_path()]).await;
        wait_until(cx, |cx| {
            service.read_with(cx, |service, _| service.configurations().len() == 1)
        })
        .await;

        // Pre-seed one Stopped tab at index 0 with id 1.
        service.update_in(cx, |service, window, cx| {
            service.run_configuration(SharedString::from("probe"), window, cx);
        });
        wait_until(cx, |cx| {
            service.read_with(cx, |service, _| {
                service
                    .instances()
                    .iter()
                    .any(|instance| instance.status.is_running())
            })
        })
        .await;
        let (tab_id, initial_token, spawn, run_type) = service.read_with(cx, |service, _| {
            let instance = &service.instances()[0];
            (
                instance.id,
                instance.token,
                instance.spawn.clone(),
                instance.run_type,
            )
        });
        service.update(cx, |service, cx| service.stop_instance(tab_id, cx));
        service.read_with(cx, |service, _| {
            assert_eq!(service.instances().len(), 1);
            assert_eq!(service.instances()[0].id, tab_id);
            assert_eq!(service.instances()[0].token, initial_token);
            assert_eq!(service.instances()[0].status, InstanceStatus::Stopped);
        });
        // Terminal and log view for Debug#1 whose attach is released late.
        let (stale_terminal, stale_log_view) =
            create_detached_terminal_and_log(cx, &workspace, spawn.clone()).await;
        let stale_terminal_id = stale_terminal.entity_id();

        // Debug#1 is still pending on the same slot when Stop cancels it.
        let key = InstanceSource::Configuration(SharedString::from("probe")).key();
        let stale_token = service.update(cx, |service, _| {
            let stale_token = service.next_token;
            service.next_token += 1;
            service
                .pending
                .entry(key.clone())
                .or_default()
                .push(stale_token);
            let stale_debug_token = service.next_token;
            service.next_token += 1;
            service
                .pending_debug_requests
                .insert(key.clone(), stale_debug_token);
            stale_token
        });
        service.update(cx, |service, cx| {
            service.select_configuration(SharedString::from("probe"), cx);
            service.stop_selected(cx);
        });
        service.read_with(cx, |service, _| {
            assert!(!service.has_pending(&key));
            assert!(service.cancelled_tokens.contains(&stale_token));
            assert!(service.pending_debug_requests.is_empty());
            assert_eq!(service.instances()[0].status, InstanceStatus::Stopped);
        });

        // Debug#2 retries immediately and attaches first with a newer token.
        service.update_in(cx, |service, window, cx| {
            service.debug_configuration(SharedString::from("probe"), window, cx);
        });
        wait_until(cx, |cx| {
            service.read_with(cx, |service, _| {
                service.debug_session_start_times.len() == 1
                    && service
                        .instances()
                        .iter()
                        .any(|instance| instance.status.is_running())
            })
        })
        .await;
        let (new_token, new_terminal_id) = service.read_with(cx, |service, _| {
            let instance = &service.instances()[0];
            assert_eq!(instance.id, tab_id);
            assert_eq!(instance.status, InstanceStatus::Running);
            (instance.token, instance.terminal.entity_id())
        });
        assert!(new_token > stale_token);
        assert_ne!(new_terminal_id, stale_terminal_id);

        // Release Debug#1's old terminal view late. It targets the same slot
        // and id, but its token is older than the already attached retry.
        let label = SharedString::from("probe");
        let accepted = service.update(cx, |service, cx| {
            service.attach_instance(
                tab_id,
                true,
                label.clone(),
                InstanceSource::Configuration(label),
                spawn,
                run_type,
                stale_terminal,
                stale_log_view,
                stale_token,
                key.clone(),
                cx,
            )
        });
        assert!(
            !accepted,
            "a stale cancelled attach must be rejected instead of overwriting the newer instance"
        );
        service.read_with(cx, |service, _| {
            assert_eq!(service.instances().len(), 1);
            let instance = &service.instances()[0];
            assert_eq!(instance.id, tab_id);
            assert_eq!(instance.token, new_token);
            assert_eq!(instance.status, InstanceStatus::Running);
            assert_eq!(instance.terminal.entity_id(), new_terminal_id);
            assert!(!instance.attach_failed);
            assert!(service.pending.is_empty());
            assert!(service.pending_debug_requests.is_empty());
            assert!(!service.cancelled_tokens.contains(&stale_token));
            assert_eq!(service.debug_session_start_times.len(), 1);
        });
        // The stale task's late exit report (same tab id, old token) must not
        // touch the newer instance either.
        service.update(cx, |service, cx| {
            service.finish_instance(tab_id, stale_token, None, cx);
        });
        for _ in 0..10 {
            cx.run_until_parked();
            cx.background_executor
                .timer(Duration::from_millis(20))
                .await;
        }
        service.read_with(cx, |service, _| {
            let instance = &service.instances()[0];
            assert_eq!(instance.token, new_token);
            assert_eq!(instance.status, InstanceStatus::Running);
            assert_eq!(instance.terminal.entity_id(), new_terminal_id);
            assert_eq!(service.debug_session_start_times.len(), 1);
            assert!(service.pending_debug_requests.is_empty());
        });
        service.update(cx, |service, cx| service.stop_selected(cx));
        for _ in 0..10 {
            cx.run_until_parked();
            cx.background_executor
                .timer(Duration::from_millis(10))
                .await;
        }
        drop(listener);
        let _ = std::fs::remove_dir_all(&root);
    }
}
