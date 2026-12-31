#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
#
# The merge gate (AGENTS.md, "Quality gates"), with every step's full output
# kept: run it from the checkout to merge, before merging into main.
#
#   tooling/merge-gate.sh           # the type of gate this branch needs
#   tooling/merge-gate.sh --full    # every step and every test
#
# The type comes from the files changed since main (tooling/gate-plan.sh):
#
#   text      fmt, deny, hakari and the leak check; builds no test, takes no lock.
#             Also for the Siloxide frontend, which is outside the workspace: no
#             gate runs its tests, and one with changes there says so at the end
#   frontend  no clippy; the tests of the Godot project (the crates
#             cotoroid-godot and cotoroid-assets) and cotoroid-conformance
#   crates    every step, with the tests of the changed crates, of everything
#             that depends on them and of cotoroid-conformance; the tests of
#             cotoroid-core only when it is one of those
#   full      everything: a manifest, the lockfile, settings, embedded content,
#             the gate itself or a path the plan does not know, and any gate on
#             main itself
#
# Each step writes its whole output to a log under
# <main checkout>/target/merge-gate/<branch>-<time>/, or under
# <lab>/private/logs/merge-gate/ when a lab is configured (KOTOR_LAB_ROOT or
# `lab_root` in config/local.paths.toml; tooling/lab-root.sh), and this script
# prints one line per step. A failed step's log is never cut short, and a test
# failure is also kept as nextest's JUnit report (junit.xml in the same folder,
# with each failing test's own output). Read the logs there instead of piping
# the gate through `tail` or `grep`, which once lost the only output of a flaky
# Godot smoke. Exit status: 0 when every step passed, 1 otherwise. All steps run
# even after one fails.
#
# One gate runs at a time per checkout. Gates of parallel sessions share the
# machine's cores, and the Godot smokes slow down several-fold and time out when
# two or three gates overlap (one gate alone took 7 min, the same
# suite next to two others 21 min with four Godot timeouts). A second gate waits
# for the first, saying whose it is. The lock is the folder .lock beside the
# logs, shared by every worktree of the checkout; one left by a gate that no longer runs is
# taken over. MERGE_GATE_LOCK=0 skips the lock.
#
# In a new worktree the gate first waits for the warm-up builds
# (tooling/warm-start.sh), before it takes the lock, so that other gates can run
# meanwhile. The warm-ups of other worktrees start no build while a gate runs.
#
# The steps that build nothing (fmt, deny, hakari) run alongside the others, and
# their lines are printed as they are ready. The Godot extension is built with
# the tests (step test-build; godot-dll after it makes sure), so the compilers of
# both run side by side and the Godot tests skip their own
# `cargo build -p cotoroid-godot` (COTOROID_GODOT_PREBUILT).
#
# The gate compiles our crates without optimisation (opt_level below), but for
# the seldom changed ones that Cargo.toml keeps at level 1. The
# tests then run some 15-30 s longer, but a change to cotoroid-core builds in
# 23-78 s instead of 160-310 s: whole gates on a merge that touched 17 files
# took 218 and 241 s where they took 419 and 445 s. Only this
# script does so; the game, the CLI and a session's own builds stay optimised
# (`[profile.dev]` in Cargo.toml).
# The gate's Godot extension would make the game slow, and it lies where the
# game loads it from, so it is removed at the end: the next
# `cargo build -p cotoroid-godot` there makes the optimised one. In the main
# checkout, where the game is played, the gate builds that one itself.
#
# The tests of cotoroid-core run in one process per test binary beside the
# others (tooling/core-tests.py); nextest, a process per test, runs the rest.
# So core's failures are in core-tests.log, not in junit.xml.
set -uo pipefail

want_full=0
case "${1:-}" in
    "") ;;
    --full) want_full=1 ;;
    *)
        echo "usage: tooling/merge-gate.sh [--full]" >&2
        exit 2
        ;;
esac

top="$(git rev-parse --show-toplevel)" || exit 1
cd "$top" || exit 1
common="$(git rev-parse --path-format=absolute --git-common-dir)"
main_checkout="$(dirname "$common")"
# shellcheck source=tooling/lab-root.sh
. "$top/tooling/lab-root.sh"
# shellcheck source=tooling/warm-start.sh
. "$top/tooling/warm-start.sh"
lab="$(configured_lab_root "$main_checkout")" || lab=""
gate_root="$(merge_gate_folder "$main_checkout")"
branch="$(git rev-parse --abbrev-ref HEAD | tr '/' '-')"
logs="$gate_root/$branch-$(date +%Y%m%d-%H%M%S)"
mkdir -p "$logs" || exit 1

