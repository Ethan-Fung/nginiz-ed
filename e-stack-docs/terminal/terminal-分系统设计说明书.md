# 终端

> 隶属：nginiz-ed / 上级：《系统设计总览》

## 1. 职责与边界

终端分系统负责让用户在编辑器里得到一个可用的 shell，并把它的输出变成能绘制的字符网格。

- 建立并维持伪终端会话：为要运行的程序开 PTY、拉起交互 shell、转发按键与粘贴、接收子进程输出，并在进程退出后收尾。
- 把字节流解释成字符网格：由 Alacritty 终端模拟器处理 ANSI 序列，产出单元格、光标、模式位与回滚历史。
- 提供网格上的交互能力：选择与复制、滚动、搜索匹配、超链接识别与打开、vi 模式、鼠标事件上报。
- 把网格画成界面：按字体度量算出单元格尺寸与行列数，按批次绘制背景与文本，并挂上滚动条与面包屑。
- 以工作区条目身份管理终端：终端视图像标签页一样参与分屏、停靠、标题、序列化与恢复。

明确不负责的部分：

- 用哪个 shell、注入哪些环境变量、工作目录怎么解析，不由本分系统决定。`project` 分系统的 `create_terminal_shell` 与 `create_terminal_task` 先读设置与项目环境，再调用 `TerminalBuilder::new`。
- 分屏、标签、面板显隐与窗口生命周期属于 `workspace` 的 Pane 与 Panel 框架，终端只实现 `Item` 与 `Panel` 两个契约。
- 设置文件的解析、合并与项目级覆盖属于 `settings` 分系统，终端只声明终端设置结构并在运行时读取。
- 内联终端（agent 面板、REPL、调试器）复用 `TerminalView` 的嵌入模式与只读开关，宿主界面归各自分系统。

## 2. crate 清单

| crate | 路径 | 代码行数 | 职责 |
|---|---|---|---|
| `terminal` | `crates/terminal` | 11207 | 用一个 shell 子进程的 PTY 会话驱动 Alacritty 字符网格，并对外提供网格读写与交互原语（`Terminal` 与 `TerminalBuilder` 的生命周期） |
| `terminal_view` | `crates/terminal_view` | 11996 | 把字符网格绘制成 GPUI 元素并接入工作区的面板、分屏与状态持久化（`TerminalElement`、`TerminalView`、`TerminalPanel`） |

两个 crate 的分工是一条单向依赖：`terminal_view` 依赖 `terminal`，反向不成立。因此凡是「怎么显示」的问题都在 `terminal_view`，凡是「终端里发生了什么」的问题都在 `terminal`。

![图 1：终端会话与视图的分层](assets/01-会话与视图分层.svg)

这张图回答：PTY 会话、字符网格、绘制元素分别在哪一层，谁决定 shell 与工作目录。

## 3. 对外接口

会话与网格（`terminal`）：

- 终端实体（`Terminal`）：一个会话的全部状态与操作。关键方法包括按键注入（`try_keystroke`、`input`、`paste`）、尺寸与刷新（`set_size`、`sync`）、内容读取（`with_renderable_cells`、`get_content`、`last_content`）、搜索（`find_matches`）、任务收尾（`wait_for_completed_task`、`kill_active_task`、`release_pty_resources`）。
- 建造者（`TerminalBuilder`）：`new` 负责起 shell 与 PTY，`subscribe` 接管事件循环并把 `Terminal` 交回调用方；另有 `new_display_only` 系列用于不绑进程的只显示终端。
- 会话模式（`TerminalMode`）：`interactive`、`interactive_with_completion`、`task` 三种构造方式，决定退出码是否被上报。
- 网格尺寸（`TerminalBounds`）：单元格宽高加像素边界，`num_lines` 与 `num_columns` 是唯一的行列数来源。
- 每帧快照（`Content`）：光标、模式位（`Modes`）、显示偏移、选中范围、悬停词、网格变化标记（`GridLinesChange`）。
- 上行事件（`Event`）：`TitleChanged`、`BreadcrumbsChanged`、`OutputReplaced`、`CloseTerminal`、`Bell`、`Wakeup`、`BlinkChanged`、`SelectionsChanged`、`NewNavigationTarget`、`Open`。
- 导航目标（`MaybeNavigationTarget`）：`Url` 与 `PathLike` 两支，前者按 URL 正则判定，后者带终端当前工作目录。
- 启动失败（`TerminalError`）：携带目录、程序、参数、标题覆盖与底层 IO 错误，用于原样展示给用户。
- 任务状态（`TaskStatus`）：`Running`、`Unknown`、`Completed { success }`，其中 `Unknown` 表示事件循环先结束、没等到退出码。
- 无头开关（`HeadlessTerminal`）：进程级全局量，置位后不分配 PTY，改用普通子进程加管道。

