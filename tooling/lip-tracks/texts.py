# SPDX-License-Identifier: GPL-3.0-or-later
# /// script
# requires-python = ">=3.11"
# dependencies = ["numpy>=2"]
# ///
"""Voices and their subtitles for `lipdemo check`.

    uv run tooling/lip-tracks/texts.py --game <install> --voices <start of the names> --work <folder outside the repository>

Writes ``texts.tsv``: a voice, ``1`` or ``many`` texts or ``own`` for the named ones, and a text.
A voice with many texts is mostly alien speech. This is game content and never committed.
"""

from __future__ import annotations

import argparse
import random
from pathlib import Path

from gamevoice import Game, work_folder


def main() -> None:
    ask = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ask.add_argument("--game", type=Path, required=True)
    ask.add_argument("--voices", required=True)
    ask.add_argument("--work", type=work_folder, required=True)
    own = ask.parse_args()
    game, rows = Game(own.game), []
    names = sorted(game.subtitles)
    random.Random(5).shuffle(names)
    for kind, wanted, fits in (("1", 400, lambda count: count < 3), ("many", 150, lambda count: count >= 3)):
        chosen = [name for name in names if fits(len(game.subtitles[name])) and any(len(text.split()) > 3 for text in game.subtitles[name])]
        rows += [(name, kind, max(game.subtitles[name], key=len)) for name in chosen[:wanted]]
    rows += [(name, "own", game.subtitles[name][0]) for name in names if name.startswith(own.voices)][:12]
    lines = ("\t".join((name, kind, " ".join(text.split()))) + "\n" for name, kind, text in rows)
    (own.work / "texts.tsv").write_text("".join(lines), encoding="utf-8", newline="\n")
    print(f"{len(rows)} voices")


if __name__ == "__main__":
    main()
