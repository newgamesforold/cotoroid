<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# 2DA tables and TLK talk tables

Area: formats and saves
Games: KotOR I Confirmed, KotOR II partial (binary 2DA quirks Provisional, TLK not checked)
Last reviewed: 2026-12-17

Two formats hold almost all of the games' text and tabular data. A **2DA** is a table of strings that tells the engine how things behave: what a class gets, what an item does, which model an appearance uses. A **TLK** is a talk table: it maps a number (a string reference, or StrRef) to a line of text and an optional voice-over name. Files, scripts and tables carry StrRefs, not text.

Related pages: [resources.md](resources.md), [gff.md](gff.md), [dialogue-files.md](dialogue-files.md).

## Summary

- A 2DA has named columns, one row per entry and one string per cell. KotOR I ships the binary form `2DA V2.b` (Confirmed); KotOR II's tables use it too (Provisional).
- Row ids are the zero-based position of the row. Cells are text; numbers, flags, names and references are all read out of text by whoever uses the column.
- An empty cell is spelled `****` in text and stored as an empty string in binary. Both mean "no value".
- A table replaces another table of the same name as a whole. There is no row-level merge: a patch that changes one row ships the full table.
- A TLK starts with a 20-byte header, then 40 bytes per entry, then the text block. The entry for StrRef *n* is the *n*th record.
- StrRef `0xFFFFFFFF` (-1) means "no string". A reference past the last entry gives no text.
- Text is single-byte and uses the code page of the table's language.

## KotOR I

