use anyhow::{Context as _, Result, anyhow, bail};
use client::Client;
use db::kvp::KeyValueStore;
use futures_lite::StreamExt;
use gpui::{
    App, AppContext as _, AsyncApp, BackgroundExecutor, Context, Entity, EventEmitter, Global,
    Task, TaskExt, Window, actions,
};
use http_client::{
    AsyncBody, HttpClient, HttpClientWithUrl, HttpRequestExt, RedirectPolicy, Request,
};
use paths::remote_servers_dir;
use release_channel::{AppCommitSha, ReleaseChannel};
use ring::signature::{ED25519, UnparsedPublicKey};
use semver::Version;
use serde::{Deserialize, Serialize};
use settings::{RegisterSetting, Settings, SettingsStore};
use sha2::{Digest as _, Sha256};
use smol::fs::File;
use smol::{
    fs,
    io::{AsyncReadExt, AsyncWriteExt},
};
use std::mem;
use std::{
    env::{
        self,
        consts::{ARCH, OS},
    },
    ffi::OsStr,
    ffi::OsString,
    future::Future,
    path::{Path, PathBuf},
    pin::Pin,
    sync::Arc,
    time::{Duration, SystemTime},
};
use util::command::new_command;
use workspace::Workspace;
pub use zed_actions::auto_update::Check;

const SHOULD_SHOW_UPDATE_NOTIFICATION_KEY: &str = "auto-updater-should-show-updated-notification";

#[derive(Debug)]
struct MissingDependencyError(String);

impl std::fmt::Display for MissingDependencyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl std::error::Error for MissingDependencyError {}
const POLL_INTERVAL: Duration = Duration::from_secs(60 * 60);
const NIGHTLY_POLL_INTERVAL: Duration = Duration::from_secs(15 * 60);
const REMOTE_SERVER_CACHE_LIMIT: usize = 5;
const NGINIZ_UPDATE_REPO: Option<&str> = option_env!("NGINIZ_UPDATE_REPO");
const DOWNLOAD_REQUEST_TIMEOUT: Duration = Duration::from_secs(30 * 60);
const DOWNLOAD_IDLE_READ_TIMEOUT: Duration = Duration::from_secs(30);
const DOWNLOAD_MAX_ATTEMPTS: u32 = 3;
const DOWNLOAD_RETRY_INITIAL_BACKOFF: Duration = Duration::from_secs(1);
const NGINIZ_UPDATE_CHANNEL_KEY: &str = "nginiz-update-channel";
const NGINIZ_UPDATE_MANIFEST_ASSET: &str = "nginiz-update.json";
const NGINIZ_UPDATE_SIGNATURE_ASSET: &str = "nginiz-update.json.sig";
const STAGED_UPDATE_MANIFEST_FILE: &str = "nginiz-staged-update.json";
const STAGED_UPDATE_SIGNATURE_FILE: &str = "nginiz-staged-update.json.sig";
const STAGED_UPDATE_MARKER_FILE: &str = "versions.txt";
const NGINIZ_UPDATE_PUBLIC_KEY_HEX: &str =
    "3c7318a70b2d5cf52275a6db0fab939d8ab40bee7a3b4bbccd0fe95718519160";
const GITHUB_API_URL: &str = "https://api.github.com";

type SleepFuture = Pin<Box<dyn Future<Output = ()> + 'static>>;
type SleepFn = Arc<dyn Fn(Duration) -> SleepFuture + 'static>;

#[derive(Clone)]
struct DownloadPolicy {
    request_timeout: Duration,
    idle_read_timeout: Duration,
    max_attempts: u32,
    initial_retry_backoff: Duration,
    sleep: SleepFn,
}

impl DownloadPolicy {
    fn production() -> Self {
        Self {
            request_timeout: DOWNLOAD_REQUEST_TIMEOUT,
            idle_read_timeout: DOWNLOAD_IDLE_READ_TIMEOUT,
            max_attempts: DOWNLOAD_MAX_ATTEMPTS,
            initial_retry_backoff: DOWNLOAD_RETRY_INITIAL_BACKOFF,
            sleep: Arc::new(|duration| {
                Box::pin(async move {
                    smol::Timer::after(duration).await;
                })
            }),
        }
    }
}

#[cfg(test)]
type TestManifestVerifier = std::rc::Rc<dyn Fn(&[u8], &[u8]) -> Result<()>>;

#[derive(Debug)]
struct DownloadTimeout {
    description: &'static str,
    duration: Duration,
}

impl std::fmt::Display for DownloadTimeout {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} after {:?}", self.description, self.duration)
    }
}

impl std::error::Error for DownloadTimeout {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpdateChannel {
    Dev,
    Stable,
}

impl UpdateChannel {
    fn as_str(self) -> &'static str {
        match self {
            Self::Dev => "dev",
            Self::Stable => "stable",
        }
    }

    fn from_str(value: &str) -> Option<Self> {
        match value {
            "dev" => Some(Self::Dev),
            "stable" => Some(Self::Stable),
            _ => None,
        }
    }

    fn default_for_build() -> Self {
        if release_channel::NGINIZ_DEFAULT_UPDATE_CHANNEL == "stable" {
            Self::Stable
        } else {
            Self::Dev
        }
    }

    fn is_prerelease(self) -> bool {
        self == Self::Dev
    }

    fn tag_prefix(self) -> &'static str {
        match self {
            Self::Dev => "nginiz-dev-v",
            Self::Stable => "nginiz-stable-v",
        }
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
struct UpdateAsset {
    name: String,
    size: u64,
    sha256: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
struct UpdateManifest {
    schema: u32,
    channel: String,
    version: String,
    build_number: u64,
    tag: String,
    commit: String,
    asset: UpdateAsset,
}

#[derive(Debug, Clone)]
struct VerifiedUpdate {
    manifest: UpdateManifest,
    version: Version,
    manifest_bytes: Vec<u8>,
    signature: Vec<u8>,
    download_url: String,
}

#[derive(Debug, Deserialize)]
struct GithubRelease {
    tag_name: String,
    prerelease: bool,
    #[serde(default)]
    draft: bool,
    assets: Vec<GithubReleaseAsset>,
}

#[derive(Debug, Deserialize)]
struct GithubReleaseAsset {
    name: String,
    size: u64,
    browser_download_url: String,
}

#[cfg(target_os = "linux")]
fn linux_rsync_install_hint() -> &'static str {
    let os_release = match std::fs::read_to_string("/etc/os-release") {
        Ok(os_release) => os_release,
        Err(_) => return "Please install rsync using your package manager",
    };

    let mut distribution_ids = Vec::new();
    for line in os_release.lines() {
        let trimmed = line.trim();
        if let Some(value) = trimmed.strip_prefix("ID=") {
            distribution_ids.push(value.trim_matches('"').to_ascii_lowercase());
        } else if let Some(value) = trimmed.strip_prefix("ID_LIKE=") {
            for id in value.trim_matches('"').split_whitespace() {
                distribution_ids.push(id.to_ascii_lowercase());
            }
        }
    }

    let package_manager_hint = if distribution_ids
        .iter()
        .any(|distribution_id| distribution_id == "arch")
    {
        Some("Install it with: sudo pacman -S rsync")
    } else if distribution_ids
        .iter()
        .any(|distribution_id| distribution_id == "debian" || distribution_id == "ubuntu")
    {
        Some("Install it with: sudo apt install rsync")
    } else if distribution_ids.iter().any(|distribution_id| {
        distribution_id == "fedora"
            || distribution_id == "rhel"
            || distribution_id == "centos"
            || distribution_id == "rocky"
            || distribution_id == "almalinux"
    }) {
        Some("Install it with: sudo dnf install rsync")
    } else if distribution_ids
        .iter()
        .any(|distribution_id| distribution_id == "nixos")
    {
        Some("Install pkgs.rsync from nixpkgs")
    } else {
        None
    };

    package_manager_hint.unwrap_or("Please install rsync using your package manager")
}

actions!(
    auto_update,
    [
        /// Dismisses the update error message.
        DismissMessage,
        /// Opens the release notes for the current version in a browser.
        ViewReleaseNotes,
        /// Checks for updates from the development channel.
        UseDevChannel,
        /// Checks for updates from the stable channel.
        UseStableChannel,
    ]
);

#[derive(Serialize, Debug)]
pub struct AssetQuery<'a> {
    asset: &'a str,
    os: &'a str,
    arch: &'a str,
    metrics_id: Option<&'a str>,
    system_id: Option<&'a str>,
    is_staff: Option<bool>,
}

#[derive(Clone, Debug)]
pub enum AutoUpdateStatus {
    Idle,
    Checking,
    Downloading {
        version: Version,
        /// Download progress as a fraction in the range `0.0..=1.0`, or `None`
        /// when the total download size is not yet known.
        progress: Option<f32>,
    },
    Installing {
        version: Version,
    },
    Updated {
        version: Version,
    },
    Errored {
        error: Arc<anyhow::Error>,
    },
}

impl PartialEq for AutoUpdateStatus {
    // `progress` is deliberately not compared: two `Downloading` statuses for
    // the same version are equal regardless of how far the download is.
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (AutoUpdateStatus::Idle, AutoUpdateStatus::Idle) => true,
            (AutoUpdateStatus::Checking, AutoUpdateStatus::Checking) => true,
            (
                AutoUpdateStatus::Downloading { version: v1, .. },
                AutoUpdateStatus::Downloading { version: v2, .. },
            ) => v1 == v2,
            (
                AutoUpdateStatus::Installing { version: v1 },
                AutoUpdateStatus::Installing { version: v2 },
            ) => v1 == v2,
            (
                AutoUpdateStatus::Updated { version: v1 },
                AutoUpdateStatus::Updated { version: v2 },
            ) => v1 == v2,
            (AutoUpdateStatus::Errored { error: e1 }, AutoUpdateStatus::Errored { error: e2 }) => {
                e1.to_string() == e2.to_string()
            }
            _ => false,
        }
    }
}

impl AutoUpdateStatus {
    pub fn is_updated(&self) -> bool {
        matches!(self, Self::Updated { .. })
    }
}

pub enum AutoUpdateEvent {
    /// A manual check received a release response and found no newer version.
    UpToDate,
}

pub fn is_fork_update_enabled() -> bool {
    NGINIZ_UPDATE_REPO.is_some()
}

pub struct AutoUpdater {
    status: AutoUpdateStatus,
    current_version: Version,
    channel: UpdateChannel,
    client: Arc<Client>,
    pending_poll: Option<Task<Option<()>>>,
    poll_generation: u64,
    installing_update: Option<PendingUpdate>,
    staged_update: Option<PendingUpdate>,
    quit_subscription: Option<gpui::Subscription>,
    update_check_type: UpdateCheckType,
    _wake_subscription: gpui::Subscription,
    dismissed_status: Option<AutoUpdateStatus>,
    #[cfg(test)]
    fork_repo_override: Option<&'static str>,
    #[cfg(test)]
    manifest_verifier_override: Option<TestManifestVerifier>,
    #[cfg(test)]
    download_policy_override: Option<DownloadPolicy>,
    #[cfg(test)]
    installer_dir_override: Option<PathBuf>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct UpdateToken {
    generation: u64,
    channel: UpdateChannel,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct PendingUpdate {
    channel: UpdateChannel,
    version: Version,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum ChannelSwitchBlocked {
    Installing {
        channel: UpdateChannel,
        version: Version,
    },
    RestartPending {
        channel: UpdateChannel,
        version: Version,
    },
}

impl ChannelSwitchBlocked {
    fn title(&self) -> &'static str {
        "Cannot switch update channel"
    }

    fn message(&self) -> String {
        match self {
            Self::Installing { channel, version } => format!(
                "Nginized {} is currently being installed from the {} channel. Wait for the installation to finish and restart Nginized before switching update channels.",
                version,
                channel.as_str()
            ),
            Self::RestartPending { channel, version } => format!(
                "The Nginized {} update from the {} channel is staged and will be applied when Nginized restarts or quits. Restart Nginized before switching update channels.",
                version,
                channel.as_str()
            ),
        }
    }
}

impl std::fmt::Display for ChannelSwitchBlocked {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message())
    }
}

#[derive(Deserialize, Serialize, Clone, Debug)]
pub struct ReleaseAsset {
    pub version: String,
    pub url: String,
}

struct MacOsUnmounter<'a> {
    mount_path: PathBuf,
    background_executor: &'a BackgroundExecutor,
}

impl MacOsUnmounter<'_> {
    /// Unmounts the disk image and waits for completion. This must happen
    /// before the `InstallerDir` is dropped: deleting the temp dir while the
    /// image is still mounted inside it fails silently and leaks the
    /// directory (and the downloaded DMG) in the system temp dir.
    async fn unmount(mut self) {
        let mount_path = mem::take(&mut self.mount_path);
        unmount_disk_image(&mount_path).await;
    }
}

impl Drop for MacOsUnmounter<'_> {
    fn drop(&mut self) {
        let mount_path = mem::take(&mut self.mount_path);
        // Safety net for early exits and cancellation; the happy path calls
        // `unmount`, which leaves the path empty.
        if mount_path.as_os_str().is_empty() {
            return;
        }
        self.background_executor
            .spawn(async move { unmount_disk_image(&mount_path).await })
            .detach();
    }
}

async fn unmount_disk_image(mount_path: &Path) {
    let unmount_output = new_command("hdiutil")
        .args(["detach", "-force"])
        .arg(mount_path)
        .output()
        .await;
    match unmount_output {
        Ok(output) if output.status.success() => {
            log::info!("Successfully unmounted the disk image");
        }
        Ok(output) => {
            log::error!(
                "Failed to unmount disk image: {:?}",
                String::from_utf8_lossy(&output.stderr)
            );
        }
        Err(error) => {
            log::error!("Error while trying to unmount disk image: {:?}", error);
        }
    }
}

#[derive(Clone, Copy, Debug, RegisterSetting)]
struct AutoUpdateSetting(bool);

/// Whether or not to automatically check for updates.
///
/// Default: true
impl Settings for AutoUpdateSetting {
    fn from_settings(content: &settings::SettingsContent) -> Self {
        Self(content.auto_update.unwrap())
    }
}

#[derive(Default)]
struct GlobalAutoUpdate(Option<Entity<AutoUpdater>>);

impl Global for GlobalAutoUpdate {}

pub fn init(client: Arc<Client>, cx: &mut App) {
    cx.observe_new(|workspace: &mut Workspace, _window, _cx| {
        workspace.register_action(|_, action, window, cx| check(action, window, cx));
        workspace.register_action(|_, _: &UseDevChannel, window, cx| {
            switch_channel(UpdateChannel::Dev, window, cx);
        });
        workspace.register_action(|_, _: &UseStableChannel, window, cx| {
            switch_channel(UpdateChannel::Stable, window, cx);
        });

        workspace.register_action(|_, action, _, cx| {
            view_release_notes(action, cx);
        });
    })
    .detach();

    let version = release_channel::AppVersion::global(cx);
    let auto_updater = cx.new(|cx| {
        let updater = AutoUpdater::new(version, client, cx);

        let poll_for_updates = ReleaseChannel::try_global(cx)
            .map(|channel| channel.poll_for_updates())
            .unwrap_or(false);

        if option_env!("ZED_UPDATE_EXPLANATION").is_none()
            && env::var("ZED_UPDATE_EXPLANATION").is_err()
            && (NGINIZ_UPDATE_REPO.is_some() || poll_for_updates)
        {
            let mut update_subscription = AutoUpdateSetting::get_global(cx)
                .0
                .then(|| updater.start_polling(cx));

            cx.observe_global::<SettingsStore>(move |updater: &mut AutoUpdater, cx| {
                if AutoUpdateSetting::get_global(cx).0 {
                    if update_subscription.is_none() {
                        update_subscription = Some(updater.start_polling(cx))
                    }
                } else {
                    update_subscription.take();
                }
            })
            .detach();
        }

        updater
    });
    cx.set_global(GlobalAutoUpdate(Some(auto_updater)));
}

pub fn check(_: &Check, window: &mut Window, cx: &mut App) {
    if let Some(message) = option_env!("ZED_UPDATE_EXPLANATION")
        .map(ToOwned::to_owned)
        .or_else(|| env::var("ZED_UPDATE_EXPLANATION").ok())
    {
        drop(window.prompt(
            gpui::PromptLevel::Info,
            "Zed was installed via a package manager.",
            Some(&message),
            &["OK"],
            cx,
        ));
        return;
    }

    if NGINIZ_UPDATE_REPO.is_none()
        && !ReleaseChannel::try_global(cx)
            .map(|channel| channel.poll_for_updates())
            .unwrap_or(false)
    {
        return;
    }

    if let Some(updater) = AutoUpdater::get(cx) {
        updater.update(cx, |updater, cx| updater.poll(UpdateCheckType::Manual, cx));
    } else {
        drop(window.prompt(
            gpui::PromptLevel::Info,
            "Could not check for updates",
            Some("Auto-updates disabled for non-bundled app."),
            &["OK"],
            cx,
        ));
    }
}

fn switch_channel(channel: UpdateChannel, window: &mut Window, cx: &mut App) {
    let Some(updater) = AutoUpdater::get(cx) else {
        return;
    };
    if updater.read(cx).channel == channel {
        updater.update(cx, |updater, cx| updater.poll(UpdateCheckType::Manual, cx));
        return;
    }
    if let Some(blocked) = updater.read(cx).channel_switch_blocker() {
        show_channel_switch_blocked(window, blocked, cx);
        return;
    }

    if channel == UpdateChannel::Stable {
        let window_handle = window.window_handle();
        let answer = window.prompt(
            gpui::PromptLevel::Warning,
            "Switch to the stable update channel?",
            Some(
                "The latest stable build may be older than your current development build. Installing it can affect data compatibility if newer versions have changed your data. Continue only if you accept that risk.",
            ),
            &["Switch to Stable", "Cancel"],
            cx,
        );
        cx.spawn(async move |cx| {
            if answer.await? != 0 {
                return Ok(());
            }
            if let Err(blocked) = updater.update(cx, |updater, cx| updater.set_channel(channel, cx))
            {
                let prompt_result = window_handle.update(cx, |_, window, cx| {
                    let message = blocked.message();
                    drop(window.prompt(
                        gpui::PromptLevel::Warning,
                        blocked.title(),
                        Some(&message),
                        &["OK"],
                        cx,
                    ));
                });
                if let Err(error) = prompt_result {
                    log::warn!(
                        "auto-update: failed to show blocked channel switch prompt: {error:#}"
                    );
                }
            }
            anyhow::Ok(())
        })
        .detach_and_log_err(cx);
    } else {
        if let Err(blocked) = updater.update(cx, |updater, cx| updater.set_channel(channel, cx)) {
            show_channel_switch_blocked(window, blocked, cx);
        }
    }
}

fn show_channel_switch_blocked(window: &mut Window, blocked: ChannelSwitchBlocked, cx: &mut App) {
    let message = blocked.message();
    drop(window.prompt(
        gpui::PromptLevel::Warning,
        blocked.title(),
        Some(&message),
        &["OK"],
        cx,
    ));
}

