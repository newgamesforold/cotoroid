# SPDX-License-Identifier: GPL-3.0-or-later
"""Shared PyKotor locator for the oracle scripts in this directory.

The oracle is the maintained PyKotor build under
``<lab>/tools/PyKotor-openkotor`` (see ``docs/UPSTREAM.md``), used through its
own uv-managed venv. Every script here is run as::

    uv run --no-project --python <lab>/tools/PyKotor-openkotor/.venv/Scripts/python.exe \
        tooling/crosscheck/<script>.py ...

(``.venv/bin/python`` on Linux and macOS.) That interpreter has ``pykotor`` and
``bioware-kaitai-formats`` installed editable, plus ``kaitaistruct``, ``ply``
and ``defusedxml``; nothing is installed or downloaded by running a script, and
nothing from PyKotor is copied into this repository. The scripts carry no
PEP 723 block on purpose: a block would make ``uv run`` build a throwaway
environment without the editable packages.

PyKotor is only an oracle. Nothing here is imported by Cotoroid itself.
"""

from __future__ import annotations

import logging
import os
import subprocess
import sys
from pathlib import Path

CHECKOUT_NAME = "PyKotor-openkotor"
_VENV_PY = ".venv/Scripts/python.exe" if os.name == "nt" else ".venv/bin/python"
_VENV_HINT = (
    f"run with: uv run --no-project --python <lab>/tools/{CHECKOUT_NAME}/{_VENV_PY} "
    "<script> ..."
)


def find_ci(root: Path, *parts: str) -> Path | None:
    """Resolve ``parts`` under ``root`` case-insensitively on POSIX and Windows."""
    cur = root
    for part in parts:
        exact = cur / part
        if exact.exists():
            cur = exact
            continue
        if not cur.is_dir():
            return None
        low = part.lower()
        match = next((p for p in sorted(cur.iterdir()) if p.name.lower() == low), None)
        if match is None:
            return None
        cur = match
    return cur


def path_ci(root: Path, rel: str) -> Path:
    """Resolve slash-separated ``rel`` under ``root`` case-insensitively, falling back to literal join."""
    parts = [p for p in rel.replace("\\", "/").split("/") if p]
    return find_ci(root, *parts) or root.joinpath(*parts)


def find_pykotor(explicit: str | None) -> Path:
    """Locate ``<lab>/tools/PyKotor-openkotor`` (the maintained build)."""
    candidates: list[Path] = []
    if explicit:
        candidates.append(Path(explicit))
    if os.environ.get("KOTOR_LAB_ROOT"):
        candidates.append(Path(os.environ["KOTOR_LAB_ROOT"]) / "tools" / CHECKOUT_NAME)
    here = Path(__file__).resolve()
    for parent in here.parents:
        candidates.append(parent / "tools" / CHECKOUT_NAME)
    for c in candidates:
        if (c / "Libraries" / "PyKotor" / "src" / "pykotor").is_dir():
            return c
    sys.exit(f"PyKotor checkout not found; pass --pykotor <lab>/tools/{CHECKOUT_NAME}")


def prepare(root: Path) -> None:
    """Check that ``pykotor`` imports from ``root`` (the maintained venv) and silence its logging.

    No ``sys.path`` surgery: an import that resolves to another build, or a
    missing dependency such as ``kaitaistruct``, is an error, not something to
    paper over.
    """
    logging.disable(logging.CRITICAL)
    try:
        import pykotor  # noqa: PLC0415
        import kaitaistruct  # noqa: F401, PLC0415
    except ImportError as e:
        sys.exit(f"cannot import {e.name!r}: {_VENV_HINT}")
    got = Path(pykotor.__file__).resolve()
    want = (root / "Libraries" / "PyKotor" / "src").resolve()
    if want not in got.parents:
        sys.exit(f"pykotor imported from {got.parent}, expected under {want}: {_VENV_HINT}")


def banner(root: Path) -> str:
    """One line naming the build in use: package version and the checkout's HEAD."""
    try:
        from importlib.metadata import version  # noqa: PLC0415

        ver = version("pykotor")
    except Exception:  # noqa: BLE001
        ver = "?"
    try:
        head = subprocess.run(
            ["git", "-C", str(root), "rev-parse", "--short=9", "HEAD"],
            capture_output=True,
            check=True,
            text=True,
        ).stdout.strip()
    except Exception:  # noqa: BLE001
        head = "?"
    return f"pykotor {ver} @ {head} ({root.name})"
