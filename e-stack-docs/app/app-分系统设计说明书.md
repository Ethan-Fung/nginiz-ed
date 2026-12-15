# 产品装配与全局状态

> 隶属：nginiz-ed / 上级：《系统设计总览》

## 1. 职责与边界

本分系统是依赖树的根：不实现编辑、协作或语言能力，只决定这些能力在什么时机、以什么顺序被创建，以及进程怎样开始和结束。

1. **进程启动序列**：解析命令行、建数据目录、初始化日志、判定单实例、安装崩溃处理器、生成 `system_id`、`installation_id` 与 `Session`，然后进入 GPUI 的 `Application::run`。
2. **全局单例注册**：在 `app.run` 的首个回调里按固定顺序注册 `SettingsStore`、`ReleaseChannel`、`Client`、`<dyn Fs>`、`GitHostingProviderRegistry`、`ThemeRegistry`/`GlobalTheme`、`AppState`、`OpenListener`、`CrashHandler` 等全局，其余 crate 用 `global(cx)` 读取。在 `SettingsStore` 就绪后、构建菜单/窗口之前初始化界面语言（读取 `ui_locale`，加载内嵌 `zh-CN` 资源；非法值回退并记录警告），运行期不热切换。
3. **窗口与工作区装配**：决定窗口外观（`build_window_options`）、给每个新窗口装 `Sidebar`、给每个 `Workspace` 装状态栏项与面板（`ProjectPanel`、`OutlinePanel`、`TerminalPanel`、`GitPanel`、`CollabPanel`、`DebugPanel`、`AgentPanel`），并注册工作区级动作。
4. **启动恢复策略**：按 `restore_on_startup` 与上次会话记录决定恢复哪些窗口；没有可恢复内容时用 `first_open` 键决定显示引导页还是普通空窗口。
5. **打开请求路由**：把命令行参数、系统 URL、`zed://` 深链与 CLI IPC 统一收敛成 `OpenRequest`，再派发给打开路径、diff、远程、扩展、设置、git、agent 等具体功能。
6. **应用级生命周期与配置**：构建菜单（`app_menus`）、加载默认键位、监视设置/键位/主题目录并热应用、实现退出确认（`quit`），并托管挂起检测与内存观测（`reliability`）。

明确不负责：

- 工作区、面板、编辑器的行为与数据 → `workspace`、`editor` 与各面板 crate；本层只做装配与生命周期。
- 设置项定义、JSON 合并、键位文件格式与迁移 → `settings`；本层只监听变化并触发重载。
- 主题、字体与样式 → `theme`、`theme_settings`、`ui`。
- 界面文案的翻译与语言资源维护 → `i18n`/`ui`；本层只负责启动时初始化语言，见[《界面中文本地化-功能设计说明书》](../ui/界面中文本地化/界面中文本地化-功能设计说明书.md)。
- 会话序列化格式与 SQLite 表结构 → `workspace`（`WorkspaceDb`、`MultiWorkspace`）；本层只调用恢复入口。
- 登录、协作与 AI 协议 → `client`、`collab`、`agent_ui`。
- 引导页的具体界面 → `onboarding`；本层只决定何时调用 `show_onboarding_view`。
- 本层是二进制 crate，没有 lib 目标；其他分系统不能复用它的逻辑，需要被复用的部分必须下沉到下层 crate。

**功能清单**

- [《统一软件显示名》](./统一软件显示名/统一软件显示名-功能设计说明书.md)：第一方产品显示名统一为 `Nginized`，覆盖应用内标题/菜单/关于/欢迎/更新提示、exe 版本资源、Windows 安装与发布说明；内部标识与用户数据路径不变。

## 2. crate 清单