Both formats are laid out the same in the two games as far as is checked; [KotOR II](#kotor-ii) lists what differs. The checked status of KotOR I follows the two format descriptions.

### 2DA

#### Binary layout (`2DA V2.b`)

Integers are little-endian.

| Part | Size | Content |
| --- | --- | --- |
| Signature and version | 8 bytes | `2DA ` then `V2.b` |
| Newline | 1 byte | `0x0A` |
| Column names | variable | each name ends with a TAB; the list ends with one NUL |
| Row count | 4 bytes | N |
| Row labels | variable | N labels, each ended by a TAB |
| Cell offsets | 2 x N x C bytes | one 16-bit offset per cell, row by row, into the data segment |
| Data size | 2 bytes | declared length of the data segment |
| Data segment | variable | the cell strings, each ending in NUL |

A cell is the string found at its offset in the data segment, up to the next NUL. Many cells may share one offset; the original files store each distinct string once. Offsets are 16 bits, so the distinct text of a table cannot exceed 65,535 bytes.

An empty cell is the empty string, a lone NUL. Readers present it as `****`.

Some shipped files end names and row labels with NUL instead of TAB. The rest of the file is the same. Both separators occur in the shipped tables.

#### Text layout (`2DA V2.0`)

An older text form exists in the engine family: a signature line, a default-value line, a header line of column names, and one line per row with the row label first and cells separated by spaces or tabs. Quotes keep spaces inside a cell. Only xoreos reads it, and neither game ships it. Whether either game's engine reads it is Unknown.

#### Row ids and the label column

The first column has no name. It holds a **row label**, usually the row number as text. Lookups by row use the position, not the label, so a label that disagrees with the position does not change which row is read. A separate column named `label` is an ordinary text column that tools and humans use for orientation; the engine does not look rows up by it.

#### Cells and what they mean

Cell conventions as the reference engines and Cotoroid's table loaders read them. Provisional for both games: the original's own parsing is not established.

| Kind of cell | How it is read |
| --- | --- |
| Whole number | optional sign, decimal digits; hexadecimal with a `0x` prefix where a column holds a bit mask |
| Decimal number | a decimal string read as a float: ranges, radii, distances |
| Flag | blank is false; zero is false; non-zero is true |
| Name | a resource name (at most 16 bytes) such as a model, a script, or another table's name |
| Row reference | the row number of another table; a negative or blank value means none |
| String reference | a StrRef into the talk table |
| Free text | read as it is |

Leading and trailing white space in a number or name cell is ignored. Columns are found by name, matched without regard to case; if a name appears twice, the first one is used.

Generally, tables fall into these groups: entity tables (one row per class, feat, skill, base item, appearance, spell and so on), sub-tables selected by a name in a row of an entity table (per-level progressions), settings tables (one per mechanism, such as difficulty or camera), and UI and presentation tables. The rule pages say which columns each system reads.

#### How tables are found

A 2DA is a resource with type 2017, so the usual load order of [resources.md](resources.md) applies. A copy in `Override` hides the copy in the bulk archives for the whole table. The patches of both games work this way: they ship replacement tables. A table name is a resource name: at most 16 bytes, without case.

A missing table, a missing column or a malformed cell is an error in the code that reads it, not in the format. What the original game does for a missing column or an unreadable cell is Unknown.

### TLK

#### Layout

Signature `TLK `, version `V3.0`.

| Header field (20 bytes) | Content |
| --- | --- |
| signature, version | 8 bytes |
| language id | 32-bit |
| string count N | 32-bit |
| string-block offset S | 32-bit, from the start of the file |

The entry table starts at byte 20. Entry *i* is at `20 + 40 * i` and holds:

| Field | Size | Content |
| --- | --- | --- |
| flags | 4 | bit 0: text present; bit 1: voice-over present; bit 2: sound length present |
| voice-over name | 16 | NUL padded |
| volume variance | 4 | zero in every entry examined; no reference engine uses it |
| pitch variance | 4 | zero in every entry examined; no reference engine uses it |
| text offset | 4 | relative to S |
| text length | 4 | in bytes, no terminator |
| sound length | 4 | float, seconds |

Text lies at `S + offset`. In ordinary files the strings are stored in entry order with nothing between them, and S is the end of the entry table.

Jade Empire's `V4.0` is a different layout and is not a KotOR format.

#### Languages and code pages

The header's language id is the plain id, without gender. The text bytes follow the code page of that language, with no conversion.

| Id | Language | Code page |
| --- | --- | --- |
| 0 | English | 1252 |
| 1 | French | 1252 |
| 2 | German | 1252 |
| 3 | Italian | 1252 |
| 4 | Spanish | 1252 |
| 5 | Polish | 1250 |
| 128 | Korean | 949 |
| 129 | Chinese, traditional | 950 |
| 130 | Chinese, simplified | 936 |
| 131 | Japanese | 932 |

The ids and pages come from xoreos; reone and KotOR.js ignore the id, and KotOR.js assumes Windows-1252. A localised string inside a GFF carries its own ids as `language * 2 + gender`; that numbering is not the TLK header's.

#### StrRef values

| Value | Result |
| --- | --- |
| `0xFFFFFFFF` (-1) | no string; the empty string comes back and nothing is reported |
| 0 to N-1 | that entry |
| N or more, high byte clear | no text: xoreos and reone return an empty string; KotOR.js depends on the caller and can fail |
| any of the top 8 bits set | xoreos reads this as "use the alternate table" (the optional `live` table) and looks up the low 24 bits there, falling back to the main table; reone and KotOR.js give no text |

A StrRef is stored as an unsigned 32-bit number in TLK-aware files; GFF `StrRef` and localised-string fields are often read as signed.

#### Entries with missing flag bits

- Text bit clear: the entry has no text, whatever its offset and length say. An oracle tool (PyKotor) reads the text anyway.
- Text bit set and length zero: present but empty.
- Voice-over bit clear: xoreos and reone still return the stored name; KotOR.js does not. 
- Sound-length bit clear: the stored value is meaningless.

#### The two talk tables

`dialog.tlk` is the main table. It is not an archive resource: it is found by file name in the game root and takes no part in resource precedence. A patch replaces the file in place.

`dialogf.tlk` is an optional companion with the same layout. Where it exists and the speaker or reader is female, the female table is tried first, and an entry there wins even if its text is empty. In the games examined (KotOR I) no such file exists; an oracle tool describes it as belonging to a Polish release.

#### Strings in files versus the table

Most text the player reads comes from the talk table by StrRef. A GFF localised string may also embed text for specific languages and genders. Which one a game shows when both a StrRef and an embedded substring exist, and whether the embedded text is a fallback or an override, is Unknown.

### Checked against the KotOR I files

- **2DA.** The binary layout above is Confirmed (content structure; every binary 2DA of the patched Override folder re-serialises to identical bytes). Names and row labels end in TAB or NUL, as above. Empty cells have the empty-string form. The first column is a row label.
- **TLK.** The layout, the entry counts and the flag bits are Confirmed: both the unpatched and the patched `dialog.tlk` are English (id 0), contain only Windows-1252 text, have no gaps, overlaps or trailing bytes, and put the string block right after the entry table. Almost all entries carry text, voice-over and sound length (flags 7); a minority have a voice-over and no text (flags 6). 
- **Empty text.** The unpatched file stores offset 0 for an empty entry. The patched one stores the running offset. Neither is wrong; nothing reads the offset of an empty text.
- **Stray flag bit.** Some unpatched entries carry a flag bit above bit 2 with no text and no voice-over. The patch clears it. Nothing reads it.
- **Patching.** The community patch ships a replacement `dialog.tlk` with 32 more entries than the original. Whether they are all new and appended, and whether existing StrRefs keep their numbers, was not compared. Provisional.
- **Gender table.** No `dialogf.tlk` in the checked installs. Gender lookup in the original is Provisional (reference engine only).
- **Alternate table.** Whether the original uses the high-byte flag at all is Unknown.

## KotOR II

- **2DA, binary header.** The data-size field is not reliable in the games' patched files. Released patch tables store zero, a value too small for the cell text, or a value too large. The game loads such tables normally, so the field does not decide where the text is. Provisional, `behaviour description`.
- **2DA, other.** Same layout as KotOR I is expected. Not checked in detail.
- **TLK.** The talk table is mounted at startup alongside the other global resources (Provisional, `behaviour description`). The layout, languages, flags, gender table and alternate-table behaviour of KotOR II are not checked.
- **Zero-length tables.** A zero-byte table in a higher layer shadows the real one; the game loads it as a table with no rows and no columns. Provisional, `behaviour description` (see [resources.md](resources.md)).
- **Cell values and column sets** differ between the games; that is content and lives with the systems that read them.

## Edge cases

- **Duplicate column names.** Allowed by xoreos, reone and KotOR.js, which find the first; PyKotor fails the load.
- **Row-label mismatch.** A label that is not the row number is allowed. The position decides.
- **Empty table.** With no cells, some writers omit the data-size field.
- **Offset out of range.** An offset outside the data segment, or a string with no terminator in it, is a malformed table. The reference engines read stray bytes beyond the segment.
- **Non-ASCII bytes.** Cells hold single-byte text; PyKotor truncates a cell at the first non-ASCII byte.
- **A literal `****` in the data segment** reads as empty, the same as the empty string.
- **Row reference out of range.** A non-negative reference past the end of the target table is not an error in the format. The original's behaviour is not established, except that one column choosing a computer panel style clamps an out-of-range value to the first row (Provisional, KotOR I).
- **Text in non-Western languages.** A TLK in language 5 or 128 to 131 is not Windows-1252.
- **Text with NUL inside the counted length.** Reference engines cut at the first NUL. None was seen in the installs checked.
- **StrRef above 16,777,215.** Not addressable by the reference engine that masks the top byte.
- **Out-of-range extent in a TLK entry.** No reference engine reports it. Behaviour differs from empty string to a thrown error.

## Evidence

| Claim | KotOR I | KotOR II | Evidence kind |
| --- | --- | --- | --- |
| Binary 2DA layout | Confirmed | Provisional | content structure; synthetic tests (`twoda` suite); reference engine xoreos `6774724d`, reone `9417f636`, KotOR.js `002dfe03` |
| NUL as separator in some shipped tables | Confirmed | Not checked | content structure; synthetic test `nul_separated_names_and_labels_parse_like_tab_separated_ones` |
| Data-size field ignored by the loader | Not checked | Provisional | content structure (the wrong sizes stored); behaviour description (the loader's tolerance); synthetic tests `a_wrong_declared_size_does_not_matter`, `a_zero_declared_data_size_means_the_rest_of_the_file` |
| Empty cell reads as no value | Confirmed | Provisional | content structure; reference engine xoreos `6774724d`, KotOR.js `002dfe03` |
| Duplicate column names: first wins | Provisional | Not checked | reference engine xoreos `6774724d`; synthetic test `duplicate_column_names_resolve_to_the_first` |
| Whole table replaced by an Override copy | Provisional | Provisional | content structure (patches ship whole tables); reference engine xoreos `6774724d` |
| Zero-length table loads as empty | Not checked | Provisional | behaviour description |
| Talk table mounted at startup | Not checked | Provisional | behaviour description |
| Row id is position | Provisional | Not checked | reference engine xoreos `6774724d`, reone `9417f636` |
| TLK header, entry layout, flag bits | Confirmed | Not checked | content structure; synthetic tests in `crates/cotoroid-formats/src/tlk.rs` (`canonical_round_trip_is_byte_identical`, `both_empty_offset_conventions_round_trip_byte_exactly`); reference engine xoreos `6774724d`, reone `9417f636` |
| Language ids and code pages | Provisional | Not checked | reference engine xoreos `6774724d` |
| StrRef -1 and out-of-range give no text | Provisional | Not checked | reference engine xoreos `6774724d`, reone `9417f636` |
| High-byte StrRef selects alternate table | Unknown | Unknown | reference engine xoreos `6774724d` only |
| Female table tried first | Provisional | Not checked | reference engine xoreos `6774724d` |
| Patched KotOR I table has more entries | Confirmed | Not checked | content structure |
| Computer panel row out of range clamps to first | Provisional | Not checked | behaviour description |

## In Cotoroid

Cotoroid ignores the 2DA data-size field (KotOR II patch tables need it) and does not interpret the TLK alternate-table flag in the format layer. Reader and writer policy is in [specs/formats/2da.md](../../../specs/formats/2da.md) and [specs/formats/tlk.md](../../../specs/formats/tlk.md); the rule tables' column conventions are in [specs/rules-data.md](../../../specs/rules-data.md).

## Open questions

- (KotOR I) What does the original do for a missing column, an unreadable cell or a row reference past the end of a table?
- (KotOR I) Does the original read the alternate-table StrRef flag, a `dialogf.tlk`, or the text `V2.0` form?
- (KotOR II) Does the engine read the text `V2.0` form?
- (KotOR I) When a localised string has both a StrRef and embedded text, which does the game show?
- (KotOR II) Are the 2DA, TLK and GFF layouts identical to KotOR I's, and does the game ship a `dialogf.tlk`?
- (KotOR II) Which languages and code pages does its talk table use, and does it use the alternate-table flag?
- (KotOR II) Does the loader still ignore the data-size field in the released game, and what do consumers do with a zero-length table in play?
