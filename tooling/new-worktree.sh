#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Makes a session worktree that is warm by the time the session first builds.
#
#   tooling/new-worktree.sh <name> [--base <rev>] [--siloxide | --no-build]
#
# 1. `git worktree add -b <name> <folder>/<name> <rev>` (default main). The
#    folder is <lab>/worktrees when a lab is configured (tooling/lab-root.sh),
#    else <checkout>-worktrees beside the main checkout; never inside it, where
#    the leak check would scan it.
# 2. Copies third-party build output into the new target/ and into that of the
#    Siloxide frontend (tooling/seed-target.py; our own crates are never copied),
#    from the main checkout or, where it has none, from another worktree. Then Godot's
#    import folder frontends/godot/.godot, so neither starts from nothing.
# 3. Starts `cargo nextest run --workspace --no-run` in the background, which
#    builds our crates, every test binary and the Godot DLL in about three
#    minutes. Then it does what the merge gate would otherwise compile from
#    nothing: clippy, and the same build without optimisation
#    (tooling/merge-gate.sh). Last it makes the optimised Godot DLL again, since
#    both builds write the same file. All of it runs at a lower priority, and no
#    build starts while another worktree's merge gate runs. The log is
#    target/warm-start.log. A cargo command the session runs meanwhile waits
#    for the current step only ("Blocking waiting for file lock"). This script
#    does not wait for the builds, also when its output is piped
#    (tooling/new-worktree-test.sh).
#    With --siloxide, for work on frontends/siloxide alone, it builds only the
#    CLI, for the leak check: the gate of such a branch runs no test of the
#    workspace. Work that turns out to need the crates builds them when it does.
#
# While they run, target/warm-start.pid holds their process ID and the merge gate
# waits for them (tooling/warm-start.sh): the last step takes the Godot DLL away
# for a while.
#
# A build that fails oddly right after seeding (a half-copied file from a
# build running in the main checkout at that moment): `cargo clean` there.
set -euo pipefail

name=""
base="main"
build=workspace
while [ "$#" -gt 0 ]; do
    case "$1" in
        --base)
            base="${2:-}"
            shift
            ;;
        --no-build) build="" ;;
        --siloxide) [ -z "$build" ] || build=siloxide ;;
        -*)
            echo "new-worktree: unknown argument $1" >&2
            exit 2
            ;;
        *)
            if [ -n "$name" ]; then
                echo "new-worktree: one name only" >&2
                exit 2
            fi
            name="$1"
            ;;
    esac
    shift
done
case "$name" in
    "" | *[!A-Za-z0-9._-]*)
        echo "usage: tooling/new-worktree.sh <name> [--base <rev>] [--siloxide | --no-build]" >&2
        echo "  (the name is a branch and folder: letters, digits, . _ -)" >&2
        exit 2
        ;;
esac

tools="$(cd "$(dirname "$0")" && (pwd -W 2>/dev/null || pwd))"
main_root="$(git worktree list --porcelain | sed -n '1s/^worktree //p')"
# shellcheck source=tooling/lab-root.sh
. "$(dirname "$0")/lab-root.sh"
if lab="$(configured_lab_root "$main_root")"; then
    path="$lab/worktrees/$name"
else
    path="$(dirname "$main_root")/$(basename "$main_root")-worktrees/$name"
fi
if [ -e "$path" ]; then
    echo "new-worktree: $path already exists" >&2
    exit 1
fi

git -C "$main_root" worktree add -q -b "$name" "$path" "$base"
echo "new-worktree: $path on branch $name from $base"

# seed <project folder>: from the main checkout's build of it, or else from the
# worktree that built it last (the main checkout seldom builds the Siloxide tests).
# Without a seed the first build only takes longer.
seed() {
    local project="$1" from="" root build
    while IFS= read -r root; do
        build="$root/$project/target/debug/build"
        [ "$root" != "$path" ] && [ -d "$build" ] || continue
        if [ "$root" = "$main_root" ]; then
            from="$build"
            break
        fi
        if [ -z "$from" ] || [ "$build" -nt "$from" ]; then from="$build"; fi
    done < <(git -C "$main_root" worktree list --porcelain | sed -n 's/^worktree //p')
    if [ -z "$from" ]; then
        echo "new-worktree: no checkout has a build of $project to seed from"
        return
    fi
    uv run --quiet "$tools/seed-target.py" \
        "${from%/build}" "$path/$project/target/debug" "$path/$project" ||
        echo "new-worktree: seeding $project FAILED; its first build starts from nothing" >&2
}
seed .
if [ -f "$path/frontends/siloxide/Cargo.toml" ]; then
    seed frontends/siloxide
fi

godot_import="frontends/godot/.godot"
if [ -d "$main_root/$godot_import" ]; then
    cp -r "$main_root/$godot_import" "$path/$godot_import"
    echo "new-worktree: copied $godot_import"
fi

if [ -n "$build" ]; then
    log="$path/target/warm-start.log"
    mkdir -p "$path/target"
    # The redirects are on the whole group. On nohup alone, the shell around it
    # keeps the caller's output open, and `new-worktree.sh ... | tail` waits for
    # every build below.
    # The gate knows a warm-up by the last words of this command line.
    (cd "$path" && nohup bash -c '. "$1"; run_warm_start "$2" "$3"; echo "warm start: done"' \
        warm-start "$tools/warm-start.sh" "$(merge_gate_folder "$main_root")/.lock" "$build") \
        >"$log" 2>&1 </dev/null &
    echo "new-worktree: building in the background, log $log"
fi
