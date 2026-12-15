# Nginized's Feature Development Process

This guide is for moderate-to-large features: new UI, behavior changes, or work that cuts across multiple parts of Nginized. Small keybindings, documentation fixes, and settings tweaks do not need all of this.

> **Before you start:** Nginized is a community-maintained fork with a small maintainer team. Public issues and GitHub Discussions are not enabled yet. Read the [Contributing Guide](https://github.com/Ethan-Fung/nginiz-ed/blob/main/CONTRIBUTING.md) and the [Roadmap](https://github.com/Ethan-Fung/nginiz-ed/blob/main/RoadMap.md), then contact the maintainer through GitHub ([@Ethan-Fung](https://github.com/Ethan-Fung)) before investing significant effort in a large change. The project tracks upstream Zed and prefers focused additions that are easy to maintain and rebase.

## 1. Why does this matter?

Every feature starts as an idea. Before writing code, ground it:

- **What problem does this solve?** Describe the real workflow friction. Nginized's direction favors reviewing output and verifying changes locally; see the Roadmap for current priorities.
- **What is the evidence?** Describe the concrete scenario where you hit the problem, how often it occurs, and what workaround you use today. Upstream issues and community requests can provide context, but distinguish upstream Zed discussions from Nginized decisions.
- **Is there prior art?** Point to how other editors or tools solve the problem and what differs in Nginized's workflow. "This adapts X for Nginized's review flow" is more useful than a generic feature request.

## 2. What is it?

Write a short, concrete feature statement and back it up with the context above. If you cannot describe the feature in a few sentences, it may be too large or too vague.

Example outline:

**Feature:** A focused improvement to one workflow step

**Purpose:** What the user can do afterward that is hard or slow today. Keep it to one outcome.

**Background:** The workflow where the friction occurs, what the current behavior is, and the evidence for it. Screenshots or short recordings help when they show the actual workflow rather than an upstream marketing page.

**Trade-offs:** What alternatives were considered, including "follow upstream", "use an extension or setting", and "do nothing". Call out extra maintenance cost against upstream sync.

## 3. What else does this affect?

Walk through this list before building. Not everything applies:

- **Actions and keybindings.** What actions does the feature define? Do default keybindings conflict with existing ones?
- **Settings.** Is behavior configurable? Per-user, per-project, or per-language? New settings need matching entries in the settings schema and Settings UI where applicable.
- **Themes and styling.** Does it need a new semantic token? Does it work in light and dark themes?
- **Vim mode.** Vim users may expect different behavior or key handling.
- **Remote development.** Does it work with remote projects, where paths, shells, and environment variables differ?
- **Persistence across restarts.** Should state survive restart? Where is it stored?
- **Accessibility.** Is it keyboard-navigable? Are focus states clear?
- **Platform differences.** Does behavior differ on macOS, Linux, or Windows? Nginized's prebuilt packages currently target Windows x64, so describe how other platforms are affected.
- **Performance.** How does it behave on large files or projects? Are interactions responsive?
- **Security.** How does it interact with Workspace Trust? Does it open new attack surfaces?
- **Upstream compatibility.** Does it require a new local patch, an extension API change, or changes to shared format? Each local diff is future sync cost.

If the feature touches the **editor**, the editor has many coexisting features: gutter elements, inline blocks, multiple cursors, folding, edit predictions, code intelligence popovers, and the minimap. Test combinations of active features. Behavior that works in a normal buffer may need adjustment in a multi-buffer.

## 4. Propose and review

Use the outline as the basis for a message to the maintainer, a PR description, or a design document in the repository's internal engineering process where applicable. Good product notes align contributors on goals, state of the art, and trade-offs before code is written. Direction decisions remain with the maintainer; a well-argued proposal can also conclude "follow upstream" or "do not build this".
