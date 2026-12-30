# SPDX-License-Identifier: GPL-3.0-or-later
"""From a subtitle to the sounds of its words.

A word is looked up in ``names.txt`` of `cotoroid-frontend`, then in CMUdict, then taken apart into a
known word and an ending, then into two known words, and last spelled out by
rule. Sounds are CMUdict's 39, without stress marks.
"""

from __future__ import annotations

import re
from collections import defaultdict
from pathlib import Path

NAMES = Path(__file__).resolve().parents[2] / "crates/cotoroid-frontend/data/names.txt"
Sounds = tuple[str, ...]

# Longest first; a letter that no longer spelling covers stands for itself.
_SPELLINGS = {
    "eigh": "EY", "tion": "SH AH N", "sion": "ZH AH N", "augh": "AO", "ough": "AO",
    "tch": "CH", "sch": "S K", "igh": "AY",
    "ch": "CH", "sh": "SH", "th": "TH", "ph": "F", "wh": "W", "ck": "K", "ng": "NG", "qu": "K W",
    "kh": "K", "gh": "G", "zh": "ZH", "dh": "D", "cz": "CH",
    "aa": "AA", "ae": "EY", "ai": "EY", "ay": "EY", "au": "AO", "aw": "AO", "ee": "IY", "ea": "IY",
    "ei": "EY", "ey": "EY", "ie": "IY", "ii": "IY", "oa": "OW", "oo": "UW", "ou": "UW", "ow": "OW",
    "oi": "OY", "oy": "OY", "ue": "UW", "ui": "UW", "uu": "UW", "ia": "IY AH", "io": "IY OW",
    "ar": "AA R", "er": "ER", "ir": "IH R", "or": "AO R", "ur": "ER", "yr": "IH R",
    "a": "AE", "e": "EH", "i": "IH", "o": "OW", "u": "AH", "y": "IY",
    "b": "B", "c": "K", "d": "D", "f": "F", "g": "G", "h": "HH", "j": "JH", "k": "K", "l": "L",
    "m": "M", "n": "N", "p": "P", "q": "K", "r": "R", "s": "S", "t": "T", "v": "V", "w": "W",
    "x": "K S", "z": "Z",
}  # fmt: skip
_BY_LENGTH = sorted(_SPELLINGS.items(), key=lambda pair: -len(pair[0]))

# Words that are seldom stressed in a sentence.
SMALL_WORDS = frozenset(
    "a an the of and or but to for from in on at by with as if than that is are was were be been am "
    "i'm it's it he she we you they him her them his my your our their its me us do does did has have had "
    "can could will would should shall must some there so".split()
)

_ONES = (
    "zero one two three four five six seven eight nine ten eleven twelve thirteen "
    "fourteen fifteen sixteen seventeen eighteen nineteen"
).split()
_TENS = "twenty thirty forty fifty sixty seventy eighty ninety".split()


def spell(word: str) -> Sounds:
    """A guess from the letters alone."""
    word = re.sub(r"(.)\1{2,}", r"\1\1", re.sub(r"[^a-z]", "", word.lower()))
    sounds: list[str] = []
    at, end = 0, len(word)
    while at < end:
        letter, rest = word[at], word[at + 1 :]
        if letter == "a" and not rest and at:
            sounds.append("AH")
        elif letter == "e" and not rest and at > 2 and word[at - 1] not in "aeiou":
            pass  # a silent e
        elif letter == "y" and at == 0:
            sounds.append("Y")
        elif letter == "x" and at == 0:
            sounds.append("Z")
        elif letter == "c" and rest[:1] in ("e", "i", "y"):
            sounds.append("S")
        elif rest[:1] == letter and letter not in "aeiou":
            pass  # a doubled consonant is said once
        else:
            for spelling, said in _BY_LENGTH:
                if word.startswith(spelling, at):
                    sounds += said.split()
                    at += len(spelling) - 1
                    break
        at += 1
    return tuple(sounds) or ("AH",)


