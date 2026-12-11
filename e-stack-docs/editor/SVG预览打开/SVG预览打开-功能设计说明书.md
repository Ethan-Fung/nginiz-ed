# SVG 预览打开-功能设计说明书

> 隶属：编辑核心与预览渲染 / 上级：《编辑核心与预览渲染》
> 状态：已认可（2026-12-11；sha256:4F0A179C27CAE5FEC89191476216116C583D7408E7D8B695DBB3D1A42D5C0D81）

## 一、功能是什么

### 1.1 为谁解决什么

首位使用者日常在 DSH 或 PlantUML 产出 SVG 后，在 nginiz-ed 里逐个打开审阅。现在每次打开 SVG 都先进入 XML 源码编辑器，要再点快速操作栏的眼睛按钮或右键「Open SVG Preview」才看到图片；连续审阅多个 SVG 时反复切换，打断流程。本功能增加一个默认开启的设置「Open SVG Files in Preview」，让默认打开 SVG 时直接进入预览，同时保留一条明确的「Show Source」通道，需要改源码时不必去设置里临时关开关。

### 1.2 成功是什么样

- 从项目面板、文件查找器、命令行或系统拖入打开 SVG 时，直接出现渲染后的预览页签，不再残留同一文件的文本编辑器页签。
- 预览页签提供「Show Source」：执行后关闭预览并回到该文件的源码编辑器；源码编辑器不存在时重新打开。
- 默认开启的设置可以在设置界面与 `settings.json` 两处关闭；关闭后行为与改前完全一致。
- 重启编辑器后，之前打开的预览页签仍以预览形式恢复；已存在的文本页签与会话恢复出的文本页签不被强制转换。

### 1.3 做与不做

做：

1. 新增全局设置 `svg_preview.open_svg_files_in_preview`，默认 `true`，在编辑器设置页与「Open Markdown Files in Preview」同区展示，并写入默认设置与用户文档。
2. 设置开启时，在 SVG 文件以编辑器形式加入窗格时，用同一缓冲的预览页签替换该编辑器页签；非脏编辑器才替换。
3. 设置关闭、会话恢复中、或编辑器在抑制集合中时，不做替换，行为与改前一致。
4. 新增 `svg::ShowSource` 动作、预览页签右键菜单项与默认快捷键，关闭预览并聚焦或重建源码编辑器。
5. 从预览返回源码后，该编辑器实体在释放前不再被自动预览替换，避免循环。
6. `SvgPreviewView` 实现可序列化项，用独立表保存源文件绝对路径，使预览页签可跨会话恢复；关闭页签时清理持久化行。

不做：

1. 不改 SVG 渲染管线、缩放、拖动与 `svg_preview.background` 的默认值与视觉效果，也不把背景色搬进设置界面。
2. 不改 Markdown 自动预览的设置项、默认值与既有行为。
3. 不做项目级/语言级配置覆盖，不做按目录例外。
4. 不改位图（PNG/JPG 等）的 `ProjectItem::try_open` 判定与图片查看器行为。
5. 不新增「记住每个文件上次视图」「打开时询问」「预览与源码并排常驻」等策略。
6. 不改协作/远程服务端协议，不处理无文件来源（未落盘）的 SVG 内容。

### 1.4 关键决策与取舍

