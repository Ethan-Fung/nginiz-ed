# 模型接入与提供商

> 隶属：nginiz-ed / 上级：《系统设计总览》

本分系统把各家 AI 模型收敛成一个统一的调用面：统一的请求/响应与流式事件、统一的能力声明与错误分类，以及每家的鉴权、模型列表与差异处理。

## 1. 职责与边界

负责：

- 统一抽象：模型（`LanguageModel`）与提供方（`LanguageModelProvider`）的 trait、流式完成事件（`LanguageModelCompletionEvent`）、工具调用的数据结构、token 用量与停止原因。
- 注册与选择：`LanguageModelRegistry` 维护可用模型与当前选中模型（`SelectedModel`），设置与界面从注册表取候选。
- 供应商实现：每家 provider 负责鉴权（API Key/OAuth/设备码）、模型列表、请求构造、流式解析与错误映射。
- 限流与配额：按供应商与模型做请求限流（`rate_limiter`），把「配额用尽」映射成可展示的错误类别。
- 提示资产：`prompt_store` 管理内置提示模板，`zeta_prompt` 负责提示中文本区域的哈希与差异表示。

不负责：

- 对话线程与工具执行——`agent`；本分系统只提供模型调用与工具 schema。
- 编辑预测的应用逻辑——`agent` 的 `edit_prediction`。
- 代理与网络基础设施——`infra` 的 `http_client`。

## 2. crate 清单

| crate | 路径 | 代码行数 | 职责 |
|---|---|---|---|
| `language_model` | `crates/language_model` | 2800 | 统一模型抽象与注册表：`LanguageModel`、`LanguageModelProvider`、选中模型 |
| `language_model_core` | `crates/language_model_core` | 4611 | 跨实现共享的核心类型：完成事件、错误分类、工具调用、用量、限流 |
| `language_model_selector` | `crates/language_model_selector` | 1270 | 模型选择器界面与收藏模型 |
| `language_models` | `crates/language_models` | 25056 | 提供方注册与设置：内置 provider 装配、扩展提供的模型、设置项投影 |
| `language_models_cloud` | `crates/language_models_cloud` | 2909 | 经 zed.dev 转发的模型（登录态下使用） |
| `cloud_llm_client` | `crates/cloud_llm_client` | 497 | 云模型客户端的薄封装 |
| `anthropic` | `crates/anthropic` | 4916 | Anthropic 接入：消息协议、工具调用、流式解析 |
| `bedrock` | `crates/bedrock` | 1915 | AWS Bedrock 接入：签名与模型注册 |
| `codestral` | `crates/codestral` | 426 | Codestral 接入（补全场景） |
| `deepseek` | `crates/deepseek` | 392 | DeepSeek 接入 |
| `google_ai` | `crates/google_ai` | 2627 | Google AI（Gemini）接入 |
| `llama_cpp` | `crates/llama_cpp` | 858 | 本地 llama.cpp 服务接入 |
| `lmstudio` | `crates/lmstudio` | 389 | LM Studio 本地服务接入 |
| `mistral` | `crates/mistral` | 477 | Mistral 接入 |
| `ollama` | `crates/ollama` | 913 | Ollama 本地服务接入与模型列表 |
| `opencode` | `crates/opencode` | 707 | OpenCode 接入 |
| `open_ai` | `crates/open_ai` | 8917 | OpenAI 接入：兼容协议、流式解析、错误映射 |
| `open_router` | `crates/open_router` | 897 | OpenRouter 聚合接入与模型元数据 |
| `openai_subscribed` | `crates/openai_subscribed` | 2496 | 订阅式 OpenAI 访问（经服务端凭据） |
| `copilot` | `crates/copilot` | 3337 | GitHub Copilot 鉴权与模型接入 |
| `copilot_chat` | `crates/copilot_chat` | 4690 | Copilot 聊天协议实现 |
| `copilot_ui` | `crates/copilot_ui` | 1096 | Copilot 的登录与状态界面 |
| `x_ai` | `crates/x_ai` | 158 | xAI 接入的薄层 |
| `x_ai_subscribed` | `crates/x_ai_subscribed` | 1471 | 订阅式 xAI 访问 |
| `zeta_prompt` | `crates/zeta_prompt` | 12112 | 提示文本的区域哈希、diff 表示与片段抽取 |
| `prompt_store` | `crates/prompt_store` | 1961 | 内置提示模板的存储与版本化读取 |

