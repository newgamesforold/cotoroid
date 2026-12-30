# SPDX-License-Identifier: GPL-3.0-or-later
# /// script
# requires-python = ">=3.11"
# dependencies = ["numpy>=2"]
# ///
"""Makes the bones of a head move for voices of an installed game: `movement.py` on one head.

    uv run tooling/lip-tracks/make_movement.py --game <install> --cmudict <cmudict.dict> \\
        --model <model.npz> --head <head.glb> --voices <start of the names> --work <folder outside the repository>

Writes ``movement.tsv`` to the work folder. A row is a bone of a voice: voice, which of the four
ideas is left out (0: none), bone, translation or rotation, and a value for every 1/60 s joined by ``|``.
Prints what the mouth of the head does, measured on its skin.
"""

from __future__ import annotations

import argparse
import itertools
from pathlib import Path

import numpy as np

import acoustic
from acoustic import Model
from gamevoice import Game, work_folder
from lexicon import Lexicon
from mouth import Head, Pose, Target
from movement import GLIDES, SAID, STEP, VOWELS, Ideas, Movement, Sound, move, strength
from timing import closure, loudness

VARIANTS = (Ideas(), Ideas(parts=False), Ideas(priority=False), Ideas(strength=False), Ideas(overlap=False))


class Fit:
    """How the bones of a head open its teeth and lips. Both follow the jaw and the lips
    evenly, so a few measures of the skin give it for every pose."""

    def __init__(self, head: Head) -> None:
        self.head = head
        flat, rows, seen, gaps = Target("", 0, 0), [], [], []
        for jaw, upper, lower in itertools.product((-4, 0, 4, 8, 12), (0, 3), (-6, 0, 6)):
            pose = head.build(jaw, flat, upper, lower)
            gaps.append((jaw, head.teeth_gap(pose)))
            opening = head.look(pose).opening
            if 1 < opening < 24:
                rows.append((1, jaw, upper, lower))
                seen.append(opening)
        self.lips = np.linalg.lstsq(np.array(rows, float), np.array(seen), rcond=None)[0]
        self.teeth = np.polyfit(*np.array(gaps).T, 1)

    def pose(self, parts: np.ndarray, opening: float, tuck: float) -> Pose:
        teeth, _, wide, out, up, forward = parts
        jaw = float((teeth - self.teeth[1]) / self.teeth[0])
        upper = 0.3 * max(opening, 0) * (1 - tuck) + 2.2 * tuck
        still, by_jaw, by_upper, by_lower = self.lips
        lower = (opening - still - by_jaw * jaw - by_upper * upper) / by_lower
        # An open jaw takes the lower lip back; rounded lips stay forward together.
        ahead = 0.55 * max(jaw, 0) * np.clip(out / 5, 0, 1) - 2.0 * tuck
        target = Target("", teeth, max(opening, 0), wide, out, 0, (up, forward))
        return self.head.build(jaw, target, upper, float(lower), float(ahead))

    def poses(self, movement: Movement) -> list[Pose]:
        return [self.pose(*one) for one in zip(movement.parts, movement.opening(), movement.tuck)]


