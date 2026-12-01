# 基础库、存储与传输

> 隶属：nginiz-ed / 上级：《系统设计总览》

本分系统是各功能分系统共同依赖的底座：通用工具、SQLite 存储栈、HTTP/SOCKS 传输、时间与调度抽象、特性开关。它不包含任何产品行为，也不定义 UI。

## 1. 职责与边界

负责：

- 提供不依赖产品语义的通用能力：路径与进程、shell 命令解析、序列化辅助、测试工具。
- 封装 SQLite 的全部访问方式：连接、参数绑定、语句缓存、迁移、键值存储。
- 提供 HTTP 客户端抽象与平台实现（含代理、TLS 根证书、AWS SDK 适配），供各云服务与模型供应商复用。
- 提供可注入的时间源与调度器，使跨线程副作用在测试中可确定。
- 提供「精细化结构体」（`Refineable`）与特性开关两套编译/运行期开关机制。

不负责：

- 业务数据模型与表结构设计——归属各自功能分系统（例如项目数据库在 `project`）。
- 面向用户的错误文案与通知——归属 `ui` 与调用方。
- 具体云 API 的语义——云 API 客户端在 `collab`，模型供应商在 `llm`。

## 2. crate 清单

| crate | 路径 | 代码行数 | 职责 |
|---|---|---|---|
| `util` | `crates/util` | 10996 | 通用工具集合：路径列表、进程与命令构建、shell 环境、文件归档、脱敏、markdown 片段、测试辅助 |
| `util_macros` | `crates/util_macros` | 286 | 供 `util` 使用的过程宏（如测试宏与字符串辅助） |
| `collections` | `crates/collections` | 419 | 统一 `HashMap`（`FxHashMap`）与有序映射（`VecMap`）等集合别名，约束全局默认哈希器 |
| `clock` | `crates/clock` | 336 | 时间抽象与系统时钟实现，让测试可以替换时间源 |
| `scheduler` | `crates/scheduler` | 3220 | 基于时钟的定时器与任务调度执行器，含可在测试中快进的实现 |
| `http_client` | `crates/http_client` | 670 | HTTP 客户端 trait、请求体（`AsyncBody`）、代理/重定向/超时装饰器与测试替身 |
| `http_client_tls` | `crates/http_client_tls` | 31 | TLS 根证书与证书校验配置 |
| `http_proxy` | `crates/http_proxy` | 2694 | 系统代理发现与代理解析（环境变量、系统设置） |
| `proxy_handshake` | `crates/proxy_handshake` | 1435 | 无 IO 的 HTTP CONNECT 与 SOCKS 握手状态机，供各传输实现复用 |
| `reqwest_client` | `crates/reqwest_client` | 505 | `HttpClient` 的 reqwest 实现，生产环境的默认传输 |
| `aws_http_client` | `crates/aws_http_client` | 105 | 把 `HttpClient` 适配成 AWS SDK 的 HTTP 连接器 |
| `oauth_callback_server` | `crates/oauth_callback_server` | 494 | 本机回环 OAuth 回调服务与共用返回页 |
| `feature_flags` | `crates/feature_flags` | 922 | 特性开关 trait、注册表与「开关加载完成」回调 |
| `feature_flags_macros` | `crates/feature_flags_macros` | 191 | 特性开关的声明宏（生成 flag 类型与读取入口） |
| `sqlez` | `crates/sqlez` | 2708 | SQLite 封装：连接、`Bindable` 参数绑定、语句缓存、迁移与保存点 |
| `sqlez_macros` | `crates/sqlez_macros` | 103 | 生成类型化查询与建表语句的过程宏 |
| `db` | `crates/db` | 1092 | 应用级数据库装配：`AppDatabase`、库文件路径与作用域、键值存储（`kvp`） |
| `migrator` | `crates/migrator` | 9036 | 数据库迁移注册表与迁移执行顺序 |
| `time_format` | `crates/time_format` | 1162 | 人类可读的时长与时间格式化 |
| `refineable` | `crates/refineable` | 133 | `Refineable` trait：以「部分字段覆盖」方式构造或修改复杂配置结构 |
| `derive_refineable` | `crates/refineable/derive_refineable` | 549 | `Refineable` 的派生宏 |
| `env_var` | `crates/env_var` | 41 | 环境变量读取的薄封装，统一「存在/为空」的判断口径 |
| `shell_command_parser` | `crates/shell_command_parser` | 1993 | 把 shell 命令行解析成词元与重定向结构，供任务与终端复用 |

