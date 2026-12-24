# SPDX-License-Identifier: GPL-3.0-or-later
# Run with the maintained PyKotor venv (see _pykotor.py); no PEP 723 block on purpose.
"""Cross-check TLK, LYT, VIS and walkmesh structure between cotoroid-cli and PyKotor.

For one install this script

1. compares ``dialog.tlk``: entry count, header language id and, per entry,
   the length of the text bytes, the SHA-256 of the text bytes and the
   voice-over resref (``cotoroid-cli inspect tlk --listing`` against
   PyKotor's ``read_tlk``);
2. for a sample of modules (or all), extracts every LYT, VIS, WOK, PWK and DWK
   from the module capsules with PyKotor's ERF/RIM readers, writes them under
   ``--out-dir``, runs ``cotoroid-cli inspect lyt|vis|wok|pwk|dwk`` on each and
   compares the counts with what PyKotor parses from the same bytes.

PyKotor is used only as an oracle: it is imported from the pinned checkout
under ``<lab>/tools/PyKotor-openkotor`` and nothing is copied from it. The console
output has counts and capsule names only; the extracted resources and any
per-entry listing are game-derived and stay under ``--out-dir`` (put it under
a folder outside the repository).

Compared (Rust shape key -> PyKotor value)
-----------------------------------------

* LYT: ``rooms``, ``tracks``, ``obstacles``, ``door_hooks``.
* VIS: ``distinct_names`` (headers and children; PyKotor's ``all_rooms``),
  and ``distinct_pairs``. (Header-only room counts are not compared: PyKotor
  creates an entry for every child room too.)
* WOK/PWK/DWK: ``faces``, ``type`` (0 object, 1 area), and for WOK the number
  of walkable faces against ``adjacency_rows`` (the file stores one adjacency
  row per walkable face).

Run with ``uv run`` through the maintained PyKotor venv (never bare ``python``; see
``_pykotor.py``). ``PYKOTOR_PY`` is ``<lab>/tools/PyKotor-openkotor/.venv/Scripts/python.exe``::

    uv run --no-project --python "$PYKOTOR_PY" tooling/crosscheck/layout_walkmesh_crosscheck.py \\
        --root <install root> \\
        --cli target/debug/cotoroid-cli.exe \\
        --out-dir <out>/crosscheck-vanilla

Exit status is 1 if anything differs.
"""

from __future__ import annotations

import argparse
import hashlib
import subprocess
import sys
from pathlib import Path

from _pykotor import banner, find_ci, find_pykotor, prepare  # noqa: E402  (sibling module)


def load_pykotor(root: Path):
    prepare(root)
    import logging

    logging.disable(logging.CRITICAL)
    from pykotor.extract.chitin import Chitin
    from pykotor.resource.formats.bwm import read_bwm
    from pykotor.resource.formats.erf import read_erf
    from pykotor.resource.formats.lyt import read_lyt
    from pykotor.resource.formats.rim import read_rim
    from pykotor.resource.formats.tlk import read_tlk
    from pykotor.resource.formats.vis import read_vis

    return Chitin, read_bwm, read_erf, read_lyt, read_rim, read_tlk, read_vis


def run_cli(cli: str, *args: str) -> str:
    proc = subprocess.run([cli, "inspect", *args], capture_output=True, check=False)
    if proc.returncode != 0:
        raise RuntimeError(proc.stderr.decode("utf-8", "replace").strip()[:300])
    return proc.stdout.decode("latin-1")


def parse_shape(text: str) -> dict[str, str]:
    out: dict[str, str] = {}
    for line in text.splitlines():
        if ": " in line:
            key, value = line.split(": ", 1)
            out[key.strip()] = value.strip()
    return out


def ascii_lower(s: str) -> str:
    return "".join(chr(ord(c) + 32) if "A" <= c <= "Z" else c for c in s)


# ---- TLK --------------------------------------------------------------------