lock="$gate_root/.lock"
release_lock() {
    # Only the owner removes it.
    if [ "$(cat "$lock/owner" 2>/dev/null | head -1)" = "$$" ]; then
        rm -rf "$lock"
    fi
}
take_lock() {
    local waited=0 start=$SECONDS owner pid
    while ! mkdir "$lock" 2>/dev/null; do
        owner="$(cat "$lock/owner" 2>/dev/null)"
        pid="$(printf '%s\n' "$owner" | head -1)"
        # Missing or unreadable owner: the folder is being made or its gate
        # died between mkdir and writing the file; give it a moment, then take
        # it over. A dead owner's lock is taken over at once.
        if [ -n "$pid" ] && ! kill -0 "$pid" 2>/dev/null; then
            echo "merge gate: taking over a lock left by a gate that is gone ($(printf '%s\n' "$owner" | sed -n 2p))"
            rm -rf "$lock"
            continue
        fi
        if [ -z "$pid" ] && [ -d "$lock" ] && [ $((SECONDS - start)) -gt 30 ]; then
            rm -rf "$lock"
            continue
        fi
        if [ "$waited" -eq 0 ]; then
            echo "merge gate: waiting for the gate of $(printf '%s\n' "$owner" | sed -n 2p) to finish"
            waited=1
        fi
        sleep 5
    done
    printf '%s\n%s since %s\n' "$$" "$branch" "$(date +%H:%M:%S)" > "$lock/owner"
    trap release_lock EXIT
    trap 'exit 130' INT TERM
    if [ "$waited" -eq 1 ]; then
        echo "merge gate: waited $((SECONDS - start))s"
    fi
}
plan=full
if [ "$want_full" -eq 0 ]; then
    plan="$("$top/tooling/gate-plan.sh")" && [ -n "$plan" ] || {
        echo "merge gate: the changed files could not be read; running everything"
        plan=full
    }
fi
type="${plan%% *}"
if [ "$type" != text ]; then
    wait_for_warm_start "$top"
fi
if [ "$type" != text ] && [ "${MERGE_GATE_LOCK:-1}" != "0" ]; then
    take_lock
fi

# Which tests: a nextest filter for all crates but cotoroid-core, and whether
# cotoroid-core's own run.
core=1
tests='not package(cotoroid-core)'
case "$type" in
    frontend)
        changed_crates=""
        core=0
        tests='package(cotoroid-godot) | package(cotoroid-assets) | package(cotoroid-conformance)'
        ;;
    crates) changed_crates="${plan#* }" ;;
    *) changed_crates="" ;;
esac
if [ -n "$changed_crates" ]; then
    tests='package(cotoroid-conformance)'
    core_deps="$(cargo tree -p cotoroid-core -e normal,build,dev --prefix none --format '{p}')" ||
        core_deps=""
    core_deps="$(printf '%s\n' "$core_deps" | cut -d' ' -f1)"
    # Without cargo's answer, cotoroid-core's tests run.
    [ -z "$core_deps" ] || core=0
    for crate in $changed_crates; do
        tests="$tests | rdeps($crate)"
        if printf '%s\n' "$core_deps" | grep -Fxq "$crate"; then
            core=1
        fi
    done
    tests="($tests) & not package(cotoroid-core)"
fi

# The gate's own optimisation level for our crates; MERGE_GATE_OPT_LEVEL=1 is
# the level of every other build.
opt_level="${MERGE_GATE_OPT_LEVEL:-0}"
target="${CARGO_TARGET_DIR:-$top/target}"
drop_unoptimised_library() {
    [ "$opt_level" = 0 ] || return 0
    unset CARGO_PROFILE_DEV_OPT_LEVEL
    rm -f "$target"/debug/{,deps/}{cotoroid_godot.dll,libcotoroid_godot.so}
    if [ "$(dirname "$common")" = "$top" ]; then
        echo "merge gate: building the game's optimised library again"
        cargo build -p cotoroid-godot > "$logs/game-dll.log" 2>&1 ||
            echo "merge gate: that build FAILED; run cargo build -p cotoroid-godot ($logs/game-dll.log)"
    fi
}

failed=0
step() {
    local name="$1"
    shift
    local start=$SECONDS
    if "$@" > "$logs/$name.log" 2>&1; then
        printf 'PASS  %-11s %4ss\n' "$name" "$((SECONDS - start))"
    else
        printf 'FAIL  %-11s %4ss  %s\n' "$name" "$((SECONDS - start))" "$logs/$name.log"
        return 1
    fi
}

# A dry run exits 0 even when it would change something, so it passes only
# when it has nothing to do.
hakari_deps() {
    local out
    out="$(cargo hakari manage-deps --dry-run 2>&1)" || { echo "$out"; return 1; }
    echo "$out"
    [ "$(echo "$out" | grep -v 'no operations to perform' | grep -c .)" -eq 0 ]
}
# The steps that build nothing, one after another beside the others. Their
# PASS/FAIL lines wait in $logs/side.lines, and a failure sets $logs/side.failed.
side_steps() {
    local bad=0
    step fmt cargo fmt --all -- --check || bad=1
    step deny cargo deny check || bad=1
    step hakari cargo hakari generate --diff || bad=1
    step hakari-deps hakari_deps || bad=1
    [ "$bad" -eq 0 ] || touch "$logs/side.failed"
}
side_shown=0
# Prints the lines that came since the last call.
show_side_steps() {
    local lines
    lines="$(wc -l < "$logs/side.lines")"
    [ "$lines" -gt "$side_shown" ] || return 0
    head -n "$lines" "$logs/side.lines" | tail -n "+$((side_shown + 1))"
    side_shown=$lines
}

