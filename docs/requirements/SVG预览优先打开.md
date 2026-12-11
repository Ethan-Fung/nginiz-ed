# SVG 预览优先打开（需求结论）

> 任务：`t-svg-open-preview`　结论日期：2026-12-11
> 状态：**PASS（2026-12-11 使用者放行）**

## 1. 问题定义

- 一句话：给 nginiz-ed 增加一个默认开启的全局设置「Open SVG Files in Preview」，让用户从任一路径打开 SVG 文件时直接看到渲染后的预览（Preview SVG），而不是先进入 XML 源码编辑器；同时保留一条明确的「Show Source」通道，需要改源码时不必去设置里临时关开关。
- 提出者：项目发起人（本会话直接提出）。
- 使用者：同一位发起人；日常在 IDE 审阅 DSH 或 PlantUML 产出的 SVG，并亲自验证。
- 现状凑合：每次双击 SVG 进入文本编辑器，再点快速操作栏的眼睛按钮或右键「Open SVG Preview」；频繁切换打断审阅。
- 触发场景：DSH/PlantUML 产出 SVG 后，在项目面板或文件查找器里连续打开多个 SVG 查看效果。

## 2. 做什么

1. 新增全局设置 `svg_preview.open_svg_files_in_preview`（设置界面名称 `Open SVG Files in Preview`），默认值为 `true`；在编辑器设置页与「Open Markdown Files in Preview」相邻/同区展示，可搜索、可切换，仅全局（不提供项目级覆盖）。
2. 设置开启时，所有「以默认方式打开 SVG 文件」的入口（项目面板双击/回车、文件查找器、命令行参数、从系统拖入、多文件一起打开）最终呈现为 SVG 预览标签（标签标题形如 `Preview <文件名>`），且不残留同一文件的文本编辑器标签。
3. 设置关闭时，行为与改动前完全一致：打开 SVG 进入文本编辑器，手动预览动作照旧可用。
4. SVG 预览标签新增「Show Source」（显示源码）入口：执行后关闭预览标签，聚焦已存在的源码编辑器；源码标签不存在时重新创建并聚焦，内容完整可编辑。
5. 从预览返回源码后不得被自动预览逻辑再次替换（防循环）；该抑制只作用于被返回的那一份源码编辑器，不改变后续全新打开的默认行为。
6. 不改变既有手动预览能力：`svg::OpenPreview`、`svg::OpenPreviewToTheSide`、快速操作栏按钮、标签右键菜单、默认快捷键、Alt+点击分栏保持原语义；已打开的标签与会话恢复出的标签不被强制转换。
7. 同步用户文档与中文文案（`docs/src/reference/all-settings.md`、`crates/i18n/locales/zh-CN.json`），并补充自动化回归测试。

## 3. 不做什么

1. 不改 SVG 渲染管线、缩放与平移能力，也不改 `svg_preview.background` 的默认值与视觉效果；本次不把背景色搬进设置界面。
2. 不改 Markdown 自动预览的设置项、默认值与既有行为。
3. 不做项目级/语言级配置覆盖，不做「按目录例外」或「仅某些扩展名例外」。
4. 不改位图（PNG/JPG 等）的 `ProjectItem::try_open` 判定与图片查看器行为。
5. 不新增「记住每个文件上次视图」「打开时询问」「预览与源码并排常驻」等额外策略。
6. 不引入新的渲染能力（导出、缩放、拖动、主题切换），不改预览缓存与刷新策略。
7. 不改协作/远程服务端协议；不处理无文件来源（未落盘）的 SVG 内容。

## 4. 验收标准

判定方式：在 Windows 上构建 debug 版，使用合成样本逐条执行；样本至少包含：有效透明背景 SVG、自带白底 SVG、大写扩展名 `.SVG`、损坏 XML、空文件、多个 SVG；设置项分别通过设置界面与 `settings.json` 两种方式配置；默认视觉设置。

