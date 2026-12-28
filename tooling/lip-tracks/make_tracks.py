# SPDX-License-Identifier: GPL-3.0-or-later
# /// script
# requires-python = ">=3.11"
# dependencies = ["numpy>=2"]
# ///
"""Makes lip tracks for voices of an installed game from the voices and their subtitles.

    uv run tooling/lip-tracks/make_tracks.py --game <install> --cmudict <cmudict.dict> \\
        --model <model.npz> --voices <start of the names> --work <folder outside the repository>

Writes ``tracks.tsv`` to the work folder, a line per voice: its name, its length in
seconds, and ``time,shape`` keys joined by ``|``.
"""

from __future__ import annotations

import argparse
import itertools
from pathlib import Path

import acoustic
from acoustic import Model
from gamevoice import Game, work_folder
from lexicon import Lexicon
from track import make_calm_track, make_track


def calm(lexicon: Lexicon, text: list[str], sounds: list[tuple[str, float, float, int]], length: float) -> list[tuple[float, int]]:
    weak = []
    for word, group in itertools.groupby(sounds, key=lambda one: one[3]):
        said = tuple(one[0] for one in group)
        weak += lexicon.weak(text[word], said) if word >= 0 else [False] * len(said)
    return make_calm_track([one[:3] for one in sounds], weak, length)


def main() -> None:
    ask = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ask.add_argument("--game", type=Path, required=True)
    ask.add_argument("--cmudict", type=Path, required=True)
    ask.add_argument("--model", type=Path, required=True)
    ask.add_argument("--voices", required=True, help="the names of the voices start with this")
    ask.add_argument("--calm", action="store_true", help="without the slightest sounds: `make_calm_track`")
    ask.add_argument("--work", type=work_folder, required=True)
    own = ask.parse_args()
    game, lexicon, model = Game(own.game), Lexicon(own.cmudict), Model.load(own.model)
    names, texts, frames, ways, lengths = [], [], [], [], []
    for name in sorted(name for name in game.subtitles if name.startswith(own.voices.lower())):
        text = lexicon.words(game.subtitles[name][0])
        words = [lexicon.look_up(word, is_name)[0] for word, is_name in text]
        samples = game.samples(name)
        if not words or samples is None:
            continue
        heard = acoustic.features(samples)
        if sum(3 * len(said[0]) for said in words) >= len(heard):
            continue
        names.append(name)
        texts.append([word for word, _ in text])
        frames.append(heard)
        ways.append(words)
        lengths.append(game.lips[name][0] if name in game.lips else len(samples) / acoustic.RATE)
    aligned, scores = acoustic.align_choosing(model, frames, ways)
    rows = []
    for name, text, now, length in zip(names, texts, aligned, lengths):
        track = calm(lexicon, text, now.sounds_of_words(model), length) if own.calm else make_track(now.sounds(model), length)
        keys = "|".join(f"{time:.3f},{shape}" for time, shape in track)
        rows.append(f"{name}\t{length:.3f}\t{keys}\n")
    (own.work / "tracks.tsv").write_text("".join(rows), encoding="utf-8", newline="\n")
    fits = sorted(acoustic.fit(now, own_scores) for now, own_scores in zip(aligned, scores))
    print(f"{len(rows)} tracks; fit from {fits[0]:.1f} to {fits[-1]:.1f}" if rows else "no voice with that name and a subtitle")


if __name__ == "__main__":
    main()
