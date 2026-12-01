# 系统集成、沙箱、遥测与更新

> 隶属：nginiz-ed / 上级：《系统设计总览》

本分系统把编辑器接到操作系统上：进程沙箱、崩溃与遥测上报、自动更新、命令行工具安装、系统信息采集、音频提示与 Windows 资源。它不含编辑逻辑，失败时也不应让编辑器整体不可用。

## 1. 职责与边界

负责：

- 用平台原生机制把不可信子进程（代理工具、语言服务器、任务）限制在文件系统与网络的允许范围内。
- 采集崩溃、卡顿（hang）与使用事件，按用户开关决定是否上报。
- 检查、下载并安装新版本，必要时借助独立的更新助手进程完成自我替换。
- 安装 `zed` 命令行入口、注册 `zed://` URL 方案，以及 Windows 资源管理器右键菜单。
- 日志与追踪初始化：统一日志文件、tracing 订阅、Windows ETW 通道。

不负责：

- 设置项的定义与 UI——设置模型在 `settings`，开关的界面在 `settings_ui`。
- 网络传输实现——HTTP 在 `infra` 的 `http_client`，云 API 在 `collab`。
- 子进程的业务语义（起哪个 LSP、跑哪个任务）——归属 `language` 与 `workspace`。

## 2. crate 清单

| crate | 路径 | 代码行数 | 职责 |
|---|---|---|---|
| `sandbox` | `crates/sandbox` | 8305 | 沙箱策略模型（文件系统、网络、保护文件名）与三平台实现入口 |
| `sandbox_linux` | `crates/sandbox_linux` | 7827 | Linux 侧沙箱：bubblewrap 进程包装、broker 与 DNS/网络策略 |
| `crashes` | `crates/crashes` | 932 | 崩溃处理器安装与最小崩溃上下文采集 |
| `telemetry` | `crates/telemetry` | 67 | 遥测客户端初始化与上报入口 |
| `telemetry_events` | `crates/telemetry_events` | 130 | 上报事件的数据结构与序列化 |
| `hang_telemetry` | `crates/hang_telemetry` | 720 | 前台线程卡顿检测与上报（超时阈值、调用栈采样） |
| `ztracing` | `crates/ztracing` | 560 | tracing 订阅器装配（控制台、文件、Web 端）与 span 约定 |
| `ztracing_macro` | `crates/ztracing_macro` | 8 | `#[ztracing::instrument]` 一类的宏导出 |
| `zlog` | `crates/zlog` | 1716 | 日志落盘：日志目录、文件轮转、过滤规则与环境配置 |
| `zlog_settings` | `crates/zlog_settings` | 31 | 日志相关设置项的注册 |
| `etw_tracing` | `crates/etw_tracing` | 0 | Windows ETW 追踪层（条件编译，仅 Windows 生效） |
| `auto_update` | `crates/auto_update` | 1887 | 版本检查、下载、校验与触发安装 |
| `auto_update_helper` | `crates/auto_update_helper` | 911 | 独立更新助手进程，在应用退出后替换可执行文件 |
| `auto_update_ui` | `crates/auto_update_ui` | 374 | 更新提示与进度界面 |
| `release_channel` | `crates/release_channel` | 307 | 发布通道（Dev/Nightly/Preview/Stable）、应用版本与提交号解析 |
| `cli` | `crates/cli` | 1621 | 命令行参数解析、`zed://` 链接解析、补全脚本 |
| `install_cli` | `crates/install_cli` | 168 | 把命令行入口安装到 PATH、注册 URL 方案 |
| `askpass` | `crates/askpass` | 753 | Git 等外部进程的凭据提示窗口（git askpass 协议） |
| `credentials_provider` | `crates/credentials_provider` | 189 | 凭据读写的 trait 抽象 |
| `zed_credentials_provider` | `crates/zed_credentials_provider` | 194 | 基于系统凭据库的实现 |
| `system_specs` | `crates/system_specs` | 298 | 操作系统、CPU、内存等机器信息采集 |
| `audio` | `crates/audio` | 1239 | 提示音播放管线与音量策略 |
| `windows_resources` | `crates/windows_resources` | 132 | Windows 可执行文件的图标、清单等资源 |
| `explorer_command_injector` | `crates/explorer_command_injector` | 132 | 安装/卸载 Windows 资源管理器右键菜单项 |

