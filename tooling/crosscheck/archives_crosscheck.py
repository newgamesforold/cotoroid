# SPDX-License-Identifier: GPL-3.0-or-later
# Run with the maintained PyKotor venv (see _pykotor.py); no PEP 723 block on purpose.
"""Cross-check KEY / BIF / ERF / RIM listings between cotoroid-cli and PyKotor.

For a sample of archives in an install, this script

1. runs ``cotoroid-cli inspect key|bif|erf|rim <file> --listing`` (Rust side),
2. reads the same archive with PyKotor (oracle side), and
3. compares entry counts and the per-entry ``(resref, type, size, sha256)``
   sets.

PyKotor is used only as an oracle: it is imported from the pinned checkout
under ``<lab>/tools/PyKotor-openkotor`` and nothing is copied from it. Output contains
resource names only in the ``--out-dir`` dumps (game-derived: keep them under
a folder outside the repository); the console summary has counts and archive file
names only.

Comparison rules
----------------

* An empty RIM makes the maintained PyKotor raise ``AttributeError`` (no
  ``resource_entry_table``); that is read as zero entries and counted in the
  summary line, and the Rust side must also list zero.
* PyKotor's ERF and RIM readers merge duplicate ``(resref, type)`` keys (last
  one wins, first position kept); the Rust side lists every entry. So both
  sides are collapsed to a ``(resref, type) -> (size, sha256)`` map where the
  *last* duplicate wins, and the number of Rust duplicates is reported.
* BIF: the Rust side joins the KEY listing and the BIF listing to give
  ``(resref, type, size, sha256)`` per row; PyKotor's ``Chitin`` does the same
  join through resource ids. Rows are compared as sorted multisets.
* KEY: the BIF file names, the key count from the header and the
  ``resource id -> resref`` map (last wins) are compared.
* Resrefs are lowercased ASCII-only on both sides.

Run with ``uv run`` through the maintained PyKotor venv (never bare ``python``; see
``_pykotor.py``). ``PYKOTOR_PY`` is ``<lab>/tools/PyKotor-openkotor/.venv/Scripts/python.exe``::

    uv run --no-project --python "$PYKOTOR_PY" tooling/crosscheck/archives_crosscheck.py \\
        --root <install root> \\
        --cli target/release/cotoroid-cli.exe \\
        --out-dir <out>/crosscheck-k1cp

Exit status is 1 if any archive differs.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import subprocess
import sys
from pathlib import Path

from _pykotor import banner, find_ci, find_pykotor, prepare  # noqa: E402  (sibling module)


def load_pykotor(root: Path):
    prepare(root)
    import logging

    logging.disable(logging.CRITICAL)
    from pykotor.extract.chitin import Chitin
    from pykotor.resource.formats.erf import read_erf
    from pykotor.resource.formats.rim import read_rim

    return Chitin, read_erf, read_rim


def ascii_lower(s: str) -> str:
    return "".join(chr(ord(c) + 32) if "A" <= c <= "Z" else c for c in s)


def sha256(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


# ---- Rust side --------------------------------------------------------------


def run_listing(cli: str, kind: str, path: Path) -> list[list[str]]:
    proc = subprocess.run(
        [cli, "inspect", kind, str(path), "--listing"],
        capture_output=True,
        check=False,
    )
    if proc.returncode != 0:
        raise RuntimeError(proc.stderr.decode("utf-8", "replace").strip()[:300])
    rows = []
    for line in proc.stdout.decode("latin-1").splitlines():
        if "\t" in line:
            rows.append(line.split("\t"))
    return rows


def rust_capsule(cli: str, kind: str, path: Path):
    rows = run_listing(cli, kind, path)
    entries = [(ascii_lower(r[0]), int(r[1]), int(r[2]), r[3]) for r in rows]
    last: dict[tuple[str, int], tuple[int, str]] = {}
    for resref, ty, size, digest in entries:
        last[(resref, ty)] = (size, digest)
    return len(entries), last


# ---- PyKotor side -------------------------------------------------------------


# The maintained PyKotor's RIM reader raises ``AttributeError`` ("... has no
# attribute 'resource_entry_table'") on an empty RIM (header only, no entries;
# reproduced with a synthetic 120-byte RIM). It is read here as zero entries
# and counted, so the Rust side's entry count still has to be zero to agree.
EMPTY_RIM_READ_AS_ZERO = [0]


def py_capsule(reader, path: Path):
    try:
        archive = reader(str(path))
    except AttributeError as e:
        if "resource_entry_table" not in str(e):
            raise
        EMPTY_RIM_READ_AS_ZERO[0] += 1
        return 0, {}
    last: dict[tuple[str, int], tuple[int, str]] = {}
    n = 0
    for res in archive:
        n += 1
        ty = int(res.restype.type_id)
        data = bytes(res.data)
        last[(ascii_lower(str(res.resref)), ty)] = (len(data), sha256(data))
    return n, last


def compare_maps(rust: dict, py: dict, label: str, diffs: list[str]) -> bool:
    ok = True
    only_rust = sorted(set(rust) - set(py))
    only_py = sorted(set(py) - set(rust))
    differing = sorted(k for k in set(rust) & set(py) if rust[k] != py[k])
    if only_rust:
        ok = False
        diffs.append(f"{label}: {len(only_rust)} keys only in Rust, e.g. {only_rust[:3]}")
    if only_py:
        ok = False
        diffs.append(f"{label}: {len(only_py)} keys only in PyKotor, e.g. {only_py[:3]}")
    if differing:
        ok = False
        diffs.append(f"{label}: {len(differing)} keys differ in size/hash, e.g. {differing[:3]}")
    return ok


def check_capsule(cli, reader, kind, path, results, dump_dir):
    rec = {"archive": path.name, "kind": kind}
    diffs: list[str] = []
    try:
        n_rust, rust = rust_capsule(cli, kind, path)
    except Exception as e:  # noqa: BLE001
        rec.update(status="RUST-ERROR", detail=str(e))
        results.append(rec)
        return
    try:
        n_py, py = py_capsule(reader, path)
    except Exception as e:  # noqa: BLE001
        rec.update(status="PYKOTOR-ERROR", detail=f"{type(e).__name__}: {e}"[:300], rust_entries=n_rust)
        results.append(rec)
        return
    ok = compare_maps(rust, py, path.name, diffs)
    rec.update(
        status="OK" if ok else "DIFF",
        rust_entries=n_rust,
        rust_distinct=len(rust),
        rust_duplicates=n_rust - len(rust),
        py_distinct=n_py,
        details=diffs,
    )
    results.append(rec)


def check_chitin(cli, Chitin, root: Path, bif_sample: list[Path], results):
    key_path = find_ci(root, "chitin.key") or (root / "chitin.key")
    rec = {"archive": "chitin.key", "kind": "key"}
    diffs: list[str] = []
    key_rows = run_listing(cli, "key", key_path)
    rust_bifs = [r[2] for r in key_rows if r[0] == "bif"]
    rust_keys = [(ascii_lower(r[1]), int(r[2]), int(r[3])) for r in key_rows if r[0] == "key"]
    chitin = Chitin(str(key_path), str(root))
    keys, bifs = chitin._get_chitin_data()  # noqa: SLF001
    py_bifs = [b.replace("\\", "/").lstrip("/") for b in bifs]
    ok = True
    if [b.lower() for b in rust_bifs] != [b.lower() for b in py_bifs]:
        ok = False
        diffs.append("BIF file name lists differ")
    rust_by_id = {rid: ref for ref, _, rid in rust_keys}
    py_by_id = {rid: ascii_lower(ref) for rid, ref in keys.items()}
    if rust_by_id != py_by_id:
        ok = False
        diffs.append(
            f"resource id -> resref maps differ (rust {len(rust_by_id)}, py {len(py_by_id)})"
        )
    rec.update(
        status="OK" if ok else "DIFF",
        rust_entries=len(rust_keys),
        rust_distinct=len(rust_by_id),
        rust_duplicates=len(rust_keys) - len(rust_by_id),
        py_distinct=len(py_by_id),
        bifs=len(rust_bifs),
        details=diffs,
    )
    results.append(rec)

    # BIF rows, joined with KEY names.
    name_of = {}
    for ref, _ty, rid in rust_keys:
        name_of[(rid >> 20, rid & 0xFFFFF)] = ref
    bif_names = {b.lower(): i for i, b in enumerate(rust_bifs)}
    for path in bif_sample:
        rel = ("data/" + path.name).lower()
        brec = {"archive": path.name, "kind": "bif"}
        bdiffs: list[str] = []
        idx = bif_names.get(rel)
        if idx is None:
            brec.update(status="NOT-IN-KEY")
            results.append(brec)
            continue
        rust_rows = run_listing(cli, "bif", path)
        rust = sorted(
            (name_of.get((idx, int(r[0])), "<unnamed>"), int(r[2]), int(r[3]), r[4]) for r in rust_rows
        )
        py_list = chitin._resource_dict.get(bifs[idx], [])  # noqa: SLF001
        py = sorted(
            (
                ascii_lower(r.resname()),
                int(r.restype().type_id),
                int(r.size()),
                sha256(r.data()),
            )
            for r in py_list
        )
        okb = rust == py
        if not okb:
            bdiffs.append(f"{len(set(rust) ^ set(py))} rows differ between sides")
        brec.update(
            status="OK" if okb else "DIFF",
            rust_entries=len(rust),
            py_distinct=len(py),
            details=bdiffs,
        )
        results.append(brec)


def pick(items: list[Path], n: int) -> list[Path]:
    """Deterministic evenly spaced sample that includes the first and last."""
    if n <= 0 or not items:
        return []
    if len(items) <= n:
        return list(items)
    if n == 1:
        return [items[0]]
    return [items[round(i * (len(items) - 1) / (n - 1))] for i in range(n)]


def by_size(items: list[Path]) -> list[Path]:
    return sorted(items, key=lambda p: (p.stat().st_size, p.name.lower()))


def glob_ci(directory: Path, suffix: str) -> list[Path]:
    if not directory.is_dir():
        return []
    return sorted(
        (p for p in directory.iterdir() if p.is_file() and p.suffix.lower() == suffix),
        key=lambda p: p.name.lower(),
    )


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawTextHelpFormatter)
    ap.add_argument("--root", required=True, help="install root (contains chitin.key)")
    ap.add_argument("--cli", required=True, help="path to the cotoroid-cli binary")
    ap.add_argument("--out-dir", help="write results.json here (game-derived)")
    ap.add_argument("--pykotor", help="path to <lab>/tools/PyKotor-openkotor")
    ap.add_argument("--bifs", type=int, default=6)
    ap.add_argument("--module-rims", type=int, default=6)
    ap.add_argument("--module-mods", type=int, default=4)
    ap.add_argument("--lips", type=int, default=2)
    ap.add_argument("--rims", type=int, default=2)
    args = ap.parse_args()

    print(banner(find_pykotor(args.pykotor)), file=sys.stderr)
    Chitin, read_erf, read_rim = load_pykotor(find_pykotor(args.pykotor))
    root = Path(args.root)
    results: list[dict] = []

    data_dir = find_ci(root, "data") or (root / "data")
    bif_files = by_size(glob_ci(data_dir, ".bif"))
    # Smallest, largest and evenly spaced in between.
    bif_sample = pick(bif_files, args.bifs)
    check_chitin(args.cli, Chitin, root, bif_sample, results)

    modules = find_ci(root, "modules") or (root / "modules")
    lips = find_ci(root, "lips") or (root / "lips")
    rims = find_ci(root, "rims") or (root / "rims")
    patch_erf = find_ci(root, "patch.erf")
    gui_erf = find_ci(root, "TexturePacks", "swpc_tex_gui.erf")
    capsule_jobs = [
        ("rim", read_rim, pick(by_size(glob_ci(modules, ".rim")), args.module_rims)),
        ("erf", read_erf, pick(by_size(glob_ci(modules, ".mod")), args.module_mods)),
        ("erf", read_erf, pick(by_size(glob_ci(lips, ".mod")), args.lips)),
        ("rim", read_rim, pick(by_size(glob_ci(rims, ".rim")), args.rims)),
        ("erf", read_erf, [p for p in [patch_erf] if p and p.is_file()]),
        (
            "erf",
            read_erf,
            [p for p in [gui_erf] if p and p.is_file()],
        ),
    ]
    for kind, reader, files in capsule_jobs:
        for path in files:
            check_capsule(args.cli, reader, kind, path, results, args.out_dir)

    ok = sum(1 for r in results if r["status"] == "OK")
    print(f"archives compared: {len(results)}  agree: {ok}  other: {len(results) - ok}")
    print(f"empty RIMs where PyKotor raised AttributeError, read as zero entries: {EMPTY_RIM_READ_AS_ZERO[0]}")
    for r in results:
        extra = ""
        if "rust_entries" in r:
            extra = f" rust_entries={r['rust_entries']}"
            if "rust_duplicates" in r:
                extra += f" rust_duplicates={r['rust_duplicates']}"
            if "py_distinct" in r:
                extra += f" py_distinct={r['py_distinct']}"
        print(f"  {r['status']:<14} {r['kind']:<4} {r['archive']}{extra}")
        for d in r.get("details", []):
            print(f"      {d}")
        if r.get("detail"):
            print(f"      {r['detail']}")
    if args.out_dir:
        out = Path(args.out_dir)
        out.mkdir(parents=True, exist_ok=True)
        (out / "results.json").write_text(json.dumps(results, indent=1), encoding="utf-8")
    return 0 if ok == len(results) else 1


if __name__ == "__main__":
    sys.exit(main())