## 3. 对外接口

- **模型（`LanguageModel`）**：标识（provider id/name、model id/name）、能力标记（是否支持工具、图像、提示缓存）、`stream_completion` 发起调用并返回事件流。
- **提供方（`LanguageModelProvider`）**：`id`/`name`、`default_model`、可用模型列表、鉴权状态；`LanguageModelClient` 负责实际网络调用与错误映射。
- **注册表（`LanguageModelRegistry`）**：`language_models` 列出可用模型，`set_selected_model` 切换当前模型；切换后广播事件，消费方重新读取。
- **事件流（`LanguageModelCompletionEvent`）**：文本增量、工具调用增量、用量更新、结束原因；消费方必须处理「部分内容后失败」的情况。
- **错误（`LanguageModelCompletionError` + `ProviderErrorCategory`）**：区分配额、鉴权、网络、请求非法与服务器错误，界面按类别给不同提示。
- 非显然约束：工具调用的输入是增量拼接的 JSON，未完成前不可执行。

![图 1：从注册表到某家供应商的调用链](assets/01-调用链.svg)

这张图回答：注册表、统一抽象、供应商实现、传输层各管什么，新增一家要动哪几处。

## 4. 依赖与数据边界

- 上游：`http_client`（传输）、`credentials_provider`（密钥）、`settings`（模型与密钥配置）、`gpui`（选择器界面）。
- 持久化：API Key 存系统凭据库；模型选择、收藏模型与供应商开关写入设置文件。
- 不允许反向依赖：各供应商 crate 只依赖 `language_model`/`language_model_core` 与传输层，不得依赖 `agent` 或 UI。

## 5. 关键流程

1. **装配**：启动时 `language_models` 注册内置 provider → 读取设置中的密钥与开关 → 把可用模型写入注册表 → 恢复上次选中的模型。
2. **调用**：调用方给出请求（消息、工具 schema、温度）→ provider 构造 HTTP 请求 → 流式解析 → 逐条发出完成事件 → 结束时给出停止原因与用量。中途失败时事件流以错误结束，调用方决定是否重试。
3. **鉴权**：OAuth 类 provider 走设备码/回环回调（`oauth_callback_server`）→ 令牌存凭据库 → 过期时刷新；刷新失败标记为未登录并提示重新登录。
4. **限流**：请求前检查配额与并发上限 → 超限时按类别返回「限流」错误并给出可重试时间，不无限重试。

## 6. 扩展点与配置

### 6.1 配置项

- 每个 provider 的密钥/端点/自定义模型列表；默认模型与收藏模型；是否启用云模型与本地模型。
- 请求相关：超时、最大 token、温度等按 provider 暴露的可选项。

### 6.2 扩展点

- `LanguageModelProvider` trait：新增供应商实现该 trait 并在 `language_models` 注册。
- `inline_provider_settings` / `SubPageProviderSettings`：provider 自定义设置界面。
- `prompt_store`：新增内置提示模板。

## 7. 已知坑

- **能力差异必须显式降级**：不支持工具的模型收到工具 schema 会直接报错，调用方要按能力裁剪请求。
- **错误分类影响重试策略**：把配额错误当网络错误重试会放大问题。
- **令牌刷新是异步的**：并发请求同时触发刷新会产生竞争，必须串行化刷新。
- **流式响应的中途失败**：已输出的文本不能撤回，只能标记错误并保留部分内容。
- **本地服务的模型列表会变**：Ollama/LM Studio 的模型在服务重启后可能消失，选中模型要按可用性回退。
