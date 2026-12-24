<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Cotoroid knowledge base

How *Knights of the Old Republic* I and II behave, as far as the Cotoroid project has established it: file formats, saves, rules, combat, scripts, dialogue, the world and creature AI. Each page answers per game and says how sure we are.

This folder is public. Read this whole file before you write or change a page.

## What belongs here, and what does not

| Here (`docs/kb/`) | Elsewhere |
| --- | --- |
| How the **original games** behave: rules, formulas, orderings, timings, edge cases, file layouts | What **Cotoroid implements**: `specs/` |
| How sure we are, per game, and what kind of evidence says so | Decisions and chosen values: `docs/adr/` |
| Open questions, per game | The evidence itself (saves, play notes): not published |

A page summarises Cotoroid only where it departs from the original (a Cotoroid Fix, a player setting, a value we chose because nothing tells us the original's) and links the spec or ADR that says so.

## Layout

```
docs/kb/
  README.md               this file
  index.md                every page, with its per-game status
  formats-saves/          resources, GFF, 2DA/TLK, models, textures, audio, dialogue files, script format, saves
  rules-combat/           combat rounds, difficulty, effects, item properties, item use, powers, skills, progression, minigames
  scripts-dialogue/       script VM, action queue, engine actions, events, conversations, conversation camera, voice and lip sync
  world-ai/               modules and areas, spawning, walkmesh and pathing, factions and perception, creature AI, party
  presentation/           visual effects, lighting, held items, interface sounds, ambience, cameras
```

Pages are organised by subsystem, never by the date or source of a finding. File names are lowercase with hyphens. A new subsystem gets a new page in the area it belongs to; a page that grows past about 600 lines splits into two.

## Rules for every page

These hold for every line in this folder. A page that breaks one is not merged.

1. **Describe behaviour, not content.** Rules, formulas, orderings, timings and edge cases are fine. Copied 2DA rows or values, quoted dialogue or strings, close paraphrase of a specific game script, and plot walkthroughs are not. Name a 2DA column and say what it means; never reproduce its rows. Name a resource type, never a list of game resources. Where an example needs a value, make one up and say it is made up.
2. **Mechanism, not story.** When a behaviour was found in one module or scene, describe the general mechanism, not the scene. Names from the games (characters, places, planets, items, modules and other resources) are welcome wherever they help a reader find the behaviour; plot events beyond what a box blurb would say are not.
3. **Name the kind of evidence, not the evidence.** Use the evidence kinds below. Never cite save contents, playtest runs or private notes. Use only the kinds in the table, spelled as there; never invent a new one. Name a synthetic test by its function name, or name its module or suite.
4. **Write fresh.** Research drew on wikis (often CC-BY-SA), walkthroughs, forum posts and reference engines. Write from the conclusions in your own structure and words; never edit a source into a page. A shared run of eight or more words with a source, other than a technical name or a field list, is a finding in review.
5. **Each game on its own.** Every claim says which game it covers. An answer checked on one game is not evidence for the other: say "not checked" for the other game, never infer it. Where the games differ, say how, and link the `GameTraits` field in `specs/games.md` if there is one.
6. **Say how sure we are.** Every claim is **Confirmed**, **Provisional** or **Unknown** for each game (see below).
7. **Clean room.** No one working on Cotoroid decompiles or disassembles a game executable or reads decompiled or disassembled code. Pages describe what the games do, never how their code does it. They are based on play, save files, the game's data files, reference engines and written behaviour descriptions. Leave out internal fields and structures, internal event or error codes, loader limits and the order of checks inside a routine. Never describe how a behaviour description was produced, and no page suggests decompiling or disassembling anything.
8. **Reviewed by someone else.** Every new page and every substantive change is reviewed against the checklist below by a person or agent other than its writer before it is committed.

## Evidence kinds

| Kind | Means |
| --- | --- |
| `synthetic test` | A Cotoroid test with hand-built data shows the format or rule; name the test. |
| `original saves` | Observed in saves written by the original game. Say what was compared, never what a save contains. |
| `original play` | Observed by playing the original game. |
| `content structure` | Follows from the structure of the game's data files (which fields exist, which tables reference which), not from copying them. |
| `reference engine` | Agrees with xoreos, reone or KotOR.js; give the project and the commit. |
| `public documentation` | Community format documentation or modding references; give the title and a link. Never copy from it. |
| `behaviour description` | A written description of the original's behaviour from an outside researcher, not yet confirmed in play or in saves. Never makes a claim Confirmed on its own. (Observations a researcher recorded while playing the original count as `original play`.) |

## Status

| Status | Means |
| --- | --- |
| **Confirmed** | At least one evidence kind other than `reference engine` supports it for this game, and nothing contradicts it. |
| **Provisional** | Our best reading: a single weak source, a reference engine alone, or inferred from the other game. Cotoroid may have chosen a value; link the ADR. |
| **Unknown** | Not established. Listed under "Open questions". |

## Page template

```markdown
<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# <Subsystem>

Area: <formats and saves | rules and combat | scripts and dialogue | world and AI | presentation>
Games: KotOR I <Confirmed|Provisional|partial>, KotOR II <…>
Last reviewed: <YYYY-MM-DD>

<Two or three sentences: what this subsystem is and why it matters.>

## Summary

<The behaviour in a few bullets, true for both games unless marked.>

## KotOR I

<The behaviour in full: rules, order of steps, timings, formulas, edge cases.
Mark each claim's status where it is not Confirmed.>

## KotOR II

<"Same as KotOR I" for each part that is, with its own status, then what differs.
Never copy the KotOR I text with "(provisional)" added: say "not checked".>

## Edge cases

<Behaviour at the boundaries: empty lists, zero values, interrupted actions, area changes, saves mid-action.>

## Evidence

| Claim | KotOR I | KotOR II | Evidence kind |
| --- | --- | --- | --- |
| <short claim> | Confirmed | Provisional | original saves; synthetic test `<name>` |

## In Cotoroid

<Only where Cotoroid departs from the above, or chose a value for an Unknown. Link `specs/…` and `docs/adr/…`.>

## Open questions

- (KotOR I) <question>
- (KotOR II) <question>
```

## Review checklist

The reviewer answers each line yes or no, and returns findings, not edits.

1. No 2DA rows or values, quoted game strings or dialogue, resource lists, or plot description.
2. No playtest or private-note references, private paths or save contents.
3. Every claim names its game; nothing about one game is inferred from the other.
4. Every claim not Confirmed is marked, and every Unknown is an open question.
5. Every evidence row uses a kind from the table; reference-engine rows give a commit.
6. No run of eight or more words matches a source, apart from technical names and field lists (for scripts and dialogue pages, and pages the plan marks high-risk, compare against the sources; elsewhere spot-check). Run `uv run tooling/kb-overlap.py <page> <source>...`: it prints every shared run of eight or more words (change the length with `--min N`) and the share of the page's five-word phrases found in the sources, and exits 1 if there is a run.
7. "In Cotoroid" links the spec or ADR and does not restate it.
8. The page follows the template, links related pages, and is listed in `index.md`.

## Adding to the knowledge base

The knowledge base grows as behaviour is found out. Write the behaviour here first, then the code with synthetic tests.

**When you add a finding:**

1. Find the page the answer belongs to (`index.md`). If none fits, add one to the right area and to `index.md`.
2. Write the new behaviour into the page following the rules above, per game, with its status. A finding that covers one game changes that game's section only; the other game stays as it was, or becomes an open question.
3. Turn answered open questions into claims, and add new ones the finding raises.
4. Set `Last reviewed`, update the page's row in `index.md`, and have the change reviewed against the checklist before committing.

**When code changes behaviour** without a new finding from the original game (a bug found by a synthetic test, a reference engine read), update the page in the same change if the finding is about the original game; if it is only about Cotoroid, update the spec instead.

**When a page is wrong,** fix it and say what changed in the commit message. Do not keep superseded claims in the page; history is in Git.

**Sub-agents** writing pages are given this file and the page's sources; the coordinating agent has a different agent review the page, runs the inner-loop checks (including `leak-check`) and commits.