| 决策 | 结论 | 理由与放弃的替代 |
|---|---|---|
| 自动打开的接入点 | 复刻 Markdown 的 `ItemAdded` 钩子：编辑器加入窗格后再用预览替换 | 所有默认打开入口最终都会添加编辑器项，一处钩子覆盖项目面板、查找器、命令行与拖入；放弃接管 `ProjectItem::try_open`：SVG 仍可编辑，接管会把「打开文件」与「预览」绑定过深，还要改项目项查找顺序与位图判定 |
| 预览项的状态 | 预览只持有 `Entity<Buffer>`，不持有编辑器实体 | 返回源码时按缓冲查找既有编辑器或新建；恢复场景根本没有编辑器。放弃复制 Markdown 的编辑器持有模型：编辑器与预览生命周期不一致，双份状态难对齐 |
| 返回源码的入口 | 新增 `svg::ShowSource`，配页签右键菜单、命令面板与快捷键 | 与 Markdown 的「关闭并返回编辑器」对齐；放弃在预览内容区加常驻工具栏：SVG 预览当前没有工具栏，新增会扩大 UI 面与焦点处理 |
| 跨会话恢复 | `SvgPreviewView` 实现 `SerializableItem`，独立 `svg_previews` 表保存源文件路径 | 与 `MarkdownPreviewView`、`ImageView` 同构；放弃不恢复：默认开启后重启会丢失已打开的 SVG 页签，比改前更差 |
| 防循环 | 按编辑器实体 ID 维护抑制集合，实体释放时清理 | 与 Markdown 同机制，能覆盖多次「返回源码」；放弃一次性布尔标志：无法表达「这一个编辑器」 |
| 设置落点 | 键 `svg_preview.open_svg_files_in_preview`，编辑器设置页全局区，默认 `true` | 需求明确要求默认开启并放在设置界面；与 Markdown 设置同区便于查找；仅全局避免项目级配置分裂 |

### 1.5 七项方案摘要

| 项 | 结论 | 详见 |
|---|---|---|
| 目标 | 打开 SVG 默认进预览，可一键回到源码，设置可关且默认开 | 1.1、1.2 |
| 范围 | 改：`svg_preview`、`settings_content`、`settings_ui`、`i18n`、默认设置、默认键位、用户文档；不改：渲染、背景设置、Markdown 行为、位图接管 | 1.3 |
| 做法 | `ItemAdded` 钩子替换编辑器 + `ShowSource` 反向切换 + 抑制集合 + 独立持久化表 | 一、四、五、六、十 |
| 影响面 | `SvgPreviewView` 新状态与动作、`SvgPreviewSettings`、设置页项、`svg_previews` 表、`SvgPreviewView` 序列化、三平台键位 | 二、三、十一 |
| 风险 | 默认行为变化、恢复路径失效、抑制失效导致循环、临时预览标签语义、远程工作区路径 | 十五 |
| 验证方式 | `cargo test -p svg_preview`、GPUI 级场景测试、`cargo check -p zed`、clippy、i18n 校验、合成样本实机验收 | 十四 |
| 事实与未验证项 | 代码事实按文件与成员列出；命令行/拖入是否同路径、恢复端到端与远程路径待实测 | 十二 |

### 1.6 四层适用性

| 层 | 判定 | 理由 |
|---|---|---|
| 第 1 层 骨架 | 必做 | 跨 `svg_preview`、`settings_content`、`settings_ui`、`i18n`、持久化与键位多个模块，新增「打开 → 自动预览 → 返回源码」业务通路 |
| 第 2 层 接口与变化 | 必做 | 新增用户设置键、`svg::ShowSource` 动作与默认键位、`SerializableItem` 契约与数据库表；需要兼容旧设置文件与既有手动预览入口 |
| 第 3 层 失效与不确定性 | 必做 | 默认行为对所有用户生效；恢复丢失、抑制失效、脏编辑器与恢复中的竞态都会直接影响可用性 |
| 第 4 层 可观测与演化 | 必做 | 新增一张需回滚的本地表与迁移；保留最小可观测量：序列化失败记 `warn`、恢复失败记 `warn`，回退路径可执行 |

## 二、接口契约

本功能无对外 HTTP / RPC / CLI 接口，是桌面端内部功能；有用户可见的设置、动作与 crate 内部契约。

### 2.1 用户可见契约

- 设置：`svg_preview.open_svg_files_in_preview`（布尔，默认 `true`），仅全局生效；写入用户 `settings.json` 或通过设置界面切换。
- 动作：`svg::ShowSource`，在 SVG 预览页签上执行时关闭预览并返回源码；命令面板标签「Svg: Show Source」，页签右键菜单项「Show Source」。
- 快捷键：在 SVG 预览焦点上下文中为 `ctrl-shift-v`（Windows/Linux）、`cmd-shift-v`（macOS），与 Markdown 预览的「关闭并返回编辑器」保持一致。
- 设置界面：编辑器页的全局设置区，标题「Open SVG Files in Preview」。

### 2.2 内部契约

