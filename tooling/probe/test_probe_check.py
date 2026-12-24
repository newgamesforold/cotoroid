# SPDX-License-Identifier: GPL-3.0-or-later
"""Tests for the probe tool. Sources are synthetic and written here.

Run through the maintained PyKotor venv (never bare ``python``)::

    uv run --no-project --python <lab>/tools/PyKotor-openkotor/.venv/Scripts/python.exe \\
        -m unittest discover -s tooling/probe -p "test_*.py"

The lint and the ``.expected`` parser need nothing but the standard library.
The end-to-end tests compile and run on the VM; they skip themselves when the
maintained checkout, its pin or ``cotoroid-cli`` is not there, so a machine
without a lab (no PyKotor checkout, no install) stays green.
"""

from __future__ import annotations

import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
sys.path.insert(0, str(HERE.parent / "crosscheck"))

import probe_check  # noqa: E402
import probe_lint  # noqa: E402

GOOD = "int StartingConditional()\n{\n    int s = 0;\n    int i;\n    for (i = 0; i < 10; i++) { s += i; }\n    return s;\n}\n"
ONE_PROTO = (
    "int IsOdd(int n);\n"
    "int IsEven(int n) { if (n == 0) return 1; return IsOdd(n - 1); }\n"
    "int IsOdd(int n) { if (n == 0) return 0; return IsEven(n - 1); }\n"
    "int StartingConditional() { return IsEven(10) + IsOdd(7) * 10; }\n"
)
TWO_PROTOS = (
    "int A(int n);\nint B(int n);\n"
    "int A(int n) { return n + 1; }\nint B(int n) { return n + 2; }\n"
    "int StartingConditional() { return A(1) + B(1) * 10; }\n"
)
DEFAULT_BRANCH = (
    "int StartingConditional()\n{\n    int r = 0;\n    switch (9)\n    {\n"
    "        case 1: r = 1; break;\n        default: r = 7;\n    }\n    return r;\n}\n"
)


def lint_src(src: str, files: dict[str, str] | None = None) -> probe_lint.Findings:
    with tempfile.TemporaryDirectory() as d:
        root = Path(d)
        (root / "probe.nss").write_text(src, encoding="utf-8")
        for name, text in (files or {}).items():
            (root / name).write_text(text, encoding="utf-8")
        return probe_lint.lint_file(root / "probe.nss")


class LintTests(unittest.TestCase):
    def test_good_source_passes(self):
        f = lint_src(GOOD)
        self.assertEqual((len(f.prototypes), len(f.defaults), f.violations()), (0, 0, []))

    def test_one_prototype_passes(self):
        f = lint_src(ONE_PROTO)
        self.assertEqual(len(f.prototypes), 1)
        self.assertEqual(f.violations(), [])

    def test_two_prototypes_pass_without_a_limit(self):
        f = lint_src(TWO_PROTOS)
        self.assertEqual([ln for _, ln in f.prototypes], [1, 2])
        self.assertEqual(f.violations(), [])

    def test_two_prototypes_refused_when_a_limit_is_set(self):
        saved = probe_lint.MAX_PROTOTYPES
        probe_lint.MAX_PROTOTYPES = 1
        try:
            self.assertEqual(lint_src(TWO_PROTOS).violations(), ["prototypes=2 limit=1"])
        finally:
            probe_lint.MAX_PROTOTYPES = saved

    def test_default_branch_refused(self):
        f = lint_src(DEFAULT_BRANCH)
        self.assertEqual([ln for _, ln in f.defaults], [7])
        self.assertEqual(f.violations(), ["default_branches=1 limit=0"])

    def test_comments_and_strings_do_not_count(self):
        src = (
            "// int A(int n);\n/* int B(int n);\n default: */\n"
            'void main() { PrintString("int C(int n); default: "); }\n'
        )
        f = lint_src(src)
        self.assertEqual((len(f.prototypes), len(f.defaults)), (0, 0))

    def test_calls_and_global_initialisers_are_not_prototypes(self):
        src = "int g = Foo(1);\nvoid main()\n{\n    int x = Bar(2);\n    Baz(x);\n}\n"
        self.assertEqual(len(lint_src(src).prototypes), 0)

    def test_prototype_with_default_argument_counts(self):
        f = lint_src("void Go(object o = OBJECT_SELF, vector v = Vector(0.0, 0.0, 0.0));\nvoid main() {}\n")
        self.assertEqual(len(f.prototypes), 1)

    def test_line_numbers_survive_block_comments(self):
        f = lint_src("/* one\ntwo\nthree */\nint A(int n);\nint A(int n) { return n; }\nvoid main() {}\n")
        self.assertEqual([ln for _, ln in f.prototypes], [4])

    def test_includes_count_towards_the_program(self):
        f = lint_src(
            '#include "inc_a"\nint A(int n);\nint A(int n) { return n; }\nvoid main() {}\n',
            {"inc_a.nss": "int B(int n);\nint B(int n) { return n; }\n"},
        )
        self.assertEqual(len(f.files), 2)
        self.assertEqual(len(f.prototypes), 2)

    def test_unresolved_include_is_recorded_not_fatal(self):
        f = lint_src('#include "nwscript"\nvoid main() {}\n')
        self.assertEqual(f.unresolved_includes, ["nwscript"])


