# AI 代理、ACP 与编辑预测

> 隶属：nginiz-ed / 上级：《系统设计总览》

本分系统实现编辑器里的 AI 能力：对话代理（Thread）与会话面板、外部代理进程接入（ACP）、工具调用与权限、上下文服务、编辑预测（inline completion）及其评测。

## 1. 职责与边界

负责：

- 代理会话：消息流、线程持久化、代理配置（模型、工具、规则文件）、工具调用与权限决策。
- ACP（Agent Client Protocol）：把外部代理进程（Claude Code 等）接入为会话后端，复用同一套面板与工具授权。
- 工具与上下文：本地工具的注册与执行、上下文服务器（MCP 类）的客户端与协议、文件与终端等上下文的采集。
- 编辑预测：按光标上下文生成多行补全，采集与上报指标，提供离线评测入口。
- 面板与界面：代理面板、会话视图、差异预览、配置界面、技能与子代理入口。

不负责：

- 模型 API 的具体协议——`llm`；本分系统只通过统一模型抽象调用。
- 语言与项目数据本身——`language`、`project` 提供读写能力。
- 工具执行的终极沙箱——`platform` 的 sandbox；本分系统负责声明策略。

## 2. crate 清单

| crate | 路径 | 代码行数 | 职责 |
|---|---|---|---|
| `agent` | `crates/agent` | 95044 | 代理核心：线程模型、消息存储、工具注册与执行、权限与沙箱策略、模板 |
| `agent_ui` | `crates/agent_ui` | 105374 | 代理面板与会话视图：消息渲染、配置、差异、上下文附件、草稿 |
| `agent_settings` | `crates/agent_settings` | 2835 | 代理相关设置项（默认模型、工具授权持久化、规则文件） |
| `agent_skills` | `crates/agent_skills` | 0 | 代理技能（skills）声明与加载的空壳/占位 crate |
| `agent_servers` | `crates/agent_servers` | 24885 | 外部代理服务器登记：ACP 连接、自定义服务器与端到端测试 |
| `agent_ui_benchmarks` | `crates/agent_ui_benchmarks` | 0 | 代理面板渲染与交互基准（占位） |
| `acp_thread` | `crates/acp_thread` | 35833 | ACP 线程：会话内容、提交、压缩、提及、子代理与终端交互 |
| `acp_tools` | `crates/acp_tools` | 845 | ACP 工具调用的适配层（把协议工具转成本地执行） |
| `ai_onboarding` | `crates/ai_onboarding` | 933 | 首次使用 AI 的引导流程 |
| `context_server` | `crates/context_server` | 6288 | 上下文服务器客户端：协议、传输、OAuth 与监听 |
| `edit_prediction` | `crates/edit_prediction` | 15912 | 编辑预测核心：上下文提取、提示构造、供应商适配、结果应用 |
| `edit_prediction_cli` | `crates/edit_prediction_cli` | 18884 | 离线评测 CLI：跑数据集、算指标、导出报告 |
| `edit_prediction_context` | `crates/edit_prediction_context` | 4731 | 编辑预测的上下文模型（光标片段、相关文件、项目结构） |
| `edit_prediction_metrics` | `crates/edit_prediction_metrics` | 7502 | 编辑预测指标：接受率、延迟、按语言维度统计 |
| `edit_prediction_types` | `crates/edit_prediction_types` | 402 | 编辑预测的共享类型（预测、候选、状态） |
| `edit_prediction_ui` | `crates/edit_prediction_ui` | 4106 | 编辑预测的界面：ghost text、接受/拒绝提示与 onboarding |
| `eval_cli` | `crates/eval_cli` | 1149 | 通用评测 CLI 入口（与编辑预测评测共用框架） |
| `eval_utils` | `crates/eval_utils` | 147 | 评测工具函数（数据集读取、结果汇总） |
| `web_search` | `crates/web_search` | 68 | 网页搜索能力的抽象接口 |
| `web_search_providers` | `crates/web_search_providers` | 167 | 具体搜索供应商适配 |

## 3. 对外接口