- `SvgPreviewView::register`：除既有 `OpenPreview`、`OpenPreviewToTheSide`、`OpenFollowingPreview` 外，注册 `ShowSource` 动作与 `ItemAdded` 订阅；注册抑制集合的全局默认值。
- `SvgPreviewView::new`：构造函数改为接受 `&mut App`，使其可在恢复路径中直接创建；预览项仍只持有缓冲与刷新任务。
- `SvgPreviewView::activate_or_add_preview`：返回被激活或新建的预览实体，供替换逻辑标记临时预览标签。
- `SvgPreviewView: SerializableItem`：`serialized_item_kind` 返回 `SvgPreviewView`；`serialize` 保存源文件绝对路径；`deserialize` 按路径打开缓冲并创建预览；`cleanup` 清理未存活页签的行。
- `SvgPreviewSettings.open_svg_files_in_preview`：布尔字段；缺失时取 `true`，非法类型由设置框架的 fallible options 处理并回退默认。
- `SvgPreviewDb`：`svg_previews(workspace_id, item_id, abs_path)`，主键 `(workspace_id, item_id)`，外键指向工作区表并级联删除。
- 默认设置文件：`assets/settings/default.json` 的 `svg_preview` 小节增加 `open_svg_files_in_preview: true`，与设置结构体的文档注释一致；设置界面项在 `page_data.rs` 的编辑器页全局区。

### 2.3 非显然约束

| 约束 | 结论 |
|---|---|
| 钩子触发时机 | `ItemAdded` 在项已加入窗格后发出，因此替换动作必须使用该窗格，不能假设活动窗格 |
| 会话恢复 | `workspace.is_restoring()` 为真时不做任何自动替换；恢复出的预览项不触发替换 |
| 抑制范围 | 抑制以编辑器实体 ID 为键，只影响该实体；实体释放时清理，避免 ID 复用误伤 |
| 脏编辑器 | 编辑器 `is_dirty` 为真时不删除编辑器；预览与编辑器可并存，行为与手动预览一致 |
| 临时预览标签 | 被替换的编辑器若是临时预览标签，预览继承临时标记；否则按普通页签加入 |
| 持久化失败 | 写表失败只记 `warn`，不影响预览显示；恢复失败跳过该页签，不阻塞工作区恢复 |
| 无数据库标识 | 工作区没有数据库标识或文件不可定位时跳过持久化，预览仍可用，只是不跨会话恢复 |
| 关闭顺序 | `Show Source` 先加入或激活源码编辑器，再关闭预览，避免窗格短暂为空 |

## 三、数据模型

本功能读写一张表：SVG 预览页签表（`svg_previews`）。

| 字段（语义） | 标识符 | 说明 |
|---|---|---|
| 工作区 | `workspace_id` | 关联工作区表（`workspaces`），工作区删除时级联删除 |
| 页签 | `item_id` | 页签实体 ID，与 `workspace_id` 组成主键 |
| 源文件绝对路径 | `abs_path` | 二进制路径；恢复时据此查找或创建工作树 |

关系结论：本功能只读写单表，不涉及数据库表关系，因此不配 ER 图；外键只用于工作区删除时级联清理。

生命周期：

- 页签关闭（用户关闭或 `Show Source`）后，工作区清理未存活页签时删除对应行。
- 工作区删除时随外键级联删除。
- 行只在页签序列化时写入或覆盖；写入在后台线程完成，失败记日志。

## 四、业务规则

1. 当 `open_svg_files_in_preview` 为 `true`、工作区不在恢复中、新加入窗格的项是 SVG 文件的编辑器且编辑器不脏，则在同一窗格用预览替换该编辑器页签。
2. 当设置关闭、工作区在恢复中、或编辑器在抑制集合中，则不替换，保留文本编辑器页签。
3. 当被替换的编辑器是当前临时预览标签，则预览继承临时标记；否则按普通页签加入。
4. 当用户在预览页签执行 `Show Source`，则优先激活同一缓冲的既有编辑器；不存在时以该缓冲新建编辑器并加入预览所在窗格。
5. 当 `Show Source` 需要新建编辑器时，先把编辑器实体加入抑制集合，实体释放后移除；抑制期间该编辑器不触发自动预览。
6. 当源码编辑器已存在但不在当前窗格，`Show Source` 聚焦该编辑器所在窗格并激活页签，然后关闭预览。
7. 当预览页签被关闭，对应持久化行在清理未存活页签时删除；`Show Source` 关闭预览同样触发清理。
8. 当工作区没有数据库标识、或缓冲没有文件（无法定位路径），跳过持久化，预览功能不受影响。
9. 当设置值缺失或非法，按默认值 `true` 处理；设置切换立即对之后新打开的 SVG 生效，不转换已打开的页签。

