<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Textures: TPC, TGA and TXI

Area: formats and saves
Games: KotOR I partial (file layouts Confirmed, lookup and blending Provisional), KotOR II partial (lookup, alpha and blending Provisional; file layouts not compared pixel by pixel)
Last reviewed: 2026-12-20

Textures reach the games in two image formats, TPC and TGA, plus a small text sidecar, the TXI, that tells the renderer how to use the image: blend mode, environment map, bump map, animation grid. The same texture name can exist as several files in several containers. Which image wins, which TXI wins and how alpha is read are separate rules. Mods rely on all three.

Where containers sit in the lookup order is in [resources.md](resources.md). Models name their textures in [models.md](models.md).

## Summary

- TPC is BioWare's container: a 128-byte header, pixel data for each layer and mip level, then TXI text.
- A TPC is uncompressed (greyscale, RGB or RGBA) or S3TC compressed (DXT1 for RGB, DXT5 for RGBA).
- A cube map is a TPC or TGA whose height is exactly six times its width: six square faces stacked.
- TGA files are ordinary Truevision files, almost all square and 32-bit.
- TPC stores rows bottom first, like an OpenGL upload.
- The TXI is found by name, independent of which image wins. A loose TXI replaces an embedded one outright; they are never merged.
- Default opacity is the image's alpha channel. TXI `blending` selects cut-out or additive. An active bump pass overrides additive blending.
- TXI keys are case-insensitive. The `blending` values are case-sensitive.
- KotOR II: same lookup, alpha and blending rules as KotOR I, all Provisional; the cross-format tier ranking has low confidence; only the fall-back of a missing texture-quality setting differs.

## KotOR I

### TPC layout

All integers are little-endian.

| Offset | Size | Field |
| --- | --- | --- |
| 0 | 4 | data size. **0 = uncompressed.** Otherwise the byte length of mip 0 of one layer of a compressed image |
| 4 | 4 | a float the readers keep but do not use (non-zero in nearly every file, so it cannot tell which textures are alpha tested) |
| 8 | 2 | width |
| 10 | 2 | height |
| 12 | 1 | encoding: 1 greyscale, 2 RGB, 4 RGBA |
| 13 | 1 | mip count per layer |
| 14 | 114 | padding |
| 128 | | pixel data: for each layer, each mip from largest to smallest |
| after | | the TXI text (may be empty, may end in NUL) |

Pixel formats:

| Data size | Encoding | Format | Bytes per mip of w x h |
| --- | --- | --- | --- |
| 0 | 1 | greyscale | `w * h` |
| 0 | 2 | RGB, byte order R G B | `3 * w * h` |
| 0 | 4 | RGBA, byte order R G B A | `4 * w * h` |
| non-zero | 2 | DXT1 | `ceil(w/4) * ceil(h/4) * 8` |
| non-zero | 4 | DXT5 | `ceil(w/4) * ceil(h/4) * 16` |

Status: Confirmed (a reader built on this table parses every TPC in the checked KotOR I installs, all five combinations occur, and an independent decoder agrees with the pixel output to within a few levels per channel).

An encoding of 12 (an Xbox swizzled format) is described by reference engines but no PC file uses it. It is not supported.

### Mipmaps

- Mip *n+1* has each side halved, never below 1 (`8x2` goes to `4x1`, `2x1`, `1x1`).
- A tiny compressed mip still occupies a whole block: 8 bytes for DXT1, 16 for DXT5. Compressed mips are padded to whole 4x4 blocks.
- The stored mip count equals the length of the chain down to 1x1 in every checked file. A count of 0 reads as 1. A count larger than the chain stops at 1x1; leftover bytes belong to the TXI.
- Mips are stored face by face for cube maps: face 0 mip 0, face 0 mip 1, and so on, then face 1.
- The header data size for compressed files should equal the size computed from the width and height. A few shipped files state a different size. A larger stated size means mip 0 ends in padding, and the later mips start after that padding. If the file is too short for the chain with the stated size but long enough for the computed one, the computed size is right (four tiny DXT1 files).

### Cube maps

A TPC with height exactly six times its width is a cube map. Faces are `width x width`, in file order. For a compressed cube map the data size is the byte size of one face's first mip. Reference engines apply a fix-up after loading (swap two faces and rotate others by quarter turns) because of the order the original stored them; whether the original engine does the same is Provisional. TGA cube maps use the same height rule (six squares stacked vertically).