### 4.1 设置（SET）

| # | 输入 / 操作 | 期望结果 |
| --- | --- | --- |
| SET1 | 打开设置界面（`Ctrl+,`），搜索 `Open SVG Files in Preview` | 编辑器设置页出现该开关，位置与「Open Markdown Files in Preview」相邻/同区，默认开启（勾选） |
| SET2 | 关闭该开关，再打开一个新的 SVG | 无需重启，新打开进入文本编辑器；已打开的标签不变 |
| SET3 | 重新打开开关，再打开一个新的 SVG | 之后新打开的 SVG 进入预览；已打开的标签不变 |
| SET4 | 在 `settings.json` 写入 `"svg_preview": {"open_svg_files_in_preview": false}` | 设置界面显示关闭，打开 SVG 进入文本编辑器；移除该键后恢复默认开启 |
| SET5 | 在设置界面搜索 `open_svg_files_in_preview` | 能定位到同一个设置项（JSON 路径与界面项对应） |

### 4.2 自动打开（OPEN）

| # | 输入 / 操作 | 期望结果 |
| --- | --- | --- |
| OPEN1 | 项目面板双击 `a.svg`（有效文件） | 打开一个含 `Preview` 与文件名的预览标签并显示渲染图；同一窗格不存在 `a.svg` 文本标签 |
| OPEN2 | 文件查找器（`Ctrl+P`）选择 `b.svg` 回车 | 同 OPEN1 |
| OPEN3 | 命令行 `zed c.svg`（等价启动参数，新窗口） | 同 OPEN1 |
| OPEN4 | 从资源管理器把 `d.svg` 拖入编辑区 | 同 OPEN1 |
| OPEN5 | 打开 `E.SVG`（大写扩展名） | 同 OPEN1 |
| OPEN6 | 对已在预览中的 `a.svg` 再次双击 | 聚焦既有预览标签，不新增重复标签 |
| OPEN7 | 一次选中多个 SVG 一起打开 | 每个文件各得到一个预览标签，无崩溃、无标签串内容 |
| OPEN8 | 预览标签与文本标签（经 Show Source 产生）并存时重启会话 | 预览仍是预览，文本仍是文本；不因恢复新增或丢失标签 |
| OPEN9 | 打开 `e.svg`（损坏 XML 或空文件） | 标签为预览并显示错误/失败提示，应用不崩溃；Show Source 能打开源码 |
| OPEN10 | 打开 `.png` / `.jpg` / `.md` / `.txt` / `.rs` | 与改动前一致：位图仍进入图片查看器，Markdown 仍按其设置，文本仍进入编辑器 |
| OPEN11 | 设置关闭时打开 SVG | 进入文本编辑器并显示源码；既有的手动预览动作仍可用 |

### 4.3 源码返回（SRC）

| # | 输入 / 操作 | 期望结果 |
| --- | --- | --- |
| SRC1 | 预览标签中执行「Show Source」（标签右键菜单/工具栏/命令面板任一入口） | 预览标签关闭，活动标签变为该文件的源码编辑器并获得焦点 |
| SRC2 | 源码标签此前已被关闭（从预览状态启动 Show Source） | 重新创建源码编辑器标签，内容完整、可编辑、可保存 |
| SRC3 | Show Source 后等待数秒并重复聚焦窗口 | 仍停留在源码编辑器，不被自动预览再次替换（无循环） |
| SRC4 | 源码编辑器中执行 `svg::OpenPreview`（`Ctrl+Shift+V`） | 预览重新出现在原窗格；既有行为不变 |
| SRC5 | 修改源码并保存后再次打开预览 | 预览显示最新内容（沿用既有刷新行为） |
| SRC6 | 设置关闭时在文本编辑器中查找「Show Source」 | 该入口仅属于预览标签，文本编辑器不出现 |

### 4.4 不回归（REG）

