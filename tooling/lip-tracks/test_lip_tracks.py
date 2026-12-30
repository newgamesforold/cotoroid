# SPDX-License-Identifier: GPL-3.0-or-later
# /// script
# requires-python = ">=3.11"
# dependencies = ["numpy>=2"]
# ///
"""Tests of the lip track tools, on made-up words and sounds. No game is needed.

    uv run tooling/lip-tracks/test_lip_tracks.py
"""

from __future__ import annotations

import tempfile
import unittest
from pathlib import Path

import numpy as np

import acoustic
from acoustic import Aligned, Model
from lexicon import Lexicon, number, spell
from movement import GLIDES, SAID, STEP, Ideas, Movement, Sound, move, strength
from track import CLOSED, LEAD, SHAPE, make_calm_track, make_track

DICTIONARY = """\
cat K AE1 T
box B AA1 K S
read R EH1 D
read(2) R IY1 D
sun S AH1 N # a comment
light L AY1 T
paper P EY1 P ER0
taris T AA1 R
h. EY1 CH
k. K EY1
"""
# Not the pronunciations of any list; only the tools' own behaviour is tested.
NAMES = "# a comment\ntaris T EH R IH S\n"


class LexiconTest(unittest.TestCase):
    def setUp(self) -> None:
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        for name, text in (("dict", DICTIONARY), ("names", NAMES)):
            (Path(folder.name) / name).write_text(text, encoding="utf-8")
        self.lexicon = Lexicon(Path(folder.name) / "dict", Path(folder.name) / "names")

    def test_a_word_keeps_all_its_pronunciations_without_stress(self) -> None:
        self.assertEqual(self.lexicon.look_up("Read"), ([("R", "EH", "D"), ("R", "IY", "D")], "cmudict"))

    def test_the_list_of_names_wins_over_the_dictionary(self) -> None:
        self.assertEqual(self.lexicon.look_up("Taris"), ([("T", "EH", "R", "IH", "S")], "names"))

    def test_an_ending_is_added_to_a_known_word(self) -> None:
        self.assertEqual(self.lexicon.look_up("cats")[0], [("K", "AE", "T", "S")])
        self.assertEqual(self.lexicon.look_up("boxes")[0], [("B", "AA", "K", "S", "IH", "Z")])

    def test_two_known_words_make_a_compound_but_never_a_name(self) -> None:
        self.assertEqual(self.lexicon.look_up("sunlight")[1], "compound")
        self.assertEqual(self.lexicon.look_up("Sunlight", is_name=True)[1], "spelled")

    def test_what_is_in_brackets_is_not_spoken(self) -> None:
        self.assertEqual([word for word, _ in self.lexicon.words("[sigh] A <FullName> cat {note} read")], ["A", "cat", "read"])

    def test_a_droids_name_is_said_by_letters_and_a_number(self) -> None:
        self.assertEqual([word for word, _ in self.lexicon.words("HK-47")], ["h.", "k.", "forty", "seven"])

    def test_small_words_and_vowels_without_stress_are_weak(self) -> None:
        said = self.lexicon.look_up("paper")[0][0]
        self.assertEqual(self.lexicon.weak("paper", said), [False, False, False, True])
        self.assertEqual(self.lexicon.weak("papers", (*said, "Z")), [False, False, False, True, True])
        self.assertEqual(self.lexicon.weak("of", ("AH", "V")), [True, True])

    def test_numbers(self) -> None:
        self.assertEqual(number(0), ["zero"])
        self.assertEqual(" ".join(number(1250)), "one thousand two hundred fifty")

    def test_any_letters_spell_some_sound(self) -> None:
        self.assertEqual(spell("mical"), ("M", "IH", "K", "AE", "L"))
        for word in ("", "'", "zzz", "é"):
            self.assertTrue(spell(word))


