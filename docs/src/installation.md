---
title: Install Nginized - Windows x64 and Source Builds
description: Download Nginized Windows x64 development builds from GitHub Releases, or build Nginized from source on supported platforms.
---

# Installing Nginized

Nginized publishes prebuilt packages on [GitHub Releases](https://github.com/Ethan-Fung/nginiz-ed/releases). At present these are Windows x64 development prereleases. Stable-channel packages will appear on the same releases page when published. Other supported platforms can be built from source.

> **Upstream downloads are not Nginized.** Binaries from `zed.dev/download`, `zed.dev/install.sh`, Homebrew cask `zed`, winget packages such as `ZedIndustries.Zed`, and Linux distribution packages are upstream Zed packages. They are not maintained or published by the Nginized project.

## Windows (prebuilt)

Nginized currently ships a per-user Windows x64 installer named `nginiz-ed-<version>-windows-x64-setup.exe`.

1. Open [GitHub Releases](https://github.com/Ethan-Fung/nginiz-ed/releases) and download the latest Windows x64 setup executable.
2. Run the installer. It installs per user under `%LOCALAPPDATA%\Programs\nginiz-ed`, so administrator rights are not required.
3. Launch Nginized from the Start menu or the desktop shortcut created by the installer.

> **Note:** The Windows installer is not yet Authenticode-signed, so Microsoft Defender SmartScreen may warn on first run. After the first manual installation, Nginized can update itself using Ed25519-signed manifests from GitHub Releases; see [Update Nginized](./update.md).

### Windows requirements

- A 64-bit x64 edition of Windows 10 version 1903 or later, or Windows 11.
- A DirectX 11 capable GPU with a current NVIDIA, AMD, Intel, or Qualcomm driver. The Microsoft Basic Display Adapter is not supported.
- Arm64 Windows builds may be possible from source; they are not part of the current prebuilt release channel.

## macOS

Nginized does not currently publish official macOS packages. Build from source with the [macOS development guide](./development/macos.md).

The inherited codebase targets macOS 12.0 (Monterey) or later on Intel and Apple Silicon Macs. Homebrew commands on upstream pages install upstream Zed, not Nginized.

## Linux

Nginized does not currently publish official Linux packages or an installation script. Build from source with the [Linux development guide](./development/linux.md).

Source builds target x86_64 and AArch64 Linux systems with a Vulkan 1.3 capable driver and the desktop portals required by the upstream toolchain. Distribution packages listed on upstream pages are upstream Zed packages and are not tested as Nginized distributions.

## FreeBSD

There is no official prebuilt package. Follow the [FreeBSD development guide](./development/freebsd.md) to build from source.

## Build from Source

Use the platform guides for prerequisites, Rust toolchain setup, and build commands:

- [Building for Windows](./development/windows.md)
- [Building for macOS](./development/macos.md)
- [Building for Linux](./development/linux.md)
- [Building for FreeBSD](./development/freebsd.md)

Nginized uses the Rust version pinned in `rust-toolchain.toml`. A source checkout can be built and started from the repository root with `cargo run -p zed`. Source builds do not receive the Windows installer's automatic updates; update the checkout and rebuild instead.

## Web and Other Platforms

The web build is not supported as a distribution target at this time. For platforms not listed above, build from source or use upstream Zed if it supports your platform; upstream packages do not include Nginized's local changes.

## Next Steps

- [Update Nginized](./update.md)
- [Getting Started](./getting-started.md)
- [Troubleshooting](./troubleshooting.md)
