# SPDX-License-Identifier: GPL-3.0-or-later
# Run with the maintained PyKotor venv (see _pykotor.py); no PEP 723 block on purpose.
"""Cross-check the TPC reader and PNG converter against PyKotor on a sample.

For a sample of 2D textures in the quality texture pack of an install this
script

1. converts each with ``cotoroid-cli assets convert <resref> --type tpc``
   (Rust side: TPC reader, DXT decoder, PNG writer) into the cache and decodes
   the PNG it wrote (a small PNG reader below; no imaging library needed),
2. decodes the same TPC bytes with PyKotor's ``read_tpc``, ``convert(RGBA)``
   (in place, no return value) and ``get(0, 0)`` (the first layer's first
   mipmap), the API of the maintained build,

and compares size and pixels, with both row orders tried (PyKotor returns the
rows as stored in the file, bottom row first; this reader returns the top row
first, so the flipped comparison should be the close one).

Why exact equality is not expected, and how the thresholds were set
(re-baselined on the maintained build)
-------------------------------------------------------------------

* The maintained build's DXT1 and DXT3 decoders swap the two interpolated
  palette entries of the four-colour mode (code 2 comes out as one third of
  the first colour plus two thirds of the second; S3TC says the reverse),
  and DXT1's three-colour mode gives transparent black for code 3 (this
  reader gives opaque black). Its DXT5 colour decode follows S3TC. A white
  and a black endpoint show it: code 2 decodes to 85 in DXT1 and DXT3, 170 in
  DXT5; S3TC says 170. The self-check below prints those numbers on every run.
  The largest single-byte difference is therefore a third of the colour span
  (85 for white against black). The legacy build, which this script used
  before, was closer (median 1.269, worst 4.250, largest byte 8).
* So DXT1 textures are compared with the oracle only with a loose bound, and
  are additionally compared against a stdlib S3TC reference decode written in
  this file (exact for the four-colour mode; the three-colour mode's fourth
  entry is opaque black on this side). Everything else keeps the old bound.
* PyKotor splits animated textures into one layer per frame, so the first
  layer is smaller than the file's image; those are counted separately.

Baseline on the maintained build (K1CP texture pack, 600-texture sample, seed
9, ``714713be8``): 559 compared, 35 skipped (cube maps or another copy wins),
6 animated; median mean difference 1.801, worst 20.339, largest byte 85. By
format: DXT5 222 textures, median 0.019, worst 3.110; DXT1 293 textures,
median 4.392, worst 20.339 (the swapped palette entries); RGBA, RGB and
greyscale 44 textures, 0.000. The 293 DXT1 textures match the S3TC reference
exactly. The limits are ``MEAN_LIMIT`` (6.0) for everything except DXT1
against the oracle, and ``DXT1_ORACLE_MEAN_LIMIT`` (25.0) for that, which only
catches gross errors; the S3TC reference carries the DXT1 check.

PyKotor is used only as an oracle: it is imported from the pinned checkout
under ``<lab>/tools/PyKotor-openkotor`` and nothing is copied from it. The console
summary has counts only.

Run with ``uv run`` through the maintained PyKotor venv (never bare ``python``; see
``_pykotor.py``). ``PYKOTOR_PY`` is ``<lab>/tools/PyKotor-openkotor/.venv/Scripts/python.exe``::

    uv run --no-project --python "$PYKOTOR_PY" tooling/crosscheck/tpc_crosscheck.py \\
        --root <install root> --profile k1-patched \\
        --cli target/release/cotoroid-cli.exe \\
        --out-dir <out>/crosscheck-tpc-k1cp --sample 150

Exit status is 1 if any texture is far from PyKotor's (mean difference above
the limit for its format), differs from the S3TC reference, or has a
mismatching size.
"""

from __future__ import annotations

import argparse
import random
import re
import struct
import subprocess
import sys
import zlib
from pathlib import Path

from _pykotor import banner, find_pykotor, path_ci, prepare  # noqa: E402  (sibling module)


