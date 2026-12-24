# SPDX-License-Identifier: GPL-3.0-or-later
# Run with the maintained PyKotor venv (see _pykotor.py); no PEP 723 block on purpose.
"""Cross-check the MDL/MDX reader against PyKotor on a sample of models.

For a random sample of the models in an install's chitin BIFs this script

1. extracts each MDL and MDX from the BIF (offset and size from the KEY/BIF
   tables read by PyKotor's ``Chitin``) into ``--out-dir`` (game content: keep
   it under a folder outside the repository),
2. runs ``cotoroid-cli inspect mdl <file> --animations`` (Rust side), and
3. reads the same pair with PyKotor's ``read_mdl`` (oracle side),

then compares: node count, nodes by type, vertex count, face count, number of
animations, animation events, and for every animation its name, length,
transition time and event count.

PyKotor is used only as an oracle: it is imported from the pinned checkout
under ``<lab>/tools/PyKotor-openkotor`` and nothing is copied from it. The console
summary has counts only; model names appear only in the dumps under
``--out-dir``.

Run with ``uv run`` through the maintained PyKotor venv (never bare ``python``; see
``_pykotor.py``). ``PYKOTOR_PY`` is ``<lab>/tools/PyKotor-openkotor/.venv/Scripts/python.exe``::

    uv run --no-project --python "$PYKOTOR_PY" tooling/crosscheck/mdl_crosscheck.py \\
        --root <install root> \\
        --cli target/release/cotoroid-cli.exe \\
        --out-dir <out>/crosscheck-mdl-k1cp --sample 200

Exit status is 1 if any model differs.
"""

from __future__ import annotations

import argparse
import random
import re
import subprocess
import sys
from pathlib import Path

from _pykotor import banner, find_ci, find_pykotor, prepare  # noqa: E402  (sibling module)


def load_pykotor(root: Path):
    prepare(root)
    import logging

    logging.disable(logging.CRITICAL)
    from pykotor.extract.chitin import Chitin
    from pykotor.resource.formats.mdl import read_mdl
    from pykotor.resource.type import ResourceType

    return Chitin, read_mdl, ResourceType


def walk(node):
    yield node
    for c in node.children:
        yield from walk(c)


def node_kind(n) -> str:
    # PyKotor attaches the mesh object to every mesh node and fills `skin` for
    # skins; it leaves lights, emitters, references, danglymesh and AABB data
    # unset in the binary reader we exercise here, so only "mesh" and "skin"
    # are comparable.
    if n.skin is not None:
        return "skin"
    if n.mesh is not None:
        return "mesh"
    return "other"


RUST_MESH_KINDS = ("trimesh", "skin", "danglymesh", "aabb", "saber", "animmesh")


def pykotor_summary(read_mdl, mdl_bytes: bytes, mdx_bytes: bytes) -> dict:
    m = read_mdl(mdl_bytes, source_ext=mdx_bytes)
    kinds: dict[str, int] = {}
    vertices = faces = nodes = 0
    for n in walk(m.root):
        nodes += 1
        k = node_kind(n)
        kinds[k] = kinds.get(k, 0) + 1
        if n.mesh is not None and n.saber is None:
            vertices += len(n.mesh.vertex_positions)
            faces += len(n.mesh.faces)
    anims = []
    for a in m.anims:
        anims.append((a.name.lower(), float(a.anim_length), float(a.transition_length), len(a.events)))
    return {
        "nodes": nodes,
        "kinds": kinds,
        "vertices": vertices,
        "faces": faces,
        "animations": anims,
        "events": sum(a[3] for a in anims),
    }


LINE = re.compile(r"^(?P<key>[a-z_.]+): (?P<value>.+)$")
ANIM = re.compile(
    r"^animation (?P<name>.*) length=(?P<len>[-0-9.]+)s transition=(?P<tr>[-0-9.]+)s events=(?P<ev>\d+)$"
)


def rust_summary(cli: str, mdl: Path, mdx: Path) -> dict:
    proc = subprocess.run(
        [cli, "inspect", "mdl", str(mdl), "--mdx", str(mdx), "--animations"],
        capture_output=True,
        check=False,
    )
    if proc.returncode != 0:
        raise RuntimeError(proc.stderr.decode("utf-8", "replace").strip()[:300])
    kinds: dict[str, int] = {}
    out: dict = {"animations": []}
    for line in proc.stdout.decode("latin-1").splitlines():
        a = ANIM.match(line)
        if a:
            out["animations"].append(
                (a["name"], float(a["len"]), float(a["tr"]), int(a["ev"]))
            )
            continue
        m = LINE.match(line)
        if not m:
            continue
        key, value = m["key"], m["value"]
        if key.startswith("node."):
            kinds[key[5:]] = int(value)
        elif key in ("nodes", "vertices", "faces"):
            out[key] = int(value)
    out["kinds"] = kinds
    out["events"] = sum(a[3] for a in out["animations"])
    return out


