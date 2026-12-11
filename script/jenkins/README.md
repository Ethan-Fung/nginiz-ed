# Jenkins：nginiz-ed-dev 推送自动构建 Windows x64 并发布

本目录把现有的交叉编译脚本（`script/windows-cross/`）接到 Jenkins 上：
`nginiz-ed-dev` 有新提交后自动构建 Windows 11 x64 产物，按版本号重命名、
生成校验和，归档到构建页；可选上传到 GitHub Release。

## 流水线做什么

```text
push to nginiz-ed-dev
        │  （Gitee / GitHub push webhook 秒级触发；SCM 轮询 1–2 分钟兜底）
        ▼
Checkout  →  Prepare version  →  Cross-compile Windows x64
                                        │  script/jenkins/build-windows.sh
                                        │  └─ script/windows-cross/build.sh
                                        ▼
                             Package versioned artifacts
                                        │  script/jenkins/package-windows.sh
                                        ▼
                        archiveArtifacts (dist/*, 指纹)
                                        │  可选：PUBLISH_GITHUB_RELEASE
                                        ▼
                              GitHub Release (prerelease)
```

涉及文件：

| 文件 | 作用 |
|---|---|
| `Jenkinsfile` | 声明式流水线（阶段、参数、触发、归档） |
| `version.sh` | 计算版本号（tag / Cargo.toml 版本 + 构建号 / 本地短 SHA） |
| `build-windows.sh` | 检查交叉工具链后调用 `script/windows-cross/build.sh` |
| `package-windows.sh` | 产物按版本号重命名、写 BUILD_INFO、生成 SHA256SUMS |
| `publish-github-release.sh` | 调用 GitHub API 创建/更新 Release 并上传产物 |
| `gitee-webhook.groovy` | 在任务上配置 Gitee push 触发器（含 Secret Token）；Gitee 插件没有 Jenkinsfile DSL |

## 版本号与产物命名

版本号优先级：

1. `VERSION_OVERRIDE` 构建参数（手动指定，优先级最高）；
2. HEAD 上正好有 git tag：`v1.32.0` → `1.32.0`；
3. 常规 CI：`crates/zed/Cargo.toml` 中的版本 + Jenkins 构建号，例如 `1.32.0.42`；
4. 本地手动运行：`1.32.0+g1a2b3c4d`。

产物（`dist/`，已被 `.gitignore` 忽略，同时归档到 Jenkins 构建页）：

```text
nginiz-ed-1.32.0.42-windows-x64-portable.zip        便携版（Zed.exe + conpty + OpenConsole）
nginiz-ed-1.32.0.42-windows-x64-remote-server.zip   协作远程服务器
nginiz-ed-1.32.0.42-windows-x64-BUILD_INFO.txt      版本/分支/提交/构建时间/构建链接
nginiz-ed-1.32.0.42-windows-x64-SHA256SUMS.txt      校验和
```

## 一次性配置（Jenkins 侧）

> **当前状态（2026-12-11）**：SSH 节点 `nginiz-linux`、凭据
> `nginiz-agent-ssh`、任务 `nginiz-ed`（原 `nginiz-ed-windows-x64` 已重命名）
> 均已创建完成，并已配置 Gitee push webhook 触发器；本节步骤用于重建、迁移或排错。

前提：本机 Jenkins（`http://127.0.0.1:3366`，2.571）已运行，且已安装
git / github / github-branch-source / credentials-binding / ssh-slaves /
timestamper / ws-cleanup / pipeline-model-definition 等插件（当前实例已具备）。

### 1. 创建一个以 `jonter` 身份运行的 SSH 构建节点

交叉工具链在 `/home/jonter/wbuild`（18 GB），Jenkins 主节点以 `jenkins`
用户运行、没有权限访问，所以让流水线跑在一个 `jonter` 身份的 SSH 节点上，
直接复用现成的工具链和 cargo 缓存。

在**本机 jonter 账户**下生成专用密钥并授权：

```sh
ssh-keygen -t ed25519 -C "jenkins-agent@$(hostname)" -f ~/.ssh/jenkins-agent -N ""
cat ~/.ssh/jenkins-agent.pub >> ~/.ssh/authorized_keys
chmod 600 ~/.ssh/authorized_keys

# 自测：应当无需密码就能登录
ssh -i ~/.ssh/jenkins-agent -o BatchMode=yes jonter@127.0.0.1 'echo ok'
```

在 Jenkins 中：

1. **凭据**：`系统管理 → 凭据 → 系统 → 全局凭据 → 添加凭据`
   - 类型：`SSH Username with private key`
   - ID：`nginiz-agent-ssh`
   - Username：`jonter`
   - Private Key：`Enter directly` → 粘贴 `~/.ssh/jenkins-agent` 文件内容
