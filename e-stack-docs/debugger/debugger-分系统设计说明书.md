# 调试器与 DAP

> 隶属：nginiz-ed / 上级：《系统设计总览》

本分系统让编辑器能下断点、单步、看调用栈与变量：调试适配器协议（DAP）客户端、内置适配器、启动配置解析与调试界面。

## 1. 职责与边界

负责：

- DAP 客户端：与调试适配器进程建立传输（stdio/TCP）、发送请求、处理事件与能力协商。
- 适配器管理：内置适配器（LLDB、GDB、Delve、debugpy、Node 等）的探测、下载与启动参数构造；扩展提供适配器的接入。
- 会话：启动配置解析（`launch.json` 与任务定义）、会话生命周期、断点与数据断点。
- 界面：调试面板（调用栈、变量、监视、断点列表）与编辑器内联值。

不负责：

- 任务与终端执行（`language` 的 `task`、`terminal`）；调试只是任务的一种。
- 被调试程序本身的运行——适配器负责。
- 代理工具的编排（`agent`）；`debugger_tools` 只把调试能力暴露成工具。

## 2. crate 清单

| crate | 路径 | 代码行数 | 职责 |
|---|---|---|---|
| `dap` | `crates/dap` | 3213 | DAP 协议与客户端：`DebugAdapterClient`、会话、传输、适配器类型与转换 |
| `dap_adapters` | `crates/dap_adapters` | 3335 | 内置适配器：codelldb、gdb、go（delve）、javascript、python（debugpy） |
| `debug_adapter_extension` | `crates/debug_adapter_extension` | 246 | 扩展声明调试适配器的接入层 |
| `debugger_tools` | `crates/debugger_tools` | 1171 | 把调试能力包装成代理可调用的工具（查看会话、日志） |
| `debugger_ui` | `crates/debugger_ui` | 26908 | 调试界面：会话面板、断点、调用栈、变量与内联值的渲染与交互 |

## 3. 对外接口

- **适配器客户端（`dap::client::DebugAdapterClient`）**：`launch`/`attach` 发起会话，`request` 发送 DAP 请求，事件通过 `SessionEvent` 广播；会话以 `SessionId` 标识。
- **适配器（`dap::adapters::DapDelegate`）**：由适配器实现提供二进制定位、启动参数与 URL 解析；`DebugAdapterBinary` 描述可执行文件与参数。
- **适配器名（`DebugAdapterName`）**：启动配置里用名称选择适配器；未注册的名称直接报错。
- **调试任务（`DebugTaskDefinition`）**：从 `launch.json` 或任务模板解析出的调试配置，包含程序路径、参数与环境。
- **调试工具（`debugger_tools`）**：代理可查询当前会话与日志，不直接控制调试器。
- 非显然约束：一个会话只允许一个活动线程栈帧的求值上下文；会话结束后所有请求返回失败。

## 4. 依赖与数据边界

- 上游：`task`（启动配置）、`terminal`（被调试程序的输出）、`editor`（断点标记与当前行）、`project`（工作树与文件路径）。
- 持久化：断点按文件与行号存入本地数据库；启动配置读写 `.zed/debug.json` 或 `launch.json`。
- 不允许反向依赖：`dap` 不依赖 `debugger_ui`；`debugger_ui` 依赖 `dap` 的状态而非协议细节。

![图 1：从选择调试配置到命中第一个断点](assets/01-启动到断点.svg)

这张图回答：适配器、目标进程、编辑器之间的事件顺序，断点为什么是异步验证的。

## 5. 关键流程

1. **启动调试**：选择配置 → 解析适配器名 → 定位适配器二进制（必要时下载）→ 启动适配器进程 → `initialize` 握手 → `launch`/`attach` → 会话进入运行态。
2. **断点**：在编辑器下断点 → 未验证断点先登记 → 会话建立后按文件发送断点请求 → 适配器返回验证结果 → 标记已验证/未验证。
3. **单步与求值**：用户单步 → 发送 stepping 请求 → 收到 `stopped` 事件（原因可能是断点、单步、异常）→ 刷新栈帧与变量 → 界面高亮当前行。请求失败时保留上一帧状态并提示。
4. **终止**：用户停止或程序退出 → 发送断开/终止请求 → 结束会话 → 清理线程与断点验证状态。

## 6. 扩展点与配置

### 6.1 配置项

- `debugger` 设置段：默认适配器、是否允许下载适配器、日志级别。
- 每个调试配置的字段由 `DebugTaskDefinition` 定义（程序、参数、环境、工作目录、端口）。

### 6.2 扩展点

- `DapDelegate`：新增适配器实现该 trait 并注册名称。
- 扩展通过 `debug_adapter_extension` 声明适配器，宿主在启动时注册。

## 7. 已知坑

- **适配器是外部进程**：崩溃后会话不会自己恢复，必须检测进程退出并结束会话。
- **端口与路径的平台差异**：`attach` 的地址格式在 Windows 与类 Unix 上不同，配置不能跨平台复用。
- **断点验证是异步的**：启动瞬间断点状态未知，界面不能把未验证断点画成已生效。
- **会话与线程状态不同步**：`stopped` 事件可能来自任意线程，切换栈帧前必须更新当前线程。
- **调试输出与应用输出混流**：被调试程序的 stdout 与 DAP 事件要走不同通道，合并会让界面串行卡住。