视图与面板（`terminal_view`）：

- 终端视图（`TerminalView`）：实现 `Item`、`SerializableItem`、`SearchableItem`，是终端进入工作区的唯一入口；`TerminalView::deploy` 处理「新建终端」。
- 终端元素（`TerminalElement`）：实现 `Element`，只做测量、绘制与输入注册，终端状态一律通过实体句柄读取。
- 终端面板（`TerminalPanel`）：实现 `Panel`，同时以 `TerminalProvider` 身份接管工作区的任务派发。
- 滚动句柄（`TerminalScrollHandle`）：把终端的 `display_offset` 翻译成 gpui 的 `ScrollableHandle`。

动作命名空间：

| 命名空间 | 主要动作 |
|---|---|
| `terminal::` | `Clear`、`Copy`、`Paste`、`PasteText`、`ShowCharacterPalette`、`ScrollLineUp`、`ScrollLineDown`、`ScrollPageUp`、`ScrollPageDown`、`ScrollToTop`、`ScrollToBottom`、`ToggleViMode`、`SelectAll`、`SendText`、`SendKeystroke`、`RerunTask`、`RenameTerminal` |
| `terminal_panel::` | `Toggle`、`ToggleFocus` |
| `workspace::` | `NewTerminal`、`NewCenterTerminal`，两者都带 `local` 参数，用于在远程项目中强制开本地终端 |

本分系统不暴露 RPC 方法，也没有自己的命令行参数；远程终端由 SSH 承载，走的是普通 shell 启动路径。

## 4. 依赖与数据边界

上游依赖：

| 依赖 | 用途 |
|---|---|
| `alacritty_terminal` | PTY 创建、会话事件循环、字符网格与选择模型 |
| `vte` | ANSI 转义序列解析（`Handler` 与 `Processor`） |
| `gpui` | 实体、元素、输入分发、剪贴板、后台执行器 |
| `settings` / `theme` | 设置注册与合并、主题取色 |
| `project` | 本地会话的主要构造方。`create_terminal_shell` 与 `create_terminal_task` 决定 shell、环境与 cwd 后调用 `TerminalBuilder::new` |
| `workspace` | Pane、Panel、序列化框架与 `TerminalProvider` 契约 |
| `editor` / `ui` / `db` | 搜索栏与重命名编辑器、控件、SQLite 连接 |

另外，`acp_thread`、`agent_panel`、`repl`、`debugger_ui` 等宿主会直接用 `TerminalBuilder::new_display_only` 造不绑进程的终端。这条路径跳过 shell，但复用同一套网格与视图。

持久化数据：

- SQLite 表 `terminals`（连接 `TerminalDb`）：`workspace_id`、`item_id`、`working_directory`、`working_directory_path`、`custom_title`，主键为前两列，删除工作区时级联清理。网格内容与滚动位置不落库，恢复时只按 `item_id` 取回工作目录与自定义标题。
- 面板布局：分屏树序列化成 JSON 写入键值库的 `kv_store` 表，键由 `TerminalPanel::serialization_key` 生成，恢复时按同一键读回。
- 配置：终端设置写在用户设置文件与项目设置文件中，本分系统不自建配置文件。

反向依赖约束：

- `terminal` 不得依赖 `terminal_view`，也不得依赖 `project`；`project` 反过来依赖 `terminal`。
- `workspace` 不依赖这两个 crate。它只定义 `TerminalProvider` 契约，任务描述类型 `SpawnInTerminal` 来自 `task`；`TerminalPanel` 创建时调用 `set_terminal_provider` 把自己注册进去。

## 5. 关键流程

**流程一：从打开终端到画面出现。** 入口 `TerminalPanel::new_terminal`（或任务派发的 `spawn_task`）→ `project.create_terminal_shell` → `Entity<Terminal>` → 终端元素上屏。

1. `TerminalBuilder::new` 在后台执行：读模式、清 `SHLVL`、补 `LANG`、插入 `ZED_TERM` 等环境变量，然后开 PTY（`open_pty`）并把 emulator 与 PTY 接起来（`spawn_event_loop`）。
2. `TerminalBuilder::subscribe` 起前台任务消费事件流，把 `PtyEvent` 逐条交给 `process_event`，再以 `Event::Wakeup` 通知视图重绘。
3. `TerminalView::render` 造出 `TerminalElement`。真正的度量在 `TerminalElement::prepaint`：用字体里 `m` 的 advance 当单元格宽度、用字号乘行高倍数当行高，算出 `TerminalBounds`，随后调 `set_size` 与 `sync`。
4. `Terminal::sync` 在持有网格锁的前提下清空内部事件队列，再用 `make_content` 生成这一帧的快照。`TerminalElement::paint` 只按快照里的行列与样式批量画文本与背景。