![图 1：平台层的四组能力与消费方](assets/01-四组能力.svg)

这张图回答：沙箱、可观测性、更新、系统集成各自提供什么，谁在什么时机调用。

## 3. 对外接口

- **沙箱策略（`sandbox::SandboxPolicy`）**：`SandboxFsPolicy` 描述读写允许集合，`SandboxNetPolicy` 描述网络允许范围，`SandboxFilesystemLocation` 表示允许路径，`ProtectedFileName` 表示即使可写也不能改的文件名；`merge` 把多个策略合并成更严格的结果。平台入口按 `cfg(target_os)` 选择 seatbelt（macOS）、bubblewrap（Linux）与 PSEC（Windows）。
- **发布通道（`release_channel::ReleaseChannel`）**：`Dev` / `Nightly` / `Preview` / `Stable`；`AppVersion::global` 给出解析后的版本，`AppCommitSha` 记录构建提交号。
- **凭据（`credentials_provider`）**：读写凭据的 trait；实现方决定落到系统凭据库还是测试替身。
- **命令行（`cli`）**：解析启动参数与 `zed://` 深链，生成 shell 补全；`install_cli` 负责把入口装进 PATH。
- **更新（`auto_update::AutoUpdater`）**：对外暴露检查/下载/安装的状态与动作，界面层只订阅状态。
- **卡顿检测（`hang_telemetry`）**：对前台线程注册超时监控，触发时采集栈并上报。

## 4. 依赖与数据边界

- 上游：`gpui`（更新界面、沙箱拉起子进程时的生命周期）、`http_client`（下载与上报）、`release_channel`、`util`。
- 写入的数据：日志文件（`zlog`）、崩溃转储与遥测负载（发往远端，不落盘为长期数据）、安装器元数据。没有数据库表。
- 不允许反向依赖：本分系统不得依赖 `editor`、`project` 等编辑逻辑；需要业务信息时由调用方传入。

## 5. 关键流程

1. **启动初始化**：应用启动 → 安装崩溃处理器（`crashes`）→ 初始化日志与 tracing（`zlog`、`ztracing`）→ 读取遥测开关 → 若允许则建立上报客户端。任一步失败只降级，不阻止启动。
2. **检查更新**：按发布通道与版本/提交号请求更新元数据 → 比对版本 → 下载并校验 → 交给 `auto_update_helper` 在退出后替换；网络失败只提示，不阻塞编辑。
3. **沙箱运行子进程**：调用方给出策略 → 平台实现创建受限环境（Linux 走 bubblewrap、Windows 走 PSEC、macOS 走 seatbelt）→ 启动子进程；策略不满足时启动失败并返回明确错误，而不是静默降权。
4. **卡顿上报**：前台线程超过阈值未响应 → 采集栈 → 按遥测开关决定上报；关闭遥测时只记本地日志。

## 6. 扩展点与配置

### 6.1 配置项

- 遥测开关与崩溃上报开关是用户可见设置，读取后决定 `telemetry` 与 `crashes` 是否真正上报。
- 自动更新由发布通道与更新开关共同决定；开发者通道默认不检查正式版。
- 日志级别与输出目标由环境变量与 `zlog_settings` 共同决定。

### 6.2 扩展点

- `credentials_provider::CredentialsProvider` 是 trait，可替换实现。
- 沙箱按平台条件编译接入；新增平台需要同时提供策略翻译与进程创建。
- `ztracing` 的订阅器装配是唯一入口，新增输出目标（如远端 span）只改这里。

## 7. 已知坑

- **沙箱是「拒绝优先」**：策略只表达允许集合，漏配路径的表现是子进程读写失败而不是越权；排查时先看策略合并结果。
- **Windows PSEC 与 Linux bubblewrap 的能力不对等**：同样的策略在两个平台效果不同，跨平台行为差异要在调用方显式处理。
- **更新助手在应用退出后才替换二进制**：更新完成后必须退出应用才会生效，期间再次启动旧进程是正常现象。
- **ETW 只在 Windows 编译**：非 Windows 平台该 crate 为空实现，不能据此判断「追踪未启用」。
- **凭据不落明文**：`askpass` 与 `credentials_provider` 都只保存到系统凭据库或临时内存，日志里出现的密码必须经过脱敏。