### Orientation

The TPC stores the bottom row first, for compressed and uncompressed data. A bottom-left origin TGA also stores the bottom row first. When a TPC is turned into an image with row 0 at the top, rows must be flipped, and texture v coordinates become `1 - v` when UVs assume a top-left origin. Status: Provisional.

### Compressed block decoding

- A 565 colour expands by bit replication, so full white is 255. Some decoders truncate and give 248; the two differ by up to 7 levels in a channel.
- DXT1 colour block: two 565 colours and sixteen 2-bit indices, row-major, least significant bits first. If the first colour is greater than the second (compared as 565 values), four colours are used (the two ends and the thirds). Otherwise three colours are used (the two ends and their midpoint) and index 3 is black. DXT5 colour blocks always use four colours.
- KotOR's DXT1 textures are the RGB encoding with no alpha. Index 3 is opaque black in a renderer that treats them as RGB. A decoder that makes it transparent produces cut-outs the original does not show. Status: Provisional.
- DXT5 alpha block: two 8-bit end values and sixteen 3-bit indices. If the first end is greater than the second, there are eight values (the ends and six interpolated). Otherwise there are six (the ends, four interpolated, and fixed 0 and 255).

### TGA

A plain Truevision TGA: an 18-byte header, an image id, an optional colour map, then pixels. Types in use are true-colour (2), greyscale (3) and their run-length forms (10, 11). Depths are 24 (BGR), 32 (BGRA) and 8 (greyscale). Nearly all shipped TGAs are small square 32-bit images (2x2 up to 512x512) with real alpha. Descriptor bit 5 set means the first stored row is the top; clear (the usual case) means it is the bottom. Bit 4 means right-to-left rows. RLE packets may cross a row boundary. Status: Confirmed (every TGA in the checked installs parses).

### Animated textures

An image that a TXI marks with a cycle procedure, a column count, a row count and a frame rate is a flipbook: the image is `numx * numy` frames. Retail cycle TPCs store a mip count of 1 and a payload that is exactly the frames' full mip chains, frame after frame. A cycle declared in a loose TXI over a normally mipped image is a single image with a normal chain. Status: Provisional for how the original steps through frames; Confirmed for the layout of the checked files.

### TXI text

The TXI is the text after the last mip of a TPC, or a loose `.txi` resource. It is a list of lines, each a key and its value. Block directives (`upperleftcoords`, `lowerrightcoords`, `dbmapping`) take the next *N* lines as their body. Everything else is one line. Directives used for rendering:

| Directive | Meaning |
| --- | --- |
| `blending` | `additive` or `punchthrough`; anything else leaves the default |
| `envmaptexture` | name of an environment map for reflections |
| `bumpmaptexture` | name of a bump (normal) map |
| `bumpyshinytexture` | name of a bump-shiny map used for specular and environment shine |
| `proceduretype`, `numx`, `numy`, `fps` | flipbook animation (cycle) |

Keys are matched case-insensitively. The `blending` values are matched **case-sensitively**, in lower case. A line written with an upper-case `Additive` has a recognised key and an unrecognised value, so it leaves default blending. Status: Provisional.

A TXI parsed from a loose file and a TXI embedded in a TPC go through the same parser and drive the same rendering. Status: Provisional.

### Which image and which TXI win

Containers are searched in a fixed order when a single type is demanded:

1. the primary override folder and active archives;
2. the secondary override list (a textures subfolder and the patch folder);
3. global archives;
4. the active texture-pack archive (picked by the texture quality row of `texpacks.2da`);
5. base game archives.

**Image format.** Candidates are TPC, then TGA, then DDS, then BMP. Within the same container tier, TPC wins. A different format beats TPC only when it sits in a tier ranked above it. Across formats the effective tiers rank: primary override above global archives, above the patch, textures subfolder and texture pack tier, above base archives. Status: Provisional.

**TXI.** The TXI lookup runs independently of the image lookup:

1. Look for a loose TXI with the texture's name in every container. If any exists (even an empty one), it is the TXI.
2. Only if no loose TXI exists, look for a TPC of that name in every container and use its embedded TXI.

The lookup does not ask which image won. Two consequences:

