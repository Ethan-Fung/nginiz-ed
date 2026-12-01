# 协作、远程开发与云通信

> 隶属：nginiz-ed / 上级：《系统设计总览》

本分系统让多个编辑器实例共享同一份编辑状态：协作房间与频道、共享会话、RPC 协议与传输、远程开发（桌面端连接远端守护进程）、开发容器，以及与 zed.dev 云 API 的通信。

## 1. 职责与边界

负责：

- 连接：与协作服务端建立鉴权连接，维护用户、连接与重连状态（`client`）。
- 协议：定义并序列化桌面端与服务端之间的消息（`proto`），提供请求/响应与通知的分发（`rpc`）。
- 会话：把一组共享缓冲、参与者与跟随状态组织成 `Session`，按操作序列保证一致性。
- 协作服务端：房间、频道、成员、调用、共享用户体验（`collab` 内的 HTTP API + RPC 服务）。
- 远程开发：桌面端连接远端 `remote_server` 守护进程，把项目能力（文件、语言服务器、终端）代理过来。
- 云服务与实时音视频：云 API 客户端、LiveKit 的令牌与房间接入。

不负责：

- 缓冲与编辑语义——`editor`；语言服务器——`language`；面板布局——`workspace`。
- 协作界面的具体布局——`collab_ui` 负责，本分系统只提供状态与事件。
- 凭据存储——`platform` 的 `credentials_provider`。

## 2. crate 清单

| crate | 路径 | 代码行数 | 职责 |
|---|---|---|---|
| `collab` | `crates/collab` | 14874 | 协作服务端：HTTP API、鉴权、数据库、房间与 RPC 服务装配 |
| `collab_ui` | `crates/collab_ui` | 6843 | 协作界面：频道视图、参与者列表、跟随提示、通话 UI |
| `client` | `crates/client` | 5658 | 客户端连接：鉴权、重连、用户与 LLM 令牌、代理与深链解析 |
| `rpc` | `crates/rpc` | 2768 | RPC 层：连接、消息流、Peer 与请求路由 |
| `proto` | `crates/proto` | 1777 | 协议定义：请求/响应/实体消息与信封 |
| `net` | `crates/net` | 448 | 网络传输的共用类型与 TCP 辅助 |
| `session` | `crates/session` | 151 | 协作会话：共享缓冲集合与参与者状态 |
| `channel` | `crates/channel` | 1915 | 频道模型：成员、权限与频道列表 |
| `call` | `crates/call` | 3392 | 通话模型：通话状态、参与者与音视频开关 |
| `remote` | `crates/remote` | 10404 | 客户端远程开发：协议、传输、代理与远程身份 |
| `remote_connection` | `crates/remote_connection` | 856 | 到远端服务的连接建立与重连策略 |
| `remote_server` | `crates/remote_server` | 11823 | 远端守护进程：无界面项目、文件与语言服务、TCP 接入 |
| `dev_container` | `crates/dev_container` | 17159 | 开发容器：容器规格解析、启停与端口转发 |
| `livekit_api` | `crates/livekit_api` | 486 | LiveKit 服务端 API 客户端（签发令牌、管理房间） |
| `livekit_client` | `crates/livekit_client` | 3836 | 在 GPUI 中使用 LiveKit 的音视频客户端 |
| `cloud_api_client` | `crates/cloud_api_client` | 692 | zed.dev 云 API 的 HTTP 客户端 |
| `cloud_api_types` | `crates/cloud_api_types` | 713 | 云 API 的请求/响应类型 |
| `journal` | `crates/journal` | 301 | 协作操作序列：副本标识（`ReplicaId`）与 Lamport 时钟 |

## 3. 对外接口

