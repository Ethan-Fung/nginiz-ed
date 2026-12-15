# Voice Transformation Examples

Before/after examples demonstrating Nginized's voice. All "after" examples describe facts that are true for Nginized today. Use them as calibration for diagnosis and reconstruction; do not copy claims into new contexts without checking them.

---

## 1. Hype to Specifics

**Before (Score: 2/5 Technical Grounding)**

> Nginized revolutionizes coding with blazingly fast performance that will transform your workflow.

**After (Score: 5/5)**

> Nginized is a community-maintained fork of Zed focused on reviewing AI-assisted output and verifying changes locally. It keeps the upstream editing core, languages, agents, and remote-development foundation while adding workflow-focused changes.

**Transformation notes:**

- Replaced generic hype with what the project actually is and what it changes.
- Removed invented speed claims.
- Added upstream attribution.

---

## 2. Marketing to Workflow

**Before (Score: 2/5 Specificity)**

> Don't worry about complicated tooling — Nginized handles everything so you can focus on awesome code!

**After (Score: 5/5)**

> Add a command, npm, or Spring Boot run configuration, then start it from the Run window. Each running instance gets its own tab, and you can stop or rerun it without touching the other configurations. An optional pre-launch build runs before the configuration starts.

**Transformation notes:**

- Replaced a vague promise with a concrete Nginized workflow.
- Removed patronizing language and exclamation.
- Described an existing feature rather than a fictional "handles everything" claim.

---

## 3. Borrowed Heritage to Honest Attribution

**Before (Score: 1/5 Earned Claims)**

> Built by the team behind Atom and Tree-sitter, Nginized is a new kind of editor for the AI age.

**After (Score: 5/5)**

> Nginized is a community fork of the open-source Zed editor. Much of its editing, language-server, agent, and collaboration capability is inherited from upstream Zed, and the project regularly syncs upstream changes. Local changes focus on review and verification workflows, Chinese-first defaults, and Windows distribution.

**Transformation notes:**

- Removed team history that belongs to upstream Zed, not this project.
- Replaced a vague category claim with specific inherited and local work.
- Kept the relationship transparent.

---

## 4. Fake Urgency to Helpful Context

**Before (Score: 2/5 Developer Respect)**

> Ready to supercharge your workflow? Try Nginized today and never look back!

**After (Score: 5/5)**

> Nginized is currently available as prebuilt Windows x64 development builds on [GitHub Releases](https://github.com/Ethan-Fung/nginiz-ed/releases). On macOS, Linux, and FreeBSD, build from source with the platform development guide. The first manual install is required before automatic updates can run.

**Transformation notes:**

- Replaced a call to excitement with the current distribution status.
- Stated the limitation on other platforms and the real path forward.
- No pressure, no promise of a perfect switch.

---

## 5. Enthusiasm to Quiet Confidence

**Before (Score: 1/5 Quiet Confidence)**

> We're thrilled to announce that Nginized now has an amazing Run window! You're going to love how easy it makes everything!

**After (Score: 5/5)**

> The Run window shows each running configuration in its own tab. Stop one instance without stopping the others, then rerun it when you have a new change. Configurations that need a build step can run it before starting.

**Transformation notes:**

- Removed excitement and subjective praise.
- Led with the user-visible behavior.
- No unsupported "everything" claims.

---

## 6. Chinese-First Without Overclaiming

**Before (Score: 2/5 Specificity)**

> Nginized is the best editor for Chinese developers everywhere!

**After (Score: 5/5)**

> The first-party Nginized interface defaults to Simplified Chinese. English documentation remains available, and the Chinese README mirrors the English README. The project is working to make the editor useful to other Chinese developers, starting with workflows close to its own: reviewing output and verifying changes locally on Windows.

**Transformation notes:**

- Replaced a superlative with a verifiable default and documentation fact.
- Scoped the audience honestly instead of claiming to serve everyone.
- Kept the goal modest and concrete.

---

## 7. Technical Claim with Verification

**Before (Score: 2/5 Earned Claims)**

> Nginized renders every frame on the GPU and never drops a frame, even on huge files.

**After (Score: 5/5)**

> Nginized inherits GPUI, the GPU-accelerated UI framework from upstream Zed. For a performance change, report the hardware, operating system, file or project size, and the command or steps used to measure before and after timings; put those verified results in the release note or pull request.

**Transformation notes:**

- Separated inherited architecture from an absolute performance promise.
- Replaced "never drops a frame" with a request for reproducible measurement.
- No fabricated numbers.

---

## 8. Apology or Deflection to Direct Limitation

**Before (Score: 2/5 Natural Syntax)**

> Unfortunately, at this time, we sincerely apologize that Nginized does not yet offer official packages for macOS or Linux, but we're working hard to bring it to you soon!

**After (Score: 5/5)**

> Nginized currently publishes prebuilt packages only for Windows x64. On macOS and Linux, build from source with the platform development guide. Upstream packages from Homebrew, winget, or zed.dev install upstream Zed, not Nginized.

**Transformation notes:**

- Stated the limitation plainly without apology or vague roadmap promises.
- Gave the real alternative and warned about lookalike upstream packages.
- No release-date promise.

---

## 9. Upstream Service Attribution

**Before (Score: 1/5 Voice Consistency / Earned Claims)**

> Sign in to Nginized to access your Nginized account, Nginized Pro, and Nginized-hosted models.

**After (Score: 5/5)**

> Signing in connects to upstream Zed services operated by Zed Industries. Hosted models, Zed Pro, and billing are governed by upstream terms. Nginized is a community fork and does not operate those accounts or services. You can use the editor's local features without signing in.

**Transformation notes:**

- Did not rename upstream services into Nginized offerings.
- Made the operator and terms clear.
- Preserved the useful reader takeaway: signing in is optional for local work.

---

## 10. Release Note That a User Can Understand

**Before (Score: 2/5 Information Priority)**

> Refactored split-pane width state handling and added drag handle gesture plumbing.

**After (Score: 5/5)**

> Improved Markdown preview width dragging so the resize handle stays reachable when the preview pane is narrow. The handle remains stored with the preview layout.

**Transformation notes:**

- Led with what the user can do differently.
- Kept the note to one user-visible outcome.
- Put implementation details in the pull request body instead.
