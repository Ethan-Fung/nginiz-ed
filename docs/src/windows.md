---
title: Nginized on Windows
description: Install, update, uninstall, and troubleshoot Nginized on Windows x64.
---

# Nginized on Windows

## Installing Nginized

Nginized's prebuilt packages are Windows x64 development builds published on [GitHub Releases](https://github.com/Ethan-Fung/nginiz-ed/releases). Download the latest `nginiz-ed-<version>-windows-x64-setup.exe` and run it.

The installer is per-user and currently not Authenticode-signed, so SmartScreen may show a warning on first launch. After the first manual installation, Nginized can update itself through its signed GitHub release channel. See [Installing Nginized](./installation.md) and [Update Nginized](./update.md).

To build Nginized for Windows from source, follow the [Windows development guide](./development/windows.md).

> **Other package managers:** `winget`, Chocolatey, or package feeds that distribute `Zed` install upstream Zed, not Nginized. Nginized does not currently publish those packages.

## Uninstall

- **Installed from the Nginized installer:** Open **Settings** → **Apps** → **Installed apps**, search for **Nginized**, and click Uninstall. You can also right-click Nginized in the Start menu and choose Uninstall.
- **Built from source:** Remove the build output or installation directory you created.

Settings and application data remain in legacy `Zed` folders under your user profile. See [Uninstall Nginized](./uninstall.md) for the paths and how to remove them safely.

## Remote Development (SSH and WSL)

Nginized inherits upstream remote development on Windows through both SSH and WSL. You can connect to remote servers over SSH or work with files inside WSL distributions from Nginized.

For setup and troubleshooting, see the [Remote Development documentation](./remote-development.md).

## Troubleshooting

### Nginized fails to start or shows a blank window

- Check that your hardware and Windows version meet the requirements in the [installation guide](./installation.md).
- Update your GPU driver from Intel, AMD, NVIDIA, or Qualcomm.
- Make sure hardware acceleration is enabled in Windows and not blocked by third-party software.
- Try launching with extensions or custom settings disabled to isolate conflicts.

### Terminal issues

If activation scripts do not run, update to the latest build and verify that your shell profile files are not exiting early. For Git operations, confirm Git Bash or PowerShell is available on `PATH`.

### SSH remoting problems

When prompted for credentials, use the graphical askpass dialog. If it does not appear, check for credential-manager conflicts and confirm that GUI prompts are not blocked by your terminal.

### Graphics issues

Nginized requires a DirectX 11 compatible GPU. If Nginized fails to open or renders poorly, check that your adapters and drivers meet the requirements:

1. Run `dxdiag`.
2. Open the **System** → **System Information** section and check the DirectX version and enabled display adapters.
3. Update the GPU vendor driver if the adapter is using a basic Microsoft driver.

If you run Nginized in a virtual machine, it uses the VM's emulated adapter. Nginized may work, but performance can be degraded.

### Logs and reporting

Use the command palette actions in [Troubleshooting](./troubleshooting.md) to open the log or copy system information. Remove secrets and personal data before sharing. The public issue tracker is not enabled yet; contact the maintainer through GitHub ([@Ethan-Fung](https://github.com/Ethan-Fung)) until a public report channel is available.