def load_pykotor(root: Path):
    prepare(root)
    import logging

    logging.disable(logging.CRITICAL)
    from pykotor.resource.formats.erf import read_erf
    from pykotor.resource.formats.tpc import TPCTextureFormat, read_tpc
    from pykotor.resource.type import ResourceType

    return read_erf, read_tpc, TPCTextureFormat, ResourceType


def read_png(path: Path) -> tuple[int, int, int, bytes]:
    """Decodes an 8-bit RGB or RGBA PNG: (width, height, channels, pixels)."""
    data = path.read_bytes()
    assert data[:8] == b"\x89PNG\r\n\x1a\n"
    pos, idat = 8, b""
    width = height = channels = 0
    while pos < len(data):
        (length,) = struct.unpack(">I", data[pos : pos + 4])
        kind = data[pos + 4 : pos + 8]
        body = data[pos + 8 : pos + 8 + length]
        if kind == b"IHDR":
            width, height, depth, color = struct.unpack(">IIBB", body[:10])
            assert depth == 8 and color in (2, 6), (depth, color)
            channels = 3 if color == 2 else 4
        elif kind == b"IDAT":
            idat += body
        pos += 12 + length
    raw = zlib.decompress(idat)
    stride = width * channels
    out = bytearray()
    prev = bytearray(stride)
    at = 0
    for _ in range(height):
        ftype = raw[at]
        line = bytearray(raw[at + 1 : at + 1 + stride])
        at += 1 + stride
        for i in range(stride):
            a = line[i - channels] if i >= channels else 0
            b = prev[i]
            c = prev[i - channels] if i >= channels else 0
            if ftype == 1:
                line[i] = (line[i] + a) & 255
            elif ftype == 2:
                line[i] = (line[i] + b) & 255
            elif ftype == 3:
                line[i] = (line[i] + (a + b) // 2) & 255
            elif ftype == 4:
                p = a + b - c
                pa, pb, pc = abs(p - a), abs(p - b), abs(p - c)
                pred = a if pa <= pb and pa <= pc else (b if pb <= pc else c)
                line[i] = (line[i] + pred) & 255
        out += line
        prev = line
    return width, height, channels, bytes(out)


def to_rgba(pixels: bytes, channels: int) -> bytes:
    if channels == 4:
        return pixels
    out = bytearray()
    for i in range(0, len(pixels), 3):
        out += pixels[i : i + 3] + b"\xff"
    return bytes(out)


def flip_rows(rgba: bytes, width: int, height: int) -> bytes:
    row = width * 4
    return b"".join(rgba[(height - 1 - y) * row : (height - y) * row] for y in range(height))


def diff(a: bytes, b: bytes) -> tuple[float, int]:
    total = worst = 0
    for x, y in zip(a, b):
        d = abs(x - y)
        total += d
        worst = max(worst, d)
    return total / max(len(a), 1), worst


MEAN_LIMIT = 6.0  # mean absolute difference per byte; formats the oracle decodes per S3TC
DXT1_ORACLE_MEAN_LIMIT = 25.0  # DXT1 against the oracle, whose palette entries 2 and 3 are swapped
DXT1_REFERENCE_MAX_DIFF = 1  # DXT1 against the stdlib S3TC reference below, in any byte


def s3tc_dxt1(raw: bytes, width: int, height: int) -> bytes:
    """Standard S3TC DXT1 decode to RGBA, rows as stored (stdlib only).

    565 colours expand by bit replication; code 2 is (2*c0 + c1)/3 and code 3
    is (c0 + 2*c1)/3 when c0 > c1, else code 2 is (c0 + c1)/2 and code 3 is
    black. The fourth entry is opaque here (this reader's choice).
    """

    def expand(c: int) -> tuple[int, int, int]:
        r, g, b = (c >> 11) & 31, (c >> 5) & 63, c & 31
        return (r << 3) | (r >> 2), (g << 2) | (g >> 4), (b << 3) | (b >> 2)

    out = bytearray(width * height * 4)
    bw = (width + 3) // 4
    for by in range((height + 3) // 4):
        for bx in range(bw):
            off = (by * bw + bx) * 8
            c0, c1, bits = struct.unpack("<HHI", raw[off : off + 8])
            e0, e1 = expand(c0), expand(c1)
            if c0 > c1:
                pal = [
                    e0,
                    e1,
                    tuple((2 * a + b) // 3 for a, b in zip(e0, e1)),
                    tuple((a + 2 * b) // 3 for a, b in zip(e0, e1)),
                ]
            else:
                pal = [e0, e1, tuple((a + b) // 2 for a, b in zip(e0, e1)), (0, 0, 0)]
            for y in range(4):
                for x in range(4):
                    px, py = bx * 4 + x, by * 4 + y
                    if px < width and py < height:
                        r, g, b = pal[(bits >> (2 * (4 * y + x))) & 3]
                        i = (py * width + px) * 4
                        out[i : i + 4] = bytes((r, g, b, 255))
    return bytes(out)


def oracle_self_check(dxt) -> list[str]:
    """Decode one synthetic white/black block per code with the oracle; S3TC gives 170 for code 2."""
    lines = []
    for name, fn, extra in (
        ("DXT1", dxt.dxt1_to_rgba, b""),
        ("DXT3", dxt.dxt3_to_rgba, b"\xff" * 8),
        ("DXT5", dxt.dxt5_to_rgba, b"\xff\xff" + bytes(6)),
    ):
        got = []
        for code in (2, 3):
            block = extra + struct.pack("<HHI", 0xFFFF, 0x0000, sum(code << (2 * i) for i in range(16)))
            got.append(fn(block, 4, 4)[0])
        lines.append(f"oracle self-check {name}: white/black code 2 -> {got[0]}, code 3 -> {got[1]} (S3TC: 170, 85)")
    return lines


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("--root", required=True, help="install root")
    ap.add_argument("--profile", required=True, help="k1-vanilla or k1-patched")
    ap.add_argument("--cli", required=True)
    ap.add_argument("--out-dir", required=True)
    ap.add_argument("--pykotor", default=None)
    ap.add_argument("--pack", default="texturepacks/swpc_tex_tpa.erf")
    ap.add_argument("--sample", type=int, default=150)
    ap.add_argument("--seed", type=int, default=9)
    args = ap.parse_args()

    out_dir = Path(args.out_dir)
    out_dir.mkdir(parents=True, exist_ok=True)
    print(banner(find_pykotor(args.pykotor)), file=sys.stderr)
    read_erf, read_tpc, TPCTextureFormat, ResourceType = load_pykotor(find_pykotor(args.pykotor))
    erf = read_erf(path_ci(Path(args.root), args.pack))
    entries = {r.resref.get().lower(): r for r in erf if r.restype == ResourceType.TPC}
    names = sorted(entries)
    random.Random(args.seed).shuffle(names)
    names = sorted(names[: args.sample])

    from pykotor.resource.formats.tpc.convert.dxt import decompress_dxt

    selfcheck = oracle_self_check(decompress_dxt)

    checked = skipped = animated = oracle_failed = bad = ref_checked = ref_bad = 0
    straight_close = flipped_close = 0
    means: list[float] = []
    by_format: dict[str, list[float]] = {}
    worst_overall = ref_worst = 0
    report: list[str] = []
    pattern = re.compile(r"^texture (?P<path>.+)$")
    for name in names:
        proc = subprocess.run(
            [args.cli, "--profile", args.profile, "assets", "convert", name, "--type", "tpc", "--no-deps"],
            capture_output=True,
            check=False,
        )
        text = proc.stdout.decode("utf-8", "replace")
        files = [m["path"].strip() for line in text.splitlines() if (m := pattern.match(line))]
        if proc.returncode != 0 or not files:
            report.append(f"{name}: RUST FAILED {proc.stderr.decode('utf-8', 'replace')[:200]}")
            bad += 1
            continue
        if len(files) != 1 or f"from texturepack:{Path(args.pack).name}" not in text:
            skipped += 1  # a cube map, or a different copy wins in the stack
            continue
        try:
            # Maintained API: ``convert`` converts the texture in place and
            # returns nothing; ``get(layer, mipmap)`` returns the mipmap object.
            tpc = read_tpc(entries[name].data)
            fmt = tpc.format().name
            first = tpc.get(0, 0)
            raw0, raw_w, raw_h = bytes(first.data), first.width, first.height
            tpc.convert(TPCTextureFormat.RGBA)
            mip = tpc.get(0, 0)
            w, h, data = mip.width, mip.height, mip.data
        except Exception as e:  # noqa: BLE001
            oracle_failed += 1
            report.append(f"{name}: ORACLE FAILED {type(e).__name__}: {str(e)[:100]}")
            continue
        data = bytes(data)
        if len(data) != w * h * 4:
            # PyKotor does not expand greyscale (or other) textures to RGBA.
            oracle_failed += 1
            report.append(f"{name}: ORACLE DID NOT CONVERT ({len(data)} bytes for {w}x{h} RGBA)")
            continue
        pw, ph, channels, pixels = read_png(Path(files[0]))
        rgba = to_rgba(pixels, channels)
        if (pw, ph) != (w, h):
            if tpc.is_animated or len(tpc.layers) > 1:
                animated += 1  # PyKotor's first layer is one frame of the file's image
                continue
            report.append(f"{name}: SIZE rust {pw}x{ph} pykotor {w}x{h}")
            bad += 1
            continue
        checked += 1
        s_mean, s_max = diff(rgba, data)
        f_mean, f_max = diff(rgba, flip_rows(data, w, h))
        if s_mean <= f_mean:
            straight_close += 1
            mean, worst = s_mean, s_max
        else:
            flipped_close += 1
            mean, worst = f_mean, f_max
        means.append(mean)
        by_format.setdefault(fmt, []).append(mean)
        worst_overall = max(worst_overall, worst)
        limit = DXT1_ORACLE_MEAN_LIMIT if fmt == "DXT1" else MEAN_LIMIT
        if mean > limit:
            bad += 1
            report.append(f"{name}: FAR ({fmt}) mean {mean:.2f} max {worst} (straight {s_mean:.2f}, flipped {f_mean:.2f})")
        if fmt == "DXT1" and (raw_w, raw_h) == (pw, ph):
            ref_checked += 1
            r_mean, r_max = diff(rgba, flip_rows(s3tc_dxt1(raw0, pw, ph), pw, ph))
            ref_worst = max(ref_worst, r_max)
            if r_max > DXT1_REFERENCE_MAX_DIFF:
                ref_bad += 1
                bad += 1
                report.append(f"{name}: DXT1 REFERENCE mean {r_mean:.2f} max {r_max}")

    (out_dir / "report.txt").write_text("\n".join(report) + "\n", encoding="utf-8")
    means.sort()
    for line in selfcheck:
        print(line)
    print(
        f"textures compared: {checked} (skipped: {skipped}, animated: {animated}, "
        f"PyKotor could not read or convert: {oracle_failed})"
    )
    print(f"closest to PyKotor's rows as stored (no flip): {straight_close}; with a vertical flip: {flipped_close}")
    if means:
        print(f"mean absolute difference per byte: median {means[len(means) // 2]:.3f}, worst {means[-1]:.3f}")
    for fmt, vals in sorted(by_format.items()):
        vals.sort()
        print(f"  {fmt}: {len(vals)} textures, median {vals[len(vals) // 2]:.3f}, worst {vals[-1]:.3f}")
    print(f"largest single-byte difference: {worst_overall}")
    print(f"DXT1 against the S3TC reference: {ref_checked} compared, {ref_bad} differ, largest byte difference {ref_worst}")
    print(f"far or failing (limits: {MEAN_LIMIT} mean, DXT1 {DXT1_ORACLE_MEAN_LIMIT}): {bad}")
    print(f"details (texture names): {out_dir / 'report.txt'}")
    return 0 if bad == 0 else 1


if __name__ == "__main__":
    sys.exit(main())
