# shellcheck shell=bash
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Sourced by tooling/merge-gate.sh: waits for a worktree's warm-up builds.
#
# tooling/new-worktree.sh builds a new worktree in the background and, as its
# last step, deletes the Godot library and builds it again. Tests that run at
# that moment cannot load it: every Godot test left fails at once. The warm-up
# keeps its process ID in target/warm-start.pid while it runs.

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
