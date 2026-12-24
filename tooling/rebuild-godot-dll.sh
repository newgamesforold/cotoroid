#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Rebuilds the Godot extension in the main checkout after a merge into main, so
# the game there never runs new scripts on an old library. Run by the hooks
# tooling/post-merge and tooling/post-commit; anywhere but on main in the main
# checkout it does nothing. Also runs by hand:
#
#   tooling/rebuild-godot-dll.sh
#
# With nothing to rebuild, cargo returns in a moment. The build runs on its own
# and this script waits for it: a caller that is cut off (a command time limit)
# does not stop the build. Its output is kept in target/rebuild-godot-dll.log.
#
# Windows will not overwrite the library of a running game, but allows it to be
# renamed. If the build fails, the library is moved aside and the build is tried
# once more; if that fails too, the old library is put back. A game that is open
# keeps the old library until it is restarted.
set -uo pipefail

# A hook inherits these, and they would point git at the wrong place.
unset GIT_DIR GIT_INDEX_FILE GIT_WORK_TREE GIT_PREFIX

top="$(git rev-parse --show-toplevel)" || exit 1
main_root="$(git worktree list --porcelain | sed -n '1s/^worktree //p')"
[ "$top" = "$main_root" ] || exit 0
[ "$(git symbolic-ref -q --short HEAD)" = main ] || exit 0
cd "$top" || exit 1

target="${CARGO_TARGET_DIR:-target}"
files=("$target/debug/cotoroid_godot.dll" "$target/debug/deps/cotoroid_godot.dll")

build() {
    # Left by an earlier run; one still in use stays until a later run.
    rm -f "$target"/debug/cotoroid_godot.dll.old-* \
        "$target"/debug/deps/cotoroid_godot.dll.old-* 2>/dev/null
    cargo build -p cotoroid-godot && return 0

    local f moved=0
    for f in "${files[@]}"; do
        [ -f "$f" ] && mv "$f" "$f.old-$$" && moved=1
    done
    [ "$moved" -eq 1 ] || return 1
    echo "rebuild-godot-dll: moved the old library aside; building again"
    cargo build -p cotoroid-godot && return 0

    for f in "${files[@]}"; do
        [ -f "$f.old-$$" ] && mv -f "$f.old-$$" "$f"
    done
    return 1
}

if [ "${1:-}" = --build ]; then
    build
    exit
fi

log="$target/rebuild-godot-dll.log"
mkdir -p "$target"
echo "rebuild-godot-dll: building the game's library for $(git rev-parse --short HEAD)"
nohup bash "$0" --build >"$log" 2>&1 </dev/null &
if wait "$!"; then
    echo "rebuild-godot-dll: the library is current; restart the game if it is open"
else
    tail -n 20 "$log" >&2
    echo "rebuild-godot-dll: FAILED, the game in $top still has the OLD library." >&2
    echo "rebuild-godot-dll: full output in $top/$log; fix it and run tooling/rebuild-godot-dll.sh" >&2
    exit 1
fi