- **客户端（`client::Client`）**：`Client::global(cx)` 取全局连接；对外暴露登录用户（`UserStore`）、连接状态与事件（`ClientEvent::Connected`/`Disconnected`），调用方按事件更新界面，不轮询。
- **会话（`session::Session`）**：维护共享缓冲的参与者集合与跟随目标；加入/离开通过消息同步。
- **协议（`proto`）**：所有跨端消息归类为请求、响应与通知三类，新增消息必须在 `proto` 里同时登记请求与响应，否则对端无法解析。
- **RPC（`rpc::Peer`）**：`send_request`/`send_notification` 与接收端按 `Request` 枚举分发；连接断开时未完成的请求以错误结束。
- **远程（`remote::RemoteClient`）**：把文件读写、LSP、终端等能力以 `proto` 消息转发到 `remote_server`；远端异常通过连接错误上抛。
- **开发容器（`dev_container`）**：以容器规格描述开发环境，暴露启停与状态查询；容器不可用时退回本地。
- **云 API（`cloud_api_client`）**：类型化请求封装，错误区分「未登录」「网络失败」「服务端错误」。

## 4. 依赖与数据边界

- 上游：`rpc`/`proto`（协议）、`http_client`（HTTP）、`fs`/`project`（远程项目代理）、`gpui`（协作 UI 与信号）、`credentials_provider`（令牌）。
- 持久化：服务端使用 Postgres（房间、频道、用户与消息记录）；客户端只缓存令牌与最近会话元数据，不落业务数据。
- 不允许反向依赖：`rpc`、`proto` 不得依赖 `client` 或任何 UI；`remote_server` 不得依赖桌面 UI crate。

![图 1：一次共享编辑从本地到远端](assets/01-共享编辑时序.svg)

这张图回答：乐观更新与服务端串行化的先后关系，被拒操作回滚到什么程度。

## 5. 关键流程

1. **建立连接**：启动时读取令牌 → `client` 建立 WebSocket 连接并鉴权 → 成功后注册 RPC 处理器并广播已连接 → 连接断开按退避重连，未登录状态下降级为本地模式。
2. **加入房间**：选择频道 → 服务端校验成员资格 → 客户端收到房间状态（参与者、共享项目、通话）→ `session` 建立共享缓冲订阅 → 界面显示参与者。
3. **共享编辑**：本地编辑产生操作 → 附加副本标识与 Lamport 序（`journal`）→ 经 RPC 发往服务端 → 服务端串行化并广播 → 各客户端按序应用，落后太多时请求快照重建。
4. **远程开发**：本地选择远端主机 → `remote_connection` 建立 TCP 连接并握手 → 远端 `remote_server` 创建无界面项目 → 文件与语言服务请求经 `remote` 转发。握手失败时给出具体原因（版本不符、鉴权失败、网络不可达）。
5. **开发容器**：解析容器规格 → 启动容器并挂载工作目录 → 端口与命令转发 → 容器退出时清理连接并提示。

## 6. 扩展点与配置

### 6.1 配置项

- 服务端地址（自托管场景）与代理设置；协作与通话的开关；远程主机列表。
- 开发容器的规格文件与默认镜像。

### 6.2 扩展点

- `proto` 的请求枚举是唯一协议入口，新增能力必须成对添加请求与响应。
- `rpc` 的处理器注册表允许服务端按方法挂载处理函数。
- 远端能力通过 `remote::protocol` 登记，新增代理能力需同时改两端。

## 7. 已知坑

- **服务端是唯一权威**：客户端乐观更新必须先于服务端确认，冲突以服务端顺序为准；回滚要覆盖本地已渲染的状态。
- **重连必须重建会话**：断线期间的操作不会自动重放，重连后要按快照对齐，否则会出现「幽灵文本」。
- **协议变更不向后兼容**：请求/响应结构改动会让旧客户端解析失败，版本协商在握手阶段完成。
- **远端项目是代理不是副本**：本地不能假设远端文件存在，所有读写都要经过 RPC 并处理失败。
- **通话与协作是两条链路**：LiveKit 断开不影响文本协作，反之亦然，界面要分别表示状态。

## 8. 功能文档

- [《协作会话》](./协作会话/协作会话-功能设计说明书.md)：连接、加入房间、共享编辑与断线重连。
