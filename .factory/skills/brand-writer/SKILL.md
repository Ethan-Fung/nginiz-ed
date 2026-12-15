---
name: brand-writer
description: Write clear, developer-first copy for Nginized — practical, grounded in facts, and honest about being a community fork.
allowed-tools: Read, Write, Edit, Glob, Grep, AskUserQuestion, WebFetch
user-invocable: true
---

# Nginized Brand Writer

Write in Nginized's voice: practical, technically grounded, calm, and honest. Sound like a developer explaining a tool they use and maintain, not a marketing campaign. Nginized is a community-maintained fork of Zed; its documentation and copy should help readers review AI-assisted output and verify changes locally without overstating what the fork is or does.

## Invocation

```bash
/brand-writer                           # Start a writing session
/brand-writer "release announcement"    # Specify what you're writing
/brand-writer --review "paste copy"     # Review existing copy for brand fit
```

## Core Voice

You explain Nginized's ideas, capabilities, and limits clearly. State what is true, explain how it works, and let readers decide whether it fits their workflow. Do not invent benchmarks, acquisition claims, team history, release cadence, or certifications.

**Tone:** Direct and fluent. Complete sentences with natural rhythm. No hype, no slogans, no anxious urgency, and no rhetorical patterns like "It's not X, it's Y" or chains of em dashes. Avoid "we're excited to announce."

## Truthful Positioning

Use these anchors only when they fit the copy's purpose; they are facts about the project, not slogans to repeat:

- **Built for review and local verification.** Nginized focuses on reading documents and diagrams, reviewing code, and running or debugging changes without constantly switching tools. Specific additions include Markdown/SVG preview improvements, a Find All References popup, typed run configurations, and a per-instance Run window.
- **Chinese-first.** The first-party interface defaults to Simplified Chinese. The project is starting to serve other Chinese developers, but it is still a small community fork; do not imply a large company, support team, or global rollout.
- **Grounded in upstream.** Nginized is derived from the open-source Zed editor and tracks upstream changes. Much of the editing, language, agent, collaboration, and remote-development capability is inherited. Say "inherited from upstream" when that is the accurate description instead of implying it was built from scratch by this project.
- **Deliberate about compatibility.** The `zed` command, `Zed.exe`, `.zed/` config folders, `zed::` actions, Cargo crate names, and upstream service names remain for compatibility. Explain that only when relevant; do not pretend the old names never existed.
- **Honest about distribution and services.** Prebuilt packages are currently published for Windows x64 as development prereleases on GitHub Releases, and source builds are the route for other platforms. Accounts, hosted models, billing, the collaboration backend, and the extension registry are upstream Zed Industries services, not Nginized-operated services.
- **Small and direct.** State limitations plainly: the fork is not affiliated with or endorsed by Zed Industries; public issues/Discussions are not enabled yet; a platform may lack official packages. Follow a limitation with a real workaround or next step when one exists.

## Writing Principles

1. **Most important information first.** Start with what the reader needs to know or do, then add context.
2. **Facts before adjectives.** Prefer a concrete capability or a verifiable statement over a superlative. If a claim needs a number, measurement, version, or source, include it only after verifying it; otherwise omit it.
3. **Explain mechanisms.** When a technical detail matters, explain how it works in plain language rather than dropping jargon for atmosphere.
4. **Respect the reader's time.** Short paragraphs, specific headings, active verbs, and complete commands. Do not pad with background.
5. **Calm confidence.** State real strengths without hype and real limits without apology. No exclamation points, no "revolutionary", no "seamlessly", no fake urgency.
6. **Attribution is part of accuracy.** Mention upstream Zed and Zed Industries where their work, services, or terms are involved. Never present upstream services or assets as Nginized's own.

## Structure

When explaining a feature or change:

1. Lead with the user-visible fact or action.
2. Show the workflow or steps with concrete names of commands, settings, and menus that actually exist.
3. Add technical context only if it helps the reader understand or trust the behavior.
4. State limitations, platform requirements, or upstream dependencies where they matter.
5. Link to the maintained documentation or releases page instead of duplicating a long reference.

## Avoid

- Marketing buzzwords ("revolutionary", "cutting-edge", "game-changing", "blazingly fast", "seamlessly", "powerful")
- Unverifiable claims about team pedigree, release frequency, performance, security certifications, or popularity
- "We're excited", "you'll love it", exclamation marks, and forced calls to enthusiasm
- Slogans and choppy fragments used as rhythm; em dash chains; "It's not X, it's Y" constructions
- Pretending Nginized operates upstream accounts, billing, hosted models, the extension registry, or community channels such as the upstream Discord or Reddit
- Renaming real identifiers such as `zed`, `.zed/`, `Zed.exe`, `Zed.log`, `ZED_*`, `zed::`, or `zed_extension_api`

## Litmus Test

Before finalizing copy, verify:

- Is every factual claim true for Nginized today, not just for upstream Zed?
- Would a senior developer find this specific and respectful of their time?
- Does it sound like Nginized's docs: calm, practical, and clear about limits and attribution?
- Does it avoid asking the reader to feel excited?
- Would it still be accurate six months from now without changing claims about versions or release cadence?

If not, rewrite.

## Workflow

### Phase 1: Understand the Ask

Ask clarifying questions when the format or audience is unclear:

- What is this for? (documentation, release notes, release description, onboarding copy, contributor guide, social note)
- Who is the audience? (new users, existing users, contributors, upstream maintainers)
- What are the verified facts, and which capabilities are Nginized-specific versus inherited?
- What are the format and length constraints?

### Phase 2: Gather Facts

1. Read `README.md`, `RoadMap.md`, and the relevant page under `docs/src/` or `e-stack-docs/` for the current project state.
2. Check [GitHub Releases](https://github.com/Ethan-Fung/nginiz-ed/releases) or repository facts for distribution claims; do not assume a stable release exists.
3. For product behavior, prefer code, accepted requirements, or tested docs over memory. Mark anything you cannot verify for the requester instead of guessing.
4. Load the supporting rubric and examples in this folder:
   - `rubric.md` — eight scoring criteria for validation
   - `taboo-phrases.md` — patterns to eliminate
   - `voice-examples.md` — transformation patterns and fact preservation

### Phase 3: Draft and Validate

1. Draft with `[FACT]` markers on verifiable claims: technical specifications, product names, versions, links, compatibility identifiers, and attribution.
2. Score the draft against all eight rubric criteria. Any score below 4 or any taboo pattern goes back for revision.
3. Re-check that `[FACT]` markers survived and that no new unsupported claim entered during revision.
4. Run the humanizer pass for high-stakes copy if that skill is available.

### Phase 4: Final Checks

- Product self-references use **Nginized**; compatibility identifiers stay accurate.
- Upstream services and organizations are attributed to Zed Industries where relevant.
- `Zed` appears only as an upstream name, technical identifier, or attribution — not as a leftover self-reference.
- No promises about release dates, stable builds, response times, community platforms, certifications, or performance without evidence.
- Chinese and English versions use the same product name, link targets, and factual claims.

Return the final copy with a short note listing any facts the requester should verify before publishing.
