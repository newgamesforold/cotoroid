# SPDX-License-Identifier: GPL-3.0-or-later
# Run with the maintained PyKotor venv (see tooling/crosscheck/_pykotor.py); no PEP 723 block on purpose.
"""Compile, lint, run and check a section B probe script (rules: ``specs/probe-scripts.md``).

For each NSS source this tool

1. refuses the run unless the maintained PyKotor checkout is at the pinned
   commit (``PINNED_COMMIT``) with no tracked file modified;
2. lints the source and its resolvable ``#include`` files (at most one
   function prototype, no ``default:`` branch; ``probe_lint.py``);
3. compiles it for K1 with the maintained build (``compile_nss``);
4. runs the bytes on the Cotoroid VM (``cotoroid-cli ncs run --follow 2``);
5. compares the observed summary with the ``.expected`` file next to the
   source (or ``--expected``).

Output is counts and ids only (outcome token, result value, routine ids and
call counts, continuation counts, lint counts and line numbers). Exit status,
the highest across the sources given:

====  =====================================================================
0     PASS: the VM summary equals the ``.expected`` file
1     FAIL: the summary differs, or there is no ``.expected`` file
2     LINT: a rule of the spec is broken; nothing was compiled
3     COMPILE: the maintained compiler rejected the source
4     ENV: pin mismatch, PyKotor or the CLI missing, the CLI failed
====  =====================================================================

``.expected`` format (``#`` starts a comment; written by hand from the
source, never pasted from this tool's output)::

    outcome: completed               # or: aborted:<code>, e.g. aborted:call_depth
    result: int 45                   # the top of stack as the VM prints it, or: empty
    action: 581 3 SetGlobalNumber    # routine id, call count, optional name; any number of lines
    continuations: 2                 # continuations captured (default 0)
    followed: completed 2            # followed continuations by outcome (default none)

Every field is exact: an action the file does not list, or a listed one that
did not happen, is a mismatch. ``result`` is required when the outcome is
``completed``.

Run as::

    uv run --no-project --python <lab>/tools/PyKotor-openkotor/.venv/Scripts/python.exe \\
        tooling/probe/probe_check.py [--cli PATH] [--lint-only] [--show] SOURCE.nss ...
"""

from __future__ import annotations

import argparse
import io
import re
import subprocess
import tempfile
import sys
from contextlib import redirect_stdout
from dataclasses import dataclass, field
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
sys.path.insert(0, str(HERE.parent / "crosscheck"))

import probe_lint  # noqa: E402
from _pykotor import find_pykotor, prepare  # noqa: E402

# The coordinator moves this with docs/UPSTREAM.md (after the forward-declaration fix lands).
PINNED_COMMIT = "a17105870"

EXIT_PASS, EXIT_FAIL, EXIT_LINT, EXIT_COMPILE, EXIT_ENV = 0, 1, 2, 3, 4


class EnvError(Exception):
    pass


# ---- environment ------------------------------------------------------------


def git(root: Path, *args: str) -> str:
    try:
        return subprocess.run(["git", "-C", str(root), *args], capture_output=True, check=True, text=True).stdout.strip()
    except (OSError, subprocess.CalledProcessError) as e:
        raise EnvError(f"git {args[0]} failed in {root.name}") from e


def check_pin(root: Path) -> str:
    head = git(root, "rev-parse", "HEAD")
    if not head.startswith(PINNED_COMMIT):
        raise EnvError(f"PyKotor at {head[:9]}, pinned {PINNED_COMMIT}")
    if git(root, "status", "--porcelain", "--untracked-files=no"):
        raise EnvError(f"PyKotor checkout has modified tracked files (pinned {PINNED_COMMIT})")
    return head[:9]


def find_cli(explicit: str | None, lab: Path) -> Path:
    repo = HERE.parent.parent
    names = ["cotoroid-cli.exe", "cotoroid-cli"]
    candidates = [Path(explicit)] if explicit else []
    for base in (repo, lab / "cotoroid"):
        for profile in ("release", "debug"):
            candidates += [base / "target" / profile / n for n in names]
    for c in candidates:
        if c.is_file():
            return c
    raise EnvError("cotoroid-cli not found; build it or pass --cli")


# ---- compile ------------------------------------------------------------------


def compile_source(path: Path, include_dirs: list[Path]) -> bytes:
    from pykotor.common.misc import Game
    from pykotor.resource.formats.ncs.ncs_auto import bytes_ncs, compile_nss

    lookup = [str(path.parent), *map(str, include_dirs)]
    with redirect_stdout(io.StringIO()):  # the compiler prints progress
        return bytes(bytes_ncs(compile_nss(path.read_text(encoding="utf-8"), Game.K1, library_lookup=lookup)))


# ---- run and parse --------------------------------------------------------------


