---
title: Troubleshooting Nginized
description: "Common issues and solutions for Nginized, including version information, logs, profiling, startup databases, language servers, and agent errors."
---

# Troubleshooting

This guide covers common troubleshooting techniques for Nginized. Some issues you can resolve yourself with the information here; for others, gather the right logs, profile, and reproduction steps before asking for help.

> **Note:** To open the [command palette](./command-palette.md), use `Cmd+Shift+P` on macOS or `Ctrl+Shift+P` on Windows/Linux.

## Retrieve Nginized and System Information

When asking for help, include your Nginized version and system specifications. These actions in the command palette collect the details:

- {#action zed::About}: View the Nginized version number.
- {#action zed::CopySystemSpecsIntoClipboard}: Copy the Nginized version, operating system version, and hardware specifications.
- {#action zed::CopyInstalledExtensionsIntoClipboard}: Copy a list of installed extensions and their versions.

The action namespace `zed::` remains unchanged for compatibility even though the UI displays the Nginized name.

## Nginized Log

The application log is often the first place to look. Review the most recent 1000 lines with the {#action zed::OpenLog} action from the command palette. To open the full file, use {#action zed::RevealLogInFileManager}.

Log files keep their upstream names and locations:

- macOS: `~/Library/Logs/Zed/Zed.log`
- Windows: `%LOCALAPPDATA%\Zed\logs\Zed.log`
- Linux: `~/.local/share/zed/logs/Zed.log` or under `$XDG_DATA_HOME`

To watch the log live while reproducing an issue:

```sh
tail -f ~/Library/Logs/Zed/Zed.log
```

Adjust the path for your platform. Logs may contain file paths, source excerpts, or service details. Review them for secrets such as API keys and tokens, and redact personal or sensitive information before sharing.

The public issue tracker and GitHub Discussions are not enabled yet. Until a public reporting channel exists, contact the maintainer through GitHub ([@Ethan-Fung](https://github.com/Ethan-Fung)) and describe the problem with your redacted diagnostics. Report security issues privately as described in [SECURITY.md](https://github.com/Ethan-Fung/nginiz-ed/blob/main/SECURITY.md).

## Performance Issues (Profiling)

If Nginized hitches, hangs, or becomes unresponsive, a performance profile helps identify where time is spent.

### macOS

Xcode Instruments comes with [Xcode](https://apps.apple.com/us/app/xcode/id497799835) and is the standard profiling tool on macOS.

1. With Nginized running, open Instruments.
2. Select `Time Profiler` as the profiling template.
3. In the Time Profiler configuration, set the target to the running Nginized process (`Zed` may be the process name).
4. Start recording, perform the action that causes the performance issue, then stop recording.
5. Save the trace, compress it into a zip archive if you need to share it, and keep it with your reproduction notes.

For Windows, use the Windows Performance Recorder or your GPU vendor's profiling tools; for Linux, `perf` or the distribution's system profiler can capture CPU traces. Include the capture method and Nginized version with any profile you share.

## Startup and Workspace Issues

Nginized creates local SQLite databases for workspace and project state. They store open tabs and panes, scroll positions, recent projects, and similar state. Locations:

- macOS: `~/Library/Application Support/Zed/db`
- Linux and FreeBSD: `~/.local/share/zed/db` (or under `XDG_DATA_HOME` / `FLATPAK_XDG_DATA_HOME`)
- Windows: `%LOCALAPPDATA%\Zed\db`

Database filenames use inherited channel names such as `0-stable`, `0-preview`, `0-nightly`, and `0-dev`.

In rare cases a workspace database becomes corrupted and prevents Nginized from starting. To test whether startup is database-related:

1. Quit Nginized completely.
2. Back up, then temporarily move the relevant channel database file out of the database folder.
3. Start Nginized again.

> **Note:** Starting with the database removed creates a fresh database. Recent projects, open tabs, and similar workspace state reset. Your source files are not affected.

If the problem persists with a fresh database, restore your backup if you need the old workspace state, then report the startup details with your logs.

## Language Server Issues

For stale diagnostics or trouble jumping to definitions, restart the language server with {#action editor::RestartLanguageServer} from the command palette. This often resolves transient language-server problems. If an extension-provided language server fails repeatedly, check the log for that server's startup errors and confirm the toolchain it needs is installed.

## Agent Error Messages

### "Max tokens reached"

This error appears when the agent's response exceeds the model's maximum token limit. Common causes:

- The agent generates an extremely long response.
- The conversation context plus the response exceeds the model's capacity.
- Tool outputs are large and consume the available token budget.

To resolve it:

1. Start a new thread to reduce context size.
2. Use a model with a larger token limit in AI settings.
3. Break the request into smaller, focused tasks.
4. Clear tool outputs or previous messages using the thread controls.

The token limit varies by model; check your model provider's documentation for specific limits. Nginized inherits upstream agent behavior, and upstream services such as Zed-hosted models remain subject to Zed Industries' terms and availability.
