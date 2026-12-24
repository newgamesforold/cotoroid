# SPDX-License-Identifier: GPL-3.0-or-later
# /// script
# requires-python = ">=3.11"
# dependencies = []
# ///
"""Runs every test of cotoroid-core with one process per test binary.

    uv run tooling/core-tests.py

nextest starts a process for each test. For the ~3,300 tests of cotoroid-core
that start-up is most of the time: 21-23 s, against 7-8 s here (2026-12-12).
Run by tooling/merge-gate.sh, whose nextest step leaves cotoroid-core out.

The binaries are the ones nextest builds for the whole workspace, so nothing is
built twice (`cargo test -p cotoroid-core` selects other features). Exit status:
0 when every binary passed, 1 otherwise, also when no binary or no test is found.
"""

import json
import os
import re
import subprocess
import sys

PACKAGE = "cotoroid-core"
PASSED = re.compile(r"^test result: \w+\. (\d+) passed; (\d+) failed;", re.M)


def main() -> int:
    sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    listed = subprocess.run(
        ["cargo", "nextest", "list", "--workspace", "--list-type", "binaries-only"]
        + ["--message-format", "json"],
        stdout=subprocess.PIPE,
    )
    if listed.returncode:
        return 1
    binaries = [
        b
        for b in json.loads(listed.stdout)["rust-binaries"].values()
        if b["binary-id"].split("::")[0] == PACKAGE
    ]
    crate = os.path.join(os.getcwd(), "crates", PACKAGE)
    env = dict(os.environ, CARGO_MANIFEST_DIR=crate)
    ok = bool(binaries)
    total = 0
    for b in sorted(binaries, key=lambda b: b["binary-id"]):
        print(f"=== {b['binary-id']}", flush=True)
        run = subprocess.run(
            [b["binary-path"]],
            cwd=crate,
            env=env,
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
            text=True,
            encoding="utf-8",
            errors="replace",
        )
        print(run.stdout, flush=True)
        result = PASSED.search(run.stdout)
        if result:
            total += int(result[1]) + int(result[2])
        if run.returncode or not result:
            print(f"BINARY FAILED {b['binary-id']}: exit status {run.returncode}")
            ok = False
    print(f"{PACKAGE}: {total} tests run in {len(binaries)} binaries")
    return 0 if ok and total else 1


if __name__ == "__main__":
    sys.exit(main())
