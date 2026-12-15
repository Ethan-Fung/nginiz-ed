# Nginized Docs

This directory contains the user-facing documentation for [Nginized](https://github.com/Ethan-Fung/nginiz-ed). The manual is built with [mdBook](https://rust-lang.github.io/mdBook/) from `docs/src/`; `docs/AGENTS.md` records the writing and formatting conventions for contributors.

The manual was inherited from upstream Zed and is maintained for Nginized. Most editing, language, customization, and reference pages describe capabilities Nginized inherits from upstream; installation, update, and troubleshooting pages are being aligned with Nginized's own release channels. Account, billing, collaboration, and hosted-model features connect to services operated by Zed Industries, as their pages explain. Some screenshots and diagrams are still hosted upstream, so they may show the upstream name or interface.

The upstream deployment workflow publishes to `zed.dev/docs` only for the upstream organization. This fork does not currently publish a public docs site; build and review the manual locally.

## Local Preview

Install [mdBook](https://rust-lang.github.io/mdBook/) 0.4.40, generate the action metadata, then serve the book:

```sh
cargo install mdbook --version 0.4.40
script/generate-action-metadata
mdbook serve docs
```

`script/generate-action-metadata` writes an action manifest to `crates/docs_preprocessor/actions.json`. Without it, the preprocessor cannot validate keybinding and action references and reports errors. Re-run the script when actions change.

If you use Nix, the development shell provides a pinned mdBook and a prebuilt docs preprocessor:

```sh
nix develop -c mdbook build docs
```

Keep mdBook at 0.4.40 unless the theme and preprocessing pipeline have been retested. Newer versions have caused URL behavior changes in this theme.

## Formatting and Checks

Prettier config lives in `docs/.prettierrc` (80-column line width). Before committing documentation, format and verify it:

```sh
cd docs
npx --yes prettier@3.5.0 . --write
npx --yes prettier@3.5.0 --check src/
```

Only Markdown under `docs/src/` is part of the published manual. `docs/requirements/` and the repository-level `e-stack-docs/` tree are engineering records with their own conventions; do not reformat or rebrand them as part of a user-docs change.

## Preprocessor

The custom mdBook preprocessor lives in `crates/docs_preprocessor`. It expands action and keybinding references, validates them against the generated action manifest, and post-processes HTML titles and descriptions.

The `zed-docs-preprocessor` and `zed-html` names in `docs/book.toml` are internal compatibility identifiers inherited from upstream. They are referenced by the preprocessor crate and CI configuration, so do not rename them as part of product branding.

To bypass the preprocessor while debugging, comment out `[preprocessor.zed-docs-preprocessor]` in `docs/book.toml`; remember to restore it before committing.

## Keybindings and Actions

Use preprocessor directives instead of hardcoding shortcuts or action descriptions.

### Keybindings

```md
{#kb scope::Action}
```

For example, `{#kb zed::OpenSettings}` renders a platform-aware keybinding element. The `zed::` namespace is a real action namespace and remains unchanged.

Keymap overlays resolve an action's binding from a named overlay before falling back to the default keymap:

```md
{#kb:jetbrains editor::GoToDefinition}
```

Supported overlays: `jetbrains`.

### Actions

```md
{#action scope::Action}
```

For example, `{#action zed::OpenSettings}` renders the human-readable action label. Action namespace names remain `zed::` for compatibility with the editor and extension API.

Templates that implement these directives live in `crates/docs_preprocessor/src/templates/`. See `crates/docs_preprocessor/src/main.rs` for the template trait and examples.

## Images and Videos

Images and videos in `docs/src/` are referenced from external hosts rather than committed as binary assets. Prefer adding new Nginized-specific captures in a repository or release asset location you control, and avoid hotlinking new binary assets into Git. Existing inherited pages may still reference upstream `zed.dev` / `images.zed.dev` assets; update them when a Nginized capture is available, and keep alt text descriptive.

## Postprocessor and Front Matter

The HTML postprocessor is a `docs_preprocessor` subcommand that wraps mdBook's built-in HTML renderer. It fills the page `<title>` and `<meta name="description">` from per-page front matter:

```md
---
title: Some more detailed title for this page
description: A page-specific description
---

# Page heading
```

Without front matter, values come from `default-title` and `default-description` in `docs/book.toml`. Front matter parsing is intentionally simple:

- Keys and values must be on one line; double-quoted and multi-line values are not supported by the parser.
- The block must start at the top of the file (leading whitespace only).
- `title` and `description` are not HTML-escaped; keep them simple ASCII text.

Book-wide metadata, redirects, and the `[output.zed-html]` renderer configuration remain in `docs/book.toml`. Redirect destinations that point at `zed.dev` are inherited upstream redirects and are not used when the book is built locally for Nginized.

## Theme Notes

- The page table of contents styles (`theme/page-toc.js`, `theme/page-toc.css`) were originally generated with `mdbook-pagetoc`; they are checked in as static assets.
- The theme's optional consent banner and analytics hooks are inherited from upstream and only activate when upstream-specific `DOCS_CONSENT_IO_INSTANCE` / analytics values are configured. This fork does not configure those services in the repository.
- Upstream deployment notes and Cloudflare worker configuration remain in `.github/workflows/deploy_docs.yml` and `.cloudflare/` for historical reference. They are guarded for the upstream organization and do not deploy Nginized documentation.

## References

- Template trait and implementations: `crates/docs_preprocessor/src/templates.rs`, `crates/docs_preprocessor/src/templates/`
- Client-side plugins: `docs/theme/plugins.js`
- Writing conventions: `docs/AGENTS.md`
- Upstream attribution and naming policy: `README.md`
