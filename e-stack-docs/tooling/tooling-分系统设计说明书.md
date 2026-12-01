# 构建、打包与基准工具

> 隶属：nginiz-ed / 上级：《系统设计总览》

## 1. 职责与边界

本分系统只服务开发者与 CI，不进入编辑器运行时。它负责：

- 提供一个命令行入口 `cargo xtask`，把发布、打包、CI 辅助、许可证与包规范检查这些仓库级操作收进同一个 Rust 程序。
- 把 GitHub Actions 工作流当生成物：工作流用 `gh_workflow` 的 builder 在 Rust 里描述，`cargo xtask workflows` 序列化写入 `.github/workflows` 与 `extensions/workflows`，写完立即校验权限声明和 `run:` 脚本的注入风险。
- 在发布链路上把 job 依赖写成代码：测试、clippy、合规检查、三平台双架构打包、产物上传与发布前校验都由 `release()` 组装成一张 job 图。
- 生成并核对 GPUI 的发布计划：crate 的发布顺序、发到 crates.io 的名字、crates.io 上的 owner 与 trusted publishing 配置。
- 提供性能测量：`perf` 剖析被 `#[perf]` 标注的测试，`bench_metrics` 给 Criterion 补上墙钟之外的计数，`benchmarks` 承载 Criterion 的基准目标。
- 为 mdBook 文档提供预处理与后处理：展开 `{#kb ...}`、`{#action ...}` 指令并校验引用，产出 `llms.txt`、`sitemap.xml` 与站内重定向。

明确不负责：

- 编译与依赖解析归 Cargo。本分系统只调用 `cargo metadata`、`cargo clippy`，不实现构建缓存或依赖求解。
- 设置项的字段与默认值归 settings 分系统的 `settings`、`theme_settings`。`schema_generator` 只把这几个结构体反射成 JSON Schema。
- 文档正文与 `SUMMARY.md` 结构归 `docs/` 目录。`docs_preprocessor` 只做指令展开、引用校验与产物生成。
- GPUI 的基准宏与基准上下文（`gpui::bench`、`BenchAppContext`）归 gpui 分系统。本分系统只提供测量后端与基准目标容器。
- 「哪些 crate 不许互相依赖」这类架构规则的对象是 app、ui 等分系统的 crate；规则的执行点写在本分系统的 `workspace.rs` 测试里。

## 2. crate 清单

| crate | 路径 | 代码行数 | 职责 |
|---|---|---|---|
| `xtask` | `tooling/xtask` | 11427 | 用单一 CLI 承载仓库级操作：生成 CI 工作流、组装发布与打包 job 图、检查许可证与包规范、核对 GPUI 发布计划 |
| `perf` | `tooling/perf` | 1044 | 剖析被 `#[perf]` 标注的测试：用 hyperfine 逐测试计时，输出 Markdown 或 `.perf-runs` 下的 JSON 供两次运行对比 |
| `compliance` | `tooling/compliance` | 3255 | 把版本区间的提交逐条与 GitHub PR 的审批状态比对，判定是否满足组织评审要求并写出 Markdown 报告 |
| `crates_io_client` | `tooling/crates_io_client` | 1750 | 封装 crates.io REST API（crate 元数据、owner、trusted publishing 配置），并为测试提供可替换的模拟实现 |
| `docs_preprocessor` | `crates/docs_preprocessor` | 1563 | 作为 mdBook 预处理器展开并校验 `{#kb}`/`{#action}` 指令，作为自定义渲染器后处理器产出 AI 可读的文档产物与重定向 |
| `schema_generator` | `crates/schema_generator` | 59 | 把主题、图标主题与项目设置的配置结构体反射成 JSON Schema 并落盘 |
| `bench_metrics` | `crates/bench_metrics` | 2235 | 给 Criterion 增加指令数、周期、内存分配、页错误等墙钟之外的测量，并把多次采样汇成一份指标报告 |
| `benchmarks` | `crates/benchmarks` | 99 | 承载 Criterion 基准目标与生成基准输入的辅助函数，让基准专用依赖不进入被测 crate 的测试构建 |

