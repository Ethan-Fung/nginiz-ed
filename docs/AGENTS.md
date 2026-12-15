# Nginized Documentation Guidelines

These guidelines apply to work under `docs/`, including the mdBook manual in `docs/src/` and its contributor documentation.

## Scope and Records

- User-facing pages live in `docs/src/` and are listed in `docs/src/SUMMARY.md`.
- Contributor notes for building and formatting this manual live in `docs/README.md`.
- `docs/requirements/` and the repository-level `e-stack-docs/` tree are engineering requirements and design records produced by the project's e-stack workflow. They are not part of the public manual. Do not rewrite, reformat, move, or rebrand them during ordinary documentation or product-copy changes.
- Ordinary product branding is **Nginized**. Keep real technical identifiers unchanged: the `zed` command, `Zed.exe`, `Zed.log`, `.zed/` configuration folders, `zed::` action namespaces, `ZED_*` environment variables, Cargo crate names, and the internal `zed-docs-preprocessor` / `zed-html` names in `docs/book.toml`. Keep upstream company and service names accurate for Zed Industries offerings such as Zed AI, Zed Pro, Zed Business, Zed Agent, and Zed-hosted models. See the repository `README.md` naming note.

## Publishing Status

The upstream deployment workflow in `.github/workflows/deploy_docs.yml` is guarded for the upstream Zed organization and publishes the manual to `zed.dev/docs`. It does not publish this fork. Build and review documentation locally unless a maintainer sets up separate hosting. Inherited upstream redirect entries in `docs/book.toml` and inherited upstream URLs are historical references, not an indication that Nginized operates those sites.

## Voice and Tone

- **Practical over promotional**: explain what readers can do and how to do it. Avoid superlatives, hype, and filler.
- **Honest about limitations**: when a feature is inherited from upstream, requires an upstream Zed Industries service, or is not published for a platform, say so directly and link to an alternative where one exists.
- **Direct and concise**: use short sentences and put the most common task first. Developers scan documentation.
- **Second person**: address the reader as "you".
- **Present tense**: "Nginized opens the file", not "Nginized will open the file".
- Avoid hedging words such as "simply", "just", and "easily"; avoid meta-commentary about honesty; avoid disparaging comparisons with other tools.

## Content Structure

1. Start with the goal: what the reader will accomplish.
2. Put the common path before edge cases.
3. Use descriptive headings so content is scannable.
4. End with related links or the logical next step.

For how-to pages, use a short context, the steps, a complete example, and any gotchas. For reference pages, state what the item is, how to access or configure it, the options in a table, and complete examples.

## Formatting Conventions

- Use backticks for key combinations: `Cmd+Shift+P`, `Ctrl+Shift+P`.
- Put terminal commands in `sh` code blocks. Inline backticks are fine for a single short command mentioned in prose.
- Inline code for setting names, file paths, commands, and action names: `format_on_save`, `.zed/settings.json`, `zed .`.
- Show complete, working JSON examples with the surrounding structure. Use `json [settings]` or `json [keymap]` annotations where existing pages do.
- Use markdown tables for comparisons, option summaries, and settings mappings.
- Use blockquote callouts with bold labels: `> **Note:** ...`, `> **Tip:** ...`, `> **Warn:** ...`.
- Keep headings unique and anchors stable. Existing anchors use lowercase-hyphenated IDs such as `## Getting Started {#getting-started}`. Do not remove or rename an existing anchor unless all references are updated.

## mdBook and Preprocessor Syntax

- Update `docs/src/SUMMARY.md` when adding or removing a page; chapter titles must be links and nesting uses two spaces per level.
- Use mdBook directives instead of hardcoding key combinations or action labels:
  - `{#kb scope::Action}` for a platform-aware keybinding, for example `{#kb zed::OpenSettings}`
  - `{#kb:jetbrains scope::Action}` for a keymap overlay
  - `{#action scope::Action}` for an action label, for example `{#action zed::OpenSettings}`
