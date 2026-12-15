# nginiz-ed 发布流水线（Jenkins + GitHub Releases）

本目录把 `nginiz-ed-dev` 和 `main` 的 push 接成两条发布通道：

| Jenkins 任务     | 分支            | 通道            | 版本示例          | GitHub Release                                        |
| ---------------- | --------------- | --------------- | ----------------- | ----------------------------------------------------- |
| `nginiz-ed`      | `nginiz-ed-dev` | 开发版 `dev`    | `1.32.1-dev.42`   | tag `nginiz-dev-v1.32.1-dev.42`，prerelease           |
| `nginiz-ed-main` | `main`          | 正式版 `stable` | `1.32.1-stable.7` | tag `nginiz-stable-v1.32.1-stable.7`，Latest 正式发布 |

两个任务共用 `script/jenkins/Jenkinsfile`，但使用各自独立的 Jenkins workspace 与构建号。
GitHub webhook 触发为主，`pollSCM` 每两分钟兜底；Gitee 触发器不应再用于发布，避免重复构建。

## 构建与产物

1. `version.sh`：`基础版本 patch + 1` 后附加 `-dev.<BUILD_NUMBER>` 或 `-stable.<BUILD_NUMBER>`。
   同一版本通过 `ZED_APP_VERSION` 注入程序、安装器、清单、文件名与 Release tag。
2. `build-windows.sh` → `script/windows-cross/build.sh`：在旧 Linux 节点交叉编译，保留 Cargo 缓存。
   导出 `NGINIZ_CHANNEL`、`NGINIZ_DEFAULT_CHANNEL`、`NGINIZ_UPDATE_REPO`。
3. `package-windows.sh`：调用 `script/windows-installer/build-installer.sh`，在 Wine 的 Inno Setup 下生成
   按用户安装的 `nginiz-ed-<version>-windows-x64-setup.exe`（同一 AppId 兼容开发版/正式版）。
   同时生成 remote-server 包、`BUILD_INFO`、`nginiz-update.json`、`nginiz-update.json.sig`、`SHA256SUMS.txt`。
4. `publish-github-release.sh` → `publish-github-release.py`：先创建草稿，上传并核对所有资产，再发布。
   已正式发布的 Release 不可变；同一 tag 重跑会失败，不再覆盖资产。

## 签名

- 清单使用 Ed25519 签名；私钥只存在 Jenkins 节点，默认
  `~/.config/nginiz-release/ed25519.key.pem`（`0600`），可由 `NGINIZ_SIGNING_KEY` 或 Jenkins 凭据覆盖。
- 客户端内置对应公钥，验签清单后再校验安装器大小与 SHA-256。
- 首期未做 Windows Authenticode；首次手动安装可能出现 SmartScreen 提示。
- 私钥丢失后旧客户端无法信任新私钥签出的更新，必须手动重新安装；请离线安全备份私钥。

## 客户端通道选择

- 同一安装实例，设置持久化到数据库键 `nginiz-update-channel`。
- 未手动选择时：开发版安装包默认 `dev`，正式版安装包默认 `stable`；手动选择后保持。
- Nginized 菜单中：「Use Development Update Channel」/「Use Stable Update Channel」。当前版本的
  “Check for Updates” 也走 GitHub 更新源；原有 `auto_update` 设置仍控制后台自动检查。
- 同通道仅当 `build_number` 更大时自动更新。切换通道到 `stable` 会先弹出降级/数据兼容风险确认，
  取消则不切换；切到 `dev` 直接记录并检查。跨通道降级必须由用户明确确认，不在后台静默发生。
- 下载并验签后的安装器以 `/VERYSILENT /update=true /MERGETASKS=!desktopicon` 暂存到安装目录的
  `install` 子目录；点击重启或下次退出时由 `tools/auto_update_helper.exe` 替换并拉起新版，失败回滚。

## 首次上线

旧便携构建不含此更新源，需要手动安装一次首个 dev 安装包；之后可接收后续 dev 构建。
`main` 由维护者决定何时合并和推送，本流水线不会主动更新 `main`。

## 排错

- Jenkins 日志和归档：`dist/*` 全部上传 GitHub；`BUILD_INFO.txt` 记录通道、版本、tag、提交、时间。
- 客户端日志关键字：`Auto Update: checking GitHub`、`update manifest signature verification failed`、
  `installer SHA-256 mismatch`。
- 更新助手日志：安装目录 `tools/auto_update_helper.log`。
- 更新助手启动时必须能加载自身图标资源；交叉编译时由 `crates/auto_update_helper/build.rs`
  按目标平台嵌入 Windows 资源。若日志出现 `unable to load icon file`，先检查该构建脚本是否生效。
