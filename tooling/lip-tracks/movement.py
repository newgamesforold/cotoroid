# SPDX-License-Identifier: GPL-3.0-or-later
"""From the times of a line's sounds to how the jaw, the lips and the tongue move, each by itself.

No row of mouth poses: every part of the mouth has a curve of its own.

1. **Parts.** A sound asks only something of the parts that make it. T asks for the tongue,
   and leaves the lips to the vowels around it.
2. **Priority.** What must be seen is a gate that nothing outweighs: lips shut for m p b, the
   lower lip under the teeth for f v, the teeth together for s sh. The rest is a mix of the sounds
   near by, weighted by how much each cares (after Cohen and Massaro, 1993).
3. **Strength.** A vowel opens the mouth by how loud, long and stressed it is.
4. **Overlap.** Each part has its own reach in time: the lips round early for "oo", and shut fast.

Lengths are in mm, times in seconds. Nothing leads the voice as a whole here: a sound has its
shape while it is heard, and only the way there is earlier.
"""

from __future__ import annotations

from dataclasses import dataclass

import numpy as np

STEP = 1 / 60
# Gap of the teeth; how much more the lips are apart than the teeth; corners outward; lips forward;
# the tip of the tongue up and forward.
PARTS = ("teeth", "part", "wide", "out", "up", "forward")
NEUTRAL = np.array([2.5, 2.0, -1.0, 0.0, 0.0, -2.0])
REST = np.array([1.5, 0.0, 0.0, 0.0, 0.0, 0.0])
# How long before and after a sound each part is drawn to it.
BEFORE = np.array([0.075, 0.075, 0.11, 0.15, 0.05, 0.05])
AFTER = np.array([0.075, 0.075, 0.08, 0.08, 0.05, 0.05])


@dataclass(frozen=True)
class Shape:
    """What a sound asks of each of `PARTS`, and how much it cares (0: not at all)."""

    asks: tuple[float, ...]
    cares: tuple[float, ...]


_VOWEL = (1, 1, 1, 1, 0.5, 0.5)
VOWELS = {
    "ah": Shape((9.5, 2.5, -4, 0, -3, -4), _VOWEL),
    "eh": Shape((6.0, 2.8, 0.5, 0, 0, -2), _VOWEL),
    "ee": Shape((2.8, 3.0, 3, -1, -2, -5), _VOWEL),
    "uh": Shape((4.0, 2.2, -1.5, 0, 0, -2), (0.6, 0.6, 0.35, 0.35, 0.3, 0.3)),
    "oh": Shape((6.0, 1.5, -10, 4, -2, -6), (1, 1, 1.5, 1.5, 0.5, 0.5)),
    "oo": Shape((3.0, 1.0, -12, 5.5, -2, -6), (1, 1.2, 2, 2, 0.5, 0.5)),
}
CONSONANTS = {
    "press": Shape((2.0, 0, 0, 0, 0, 0), (0.9, 0, 0, 0.1, 0, 0)),
    "tuck": Shape((3.0, 0, -1, 0, -2, -5), (0.9, 0, 0.3, 0.3, 0.2, 0.2)),
    "th": Shape((3.5, 2.0, 0, 0, 4, 9), (0.6, 0.15, 0.05, 0.05, 3, 3)),
    "tongue": Shape((3.0, 2.0, 0, 0, 5, -1), (0.3, 0.08, 0, 0, 3, 3)),
    "teeth": Shape((0.7, 3.5, 0.5, 0, -2, -7), (1.0, 0.3, 0.15, 0.1, 2, 2)),
    "push": Shape((1.2, 5.0, -8, 5, -2, -7), (1.0, 0.6, 1.3, 1.6, 2, 2)),
    "r": Shape((3.0, 1.8, -5, 2.5, 3, -4), (0.4, 0.3, 0.6, 0.7, 2, 2)),
    "w": Shape((2.8, 0.2, -12, 6, 0, -4), (0.8, 2, 2.5, 2.5, 0.5, 0.5)),
    "back": Shape((3.5, 2.2, 0, 0, 0, -6), (0.15, 0.04, 0, 0, 1, 1)),
}
SAID = {
    "AA": "ah", "AE": "eh", "EH": "eh", "IY": "ee", "IH": "uh", "AH": "uh", "AO": "oh", "UW": "oo", "UH": "oo",
    "P": "press", "B": "press", "M": "press", "F": "tuck", "V": "tuck", "TH": "th", "DH": "th",
    "T": "tongue", "D": "tongue", "N": "tongue", "L": "tongue", "S": "teeth", "Z": "teeth",
    "SH": "push", "ZH": "push", "CH": "push", "JH": "push", "R": "r", "ER": "r", "W": "w",
    "K": "back", "G": "back", "NG": "back", "Y": "back",
}  # fmt: skip
GLIDES = {"AY": ("ah", "ee"), "AW": ("ah", "oo"), "OW": ("oh", "oo"), "EY": ("eh", "ee"), "OY": ("oh", "ee")}

PAUSE = 0.25  # the mouth comes to rest in a silence of at least this
BITE = 1.0  # the teeth are at most this far apart for s and sh


@dataclass(frozen=True)
class Sound:
    """A sound of a line. ``strength`` is only for vowels; ``shut``: when the lips really were, if it was heard."""

    name: str
    start: float
    end: float
    strength: float = 1.0
    shut: tuple[float, float] | None = None


@dataclass(frozen=True)
class Ideas:
    """The four ideas, each of which can be left out to see what it does."""

    parts: bool = True
    priority: bool = True
    strength: bool = True
    overlap: bool = True


