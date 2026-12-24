# JRL (quest journal)

Implementation: `crates/cotoroid-formats/src/jrl.rs` over the GFF reader (`specs/formats/gff.md`), with the helpers in `gffview.rs`. Where this spec and the code differ, the code and its tests are authoritative.

Resource type id 2056, GFF file-type tag `JRL ` (version `V3.2`). KotOR I has **one** journal, `global.jrl`: it lives in `data/_newbif.bif` and K1CP replaces it with a copy in `Override/`. A journal is a list of **categories** (quests); each has **entries** (the states of the quest). A conversation or a script moves a quest by naming the category **tag** and an entry **id** (`Quest` / `QuestEntry` on a DLG node; `AddJournalQuestEntry` in scripts).

## References

| Project | Commit | Files read |
|---|---|---|
| xoreos (GPL-3.0) | `6774724d` | `src/aurora/types.h` (type id 2056); no JRL reader at this commit. `dlgfile.cpp` for the `Quest` / `QuestEntry` fields |
| reone (GPL-3.0) | `9417f636` | no JRL parser at this commit (searched `src/libs/resource/parser/gff/` and `src/libs`) |
| KotOR.js (GPL-3.0) | `002dfe03` | `src/engine/JournalCategory.ts`, `JournalCategoryEntry.ts`, `JournalEntry.ts` (the field labels), `src/resource/DLGNode.ts` L259-261 (journal update on a node) |
| PyKotor (oracle, licence unclear) | `5b7fb9c6` | `Libraries/PyKotor/src/pykotor/resource/generics/jrl.py` (field names only) |

Nothing was ported; labels are facts about the format.

## Structure

Root struct (id `0xFFFFFFFF`): `Categories`, a list.

Category struct (id = index): `Tag` (CExoString), `Name` (CExoLocString), `Priority` (DWORD), `PlotIndex` (INT, `-1` none), `PlanetID` (INT, `-1` none), `Comment` (CExoString), `Picture` (WORD, rare), `XP` (DWORD, rare), `EntryList` (list).

Entry struct (id = position in the category): `ID` (DWORD), `End` (WORD, non-zero marks a state that completes the quest), `Text` (CExoLocString), `XP_Percentage` (FLOAT).

## Typed view (`Jrl`)

Same guarantees as the DLG view: no panic, every field in a typed slot or in `Extra`, wrong-typed or repeated known fields kept and described, `to_gff` for synthetic files. `Jrl::category(tag)` matches the tag exactly; `category_ignore_case` is provided because no reference says how the engine compares tags. `JrlCategory::entry(id)` finds an entry by id.

`Jrl::validate` reports: categories without a tag, repeated tags, entries without an id, repeated entry ids in a category, and categories with no `End` entry.

## Real files (structure observed)

The stack holds `global.jrl` (vanilla: `data/_newbif.bif`; K1CP: also `Override/`, which wins) and, in a few module capsules, further JRL resources (3 in both profiles) that the quest checker does not use. All of them parse through the typed view. The figures below are for the winning `global.jrl`:

| | k1-vanilla | k1-patched |
|---|---|---|
| Categories / entries | 101 / 643 | 101 / 660 |
| `End` entries | 182 | 199 |
| Categories with an `End` entry | 93 of 101 | 93 of 101 |
| Categories with unique, present entry ids | 101 of 101 | 101 of 101 |
| Categories with a unique non-empty tag | 101 of 101 | 101 of 101 |
| Category `Priority` values | 0 to 4 | 0 to 4 |

The 8 categories without an `End` entry are listed by index in the `content check` journal section (the first five are 19, 24, 31, 35 and 40, in both profiles): quests that the journal never marks complete. That is a property of the content, not a reader problem. Between vanilla and K1CP the journal gains 17 entries, and `End` entries rise by 17, so the added entries are end states of existing categories; no category is added.

Struct ids: a category's struct id is its index, an entry's is its position in its category. Across all JRL resources seen, `Name` and `Text` always carry a talk-table reference and never embedded text; `Picture` (value 65535) and `XP` appear on 2 categories.
