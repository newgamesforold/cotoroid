# SPDX-License-Identifier: GPL-3.0-or-later
"""From the times of a line's sounds to a lip track: (time, shape) keys as in a LIP.

The shapes were measured from both games (docs/adr/0071, `measure.py`).
"""

from __future__ import annotations

SHAPE = {
    "IY": 1,
    "IH": 2, "EH": 2, "AE": 2, "AH": 2,
    "AA": 3, "AO": 3,
    "UW": 4, "UH": 4,
    "W": 5, "Y": 5,
    "S": 6, "Z": 6,
    "SH": 7, "ZH": 7, "CH": 7, "JH": 7,
    "F": 8, "V": 8,
    "TH": 9, "DH": 9,
    "T": 10, "D": 10, "L": 10,
    "M": 11, "P": 11, "B": 11,
    "N": 12, "NG": 12,
    "R": 13,
    "K": 14, "G": 14,
    "ER": 15,
}  # fmt: skip
GLIDE = {"AY": (3, 1), "AW": (3, 4), "OW": (3, 4), "EY": (2, 1), "OY": (4, 1)}
VOWELS = {"IY", "IH", "EH", "AE", "AH", "AA", "AO", "UW", "UH", "ER"}
# Sounds the lips make: seen on every face, so their keys go first.
LIPS = {5, 7, 8, 11}
# Shape 0 shows the teeth on some heads; 11 is the shape with the lips shut.
CLOSED = 11
# A key comes this long before its sound. With it the mouth is most shut about 130 ms before the lips of
# the speaker are, as in the games' own tracks (timing.py).
LEAD = 0.115
PAUSE = 0.25  # the mouth shuts in a silence of at least this
CLOSE, OPEN = 0.04, 0.14  # shut this long after the voice stops, until this long before it goes on
APART = 0.05

Key = tuple[float, int]


def _wishes(sounds: list[tuple[str, float, float]]) -> list[tuple[int, list[Key]]]:
    """Keys each sound asks for, with its rank: 0 goes first."""
    wishes = []
    for sound, start, end in sounds:
        held, at, until = end - start, start - LEAD, end - LEAD
        if sound in GLIDE:
            first, second = GLIDE[sound]
            keys = [(at + 0.02, first), (max(until - 0.02, at + 0.06), second)]
            wishes.append((1 if held >= 0.09 else 2, keys))
        elif sound in SHAPE:
            shape = SHAPE[sound]
            if shape in LIPS:
                rank, keys, hold = 0, [(at, shape)], held >= 0.07
            elif sound in VOWELS:
                rank, keys, hold = 3 if held < 0.06 else 1, [(at + 0.02, shape)], held >= 0.13
            else:
                rank, keys, hold = 2 if held >= 0.05 else 4, [(at, shape)], held >= 0.11
            if hold:
                keys.append((until - (0.04 if sound in VOWELS else 0.03), shape))
            wishes.append((rank, keys))
    return wishes


def make_track(sounds: list[tuple[str, float, float]], length: float) -> list[Key]:
    """Every sound that there is room for. ``sounds``: (sound, start, end), with ``sil``
    for silence. The first key is at 0 and the last at ``length``, which a LIP needs to
    be played (ADR-0034 amendment 3)."""
    return _finish(_place(sounds), sounds, length)


def _place(sounds: list[tuple[str, float, float]]) -> list[Key]:
    keys: list[Key] = []
    for _, wished in sorted(_wishes(sounds), key=lambda wish: wish[0]):
        if all(abs(time - other) >= APART for time, _ in wished for other, _ in keys):
            keys += wished
        elif all(abs(wished[0][0] - other) >= 0.8 * APART for other, _ in keys):
            keys.append(wished[0])
    return keys


# Made by the tongue behind the teeth: the lips keep the shape of what is around them.
TONGUE = {"T", "D", "L", "N", "NG", "K", "G", "Y", "TH", "DH"}
SLIGHT = 0.07  # such a sound, or a weak vowel, is left out when shorter than this


def make_calm_track(sounds: list[tuple[str, float, float]], weak: list[bool], length: float) -> list[Key]:
    """`make_track` without its slightest sounds: short ones of the tongue alone and short
    weak vowels, which the lips pass over in speech (Edwards et al., JALI, 2016). One
    between two like shapes stays, or the mouth would stand still. ``weak``: per sound."""
    kept: list[tuple[str, float, float]] = []
    for index, (one, is_weak) in enumerate(zip(sounds, weak)):
        sound, start, end = one
        is_slight = (sound in TONGUE or (sound in VOWELS and is_weak)) and end - start < SLIGHT
        before = _last_shape(kept[-1][0]) if kept else None
        after = _first_shape(sounds[index + 1][0]) if index + 1 < len(sounds) else None
        if not is_slight or before == after:
            kept.append(one)
    return _finish(_place(kept), sounds, length)


def _first_shape(sound: str) -> int | None:
    return GLIDE[sound][0] if sound in GLIDE else SHAPE.get(sound)


def _last_shape(sound: str) -> int | None:
    return GLIDE[sound][1] if sound in GLIDE else SHAPE.get(sound)


def _finish(keys: list[Key], sounds: list[tuple[str, float, float]], length: float) -> list[Key]:
    """Shuts the mouth in the silences and before and after the line."""
    spoken = [one for one in sounds if one[0] != "sil"]
    if not spoken:
        return [(0.0, CLOSED), (length, CLOSED)]
    begin, end = spoken[0][1], spoken[-1][2]
    for sound, start, stop in sounds:
        if sound == "sil" and stop - start >= PAUSE and begin < start and stop < end:
            keys = [key for key in keys if not start - 0.01 < key[0] < stop - OPEN]
            keys += [(start + CLOSE, CLOSED), (stop - OPEN, CLOSED)]
    if begin > 0.24:
        keys.append((begin - 0.20, CLOSED))
    keys.append((end + 0.06, CLOSED))
    # What should be up before the line starts is up at its start, and the next shape waits a moment for it.
    early = [shape for time, shape in sorted(keys) if time <= 0]
    track: list[Key] = [(0.0, early[-1] if early else CLOSED)]
    for time, shape in sorted(keys):
        if early and 0 < time < APART:
            time = APART
        if track[-1][0] + 0.01 <= time <= length - 0.01:
            track.append((round(time, 3), shape))
    return [*track, (length, CLOSED)]