pub fn release_notes_url(cx: &mut App) -> Option<String> {
    if let Some(repo) = NGINIZ_UPDATE_REPO {
        let auto_updater = AutoUpdater::get(cx)?;
        let auto_updater = auto_updater.read(cx);
        return Some(fork_release_notes_url(
            repo,
            auto_updater.channel,
            &auto_updater.current_version,
        ));
    }
    let release_channel = ReleaseChannel::try_global(cx)?;
    let url = match release_channel {
        ReleaseChannel::Stable | ReleaseChannel::Preview => {
            let auto_updater = AutoUpdater::get(cx)?;
            let auto_updater = auto_updater.read(cx);
            let mut current_version = auto_updater.current_version.clone();
            current_version.pre = semver::Prerelease::EMPTY;
            current_version.build = semver::BuildMetadata::EMPTY;
            let release_channel = release_channel.dev_name();
            let path = format!("/releases/{release_channel}/{current_version}");
            auto_updater.client.http_client().build_url(&path)
        }
        ReleaseChannel::Nightly => {
            "https://github.com/zed-industries/zed/commits/nightly/".to_string()
        }
        ReleaseChannel::Dev => "https://github.com/zed-industries/zed/commits/main/".to_string(),
    };
    Some(url)
}

fn fork_release_notes_url(repo: &str, channel: UpdateChannel, version: &Version) -> String {
    let mut release_version = version.clone();
    release_version.build = semver::BuildMetadata::EMPTY;
    if parse_release_version(&release_version)
        .is_some_and(|(version_channel, _)| version_channel == channel)
    {
        format!(
            "https://github.com/{repo}/releases/tag/{}{}",
            channel.tag_prefix(),
            release_version
        )
    } else {
        format!("https://github.com/{repo}/releases")
    }
}

pub fn view_release_notes(_: &ViewReleaseNotes, cx: &mut App) -> Option<()> {
    let url = release_notes_url(cx)?;
    cx.open_url(&url);
    None
}

#[cfg(not(target_os = "windows"))]
const INSTALLER_DIR_PREFIX: &str = "zed-auto-update";

#[cfg(not(target_os = "windows"))]
struct InstallerDir(tempfile::TempDir);

#[cfg(not(target_os = "windows"))]
impl InstallerDir {
    async fn new() -> Result<Self> {
        Ok(Self(
            tempfile::Builder::new()
                .prefix(INSTALLER_DIR_PREFIX)
                .tempdir()?,
        ))
    }

    fn path(&self) -> &Path {
        self.0.path()
    }
}

#[cfg(target_os = "windows")]
struct InstallerDir(PathBuf);

#[cfg(target_os = "windows")]
impl InstallerDir {
    async fn new() -> Result<Self> {
        let installer_dir = std::env::current_exe()?
            .parent()
            .context("No parent dir for Zed.exe")?
            .join("updates");
        if smol::fs::metadata(&installer_dir).await.is_ok() {
            smol::fs::remove_dir_all(&installer_dir).await?;
        }
        smol::fs::create_dir(&installer_dir).await?;
        Ok(Self(installer_dir))
    }

    fn path(&self) -> &Path {
        self.0.as_path()
    }

