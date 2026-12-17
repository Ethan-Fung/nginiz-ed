use std::{
    collections::HashMap,
    sync::{Arc, LazyLock},
};

use serde::{Deserialize, Serialize};
use strum::{EnumIter, EnumString, IntoStaticStr};

#[derive(
    Debug, PartialEq, Eq, Copy, Clone, EnumIter, EnumString, IntoStaticStr, Serialize, Deserialize,
)]
#[strum(serialize_all = "snake_case")]
pub enum IconName {
    AcpRegistry,
    AiAnthropic,
    AiAnthropicCompat,
    AiBedrock,
    AiClaude,
    AiDeepSeek,
    AiEdit,
    AiGemini,
    AiGoogle,
    AiLlamaCpp,
    AiLmStudio,
    AiMistral,
    AiOllama,
    AiOpenAi,
    AiOpenAiCompat,
    AiOpenAiGptSub,
    AiOpenCode,
    AiOpenRouter,
    AiVercel,
    AiXAi,
    AiZed,
    Archive,
    ArrowCircle,
    ArrowDown,
    ArrowDown10,
    ArrowDownRight,
    ArrowLeft,
    ArrowRight,
    ArrowRightLeft,
    ArrowUp,
    ArrowUpRight,
    AtSign,
    AudioOff,
    AudioOn,
    Backspace,
    Bell,
    BellDot,
    BellOff,
    BellRing,
    Binary,
    Bitbucket,
    Blocks,
    Bookmark,
    BoltFilled,
    BoltOutlined,
    Book,
    Box,
    BoxOpen,
    CaseSensitive,
    Chat,
    Check,
    CheckDouble,
    ChevronDown,
    ChevronDownUp,
    ChevronLeft,
    ChevronRight,
    ChevronUp,
    ChevronUpDown,
    Circle,
    CircleHelp,
    Clock,
    Close,
    CloudDownload,
    Code,
    Codeberg,
    Command,
    Compact,
    Control,
    Copilot,
    CopilotDisabled,
    CopilotError,
    CopilotInit,
    Copy,
    CountdownTimer,
    Crosshair,
    CursorIBeam,
    Dash,
    Debug,
    DebugBreakpoint,
    DebugContinue,
    DebugContinueThread,
    DebugDetach,
    DebugDisabledBreakpoint,
    DebugDisabledLogBreakpoint,
    DebugIgnoreBreakpoints,
    DebugLogBreakpoint,
    DebugPause,
    DebugStepInto,
    DebugStepOut,
    DebugStepOver,
    Delete,
    Diff,
    DiffSplit,
    DiffSplitAuto,
    DiffUnified,
    Disconnected,
    Download,
    EditorAtom,
    EditorCursor,
    EditorEmacs,
    EditorJetBrains,
    EditorSublime,
    EditorVsCode,
    Ellipsis,
    Envelope,
    Eraser,
    Escape,
    Exit,
    ExpandDown,
    ExpandUp,
    ExpandVertical,
    Eye,
    EyeOff,
    FastForward,
    FastForwardOff,
    FastForwardUltrafast,
    File,
    FileCode,
    FileCodeOff,
    FileDiff,
    FileDoc,
    FileGeneric,
    FileGit,
    FileIgnored,
    FileLock,
    FileMarkdown,
    FileMultiple,
    FileRust,
    FileTextFilled,
    FileTextOutlined,
    FileToml,
    FileTree,
    Filter,
    FilterFunnel,
    Flame,
    FoldVertical,
    Folder,
    FolderAdd,
    FolderExpanded,
    FolderInclude,
    FolderOpen,
    FolderSearch,
    FolderShare,
    FolderShared,
    Font,
    FontSize,
    FontWeight,
    Forgejo,
    ForwardArrow,
    ForwardArrowUp,
    GenericClose,
    GenericMaximize,
    GenericMinimize,
    GenericRestore,
    Gerrit,
    GitBranch,
    GitBranchPlus,
    GitCommit,
    GitGraph,
    GitMergeConflict,
    GitWorktree,
    Gitea,
    Github,
    Gitlab,
    Hash,
    HistoryRerun,
    Image,
    Inception,
    Info,
    Json,
    Keyboard,
    LineHeight,
    Link,
    Linux,
    ListCollapse,
    ListTodo,
    ListTree,
    ListX,
    LoadCircle,
    LocationEdit,
    Lock,
    LockOff,
    MagnifyingGlass,
    Maximize,
    MaximizeAlt,
    Menu,
    Mic,
    MicMute,
    Minimize,
    Notepad,
    OnCall,
    Option,
    PageDown,
    PageUp,
    Paperclip,
    Pencil,
    PencilUnavailable,
    Person,
    Pin,
    PlayFilled,
    PlayOutlined,
    Plus,
    Power,
    Public,
    PullRequest,
    QueueMessage,
    Quote,
    Reader,
    RefreshTitle,
    Regex,
    ReplNeutral,
    Replace,
    ReplaceAll,
    ReplaceNext,
    ReplyArrowRight,
    Rerun,
    Return,
    RotateCcw,
    RotateCw,
    RunCommand,
    RunNpm,
    RunSpringBoot,
    Scissors,
    Screen,
    SelectAll,
    Send,
    Server,
    Settings,
    Share,
    Shift,
    SignalHigh,
    SignalLow,
    SignalMedium,
    Slash,
    Sourcehut,
    Space,
    Sparkle,
    Split,
    SplitAlt,
    SquareDot,
    SquareMinus,
    SquarePlus,
    SquareR,
    Star,
    StarFilled,
    Stop,
    Tab,
    Table,
    Terminal,
    TerminalAlt,
    TextWrap,
    TextUnwrap,
    ThinkingMode,
    ThinkingModeOff,
    ThisWindow,
    Thread,
    ThreadFromSummary,
    ThreadsSidebarLeftClosed,
    ThreadsSidebarLeftOpen,
    ThreadsSidebarRightClosed,
    ThreadsSidebarRightOpen,
    ThumbsDown,
    ThumbsUp,
    TodoComplete,
    TodoPending,
    TodoProgress,
    ToolDeleteFile,
    ToolDiagnostics,
    ToolHammer,
    ToolPencil,
    ToolSearch,
    ToolTerminal,
    ToolThink,
    ToolWeb,
    Trash,
    Triangle,
    Undo,
    Unpin,
    UserArrowUp,
    UserCheck,
    UserGroup,
    UserRoundPen,
    Warning,
    WholeWord,
    XCircle,
    XCircleFilled,
    ZedAgent,
    ZedAgentTwo,
    ZedAssistant,
    ZedPredict,
    ZedPredictDisabled,
    ZedPredictDown,
    ZedPredictError,
    ZedPredictUp,
    ZedSrcCustom,
    ZedSrcExtension,
}

