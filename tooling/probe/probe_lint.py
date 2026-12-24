# SPDX-License-Identifier: GPL-3.0-or-later
"""Lint rules for section B probe scripts (standard library only).

The rules are the ones in ``specs/probe-scripts.md``:

* at most ``MAX_PROTOTYPES`` function prototypes in the whole program (the
  source and every ``#include`` that resolves to a file) until the
  forward-declaration fix is in the pinned compiler build;
* no ``default:`` branch of a ``switch`` (``MAX_DEFAULT_BRANCHES`` = 0); both
  compiler builds leave a stray stack cell when the default branch runs.

Both limits are constants so that lifting a rule is a one-line change here and
in the spec. The lint works on text: comments and string literals are blanked
first (newlines kept, so line numbers stay right), then top-level
declarations of the form ``type name(params);`` are counted.
"""

from __future__ import annotations

import re
from dataclasses import dataclass, field
from pathlib import Path

# None: no limit. The forward-declaration fix (OpenKotOR/PyKotor#353) is in the pinned build.
# Set a number again only if a pinned build regresses.
MAX_PROTOTYPES: int | None = None
MAX_DEFAULT_BRANCHES = 0

_TYPES = r"(?:void|int|float|string|object|vector|location|effect|event|talent|action|itemproperty|struct\s+\w+)"
# One level of nested parentheses is enough for default arguments such as ``vector v = Vector()``.
_PARAMS = r"\((?:[^;{}()]|\([^;{}()]*\))*\)"
_PROTOTYPE = re.compile(rf"(?<![\w]){_TYPES}\s+\w+\s*{_PARAMS}\s*;")
_DEFAULT = re.compile(r"(?<![\w])default\s*:")
_INCLUDE = re.compile(r'^\s*#\s*include\s+"([^"]+)"', re.MULTILINE)


def strip_noise(src: str) -> str:
    """Blank comments and string literals, keeping length and newlines."""
    out: list[str] = []
    i, n = 0, len(src)
    while i < n:
        c = src[i]
        if c == "/" and src.startswith("//", i):
            j = src.find("\n", i)
            j = n if j < 0 else j
            out.append(" " * (j - i))
            i = j
        elif c == "/" and src.startswith("/*", i):
            j = src.find("*/", i + 2)
            j = n if j < 0 else j + 2
            out.append("".join(ch if ch == "\n" else " " for ch in src[i:j]))
            i = j
        elif c == '"':
            j = i + 1
            while j < n and src[j] != '"' and src[j] != "\n":
                j += 2 if src[j] == "\\" else 1
            closed = j < n and src[j] == '"'
            j = j + 1 if closed else j
            out.append(('"' + " " * (j - i - 2) + '"') if closed else " " * (j - i))
            i = j
        else:
            out.append(c)
            i += 1
    return "".join(out)


def _line_of(text: str, pos: int) -> int:
    return text.count("\n", 0, pos) + 1


def _depths(clean: str) -> list[int]:
    """Brace depth in front of every character."""
    depth, out = 0, []
    for ch in clean:
        out.append(depth)
        if ch == "{":
            depth += 1
        elif ch == "}":
            depth = max(depth - 1, 0)
    return out


def find_prototypes(clean: str) -> list[int]:
    """Line numbers of top-level function prototypes in comment-free text."""
    depth = _depths(clean)
    return [_line_of(clean, m.start()) for m in _PROTOTYPE.finditer(clean) if depth[m.start()] == 0]


def find_default_branches(clean: str) -> list[int]:
    """Line numbers of ``default:`` labels in comment-free text."""
    return [_line_of(clean, m.start()) for m in _DEFAULT.finditer(clean)]


@dataclass
class Findings:
    files: list[str] = field(default_factory=list)
    prototypes: list[tuple[str, int]] = field(default_factory=list)
    defaults: list[tuple[str, int]] = field(default_factory=list)
    unresolved_includes: list[str] = field(default_factory=list)

    def violations(self) -> list[str]:
        out = []
        if MAX_PROTOTYPES is not None and len(self.prototypes) > MAX_PROTOTYPES:
            out.append(f"prototypes={len(self.prototypes)} limit={MAX_PROTOTYPES}")
        if len(self.defaults) > MAX_DEFAULT_BRANCHES:
            out.append(f"default_branches={len(self.defaults)} limit={MAX_DEFAULT_BRANCHES}")
        return out


def lint_text(name: str, src: str, findings: Findings) -> str:
    """Lint one file's text into ``findings``; return its comment-free text."""
    clean = strip_noise(src)
    findings.files.append(name)
    findings.prototypes += [(name, ln) for ln in find_prototypes(clean)]
    findings.defaults += [(name, ln) for ln in find_default_branches(clean)]
    return clean


def lint_file(path: Path, include_dirs: list[Path] | None = None) -> Findings:
    """Lint ``path`` and every include that resolves to a ``.nss`` file.

    Includes are looked up next to the including file and in ``include_dirs``;
    one that does not resolve (``nwscript``, which the compiler provides) is
    recorded and skipped.
    """
    findings = Findings()
    dirs = [*(include_dirs or [])]
    seen: set[Path] = set()

    def visit(p: Path) -> None:
        rp = p.resolve()
        if rp in seen:
            return
        seen.add(rp)
        src = p.read_text(encoding="utf-8", errors="replace")
        lint_text(p.name, src, findings)
        for m in _INCLUDE.finditer(clean_keep_strings(src)):
            stem = m.group(1)
            for d in [p.parent, *dirs]:
                cand = d / (stem if stem.lower().endswith(".nss") else stem + ".nss")
                if cand.is_file():
                    visit(cand)
                    break
            else:
                findings.unresolved_includes.append(stem)

    visit(path)
    return findings


def clean_keep_strings(src: str) -> str:
    """Blank comments only (include names live in string literals)."""
    out: list[str] = []
    i, n = 0, len(src)
    while i < n:
        if src.startswith("//", i):
            j = src.find("\n", i)
            j = n if j < 0 else j
            out.append(" " * (j - i))
            i = j
        elif src.startswith("/*", i):
            j = src.find("*/", i + 2)
            j = n if j < 0 else j + 2
            out.append("".join(ch if ch == "\n" else " " for ch in src[i:j]))
            i = j
        else:
            out.append(src[i])
            i += 1
    return "".join(out)