2. **节点**：`系统管理 → 节点和云 → 新建节点`
   - 节点名：`nginiz-linux`
   - 类型：`Permanent Agent`
   - 远程根目录：`/home/jonter/jenkins-agent`
   - 标签：`nginiz-linux`
   - 用法：`Only build jobs with label expressions matching this node`
   - 启动方式：`Launch agents via SSH`
     - 主机：`127.0.0.1`
     - 凭据：`nginiz-agent-ssh`
     - Host Key Verification Strategy：`Non verifying Verification Strategy`
       （仅限本机回环使用；如介意可改成 `Known hosts file Verification Strategy`）
   - 保存后点击 `Launch agent`，状态应为在线。

> 说明：Jenkins 2.571 的 SSH 节点由主节点用 Java 启动 agent 进程，本机
> `/usr/bin/java`（21）已满足要求。工作目录 `/home/jonter/jenkins-agent`
> 会保留每次构建的 workspace 与 `target/`，因此第二次之后的构建是增量的。

### 2.（可选）GitHub Release 凭据

只有勾选 `PUBLISH_GITHUB_RELEASE` 时才需要：

`系统管理 → 凭据 → 添加凭据 → Secret text`

- ID：`github-release-token`
- Secret：一个有 `repo` 权限的 GitHub Personal Access Token

### 3. 创建流水线任务

`新建任务 → 名称 nginiz-ed → Pipeline`

> Gitee webhook 的 URL 最后一段必须与任务名一致（`/gitee-project/nginiz-ed`），
> 所以任务名用 `nginiz-ed`。

- `Pipeline → Definition`：`Pipeline script from SCM`
- `SCM`：`Git`
  - Repository URL：`https://github.com/Ethan-Fung/nginiz-ed.git`（公开仓库，无需凭据）
  - Branch Specifier：`*/nginiz-ed-dev`
  - 附加行为（推荐）：`Shallow clone`（depth 1，加快拉取）
- `Script Path`：`script/jenkins/Jenkinsfile`
- 保存。

首次保存后点一次“立即构建”以加载 `Jenkinsfile`；之后 `githubPush()` 与
`pollSCM('H/2 * * * *')` 两个触发器生效。Gitee 触发器没有 Jenkinsfile DSL，
需要在任务上再跑一次 `script/jenkins/gitee-webhook.groovy`（见 4.1）。

### 4. 配置 Gitee push webhook 触发器

Gitee 插件通过任务级的 `GiteePushTrigger` 接收 push 事件，Secret Token 存在
该触发器中（插件没有 Jenkinsfile DSL），用脚本命令行配置：

1. 打开 `系统管理 → 脚本命令行`；
2. 把 `script/jenkins/gitee-webhook.groovy` 的内容粘贴进去，替换
   `SECRET`（与 Gitee 仓库 webhook 的“密码”保持一致）、`JOB_NAME`、`BRANCH`；
3. 点“运行”，输出里应看到 `Gitee webhook URL: .../gitee-project/nginiz-ed`。

> 当前实例已经配置好（任务 `nginiz-ed`，分支 `nginiz-ed-dev`）。重建任务后需要
> 重新执行本脚本。

## 触发方式

Jenkins 公网地址：**<http://219.128.23.134:3474/>**（登录页；映射到本机
Jenkins 的 3366）。仓库可以从三个来源触发构建：

### 1. Gitee push webhook（`/gitee-project/<任务名>`）

在 Gitee 仓库 `管理 → WebHooks → 添加 WebHook`：

- URL：`http://219.128.23.134:3474/gitee-project/nginiz-ed`
  （路径最后一段 = Jenkins 任务名；任务改名后 URL 要同步修改）
- 密码/Secret：与 `gitee-webhook.groovy` 里的 `SECRET` 一致
  （Jenkins 通过 `X-Gitee-Token` 头校验，不一致返回 401）
- 事件：Push
- 添加后可用“测试”按钮或真实 push；`任务 → 构建历史` 里应出现
  “Gitee 用户 xxx 推送触发构建”的构建。

前提：Gitee 上要有对应仓库（`gitee.com/<owner>/nginiz-ed`），通常用 Gitee 的
“从 GitHub 导入/镜像”创建。Jenkins 只按 URL 里的任务名路由，仓库名本身不影响
触发；任务仍然从 GitHub 拉取代码构建。

### 2. GitHub push webhook（`/github-webhook/`）

> GitHub 插件的端点固定是 `/github-webhook/`，**没有** Gitee 那种
> `/gitee-project/<任务名>` 的按任务路径（实测 `/github-project/nginiz-ed` 返回
> 404）。GitHub 的 webhook 是“仓库级”配置：在每个仓库里单独添加，URL 相同但
> 互不影响，效果上已经等价于“每个项目一个 webhook”。

1. Jenkins 侧已启用签名校验：Secret text 凭据 `github-webhook-secret` +
   GitHub 插件全局配置里的 Hook Secret（算法 SHA-256）。签名缺失或错误时
   `/github-webhook/` 返回 400，正确时返回 200。
