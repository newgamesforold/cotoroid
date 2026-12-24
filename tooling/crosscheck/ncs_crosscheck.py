# SPDX-License-Identifier: GPL-3.0-or-later
# Run with the maintained PyKotor venv (see _pykotor.py); no PEP 723 block on purpose.
"""Cross-check the NCS decoder against PyKotor's NCS reader.

``cotoroid-cli ncs scan --listing FILE`` writes one line per distinct script
content: ``sha256 TAB size TAB instructions TAB resref``. This script reads
NCS resources straight from an install with PyKotor (the chitin BIFs, loose
Override files and a sample of module capsules), decodes each with PyKotor's
``read_ncs`` and compares the instruction count with the Rust listing, keyed
by the SHA-256 of the bytes.

PyKotor is the oracle only: it is imported from the pinned checkout under
``<lab>/tools/PyKotor-openkotor`` and nothing is copied from it. Its NCS reader is known
to disagree with the other references on some operand layouts (see
``specs/formats/ncs.md`` section 8), so a mismatch is a question to settle
with the other references, not a verdict. The console output has counts only;
``--out`` writes the resrefs of mismatching scripts (game-derived: keep it
under a folder outside the repository).

Run with ``uv run`` through the maintained PyKotor venv (never bare ``python``; see
``_pykotor.py``). ``PYKOTOR_PY`` is ``<lab>/tools/PyKotor-openkotor/.venv/Scripts/python.exe``::

    cotoroid-cli --profile k1-patched ncs scan --listing <logs>/k1cp_ncs_listing.tsv
    uv run --no-project --python "$PYKOTOR_PY" tooling/crosscheck/ncs_crosscheck.py \\
        --root <install root> \\
        --listing <logs>/k1cp_ncs_listing.tsv \\
        --capsules 20
"""

from __future__ import annotations

import argparse
import hashlib
import logging
import sys
from pathlib import Path

from _pykotor import banner, find_ci, find_pykotor, prepare  # noqa: E402  (sibling module)


def load_pykotor(root: Path):
    prepare(root)
    logging.disable(logging.CRITICAL)
    from pykotor.extract.chitin import Chitin
    from pykotor.resource.formats.erf import read_erf
    from pykotor.resource.formats.ncs.io_ncs import NCSBinaryReader
    from pykotor.resource.formats.rim import read_rim

    def read_ncs(data: bytes):
        # The reader itself; its decorator re-raises every failure as one
        # generic ValueError whose `__cause__` is the real error.
        return NCSBinaryReader(data).load()

    return Chitin, read_erf, read_rim, read_ncs


NCS_TYPE_ID = 2010


def read_listing(path: Path) -> dict[str, tuple[int, int, str]]:
    rows: dict[str, tuple[int, int, str]] = {}
    for line in path.read_text(encoding="latin-1").splitlines():
        parts = line.split("\t")
        if len(parts) == 4:
            rows[parts[0]] = (int(parts[1]), int(parts[2]), parts[3])
    return rows


def chitin_scripts(Chitin, root: Path):
    chitin = Chitin(str(find_ci(root, "chitin.key") or (root / "chitin.key")), str(root))
    for resources in chitin._resource_dict.values():  # noqa: SLF001
        for r in resources:
            if int(r.restype().type_id) == NCS_TYPE_ID:
                yield "chitin", r.resname(), bytes(r.data())


def override_scripts(root: Path):
    for d in root.iterdir():
        if d.is_dir() and d.name.lower() == "override":
            for f in sorted(d.rglob("*")):
                if f.is_file() and f.suffix.lower() == ".ncs":
                    yield "override", f.stem, f.read_bytes()


def capsule_scripts(read_erf, read_rim, root: Path, limit: int):
    modules = next((d for d in root.iterdir() if d.is_dir() and d.name.lower() == "modules"), None)
    if modules is None:
        return
    files = sorted(
        f for f in modules.iterdir() if f.suffix.lower() in (".mod", ".rim") and f.is_file()
    )
    step = max(1, len(files) // max(1, limit))
    for f in files[::step][:limit]:
        reader = read_erf if f.suffix.lower() == ".mod" else read_rim
        try:
            archive = reader(str(f))
        except Exception as e:  # noqa: BLE001
            print(f"cannot read {f.name}: {type(e).__name__}", file=sys.stderr)
            continue
        for res in archive:
            if int(res.restype.type_id) == NCS_TYPE_ID:
                yield "capsule", str(res.resref), bytes(res.data)


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--root", required=True, help="install root")
    ap.add_argument("--listing", required=True, help="file written by `ncs scan --listing`")
    ap.add_argument("--capsules", type=int, default=20, help="module capsules to sample (default 20)")
    ap.add_argument("--pykotor", help="PyKotor checkout (default: <lab>/tools/PyKotor-openkotor)")
    ap.add_argument("--out", help="write mismatching resrefs here")
    args = ap.parse_args()

    root = Path(args.root)
    print(banner(find_pykotor(args.pykotor)), file=sys.stderr)
    Chitin, read_erf, read_rim, read_ncs = load_pykotor(find_pykotor(args.pykotor))
    rust = read_listing(Path(args.listing))

    stats: dict[str, dict[str, int]] = {}
    mismatches: list[str] = []
    seen: set[str] = set()
    py_errors: dict[str, int] = {}

    def source():
        yield from chitin_scripts(Chitin, root)
        yield from override_scripts(root)
        yield from capsule_scripts(read_erf, read_rim, root, args.capsules)

    for origin, resref, data in source():
        digest = hashlib.sha256(data).hexdigest()
        if digest in seen:
            continue
        seen.add(digest)
        s = stats.setdefault(
            origin, dict(scripts=0, equal=0, differ=0, py_error=0, not_in_rust_listing=0)
        )
        s["scripts"] += 1
        row = rust.get(digest)
        if row is None:
            s["not_in_rust_listing"] += 1
            mismatches.append(f"{origin}\t{resref}\tnot in the Rust listing")
            continue
        try:
            py_count = len(read_ncs(data).instructions)
        except Exception as e:  # noqa: BLE001
            s["py_error"] += 1
            cause = e.__cause__ or e
            key = f"{type(cause).__name__}: {str(cause)[:80]}"
            py_errors[key] = py_errors.get(key, 0) + 1
            mismatches.append(f"{origin}\t{resref}\tpykotor error {type(e).__name__}")
            continue
        if py_count == row[1]:
            s["equal"] += 1
        else:
            s["differ"] += 1
            mismatches.append(f"{origin}\t{resref}\trust {row[1]} pykotor {py_count}")

    for origin, s in stats.items():
        print(origin, " ".join(f"{k}={v}" for k, v in s.items()))
    for msg, n in sorted(py_errors.items(), key=lambda kv: -kv[1]):
        print(f"  PyKotor error x{n}: {msg}")
    total = sum(s["scripts"] for s in stats.values())
    bad = sum(s["differ"] + s["py_error"] + s["not_in_rust_listing"] for s in stats.values())
    print(f"distinct scripts compared: {total}; mismatching: {bad}")
    if args.out:
        Path(args.out).write_text("\n".join(mismatches) + "\n", encoding="utf-8")
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