@dataclass
class Summary:
    outcome: str = ""
    result: str | None = None
    actions: dict[int, tuple[int, str]] = field(default_factory=dict)  # id -> (count, name)
    continuations: int = 0
    followed: dict[str, int] = field(default_factory=dict)


_ROW = re.compile(r"^\s+(\d+)\s+(\d+)\s+(\w+)\s*$")


def parse_output(text: str) -> Summary:
    s = Summary()
    mode = None
    for line in text.splitlines():
        line = line.rstrip()
        if line.startswith("outcome:"):
            body = line[len("outcome:") :].strip()
            if body.startswith("completed"):
                s.outcome = "completed"
                m = re.search(r"top of stack: (.*)\)$", body)
                s.result = m.group(1).strip() if m else "empty"
            elif body.startswith("aborted"):
                m = re.match(r"aborted:\s*([A-Za-z0-9_]+)", body)
                s.outcome = "aborted:" + (m.group(1) if m else "unknown")
            else:
                s.outcome = body.split()[0] if body else "unknown"
        elif line.startswith("action calls:"):
            mode = "actions"
        elif line.startswith("continuations captured:"):
            s.continuations = int(line.split(":")[1].split()[0])
            mode = "via"
        elif line.startswith("followed continuations"):
            mode = "followed"
        elif line.startswith("trace:"):
            mode = None
        elif mode == "actions":
            m = _ROW.match(line)
            if m:
                s.actions[int(m.group(2))] = (int(m.group(1)), m.group(3))
        elif mode == "followed":
            m = re.match(r"^\s+(\d+)\s+(\S.*)$", line)
            if m:
                s.followed[m.group(2).strip()] = int(m.group(1))
    return s


def run_vm(cli: Path, ncs: Path, profile: str, cwd: Path) -> Summary:
    proc = subprocess.run(
        [str(cli), "ncs", "run", "--profile", profile, str(ncs), "--follow", "2"],
        capture_output=True,
        check=False,
        cwd=str(cwd),
        timeout=300,
    )
    if proc.returncode != 0:
        first = (proc.stderr.decode("utf-8", "replace").strip().splitlines() or ["no message"])[0][:160]
        raise EnvError(f"cotoroid-cli ncs run exited {proc.returncode}: {first}")
    summary = parse_output(proc.stdout.decode("utf-8", "replace"))
    if not summary.outcome:
        raise EnvError("cotoroid-cli ncs run printed no outcome line")
    return summary


# ---- expected -------------------------------------------------------------------


def parse_expected(text: str) -> Summary:
    s = Summary()
    for n, raw in enumerate(text.splitlines(), 1):
        line = raw.split("#", 1)[0].strip()
        if not line:
            continue
        key, _, val = line.partition(":")
        key, val = key.strip(), val.strip()
        if key == "outcome":
            s.outcome = val
        elif key == "result":
            s.result = val
        elif key == "action":
            parts = val.split()
            if len(parts) not in (2, 3) or not parts[0].isdigit() or not parts[1].isdigit():
                raise ValueError(f"line {n}: action needs '<id> <count> [name]'")
            s.actions[int(parts[0])] = (int(parts[1]), parts[2] if len(parts) == 3 else "")
        elif key == "continuations":
            s.continuations = int(val)
        elif key == "followed":
            outcome, _, count = val.rpartition(" ")
            if not outcome or not count.isdigit():
                raise ValueError(f"line {n}: followed needs '<outcome> <count>'")
            s.followed[outcome.strip()] = int(count)
        else:
            raise ValueError(f"line {n}: unknown key {key!r}")
    if not s.outcome:
        raise ValueError("no 'outcome:' line")
    if s.outcome == "completed" and s.result is None:
        raise ValueError("outcome completed needs a 'result:' line")
    return s


def diff(expected: Summary, got: Summary) -> list[str]:
    out = []
    if expected.outcome != got.outcome:
        out.append(f"outcome expected={expected.outcome} got={got.outcome}")
    if expected.outcome == "completed" and expected.result != got.result:
        out.append(f"result expected={expected.result} got={got.result}")
    for rid in sorted(set(expected.actions) | set(got.actions)):
        e, g = expected.actions.get(rid), got.actions.get(rid)
        if e is None or g is None or e[0] != g[0] or (e[1] and e[1] != g[1]):
            out.append(f"action {rid} expected={_fmt(e)} got={_fmt(g)}")
    if expected.continuations != got.continuations:
        out.append(f"continuations expected={expected.continuations} got={got.continuations}")
    if expected.followed != got.followed:
        out.append(f"followed expected={expected.followed or 'none'} got={got.followed or 'none'}")
    return out


def _fmt(a: tuple[int, str] | None) -> str:
    return "absent" if a is None else f"{a[0]} {a[1]}".strip()


