# SPDX-License-Identifier: GPL-3.0-or-later
"""When each sound of a line is said.

Every sound is three states in a row and silence is one; what a state sounds
like is a mixture of Gaussians over 39 numbers taken every 10 ms (mel-frequency
cepstra and their first and second differences, levelled over the line). A line
is aligned by the best path through the states of its words (Viterbi), with an
optional silence before, between and after them.
"""

from __future__ import annotations

from dataclasses import dataclass
from pathlib import Path

import numpy as np

RATE = 16_000
FRAME = 0.01
SILENCE = "sil"
_WINDOW, _HOP, _BANDS, _KEPT = 400, 160, 26, 13


def _mel_filters() -> np.ndarray:
    low, high = (2595 * np.log10(1 + hertz / 700) for hertz in (60, 7600))
    edges = 700 * (10 ** (np.linspace(low, high, _BANDS + 2) / 2595) - 1)
    bins = np.floor(513 * edges / RATE).astype(int)
    filters = np.zeros((_BANDS, 257))
    for band in range(_BANDS):
        left, middle, right = bins[band : band + 3]
        middle = max(middle, left + 1)
        right = max(right, middle + 1)
        filters[band, left:middle] = np.linspace(0, 1, middle - left, endpoint=False)
        filters[band, middle:right] = np.linspace(1, 0, right - middle, endpoint=False)
    return filters


_FILTERS = _mel_filters()
_COSINES = np.cos(np.pi / _BANDS * (np.arange(_BANDS) + 0.5)[None] * np.arange(_KEPT)[:, None])


def features(samples: np.ndarray) -> np.ndarray:
    """39 numbers for every 10 ms of a line (16 kHz, 16-bit range)."""
    samples = samples.astype(float)
    lifted = np.append(samples[0], samples[1:] - 0.97 * samples[:-1])
    count = 1 + (len(lifted) - _WINDOW) // _HOP
    windows = np.lib.stride_tricks.sliding_window_view(lifted, _WINDOW)[::_HOP][:count] * np.hamming(_WINDOW)
    power = np.abs(np.fft.rfft(windows, 512)) ** 2
    cepstra = np.log(power @ _FILTERS.T + 1) @ _COSINES.T
    cepstra -= cepstra.mean(0)
    cepstra /= cepstra.std(0) + 1e-3
    first = np.gradient(cepstra, axis=0)
    return np.hstack([cepstra, 2 * first, 2 * np.gradient(first, axis=0)]).astype(np.float32)


@dataclass
class Model:
    """``mean``, ``variance``: (states * mixtures, 39). State ``3 * sound + third``."""

    sounds: list[str]
    mixtures: int
    mean: np.ndarray
    variance: np.ndarray
    weight: np.ndarray

    @property
    def states(self) -> int:
        return 3 * len(self.sounds)

    def save(self, path: Path) -> None:
        parts = {name: getattr(self, name).astype(np.float32) for name in ("mean", "variance", "weight")}
        np.savez(path, sounds=np.array(self.sounds), mixtures=self.mixtures, **parts)

    @classmethod
    def load(cls, path: Path) -> Model:
        with np.load(path, allow_pickle=False) as file:
            parts = [file[name].astype(float) for name in ("mean", "variance", "weight")]
            return cls([str(sound) for sound in file["sounds"]], int(file["mixtures"]), *parts)

    def scores(self, frames: np.ndarray) -> np.ndarray:
        """The log likelihood of every frame under every mixture: (frames, states, mixtures)."""
        precision = 1 / self.variance
        constant = np.log(self.weight) - 0.5 * (
            np.log(self.variance).sum(1) + (self.mean**2 * precision).sum(1)
        )
        scores = constant + frames @ (self.mean * precision).T - 0.5 * (frames * frames) @ precision.T
        return scores.astype(np.float32).reshape(len(frames), self.states, self.mixtures)

    def states_of(self, said: tuple[str, ...]) -> list[int]:
        return [3 * self.sounds.index(sound) + third for sound in said for third in range(3)]


def best_paths(
    lattices: list[tuple[np.ndarray, np.ndarray, bool]], batch: int = 64
) -> list[tuple[np.ndarray, float]]:
    """For each (scores[frames, steps], step may be skipped, last step may be skipped): the
    step of every frame and the score of the whole. Lines of like length run together."""
    results: list[tuple[np.ndarray, float]] = [None] * len(lattices)  # type: ignore[list-item]
    order = sorted(range(len(lattices)), key=lambda index: len(lattices[index][0]))
    for start in range(0, len(order), batch):
        group = order[start : start + batch]
        frames = max(len(lattices[index][0]) for index in group)
        steps = max(lattices[index][0].shape[1] for index in group)
        score = np.full((frames, len(group), steps), -1e7, np.float32)
        skip = np.zeros((len(group), steps), bool)
        for row, index in enumerate(group):
            own, own_skip, _ = lattices[index]
            score[: len(own), row, : own.shape[1]] = own
            skip[row, : len(own_skip)] = own_skip
        best = np.full((len(group), steps), -1e9, np.float32)
        best[:, 0] = score[0, :, 0]
        if steps > 1:
            best[:, 1] = np.where(skip[:, 0], score[0, :, 1], -1e9)
        came = np.zeros((frames, len(group), steps), np.int8)
        ends: list[tuple[int, float]] = [(0, 0.0)] * len(group)
        for frame in range(frames):
            if frame:
                one = np.full_like(best, -1e9)
                one[:, 1:] = best[:, :-1]
                came[frame] = one > best
                best = np.maximum(best, one, out=one) if steps <= 2 else _with_skips(best, one, skip, came[frame])
                best = best + score[frame]
            for row, index in enumerate(group):
                own, _, may_skip_last = lattices[index]
                if len(own) - 1 == frame:
                    last = own.shape[1] - 1
                    if may_skip_last and last and best[row, last - 1] > best[row, last]:
                        last -= 1
                    ends[row] = (last, float(best[row, last]))
        for row, index in enumerate(group):
            step, total = ends[row]
            path = np.zeros(len(lattices[index][0]), int)
            for frame in range(len(path) - 1, -1, -1):
                path[frame] = step
                step -= int(came[frame, row, step])
            results[index] = (path, total)
    return results