class AcousticTest(unittest.TestCase):
    def model(self) -> Model:
        """Three sounds whose states lie far apart."""
        mean = np.arange(9)[:, None] * np.full((9, 39), 5.0)
        return Model(["sil", "A", "B"], 1, mean, np.ones((9, 39)), np.ones(9))

    def test_sounds_are_found_where_they_are_with_an_optional_silence(self) -> None:
        model = self.model()
        states = [0] * 5 + [3] * 4 + [4] * 4 + [5] * 4 + [0] * 6 + [6] * 3 + [7] * 3 + [8] * 3
        frames = np.repeat(np.array(states)[:, None] * 5.0, 39, 1).astype(np.float32)
        aligned, scores = acoustic.align_choosing(model, [frames], [[[("B",), ("A",)], [("B",)]]])
        found = [(sound, round(start, 2), round(end, 2)) for sound, start, end in aligned[0].sounds(model)]
        self.assertEqual(found, [("sil", 0, 0.05), ("A", 0.05, 0.17), ("sil", 0.17, 0.23), ("B", 0.23, 0.32)])
        self.assertAlmostEqual(acoustic.fit(aligned[0], scores[0]), 0, places=3)

    def test_the_same_sound_twice_is_two_sounds(self) -> None:
        aligned = Aligned(np.array([1, 2, 3, 4, 5, 6]), np.array([3, 4, 5, 3, 4, 5]), np.array([0] * 6))
        self.assertEqual(len(aligned.sounds(self.model())), 2)

    def test_a_model_is_read_back_as_it_was_saved(self) -> None:
        with tempfile.TemporaryDirectory() as folder:
            self.model().save(Path(folder) / "model.npz")
            again = Model.load(Path(folder) / "model.npz")
        self.assertEqual(again.sounds, ["sil", "A", "B"])
        np.testing.assert_array_equal(again.mean, self.model().mean)

    def test_a_line_gives_a_row_of_39_numbers_every_10_ms(self) -> None:
        self.assertEqual(acoustic.features(np.random.default_rng(1).normal(0, 1000, 16_000)).shape, (98, 39))


class TrackTest(unittest.TestCase):
    SOUNDS = [
        ("sil", 0.0, 0.5), ("M", 0.5, 0.6), ("AY", 0.6, 0.8), ("sil", 0.8, 1.4),
        ("S", 1.4, 1.5), ("AH", 1.5, 1.53), ("B", 1.53, 1.6), ("sil", 1.6, 2.0),
    ]  # fmt: skip

    def shape_at(self, track: list[tuple[float, int]], time: float) -> tuple[int, int]:
        after = next(index for index, key in enumerate(track) if key[0] >= time)
        return track[after - 1][1], track[after][1]

    def test_a_track_can_be_played(self) -> None:
        track = make_track(self.SOUNDS, 2.0)
        times = [time for time, _ in track]
        self.assertEqual((times[0], times[-1]), (0.0, 2.0))
        self.assertEqual(times, sorted(set(times)))
        self.assertTrue(all(0 <= shape < 16 for _, shape in track))

    def test_the_mouth_is_shut_in_a_silence(self) -> None:
        self.assertEqual(self.shape_at(make_track(self.SOUNDS, 2.0), 1.1), (CLOSED, CLOSED))

    def test_lips_shut_before_their_sound_and_stay_shut(self) -> None:
        track = make_track(self.SOUNDS, 2.0)
        self.assertIn((round(0.5 - LEAD, 3), CLOSED), track)
        self.assertIn((round(1.53 - LEAD, 3), CLOSED), track)

    def test_a_line_that_starts_at_once_starts_on_its_first_shape(self) -> None:
        track = make_track([("W", 0.0, 0.1), ("IY", 0.1, 0.2), ("sil", 0.2, 0.5)], 0.5)
        self.assertEqual(track[0], (0.0, 5))

    def test_a_calm_track_can_be_played_and_has_fewer_keys(self) -> None:
        track = make_calm_track(self.SOUNDS, [False] * len(self.SOUNDS), 2.0)
        times = [time for time, _ in track]
        self.assertEqual((times[0], times[-1]), (0.0, 2.0))
        self.assertEqual(times, sorted(set(times)))
        self.assertLessEqual(len(track), len(make_track(self.SOUNDS, 2.0)))

    def test_a_calm_track_leaves_out_the_tongue_but_never_shut_lips(self) -> None:
        sounds = [("AA", 0.2, 0.32), ("T", 0.32, 0.37), ("M", 0.37, 0.41), ("AH", 0.41, 0.45), ("P", 0.45, 0.5), ("IY", 0.5, 0.7)]
        track = make_calm_track(sounds, [False, False, False, True, False, False], 1.0)
        self.assertNotIn(SHAPE["T"], [shape for _, shape in track])
        for start in (0.37, 0.45):
            self.assertIn((round(start - LEAD, 3), CLOSED), track)

    def test_a_line_with_no_sound_keeps_the_mouth_shut(self) -> None:
        self.assertEqual(make_track([("sil", 0.0, 1.0)], 1.0), [(0.0, CLOSED), (1.0, CLOSED)])


