#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Inner-loop test run: only the tests a change can affect, and not the slow
# ones that need Godot or the private game install (nextest profile `quick`).
#
#   tooling/quick-test.sh [base-ref]     # base-ref defaults to main
#
# "Affected" is every crate that changed since the merge base with <base-ref>
# (committed, staged or not) plus everything that depends on it. A change to a
# manifest, the lockfile, the toolchain or the lint/deny/nextest config can
# affect any crate, so those run the whole quick profile. This is not the merge
# gate: run the full gates in AGENTS.md before merging.
set -euo pipefail

base_ref="${1:-main}"
base="$(git merge-base HEAD "$base_ref")"
changed="$(git diff --name-only "$base"; git ls-files --others --exclude-standard)"

if [ -z "$changed" ]; then
    echo "quick-test: no changes since $base_ref; nothing to run"
    exit 0
fi

if printf '%s\n' "$changed" | grep -Eq '(^|/)Cargo\.(toml|lock)$|^rust-toolchain\.toml$|^(clippy|deny)\.toml$|^\.config/'; then
    echo "quick-test: workspace config changed; running the whole quick profile"
    exec cargo nextest run --workspace --profile quick
fi

# crates/<name>/... and apps/<name>/... are packages of the same name.
crates="$(printf '%s\n' "$changed" | sed -nE 's#^(crates|apps)/([^/]+)/.*#\2#p' | sort -u)"

# Anything outside the crates that is not documentation, a prompt, a script or
# the Godot project (whose tests the quick profile skips) may still feed a
# test, e.g. tests/ fixtures and specs/, so it runs the whole quick profile.
other="$(printf '%s\n' "$changed" | grep -Ev '^(crates|apps|docs|prompts|tooling|frontends)/|\.md$' || true)"
if [ -n "$other" ]; then
    echo "quick-test: non-crate files changed; running the whole quick profile"
    exec cargo nextest run --workspace --profile quick
fi

if [ -z "$crates" ]; then
    echo "quick-test: no crate changed (docs or scripts only); nothing to run"
    exit 0
fi

filter="$(printf '%s\n' "$crates" | sed -E 's#.*#rdeps(&)#' | paste -sd'|' - | sed 's#|# | #g')"
echo "quick-test: $filter"
exec cargo nextest run --workspace --profile quick -E "$filter"