八个成员分两处：前四个在 `tooling/` 下，只由开发者命令或 CI 步骤直接调用；后四个在 `crates/` 下，`docs_preprocessor`、`schema_generator` 是文档链路的构建依赖，`bench_metrics` 被 `gpui` 的 `bench-support` feature 拉进基准构建，`benchmarks` 反过来依赖被测 crate 的 `test-support` 与 `bench-support`。

![图 1：xtask 子任务与 CI 工作流生成](assets/01-xtask结构.svg)

这张图回答：子命令如何分发到任务模块、CI 工作流由谁生成、新增一个 CI 任务要改哪三处。

## 3. 对外接口

- **CLI 入口**：`cargo xtask` 由 `.cargo/config.toml` 的 alias `run --package xtask --` 定义，子命令十个：`clippy`、`compliance`、`licenses`、`package-conformity`、`gpui`、`sandbox-tests`、`setup-webrtc`、`web-examples`、`workflows`、`check-workflows`。
- **lint 与规范检查**：`cargo xtask clippy [--fix] [-p <包名>]` 固定跑 `--release --all-targets --all-features -- --deny warnings`；`cargo xtask licenses` 检查每个 workspace 包的 `LICENSE-APACHE`/`LICENSE-GPL` 是否为符号链接；`cargo xtask package-conformity` 检查包是否启用 workspace lints、是否声明了非 workspace 依赖。
- **发布计划**：`cargo xtask gpui plan --sha <提交> [--dry-run <布尔>]` 需要环境变量 `CARGO_REGISTRY_TOKEN`，按依赖顺序打印计划并在 crates.io 上核对状态；`cargo xtask gpui why <crate>` 打印把某个 crate 拉进计划包的依赖路径。
- **合规检查**：`cargo xtask compliance version <版本标签> --report-path <文件> [--branch <分支>]` 与 `cargo xtask compliance single <提交 SHA>`，两者都需要 `GITHUB_APP_ID`、`GITHUB_APP_KEY`，未通过的提交会让进程返回非零。
- **性能剖析**：`cargo perf-test [-p <crate>] [--workspace] -- <剖析参数>` 与 `cargo perf-compare <新标识> <旧标识>`，两个 alias 都注入 `--cfg perf_enabled`，前者把测试二进制换成 `cargo run -p perf` 执行。
- **基准测量**：环境变量 `BENCH_MEASUREMENT` 选择 Criterion 的主测量，`BenchMeasurement::from_env_or_exit` 供 `criterion_group!` 的 `config` 表达式直接调用。
- **文档预处理**：`docs-preprocessor supports <renderer>` 声明支持、`docs-preprocessor`（从 stdin 读 mdBook 输入并写回）、`docs-preprocessor postprocess`（从 stdin 读 `RenderContext`）。`docs/book.toml` 用 `[preprocessor.zed-docs-preprocessor]` 与 `[output.zed-html]` 挂接这两个入口。
- **Schema 生成**：`schema_generator <theme|icon_theme|project> --output <文件>`。
- **环境相关子命令**：`cargo xtask sandbox-tests [--test <名字>] [--system <nix 系统>] [--rebuild] [--list]` 需要 Linux 与 `/dev/kvm`；`cargo xtask setup-webrtc [--force] [--target-triple <三元组>] [--skip-cargo-config]` 下载固定版本的 `webrtc-sys` 并写 `LK_CUSTOM_WEBRTC`；`cargo xtask web-examples` 构建并托管 GPUI 的 Web 示例；`cargo xtask check-workflows` 只校验已有 YAML，不重新生成。
- **工作流类型与落盘目录**：`WorkflowType::Zed` 写 `.github/workflows`，`WorkflowType::ExtensionCi` 写 `extensions/workflows`，`WorkflowType::ExtensionsShared` 写 `extensions/workflows/shared`；非 `Zed` 类型的 disclaimer 会额外注明文件位于 Zed 仓库内。
- **文档预处理指令**：`{#kb <动作名>}` 与 `{#kb:<键位覆盖层> <动作名>}` 展开成 `<kbd>` 里以竖线分隔的 macOS 与 Linux 键位（覆盖层目前只支持 `jetbrains`），`{#action <动作名>}` 展开成该动作的人读名字，`{#ACTIONS_TABLE#}` 展开成整张动作表；章节头的 frontmatter 被换成一条 `ZED_META` 元数据注释，带 `json [标签]` 的代码块按设置项 Schema 校验。
- **关键类型**：工作流构造器 `Workflow`、命名 job `NamedJob`、步骤 `Step`、工作流分类 `WorkflowType`；合规报告器 `Reporter` 与判定结果 `ReviewSuccess`/`ReviewFailure`；crates.io 客户端契约 `CratesIoClient`；基准测量 `BenchMeasurement`、指标报告 `MetricReport`、计数分配器 `CountingAllocator`；文档动作清单 `ActionManifest` 与 keymap 解析结果 `KeymapFile`。

