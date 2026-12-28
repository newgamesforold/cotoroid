# SPDX-License-Identifier: GPL-3.0-or-later
# /// script
# requires-python = ">=3.11"
# dependencies = ["numpy>=2"]
# ///
"""Learns what the sounds of English are like from the voices of installed games.

    uv run tooling/lip-tracks/train.py --game <install> [--game <install>] \\
        --cmudict <cmudict.dict> --work <folder outside the repository>

Nothing but voices and subtitles is used, and no timing: training starts from an
even spread of the sounds over the loud part of each line. 5,000 lines take about
half an hour on ten cores. Writes ``model.npz`` to the work folder.
"""

from __future__ import annotations

import argparse
import os
import random
import time
from multiprocessing import Pool
from pathlib import Path

os.environ.setdefault("OPENBLAS_NUM_THREADS", "1")

import numpy as np

import acoustic
from acoustic import SILENCE, Aligned, Model
from gamevoice import Game, work_folder
from lexicon import Lexicon

FLOOR = 20.0  # how many frames of the average voice every variance is mixed with


def lines_of(game: Game, lexicon: Lexicon, names: list[str], wanted: int) -> list[tuple[np.ndarray, list]]:
    """Features and pronunciations of up to ``wanted`` of the named voices."""
    found = []
    for name in names:
        if len(found) == wanted:
            break
        words = lexicon.words(game.subtitles[name][0])
        if not 3 <= len(words) <= 45:
            continue
        samples = game.samples(name)
        if samples is None or not 1 < len(samples) / acoustic.RATE < 20 or np.sqrt((samples**2).mean()) < 100:
            continue
        ways = [lexicon.look_up(word, is_name)[0] for word, is_name in words]
        frames = acoustic.features(samples)
        rate = len(words) * acoustic.RATE / len(samples)
        if 0.8 < rate < 6 and sum(3 * len(said[0]) for said in ways) * 1.1 < len(frames):
            found.append((frames, ways))
    return found


def usable(game: Game, seed: int) -> list[str]:
    """Voices with one or two texts, in a random order that is the same every time."""
    names = sorted(name for name, texts in game.subtitles.items() if len(texts) < 3)
    random.Random(seed).shuffle(names)
    return names


def prepare(job: tuple[Path, Path, int, int, int, int, Path]) -> int:
    root, cmudict, part, parts, wanted, seed, target = job
    game = Game(root)
    lines = lines_of(game, Lexicon(cmudict), usable(game, seed)[part::parts], wanted)
    np.save(target, np.array([*lines, None], dtype=object)[:-1], allow_pickle=True)
    return len(lines)


def even_start(sounds: Model, frames: np.ndarray, ways: list) -> np.ndarray:
    loud = frames[:, 0]
    heard = np.flatnonzero(loud > np.percentile(loud, 95) - 2.2)
    states = np.array([state for said in ways for state in sounds.states_of(said[0])])
    state = np.zeros(len(frames), int)
    span = heard[-1] + 1 - heard[0]
    state[heard[0] : heard[-1] + 1] = states[np.arange(span) * len(states) // span]
    return state


def gather(job: tuple[Path, Model, bool]) -> tuple[np.ndarray, np.ndarray, float]:
    """One part's sums: frames per mixture, sums of the numbers and their squares, score."""
    path, model, is_first = job
    lines = np.load(path, allow_pickle=True)  # written by `prepare` a moment ago
    frames, ways = [line[0] for line in lines], [line[1] for line in lines]
    count = np.zeros(model.states * model.mixtures)
    sums = np.zeros((len(count), 78))
    score = 0.0
    aligned: list[Aligned | None] = [None] * len(lines)
    if not is_first:
        # The first pronunciation of each word until the sounds are roughly known.
        known = ways if model.mixtures > 1 else [[said[:1] for said in words] for words in ways]
        aligned = list(acoustic.align_choosing(model, frames, known)[0])
    for own, said, now in zip(frames, ways, aligned):
        if now is None:
            mixture = even_start(model, own, said)
        else:
            per_mixture = model.scores(own)[np.arange(len(own)), now.state]
            mixture = now.state * model.mixtures + per_mixture.argmax(1)
            score += float(per_mixture.max(1).sum())
        both = np.hstack([own, own * own]).astype(float)
        order = np.argsort(mixture, kind="stable")
        starts = np.flatnonzero(np.diff(mixture[order], prepend=-1))
        sums[mixture[order][starts]] += np.add.reduceat(both[order], starts, axis=0)
        count += np.bincount(mixture, minlength=len(count))
    return count, sums, score


def refit(model: Model, parts: list[tuple[np.ndarray, np.ndarray, float]]) -> tuple[Model, float]:
    count = sum(part[0] for part in parts) + 1e-3
    sums = sum(part[1] for part in parts)
    average = sums[:, :39].sum(0) / count.sum()
    spread = sums[:, 39:].sum(0) / count.sum() - average**2
    mean = sums[:, :39] / count[:, None]
    variance = (sums[:, 39:] - count[:, None] * mean**2 + FLOOR * spread) / (count[:, None] + FLOOR)
    per_state = np.repeat(count.reshape(-1, model.mixtures).sum(1), model.mixtures)
    weight = np.maximum(count / per_state, 1e-5)
    score = sum(part[2] for part in parts) / count.sum()
    return Model(model.sounds, model.mixtures, mean, np.maximum(variance, 0.05 * spread), weight), score


def split(model: Model) -> Model:
    step = 0.25 * np.sqrt(model.variance)
    mean = np.stack([model.mean - step, model.mean + step], 1).reshape(-1, 39)
    return Model(model.sounds, 2 * model.mixtures, mean, np.repeat(model.variance, 2, 0), np.repeat(model.weight / 2, 2))


def main() -> None:
    ask = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ask.add_argument("--game", type=Path, action="append", required=True)
    ask.add_argument("--cmudict", type=Path, required=True)
    ask.add_argument("--work", type=work_folder, required=True)
    ask.add_argument("--lines", type=int, default=2500, help="lines of each game")
    ask.add_argument("--workers", type=int, default=4)
    ask.add_argument("--passes", type=int, nargs="+", default=[8, 4, 4, 5, 5], help="passes with 1, 2, 4... mixtures")
    ask.add_argument("--seed", type=int, default=77)
    own = ask.parse_args()
    began = time.monotonic()
    each = max(own.workers // len(own.game), 1)
    parts = [
        (root, own.cmudict, part, each, own.lines // each, own.seed, own.work / f"lines-{index}-{part}.npy")
        for index, root in enumerate(own.game)
        for part in range(each)
    ]
    sounds = [SILENCE, *Lexicon(own.cmudict).sounds]
    states = 3 * len(sounds)
    model = Model(sounds, 1, np.zeros((states, 39)), np.ones((states, 39)), np.ones(states))
    with Pool(own.workers) as pool:
        print("lines:", sum(pool.map(prepare, parts, 1)), flush=True)
        files = [part[-1] for part in parts]
        model, _ = refit(model, pool.map(gather, [(file, model, True) for file in files], 1))
        for size, passes in enumerate(own.passes):
            if size:
                model = split(model)
            for _ in range(passes):
                model, score = refit(model, pool.map(gather, [(file, model, False) for file in files], 1))
                print(f"mixtures {model.mixtures} score {score:.3f} {time.monotonic() - began:.0f} s", flush=True)
                model.save(own.work / "model.npz")
    for file in files:
        file.unlink()


if __name__ == "__main__":
    main()