| crate | 路径 | 代码行数 | 职责 |
|---|---|---|---|
| `zed` | `crates/zed` | 26728 | 把各功能 crate 装配成可启动的编辑器进程：启动序列、全局注册、窗口与面板装配、打开请求路由、退出 |
| `zed_env_vars` | `crates/zed_env_vars` | 7 | 集中声明进程级环境变量开关并复用惰性解析宏（当前只定义 `ZED_STATELESS`） |
| `onboarding` | `crates/onboarding` | 2259 | 提供首次启动的引导流程：引导页、欢迎页入口、内置 agent 安装与 VS Code/Cursor 设置导入 |

`zed` 只有 `[[bin]]` 目标（`zed` 与按 feature 启用的 `zed-visual-test-runner`），因此三者中只有 `onboarding`、`zed_env_vars` 能作为库被依赖。

## 3. 对外接口

本分系统没有库 API，对外契约都在进程边界上。

**命令行（`Args`）**

| 参数 | 作用 |
|---|---|
| `<paths_or_urls>` | 要打开的路径或 URL，路径支持 `path:line:row` 定位 |
| `--diff OLD NEW` | 成对比较两个路径，可重复；任一配对是目录时进入 multi-diff |
| `--user-data-dir DIR` | 覆盖全部用户数据目录，并写入重启参数 |
| `--dev-container` | 项目里有 dev container 配置时自动重开 |
| `--system-specs` | 打印系统信息后退出，用于无法启动时提交 issue |
| `--wsl USER@DISTRO` | 仅 Windows：把路径当作 WSL 远程路径 |
| `--foreground` | 仅 Windows：附着父控制台 |
| `--crash-handler`、`--askpass`、`--printenv`、`--dump-all-actions` | 内部模式，执行后立即返回，不进入 UI |
| `--record-etw-trace`、`--etw-zed-pid`、`--etw-socket` | 仅 Windows 的 ETW 采样参数 |

**URL 与 IPC**

- `file://`、`zed://file`：本地路径；`ssh://`（含 scp 风格）与 `zed://ssh`：远程路径。本地与远程混在一次请求里会被 `OpenRequest::parse` 拒绝。
- `zed://open` 只聚焦已有窗口；`zed://extension/<id>`、`zed://settings[/<path>]`、`zed://schemas/<path>`、`zed://git/clone?repo=`、`zed://git/commit/<sha>?repo=`、`zed://agent[?prompt=]`、`zed://skill?data=`、`zed-dock-action://<n>` 各对应 `OpenRequestKind` 的一个变体。
- `zed-cli://<server>`：连到 CLI 进程的 IPC 服务端，用 `IpcHandshake` 交换 `CliRequest` 与 `CliResponse`。
- channel 与 notes 链接由 `parse_zed_link` 解析成 `join_channel` 或 `open_channel_notes`。

**Rust 类型与注入点**

- `AppState`（定义在 `workspace`，本层构造并 `AppState::set_global`）：`languages`、`client`、`user_store`、`workspace_store`、`fs`、`node_runtime`、`session` 与窗口选项函数 `build_window_options`。
- `OpenListener`（全局）与 `RawOpenRequest`：任何模块想按外部请求的方式打开内容，都投递到这里。
- `CrashHandler`（全局，内含 `crashes::Client`）。
- `zed::build_window_options`、`zed::initialize_workspace`、`zed::app_menus`、`zed::load_default_keymap`、`onboarding::show_onboarding_view`、`onboarding::FIRST_OPEN`。

设置项是本层对用户的另一类接口，清单与默认值见 6.1，全部经 `settings.json` 生效。

**动作命名空间**

- `zed::`：`Hide`、`HideOthers`、`ShowAll`（仅 macOS 注册处理）、`Quit`、`Minimize`、`Zoom`、`ToggleFullScreen`、`OpenDefaultSettings`、`OpenDefaultKeymap`、`OpenSettingsFile`、`OpenKeymapFile`、`OpenTasks`、`OpenDebugTasks`、`OpenLicenses`、`About`、`OpenDocs`、`OpenStatusPage`、`GetMerch`、`OpenZedUrl`、`OpenBrowser`；`TestPanic`、`TestCrash` 要等 `PanicFeatureFlag` 打开才注册。
- `dev::`：`OpenUrlPrompt`、`DumpAccessibilityTree`、`CopyAccessibilityTree`，调试构建另有 `ShowWorkspaceError`。
- `onboarding::`：`Finish`、`SignIn`、`OpenAccount`、`ResetHints`；该 crate 还导出 `zed::ImportVsCodeSettings` 与 `zed::ImportCursorSettings`。