@dataclass(frozen=True)
class Movement:
    """``parts``: (times, `PARTS`). ``shut`` and ``tuck``: from 0 to 1."""

    parts: np.ndarray
    shut: np.ndarray
    tuck: np.ndarray

    def opening(self) -> np.ndarray:
        """The height of the opening between the lips; below 0 they are pressed together."""
        free = np.maximum(self.parts[:, 0] + self.parts[:, 1], 0.5)
        tucked = free * (1 - self.tuck) + 1.5 * self.tuck
        return tucked * (1 - self.shut) - self.shut


def strength(level: float, usual: float, held: float, is_weak: bool) -> float:
    """How far a vowel opens the mouth: 1 is a usual one. ``level`` and ``usual`` are in dB."""
    loud = np.clip(1 + 0.05 * (level - usual), 0.6, 1.35)
    long = np.clip((held / 0.09) ** 0.35, 0.75, 1.15)
    return float(np.clip(loud * long * (0.9 if is_weak else 1.15), 0.45, 1.35))


def _gate(times: np.ndarray, start: float, end: float, rise: float, fall: float) -> np.ndarray:
    """1 from start to end, with a smooth way there and back."""
    way = np.clip(np.minimum((times - start) / rise, (end - times) / fall) + 1, 0, 1)
    return way * way * (3 - 2 * way)


def _targets(sound: Sound) -> list[tuple[Shape, float, float, bool]]:
    """(shape, from, to, is a vowel): when each shape of a sound is fully there."""
    start, held = sound.start, sound.end - sound.start
    if sound.name in GLIDES:
        first, second = (VOWELS[own] for own in GLIDES[sound.name])
        return [(first, start + 0.15 * held, start + 0.45 * held, True), (second, start + 0.8 * held, start + 0.95 * held, True)]
    name = SAID.get(sound.name)
    if name in VOWELS:
        return [(VOWELS[name], start + 0.25 * held, start + 0.75 * held, True)]
    return [(CONSONANTS[name], start + 0.2 * held, start + 0.8 * held, False)] if name else []


def _rests(sounds: list[Sound], length: float) -> list[tuple[float, float]]:
    """Where nobody speaks: before the line, after it, and in its long pauses."""
    spoken = [one for one in sounds if one.name != "sil"]
    if not spoken:
        return [(-9.0, length + 9)]
    begin, end = spoken[0].start, spoken[-1].end
    inner = [(one.start, one.end) for one in sounds if one.name == "sil" and begin < one.start and one.end < end]
    return [(-9.0, begin), *(one for one in inner if one[1] - one[0] >= PAUSE), (end, length + 9)]


def move(sounds: list[Sound], length: float, ideas: Ideas = Ideas()) -> Movement:
    """How the mouth moves over a line, at every `STEP`."""
    times = np.arange(int(np.ceil(length / STEP)) + 1) * STEP
    total, weight = np.zeros((len(times), len(PARTS))), np.full((len(times), len(PARTS)), 1e-9)
    total += NEUTRAL * weight
    before, after = (BEFORE, AFTER) if ideas.overlap else (np.full(6, 0.04), np.full(6, 0.04))

    def draw(asks: np.ndarray, cares: np.ndarray, start: float, end: float) -> None:
        far = np.maximum(start - times, 0)[:, None] / before + np.maximum(times - end, 0)[:, None] / after
        own = cares * np.exp(-(far**2))
        np.add(total, own * asks, out=total)
        np.add(weight, own, out=weight)

    for sound in sounds:
        for shape, start, end, is_vowel in _targets(sound):
            asks, cares = np.array(shape.asks, float), np.array(shape.cares, float)
            if is_vowel and ideas.strength:
                asks = NEUTRAL + (asks - NEUTRAL) * sound.strength
            if not ideas.parts:
                cares = np.ones(len(PARTS))  # every sound poses the whole mouth
            elif not ideas.priority:
                cares = (cares > 0.05).astype(float)  # its own parts, but no sound before another
            draw(asks, cares, start, max(start, end))
    rests = _rests(sounds, length)
    for start, end in rests:
        draw(REST, np.ones(len(PARTS)), start + 0.08, max(end - 0.16, start + 0.08))
    parts = total / weight

    shut, tuck, bite = np.zeros(len(times)), np.zeros(len(times)), np.zeros(len(times))
    for start, end in rests:
        shut = np.maximum(shut, _gate(times, start + 0.14, end - 0.12, 0.16, 0.10))
    for sound in sounds:
        name, held = SAID.get(sound.name), sound.end - sound.start
        if name == "press":
            # The end of a p or b is its burst, with the lips apart again.
            until = sound.end if sound.name == "M" else sound.start + 0.6 * held
            start, end = sound.shut or (sound.start, max(until, sound.start + 0.035))
            full = 1.0 if ideas.priority else 0.6
            shut = np.maximum(shut, full * _gate(times, start, end, 0.07, 0.055))
        elif name == "tuck":
            full = 1.0 if ideas.priority else 0.6
            tuck = np.maximum(tuck, full * _gate(times, sound.start, max(sound.end, sound.start + 0.04), 0.07, 0.06))
        elif name in ("teeth", "push") and ideas.priority:
            bite = np.maximum(bite, _gate(times, sound.start, sound.end, 0.075, 0.07))
    parts[:, 0] = np.minimum(parts[:, 0], BITE) * bite + parts[:, 0] * (1 - bite)
    return Movement(parts, shut, tuck)