2. GitHub 仓库 `Settings → Webhooks → Add webhook`
   - Payload URL：`http://219.128.23.134:3474/github-webhook/`
   - Content type：`application/json`
   - Secret：与 Jenkins 凭据 `github-webhook-secret` 的值一致
   - 事件：`Just the push event`
   - Add webhook（GitHub 会立刻发一次 ping，返回 200 表示地址与签名都正确）
3. 不配 GitHub webhook 也有 SCM 轮询兜底。

### 3. SCM 轮询（兜底）

`Jenkinsfile` 里声明了 `pollSCM('H/2 * * * *')`，即使两个 webhook 都没配或漏发，
最多 1–2 分钟也会自动发现新提交并构建。

> 两个 webhook 可以同时存在；若 GitHub 和 Gitee 都会推送同一批提交，同一提交
> 可能触发两次构建，建议只保留一个来源，或接受串行重复构建。

安全提醒：Jenkins 已暴露在公网，务必使用强口令（并尽快为 `jonter` 开启 2FA）；
条件允许时通过 nginx 加 HTTPS 并在反代层限制必要路径可达。

## 构建参数

| 参数 | 默认 | 说明 |
|---|---|---|
| `VERSION_OVERRIDE` | 空 | 手动指定版本号，覆盖自动计算 |
| `INSTALL_TOOLCHAIN` | false | 工具链缺失时先跑 `setup.sh`（首次约 3 GB） |
| `PUBLISH_GITHUB_RELEASE` | false | 上传到 GitHub Release |
| `GITHUB_RELEASE_TAG` | 空 | Release tag，留空为 `v<版本号>` |

## 本地复现（不经过 Jenkins）

这些脚本在普通 shell 里也能用，方便调试流水线：

```sh
cd /home/jonter/nginiz-ed

# 计算版本号（模拟 Jenkins 构建号 42）
VERSION=$(BUILD_NUMBER=42 ./script/jenkins/version.sh)
echo "$VERSION"

# 构建 Windows x64（等价于在 Jenkins agent 上执行）
./script/jenkins/build-windows.sh

# 用已有产物打版本化包
./script/jenkins/package-windows.sh "$VERSION"

# 预览 GitHub Release 会包含哪些文件（不访问网络）
DRY_RUN=1 ./script/jenkins/publish-github-release.sh "$VERSION"

# 只重新打包、不重新编译：选项会透传给 windows-cross/build.sh
./script/jenkins/build-windows.sh --skip-build
```

## 故障排查

| 现象 | 原因/处理 |
|---|---|
| 构建一直 `Waiting for next available executor` | 节点离线或标签不匹配：确认节点标签为 `nginiz-linux`、状态在线 |
| `the Windows cross toolchain is missing` | agent 的 `$HOME` 下没有工具链：在该账户执行 `./script/windows-cross/setup.sh`，或勾选 `INSTALL_TOOLCHAIN` |
| 首次构建 30–60 分钟 | 正常：要编译整个 Zed + WebRTC 依赖；workspace/`target` 会保留，后续增量构建快很多 |
| 磁盘不够 | 每个 Windows target 目录约 15–20 GB；Jenkins 归档约 130 MB/次（保留 10 次）；agent workspace 在 `/home`，归档在 `/var/lib/jenkins` |
| 轮询不触发 | 任务必须用 “Pipeline script from SCM” 定义；确认分支 `*/nginiz-ed-dev`；首次构建后触发器才会生效 |
| 版本号重复/回退 | `BUILD_NUMBER` 单调递增；如手动指定了 `VERSION_OVERRIDE` 需自行保证唯一 |
| `gh` 未安装 | 发布脚本只用 `curl` + `jq`，不需要 `gh` |
| Gitee webhook 返回 404 | URL 最后一段不是 Jenkins 任务名（任务改名后尤其容易忘），或事件头不是 Gitee 的 `X-Gitee-Event` |
| Gitee webhook 返回 401 Invalid token | Gitee 里填的密码与任务 `GiteePushTrigger.secretToken` 不一致：改 Gitee 密码或重跑 `gitee-webhook.groovy` |
| Gitee webhook 返回 500 | 手工构造的推送负载缺少 `project`/`sender` 等字段；用 Gitee 后台“测试”或真实 push 触发即可 |

## 维护建议

- 产物未签名，Windows SmartScreen 会提示；如需签名可在 `package-windows.sh` 之后加签名步骤。
- 保留策略在 `Jenkinsfile` 的 `buildDiscarder` 中调整（当前保留 15 次构建、10 份产物）。
- 本目录只覆盖 Windows x64 交叉编译；Linux/macOS 产物需要各自的构建机
  （Linux 还需安装系统依赖，macOS 必须 macOS 机器），可另建任务复用同样的版本号规则。