class ExpectedTests(unittest.TestCase):
    def test_parse_and_diff(self):
        exp = probe_check.parse_expected(
            "# a probe\noutcome: completed\nresult: int 45  # sum\naction: 581 2 SetGlobalNumber\naction: 1 1\n"
            "continuations: 1\nfollowed: completed 1\n"
        )
        out = (
            "outcome: completed (top of stack: int 45)\n"
            "action calls: 3 (2 routines), 0 answered by world-free handlers\n"
            "       2   581  SetGlobalNumber\n       1     1  PrintString\n"
            "continuations captured: 1\n       1  via DelayCommand\n"
            "followed continuations (depth <= 2):\n       1  completed\n"
        )
        got = probe_check.parse_output(out)
        self.assertEqual(probe_check.diff(exp, got), [])
        got.actions[581] = (3, "SetGlobalNumber")
        self.assertEqual(len(probe_check.diff(exp, got)), 1)

    def test_extra_or_missing_action_is_a_mismatch(self):
        exp = probe_check.parse_expected("outcome: completed\nresult: empty\n")
        got = probe_check.parse_output(
            "outcome: completed (empty stack)\naction calls: 1 (1 routines)\n       1     1  PrintString\n"
            "continuations captured: 0\nfollowed continuations (depth <= 2):\n"
        )
        self.assertEqual(len(probe_check.diff(exp, got)), 1)

    def test_aborted_outcome_token(self):
        got = probe_check.parse_output("outcome: aborted: call_depth: 103: call depth over 1024\n")
        self.assertEqual(got.outcome, "aborted:call_depth")

    def test_bad_expected_files(self):
        for text in ("result: int 1\n", "outcome: completed\n", "outcome: x\nbogus: 1\n", "outcome: x\naction: a b\n"):
            with self.assertRaises(ValueError):
                probe_check.parse_expected(text)


def _environment():
    """(checkout, cli) when the maintained build at the pin and the CLI exist, else None."""
    try:
        root = probe_check.find_pykotor(None)
        probe_check.check_pin(root)
        cli = probe_check.find_cli(None, root.parent.parent)
    except (probe_check.EnvError, SystemExit):
        return None
    return root, cli


@unittest.skipUnless(_environment(), "maintained PyKotor at the pin and cotoroid-cli are needed")
class EndToEndTests(unittest.TestCase):
    def run_tool(self, src: str, expected: str | None) -> subprocess.CompletedProcess:
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            (root / "p.nss").write_text(src, encoding="utf-8")
            if expected is not None:
                (root / "p.expected").write_text(expected, encoding="utf-8")
            return subprocess.run(
                [sys.executable, str(HERE / "probe_check.py"), "--out-dir", str(root / "out"), str(root / "p.nss")],
                capture_output=True,
                text=True,
            )

    def test_good_case_passes(self):
        r = self.run_tool(GOOD, "outcome: completed\nresult: int 45\n")
        self.assertEqual(r.returncode, probe_check.EXIT_PASS, r.stdout)

    def test_wrong_expectation_fails(self):
        r = self.run_tool(GOOD, "outcome: completed\nresult: int 44\n")
        self.assertEqual(r.returncode, probe_check.EXIT_FAIL, r.stdout)

    def test_two_prototypes_compile_and_pass(self):
        r = self.run_tool(TWO_PROTOS, "outcome: completed\nresult: int 32\n")
        self.assertEqual(r.returncode, probe_check.EXIT_PASS, r.stdout)

    def test_default_branch_refused(self):
        r = self.run_tool(DEFAULT_BRANCH, "outcome: completed\nresult: int 7\n")
        self.assertEqual(r.returncode, probe_check.EXIT_LINT, r.stdout)

    def test_syntax_error_is_a_compile_failure(self):
        r = self.run_tool("int StartingConditional() { return 1 +; }\n", "outcome: completed\nresult: int 1\n")
        self.assertEqual(r.returncode, probe_check.EXIT_COMPILE, r.stdout)

    def test_missing_expected_fails(self):
        r = self.run_tool(GOOD, None)
        self.assertEqual(r.returncode, probe_check.EXIT_FAIL, r.stdout)


if __name__ == "__main__":
    unittest.main()
