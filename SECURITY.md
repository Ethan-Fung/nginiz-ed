# Security Policy

## Supported Versions

Nginized is under active development. Security fixes are prepared against the `nginiz-ed-dev` development branch and the latest published release. Prebuilt Windows packages published so far are development prereleases; older builds may not receive fixes once superseded.

| Version                                                                               | Security support                                       |
| ------------------------------------------------------------------------------------- | ------------------------------------------------------ |
| Latest release on [GitHub Releases](https://github.com/Ethan-Fung/nginiz-ed/releases) | Supported on a best-effort basis                       |
| `nginiz-ed-dev` branch tip                                                            | Supported for fixes that will ship in the next release |
| Older or repackaged builds                                                            | Not guaranteed                                         |

## Reporting a Vulnerability

Please report suspected vulnerabilities privately. Do not open a public pull request, post exploit details in a public thread, or attach credentials, signing keys, or personal data.

The public issue tracker and GitHub Discussions are not enabled yet, and this repository does not publish a monitored security email or private reporting inbox. To request a private reporting route, contact the maintainer on GitHub ([@Ethan-Fung](https://github.com/Ethan-Fung)) — for example by mentioning the maintainer in a minimal draft pull request or an existing GitHub conversation — and ask how to send a security report privately. Do not include vulnerability details, exploit code, credentials, signing keys, or personal data in that public message. If no private route can be arranged, keep the report private rather than disclosing it publicly.

A useful report includes:

- A description of the vulnerability and the affected component (for example the editor, extension host, updater, or installer).
- The Nginized version or commit you tested, and your operating system.
- Minimal reproduction steps or a proof of concept that avoids harming third parties.
- The potential impact and any suggested mitigation.
- Whether you plan to publish a write-up, and any disclosure timeline you propose.

## What to Expect

Once a report reaches the maintainer through the agreed private route, the maintainer will acknowledge it on a best-effort basis, may ask for clarification or a reproduction, and will coordinate a fix and disclosure when the report is confirmed. Response and fix times are not guaranteed; this is a community-maintained project.

Please give the maintainer a reasonable opportunity to investigate and release a fix before public disclosure. We will credit reporters in release notes when requested and appropriate.

## Scope

This policy covers the Nginized source code, installers, and release artifacts published from this repository. Issues in upstream Zed services, websites, accounts, hosted models, or billing are outside this project's control and should be reported to Zed Industries through its own security and support channels. Issues in third-party dependencies should be reported to the respective maintainers, with a note to Nginized if the project needs to update or mitigate its usage.

## Release Integrity

Nginized's release pipeline documentation states that update manifests are signed with Ed25519 and that the updater verifies the manifest signature before checking installer size and SHA-256. Windows installers are not yet Authenticode-signed. If you observe a signature verification failure, a checksum mismatch, or unexpected update behavior, stop and report it privately rather than bypassing the check.