def _with_skips(best: np.ndarray, one: np.ndarray, skip: np.ndarray, came: np.ndarray) -> np.ndarray:
    two = np.full_like(best, -1e9)
    two[:, 2:] = np.where(skip[:, 1:-1], best[:, :-2], -1e9)
    top = np.maximum(best, one)
    came[two > top] = 2
    return np.maximum(top, two)


@dataclass
class Aligned:
    """The state and the word (-1: silence) of every frame."""

    path: np.ndarray
    state: np.ndarray
    word: np.ndarray

    def sounds(self, model: Model) -> list[tuple[str, float, float]]:
        """(sound, start, end) in seconds; silences are among them."""
        return [one[:3] for one in self.sounds_of_words(model)]

    def sounds_of_words(self, model: Model) -> list[tuple[str, float, float, int]]:
        """As `sounds`, with the index of the word (-1: silence)."""
        found: list[tuple[str, float, float, int]] = []
        previous = None
        for frame, (step, state, word) in enumerate(zip(self.path, self.state, self.word)):
            # A sound's three states follow each other: the first one's step names the sound.
            own = (int(word), int(step - state % 3) if word >= 0 else int(step))
            if own == previous:
                found[-1] = (*found[-1][:2], (frame + 1) * FRAME, int(word))
            else:
                found.append((model.sounds[state // 3], frame * FRAME, (frame + 1) * FRAME, int(word)))
            previous = own
        return found


def align(
    model: Model, best_mixture: list[np.ndarray], said: list[list[tuple[str, ...]]]
) -> list[Aligned]:
    """Aligns lines. ``best_mixture``: per line, (frames, states) from `Model.scores`."""
    lattices, steps = [], []
    for scores, words in zip(best_mixture, said):
        states, word_of = [0], [-1]
        for word, sounds in enumerate(words):
            own = model.states_of(sounds)
            states += [*own, 0]
            word_of += [word] * len(own) + [-1]
        state = np.array(states)
        lattices.append((scores[:, state], np.array(word_of) < 0, True))
        steps.append((state, np.array(word_of)))
    return [
        Aligned(path, state[path], word_of[path])
        for (path, _), (state, word_of) in zip(best_paths(lattices), steps)
    ]


def choose(
    model: Model, best_mixture: list[np.ndarray], aligned: list[Aligned], ways: list[list[list[tuple[str, ...]]]]
) -> list[list[int]]:
    """For each word of each line, the pronunciation that fits its stretch of the voice best."""
    lattices, asked = [], []
    for line, (scores, now, words) in enumerate(zip(best_mixture, aligned, ways)):
        for word, said in enumerate(words):
            if len(said) < 2:
                continue
            frames = np.flatnonzero(now.word == word)
            stretch = scores[max(frames[0] - 2, 0) : frames[-1] + 3]
            for way, sounds in enumerate(said):
                states = model.states_of(sounds)
                if len(states) <= len(stretch):
                    lattices.append((stretch[:, states], np.zeros(len(states), bool), False))
                    asked.append((line, word, way))
    chosen = [[0] * len(words) for words in ways]
    best: dict[tuple[int, int], float] = {}
    for (line, word, way), (_, score) in zip(asked, best_paths(lattices, 512)):
        if score > best.get((line, word), -np.inf):
            best[line, word] = score
            chosen[line][word] = way
    return chosen


def align_choosing(
    model: Model, frames: list[np.ndarray], ways: list[list[list[tuple[str, ...]]]]
) -> tuple[list[Aligned], list[np.ndarray]]:
    """Aligns lines whose words may have several pronunciations; also gives their scores."""
    best_mixture = [model.scores(own).max(2) for own in frames]
    first = align(model, best_mixture, [[said[0] for said in words] for words in ways])
    chosen = choose(model, best_mixture, first, ways)
    said = [[one[way] for one, way in zip(words, own)] for words, own in zip(ways, chosen)]
    return align(model, best_mixture, said), best_mixture


def fit(aligned: Aligned, best_mixture: np.ndarray) -> float:
    """How well the words fit the voice, from 0 (every frame sounds most like its own state) down."""
    spoken = aligned.word >= 0
    own = best_mixture[np.arange(len(best_mixture)), aligned.state]
    return float((own - best_mixture.max(1))[spoken].mean())
