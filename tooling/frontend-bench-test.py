# SPDX-License-Identifier: GPL-3.0-or-later
# /// script
# requires-python = ">=3.11"
# dependencies = []
# ///
"""Tests tooling/frontend-bench.py without a game or a frontend: `uv run tooling/frontend-bench-test.py`."""

import argparse
import contextlib
import copy
import importlib.util
import io
import json
import tempfile
import unittest
from pathlib import Path

spec = importlib.util.spec_from_file_location("frontend_bench", Path(__file__).with_name("frontend-bench.py"))
bench = importlib.util.module_from_spec(spec)
spec.loader.exec_module(bench)


def found(ms: float, **info: object) -> dict:
    times = {"mean": ms, "p50": ms, "p95": ms, "p99": ms, "max": ms}
    usual = {"size": [1280, 720], "vsync": 0, "preset": "High", "scale": 1.0, "tick": 240, "adapter": "Card", "load_s": 2.0}
    return {
        "count": 300, "frame_ms": times, "gpu_ms": times, "cpu_ms": times, "gpu_parts_ms": {"solid": ms},
        "work_ms": {"nodes": ms}, "sections_ms": {"m.sync": times}, "info": usual | info,
    }


class Bench(unittest.TestCase):
    def test_a_run_of_something_else_does_not_count(self):
        self.assertEqual(bench.problems(found(10), "high", [1280, 720]), [])
        for wrong in ({"size": [1920, 1080]}, {"vsync": 1}, {"max_fps": 60}, {"preset": "low"}):
            self.assertEqual(len(bench.problems(found(10, **wrong), "High", [1280, 720])), 1, wrong)
        self.assertEqual(bench.problems({"failed": "why"}, "High", None), ["why"])
        few = found(10) | {"count": 5}
        self.assertEqual(len(bench.problems(few, "High", None)), 1)

    def test_runs_of_different_things_are_not_compared(self):
        self.assertEqual(bench.mismatches(found(10), found(20)), [])
        for wrong in ({"size": [1920, 1080]}, {"scale": 0.75}, {"adapter": "Other"}, {"tick": 900}):
            self.assertEqual(len(bench.mismatches(found(10), found(10, **wrong))), 1, wrong)

    def test_faster_means_every_run_and_not_by_a_hair(self):
        self.assertEqual(bench.verdict([10, 11, 10], [20, 21, 20]), (50.0, "siloxide faster"))
        self.assertEqual(bench.verdict([20, 21, 20], [10, 11, 10])[1], "GODOT FASTER")
        self.assertEqual(bench.verdict([10, 25, 10], [20, 21, 20])[1], "even")
        self.assertEqual(bench.verdict([10.0, 10.0], [10.2, 10.2])[1], "even")

    def test_godots_processor_time_leaves_out_waiting(self):
        one = copy.deepcopy(found(0))
        del one["cpu_ms"]
        one["phases_ms"] = {name: {"mean": ms} for name, ms in (("physics", 2), ("process", 9), ("draw", 16))}
        one["render_cpu_ms"] = {"mean": 1.5}
        self.assertEqual(bench.cpu_of(one), 12.5)

    def test_godot_is_told_which_card_to_use(self):
        given = argparse.Namespace(
            out="out", config="paths.toml", siloxide="cotoroid", godot="godot", warm=4, span=6, load_timeout=60, godot_card=None
        )
        scene = ("k1-patched", "hall", "High", "1280x720")
        self.assertNotIn("--gpu-index", bench.command_of("godot", given, Path("project"), scene, Path("result")))
        given.godot_card = 0
        command = bench.command_of("godot", given, Path("project"), scene, Path("result"))
        self.assertEqual(command[command.index("--gpu-index") + 1], "0")

    def test_a_summary_says_what_was_left_out(self):
        with tempfile.TemporaryDirectory() as folder:
            out = Path(folder)
            scene = ("k1-patched", "hall", "High", "1280x720")
            name = bench.scene_name(*scene)
            runs = {"siloxide_1": found(10), "siloxide_2": found(10, vsync=1), "godot_1": found(20)}
            for run, result in runs.items():
                (out / f"{name}_{run}.json").write_text(json.dumps(result), encoding="utf-8")
            with contextlib.redirect_stdout(io.StringIO()) as text:
                self.assertEqual(bench.sum_up(out, [scene]), 1)
            self.assertIn("left out", text.getvalue())
            self.assertIn("| frame, middle | 10.0 | 10.0 – 10.0 | 20.0 | 20.0 – 20.0 | +50 % | siloxide faster |", text.getvalue())
            (out / f"{name}_godot_1.json").unlink()
            with contextlib.redirect_stdout(io.StringIO()) as text:
                self.assertEqual(bench.sum_up(out, [scene]), 1)
            self.assertIn("NO COMPARISON", text.getvalue())


if __name__ == "__main__":
    unittest.main()
