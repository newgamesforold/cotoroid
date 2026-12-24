# SPDX-License-Identifier: GPL-3.0-or-later
# /// script
# requires-python = ">=3.9"
# dependencies = []
# ///
"""Find word runs a knowledge-base page shares with its sources.

Usage: uv run tooling/kb-overlap.py [--min N] <page> <source>...

Both sides are normalised (casefolded, markdown punctuation stripped, whitespace
collapsed). Prints every maximal shared run of N or more words (default 8) with
the source file name, then the share of the page's 5-word shingles that occur in
the sources. Exit code 1 if any run was found, else 0. Holds no content of its own.
"""
import argparse
import re
import sys
from pathlib import Path

SHINGLE = 5


def words(text: str) -> list[str]:
    text = text.casefold()
    text = re.sub(r"[^\w\s]|_", " ", text)
    return text.split()


def runs(page: list[str], src: list[str], min_len: int) -> list[tuple[int, int]]:
    """Maximal common substrings of >= min_len words, as (page_start, length)."""
    prev: dict[int, int] = {}
    found: dict[tuple[int, int], int] = {}
    index: dict[str, list[int]] = {}
    for j, w in enumerate(src):
        index.setdefault(w, []).append(j)
    for i, w in enumerate(page):
        cur: dict[int, int] = {}
        for j in index.get(w, ()):
            cur[j] = prev.get(j - 1, 0) + 1
        # a run ends at i-1 where it does not continue at i
        for j, length in prev.items():
            if length >= min_len and cur.get(j + 1, 0) != length + 1:
                found[(i - length, length)] = j
        prev = cur
    for j, length in prev.items():
        if length >= min_len:
            found[(len(page) - length, length)] = j
    return sorted(found)


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--min", type=int, default=8, help="shortest run in words (default 8)")
    ap.add_argument("page")
    ap.add_argument("sources", nargs="+")
    args = ap.parse_args()

    page = words(Path(args.page).read_text(encoding="utf-8", errors="replace"))
    shingles = {tuple(page[i : i + SHINGLE]) for i in range(max(0, len(page) - SHINGLE + 1))}
    covered: set[tuple[str, ...]] = set()
    hits = 0
    for name in args.sources:
        src = words(Path(name).read_text(encoding="utf-8", errors="replace"))
        for i in range(max(0, len(src) - SHINGLE + 1)):
            sh = tuple(src[i : i + SHINGLE])
            if sh in shingles:
                covered.add(sh)
        for start, length in runs(page, src, args.min):
            hits += 1
            print(f"{Path(name).name}: {length} words: {' '.join(page[start:start + length])}")
    share = 100.0 * len(covered) / len(shingles) if shingles else 0.0
    print(f"shared {SHINGLE}-word shingles: {len(covered)}/{len(shingles)} ({share:.1f}%)")
    print(f"runs of {args.min}+ words: {hits}")
    return 1 if hits else 0


if __name__ == "__main__":
    sys.exit(main())
