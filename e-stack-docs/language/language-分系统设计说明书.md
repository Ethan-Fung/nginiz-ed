# 语言支持、工具链与任务

> 隶属：nginiz-ed / 上级：《系统设计总览》

本分系统把一份源码变成「有语法、有诊断、有补全、能跑任务」的文件：语言注册与语法管线、语言服务器客户端、诊断模型、任务与工具链、REPL 与格式化。

## 1. 职责与边界

负责：

- 语言注册表：以语言名解析语法、配置、括号对、缩进规则、注释语法与高亮查询。
- 语法与高亮：解析树、查询映射（`highlight_map`）、语义 token 的叠加。
- 语言服务器：进程/网络传输、初始化握手、请求路由、能力声明与关闭。
- 诊断：从 LSP 或本地检查产生诊断集合，供编辑器渲染与诊断面板聚合。
- 语言工具：任务（构建/测试/运行）、工具链探测与选择、REPL（Jupyter）、外部格式化。
- 自动检测与引导：按 shebang/modeline 推断语言，首次打开某语言时提示安装扩展。

不负责：

- 语法树的绘制与光标交互——`editor`。
- 扩展的安装与宿主进程——`extensions`；本分系统通过扩展 API 读取扩展声明的语言适配器。
- 任务的终端执行细节——任务最终落到 `terminal` 或子进程，本分系统只负责「生成与编排」。

## 2. crate 清单

| crate | 路径 | 代码行数 | 职责 |
|---|---|---|---|
| `language` | `crates/language` | 28502 | 语言注册表与语言对象：语法、高亮、括号、缩进、任务上下文、REPL 提供者 |
| `language_core` | `crates/language_core` | 2654 | 语言定义的核心词汇：语法与高亮配置、语言配置、LSP 适配器与工具链类型 |
| `language_extension` | `crates/language_extension` | 838 | 把扩展声明的语言服务器适配器接入宿主调用 |
| `language_detection` | `crates/language_detection` | 138 | 按内容与文件名推断语言 |
| `language_onboarding` | `crates/language_onboarding` | 101 | 缺少语言支持时的引导提示 |
| `language_selector` | `crates/language_selector` | 780 | 为当前缓冲选择语言的界面 |
| `language_tools` | `crates/language_tools` | 6642 | 语言能力工具条：诊断面板、内联提示开关、代码动作入口 |
| `languages` | `crates/languages` | 16222 | 内置语言定义（每门语言一个目录：`config.toml` + 适配器 + 查询文件） |
| `lsp` | `crates/lsp` | 2939 | LSP 客户端：消息编解码、请求/通知分发、输入处理 |
| `lsp_command_selector` | `crates/lsp_command_selector` | 1183 | 选择并执行语言服务器命令的界面 |
| `lsp_locations` | `crates/lsp_locations` | 1582 | 多个跳转目标（定义/引用/实现）的选择界面与查找用法弹窗 |
| `node_runtime` | `crates/node_runtime` | 2044 | Node 运行时探测与下载，供基于 Node 的语言服务器与格式化器使用 |
| `prettier` | `crates/prettier` | 1222 | 外部 Prettier 格式化器的调用与配置解析 |
| `diagnostics` | `crates/diagnostics` | 5552 | 诊断渲染元素、诊断面板与工具栏控件 |
| `call_hierarchy` | `crates/call_hierarchy` | 2692 | 调用层级查询与界面（入调用/出调用） |
| `outline` | `crates/outline` | 1220 | 从语法树与 LSP 符号构建大纲条目树 |
| `outline_panel` | `crates/outline_panel` | 13582 | 大纲面板：条目树渲染、过滤、跳转 |
| `task` | `crates/task` | 3087 | 任务模板：解析 `tasks.json` 与语言提供的任务，解析变量与 VSCode 任务格式 |
| `tasks_ui` | `crates/tasks_ui` | 2883 | 任务选择、参数输入与重跑界面 |
| `repl` | `crates/repl` | 12974 | Jupyter 内核会话、Notebook 与 REPL 输出渲染 |
| `toolchain_selector` | `crates/toolchain_selector` | 1437 | 工具链选择界面与工具链设置的读写 |
| `grammars` | `crates/grammars` | 101 | 内置 Tree-sitter 语法的注册与版本绑定 |

## 3. 对外接口