    #[cfg(test)]
    fn from_test_dir(path: PathBuf) -> Result<Self> {
        std::fs::create_dir_all(&path)?;
        Ok(Self(path))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum UpdateCheckType {
    Automatic,
    Manual,
}

impl UpdateCheckType {
    pub fn is_manual(self) -> bool {
        self == Self::Manual
    }
}

impl EventEmitter<AutoUpdateEvent> for AutoUpdater {}

impl AutoUpdater {
    pub fn get(cx: &mut App) -> Option<Entity<Self>> {
        cx.default_global::<GlobalAutoUpdate>().0.clone()
    }

    fn new(current_version: Version, client: Arc<Client>, cx: &mut Context<Self>) -> Self {
        let stored_channel = if NGINIZ_UPDATE_REPO.is_some() {
            KeyValueStore::global(cx)
                .read_kvp(NGINIZ_UPDATE_CHANNEL_KEY)
                .ok()
                .flatten()
                .and_then(|value| UpdateChannel::from_str(&value))
        } else {
            None
        };
        let channel = stored_channel.unwrap_or_else(UpdateChannel::default_for_build);
        // On windows, executable files cannot be overwritten while they are
        // running, so we must wait to overwrite the application until quitting
        // or restarting. When quitting the app, we spawn the auto update helper
        // to finish the auto update process after Zed exits. When restarting
        // the app after an update, we use `set_restart_path` to run the auto
        // update helper instead of the app, so that it can overwrite the app
        // and then spawn the new binary.
        #[cfg(target_os = "windows")]
        let quit_subscription =
            Some(cx.on_app_quit(|this, _| finalize_auto_update_on_quit(this.channel)));
        #[cfg(not(target_os = "windows"))]
        let quit_subscription = None;

        cx.on_app_restart(|this, _| {
            this.quit_subscription.take();
        })
        .detach();

        // A download or check that was in flight when the machine went to sleep
        // is almost certainly riding a TCP connection that silently died during
        // suspend, so it would otherwise appear to stall indefinitely.
        let wake_subscription = cx.on_system_wake({
            let this = cx.entity().downgrade();
            move |cx| {
                this.update(cx, |this, cx| this.restart_after_wake(cx)).ok();
            }
        });

        Self {
            status: AutoUpdateStatus::Idle,
            current_version,
            channel,
            client,
            pending_poll: None,
            poll_generation: 0,
            installing_update: None,
            staged_update: None,
            quit_subscription,
            update_check_type: UpdateCheckType::Automatic,
            _wake_subscription: wake_subscription,
            dismissed_status: None,
            #[cfg(test)]
            fork_repo_override: None,
            #[cfg(test)]
            manifest_verifier_override: None,
            #[cfg(test)]
            download_policy_override: None,
            #[cfg(test)]
            installer_dir_override: None,
        }
    }

    fn restart_after_wake(&mut self, cx: &mut Context<Self>) {
        // Only network phases can be safely restarted. `Installing` is a local
        // operation (mounting a dmg, rsync, etc.) that must not be interrupted.
        if !matches!(
            self.status,
            AutoUpdateStatus::Checking | AutoUpdateStatus::Downloading { .. }
        ) {
            return;
        }

        let check_type = self.update_check_type;
        self.pending_poll.take();
        self.status = AutoUpdateStatus::Idle;
        self.poll(check_type, cx);
    }

    pub fn start_polling(&self, cx: &mut Context<Self>) -> Task<Result<()>> {
        let poll_interval =
            ReleaseChannel::try_global(cx).map_or(POLL_INTERVAL, |channel| match channel {
                ReleaseChannel::Nightly => NIGHTLY_POLL_INTERVAL,
                _ => POLL_INTERVAL,
            });

        cx.spawn(async move |this, cx| {
            if cfg!(target_os = "windows") {
                use util::ResultExt;

                cleanup_windows()
                    .await
                    .context("failed to cleanup old directories")
                    .log_err();
            }

            #[cfg(all(not(target_os = "windows"), not(test)))]
            cx.background_spawn(cleanup_stale_installer_dirs()).detach();

            loop {
                this.update(cx, |this, cx| this.poll(UpdateCheckType::Automatic, cx))?;
                cx.background_executor().timer(poll_interval).await;
            }
        })
    }

    pub fn update_check_type(&self) -> UpdateCheckType {
        self.update_check_type
    }

    pub fn poll(&mut self, check_type: UpdateCheckType, cx: &mut Context<Self>) {
        if let Some(staged) = self.staged_update.clone() {
            log::info!(
                "auto-update: preserving staged {} update {}; skipping new update check until restart",
                staged.channel.as_str(),
                staged.version
            );
            if check_type.is_manual() {
                self.dismissed_status = None;
                if !matches!(self.status, AutoUpdateStatus::Updated { .. }) {
                    self.status = AutoUpdateStatus::Updated {
                        version: staged.version,
                    };
                    cx.notify();
                }
            }
            return;
        }
        if check_type.is_manual() {
            self.dismissed_status = None;
        }
        if self.pending_poll.is_some() {
            if self.update_check_type == UpdateCheckType::Automatic {
                self.update_check_type = check_type;
                cx.notify();
            }
            return;
        }
        self.start_poll(check_type, cx);
    }

    fn start_poll(&mut self, check_type: UpdateCheckType, cx: &mut Context<Self>) {
        self.update_check_type = check_type;
        self.poll_generation = self.poll_generation.wrapping_add(1);
        let token = self.current_token();

        cx.notify();

        self.pending_poll = Some(cx.spawn(async move |this, cx| {
            let result = Self::update(this.upgrade()?, cx, token).await;
            this.update(cx, |this, cx| {
                if !this.is_token_current(token) {
                    return;
                }
                this.pending_poll = None;
                if let Err(error) = result {
                    let is_missing_dependency =
                        error.downcast_ref::<MissingDependencyError>().is_some();
                    this.status = match this.update_check_type {
                        UpdateCheckType::Automatic if is_missing_dependency => {
                            log::warn!("auto-update: {}", error);
                            AutoUpdateStatus::Errored {
                                error: Arc::new(error),
                            }
                        }
                        // Be quiet if the check was automated (e.g. when offline)
                        UpdateCheckType::Automatic => {
                            log::info!("auto-update check failed: error:{:?}", error);
                            AutoUpdateStatus::Idle
                        }
                        UpdateCheckType::Manual => {
                            log::error!("auto-update failed: error:{:?}", error);
                            AutoUpdateStatus::Errored {
                                error: Arc::new(error),
                            }
                        }
                    };

                    cx.notify();
                }
            })
            .ok()
        }));
    }

    fn current_token(&self) -> UpdateToken {
        UpdateToken {
            generation: self.poll_generation,
            channel: self.channel,
        }
    }

    fn is_token_current(&self, token: UpdateToken) -> bool {
        self.current_token() == token
    }

    fn update_if_current<R>(
        this: &Entity<Self>,
        cx: &mut AsyncApp,
        token: UpdateToken,
        update: impl FnOnce(&mut Self, &mut Context<Self>) -> R,
    ) -> Option<R> {
        let result = this.update(cx, |this, cx| {
            if this.is_token_current(token) {
                Some(update(this, cx))
            } else {
                None
            }
        });
        if result.is_none() {
            log::info!(
                "auto-update: discarding result from stale {} channel update",
                token.channel.as_str()
            );
        }
        result
    }

    fn update_repo(&self) -> Option<&'static str> {
        #[cfg(test)]
        if let Some(repo) = self.fork_repo_override {
            return Some(repo);
        }
        NGINIZ_UPDATE_REPO
    }

    fn download_policy(&self) -> DownloadPolicy {
        #[cfg(test)]
        if let Some(policy) = &self.download_policy_override {
            return policy.clone();
        }
        DownloadPolicy::production()
    }

    pub fn current_version(&self) -> Version {
        self.current_version.clone()
    }

    pub fn channel(&self) -> UpdateChannel {
        self.channel
    }

    fn channel_switch_blocker(&self) -> Option<ChannelSwitchBlocked> {
        if let Some(pending) = &self.installing_update {
            return Some(ChannelSwitchBlocked::Installing {
                channel: pending.channel,
                version: pending.version.clone(),
            });
        }
        if let Some(staged) = &self.staged_update {
            return Some(ChannelSwitchBlocked::RestartPending {
                channel: staged.channel,
                version: staged.version.clone(),
            });
        }
        match &self.status {
            AutoUpdateStatus::Installing { version } => Some(ChannelSwitchBlocked::Installing {
                channel: self.channel,
                version: version.clone(),
            }),
            AutoUpdateStatus::Updated { version } => Some(ChannelSwitchBlocked::RestartPending {
                channel: self.channel,
                version: version.clone(),
            }),
            _ => None,
        }
    }

    fn set_channel(
        &mut self,
        channel: UpdateChannel,
        cx: &mut Context<Self>,
    ) -> Result<(), ChannelSwitchBlocked> {
        if self.channel == channel {
            return Ok(());
        }
        if let Some(blocked) = self.channel_switch_blocker() {
            log::warn!("auto-update: refusing channel switch: {blocked}");
            return Err(blocked);
        }
        self.channel = channel;
        self.poll_generation = self.poll_generation.wrapping_add(1);
        self.pending_poll = None;
        self.status = AutoUpdateStatus::Idle;
        self.dismissed_status = None;
        cx.notify();
        let kvp = KeyValueStore::global(cx);
        let value = channel.as_str().to_string();
        cx.background_spawn(async move {
            kvp.write_kvp(NGINIZ_UPDATE_CHANNEL_KEY.to_string(), value)
                .await?;
            Ok::<_, anyhow::Error>(())
        })
        .detach_and_log_err(cx);
        self.poll(UpdateCheckType::Manual, cx);
        Ok(())
    }

    pub fn status(&self) -> AutoUpdateStatus {
        self.status.clone()
    }

    pub fn dismissed_status(&self) -> Option<AutoUpdateStatus> {
        self.dismissed_status.clone()
    }

    pub fn dismiss_status(&mut self, status: AutoUpdateStatus, cx: &mut Context<Self>) {
        self.dismissed_status = Some(status);
        cx.notify();
    }

    pub fn dismiss(&mut self, cx: &mut Context<Self>) -> bool {
        if let AutoUpdateStatus::Idle = self.status {
            return false;
        }
        self.status = AutoUpdateStatus::Idle;
        cx.notify();
        true
    }

    // If you are packaging Zed and need to override the place it downloads SSH remotes from,
    // you can override this function. You should also update get_remote_server_release_url to return
    // Ok(None).
    pub async fn download_remote_server_release(
        release_channel: ReleaseChannel,
        version: Option<Version>,
        os: &str,
        arch: &str,
        set_status: impl Fn(&str, &mut AsyncApp) + Send + 'static,
        cx: &mut AsyncApp,
    ) -> Result<PathBuf> {
        let this = cx.update(|cx| {
            cx.default_global::<GlobalAutoUpdate>()
                .0
                .clone()
                .context("auto-update not initialized")
        })?;

        set_status("Fetching remote server release", cx);
        let release = Self::get_release_asset(
            &this,
            release_channel,
            version,
            "zed-remote-server",
            os,
            arch,
            cx,
        )
        .await?;

        let servers_dir = paths::remote_servers_dir();
        let channel_dir = servers_dir.join(release_channel.dev_name());
        let platform_dir = channel_dir.join(format!("{}-{}", os, arch));
        let version_path = platform_dir.join(format!("{}.gz", release.version));
        smol::fs::create_dir_all(&platform_dir).await.ok();

        let client = this.read_with(cx, |this, _| this.client.http_client());

        if smol::fs::metadata(&version_path).await.is_err() {
            log::info!(
                "downloading zed-remote-server {os} {arch} version {}",
                release.version
            );
            set_status("Downloading remote server", cx);
            download_remote_server_binary(&version_path, release, client).await?;
        }

        if let Err(error) =
            cleanup_remote_server_cache(&platform_dir, &version_path, REMOTE_SERVER_CACHE_LIMIT)
                .await
        {
            log::warn!(
                "Failed to clean up remote server cache in {:?}: {error:#}",
                platform_dir
            );
        }

        Ok(version_path)
    }

    pub async fn get_remote_server_release_url(
        channel: ReleaseChannel,
        version: Option<Version>,
        os: &str,
        arch: &str,
        cx: &mut AsyncApp,
    ) -> Result<Option<String>> {
        let this = cx.update(|cx| {
            cx.default_global::<GlobalAutoUpdate>()
                .0
                .clone()
                .context("auto-update not initialized")
        })?;

        let release =
            Self::get_release_asset(&this, channel, version, "zed-remote-server", os, arch, cx)
                .await?;

        Ok(Some(release.url))
    }

    async fn get_release_asset(
        this: &Entity<Self>,
        release_channel: ReleaseChannel,
        version: Option<Version>,
        asset: &str,
        os: &str,
        arch: &str,
        cx: &mut AsyncApp,
    ) -> Result<ReleaseAsset> {
        let client = this.read_with(cx, |this, _| this.client.clone());

        let (system_id, metrics_id, is_staff) = if client.telemetry().metrics_enabled() {
            (
                client.telemetry().system_id(),
                client.telemetry().metrics_id(),
                client.telemetry().is_staff(),
            )
        } else {
            (None, None, None)
        };

        let version = if let Some(mut version) = version {
            version.pre = semver::Prerelease::EMPTY;
            version.build = semver::BuildMetadata::EMPTY;
            version.to_string()
        } else {
            "latest".to_string()
        };
        let http_client = client.http_client();

        let path = format!("/releases/{}/{}/asset", release_channel.dev_name(), version,);
        let url = http_client.build_zed_cloud_url_with_query(
            &path,
            AssetQuery {
                os,
                arch,
                asset,
                metrics_id: metrics_id.as_deref(),
                system_id: system_id.as_deref(),
                is_staff,
            },
        )?;

        let mut response = http_client
            .get(url.as_str(), Default::default(), true)
            .await?;
        let mut body = Vec::new();
        response.body_mut().read_to_end(&mut body).await?;

        anyhow::ensure!(
            response.status().is_success(),
            "failed to fetch release: {:?}",
            String::from_utf8_lossy(&body),
        );

        serde_json::from_slice(body.as_slice()).with_context(|| {
            format!(
                "error deserializing release {:?}",
                String::from_utf8_lossy(&body),
            )
        })
    }

    async fn update(this: Entity<Self>, cx: &mut AsyncApp, token: UpdateToken) -> Result<()> {
        let repo = this.read_with(cx, |this, _| this.update_repo());
        if let Some(repo) = repo {
            return Self::update_fork(this, cx, token, repo).await;
        }
        let (client, installed_version, previous_status, release_channel) =
            this.read_with(cx, |this, cx| {
                (
                    this.client.http_client(),
                    this.current_version.clone(),
                    this.status.clone(),
                    ReleaseChannel::try_global(cx).unwrap_or(ReleaseChannel::Stable),
                )
            });

        Self::check_dependencies()?;

        this.update(cx, |this, cx| {
            this.status = AutoUpdateStatus::Checking;
            log::info!("Auto Update: checking for updates");
            cx.notify();
        });

        let fetched_release_data =
            Self::get_release_asset(&this, release_channel, None, "zed", OS, ARCH, cx).await?;
        let fetched_version = fetched_release_data.clone().version;
        let app_commit_sha = Ok(cx.update(|cx| AppCommitSha::try_global(cx).map(|sha| sha.full())));
        let newer_version = Self::check_if_fetched_version_is_newer(
            release_channel,
            app_commit_sha,
            installed_version,
            fetched_version,
            previous_status.clone(),
        )?;

        let Some(newer_version) = newer_version else {
            this.update(cx, |this, cx| {
                this.status = match previous_status {
                    AutoUpdateStatus::Updated { .. } => previous_status,
                    _ => {
                        if this.update_check_type.is_manual() {
                            cx.emit(AutoUpdateEvent::UpToDate);
                        }
                        AutoUpdateStatus::Idle
                    }
                };
                cx.notify();
            });
            return Ok(());
        };

        this.update(cx, |this, cx| {
            this.status = AutoUpdateStatus::Downloading {
                version: newer_version.clone(),
                progress: None,
            };
            cx.notify();
        });

        let installer_dir = InstallerDir::new()
            .await
            .context("Failed to create installer dir")?;
        let target_path = Self::target_path(&installer_dir).await?;
        let progress_entity = this.clone();
        let mut progress_cx = cx.clone();
        download_release(
            &target_path,
            fetched_release_data,
            client,
            move |progress| {
                progress_entity.update(&mut progress_cx, |this, cx| {
                    if let AutoUpdateStatus::Downloading {
                        progress: current_progress,
                        ..
                    } = &mut this.status
                    {
                        *current_progress = progress;
                        cx.notify();
                    }
                });
            },
        )
        .await
        .with_context(|| format!("Failed to download update to {}", target_path.display()))?;

        this.update(cx, |this, cx| {
            this.status = AutoUpdateStatus::Installing {
                version: newer_version.clone(),
            };
            cx.notify();
        });

        #[cfg(test)]
        let install_result = match cx
            .try_read_global::<tests::InstallOverride, _>(|g, _| g.0.clone())
            .map(|test_install| test_install(&target_path, cx))
        {
            Some(result) => result,
            None => return Ok(()),
        };

        #[cfg(not(test))]
        let install_result = {
            let running_app_path = cx.update(|cx| cx.app_path())?;
            let background_executor = cx.background_executor().clone();
            let channel = cx.update(|cx| ReleaseChannel::global(cx).dev_name());
            cx.background_spawn(Self::install_release(
                installer_dir,
                target_path.clone(),
                running_app_path,
                channel,
                background_executor,
            ))
            .await
        };
        let new_binary_path = install_result
            .with_context(|| format!("Failed to install update at: {}", target_path.display()))?;
        if let Some(new_binary_path) = new_binary_path {
            cx.update(|cx| cx.set_restart_path(new_binary_path));
        }

        this.update(cx, |this, cx| {
            this.set_should_show_update_notification(true, cx)
                .detach_and_log_err(cx);
            this.status = AutoUpdateStatus::Updated {
                version: newer_version,
            };
            cx.notify();
        });
        Ok(())
    }

    async fn update_fork(
        this: Entity<Self>,
        cx: &mut AsyncApp,
        token: UpdateToken,
        repo: &'static str,
    ) -> Result<()> {
        anyhow::ensure!(
            cfg!(target_os = "windows"),
            "GitHub updates are currently supported only on Windows"
        );
        if this.read_with(cx, |this, _| this.staged_update.is_some()) {
            log::info!(
                "auto-update: skipping fork update check because a staged update is pending restart"
            );
            return Ok(());
        }
        let channel = token.channel;
        let (client, current_version, previous_status, download_policy) =
            this.read_with(cx, |this, _| {
                (
                    this.client.http_client(),
                    this.current_version.clone(),
                    this.status.clone(),
                    this.download_policy(),
                )
            });

        if Self::update_if_current(&this, cx, token, |this, cx| {
            this.status = AutoUpdateStatus::Checking;
            log::info!(
                "Auto Update: checking GitHub {} channel for updates",
                channel.as_str()
            );
            cx.notify();
        })
        .is_none()
        {
            return Ok(());
        }

        #[cfg(test)]
        let fetch_result =
            match this.read_with(cx, |this, _| this.manifest_verifier_override.clone()) {
                Some(verifier) => {
                    fetch_latest_verified_manifest_with(
                        &client,
                        repo,
                        channel,
                        |manifest, signature| verifier(manifest, signature),
                    )
                    .await
                }
                None => fetch_latest_verified_manifest(&client, repo, channel).await,
            };
        #[cfg(not(test))]
        let fetch_result = fetch_latest_verified_manifest(&client, repo, channel).await;
        let VerifiedUpdate {
            manifest,
            version: candidate_version,
            manifest_bytes,
            signature,
            download_url,
        } = fetch_result?;
        if !this.read_with(cx, |this, _| this.is_token_current(token)) {
            log::info!(
                "auto-update: discarding stale {} channel update",
                channel.as_str()
            );
            return Ok(());
        }

        if let AutoUpdateStatus::Updated { version } = &previous_status
            && version == &candidate_version
        {
            return Ok(());
        }

        let installed_channel = installed_channel_from_version(&current_version);
        let current_build = channel_build_number(&current_version).unwrap_or(0);
        let switching_channel = channel != installed_channel;
        let is_newer = switching_channel || manifest.build_number > current_build;
        if !is_newer {
            Self::update_if_current(&this, cx, token, |this, cx| {
                this.status = AutoUpdateStatus::Idle;
                if this.update_check_type.is_manual() {
                    cx.emit(AutoUpdateEvent::UpToDate);
                }
                cx.notify();
            });
            return Ok(());
        }

        if Self::update_if_current(&this, cx, token, |this, cx| {
            this.status = AutoUpdateStatus::Downloading {
                version: candidate_version.clone(),
                progress: None,
            };
            cx.notify();
        })
        .is_none()
        {
            return Ok(());
        }

        #[cfg(all(test, target_os = "windows"))]
        let installer_dir = match this.read_with(cx, |this, _| this.installer_dir_override.clone())
        {
            Some(path) => InstallerDir::from_test_dir(path)?,
            None => InstallerDir::new()
                .await
                .context("Failed to create installer dir")?,
        };
        #[cfg(any(not(test), not(target_os = "windows")))]
        let installer_dir = InstallerDir::new()
            .await
            .context("Failed to create installer dir")?;
        let target_path = Self::target_path(&installer_dir).await?;
        if !this.read_with(cx, |this, _| this.is_token_current(token)) {
            log::info!(
                "auto-update: discarding stale {} channel download",
                channel.as_str()
            );
            return Ok(());
        }
        let progress_entity = this.clone();
        let mut progress_cx = cx.clone();
        let progress_version = candidate_version.clone();
        download_release_with_policy(
            &target_path,
            ReleaseAsset {
                version: manifest.version.clone(),
                url: download_url,
            },
            client,
            move |progress| {
                progress_entity.update(&mut progress_cx, |this, cx| {
                    if !this.is_token_current(token) {
                        return;
                    }
                    if let AutoUpdateStatus::Downloading {
                        progress: current_progress,
                        version,
                    } = &mut this.status
                        && version == &progress_version
                    {
                        *current_progress = progress;
                        cx.notify();
                    }
                });
            },
            download_policy,
        )
        .await
        .with_context(|| format!("Failed to download update to {}", target_path.display()))?;

        if !this.read_with(cx, |this, _| this.is_token_current(token)) {
            log::info!(
                "auto-update: discarding stale {} channel download",
                channel.as_str()
            );
            return Ok(());
        }
        verify_downloaded_installer(&target_path, &manifest.asset)
            .await
            .context("Downloaded update failed integrity verification")?;

        if !this.read_with(cx, |this, _| this.is_token_current(token)) {
            log::info!(
                "auto-update: discarding stale {} channel update",
                channel.as_str()
            );
            return Ok(());
        }
        write_staged_update_checkpoint(installer_dir.path(), &manifest_bytes, &signature)
            .await
            .context("Failed to write staged update checkpoint")?;
        if !this.read_with(cx, |this, _| this.is_token_current(token)) {
            log::info!(
                "auto-update: leaving stale {} staged checkpoint for the new channel to replace",
                channel.as_str()
            );
            return Ok(());
        }

        if Self::update_if_current(&this, cx, token, |this, cx| {
            this.installing_update = Some(PendingUpdate {
                channel,
                version: candidate_version.clone(),
            });
            this.status = AutoUpdateStatus::Installing {
                version: candidate_version.clone(),
            };
            cx.notify();
        })
        .is_none()
        {
            return Ok(());
        }

        #[cfg(test)]
        let install_result: Result<Option<PathBuf>> = if let Some(test_install) =
            cx.try_read_global::<tests::ForkInstallOverride, _>(|global, _| global.0.clone())
        {
            test_install(&target_path, cx).await
        } else if let Some(test_install) =
            cx.try_read_global::<tests::InstallOverride, _>(|global, _| global.0.clone())
        {
            test_install(&target_path, cx)
        } else {
            bail!("fork install override missing in tests")
        };
        #[cfg(not(test))]
        let install_result = install_release_windows(&target_path).await;

        let new_binary_path = match install_result.and_then(|helper| {
            helper.context("Windows installer did not provide an update helper path")
        }) {
            Ok(path) => path,
            Err(error) => {
                Self::update_if_current(&this, cx, token, |this, _cx| {
                    this.installing_update = None;
                });
                return Err(error);
            }
        };
        if !this.read_with(cx, |this, _| this.is_token_current(token)) {
            log::info!(
                "auto-update: discarding stale {} channel install result",
                channel.as_str()
            );
            return Ok(());
        }
        cx.update(|cx| cx.set_restart_path(new_binary_path));

        let committed = Self::update_if_current(&this, cx, token, |this, cx| {
            this.installing_update = None;
            this.staged_update = Some(PendingUpdate {
                channel,
                version: candidate_version.clone(),
            });
            this.set_should_show_update_notification(true, cx)
                .detach_and_log_err(cx);
            this.status = AutoUpdateStatus::Updated {
                version: candidate_version,
            };
            cx.notify();
        });
        if committed.is_none() {
            log::warn!(
                "auto-update: staged {} update but the active update token changed before it could be recorded",
                channel.as_str()
            );
        }
        Ok(())
    }

    fn check_if_fetched_version_is_newer(
        release_channel: ReleaseChannel,
        app_commit_sha: Result<Option<String>>,
        installed_version: Version,
        fetched_version: String,
        status: AutoUpdateStatus,
    ) -> Result<Option<Version>> {
        let fetched_version = fetched_version.parse::<Version>()?;

        match release_channel {
            ReleaseChannel::Nightly => {
                let should_download = if let AutoUpdateStatus::Updated { version } = status {
                    fetched_version != version
                } else {
                    let fetched_sha = fetched_version.build.as_str().rsplit('.').next();
                    app_commit_sha
                        .ok()
                        .flatten()
                        .is_none_or(|sha| fetched_sha != Some(sha.as_str()))
                };
                Ok(should_download.then_some(fetched_version))
            }
            _ => {
                let current_version = if let AutoUpdateStatus::Updated { version } = status {
                    version
                } else {
                    installed_version
                };
                Ok(Self::check_if_fetched_version_is_newer_non_nightly(
                    current_version,
                    fetched_version,
                ))
            }
        }
    }

    fn check_dependencies() -> Result<()> {
        #[cfg(target_os = "linux")]
        if which::which("rsync").is_err() {
            let install_hint = linux_rsync_install_hint();
            return Err(MissingDependencyError(format!(
                "rsync is required for auto-updates but is not installed. {install_hint}"
            ))
            .into());
        }

        #[cfg(target_os = "macos")]
        anyhow::ensure!(
            which::which("rsync").is_ok(),
            "Could not auto-update because the required rsync utility was not found."
        );

        Ok(())
    }

    async fn target_path(installer_dir: &InstallerDir) -> Result<PathBuf> {
        let filename = match OS {
            "macos" => anyhow::Ok("Zed.dmg"),
            "linux" => Ok("zed.tar.gz"),
            "windows" => Ok("Zed.exe"),
            unsupported_os => anyhow::bail!("not supported: {unsupported_os}"),
        }?;

        Ok(installer_dir.path().join(filename))
    }

    #[cfg_attr(test, allow(dead_code))]
    async fn install_release(
        installer_dir: InstallerDir,
        target_path: PathBuf,
        running_app_path: PathBuf,
        channel: &str,
        background_executor: BackgroundExecutor,
    ) -> Result<Option<PathBuf>> {
        match OS {
            "macos" => {
                install_release_macos(
                    &installer_dir,
                    &target_path,
                    running_app_path,
                    &background_executor,
                )
                .await
            }
            "linux" => {
                install_release_linux(&installer_dir, &target_path, channel, running_app_path).await
            }
            "windows" => install_release_windows(&target_path).await,
            unsupported_os => anyhow::bail!("not supported: {unsupported_os}"),
        }
    }

    fn check_if_fetched_version_is_newer_non_nightly(
        mut installed_version: Version,
        fetched_version: Version,
    ) -> Option<Version> {
        // For non-nightly releases, ignore build and pre-release fields as they're not provided by our endpoints right now.
        installed_version.pre = semver::Prerelease::EMPTY;
        installed_version.build = semver::BuildMetadata::EMPTY;
        (fetched_version > installed_version).then_some(fetched_version)
    }

    pub fn set_should_show_update_notification(
        &self,
        should_show: bool,
        cx: &App,
    ) -> Task<Result<()>> {
        let kvp = KeyValueStore::global(cx);
        cx.background_spawn(async move {
            if should_show {
                kvp.write_kvp(
                    SHOULD_SHOW_UPDATE_NOTIFICATION_KEY.to_string(),
                    "".to_string(),
                )
                .await?;
            } else {
                kvp.delete_kvp(SHOULD_SHOW_UPDATE_NOTIFICATION_KEY.to_string())
                    .await?;
            }
            Ok(())
        })
    }

    pub fn should_show_update_notification(&self, cx: &App) -> Task<Result<bool>> {
        let kvp = KeyValueStore::global(cx);
        cx.background_spawn(async move {
            Ok(kvp.read_kvp(SHOULD_SHOW_UPDATE_NOTIFICATION_KEY)?.is_some())
        })
    }
}

fn parse_positive_build_number(value: &str) -> Option<u64> {
    if value.is_empty()
        || value.starts_with('0')
        || !value.bytes().all(|byte| byte.is_ascii_digit())
    {
        return None;
    }
    let build_number = value.parse::<u64>().ok()?;
    (build_number > 0).then_some(build_number)
}

fn parse_release_version(version: &Version) -> Option<(UpdateChannel, u64)> {
    let mut parts = version.pre.as_str().split('.');
    let channel = UpdateChannel::from_str(parts.next()?)?;
    let build_number = parse_positive_build_number(parts.next()?)?;
    if parts.next().is_some() {
        return None;
    }
    Some((channel, build_number))
}

fn installed_channel_from_version(version: &Version) -> UpdateChannel {
    match parse_release_version(version) {
        Some((channel, _)) => channel,
        // Local and legacy builds may carry a non-numeric suffix; preserve
        // their channel affinity while treating their build number as unknown.
        None if version.pre.as_str().starts_with("stable.") => UpdateChannel::Stable,
        None => UpdateChannel::Dev,
    }
}

fn channel_build_number(version: &Version) -> Option<u64> {
    parse_release_version(version).map(|(_, build_number)| build_number)
}

fn verify_update_manifest(manifest_bytes: &[u8], signature: &[u8]) -> Result<()> {
    anyhow::ensure!(
        signature.len() == 64,
        "update manifest signature has invalid length"
    );
    let public_key = hex::decode(NGINIZ_UPDATE_PUBLIC_KEY_HEX)?;
    UnparsedPublicKey::new(&ED25519, public_key)
        .verify(manifest_bytes, signature)
        .map_err(|_| anyhow!("update manifest signature verification failed"))
}

fn github_request(url: &str) -> Result<Request<AsyncBody>> {
    Request::get(url)
        .follow_redirects(RedirectPolicy::FollowAll)
        .timeout(Duration::from_secs(30))
        .header("Accept", "application/vnd.github+json")
        .header("User-Agent", "nginiz-ed-updater")
        .body(Default::default())
        .map_err(Into::into)
}

async fn get_github_bytes(client: &Arc<HttpClientWithUrl>, url: &str) -> Result<Vec<u8>> {
    let mut response = client.send(github_request(url)?).await?;
    let status = response.status();
    let mut body = Vec::new();
    response.body_mut().read_to_end(&mut body).await?;
    anyhow::ensure!(
        status.is_success(),
        "GitHub request failed with status {status}: {}",
        String::from_utf8_lossy(&body[..body.len().min(300)])
    );
    Ok(body)
}

async fn fetch_latest_verified_manifest(
    client: &Arc<HttpClientWithUrl>,
    repo: &str,
    channel: UpdateChannel,
) -> Result<VerifiedUpdate> {
    fetch_latest_verified_manifest_with(client, repo, channel, verify_update_manifest).await
}

async fn fetch_latest_verified_manifest_with<F>(
    client: &Arc<HttpClientWithUrl>,
    repo: &str,
    channel: UpdateChannel,
    verify_manifest: F,
) -> Result<VerifiedUpdate>
where
    F: Fn(&[u8], &[u8]) -> Result<()>,
{
    let url = format!("{GITHUB_API_URL}/repos/{repo}/releases?per_page=30");
    let releases: Vec<GithubRelease> =
        serde_json::from_slice(&get_github_bytes(client, &url).await?)
            .context("failed to parse GitHub releases response")?;

    let mut best: Option<VerifiedUpdate> = None;
    let mut failures = Vec::new();
    for release in releases {
        if release.draft
            || release.prerelease != channel.is_prerelease()
            || !release.tag_name.starts_with(channel.tag_prefix())
        {
            continue;
        }
        let tag = release.tag_name.clone();
        match verify_release_candidate(client, release, channel, &verify_manifest).await {
            Ok(candidate) => {
                let is_better = match &best {
                    Some(best) => {
                        (candidate.manifest.build_number, &candidate.version)
                            > (best.manifest.build_number, &best.version)
                    }
                    None => true,
                };
                if is_better {
                    best = Some(candidate);
                }
            }
            Err(error) => {
                log::warn!(
                    "auto-update: skipping invalid release {tag} for {} channel: {error:#}",
                    channel.as_str()
                );
                failures.push(format!("{tag}: {error:#}"));
            }
        }
    }
    if let Some(best) = best {
        return Ok(best);
    }
    if failures.is_empty() {
        bail!(
            "no published release found for the {} channel",
            channel.as_str()
        );
    }
    bail!(
        "no valid published release found for the {} channel: {}",
        channel.as_str(),
        failures.join("; ")
    )
}

async fn verify_release_candidate<F>(
    client: &Arc<HttpClientWithUrl>,
    release: GithubRelease,
    channel: UpdateChannel,
    verify_manifest: &F,
) -> Result<VerifiedUpdate>
where
    F: Fn(&[u8], &[u8]) -> Result<()>,
{
    let manifest_asset = release
        .assets
        .iter()
        .find(|asset| asset.name == NGINIZ_UPDATE_MANIFEST_ASSET)
        .context("release is missing signed update manifest")?;
    let signature_asset = release
        .assets
        .iter()
        .find(|asset| asset.name == NGINIZ_UPDATE_SIGNATURE_ASSET)
        .context("release is missing update manifest signature")?;
    let manifest_bytes = get_github_bytes(client, &manifest_asset.browser_download_url).await?;
    let signature = get_github_bytes(client, &signature_asset.browser_download_url).await?;
    verify_manifest(&manifest_bytes, &signature)?;
    let manifest: UpdateManifest = serde_json::from_slice(&manifest_bytes)
        .context("failed to parse signed update manifest")?;
    validate_manifest(&manifest, channel, &release)?;
    let version = Version::parse(&manifest.version)
        .with_context(|| format!("invalid update version {}", manifest.version))?;
    let installer = release
        .assets
        .iter()
        .find(|asset| asset.name == manifest.asset.name)
        .context("release is missing the installer listed in the update manifest")?;
    anyhow::ensure!(
        installer.size == manifest.asset.size,
        "installer size does not match signed update manifest"
    );
    Ok(VerifiedUpdate {
        manifest,
        version,
        manifest_bytes,
        signature,
        download_url: installer.browser_download_url.clone(),
    })
}

fn validate_manifest(
    manifest: &UpdateManifest,
    channel: UpdateChannel,
    release: &GithubRelease,
) -> Result<()> {
    anyhow::ensure!(manifest.schema == 1, "unsupported update manifest schema");
    anyhow::ensure!(
        manifest.channel == channel.as_str(),
        "update manifest channel mismatch"
    );
    anyhow::ensure!(
        manifest.tag == release.tag_name,
        "update manifest tag does not match GitHub release"
    );
    anyhow::ensure!(
        manifest.build_number > 0,
        "update manifest must include a positive build number"
    );
    let version =
        Version::parse(&manifest.version).context("update manifest contains an invalid version")?;
    anyhow::ensure!(
        version.build == semver::BuildMetadata::EMPTY,
        "update manifest version must not include build metadata"
    );
    let (version_channel, version_build_number) = parse_release_version(&version)
        .context("update manifest version does not match <version>-<channel>.<build_number>")?;
    anyhow::ensure!(
        version_channel == channel,
        "update manifest version channel does not match release channel"
    );
    anyhow::ensure!(
        version_build_number == manifest.build_number,
        "update manifest version build number does not match build_number"
    );
    anyhow::ensure!(
        manifest.tag == format!("{}{}", channel.tag_prefix(), manifest.version),
        "update manifest tag does not match channel and version"
    );
    anyhow::ensure!(
        manifest.asset.size > 0
            && manifest.asset.sha256.len() == 64
            && manifest
                .asset
                .sha256
                .bytes()
                .all(|byte| byte.is_ascii_hexdigit()),
        "update manifest contains invalid installer metadata"
    );
    anyhow::ensure!(
        !manifest.asset.name.is_empty()
            && !manifest.asset.name.contains('/')
            && !manifest.asset.name.contains('\\')
            && manifest.asset.name != "."
            && manifest.asset.name != "..",
        "update manifest installer name must be a plain filename"
    );
    Ok(())
}

async fn sha256_file(path: &Path) -> Result<String> {
    let mut file = File::open(path).await?;
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let bytes_read = file.read(&mut buffer).await?;
        if bytes_read == 0 {
            break;
        }
        hasher.update(&buffer[..bytes_read]);
    }
    Ok(hex::encode(hasher.finalize()))
}

