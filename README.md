> [!IMPORTANT]
> Remove this line to confirm you've reviewed this PR before submitting.

# Nginized

**English** | [简体中文](./README.zh-CN.md)

[![Latest release](https://img.shields.io/github/v/release/Ethan-Fung/nginiz-ed?include_prereleases&label=release&color=orange)](https://github.com/Ethan-Fung/nginiz-ed/releases)
[![Platform](https://img.shields.io/badge/platform-Windows%20x64%20%28prebuilt%29-0078D4)](https://github.com/Ethan-Fung/nginiz-ed/releases)
[![License](https://img.shields.io/badge/license-GPL--3.0--or--later%20%7C%20Apache--2.0-blue)](./LICENSE-GPL)

Nginized is a community-maintained, Chinese-first code editor focused on reviewing AI-assisted output and verifying changes locally. It is a fork of [Zed](https://github.com/zed-industries/zed), shaped around a practical desktop workflow for reading documents and diagrams, reviewing code, and running or debugging projects without switching tools.

The first-party interface defaults to Simplified Chinese. Prebuilt packages currently target Windows x64, with source builds available for the platforms supported by the codebase. Nginized is an independent community project and is not affiliated with or endorsed by Zed Industries.

## Features

Nginized keeps the upstream editing, language-server, agent, collaboration, and remote-development foundation, and adds workflow-focused changes:

- **Human-computer interaction built for daily review and verification** — In the Project Panel, single-click selects and double-click opens by default, with an option to restore single-click open; Ctrl/Cmd-click multi-select, Shift range selection, drag, context menus, and keyboard navigation keep their familiar behavior. Find All References opens a file list beside a read-only preview: click a file to preview it, double-click or press `Enter` to open it at the use, use `↑`/`↓` to switch files, and press `Esc` to dismiss. Top-bar run controls reflect live state, and each running instance has its own tab in the Run window, whose toolbar provides stop, rerun, clear, scroll-to-end, timestamp, and close-others/all actions.
- **Interface optimization** — Markdown preview supports overall text zoom (`Ctrl+=` / `Ctrl+-` / `Ctrl+0`), local images, in-place image zoom and left-drag panning, plus draggable reading-width handles that stay hidden until the pointer approaches. SVG files open in preview by default with a configurable backdrop and a switch back to source. The IDEA-style run configuration dialog groups entries by type with theme-foreground type icons and normal foreground labels for readability; unsaved edits are tracked, Apply is enabled only when something changed, and clicking outside the dialog does not discard your work.
- **Run and debug locally** — Typed run configurations for generic commands, npm, and Spring Boot projects, including optional pre-launch builds; run and debug controls bound to scenarios in `.zed/debug.json`.
- **Chinese-first by default** — First-party user-facing copy is localized to Simplified Chinese and the UI starts in Chinese.

## Installation

Prebuilt Nginized packages are distributed through [GitHub Releases](https://github.com/Ethan-Fung/nginiz-ed/releases). Available builds are currently prerelease Windows x64 development builds; stable channel packages appear on the same Releases page when published.

1. Open [GitHub Releases](https://github.com/Ethan-Fung/nginiz-ed/releases) and download the latest `nginiz-ed-<version>-windows-x64-setup.exe` asset.
2. Run the installer. It installs per user, so administrator rights are not required.
3. After the first manual installation, Nginized can update itself from the selected update channel (development or stable).

> **Note:** Windows installers are not yet Authenticode-signed, so Microsoft Defender SmartScreen may warn on first launch. Update manifests are signed separately with Ed25519.

Homebrew, winget, `zed.dev/download`, and the install script on `zed.dev` distribute upstream Zed, not Nginized. Nginized does not currently publish official prebuilt packages for macOS or Linux.

See the [installation guide](./docs/src/installation.md) for details, including system requirements and source-build options, and the [update guide](./docs/src/update.md) for channel behavior.

## Build from Source

Nginized uses Rust, pinned by `rust-toolchain.toml`, and a Cargo workspace. Platform-specific prerequisites are covered in the development guides:

- [Building for Windows](./docs/src/development/windows.md)
- [Building for macOS](./docs/src/development/macos.md)
- [Building for Linux](./docs/src/development/linux.md)
- [Building for FreeBSD](./docs/src/development/freebsd.md)

A typical local build from the repository root is:

```sh
git clone https://github.com/Ethan-Fung/nginiz-ed.git
cd nginiz-ed
cargo run -p zed
```

The package and binary names remain `zed` for compatibility with the upstream build system and existing installation paths. Use `cargo test -p <crate>` for a focused test run.

## Documentation

- [User documentation](./docs/src/SUMMARY.md) — the English mdBook manual covering editing, review and preview, running and debugging, languages, extensions, customization, and reference material.
- [Roadmap](./RoadMap.md) — product direction and open questions (Simplified Chinese).
- [Documentation contributor guide](./docs/README.md) — how to build and preview the docs locally.
- [Release notes](https://github.com/Ethan-Fung/nginiz-ed/releases) — published with each release.

## Contributing

Contributions are welcome. Read [CONTRIBUTING.md](./CONTRIBUTING.md) before opening a pull request, and follow the [Code of Conduct](./CODE_OF_CONDUCT.md).

Development work generally happens on the `nginiz-ed-dev` branch, which is merged into `main` for stable releases. Nginized regularly syncs with upstream Zed, so keep changes focused and describe any compatibility trade-offs in your pull request.

> **Project status:** The public issue tracker and GitHub Discussions are not enabled yet, and no dedicated security email is published. To reach the maintainer, mention [@Ethan-Fung](https://github.com/Ethan-Fung) in a draft pull request or an existing GitHub conversation. For security reports, follow [SECURITY.md](./SECURITY.md) and do not include vulnerability details in public messages.

## Security

Please follow [SECURITY.md](./SECURITY.md) and report vulnerabilities privately instead of opening a public pull request or disclosing details in a public thread.

## License

Nginized's source code is licensed primarily under GPL-3.0-or-later, with Apache-2.0 components where marked. See [LICENSE-GPL](./LICENSE-GPL) and [LICENSE-APACHE](./LICENSE-APACHE). Third-party dependencies and upstream code remain under their respective licenses and notices; see [legal](./legal) for the upstream Zed Industries legal documents.

## Naming and Upstream Attribution

Nginized is derived from [Zed](https://github.com/zed-industries/zed), developed by Zed Industries and its contributors. We are grateful to the upstream maintainers and community. Upstream copyright, license notices, and legal texts are retained.

To keep existing installations, configuration files, scripts, and extensions working, the following identifiers intentionally keep their upstream names:

- The `zed` command, `Zed.exe`, `Zed.log`, and other binary or file names
- The `.zed/` project configuration folder, `zed::` action namespaces, and `ZED_*` environment variables
- Cargo package and crate names such as `zed` and `zed_extension_api`

Zed Industries services and trademarks mentioned in the documentation — including Zed AI, Zed Pro, Zed Business, Zed Agent, and Zed-hosted models — remain the property of Zed Industries and are governed by their own terms. Nginized is not operated by or sponsored by Zed Industries.
