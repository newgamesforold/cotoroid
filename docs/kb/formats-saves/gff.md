<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# GFF: the generic structured file format

Area: formats and saves
Games: KotOR I Confirmed, KotOR II Provisional
Last reviewed: 2026-12-19

GFF (Generic File Format) describes a tree: structs contain named, typed fields, and a field can itself be a struct or a list of structs. Almost every object the games describe is a GFF: creatures, items, doors, areas, dialogues, journals, and large parts of a saved game. The first four bytes of the file say which kind of object it is; the layout is the same for all of them.

Related pages: [2da-tlk.md](2da-tlk.md), [resources.md](resources.md), [dialogue-files.md](dialogue-files.md), [saves.md](saves.md).

## Summary

- One binary layout, version `V3.2`, for every GFF resource in both games. Integers are little-endian.
- A 56-byte header precedes six sections: structs, fields, labels, field data, field indices, list indices.
- A struct has a user-defined id and a set of fields. A field has a type, a label of at most 16 bytes, and either an inline value or a pointer into the field-data section.
- There are 19 field types (ids 0 to 18). Small numbers are inline; wide numbers, strings, vectors and blobs are in the field-data section; structs and lists are reached by index.
- Text is single-byte and uses the language's code page. A localised string carries a talk-table reference and any number of per-language, per-gender substrings.
- Resource names in fields are at most 16 bytes. KotOR II cuts a longer value to 16 bytes and loads on (Provisional).
- Which fields an engine reads is separate from which fields a file has. Some fields exist in files and have no effect.

## KotOR I

The layout is the same for every GFF resource; the sections below describe it, then the status of each part for KotOR I.

### Layout

The header has a 4-byte file type (for example a creature, item, dialogue or area tag), the 4-byte version `V3.2`, and six (offset, count) pairs. The struct, field and label pairs count 12-, 12- and 16-byte entries. The field-data, field-indices and list-indices pairs give a byte length. In the files examined the sections follow in that order with no padding.

| Section | Entry | Content |
| --- | --- | --- |
| Structs | 12 bytes | struct id, data-or-offset, field count |
| Fields | 12 bytes | type, label index, data-or-offset |
| Labels | 16 bytes | name, NUL padded; a 16-character name has no NUL |
| Field data | bytes | variable-length values |
| Field indices | 32-bit numbers | the field lists of structs that have more than one field |
| List indices | 32-bit numbers | a count followed by that many struct indices, per list |

The first struct is the root. The id of a struct is chosen by the file's schema; `0xFFFFFFFF` is common for the root.

**Struct field slot.**
- Zero fields: the slot is meaningless.
- One field: the slot is the index of that field in the field section.
- More than one: the slot points into the field-indices section at a run of consecutive field numbers.

#### Field types

| Id | Name | Where the value lives |
| --- | --- | --- |
| 0 | BYTE | inline, low byte, unsigned |
| 1 | CHAR | inline, low byte, signed |
| 2 | WORD | inline, low 16 bits, unsigned |
| 3 | SHORT | inline, low 16 bits, signed |
| 4 | DWORD | inline, 32-bit unsigned |
| 5 | INT | inline, 32-bit signed |
| 6 | DWORD64 | field data, 8 bytes |
| 7 | INT64 | field data, 8 bytes |
| 8 | FLOAT | inline, IEEE single |
| 9 | DOUBLE | field data, 8 bytes |
| 10 | CExoString | field data: 32-bit length, then bytes |
| 11 | CResRef | field data: 8-bit length, then bytes |
| 12 | CExoLocString | field data; see below |
| 13 | VOID | field data: 32-bit length, then raw bytes |
| 14 | Struct | struct index |
| 15 | List | byte offset into list indices |
| 16 | Orientation | field data, four floats |
| 17 | Vector | field data, three floats |
| 18 | StrRef | field data: size word (4) and a 32-bit talk-table reference |

