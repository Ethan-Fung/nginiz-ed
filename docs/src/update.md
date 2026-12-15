---
title: Update Nginized
description: Nginized Windows builds update from signed GitHub Releases manifests. Learn about development and stable channels and how to check your version.
---

# Update Nginized

Prebuilt Windows builds of Nginized are designed to keep themselves up to date from [GitHub Releases](https://github.com/Ethan-Fung/nginiz-ed/releases). Updates are delivered as signed manifests over the GitHub release source; source builds are updated by pulling the repository and rebuilding.

## Auto-updates

By default, Nginized checks for updates and applies a downloaded update when you restart the app. When an update is ready, the title bar or update notification offers a restart action. You can also check for updates from the application menu.

The release pipeline has two channels:

- **Development (`dev`)** — prerelease development builds. Development installers default to this channel, and it is the channel currently published on GitHub Releases.
- **Stable (`stable`)** — stable builds when published. Stable installers default to this channel.

You can switch channels from the Nginized application menu using the development or stable update-channel items. Switching from a newer development build to stable may ask you to confirm the downgrade and data-compatibility risk; cancel if you want to keep the current channel. A build only updates automatically when the same channel has a newer build number.

Every downloaded update manifest is verified with Ed25519 before the installer size and SHA-256 are checked. If verification fails, the update is not applied. Update helpers and logs may live under the install directory's `tools` folder; report repeated failures through the project's available contact channel.

## How to Check Your Current Version

Open the Command Palette (`Cmd+Shift+P` on macOS, `Ctrl+Shift+P` on Linux/Windows), type and select {#action zed::About}. The About window shows the version and channel information. The `zed --version` command also prints the version banner, using `Nginized` as the display name.

## How to Control Update Behavior

To turn off automatic update checks, open the Settings Editor (`Cmd+,` on macOS, `Ctrl+,` on Linux/Windows) and find `Auto Update` under General Settings. You can still check manually from the application menu.

## Manual Reinstall or Recovery

If automatic update fails, download the latest installer from [GitHub Releases](https://github.com/Ethan-Fung/nginiz-ed/releases) and run it. The installer uses the same application identity as earlier versions, so it upgrades an existing installation in place while keeping your settings and extensions.

Windows installers are not yet Authenticode-signed. A SmartScreen warning on a manual install does not mean the update manifest failed verification; the two checks are separate. Only install files downloaded from the official repository's releases page.

## Source Builds

Source builds do not use the Windows installer updater. Pull the latest changes, rebuild with Cargo, and restart the editor. Rust toolchain and platform guidance are in the [development guides](./development.md).
