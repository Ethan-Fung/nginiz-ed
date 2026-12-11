# 编辑核心与预览渲染

> 隶属：nginiz-ed / 上级：《系统设计总览》

本分系统实现「打开一段文本、在里面编辑、把它画出来」的全部基础能力：文本模型、缓冲与多缓冲、编辑器的交互与渲染、代码片段，以及 Markdown/图片/表格等只读预览。

## 1. 职责与边界

负责：

- 文本的存储与索引：rope 存储、点/偏移/锚点（`Point`、`OffsetUtf16`、`Anchor`）与摘要统计（`sum_tree`）。
- 单文件缓冲 `text::Buffer` 与多文件编辑视图 `multi_buffer::MultiBuffer` 的语义与事务。
- 编辑器的交互模型：选区、光标移动、折叠、括号匹配、行内提示、补全弹层、悬停、代码动作、诊断标记与 Git 显示的渲染。
- 只读预览：Markdown 渲染、Mermaid 图、图片、SVG、表格数据视图。

不负责：

- 文件与项目的读写、语言服务器、Git 状态——无缓冲层的 `project` 与 `language` 提供，本分系统只消费它们的快照。
- 面板布局与标签——`workspace`；编辑器只是它托管的一个项目项。
- 语法高亮的数据来源——`language` 提供语法树与高亮查询，`editor` 负责绘制。

## 2. crate 清单

| crate | 路径 | 代码行数 | 职责 |
|---|---|---|---|
| `text` | `crates/text` | 6719 | 单文件缓冲：事务、锚点、选区、撤销映射、补丁与异步操作队列 |
| `rope` | `crates/rope` | 4164 | 文本存储结构（chunk 化的不可变 rope）与点/偏移换算，含 UTF-16 适配 |
| `sum_tree` | `crates/sum_tree` | 3565 | 并发友好 B 树，按摘要维度做增量聚合，供缓冲与差异统计使用 |
| `multi_buffer` | `crates/multi_buffer` | 18684 | 多缓冲：把多个缓冲的 excerpt 组合成一个可编辑视图，并维护坐标映射 |
| `buffer_diff` | `crates/buffer_diff` | 4391 | 两个文本版本之间的差异计算与命中映射（用于 Git 显示、变更块导航） |
| `streaming_diff` | `crates/streaming_diff` | 1126 | 流式差异：对增量到来的文本做增量 diff |
| `editor` | `crates/editor` | 193079 | 编辑器本体：渲染元素、选区与移动、折叠、补全、悬停、诊断、代码镜头、内联提示 |
| `editor_benchmarks` | `crates/editor_benchmarks` | 183 | 编辑器关键路径的基准入口 |
| `snippet` | `crates/snippet` | 361 | 代码片段模板的解析与按占位符展开 |
| `snippet_provider` | `crates/snippet_provider` | 686 | 片段来源的注册与聚合（内置、扩展提供） |
| `snippets_ui` | `crates/snippets_ui` | 369 | 片段管理界面 |
| `go_to_line` | `crates/go_to_line` | 1456 | 「跳转到行」输入界面的解析与校验 |
| `markdown` | `crates/markdown` | 17214 | Markdown 解析、渲染为 GPUI 元素、代码块高亮与嵌入组件 |
| `html_to_markdown` | `crates/html_to_markdown` | 796 | HTML 到 Markdown 的转换（粘贴/导入场景） |
| `markdown_preview` | `crates/markdown_preview` | 5110 | Markdown 预览页签与滚动同步 |
| `mermaid_render` | `crates/mermaid_render` | 3088 | Mermaid 图渲染组件 |
| `image_viewer` | `crates/image_viewer` | 1530 | 图片预览页签（缩放、平移） |
| `svg_preview` | `crates/svg_preview` | 402 | SVG 预览组件 |
| `tabular_data_preview` | `crates/tabular_data_preview` | 4561 | CSV/TSV 等表格数据的只读视图 |

![图 1：编辑器持有的核心对象](assets/01-核心对象关系.svg)

这张图回答：Editor、MultiBuffer、Buffer、Rope 之间谁持有谁，跨层为什么只能传快照与锚点。

## 3. 对外接口