async fn verify_downloaded_installer(path: &Path, expected: &UpdateAsset) -> Result<()> {
    let metadata = smol::fs::metadata(path).await?;
    anyhow::ensure!(
        metadata.len() == expected.size,
        "installer size mismatch: expected {}, got {}",
        expected.size,
        metadata.len()
    );
    let actual = sha256_file(path).await?;
    anyhow::ensure!(
        actual.eq_ignore_ascii_case(&expected.sha256),
        "installer SHA-256 mismatch: expected {}, got {actual}",
        expected.sha256
    );
    Ok(())
}

async fn download_remote_server_binary(
    target_path: &PathBuf,
    release: ReleaseAsset,
    client: Arc<HttpClientWithUrl>,
) -> Result<()> {
    let temp = tempfile::Builder::new().tempfile_in(remote_servers_dir())?;
    let mut temp_file = File::create(&temp).await?;

    let mut response = client.get(&release.url, Default::default(), true).await?;
    anyhow::ensure!(
        response.status().is_success(),
        "failed to download remote server release: {:?}",
        response.status()
    );
    smol::io::copy(response.body_mut(), &mut temp_file).await?;
    smol::fs::rename(&temp, &target_path).await?;

    Ok(())
}

async fn cleanup_remote_server_cache(
    platform_dir: &Path,
    keep_path: &Path,
    limit: usize,
) -> Result<()> {
    if limit == 0 {
        return Ok(());
    }

    let mut entries = smol::fs::read_dir(platform_dir).await?;
    let now = SystemTime::now();
    let mut candidates = Vec::new();

    while let Some(entry) = entries.next().await {
        let entry = entry?;
        let path = entry.path();
        if path.extension() != Some(OsStr::new("gz")) {
            continue;
        }

        let mtime = if path == keep_path {
            now
        } else {
            smol::fs::metadata(&path)
                .await
                .and_then(|metadata| metadata.modified())
                .unwrap_or(SystemTime::UNIX_EPOCH)
        };

        candidates.push((path, mtime));
    }

    if candidates.len() <= limit {
        return Ok(());
    }

    candidates.sort_by(|(path_a, time_a), (path_b, time_b)| {
        time_b.cmp(time_a).then_with(|| path_a.cmp(path_b))
    });

    for (index, (path, _)) in candidates.into_iter().enumerate() {
        if index < limit || path == keep_path {
            continue;
        }

        if let Err(error) = smol::fs::remove_file(&path).await {
            log::warn!(
                "Failed to remove old remote server archive {:?}: {}",
                path,
                error
            );
        }
    }

    Ok(())
}

async fn with_timeout<T>(
    description: &'static str,
    duration: Duration,
    sleep: &SleepFn,
    future: impl Future<Output = T>,
) -> Result<T, DownloadTimeout> {
    let timer = sleep(duration);
    let result = smol::future::or(async { Some(future.await) }, async {
        timer.await;
        None
    })
    .await;
    result.ok_or(DownloadTimeout {
        description,
        duration,
    })
}

fn retry_backoff(initial_backoff: Duration, failed_attempt: u32) -> Duration {
    let exponent = failed_attempt.saturating_sub(1).min(31);
    initial_backoff.saturating_mul(1u32 << exponent)
}

async fn download_release_attempt(
    mut target_file: File,
    release: &ReleaseAsset,
    client: &Arc<HttpClientWithUrl>,
    policy: &DownloadPolicy,
    on_progress: &mut impl FnMut(Option<f32>),
) -> Result<()> {
    let request = Request::get(&release.url)
        .follow_redirects(RedirectPolicy::FollowAll)
        .timeout(policy.request_timeout)
        .body(Default::default())?;
    let mut response = client.send(request).await?;
    anyhow::ensure!(
        response.status().is_success(),
        "failed to download update: {:?}",
        response.status()
    );

    let total_bytes = response
        .headers()
        .get(http_client::http::header::CONTENT_LENGTH)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<u64>().ok())
        .filter(|total_bytes| *total_bytes > 0);

    let mut downloaded_bytes: u64 = 0;
    let mut last_reported_percent: Option<u8> = None;
    let mut buffer = [0u8; 8192];
    let body = response.body_mut();
    loop {
        let bytes_read = with_timeout(
            "timed out waiting for update download data",
            policy.idle_read_timeout,
            &policy.sleep,
            body.read(&mut buffer),
        )
        .await??;
        if bytes_read == 0 {
            break;
        }
        target_file.write_all(&buffer[..bytes_read]).await?;
        downloaded_bytes += bytes_read as u64;

        if let Some(total_bytes) = total_bytes {
            let fraction = (downloaded_bytes as f32 / total_bytes as f32).clamp(0.0, 1.0);
            // Only report when the whole-number percentage changes to avoid notifying the UI on every chunk.
            let percent = (fraction * 100.0) as u8;
            if last_reported_percent != Some(percent) {
                last_reported_percent = Some(percent);
                on_progress(Some(fraction));
            }
        }
    }
    target_file.flush().await?;
    target_file.sync_all().await?;
    drop(target_file);
    if total_bytes.is_some() && last_reported_percent != Some(100) {
        on_progress(Some(1.0));
    }
    Ok(())
}

async fn download_release_with_policy(
    target_path: &Path,
    release: ReleaseAsset,
    client: Arc<HttpClientWithUrl>,
    mut on_progress: impl FnMut(Option<f32>),
    policy: DownloadPolicy,
) -> Result<()> {
    let parent_dir = target_path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let max_attempts = policy.max_attempts.max(1);
    let mut last_error = None;
    for attempt in 1..=max_attempts {
        let temp_file = tempfile::Builder::new()
            .prefix(".nginiz-update-")
            .suffix(".part")
            .tempfile_in(parent_dir)
            .with_context(|| {
                format!(
                    "failed to create temporary download file in {}",
                    parent_dir.display()
                )
            })?;
        let mut temp_path = temp_file.into_temp_path();
        let target_file = File::create(&temp_path).await.with_context(|| {
            format!(
                "failed to open temporary download file {}",
                temp_path.display()
            )
        })?;

        let attempt_result = match with_timeout(
            "update download request timed out",
            policy.request_timeout,
            &policy.sleep,
            download_release_attempt(target_file, &release, &client, &policy, &mut on_progress),
        )
        .await
        {
            Ok(result) => result,
            Err(timeout) => Err(timeout.into()),
        };

        let error = match attempt_result {
            Ok(()) => match smol::fs::rename(&temp_path, target_path).await {
                Ok(()) => {
                    temp_path.disable_cleanup(true);
                    log::info!("downloaded update. path:{:?}", target_path);
                    return Ok(());
                }
                Err(error) => anyhow::Error::new(error).context(format!(
                    "failed to replace update file at {}",
                    target_path.display()
                )),
            },
            Err(error) => error,
        };
        drop(temp_path);
        let will_retry = attempt < max_attempts;
        if will_retry {
            let backoff = retry_backoff(policy.initial_retry_backoff, attempt);
            log::warn!(
                "auto-update: download attempt {attempt}/{max_attempts} failed: {error:#}; retrying in {:?}",
                backoff
            );
            (policy.sleep)(backoff).await;
        } else {
            log::warn!("auto-update: download attempt {attempt}/{max_attempts} failed: {error:#}");
        }
        // Keep the most recent failure and attach the bounded-attempt context
        // when returning below.
        last_error = Some(error);
    }
    let last_error = last_error.unwrap_or_else(|| anyhow!("update download failed"));
    Err(last_error).with_context(|| format!("update download failed after {max_attempts} attempts"))
}

async fn download_release(
    target_path: &Path,
    release: ReleaseAsset,
    client: Arc<HttpClientWithUrl>,
    on_progress: impl FnMut(Option<f32>),
) -> Result<()> {
    download_release_with_policy(
        target_path,
        release,
        client,
        on_progress,
        DownloadPolicy::production(),
    )
    .await
}

async fn install_release_linux(
    temp_dir: &InstallerDir,
    downloaded_tar_gz: &Path,
    channel: &str,
    running_app_path: PathBuf,
) -> Result<Option<PathBuf>> {
    let home_dir = PathBuf::from(env::var("HOME").context("no HOME env var set")?);

    let extracted = temp_dir.path().join("zed");
    fs::create_dir_all(&extracted)
        .await
        .context("failed to create directory into which to extract update")?;

    let mut cmd = new_command("tar");
    cmd.arg("-xzf")
        .arg(&downloaded_tar_gz)
        .arg("-C")
        .arg(&extracted);
    let output = cmd
        .output()
        .await
        .with_context(|| "failed to extract: {cmd}")?;

    anyhow::ensure!(
        output.status.success(),
        "failed to extract {:?} to {:?}: {:?}",
        downloaded_tar_gz,
        extracted,
        String::from_utf8_lossy(&output.stderr)
    );

    let suffix = if channel != "stable" {
        format!("-{}", channel)
    } else {
        String::default()
    };
    let app_folder_name = format!("zed{}.app", suffix);

    let from = extracted.join(&app_folder_name);
    let mut to = home_dir.join(".local");

    let expected_suffix = format!("{}/libexec/zed-editor", app_folder_name);

    if let Some(prefix) = running_app_path
        .to_str()
        .and_then(|str| str.strip_suffix(&expected_suffix))
    {
        to = PathBuf::from(prefix);
    }

    let mut cmd = new_command("rsync");
    cmd.args(["-av", "--delete"]).arg(&from).arg(&to);
    let output = cmd
        .output()
        .await
        .with_context(|| "failed to rsync: {cmd}")?;

    anyhow::ensure!(
        output.status.success(),
        "failed to copy Zed update from {:?} to {:?}: {:?}",
        from,
        to,
        String::from_utf8_lossy(&output.stderr)
    );

    Ok(Some(to.join(expected_suffix)))
}

async fn install_release_macos(
    temp_dir: &InstallerDir,
    downloaded_dmg: &Path,
    running_app_path: PathBuf,
    background_executor: &BackgroundExecutor,
) -> Result<Option<PathBuf>> {
    let running_app_filename = running_app_path
        .file_name()
        .with_context(|| format!("invalid running app path {running_app_path:?}"))?;

    let mount_path = temp_dir.path().join("Zed");
    let mut mounted_app_path: OsString = mount_path.join(running_app_filename).into();

    mounted_app_path.push("/");
    let mut cmd = new_command("hdiutil");
    cmd.args(["attach", "-nobrowse"])
        .arg(&downloaded_dmg)
        .arg("-mountroot")
        .arg(temp_dir.path());
    let output = cmd
        .output()
        .await
        .with_context(|| "failed to mount: {cmd}")?;

    anyhow::ensure!(
        output.status.success(),
        "failed to mount: {:?}",
        String::from_utf8_lossy(&output.stderr)
    );

    let unmounter = MacOsUnmounter {
        mount_path: mount_path.clone(),
        background_executor,
    };

    let mut cmd = new_command("rsync");
    cmd.args(["-av", "--delete", "--exclude", "Icon?"])
        .arg(&mounted_app_path)
        .arg(&running_app_path);
    let rsync_output = cmd.output().await;

    // Await the unmount (even if rsync failed) so that the installer temp dir
    // can be deleted once this function returns.
    unmounter.unmount().await;

    let output = rsync_output.with_context(|| "failed to rsync: {cmd}")?;

    anyhow::ensure!(
        output.status.success(),
        "failed to copy app: {:?}",
        String::from_utf8_lossy(&output.stderr)
    );

    Ok(None)
}

/// Removes stale installer dirs from the system temp dir. Older Zed versions
/// leaked one per update by deleting the dir while the downloaded disk image
/// was still mounted inside it, which made the deletion fail silently.
#[cfg(any(rust_analyzer, all(not(target_os = "windows"), not(test))))]
async fn cleanup_stale_installer_dirs() {
    const STALE_INSTALLER_DIR_AGE: Duration = Duration::from_secs(24 * 60 * 60);

    let temp_dir = std::env::temp_dir();
    let Ok(mut entries) = fs::read_dir(&temp_dir).await else {
        log::warn!("failed to read temp dir {temp_dir:?} while cleaning up installer dirs");
        return;
    };
    while let Some(entry) = entries.next().await {
        let Ok(entry) = entry else {
            continue;
        };
        if !entry
            .file_name()
            .to_string_lossy()
            .starts_with(INSTALLER_DIR_PREFIX)
        {
            continue;
        }
        // Leave recent dirs alone, as they may belong to an update currently
        // in progress in another Zed instance.
        let is_stale = entry.metadata().await.ok().is_some_and(|metadata| {
            metadata.is_dir()
                && metadata.modified().ok().is_some_and(|modified| {
                    SystemTime::now()
                        .duration_since(modified)
                        .is_ok_and(|age| age > STALE_INSTALLER_DIR_AGE)
                })
        });
        if is_stale {
            if let Err(error) = fs::remove_dir_all(entry.path()).await {
                log::warn!(
                    "failed to remove stale installer dir {:?}: {error}",
                    entry.path()
                );
            } else {
                log::info!("removed stale installer dir {:?}", entry.path());
            }
        }
    }
}

async fn cleanup_windows() -> Result<()> {
    let parent = std::env::current_exe()?
        .parent()
        .context("No parent dir for Zed.exe")?
        .to_owned();

    // keep in sync with crates/auto_update_helper/src/updater.rs
    _ = smol::fs::remove_dir(parent.join("updates")).await;
    _ = smol::fs::remove_dir(parent.join("install")).await;
    _ = smol::fs::remove_dir(parent.join("old")).await;

    Ok(())
}

async fn install_release_windows(downloaded_installer: &Path) -> Result<Option<PathBuf>> {
    let mut cmd = new_command(downloaded_installer);
    cmd.arg("/verysilent")
        .arg("/update=true")
        .arg("/MERGETASKS=!desktopicon");
    let output = cmd.output().await?;
    anyhow::ensure!(
        output.status.success(),
        "failed to start installer: {:?}",
        String::from_utf8_lossy(&output.stderr)
    );
    // We return the path to the update helper program, because it will
    // perform the final steps of the update process, copying the new binary,
    // deleting the old one, and launching the new binary.
    let helper_path = std::env::current_exe()?
        .parent()
        .context("No parent dir for Zed.exe")?
        .join("tools")
        .join("auto_update_helper.exe");
    Ok(Some(helper_path))
}

async fn write_staged_update_checkpoint(
    updates_dir: &Path,
    manifest_bytes: &[u8],
    signature: &[u8],
) -> Result<()> {
    let manifest_path = updates_dir.join(STAGED_UPDATE_MANIFEST_FILE);
    fs::write(&manifest_path, manifest_bytes)
        .await
        .with_context(|| format!("failed to write {}", manifest_path.display()))?;
    let signature_path = updates_dir.join(STAGED_UPDATE_SIGNATURE_FILE);
    fs::write(&signature_path, signature)
        .await
        .with_context(|| format!("failed to write {}", signature_path.display()))?;
    Ok(())
}

fn validate_staged_update(
    updates_dir: &Path,
    current_channel: UpdateChannel,
) -> Result<Option<PendingUpdate>> {
    validate_staged_update_with(updates_dir, current_channel, verify_update_manifest)
}

fn validate_staged_update_with(
    updates_dir: &Path,
    current_channel: UpdateChannel,
    verify_manifest: impl Fn(&[u8], &[u8]) -> Result<()>,
) -> Result<Option<PendingUpdate>> {
    let marker_path = updates_dir.join(STAGED_UPDATE_MARKER_FILE);
    if !marker_path.exists() {
        return Ok(None);
    }

    let manifest_path = updates_dir.join(STAGED_UPDATE_MANIFEST_FILE);
    let manifest_bytes = std::fs::read(&manifest_path).with_context(|| {
        format!(
            "staged update is missing trusted checkpoint {}",
            manifest_path.display()
        )
    })?;
    let signature_path = updates_dir.join(STAGED_UPDATE_SIGNATURE_FILE);
    let signature = std::fs::read(&signature_path).with_context(|| {
        format!(
            "staged update is missing checkpoint signature {}",
            signature_path.display()
        )
    })?;
    verify_manifest(&manifest_bytes, &signature)
        .context("staged update checkpoint signature verification failed")?;
    let manifest: UpdateManifest = serde_json::from_slice(&manifest_bytes)
        .context("failed to parse staged update checkpoint")?;

    anyhow::ensure!(manifest.schema == 1, "unsupported staged update schema");
    anyhow::ensure!(
        manifest.build_number > 0,
        "staged update must include a positive build number"
    );
    let version = Version::parse(&manifest.version)
        .context("staged update checkpoint contains an invalid version")?;
    anyhow::ensure!(
        version.build == semver::BuildMetadata::EMPTY,
        "staged update version must not include build metadata"
    );
    let (version_channel, version_build_number) = parse_release_version(&version)
        .context("staged update version does not match <version>-<channel>.<build_number>")?;
    let manifest_channel = UpdateChannel::from_str(&manifest.channel)
        .context("staged update checkpoint contains an invalid channel")?;
    anyhow::ensure!(
        version_channel == manifest_channel,
        "staged update version channel does not match checkpoint channel"
    );
    anyhow::ensure!(
        version_build_number == manifest.build_number,
        "staged update version build number does not match checkpoint build_number"
    );
    anyhow::ensure!(
        manifest.tag == format!("{}{}", manifest_channel.tag_prefix(), manifest.version),
        "staged update checkpoint tag does not match channel and version"
    );
    anyhow::ensure!(
        manifest_channel == current_channel,
        "staged update channel '{}' does not match current channel '{}'",
        manifest_channel.as_str(),
        current_channel.as_str()
    );

    let marker_version = std::fs::read_to_string(&marker_path)
        .with_context(|| format!("failed to read {}", marker_path.display()))?;
    let marker_version = marker_version.trim();
    anyhow::ensure!(
        marker_version == manifest.version,
        "staged update marker version '{}' does not match signed checkpoint version '{}'",
        marker_version,
        manifest.version
    );

    Ok(Some(PendingUpdate {
        channel: manifest_channel,
        version,
    }))
}