def check_tlk(cli: str, root: Path, read_tlk, out_dir: Path) -> list[str]:
    path = next((p for p in root.iterdir() if p.name.lower() == "dialog.tlk"), None)
    if path is None:
        return ["dialog.tlk not found"]
    rust_rows = [
        line.split("\t")
        for line in run_cli(cli, "tlk", str(path), "--listing").splitlines()
        if "\t" in line
    ]
    shape = parse_shape(run_cli(cli, "tlk", str(path)))
    tlk = read_tlk(str(path))
    problems: list[str] = []
    print(
        f"tlk: rust entries {len(rust_rows)}, pykotor entries {len(tlk)}, "
        f"rust language id {shape.get('language_id')}, pykotor language {int(tlk.language)}"
    )
    if len(rust_rows) != len(tlk):
        problems.append(f"entry count differs ({len(rust_rows)} vs {len(tlk)})")
    if str(int(tlk.language)) != shape.get("language_id"):
        problems.append("language id differs")
    text_diff = voice_diff = 0
    encoding = tlk.language.get_encoding()
    first_diffs: list[int] = []
    for i, entry in tlk:
        if i >= len(rust_rows):
            break
        row = rust_rows[i]
        try:
            raw = entry.text.encode(encoding)
        except UnicodeEncodeError:
            raw = entry.text.encode("utf-8")
        same_text = hashlib.sha256(raw).hexdigest() == row[3] and len(raw) == int(row[2])
        if not same_text:
            text_diff += 1
            if len(first_diffs) < 5:
                first_diffs.append(i)
        if ascii_lower(str(entry.voiceover)) != row[4]:
            voice_diff += 1
    print(
        f"tlk: entries with different text bytes {text_diff}, "
        f"different voice-over resref {voice_diff}"
    )
    if text_diff:
        problems.append(f"{text_diff} entries differ in text bytes (first strrefs {first_diffs})")
    if voice_diff:
        problems.append(f"{voice_diff} entries differ in voice-over resref")
    return problems


# ---- modules ----------------------------------------------------------------

ORACLE_FAILURES: list[str] = []
KINDS = {"lyt", "vis", "wok", "pwk", "dwk"}


def capsule_entries(path: Path, read_erf, read_rim):
    lower = path.name.lower()
    archive = read_rim(str(path)) if lower.endswith(".rim") else read_erf(str(path))
    for res in archive:
        ext = res.restype.extension.lower()
        if ext in KINDS:
            yield str(res.resref).lower(), ext, bytes(res.data)


def check_resource(cli, ext, data, out_file: Path, read_bwm, read_lyt, read_vis, mismatches):
    out_file.write_bytes(data)
    shape = parse_shape(run_cli(cli, ext, str(out_file)))
    problems = []

    def cmp(label, rust, py):
        if str(rust) != str(py):
            problems.append(f"{label}: rust {rust} vs pykotor {py}")

    try:
        compare_with_pykotor(ext, data, shape, cmp, read_bwm, read_lyt, read_vis)
    except Exception as e:  # PyKotor is strict about some files the engines accept
        ORACLE_FAILURES.append(f"{out_file.name}: {type(e).__name__}")
        return None
    for p in problems:
        mismatches.append(f"{out_file.name}: {p}")
    return not problems


