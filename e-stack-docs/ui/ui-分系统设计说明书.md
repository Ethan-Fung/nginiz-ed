# UI 组件、主题与视觉

> 隶属：nginiz-ed / 上级：《系统设计总览》

本分系统提供「长得像 Zed」的那一层：基础控件与皮肤、主题与语法配色的加载与切换、图标与标题栏、通知与调试面板。

## 1. 职责与边界

负责：

- 基础控件：按钮、输入框、列表、分段控件、进度条等，统一走 `ui` 的样式与 `theme` 的颜色/字体令牌。
- 皮肤与令牌：主题（`Theme`）、UI 颜色（`ThemeColors`）、元素样式（`ThemeStyles`）、语法配色（`syntax_theme`）、图标主题（`icon_theme`）、界面缩放（`scale`）与密度（`ui_density`）。
- 标题栏与应用菜单：自定义窗口标题栏（含协作状态、更新提示、计划标识）。
- 通知与反馈：`notifications` 的提示条、`feedback` 的反馈入口、`activity_indicator` 的后台活动指示。
- 界面本地化：`i18n` 的 locale 解析、`zh-CN` 语言资源、`tr!`/`trc!`/`tr_dyn`/`tr_action` 查找与回退、静态覆盖门禁。
- 调试类面板：`inspector_ui`（元素检查器）、`miniprofiler_ui`（性能探针）、`input_latency_ui`（输入延迟指标）。

不负责：

- 业务面板的布局与内容——各功能分系统（`project_panel`、`terminal_view`、`agent_ui` 等）。
- 主题设置界面——`settings_ui`；本分系统只提供主题数据与选择器。
- 组件的行为语义（例如「保存」按钮做什么）——调用方决定。
- 外部来源文本的翻译（LSP、终端、扩展、AI、操作系统错误原文）——本分系统只提供第一方文案入口。
- 具体译文的术语一致性与抽检——由 `i18n` 资源评审与使用者抽检负责，机制上由资源门禁约束。

## 2. crate 清单

| crate | 路径 | 代码行数 | 职责 |
|---|---|---|---|
| `ui` | `crates/ui` | 31593 | 基础控件集合、样式与 trait（`components`、`styles`、`traits`） |
| `ui_input` | `crates/ui_input` | 314 | 受控文本输入的模式封装（编辑态、提交态、校验） |
| `ui_macros` | `crates/ui_macros` | 242 | 组件与样式相关的过程宏 |
| `ui_prompt` | `crates/ui_prompt` | 215 | 统一提示框（确认/输入）的骨架 |
| `i18n` | `crates/i18n` | 新增 | 界面本地化：locale、`zh-CN` 资源、查找与回退、`tr!` 宏与覆盖门禁 |
| `component` | `crates/component` | 508 | 组合组件与组件布局工具，供各 crate 组合出完整界面 |
| `component_preview` | `crates/component_preview` | 1052 | 组件预览页，用于在应用内查看控件样式 |
| `icons` | `crates/icons` | 354 | 图标资源与图标名映射 |
| `assets` | `crates/assets` | 72 | 内嵌资源（字体、图标等）的加载入口 |
| `file_icons` | `crates/file_icons` | 314 | 按文件名/扩展名映射文件图标 |
| `theme` | `crates/theme` | 5958 | 主题模型：颜色、字体、图标主题、缩放与密度、主题注册表与回退主题 |
| `theme_settings` | `crates/theme_settings` | 2467 | 主题设置项与主题数据的投影 |
| `theme_extension` | `crates/theme_extension` | 104 | 扩展提供主题的接入点 |
| `theme_importer` | `crates/theme_importer` | 1005 | 从其他编辑器/配色方案导入主题 |
| `theme_selector` | `crates/theme_selector` | 1790 | 主题选择器界面（预览与切换） |
| `syntax_theme` | `crates/syntax_theme` | 346 | 语法高亮的配色模型（按捕获名到颜色） |
| `platform_title_bar` | `crates/platform_title_bar` | 1383 | 平台原生标题栏/按钮的适配层（macOS/Windows/Linux） |
| `title_bar` | `crates/title_bar` | 3512 | 自定义标题栏：拖拽区、应用菜单、协作与更新入口 |
| `notifications` | `crates/notifications` | 640 | 通知条模型与渲染 |
| `feedback` | `crates/feedback` | 146 | 反馈入口与提交骨架 |
| `activity_indicator` | `crates/activity_indicator` | 869 | 后台活动指示器（语言服务器、任务等的忙碌状态） |
| `breadcrumbs` | `crates/breadcrumbs` | 128 | 路径面包屑组件 |
| `inspector_ui` | `crates/inspector_ui` | 1259 | 元素检查器：悬停选中元素并显示其属性 |
| `miniprofiler_ui` | `crates/miniprofiler_ui` | 775 | 内置性能探针的可视化 |
| `input_latency_ui` | `crates/input_latency_ui` | 562 | 输入延迟测量与显示 |

![图 1：视觉数据从主题令牌流到控件](assets/01-主题到控件.svg)

这张图回答：颜色与字体从哪里来、控件为什么不能写死颜色、面板该订阅什么。

## 3. 对外接口

