<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# TPC and TGA

Implementation: `crates/cotoroid-formats/src/tpc.rs` (TPC, DXT decoders, TXI view) and `src/tga.rs` (TGA).
Tests: `crates/cotoroid-formats/tests/tga_tpc.rs` (hand-built synthetic files), `tests/tga_tpc_props.rs` (proptest).
Fuzz targets: `fuzz/fuzz_targets/tpc.rs`, `fuzz/fuzz_targets/tga.rs`.

KotOR ships textures as **TPC** (BioWare's container: header, optionally S3TC-compressed mips, trailing TXI text) and **TGA** (plain Truevision files, mostly 24/32-bit, some 8-bit). Both readers decode to RGBA8. No test reads a game file: every test file is assembled in code.

## References

Pinned commits (all in `<lab>/tools/`; read-only):

| Project | Commit | Files |
|---|---|---|
| xoreos (GPL-3.0) | `6774724d5c05e09ce0d01e00b8b62f956ddcb74b` | `src/graphics/images/tpc.cpp`, `s3tc.cpp`, `tga.cpp`, `dumptga.cpp`, `decoder.cpp`, `txi.cpp`, `util.h` |
| reone (GPL-3.0) | `9417f636f2d13c7b2f359308525009f286d765c0` | `src/libs/graphics/format/tpcreader.cpp`, `tgareader.cpp`, `txireader.cpp` |
| KotOR.js (GPL-3.0) | `002dfe03b9a59ad2adda6404d9632fc78d5bedff` | `src/resource/TPCObject.ts` (`TGAObject.ts` is too thin to be a reference) |
| PyKotor (LGPL-3.0, oracle only) | `5b7fb9c63b22906fa6c64b410140aaedab5e5c60` | `Libraries/PyKotor/src/pykotor/resource/formats/tpc/{tpc_data,io_tga}.py` |

No code was ported; both readers are original implementations from the layout the references agree on, and the DXT decoders are written from the S3TC block definition. There are no `THIRD_PARTY.md` entries for them. PyKotor was read for orientation and DXT behaviour only.

## TPC layout

All integers little-endian.

| Offset | Bytes | Field |
|---|---|---|
| 0 | 4 | `data_size` `u32`. **0 = uncompressed.** Otherwise the byte length of mip 0 of one layer of an S3TC image |
| 4 | 4 | `alpha_test` `f32` ("alpha blending" value; kept, not interpreted) |
| 8 | 2 | `width` `u16` |
| 10 | 2 | `height` `u16` |
| 12 | 1 | `encoding`: 1 = greyscale, 2 = RGB, 4 = RGBA |
| 13 | 1 | `mip_count` (mip levels per layer) |
| 14 | 114 | padding / reserved (ignored) |
| 128 | ... | pixel data: for each layer, for each mip level from largest to smallest |
| after | rest of file | TXI text (may be empty, may end in NUL) |

Pixel formats:

| `data_size` | `encoding` | Format | Bytes per mip of `w x h` |
|---|---|---|---|
| 0 | 1 | greyscale | `w * h` |
| 0 | 2 | RGB, byte order R G B | `3 * w * h` |
| 0 | 4 | RGBA, byte order R G B A | `4 * w * h` |
| != 0 | 2 | DXT1 | `ceil(w/4) * ceil(h/4) * 8` |
| != 0 | 4 | DXT5 | `ceil(w/4) * ceil(h/4) * 16` |

Everything else is a typed error: encoding 0, 3, 5 and up, 12 (see below), and compressed greyscale.

### Layout decisions (where the references differ)

| Question | xoreos | reone | KotOR.js | Decision here |
|---|---|---|---|---|
| Size of a 1x1 / 2x2 DXT mip | `max(minDataSize, ...)`, minimum 8 / 16 | `max(8, ...)` / `max(16, ...)` | `max(minDataSize, ...)` | One whole block (8 or 16 bytes). `ceil(w/4) * ceil(h/4)` is already at least one block, so the explicit minimum is redundant and not coded. The same holds for uncompressed (one pixel). Test: `dxt1_mip_chain_uses_whole_blocks_for_tiny_mips` (8x8, 4 mips = 32 + 8 + 8 + 8). |
| Size of mip 0 of a compressed image | header `data_size` | header `data_size` | from the dimensions (ignores the header) | **Header `data_size`**, which must be at least the dimension-derived size (`DataSizeTooSmall` otherwise). A larger `data_size` is kept as padding at the end of mip 0 and later mips follow it, as xoreos and reone read it. **Fallback:** if the chain with the stated `data_size` does not fit in the file but the chain computed from the dimensions does, the dimensions win (mip 0 is then its natural size). Four shipped 4x4 DXT1 textures state `data_size` 16 and carry exactly 8 + 8 + 8 bytes for three mips; xoreos reads them by dropping the third mip. `TpcInfo::data_size_matches` is `false` for every file whose stated `data_size` differs from the dimension-derived size, in both cases. Mips 1 and up always come from the dimensions. |
| Mip count 0 | zero mips | still reads the top mip | `max(1, n)` | Read as 1. `header_mip_count` keeps the raw byte. |
| Mip count larger than the chain to 1x1 | stops at 1x1 | skips `n` mips (repeating 1x1) | counts `n` mips (repeating 1x1) | **Stops at 1x1** (xoreos): `mip_count = min(max(raw, 1), floor(log2(max(w, h))) + 1)`. Bytes after the real chain become TXI. |
| Mip chain dimensions | `max(dim >> 1, 1)` per axis | same | same | Same. Non-square chains keep the smaller axis at 1 (`8x2 -> 4x1 -> 2x1 -> 1x1`). |
| Missing mip data | drops the trailing mips that do not fit | n/a | n/a | **Typed error** (`Truncated { what: "pixel data", needed, available }`) after the `data_size` fallback above. Stricter than xoreos on purpose; the T1 scan found no file that needs the rest of its tolerance (0 of 10,000 resources fail). |
| Cube map detection | `height / width == 6` (integer division), compressed images only | `height / width == 6` | `height / width == 6`, any encoding | **`height == 6 * width` exactly**, any encoding. The six faces are `width x width`. A height that is not exactly six widths is a plain 2D texture. |
| Cube map layout | face-major: face 0 mip 0, face 0 mip 1, ..., face 1 mip 0, ... | reads each face, then skips its mips | face-major | Face-major. For compressed cube maps `data_size` is the size of mip 0 of **one face**. |
| Cube face fix-up | after decoding, swaps faces 0 and 1 and rotates faces by `{1, 3, 0, 2, 2, 0}` quarter turns ("done by the original games as well") | none | none | **Not applied**; faces are returned in file order. The fix-up is a rendering concern (`cotoroid-assets` or the frontend). Recorded here so it is not lost. |
| Encoding 12 (`0x0C`, Xbox swizzled BGRA) | de-swizzles power-of-two widths | rejects | treats it as plain BGRA (no de-swizzle) | **`UnsupportedEncoding(12)`.** The references contradict each other and no PC KotOR file is known to use it. The T1 scan will count any. |
| Animated ("cycle") textures | with `proceduretype cycle`, `numx`, `numy`, `fps` in the TXI, reinterprets the image as `numx * numy` layers after locating the TXI with the normal layout | no | handles `cycle` specially; a comment says retail cycle TPCs may store `mip_count = 1` with a per-frame mip chain packed in `data_size` | `Tpc::parse` keeps the normal layout, which is also how xoreos finds the TXI. **`Tpc::cycle_frames(numx, numy)`** (2026-11-21, ADR-0004 section 36) reads the data as `numx * numy` layers of `width / numx` x `height / numy`, layer-major like a cube map: each with the full chain when the pixel data is exactly that many full chains (the shipped files: header mip count 1, `data_size` the whole payload), else the header's count when exactly that many, else `None`. The consumer gets `numx`, `numy`, `fps` from `Txi::get` and decides when to call it. |
| Uncompressed RGB(A) channel order | R G B (A) | R G B (A) | R G B (A) | R G B (A) as stored. No swap. |

### Dimension limits and allocation

* `width` and `height` of the image or of one cube face are at most 16384 and not zero. (xoreos allows below 32768; real textures are far smaller.) A cube map's header height may be up to 65535 (six faces of up to 10922).
* All sizes use `u64`. The total pixel bytes (`layers * (mip 0 + later mips)`) must fit inside the input **before anything is copied**: `Layout::parse` allocates nothing, and `Tpc::parse` copies at most the pixel data and TXI that exist in the input.
* `Tpc::decode_rgba8*` refuses images over 256 MiB of RGBA8 (`ImageTooLarge`, i.e. over 64 Mi pixels) before allocating.
* The mip count is at most 15 for any accepted size (clamped to the chain), so the per-layer loop is bounded.

### Orientation

**The file stores the bottom row first** (OpenGL convention), for compressed and uncompressed data alike. Evidence (xoreos):

* `TGA::readData` flips only top-left-origin files (descriptor bit 5) so that its in-memory images are bottom-row-first; `TPC` applies no flip. Both feed the same GL upload, so TPC rows are bottom-first like a default (bottom-left) TGA.
* `dumpTGA` writes TPC data unflipped under a descriptor of 0 (bottom-left origin). That is how `tpc2tga` produces upright images.
* Its S3TC decoders read the 32-bit index word big-endian and iterate rows `3..0` into a flipped destination row. The two reversals cancel: block row 0 of the stream lands in output row 0, and within a block the standard DXT row order is kept. The result is a plain decode in stream order (PyKotor's decoder places pixels the same way). We therefore decode DXT blocks in stream order, exactly as for uncompressed data.

API contract:

* `Tpc::decode_rgba8` returns **row 0 = top** (it flips the file order). `Tga` pixels are also row 0 = top. Both are ready for a PNG encoder.
* `Tpc::decode_rgba8_file_order` returns the raw bottom-first order; `Rgba8Image::flip_vertical` converts either way. A glTF exporter that feeds PNGs produced from top-down output must use `v' = 1 - v` on the KotOR UVs (the OpenGL UV origin is bottom-left).
* This is derived from the reference engines' code, not from a visual check of real textures. The check in "Observed in the reference installs" agrees with it weakly.

### DXT decoding

Hand-written, in `tpc::dxt` (`decode_dxt1`, `decode_dxt5`); output RGBA8 in stream row order; images whose sides are not multiples of four are clipped (the decoder needs `ceil(w/4) * ceil(h/4)` blocks).

* **565 expansion** replicates the high bits (`r8 = r5 << 3 | r5 >> 2`, `g8 = g6 << 2 | g6 >> 4`), so `0xFFFF` is white 255. xoreos and PyKotor truncate (`r5 << 3`, white = 248); GL hardware replicates, and we follow the hardware. The difference is at most 7 per channel.
* **Colour block**: `c0` and `c1` as `u16`, then 16 two-bit indices, row-major, LSB first, row 0 first.
  * Four-colour mode: entries `c0`, `c1`, `(2*c0 + c1) / 3`, `(c0 + 2*c1) / 3` (integer, per 8-bit channel, truncating). Used for DXT1 when `c0 > c1` (compared as 565 values) and **always for DXT5**.
  * Three-colour mode (DXT1, `c0 <= c1`): `c0`, `c1`, `(c0 + c1) / 2`, and entry 3 = black. KotOR's DXT1 TPCs are the `RGB` encoding (no alpha), loaded by reone as `GL_COMPRESSED_RGB_S3TC_DXT1`, where entry 3 is **opaque black**. `Tpc` therefore decodes with alpha 255 everywhere. xoreos instead makes entry 3 transparent black (alpha 0); `dxt::decode_dxt1(.., punch_through = true)` gives that behaviour to callers that want it. PyKotor uses a different weight (5555/10000) for entry 2.
* **DXT5 alpha**: `a0`, `a1`, then 16 three-bit indices (48 bits, LSB first, pixel 0 first). If `a0 > a1`: eight values `a0, a1, (6*a0 + a1 + 3)/7, ..., (a0 + 6*a1 + 3)/7`. Otherwise: `a0, a1, (4*a0 + a1 + 2)/5, ..., (a0 + 4*a1 + 2)/5, 0, 255`. The `+3` / `+2` rounding is xoreos's; GPUs differ in the last bit.
* Hand-computed vectors are in `tests/tga_tpc.rs` (`dxt1_four_colour_block`, `dxt1_three_colour_block_and_punch_through`, `dxt5_alpha_eight_value_mode`, `dxt5_alpha_six_value_mode`, clipping at 5x3 and 3x2).

### Uncompressed decoding

Greyscale `v` becomes `v v v 255`; RGB becomes `R G B 255`; RGBA is unchanged. No gamma, no premultiplication.

## TXI

The TXI is "the rest of the file after the last mip" (xoreos `readTXI`, reone `loadFeatures`). KotOR.js additionally searches the tail of the file for a TXI when its own offset calculation disagrees; the layout computed here is exact for consistent files, so the plain remainder is used. `Tpc::txi` keeps the bytes verbatim (including a trailing NUL); `TpcInfo::has_txi` is true when they hold anything but whitespace and NULs.

`Txi::parse(&[u8])` (also `Tpc::txi_view`) never fails:

* The text is cut at the first NUL and decoded as Windows-1252 (`text.rs`); lines end at `\n`, `\r\n` or `\r`; blank lines are skipped.
* Each line becomes a `TxiEntry { key, value, block }`: `key` is the first whitespace-delimited word lower-cased (ASCII), `value` the rest of the line trimmed.
* `upperleftcoords N`, `lowerrightcoords N` and `dbmapping N` take the next `N` lines (at most 65 536, and only as many as exist) into `block` as raw strings. These are the only block directives known to xoreos and reone.
* Anything else, including unknown directives and stray data lines, is an ordinary entry. Values are not parsed into numbers. `Txi::get(key)` returns the first value for a key (case-insensitive).

## TGA

An original reader for the Truevision TGA 2.0 baseline. Layout: the 18-byte header, `id_length` bytes of image ID, the colour map (if the colour-map type is 1), then the pixel data. The footer and extension area are ignored.

| Offset | Bytes | Field |
|---|---|---|
| 0 | 1 | image ID length |
| 1 | 1 | colour-map type (0 none, 1 present; anything else is `BadColorMapType`) |
| 2 | 1 | image type |
| 3 | 5 | colour-map spec: first entry `u16`, length `u16`, entry bits `u8` |
| 8 | 4 | x / y origin (ignored) |
| 12 | 2 | width |
| 14 | 2 | height |
| 16 | 1 | bits per pixel |
| 17 | 1 | descriptor: bits 0-3 alpha bits, **bit 4 right-to-left**, **bit 5 top origin** |

Image types: **2** true-colour, **3** greyscale, **10** RLE true-colour, **11** RLE greyscale. Types 1 and 9 (colour-mapped) return `UnsupportedColorMapped`; any other type returns `UnsupportedImageType`. A colour map present in a true-colour file is skipped (it must be fully inside the input).

Pixel depths: 24 (BGR), 32 (BGRA), and 8 (greyscale; also accepted as "true-colour" type 2 or 10, as xoreos does). 16-bit true-colour is read as A1R5G5B5 with bit replication; the alpha bit is used only when the descriptor declares alpha bits, otherwise alpha is 255. Greyscale types accept only 8 bits. Anything else is `UnsupportedBitsPerPixel`.

`has_alpha` is `true` for 32-bit files (the stored alpha is used as is) and for 16-bit files with alpha bits; otherwise every output alpha is 255.

### Orientation

Output is always row 0 = **top**, left to right. The default (descriptor bit 5 clear) is a bottom-left origin: the first stored row is the bottom row, so rows are reversed. Bit 5 set: rows are already top-down. Bit 4 set: each row is stored right-to-left and is mirrored. (reone tests bit 4 and calls it "vertically flipped", which is a mistake; xoreos tests bit 5 for the vertical origin and ignores bit 4. We follow the TGA specification: bit 5 vertical, bit 4 horizontal.)

### RLE

Packet header: bit 7 set = run (`(h & 0x7F) + 1` copies of the next pixel), clear = raw (`(h & 0x7F) + 1` pixels follow). **Packets are not confined to scanlines**: a run may cross a row boundary (test `tga_rle_run_crossing_a_row_boundary`). xoreos and reone clamp a packet that would write past the last pixel; here that is `RleOverrun`, because a conforming encoder never produces it. A stream that ends early is `Truncated`; bytes after the last pixel are ignored.

### Limits and allocation

* Zero width or height: `ZeroDimension`. Each side at most 16384 and `width * height` at most 64 Mi pixels (256 MiB of RGBA8); otherwise `DimensionsTooLarge`.
* Uncompressed data: `width * height * bytes_per_pixel` must be in the input before the output is allocated, so the output is at most four times the input.
* RLE data: the image must be fillable by what is in the input (each packet is at least `1 + bytes_per_pixel` bytes and yields at most 128 pixels); otherwise `Truncated` before any output exists. The output then grows with the decoded data rather than being sized from the header.

### Cube maps

KotOR stores TGA cube maps as six square faces stacked vertically (height = 6 * width; reone and xoreos both detect this). `Tga::is_cube_map` reports it; the pixels are not split.

## Properties and fuzzing

* Proptest (`tests/tga_tpc_props.rs`): arbitrary bytes, plausible headers followed by random bodies, and valid files with random byte edits and truncation never panic. Every TGA layout (type 2/3/10/11, 8/24/32 bpp, both origin bits, RLE runs that cross rows) reads back to the expected pixels. Every TPC format with 1 to 5 mips, cube or not, reads back its mip bytes exactly; flipping round-trips; `TpcInfo::parse` equals `Tpc::info`.
* Fuzz targets `tga` and `tpc` (`fuzz/fuzz_targets/`) assert the same invariants on arbitrary input.

## Observed in the reference installs

`cotoroid-cli formats scan --profile <p> --all-modules` parses every TPC and TGA in every container (counts only; shadowed copies included): **k1-patched 5,031 TPC and 5,620 TGA, vanilla 4,948 TPC and 5,601 TGA, 0 failures in either**. Locally, the second-order checks are in `cotoroid-assets` (`tests/t1_local.rs` converts samples of both).

| | k1-patched | k1-vanilla |
|---|---|---|
| TPC pixel format | DXT1 1,886; DXT5 1,941; RGBA 1,011; RGB 189; greyscale 4 | 1,825; 1,923; 1,007; 189; 4 |
| TPC layers | 4,968 single, **63 cube maps** (6 layers) | 4,885, 63 |
| TPC mip counts | 1 mip 1,974; 3 to 12 mips otherwise (9 mips 1,171; 10 mips 907; 8 mips 502; 7 mips 285; 6 mips 115; 11 mips 48; 12 mips 2; 3, 4 and 5 mips 8, 7 and 12). The stored count equals the clamped chain length in every file | 1,974; the same shape |
| Header `data_size` differs from the dimension-derived mip 0 size | 45 (41 with a larger stated size that fits, 4 handled by the fallback) | 45 |
| Non-zero `alpha_test` header float | 5,010 (so it does not separate alpha-tested textures) | 4,927 |
| Non-empty TXI | 3,102 | 3,046 |
| Encoding 12 (Xbox swizzled) | none | none |
| TPC sizes | 32 distinct sizes from 2x2 to 2048x2048, including non-square ones (128x512, 2048x1024, 2x8, ...); the largest side is 2048 | 31 distinct sizes, same range |
| TGA bits per pixel | 32: 5,602; 8: 14; 24: 4 | 5,586; 14; 1 |
| TGA RLE / greyscale / with alpha | 1 RLE file; 14 greyscale; 5,602 with alpha | 0; 14; 5,586 |
| TGA sizes | 2x2 to 512x512, square (16x16 1,122; 64x64 1,359; 32x32 1,261; 8x8 675; 128x128 718; ...) | same shape |
| TGA with a colour map / 16 bit / descriptor bit 4 | none observed (a failure would have been reported) | none |
| TGAs that are also TPCs under the same resref | 24 (16 compared) | not run |

Notes:

* **Orientation check.** For the 16 resrefs present as both a TGA and a TPC with the same size and at least 8 pixels wide (the first ten were all 32x32), the TPC decoded top-down (`decode_rgba8`) is closer to the TGA than the same decode flipped vertically in 16 of 16 pairs (mean absolute difference per byte 36.3 against 43.1). The two images of a pair are clearly different renderings of the artwork (a difference of 36 is large), so this is **weak evidence** that agrees with the xoreos reading above; it does not prove the UV convention. The model-side check (UV v = 1 - v with a top-down PNG) is made by eye.
* **Cross-check with PyKotor (oracle only).** `tooling/crosscheck/tpc_crosscheck.py` (run with `uv run`) converts a random sample of the quality texture pack through `cotoroid-cli assets convert` (this reader, the DXT decoders and the PNG writer), decodes the PNG, and compares it with PyKotor's `read_tpc(...).convert(RGBA)`. Sample of 600 (563 usable in K1CP, 569 in vanilla; the rest are cube maps, textures a different provider wins, or textures PyKotor cannot read or does not expand to RGBA, such as greyscale): the **largest single-byte difference is 8** (565 expansion and DXT1 interpolation weights), the median per-texture mean difference 1.27 per byte and the worst 4.25. The rows agree only after a vertical flip in all but 3 (symmetric images): PyKotor returns the rows as stored in the file, this reader returns the top row first, so the check validates the block decoding and the flip implementation. It does **not** decide the UV convention. The TGA reader was not cross-checked against PyKotor.
* **Cycle textures.** Read as frames by `Tpc::cycle_frames` (see the decisions table). Over the modded stack all 19 TPCs whose embedded TXI says `cycle` are header mip count 1 with a payload of exactly their frames' full chains; the 7 with cycle directives from a loose `.txi` have a normal chain and are single images. The visual behaviour is provisional.
* **Cube maps.** 63 per install; the face fix-up xoreos applies is not applied by the reader or by the converter, which writes the six faces in file order (ADR-0004).