- **缓冲（`text::Buffer`）**：以事务（transaction）为单位修改，对外暴露 `BufferSnapshot` 快照；`edit` 系列方法接收编辑操作并返回补丁。异步编辑走 `OperationQueue`，保证语言服务器驱动的修改与用户输入不交叉。
- **锚点（`text::Anchor` / `Point` / `OffsetUtf16`）**：锚点在文本变化后自动保持位置语义，是跨异步边界保存光标位置的唯一正确方式；裸下标只能在同一个快照内使用。
- **多缓冲（`multi_buffer::MultiBuffer`）**：`MultiBufferSnapshot` 提供 excerpt 列表、`snapshot.anchor_to_buffer_anchor` 一类的坐标转换；`Excerpt` 描述被引用的缓冲区间。
- **摘要（`sum_tree::SumTree` / `Dimension` / `Cursor`）**：新增统计维度需实现 `Dimension`（`summary`、`add_summary`），从根摘要反查位置用 `Cursor`。
- **编辑器（`editor::Editor`）**：作为 `workspace` 的项目项注册；对外通过动作（`editor::` 命名空间）与只读快照暴露状态，外部不应直接改写内部字段。
- **预览（`markdown_preview::MarkdownPreviewView` 等）**：按文件扩展名注册为项目项，只读。

## 4. 依赖与数据边界

- 上游：`gpui`（渲染与事件）、`language`（语法树、高亮、补全与诊断数据）、`project`（缓冲对应的文件实体）、`settings`（编辑器设置）。
- 持久化：编辑器状态（折叠、滚动、光标）按项目写到本地数据库的编辑器状态表，键包含项目路径与文件路径；本分系统不定义表结构，表由 `project` 侧迁移管理。
- 不允许反向依赖：`text`、`rope`、`sum_tree`、`multi_buffer` 不得依赖 `editor`、`workspace` 或任何 UI crate。

## 5. 关键流程

1. **打开文件到可编辑**：`project` 提供缓冲 → `text::Buffer` 建立快照 → `multi_buffer` 生成 excerpt → `editor` 创建 `Editor` 实体并挂到 `workspace` 的面板 → 渲染首帧。失败停在「文件无法打开」的提示，不创建空编辑器。
2. **一次编辑**：输入事件 → `editor` 计算编辑操作 → `text` 事务提交并生成补丁 → `multi_buffer` 更新摘要 → 关联的 `language`/LSP 收到变更 → 重新渲染脏区域。语言服务器报错不阻止编辑落地。
3. **外部修改（LSP 格式化、协作对端）**：变更进入 `OperationQueue` 排队 → 按序应用 → 冲突时以操作队列顺序为准，被覆盖的光标位置由锚点重新定位。
4. **预览渲染**：打开 Markdown/图片 → 对应预览 crate 解析 → 转成 GPUI 元素 → 内容变化时重新解析（不做增量渲染）。

## 6. 扩展点与配置

### 6.1 配置项

- 编辑器设置集中在 `editor_settings`（软换行、自动缩进、行高、光标样式、滚动边距、折叠策略等），默认值在 Rust 结构体里，用户覆盖在 `settings.json`。
- 片段来源由 `snippet_provider` 聚合，扩展可注册自己的片段。
- 预览行为（是否随光标滚动、是否渲染 Mermaid）由 Markdown 相关设置控制。

### 6.2 扩展点

- `sum_tree::Dimension`：新增可聚合维度。
- `multi_buffer` 的 excerpt 生成策略由调用方决定，编辑器不假设「一屏一个 excerpt」。
- 项目项注册表（`workspace`）决定哪些扩展名用哪个预览视图。

## 7. 已知坑

- **两套坐标不能混用**：`text` 锚点只在单缓冲内有效，`multi_buffer` 需要显式转换；跨层直接减下标会静默错位。
- **不要扫描全文**：换行数、括号、差异都必须走 `sum_tree` 摘要，任何 `lines().collect()` 式实现都会在大文件上退化。
- **`Editor` 是实体，不是快照**：在 `update` 闭包外只能持有 `WeakEntity`，渲染期间不要再次 `update` 同一个编辑器（会 panic）。
- **异步编辑必须排队**：直接调用底层 `text` 事务会绕过 `OperationQueue` 的顺序保证，导致撤销栈错乱。
- **预览不是编辑器**：预览只读且每次全量重渲染，大文件预览的卡顿不能靠「优化编辑路径」解决。

## 8. 功能文档

- [《缓冲区与多缓冲》](./缓冲区与多缓冲/缓冲区与多缓冲-功能设计说明书.md)：文本模型、事务、锚点与多缓冲坐标映射。
- [《Markdown 与 SVG 审阅》](./Markdown与SVG审阅/Markdown与SVG审阅-功能设计说明书.md)：预览文字缩放、图片原位缩放与拖动、SVG 底板、`file://` 本地图片解析。
- [《Markdown 预览栏宽拖动》](./Markdown预览栏宽/Markdown预览栏宽-功能设计说明书.md)：内容两侧渐显竖线、拖动改栏宽、读数与设置写回。
- [《SVG 预览打开》](./SVG预览打开/SVG预览打开-功能设计说明书.md)：打开 SVG 默认进预览、Show Source 返回源码、预览页签的跨会话恢复。
