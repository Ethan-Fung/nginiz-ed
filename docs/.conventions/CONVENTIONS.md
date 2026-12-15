# Nginized Documentation Conventions

This document records structural conventions for Nginized documentation: what to document, how to organize it, and how it relates to `docs/AGENTS.md`. Nginized is a community-maintained fork of Zed; see the repository `README.md` for the naming policy and upstream attribution.

## Product Naming and Attribution

- The product is **Nginized**. Use Nginized for self-references in titles, front matter, body copy, and community instructions.
- Keep real technical identifiers unchanged: `zed` command, `Zed.exe`, `Zed.log`, `.zed/` project config folders, `zed::` action namespaces, `ZED_*` environment variables, crate names such as `zed_extension_api`, and internal docs identifiers such as `zed-docs-preprocessor` / `zed-html`.
- Keep upstream proper names for services and organizations operated by Zed Industries: Zed Industries, Zed AI, Zed Pro, Zed Business, Zed Student, Zed VIP, Zed Agent, Zed Predictions, Zed-hosted models. When a page is mainly about an upstream service, state that clearly and keep the upstream wording accurate.
- Prefer relative links within `docs/src/` and links to the Nginized repository for project docs, releases, roadmap, and contribution guidance. Link to `zed.dev` only for upstream services, upstream documentation/attribution, or historical context; label those links as upstream where ambiguity is possible.
- Do not describe Nginized as operating upstream accounts, hosted models, the collaboration backend, payment systems, the extension registry, or upstream compliance programs. Nginized is not affiliated with or endorsed by Zed Industries.

## What to Document

Document user-visible changes and contributor workflows that need persistent guidance. Do not add speculative documentation for unreleased features or internal implementation details that belong in `e-stack-docs/` or `docs/requirements/`.

User-facing documentation includes:

- Getting started, installation, update, and uninstall behavior using the project's actual distribution status.
- Editing, review, preview, running, debugging, language, extension, customization, and reference features.
- Migration guides and platform-specific notes, clearly distinguishing inherited upstream behavior from Nginized-specific changes.
- Contributor guides for building the docs and submitting changes.

Internal engineering records in `e-stack-docs/` and `docs/requirements/` follow their own e-stack conventions and are not part of the public manual. Do not rewrite them during brand or user-docs changes.

## Page Organization

1. **Start with the goal** — open with what the reader will accomplish.
2. **Default first** — document the default user experience before configuration options.
3. **Action first** — put the most common task and its steps before edge cases.
4. **Scannable headings** — use descriptive headings and keep anchors stable.
5. **Honest limitations** — state when a feature depends on an upstream Zed service, when a platform lacks official packages, or when inherited behavior has not been independently verified.
6. **What's next** — end with related docs or next steps where useful.

## Front Matter and Titles

Pages in `docs/src/` use YAML-style front matter with single-line values:

```md
---
title: Feature Name - Nginized
description: One concise sentence describing the page.
---
```

- Use the `- Nginized` suffix on SEO-style titles where other pages follow that pattern. Do not rename upstream service names inside titles such as Zed-Hosted Models or Zed Business.
- Keep the block at the top of the file. Double-quoted and multi-line values are not supported by the docs preprocessor's simple parser.
- Do not include Markdown formatting in `title` or `description`.
- Keep the H1 aligned with the page title without duplicating the site suffix.

## Section Anchors

Use `{#anchor-id}` syntax for explicitly linkable headers where existing pages follow that pattern:

```md
## Getting Started {#getting-started}

### Custom Models {#anthropic-custom-models}
```

Anchor IDs use lowercase letters and hyphens, are unique within the page, and remain stable when content changes. Do not rename an anchor without updating inbound links. Existing compatibility anchors such as `#birds-eye-view-of-zed` stay unchanged even where the visible heading now says Nginized.

## Writing Style