## 4. 依赖与数据边界

上游依赖：

- Cargo 元数据与 `cargo` 子进程（`load_workspace` 调 `MetadataCommand::exec`）。
- `git` 可执行文件：`compliance` 的 `GitCommand` 直接 spawn `git` 取提交列表与版本标签；`cargo xtask workflows` 用 `git rev-parse --verify` 确认传入的 SHA 属于本仓库。
- GitHub REST API：`compliance` 的 `OctocrabClient` 用 GitHub App 的 app id 与私钥签 JWT 后调用。
- crates.io REST API：`RealCratesIoClient` 用 `CARGO_REGISTRY_TOKEN` 换取 owner 列表与 trusted publishing 配置。
- `nix` 与 `/dev/kvm`：`sandbox-tests` 的每个测试在 QEMU 里起真实内核，CI 不跑这条路径。
- `hyperfine`：`perf` 的 `hyp_binary` 先查 `PATH` 再查 `~/.cargo/bin/hyperfine`。
- Criterion：`bench_metrics` 实现其 `Measurement`/`ValueFormatter`，`benchmarks` 提供 `harness = false` 的基准目标。

本分系统写下的持久化数据：

- 生成的工作流 YAML：`.github/workflows/*.yml`、`extensions/workflows/*.yml`、`extensions/workflows/shared/*.yml`，每份文件头带 `# Generated from xtask::workflows::` 前缀。
- 剖析结果：仓库根的 `.perf-runs/<标识>.<crate>.json`，已列入 `.gitignore`。
- 文档动作清单 `crates/docs_preprocessor/actions.json`：由 `script/generate-action-metadata` 执行 `cargo run -p zed -- --dump-all-actions` 重定向生成，已列入 `.gitignore`。
- mdBook 输出目录里的 `llms.txt`、`sitemap.xml`、`index.md` 与重定向文件。
- `~/.cargo/config.toml` 里的 `LK_CUSTOM_WEBRTC`：`setup-webrtc` 写入，除非传 `--skip-cargo-config`。

读取但不拥有：`crates/zed/RELEASE_CHANNEL`、`crates/zed` 的版本号（`script/get-crate-version zed`）、`settings` 打包的 keymap 资源（`keymaps/default-*.json`）、`docs/book.toml` 的 `[output.zed-html.redirect]` 表。

生成物的消费者：`.github/workflows` 下的 YAML 由 GitHub 直接读取，因此本分系统对它的写盘格式就是最终契约；`extensions/workflows` 下的文件被扩展仓库按路径拉取，改名等于改对外契约。剖析产物只有 `perf` 自己读，属于一次性调试数据。

跨仓边界要单独记一笔：`extensions/workflows` 与 `extensions/workflows/shared` 的内容会离开本仓库，落进各个扩展仓库的 CI。这两个目录的文件名与内容由 `WorkflowFile::extension` / `extension_shared` 生成，改它们的影响面不在本仓库内。

本分系统不读写数据库，也不定义任何 SQLite 表；它的所有状态都体现在工作区文件、`target/` 与上面列出的生成物里。

凭据只以引用的形式出现：`vars.rs` 的 `secret!`/`var!` 宏生成的是 `${{ secrets.X }}` 与 `${{ vars.X }}` 这类字符串，被原样写进 YAML，凭据值由 GitHub 在执行时注入。需要真凭据的只有 `compliance` 与 `gpui plan`，它们从环境变量读，不落盘。

