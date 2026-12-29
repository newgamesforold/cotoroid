# SPDX-License-Identifier: GPL-3.0-or-later
# /// script
# requires-python = ">=3.11"
# dependencies = []
# ///
"""Copies another checkout's third-party build output into a new target dir.

    uv run tooling/seed-target.py <from-target/debug> <to-target/debug> <workspace-root>

Only third-party crates are copied: their artifacts are keyed by version and
features and never change, so cargo reuses them as they are. Our own crates (all
that cargo builds from a path, also those of another workspace, as the Siloxide
frontend uses them) are skipped. Their copies would carry the other checkout's
timestamps, and an artifact newer than this checkout's sources would look fresh
even when it was built from different code. `incremental/` holds only our crates
and is skipped.

Cargo 1.101 keeps each unit in build/<package>/<16 hex>/, with its fingerprint
inside. A source without such folders is an error, so that a new layout is
noticed: it was not when 1.101 left deps/ and .fingerprint/, and every new
worktree compiled everything again.

Run by tooling/new-worktree.sh; nothing else needs it.
"""

import json
import os
import re
import shutil
import subprocess
import sys
import time
from concurrent.futures import ThreadPoolExecutor

UNIT = re.compile(r"^[0-9a-f]{16}$")


def our_names(workspace_root: str) -> set[str]:
    """Names of the packages that come from a path, not a registry or git."""
    out = subprocess.run(
        ["cargo", "metadata", "--locked", "--format-version", "1"],
        cwd=workspace_root,
        check=True,
        capture_output=True,
        text=True,
    ).stdout
    return {p["name"] for p in json.loads(out)["packages"] if p["source"] is None}


def units(base: str) -> list[tuple[str, str]]:
    """Every `(package, hash)` folder under build/ that has a fingerprint."""
    found = []
    if os.path.isdir(base):
        for package in sorted(os.listdir(base)):
            folder = os.path.join(base, package)
            if os.path.isdir(folder):
                found += [
                    (package, unit)
                    for unit in sorted(os.listdir(folder))
                    if UNIT.match(unit)
                    and os.path.isdir(os.path.join(folder, unit, "fingerprint"))
                ]
    return found


def main() -> int:
    if len(sys.argv) != 4:
        print(__doc__, file=sys.stderr)
        return 2
    src, dst, workspace_root = sys.argv[1:]
    ours = our_names(workspace_root)
    base = os.path.join(src, "build")
    found = units(base)
    if not found:
        print(f"seed-target: no build/<package>/<hash> folders in {src}", file=sys.stderr)
        return 1
    jobs = [
        (os.path.join(base, package, unit), os.path.join(dst, "build", package, unit))
        for package, unit in found
        if package not in ours
    ]
    skipped = len(found) - len(jobs)

    def copy(job: tuple[str, str]) -> None:
        source, target = job
        if not os.path.exists(target):
            shutil.copytree(source, target)

    started = time.monotonic()
    failed = 0
    with ThreadPoolExecutor(16) as pool:
        for result in pool.map(lambda job: _try(copy, job), jobs):
            failed += result
    print(
        f"seed-target: copied {len(jobs) - failed} third-party units, "
        f"skipped {skipped} of ours, {failed} failed, {time.monotonic() - started:.0f} s"
    )
    return 0


def _try(copy, job) -> int:
    # A file another build is rewriting may vanish under us; cargo rebuilds a
    # unit that is not there, so no half of one may stay.
    try:
        copy(job)
        return 0
    except OSError:
        shutil.rmtree(job[1], ignore_errors=True)
        return 1


if __name__ == "__main__":
    sys.exit(main())