失败停在哪：PTY 打不开、信号掩码取不到、子进程拉不起来，都会以 `TerminalError` 从 `TerminalBuilder::new` 返回。`TerminalPanel` 收到 `Err` 后不弹错误框，而是放一个 `FailedToSpawnTerminal` 标签页，把错误原文显示出来并提供「打开设置」。这里没有自动重试，用户改完设置需要重新开一个终端。

**流程二：按键注入到 shell。** 入口 `TerminalView::key_down` → `process_keystroke` → `Terminal::try_keystroke` → `write_input` → `PtySender::notify` → PTY。

1. vi 模式打开时，按键只驱动网格内的光标移动，不发给 shell，并由视图主动触发一次重绘。
2. 否则 `to_esc_str` 依据当前 `Modes` 与 `option_as_meta` 把按键翻译成转义序列。
3. `input` 标记已收到键盘输入、结束初始化命令的握手，然后 `write_input` 把「滚到底部」和「清空选择」两条内部事件排进队列。
4. `write_to_pty` 通过 `PtySender::notify` 把字节交给 alacritty 的会话循环写进 PTY。

失败停在哪：翻译不出转义序列时返回 false，事件继续向上冒泡，交给工作区快捷键；只读终端在视图层就吞掉按键。粘贴走 `Terminal::paste`，程序打开了括号粘贴模式时用 `ESC[200~` 与 `ESC[201~` 包裹正文。

**流程三：进程退出与关闭。** 入口是子进程退出 → `ChildExit` / `Exit` 事件 → `register_task_finished` → `Event::CloseTerminal` → `ItemEvent::CloseItem` → 标签页关闭、`Terminal` 析构。

1. `process_event` 调 `register_task_finished`：向完成通道写退出码、把 `TaskStatus` 置为 `Completed { success }`，并发出 `Event::CloseTerminal`。
2. `TerminalView` 把 `CloseTerminal` 转成 `ItemEvent::CloseItem`，由 Pane 关闭这个标签页。
3. 视图销毁导致 `Terminal` 析构时，`SubprocessHandle::kill` 收掉非 PTY 子进程，`release_pty_resources` 先发 `Msg::Shutdown` 再 `terminate_child_process`，并在 100 毫秒后补一刀 `kill_child_process`。

超时与兜底：`wait_for_completed_task` 只在任务模式下有结果，事件循环先结束的终端其状态从 `Running` 退化为 `Unknown`，不阻塞等待者。

## 6. 扩展点与配置

### 6.1 配置项

| 设置项 | 默认值 | 改了的后果 |
|---|---|---|
| `terminal.shell` | `system` | 只影响之后新开的终端。`program` 与 `with_arguments` 两支会让 `ShellBuilder` 拼接命令与参数 |
| `terminal.working_directory` | `current_project_directory` | 决定新终端 cwd 的解析策略，取值含当前文件目录、项目目录、家目录与固定路径 |
| `terminal.env` | 空 | 逐个追加给子进程。`SHLVL` 会被主动移除，`LANG` 缺失时补 `en_US.UTF-8` |
| `terminal.detect_venv` | `on` | 由 `project` 消费，开启时可能向 shell 注入激活脚本 |
| `terminal.font_size` / `font_family` / `line_height` | 继承 buffer 字体与标准行高 | 改变单元格尺寸，进而改变行列数并触发一次 PTY 尺寸变更 |
| `terminal.max_scroll_history_lines` | `10000`，上限 `100000` | 回滚行数。设置项注释明确写着重开才生效；任务终端固定用上限 |
| `terminal.scroll_multiplier` | `1.0` | 滚轮换算成行数的倍数，视图侧把下限夹到 `0.01` |
| `terminal.cursor_shape` | `block` | 光标形状。设置变更由 `settings_changed` 观察，立即应用到现有终端 |
| `terminal.blinking` | `terminal_controlled` | `off` 常灭、`on` 常闪、`terminal_controlled` 交给程序用转义序列决定 |
| `terminal.alternate_scroll` | `on` | 关掉时 emulator 建好后主动取消 alternate scroll 私有模式 |
| `terminal.copy_on_select` | `false` | 打开后松开鼠标即复制选中文本；与 2 像素拖拽阈值共同生效 |
| `terminal.keep_selection_on_copy` | `true` | 复制后是否保留选区 |
| `terminal.option_as_meta` | `false` | 打开后 Option 键按 meta 翻译，影响转义序列生成 |
| `terminal.open_links_in_mouse_mode` | `true` | 为 false 时，程序占了鼠标上报就不响应链接点击，只能加 shift |
| `terminal.minimum_contrast` | `45` | 绘制前按 APCA 对比度调整前景色，取值 0 到 106 |
| `terminal.bell` | `off` | 置为 `system` 时收到 BEL 会响系统铃声 |
| `terminal.toolbar.breadcrumbs` | `false` | 终端工具栏是否显示面包屑，变更即时生效 |
| `terminal.scrollbar.show` | 继承编辑器滚动条设置 | 终端竖滚动条的显隐 |
| `terminal.path_hyperlink_regexes` / `path_hyperlink_timeout_ms` | 内置路径与诊断规则；超时 `1` 毫秒 | 决定哪些文本被识别成可点击路径，以及发现预算 |
| `terminal.dock` / `default_width` / `default_height` / `starts_open` / `button` / `flexible` | `bottom` 停靠、`640` / `320`、启动不展开、显示状态栏按钮、弹性尺寸 | 影响面板摆放与初始尺寸，不改变会话本身 |