- A loose `foo.tga` in the primary override folder, with no `foo.txi`, supplies the pixels but still inherits the embedded TXI of a lower-tier `foo.tpc`. Only if neither a loose TXI nor any TPC exists does the texture have no TXI.
- A loose TXI replaces an embedded one entirely. There is no merging of lines. An empty loose TXI therefore removes the embedded settings.

A texture request may supply an alternate name to look up the TXI by; if it does, that name replaces the image name for the TXI search.

Texture quality, anisotropy and the frame buffer effects option never change these rules. Texture quality only changes which stock TPC files exist in the texture-pack tier. When the quality setting is missing or above 3, KotOR I uses row 0 of `texpacks.2da`. Status of the whole section: Provisional.

### Alpha handling

When no TXI is present, or the TXI has no `blending`, `envmaptexture`, `bumpmaptexture` or `bumpyshinytexture`, the alpha channel of a 32-bit TGA, an RGBA TPC or a DXT5 TPC is used as opacity or cut-out. This is the same for static meshes and skinned creature bodies. Environment and bump directives instead divert the alpha channel to those effects (it becomes a shine or bump mask, not opacity). Status: Provisional.

A common mod failure follows from this: a replacement TGA with no sidecar over a TPC whose embedded TXI named an environment map. In the original the embedded TXI still applies (see above), so the alpha channel is read as a mask, not as opacity.

Blend and cut-off by mode (standard diffuse path):

| Mode | Blend | Depth write | Alpha test |
| --- | --- | --- | --- |
| default | source alpha, one minus source alpha | on | discard alpha at or below 0 |
| `blending punchthrough` | replace (one, zero) | on | discard alpha at or below 0.35 |
| `blending additive` | source alpha added to the background (source alpha, one) | off | discard alpha at or below 0 |
| grass | as default | on | discard alpha at or below 0.4 |

- Opaque, cut-out and additive geometry of the main pass draws first; grass, particles and the later translucent geometry follow. After grass the ordinary cut-off is 0.
- Default and punchthrough pixels can hide later geometry. Additive pixels do not.

Status: Provisional.

### Bump maps and additive blending

When bump mapping is active and a valid `bumpmaptexture` is bound, the bump passes set their own blend state and turn off alpha testing. They draw with replace (one, zero) or source alpha / one minus source alpha. This **overrides** `blending additive` on the primary bump pass. `blending additive` applies on non-bump draws: no bump map is bound, bump mapping is turned off, or a separate overlay layer draws it.

With `bumpyshinytexture`, a second pass adds the shine. It uses one minus destination alpha, one when the material alpha is at least 1, and source alpha, one minus source alpha when below 1. For a fully opaque surface the shine is therefore weighted by one minus the texture's alpha: strongest where alpha is low, none where it is full. Status: Provisional.

Whether these two passes are two draws or one in another engine is not specified; only the final blend factors are.

## KotOR II

