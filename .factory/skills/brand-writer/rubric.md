# Brand Voice Rubric

Score each criterion from 1 to 5. Copy must score **4 or higher on all criteria** to pass. Scores describe the text on the page; do not rewrite the rubric to excuse an unsupported claim.

## 1. Technical Grounding (1–5)

Does the copy make specific, verifiable statements rather than vague impressions?

| Score | Description                                                                                                                  |
| ----- | ---------------------------------------------------------------------------------------------------------------------------- |
| 5     | Concrete, accurate details a reader can verify in Nginized today (commands, settings, verified behavior, clear attribution). |
| 4     | Mostly concrete statements with minor generality.                                                                            |
| 3     | Mix of specific details and vague claims.                                                                                    |
| 2     | Mostly abstract or borrowed marketing language.                                                                              |
| 1     | No verifiable substance.                                                                                                     |

Examples:

- Good: "Nginized is a community fork of Zed. The first-party interface defaults to Simplified Chinese."
- Bad: "Blazingly fast performance that will transform your workflow."

## 2. Natural Syntax (1–5)

Does the writing flow like a thoughtful developer explaining something?

| Score | Description                                                        |
| ----- | ------------------------------------------------------------------ |
| 5     | Varied sentence structure, natural rhythm, reads cleanly aloud.    |
| 4     | Mostly natural, with minor awkwardness.                            |
| 3     | Noticeable template patterns but still readable.                   |
| 2     | Obvious structural patterns, repeated triplets, or em dash chains. |
| 1     | Robotic or slogan-driven throughout.                               |

Watch for: overuse of em dashes, "It's not X, it's Y" constructions, forced parallel triplets, and sentences of uniform length.

## 3. Quiet Confidence (1–5)

Does the copy state facts without hype or emotional pressure?

| Score | Description                                                    |
| ----- | -------------------------------------------------------------- |
| 5     | Facts speak for themselves; reader draws their own conclusion. |
| 4     | Confident statements with little flourish.                     |
| 3     | Mostly restrained with occasional hype.                        |
| 2     | Frequent superlatives or appeals to excitement.                |
| 1     | Aggressive sales or cheerleading tone.                         |

Examples:

- Good: "Prebuilt Nginized packages are currently published for Windows x64 through GitHub Releases."
- Bad: "Experience the revolutionary speed that will absolutely transform how you code!"

## 4. Developer Respect (1–5)

Does the copy treat the reader as a capable developer, and avoid wasting their time or overselling?

| Score | Description                                                         |
| ----- | ------------------------------------------------------------------- |
| 5     | Assumes competence, gives exact paths, commands, and honest limits. |
| 4     | Clear and useful with minor hand-holding.                           |
| 3     | Some filler or patronizing explanation.                             |
| 2     | Talks down, hides trade-offs, or distracts with marketing.          |
| 1     | Condescending or manipulative.                                      |

Good: "Nginized does not currently publish official macOS packages; build from source with the macOS development guide."
Bad: "Don't worry about complicated setup — Nginized handles it all for you!"

## 5. Information Priority (1–5)

Is the most important fact or action first, with background after?

| Score | Description                                                                               |
| ----- | ----------------------------------------------------------------------------------------- |
| 5     | The reader knows what matters within the first paragraph; details follow in useful order. |
| 4     | Main point is clear, with minor warm-up.                                                  |
| 3     | Main point is present but delayed by background.                                          |
| 2     | Reader must dig for the point.                                                            |
| 1     | No clear priority or purpose.                                                             |

## 6. Specificity (1–5)

Does the copy name the actual feature, workflow, menu, or limitation?

| Score | Description                                                                                                          |
| ----- | -------------------------------------------------------------------------------------------------------------------- |
| 5     | Names real capabilities and workflows, and distinguishes Nginized-specific changes from inherited upstream behavior. |
| 4     | Mostly specific, with a few general statements.                                                                      |
| 3     | Mixed generalities and specifics.                                                                                    |
| 2     | Vague promises that could describe any editor.                                                                       |
| 1     | Nothing concrete.                                                                                                    |

Examples:

- Good: "Typed run configurations support generic commands, npm, and Spring Boot projects, with an optional pre-launch build."
- Bad: "Nginized offers a seamless collaborative experience with powerful new ways to work."

## 7. Voice Consistency (1–5)

Does the copy sound like one calm, practical maintainer across sections and languages?

| Score | Description                                                                                                        |
| ----- | ------------------------------------------------------------------------------------------------------------------ |
| 5     | Consistent tone, terminology, and naming across the piece; Chinese and English versions match in facts and manner. |
| 4     | Mostly consistent; minor shifts.                                                                                   |
| 3     | Uneven or mixes multiple voices.                                                                                   |
| 2     | Tone jumps between technical docs and ad copy.                                                                     |
| 1     | Incoherent or persona shifts constantly.                                                                           |

Terminology anchors: **Nginized** for the product; _upstream_ or _Zed Industries_ for upstream services and attribution; keep real identifiers such as `.zed/`, `zed::`, `Zed.exe`, and `zed_extension_api` unchanged. Use "Zed Agent", "Zed AI", "Zed Pro", and similar upstream service/feature names as proper nouns when referring to upstream offerings.

## 8. Earned Claims (1–5)

Is every claim supported, properly attributed, and still true for Nginized rather than only upstream Zed?

| Score | Description                                                                                                                          |
| ----- | ------------------------------------------------------------------------------------------------------------------------------------ |
| 5     | All claims are verified or clearly marked as inherited/upstream; no invented benchmarks, certifications, teams, or release promises. |
| 4     | Claims are supportable with minor caveats.                                                                                           |
| 3     | Some claims need qualification or a source.                                                                                          |
| 2     | Several unsupported or misleading claims.                                                                                            |
| 1     | Fabricated facts, hidden attribution, or guaranteed outcomes.                                                                        |

Check especially:

- No "team behind Atom and Tree-sitter" claim for Nginized — that is upstream Zed's history.
- No claim that Nginized operates billing, hosted models, collaboration backends, the extension registry, Sentry/telemetry infrastructure, or SOC2 certification.
- No stable-release, weekly-release, response-time, or sponsor claims without current facts.
- No upstream performance figures copied as Nginized's own unless verified for this fork.

## Scoring Table

| Criterion            | Score | Issues |
| -------------------- | ----- | ------ |
| Technical Grounding  | /5    |        |
| Natural Syntax       | /5    |        |
| Quiet Confidence     | /5    |        |
| Developer Respect    | /5    |        |
| Information Priority | /5    |        |
| Specificity          | /5    |        |
| Voice Consistency    | /5    |        |
| Earned Claims        | /5    |        |

Revise any criterion below 4 or any line containing a taboo pattern, then re-score until all criteria are at least 4.