动作的处理分两级：退出、隐藏、打开日志、关于、打开设置文件等挂在 `App` 上（`zed::init`）；`Minimize`、`Zoom`、`ToggleFullScreen`、`OpenZedUrl`、`OpenUrlPrompt`、`OpenBrowser` 等需要窗口的动作挂在每个 `Workspace` 上（`register_actions`），只在有工作区窗口时能派发。

## 4. 依赖与数据边界

上游依赖：

| 依赖 | 用途 |
|---|---|
| `gpui`、`gpui_platform` | `Application`、全局状态、窗口与平台能力、菜单 |
| `workspace` | `AppState`、`MultiWorkspace`、`WorkspaceStore`、会话恢复入口（`restore_multiworkspace`、`open_new`、`open_saved_workspace`） |
| `project`、`editor`、各面板与 UI crate | 被装配的功能层，本层只调用其 `init` 与 `load` |
| `client` | `Client::production`、认证、连接、`telemetry` |
| `languages`、`language` | `LanguageRegistry` 由本层创建后放进 `AppState`，不是全局 |
| `db` | `AppDatabase`、`KeyValueStore`、`WorkspaceDb` |
| `settings`、`theme_settings`、`theme` | 设置存储、主题注册表与当前主题 |
| `cli` | `CliRequest`、`OpenBehavior`、`FORCE_CLI_MODE_ENV_VAR_NAME` |
| `crashes`、`auto_update`、`feature_flags`、`extension_host` | 崩溃上报、更新、特性开关与扩展宿主 |
| 远端服务 | `ClientSettings::server_url` 指向的服务器、`MINIDUMP_ENDPOINT` 崩溃上传、`auto_update` 的下载源 |

本分系统直接写入的持久化数据：

- 应用数据库 `db/0-<release channel>/db.sqlite`（WAL）：`AppDatabase` 打开时按依赖顺序执行所有 `static_connection!` 登记的域迁移。
- 该库中的键值表 `kv_store`（另有按命名空间分组的 `scoped_kv_store`）：`installation_id`（旧键 `device_id` 会被迁移）、`first_open`（写字符串 `"false"`，存在即表示已看过引导页）、`MULTIBUFFER_HINT_SHOWN_COUNT`。
- 该库中的 `onboarding_pages`：记录引导页在某个工作区里是否还存在，供 `SerializableItem` 恢复。
- 跨 release channel 共享的 `db/0-global/db.sqlite` 里的 `kv_store`：`system_id`，由 `GlobalKeyValueStore` 单独打开。
- 文件：`settings.json`、`global_settings.json`、`settings_backup.json`、`keymap.json`、`keymap_backup.json`、`tasks.json`、`debug.json`、`AGENTS.md`、`themes/`、`extensions/`、`Zed.log` 与 `Zed.log.old`。
- 单实例与 IPC：Linux/FreeBSD 用数据目录下的 `zed-<channel>.sock`，Windows 用具名 mutex 加命名管道，macOS 用按 release channel 与 uid 偏移的本地 TCP 端口。

反向依赖约束：`zed` 没有 lib 目标，任何 crate 都不能依赖它；`onboarding` 只被 `zed` 依赖；`zed_env_vars` 是叶子库，被 `db`、`agent`、`zed` 依赖。三者都不承载业务状态，下层 crate 不应反向依赖它们。

![图 1：应用启动的装配顺序](assets/01-启动装配.svg)

这张图回答：从 main 到第一个窗口之间有哪些步骤，单例注册顺序为什么是隐式契约。

## 5. 关键流程

**冷启动装配**

