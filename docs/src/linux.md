---
title: Nginized on Linux
description: Nginized does not currently publish official Linux packages. Build from source and learn about inherited Linux requirements and troubleshooting.
---

# Nginized on Linux

> **No official Linux package yet:** Nginized currently publishes prebuilt packages only for Windows x64. There is no Nginized install script or official Nginized package in distributions. Build Nginized from source with the [Linux development guide](./development/linux.md).

## Upstream Packages Are Not Nginized

The [upstream download page](https://zed.dev/download), `https://zed.dev/install.sh`, and distribution packages such as `zed`, `zed-git`, `zed-preview`, `zed-editor`, or `dev.zed.Zed` distribute **upstream Zed**. They do not include Nginized's local changes. Package names, binary names such as `zed`, desktop IDs such as `dev.zed.Zed`, and data folders under `~/.config/zed` and `~/.local/share/zed` are inherited upstream identifiers and remain unchanged for compatibility.

If you choose to use an upstream package instead of building Nginized, follow that package's own documentation and understand that it is not a Nginized release.

## Building Nginized on Linux

Follow the [Linux development guide](./development/linux.md) for Rust, system libraries, Vulkan drivers, and build commands. In general, inherited source builds require:

- A Vulkan 1.3 compatible GPU driver for rendering.
- A system-wide glibc on glibc-based distributions, or an appropriate compatibility setup on distributions such as NixOS.
- The desktop portals used by the upstream file chooser, URI handling, and secret storage integrations: `org.freedesktop.portal.FileChooser`, `org.freedesktop.portal.OpenURI`, and `org.freedesktop.portal.Secret` or `org.freedesktop.Secrets`.
- 64-bit x86_64 or AArch64 architecture. Other architectures and older enterprise distributions may require building additional upstream dependencies from source; consult the development guide and upstream build notes.

## Running a Source Build

After building, launch the editor from Cargo (`cargo run -p zed`) or install the built binary into a location on your `PATH`. Source builds do not receive the Windows installer's automatic updates; pull the repository and rebuild to update.

The CLI binary is still named `zed` for compatibility. Use `zed <path>` to open a folder or file if that binary is on your `PATH`.

## Uninstall

For a source build, quit Nginized and remove the binary, desktop entry, or installation directory you created, plus the build output if no longer needed. If you installed upstream Zed through a package manager, use that package manager's uninstall instructions; Nginized does not publish those packages.

User configuration and data may remain under `~/.config/zed`, `~/.local/share/zed`, and `~/.local/state/Zed` (or under `$XDG_CONFIG_HOME`, `$XDG_DATA_HOME`, and `$XDG_STATE_HOME`). Back up and remove them only if you want to discard Nginized or upstream Zed state stored there. See [Uninstall Nginized](./uninstall.md#macos-and-linux).

## Troubleshooting

### Rendering or startup problems

Confirm that your Vulkan driver is installed and working (`vulkaninfo` from the Vulkan tools can help), update graphics drivers, and try launching a source build from a terminal to capture startup errors. Nginized inherits upstream's Linux renderer and windowing requirements.

### Logs

Log files are written under `~/.local/share/zed/logs/Zed.log` (or under `$XDG_DATA_HOME`). Use the command palette actions described in [Troubleshooting](./troubleshooting.md) to open logs or copy system information. Review logs for secrets before sharing.

### Getting help

The public issue tracker and GitHub Discussions are not enabled yet. For client-side problems in a source build, collect the Nginized commit, distribution and version, graphics stack, reproduction steps, and redacted logs, then contact the maintainer through the [project README](https://github.com/Ethan-Fung/nginiz-ed/blob/main/README.md#contributing). For upstream packages, use the upstream package's support channels and note that they are not Nginized releases.
