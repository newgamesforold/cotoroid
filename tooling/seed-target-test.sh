#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Tests tooling/seed-target.py with made-up build folders, and that the
# installed cargo still lays its folders out as the script expects.
#
#   tooling/seed-target-test.sh
set -euo pipefail

script="$(cd "$(dirname "$0")" && (pwd -W 2>/dev/null || pwd))/seed-target.py"
root="$(mktemp -d)"
trap 'rm -rf "$root"' EXIT
cd "$root"
failed=0
check() {
    local what="$1"
    shift
    if "$@"; then echo "ok: $what"; else
        echo "FAIL: $what"
        failed=1
    fi
}
not() { ! "$@"; }
has_match() { compgen -G "$1" >/dev/null; }

# The installed cargo, with a package that needs nothing.
mkdir -p real/src
printf '[package]\nname = "one"\nversion = "0.1.0"\nedition = "2024"\n[workspace]\n' >real/Cargo.toml
echo 'pub fn one() {}' >real/src/lib.rs
(cd real && env -u CARGO_TARGET_DIR cargo build -q)
check "cargo keeps units in build/<package>/<hash>/fingerprint" \
    has_match "real/target/debug/build/one/*/fingerprint"

# "one" is built from a path, "theirs" is not known to cargo.
for unit in theirs/0123456789abcdef one/0123456789abcdef; do
    mkdir -p "from/build/$unit/fingerprint" "from/build/$unit/out"
    echo built >"from/build/$unit/out/lib.rlib"
done
mkdir -p from/build/theirs/fedcba9876543210/out old/deps old/.fingerprint

uv run --quiet "$script" from to real >/dev/null
check "a unit of another package is copied" test -f to/build/theirs/0123456789abcdef/out/lib.rlib
check "a unit without a fingerprint is not" not test -e to/build/theirs/fedcba9876543210

check "a package built from a path is not copied" not test -e to/build/one
check "a source of another layout is an error" \
    not uv run --quiet "$script" old none real 2>/dev/null

[ "$failed" -eq 0 ] && echo "seed-target-test: all passed"
exit "$failed"
