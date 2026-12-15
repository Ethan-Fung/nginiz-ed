# Taboo Phrases and Patterns

Avoid these in Nginized copy. They add heat without information, or imply claims that belong to another company or product.

## Hype and Superlatives

- blazingly fast, lightning fast, insanely fast, ultimate speed
- revolutionary, game-changing, world-class, best-in-class, cutting-edge
- powerful, seamless, seamless experience, effortlessly, magically
- "the only editor you'll ever need", "everything you need"
- "unlock your potential", "supercharge your workflow", "transform how you code"

**Instead:** name the concrete capability and how to use it. If a speed claim matters, give a reproducible measurement with hardware and method; do not invent numbers.

## Excitement and Urgency

- "We're excited to announce...", "We're thrilled to share...", "You'll love it!"
- "Don't miss out", "Act now", "Hurry", "limited time"
- Exclamation points in product copy
- "Finally, a real solution..." or "Say goodbye to..."
- "It's here!" / "The wait is over"

**Instead:** lead with what changed and how to use it. Let the reader decide how to feel.

## Fake Candor and Filler

- "honestly", "to be frank", "let's be real", "the honest take is"
- "It's not just X, it's Y" and "It's not X. It's Y." mirrored constructions
- "more than just an editor"
- "simply", "just", "easily", "basically" when describing steps
- "at the end of the day", "in today's fast-paced world"
- Chains of em dashes used for dramatic rhythm

**Instead:** state the fact directly. If something is a limitation, say what it is and what the reader can do instead.

## Claims That Must Belong to Upstream or Be Verified

Do not write these as Nginized's own unless a maintainer has verified them for this fork and the context makes the attribution clear:

- "Built by the team behind Atom and Tree-sitter" / "from the creators of Atom and Tree-sitter"
- "Trusted by millions of developers" / "used by teams at ..."
- "SOC2 certified" / "HIPAA compliant" / "enterprise-grade security"
- "Open-source and improved weekly" / "shipping every week" / "new releases every week"
- "We're hiring" / "join our team" / "our careers page"
- "Join our Discord" / "follow us on X/Reddit" / "read our blog" when referring to upstream Zed channels
- "Zed-operated", "our hosted models", "our billing", "our extension registry", "our telemetry servers" for services that are actually operated by Zed Industries
- Any specific latency, frame-rate, memory, token-price, or benchmark claim copied from upstream without verification for the Nginized build and date
- Any claim that Nginized is affiliated with, endorsed by, or sponsored by Zed Industries

**Instead:** attribute upstream services and history accurately: "inherited from upstream Zed", "Zed Industries operates Zed-hosted models", "Prebuilt packages are currently Windows x64 development builds on GitHub Releases." Verify current facts in the repository or release page before writing them.

## Naming Mistakes

- Calling the product "Zed", "Zed Dev", "nginiz-ed", or "Nginiz" in user-facing copy. The display name is **Nginized**.
- Renaming real compatibility identifiers in prose or examples: `zed` command, `Zed.exe`, `Zed.log`, `.zed/`, `zed::`, `ZED_*`, `zed_extension_api`, `dev.zed.Zed`.
- Renaming upstream service names such as Zed AI, Zed Pro, Zed Business, Zed Student, Zed VIP, Zed Agent, Zed Predictions, or Zed-hosted models into "Nginized AI", "Nginized Pro", etc.
- Leading with the fork relationship as if it were a slogan. Mention it where it matters for accuracy or context.

## Structural Tells

- Every paragraph following the same "problem — solution — benefit" template
- Three-item lists where only two items are real
- Rhetorical questions as headings repeated across a page: "Tired of X?", "What if you could Y?"
- Boilerplate transitions: "In conclusion", "Moreover", "Furthermore" stacked at the start of paragraphs
- Headlines with trailing periods used as slogans

**Instead:** write the specific thing the reader needs to know. Prefer concrete headings. Let structure follow the content.

## Before Publishing

Scan for every pattern above. If a sentence sounds like a press release or could be pasted onto any developer tool's homepage without changing its meaning, rewrite it with a fact, an example, or a clear attribution.
