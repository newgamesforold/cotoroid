#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Tests tooling/gate-plan.sh on a throwaway repository, without touching this
# one.
#
#   tooling/gate-plan-test.sh
set -euo pipefail

script="$(cd "$(dirname "$0")" && pwd)/gate-plan.sh"
root="$(mktemp -d)"
trap 'rm -rf "$root"' EXIT

git init -q -b main "$root"
cd "$root"
git config user.name test
git config user.email test@example.invalid
git config core.hooksPath "$root/no-hooks"
git config core.autocrlf false
mkdir -p crates/cotoroid-core/src docs
echo one >crates/cotoroid-core/src/old.rs
echo one >docs/a.md
git add .
git commit -q -m one

failed=0
expect() { # name, expected line
    local got
    got="$("$script")"
    if [ "$got" = "$2" ]; then
        echo "ok: $1"
    else
        echo "FAIL: $1: expected '$2', got '$got'"
        failed=1
    fi
}
# One branch per case: the files named, committed on top of main.
case_of() { # name, expected line, file...
    local name="$1" want="$2" f
    shift 2
    git checkout -q -B case main
    for f in "$@"; do
        mkdir -p "$(dirname "$f")"
        echo two >>"$f"
    done
    git add .
    git commit -q -m case
    expect "$name" "$want"
}

expect "nothing changed is full" "full"
case_of "documents" "text" docs/a.md specs/x.md CHANGELOG.md prompts/p.md # pointer-scan: allow
case_of "a script no test reads" "text" tooling/frame-bench.sh
case_of "the gate itself" "full" tooling/merge-gate.sh docs/a.md
case_of "Godot files" "frontend" frontends/godot/scripts/a.gd docs/a.md
case_of "the Siloxide frontend, its manifest and lockfile too" "text" \
    frontends/siloxide/src/a.rs frontends/siloxide/Cargo.toml frontends/siloxide/Cargo.lock docs/a.md
case_of "a crate and the Siloxide frontend" "crates cotoroid-mods" \
    crates/cotoroid-mods/src/a.rs frontends/siloxide/src/a.rs
case_of "one crate" "crates cotoroid-mods" crates/cotoroid-mods/src/a.rs docs/a.md
case_of "a crate's own text file" "crates cotoroid-mods" crates/cotoroid-mods/README.md
case_of "two crates, an app among them" "crates cotoroid-cli cotoroid-core" \
    crates/cotoroid-core/src/a.rs crates/cotoroid-core/tests/b.rs apps/cotoroid-cli/src/a.rs
case_of "a crate and Godot files" "crates cotoroid-assets cotoroid-godot cotoroid-mods" \
    crates/cotoroid-mods/src/a.rs frontends/godot/a.gd
case_of "a crate's manifest" "full" crates/cotoroid-mods/Cargo.toml
case_of "the lockfile" "full" Cargo.lock
case_of "test settings" "full" .config/nextest.toml
case_of "embedded content" "full" content/cotoroid-fixes/k1/fixes.toml docs/a.md
case_of "an unknown place" "full" somewhere/new.txt
case_of "a name that is not ASCII" "text" "docs/é.md"

git checkout -q -B case main
git mv crates/cotoroid-core/src/old.rs docs/old.md
git commit -q -m moved
expect "a file moved out of a crate" "crates cotoroid-core"

git checkout -q -B case main
echo two >>docs/a.md
expect "an uncommitted change" "text"
mkdir -p crates/cotoroid-rules/src
echo new >crates/cotoroid-rules/src/new.rs
expect "an untracked file" "crates cotoroid-rules"
git clean -qfd
git checkout -q -- .

# Work that reached main meanwhile is not this branch's change.
git checkout -q -B case main
echo two >>docs/a.md
git commit -q -am text
git checkout -q main
echo two >>crates/cotoroid-core/src/old.rs
git commit -q -am core
git checkout -q case
expect "main moved on" "text"

exit "$failed"