- **语言注册（`language::LanguageRegistry`）**：`language_for_name` / `language_for_file` 返回可用语言；`register_language` 由内置语言与扩展共同调用。
- **语言对象（`language::Language`）**：暴露语法对象、高亮查询、括号对、缩进、注释符、任务上下文提供者（`TaskContextProvider`）与 REPL 提供者。
- **LSP 客户端（`lsp::LanguageServer`）**：`start` 建立传输、`initialize` 交换能力、`request`/`notify` 按方法分发；能力差异通过 `ServerCapabilities` 判断，不得假定所有服务器都支持某方法。
- **诊断（`diagnostics`）**：诊断集合按缓冲组织，`DiagnosticEntry` 携带范围、严重级别、来源服务器与相关消息。
- **任务（`task::TaskTemplate`）**：解析后的任务包含标签、命令、环境变量、工作目录与依赖顺序；`tasks_ui` 只消费模板与运行结果。
- **REPL（`repl::ReplStore`）**：按内核规格建立会话，向编辑器暴露「运行当前单元格」一类动作。
- **工具链（`language_core::toolchain`）**：工具链标识与路径解析，供任务与 LSP 启动复用。

## 4. 依赖与数据边界

- 上游：`gpui`（一切界面）、`project`（工作树、缓冲与项目设置）、`settings`、`multi_buffer`（诊断与高亮位置）、`extensions`（扩展声明的语言）。
- 持久化：语言服务器二进制与参数的缓存、任务模板、REPL 内核设置写入项目或全局设置；诊断与语法树只存在于内存。
- 不允许反向依赖：`lsp`、`language_core`、`task` 不得依赖 `editor` 或 UI；`diagnostics` 依赖编辑器只通过 `editor` 提供的渲染 trait。

![图 1：打开文件到语言能力就绪](assets/01-就绪时序.svg)

这张图回答：语言解析、服务器启动、诊断到达各在哪一步，失败时文件为什么还能编辑。

## 5. 关键流程

1. **打开文件触发语言**：工作树打开文件 → 按扩展名/内容解析语言 → 从注册表取语言对象 → 启动该语言的服务器（若配置了）→ 语法高亮与初始诊断就绪。服务器启动失败时文件仍可编辑，界面标出「语言服务器不可用」。
2. **LSP 请求**：编辑器发起定义/引用/补全请求 → `lsp` 按服务器路由 → 响应回来后由调用方换成模型类型 → 渲染结果；超时或服务器未响应时请求被丢弃并提示，不重试无限循环。
3. **诊断更新**：服务器推送 `publishDiagnostics` → 诊断集合替换该服务器负责的范围 → 编辑器重绘标记 → 诊断面板聚合。
4. **运行任务**：用户选任务 → 模板解析变量（工作目录、文件名、选中文本）→ 按终端或后台进程执行 → 输出回显到终端面板；模板缺变量时要求用户补全，不静默替换为空。
5. **REPL**：打开 REPL 视图 → 按内核规格启动 Jupyter 会话 → 执行单元格 → 输出渲染；内核退出时保留历史输出但标记会话结束。

## 6. 扩展点与配置

### 6.1 配置项

- 语言级设置（`languages` 段）：语言服务器路径与参数、格式化器、是否启用内联提示与语义 token。
- 任务设置：项目 `.zed/tasks.json` 与用户级任务、VSCode `tasks.json` 兼容字段。
- REPL 与 Prettier 设置：内核/格式化器可执行文件与参数。

### 6.2 扩展点

- 扩展声明语言与 LSP 适配器（`zed_extension_api` → `language_extension`）。
- `TaskContextProvider`：语言自己决定能识别哪些任务上下文。
- 语法通过 `grammars` 注册；新增内置语言需要同时提供 `config.toml`、查询文件与适配器。

## 7. 已知坑

- **服务器能力必须逐项判断**：不同 LSP 实现支持的请求集合差异很大，调用未声明的方法会静默无响应。
- **诊断是按服务器替换而非累加**：同一缓冲的多服务器诊断要各自保留来源，否则后到的服务器会覆盖先前结果。
- **语法树与缓冲坐标不同步的瞬间**：编辑后语法树解析是异步的，基于旧树的折叠/缩进必须在快照过期时放弃。
- **Node 相关能力依赖运行时**：未安装或无法下载 Node 时，基于 Node 的服务器与 Prettier 直接不可用，错误要指到具体缺失项。
- **任务模板变量是字符串替换**：变量未定义时必须报错而不是替换成空串，否则会执行到错误的命令。

## 8. 功能文档

- [《语言服务器会话》](./语言服务器会话/语言服务器会话-功能设计说明书.md)：服务器启动、握手、请求路由与诊断更新。
- [《查找用法弹窗》](./查找用法弹窗/查找用法弹窗-功能设计说明书.md)：查找用法的 0/1/≥2 分流、文件列表与整文件预览、零用法提示。