def heard(lexicon: Lexicon, text: list[str], aligned: list[tuple[str, float, float, int]], samples: np.ndarray) -> list[Sound]:
    """The sounds of a line with the strength of its vowels and the closures that can be heard."""
    weak: list[bool] = []
    for word, group in itertools.groupby(aligned, key=lambda one: one[3]):
        said = tuple(one[0] for one in group)
        weak += lexicon.weak(text[word], said) if word >= 0 else [False] * len(said)
    level = loudness(samples, len(samples) // 160)
    is_vowel = [name in GLIDES or SAID.get(name) in VOWELS or name == "ER" for name, *_ in aligned]
    loud = [
        float(np.percentile(level[int(start * 100) : max(int(end * 100), int(start * 100) + 1)], 80)) if vowel else 0.0
        for (_, start, end, _), vowel in zip(aligned, is_vowel)
    ]
    usual = float(np.median([own for own, vowel in zip(loud, is_vowel) if vowel] or [0]))
    found = []
    for index, (name, start, end, _) in enumerate(aligned):
        shut = closure(samples, start, end) if name in ("P", "B") else None
        own = strength(loud[index], usual, end - start, weak[index]) if is_vowel[index] else 1.0
        found.append(Sound(name, start, end, own, shut))
    return found


def main() -> None:
    ask = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    for name in ("--game", "--cmudict", "--model", "--head"):
        ask.add_argument(name, type=Path, required=True)
    ask.add_argument("--voices", required=True, help="the names of the voices start with this")
    ask.add_argument("--at-least", type=float, default=4.0, help="leave out voices shorter than this, in seconds")
    ask.add_argument("--work", type=work_folder, required=True)
    own = ask.parse_args()
    game, lexicon, model, head = Game(own.game), Lexicon(own.cmudict), Model.load(own.model), Head(own.head)
    lines = []
    for name in sorted(name for name in game.subtitles if name.startswith(own.voices.lower())):
        text = lexicon.words(game.subtitles[name][0])
        words, samples = [lexicon.look_up(word, is_name)[0] for word, is_name in text], game.samples(name)
        if not words or samples is None or name not in game.lips or game.lips[name][0] < own.at_least:
            continue
        frames = acoustic.features(samples)
        if sum(3 * len(said[0]) for said in words) < len(frames):
            lines.append((name, [word for word, _ in text], words, frames, samples, game.lips[name][0]))
    aligned, _ = acoustic.align_choosing(model, [line[3] for line in lines], [line[2] for line in lines])

    fit, rows, shut, tucked, opened, strengths = Fit(head), [], [], [], [], []
    for (name, text, _, _, samples, length), now in zip(lines, aligned):
        sounds = heard(lexicon, text, now.sounds_of_words(model), samples)
        for variant, ideas in enumerate(VARIANTS):
            movement = move(sounds, length, ideas)
            poses = fit.poses(movement)
            for bone, path in poses[0]:
                values = "|".join(",".join(f"{part:.5f}" for part in pose[bone, path]) for pose in poses)
                rows.append(f"{name}\t{variant}\t{bone}\t{path}\t{values}\n")
            if variant:
                continue
            strengths += [one.strength for one in sounds if SAID.get(one.name) in VOWELS]
            for one in sounds[1:-1]:
                kind, middle = SAID.get(one.name), sum(one.shut or (one.start, one.end)) / 2
                at = min(int(round(middle / STEP)), len(poses) - 1)
                if kind == "press" and len(shut) < 60:
                    shut.append(head.look(poses[at]).opening)
                elif kind == "tuck" and len(tucked) < 40:
                    tucked.append(head.look(poses[at]).opening)
                elif one.name in ("AA", "AY", "AW") and len(opened) < 40:
                    opened.append(head.look(poses[at]).opening)
    (own.work / "movement.tsv").write_text("".join(rows), encoding="utf-8", newline="\n")
    print(f"{len(lines)} voices")
    print(f"  lips by jaw, upper, lower: {np.round(fit.lips, 2).tolist()}; teeth by jaw: {np.round(fit.teeth, 2).tolist()}")
    print(f"  m p b: {np.mean(np.array(shut) < 0.5):.0%} shut, of {len(shut)}; at most {max(shut, default=0):.1f} mm open")
    print(f"  f v: {np.median(tucked or [0]):.1f} mm open; ah at 10, 50 and 90 %: " + ", ".join(f"{one:.1f}" for one in np.percentile(opened or [0], (10, 50, 90))) + " mm")
    print("  strength of vowels, at 10, 50 and 90 %: " + ", ".join(f"{own:.2f}" for own in np.percentile(strengths or [0], (10, 50, 90))))


if __name__ == "__main__":
    main()
