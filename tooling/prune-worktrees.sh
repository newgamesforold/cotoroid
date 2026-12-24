#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Removes session worktrees (and their `target/`, tens of GB each) once their
# branch has merged into main. Dry run unless given --apply.
#
#   tooling/prune-worktrees.sh [--apply] [--idle-hours N]
#
# A worktree is only listed if it is outside the main checkout, is not the one
# running this script, has a branch that is an ancestor of main, and has no
# uncommitted or untracked files. Anything else is left alone.
#
# Those tests alone also match a live session: one just started on a new branch
# has no commits of its own, so its branch is "merged" and its tree is clean.
# So a merged, clean worktree is also kept, with the reason printed, if
#   - the desktop app made it (under .claude/worktrees; the app owns those), or
#   - git used it in the last N hours (default 24), going by its HEAD and index.
set -euo pipefail

apply=0
idle_hours=24
while [ "$#" -gt 0 ]; do
    case "$1" in
        --apply) apply=1 ;;
        --idle-hours)
            idle_hours="${2:-}"
            shift
            ;;
        *)
            echo "prune-worktrees: unknown argument $1" >&2
            exit 2
            ;;
    esac
    shift
done
case "$idle_hours" in
    "" | *[!0-9]*)
        echo "prune-worktrees: --idle-hours takes a whole number" >&2
        exit 2
        ;;
esac

here="$(git rev-parse --show-toplevel)"
main_root="$(git worktree list --porcelain | sed -n '1s/^worktree //p')"
now="$(date +%s)"

# True only if git can read the worktree at $1 and it has no changes. A status
# that fails is not a clean tree: another session may have just removed it.
# --no-optional-locks: a dry run must not rewrite the index, or it would make
# the worktree look in use to the --apply that follows.
tree_is_clean() {
    local changes
    changes="$(git --no-optional-locks -C "$1" status --porcelain 2>/dev/null)" || return 1
    [ -z "$changes" ]
}

# Hours since git last moved HEAD or wrote the index of the worktree at $1.
# Fails if $1 stopped being a worktree.
hours_since_use() {
    local admin newest stamp file
    admin="$(git -C "$1" rev-parse --absolute-git-dir 2>/dev/null)" || return 1
    newest=0
    for file in "$admin/HEAD" "$admin/index"; do
        [ -e "$file" ] || continue
        stamp="$(stat -c %Y "$file")"
        [ "$stamp" -gt "$newest" ] && newest="$stamp"
    done
    echo $(((now - newest) / 3600))
}

path=""
branch=""
found=0
while IFS= read -r line; do
    case "$line" in
        "worktree "*) path="${line#worktree }"; branch="" ;;
        "branch refs/heads/"*) branch="${line#branch refs/heads/}" ;;
        "")
            if [ -n "$path" ] && [ -n "$branch" ] && [ "$path" != "$main_root" ] && [ "$path" != "$here" ] \
                && git merge-base --is-ancestor "$branch" main 2>/dev/null \
                && tree_is_clean "$path"; then
                # Gone since the check above: count it as in use, so it is kept.
                idle="$(hours_since_use "$path")" || idle=0
                case "$path" in
                    */.claude/worktrees/*)
                        echo "keeping $path (branch $branch): made by the desktop app"
                        ;;
                    *)
                        if [ "$idle" -lt "$idle_hours" ]; then
                            echo "keeping $path (branch $branch): used ${idle}h ago, under --idle-hours $idle_hours"
                        else
                            size="$(du -sh "$path" 2>/dev/null | cut -f1)" || size="size unknown"
                            found=1
                            if [ "$apply" -eq 1 ]; then
                                echo "removing $path ($size, branch $branch)"
                                if git worktree remove "$path"; then
                                    git branch -d "$branch"
                                else
                                    echo "prune-worktrees: could not remove $path; carrying on" >&2
                                fi
                            else
                                echo "would remove $path ($size, branch $branch)"
                            fi
                        fi
                        ;;
                esac
            fi
            path=""
            branch=""
            ;;
    esac
done < <(git worktree list --porcelain; echo)

[ "$found" -eq 1 ] || echo "prune-worktrees: nothing merged, clean and idle to remove"
[ "$apply" -eq 1 ] || [ "$found" -eq 0 ] || echo "(dry run; pass --apply to remove)"