def render(s: Summary) -> str:
    lines = [f"outcome: {s.outcome}"]
    if s.result is not None:
        lines.append(f"result: {s.result}")
    lines += [f"action: {rid} {c} {name}" for rid, (c, name) in sorted(s.actions.items())]
    lines.append(f"continuations: {s.continuations}")
    lines += [f"followed: {o} {c}" for o, c in sorted(s.followed.items())]
    return "\n".join(lines)


# ---- driver -----------------------------------------------------------------------


def check_one(src: Path, args, cli: Path | None, lab: Path) -> int:
    tag = src.stem
    inc = [Path(d) for d in args.include_dir]
    findings = probe_lint.lint_file(src, inc)
    problems = findings.violations()
    print(
        f"probe {tag}: lint files={len(findings.files)} prototypes={len(findings.prototypes)} "
        f"default_branches={len(findings.defaults)} unresolved_includes={len(findings.unresolved_includes)}"
    )
    if problems:
        for p in problems:
            print(f"probe {tag}: LINT refused: {p}")
        for name, ln in findings.prototypes:
            print(f"  prototype {name}:{ln}")
        for name, ln in findings.defaults:
            print(f"  default {name}:{ln}")
        return EXIT_LINT
    if args.lint_only:
        print(f"probe {tag}: LINT ok")
        return EXIT_PASS

    exp_path = Path(args.expected) if args.expected else src.with_suffix(".expected")
    expected = None
    if not args.show:
        if not exp_path.is_file():
            print(f"probe {tag}: FAIL no .expected file ({exp_path.name})")
            return EXIT_FAIL
        try:
            expected = parse_expected(exp_path.read_text(encoding="utf-8"))
        except ValueError as e:
            print(f"probe {tag}: FAIL bad .expected: {e}")
            return EXIT_FAIL

    try:
        ncs_bytes = compile_source(src, inc)
    except BaseException as e:  # noqa: BLE001 - the compiler raises many types
        first = (str(e).strip().splitlines() or [""])[0][:120]
        print(f"probe {tag}: COMPILE failed: {type(e).__name__}: {first}")
        return EXIT_COMPILE
    out_dir = Path(args.out_dir) if args.out_dir else Path(tempfile.gettempdir()) / "cotoroid-probe"
    out_dir.mkdir(parents=True, exist_ok=True)
    ncs = out_dir / f"{tag}.ncs"
    ncs.write_bytes(ncs_bytes)
    print(f"probe {tag}: compiled bytes={len(ncs_bytes)}")

    assert cli is not None
    got = run_vm(cli, ncs, args.profile, HERE.parent.parent)
    if args.show:
        print(render(got))
        return EXIT_PASS
    mismatches = diff(expected, got)
    if mismatches:
        print(f"probe {tag}: FAIL {len(mismatches)} mismatch(es)")
        for m in mismatches:
            print(f"  {m}")
        return EXIT_FAIL
    print(
        f"probe {tag}: PASS outcome={got.outcome} result={got.result} "
        f"actions={sum(c for c, _ in got.actions.values())} routines={len(got.actions)} "
        f"continuations={got.continuations}"
    )
    return EXIT_PASS


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("source", nargs="+", help="NSS source(s); each needs a .expected file next to it")
    ap.add_argument("--pykotor", help="path to <lab>/tools/PyKotor-openkotor")
    ap.add_argument("--cli", help="path to cotoroid-cli (default: the repo's or the lab's target/)")
    ap.add_argument("--profile", default="k1-patched", help="content profile for the VM run (default k1-patched)")
    ap.add_argument("--include-dir", action="append", default=[], help="extra #include directory (repeatable)")
    ap.add_argument("--expected", help="expected file (single source only; default: next to the source)")
    ap.add_argument("--out-dir", help="where compiled .ncs go (default: the system temp folder, cotoroid-probe)")
    ap.add_argument("--lint-only", action="store_true", help="lint and stop (no PyKotor, no VM)")
    ap.add_argument("--show", action="store_true", help="print the observed summary instead of comparing (debugging)")
    args = ap.parse_args()
    if args.expected and len(args.source) != 1:
        ap.error("--expected needs exactly one source")

    worst = EXIT_PASS
    cli = None
    lab = Path(".")
    if not args.lint_only:
        try:
            root = find_pykotor(args.pykotor)
            lab = root.parent.parent
            prepare(root)
            head = check_pin(root)
            cli = find_cli(args.cli, lab)
        except (EnvError, SystemExit) as e:
            print(f"probe: ENV {e}")
            return EXIT_ENV
        print(f"probe: pykotor {head} (pinned {PINNED_COMMIT}), vm {cli.name}")
    for s in args.source:
        try:
            code = check_one(Path(s), args, cli, lab)
        except EnvError as e:
            print(f"probe {Path(s).stem}: ENV {e}")
            code = EXIT_ENV
        worst = max(worst, code)
    return worst


if __name__ == "__main__":
    sys.exit(main())