## 五、状态机与迁移

本功能没有持久化业务状态机；下表是会话内「一个 SVG 文件在窗格中的可见形态」，用于约束替换与返回源码的守卫。

| 当前 | 事件 | 守卫 | 目标 | 不满足守卫时 |
|---|---|---|---|---|
| 无页签 | 打开 SVG | 设置开、非恢复、非抑制 | 预览可见 | 停在源码编辑器可见 |
| 无页签 | 打开 SVG | 设置关、恢复中、或抑制中 | 源码编辑器可见 | — |
| 源码编辑器可见 | 打开 SVG（已存在页签） | 命中既有页签 | 源码编辑器可见（聚焦） | — |
| 源码编辑器可见 | `svg::OpenPreview` | 文件为 SVG | 预览可见（源码页签保留） | 无动作 |
| 预览可见 | `svg::ShowSource` | 缓冲与窗格可定位 | 源码编辑器可见 | 无动作 |
| 预览可见 | 关闭页签 | 无 | 无页签 | — |
| 源码编辑器可见 | 关闭页签 | 无 | 无页签 | — |
| 源码编辑器可见 | 自动预览钩子 | 该编辑器在抑制集合中 | 源码编辑器可见（不转换） | — |

非法迁移的处理：抑制集合中的编辑器不会被自动预览替换；恢复过程中不产生任何替换；关闭预览后不再有「预览可见」状态可迁移。

![图 1：打开 SVG 与返回源码的页签状态迁移](assets/02-打开与源码返回状态迁移.svg)

这张图回答：一个 SVG 文件在「无页签 / 源码编辑器 / 预览」之间由哪些事件与守卫驱动，以及抑制集合在哪条边上生效。

## 六、主流程与失败路径

自动打开：

1. 用户从任一默认入口打开 SVG，项目层打开缓冲，编辑器项加入窗格。
2. 工作区发出 `ItemAdded`，`SvgPreviewView` 的订阅收到事件。
3. 依次检查：抑制集合、设置开关、是否恢复中、项是否为编辑器、缓冲是否 SVG、编辑器是否脏。
4. 取该项所在窗格与焦点状态，创建或激活同缓冲的预览项。
5. 若编辑器不脏：临时预览标签走替换标记，否则从窗格移除编辑器项；若脏则保留编辑器。

返回源码：

1. 用户执行 `Show Source`，从动作目标解析出预览项；解析不到则无动作。
2. 读取预览持有的缓冲；在全部窗格中查找同缓冲的编辑器。
3. 找到则激活该编辑器并聚焦；找不到则在预览所在窗格新建编辑器，加入抑制集合并聚焦。
4. 关闭预览页签；清理任务删除持久化行。

持久化与恢复：

1. 页签关闭时工作区对页签调用序列化（关闭时无 `should_serialize` 过滤）。
2. `SvgPreviewView::serialize` 取源文件绝对路径写入 `svg_previews`。
3. 启动恢复时按行读取路径，查找或创建工作树、打开缓冲、创建预览项。
4. 清理任务删除没有存活页签的行。

失败路径：

- 缓冲无法打开：沿用既有工作区错误通知，不创建预览项。
- 路径无法定位（文件已删除或工作树不存在）：跳过该页签，记 `warn`，其余页签继续恢复。
- 写表失败：记 `warn`，预览照常显示，仅失去跨会话恢复。
- `Show Source` 时缓冲为空或窗格已不存在：动作不做任何事，不崩溃。
- 设置非法：回退默认 `true`，记设置框架的诊断日志。
- 预览渲染失败：沿用既有错误/失败占位，不影响 `Show Source`。