入口是 `main`：`Args::parse` → 内部模式短路 → `init_paths` → `zlog::init` 与 `ztracing::init` → `build_application`（`gpui_platform::current_platform` 加 `Application`）→ `AppDatabase::new` → 单实例判定 → `app.run`。

`app.run` 闭包内的顺序是固定契约：`settings::init` → 设置与键位监视 → HTTP 客户端与 `<dyn Fs>` 全局 → `Client::production` 与 `Client::set_global` → `LanguageRegistry` 加 `languages::init` → `project::Project::init` → `FeatureFlagStore::init` → 构造 `AppState` 并 `set_global` → 一批功能 `init`（`workspace`、`editor`、各面板、`theme_settings` 等）→ `initialize_workspace` → `cx.activate(true)` → 触发首窗恢复。

出口是第一个 `MultiWorkspace` 窗口，由恢复流程创建。失败点：

- 目录创建失败：`files_not_created_on_launch` 另起一个 `Application` 弹 Critical 对话框，点 Exit 才 `cx.quit()`；此时日志尚未初始化。
- 日志文件打不开：降级为 stdout。
- 单实例判定为"已有实例"：打印 `zed is already running` 后 `return`，退出码 0，不建窗口。
- 数据库打不开：`open_db` 退到内存库并置失败标记，启动继续，通知由 `workspace` 弹出。
- HTTP 客户端创建失败：`expect` 直接 panic。

整条序列没有重试：要么降级（日志、数据库），要么终止（目录、单实例）。

**首窗创建与会话恢复**

入口是闭包末尾 spawn 的恢复任务，走 `restore_or_create_workspace`，或带启动请求时走 `open_startup_request`。

关键调用：`restorable_workspaces` → `restorable_workspace_locations`（读 `WorkspaceSettings::restore_on_startup`、`WorkspaceDb` 与 `AppSession` 的上次会话与窗口顺序）→ 逐个 `SerializedMultiWorkspace`：本地走 `workspace::restore_multiworkspace`，远程走 `open_remote_project` 再 `apply_restored_multiworkspace_state`。窗口出现后，`initialize_workspace` 注册的两个 `observe_new` 生效：`MultiWorkspace` 上挂 `Sidebar`、窗口关闭钩子与每 5 分钟一次的输入延迟/帧时长上报；`Workspace` 上装状态栏项、面板与 `register_actions`。

出口是至少一个窗口；`cx.windows()` 为空时兜底 `workspace::open_new`。

失败、超时与重试：

- 单个工作区恢复失败只记日志并计数；有窗口就 `show_toast_in_active_workspace`，全部失败则先开空工作区再弹 toast。
- 用户在启动时取消远程连接会使窗口被移除而错误计数仍为 0，所以额外检查 `cx.windows().is_empty()`，避免静默退出。
- 有启动请求时，等待恢复的上限是 `STARTUP_RESTORE_WAIT`（5 秒）；超时后请求改为在新窗口打开，窗口数可能与上次会话不同。
- 没有可恢复工作区且 `first_open` 不存在时调用 `show_onboarding_view`；否则 `workspace::open_new`，是否插入空 buffer 由 `on_new_window` 决定。

**打开一个路径或 URL**

入口有四个：进程参数、`app.on_open_urls`、`OpenListener`（CLI socket/pipe、`zed://` 深链、`on_reopen`）、`OpenZedUrl` 动作。

关键调用：`OpenListener::open(RawOpenRequest)` → 启动时注册的请求流循环 → `OpenRequest::parse` 按 URL 前缀分派 → `handle_open_request` 按 `OpenRequestKind` 分支；没有 kind 时本地路径走 `open_paths_with_positions`，远程走 `open_remote_project`，channel 链接先 `client.connect` 再 `join_channel`。

