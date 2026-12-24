# ADR 0002: Licence GPL-3.0-or-later and reference-code porting policy

- **Title:** Licence: GPL-3.0-or-later; reference-code porting policy
- **Status:** Accepted
- **Date:** 2026-10-21

## Context

Cotoroid is a reimplementation of a GPL-licensed runtime's behaviour and draws on several reference engines: xoreos, xoreos-tools, reone and KotOR.js (`docs/PLAN.md` §5). Those projects are expected to be GPL-3.0; PLAN §5 notes that each licence must be verified at the pinned commit before any code is ported. The project is private today, but PLAN risk 8 notes that GPL obligations are easy to forget if it is ever published.

Two further constraints apply. The repository must never contain game content, and the game executable must not be decompiled or disassembled (`AGENTS.md` rules 1 and 4).

## Decision

1. **All Cotoroid code is licensed under GPL-3.0-or-later.** The full licence text is in `LICENSE`. Every source file begins with `// SPDX-License-Identifier: GPL-3.0-or-later` (or `#` in scripts).

2. **Porting policy** (`AGENTS.md` rule 5). Reference code may be studied, and may be ported, only if:
   - the licence at the pinned commit is verified and is GPL-3.0-compatible;
   - the original copyright notice is kept in the file that contains ported code;
   - an entry is added to `docs/THIRD_PARTY.md`, recording the project, the commit, the source path, the licence, what was ported and the Cotoroid file(s).

   Code whose licence is unknown or incompatible is never ported. Where the licence is unknown, it stays unknown until verified; it is not inferred.

3. **Dependency licences are enforced by `cargo deny`.** `deny.toml` allows only GPL-3.0-compatible licences and denies unknown ones. `cargo deny check` is a quality gate for every change.

4. **Reference projects and their expected licences.** The table below is taken from `docs/PLAN.md` §5. The source URLs and pinned commits are recorded in `docs/UPSTREAM.md`, which is created with the reference-project pins.

   | Project | Expected licence (PLAN §5) | Status |
   |---|---|---|
   | xoreos | GPL-3.0 | Verify at pinned commit |
   | xoreos-tools | GPL-3.0 | Verify at pinned commit |
   | reone | GPL-3.0 | Verify at pinned commit |
   | KotOR.js | GPL-3.0 | Verify at pinned commit |
   | PyKotor / HoloPatcher | Believed LGPL-3.0 | Verify at pinned commit |
   | Godot | MIT | Verify at pinned commit |
   | gdext | MPL-2.0 | Verify at pinned commit |
   | Bevy | MIT / Apache-2.0 | Verify at pinned commit |

   PLAN §5 states that the frontend libraries are GPL-3.0-compatible.

5. **Scope of this policy.**
   - Game content (`.bif`, `.key`, `.tlk`, `.mdl`, `.ncs` and similar files, saves, and the K1CP release) is never redistributed or committed, and the release is never copied into the repository by an agent (`AGENTS.md` rule 1).
   - The game executable is not decompiled or disassembled. Behaviour is derived from game content, public format documentation, reference engines, save files and synthetic tests (`AGENTS.md` rule 4).

## Consequences

- The project can later be published under GPL-3.0-or-later without relicensing, provided the porting and dependency rules have been followed.
- Each port adds a `docs/THIRD_PARTY.md` entry, which is a small ongoing cost but makes the provenance of ported code auditable.
- `cargo deny` may reject a dependency whose licence is unfamiliar, which means that dependency must be reviewed before it is added.
- Reference engines are evidence rather than authority. Where they disagree, a synthetic or content-based test decides the question, and the result is recorded in the relevant spec (PLAN §5).

## Alternatives considered

- **A permissive licence (MIT or Apache-2.0) for Cotoroid.** Rejected. Porting GPL-3.0 reference code would force the port to remain GPL-3.0, and the resulting mixed licensing would be harder to track than a single licence.
- **GPL-3.0-only.** Rejected in favour of `-or-later`, which matches `AGENTS.md` and allows future GPL versions to be used where compatible.
- **Clean-room reimplementation without reading reference engines.** Rejected. It would make the work slower and less verifiable, and the porting policy above already ensures that ported code is attributed and licence-compatible.
