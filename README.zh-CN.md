# Nginized

[English](./README.md) | **简体中文**

[![最新发布](https://img.shields.io/github/v/release/Ethan-Fung/nginiz-ed?include_prereleases&label=release&color=orange)](https://github.com/Ethan-Fung/nginiz-ed/releases)
[![平台](https://img.shields.io/badge/platform-Windows%20x64%20%28prebuilt%29-0078D4)](https://github.com/Ethan-Fung/nginiz-ed/releases)
[![许可证](https://img.shields.io/badge/license-GPL--3.0--or--later%20%7C%20Apache--2.0-blue)](./LICENSE-GPL)

Nginized 是一款由社区维护、中文优先的代码编辑器，专注于审阅 AI 辅助产出的内容，并在本地亲自验证改动。它派生自开源编辑器 [Zed](https://github.com/zed-industries/zed)，围绕一套实用的桌面工作流持续改造：在同一处读文档、看图、审代码，并直接构建、运行和调试项目，减少在工具之间来回切换。

第一方界面默认使用简体中文。目前预构建安装包面向 Windows x64，其他受代码库支持的平台可从源码构建。Nginized 是独立的社区项目，与 Zed Industries 不存在隶属或背书关系。

## 主要特性

Nginized 继承上游的编辑核心、语言服务器、代理、协作与远程开发基础能力，并针对“审阅 → 验证”工作流补强了以下体验：

- **就地审阅** —— Markdown 预览支持文字缩放、本地图片、图片原位缩放与平移，以及可拖动的预览栏宽；SVG 预览支持可配置的底板，并可快速切回源码。
- **不离开编辑器查看引用** —— “查找所有用法”以弹窗列出文件与只读预览，方便逐个核对结果。
- **按习惯配置项目面板** —— 默认单击选中、双击打开，也可切回单击打开。
- **本地运行与调试** —— 支持通用命令、npm 与 Spring Boot 的类型化运行配置，可在启动前自动构建；运行窗口按实例分标签展示；运行与调试控件可与 `.zed/debug.json` 中的场景绑定。
- **中文优先** —— 第一方用户界面文案默认本地化为简体中文，安装后即可使用中文界面。
- **签名更新** —— Windows 发布版本通过 GitHub Releases 分发，更新清单使用 Ed25519 签名。

## 安装

Nginized 的预构建安装包通过 [GitHub Releases](https://github.com/Ethan-Fung/nginiz-ed/releases) 分发。当前可下载的是 Windows x64 的开发版预发布构建；正式版（stable 通道）发布后也会出现在同一页面。

1. 打开 [GitHub Releases](https://github.com/Ethan-Fung/nginiz-ed/releases)，下载最新的 `nginiz-ed-<version>-windows-x64-setup.exe`。
2. 运行安装程序。安装按当前用户进行，不需要管理员权限。
3. 首次手动安装完成后，Nginized 可按所选更新通道（开发版或正式版）自动更新。

> **注意：** Windows 安装程序尚未做 Authenticode 签名，首次运行时 Microsoft Defender SmartScreen 可能给出提示。更新清单独自使用 Ed25519 签名校验。

Homebrew、winget、`zed.dev/download` 以及 `zed.dev` 上的安装脚本分发的是上游 Zed，不是 Nginized。Nginized 目前没有面向 macOS 或 Linux 的官方预构建安装包。

更多信息（包括系统要求与源码构建方式）见[安装指南](./docs/src/installation.md)，更新通道的行为见[更新指南](./docs/src/update.md)。

## 从源码构建

Nginized 使用 Rust（版本由 `rust-toolchain.toml` 固定）和 Cargo 工作区。各平台的依赖准备步骤见开发指南：

- [在 Windows 上构建](./docs/src/development/windows.md)
- [在 macOS 上构建](./docs/src/development/macos.md)
- [在 Linux 上构建](./docs/src/development/linux.md)
- [在 FreeBSD 上构建](./docs/src/development/freebsd.md)

在仓库根目录，一次常规的本地构建流程为：

```sh
git clone https://github.com/Ethan-Fung/nginiz-ed.git
cd nginiz-ed
cargo run -p zed
```

为兼容上游构建体系与既有安装路径，Cargo 包名和二进制名仍为 `zed`。运行单个 crate 的测试可使用 `cargo test -p <crate>`。

## 文档

- [用户文档](./docs/src/SUMMARY.md) —— 英文 mdBook 手册，覆盖编辑、审阅与预览、运行与调试、语言支持、扩展、自定义和参考手册。
- [路线图](./RoadMap.md) —— 产品方向与待探索问题。
- [文档贡献指南](./docs/README.md) —— 如何在本地构建和预览文档站。
- [发布说明](https://github.com/Ethan-Fung/nginiz-ed/releases) —— 随每个版本发布。

## 参与贡献

欢迎贡献代码、文档和反馈。提交 Pull Request 前请先阅读 [CONTRIBUTING.md](./CONTRIBUTING.md)，并遵守[行为准则](./CODE_OF_CONDUCT.md)。

日常开发主要在 `nginiz-ed-dev` 分支进行，稳定版发布时再由维护者合并到 `main`。Nginized 会定期同步上游 Zed，请尽量让改动聚焦，并在 Pull Request 中说明兼容性取舍。

> **项目状态：** 公开的 Issue 跟踪器和 GitHub Discussions 尚未启用，仓库也尚未公布专用的安全邮箱。如需联系维护者，可在草稿 Pull Request 或现有的 GitHub 讨论串中提及 [@Ethan-Fung](https://github.com/Ethan-Fung)。报告安全问题时请遵循 [SECURITY.md](./SECURITY.md)，不要在公开消息中披露漏洞细节。

## 安全报告

请遵循 [SECURITY.md](./SECURITY.md) 私下报告安全问题，不要在公开 Pull Request 或公开讨论串中披露漏洞细节。

## 许可证

Nginized 的源代码主要以 GPL-3.0-or-later 许可发布，标注为 Apache-2.0 的部分除外。详见 [LICENSE-GPL](./LICENSE-GPL) 与 [LICENSE-APACHE](./LICENSE-APACHE)。第三方依赖和上游代码仍遵循各自的许可证与声明；Zed Industries 的上游法律文件见 [legal](./legal)。

## 命名与上游归属

Nginized 派生自 [Zed](https://github.com/zed-industries/zed)，后者由 Zed Industries 及其贡献者开发。感谢上游维护者与社区的持续工作。上游版权、许可证声明与法律文本均予保留。

为了不破坏既有安装、配置文件、脚本和扩展，以下标识有意沿用上游名称：

- `zed` 命令、`Zed.exe`、`Zed.log` 等二进制或文件名
- `.zed/` 项目配置目录、`zed::` 动作命名空间与 `ZED_*` 环境变量
- `zed`、`zed_extension_api` 等 Cargo 包名和 crate 名

文档中提及的 Zed Industries 服务与商标（包括 Zed AI、Zed Pro、Zed Business、Zed Agent 与 Zed-hosted models 等）归 Zed Industries 所有，适用其自身的条款。Nginized 不由 Zed Industries 运营，也不受其赞助。
