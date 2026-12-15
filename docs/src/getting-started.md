---
title: Getting Started with Nginized
description: Get started with Nginized, the Chinese-first code editor focused on reviewing AI-assisted output and verifying changes locally.
---

# Getting Started

Nginized is a community-maintained, Chinese-first code editor focused on reviewing AI-assisted output and verifying changes locally. It is a fork of [Zed](https://github.com/zed-industries/zed) and keeps the upstream editing core, language support, agent, collaboration, and remote-development foundations while adding review and local verification improvements.

The first-party interface defaults to Simplified Chinese. Prebuilt packages are currently available for Windows x64 as development prereleases; other supported platforms can be built from source. Nginized is not affiliated with or endorsed by Zed Industries.

> **Upstream services:** Accounts, collaboration, hosted AI models, and billing connect to services operated by Zed Industries. Where this manual links to pricing, account, or business pages, those services and terms are upstream Zed services, not Nginized-operated services.

## Quick Start

### 1. Install Nginized

On Windows x64, download the latest installer from [GitHub Releases](https://github.com/Ethan-Fung/nginiz-ed/releases) and run it. The installer is currently unsigned, so Windows SmartScreen may warn on first launch. See [Installation](./installation.md) for system requirements and source builds on macOS, Linux, and FreeBSD.

### 2. Open a Project

Open a folder from the command line:

```sh
zed ~/projects/my-app
```

The command and executable names remain `zed` / `Zed.exe` for compatibility with existing scripts and extensions. You can also use `Cmd+O` (macOS) or `Ctrl+O` (Linux/Windows) to open a folder from within Nginized.

By default, new projects open in your current window's threads sidebar. To open in a new window instead, use `zed -n ~/projects/my-app` or press `Cmd+Enter` when selecting from Open Recent. See [Windows & Projects](./windows-and-projects.md) for more details.

### 3. Learn the Essential Commands

| Action          | macOS         | Linux/Windows  |
| --------------- | ------------- | -------------- |
| Command palette | `Cmd+Shift+P` | `Ctrl+Shift+P` |
| Go to file      | `Cmd+P`       | `Ctrl+P`       |
| Go to symbol    | `Cmd+Shift+O` | `Ctrl+Shift+O` |
| Find in project | `Cmd+Shift+F` | `Ctrl+Shift+F` |
| Toggle terminal | `` Ctrl+` ``  | `` Ctrl+` ``   |
| Open settings   | `Cmd+,`       | `Ctrl+,`       |

The [command palette](./command-palette.md) is the gateway to every action. If you forget a shortcut, search for the action there.

### 4. Try the Review Workflow

- Open a Markdown file and switch to the preview to zoom text, inspect local images, zoom or pan images in place, and drag the preview width handles when the preview is open alongside the source.
- Open an SVG file to preview it with a configurable backdrop and switch back to source when you need to edit the markup.
- Use **Find All References** to inspect results in a popup with a file list and a read-only preview.
- Open the Project Panel and try single-click to select and double-click to open, or configure single-click open in settings.

### 5. Configure Your Editor

Open the Settings Editor with `Cmd+,` (macOS) or `Ctrl+,` (Linux/Windows). Search for any setting and change it directly.

Common first changes:

- **Theme**: Press `Cmd+K Cmd+T` (macOS) or `Ctrl+K Ctrl+T` (Linux/Windows) to open the theme selector.
- **Font**: Search for [`buffer_font_family`](./reference/all-settings.md#buffer-font-family) in Settings.
- **Format on save**: Search for `format_on_save` and set it to `on`.
- **Interface language**: Nginized starts in Simplified Chinese; interface language and translation behavior are inherited from upstream localization settings.

### 6. Set Up Your Language

Nginized includes built-in support for many languages. For others, install an extension:

1. Open Extensions with `Cmd+Shift+X` (macOS) or `Ctrl+Shift+X` (Linux/Windows).
2. Search for your language.
3. Click Install.

Nginized keeps the upstream extension API and built-in extensions, but third-party extension compatibility is not independently guaranteed for this fork. See [Languages](./languages.md) and [Extensions](./extensions.md).

### 7. Run and Debug Locally

Nginized adds typed run configurations for generic commands, npm, and Spring Boot projects, with optional pre-launch builds. Open the Run window to start, stop, and rerun instances in separate tabs, and bind run or debug controls to scenarios in `.zed/debug.json` for Java debugging. See [Running & Testing](./running-testing.md) and [Debugger](./debugger.md).

### 8. Try AI Features

Nginized inherits the upstream agent and AI integration. Open the Agent Panel with `Cmd+Shift+A` (macOS) or `Ctrl+Shift+A` (Linux/Windows) to start a conversation, or use `Cmd+Enter` / `Ctrl+Enter` for inline assistance. You can configure your own model providers or use upstream Zed-hosted models and accounts where available. See [AI Overview](./ai/overview.md) and [Authentication](./authentication.md).

## Coming from Another Editor?

We have dedicated guides for switching from other editors:

- [VS Code](./migrate/vs-code.md) — Import settings, map keybindings, find equivalent features
- [IntelliJ IDEA](./migrate/intellij.md) — Adapt to Nginized's approach to navigation and refactoring
- [PyCharm](./migrate/pycharm.md) — Set up Python development in Nginized
- [WebStorm](./migrate/webstorm.md) — Configure JavaScript/TypeScript workflows
- [RustRover](./migrate/rustrover.md) — Rust development in Nginized

You can also enable familiar editing modes:

- **Vim**: Enable `vim_mode` in settings. See [Vim Mode](./vim.md).
- **Helix**: Enable `helix_mode` in settings. See [Helix Mode](./helix.md).

## Get Involved

Nginized is open source under GPL-3.0-or-later with Apache-2.0 components where marked.

- [Project README](https://github.com/Ethan-Fung/nginiz-ed/blob/main/README.md) — overview, installation, and upstream attribution
- [Roadmap](https://github.com/Ethan-Fung/nginiz-ed/blob/main/RoadMap.md) — product direction and open questions (Simplified Chinese)
- [Contributing guide](https://github.com/Ethan-Fung/nginiz-ed/blob/main/CONTRIBUTING.md) — development setup and pull request process
- [Code of Conduct](https://github.com/Ethan-Fung/nginiz-ed/blob/main/CODE_OF_CONDUCT.md)
- [GitHub Releases](https://github.com/Ethan-Fung/nginiz-ed/releases) — downloadable builds and release notes

The public issue tracker and GitHub Discussions are not enabled yet. Until a public feedback channel is available, contact the maintainer through GitHub ([@Ethan-Fung](https://github.com/Ethan-Fung)). Report security issues privately as described in [SECURITY.md](https://github.com/Ethan-Fung/nginiz-ed/blob/main/SECURITY.md).