class MovementTest(unittest.TestCase):
    """Lines of made-up sounds. The line is silent before 0.5 s."""

    @staticmethod
    def say(*names: str, held: float = 0.1, ideas: Ideas = Ideas(), louder: float = 1.0) -> Movement:
        spoken = [Sound(name, 0.5 + held * at, 0.5 + held * (at + 1), louder) for at, name in enumerate(names)]
        end = spoken[-1].end
        return move([Sound("sil", 0, 0.5), *spoken, Sound("sil", end, end + 0.5)], end + 0.5, ideas)

    @staticmethod
    def at(curve: np.ndarray, time: float) -> float:
        return float(curve[round(time / STEP)])

    def test_every_sound_of_the_dictionary_is_known(self) -> None:
        self.assertEqual(set(SHAPE) | {"AY", "AW", "OW", "EY", "OY", "HH"}, set(SAID) | set(GLIDES) | {"HH"})

    def test_lips_stay_round_through_a_sound_of_the_tongue(self) -> None:
        out = lambda own: self.at(own.parts[:, 3], 0.65)  # noqa: E731
        self.assertGreater(out(self.say("UW", "T", "UW")), 4.5)
        self.assertLess(out(self.say("UW", "T", "UW", ideas=Ideas(parts=False))), 3)

    def test_lips_shut_for_m_p_b_however_short_or_loud(self) -> None:
        for sound in ("M", "P", "B"):
            for held in (0.03, 0.06, 0.12):
                loud = self.say("AA", sound, "AA", held=held, louder=1.35)
                around = loud.opening()[round((0.5 + held) / STEP) : round((0.5 + 2 * held) / STEP) + 1]
                self.assertLess(around.min(), 0, (sound, held))

    def test_a_closure_that_was_heard_is_when_the_lips_are_shut(self) -> None:
        sounds = [Sound("AA", 0, 0.3), Sound("B", 0.3, 0.4, shut=(0.35, 0.42)), Sound("AA", 0.4, 0.8)]
        opening = move(sounds, 0.8).opening()
        self.assertLess(max(self.at(opening, 0.35), self.at(opening, 0.4), self.at(opening, 0.417)), -0.9)
        self.assertGreater(self.at(opening, 0.6), 5)

    def test_teeth_nearly_meet_for_s_between_open_vowels(self) -> None:
        self.assertLessEqual(self.at(self.say("AA", "S", "AA").parts[:, 0], 0.65), 1.01)

    def test_a_loud_vowel_opens_wider_than_a_quiet_one(self) -> None:
        quiet, loud = (self.at(self.say("T", "AA", "T", louder=own).opening(), 0.65) for own in (0.5, 1.3))
        self.assertGreater(loud, 1.4 * quiet)
        self.assertGreater(strength(66, 60, 0.15, False), 1.2 * strength(54, 60, 0.05, True))

    def test_lips_round_earlier_than_they_shut(self) -> None:
        out = self.say("AA", "UW", held=0.2).parts[:, 3]
        self.assertGreater(self.at(out, 0.65), 0.5)
        shut = self.say("AA", "M", held=0.2).shut
        self.assertEqual(self.at(shut, 0.6), 0)

    def test_the_mouth_is_shut_and_still_before_and_after_a_line(self) -> None:
        line = self.say("AA", "T", "AA")
        self.assertTrue((line.opening()[[0, -1]] < -0.9).all())
        self.assertTrue(np.isfinite(line.parts).all())

    def test_a_line_of_silence_stays_shut(self) -> None:
        self.assertTrue((move([Sound("sil", 0, 1)], 1).opening() < -0.9).all())


if __name__ == "__main__":
    unittest.main()
