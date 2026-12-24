<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Resources: archives, the Override folder and load precedence

Area: formats and saves
Games: KotOR I partial (container layouts Confirmed, precedence mostly Provisional), KotOR II partial (container layouts and precedence Provisional)
Last reviewed: 2026-12-19

Every piece of game data (models, scripts, tables, areas, sounds) is a resource: a name of at most 16 characters plus a numeric type. The game finds the bytes for a name and type by searching a stack of sources in a fixed order. This page describes the containers that hold resources, the order of the search, and what each game mounts at startup. The formats inside the containers have their own pages: [gff.md](gff.md), [2da-tlk.md](2da-tlk.md), [models.md](models.md), [textures.md](textures.md), [audio.md](audio.md), [scripts-format.md](scripts-format.md).

## Summary

- A resource is identified by the pair (name, type id). The name is at most 16 bytes and compared without regard to case. The same name with two types is two resources.
- Bulk data lives in **KEY/BIF** archives. The KEY file is an index of names; the BIF files hold only bytes, offsets and types.
- Modules, dialogue sets, texture packs, lip-sync sets and saves are **ERF-family** archives (ERF, MOD, SAV, HAK share one layout). **RIM** is a second, read-only archive layout used for modules and global screens.
- Loose files in an **Override** folder beat the bulk archives. This is how patches and mods replace content without touching archives.
- A module is made of several capsules chosen when the module is entered. A `.mod` file, when present, stands in for the stock capsules of that module (KotOR II: at least `_s.rim` and `_dlg.erf`).
- A lookup returns the first source in precedence order that has the name and type.
- KotOR II: a source that holds an empty entry still wins over lower sources (Provisional; KotOR I not checked).
- The container formats are Confirmed for KotOR I and Provisional for KotOR II, with the same layouts. The games differ in which archives exist, how some are ordered and how far the Override folder is read.

## KotOR I