Types 16 and 17 are stored in field data in KotOR files, not inline. Type 18 is read by xoreos and reone; KotOR.js does not read it. It does not occur in the patched files examined, so its use in the games is Unknown.

#### Localised strings (CExoLocString)

The value in field data is: a byte length of the rest, a talk-table string reference (`0xFFFFFFFF` means none), a count, and then that many substrings. Each substring has an id, a byte length and the text. The id is `language * 2 + gender`, where gender 0 is masculine or neutral and 1 is feminine. Unused bytes after the last substring but inside the stated length may exist and carry nothing. How the reference is resolved against the talk table, and why a string can have both a reference and embedded text, is on [2da-tlk.md](2da-tlk.md).

#### Lists

A list's field slot points at a count in the list-indices section; the struct indices follow. A list that is empty is normally written as a count of zero. A slot of `0xFFFFFFFF` is also read as an empty list.

### Text and names

- Labels, strings, resource names and substrings are single-byte text. The code page depends on the language: Windows-1252 for English and the Western European languages, a different page for Polish and for each East Asian language. See [2da-tlk.md](2da-tlk.md) for the language ids.
- Resource names are matched without case (see [resources.md](resources.md)); files may store them in mixed case.
- A CExoString may contain NUL bytes in principle; the games' own files do not use that.

### How the games use GFF

The file-type tag says what the object is. The resource types that are GFF, by kind of object:

| Kind | Resource types |
| --- | --- |
| Creature, item, door, placeable, trigger, waypoint, encounter, sound, store templates | `utc`, `uti`, `utd`, `utp`, `utt`, `utw`, `ute`, `uts`, `utm` |
| Dialogue | `dlg` |
| Area, area object list, module info | `are`, `git`, `ifo` |
| Journal | `jrl` |
| Faction table | `fac` |
| Palette and blueprint lists | `itp` |
| Interface layouts | `gui` |
| Saved characters and some save tables | `bic` and several fields in save archives |
| Generic or tool-defined | `gff`, `gic`, `dft` |

Templates (the `u**` types) are blueprints. An area's `git` lists the placed instances and may override template fields. Scripts attach by name in fields; the script format is on [scripts-format.md](scripts-format.md), dialogue structure on [dialogue-files.md](dialogue-files.md), saves on [saves.md](saves.md).

### Checked against the KotOR I files

- The layout above is Confirmed. Every GFF file in the patched install's Override folder re-serialised to identical bytes with a writer that numbers structs depth first, numbers fields in visit order, stores labels once in order of first use, does not deduplicate field data, and packs the sections without padding. Those files may have been written by the patch tooling, so this does not prove the layout equals the original toolset's. Provisional for BioWare-written files.
- A field present in a file need not be read. In dialogue nodes, a per-node field-of-view value exists and the engine ignores it. Provisional.
- Whether original files share field data between fields, carry slack inside a localised string, or ever use type 18 is Unknown.

## KotOR II

- **Layout.** Same as KotOR I: a 56-byte header, then structs, fields, labels, field data, field indices and list indices, with the same entry sizes. Provisional (behaviour description, high confidence).
- **Labels.** Fixed 16-byte entries, NUL padded; a label is matched on all 16 bytes, case-sensitively. A longer name is cut to 16 bytes when written, which is why several save labels look truncated. Provisional (behaviour description); the cut is Confirmed in saves (see [saves.md](saves.md)).
- **Types stored out of line.** Orientation (four floats) and Vector (three floats) live in the field-data section. A resource reference stores a one-byte length and the bytes, and its ASCII upper-case letters are written in lower case. Provisional.
- **Localised strings.** The substring id is `language * 2 + gender`. Provisional. A reader that finds unused bytes left inside the stated size after the last substring gives up on the string and returns the caller's default. Whether any original file has such slack is Unknown.
- **Small signed numbers.** A CHAR or SHORT is written sign-extended into its 32-bit slot, and read back from its low 8 or 16 bits without needing the extension. Provisional (behaviour description, high confidence).
- A file that is malformed in these ways (very deep nesting, shared structs, out-of-range sections) is not described. Unknown.
- A resource name field longer than 16 bytes is cut to 16 and the load goes on. The name is read as if it had been written short. Provisional.
- An area's trigger list is read only for entries whose struct id is 1. An entry with another id, including an empty one, is skipped without an error. Provisional. KotOR I: Not checked.
- Field semantics that differ between the games belong to the pages of the systems that read them.