| # | 输入 / 操作 | 期望结果 |
| --- | --- | --- |
| REG1 | 对文本编辑器中的 SVG 执行 `svg::OpenPreview`、`svg::OpenPreviewToTheSide`、快速操作栏眼睛按钮、Alt+点击 | 与改动前一致 |
| REG2 | 打开 Markdown 文件 | 自动预览仍只由 `markdown_preview.open_markdown_files_in_preview` 控制（默认关），本次不影响 |
| REG3 | 打开透明背景 SVG，检查底板 | 预览渲染、缩放与 `svg_preview.background` 行为不变 |
| REG4 | 在 Diff 视图/项目搜索多缓冲中查看 SVG | 不被转换成预览标签，行为与改动前一致 |
| REG5 | 全程保持设置关闭并重复 OPEN1 | 行为与改动前完全一致 |

### 4.5 文档与测试（DOC/TEST）

| # | 输入 / 操作 | 期望结果 |
| --- | --- | --- |
| DOC1 | 查看 `docs/src/reference/all-settings.md` | 记录 `svg_preview.open_svg_files_in_preview` 及默认值 `true`；`svg_preview` 小节存在并包含既有 `background` |
| DOC2 | 运行仓库既有的 i18n 校验命令 | 新增界面文案在 `crates/i18n/locales/zh-CN.json` 有中文翻译，校验通过 |
| TEST1 | 运行相关自动化测试 | 覆盖「开启时打开 SVG 生成预览并移除文本标签」与「关闭时不生成预览」 |
| TEST2 | 运行相关自动化测试 | 覆盖「Show Source 后不会被自动预览再次替换」 |
| TEST3 | 运行既有 markdown 自动预览测试与 svg_preview 相关测试 | 全绿，无回归 |

## 5. 现状核对（源码核对）

环境：worktree `dsh-b63c3b11-fc7b`，HEAD `ade65e8e34`（基线 `nginiz-ed-dev` 同 commit）。

| 项目 | 现状 | 证据 |
| --- | --- | --- |
| 默认打开 SVG | 进入文本编辑器；位图的项目项接管显式排除 SVG | `crates/project/src/image_store.rs:266-304` |
| 项目面板 | 仅用 `is_svg` 决定右键菜单是否出现「Open SVG Preview」，不影响默认打开 | `crates/project_panel/src/project_panel.rs:1212`、`:1244-1269` |
| 手动预览入口 | 快速操作栏眼睛按钮；编辑器标签右键；项目面板右键；动作与默认快捷键 | `crates/zed/src/zed/quick_action_bar/preview.rs:24-56`、`crates/editor/src/items.rs:1221-1243`、`crates/zed_actions/src/lib.rs:916-924`、`assets/keymaps/default-windows.json:614-615` |
| Markdown 自动预览先例 | `ItemAdded` 钩子：设置开且非会话恢复时，把新 Markdown 编辑器替换为预览；含抑制集合防循环 | `crates/markdown_preview/src/markdown_preview_view.rs:323-385` |
| Markdown 设置默认值 | 默认 `false` | `crates/markdown_preview/src/markdown_preview_settings.rs:23` |
| 设置界面先例 | 编辑器页全局区域，与「Open Markdown Files in Preview」并列 | `crates/settings_ui/src/page_data.rs:11158-11180` |
| SVG 设置现状 | 仅有 `background`，未进设置界面 | `crates/svg_preview/src/svg_preview_settings.rs:6-38`、`crates/settings_content/src/settings_content.rs:1438-1449` |
| Show Source 先例 | Markdown 用 `CloseAndReturnToEditor` 关闭预览并聚焦/重建源码编辑器，并抑制重加时的自动预览 | `crates/markdown_preview/src/markdown_preview_view.rs:1600-1654`、`:2445-2451`、`assets/keymaps/default-windows.json:1459` |
| SVG 预览能力 | 无 Show Source 等价入口 | `crates/svg_preview/src/svg_preview_view.rs`（全文 379 行） |