- Address the reader as "you"; prefer present tense and short, direct sentences.
- Focus on practical actions and facts; avoid hype, superlatives, filler, and disparaging comparisons.
- State limitations and attribution directly without apologetic or defensive tone.
- Use backticks for key combinations (`Cmd+Shift+P`) and show both macOS and Linux/Windows variants when they differ.
- Use `sh` code blocks for terminal commands. Use complete JSON examples with `json [settings]` or `json [keymap]` annotations where existing pages do.
- Use tables for option summaries, keybinding comparisons, and mappings.
- Use blockquote callouts with bold labels: `> **Note:** ...`, `> **Tip:** ...`, `> **Warn:** ...`.

## Settings and File Paths

- Show the Settings Editor or UI route first, then JSON as an alternative.
- Use the actual compatibility paths, even where they retain upstream names:
  - macOS/Linux: `~/.config/zed/settings.json`, `~/.config/zed/keymap.json`
  - Windows: `%APPDATA%\Zed\settings.json`, `%APPDATA%\Zed\keymap.json`
  - Project config: `.zed/settings.json`, `.zed/debug.json`, `.zed/tasks.json`
- Do not rewrite these paths as `Nginized`; they are real storage locations and changing them would break copied commands.
- For settings, show the full surrounding JSON structure rather than a fragment where practical.

## mdBook Preprocessor Syntax

Use the preprocessor instead of hardcoding shortcuts or action labels:

- Keybindings: `{#kb scope::Action}` such as `{#kb zed::OpenSettings}`; overlay form `{#kb:jetbrains editor::GoToDefinition}`.
- Actions: `{#action scope::Action}` such as `{#action zed::OpenSettings}`. The rendered label uses the real action namespace (`zed::` remains for compatibility).
- Action names use `snake_case` namespaces and `PascalCase` action names.
- Keep `docs/src/SUMMARY.md` in sync with pages: links for chapters, two-space indentation per level, draft pages as `[Title]()` only when intentionally stubbed.

## Documentation by Type

### Feature Pages

Start with the default experience, then cover configuration options grouped by task. Cross-link related features, settings reference entries, and relevant guides. Mention when data leaves the machine or reaches an upstream service.

### How-to and Migration Pages

Frame content around reader tasks. Acknowledge the source editor's muscle memory, include keybinding/mapping tables, and state trade-offs explicitly. Distinguish features inherited from upstream from Nginized-specific changes where that affects behavior.

### Reference Pages

Define what the item is, how to access or configure it, list options in tables, and include complete examples. Generated references (for example all settings or all actions) must reflect the actual code; do not hand-invent option names.

## Links, Images, and Assets

- Prefer relative links for pages within `docs/src/`. Use links to the Nginized GitHub repository for root files (README, CONTRIBUTING, RoadMap, SECURITY) so they remain reachable from a built book.
- Do not link readers to disabled channels as if they were active: the fork currently has GitHub Issues and Discussions disabled. Point to the repository/maintainer contact and Releases page instead, and describe tracker status honestly.
- Upstream `zed.dev` / `github.com/zed-industries` links are acceptable for upstream services, historical issue references, or attribution. Do not present them as Nginized support or deployment endpoints.
- Images and videos are referenced from external hosts rather than committed as binary assets. Inherited upstream screenshots may show upstream branding or UI; keep alt text descriptive and replace them with Nginized captures when available.
- Do not add new binary assets to `docs/src/` without a maintainer decision.

## Safety and Change Hygiene

- Do not delete existing pages or remove sections documenting working functionality without a maintainer decision.
- Do not change URLs, slugs, or anchors without checking inbound references.
- Keep compatibility identifiers and upstream license/attribution notices.
- Focus updates to inherited pages on brand, support links, and statements that are false for Nginized; avoid unnecessary rewrites of technical content.
- Treat `docs/requirements/` and `e-stack-docs/` as read-only for user documentation tasks.
- Before finishing, format Markdown with Prettier as described in `docs/README.md`, check relative links, and report any checks you could not run.

## Reference

For contributor-facing rules, voice, and examples, see `docs/AGENTS.md`. For local build, preprocessor, theme, and formatting commands, see `docs/README.md`.
