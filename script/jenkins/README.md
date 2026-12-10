# Jenkins：nginiz-ed-dev 推送自动构建 Windows x64 并发布

本目录把现有的交叉编译脚本（`script/windows-cross/`）接到 Jenkins 上：
`nginiz-ed-dev` 有新提交后自动构建 Windows 11 x64 产物，按版本号重命名、
生成校验和，归档到构建页；可选上传到 GitHub Release。

## 流水线做什么

```text
push to nginiz-ed-dev
        │  （Jenkins 轮询 GitHub，约 1–2 分钟内发现新提交）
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

`新建任务 → 名称 nginiz-ed-windows-x64 → Pipeline`

- `Pipeline → Definition`：`Pipeline script from SCM`
- `SCM`：`Git`
  - Repository URL：`https://github.com/Ethan-Fung/nginiz-ed.git`（公开仓库，无需凭据）
  - Branch Specifier：`*/nginiz-ed-dev`
  - 附加行为（推荐）：`Shallow clone`（depth 1，加快拉取）
- `Script Path`：`script/jenkins/Jenkinsfile`
- 保存。

首次保存后点一次“立即构建”以加载 `Jenkinsfile` 并应用其中的
`pollSCM('H/2 * * * *')` 轮询触发器；之后每次推送最多约 1–2 分钟自动触发。

## 触发方式：轮询 vs Webhook

**默认：SCM 轮询（当前可用）。** Jenkins 主动去 GitHub 查询
`nginiz-ed-dev` 的新提交，不要求 Jenkins 有公网地址。代价是有 1–2 分钟延迟，
且构建是“发现新提交”而不是“收到推送事件”。

**真正的 GitHub push webhook（需要公网入口）。** 当前这台机器的公网出口
（219.128.23.134）只把 17886 端口映射进来，Jenkins 的 3366 端口没有暴露，
所以 GitHub 无法回调。要让 webhook 生效，需要任选其一：

- 在路由器上增加端口映射：外网端口 → `192.168.100.180:3366`；
- 或其他方式让 `https://<域名>/` 反代到 Jenkins 3366（nginx 在 17886 上只代理了
  ext-platform 应用，没有 Jenkins 的 location）；
- 或使用内网穿透（frp / cloudflared / ngrok）把 3366 映射到一个稳定地址上。

打通之后：

1. `Jenkinsfile` 的 `triggers` 块改成（或同时保留）
   `githubPush()`，并在任务配置里勾选 `GitHub hook trigger for GITScm polling`；
2. GitHub 仓库 `Settings → Webhooks → Add webhook`
   - Payload URL：`http://<公网地址>/github-webhook/`
   - Content type：`application/json`
   - Secret：自定义一段随机串（可在 Jenkins 全局安全配置中校验）
   - 事件：`Just the push event`，目标分支 `nginiz-ed-dev`
3. 安全提醒：把 Jenkins 暴露到公网前，至少要启用 HTTPS、强口令/2FA，
   并考虑只放行 `/github-webhook/` 路径或加来源 IP 白名单。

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

## 维护建议

- 产物未签名，Windows SmartScreen 会提示；如需签名可在 `package-windows.sh` 之后加签名步骤。
- 保留策略在 `Jenkinsfile` 的 `buildDiscarder` 中调整（当前保留 15 次构建、10 份产物）。
- 本目录只覆盖 Windows x64 交叉编译；Linux/macOS 产物需要各自的构建机
  （Linux 还需安装系统依赖，macOS 必须 macOS 机器），可另建任务复用同样的版本号规则。
