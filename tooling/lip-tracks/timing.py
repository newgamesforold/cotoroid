# SPDX-License-Identifier: GPL-3.0-or-later
# /// script
# requires-python = ">=3.11"
# dependencies = ["numpy>=2"]
# ///
"""Measures how long before the voice the mouth moves, in a game's own tracks and in ours.

    uv run tooling/lip-tracks/timing.py --game <install> --cmudict <cmudict.dict> \\
        --model <model.npz> --head <head.glb of that game> [--lines 110]

- **Lip closures.** For p and b the lips must be shut, and it can be heard: the voice falls
  silent above 1.2 kHz when they touch and bursts when they part. The aligner only says
  where to look; the times come from the sound.
- **Loudness.** How far the mouth has to be moved for its opening to follow the loudness best.

The head gives how far each shape opens the mouth (`mouth.py`). Counts and times only; no
text of the game is printed.
"""

from __future__ import annotations

import argparse
import random
from pathlib import Path

import numpy as np

import acoustic
from acoustic import RATE, Model
from gamevoice import Game
from lexicon import Lexicon
from make_tracks import calm
from measure import read
from mouth import Head

HOP, WINDOW = 40, 160
SHIFTS = np.arange(-0.30, 0.1001, 0.005)
WORST_FIT = -3.2


def closure(samples: np.ndarray, start: float, end: float) -> tuple[float, float] | None:
    """When the lips touch and part around a p or b said about from ``start`` to ``end``."""
    first = max(int((start - 0.25) * RATE), 0)
    own = samples[first : int((end + 0.15) * RATE)]
    at = np.arange(0, len(own) - WINDOW, HOP)
    if len(at) < 40:
        return None
    power = np.abs(np.fft.rfft(own[at[:, None] + np.arange(WINDOW)] * np.hanning(WINDOW), 256)) ** 2
    loud = 10 * np.log10(power[:, np.fft.rfftfreq(256, 1 / RATE) > 1200].sum(1) + 1e3)
    times, side = (first + at + WINDOW / 2) / RATE, 8
    total = np.cumsum(np.r_[0, loud])
    middle, rise = np.arange(side, len(loud) - side), np.zeros(len(loud))
    rise[middle] = (total[middle + side] - 2 * total[middle] + total[middle - side]) / side
    near = np.flatnonzero((times > start - 0.03) & (times < end + 0.05))
    if not len(near):
        return None
    part = near[rise[near].argmax()]
    before = np.flatnonzero((times > times[part] - 0.16) & (times < times[part] - 0.025))
    if not len(before):
        return None
    touch = before[rise[before].argmin()]
    return (times[touch], times[part]) if rise[part] > 8 and rise[touch] < -6 else None


def opening(track: list[tuple[float, int]], by_shape: np.ndarray, times: np.ndarray) -> np.ndarray:
    """How far the mouth is open, blended between keys as the game does."""
    return np.interp(times, [time for time, _ in track], by_shape[[min(shape, 15) for _, shape in track]])


def loudness(samples: np.ndarray, count: int) -> np.ndarray:
    level = [np.sqrt((samples[at : at + 400] ** 2).mean()) for at in range(0, count * 160, 160)]
    return 20 * np.log10(np.array(level) + 30)


def between(values: list[float]) -> str:
    return f"{np.percentile(values, 2.5):.0f} to {np.percentile(values, 97.5):.0f}"


def main() -> None:
    ask = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    for name in ("--game", "--cmudict", "--model", "--head"):
        ask.add_argument(name, type=Path, required=True)
    ask.add_argument("--lines", type=int, default=110)
    ask.add_argument("--seed", type=int, default=23)
    own = ask.parse_args()
    game, lexicon, model, head = Game(own.game), Lexicon(own.cmudict), Model.load(own.model), Head(own.head)
    by_shape = np.array([head.bone_opening(head.keyed(shape)) for shape in range(16)])
    # A voice of three or more subtitles is mostly alien speech, which does not say its text.
    names = sorted(name for name, texts in game.subtitles.items() if len(texts) < 3 and name in game.lips and len(game.lips[name][1]) > 3)
    random.Random(own.seed).shuffle(names)
    lines = read(game, lexicon, names, own.lines)
    aligned, scores = acoustic.align_choosing(model, [line[1] for line in lines], [line[2] for line in lines])
    lines = [(*line, now) for line, now, score in zip(lines, aligned, scores) if acoustic.fit(now, score) > WORST_FIT]

    tracks: dict[str, list] = {"the game's": [], "ours, in between": []}
    found, voices = [], []
    for index, (name, frames, _, now) in enumerate(lines):
        samples, text = game.samples(name), [word for word, _ in lexicon.words(game.subtitles[name][0])]
        voices.append(loudness(samples, len(frames)))
        tracks["the game's"].append(game.lips[name][1])
        tracks["ours, in between"].append(calm(lexicon, text, now.sounds_of_words(model), game.lips[name][0]))
        said = now.sounds(model)
        for before, (sound, start, end), after in zip(said, said[1:], said[2:]):
            if sound in ("P", "B") and "sil" not in (before[0], after[0]):
                found.append((index, closure(samples, start, end)))
    closures = [(index, sum(own) / 2) for index, own in found if own]
    print(f"{len(lines)} lines, {len(found)} p and b between sounds, {len(closures)} heard to close")

    chance = np.random.default_rng(1)
    draws = chance.integers(0, len(lines), (400, len(lines)))
    for kind, own_tracks in tracks.items():
        shut, follows = np.zeros((len(lines), len(SHIFTS))), np.zeros((len(lines), len(SHIFTS)))
        for index, middle in closures:
            shut[index] += opening(own_tracks[index], by_shape, middle + SHIFTS)
        for index, voice in enumerate(voices):
            times = np.arange(len(voice)) / 100 + 0.0125
            for column, shift in enumerate(SHIFTS):
                mouth = opening(own_tracks[index], by_shape, times + shift)
                follows[index, column] = np.corrcoef(mouth, voice)[0, 1] if mouth.std() > 1e-6 else 0
        lead = lambda rows: -1000 * SHIFTS[shut[rows].sum(0).argmin()]  # noqa: E731
        loud = lambda rows: -1000 * SHIFTS[follows[rows].mean(0).argmax()]  # noqa: E731
        every = np.arange(len(lines))
        print(
            f"  {kind:17} shut {lead(every):.0f} ms before the lips really are ({between([lead(rows) for rows in draws])}); "
            f"opening leads the loudness by {loud(every):.0f} ms ({between([loud(rows) for rows in draws])}), r {follows.mean(0).max():.2f}"
        )


if __name__ == "__main__":
    main()
