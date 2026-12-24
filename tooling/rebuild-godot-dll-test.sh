#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Tests the hooks post-merge and post-commit and tooling/rebuild-godot-dll.sh on
# a throwaway repository with a stand-in cargo, without touching this one.
#
#   tooling/rebuild-godot-dll-test.sh
set -euo pipefail

tools="$(cd "$(dirname "$0")" && pwd)"
root="$(mktemp -d)"
trap 'rm -rf "$root"' EXIT

failed=0
check() { # name, expected, actual
    if [ "$2" = "$3" ]; then
        echo "ok: $1"
    else
        echo "FAIL: $1: expected '$2', got '$3'"
        failed=1
    fi
}

# The stand-in cargo counts its calls. FAKE=locked fails while the library is in
# place, as the linker does when a game has it open; FAKE=broken always fails.
mkdir -p "$root/bin" "$root/hooks"
cat >"$root/bin/cargo" <<'EOF'
#!/usr/bin/env bash
echo "$*" >>"$FAKE_CALLS"
dll=target/debug/cotoroid_godot.dll
case "${FAKE:-}" in
    broken) echo "error: broken"; exit 1 ;;
    locked) [ ! -f "$dll" ] || { echo "error: LNK1104"; exit 1; } ;;
esac
mkdir -p target/debug/deps
echo new >"$dll"
EOF
chmod +x "$root/bin/cargo"
export PATH="$root/bin:$PATH" FAKE_CALLS="$root/calls"
unset CARGO_TARGET_DIR
cp "$tools/post-merge" "$tools/post-commit" "$tools/rebuild-godot-dll.sh" "$root/hooks/"

git init -q -b main "$root/repo"
cd "$root/repo"
git config user.name test
git config user.email test@example.invalid
git config core.hooksPath "$root/hooks"
echo target/ >.gitignore
echo one >file.txt
git add .
git commit -q -m one
dll=target/debug/cotoroid_godot.dll
mkdir -p target/debug/deps

reset() {
    : >"$FAKE_CALLS"
    echo old >"$dll"
}
calls() { wc -l <"$FAKE_CALLS" | tr -d ' '; }
branch() { # name, file, text
    git checkout -q -b "$1" main
    echo "$3" >"$2"
    git add .
    git commit -q -m "$1"
    git checkout -q main
}

reset
branch plain a.txt a
check "commits and checkouts do not build" 0 "$(calls)"
git merge -q --no-ff -m merge plain >/dev/null
check "a merge into main builds" new "$(cat "$dll")"
check "it builds the extension" "build -p cotoroid-godot" "$(cat "$FAKE_CALLS")"

reset
branch forward b.txt b
git merge -q --ff-only forward >/dev/null
check "a fast-forward builds too" new "$(cat "$dll")"

reset
branch clash file.txt theirs
echo ours >file.txt
git commit -q -am ours
git merge clash >/dev/null 2>&1 || true
check "a merge with conflicts waits" 0 "$(calls)"
echo both >file.txt
git commit -q -am resolved >/dev/null
check "the commit that finishes it builds" new "$(cat "$dll")"

reset
git worktree add -q -b side "$root/side" main~1
git -C "$root/side" merge -q main >/dev/null
git checkout -q -b other main~1
git merge -q main >/dev/null
git checkout -q main
check "merges in a worktree or on another branch do not build" 0 "$(calls)"

reset
FAKE=locked "$root/hooks/rebuild-godot-dll.sh" >/dev/null
check "a library in use is moved aside and rebuilt" new "$(cat "$dll")"
check "that takes two builds" 2 "$(calls)"

reset
if out="$(FAKE=broken "$root/hooks/rebuild-godot-dll.sh" 2>&1)"; then
    check "a broken build fails" failure success
fi
check "a broken build puts the old library back" old "$(cat "$dll")"
case "$out" in
    *"error: broken"*"OLD library"*) echo "ok: a broken build says so" ;;
    *)
        echo "FAIL: a broken build says: $out"
        failed=1
        ;;
esac

[ "$failed" -eq 0 ] && echo "rebuild-godot-dll-test: all passed"
exit "$failed"
