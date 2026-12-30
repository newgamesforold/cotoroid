# SPDX-License-Identifier: GPL-3.0-or-later
# /// script
# requires-python = ">=3.11"
# dependencies = ["numpy>=2"]
# ///
"""Moves the jaw, the lips and the tongue by the games' own LIP files, and measures how much that is worth.

    uv run tooling/lip-tracks/from_lip.py --game <install> --cmudict <cmudict.dict> --model <model.npz> --head <head.glb> \\
        [--voices <start of the names> --work <folder outside the repository>]

Compares the files and our sounds, each with the mouth poses of the head and with `movement.py`, on lines drawn by
chance. With ``--work`` it writes ``movement-lip.tsv`` for those voices, as `make_movement.py` does: way 0 has the file
only, the others also the loudness and the pauses of the voice. This is game content and never committed.
"""

from __future__ import annotations

import argparse
import random
from pathlib import Path

import numpy as np

import acoustic
from acoustic import Model
from gamevoice import Game, work_folder
from lexicon import Lexicon
from make_movement import Fit, heard
from make_tracks import calm
from measure import read
from mouth import Head
from movement import SAID, STEP, VOWELS, Sound, move, strength
from timing import WORST_FIT, closure, loudness

# What each shape of a file stands for (ADR-0071).
STANDS_FOR = ("sil", "IY", "AH", "AA", "OW", "W", "S", "SH", "F", "TH", "T", "M", "N", "R", "K", "ER")
OPEN = {"IY", "AH", "AA", "OW", "ER"}
EARLY = 0.125  # a key comes so long before the middle of its sound, in both games
OURS_EARLY = 0.15  # and one of `track.py`
SHORT = 0.05  # a consonant reaches at most so far from its key
LEAD = 0.05  # how early our own mouth moves
SHUT = 1.0  # mm


def silences(level: np.ndarray) -> list[tuple[float, float]]:
    """Pauses of at least 0.25 s, 30 dB under the loud parts, as `lip_style::pauses`."""
    quiet = np.concatenate([[False], level < np.percentile(level, 95) - 30, [False]])
    edges = np.flatnonzero(quiet[1:] != quiet[:-1]).reshape(-1, 2) / 100
    return [(float(start), float(end)) for start, end in edges if end - start >= 0.25]


def sounds_of(keys: list[tuple[float, int]], length: float, level: np.ndarray | None = None) -> list[Sound]:
    """The keys of a file as sounds. With the loudness of the voice, vowels have its strength and pauses are kept."""
    times = [time + EARLY for time, _ in keys]
    ends = [(one + two) / 2 for one, two in zip(times, times[1:])] + [length]
    found = []
    for (_, shape), at, start, end in zip(keys, times, [0.0, *ends], ends):
        name = STANDS_FOR[shape]
        if name not in OPEN and name != "sil":
            start, end = max(start, at - SHORT), min(end, at + SHORT)
        if end > start:
            found.append(Sound(name, start, end, 1.0, None))
    if level is None:
        return found
    rests = silences(level)
    found = [one for one in found if one.name != "sil" and not any(a < (one.start + one.end) / 2 < b for a, b in rests)]
    loud = [float(np.percentile(level[int(one.start * 100) : int(one.end * 100) + 1], 80)) if int(one.start * 100) < len(level) else 0.0 for one in found]
    usual = float(np.median([own for own, one in zip(loud, found) if one.name in OPEN] or [0]))
    found = [Sound(one.name, one.start, one.end, strength(own, usual, 0.09, False) if one.name in OPEN else 1.0, None) for one, own in zip(found, loud)]
    return sorted(found + [Sound("sil", *rest, 1.0, None) for rest in rests], key=lambda one: one.start)