## Edge cases

Readers and writers of different tools vary in the following ways. The original engine's own handling is Unknown for each unless said.

| Case | What varies |
| --- | --- |
| A struct reached twice, or a very deep chain | The format is a tree; shared structs and cycles are malformed. Reference engines differ in whether they guard against them. |
| Orphan structs, fields, labels | Legal; nothing reaches them. |
| Duplicate labels in one struct | Reference engines disagree on which one is found. |
| CHAR and SHORT in a 32-bit slot | Writers differ between sign extension and zero extension; only the low bytes matter. |
| Slot of a struct with no fields | Writers store `0` or `0xFFFFFFFF`; it carries no meaning. |
| Field-data read range | Reference engines read anywhere in the file; the section bounds are the format's own limits. |
| Floats | Passing a signalling NaN through a language float changes its bits in some tools. |
| Unknown field type | Its size is unknown, so nothing after it can be located; no reader can skip it. |
| Version `V3.3` | Another game's variant with a different language table; not a KotOR format. |

## Evidence

| Claim | KotOR I | KotOR II | Evidence kind |
| --- | --- | --- | --- |
| Header and section layout | Confirmed | Provisional | content structure; synthetic tests (`gff_read`, `gff_write` suites); reference engine xoreos `6774724d`, reone `9417f636`, KotOR.js `002dfe03`; behaviour description (KotOR II) |
| Field types 0 to 17 and their storage | Confirmed | Provisional | content structure; reference engine xoreos `6774724d`, KotOR.js `002dfe03`; behaviour description (KotOR II) |
| Substring id is `language * 2 + gender` | Provisional | Provisional | reference engine xoreos `6774724d`, reone `9417f636`; behaviour description (KotOR II) |
| Rewrite of the patched Override GFFs is byte-identical | Confirmed (for those files) | Not checked | content structure; synthetic test `gff_model_round_trips` for the model |
| Original-toolset files have the same layout | Provisional | Not checked | content structure (only patch-tool output examined) |
| Over-long resource names are cut to 16 bytes | Not checked | Provisional | behaviour description |
| Labels are 16 bytes, matched exactly; resource references are lower-cased on write | Not checked | Provisional | behaviour description |
| CHAR and SHORT written sign-extended, read from the low bits | Not checked | Provisional | behaviour description |
| Slack inside a localised string makes the read fail | Not checked | Provisional | behaviour description |
| Trigger entries with struct id other than 1 are skipped | Not checked | Provisional | behaviour description |
| Dialogue-node field-of-view field is ignored | Provisional | Not checked | behaviour description |
| Type 18 occurs in the games | Unknown | Unknown | — |

## In Cotoroid

Cotoroid's reader and writer policy (bounds, shared structs, nesting depth, text handling, names kept lowercase and untrimmed, empty slots) is in [specs/formats/gff.md](../../../specs/formats/gff.md). The KotOR II 16-byte cut is the `GameTraits` field `long_template_names_are_cut` in [specs/games.md](../../../specs/games.md).

## Open questions

- (KotOR I) What does an original toolset write in the slot of a struct with no fields, and does it sign-extend CHAR and SHORT?
- (KotOR I) Does any original file share field data between fields, carry slack in a localised string, or use field type 18?
- (KotOR I) What depth, sharing and size limits does the original loader apply?
- (KotOR I) Does the original loader also skip trigger entries whose struct id is not 1, and cut over-long resource names?
- (KotOR II) Does any original file carry slack in a localised string or share a struct?
- (KotOR II) Which fields does the engine ignore that the files still carry?