- Action namespaces such as `zed::` are real identifiers and stay unchanged. Action names use `snake_case` namespaces and `PascalCase` action names.
- Front matter `title` and `description` use simple single-line values; see `docs/README.md` for the parser's limitations. Use a `- Nginized` suffix where existing page titles follow that pattern.
- Do not edit `docs/book.toml` preprocessor identifiers or theme code for brand-copy changes unless the change is explicitly about docs infrastructure.

## Settings and UI Instructions

- Show how to find and change a setting in the Settings Editor or UI first; offer JSON as an alternative.
- Use the actual compatibility paths when documenting configuration locations, even where they retain upstream names, for example `~/.config/zed/settings.json`, `%APPDATA%\Zed\settings.json`, `%APPDATA%\Zed\keymap.json`, `%APPDATA%\Zed\AGENTS.md`. Do not rewrite these paths as `Nginized`; doing so would break copied commands.
- Describe the first-party Nginized UI as Nginized. Refer to upstream services and features by their actual names and state their ownership in account, billing, collaboration, hosted-model, and telemetry pages.
- Do not document unreleased capabilities or speculative behavior. If a release status or platform detail matters, link to the repository releases page or the relevant maintained page instead of guessing.

## Writing Guidelines

### Migration Guides

- Frame content around the reader's tasks ("How do I search files?") rather than feature names.
- Acknowledge the source editor's muscle memory. Include keybinding tables showing what maps, what differs, and what is missing.
- Include a trade-offs section when the differences matter.

### Feature Documentation

- Document the default experience first, then configuration options.
- Cross-link related features, settings reference entries, and relevant guides.
- State clearly when a feature depends on an upstream Zed Industries service or is only available in upstream packages.

### Terminology

| Use             | Instead of                                                              |
| --------------- | ----------------------------------------------------------------------- |
| folder          | directory (in user-facing text)                                         |
| project         | workspace (Nginized does not have workspaces in the IDE settings sense) |
| Settings Editor | settings UI, preferences                                                |
| command palette | command bar, action search                                              |
| language server | LSP (spell out on first use, then LSP is fine)                          |
| panel           | tool window, sidebar (name the panel, e.g. "Project Panel")             |

## Safety and Compatibility Constraints

- Do not delete existing documentation pages or remove sections that describe working functionality without a maintainer decision.
- Do not change URLs, file slugs, or anchors without checking inbound references. Relative links are preferred within `docs/src/`; external assets are allowed where already used.
- Keep existing compatibility identifiers and upstream license/attribution notices.
- When updating inherited pages, prefer focused corrections to brand, support links, and statements that are false for Nginized over a wholesale rewrite of technical content.
- Verify your changes as described in `docs/README.md`: run Prettier for Markdown formatting and check relative links when adding or moving pages. If mdBook or the preprocessor cannot be built locally, report that limitation instead of claiming the site built successfully.

## Pull Request Hygiene

- Keep documentation pull requests scoped to documentation.
- Add a `Release Notes:` section at the end of the pull request description. For documentation-only changes use:

```text
Release Notes:

- N/A
```

## Examples

Good, direct and actionable:

````md
To format on save, open the Settings Editor (`Cmd+,` on macOS, `Ctrl+,` on Linux/Windows) and search for `format_on_save`. Set it to `on`.

Or add this to your `settings.json`:

```json [settings]
{
  "format_on_save": "on"
}
```
````

Bad, promotional:

```md
Nginized provides a powerful and seamless formatting experience. Simply open the settings and enable its incredible auto-formatting capabilities.
```

Good, honest about limitations:

```md
Nginized does not currently publish prebuilt packages for Linux. Build it from source with the Linux development guide; package-manager commands on upstream download pages install Zed, not Nginized.
```

Bad, defensive or dismissive:

```md
While some users might miss prebuilt Linux packages, our approach is actually better because building from source is fast.
```