async fn apply_staged_update_if_authorized(
    updates_dir: &Path,
    current_channel: UpdateChannel,
) -> Result<bool> {
    let Some(staged) = validate_staged_update(updates_dir, current_channel)? else {
        return Ok(false);
    };
    let app_dir = updates_dir
        .parent()
        .context("staged updates directory has no parent app directory")?;
    let helper = app_dir.join("tools").join("auto_update_helper.exe");
    let mut command = util::command::new_command(helper);
    command.arg("--launch");
    command.arg("false");
    let mut child = command
        .spawn()
        .context("failed to launch update helper for verified staged update")?;
    let status = child
        .status()
        .await
        .context("failed to wait for update helper")?;
    anyhow::ensure!(
        status.success(),
        "update helper exited unsuccessfully: {status:?}"
    );
    log::info!(
        "auto-update: applied verified staged {} update {}",
        staged.channel.as_str(),
        staged.version
    );
    Ok(true)
}

async fn finalize_auto_update_on_quit(channel: UpdateChannel) {
    let Some(updates_dir) = std::env::current_exe()
        .ok()
        .and_then(|path| path.parent().map(|parent| parent.join("updates")))
    else {
        return;
    };

    match apply_staged_update_if_authorized(&updates_dir, channel).await {
        Ok(true) => {}
        Ok(false) => {
            log::info!("auto-update: no staged update marker found; skipping update helper");
        }
        Err(error) => {
            log::warn!("auto-update: refusing to apply staged update: {error:#}");
        }
    }
}

#[cfg(test)]
mod tests {
    use client::Client;
    use clock::FakeSystemClock;
    use futures::{AsyncRead, channel::oneshot};
    use gpui::TestAppContext;
    use http_client::{AsyncBody, FakeHttpClient, HttpClientWithUrl, RequestTimeout, Response};
    use settings::default_settings;
    use std::{
        pin::Pin,
        rc::Rc,
        sync::{
            Arc, Mutex,
            atomic::{self, AtomicBool, AtomicUsize, Ordering},
        },
        task::{Context as TaskContext, Poll},
    };
    use tempfile::tempdir;

    #[ctor::ctor(unsafe)]
    fn init_logger() {
        zlog::init_test();
    }

    use super::*;

    #[test]
    fn fork_version_identifies_channel_and_build() {
        let dev: Version = "1.32.1-dev.42+dev.abc".parse().unwrap();
        let stable: Version = "1.32.1-stable.7".parse().unwrap();
        let legacy: Version = "1.32.0+dev.abc".parse().unwrap();
        assert_eq!(installed_channel_from_version(&dev), UpdateChannel::Dev);
        assert_eq!(
            installed_channel_from_version(&stable),
            UpdateChannel::Stable
        );
        assert_eq!(installed_channel_from_version(&legacy), UpdateChannel::Dev);
        assert_eq!(channel_build_number(&dev), Some(42));
        assert_eq!(channel_build_number(&stable), Some(7));
        assert_eq!(channel_build_number(&legacy), None);
    }

    #[test]
    fn fork_manifest_signature_verifies_and_rejects_tampering() {
        let message = b"nginiz-ed-release-test-vector";
        let signature =
            hex::decode("68ef2176c336baa36121aa0073696c1e70fc02280670b0e5cae86a8601fbcf18e104c678cc6a0a55801b3368b1f8fe9fc8d1e27af3752fe497477c975d506a07")
                .unwrap();
        verify_update_manifest(message, &signature).unwrap();
        let mut tampered = message.to_vec();
        tampered[0] ^= 1;
        assert!(verify_update_manifest(&tampered, &signature).is_err());
    }

    const TEST_INSTALLER: &[u8] = b"nginiz-test-installer-payload";
    const TEST_SIGNATURE: &[u8] = b"test-valid-signature";

    fn test_manifest_verifier(_manifest: &[u8], signature: &[u8]) -> Result<()> {
        if signature == TEST_SIGNATURE {
            Ok(())
        } else {
            Err(anyhow::anyhow!("test signature verification failed"))
        }
    }

    fn sha256_hex(bytes: &[u8]) -> String {
        hex::encode(Sha256::digest(bytes))
    }

    fn test_manifest(
        channel: &str,
        version: &str,
        build_number: u64,
        installer: &[u8],
    ) -> UpdateManifest {
        UpdateManifest {
            schema: 1,
            channel: channel.to_string(),
            version: version.to_string(),
            build_number,
            tag: format!("nginiz-{channel}-v{version}"),
            commit: "0123456789abcdef".to_string(),
            asset: UpdateAsset {
                name: format!("nginiz-ed-{version}-windows-x64-setup.exe"),
                size: installer.len() as u64,
                sha256: sha256_hex(installer),
            },
        }
    }

    fn release_from_manifest(
        downloads: &mut Vec<(String, Vec<u8>)>,
        channel: &str,
        manifest: &UpdateManifest,
        signature: &[u8],
        installer_url: &str,
    ) -> serde_json::Value {
        let manifest_path = format!(
            "/manifests/{}-{}/nginiz-update.json",
            manifest.version, manifest.build_number
        );
        let signature_path = format!(
            "/manifests/{}-{}/nginiz-update.json.sig",
            manifest.version, manifest.build_number
        );
        let manifest_bytes = serde_json::to_vec(manifest).unwrap();
        downloads.push((manifest_path.clone(), manifest_bytes.clone()));
        downloads.push((signature_path.clone(), signature.to_vec()));
        let assets = vec![
            serde_json::json!({
                "name": NGINIZ_UPDATE_MANIFEST_ASSET,
                "size": manifest_bytes.len(),
                "browser_download_url": format!("https://downloads.test{manifest_path}"),
            }),
            serde_json::json!({
                "name": NGINIZ_UPDATE_SIGNATURE_ASSET,
                "size": signature.len(),
                "browser_download_url": format!("https://downloads.test{signature_path}"),
            }),
            serde_json::json!({
                "name": manifest.asset.name,
                "size": manifest.asset.size,
                "browser_download_url": installer_url,
            }),
        ];
        serde_json::json!({
            "tag_name": manifest.tag,
            "prerelease": channel == "dev",
            "draft": false,
            "assets": assets,
        })
    }

    fn valid_release(
        downloads: &mut Vec<(String, Vec<u8>)>,
        channel: &str,
        version: &str,
        build_number: u64,
        installer: &[u8],
        installer_url: &str,
        signature: &[u8],
    ) -> serde_json::Value {
        let manifest = test_manifest(channel, version, build_number, installer);
        release_from_manifest(downloads, channel, &manifest, signature, installer_url)
    }

    fn remove_release_asset(release: &mut serde_json::Value, name: &str) {
        release["assets"]
            .as_array_mut()
            .unwrap()
            .retain(|asset| asset["name"] != name);
    }

    fn fake_github_client(
        releases: serde_json::Value,
        downloads: Vec<(String, Vec<u8>)>,
    ) -> Arc<HttpClientWithUrl> {
        let releases_body = serde_json::to_vec(&releases).unwrap();
        FakeHttpClient::create(move |request| {
            let path = request.uri().path().to_string();
            let host = request.uri().host().unwrap_or_default().to_string();
            let response_body = if host == "api.github.com" && path == "/repos/test/repo/releases" {
                Some(releases_body.clone())
            } else {
                downloads
                    .iter()
                    .find(|(download_path, _)| download_path == &path)
                    .map(|(_, body)| body.clone())
            };
            async move {
                match response_body {
                    Some(body) => Ok(Response::builder().status(200).body(body.into()).unwrap()),
                    None => Ok(Response::builder()
                        .status(404)
                        .body(Vec::new().into())
                        .unwrap()),
                }
            }
        })
    }

    #[test]
    fn fork_manifest_selection_prefers_highest_build_then_version() {
        let mut downloads = Vec::new();
        let mut releases = Vec::new();
        for (version, build_number) in [
            ("1.32.1-dev.42", 42_u64),
            ("1.32.1-dev.100", 100),
            ("1.33.0-dev.100", 100),
            ("1.32.1-dev.99", 99),
        ] {
            let installer_url = format!("https://downloads.test/installers/{version}.exe");
            releases.push(valid_release(
                &mut downloads,
                "dev",
                version,
                build_number,
                TEST_INSTALLER,
                &installer_url,
                TEST_SIGNATURE,
            ));
        }
        let client = fake_github_client(serde_json::Value::Array(releases), downloads);
        let verified = smol::block_on(fetch_latest_verified_manifest_with(
            &client,
            "test/repo",
            UpdateChannel::Dev,
            test_manifest_verifier,
        ))
        .unwrap();
        assert_eq!(verified.manifest.build_number, 100);
        assert_eq!(verified.manifest.version, "1.33.0-dev.100");
        assert_eq!(
            serde_json::from_slice::<UpdateManifest>(&verified.manifest_bytes)
                .unwrap()
                .version,
            "1.33.0-dev.100"
        );
        assert_eq!(verified.signature, TEST_SIGNATURE);
        assert!(
            verified
                .download_url
                .ends_with("/installers/1.33.0-dev.100.exe")
        );
    }

    #[test]
    fn fork_manifest_selection_skips_invalid_candidates_and_falls_back() {
        let mut downloads = Vec::new();
        let mut releases = Vec::new();

        let mut missing_manifest = valid_release(
            &mut downloads,
            "dev",
            "1.35.0-dev.300",
            300,
            TEST_INSTALLER,
            "https://downloads.test/installers/1.35.0-dev.300.exe",
            TEST_SIGNATURE,
        );
        remove_release_asset(&mut missing_manifest, NGINIZ_UPDATE_MANIFEST_ASSET);
        releases.push(missing_manifest);

        let mut missing_signature = valid_release(
            &mut downloads,
            "dev",
            "1.34.0-dev.250",
            250,
            TEST_INSTALLER,
            "https://downloads.test/installers/1.34.0-dev.250.exe",
            TEST_SIGNATURE,
        );
        remove_release_asset(&mut missing_signature, NGINIZ_UPDATE_SIGNATURE_ASSET);
        releases.push(missing_signature);

        releases.push(valid_release(
            &mut downloads,
            "dev",
            "1.33.0-dev.200",
            200,
            TEST_INSTALLER,
            "https://downloads.test/installers/1.33.0-dev.200.exe",
            b"invalid-signature",
        ));

        let mut inconsistent_manifest = test_manifest("dev", "1.32.1-dev.180", 180, TEST_INSTALLER);
        inconsistent_manifest.build_number = 181;
        releases.push(release_from_manifest(
            &mut downloads,
            "dev",
            &inconsistent_manifest,
            TEST_SIGNATURE,
            "https://downloads.test/installers/1.32.1-dev.180.exe",
        ));

        releases.push(valid_release(
            &mut downloads,
            "dev",
            "1.32.1-dev.120",
            120,
            TEST_INSTALLER,
            "https://downloads.test/installers/1.32.1-dev.120.exe",
            TEST_SIGNATURE,
        ));

        let client = fake_github_client(serde_json::Value::Array(releases), downloads);
        let verified = smol::block_on(fetch_latest_verified_manifest_with(
            &client,
            "test/repo",
            UpdateChannel::Dev,
            test_manifest_verifier,
        ))
        .unwrap();
        assert_eq!(verified.manifest.build_number, 120);
        assert_eq!(verified.manifest.version, "1.32.1-dev.120");
        assert!(
            verified
                .download_url
                .ends_with("/installers/1.32.1-dev.120.exe")
        );
    }

    #[test]
    fn fork_manifest_selection_reports_error_when_all_candidates_invalid() {
        let mut downloads = Vec::new();
        let mut missing_signature = valid_release(
            &mut downloads,
            "dev",
            "1.32.1-dev.10",
            10,
            TEST_INSTALLER,
            "https://downloads.test/installers/1.32.1-dev.10.exe",
            TEST_SIGNATURE,
        );
        remove_release_asset(&mut missing_signature, NGINIZ_UPDATE_SIGNATURE_ASSET);
        let bad_signature = valid_release(
            &mut downloads,
            "dev",
            "1.32.1-dev.11",
            11,
            TEST_INSTALLER,
            "https://downloads.test/installers/1.32.1-dev.11.exe",
            b"invalid-signature",
        );
        let client = fake_github_client(
            serde_json::Value::Array(vec![missing_signature, bad_signature]),
            downloads,
        );
        let error = smol::block_on(fetch_latest_verified_manifest_with(
            &client,
            "test/repo",
            UpdateChannel::Dev,
            test_manifest_verifier,
        ))
        .unwrap_err();
        let message = format!("{error:#}");
        assert!(message.contains("no valid published release found for the dev channel"));
        assert!(message.contains("nginiz-dev-v1.32.1-dev.10"));
        assert!(message.contains("nginiz-dev-v1.32.1-dev.11"));
    }

    #[test]
    fn fork_manifest_production_verification_rejects_untrusted_signature() {
        let mut downloads = Vec::new();
        let release = valid_release(
            &mut downloads,
            "dev",
            "1.32.1-dev.12",
            12,
            TEST_INSTALLER,
            "https://downloads.test/installers/1.32.1-dev.12.exe",
            &[0_u8; 64],
        );
        let client = fake_github_client(serde_json::Value::Array(vec![release]), downloads);
        let error = smol::block_on(fetch_latest_verified_manifest(
            &client,
            "test/repo",
            UpdateChannel::Dev,
        ))
        .unwrap_err();
        let message = format!("{error:#}");
        assert!(message.contains("no valid published release found"));
        assert!(message.contains("update manifest signature verification failed"));
    }

    #[test]
    fn fork_manifest_validation_rejects_channel_build_and_version_mismatch() {
        let valid = test_manifest("dev", "1.32.1-dev.42", 42, TEST_INSTALLER);
        let release = GithubRelease {
            tag_name: valid.tag.clone(),
            prerelease: true,
            draft: false,
            assets: Vec::new(),
        };
        validate_manifest(&valid, UpdateChannel::Dev, &release).unwrap();

        let stable = test_manifest("stable", "1.32.1-stable.7", 7, TEST_INSTALLER);
        let stable_release = GithubRelease {
            tag_name: stable.tag.clone(),
            prerelease: false,
            draft: false,
            assets: Vec::new(),
        };
        validate_manifest(&stable, UpdateChannel::Stable, &stable_release).unwrap();
        assert!(validate_manifest(&stable, UpdateChannel::Dev, &stable_release).is_err());

        let invalid_versions = [
            "1.32.1-stable.42",
            "1.32.1-dev.41",
            "1.32.1-dev.042",
            "1.32.1-dev.0",
            "1.32.1-dev.42.extra",
            "1.32.1-rc.42",
            "1.32.1-dev.42+dev.abc",
            "1.32.1-dev",
            "not-a-version",
        ];
        for version in invalid_versions {
            let mut manifest = valid.clone();
            manifest.version = version.to_string();
            assert!(
                validate_manifest(&manifest, UpdateChannel::Dev, &release).is_err(),
                "version {version} should be rejected"
            );
        }

        let mut channel_mismatch = valid.clone();
        channel_mismatch.channel = "stable".to_string();
        assert!(validate_manifest(&channel_mismatch, UpdateChannel::Dev, &release).is_err());

        let mut build_mismatch = valid.clone();
        build_mismatch.build_number = 43;
        assert!(validate_manifest(&build_mismatch, UpdateChannel::Dev, &release).is_err());

        let mut tag_mismatch = valid.clone();
        tag_mismatch.tag = "nginiz-dev-v1.32.1-dev.41".to_string();
        assert!(validate_manifest(&tag_mismatch, UpdateChannel::Dev, &release).is_err());
    }

    #[test]
    fn fork_release_version_parser_rejects_malformed_suffixes() {
        for version in [
            "1.32.1-dev.0",
            "1.32.1-dev.042",
            "1.32.1-dev.42.extra",
            "1.32.1-rc.42",
            "1.32.1-dev",
        ] {
            let parsed = Version::parse(version).ok();
            assert!(
                parsed.as_ref().and_then(channel_build_number).is_none(),
                "{version} must not be parsed as a release build"
            );
        }
    }

    #[test]
    fn fork_release_notes_url_points_to_nginized_github_release() {
        let dev: Version = "1.32.1-dev.42+dev.abcdef".parse().unwrap();
        assert_eq!(
            fork_release_notes_url("Ethan-Fung/nginiz-ed", UpdateChannel::Dev, &dev),
            "https://github.com/Ethan-Fung/nginiz-ed/releases/tag/nginiz-dev-v1.32.1-dev.42"
        );
        let stable: Version = "1.32.1-stable.7".parse().unwrap();
        assert_eq!(
            fork_release_notes_url("Ethan-Fung/nginiz-ed", UpdateChannel::Stable, &stable),
            "https://github.com/Ethan-Fung/nginiz-ed/releases/tag/nginiz-stable-v1.32.1-stable.7"
        );
        let legacy: Version = "1.32.0+dev.abcdef".parse().unwrap();
        let legacy_url =
            fork_release_notes_url("Ethan-Fung/nginiz-ed", UpdateChannel::Dev, &legacy);
        assert_eq!(
            legacy_url,
            "https://github.com/Ethan-Fung/nginiz-ed/releases"
        );
        for url in [
            fork_release_notes_url("Ethan-Fung/nginiz-ed", UpdateChannel::Dev, &dev),
            fork_release_notes_url("Ethan-Fung/nginiz-ed", UpdateChannel::Stable, &stable),
            legacy_url,
        ] {
            assert!(!url.contains("zed-industries"));
            assert!(!url.contains("delta.dev"));
            assert!(!url.contains("zed.dev"));
        }
    }

    struct AlwaysPendingReader;

    impl AsyncRead for AlwaysPendingReader {
        fn poll_read(
            self: Pin<&mut Self>,
            _cx: &mut TaskContext<'_>,
            _buf: &mut [u8],
        ) -> Poll<std::io::Result<usize>> {
            Poll::Pending
        }
    }

    struct PartialThenPendingReader {
        data: Option<Vec<u8>>,
    }

    impl AsyncRead for PartialThenPendingReader {
        fn poll_read(
            mut self: Pin<&mut Self>,
            _cx: &mut TaskContext<'_>,
            buf: &mut [u8],
        ) -> Poll<std::io::Result<usize>> {
            if let Some(data) = self.data.take() {
                let bytes_read = data.len().min(buf.len());
                buf[..bytes_read].copy_from_slice(&data[..bytes_read]);
                if bytes_read < data.len() {
                    self.data = Some(data[bytes_read..].to_vec());
                }
                Poll::Ready(Ok(bytes_read))
            } else {
                Poll::Pending
            }
        }
    }