反向依赖：运行时分系统不得依赖 `xtask`、`compliance` 的二进制；`crates_io_client` 在 workspace 里只被 `xtask` 引用。唯一允许把工具 crate 拉进编译期的边是 `util_macros` 对 `perf` 库的依赖（`default-features = false`，只用常量与类型），因为 `#[perf]` 的展开代码要引用它们。

## 5. 关键流程

**流程一：生成 CI 工作流。** 入口 `cargo xtask workflows [sha]` → `run_workflows` 先确认当前目录含 `crates/zed/`，再调 `WorkflowType::remove_generated_workflows` 删掉所有带生成前缀的旧文件 → 遍历 `workflows` 数组里的 `WorkflowFile`，按 `WorkflowSource` 是 `Contextless` 还是 `WithContext` 调用对应模块的 `fn() -> Workflow` → `generate_file` 用 `WorkflowType::folder_path` 选目录、取工作流名末段作文件名、前置 disclaimer 后写盘 → 最后无条件跑 `workflow_checks::validate`。

失败停在哪：不在仓库根时在删除前就 bail；传入 SHA 非法时 `parse_ref` 先校验 40 位十六进制、再 `git rev-parse` 确认，仍在任何写盘之前；`Workflow::to_string` 失败会把目标路径一起报出；`validate` 失败时用 `annotate_snippets` 打印带位置标注的错误并返回非零，此时 YAML 已经落盘，需要改代码后重跑。

`validate` 本身做两类检查，两类一起报而不短路：`check_permissions` 要求工作流显式声明权限，`check_run_patterns` 拒绝把不可信表达式直接拼进 `run:` 脚本。它遍历的是三个目录下所有 `.yml`/`.yaml`，不区分文件是否由本分系统生成。

**流程二：发布与打包。** `release()` 这个函数生成 `release.yml`：先构造三平台的测试与 clippy `NamedJob`，再把 `ReleaseBundleJobs` 的八个打包 job（Linux 双架构、静态 bwrap、macOS 双架构、Windows 双架构）按 `deps` 挂上去。每个 `bundle_*` 只是把仓库脚本包成一步：macOS 走 `./script/bundle-mac <target>`，Linux 走 `./script/bundle-linux [--require-sentry]` 且在 `steps::install_linux_dependencies` 之后，Windows 走 `script/bundle-windows.ps1 -Architecture <arch>`。产物由 `upload_artifact` 按 `vars::assets` 里的名字上传。

随后 `validate_release_assets` 校验产物是否齐全，`release_compliance_check` 把合规 job 的输出接进来做最终判定，`auto_release_preview` 决定是否自动发布，最后一步只负责把状态推到 Slack。

失败停在哪：测试或 clippy 失败时打包 job 因依赖未完成而不启动；打包脚本失败则该行产物缺失，由之后的 `validate_release_assets` 报错；合规检查在非阻塞场景带 `continue_on_error(true)`，失败不阻塞打包，只在最终的 `release_compliance_check` 阻断发布。

发布里的合规闸门单独说清，因为它的数据来自仓库之外：步骤执行 `cargo xtask compliance version <标签> --branch main --report-path <报告>`，并把 `GITHUB_APP_ID`、`GITHUB_APP_KEY` 注入环境。检查对象是版本区间里的每一条提交。`GetVersionTags` 取 `git` 的版本标签列表、排序后由 `find_previous_minor_version` 找出上一个次版本，`CommitsFromVersionToVersion` 拿到两版本之间的 `CommitList`，`Reporter::generate_report` 以最多 5 个并发请求逐条 `check_commit`，每条提交再回头查 GitHub 的 PR、review、评论与提交元数据。判定有四种通过路径：PR 上有有效 review（审批状态为已批准或正文含 `@zed-zippy approve`/`@zed-industries/approved`，审批人不是 PR 作者本人，且 `author_association` 有写权限）、有同样条件的审批评论、提交带组织成员的 Co-authored-by、或者提交来自 `zed-zippy` 且签名、改动行数与涉及文件都符合自动化改动的预期模板。都不满足记 `ReviewFailure::Unreviewed`。报告写成 Markdown 落到 `--report-path`，同时给涉及的 PR 打上 `PR state:needs review` 标签。