echo "merge gate: $(git rev-parse --short HEAD) on $branch; logs in $logs"
echo "merge gate: type $plan"
side_steps > "$logs/side.lines" 2>&1 &
side=$!
case "$type" in
    full | crates) step clippy cargo clippy --workspace --all-targets -- -D warnings || failed=1 ;;
esac
show_side_steps

# Whether the tests find Godot (find_godot in the tests' common/mod.rs). Without it
# the tests that start it skip themselves and count as passed.
godot_found() {
    if [ -n "${GODOT_BIN:-}" ]; then
        [ -f "$GODOT_BIN" ] || command -v "$GODOT_BIN" > /dev/null
        return
    fi
    if [ -n "${lab:-}" ] && [ -n "$(find "$lab/tools/godot" -type f -iname 'godot*' -print -quit 2>/dev/null)" ]; then
        return 0
    fi
    command -v godot4 > /dev/null || command -v godot > /dev/null
}

# Builds and tests, for every type but text. (The text type's leak check uses the
# optimised CLI, which the pre-commit hook has built already.)
run_tests() {
    export CARGO_PROFILE_DEV_OPT_LEVEL="$opt_level"
    trap 'drop_unoptimised_library; release_lock' EXIT
    # Everything is built first, so that neither test step waits for the other's
    # build. This builds the Godot extension too, beside the tests; the step after
    # it finds nothing left to do, or shows why the extension does not build.
    step test-build cargo nextest run --workspace --no-run || failed=1
    if step godot-dll cargo build -p cotoroid-godot; then
        export COTOROID_GODOT_PREBUILT=1
    else
        failed=1
    fi
    show_side_steps
    junit="$target/nextest/default/junit.xml"
    rm -f "$junit"
    # WORKAROUND for a race in Godot at start, to go when Godot is fixed: the
    # Godot tests start Godot again after Godot's own start-up crash, and say so here.
    export COTOROID_GODOT_START_CRASH_LOG="$logs/godot-start-crashes.log"
    local core_run=""
    if [ "$core" -eq 1 ]; then
        step core-tests uv run --quiet tooling/core-tests.py > "$logs/core.line" &
        core_run=$!
    fi
    step nextest cargo nextest run --workspace --no-fail-fast -E "$tests" || failed=1
    if [ -n "$core_run" ]; then
        wait "$core_run" || failed=1
        cat "$logs/core.line"
        rm -f "$logs/core.line"
    fi
    if [ "$core" -eq 1 ] && grep -Eq '^(test .* FAILED|BINARY FAILED)' "$logs/core-tests.log"; then
        echo "  failed core tests (full output in core-tests.log):"
        grep -E '^(test .* FAILED|BINARY FAILED)' "$logs/core-tests.log" | sed 's/^/    /'
    fi
    [ -f "$junit" ] && cp "$junit" "$logs/junit.xml"
    if grep -Eq '^\s+(FAIL|TIMEOUT|SIGSEGV|SIGABRT|ABORT|LEAK)' "$logs/nextest.log"; then
        echo "  failed tests (full output in nextest.log and junit.xml):"
        grep -E '^\s+(FAIL|TIMEOUT|SIGSEGV|SIGABRT|ABORT|LEAK) ' "$logs/nextest.log" | sort -u | sed 's/^ */    /'
    fi
    # The workaround's own tests (start_crash::) write made-up ones.
    crashes="$(grep -vc '^start_crash::' "$COTOROID_GODOT_START_CRASH_LOG" 2>/dev/null)"
    if [ "${crashes:-0}" -gt 0 ]; then
        echo "  workaround used: Godot died of its own start-up race $crashes time(s) (godot-start-crashes.log)"
    fi
}
if [ "$type" != text ]; then
    run_tests
fi
step leak cargo run -q -p cotoroid-cli -- leak-check || failed=1
wait "$side"
show_side_steps
rm -f "$logs/side.lines"
if [ -f "$logs/side.failed" ]; then
    rm -f "$logs/side.failed"
    failed=1
fi

if [ "$type" != text ] && ! godot_found; then
    echo "merge gate: NOT RUN: the tests that start Godot skipped themselves, for Godot was not found (set GODOT_BIN)"
fi
if [ -n "$(git diff --name-only "$(git merge-base HEAD main)" -- frontends/siloxide
    git ls-files --others --exclude-standard -- frontends/siloxide)" ]; then
    echo "merge gate: NOT RUN: the tests of the Siloxide frontend, which this branch changes (in frontends/siloxide: cargo clippy --all-targets -- -D warnings; cargo test)"
fi
if [ "$failed" -eq 0 ]; then
    echo "merge gate: PASS (type $type)"
else
    echo "merge gate: FAIL (logs in $logs)"
fi
exit "$failed"