## 七、外部依赖

- 无网络、无外部服务、无远程过程调用。
- 内部依赖：GPUI 的实体与事件、`project` 的缓冲与工作树、`editor` 的编辑器构造、`db`/SQLite 的本地持久化、`settings` 的设置加载、`i18n` 的界面文案。
- 数据库不可用或写失败：预览照常工作，仅不恢复；不阻塞工作区启动。
- GPUI 运行时是唯一运行环境，没有服务端组件。

## 八、配置与开关

| 配置 | 默认 | 作用 | 改动后果 |
|---|---|---|---|
| `svg_preview.open_svg_files_in_preview` | `true` | 打开 SVG 时是否自动用预览替换编辑器页签 | 关闭后回到文本编辑器优先；只影响之后打开的 SVG，不转换已打开页签 |
| `svg_preview.background` | `#ffffff` | 既有：透明 SVG 的底板颜色 | 本功能不改变该值、渲染与设置界面呈现 |
| `preview_tabs.enabled` | 既有默认 | 决定新页签是否为临时预览标签 | 开启时，被替换的编辑器若是临时标签，预览继承临时标记 |

- 设置热加载：用户设置变化后，设置存储刷新窗口，`SvgPreviewSettings` 重新读取；无需重启。
- 仅全局：没有项目级或语言级覆盖；`settings.json` 的旧文件不需要迁移。
- 非法值：由 `SettingsContent` 的 fallible options 处理并回退默认，不阻塞其他设置加载。

## 九、边界与异常

- 空文件：预览显示失败/错误占位，不崩溃；`Show Source` 仍可打开空源码。
- 损坏 XML：预览显示解析错误，`Show Source` 可用于修复源码。
- 大写扩展名：按扩展名忽略大小写识别，行为与 `.svg` 一致。
- 一次打开多个 SVG：每个文件独立走替换流程，各自得到预览页签，无共享状态。
- 已存在文本页签：再次打开只聚焦既有页签，不触发新的 `ItemAdded`，因此不转换。
- 脏编辑器：保留编辑器并另开预览（与手动预览一致），不丢失未保存修改。
- 会话恢复：恢复出的文本页签与预览页签都保持原形态；恢复中不触发替换。
- 临时预览标签：替换时继承临时标记，避免把临时标签变成常驻页签。
- 多窗格：替换发生在项加入的那个窗格；`Show Source` 关闭预览前激活源码编辑器所在窗格。
- 远程工作区：路径来自工作树，恢复走 `find_or_create_worktree`；远程场景未实测，验收只覆盖本地工作区。
- 权限受限/只读项目：预览与 `Show Source` 只读缓冲，不写文件；写表是本地数据库，不受项目只读影响。

## 十、关键算法

### 10.1 SVG 判定

复用现有 `SvgPreviewView::is_svg_path`：取路径扩展名并忽略大小写与 `svg` 比较。自动预览针对编辑器缓冲的单文件判定：取编辑器缓冲的 `MultiBuffer` 单例，再取文件路径，命中即视为 SVG；多缓冲（差异视图、搜索多缓冲等）没有单例，不命中，因此不会被转换。

### 10.2 自动替换

```text
on ItemAdded(item):
  if suppressed.contains(item.id): return
  if !settings.open_svg_files_in_preview: return
  if workspace.is_restoring(): return
  editor = item.downcast<Editor>() or return
  buffer = editor.buffer()
  if !is_svg_file(buffer): return
  pane = workspace.pane_for_item_id(item.id) or return
  activate = pane is active pane and item is its active item
  focus = editor.focus_handle.contains_focused(window)
  preview = activate_or_add_preview(buffer, pane, activate, focus)
  if !item.is_dirty():
      if pane.is_active_preview_item(item.id):
          pane.replace_preview_item_id(preview.id)
      else:
          pane.remove_item(item.id, activate_pane=false, close_pane_if_empty=false)
```

`activate_or_add_preview` 先按缓冲查找既有预览项，存在则激活，否则新建预览项后加入窗格。

### 10.3 返回源码