    fn immediate_timeout_policy(
        max_attempts: u32,
        request_timeout: Duration,
        idle_read_timeout: Duration,
        initial_retry_backoff: Duration,
        auto_ready_timeouts: &[Duration],
    ) -> (DownloadPolicy, Arc<Mutex<Vec<Duration>>>) {
        let sleeps = Arc::new(Mutex::new(Vec::new()));
        let sleep_log = sleeps.clone();
        let auto_ready_timeouts = auto_ready_timeouts.to_vec();
        let policy = DownloadPolicy {
            request_timeout,
            idle_read_timeout,
            max_attempts,
            initial_retry_backoff,
            sleep: Arc::new(move |duration| {
                let sleep_log = sleep_log.clone();
                let resolves_immediately = auto_ready_timeouts.contains(&duration);
                Box::pin(async move {
                    if resolves_immediately {
                        sleep_log.lock().unwrap().push(duration);
                    } else {
                        std::future::pending::<()>().await;
                    }
                })
            }),
        };
        (policy, sleeps)
    }

    #[test]
    fn download_retry_backoff_doubles_and_saturates() {
        let initial = Duration::from_millis(100);
        assert_eq!(retry_backoff(initial, 1), Duration::from_millis(100));
        assert_eq!(retry_backoff(initial, 2), Duration::from_millis(200));
        assert_eq!(retry_backoff(initial, 3), Duration::from_millis(400));
        assert_eq!(
            retry_backoff(initial, 1_000),
            initial.saturating_mul(1 << 31)
        );
    }

