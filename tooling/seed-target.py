# SPDX-License-Identifier: GPL-3.0-or-later
# /// script
# requires-python = ">=3.11"
# dependencies = []
# ///
"""Copies another checkout's third-party build output into a new target dir.

    uv run tooling/seed-target.py <from-target/debug> <to-target/debug> <workspace-root>

Only third-party crates are copied: their artifacts are keyed by version and
features and never change, so cargo reuses them as they are. Our own crates are
skipped. Their copies would carry the other checkout's timestamps, and an
artifact newer than this checkout's sources would look fresh even when it was
built from different code. `incremental/` holds only our crates and is skipped.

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

# `<name>-<16 hex>` with an optional `lib` prefix and extension, as cargo names
# the entries of deps/, .fingerprint/ and build/.
ENTRY = re.compile(r"^(?:lib)?(.+?)-[0-9a-f]{16}(?:\..*)?$")


def our_names(workspace_root: str) -> set[str]:
    """Package and target names of the workspace, with `-` written as `_`."""
    out = subprocess.run(
        ["cargo", "metadata", "--no-deps", "--format-version", "1"],
        cwd=workspace_root,
        check=True,
        capture_output=True,
        text=True,
    ).stdout
    names: set[str] = set()
    for package in json.loads(out)["packages"]:
        names.add(package["name"])
        names.update(target["name"] for target in package["targets"])
    return {name.replace("-", "_") for name in names}


def is_ours(entry: str, ours: set[str]) -> bool:
    match = ENTRY.match(entry)
    if not match:
        # Not a cargo unit (a lock file, a stray file): leave it behind.
        return True
    stem = match.group(1).replace("-", "_")
    return stem in ours or (stem.startswith("lib") and stem[3:] in ours)


def main() -> int:
    if len(sys.argv) != 4:
        print(__doc__, file=sys.stderr)
        return 2
    src, dst, workspace_root = sys.argv[1:]
    ours = our_names(workspace_root)
    jobs = []
    skipped = 0
    for sub in ("deps", ".fingerprint", "build"):
        base = os.path.join(src, sub)
        if not os.path.isdir(base):
            continue
        for entry in os.listdir(base):
            if is_ours(entry, ours):
                skipped += 1
            else:
                jobs.append((os.path.join(base, entry), os.path.join(dst, sub, entry)))

    def copy(job: tuple[str, str]) -> None:
        source, target = job
        if os.path.exists(target):
            return
        if os.path.isdir(source):
            shutil.copytree(source, target)
        else:
            os.makedirs(os.path.dirname(target), exist_ok=True)
            shutil.copy2(source, target)

    started = time.monotonic()
    failed = 0
    with ThreadPoolExecutor(16) as pool:
        for result in pool.map(lambda job: _try(copy, job), jobs):
            failed += result
    print(
        f"seed-target: copied {len(jobs) - failed} third-party entries, "
        f"skipped {skipped} of ours, {failed} failed, {time.monotonic() - started:.0f} s"
    )
    return 0


def _try(copy, job) -> int:
    # A file another build is rewriting may vanish under us; cargo rebuilds it.
    try:
        copy(job)
        return 0
    except OSError:
        return 1


if __name__ == "__main__":
    sys.exit(main())