def compare_with_pykotor(ext, data, shape, cmp, read_bwm, read_lyt, read_vis):
    if ext == "lyt":
        lyt = read_lyt(data)
        cmp("rooms", shape["rooms"], len(lyt.rooms))
        cmp("tracks", shape["tracks"], len(lyt.tracks))
        cmp("obstacles", shape["obstacles"], len(lyt.obstacles))
        cmp("door_hooks", shape["door_hooks"], len(lyt.doorhooks))
    elif ext == "vis":
        vis = read_vis(data)
        rooms = {ascii_lower(r) for r in vis.all_rooms()}
        pairs = 0
        for observer, observed in vis:
            pairs += len({ascii_lower(o) for o in observed})
        cmp("distinct_names (headers + children)", shape["distinct_names"], len(rooms))
        cmp("distinct_pairs", shape["distinct_pairs"], pairs)
    else:
        bwm = read_bwm(data)
        cmp("faces", shape["faces"], len(bwm.faces))
        cmp("type", shape["type"].split(" ")[0], int(bwm.walkmesh_type))
        if ext == "wok":
            cmp(
                "walkable faces vs adjacency_rows",
                shape["adjacency_rows"],
                len(bwm.walkable_faces()),
            )


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--root", required=True, help="install root (vanilla-reference or k1cp-reference)")
    ap.add_argument("--cli", required=True, help="path to cotoroid-cli")
    ap.add_argument("--out-dir", required=True, help="where extracted resources go (outside the repository: game-derived)")
    ap.add_argument("--pykotor", help="PyKotor checkout (default: <lab>/tools/PyKotor-openkotor)")
    ap.add_argument("--modules", type=int, default=20, help="modules to sample (0 = all)")
    ap.add_argument(
        "--chitin-per-kind",
        type=int,
        default=200,
        help="chitin resources to sample per kind (0 = all)",
    )
    ap.add_argument("--skip-tlk", action="store_true")
    args = ap.parse_args()

    print(banner(find_pykotor(args.pykotor)), file=sys.stderr)
    Chitin, read_bwm, read_erf, read_lyt, read_rim, read_tlk, read_vis = load_pykotor(
        find_pykotor(args.pykotor)
    )
    root = Path(args.root)
    out_dir = Path(args.out_dir)
    out_dir.mkdir(parents=True, exist_ok=True)
    failed = False

    if not args.skip_tlk:
        problems = check_tlk(args.cli, root, read_tlk, out_dir)
        for p in problems:
            print("TLK MISMATCH:", p)
        failed |= bool(problems)

    # Resources in the chitin BIFs (vanilla keeps layouts, visibility and
    # walkmeshes there, not in the module capsules). Every Nth resource of each
    # kind, so the sample covers the whole archive set.
    chitin = Chitin(str(find_ci(root, "chitin.key") or (root / "chitin.key")), str(root))
    by_kind: dict[str, list] = {k: [] for k in KINDS}
    for res in chitin:
        ext = res.restype().extension.lower()
        if ext in KINDS:
            by_kind[ext].append(res)
    counts = {k: [0, 0, 0] for k in sorted(KINDS)}
    mismatches: list[str] = []
    for ext, resources in by_kind.items():
        step = max(1, len(resources) // args.chitin_per_kind) if args.chitin_per_kind else 1
        for res in resources[::step]:
            out_file = out_dir / f"chitin.{res.resname().lower()}.{ext}"
            ok = check_resource(
                args.cli, ext, bytes(res.data()), out_file, read_bwm, read_lyt, read_vis, mismatches
            )
            counts[ext][0] += 1
            counts[ext][1] += int(bool(ok))
            counts[ext][2] += int(ok is None)
    print(
        "chitin resources available: "
        + ", ".join(f"{k} {len(v)}" for k, v in sorted(by_kind.items()))
    )

    # Loose files in Override (K1CP ships layouts, visibility and walkmeshes there).
    override_dir = next((p for p in root.iterdir() if p.name.lower() == "override"), None)
    if override_dir is not None:
        for path in sorted(override_dir.iterdir()):
            ext = path.suffix.lower().lstrip(".")
            if path.is_file() and ext in KINDS:
                ok = check_resource(
                    args.cli, ext, path.read_bytes(), out_dir / f"override.{path.name.lower()}",
                    read_bwm, read_lyt, read_vis, mismatches,
                )
                counts[ext][0] += 1
                counts[ext][1] += int(bool(ok))
                counts[ext][2] += int(ok is None)

    modules_dir = next((p for p in root.iterdir() if p.name.lower() == "modules"), None)
    if modules_dir is None:
        print("no modules directory")
        return 1 if failed else 0
    capsules = sorted(
        p for p in modules_dir.iterdir() if p.suffix.lower() in {".mod", ".rim"}
    )
    if args.modules:
        # Sample whole modules (all capsules of a stem), spread over the sorted names.
        def stem(p: Path) -> str:
            name = p.stem.lower()
            return name[:-2] if name.endswith("_s") else name

        stems = sorted({stem(p) for p in capsules})
        step = max(1, len(stems) // args.modules)
        chosen = set(stems[::step][: args.modules])
        capsules = [p for p in capsules if stem(p) in chosen]
    for capsule in capsules:
        for resref, ext, data in capsule_entries(capsule, read_erf, read_rim):
            out_file = out_dir / f"{capsule.name}.{resref}.{ext}"
            ok = check_resource(args.cli, ext, data, out_file, read_bwm, read_lyt, read_vis, mismatches)
            counts[ext][0] += 1
            counts[ext][1] += int(bool(ok))
            counts[ext][2] += int(ok is None)
    print(f"capsules sampled: {len(capsules)}")
    for ext, (n, ok, unread) in counts.items():
        print(
            f"{ext}: {n} resources, {ok} agree on every compared count, "
            f"{unread} not readable by PyKotor"
        )
    for f in ORACLE_FAILURES[:20]:
        print("PYKOTOR FAILED:", f)
    for m in mismatches[:50]:
        print("MISMATCH:", m)
    if len(mismatches) > 50:
        print(f"... and {len(mismatches) - 50} more")
    failed |= bool(mismatches)
    return 1 if failed else 0


if __name__ == "__main__":
    raise SystemExit(main())