def main() -> None:
    ask = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    for name in ("--game", "--cmudict", "--model", "--head"):
        ask.add_argument(name, type=Path, required=True)
    ask.add_argument("--lines", type=int, default=150)
    ask.add_argument("--voices")
    ask.add_argument("--work", type=work_folder)
    own = ask.parse_args()
    game, lexicon, model, head = Game(own.game), Lexicon(own.cmudict), Model.load(own.model), Head(own.head)

    if own.work and own.voices:
        fit, rows = Fit(head), []
        for name in sorted(name for name in game.lips if name.startswith(own.voices.lower())):
            (length, keys), samples = game.lips[name], game.samples(name)
            if samples is None or length < 4 or not keys:
                continue
            level = loudness(samples, len(samples) // 160)
            for way in range(5):
                poses = fit.poses(move(sounds_of(keys, length, level if way else None), length))
                for bone, path in poses[0]:
                    values = "|".join(",".join(f"{part:.5f}" for part in pose[bone, path]) for pose in poses)
                    rows.append(f"{name}\t{way}\t{bone}\t{path}\t{values}\n")
        (own.work / "movement-lip.tsv").write_text("".join(rows), encoding="utf-8", newline="\n")
        print(f"{len(rows)} rows")
        return

    names = sorted(name for name, texts in game.subtitles.items() if len(texts) < 3 and name in game.lips and len(game.lips[name][1]) > 3)
    random.Random(41).shuffle(names)
    lines = read(game, lexicon, names, own.lines)
    aligned, scores = acoustic.align_choosing(model, [line[1] for line in lines], [line[2] for line in lines])
    now_poses = np.array([max(head.look(head.now(shape)).opening, 0) for shape in range(16)])
    keyed_poses = np.array([max(head.look(head.keyed(shape)).opening, 0) for shape in range(16)])

    ways = (
        "original file, poses as now",
        "original file, poses at the keys",
        "original file, new movement",
        "original file and loudness, new movement",
        "our track, poses at the keys",
        "our sounds, new movement",
    )
    found = {way: {"pb heard": [], "m": [], "f v": [], "pause": [], "loud": [], "off": []} for way in ways}
    count = 0
    for (name, *_), now, score in zip(lines, aligned, scores):
        if acoustic.fit(now, score) <= WORST_FIT:
            continue
        count += 1
        length, keys = game.lips[name]
        samples = game.samples(name)
        text = [word for word, _ in lexicon.words(game.subtitles[name][0])]
        level = loudness(samples, len(samples) // 160)
        said = now.sounds_of_words(model)
        seconds = len(samples) / acoustic.RATE
        times = np.arange(int(seconds / STEP)) * STEP

        def poses(track: list[tuple[float, int]], by_shape: np.ndarray, early: float = EARLY) -> np.ndarray:
            # As far ahead of the sounds as our own mouth is, so that only the shapes differ.
            return np.interp(times + LEAD - early, [time for time, _ in track], by_shape[[shape for _, shape in track]])

        def moved(sounds: list[Sound], lead: float) -> np.ndarray:
            curve = move(sounds, seconds).opening()
            return np.maximum(np.interp(times + lead, np.arange(len(curve)) * STEP, curve), 0)

        curves = (
            poses(keys, now_poses),
            poses(keys, keyed_poses),
            moved(sounds_of(keys, seconds), LEAD),
            moved(sounds_of(keys, seconds, level), LEAD),
            poses(calm(lexicon, text, said, length), keyed_poses, OURS_EARLY),
            moved(heard(lexicon, text, said, samples), LEAD),
        )
        rests = silences(level)
        for way, curve in zip(ways, curves):
            own_found = found[way]

            def least(middle: float) -> float:
                near = curve[max(int((middle - LEAD - 0.05) / STEP), 0) : int((middle - LEAD + 0.05) / STEP) + 1]
                return float(near.min()) if len(near) else 99.0

            for sound, start, end, _ in said:
                if sound in ("P", "B"):
                    shut = closure(samples, start, end)
                    if shut:
                        own_found["pb heard"].append(least(sum(shut) / 2) < SHUT)
                elif sound == "M":
                    own_found["m"].append(least((start + end) / 2) < SHUT)
                elif sound in ("F", "V"):
                    own_found["f v"].append(least((start + end) / 2) < 2.5)
            for start, end in rests:
                inside = curve[int((start + 0.14) / STEP) : int((end - 0.14) / STEP) + 1]
                own_found["pause"].extend(inside < SHUT)
            size = min(len(curve), int(len(level) / 100 / STEP))
            loud = np.interp(times[:size], np.arange(len(level)) / 100, level)
            if size > 10 and curve[:size].std() > 1e-6:
                own_found["loud"].append(np.corrcoef(curve[:size], loud)[0, 1])
            own_found["off"].append(np.sqrt(np.mean((curve - curves[-1]) ** 2)))
    print(f"{own.game.name}: {count} lines")
    print(f"  {'':42} p b shut   m shut   f v near   shut in pauses   follows loudness   mm from ours")
    for way, own_found in found.items():
        mean = {what: float(np.mean(values or [np.nan])) for what, values in own_found.items()}
        print(
            f"  {way:42} {mean['pb heard']:7.0%} {mean['m']:8.0%} {mean['f v']:9.0%} {mean['pause']:14.0%} {mean['loud']:17.2f} {mean['off']:15.1f}"
        )


if __name__ == "__main__":
    main()