```text
on ShowSource:
  preview = item_for_action().act_as<SvgPreviewView>() or return
  buffer = preview.buffer or return
  pane = workspace.pane_for_item_id(preview.id) or return
  editor = workspace.items_of_type<Editor>()
              .find(buffer singleton id == buffer.id)
  if editor is None:
      editor = new Editor::for_buffer(buffer, project)
      suppressed.insert(editor.id); on release: suppressed.remove(editor.id)
      workspace.add_item(pane, editor, activate=true, focus=true)
  else:
      workspace.activate_item(editor, activate_pane=true, focus=true)
  pane.close_item_by_id(preview.id, SaveIntent::Skip)
```

`close_item_by_id` 在 `window.defer` 中执行，避免在动作分发期间直接改动窗格结构。抑制集合必须先插入再添加编辑器，否则 `ItemAdded` 会先把编辑器替换回预览。

### 10.4 抑制集合生命周期

- 集合是 `App` 全局的 `HashSet<EntityId>`，在 `SvgPreviewView::register` 中初始化默认值。
- 插入时机：`Show Source` 需要新建或重新加入编辑器之前。
- 移除时机：通过 `App::observe_release` 在该编辑器实体释放时移除。
- 抑制只挡自动预览，不影响用户手动执行 `svg::OpenPreview`。

## 十一、前端结构

| 组件 | 职责 |
|---|---|
| `SvgPreviewView` | 预览页签；持有缓冲与渲染任务；接收 `ShowSource`；提供页签右键菜单项；实现序列化 |
| `SuppressedSvgAutoPreviews` | 按编辑器实体 ID 抑制自动预览的全局集合 |
| `SvgPreviewDb` | `svg_previews` 表的读写与迁移 |
| `SvgPreviewSettings` | 读取 `open_svg_files_in_preview`，默认 `true` |
| `Editor` | 源码编辑器；`Show Source` 复用或新建 |
| `SettingsPageItem`（`page_data.rs`） | 设置界面的开关项，与 Markdown 自动预览项相邻 |
| `i18n` 资源 | 设置标题/描述、`Show Source` 菜单项与动作标签的中文翻译 |
| 默认键位 | SVG 预览焦点上下文中的 `Show Source` 快捷键 |

![图 2：自动打开与持久化的组件归属](assets/01-组件与状态归属.svg)

这张图回答：自动替换、返回源码、抑制集合与持久化分别由哪个组件持有，哪些状态只在会话内。

交互反馈：

- 页签标题沿用「Preview <文件名>」，与既有 SVG 预览和 Markdown 预览一致。
- 页签右键菜单出现「Show Source」；命令面板可搜索到「Svg: Show Source」。
- 设置界面开关默认勾选；关闭后下一次打开 SVG 即进编辑器。
- 持久化或恢复失败不弹阻塞性错误，只记日志；预览与源码编辑不受影响。

## 十二、事实与未验证项

### 12.1 事实

- `svg_preview_view.rs`：`SvgPreviewView` 目前只持有缓冲与刷新任务，没有 `SerializableItem`、没有 `ShowSource`；渲染根设置 `SvgPreview` 键上下文；`is_svg_path` 忽略大小写；`open_preview_in_pane` / `open_preview_to_the_side_of_pane` 为既有手动入口。
- `markdown_preview_view.rs`：自动预览通过订阅 `WorkspaceEvent::ItemAdded` 实现，含 `is_restoring` 守卫、`SuppressedAutoPreviews` 集合、`replace_preview_item_id` 与 `remove_item` 分支；`CloseAndReturnToEditor` 负责关闭预览并聚焦/重建源码编辑器；`SerializableItem` 用独立表保存源路径。
- `markdown_preview.rs`：`init` 中调用 `workspace::register_serializable_item::<MarkdownPreviewView>` 并订阅新工作区。
- `image_store.rs`：`ImageItem::try_open` 接管位图且显式排除 SVG；因此 SVG 默认以编辑器打开，这是本功能存在的前提。
- `workspace.rs`：`Pane` 添加项后发出 `Event::ItemAdded`；`is_restoring`、`activate_item`、`database_id`、序列化项注册与关闭时序列化路径均可用。
- `pane.rs`：提供 `is_active_preview_item`、`replace_preview_item_id`、`remove_item`、`close_item_by_id`；临时预览标签语义由 `preview_tabs` 控制。
- `settings_content.rs`：`SvgPreviewSettingsContent` 目前只有 `background`；设置项通过 `RegisterSetting` 与 `with_fallible_options` 注册。
- `page_data.rs`：编辑器页全局设置区已有「Open Markdown Files in Preview」项，可直接相邻新增；设置页文案通过 `tr_dyn_in("settings", ...)` 走 `settings` 命名空间。
- `default-windows.json` / `default-linux.json` / `default-macos.json`：SVG 编辑器上下文已有 `svg::OpenPreview` 与 `svg::OpenPreviewToTheSide` 键位；Markdown 预览上下文有 `markdown::CloseAndReturnToEditor` 的先例。
- `all-settings.md`：当前没有 `svg_preview` 小节，需要新增。
- 2026-12-11 对当前 worktree 的 `e-stack-docs/` 跑 `e_stack_check kind=docs action=check options={mode:"auto"}` 为 0（C1–C12 全通过），作为改动前基线。

