#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Tests what tooling/package-linux.sh refuses to pack, in a throwaway repository. Builds nothing:
# whatever it lets through stops at the missing Godot.
#
#   tooling/package-linux-test.sh
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
repo="$(mktemp -d)"
trap 'rm -rf "$repo"' EXIT
mkdir "$repo/tooling"
cp "$here/package-linux.sh" "$here/lab-root.sh" "$repo/tooling/"
printf '[workspace.package]\nversion = "1.2.3"\n' > "$repo/Cargo.toml"
git() { command git -c user.name=test -c user.email=test@example.invalid -c commit.gpgsign=false -c tag.gpgsign=false "$@"; }
git -C "$repo" init -q
git -C "$repo" add -A
git -C "$repo" commit -qm one

failed=0
expect() { # <text in the output> <arguments>
  local wanted="$1" out
  shift
  out="$(bash "$repo/tooling/package-linux.sh" --godot "$repo/no-godot" "$@" 2>&1)" && { echo "FAIL: packed: $*"; failed=1; return; }
  case "$out" in
    *"$wanted"*) echo "ok: $wanted" ;;
    *) echo "FAIL: wanted '$wanted', got: $out"; failed=1 ;;
  esac
}
let_through="Godot 4.8+ Linux binary not found"

expect "there is no tag v1.2.3"
expect "$let_through" --trial
git -C "$repo" tag -a v1.2.3 -m one
expect "$let_through"
expect "--skip-build packs binaries" --skip-build
expect "$let_through" --skip-build --trial
expect "there is no tag v1.2.4" --version 1.2.4
touch "$repo/new"
expect "uncommitted or untracked"
expect "$let_through" --trial
git -C "$repo" add -A
git -C "$repo" commit -qm two
expect "the tag v1.2.3 is commit"
[ "$failed" = 0 ] && echo "package-linux-test: PASS"
exit "$failed"
