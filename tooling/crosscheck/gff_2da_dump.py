# SPDX-License-Identifier: GPL-3.0-or-later
# Run with the maintained PyKotor venv (see _pykotor.py); no PEP 723 block on purpose.
"""Dump 2DA and GFF files as canonical JSON using PyKotor, for cross-checking.

The output is byte-for-byte what ``cotoroid-cli inspect 2da|gff --json`` prints
(see ``apps/cotoroid-cli/src/canonical_json.rs`` for the format), so the two
can be compared by hash.

PyKotor is used only as an oracle: this script imports it from the pinned
checkout under ``<lab>/tools/PyKotor-openkotor`` and ports nothing from it.

Run with ``uv run`` through the maintained PyKotor venv (never bare ``python``; see
``_pykotor.py``). ``PYKOTOR_PY`` is ``<lab>/tools/PyKotor-openkotor/.venv/Scripts/python.exe``::

    # one file, JSON on stdout
    uv run --no-project --python "$PYKOTOR_PY" tooling/crosscheck/gff_2da_dump.py path/to/file.utc

    # a directory: per-file hashes, JSON dumps, comparison with the Rust side
    uv run --no-project --python "$PYKOTOR_PY" tooling/crosscheck/gff_2da_dump.py DIR \\
        --hashes OUT/py-hashes.tsv --out-dir OUT/py-json \\
        --compare OUT/rust-hashes.tsv --rust-json-dir OUT/rust-json

Directory mode scans the same extensions as ``cotoroid-cli formats scan``.
Exit status is 1 if any file differs between the two sides.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import struct
import sys
from pathlib import Path

GFF_EXTENSIONS = {
    "are", "bic", "dlg", "fac", "gff", "git", "gui", "ifo", "itp", "jrl", "pth",
    "ptm", "ptt", "res", "utc", "utd", "ute", "uti", "utm", "utp", "uts", "utt",
    "utw",
}

TYPE_NAMES = {
    0: "byte", 1: "char", 2: "word", 3: "short", 4: "dword", 5: "int",
    6: "dword64", 7: "int64", 8: "float", 9: "double", 10: "cexostring",
    11: "resref", 12: "cexolocstring", 13: "void", 14: "struct", 15: "list",
    16: "orientation", 17: "vector",
}

from _pykotor import banner, find_pykotor, prepare  # noqa: E402  (sibling module)


def f32_hex(x: float) -> str:
    return struct.pack(">f", x).hex()


def f64_hex(x: float) -> str:
    return struct.pack(">d", x).hex()


def ascii_lower(s: str) -> str:
    # ASCII-only lowercase, matching the Rust side (str.lower() would also
    # lowercase non-ASCII letters).
    return "".join(chr(ord(c) + 32) if "A" <= c <= "Z" else c for c in s)


def gff_value(ftype: int, value, dump_struct):
    if ftype in (0, 1, 2, 3, 4, 5, 6, 7):
        return int(value)
    if ftype == 8:
        return f32_hex(value)
    if ftype == 9:
        return f64_hex(value)
    if ftype == 10:
        return value
    if ftype == 11:
        return ascii_lower(str(value))
    if ftype == 12:
        subs = [{"id": int(i), "text": t} for i, t in value._substrings.items()]
        return {"strref": int(value.stringref), "substrings": subs}
    if ftype == 13:
        return bytes(value).hex()
    if ftype == 14:
        return dump_struct(value)
    if ftype == 15:
        return [dump_struct(s) for s in value]
    if ftype == 16:
        return [f32_hex(value.x), f32_hex(value.y), f32_hex(value.z), f32_hex(value.w)]
    if ftype == 17:
        return [f32_hex(value.x), f32_hex(value.y), f32_hex(value.z)]
    raise ValueError(f"unsupported field type {ftype}")


def dump_gff(gff) -> dict:
    def dump_struct(s) -> dict:
        fields = []
        for label, ftype, value in s:
            t = int(ftype)
            fields.append(
                {"label": label, "type": TYPE_NAMES[t], "value": gff_value(t, value, dump_struct)}
            )
        return {"id": int(s.struct_id) & 0xFFFFFFFF, "fields": fields}

    return {
        "format": "gff",
        "file_type": gff.content.value,
        "version": "V3.2",
        "root": dump_struct(gff.root),
    }


def dump_2da(table) -> dict:
    headers = list(table.get_headers())
    rows = []
    for i, label in enumerate(table.get_labels()):
        cells = []
        for h in headers:
            v = table.get_cell(i, h)
            cells.append(None if v in ("", "****") else v)
        rows.append({"label": label, "cells": cells})
    return {"format": "2da", "columns": headers, "rows": rows}


def canonical(obj: dict) -> str:
    return json.dumps(obj, separators=(",", ":"), ensure_ascii=True)


def load_pykotor(root: Path):
    prepare(root)
    import logging

    logging.disable(logging.CRITICAL)
    from pykotor.resource.formats.gff import read_gff
    from pykotor.resource.formats.twoda import read_2da

    return read_gff, read_2da


def kind_of(path: str) -> str | None:
    ext = path.rsplit(".", 1)[-1].lower() if "." in path else ""
    if ext == "2da":
        return "2da"
    if ext in GFF_EXTENSIONS:
        return "gff"
    return None


def dump_bytes(kind: str, data: bytes, readers) -> str:
    read_gff, read_2da = readers
    if kind == "2da":
        return canonical(dump_2da(read_2da(data)))
    return canonical(dump_gff(read_gff(data)))


def first_difference(a, b, path="$") -> str:
    """Path of the first difference between two decoded JSON values."""
    if type(a) is not type(b):
        return f"{path}: type {type(a).__name__} vs {type(b).__name__}"
    if isinstance(a, dict):
        for k in a:
            if k not in b:
                return f"{path}.{k}: missing on one side"
            d = first_difference(a[k], b[k], f"{path}.{k}")
            if d:
                return d
        for k in b:
            if k not in a:
                return f"{path}.{k}: missing on one side"
        return ""
    if isinstance(a, list):
        if len(a) != len(b):
            return f"{path}: length {len(a)} vs {len(b)}"
        for i, (x, y) in enumerate(zip(a, b)):
            d = first_difference(x, y, f"{path}[{i}]")
            if d:
                return d
        return ""
    return "" if a == b else f"{path}: values differ"


def describe_difference(path: str, py_json: str | None, rust_file: Path | None) -> str:
    if py_json is None or rust_file is None or not rust_file.is_file():
        return "(no dump to drill into)"
    a = json.loads(rust_file.read_text(encoding="ascii"))
    b = json.loads(py_json)
    return first_difference(a, b) or "(equal after decoding; ordering or number formatting)"


def collect(root: Path) -> dict[str, Path]:
    out: dict[str, Path] = {}
    for dirpath, dirnames, filenames in os.walk(root):
        dirnames[:] = [d for d in dirnames if not os.path.islink(os.path.join(dirpath, d))]
        for name in filenames:
            full = Path(dirpath) / name
            if full.is_symlink():
                continue
            rel = full.relative_to(root).as_posix()
            if kind_of(rel):
                out[rel] = full
    return dict(sorted(out.items()))


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("path", help="a .2da/GFF file, or a directory to scan")
    ap.add_argument("--pykotor", help="path to <lab>/tools/PyKotor-openkotor")
    ap.add_argument("--hashes", help="write relpath<TAB>kind<TAB>sha256 lines here (directory mode)")
    ap.add_argument("--out-dir", help="write canonical JSON dumps here (directory mode)")
    ap.add_argument("--compare", help="Rust-side hashes TSV (from `formats scan --hashes`) to compare against")
    ap.add_argument("--rust-json-dir", help="Rust-side dump dir (from `--dump-dir`), to locate differences")
    args = ap.parse_args()

    print(banner(find_pykotor(args.pykotor)), file=sys.stderr)
    readers = load_pykotor(find_pykotor(args.pykotor))
    target = Path(args.path)

    if target.is_file():
        kind = kind_of(target.name)
        if kind is None:
            sys.exit(f"unrecognised extension: {target.name}")
        sys.stdout.write(dump_bytes(kind, target.read_bytes(), readers) + "\n")
        return 0

    files = collect(target)
    results: dict[str, tuple[str, str, str | None, str | None]] = {}
    for rel, full in files.items():
        kind = kind_of(rel)
        try:
            js = dump_bytes(kind, full.read_bytes(), readers)
            results[rel] = (kind, hashlib.sha256(js.encode("ascii")).hexdigest(), js, None)
        except BaseException as e:  # noqa: BLE001 - oracle failures are data
            results[rel] = (kind, "ERR", None, f"{type(e).__name__}: {e}")

    if args.hashes:
        Path(args.hashes).parent.mkdir(parents=True, exist_ok=True)
        with open(args.hashes, "w", encoding="ascii", newline="\n") as fh:
            for rel, (kind, h, _, _) in results.items():
                fh.write(f"{rel}\t{kind}\t{h}\n")
    if args.out_dir:
        for rel, (_, _, js, _) in results.items():
            if js is not None:
                p = Path(args.out_dir) / f"{rel}.json"
                p.parent.mkdir(parents=True, exist_ok=True)
                p.write_text(js, encoding="ascii", newline="")

    py_ok = sum(1 for r in results.values() if r[1] != "ERR")
    print(f"pykotor: files={len(results)} parsed={py_ok} failed={len(results) - py_ok}")
    for rel, (_, h, _, err) in results.items():
        if h == "ERR":
            print(f"PYKOTOR-FAIL {rel}: {err}")

    if not args.compare:
        return 0

    rust: dict[str, tuple[str, str]] = {}
    for line in Path(args.compare).read_text(encoding="ascii").splitlines():
        rel, kind, h = line.split("\t")
        # `formats scan` also hashes TLK, LYT, VIS, walkmesh, NCS, SSF, LIP and WAV
        # files; this script only dumps 2DA and GFF, so only those are compared.
        if kind in ("2da", "gff"):
            rust[rel] = (kind, h)
    rust_dir = Path(args.rust_json_dir) if args.rust_json_dir else None

    agree = 0
    both_fail: list[str] = []
    cats: dict[str, list[str]] = {}
    for rel in sorted(set(rust) | set(results)):
        r = rust.get(rel)
        p = results.get(rel)
        if r is None or p is None:
            cats.setdefault("file set differs", []).append(rel)
        elif r[1] == "ERR" and p[1] == "ERR":
            both_fail.append(rel)
        elif r[1] == "ERR":
            cats.setdefault("rust fails, pykotor parses", []).append(rel)
        elif p[1] == "ERR":
            cats.setdefault("pykotor fails, rust parses", []).append(rel)
        elif r[1] == p[1]:
            agree += 1
        else:
            cats.setdefault("both parse, dumps differ", []).append(rel)
    print(f"compare: files={len(set(rust) | set(results))} agree={agree} both_fail={len(both_fail)} disagree={sum(len(v) for v in cats.values())}")
    for rel in both_fail:
        print(f"  both fail: {rel}")
    for cat, rels in cats.items():
        print(f"category: {cat}: {len(rels)}")
        for rel in rels:
            detail = ""
            if cat == "both parse, dumps differ":
                detail = " :: " + describe_difference(rel, results[rel][2], rust_dir / f"{rel}.json" if rust_dir else None)
            print(f"  {rel}{detail}")
    return 0 if not cats else 1


if __name__ == "__main__":
    raise SystemExit(main())
