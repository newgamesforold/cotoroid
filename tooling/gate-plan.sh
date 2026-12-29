#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Names the type of merge gate a branch needs, from the files it changes.
#
#   tooling/gate-plan.sh [base-ref]     # base-ref defaults to main
#
# Prints one line, `<type> [crate...]`:
#
#   text                 documentation, prompts and scripts no test reads, and the
#                        Siloxide frontend, whose own tests the gate does not run
#   frontend             Godot project files as well, but no Rust
#   crates <crate>...    Rust sources of these crates (and maybe the above)
#   full                 anything else, or nothing changed (a gate on main)
#
# "Changed" is everything since the merge base with <base-ref>: committed,
# staged, unstaged or untracked. A path no rule below names makes the gate
# full, so a new kind of file is never skipped by accident. Before adding a path
# to the text type, check that no test or include_str! reads it.
# Used by tooling/merge-gate.sh; tested by tooling/gate-plan-test.sh.
set -euo pipefail

base_ref="${1:-main}"
cd "$(git rev-parse --show-toplevel)"
base="$(git merge-base HEAD "$base_ref")"
# Without rename detection a moved file counts at its old and its new place.
changed="$(git -c core.quotePath=false diff --no-renames --name-only "$base"
    git -c core.quotePath=false ls-files --others --exclude-standard)"

full=0
frontend=0
crates=""
[ -n "$changed" ] || full=1
while IFS= read -r file; do
    case "$file" in
        "") ;;
        # Outside the workspace, with tests of its own that the gate does not run
        # (ADR-0070), and no test of the workspace reads it. The gate says so.
        frontends/siloxide/*) ;;
        Cargo.toml | */Cargo.toml | */build.rs) full=1 ;;
        crates/*/* | apps/*/*)
            crate="${file#*/}"
            crates="$crates ${crate%%/*}"
            ;;
        frontends/godot/*) frontend=1 ;;
        # The gate itself.
        tooling/merge-gate.sh | tooling/gate-plan.sh | tooling/core-tests.py | tooling/lab-root.sh | tooling/warm-start.sh) full=1 ;;
        docs/* | prompts/* | tooling/* | specs/*.md | .github/*) ;; # pointer-scan: allow
        AGENTS.md | CHANGELOG.md | CONTRIBUTING.md | README.md | LICENSE) ;;
        *) full=1 ;;
    esac
done <<<"$changed"

if [ "$full" -eq 1 ]; then
    echo full
elif [ -n "$crates" ]; then
    # The Godot project's tests are in these two crates.
    [ "$frontend" -eq 0 ] || crates="$crates cotoroid-godot cotoroid-assets"
    # shellcheck disable=SC2086
    echo "crates $(printf '%s\n' $crates | sort -u | paste -sd' ' -)"
elif [ "$frontend" -eq 1 ]; then
    echo frontend
else
    echo text
fi
