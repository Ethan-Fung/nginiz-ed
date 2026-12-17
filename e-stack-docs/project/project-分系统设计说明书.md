# 项目模型、文件系统与检索

> 隶属：nginiz-ed / 上级：《系统设计总览》

本分系统回答「项目里有什么、它们在哪、怎么找到它们」：项目与工作树、文件系统抽象、Git 状态、全文搜索与文件名搜索、项目面板与最近项目。

## 1. 职责与边界

负责：

- 项目模型：一个 `Project` 聚合多个 `Worktree`，统一提供路径到实体的解析（`ProjectPath`、`Entry`）。
- 文件系统：本地与远程文件系统统一到 `fs::Fs` 抽象，目录监听（watcher）把变更推给工作树。
- Git：读取仓库状态、差异、提交历史，向编辑器暴露可渲染的 diff 数据。
- 检索：全文搜索（`search`）、文件名模糊匹配（`file_finder` + `fuzzy`）、符号搜索的数据来源。
- 项目级 UI：项目面板（文件树）、Git 面板、搜索面板、最近项目与工作树信任。

不负责：

- 缓冲与光标——`editor`；语言服务器——`language`；面板停靠与标签——`workspace`。
- Git 托管平台的具体 API 语义——`git_hosting_providers` 只做 URL/PR 解析与链接构造。
- 设置项定义——`settings`；本分系统只读设置并注册投影。

## 2. crate 清单

| crate | 路径 | 代码行数 | 职责 |
|---|---|---|---|
| `project` | `crates/project` | 88366 | 项目聚合器：工作树、缓冲、语言、Git、搜索、任务与代理存储的统一入口 |
| `project_benchmarks` | `crates/project_benchmarks` | 238 | 项目加载与搜索的基准入口 |
| `worktree` | `crates/worktree` | 8805 | 单个工作树：条目树、快照、可见性、忽略规则与文件扫描 |
| `worktree_benchmarks` | `crates/worktree_benchmarks` | 53 | 工作树扫描基准 |
| `fs` | `crates/fs` | 9006 | 文件系统抽象：本地实现、远程实现、路径规范化与写保护 |
| `fs_benchmarks` | `crates/fs_benchmarks` | 35 | 文件系统操作基准 |
| `path` | `crates/path` | 2888 | 单个路径的解析与规范表示（含相对/绝对、UNC 与 `~` 展开） |
| `paths` | `crates/paths` | 604 | 应用目录约定：配置、数据、日志、缓存到平台路径的映射 |
| `search` | `crates/search` | 17826 | 全文搜索：缓冲内搜索、项目搜索、搜索栏与结果状态 |
| `file_finder` | `crates/file_finder` | 9468 | 文件名搜索选择器与历史记录 |
| `fuzzy` | `crates/fuzzy` | 1215 | 模糊匹配算法（字符匹配、评分与高亮区间） |
| `fuzzy_nucleo` | `crates/fuzzy_nucleo` | 1451 | 基于 nucleo 的模糊匹配实现，供大候选集使用 |
| `file_content` | `crates/file_content` | 1073 | 文件内容读取的抽象（可替换来源，如本地/远程/内存） |
| `encoding_selector` | `crates/encoding_selector` | 476 | 文件编码选择与转换界面 |
| `line_ending_selector` | `crates/line_ending_selector` | 277 | 行尾符（LF/CRLF）选择与转换 |
| `git` | `crates/git` | 10050 | Git 状态读取：仓库发现、索引/工作区差异、提交历史、暂存操作 |
| `git_ui` | `crates/git_ui` | 52388 | Git 面板与提交界面、差异视图、冲突解决入口 |
| `git_ui_core` | `crates/git_ui_core` | 9533 | Git UI 共用组件与状态（徽标、差异渲染片段） |
| `git_hosting_providers` | `crates/git_hosting_providers` | 5182 | GitHub/GitLab 等的远程 URL 解析与永久链接构造 |
| `github_releases` | `crates/github_releases` | 831 | 发布版本查询（用于更新与变更日志链接） |
| `project_bookmarks` | `crates/project_bookmarks` | 710 | 书签存储与跨工作树持久化 |
| `project_symbols` | `crates/project_symbols` | 632 | 项目符号索引，供符号搜索与跳转使用 |
| `watch` | `crates/watch` | 941 | 文件系统监听：批量合并变更并撤销过期注册 |
| `recent_projects` | `crates/recent_projects` | 10112 | 最近项目列表、打开/新建项目与工作树信任提示 |
| `project_panel` | `crates/project_panel` | 24495 | 项目面板：文件树渲染、拖拽、右键菜单与内联操作 |