#[derive(Debug, Clone)]
pub struct IconAsset {
    pub polychrome: bool,
    pub canonical: Arc<str>,
    pub light: Option<Arc<str>>,
}

#[derive(Debug, Clone)]
pub struct IconVariants {
    pub dark: Arc<str>,
    pub light: Option<Arc<str>>,
}

#[derive(Deserialize)]
struct RawManifest {
    icons: HashMap<String, RawAsset>,
    file_icons: HashMap<String, RawAsset>,
    run_icons: HashMap<String, RawAsset>,
}

#[derive(Deserialize)]
struct RawAsset {
    channel: String,
    canonical: String,
    light: Option<String>,
}

struct AssetRegistry {
    icons: HashMap<String, IconAsset>,
    polychrome: HashMap<String, IconVariants>,
}

static ASSET_REGISTRY: LazyLock<AssetRegistry> = LazyLock::new(|| {
    let raw: RawManifest =
        match serde_json::from_str(include_str!("../../../assets/icons/intellij/manifest.json")) {
            Ok(raw) => raw,
            Err(_) => {
                return AssetRegistry {
                    icons: HashMap::new(),
                    polychrome: HashMap::new(),
                };
            }
        };

    let mut icons = HashMap::with_capacity(raw.icons.len());
    let mut polychrome = HashMap::new();
    for (name, raw_asset) in raw.icons {
        let canonical: Arc<str> = Arc::from(raw_asset.canonical);
        let light = raw_asset.light.map(Arc::<str>::from);
        let is_polychrome = raw_asset.channel == "polychrome";
        if is_polychrome {
            polychrome.insert(
                canonical.to_string(),
                IconVariants {
                    dark: canonical.clone(),
                    light: light.clone(),
                },
            );
        }
        icons.insert(
            name,
            IconAsset {
                polychrome: is_polychrome,
                canonical,
                light,
            },
        );
    }
    for raw_asset in raw
        .file_icons
        .into_values()
        .chain(raw.run_icons.into_values())
    {
        if raw_asset.channel != "polychrome" {
            continue;
        }
        let canonical: Arc<str> = Arc::from(raw_asset.canonical);
        polychrome.insert(
            canonical.to_string(),
            IconVariants {
                dark: canonical,
                light: raw_asset.light.map(Arc::<str>::from),
            },
        );
    }
    AssetRegistry { icons, polychrome }
});

