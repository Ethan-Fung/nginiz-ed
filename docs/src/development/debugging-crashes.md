---
title: Debugging Crashes
description: "Guide to debugging Nginized crashes locally, collecting minidumps, and using a debugger."
---

# Debugging Crashes

When Nginized panics or crashes, it sends a message to a sidecar process that inspects the editor's memory and creates a [minidump](https://chromium.googlesource.com/breakpad/breakpad/+/master/docs/getting_started_with_breakpad.md#the-minidump-file-format) in `~/Library/Logs/Zed` or `$XDG_DATA_HOME/zed/logs`. You can use this minidump to generate backtraces for all thread stacks.

> **Crash reporting is inherited from upstream.** Crash reporting and telemetry are inherited from upstream Zed. If telemetry is enabled, reports may be uploaded to upstream Zed Industries infrastructure when the app restarts. Nginized is a community fork and does not operate upstream Sentry projects or staff-only Slack channels. A report sent to upstream infrastructure is not guaranteed to reach Nginized maintainers; describe the crash and include redacted diagnostics when contacting the maintainer through GitHub.

Crash reports are hard to read without spans or symbol information. You can analyze them locally if you have the matching source and an unstripped binary or separate symbols file for the build. For a local minidump:

```sh
zstd -d ~/.local/share/zed/<uuid>.dmp -o minidump.dmp
minidump-stackwalk minidump.dmp
```

Alongside the minidump in the logs directory, you should also see a `<uuid>.json` file with metadata such as the panic message, span, and system specs. The file may contain local paths or source excerpts; review it before sharing.

For released macOS builds, debug symbols are archived by the upstream release pipeline and released binaries are stripped. To symbolicate a sample from a released build, you need the matching `zed.dwarf`; without access to the upstream symbol store, build with debug info or reproduce with a local debug build. See [Sampling released builds](./macos.md#sampling-released-builds) for the sample steps.

## Using a Debugger

If you can reproduce the crash consistently, use a debugger to inspect program state at the crash point.

For setup details, see [Using a debugger](./debuggers.md#debugging-panics-and-crashes).