版本号的抬升同样是生成出来的工作流：`bump_zed_version` 接收 `target` 输入（取 `all`、`main`、`preview`、`stable`），先由 `resolve_versions` 从 `script/get-crate-version zed` 与 `crates/zed/RELEASE_CHANNEL` 解出下一个版本号和主线、preview、stable 三个分支名，再分别跑 `bump_main`、`create_preview_branch`、`promote_to_stable`。`bump_patch_version` 只接受 stable 与 preview 分支，从 `RELEASE_CHANNEL` 推出标签后缀后改版本并打标签。两者的版本真值都在 `crates/zed/Cargo.toml` 与 `RELEASE_CHANNEL`，本分系统只负责生成改它们的步骤。

**流程三：基准与测试级性能剖析。** 两条独立的测量路径，互不调用。

测试级剖析：`cargo perf-test` 以 `release-fast` profile 跑测试，用 `--config target.'cfg(true)'.runner=...` 把每个测试二进制换成 `cargo run -p perf`，同时打开 `--cfg perf_enabled`。`perf` 的 `main` 从第一个参数拿到测试二进制路径，`get_tests` 列出带 `__ZED_PERF_FN` 后缀的测试，`parse_mdata` 解析同一测试的 `__ZED_PERF_MDATA` 输出取重要度与固定迭代数，`triage_test` 反复放大迭代数直到单次运行超过噪声阈值，最后由 `hyp_profile` 让 hyperfine 计时。结果要么打印成 Markdown，要么经 `OutputKind::Json` 写到 `.perf-runs/<标识>.<crate>.json`；`cargo perf-compare` 再按标识前缀收集这些文件比对。

Criterion 基准：`benchmarks` 里的四个 `[bench] harness = false` 目标各自声明入口，`editor_render` 与 `markdown_renderer` 用 `#[gpui::bench]` 加 `gpui::bench_group!`/`bench_main!`，`display_map` 与 `edit_file_tool` 直接写 Criterion 函数并用 `criterion_group!`/`criterion_main!`；除 `display_map` 外的三个目标都借 `bench_utils` 按行数生成随机 Rust 文件作输入。想测墙钟以外的量时，把 `Criterion::default().with_measurement(BenchMeasurement::from_env_or_exit())` 放进 `config`，`MetricReport` 记录每次迭代的二级采样并在结束时统一打印。

失败停在哪：`perf` 找不到 hyperfine 直接 panic；单个测试拿不到元数据或达不到噪声阈值时记一条 `FailKind` 并跳过该测试，不影响其余测试；`BenchMeasurement` 在指令或分配模式下若主测量打不开，`from_env_or_exit` 以退出码 2 结束进程，而不是静默退回墙钟。

怎么确认跑对了：工作流这条路径用 `cargo xtask check-workflows` 复跑校验、再用 `git diff` 看生成物是否与提交一致；剖析这条路径看 `cargo perf-compare` 打印的逐测试对比表；Criterion 这条路径看 `MetricReport::print` 输出的二级指标行。三者都不需要读源码里的常量。

## 6. 扩展点与配置

### 6.1 配置项