def number(value: int) -> list[str]:
    """The words of a number."""
    if value < 20:
        return [_ONES[value]]
    if value < 100:
        return [_TENS[value // 10 - 2]] + ([_ONES[value % 10]] if value % 10 else [])
    if value < 1000:
        return [_ONES[value // 100], "hundred"] + (number(value % 100) if value % 100 else [])
    if value < 1_000_000:
        return number(value // 1000) + ["thousand"] + (number(value % 1000) if value % 1000 else [])
    return [_ONES[int(digit)] for digit in str(value)]


def _plural(said: Sounds) -> Sounds:
    if said[-1] in ("S", "Z", "SH", "ZH", "CH", "JH"):
        return (*said, "IH", "Z")
    return (*said, "S" if said[-1] in ("P", "T", "K", "F", "TH") else "Z")


def _past(said: Sounds) -> Sounds:
    if said[-1] in ("T", "D"):
        return (*said, "IH", "D")
    return (*said, "T" if said[-1] in ("P", "K", "F", "S", "SH", "CH", "TH") else "D")


_ENDINGS = [
    ("'ll", lambda said: (*said, "AH", "L")),
    ("'ve", lambda said: (*said, "AH", "V")),
    ("'re", lambda said: (*said, "ER")),
    ("'d", lambda said: (*said, "D")),
    ("'s", _plural),
    ("s'", _plural),
    ("es", _plural),
    ("s", _plural),
    ("ing", lambda said: (*said, "IH", "NG")),
    ("in", lambda said: (*said, "IH", "N")),
    ("ed", _past),
    ("er", lambda said: (*said, "ER")),
    ("ly", lambda said: (*said, "L", "IY")),
    ("ness", lambda said: (*said, "N", "AH", "S")),
    ("less", lambda said: (*said, "L", "AH", "S")),
    ("like", lambda said: (*said, "L", "AY", "K")),
    ("able", lambda said: (*said, "AH", "B", "AH", "L")),
]


class Lexicon:
    """Pronunciations. ``cmudict`` is the path of a ``cmudict.dict``."""

    def __init__(self, cmudict: Path, names: Path = NAMES) -> None:
        self.said: dict[str, list[Sounds]] = defaultdict(list)
        self._weak: dict[Sounds, tuple[bool, ...]] = {}
        self._read(names)
        self.names = frozenset(self.said)
        self._read(cmudict)
        self.sounds = sorted({sound for all_said in self.said.values() for said in all_said for sound in said})

    def _read(self, path: Path) -> None:
        own = frozenset(self.said)
        for line in path.read_text(encoding="utf-8").splitlines():
            word, *said = line.split("#")[0].split() or [""]
            word = re.sub(r"\(\d+\)$", "", word)
            entry = tuple(re.sub(r"\d", "", sound) for sound in said)
            if entry and any(sound[-1].isdigit() for sound in said):
                self._weak.setdefault(entry, tuple(sound.endswith("0") for sound in said))
            if word and entry and word not in own and entry not in self.said[word]:
                self.said[word].append(entry)

    def weak(self, word: str, sounds: Sounds) -> list[bool]:
        """Which sounds of a word are said weakly: all of them in a small word such as
        "of", else the vowels without stress. A word that is not in CMUdict goes by the
        longest beginning that is; failing that, only its "uh" is weak."""
        if word.lower() in SMALL_WORDS:
            return [True] * len(sounds)
        for known in range(len(sounds), 1, -1):
            if sounds[:known] in self._weak:
                return [*self._weak[sounds[:known]], *[True] * (len(sounds) - known)]
        return [sound == "AH" for sound in sounds]

    def look_up(self, word: str, is_name: bool = False) -> tuple[list[Sounds], str]:
        """The ways to say a word, and how they were found: ``names``, ``cmudict``,
        ``ending``, ``compound``, ``letters`` or ``spelled``. A name is never taken
        for two words: that finds words in names that hold none."""
        said, word = self.said, word.lower()
        if word in said:
            return said[word], "names" if word in self.names else "cmudict"
        bare = word.strip("'")
        if bare in said:
            return said[bare], "ending"
        for ending, add in _ENDINGS:
            stem = bare.removesuffix(ending)
            if stem == bare:
                continue
            doubled = stem[:-1] if len(stem) > 3 and stem[-1] == stem[-2] else stem
            for root in (stem, stem + "e", doubled):
                if len(root) > 1 and root in said:
                    return [add(one) for one in said[root]], "ending"
        if not is_name:
            for cut in range(3, len(bare) - 2):
                if bare[:cut] in said and bare[cut:] in said:
                    return [said[bare[:cut]][0] + said[bare[cut:]][0]], "compound"
        if len(bare) < 4 and not re.search("[aeiouy]", bare) and all(f"{c}." in said for c in bare):
            return [tuple(sound for c in bare for sound in said[f"{c}."][0])], "letters"
        return [spell(bare)], "spelled"

    def words(self, subtitle: str) -> list[tuple[str, bool]]:
        """The spoken words of a subtitle, each with whether it is written like a name.
        Tokens and stage directions in brackets are not spoken; the initials of a
        droid's name are said letter by letter and its number as a number."""
        text = re.sub(r"<[^>]*>|\[[^\]]*\]|\{[^}]*\}", " ", subtitle)
        text = re.sub("[\u2018\u2019\x91\x92]", "'", text)
        text = re.sub(r"(?<=\d),(?=\d{3})", "", text)
        found: list[tuple[str, bool]] = []
        for word in re.findall(r"\d+|[^\W\d_]+(?:'[^\W\d_]+)*'?", text):
            beside_a_number = re.search(rf"(?<![^\W\d_]){re.escape(word)}-?\d|\d{re.escape(word)}(?![^\W\d_])", text)
            if word.isdigit():
                found += [(one, False) for one in number(int(word))]
            elif len(word) < 4 and word.isalpha() and word.isupper() and word.lower() not in self.names and beside_a_number:
                found += [(f"{letter.lower()}.", False) for letter in word]
            else:
                found.append((word, word[0].isupper()))
        return found
