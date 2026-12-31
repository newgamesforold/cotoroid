# shellcheck shell=bash
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Sourced by tooling/new-worktree.sh, whose background builds are here, and by
# tooling/merge-gate.sh, which waits for them.
#
# The last step of a warm-up deletes the Godot library and builds it again. Tests
# that run at that moment cannot load it: every Godot test left fails at once. The
# warm-up keeps its process ID in target/warm-start.pid while it runs.
#
# The other way round, a warm-up keeps out of the way of the gates of other
# worktrees: a gate's tests took two to three times as long beside one. Every step
# runs at a lower priority, and none starts while a gate holds the lock. The gate
# of the warm-up's own worktree waits for it without the lock, so neither waits
# for the other for good.

# warm_start_step <gate lock> <command...>: the command at a lower priority, once
# no gate runs. A lock left by a gate that is gone does not count, also when
# another process has its ID by now.
warm_start_step() {
    local lock="$1" pid waited=0 start=$SECONDS
    shift
    while pid="$(head -1 "$lock/owner" 2>/dev/null)" && [ -n "$pid" ] &&
        tr '\0' ' ' 2>/dev/null <"/proc/$pid/cmdline" | grep -q 'merge-gate'; do
        if [ "$waited" -eq 0 ]; then
            echo "warm start: waiting for a merge gate to finish"
            waited=1
        fi
        sleep 2
    done
    if [ "$waited" -eq 1 ]; then
        echo "warm start: waited $((SECONDS - start))s"
    fi
    nice -n 10 "$@"
}

# run_warm_start <gate lock> <workspace|siloxide>: the builds, in the current
# folder. tooling/new-worktree.sh says what they are for.
run_warm_start() {
    local lock="$1" kind="$2"
    echo "$$" >target/warm-start.pid
    trap 'rm -f target/warm-start.pid' EXIT
    if [ "$kind" = siloxide ]; then
        warm_start_step "$lock" cargo build -p cotoroid-cli
        return 0
    fi
    warm_start_step "$lock" cargo nextest run --workspace --no-run
    warm_start_step "$lock" cargo clippy --workspace --all-targets -- -D warnings
    CARGO_PROFILE_DEV_OPT_LEVEL=0 warm_start_step "$lock" cargo nextest run --workspace --no-run
    rm -f target/debug/{,deps/}{cotoroid_godot.dll,libcotoroid_godot.so}
    warm_start_step "$lock" cargo build -p cotoroid-godot
    return 0
}

# wait_for_warm_start <checkout>: returns once no warm-up runs there. A file
# left by a warm-up that was killed does not count, also when another process
# has its ID by now: the command line has to be the warm-up's.
wait_for_warm_start() {
    local file="$1/target/warm-start.pid" pid start=$SECONDS waited=0
    while pid="$(cat "$file" 2>/dev/null)" && [ -n "$pid" ] &&
        tr '\0' ' ' 2>/dev/null <"/proc/$pid/cmdline" | grep -q 'warm start: done'; do
        if [ "$waited" -eq 0 ]; then
            echo "merge gate: waiting for this worktree's warm-up builds to finish (target/warm-start.log)"
            waited=1
        fi
        sleep 2
    done
    if [ "$waited" -eq 1 ]; then
        echo "merge gate: waited $((SECONDS - start))s for the warm-up"
    fi
}