- **TPC and TGA layouts.** Read with the KotOR I header and layout; pixel formats were not compared one by one. Provisional (reference engines read both games' files the same way; no KotOR II file compared).
- **Lookup order, loose TXI over embedded, TGA inheriting an embedded TXI, alternate TXI name.** Same as KotOR I. Provisional (`behaviour description`, medium confidence). The ranking of formats across tiers has low confidence for KotOR II, because the comparison loop was not confirmed there.
- **Alpha handling, blend modes, cut-offs and draw order.** Same as KotOR I: default alpha is opacity, `punchthrough` cuts at 0.35, `additive` adds without writing depth, grass cuts at 0.4. Provisional (`behaviour description`).
- **Bump maps and additive blending.** Same override as KotOR I: an active bump pass replaces `blending additive`. The shine pass of a bump-shiny material uses the same factors as KotOR I, so the shine is weighted by one minus the texture's alpha there too. Provisional (`behaviour description`).
- **Case rules.** Keys case-insensitive, `blending` values case-sensitive, as in KotOR I. Provisional.
- **A missing or out-of-range texture-quality setting** falls back to row 2 of `texpacks.2da` (counting from 0) in KotOR II, not row 0. Provisional (`behaviour description`).
- **Loose TXI beside a TGA and from a TPC.** Both feed one parser and one shader choice. Provisional.

## Edge cases

- A texture whose TXI is empty but present (zero bytes) still replaces an embedded TXI.
- Greyscale TPC encodes expand to opaque grey; a greyscale TGA (8-bit) does the same.
- A TGA with alpha bits in a 16-bit file uses them only when the descriptor declares alpha bits.
- Non-square textures keep the smaller axis at 1 while the larger halves, so the chain can end `4x1`, `2x1`, `1x1`.
- A compressed texture whose sides are not multiples of four is still stored in whole blocks and the decoder clips to the real size.
- A cycle texture's frame size is `width / numx` by `height / numy`. A cycle declared in a loose TXI over a normally mipped image does not change the pixel layout.
- A loose TXI beside a TGA applies to that name even when a TPC elsewhere has its own embedded TXI.
- Relative precedence of module-specific archives against the override folder, and how unflagged ordinary alpha meshes are sorted, are not established.

## Evidence

| Claim | KotOR I | KotOR II | Evidence kind |
| --- | --- | --- | --- |
| TPC header and pixel format table | Confirmed | Not checked | content structure; synthetic test `dxt1_mip_chain_uses_whole_blocks_for_tiny_mips`; reference engine xoreos 6774724d, reone 9417f636, KotOR.js 002dfe03 |
| Mip chain halves to 1x1; tiny compressed mips are whole blocks | Confirmed | Not checked | content structure; synthetic test `dxt1_mip_chain_uses_whole_blocks_for_tiny_mips` |
| Cube map is height equal to six widths | Confirmed | Not checked | content structure; reference engine xoreos 6774724d, reone 9417f636 |
| Cube face fix-up applied by the original | Provisional | Not checked | reference engine xoreos 6774724d |
| TPC rows stored bottom first | Provisional | Not checked | reference engine xoreos 6774724d |
| TGA layout, RLE across rows | Confirmed | Not checked | content structure; synthetic test `tga_rle_run_crossing_a_row_boundary` |
| Cycle textures: frames packed as full chains | Confirmed | Not checked | content structure |
| TXI keys case-insensitive, `blending` values case-sensitive | Provisional | Provisional | behaviour description |
| Image search order and format precedence | Provisional | Provisional (low confidence) | behaviour description |
| TXI lookup independent of the image winner; loose over embedded, no merge | Provisional | Provisional | behaviour description |
| Default alpha as opacity; punchthrough 0.35, additive, grass 0.4 | Provisional | Provisional | behaviour description |
| Active bump pass overrides additive blending | Provisional | Provisional | behaviour description |
| Bump-shine pass uses one minus destination alpha when material alpha is at least 1, so the shine is strongest at low texture alpha | Provisional | Provisional | behaviour description |
| TPC and TGA headers read the same in KotOR II | Not applicable | Provisional | reference engines |
| Texture options do not change TXI rules | Provisional | Provisional | behaviour description |
| Missing or out-of-range quality falls back to row 0 (KotOR I) or row 2 (KotOR II) | Provisional | Provisional | behaviour description |
| DXT1 index 3 is opaque black for RGB encoding | Provisional | Not checked | reference engine reone 9417f636 |
| Module archives versus override precedence for textures | Unknown | Unknown | — |

## In Cotoroid

- Readers and limits: [specs/formats/tpc-tga.md](../../../specs/formats/tpc-tga.md). Cotoroid decodes 565 colours by bit replication (as GPUs do), keeps cube faces in file order without the fix-up, and refuses encoding 12.
- Image and TXI lookup in the converter: [ADR-0004](../../adr/0004-asset-cache-format.md) sections 27 (a TGA reads its loose TXI), 28 (TXI lookup independent of the image winner, punch-through cut-off 0.35), 40 and 41 (bump overrides additive, `blending` values case-sensitive).
- The mounted texture-pack archive ordering is part of the resource stack: [specs/resources.md](../../../specs/resources.md), [ADR-0007](../../adr/0007-resource-precedence.md).

## Open questions

- (KotOR I) Does the original apply the cube face fix-up, and is the stored face order the one the fix-up assumes?
- (KotOR I) How do module-specific archives rank against the override folder for textures?
- (KotOR I) How are unflagged ordinary alpha meshes sorted into the translucent pass?
- (KotOR I) What does the frame buffer effects option change when combined with bump or environment passes?
- (KotOR II) Is the cross-format ranking of tiers the one described, and how do module-specific archives rank against the override folder for textures?
- (KotOR II) Do compressed and uncompressed TPC pixel formats decode exactly as in KotOR I?
