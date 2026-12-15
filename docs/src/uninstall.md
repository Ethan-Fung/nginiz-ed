---
title: Uninstall Nginized
description: How to uninstall Nginized on Windows and how to remove source builds and inherited data folders on other platforms.
---

# Uninstall Nginized

## Windows

Nginized installs per user. To uninstall a prebuilt Windows installation:

1. Quit Nginized if it is running.
2. Open **Settings** → **Apps** → **Installed apps** (or **Apps & features** on Windows 10).
3. Search for **Nginized** and select **Uninstall**, then follow the prompts.
4. Alternatively, open the Start menu, right-click **Nginized**, and choose **Uninstall**.

The uninstaller removes the application installed under `%LOCALAPPDATA%\Programs\nginiz-ed`. If you built Nginized from source, remove the build output or installation directory you created instead.

### Removing User Data (Optional)

Nginized keeps the upstream storage identity so existing settings, extensions, databases, and sign-in state continue to work after the product display name changed. User data can therefore remain in legacy `Zed` folders after uninstall:

- `%APPDATA%\Zed` — settings, keymap, tasks, and related configuration
- `%LOCALAPPDATA%\Zed` — logs, databases, extensions, and caches

If you want a clean start and do not need to keep that data, quit Nginized and back up then delete those folders. Removing them resets your preferences, recent projects, open tabs, extension state, and login data. If you also use upstream Zed on the same account, those folders may be shared with it; delete them only if you understand that effect.

## macOS and Linux

Nginized does not currently publish official prebuilt packages for macOS or Linux. If you built Nginized from source, quit the app, remove the binary or app bundle you created, and delete the build output directory if you no longer need it.

Settings and application data use inherited upstream locations:

- macOS: `~/Library/Application Support/Zed`, `~/Library/Caches/Zed`, `~/Library/Logs/Zed`, `~/Library/Saved Application State/dev.zed.Zed.savedState`, and `~/.config/zed`
- Linux: `~/.config/zed`, `~/.local/share/zed`, and `~/.local/state/Zed`

Only delete these if you want to discard Nginized data and you are not relying on the same folders for an upstream Zed installation.

## Troubleshooting

- Make sure Nginized is completely quit before uninstalling or deleting data folders. Check Task Manager or Activity Monitor for a remaining `Zed` process.
- If you want to keep Nginized installed but reset your configuration, move or delete only the settings folder after backing it up instead of uninstalling the application.
- To report an uninstaller problem, gather the version, Windows version, and any error message, then contact the maintainer through GitHub ([@Ethan-Fung](https://github.com/Ethan-Fung)).