设置项在 `settings_content` 里声明为内容结构、在 `terminal_settings` 里转成运行时结构。真正生效的默认值写在仓库自带的默认设置文件 `assets/settings/default.json` 里，改默认值要改那份数据，改结构体上的文档注释不起作用。`shell`、`working_directory`、`env`、`detect_venv` 与路径超链接相关项允许项目级覆盖，其余只认用户设置。

### 6.2 扩展点

- `TerminalProvider`（由 `workspace` 定义）：任何持有工作区的东西只要实现这一个方法，就能接管 `SpawnInTerminal`。`TerminalPanel` 在创建时注册自己，因此替换终端面板不需要改 `workspace`。
- `TerminalSettings` 通过 `RegisterSetting` 派生注册进设置仓库。注册是编译期的，新增一种设置结构不需要改仓库初始化代码。
- `TerminalMode`：新增会话生命周期语义（例如需要退出码的另一类任务）从这里扩展，`task` 构造器保证完成通道的两端成对。
- `Terminal::write_output` 与 `replace_display_output`：给不经过 PTY 的输出提供入口，前者向现有 emulator 追加，后者整体换掉 emulator 并递增 generation。
- `HeadlessTerminal` 全局开关：无控制终端的宿主用它绕过 PTY，退回普通子进程加管道。
- `BlockProperties` 与 `BlockContext`：允许在光标下方插入一个 gpui 元素块，内联助手用的就是这条路径。
- 平台分支：Windows 走 `tty_escape_args` 与 `SearchPathW` 解析 shell 路径，Unix 走前台线程的信号掩码；`#[cfg(any(test, feature = "test-support"))]` 打开输入日志与 PTY 写入日志。

## 7. 已知坑

- 重建 emulator 后旧事件会被丢掉。`replace_display_output` 递增 `output_generation`，`process_pty_event` 只接受同代事件，跨代事件静默丢弃。
- 输出不是逐个字节上屏。`subscribe` 会把 4 毫秒窗口内的事件合批，`Wakeup` 只保留最后一条，单批上限 100 条。任何「每来一段输出就刷一帧」的假设都不成立。
- 像素级尺寸变化不触发 PTY resize。`set_size` 只在行列数或单元格尺寸变化时才把 `Resize` 排进队列，这是为了避免拖动边框时刷出大量 `SIGWINCH` 与回流。
- 行列数用 `next_up()` 修正浮点误差。直接用 `floor` 会把最后一行算进不可见回滚区。
- 单元格宽度取字体里 `m` 的 advance。换成非等宽字体不会报错，只会让整张网格错位。宽度还会被强制拉到至少两列，因为单列终端渲染宽字符会让 alacritty 出错。
- 嵌入模式与独立模式取字号的来源不同：嵌入模式用 `window.text_style` 的字号，独立模式用终端字号或 buffer 字号。给内联终端调字号要改宿主的文本样式。
- Unix 上必须在构造 `Terminal` 之前捕获前台线程的信号掩码。终端构造跑在后台线程，直接用后台线程的掩码会让子进程屏蔽掉 Ctrl-C 之类的信号。
- 拖拽超过 2 像素才算开始选择。阈值与 `copy_on_select` 配合，避免窗口聚焦时那一下点击覆盖剪贴板。
- Windows 上等于 shell 程序名的窗口标题被忽略，否则面包屑会显示 shell 可执行文件路径。
- 列数变化会清空 cwd 历史。`working_directory` 依赖回滚区位置记录，回流后旧记录失效，只能重新从提示符里解析。
- 滚动句柄的 `offset` 与终端的 `display_offset` 方向相反，且偏移不直接写回终端，而是放进 `future_display_offset` 等下一帧的 `render` 消费。
- 只读终端在输入处理器里也拦截文本替换，`replace_text_in_range` 先看只读位再提交，宿主别指望绕过。