![图 1：Project 的子存储与工作树结构](assets/01-子存储与工作树.svg)

这张图回答：项目状态被拆成哪几个存储、条目树由谁维护、可见与全部工作树的区别在哪。

## 3. 对外接口

- **项目（`project::Project`）**：`Project::worktree_store`、`buffer_store`、`lsp_store`、`git_store` 等子存储通过实体暴露；`Project::entry_for_path`、`path_for_entry` 做路径与实体互转。所有变化通过 `ProjectEvent` 广播，订阅者按事件增量更新。
- **工作树（`worktree::Worktree`）**：`WorktreeSnapshot` 是只读条目树，`Entry` 携带 `ProjectEntryId`、类型（文件/目录/符号链接）与忽略状态；可见工作树与全部工作树是两个集合，UI 只应渲染前者。
- **文件系统（`fs::Fs`）**：trait 化，本地实现 `RealFs` 与远程实现分别提供读写、元数据与监听。
- **Git（`git::GitStore`）**：以缓冲为键的差异状态（`GitStatus`）、仓库摘要（`RepositorySummary`）与提交列表；差异计算复用 `buffer_diff`。
- **搜索（`search::ProjectSearch`）**：多缓冲结果集，搜索参数（是否正则、区分大小写、包含/排除模式）来自搜索栏；结果随文件变化增量更新。
- **路径（`paths::`）**：`config_dir`、`data_dir`、`log_dir` 等目录约定的唯一来源。

## 4. 依赖与数据边界

- 上游：`fs`、`util`、`settings`（读设置）、`db`（项目级状态持久化）、`git` 不依赖 UI。
- 持久化：项目数据库保存工作树信任记录、书签、搜索历史、最近项目、编辑器状态（经 `project` 的迁移管理）；工作树本身不落库，靠扫描重建。
- 不允许反向依赖：`worktree`、`fs`、`path`、`paths` 不得依赖 `project`、`editor` 或 UI crate；`git` 不得依赖 `git_ui`。

## 5. 关键流程

1. **打开项目**：用户选择目录 → `recent_projects` 读取设置与最近列表 → `Project::local` 创建工作树 → 扫描条目（受 `.gitignore` 影响）→ 广播 `ProjectEvent::WorktreeAdded`；扫描期间 UI 先显示空树而不是阻塞。
2. **文件变化**：`watch` 收到系统事件 → 合并短时间内的重复事件 → 工作树更新条目树 → 相关缓冲标记为脏 → 语言服务器与 Git 存储收到通知。
3. **全文搜索**：搜索栏提交参数 → 在可见工作树上枚举文件 → 逐文件匹配（可跨缓冲）→ 结果写入搜索结果集 → 文件变化时只重算受影响文件。
4. **文件名搜索**：`file_finder` 维护路径候选集 → `fuzzy`/`fuzzy_nucleo` 评分与高亮 → 选择后交给 `workspace` 打开。

## 6. 扩展点与配置

### 6.1 配置项

- 项目相关设置：文件排除规则（`file_scan_exclusions`）、Git 相关显示开关、搜索默认选项、工作树信任策略。
- 目录约定来自 `paths`，可用环境变量覆盖（用于测试与便携安装）。

### 6.2 扩展点

- `fs::Fs` 是 trait：新增文件系统来源（如容器、远端）实现它即可被项目消费。
- `file_content` 抽象允许在不解压/不落地的情况下提供内容。
- `git_hosting_providers` 的注册表按主机名扩展。

## 7. 已知坑

- **可见工作树 ≠ 全部工作树**：把远程工作树的条目渲染进项目面板会造成「文件存在但打不开」。
- **扫描是异步且可被取消的**：打开大仓库后立刻切换项目，旧扫描仍可能在收尾，必须按项目代次丢弃结果。
- **忽略规则有两套**：`.gitignore` 与 Zed 自己的排除设置叠加，判断「文件是否显示」要看合并结果。
- **工作树信任不是权限**：信任只影响是否执行任务/代理，不影响文件读写。
- **Git 状态是缓存**：仓库外部变更（命令行 `git checkout`）后必须等监听事件刷新，不能假定状态即时一致。

## 8. 功能文档

- [《项目检索》](./项目检索/项目检索-功能设计说明书.md)：全文搜索、文件名模糊匹配与符号检索。
- [《项目面板打开方式》](./项目面板打开方式/项目面板打开方式-功能设计说明书.md)：项目面板单击/双击语义、单击打开设置与常驻标签页策略。
- [《文件导航树改造》](./文件导航树改造/文件导航树改造-功能设计说明书.md)：项目面板条目文字配色、目录打开/关闭双图标与标题栏「定位 / 展开所选 / 全部收起」按钮。