![图 1：存储栈与 HTTP 装饰链](assets/01-存储与传输.svg)

这张图回答：连接、线程安全包装、数据库、迁移、键值存储的层次，以及 HTTP 装饰器叠加顺序。

## 3. 对外接口

- **数据库连接（`sqlez::connection::Connection`）**：`open_file` / `open_memory` 打开连接，`persistent()` 与 `can_write()` 回答连接属性，`sql_has_syntax_error` 供诊断与测试使用。跨线程共享用 `sqlez::thread_safe_connection::ThreadSafeConnection`，它把同一个连接串行化，避免 SQLite 的多写冲突。
- **应用数据库（`db::AppDatabase`）**：`AppDatabase::global(cx)` 取全局连接；`db::open_db` 按 `DbScope` 打开库文件，`db::db_path` 决定路径。
- **键值存储（`db::kvp::KeyValueStore`）**：`read_kvp` / `write_kvp` / `delete_kvp` 读写字符串键值，`scoped(namespace)` 得到带前缀的视图。
- **迁移（`migrator::Migrator`）**：实现者提供迁移列表，`db::open_db` 在建连时按顺序执行。
- **HTTP（`http_client::HttpClient`）**：`send` 接收方法与 URL 返回响应流；装饰器 `HttpClientWithProxy`、`HttpClientWithUrl` 叠加代理与基址；`BlockedHttpClient`、`FakeHttpClient` 用于禁止联网与测试。
- **特性开关（`feature_flags::FeatureFlag`）**：`FeatureFlagViewExt` 在视图中读取开关值，`OnFlagsReady` 等开关远端值到位后再执行。

## 4. 依赖与数据边界

- 上游：`collections`、`util` 是几乎所有 crate 的依赖；`http_client` 只依赖 `collections` 与 `util`，反向依赖被视为分层破坏。
- 持久化：本分系统只提供机制，不拥有业务表。它自己写的数据是键值存储（`kvp` 表）与各作用域数据库文件；`db::FileDbFailure` 表示库文件不可用时的降级状态。
- 不允许反向依赖：`sqlez`、`db`、`http_client` 不得引用任何功能 crate（`editor`、`workspace` 等）。

## 5. 关键流程

1. **打开数据库**：调用方给出 `DbScope` 与 `Migrator` → `db::db_path` 计算库文件 → `db::open_db` 建连并执行迁移 → 返回可用连接；迁移失败时连接不交付，错误向上传播。
2. **HTTP 请求**：调用方构造请求体（`AsyncBody`）→ `HttpClientWithProxy` 解析并附加代理 → 底层 `reqwest_client` 发出 → 响应以流式 `AsyncBody` 返回；超时由 `RequestTimeout` 装饰器控制，超出即返回错误而不是挂起。
3. **定时任务**：`scheduler` 用 `clock` 的时间源排队 → 到期后在执行器上运行 → 测试用可推进时钟的调度器，避免真实等待。

## 6. 扩展点与配置

### 6.1 配置项

- 本分系统没有用户可见的设置项；行为由调用方传入（超时、代理、数据库路径）。
- 环境变量：`env_var` crate 统一读取；代理相关变量由 `http_proxy` 解析，具体变量名以其实现为准。

### 6.2 扩展点

- `HttpClient` 是 trait：新增传输实现只需实现该 trait 并在装配层替换。
- `Migrator` 是 trait：功能分系统各自实现自己的迁移表。
- `Refineable`：配置结构通过派生宏获得「基于默认值覆盖部分字段」的能力。
- `FeatureFlag`：新增开关先声明 flag 类型，再由 `FeatureFlagViewExt` 在 UI 层读取。

## 7. 已知坑

- **SQLite 连接不能多线程并发写**：跨线程访问必须走 `ThreadSafeConnection`；直接共享 `Connection` 会在运行时出现「database is locked」。
- **迁移一旦发布就不能改**：迁移按顺序执行且记录版本，修改已发布迁移会让已有用户库与新装库结构分叉。
- **`collections::HashMap` 不是标准库的哈希器**：它默认使用更快但非抗碰撞的哈希，涉及不可信输入的大量键时要评估退化风险。
- **测试替身必须显式装配**：`BlockedHttpClient` / `FakeHttpClient` 不会自动生效，忘了替换会在测试里发真实请求。
- **代理握手是纯状态机**：`proxy_handshake` 不持有 socket，调用方负责驱动读写；把状态机当连接用会卡死。
