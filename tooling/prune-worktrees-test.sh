#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Tests tooling/prune-worktrees.sh on a throwaway repository, without touching
# this one.
#
#   tooling/prune-worktrees-test.sh
set -euo pipefail

script="$(cd "$(dirname "$0")" && pwd)/prune-worktrees.sh"
root="$(mktemp -d)"
trap 'rm -rf "$root"' EXIT
root="$(cd "$root" && pwd -W 2>/dev/null || pwd)"

failed=0
check() { # name, expected substring, text
    case "$3" in
        *"$2"*) echo "ok: $1" ;;
        *)
            echo "FAIL: $1: expected '$2' in:"
            echo "$3"
            failed=1
            ;;
    esac
}

# Makes a worktree on a new branch at main, last used $2 hours ago.
add_worktree() {
    local admin
    git worktree add -q -b "$(basename "$1")" "$1" main
    git -C "$1" status --porcelain >/dev/null
    admin="$(git -C "$1" rev-parse --absolute-git-dir)"
    touch -d "$2 hours ago" "$admin/HEAD" "$admin/index"
}

git init -q -b main "$root/repo"
cd "$root/repo"
git config user.name test
git config user.email test@example.invalid
echo one >file.txt
git add file.txt
git commit -q -m one

add_worktree "$root/idle" 48
add_worktree "$root/fresh" 1
add_worktree "$root/dirty" 48
add_worktree "$root/repo/.claude/worktrees/app" 48
add_worktree "$root/ahead" 48
echo change >"$root/dirty/file.txt"
git -C "$root/ahead" commit -q --allow-empty -m "not merged"
touch -d "48 hours ago" "$(git -C "$root/ahead" rev-parse --absolute-git-dir)/HEAD" \
    "$(git -C "$root/ahead" rev-parse --absolute-git-dir)/index"

out="$("$script")"
check "dry run lists the idle worktree" "would remove $root/idle" "$out"
check "a fresh worktree is kept" "keeping $root/fresh (branch fresh): used" "$out"
check "an app worktree is kept" "(branch app): made by the desktop app" "$out"
case "$out" in
    *dirty* | *ahead*)
        echo "FAIL: dirty or unmerged worktree listed: $out"
        failed=1
        ;;
    *) echo "ok: dirty and unmerged worktrees are not listed" ;;
esac
check "a dry run leaves the worktree" "$root/idle" "$(git worktree list)"

# A dry run must not make an idle worktree look used.
out="$("$script")"
check "a second dry run still lists it" "would remove $root/idle" "$out"

out="$("$script" --idle-hours 0)"
check "--idle-hours 0 lists the fresh worktree too" "would remove $root/fresh" "$out"

out="$("$script" --apply)"
check "--apply removes the idle worktree" "removing $root/idle" "$out"
list="$(git worktree list)"
case "$list" in
    *"$root/idle "*)
        echo "FAIL: idle worktree still there"
        failed=1
        ;;
    *) echo "ok: idle worktree is gone" ;;
esac
check "--apply keeps the fresh worktree" "$root/fresh" "$list"
check "--apply keeps the app worktree" "$root/repo/.claude/worktrees/app" "$list"
check "--apply keeps the dirty worktree" "$root/dirty" "$list"
check "--apply keeps the unmerged worktree" "$root/ahead" "$list"
if git rev-parse -q --verify refs/heads/idle >/dev/null; then
    echo "FAIL: idle branch still there"
    failed=1
else
    echo "ok: idle branch is gone"
fi

if "$script" --idle-hours soon >/dev/null 2>&1; then
    echo "FAIL: a bad --idle-hours was accepted"
    failed=1
else
    echo "ok: a bad --idle-hours is refused"
fi

[ "$failed" -eq 0 ] && echo "prune-worktrees-test: all passed"
exit "$failed"