## 6. 未决问题

| 谁、何时 | 缺什么 | 不解决的后果 |
| --- | --- | --- |
| 设计阶段 | Show Source 的最终入口组合（标签右键/工具栏/命令面板/键位）与预览项对源码编辑器的持有方式 | 影响 SRC1–SRC3 的具体交互与测试落点 |
| 设计阶段 | 自动预览实现选型：复刻 Markdown 的 `ItemAdded` 钩子，还是扩展 `ProjectItem::try_open`/打开策略 | 影响 OPEN1–OPEN4 的覆盖度与回归风险 |
| 设计阶段 | 损坏 SVG 的错误呈现文案与是否保留回退提示 | 影响 OPEN9 的可判定性 |
| 测试负责人、测试前 | 合成 SVG 样本集与自动化测试落点 | 测试阶段覆盖不足；不阻塞设计 |

## 7. 依据

- 使用者确认（2026-12-11，本会话 `e_stack_ask` 四项问答，均选择推荐项）：
  - 问题定义：选「可以」。
  - 触发范围：选「所有默认打开入口（项目面板双击、文件查找器、命令行、拖入）」；会话恢复不强制转换。
  - 源码可达性：选「在预览中新增『显示源码』切换」。
  - 设置落点：选「与 Open Markdown Files in Preview 同区（编辑器 → 杂项），名称 Open SVG Files in Preview，默认开启，仅全局」。
- 源码核对（2026-12-11，worktree HEAD `ade65e8e34`）：第 5 节所列文件与行号。
- 冲突点：无使用者侧冲突。实现侧存在两条既有先例（Markdown 的 `ItemAdded` 自动预览、位图的 `ProjectItem::try_open`），选型留给设计阶段，不影响需求结论。
- 未核实：命令行与拖入是否最终都走同一打开/建项路径，本次只做代码路径推断，未实测；SVG 预览中 Show Source 的可行实现方式未做原型。

## 8. 九项放行检查

| # | 检查项 | 结果 | 说明 |
| --- | --- | --- | --- |
| 1 | 逻辑自洽 | PASS | 设置项、自动打开、源码返回与不回归四组互相衔接，范围与边界一致 |
| 2 | 可自然复述 | PASS | 「打开 SVG 默认看预览，需要改源码时点 Show Source，不想要就关掉设置」 |
| 3 | 多情景推演 | PASS | 覆盖正常/大小写/多文件/损坏/空值/会话恢复/设置切换/差异与搜索/非 SVG |
| 4 | 验收条件清楚 | PASS | SET1–SET5、OPEN1–OPEN11、SRC1–SRC6、REG1–REG5、DOC1–DOC2、TEST1–TEST3 均为操作到可观察结果 |
| 5 | 真实用户可复述 | PASS | 使用者本人逐项选择了范围、源码通道与设置落点 |
| 6 | 问题定义正确性 | PASS | 现状有源码证据；Show Source 解决默认开启后源码不可达；更简方案（仅设置项）已作为选项被否决 |
| 7 | 元问题已处理 | PASS | 现在做：SVG 审阅频率上升，手动切预览打断流程；不做：每次手点；位置：打开文件默认视图策略，与 Markdown/位图先例同层 |
| 8 | 沉默者与边缘案例 | PASS | 默认行为对所有用户变化，以「默认开启 + Show Source + 可关闭 + 已打开标签不转换」缓解；SVG 编辑者、损坏文件、恢复、非 SVG 均已覆盖 |
| 9 | 提问框架自检 | PASS | 基于源码与既有先例提问，未用泛化的「预览体验」替代本次具体设置项 |

## 9. 放行结论

**PASS。** 需求、范围与验收由使用者于 2026-12-11 四项问答确认，并于同日确认放行（`e_stack_ask` 选「可以」）；九项检查通过。第 6 节未决项均为设计阶段选型，不阻塞进入设计；「尚未实测」的两点在测试阶段核验。