出口是目标窗口或面板收到内容，CLI 请求通过 `CliResponse` 回报 `Exit { status }`。无法识别的 URL 只记日志丢弃；各分支多以 `detach_and_log_err` 收尾，错误进日志而不是 UI；一次打开多个路径时单个失败逐条记录、其余继续。流程本身没有超时，唯一时间预算是恢复流程的 5 秒；macOS 冷启动的 `zed <path>` 会先等恢复完成或首窗出现，避免重复开窗。

## 6. 扩展点与配置

### 6.1 配置项

| 设置项 | 默认值 | 本层的处理与后果 |
|---|---|---|
| `restore_on_startup` | `last_session` | 决定恢复上次会话的全部窗口、只恢复最后工作区（`last_workspace`）还是不恢复（`none`）；选了 `last_session` 但没有上次会话时退化为 `last_workspace` |
| `on_new_window` | `launchpad` | 只有 `empty_tab` 会往新窗口插空 buffer，其余交给 `workspace` 的启动页 |
| `default_open_behavior`、`cli_default_open_behavior` | `existing_window` | 没有显式 open behavior 时决定复用窗口还是新开；后者也会被 CLI 的交互式询问写回用户设置 |
| `confirm_quit` | `false` | 为真时 `quit` 先弹确认，取消则整体中止退出 |
| `window_decorations` | `client` | 传给 `WindowOptions::window_decorations`；环境变量 `ZED_WINDOW_DECORATIONS` 优先级更高 |
| `use_system_window_tabs` | `false` | 为真时给 `WindowOptions::tabbing_identifier` 填 `zed` |
| `use_display_p3` | `false` | 透传给 `WindowOptions::use_display_p3` |
| `hide_mouse` | `on_typing_and_action` | 由本层的 `RegisterSetting` 转成 gpui 的 `CursorHideMode` |
| `reduce_motion` | `off` | 转成 `cx.set_reduce_motion`，关闭动画 |
| `text_rendering_mode` | `platform_default` | 设置变化时对已开窗口重设文本渲染模式与背景外观；`ClientSettings::server_url` 变化还会触发重连 |
| `fullscreen_mode` | `native` | macOS 的 `ToggleFullScreen` 据此选择原生全屏或 simple fullscreen |
| `disable_ai` | `false` | 关闭时本层移除 Agent 面板、过滤 AI 键位并重建菜单；设置项本身由 `project` 定义 |

环境变量：

| 变量 | 用途 |
|---|---|
| `ZED_STATELESS` | 由 `zed_env_vars` 定义；开启后数据库与 agent 线程库改用内存库，并跳过单实例检查（可视测试用） |
| `ZED_EXPERIMENTAL_A11Y` | 等于 `1` 时用可访问性平台构建 `Application`，否则用 `new_inaccessible` |
| `ZED_WINDOW_DECORATIONS` | 取 `server` 或 `client`，覆盖窗口装饰来源 |
| `ZED_ALLOW_EMULATED_GPU` | 存在时跳过软件模拟 GPU 的警告弹窗 |
| `ZED_FORCE_CLI_MODE` | 由 `cli` 定义；存在时 `stdout_is_a_pty` 恒为假，进程按 CLI 模式走 |

### 6.2 扩展点