def compare(r: dict, p: dict) -> list[str]:
    diffs = []
    for k in ("nodes", "vertices", "faces", "events"):
        if r.get(k) != p.get(k):
            diffs.append(f"{k}: rust {r.get(k)} pykotor {p.get(k)}")
    rk = {
        "mesh": sum(v for k, v in r["kinds"].items() if k in RUST_MESH_KINDS),
        "skin": r["kinds"].get("skin", 0),
    }
    pk = {"mesh": p["kinds"].get("mesh", 0) + p["kinds"].get("skin", 0), "skin": p["kinds"].get("skin", 0)}
    if rk != pk:
        diffs.append(f"mesh nodes: rust {rk} pykotor {pk}")
    ra, pa = r["animations"], p["animations"]
    if len(ra) != len(pa):
        diffs.append(f"animations: rust {len(ra)} pykotor {len(pa)}")
    else:
        for (rn, rl, rt, re_), (pn, pl, pt, pe) in zip(ra, pa):
            if rn != pn or abs(rl - pl) > 6e-4 or abs(rt - pt) > 6e-4 or re_ != pe:
                diffs.append(f"animation {rn!r}: rust ({rl},{rt},{re_}) pykotor ({pl},{pt},{pe})")
    return diffs


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("--root", required=True, help="install root (holds chitin.key)")
    ap.add_argument("--cli", required=True, help="path to cotoroid-cli")
    ap.add_argument("--out-dir", required=True)
    ap.add_argument("--pykotor", default=None)
    ap.add_argument("--sample", type=int, default=200)
    ap.add_argument("--seed", type=int, default=9)
    args = ap.parse_args()

    root = Path(args.root)
    out_dir = Path(args.out_dir)
    out_dir.mkdir(parents=True, exist_ok=True)
    print(banner(find_pykotor(args.pykotor)), file=sys.stderr)
    Chitin, read_mdl, ResourceType = load_pykotor(find_pykotor(args.pykotor))
    chitin = Chitin(find_ci(root, "chitin.key") or (root / "chitin.key"), root)

    mdl_res: dict[str, object] = {}
    mdx_res: dict[str, object] = {}
    for r in chitin:
        if r.restype() == ResourceType.MDL:
            mdl_res[r.resname().lower()] = r
        elif r.restype() == ResourceType.MDX:
            mdx_res[r.resname().lower()] = r
    names = sorted(n for n in mdl_res if n in mdx_res)
    random.Random(args.seed).shuffle(names)
    names = sorted(names[: args.sample])

    def read(res) -> bytes:
        with open(res.filepath(), "rb") as f:
            f.seek(res.offset())
            return f.read(res.size())

    checked = same = oracle_failed = rust_failed = 0
    categories: dict[str, int] = {}
    report: list[str] = []
    for name in names:
        mdl_bytes, mdx_bytes = read(mdl_res[name]), read(mdx_res[name])
        mdl_path, mdx_path = out_dir / f"{name}.mdl", out_dir / f"{name}.mdx"
        mdl_path.write_bytes(mdl_bytes)
        mdx_path.write_bytes(mdx_bytes)
        checked += 1
        try:
            r = rust_summary(args.cli, mdl_path, mdx_path)
        except Exception as e:  # noqa: BLE001
            rust_failed += 1
            report.append(f"{name}: RUST FAILED {e}")
            continue
        try:
            p = pykotor_summary(read_mdl, mdl_bytes, mdx_bytes)
        except Exception as e:  # noqa: BLE001
            oracle_failed += 1
            report.append(f"{name}: ORACLE FAILED {type(e).__name__}: {str(e)[:120]}")
            continue
        diffs = compare(r, p)
        if diffs:
            for d in diffs:
                categories[d.split(":")[0]] = categories.get(d.split(":")[0], 0) + 1
            report.append(f"{name}: " + "; ".join(diffs))
        else:
            same += 1
        mdl_path.unlink()
        mdx_path.unlink()

    (out_dir / "report.txt").write_text("\n".join(report) + "\n", encoding="utf-8")
    print(f"models checked: {checked}")
    print(f"identical summaries: {same}")
    print(f"PyKotor could not read: {oracle_failed}")
    print(f"Rust reader failed: {rust_failed}")
    for k, v in sorted(categories.items()):
        print(f"  differs in {k}: {v}")
    print(f"details (model names): {out_dir / 'report.txt'}")
    return 0 if same == checked else 1


if __name__ == "__main__":
    sys.exit(main())