    #[test]
    fn download_release_retries_transient_error_and_replaces_target_atomically() {
        let attempts = Arc::new(AtomicUsize::new(0));
        let handler_attempts = attempts.clone();
        let client = FakeHttpClient::create(move |_request| {
            let attempt = handler_attempts.fetch_add(1, Ordering::SeqCst);
            async move {
                if attempt == 0 {
                    return Err(anyhow::anyhow!("simulated transient download failure"));
                }
                Ok(Response::builder()
                    .status(200)
                    .header(
                        http_client::http::header::CONTENT_LENGTH,
                        TEST_INSTALLER.len().to_string(),
                    )
                    .body(TEST_INSTALLER.into())
                    .unwrap())
            }
        });
        let temp_dir = tempdir().unwrap();
        let target_path = temp_dir.path().join("Zed.exe");
        std::fs::write(&target_path, b"old-installer").unwrap();
        let backoff = Duration::from_millis(7);
        let (policy, sleeps) = immediate_timeout_policy(
            3,
            Duration::from_secs(5),
            Duration::from_secs(2),
            backoff,
            &[backoff],
        );
        let progress = Arc::new(Mutex::new(Vec::<f32>::new()));
        let progress_handle = progress.clone();
        let release = ReleaseAsset {
            version: "1.32.1-dev.5".to_string(),
            url: "https://downloads.test/installers/1.32.1-dev.5.exe".to_string(),
        };
        smol::block_on(download_release_with_policy(
            &target_path,
            release,
            client,
            move |fraction| {
                if let Some(fraction) = fraction {
                    progress_handle.lock().unwrap().push(fraction);
                }
            },
            policy,
        ))
        .unwrap();

        assert_eq!(attempts.load(Ordering::SeqCst), 2);
        assert_eq!(std::fs::read(&target_path).unwrap(), TEST_INSTALLER);
        assert_eq!(*sleeps.lock().unwrap(), vec![backoff]);
        let entries: Vec<String> = std::fs::read_dir(temp_dir.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(entries, vec!["Zed.exe".to_string()]);
        assert_eq!(progress.lock().unwrap().last().copied(), Some(1.0));
    }

    #[test]
    fn download_release_times_out_stalled_body_with_bounded_retries() {
        let attempts = Arc::new(AtomicUsize::new(0));
        let handler_attempts = attempts.clone();
        let client = FakeHttpClient::create(move |_request| {
            handler_attempts.fetch_add(1, Ordering::SeqCst);
            async move {
                Ok(Response::builder()
                    .status(200)
                    .header(http_client::http::header::CONTENT_LENGTH, "100000")
                    .body(AsyncBody::from_reader(AlwaysPendingReader))
                    .unwrap())
            }
        });
        let temp_dir = tempdir().unwrap();
        let target_path = temp_dir.path().join("Zed.exe");
        std::fs::write(&target_path, b"old-installer").unwrap();
        let idle_timeout = Duration::from_millis(250);
        let backoff = Duration::from_millis(3);
        let (policy, sleeps) = immediate_timeout_policy(
            3,
            Duration::from_secs(30),
            idle_timeout,
            backoff,
            &[idle_timeout, backoff, backoff * 2],
        );
        let release = ReleaseAsset {
            version: "1.32.1-dev.5".to_string(),
            url: "https://downloads.test/installers/1.32.1-dev.5.exe".to_string(),
        };
        let error = smol::block_on(download_release_with_policy(
            &target_path,
            release,
            client,
            |_| {},
            policy,
        ))
        .unwrap_err();
        let message = format!("{error:#}");
        assert!(message.contains("update download failed after 3 attempts"));
        assert!(message.contains("timed out waiting for update download data"));
        assert_eq!(attempts.load(Ordering::SeqCst), 3);
        assert_eq!(
            *sleeps.lock().unwrap(),
            vec![
                idle_timeout,
                backoff,
                idle_timeout,
                backoff * 2,
                idle_timeout
            ]
        );
        assert_eq!(std::fs::read(&target_path).unwrap(), b"old-installer");
        let entries: Vec<String> = std::fs::read_dir(temp_dir.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(entries, vec!["Zed.exe".to_string()]);
    }

    #[test]
    fn download_release_removes_partial_temp_file_and_keeps_target() {
        let attempts = Arc::new(AtomicUsize::new(0));
        let handler_attempts = attempts.clone();
        let client = FakeHttpClient::create(move |_request| {
            handler_attempts.fetch_add(1, Ordering::SeqCst);
            async move {
                Ok(Response::builder()
                    .status(200)
                    .header(http_client::http::header::CONTENT_LENGTH, "100000")
                    .body(AsyncBody::from_reader(PartialThenPendingReader {
                        data: Some(b"partial-download".to_vec()),
                    }))
                    .unwrap())
            }
        });
        let temp_dir = tempdir().unwrap();
        let target_path = temp_dir.path().join("Zed.exe");
        std::fs::write(&target_path, b"old-installer").unwrap();
        let idle_timeout = Duration::from_millis(89);
        let backoff = Duration::from_millis(5);
        let (policy, sleeps) = immediate_timeout_policy(
            2,
            Duration::from_secs(30),
            idle_timeout,
            backoff,
            &[idle_timeout, backoff],
        );
        let release = ReleaseAsset {
            version: "1.32.1-dev.5".to_string(),
            url: "https://downloads.test/installers/1.32.1-dev.5.exe".to_string(),
        };
        let error = smol::block_on(download_release_with_policy(
            &target_path,
            release,
            client,
            |_| {},
            policy,
        ))
        .unwrap_err();
        let message = format!("{error:#}");
        assert!(message.contains("update download failed after 2 attempts"));
        assert!(message.contains("timed out waiting for update download data"));
        assert_eq!(attempts.load(Ordering::SeqCst), 2);
        assert_eq!(
            *sleeps.lock().unwrap(),
            vec![idle_timeout, backoff, idle_timeout]
        );
        assert_eq!(std::fs::read(&target_path).unwrap(), b"old-installer");
        let entries: Vec<String> = std::fs::read_dir(temp_dir.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(entries, vec!["Zed.exe".to_string()]);
    }

    #[test]
    fn download_release_applies_request_timeout_and_retries_stalled_response() {
        let attempts = Arc::new(AtomicUsize::new(0));
        let observations = Arc::new(Mutex::new(Vec::<(Option<Duration>, bool)>::new()));
        let handler_attempts = attempts.clone();
        let handler_observations = observations.clone();
        let client = FakeHttpClient::create(move |request| {
            handler_attempts.fetch_add(1, Ordering::SeqCst);
            let timeout = request
                .extensions()
                .get::<RequestTimeout>()
                .map(|timeout| timeout.0);
            let follow_all = matches!(
                request.extensions().get::<RedirectPolicy>(),
                Some(RedirectPolicy::FollowAll)
            );
            handler_observations
                .lock()
                .unwrap()
                .push((timeout, follow_all));
            async move { std::future::pending::<anyhow::Result<Response<AsyncBody>>>().await }
        });
        let temp_dir = tempdir().unwrap();
        let target_path = temp_dir.path().join("Zed.exe");
        std::fs::write(&target_path, b"old-installer").unwrap();
        let request_timeout = Duration::from_millis(123);
        let backoff = Duration::from_millis(7);
        let (policy, sleeps) = immediate_timeout_policy(
            2,
            request_timeout,
            Duration::from_millis(456),
            backoff,
            &[request_timeout, backoff],
        );
        let release = ReleaseAsset {
            version: "1.32.1-dev.5".to_string(),
            url: "https://downloads.test/installers/1.32.1-dev.5.exe".to_string(),
        };
        let error = smol::block_on(download_release_with_policy(
            &target_path,
            release,
            client,
            |_| {},
            policy,
        ))
        .unwrap_err();
        let message = format!("{error:#}");
        assert!(message.contains("update download failed after 2 attempts"));
        assert!(message.contains("update download request timed out"));
        assert_eq!(attempts.load(Ordering::SeqCst), 2);
        assert_eq!(
            *sleeps.lock().unwrap(),
            vec![request_timeout, backoff, request_timeout]
        );
        let observations = observations.lock().unwrap();
        assert_eq!(observations.len(), 2);
        for (timeout, follow_all) in observations.iter() {
            assert_eq!(*timeout, Some(request_timeout));
            assert!(*follow_all);
        }
        assert_eq!(std::fs::read(&target_path).unwrap(), b"old-installer");
        let entries: Vec<String> = std::fs::read_dir(temp_dir.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(entries, vec!["Zed.exe".to_string()]);
    }

    pub(super) struct InstallOverride(pub Rc<dyn Fn(&Path, &AsyncApp) -> Result<Option<PathBuf>>>);
    impl Global for InstallOverride {}

    pub(super) type ForkInstallFuture =
        Pin<Box<dyn Future<Output = Result<Option<PathBuf>>> + 'static>>;
    pub(super) struct ForkInstallOverride(pub Rc<dyn Fn(&Path, &AsyncApp) -> ForkInstallFuture>);
    impl Global for ForkInstallOverride {}

    #[gpui::test]
    fn test_auto_update_defaults_to_true(cx: &mut TestAppContext) {
        cx.update(|cx| {
            let mut store = SettingsStore::new(cx, &settings::default_settings());
            store
                .set_default_settings(&default_settings(), cx)
                .expect("Unable to set default settings");
            store
                .set_user_settings("{}", cx)
                .expect("Unable to set user settings");
            cx.set_global(store);
            assert!(AutoUpdateSetting::get_global(cx).0);
        });
    }

    #[gpui::test]
    async fn test_auto_update_downloads(cx: &mut TestAppContext) {
        cx.background_executor.allow_parking();
        zlog::init_test();
        let release_available = Arc::new(AtomicBool::new(false));

        let (dmg_tx, dmg_rx) = oneshot::channel::<String>();

        cx.update(|cx| {
            settings::init(cx);

            let current_version = semver::Version::new(0, 100, 0);
            release_channel::init_test(current_version, ReleaseChannel::Stable, cx);

            let clock = Arc::new(FakeSystemClock::new());
            let release_available = Arc::clone(&release_available);
            let dmg_rx = Arc::new(parking_lot::Mutex::new(Some(dmg_rx)));
            let fake_client_http = FakeHttpClient::create(move |req| {
                let release_available = release_available.load(atomic::Ordering::Relaxed);
                let dmg_rx = dmg_rx.clone();
                async move {
                if req.uri().path() == "/releases/stable/latest/asset" {
                    if release_available {
                        return Ok(Response::builder().status(200).body(
                            r#"{"version":"0.100.1","url":"https://test.example/new-download"}"#.into()
                        ).unwrap());
                    } else {
                        return Ok(Response::builder().status(200).body(
                            r#"{"version":"0.100.0","url":"https://test.example/old-download"}"#.into()
                        ).unwrap());
                    }
                } else if req.uri().path() == "/new-download" {
                    return Ok(Response::builder().status(200).body({
                        let dmg_rx = dmg_rx.lock().take().unwrap();
                        dmg_rx.await.unwrap().into()
                    }).unwrap());
                }
                Ok(Response::builder().status(404).body("".into()).unwrap())
                }
            });
            let client = Client::new(clock, fake_client_http, cx);
            crate::init(client, cx);
        });

        let auto_updater = cx.update(|cx| AutoUpdater::get(cx).expect("auto updater should exist"));

        cx.background_executor.run_until_parked();

        auto_updater.read_with(cx, |updater, _| {
            assert_eq!(updater.status(), AutoUpdateStatus::Idle);
            assert_eq!(updater.current_version(), semver::Version::new(0, 100, 0));
        });

        release_available.store(true, atomic::Ordering::SeqCst);
        cx.background_executor.advance_clock(POLL_INTERVAL);
        cx.background_executor.run_until_parked();

        loop {
            cx.background_executor.timer(Duration::from_millis(0)).await;
            cx.run_until_parked();
            let status = auto_updater.read_with(cx, |updater, _| updater.status());
            if !matches!(status, AutoUpdateStatus::Idle) {
                break;
            }
        }
        let status = auto_updater.read_with(cx, |updater, _| updater.status());
        assert_eq!(
            status,
            AutoUpdateStatus::Downloading {
                version: semver::Version::new(0, 100, 1),
                progress: None,
            }
        );

        dmg_tx.send("<fake-zed-update>".to_owned()).unwrap();

        let tmp_dir = Arc::new(tempdir().unwrap());

        cx.update(|cx| {
            let tmp_dir = tmp_dir.clone();
            cx.set_global(InstallOverride(Rc::new(move |target_path, _cx| {
                let tmp_dir = tmp_dir.clone();
                let dest_path = tmp_dir.path().join("zed");
                std::fs::copy(&target_path, &dest_path)?;
                Ok(Some(dest_path))
            })));
        });

        loop {
            cx.background_executor.timer(Duration::from_millis(0)).await;
            cx.run_until_parked();
            let status = auto_updater.read_with(cx, |updater, _| updater.status());
            if !matches!(status, AutoUpdateStatus::Downloading { .. }) {
                break;
            }
        }
        let status = auto_updater.read_with(cx, |updater, _| updater.status());
        assert_eq!(
            status,
            AutoUpdateStatus::Updated {
                version: semver::Version::new(0, 100, 1)
            }
        );
        let will_restart = cx.expect_restart();
        cx.update(|cx| cx.restart());
        let (path, arguments) = will_restart.await.unwrap();
        assert!(arguments.is_empty());
        let path = path.unwrap();
        assert_eq!(path, tmp_dir.path().join("zed"));
        assert_eq!(std::fs::read_to_string(path).unwrap(), "<fake-zed-update>");
    }

    #[gpui::test]
    async fn test_download_release_reports_progress(cx: &mut TestAppContext) {
        cx.background_executor.allow_parking();

        let body = vec![0u8; 20_000];
        let content_length = body.len();

        let client = FakeHttpClient::create(move |_req| {
            let body = body.clone();
            async move {
                Ok(Response::builder()
                    .status(200)
                    .header(
                        http_client::http::header::CONTENT_LENGTH,
                        body.len().to_string(),
                    )
                    .body(body.into())
                    .unwrap())
            }
        });

        let temp_dir = tempdir().unwrap();
        let target_path = temp_dir.path().join("zed-download");
        let release = ReleaseAsset {
            version: "1.0.0".to_string(),
            url: "https://test.example/download".to_string(),
        };

        let reported = Rc::new(std::cell::RefCell::new(Vec::<f32>::new()));
        download_release(&target_path, release, client, {
            let reported = reported.clone();
            move |fraction| {
                if let Some(fraction) = fraction {
                    reported.borrow_mut().push(fraction);
                }
            }
        })
        .await
        .unwrap();

        let reported = reported.borrow();
        assert!(
            reported.len() >= 2,
            "expected progress to be reported across multiple reads, got {reported:?}"
        );
        assert_eq!(
            reported.last().copied(),
            Some(1.0),
            "download should finish at 100%"
        );
        for fraction in reported.iter() {
            assert!(
                (0.0..=1.0).contains(fraction),
                "progress {fraction} out of range"
            );
        }
        for pair in reported.windows(2) {
            assert!(
                pair[0] <= pair[1],
                "progress must not decrease: {reported:?}"
            );
        }

        let downloaded_len = std::fs::metadata(&target_path).unwrap().len();
        assert_eq!(downloaded_len, content_length as u64);
    }

    #[gpui::test]
    async fn test_download_release_without_content_length_reports_no_progress(
        cx: &mut TestAppContext,
    ) {
        cx.background_executor.allow_parking();

        let body = vec![0u8; 20_000];
        let content_length = body.len();

        let client = FakeHttpClient::create(move |_req| {
            let body = body.clone();
            async move { Ok(Response::builder().status(200).body(body.into()).unwrap()) }
        });

        let temp_dir = tempdir().unwrap();
        let target_path = temp_dir.path().join("zed-download");
        let release = ReleaseAsset {
            version: "1.0.0".to_string(),
            url: "https://test.example/download".to_string(),
        };

        let reported = Rc::new(std::cell::RefCell::new(Vec::<Option<f32>>::new()));
        download_release(&target_path, release, client, {
            let reported = reported.clone();
            move |fraction| {
                reported.borrow_mut().push(fraction);
            }
        })
        .await
        .unwrap();

        assert!(
            reported.borrow().is_empty(),
            "progress should not be reported when the total size is unknown, got {:?}",
            reported.borrow()
        );

        let downloaded_len = std::fs::metadata(&target_path).unwrap().len();
        assert_eq!(downloaded_len, content_length as u64);
    }

    #[test]
    fn test_stable_does_not_update_when_fetched_version_is_not_higher() {
        let release_channel = ReleaseChannel::Stable;
        let app_commit_sha = Ok(Some("a".to_string()));
        let installed_version = semver::Version::new(1, 0, 0);
        let status = AutoUpdateStatus::Idle;
        let fetched_version = semver::Version::new(1, 0, 0);

        let newer_version = AutoUpdater::check_if_fetched_version_is_newer(
            release_channel,
            app_commit_sha,
            installed_version,
            fetched_version.to_string(),
            status,
        );

        assert_eq!(newer_version.unwrap(), None);
    }

    #[test]
    fn test_stable_does_update_when_fetched_version_is_higher() {
        let release_channel = ReleaseChannel::Stable;
        let app_commit_sha = Ok(Some("a".to_string()));
        let installed_version = semver::Version::new(1, 0, 0);
        let status = AutoUpdateStatus::Idle;
        let fetched_version = semver::Version::new(1, 0, 1);

        let newer_version = AutoUpdater::check_if_fetched_version_is_newer(
            release_channel,
            app_commit_sha,
            installed_version,
            fetched_version.to_string(),
            status,
        );

        assert_eq!(newer_version.unwrap(), Some(fetched_version));
    }

    #[test]
    fn test_stable_does_not_update_when_fetched_version_is_not_higher_than_cached() {
        let release_channel = ReleaseChannel::Stable;
        let app_commit_sha = Ok(Some("a".to_string()));
        let installed_version = semver::Version::new(1, 0, 0);
        let status = AutoUpdateStatus::Updated {
            version: semver::Version::new(1, 0, 1),
        };
        let fetched_version = semver::Version::new(1, 0, 1);

        let newer_version = AutoUpdater::check_if_fetched_version_is_newer(
            release_channel,
            app_commit_sha,
            installed_version,
            fetched_version.to_string(),
            status,
        );

        assert_eq!(newer_version.unwrap(), None);
    }

    #[test]
    fn test_stable_does_update_when_fetched_version_is_higher_than_cached() {
        let release_channel = ReleaseChannel::Stable;
        let app_commit_sha = Ok(Some("a".to_string()));
        let installed_version = semver::Version::new(1, 0, 0);
        let status = AutoUpdateStatus::Updated {
            version: semver::Version::new(1, 0, 1),
        };
        let fetched_version = semver::Version::new(1, 0, 2);

        let newer_version = AutoUpdater::check_if_fetched_version_is_newer(
            release_channel,
            app_commit_sha,
            installed_version,
            fetched_version.to_string(),
            status,
        );

        assert_eq!(newer_version.unwrap(), Some(fetched_version));
    }

    #[test]
    fn test_nightly_does_not_update_when_fetched_sha_is_same() {
        let release_channel = ReleaseChannel::Nightly;
        let app_commit_sha = Ok(Some("a".to_string()));
        let mut installed_version = semver::Version::new(1, 0, 0);
        installed_version.build = semver::BuildMetadata::new("a").unwrap();
        let status = AutoUpdateStatus::Idle;
        let fetched_version = "1.0.0+a".to_string();

        let newer_version = AutoUpdater::check_if_fetched_version_is_newer(
            release_channel,
            app_commit_sha,
            installed_version,
            fetched_version,
            status,
        );

        assert_eq!(newer_version.unwrap(), None);
    }

    #[test]
    fn test_nightly_does_update_when_fetched_sha_is_not_same() {
        let release_channel = ReleaseChannel::Nightly;
        let app_commit_sha = Ok(Some("a".to_string()));
        let installed_version = semver::Version::new(1, 0, 0);
        let status = AutoUpdateStatus::Idle;
        let fetched_version = "1.0.0+b".to_string();

        let newer_version = AutoUpdater::check_if_fetched_version_is_newer(
            release_channel,
            app_commit_sha,
            installed_version,
            fetched_version.clone(),
            status,
        );

        assert_eq!(
            newer_version.unwrap(),
            Some(fetched_version.parse().unwrap())
        );
    }

    #[test]
    fn test_nightly_does_not_update_when_fetched_version_is_same_as_cached() {
        let release_channel = ReleaseChannel::Nightly;
        let app_commit_sha = Ok(Some("a".to_string()));
        let mut installed_version = semver::Version::new(1, 0, 0);
        installed_version.build = semver::BuildMetadata::new("a").unwrap();
        let status = AutoUpdateStatus::Updated {
            version: "1.0.0+b".parse().unwrap(),
        };
        let fetched_version = "1.0.0+b".to_string();

        let newer_version = AutoUpdater::check_if_fetched_version_is_newer(
            release_channel,
            app_commit_sha,
            installed_version,
            fetched_version,
            status,
        );

        assert_eq!(newer_version.unwrap(), None);
    }

    #[test]
    fn test_nightly_does_update_when_fetched_sha_is_not_same_as_cached() {
        let release_channel = ReleaseChannel::Nightly;
        let app_commit_sha = Ok(Some("a".to_string()));
        let mut installed_version = semver::Version::new(1, 0, 0);
        installed_version.build = semver::BuildMetadata::new("a").unwrap();
        let status = AutoUpdateStatus::Updated {
            version: "1.0.0+b".parse().unwrap(),
        };
        let fetched_version = "1.0.0+c".to_string();

        let newer_version = AutoUpdater::check_if_fetched_version_is_newer(
            release_channel,
            app_commit_sha,
            installed_version,
            fetched_version.clone(),
            status,
        );

        assert_eq!(
            newer_version.unwrap(),
            Some(fetched_version.parse().unwrap())
        );
    }

    #[test]
    fn test_nightly_does_not_redownload_after_updating_to_fetched_version() {
        let release_channel = ReleaseChannel::Nightly;
        let installed_version = semver::Version::new(1, 0, 0);
        let fetched_version = "1.0.0+nightly.b".to_string();

        let newer_version = AutoUpdater::check_if_fetched_version_is_newer(
            release_channel,
            Ok(Some("a".to_string())),
            installed_version.clone(),
            fetched_version.clone(),
            AutoUpdateStatus::Idle,
        )
        .unwrap()
        .expect("a newer nightly version should be available");

        let next_check = AutoUpdater::check_if_fetched_version_is_newer(
            release_channel,
            Ok(Some("a".to_string())),
            installed_version,
            fetched_version,
            AutoUpdateStatus::Updated {
                version: newer_version,
            },
        );

        assert_eq!(next_check.unwrap(), None);
    }

    #[test]
    fn test_nightly_does_update_when_installed_versions_sha_cannot_be_retrieved() {
        let release_channel = ReleaseChannel::Nightly;
        let app_commit_sha = Ok(None);
        let installed_version = semver::Version::new(1, 0, 0);
        let status = AutoUpdateStatus::Idle;
        let fetched_version = "1.0.0+a".to_string();

        let newer_version = AutoUpdater::check_if_fetched_version_is_newer(
            release_channel,
            app_commit_sha,
            installed_version,
            fetched_version.clone(),
            status,
        );

        assert_eq!(
            newer_version.unwrap(),
            Some(fetched_version.parse().unwrap())
        );
    }

    #[test]
    fn test_nightly_does_not_update_when_cached_update_is_same_as_fetched_and_installed_versions_sha_cannot_be_retrieved()
     {
        let release_channel = ReleaseChannel::Nightly;
        let app_commit_sha = Ok(None);
        let installed_version = semver::Version::new(1, 0, 0);
        let status = AutoUpdateStatus::Updated {
            version: "1.0.0+b".parse().unwrap(),
        };
        let fetched_version = "1.0.0+b".to_string();

        let newer_version = AutoUpdater::check_if_fetched_version_is_newer(
            release_channel,
            app_commit_sha,
            installed_version,
            fetched_version,
            status,
        );

        assert_eq!(newer_version.unwrap(), None);
    }

    #[test]
    fn test_nightly_does_update_when_cached_update_is_not_same_as_fetched_and_installed_versions_sha_cannot_be_retrieved()
     {
        let release_channel = ReleaseChannel::Nightly;
        let app_commit_sha = Ok(None);
        let installed_version = semver::Version::new(1, 0, 0);
        let status = AutoUpdateStatus::Updated {
            version: "1.0.0+b".parse().unwrap(),
        };
        let fetched_version = "1.0.0+c".to_string();

        let newer_version = AutoUpdater::check_if_fetched_version_is_newer(
            release_channel,
            app_commit_sha,
            installed_version,
            fetched_version.clone(),
            status,
        );

        assert_eq!(
            newer_version.unwrap(),
            Some(fetched_version.parse().unwrap())
        );
    }

    #[test]
    fn staged_update_checkpoint_requires_signed_matching_channel_and_marker() {
        let temp_dir = tempdir().unwrap();
        let updates_dir = temp_dir.path().join("updates");
        std::fs::create_dir_all(&updates_dir).unwrap();
        let manifest = test_manifest("dev", "1.32.1-dev.5", 5, TEST_INSTALLER);
        let manifest_bytes = serde_json::to_vec(&manifest).unwrap();
        smol::block_on(write_staged_update_checkpoint(
            &updates_dir,
            &manifest_bytes,
            TEST_SIGNATURE,
        ))
        .unwrap();

        assert_eq!(
            validate_staged_update_with(&updates_dir, UpdateChannel::Dev, test_manifest_verifier)
                .unwrap(),
            None
        );

        let marker_path = updates_dir.join(STAGED_UPDATE_MARKER_FILE);
        std::fs::write(&marker_path, "1.32.1-dev.5\r\n").unwrap();
        let expected = PendingUpdate {
            channel: UpdateChannel::Dev,
            version: "1.32.1-dev.5".parse().unwrap(),
        };
        assert_eq!(
            validate_staged_update_with(&updates_dir, UpdateChannel::Dev, test_manifest_verifier)
                .unwrap(),
            Some(expected)
        );

        let error = validate_staged_update_with(
            &updates_dir,
            UpdateChannel::Stable,
            test_manifest_verifier,
        )
        .unwrap_err();
        assert!(format!("{error:#}").contains("does not match current channel"));

        std::fs::write(&marker_path, "1.32.1-dev.6\r\n").unwrap();
        let error =
            validate_staged_update_with(&updates_dir, UpdateChannel::Dev, test_manifest_verifier)
                .unwrap_err();
        assert!(format!("{error:#}").contains("marker version"));
        std::fs::write(&marker_path, "1.32.1-dev.5\r\n").unwrap();

        let error = validate_staged_update(&updates_dir, UpdateChannel::Dev).unwrap_err();
        assert!(format!("{error:#}").contains("signature verification failed"));

        let mut channel_mismatch = manifest.clone();
        channel_mismatch.channel = "stable".to_string();
        let mut build_mismatch = manifest.clone();
        build_mismatch.build_number = 6;
        let mut tag_mismatch = manifest.clone();
        tag_mismatch.tag = "nginiz-dev-v1.32.1-dev.6".to_string();
        let mut metadata_version = manifest.clone();
        metadata_version.version = "1.32.1-dev.5+meta".to_string();
        for (invalid, expected_error) in [
            (
                channel_mismatch,
                "version channel does not match checkpoint channel",
            ),
            (
                build_mismatch,
                "version build number does not match checkpoint build_number",
            ),
            (tag_mismatch, "tag does not match channel and version"),
            (metadata_version, "must not include build metadata"),
        ] {
            smol::block_on(write_staged_update_checkpoint(
                &updates_dir,
                &serde_json::to_vec(&invalid).unwrap(),
                TEST_SIGNATURE,
            ))
            .unwrap();
            std::fs::write(&marker_path, &invalid.version).unwrap();
            let error = validate_staged_update_with(
                &updates_dir,
                UpdateChannel::Dev,
                test_manifest_verifier,
            )
            .unwrap_err();
            assert!(
                format!("{error:#}").contains(expected_error),
                "unexpected error for invalid staged manifest: {error:#}"
            );
        }

        let marker_only_dir = temp_dir.path().join("marker-only");
        std::fs::create_dir_all(&marker_only_dir).unwrap();
        std::fs::write(
            marker_only_dir.join(STAGED_UPDATE_MARKER_FILE),
            "1.32.1-dev.5\r\n",
        )
        .unwrap();
        let error = validate_staged_update_with(
            &marker_only_dir,
            UpdateChannel::Dev,
            test_manifest_verifier,
        )
        .unwrap_err();
        assert!(format!("{error:#}").contains("missing trusted checkpoint"));
        let apply_error = smol::block_on(apply_staged_update_if_authorized(
            &marker_only_dir,
            UpdateChannel::Dev,
        ))
        .unwrap_err();
        assert!(format!("{apply_error:#}").contains("missing trusted checkpoint"));

        let unsigned_dir = temp_dir.path().join("unsigned");
        std::fs::create_dir_all(&unsigned_dir).unwrap();
        std::fs::write(
            unsigned_dir.join(STAGED_UPDATE_MANIFEST_FILE),
            &manifest_bytes,
        )
        .unwrap();
        std::fs::write(
            unsigned_dir.join(STAGED_UPDATE_MARKER_FILE),
            "1.32.1-dev.5\r\n",
        )
        .unwrap();
        let error =
            validate_staged_update_with(&unsigned_dir, UpdateChannel::Dev, test_manifest_verifier)
                .unwrap_err();
        assert!(format!("{error:#}").contains("missing checkpoint signature"));
    }

    #[cfg(target_os = "windows")]
    fn gpui_timeout_policy(
        cx: &TestAppContext,
        max_attempts: u32,
        request_timeout: Duration,
        idle_read_timeout: Duration,
        initial_retry_backoff: Duration,
    ) -> DownloadPolicy {
        let executor = cx.background_executor.clone();
        DownloadPolicy {
            request_timeout,
            idle_read_timeout,
            max_attempts,
            initial_retry_backoff,
            sleep: Arc::new(move |duration| {
                let executor = executor.clone();
                Box::pin(async move {
                    executor.timer(duration).await;
                })
            }),
        }
    }

    #[cfg(target_os = "windows")]
    fn new_fork_test_updater(
        cx: &mut TestAppContext,
        current_version: &str,
        http_client: Arc<HttpClientWithUrl>,
        policy: DownloadPolicy,
        installer_dir: &Path,
    ) -> Entity<AutoUpdater> {
        let version: Version = current_version.parse().unwrap();
        let installer_dir = installer_dir.to_path_buf();
        let verifier: TestManifestVerifier = Rc::new(test_manifest_verifier);
        cx.update(|cx| {
            settings::init(cx);
            release_channel::init_test(version.clone(), ReleaseChannel::Dev, cx);
            let clock = Arc::new(FakeSystemClock::new());
            let client = Client::new(clock, http_client, cx);
            cx.new(move |cx| {
                let mut updater = AutoUpdater::new(version.clone(), client, cx);
                updater.fork_repo_override = Some("test/repo");
                updater.manifest_verifier_override = Some(verifier.clone());
                updater.download_policy_override = Some(policy.clone());
                updater.installer_dir_override = Some(installer_dir.clone());
                updater.channel = UpdateChannel::Dev;
                updater
            })
        })
    }

    #[cfg(target_os = "windows")]
    async fn pump_until(
        cx: &mut TestAppContext,
        mut condition: impl FnMut(&mut TestAppContext) -> bool,
    ) {
        for _ in 0..4_000 {
            cx.run_until_parked();
            if condition(cx) {
                return;
            }
            std::thread::sleep(Duration::from_millis(1));
            cx.background_executor.timer(Duration::from_millis(0)).await;
        }
        panic!("condition was not reached");
    }

    #[cfg(target_os = "windows")]
    #[gpui::test]
    async fn fork_download_timeout_releases_pending_poll_and_allows_retry(cx: &mut TestAppContext) {
        cx.background_executor.allow_parking();
        let build_dir = tempdir().unwrap();
        let installer_dir = build_dir.path().join("updates");
        let manifest = test_manifest("dev", "1.32.1-dev.5", 5, TEST_INSTALLER);
        let mut downloads = Vec::new();
        let release = release_from_manifest(
            &mut downloads,
            "dev",
            &manifest,
            TEST_SIGNATURE,
            "https://downloads.test/installers/dev5.exe",
        );
        let releases_body = serde_json::to_vec(&serde_json::Value::Array(vec![release])).unwrap();
        let downloads = Arc::new(downloads);
        let stall_downloads = Arc::new(AtomicBool::new(true));
        let download_attempts = Arc::new(AtomicUsize::new(0));
        let handler_downloads = downloads.clone();
        let handler_stall = stall_downloads.clone();
        let handler_attempts = download_attempts.clone();
        let http_client = FakeHttpClient::create(move |request| {
            let path = request.uri().path().to_string();
            let host = request.uri().host().unwrap_or_default().to_string();
            let stall = handler_stall.load(Ordering::SeqCst);
            let response_body = if host == "api.github.com" && path == "/repos/test/repo/releases" {
                Some(releases_body.clone())
            } else {
                handler_downloads
                    .iter()
                    .find(|(download_path, _)| download_path == &path)
                    .map(|(_, body)| body.clone())
            };
            let is_installer_request = path == "/installers/dev5.exe";
            let attempts = handler_attempts.clone();
            async move {
                if is_installer_request {
                    attempts.fetch_add(1, Ordering::SeqCst);
                    if stall {
                        return Ok(Response::builder()
                            .status(200)
                            .header(http_client::http::header::CONTENT_LENGTH, "100000")
                            .body(AsyncBody::from_reader(AlwaysPendingReader))
                            .unwrap());
                    }
                    return Ok(Response::builder()
                        .status(200)
                        .header(
                            http_client::http::header::CONTENT_LENGTH,
                            TEST_INSTALLER.len().to_string(),
                        )
                        .body(TEST_INSTALLER.into())
                        .unwrap());
                }
                match response_body {
                    Some(body) => Ok(Response::builder().status(200).body(body.into()).unwrap()),
                    None => Ok(Response::builder()
                        .status(404)
                        .body(Vec::new().into())
                        .unwrap()),
                }
            }
        });
        let idle_timeout = Duration::from_millis(250);
        let backoff = Duration::from_millis(5);
        let (policy, sleeps) = immediate_timeout_policy(
            2,
            Duration::from_secs(30),
            idle_timeout,
            backoff,
            &[idle_timeout, backoff],
        );
        let updater =
            new_fork_test_updater(cx, "1.32.1-dev.3", http_client, policy, &installer_dir);
        let install_calls = Arc::new(AtomicUsize::new(0));
        let hook_calls = install_calls.clone();
        cx.update(|cx| {
            cx.set_global(ForkInstallOverride(Rc::new(move |_path, _cx| {
                hook_calls.fetch_add(1, Ordering::SeqCst);
                Box::pin(async { Ok(Some(PathBuf::from("nginiz-helper.exe"))) })
            })));
        });

        updater.update(cx, |updater, cx| {
            updater.poll(UpdateCheckType::Manual, cx);
        });
        pump_until(cx, |cx| {
            updater.read_with(cx, |updater, _| {
                updater.pending_poll.is_none()
                    && matches!(updater.status(), AutoUpdateStatus::Errored { .. })
            })
        })
        .await;
        let status = updater.read_with(cx, |updater, _| updater.status());
        match status {
            AutoUpdateStatus::Errored { error } => {
                let message = format!("{:#}", error.as_ref());
                assert!(message.contains("update download failed after 2 attempts"));
                assert!(message.contains("timed out waiting for update download data"));
            }
            status => panic!("expected errored update, got {status:?}"),
        }
        assert_eq!(download_attempts.load(Ordering::SeqCst), 2);
        assert_eq!(
            *sleeps.lock().unwrap(),
            vec![idle_timeout, backoff, idle_timeout]
        );
        assert_eq!(install_calls.load(Ordering::SeqCst), 0);

        stall_downloads.store(false, Ordering::SeqCst);
        updater.update(cx, |updater, cx| {
            updater.poll(UpdateCheckType::Manual, cx);
        });
        pump_until(cx, |cx| {
            updater.read_with(cx, |updater, _| {
                updater.pending_poll.is_none()
                    && matches!(updater.status(), AutoUpdateStatus::Updated { .. })
            })
        })
        .await;
        let expected_version: Version = "1.32.1-dev.5".parse().unwrap();
        assert_eq!(
            updater.read_with(cx, |updater, _| updater.status()),
            AutoUpdateStatus::Updated {
                version: expected_version,
            }
        );
        assert_eq!(install_calls.load(Ordering::SeqCst), 1);
        assert_eq!(download_attempts.load(Ordering::SeqCst), 3);
        let will_restart = cx.expect_restart();
        cx.update(|cx| cx.restart());
        let (path, arguments) = will_restart.await.unwrap();
        assert!(arguments.is_empty());
        assert_eq!(path, Some(PathBuf::from("nginiz-helper.exe")));
    }

    #[cfg(target_os = "windows")]
    #[gpui::test]
    async fn fork_channel_switch_cancels_inflight_download_and_checks_new_channel(
        cx: &mut TestAppContext,
    ) {
        cx.background_executor.allow_parking();
        const DEV_PAYLOAD: &[u8] = b"dev-installer-payload";
        const STABLE_PAYLOAD: &[u8] = b"stable-installer-payload";
        let build_dir = tempdir().unwrap();
        let installer_dir = build_dir.path().join("updates");
        let dev_manifest = test_manifest("dev", "1.32.1-dev.5", 5, DEV_PAYLOAD);
        let stable_manifest = test_manifest("stable", "1.32.1-stable.7", 7, STABLE_PAYLOAD);
        let mut downloads = Vec::new();
        let dev_release = release_from_manifest(
            &mut downloads,
            "dev",
            &dev_manifest,
            TEST_SIGNATURE,
            "https://downloads.test/installers/dev5.exe",
        );
        let stable_release = release_from_manifest(
            &mut downloads,
            "stable",
            &stable_manifest,
            TEST_SIGNATURE,
            "https://downloads.test/installers/stable7.exe",
        );
        let releases_body =
            serde_json::to_vec(&serde_json::Value::Array(vec![dev_release, stable_release]))
                .unwrap();
        let downloads = Arc::new(downloads);
        let requests = Arc::new(Mutex::new(Vec::<String>::new()));
        let handler_downloads = downloads.clone();
        let handler_requests = requests.clone();
        let http_client = FakeHttpClient::create(move |request| {
            let path = request.uri().path().to_string();
            let host = request.uri().host().unwrap_or_default().to_string();
            handler_requests.lock().unwrap().push(path.clone());
            let response_body = if host == "api.github.com" && path == "/repos/test/repo/releases" {
                Some(releases_body.clone())
            } else {
                handler_downloads
                    .iter()
                    .find(|(download_path, _)| download_path == &path)
                    .map(|(_, body)| body.clone())
            };
            let is_dev_installer = path == "/installers/dev5.exe";
            let is_stable_installer = path == "/installers/stable7.exe";
            async move {
                if is_dev_installer {
                    return std::future::pending::<anyhow::Result<Response<AsyncBody>>>().await;
                }
                if is_stable_installer {
                    return Ok(Response::builder()
                        .status(200)
                        .header(
                            http_client::http::header::CONTENT_LENGTH,
                            STABLE_PAYLOAD.len().to_string(),
                        )
                        .body(STABLE_PAYLOAD.into())
                        .unwrap());
                }
                match response_body {
                    Some(body) => Ok(Response::builder().status(200).body(body.into()).unwrap()),
                    None => Ok(Response::builder()
                        .status(404)
                        .body(Vec::new().into())
                        .unwrap()),
                }
            }
        });
        let policy = gpui_timeout_policy(
            cx,
            3,
            Duration::from_secs(3600),
            Duration::from_secs(30),
            Duration::from_secs(1),
        );
        let updater =
            new_fork_test_updater(cx, "1.32.1-dev.3", http_client, policy, &installer_dir);
        let installed_payloads = Arc::new(Mutex::new(Vec::<Vec<u8>>::new()));
        let hook_payloads = installed_payloads.clone();
        cx.update(|cx| {
            cx.set_global(ForkInstallOverride(Rc::new(move |path, _cx| {
                let payload = std::fs::read(path).unwrap_or_default();
                hook_payloads.lock().unwrap().push(payload);
                Box::pin(async { Ok(Some(PathBuf::from("nginiz-helper.exe"))) })
            })));
        });
        let dev_version: Version = "1.32.1-dev.5".parse().unwrap();
        let stable_version: Version = "1.32.1-stable.7".parse().unwrap();

        updater.update(cx, |updater, cx| {
            updater.poll(UpdateCheckType::Manual, cx);
        });
        pump_until(cx, |cx| {
            updater.read_with(cx, |updater, _| {
                updater.status()
                    == AutoUpdateStatus::Downloading {
                        version: dev_version.clone(),
                        progress: None,
                    }
            }) && requests
                .lock()
                .unwrap()
                .iter()
                .any(|path| path == "/installers/dev5.exe")
        })
        .await;

        updater.update(cx, |updater, cx| {
            updater
                .set_channel(UpdateChannel::Stable, cx)
                .expect("switching during a cancellable download should be allowed");
        });
        pump_until(cx, |cx| {
            updater.read_with(cx, |updater, _| {
                updater.pending_poll.is_none()
                    && matches!(updater.status(), AutoUpdateStatus::Updated { .. })
            })
        })
        .await;

        assert_eq!(
            updater.read_with(cx, |updater, _| updater.status()),
            AutoUpdateStatus::Updated {
                version: stable_version,
            }
        );
        assert_eq!(
            updater.read_with(cx, |updater, _| updater.channel()),
            UpdateChannel::Stable
        );
        let installed_payloads = installed_payloads.lock().unwrap().clone();
        assert_eq!(installed_payloads, vec![STABLE_PAYLOAD.to_vec()]);
        let requests = requests.lock().unwrap().clone();
        assert!(requests.iter().any(|path| path == "/installers/dev5.exe"));
        assert!(
            requests
                .iter()
                .any(|path| path == "/installers/stable7.exe")
        );
        assert!(
            requests
                .iter()
                .any(|path| path.contains("1.32.1-stable.7-7")
                    && path.ends_with("nginiz-update.json"))
        );
    }

    #[cfg(target_os = "windows")]
    #[gpui::test]
    async fn fork_channel_switch_rejected_and_poll_preserves_pending_restart_state(
        cx: &mut TestAppContext,
    ) {
        cx.background_executor.allow_parking();
        const DEV_PAYLOAD: &[u8] = b"dev-installer-payload";
        const STABLE_PAYLOAD: &[u8] = b"stable-installer-payload";
        let build_dir = tempdir().unwrap();
        let installer_dir = build_dir.path().join("updates");
        let app_dir = build_dir.path().to_path_buf();
        let dev_manifest = test_manifest("dev", "1.32.1-dev.5", 5, DEV_PAYLOAD);
        let stable_manifest = test_manifest("stable", "1.32.1-stable.7", 7, STABLE_PAYLOAD);
        let mut downloads = Vec::new();
        let dev_release = release_from_manifest(
            &mut downloads,
            "dev",
            &dev_manifest,
            TEST_SIGNATURE,
            "https://downloads.test/installers/dev5.exe",
        );
        let stable_release = release_from_manifest(
            &mut downloads,
            "stable",
            &stable_manifest,
            TEST_SIGNATURE,
            "https://downloads.test/installers/stable7.exe",
        );
        let releases_body =
            serde_json::to_vec(&serde_json::Value::Array(vec![dev_release, stable_release]))
                .unwrap();
        let downloads = Arc::new(downloads);
        let requests = Arc::new(Mutex::new(Vec::<String>::new()));
        let handler_requests = requests.clone();
        let http_client = FakeHttpClient::create(move |request| {
            let path = request.uri().path().to_string();
            let host = request.uri().host().unwrap_or_default().to_string();
            handler_requests.lock().unwrap().push(path.clone());
            let response_body = if host == "api.github.com" && path == "/repos/test/repo/releases" {
                Some(releases_body.clone())
            } else {
                downloads
                    .iter()
                    .find(|(download_path, _)| download_path == &path)
                    .map(|(_, body)| body.clone())
            };
            let installer_payload = match path.as_str() {
                "/installers/dev5.exe" => Some(DEV_PAYLOAD),
                "/installers/stable7.exe" => Some(STABLE_PAYLOAD),
                _ => None,
            };
            async move {
                if let Some(payload) = installer_payload {
                    return Ok(Response::builder()
                        .status(200)
                        .header(
                            http_client::http::header::CONTENT_LENGTH,
                            payload.len().to_string(),
                        )
                        .body(payload.into())
                        .unwrap());
                }
                match response_body {
                    Some(body) => Ok(Response::builder().status(200).body(body.into()).unwrap()),
                    None => Ok(Response::builder()
                        .status(404)
                        .body(Vec::new().into())
                        .unwrap()),
                }
            }
        });
        let policy = gpui_timeout_policy(
            cx,
            3,
            Duration::from_secs(3600),
            Duration::from_secs(30),
            Duration::from_secs(1),
        );
        let updater =
            new_fork_test_updater(cx, "1.32.1-dev.3", http_client, policy, &installer_dir);
        let install_started = Arc::new(AtomicBool::new(false));
        let old_install_finished = Arc::new(AtomicBool::new(false));
        let (release_old_tx, release_old_rx) = oneshot::channel::<()>();
        let release_old_rx = Arc::new(Mutex::new(Some(release_old_rx)));
        let install_calls = Arc::new(AtomicUsize::new(0));
        let hook_started = install_started.clone();
        let hook_finished = old_install_finished.clone();
        let hook_rx = release_old_rx.clone();
        let hook_calls = install_calls.clone();
        let hook_updates_dir = installer_dir.clone();
        cx.update(|cx| {
            cx.set_global(ForkInstallOverride(Rc::new(move |_path, _cx| {
                let call_index = hook_calls.fetch_add(1, Ordering::SeqCst);
                if call_index == 0 {
                    hook_started.store(true, Ordering::SeqCst);
                    let receiver = hook_rx.lock().unwrap().take();
                    let hook_finished = hook_finished.clone();
                    let updates_dir = hook_updates_dir.clone();
                    Box::pin(async move {
                        if let Some(receiver) = receiver {
                            let _ = receiver.await;
                        }
                        let app_dir = updates_dir.parent().unwrap();
                        std::fs::create_dir_all(app_dir.join("install")).unwrap();
                        std::fs::write(app_dir.join("install").join("Zed.exe"), DEV_PAYLOAD)
                            .unwrap();
                        std::fs::write(
                            updates_dir.join(STAGED_UPDATE_MARKER_FILE),
                            "1.32.1-dev.5\r\n",
                        )
                        .unwrap();
                        hook_finished.store(true, Ordering::SeqCst);
                        Ok(Some(PathBuf::from("dev-helper.exe")))
                    })
                } else {
                    Box::pin(async { Ok(Some(PathBuf::from("stable-helper.exe"))) })
                }
            })));
        });
        let dev_version: Version = "1.32.1-dev.5".parse().unwrap();
        let stable_version: Version = "1.32.1-stable.7".parse().unwrap();
        let expected_installing = AutoUpdateStatus::Installing {
            version: dev_version.clone(),
        };
        let expected_updated = AutoUpdateStatus::Updated {
            version: dev_version.clone(),
        };
        let expected_dev_pending = PendingUpdate {
            channel: UpdateChannel::Dev,
            version: dev_version.clone(),
        };

        updater.update(cx, |updater, cx| {
            updater.poll(UpdateCheckType::Manual, cx);
        });
        pump_until(cx, |cx| {
            install_started.load(Ordering::SeqCst)
                && updater.read_with(cx, |updater, _| updater.status() == expected_installing)
        })
        .await;
        assert_eq!(
            updater.read_with(cx, |updater, _| updater.installing_update.clone()),
            Some(expected_dev_pending.clone())
        );

        let blocked = updater.update(cx, |updater, cx| {
            updater.set_channel(UpdateChannel::Stable, cx)
        });
        assert_eq!(
            blocked,
            Err(ChannelSwitchBlocked::Installing {
                channel: UpdateChannel::Dev,
                version: dev_version.clone(),
            })
        );
        assert_eq!(
            updater.read_with(cx, |updater, _| updater.channel()),
            UpdateChannel::Dev
        );
        assert_eq!(
            updater.read_with(cx, |updater, _| updater.status()),
            expected_installing
        );
        assert!(
            updater.read_with(cx, |updater, _| updater.pending_poll.is_some()),
            "a rejected channel switch must not cancel the in-flight installer task"
        );
        assert_eq!(install_calls.load(Ordering::SeqCst), 1);
        assert!(
            !requests
                .lock()
                .unwrap()
                .iter()
                .any(|path| path.contains("stable.7-7") || path == "/installers/stable7.exe")
        );

        let _ = release_old_tx.send(());
        pump_until(cx, |cx| {
            old_install_finished.load(Ordering::SeqCst)
                && updater.read_with(cx, |updater, _| {
                    updater.pending_poll.is_none() && updater.status() == expected_updated
                })
        })
        .await;
        assert_eq!(
            updater.read_with(cx, |updater, _| updater.installing_update.clone()),
            None
        );
        assert_eq!(
            updater.read_with(cx, |updater, _| updater.staged_update.clone()),
            Some(expected_dev_pending.clone())
        );
        assert_eq!(
            std::fs::read(app_dir.join("install").join("Zed.exe")).unwrap(),
            DEV_PAYLOAD
        );
        assert!(installer_dir.join(STAGED_UPDATE_MANIFEST_FILE).is_file());
        assert!(installer_dir.join(STAGED_UPDATE_SIGNATURE_FILE).is_file());

        let staged_for_dev_channel =
            validate_staged_update_with(&installer_dir, UpdateChannel::Dev, test_manifest_verifier)
                .unwrap();
        assert_eq!(staged_for_dev_channel, Some(expected_dev_pending.clone()));
        let mismatch = validate_staged_update_with(
            &installer_dir,
            UpdateChannel::Stable,
            test_manifest_verifier,
        )
        .unwrap_err();
        assert!(format!("{mismatch:#}").contains("does not match current channel"));
        let untrusted = validate_staged_update(&installer_dir, UpdateChannel::Dev).unwrap_err();
        assert!(format!("{untrusted:#}").contains("signature verification failed"));

        let marker_before_poll =
            std::fs::read(installer_dir.join(STAGED_UPDATE_MARKER_FILE)).unwrap();
        let manifest_before_poll =
            std::fs::read(installer_dir.join(STAGED_UPDATE_MANIFEST_FILE)).unwrap();
        let signature_before_poll =
            std::fs::read(installer_dir.join(STAGED_UPDATE_SIGNATURE_FILE)).unwrap();
        let requests_before_poll = requests.lock().unwrap().len();
        updater.update(cx, |updater, cx| {
            updater.poll(UpdateCheckType::Automatic, cx);
        });
        updater.update(cx, |updater, cx| {
            updater.poll(UpdateCheckType::Manual, cx);
        });
        for _ in 0..4 {
            cx.background_executor.timer(Duration::from_millis(0)).await;
            cx.run_until_parked();
        }
        assert!(
            updater.read_with(cx, |updater, _| updater.pending_poll.is_none()),
            "automatic/manual poll must not start a new check while an update is staged"
        );
        assert_eq!(
            updater.read_with(cx, |updater, _| updater.status()),
            expected_updated
        );
        assert_eq!(
            updater.read_with(cx, |updater, _| updater.staged_update.clone()),
            Some(expected_dev_pending.clone())
        );
        assert_eq!(requests.lock().unwrap().len(), requests_before_poll);
        assert_eq!(
            std::fs::read(installer_dir.join(STAGED_UPDATE_MARKER_FILE)).unwrap(),
            marker_before_poll
        );
        assert_eq!(
            std::fs::read(installer_dir.join(STAGED_UPDATE_MANIFEST_FILE)).unwrap(),
            manifest_before_poll
        );
        assert_eq!(
            std::fs::read(installer_dir.join(STAGED_UPDATE_SIGNATURE_FILE)).unwrap(),
            signature_before_poll
        );
        assert_eq!(
            validate_staged_update_with(&installer_dir, UpdateChannel::Dev, test_manifest_verifier)
                .unwrap(),
            Some(expected_dev_pending.clone()),
            "checkpoint must remain verifiable after automatic/manual poll"
        );

        let blocked = updater.update(cx, |updater, cx| {
            updater.set_channel(UpdateChannel::Stable, cx)
        });
        assert_eq!(
            blocked,
            Err(ChannelSwitchBlocked::RestartPending {
                channel: UpdateChannel::Dev,
                version: dev_version.clone(),
            })
        );
        assert_eq!(
            updater.read_with(cx, |updater, _| updater.channel()),
            UpdateChannel::Dev
        );
        assert_eq!(
            updater.read_with(cx, |updater, _| updater.status()),
            expected_updated
        );
        assert_eq!(install_calls.load(Ordering::SeqCst), 1);
        assert!(
            !requests
                .lock()
                .unwrap()
                .iter()
                .any(|path| path.contains("stable.7-7") || path == "/installers/stable7.exe")
        );

        updater.update(cx, |updater, cx| {
            assert!(updater.dismiss(cx));
        });
        assert_eq!(
            updater.read_with(cx, |updater, _| updater.status()),
            AutoUpdateStatus::Idle
        );
        let requests_before_dismissed_poll = requests.lock().unwrap().len();
        updater.update(cx, |updater, cx| {
            updater.poll(UpdateCheckType::Automatic, cx);
            updater.poll(UpdateCheckType::Manual, cx);
        });
        assert!(
            updater.read_with(cx, |updater, _| updater.pending_poll.is_none()),
            "a dismissed banner must not allow a new check to consume staged files"
        );
        assert_eq!(
            updater.read_with(cx, |updater, _| updater.status()),
            expected_updated,
            "a manual check must report the still-staged update instead of starting a new download"
        );
        assert_eq!(
            requests.lock().unwrap().len(),
            requests_before_dismissed_poll
        );
        assert_eq!(
            validate_staged_update_with(&installer_dir, UpdateChannel::Dev, test_manifest_verifier)
                .unwrap(),
            Some(expected_dev_pending.clone())
        );
        let still_blocked = updater.update(cx, |updater, cx| {
            updater.set_channel(UpdateChannel::Stable, cx)
        });
        assert_eq!(
            still_blocked,
            Err(ChannelSwitchBlocked::RestartPending {
                channel: UpdateChannel::Dev,
                version: dev_version.clone(),
            }),
            "dismissing the update banner must not unlock the staged update channel"
        );

        let quit_channel = updater.read_with(cx, |updater, _| updater.channel());
        assert_eq!(quit_channel, UpdateChannel::Dev);
        assert_eq!(
            validate_staged_update_with(&installer_dir, quit_channel, test_manifest_verifier)
                .unwrap(),
            Some(expected_dev_pending.clone()),
            "quitting with the unchanged channel authorizes the matching staged update"
        );

        std::fs::remove_dir_all(app_dir.join("install")).unwrap();
        std::fs::remove_dir_all(&installer_dir).unwrap();
        updater.update(cx, |updater, _cx| {
            updater.installing_update = None;
            updater.staged_update = None;
            updater.status = AutoUpdateStatus::Idle;
            updater.dismissed_status = None;
        });
        updater
            .update(cx, |updater, cx| {
                updater.set_channel(UpdateChannel::Stable, cx)
            })
            .expect("switching after the staged update has been applied must be allowed");
        pump_until(cx, |cx| {
            updater.read_with(cx, |updater, _| {
                updater.pending_poll.is_none()
                    && updater.channel() == UpdateChannel::Stable
                    && updater.status()
                        == AutoUpdateStatus::Updated {
                            version: stable_version.clone(),
                        }
            })
        })
        .await;
        assert_eq!(install_calls.load(Ordering::SeqCst), 2);
        let requests = requests.lock().unwrap().clone();
        assert!(
            requests
                .iter()
                .any(|path| path == "/installers/stable7.exe")
        );
        assert!(
            requests
                .iter()
                .any(|path| path.contains("1.32.1-stable.7-7")
                    && path.ends_with("nginiz-update.json"))
        );
        let will_restart = cx.expect_restart();
        cx.update(|cx| cx.restart());
        let (path, arguments) = will_restart.await.unwrap();
        assert!(arguments.is_empty());
        assert_eq!(path, Some(PathBuf::from("stable-helper.exe")));
    }
}