| 配置项 | 取值 | 改变后的后果 |
|---|---|---|
| `BENCH_MEASUREMENT` | 不设 / `wall-time` / `instructions` / `foreground-instructions` / `allocations` / `foreground-allocations` | 不设时 Criterion 分析墙钟、其余计数作为二级测量；指令与分配模式下墙钟降级为二级测量；未知值报错，主测量打不开时进程以退出码 2 结束 |
| `cargo perf-test -- --<重要度>` | `--critical`/`--important`/`--average`/`--iffy`/`--fluff` | 低于阈值重要度的测试记为跳过，默认阈值是 `--iffy` |
| `cargo perf-test -- --json=<标识>` | 任意非空标识 | 结果改写进 `.perf-runs/<标识>.<crate>.json` 而不是终端 |
| `cargo perf-test -- --quiet` | 标志 | 关掉进度输出到 stderr 的那部分 |
| `cargo xtask workflows <sha>` | 40 位提交 SHA | 需要 checkout 的生成工作流会固定到该提交；不传时生成结果不包含固定提交 |
| `cargo xtask gpui plan --sha <提交> --dry-run <布尔>` | 布尔，默认 `true` | `--dry-run=false` 时会真的改动 crates.io 的 owner 与 trusted publishing 配置 |
| `GITHUB_APP_ID` / `GITHUB_APP_KEY` | GitHub App 凭据 | 缺失时 `compliance` 在创建客户端处失败，检查不会开始 |
| `CARGO_REGISTRY_TOKEN` | crates.io token | 缺失时 `xtask gpui plan` 在入口直接报错 |
| `CI` | 任意非空 | `actions.json` 缺失时，CI 下 panic，本地只警告并跳过 action 与 keybinding 校验 |
| `docs/book.toml` 的 `[preprocessor.zed-docs-preprocessor]` | `renderer = ["html", "zed-html"]` | 注释掉即绕过指令展开与校验，文档能构建但 `{#kb}`/`{#action}` 会原样出现 |
| `cargo xtask clippy -p <包名>` / `--fix` | 包名或标志 | 限定到单包而非 `--workspace`；`--fix` 让 clippy 直接改代码，仍以 `--deny warnings` 收尾 |
| `cargo xtask sandbox-tests --test <名字> --system <nix 系统> --rebuild` | 测试名、系统、标志 | 只跑指定测试；`--system` 覆盖宿主系统；`--rebuild` 传给 `nix build`，只有该测试此前已构建过才有效 |
| `cargo xtask setup-webrtc --force --target-triple <三元组> --skip-cargo-config` | 标志与三元组 | `--force` 覆盖已下载的目录；`--target-triple` 换掉宿主三元组；`--skip-cargo-config` 不写 `~/.cargo/config.toml` |

### 6.2 扩展点

- **新增一个 `cargo xtask` 子命令**：在 `tooling/xtask/src/tasks/` 加模块，模块内定义 `#[derive(Parser)]` 的参数结构与 `pub fn run_*(args) -> Result<()>`；在 `tasks.rs` 加 `pub mod`；在 `main.rs` 的 `CliCommand` 加变体并在 `main` 的 `match` 里接线。三处缺一处就编译失败或子命令不可达。
- **新增一个 CI 工作流**：在 `tooling/xtask/src/tasks/workflows/` 加模块并导出 `fn something() -> Workflow`；在 `workflows.rs` 的 `mod` 列表登记；在 `run_workflows` 的 `workflows` 数组加一项，扩展仓库的工作流用 `WorkflowFile::extension` 或 `WorkflowFile::extension_shared` 而不是 `zed`；再跑 `cargo xtask workflows` 生成 YAML。`WorkflowType` 决定落盘目录与 disclaimer 文案，`WorkflowSource` 决定该工作流是否需要 `GenerateWorkflowArgs`。
- **新增发布计划校验规则**：在 `tooling/xtask/src/tasks/gpui/validation/` 加模块实现 `Rule`，返回 `Vec<Violation>`，再把实例加进 `validation.rs` 的 `RULES`。`validate` 会一次报出所有规则的违规，而不是遇到第一条就返回。
- **工作流复用件**：`steps.rs` 的 `FluentBuilder`（在 builder 链中间做 `map`）、`CommonJobConditions::with_repository_owner_guard`、`CommonPermissionSets::with_minimal_permissions`；`vars.rs` 的 `StepOutput`/`JobOutput` 负责把步骤输出跨 job 传递，`WorkflowInput`/`WorkflowSecret` 定义 `workflow_dispatch` 与可复用工作流的入参与密钥。
- **可替换的 crates.io 客户端**：`CratesIoClient` trait 之上有走真实网络的 `RealCratesIoClient` 与 `test-support` feature 下的 `SimulatedCratesIoClient`。
- **文档预处理器的扩展位**：`KeymapOverlay` 枚举决定支持哪些键位覆盖层，`ActionDef` 的 `schema`/`documentation`/`deprecated_aliases`/`deprecation_message` 字段决定指令能取到哪些信息，报错种类由 `PreprocessorError` 的变体决定；新增一类指令要同时加正则、展开函数与错误变体，否则报错会落到泛化的错误里。
- **feature 与平台条件编译**：`compliance` 的 `octo-client` feature 把 octocrab、jsonwebtoken 等依赖变成可选，不开时只保留纯逻辑；`perf` 的 `cli` feature 决定是否构建二进制；`bench_metrics` 的 `test-support` 暴露 `FakeCounter`，并按 `#[cfg(target_os = "linux")]`（`perf-event`）、`#[cfg(target_os = "macos")]`（`proc_pid_rusage`）、其它平台（空实现）提供三套硬件计数后端。

