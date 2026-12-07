# 窗口、面板与命令中枢

> 隶属：nginiz-ed / 上级：《系统设计总览》

本分系统是界面骨架：一个窗口里有什么、怎么分栏、每个栏里放什么、用户按下命令时谁接收。它把各功能分系统提供的「项目项」组装成可用的工作区，并承载全局动作与选择器交互。

## 1. 职责与边界

负责：

- 窗口级状态：`Workspace` 实体持有一个或多个 `Pane`，管理活动项目项、历史与持久化布局。
- 面板框架：`Pane`（标签组）与 `Dock`（左右/下侧停靠区）的布局、拖拽、缩放与折叠。
- 项目项协议：`Item` / `ProjectItem` trait 定义「能被面板托管的东西」；注册表决定某文件由哪个视图打开。
- 交互基础设施：选择器（`Picker`）与命令面板（`CommandPalette`）的通用骨架、模态层、通知与状态栏。
- 全局动作：`zed_actions` 定义跨分系统共用的动作，`action_log` 记录动作派发以便调试。

不负责：

- 具体面板的业务内容（项目树在 `project_panel`、终端在 `terminal_view`、代理在 `agent_ui`）；本分系统只提供容器与生命周期。
- 设置项定义（`settings`）与主题（`ui`）。
- 编辑器内部交互（`editor`）。

## 2. crate 清单

| crate | 路径 | 代码行数 | 职责 |
|---|---|---|---|
| `workspace` | `crates/workspace` | 57509 | 工作区本体：面板容器、标签、状态栏、模态与通知层、布局持久化 |
| `sidebar` | `crates/sidebar` | 27392 | 左侧栏容器：多面板切换、代理/项目/聊天等入口的托管 |
| `picker` | `crates/picker` | 4636 | 选择器通用实现：列表渲染、键盘导航、预览区与持久化 |
| `picker_preview` | `crates/picker_preview` | 603 | 选择器右侧预览的通用渲染 |
| `tab_switcher` | `crates/tab_switcher` | 1677 | 最近标签切换器（按最近使用顺序） |
| `command_palette` | `crates/command_palette` | 2148 | 命令面板：按名称/键位搜索动作并执行 |
| `command_palette_hooks` | `crates/command_palette_hooks` | 154 | 命令面板拦截钩子：其他分系统可自定义某动作的候选与执行 |
| `action_log` | `crates/action_log` | 3545 | 动作派发日志与可视化，用于定位「按键没反应」 |
| `open_path_prompt` | `crates/open_path_prompt` | 2821 | 打开任意路径的输入提示（支持 `path:line:column`） |
| `menu` | `crates/menu` | 37 | 菜单项类型的薄封装，供标题栏与原生菜单共用 |
| `zed_actions` | `crates/zed_actions` | 1007 | 跨分系统共用的动作定义（如应用级菜单动作） |

![图 1：工作区的容器结构与项目项协议](assets/01-容器与项目项.svg)

这张图回答：窗口、标签组、停靠区、项目项之间的持有关系，以及注册表在打开路径时扮演的角色。

## 3. 对外接口

- **工作区（`workspace::Workspace`）**：`open_path` / `open_local_path` 一类方法把路径变成项目项；`active_item()`、`panes()`、`focus` 系列方法读取与切换状态；所有变化通过 `WorkspaceEvent` 广播（项目项激活、面板变化、窗口关闭请求）。
- **项目项（`workspace::Item`）**：`item_id()`、`tab_content()`、`clone_on_split()`、`save` 等构成一个可托管视图的契约；`ProjectItem` 额外要求绑定 `ProjectEntryId` 与 `ProjectPath`。
- **面板（`workspace::Pane` / `Dock`）**：`Pane::activate_item`、`split`、`close_item`；`Dock` 的 `position`（左/右/下）与可见性控制。
- **选择器（`picker::Picker`）**：以 delegate 提供候选、筛选与确认；列表行渲染与高亮由 `picker::render` 统一。
- **命令面板（`command_palette::CommandPalette`）**：从动作注册表读取可执行动作，按名称与键位匹配，执行时走标准动作派发。
- **动作日志（`action_log`）**：记录动作名、来源窗口与时间，供调试与回归定位。

## 4. 依赖与数据边界

- 上游：`gpui`（窗口与元素）、`ui`/`theme`（组件与皮肤）、`project`（项目实体）、各功能分系统的项目项实现。
- 持久化：窗口布局、面板可见性、标签顺序与最近文件写入本地数据库（工作区级键值）；键结构由 `workspace::persistence` 定义。
- 不允许反向依赖：`picker`、`menu` 不得依赖任何具体面板 crate；`workspace` 通过 trait 与注册表而非具体类型认识面板。

## 5. 关键流程

1. **打开文件**：路径 → 项目项注册表按路径与语言选出视图构造器 → 构造项目项 → 放进活动 `Pane`（必要时先 split）→ 激活并聚焦。构造失败时显示「无法打开」项（`invalid_item_view`），不留空白标签。
2. **关闭窗口**：`Workspace` 收到关闭请求 → 逐个项目项询问是否可关闭（未保存提示）→ 保存布局 → 释放项目项。任一项拒绝关闭则整个窗口不关闭。
3. **命令执行**：按键/命令面板 → 动作派发 → 当前焦点元素或工作区处理 → 若无人处理则落到全局处理器；`action_log` 记录派发结果，便于排查未绑定动作。
4. **面板停靠变化**：用户拖拽或触发动作 → `Dock` 更新可见性与尺寸 → 布局持久化 → 广播事件让状态栏与侧栏同步。

## 6. 扩展点与配置

### 6.1 配置项

- 布局相关设置：面板默认可见性、标签栏位置、关闭未保存标签的行为、`focus_follows_mouse`。
- 命令面板设置：是否显示键位、排序权重。

### 6.2 扩展点

- `Item` / `ProjectItem` trait：新增视图类型只需实现 trait 并注册构造器。
- `command_palette_hooks`：为特定动作提供自定义候选（例如「最近项目」）。
- 面板通过 `Dock` 的 `Position` 扩展新的停靠位。

## 7. 已知坑

- **项目项不能直接持有 `Workspace` 的强引用**：互相持有会让窗口无法释放，必须用 `WeakEntity`。
- **同一路径可能在多个面板打开**：注册表按路径查找「已打开的项目项」时以工作区为单位，不是全局。
- **关闭流程是异步且可取消**：在未保存确认期间再次触发关闭会叠加请求，需要去重。
- **布局持久化只存标识不存内容**：项目项内容恢复由各自 crate 负责，恢复失败时退化为「打开文件」。
- **命令面板不是菜单**：它只枚举可派发动作，不能替代带状态的上下文菜单。

## 8. 功能文档

- [《面板与标签》](./面板与标签/面板与标签-功能设计说明书.md)：标签组、停靠区与布局恢复。
- [《运行与调试》](./运行与调试/运行与调试-功能设计说明书.md)：顶部运行配置控件、实例标签式运行窗口、配置表单与调试入口。
