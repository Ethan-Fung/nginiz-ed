---
title: Nginized on macOS
description: Nginized does not currently publish official macOS packages. Build from source and learn about inherited macOS behavior and troubleshooting.
---

# Nginized on macOS

> **No official macOS package yet:** Nginized currently publishes prebuilt packages only for Windows x64. There is no Nginized `.dmg`, Homebrew cask, or auto-updating macOS download. Build Nginized from source with the [macOS development guide](./development/macos.md).

## Upstream Packages Are Not Nginized

Upstream [Zed download pages](https://zed.dev/download), `brew install --cask zed`, `brew install --cask zed@preview`, and the commands on this page that reference `Zed.app` install or manage **upstream Zed**. They do not include Nginized's review, local-verification, or Chinese-first changes. Nginized keeps the compatibility identifiers `zed`, `Zed.app`-style bundle names, and legacy `Zed` data folders because it inherits the upstream application structure.

## System Requirements for Source Builds

Nginized inherits upstream's macOS requirements: macOS 12.0 (Monterey) or later on Intel or Apple Silicon Macs. Apple's End-of-Life dates do not necessarily match what the codebase can still run; see the [installation guide](./installation.md#macos) for the inherited compatibility summary. Metal is required for GPU-accelerated rendering.

## Installing the CLI

A source-built or upstream macOS app can install the `zed` command-line tool from the command palette using {#action cli::InstallCliBinary}, which writes a `zed` symlink into `/usr/local/bin`. If your account cannot write there, the command reports an error; add an alias or a symlink in a directory on your `PATH` instead. Example for an app installed in `/Applications`:

```sh
alias zed="/Applications/Zed.app/Contents/MacOS/cli"
```

Adjust the bundle path to match your build if it differs.

## Uninstall (Source Builds and Upstream Packages)

To remove a Nginized build you created, quit the app and delete the app bundle or binary and build directory you produced. To remove upstream Zed installed from a `.dmg`, drag upstream Zed from Applications to the Trash. To remove upstream Zed installed with Homebrew, run `brew uninstall --cask zed` (or `zed@preview`).

Nginized and upstream Zed store user data under inherited paths such as `~/Library/Application Support/Zed`, `~/Library/Caches/Zed`, `~/Library/Logs/Zed`, `~/Library/Saved Application State/dev.zed.Zed.savedState`, and `~/.config/zed`. See [Uninstall Nginized](./uninstall.md#macos-and-linux) before deleting them.

## Troubleshooting Source Builds and Inherited Behavior

### The app will not open or macOS reports it is damaged

A source-built or locally modified bundle may be blocked by Gatekeeper quarantine or code-signing checks. Verify that you downloaded or built it yourself. For a locally built app you trust, remove the quarantine attribute from that bundle, for example:

```sh
xattr -cr /Applications/Zed.app
```

Do not disable Gatekeeper globally, and do not run this against an app from an untrusted source.

### `zed` command not found

Confirm that the CLI symlink exists in `/usr/local/bin` or that your alias points to the actual bundle's `Contents/MacOS/cli` path. Open a new terminal after changing shell profiles.

### Cannot install the CLI

{#action cli::InstallCliBinary} writes a `zed` symlink to `/usr/local/bin`, which normally requires administrator privileges. If your account cannot create that symlink, use an alias in your shell configuration as shown above or create the symlink with administrator approval yourself.

### GPU or rendering issues

Nginized inherits upstream's Metal renderer. Update macOS and check for known rendering issues in the logs at `~/Library/Logs/Zed/Zed.log`. If you can reproduce a client-side issue in a source build, collect the log, macOS version, hardware details, and steps, then contact the maintainer through the [project README](https://github.com/Ethan-Fung/nginiz-ed/blob/main/README.md#contributing).

### High memory or CPU usage

Capture a sample or Instruments profile as described in [Troubleshooting](./troubleshooting.md#performance-issues-profiling), note whether the activity comes from the editor, a language server, or an extension host, and include the details with your report. Nginized does not currently provide an official macOS support channel; the public issue tracker is not enabled yet.