### 12.2 未验证项

| 未验证 | 缺什么才能核实 | 影响 |
|---|---|---|
| 命令行与系统拖入是否都触发 `ItemAdded` 并走同一打开路径 | 实现后用命令行与拖入实测；代码只做了路径推断 | 决定 OPEN3、OPEN4 是否成立 |
| 会话恢复端到端（写表 → 重启 → 预览恢复） | 实现后跑恢复测试与一次真实重启 | 决定 OPEN8 与 `SerializableItem` 设计是否足够 |
| 远程工作区的路径恢复 | 在远程/协作工作区实测 | 本轮验收只覆盖本地，远程不做承诺 |
| 临时预览标签继承在真实窗口的表现 | 开启 `preview_tabs` 后实测 | 决定第 3 条规则的体验 |
| 设置热加载是否即时刷新开关 | 修改设置文件后观察界面与下一次打开行为 | 决定 SET2 是否需要重启说明 |
| 关闭页签后清理任务删除行的时序 | 实现后跑序列化/清理测试 | 决定恢复时是否出现幽灵页签 |

## 十三、破坏面与兼容

| 变化 | 谁会被影响 | 影响 | 兼容/迁移 |
|---|---|---|---|
| 默认行为改为预览优先 | 所有升级后的用户 | 打开 SVG 不再直接见源码 | 设置 `svg_preview.open_svg_files_in_preview: false` 恢复旧行为；界面开关同效；已打开页签不受影响 |
| 新增设置键 | 使用 `settings.json` 的用户 | schema 多一个可选布尔键 | 缺失即默认 `true`；旧文件无需迁移；非法值回退默认 |
| 新增 `svg::ShowSource` 动作与默认键位 | 键位与命令面板用户 | 多一个动作；可能与用户自定义键位冲突 | 只在 `SvgPreview` 上下文绑定；用户键位文件优先；不覆盖既有绑定 |
| `SvgPreviewView` 变为可序列化项 | 已有工作区会话的用户 | 以前重启会消失的预览页签现在会恢复 | 新增独立表，不改旧表；旧版本打开新库时忽略多余表 |
| 新增 `svg_previews` 表与迁移 | 本地数据库 | 升级时多一次建表迁移 | sqlez 迁移幂等；回滚只需删除表，不影响其他数据 |
| 新增 `db`、`anyhow` 依赖 | 构建图 | `svg_preview` 依赖增加，可能影响编译时间 | 无环；依赖已广泛使用 |
| 新增用户文档小节 | 文档站读者 | 多一节 SVG 预览设置说明 | 只增不改既有小节 |

回退：

- 行为回退：把设置改为 `false` 即可，无需发版；这是首选回退路径。
- 代码回退：移除钩子与 `ShowSource` 即恢复改前行为；`SerializableItem` 与表可保留（无害）或随迁移删除。
- 数据回退：删除 `svg_previews` 表只丢失预览页签的恢复能力，不影响源文件与编辑器历史。

## 十四、验证方式

### 14.1 命令

```sh
cargo test -p svg_preview
cargo test -p markdown_preview
cargo check -p zed
cargo xtask i18n check --only crates/settings_ui/src/page_data.rs crates/svg_preview/src
./script/clippy.ps1
```