- **线程（`agent::Thread`）**：一次会话的实体，持有消息列表与运行状态；`ThreadEvent` 广播消息追加、工具调用与错误，面板只订阅事件。
- **线程存储（`agent::thread_store::ThreadStore`）**：会话持久化到数据库，按工作区分组；恢复失败时保留只读历史。
- **工具（`agent::tools`）**：工具以名称 + 描述 + 参数 schema 注册，执行前经过权限检查（`tool_permissions`）；新工具必须声明所需能力。
- **ACP 客户端（`acp_thread::AcpThread`）**：以子进程方式启动外部代理，通过 JSON-RPC 收发会话内容、工具请求与终端操作；进程退出时线程置为终止态。
- **上下文服务（`context_server::ContextServer`）**：按服务器规格建立传输（stdio/HTTP），暴露工具与资源列表。
- **编辑预测（`edit_prediction::EditPredictionProvider`）**：`predict` 返回候选与置信信息；`edit_prediction_ui` 负责显示与应用。
- **规则文件**：线程在启动时收集项目内的 `.rules`、`AGENTS.md` 等指令文件，注入系统提示。

## 4. 依赖与数据边界

- 上游：`llm`（模型调用）、`language`/`project`（代码上下文）、`terminal`（工具执行）、`platform`（沙箱）、`settings`（配置）。
- 持久化：会话线程、草稿提示、工具授权决策写入本地数据库；上下文服务器 OAuth 令牌写入凭据库。
- 不允许反向依赖：`agent` 不依赖 `agent_ui`；`acp_thread` 不依赖面板；`edit_prediction` 不依赖 `agent`。

![图 1：一轮代理运行如何经过模型与工具](assets/01-一轮运行.svg)

这张图回答：一次对话里模型调用与工具执行如何交替，授权发生在哪一个环节。

## 5. 关键流程

1. **发起对话**：用户输入提示 → 面板采集上下文附件 → 线程创建并写入用户消息 → 调用模型（可能多次，含工具调用）→ 流式渲染回复 → 结束或等待用户确认下一个工具。
2. **工具调用与授权**：模型请求工具 → 按设置判断是否需确认 → 需要则弹确认卡片 → 用户允许后执行 → 结果作为消息回注；拒绝时回注「已拒绝」而不是静默跳过。
3. **外部代理会话**：选择 ACP 服务器 → 启动子进程并握手 → 面板显示同一套消息组件 → 工具请求转发给本地执行 → 会话结束时保存线程。
4. **编辑预测**：光标静止 → 采集上下文 → 请求模型（本地或远端）→ 候选以 ghost text 显示 → 用户接受则应用为一次编辑并记录指标；超时或低置信度则不显示。
5. **评测**：`edit_prediction_cli` 读数据集 → 对每条样本调用预测 → 计算接受与编辑距离指标 → 输出报告。

## 6. 扩展点与配置

### 6.1 配置项

- `agent`：默认模型、是否允许工具、工具确认策略、规则文件开关、子代理开关。
- `edit_prediction`：供应商与模型、触发方式（自动/手动）、是否使用项目上下文。
- `context_server`：服务器列表与启动命令、OAuth 凭据。

### 6.2 扩展点

- 工具注册表：新增本地工具需声明参数 schema 与所需能力。
- ACP 服务器登记：新增外部代理只需提供启动命令与协议版本。
- 编辑预测供应商：实现 provider trait 并在设置中选择。

## 7. 已知坑

- **工具调用必须可拒绝且有记录**：静默拒绝会让模型反复重试同一工具。
- **ACP 进程是外部进程**：崩溃、挂起、输出噪声都要单独处理，不能假设它按协议老实说话。
- **上下文体积会爆**：把整个文件塞进提示会触发上下文上限，采集端必须做裁剪并标注截断。
- **编辑预测的指标不能代表体验**：接受率受触发策略影响，评测口径要与线上一致才可比。
- **线程状态与 UI 状态是两份**：面板重开要能从线程存储恢复，不能只靠内存。

## 8. 功能文档

- [《代理会话与工具》](./代理会话与工具/代理会话与工具-功能设计说明书.md)：一次对话的完整闭环与工具授权。