## 7. 已知坑

1. `cargo xtask workflows` 每次先删后建，删除只认文件头是否以 `# Generated from xtask::workflows::` 开头。手写的 workflow 不会被删，但把某一项从 `workflows` 数组移走，对应 YAML 会在下次生成时消失。另外它要求当前目录含 `crates/zed/`，从子目录调用会直接失败。
2. `xtask licenses` 与 `xtask package-conformity` 只打印问题，始终返回成功。它们不是 CI 闸门，别指望它们拦下缺失的许可证符号链接或非 workspace 依赖。
3. `actions.json` 是生成物且被 `.gitignore` 排除。文件缺失时 `load_all_actions` 在 CI 下 panic、本地只警告，结果是 `{#kb}`/`{#action}` 的校验整体失效而不是报错。
4. mdBook 版本被钉在 workspace 依赖上，`crates/docs_preprocessor/Cargo.toml` 的注释写明后续版本会破坏双层嵌套子目录。升级它需要先复现该问题。
5. `perf` 需要在 `PATH` 或 `~/.cargo/bin` 找到 `hyperfine`，找不到直接 panic。`--json` 的对比按 `<标识>.*.json` 前缀全量收集，`.perf-runs` 里的残留文件会混进结果。
6. `#[perf]` 只在 `--cfg perf_enabled` 下展开（`util_macros` 里用 `cfg!(perf_enabled)` 分支），普通 `cargo test` 既不产出元数据也不会被剖析。
7. `compliance` 的 `IGNORE_LIST` 硬编码了一个被 GitHub 删掉的提交。只有全部错误都是未知错误且全部命中该列表时，`MissingReviewsWithErrors` 才被当作通过。
8. `xtask gpui` 下的 `PublishGpuiArgs` 与 `run_publish_gpui` 仍在但未接线（`#[allow(unused, reason = "retained while GPUI releases are reworked")]`），当前可用子命令只有 `plan` 与 `why`。
9. 生成工作流的文件名取工作流名 `rsplit("::")` 的末段。两个模块返回同名工作流时会在同一目录互相覆盖，过程中没有任何告警。
10. `perf` 用 `CARGO_MANIFEST_DIR/../..` 推导 `.perf-runs` 的位置。把 `tooling/perf` 搬到别处、或调整它的目录层级，落盘目录会跟着变，`cargo perf-compare` 就会找不到旧结果。
11. `compliance` 的 `version` 模式在找不到上一个次版本标签时直接报错退出，`--branch` 只替换要检查的末端而不改基线；`single` 模式完全不走版本区间，只查一条提交。
12. Windows 打包跑在 self-hosted runner `self-32vcpu-windows-2022` 上；`windows-11-arm` 是唯一带 Process Security Environment API 的托管 runner，Windows 沙箱相关构建只能用后者。
13. `docs-preprocessor postprocess` 从 mdBook 的 `output` 表里 `remove("zed-html")`，取不到就 panic。它只能作为 `[output.zed-html]` 的渲染器运行，直接用内置 `html` 渲染器构建不会走后处理，`llms.txt`、`sitemap.xml` 与重定向都不会生成。
14. 「是否生成物」只由 `WorkflowType::PREAMBLE` 这个字符串前缀判定。改掉它，磁盘上已有的旧文件就不再被识别为生成物，既不会被删也不会被覆盖，最终留下一批不再更新的孤儿 workflow。
