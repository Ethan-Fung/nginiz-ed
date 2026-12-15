# Contributing to Nginized

Thank you for helping improve Nginized. This guide explains how to report problems, propose changes, set up a development build, and submit a pull request.

Nginized is a community-maintained fork of [Zed](https://github.com/zed-industries/zed). We track the upstream project regularly, so focused changes that are easy to review and rebase are the most helpful.

## Ways to Contribute

- **Report a bug or share feedback.** The public issue tracker and GitHub Discussions are not enabled yet, and no dedicated feedback inbox is published. Until a public channel is available, mention the maintainer ([@Ethan-Fung](https://github.com/Ethan-Fung)) in a draft pull request or an existing GitHub conversation, or use the contact route explained in the [README](./README.md#contributing) project-status note. Include your Nginized version, operating system, reproduction steps, and relevant logs with secrets removed. For security issues, follow [SECURITY.md](./SECURITY.md) instead and do not post vulnerability details publicly.
- **Improve documentation.** User-facing documentation lives in [docs/src](./docs/src/SUMMARY.md). See [docs/README.md](./docs/README.md) for local build and formatting instructions.
- **Submit code.** Small fixes and well-scoped improvements can go directly to a pull request. For larger features, refactors, or changes to the extension API, contact the maintainer before investing significant time so we can agree on scope and direction.
- **Suggest roadmap input.** Read [RoadMap.md](./RoadMap.md) first. Direction decisions remain with the maintainer, and evidence from real workflows is more useful than a long feature list.

## Before You Start

- Keep each pull request focused on one problem. Separate unrelated refactors, formatting changes, and behavior changes.
- Nginized tracks upstream Zed. Avoid rewriting upstream code that is unrelated to your change, because every local diff adds future sync cost.
- Keep compatibility identifiers intact. The product is called **Nginized**, but the `zed` command, `Zed.exe`, `.zed/` configuration folders, `zed::` action namespaces, `ZED_*` environment variables, Cargo crate names, and upstream service names are intentionally retained. Do not rename them as part of a documentation or UI copy change.
- By participating, you agree to follow the [Code of Conduct](./CODE_OF_CONDUCT.md).

## Development Setup

Nginized uses Rust, pinned by `rust-toolchain.toml`, in a Cargo workspace. Follow the platform guide for your build environment:

- [Building for Windows](./docs/src/development/windows.md)
- [Building for macOS](./docs/src/development/macos.md)
- [Building for Linux](./docs/src/development/linux.md)
- [Building for FreeBSD](./docs/src/development/freebsd.md)

Clone your fork of `https://github.com/Ethan-Fung/nginiz-ed` and build from the repository root:

```sh
cargo run -p zed
```

From a clean checkout you can also build the editor package with `cargo build -p zed`.

### Tests and Checks

- Run focused tests with `cargo test -p <crate>`. The full workspace test suite is large; prefer the crates affected by your change.
- Format Rust code with `cargo fmt`.
- Run `./script/clippy` (Linux, macOS, Git Bash) or `./script/clippy.ps1` (Windows PowerShell) instead of invoking `cargo clippy` directly. The project lint script enables the repository's required checks and denies warnings.
- For documentation changes, follow the formatting and link checks in [docs/README.md](./docs/README.md).

### Working on Documentation

- User-facing pages live in `docs/src/` and are listed in `docs/src/SUMMARY.md`. Keep front matter, existing anchors, and mdBook directives such as `{#kb ...}` and `{#action ...}` valid.
- Developer documentation lives next to the code as README or design notes.
- `e-stack-docs/` and `docs/requirements/` record the project's engineering design and requirements history. Do not rewrite them as part of ordinary documentation or branding changes unless the change explicitly concerns those records.
- When documenting the product, use **Nginized** for self-references. Keep real commands, paths, and identifiers unchanged, and keep upstream names accurate for Zed Industries services such as Zed AI, Zed Pro, Zed Business, Zed Agent, and Zed-hosted models. See [README.md](./README.md#naming-and-upstream-attribution) for the naming policy.

### Branch and Pull Requests

- Day-to-day development lands on `nginiz-ed-dev`. Unless a maintainer asks otherwise, open pull requests against `nginiz-ed-dev`. Maintainers merge that branch into `main` for stable releases.
- Rebase on the latest `nginiz-ed-dev` before requesting review when practical.
- Open a draft pull request if you want early feedback on an approach.
- Do not include generated build artifacts, local credentials, or unrelated formatting sweeps in a pull request.

### AI-Assisted Contributions

AI coding tools are welcome when a human contributor understands, reviews, and stands behind the change. If a tool materially helped produce code, tests, or documentation:

- Review every changed line and remove unrelated generated changes.
- Run the relevant checks yourself and report what was actually verified.
- Disclose material AI assistance in the pull request description and explain any parts you could not verify.
- Do not submit unreviewed autonomous output or misrepresent test results.

The contributor who opens the pull request is responsible for its correctness, licensing, and conduct.

## Pull Request Checklist

- [ ] The change is focused and its motivation is clear.
- [ ] I reviewed my own diff for correctness, security, and compatibility.
- [ ] Relevant tests, build checks, or documentation checks were run and their results are reported.
- [ ] UI changes include before/after screenshots or a recording and follow the [UI/UX checklist](./docs/src/development/ui-checklist.md) where applicable.
- [ ] User-facing documentation is updated when behavior, settings, keybindings, or workflows change.
- [ ] Existing compatibility identifiers and upstream notices were not removed accidentally.
- [ ] The pull request description ends with a `Release Notes:` section:

```text
Release Notes:

- Added ... / Fixed ... / Improved ...
```

For documentation-only or other non-user-facing changes, use:

```text
Release Notes:

- N/A
```

## Review and Merging

Opening a pull request does not guarantee that it will be merged. Maintainers may ask for changes, defer a patch that does not fit the project's direction, or decline changes whose maintenance cost outweighs their benefit. Review happens on a best-effort basis; there is no guaranteed response time.

Once accepted, maintainers merge changes into `nginiz-ed-dev`. Stable releases are cut from `main`; do not expect every development change to appear in a stable release immediately.

## Security

Do not disclose suspected vulnerabilities in a public pull request or discussion. Follow [SECURITY.md](./SECURITY.md) to report them privately.

## License and Upstream Attribution

By contributing, you agree that your contributions are licensed under the project's existing licenses: GPL-3.0-or-later, with Apache-2.0 components where marked. See [LICENSE-GPL](./LICENSE-GPL) and [LICENSE-APACHE](./LICENSE-APACHE). Nginized is derived from Zed; upstream copyright, license notices, and attribution must be preserved.
