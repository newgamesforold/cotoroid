# SPDX-License-Identifier: GPL-3.0-or-later
# /// script
# requires-python = ">=3.11"
# dependencies = ["numpy>=2"]
# ///
"""Measures an installed game's own lip tracks against its voices.

    uv run tooling/lip-tracks/measure.py --game <install> --cmudict <cmudict.dict> \\
        --model <model.npz> [--lines 300]

Prints, over a random sample of voiced lines:

- what each of the 16 shapes is used for, and how long its key comes before the sound;
- which shapes are up in the silences;
- how much better a voice fits its own subtitle than another line's: near 0 when
  the voice does not say the subtitle, as with alien speech.

Counts and shares only; no text of the game is printed.
"""

from __future__ import annotations

import argparse
import random
import sys
from collections import Counter, defaultdict
from pathlib import Path

import numpy as np

import acoustic
from acoustic import FRAME, SILENCE, Model
from gamevoice import Game
from lexicon import Lexicon
from track import LEAD, SHAPE


def read(game: Game, lexicon: Lexicon, names: list[str], wanted: int) -> list[tuple[str, np.ndarray, list]]:
    found = []
    for name in names:
        words = lexicon.words(game.subtitles[name][0])
        samples = game.samples(name) if 4 <= len(words) <= 40 else None
        if samples is None:
            continue
        frames = acoustic.features(samples)
        ways = [lexicon.look_up(word, is_name)[0] for word, is_name in words]
        if sum(3 * len(said[0]) for said in ways) * 1.2 < len(frames):
            found.append((name, frames, ways))
        if len(found) == wanted:
            break
    return found


def margins(model: Model, lines: list[tuple[str, np.ndarray, list]], others: list[list], chance: random.Random) -> list[float]:
    """The fit of the own words less the fit of a like number of another line's words."""
    pairs = []
    for _, frames, ways in lines:
        like = [other for other in chance.sample(others, min(40, len(others))) if other is not ways]
        other = min(like, key=lambda one: abs(len(one) - len(ways)))
        if sum(3 * len(said[0]) for said in other) * 1.1 < len(frames):
            pairs.append((frames, ways, other))
    fits = []
    for which in (1, 2):
        aligned, scores = acoustic.align_choosing(model, [pair[0] for pair in pairs], [pair[which] for pair in pairs])
        fits.append([acoustic.fit(now, own) for now, own in zip(aligned, scores)])
    return [own - other for own, other in zip(*fits)]


def show_margins(what: str, values: list[float]) -> None:
    if values:
        low, middle, high = np.percentile(values, [10, 50, 90])
        under = sum(value < 1.5 for value in values)
        print(f"  {what}: 10/50/90 % {low:.2f} {middle:.2f} {high:.2f}; under 1.5: {under} of {len(values)}")


def main() -> None:
    sys.stdout.reconfigure(encoding="utf-8")
    ask = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ask.add_argument("--game", type=Path, required=True)
    ask.add_argument("--cmudict", type=Path, required=True)
    ask.add_argument("--model", type=Path, required=True)
    ask.add_argument("--lines", type=int, default=300)
    ask.add_argument("--seed", type=int, default=11)
    own = ask.parse_args()
    game, lexicon, model, chance = Game(own.game), Lexicon(own.cmudict), Model.load(own.model), random.Random(own.seed)
    plain = sorted(name for name, texts in game.subtitles.items() if len(texts) < 3 and name in game.lips)
    reused = sorted(name for name, texts in game.subtitles.items() if len(texts) >= 3)
    chance.shuffle(plain)
    chance.shuffle(reused)
    lines = read(game, lexicon, plain, own.lines)
    print(f"voices {len(game.voices)}, with a subtitle {len(game.subtitles)}, with three or more {len(reused)}; measured {len(lines)}")

    print("how much better a voice fits its own words:")
    others = [ways for _, _, ways in lines]
    own_margin = margins(model, lines, others, chance)
    show_margins("voices with one or two subtitles", own_margin)
    show_margins("voices with three or more", margins(model, read(game, lexicon, reused, 100), others, chance) if reused else [])

    aligned, _ = acoustic.align_choosing(model, [frames for _, frames, _ in lines], others)
    used: dict[int, Counter[str]] = defaultdict(Counter)
    all_sounds: Counter[str] = Counter()
    leads, silent = [], Counter()
    for (name, _, _), now in zip(lines, aligned):
        sounds = now.sounds(model)
        keys = game.lips[name][1]
        times = np.array([time for time, _ in keys])
        for time, shape in keys[1:-1]:
            # What is said 120 ms after a key tells most about its shape.
            heard = next((sound for sound, start, end in sounds if start <= time + 0.12 < end), None)
            if heard and shape < 16:
                used[shape][heard] += 1
                all_sounds[heard] += 1
        for sound, start, end in sounds:
            near = [time - start for time, shape in keys if shape == SHAPE.get(sound) and abs(time - start) < 0.2]
            if near:
                leads.append(min(near, key=lambda apart: abs(apart + LEAD)))
        for sound, start, end in sounds[1:-1]:
            if sound == SILENCE and end - start >= 0.25:
                for time in np.arange(start + 0.05, end - 0.1, FRAME):
                    silent[keys[int(abs(times - time).argmin())][1]] += 1
    print("shape: the sounds said most under it, with how many times likelier than elsewhere")
    whole = sum(all_sounds.values())
    for shape in range(16):
        count = sum(used[shape].values())
        top = [
            f"{sound} {100 * times / count:.0f} % (x{times / count / (all_sounds[sound] / whole):.0f})"
            for sound, times in used[shape].most_common(5)
        ]
        print(f"  {shape:2} n {count:5}  " + ", ".join(top))
    print(f"a key comes {-1000 * np.median(leads):.0f} ms before its sound (median of {len(leads)})")
    total = sum(silent.values()) or 1
    print("in silences of 0.25 s or more:", ", ".join(f"shape {shape} {100 * n / total:.0f} %" for shape, n in silent.most_common(5)))


if __name__ == "__main__":
    main()