The containers, identity rules and module capsules below hold for KotOR I; KotOR II differences are under [KotOR II](#kotor-ii). Layer order and patch effects for KotOR I follow.

### Resource identity

| Part | Rule |
| --- | --- |
| Name | At most 16 bytes in every archive and in every GFF field. Archives store it NUL padded and without a terminator when it is exactly 16 bytes. |
| Case | Names, extensions and folder names are matched case-insensitively. Reference engines all fold case before comparing. |
| Type | A numeric id. Ids below 2000 are generic (image, audio, text, ini); 2000 to 2999 and 3000 to 3999 hold the game's own formats (models, scripts, templates, areas, layouts and so on); 9997 to 9999 are the container types themselves. Unknown ids are legal and must be kept, never dropped. |
| Loose file | The stem is the name and the extension picks the type. A file with an unknown extension is ignored. |

Two type ids are easy to mix up: 2011 is a module archive (`mod`) and 2057 is a save archive (`sav`). One reference engine labels 2057 as a module.

### KEY and BIF

`chitin.key` indexes the install's bulk archives: it names each BIF file and gives every resource a name, a type and a 32-bit resource id. The BIFs themselves store no names.

Finding a resource is three steps: the KEY entry gives a BIF and a row; the BIF's table gives offset and size for that row; the bytes follow.

**KEY (version `V1  `).** All integers are little-endian.

| Part | Content |
| --- | --- |
| Header, 64 bytes | signature, version, BIF count, resource count, offset of the BIF table, offset of the key table, build year and day, reserved bytes |
| BIF table, 12 bytes per entry | file size, offset of the file name, name length, a bit set naming the media that held the file |
| File names | Relative to the game root, with `\` separators. The stored length includes the terminating NUL. |
| Key table, 22 bytes per entry | 16-byte name, 16-bit type, 32-bit resource id |

The resource id splits in two: the top 12 bits are the index into the BIF table, the low 20 bits are the row inside that BIF. xoreos, reone and KotOR.js agree on this split.

**BIF (version `V1  `).** A 20-byte header holds the count of variable resources, a count of fixed resources and the offset of the resource table. The fixed count is zero in every KotOR file. Each table row is 16 bytes: id, offset from the start of the file, size, type. Here the type field has 32 bits; the KEY gives it only 16. In original files each row id matches the KEY id of the entry pointing at the row. Readers address rows by position and ignore the stored id.

The KEY is authoritative for names. If a BIF row and its KEY entry disagree on the type, one reference engine trusts the BIF.

A BIF listed in the KEY but missing on disk is an error. A file in `data/` that the KEY does not mention is ignored.

### ERF family and RIM

**ERF, MOD, SAV, HAK (version `V1.0`).** One layout; only the signature differs. It carries names, so each entry is addressed by name and type.

| Part | Content |
| --- | --- |
| Header, 160 bytes | signature, version, language count, description size, entry count, offsets of the description, key list and resource list, build year and day, description string reference, reserved bytes |
| Localized description | `language count` pieces of text, each with an id (`language * 2 + gender`), a byte length and the text |
| Key list, 24 bytes per entry | 16-byte name, 32-bit resource id, 16-bit type, 16 unused bits |
| Resource list, 8 bytes per entry | offset from the start of the file, size |

The key at position *i* belongs to the resource at position *i*. The stored resource id equals the entry index in every archive checked, so engines that use the id and engines that use the position get the same answer. A reader should use the position.

**RIM (version `V1.0`).** A 120-byte header (reserved word, entry count, offset of the entry table) is followed by 32-byte entries: 16-byte name, 32-bit type word, id, offset, size. The type word occupies 32 bits on disk, but readers use only its low half. Original RIM files align each data block to 16 bytes.

**What each is used for.**

| Container | Used for |
| --- | --- |
| `.mod` (ERF with `MOD ` signature) | a module as one file; lip-sync sets; community module replacements |
| `.erf` | texture packs, a patch archive, dialogue archives of KotOR II |
| `.sav` | a saved game (see [saves.md](saves.md)) |
| `.rim` | stock modules and global front-end resources |

Duplicate (name, type) pairs inside one container are legal. The reference engines disagree on which one wins. No original container checked has a duplicate.

### Loose folders

| Folder | Holds | Notes |
| --- | --- | --- |
| `Override` | any resource type as loose files | highest-priority layer; see below |
| voice-over folder (`streamwaves` in KotOR I, `streamvoice` in KotOR II) | WAV voice lines | searched through subfolders |
| `streamsounds`, `streammusic` | WAV effects and music | searched through subfolders |
| `movies` | BIK videos | found by name |
| `lips` | `.mod` archives of lip-sync data | per module and global sets |
| `rims`, `modules` | RIM and MOD archives | |
| `TexturePacks` | ERF texture packs | |

### Override folder

Each loose file with a recognised extension is a candidate. It outranks the bulk archives, the patch archive and the texture packs. K1CP, TSLRCM and K2CP deliver most of their changes this way.

### Module capsules

A module is entered by name. The game builds that module's capsule set on entry and keeps it until the module changes. Leaving a module drops its capsules and adds the next module's; every global layer stays.

Candidate files in `modules/`, matched without case:

| File | Meaning |
| --- | --- |
| `<name>.mod` | a whole module in one ERF |
| `<name>.rim` | the main capsule of a stock module |
| `<name>_s.rim` | the supplemental capsule of a stock module |
| `<name>_dlg.erf` | dialogue archive, KotOR II only |

Module names, as reone enumerates them: every `.mod` stem plus every `.rim` stem not ending in `_s` (Provisional; one reference engine).

### Layer order (highest first)

Status for the whole list: **Provisional**. Confirmed means the layout and the existence of each layer; the relative order of most layers rests on reference-engine agreement and on content structure, not on observing the original game.

1. **Override**, top level plus a `textures` subfolder. Files in any other subfolder are ignored. (Provisional; the reference engines split on recursion.)
2. **Current module capsules.** If `<name>.mod` exists it is the whole set and `.rim` and `_s.rim` are not consulted, even for a name the `.mod` lacks. Otherwise `_s.rim` is searched before `.rim`. (Provisional. Two reference engines layer the `.mod` over the RIMs instead of replacing them; the difference only shows for a `.mod` that is missing a name the RIMs hold, and the stock patched modules do not have that gap in anything referenced.) `_dlg.erf` is not loaded in KotOR I; dialogues sit in `_s.rim`.
3. **Module lip-sync set** `lips/<name>_loc.mod`, then the global lip-sync set. Types are disjoint from the module's, so position is not observable except against an Override lip file.
4. **Patch archive** `patch.erf` in the game root. It outranks the bulk archives. It holds about a hundred entries of several types; a handful also exist in the KEY, mostly with a different size. (Provisional; one reference engine ranks it below the KEY, under which the archive would have no effect.)
5. **Quality texture pack.** Exactly one of three packs, chosen by the texture-quality setting (high, medium, low). The GUI pack is always mounted. (Pack selection Confirmed by content structure and all reference engines; quality pack above GUI pack Provisional, no name is in both.)
6. **Loose stream folders** and movies. Loose WAV files outrank the same names in the KEY. (Provisional; one reference engine consults the KEY first.)
7. **GUI texture pack.**
8. **Global RIMs** in `rims/`. Every key they hold is also in the KEY with the same size, so the layer is not observable. (Provisional.)
9. **KEY and BIFs.** If one name and type is listed twice, the later KEY entry wins. No original KEY has a duplicate. (Provisional.)

Not part of the stack: the talk table (see [2da-tlk.md](2da-tlk.md)), loose files in the game root, and the Xbox-only `_a.rim` and `_adx.rim`.

### Texture lookup across types

A texture request tries two types, TPC and TGA. The search goes layer by layer; inside one layer TPC beats TGA. A TGA in a higher layer beats a TPC in a lower one. No layer of the original install holds both for one name. (Provisional; xoreos tries both types this way, KotOR.js looks for TPC only.)

### What patches change

K1CP delivers content in four ways only: Override files, `.mod` files placed next to the stock RIMs, replaced loose WAV files, and a replaced talk table. It does not edit the KEY, any BIF, the patch archive, RIMs, texture packs or lip-sync sets. (Confirmed, content structure.) This is why a `.mod` has to take priority over the stock RIM pair: the RIMs are left on disk beside it.

## KotOR II

### Container formats

Same as KotOR I: the KEY, BIF, ERF (with its MOD and HAK signatures) and RIM layouts have the same signatures, header sizes and entry sizes as the tables above. Provisional (behaviour description; no KotOR II archive was compared here).

### Module capsules

- A readable `<name>.mod` is the base. It takes the place of the stock `_s.rim` and `_dlg.erf`: a lookup that misses in the `.mod` goes straight to the lower layers. Whether it also stands in for the main `.rim` is Unknown. (Provisional, `behaviour description`.)
- With no `.mod`, `_s.rim` outranks `_dlg.erf` (RIM category over second-tier ERFs). The place of the main `.rim` against `_s.rim` is Unknown (see open questions). KotOR I's order is `_s.rim` before `.rim`. (Provisional.) The `GameTraits` fields are `module_dlg_erf` and `module_rim_before_s_rim` in [specs/games.md](../../../specs/games.md).
- On entering a module the game first looks in the `rims` folder for `<name>_a.rim` and `<name>_adx.rim` and mounts whichever exist. Which installs carry them is not checked for KotOR II. Because they join the RIM category they outrank the `.mod` (a lower category) and the `_dlg.erf`. (Provisional, `behaviour description`.)
- The category of an archive, not the order of mounting, decides first; mounting order only decides within a category (see the lookup categories below). So `_s.rim` outranks `_dlg.erf`, and any RIM outranks a `.mod`. (Provisional.)
- Damaged archives, saved module state and the rest of the module lookup: Unknown (see open questions).

### Startup mounting (Steam release)

All Provisional (`behaviour description`).

- No Windows Registry lookup is made in the Steam release. Aliases (override, saves, lips, rims, modules, movies, texture packs and so on) default to relative `./` folders and are replaced by entries in an `[Alias]` section of `swkotor2.ini`.
- The active Steam language, default English, picks a localised folder and an optional mods folder that the settings screen can switch on.
- Folders of up to thirty subscribed Workshop items are appended as extra mounts, in the order the Steam client returns them, each contributing its own `override` folder next to the main one. The order Steam itself returns is not known.
- The base `Override` folder is mounted first and every extra `override` folder after it. A later mount outranks an earlier one, so from the top: the mods folder (when enabled), the last Workshop item down to the first, the localised folder, then the base `Override`.
- The patch archive is requested at startup whether or not the file exists. On the base Steam install it does not, and the failed mount is dropped without a message.
- The texture-quality setting (0, 1, 2) selects a row of `texpacks.2da`, which names the quality pack and the GUI pack. Lip-sync archives for the current module and for the global set are mounted, and so is the optional `LIVE1` to `LIVE<n>` content.
- The global RIM archive is mounted when its resource exists.

### Lookup categories

The search runs through these categories, highest first, and inside each category the most recently mounted source first. (Provisional.)

1. mounted directories (the `Override` folders and any temporary directory)
2. first-tier ERFs (the patch archive)
3. mounted RIMs (the global RIM and the module's RIMs)
4. second-tier ERFs (texture packs, lip-sync archives, a localisation archive when present, the module's `.mod` and `_dlg.erf`)
5. the KEY and its BIFs

A hit in a higher category hides lower ones purely because the name and type exist there, whatever the byte length.

### Override scope

The game scans the files directly in `Override` and the files directly inside each folder one level below it, whatever those folders are named. Nothing deeper is read. A name already registered in the same table is skipped. (Provisional.) KotOR I is narrower: the top level plus `textures`. The `GameTraits` field is `override_scope`.

### Empty and malformed entries

- A zero-byte file or archive entry is registered like any other and shadows a non-empty copy below it. Consumers then see length zero: a table loads as empty, a compiled script is refused for lacking its header. The patched install carries dozens of zero-byte files, nearly all of them lip files; the unpatched one carries none. (Provisional, `behaviour description`.)
- The GFF name loader keeps at most 16 bytes of a longer name instead of failing; see [gff.md](gff.md).
- A binary table whose stored data size is zero loads normally; see [2da-tlk.md](2da-tlk.md). A script resource that holds source text instead of compiled code is refused at the header and never runs; see [scripts-format.md](scripts-format.md). (Provisional, `behaviour description`.)

## Edge cases

- **Incomplete `.mod`.** In KotOR II a `.mod` that lacks a name hides the stock capsules' copy of it. (Provisional.)
- **Case.** A file `M12AB.mod` serves module `m12ab`. Fold case with ASCII rules only; locale-dependent folding changes names.
- **Names over 16 bytes.** An archive field cannot hold them. A loose file's stem can be longer; the original game cuts it to 16 bytes (Provisional, KotOR I), so two loose files that differ only after byte 16 would collide there.
- **Duplicate loose files.** Two loose files with the same name and type in one folder tree have no defined order in the references.
- **Missing pieces, optional:** Override folder, patch archive, `rims` folder, lip-sync archive, one texture pack.
- **Missing pieces, fatal:** the KEY, a BIF the KEY names, the stock RIM of a module that has no `.mod`.
- **Offsets outside the file.** No reference engine checks that an entry lies inside its archive; a bad entry only fails when it is read.
- **Same name, several types.** Resolving `(name, type)` never falls back to another type except in the texture rule above.

## Evidence

| Claim | KotOR I | KotOR II | Evidence kind |
| --- | --- | --- | --- |
| KEY, BIF, ERF, RIM layouts as described | Confirmed | Provisional | KotOR I: content structure; synthetic test (archives suite in `crates/cotoroid-formats/tests/archives.rs`); reference engine xoreos `6774724d`, reone `9417f636`, KotOR.js `002dfe03`. KotOR II: behaviour description |
| KEY resource id splits 12 and 20 bits | Confirmed | Not checked | content structure; reference engine xoreos `6774724d`, reone `9417f636` |
| Fixed-resource count is zero in every BIF | Confirmed | Not checked | content structure |
| ERF key id equals entry index | Confirmed | Not checked | content structure |
| Override above the bulk archives | Provisional | Provisional | reference engine xoreos `6774724d`, reone `9417f636`, KotOR.js `002dfe03`; behaviour description (KotOR II) |
| Override scope: top level plus textures (I); one folder level (II) | Provisional | Provisional | behaviour description |
| A `.mod` replaces the stock capsules | Provisional | Provisional | behaviour description (KotOR II); content structure (K1CP ships `.mod` files beside untouched RIMs); synthetic tests `mod_replaces_rim_pair`, `mod_absent_uses_rim_pair` |
| Stock order `_s.rim` before `.rim` | Provisional | Not checked | reference engine xoreos `6774724d`, reone `9417f636` |
| Stock order: `_s.rim` above `_dlg.erf` | Not checked | Provisional | behaviour description |
| Category decides before mounting order; RIMs outrank a `.mod`; extra `_a` and `_adx` RIMs from the `rims` folder | Not checked | Provisional | behaviour description |
| Patch archive above the KEY | Provisional | Provisional | reference engine xoreos `6774724d`, reone `9417f636` (KotOR I); behaviour description (KotOR II) |
| One quality texture pack by setting | Confirmed | Provisional | content structure; reference engine xoreos `6774724d`, reone `9417f636`, KotOR.js `002dfe03` |
| Loose streams above the KEY | Provisional | Not checked | reference engine xoreos `6774724d`, reone `9417f636` |
| Last duplicate KEY entry wins | Provisional | Not checked | reference engine xoreos `6774724d`, KotOR.js `002dfe03` |
| Zero-byte entry shadows lower copies | Not checked | Provisional | behaviour description |
| Steam release uses no registry; alias defaults relative; lookup categories | Not checked | Provisional | behaviour description |
| Extra mounts and their order: mods folder, Workshop items, localised folder, base `Override`; patch archive requested and silently skipped | Not checked | Provisional | behaviour description |

## In Cotoroid

Cotoroid departs from the original in two places.

- It does not truncate a loose file stem longer than 16 bytes. It indexes it under its full lowercase name up to 64 bytes, so the stem never collides with a 16-byte name.
- It reads the texture quality from its own profile option, not from `swkotor.ini`.

Where the original is not known Cotoroid picked a rule (for example last duplicate wins). See [specs/resources.md](../../../specs/resources.md), [ADR-0007](../../adr/0007-resource-precedence.md) and [specs/games.md](../../../specs/games.md). Format readers: [specs/formats/key-bif.md](../../../specs/formats/key-bif.md), [specs/formats/erf-rim.md](../../../specs/formats/erf-rim.md).

## Open questions

- (KotOR I) Does the original read module capsules as one replaced set when a `.mod` is present, or layer the `.mod` over the stock RIMs? Only a `.mod` that lacks a referenced name distinguishes the two.
- (KotOR I) Which ranks higher, an Override file or the same name in the current module's capsules? No K1CP Override key is in any stock module, so content cannot decide it.
- (KotOR I) Which global RIMs and which lip-sync sets does the original actually load?
- (KotOR I) Is the patch archive really above the KEY, and loose streams above KEY WAVs, in the original?
- (KotOR I) Which duplicate wins in a KEY, an ERF or a RIM?
- (KotOR II) Where does the main `<name>.rim` sit against `_s.rim`, and does a present `.mod` also replace it? Mounting recency inside a category would put `_s.rim` above a main RIM mounted before it.
- (KotOR II) How do special area archives, damaged archives and saved module state take part in module lookup?
- (KotOR II) In what order does the Steam client hand over several Workshop items? What do non-Steam (retail or GOG) installs mount?
- (KotOR II) What do consumers do with a zero-byte lip or camera file in play?
