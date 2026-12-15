---
title: Release Notes
description: "How to write release notes for Nginized pull requests and releases."
---

# Release Notes

When you open a pull request against Nginized, use the repository's [pull request template](https://github.com/Ethan-Fung/nginiz-ed/blob/main/.github/pull_request_template.md). Include a `Release Notes:` section at the end of the description:

```md
...

Release Notes:

- N/A _or_ Added/Fixed/Improved ...
```

Maintainers use these entries when preparing [GitHub Releases](https://github.com/Ethan-Fung/nginiz-ed/releases). Nginized does not follow upstream Zed's preview-release schedule or weekly release-note compilation. A release does not include every merged pull request, and an entry may be edited for clarity.

If you write `N/A`, the change is treated as not user-facing and is normally omitted from release notes.

## Guidelines

- Write a release note only if a Nginized user can see or feel the difference. Documentation-only, CI, refactoring, and test changes should normally use `N/A`.
- Phrase the change in language an editor user understands. Do not assume familiarity with crate names or internal editor jargon.
- Put technical details for reviewers above the `Release Notes:` section, not in the user-facing bullet.
- Use the forms `- Added ...`, `- Fixed ...`, or `- Improved ...` for user-facing changes and `- N/A` for non-user-facing work. Keep the formatting exact: a blank line after the heading.
- If the change adds or changes a setting, keybinding, or command, mention it in the note and update the documentation.
- For a revert: if the reverted change already shipped, include a release note explaining the revert or regression fix. If it never shipped, mark the reverted change `N/A` instead so it is not announced.
- Upstream Zed release notes are separate. Do not copy upstream notes as if they describe Nginized releases; link to upstream notes only as attribution when useful.

## Example

```text
Release Notes:

- Improved Markdown preview width dragging so the handle stays visible near narrow panes.
```

For a documentation-only pull request:

```text
Release Notes:

- N/A
```