- 构建与测试命令以 `.agents/project.md` 为准；全量构建耗时长，先用 `cargo check -p zed` 收敛。
- Lint 使用仓库约定的 `./script/clippy.ps1`，不直接调用 `cargo clippy`。
- 文档门禁：`e_stack_check kind=docs action=check options={mode:"auto"}` 退 0；图源与成品成对且被正文引用。

### 14.2 自动化测试

- `svg_path_detection_ignores_case`：`.svg`、`.SVG`、非 SVG 扩展名的判定。
- `auto_preview_replaces_editor_when_enabled`：设置开，打开 SVG，断言活动项为 `SvgPreviewView` 且编辑器不在任何窗格中。
- `auto_preview_disabled_keeps_editor`：设置关，打开 SVG，断言仍是编辑器。
- `show_source_reopens_editor_without_loop`：在预览中派发 `ShowSource`，断言预览关闭、编辑器存在；等待后断言没有被再次转成预览。
- `preview_serializes_source_path`：打开预览后等待序列化，断言 `svg_previews` 行存在且路径正确。
- 既有 `markdown_preview` 自动预览测试全绿，证明没有改变 Markdown 行为。

### 14.3 实机验收

按需求结论的验收表逐条执行：SET1–SET5、OPEN1–OPEN11、SRC1–SRC6、REG1–REG5、DOC1–DOC2、TEST1–TEST3。样本至少包含：有效透明背景 SVG、自带白底 SVG、大写扩展名、损坏 XML、空文件与多个 SVG；设置分别通过界面与 `settings.json` 配置。

### 14.4 文档与本地化

- `docs/src/reference/all-settings.md` 新增 SVG Preview 小节，记录 `open_svg_files_in_preview` 默认 `true`。
- 新增的标题、描述、菜单项与动作标签在 `crates/i18n/locales/zh-CN.json` 的对应命名空间补中文；i18n 校验通过。

## 十五、风险与回退

| 风险 | 触发条件 | 影响 | 应对 |
|---|---|---|---|
| 默认行为引发不满 | 用户只想编辑 SVG 源码 | 每次打开都要多一步返回源码 | 设置可关；`Show Source` 常驻页签菜单与命令面板；文档写清默认值 |
| `ItemAdded` 钩子在恢复期间误触发 | 工作区恢复 | 恢复出的文本页签被替换，页签形态与上次不一致 | `is_restoring` 守卫；恢复测试与重启实测 |
| 抑制集合失效导致循环 | `Show Source` 后编辑器重新加入 | 预览与编辑器互相替换，页签闪烁或无法停留 | 先插入抑制再添加编辑器；实体释放时清理；场景测试覆盖 |
| 恢复路径失效 | 文件被移动/删除、工作树变化 | 预览页签恢复失败或丢失 | 失败跳过并记 `warn`；不阻塞其他页签；回退只需清理表 |
| 临时预览标签语义变化 | 开启 `preview_tabs` | 预览可能替换掉用户的临时标签或被替换 | 沿用 `is_active_preview_item` / `replace_preview_item_id` 既有语义；实测 |
| 关闭页签的清理时序 | 快速关闭/重开 | 出现幽灵行或恢复出已关闭页签 | 用工作区清理钩子；序列化/清理测试；必要时在关闭时同步删行 |
| 远程工作区路径差异 | 远程/协作项目 | 恢复路径不存在 | 本轮只验收本地；远程失败只影响恢复，记日志 |
| 多窗格焦点跳转 | 从分栏预览返回源码 | 焦点落在错误窗格 | 先激活编辑器所在窗格再关闭预览；实机覆盖分栏场景 |

回退条件与动作：

- 若自动替换在恢复或多窗格场景出现不可控的页签丢失，先把默认值改为 `false` 并保留手动预览，再回需求确认是否调整接入点。
- 若 `Show Source` 造成循环或焦点错乱，先下线该动作与键位，保留设置与自动打开，再单独修返回路径。
- 若持久化引入恢复不稳定，先移除 `SerializableItem` 注册（预览变为不恢复），保留其余行为；不影响源文件与编辑器数据。