impl IconName {
    /// Returns the canonical path to this icon. Polychrome icons resolve their
    /// light-appearance companion through [`polychrome_variants`].
    pub fn path(&self) -> Arc<str> {
        let file_stem: &'static str = self.into();
        if let Some(asset) = ASSET_REGISTRY.icons.get(file_stem) {
            return asset.canonical.clone();
        }
        format!("icons/{file_stem}.svg").into()
    }

    pub fn asset(&self) -> IconAsset {
        let file_stem: &'static str = self.into();
        if let Some(asset) = ASSET_REGISTRY.icons.get(file_stem) {
            return asset.clone();
        }
        IconAsset {
            polychrome: false,
            canonical: self.path(),
            light: None,
        }
    }
}

pub fn polychrome_variants(path: &str) -> Option<IconVariants> {
    ASSET_REGISTRY.polychrome.get(path).cloned()
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use strum::{IntoEnumIterator as _, ParseError};

    use crate::IconName;

    #[test]
    fn test_all_icons_exist() {
        let asset_path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");

        for icon in IconName::iter() {
            let icon_path = asset_path.join(&*icon.path());
            assert!(
                icon_path.exists(),
                "Icon {icon:?} does not exist at {icon_path:?}",
            );
        }
    }

    #[test]
    fn test_no_dangling_icons() -> Result<(), ParseError> {
        let icons_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/icons");

        for entry in std::fs::read_dir(&icons_dir).expect("failed to read icons directory") {
            let path = entry.expect("failed to read icons directory entry").path();
            if path.extension().is_none_or(|extension| extension != "svg") {
                continue;
            }
            let file_stem = path
                .file_stem()
                .and_then(|file_stem| file_stem.to_str())
                .expect("icon file name is not valid UTF-8");

            file_stem.parse::<IconName>()?;
        }

        Ok(())
    }

    #[test]
    fn test_manifest_covers_bundled_intellij_assets() {
        let assets = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let manifest: serde_json::Value =
            serde_json::from_str(include_str!("../../../assets/icons/intellij/manifest.json"))
                .expect("bundled icon manifest must be valid JSON");

        let mut listed_paths = std::collections::HashSet::new();
        for group in ["icons", "file_icons", "run_icons"] {
            let entries = manifest[group]
                .as_object()
                .expect("manifest group must be an object");
            assert!(
                !entries.is_empty(),
                "manifest group {group} must not be empty"
            );
            for (role, entry) in entries {
                let canonical = entry["canonical"].as_str().expect("canonical path");
                assert!(
                    assets.join(canonical).is_file(),
                    "{group}/{role} canonical asset missing: {canonical}"
                );
                listed_paths.insert(canonical.to_string());
                if let Some(light) = entry["light"].as_str() {
                    assert!(
                        assets.join(light).is_file(),
                        "{group}/{role} light variant missing: {light}"
                    );
                    listed_paths.insert(light.to_string());
                }
                let url = entry["source_url"].as_str().expect("source URL");
                assert!(
                    url.starts_with("https://intellij-icons.jetbrains.design/icons/"),
                    "{group}/{role} has non-IntelliJ source: {url}"
                );
                assert!(matches!(
                    entry["license_header"].as_str(),
                    Some("present" | "missing")
                ));
            }
        }

        for icon in IconName::iter() {
            let asset = icon.asset();
            assert!(
                assets.join(asset.canonical.as_ref()).is_file(),
                "{icon:?} canonical asset is missing"
            );
            let variants = crate::polychrome_variants(asset.canonical.as_ref());
            assert_eq!(
                asset.polychrome,
                variants.is_some(),
                "{icon:?} polychrome classification must match manifest"
            );
            if let Some(variants) = variants {
                assert!(
                    assets.join(variants.dark.as_ref()).is_file(),
                    "{icon:?} dark variant is missing"
                );
                if let Some(light) = variants.light {
                    assert!(
                        assets.join(light.as_ref()).is_file(),
                        "{icon:?} light variant is missing"
                    );
                }
            }
        }

        for directory in ["icons/color/file_icons", "icons/color/run"] {
            for entry in std::fs::read_dir(assets.join(directory)).expect("colored icon directory")
            {
                let path = entry.expect("colored icon entry").path();
                if path.extension().is_none_or(|extension| extension != "svg") {
                    continue;
                }
                let relative = format!(
                    "{}/{}",
                    directory,
                    path.file_name().expect("file name").to_string_lossy()
                );
                assert!(
                    listed_paths.contains(&relative),
                    "bundled colored icon is missing from provenance manifest: {relative}"
                );
            }
        }

        assert!(!assets.join("icons/file_icons").exists());
        assert!(
            !assets
                .join("icons/color/file_icons/LICENSE-material-icon-theme.txt")
                .exists()
        );
    }
}