- **`AppState::build_window_options`**：主窗口外观的唯一来源。`workspace` 只保存并调用这个函数指针，改主窗口行为要改 `zed::build_window_options`；About 窗口、错误提示这类一次性窗口在本层自建 `WindowOptions`。
- **`OpenListener` 与 `OpenRequestKind`**：加一种打开方式要同时改三处——`OpenRequest::parse` 的前缀解析、`handle_open_request` 的分支、以及 `is_focus_app_only` 这类"是否值得等恢复"的判断。
- **可序列化视图注册**：`onboarding::init` 用 `register_serializable_item::<Onboarding>` 与 `register_serializable_item::<WelcomePage>` 把页面登记进工作区恢复机制；`Onboarding` 自己实现 `workspace::SerializableItem`，`serialized_item_kind` 是 `OnboardingPage`。
- **动作注册**：App 级用 `cx.on_action`（`zed::init`），Workspace 级用 `workspace.register_action`（`register_actions`）；动作定义通常在 `zed_actions`，本层只绑定行为。
- **feature flag**：本层只初始化 `FeatureFlagStore` 并观察 `PanicFeatureFlag`（开启后才注册 `TestPanic`/`TestCrash`）；flag 取值来自服务端，`FeatureFlag::enabled_for_all` 可在客户端强制打开，`register_feature_flag!` 负责登记。
- **编译期开关**：`mimalloc`（可选分配器）、`track-project-leak`（窗口关闭后断言 `MultiWorkspace`、`Workspace`、`Project` 已释放）、`visual-tests`（额外产出 `zed-visual-test-runner`）。
- **平台条件编译**：macOS 独占 `Hide`/`HideOthers`/`ShowAll`、`move_to_applications`、`mac_only_instance`、simple fullscreen 与 bundle 内 git；Windows 独占 `windows_only_instance`、`--wsl`、`--foreground`、ETW 与 `conpty.dll` 探测；Linux/FreeBSD 独占 Unix datagram 单实例、inotify 失败提示、字体预热、窗口图标、sandbox launcher 与禁止 root 运行；其余 Unix 路径负责提升文件句柄上限、载入登录 shell 环境与 `askpass`。

## 7. 已知坑

1. **注册顺序即契约**：`cx.theme()`、`SettingsStore::get_global`、`Client::global` 在对应 `set_global` 之前调用会 panic。`build_window_options` 读 `cx.theme()`，所以窗口只能在 `theme_settings::init` 之后创建；`initialize_workspace` 必须在所有功能 `init` 之后、`cx.activate(true)` 之前调用，否则先开的窗口拿不到状态栏、面板与动作。
2. **单实例失败被当成"已在运行"**：Linux/FreeBSD 上 `listen_for_cli_connections` 返回任何错误（不只是 `ConnectionRefused`）都会让启动短路成 `zed is already running` 并以 0 退出；数据目录不可写、残留 socket 删不掉都属于这类情况。
3. **`ZED_STATELESS` 是惰性常量**：`bool_env_var!` 用 `LazyLock`，进程内首次读取后固定，而且"存在且非空即为真"，写 `0` 也等于开启。必须在启动早期设置（可视测试 runner 就在 `main` 开头设置），运行中改环境变量无效。
4. **目录创建早于日志**：`init_paths` 失败时走的是另一个 `Application` 实例来弹框，此时 `zlog` 还没初始化，这类失败在日志里查不到。
5. **启动请求与恢复的 5 秒预算**：带路径冷启动时，恢复没在 `STARTUP_RESTORE_WAIT` 内完成，请求就改成新窗口打开，最终窗口数可能与上次会话不同；macOS 冷启动还会先等恢复或首窗出现，否则容易多开。
6. **退出有防重入与异步保存**：`quit` 用原子布尔 `WAITING_QUIT_CONFIRMATION` 挡住重复触发，先按 `confirm_quit` 弹确认，再 `prepare_windows_to_quit` 逐个窗口等待保存；任一窗口拒绝关闭就整体放弃退出。
7. **菜单与键位是全量重建**：`disable_ai`、base keymap、vim/helix 开关或键盘布局任一变化都会整表重载（`reload_menus`、`reload_keymaps`）；用户键位内容来自被监视的 `keymap.json` 通道，重载时不再读盘。
8. **`APP_NAME` 与二进制名绑定**：启动代码里有编译期断言要求 `paths::APP_NAME_LOWERCASE` 与 `CARGO_BIN_NAME` 一致；派生仓库改二进制名时必须同步改 `paths` 里的 `APP_NAME`，否则编译不过。
9. **挂起检测不依赖执行器**：`reliability` 用一条独立 OS 线程（`HangLogging`）每秒采样 `profiler` 的任务与动作统计并写 trace，所以前台执行器卡死时仍能出报告；它的启动基线取自 `STARTUP_TIME`，与 `miniprofiler_ui` 共用。