- **主题（`theme::Theme`）**：`Theme::global(cx)` 取当前主题；`ThemeColors` 提供 `text`、`border`、`elevated_surface_background` 等语义色，`ThemeStyles` 提供字体、行高、圆角与间距令牌。组件必须使用语义令牌，不写死颜色。
- **主题注册表（`theme::registry::ThemeRegistry`）**：`set_theme` 切换主题并广播 `ThemeChanged`；用户主题从配置目录扫描，内置主题作为回退。
- **图标（`IconName` / `Icon`）**：图标按名称引用，尺寸与颜色由令牌决定。
- **控件（`ui` 的 `Button`、`Label`、`List`、`Indicator` 等）**：通过 `IntoElement` 组合，样式方法链式设置；交互回调走 GPUI 的 `on_click`/`on_action`。
- **通知（`notifications::NotificationId`）**：去重键 + 内容 + 级别；同一 ID 重复通知会更新而非堆叠。
- **本地化（`i18n`）**：`tr!`/`trc!` 翻译静态字面量，`tr_dyn`/`tr_dyn_in`/`tr_action` 翻译运行期 key；统一返回 `SharedString`，缺失回退英文源；`i18n::init` 在启动时锁定语言。详见[《界面中文本地化-功能设计说明书》](./界面中文本地化/界面中文本地化-功能设计说明书.md)。

## 4. 依赖与数据边界

- 上游：`gpui`（元素与事件）、`settings`（读取主题与界面设置）、`paths`（主题目录）。
- 持久化：当前主题名、界面缩放、图标主题写在用户设置里；本分系统不直接写数据库。
- 不允许反向依赖：`ui`、`theme`、`icons` 不得依赖 `workspace`、`editor` 等功能 crate。
- `i18n` 是低层 crate：依赖 `gpui_shared_string`、`serde_json`、`log`，不依赖 `ui`/`workspace`/`gpui`；各 UI crate 按需依赖 `i18n`。`ui` 控件接受 `SharedString`，`tr!` 的结果可直接渲染。

## 5. 关键流程

1. **主题加载**：启动时读取设置中的主题名 → 从内置主题与用户主题目录解析 → 主题名不存在时回退到默认主题并提示 → 广播 `ThemeChanged` → 所有视图重新渲染。
2. **主题切换**：用户在主题选择器中预览 → 确认后写入设置 → 注册表切换并广播 → 选择器关闭。未确认的预览不写设置。
3. **组件渲染**：组件从 `Theme` 读取令牌 → 生成 GPUI 元素 → 交互状态（悬停/按下/禁用）由组件内部状态与 `cx.notify` 驱动。
4. **通知**：调用方给出通知 ID 与内容 → 已存在同 ID 则更新文本与级别 → 超时或用户关闭后移除。
5. **文案查找**：调用点 `tr!`/`trc!`/`tr_dyn` → 查已锁定的 `zh-CN` 资源 → 命中返回中文并替换占位符；未命中回退英文源文案；资源损坏时用空表回退。运行期不重新加载语言。

## 6. 扩展点与配置

### 6.1 配置项

- `theme`：主题名；`icon_theme`：图标主题；`ui_font` 系列：界面字体与字号；界面缩放与密度影响所有控件尺寸。
- `ui_locale`：界面语言，默认 `zh-CN`，首版只提供简体中文；用户级、重启生效；设置只负责读写，启动消费与资源加载见[《界面中文本地化-功能设计说明书》](./界面中文本地化/界面中文本地化-功能设计说明书.md)。
- 主题文件格式与字段由 `theme_settings` 与 `schema` 定义，新增令牌必须同时更新 schema 与默认值。

### 6.2 扩展点

- 扩展可提供主题（`theme_extension`）与图标主题。
- 新控件放 `ui` 并在 `component_preview` 里补预览，避免各面板自行拼样式。

## 7. 已知坑

- **语义令牌优先**：直接写 `rgba(...)` 的组件在切换主题后会视觉错乱；颜色必须来自 `ThemeColors`。
- **字体与缩放是全局的**：修改界面缩放会让已缓存的布局尺寸失效，必须触发全量重排。
- **图标名不是文件名**：`icons` 里的名称与资源文件通过映射表绑定，重命名文件要同步改映射。
- **通知去重按 ID**：用随机 ID 发同一条提示会堆叠出多条。
- **标题栏与平台装饰互斥**：启用自绘标题栏后不要再依赖原生装饰，否则窗口按钮会重复或缺失。
- **不要翻译用户内容**：文件名、路径、代码、外部输出不能传给 `tr_dyn`；只包装第一方固定文案。用户内容只作为普通 `SharedString` 渲染。
- **英文源文案就是 key**：改英文会改变翻译 key，必须同步更新 `crates/i18n/locales/zh-CN.json` 并跑 `cargo xtask i18n check`；否则该条回退英文。
- **日志保持英文**：`tr!` 只用于界面文案，不用于日志、遥测、panic 或错误链；用户可见错误在通知/对话框边界包装中文，外部详情保留原文。

## 8. 功能文档

- [《界面中文本地化》](./界面中文本地化/界面中文本地化-功能设计说明书.md)：中文界面、语言设置、查找回退、迁移批次与覆盖门禁。
