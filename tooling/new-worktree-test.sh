#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Tests that tooling/new-worktree.sh returns while its background builds still
# run, also when its output is piped, and that the builds then finish; and that
# the merge gate's wait (tooling/warm-start.sh) lasts until then, but not for a
# warm-up that is gone; that no build starts while a gate runs; and that
# --siloxide builds the CLI alone. Uses a throwaway repository and a stand-in cargo; builds
# nothing.
#
#   tooling/new-worktree-test.sh
set -euo pipefail

script="$(cd "$(dirname "$0")" && pwd)/new-worktree.sh"
root="$(mktemp -d)"
trap 'touch "$root/release"; rm -rf "$root"' EXIT
unset KOTOR_LAB_ROOT

# Every cargo command waits for the release file, for 15 s at most in all, so
# that a script that wrongly waits for it still ends.
mkdir "$root/bin"
cat >"$root/bin/cargo" <<EOF
#!/usr/bin/env bash
echo "\$(basename "\$PWD") \$*" >>"$root/calls"
for _ in \$(seq 75); do
    [ -e "$root/release" ] && exit 0
    sleep 0.2
done
touch "$root/release"
EOF
chmod +x "$root/bin/cargo"
export PATH="$root/bin:$PATH"

git init -q -b main "$root/repo"
cd "$root/repo"
git config user.name test
git config user.email test@example.invalid
git commit -q --allow-empty -m one

out="$("$script" piped 2>&1 | tail -n 5)"
log="$root/repo-worktrees/piped/target/warm-start.log"

failed=0
case "$out" in
    *"building in the background"*) echo "ok: the script reports the background build" ;;
    *)
        echo "FAIL: no background build reported: $out"
        failed=1
        ;;
esac
if [ -e "$root/release" ]; then
    echo "FAIL: a piped call waited for the background build"
    failed=1
else
    echo "ok: a piped call returns while the build runs"
fi

# shellcheck source=tooling/warm-start.sh
. "$(dirname "$script")/warm-start.sh"
worktree="$root/repo-worktrees/piped"
pid_file="$worktree/target/warm-start.pid"
for _ in $(seq 25); do
    [ -s "$pid_file" ] && break
    sleep 0.2
done
(
    wait_for_warm_start "$worktree" >/dev/null
    grep -qs "warm start: done" "$log" && echo late >"$root/waited" || echo early >"$root/waited"
) &
waiter=$!
sleep 1
if [ -e "$root/waited" ]; then
    echo "FAIL: the gate's wait ended while the builds ran"
    failed=1
else
    echo "ok: the gate's wait lasts while the builds run"
fi

touch "$root/release"
for _ in $(seq 50); do
    grep -qs "warm start: done" "$log" && break
    sleep 0.2
done
if grep -qs "warm start: done" "$log"; then
    echo "ok: the build finishes after the script has returned"
else
    echo "FAIL: the background build did not finish: $(cat "$log" 2>&1)"
    failed=1
fi

wait "$waiter"
if [ "$(cat "$root/waited")" = late ] && [ ! -e "$pid_file" ]; then
    echo "ok: the gate's wait ends with the builds"
else
    echo "FAIL: the gate's wait ended $(cat "$root/waited"), or $pid_file was left"
    failed=1
fi

# Left by a killed warm-up: an ID nothing has, and one another process has now.
sleep 0 &
gone=$!
wait "$gone"
for pid in "$gone" "$$"; do
    echo "$pid" >"$pid_file"
    wait_for_warm_start "$worktree" >/dev/null &
    waiter=$!
    for _ in $(seq 25); do
        kill -0 "$waiter" 2>/dev/null || break
        sleep 0.2
    done
    if ! kill "$waiter" 2>/dev/null; then
        echo "ok: a file left by a warm-up that is gone does not hold the gate"
    else
        echo "FAIL: the gate waited for process $pid, which is no warm-up"
        failed=1
    fi
done
rm -f "$pid_file"

# A gate that runs, played by a process with its name in the command line.
lock="$root/repo/target/merge-gate/.lock"
mkdir -p "$lock"
bash -c 'while [ ! -e "$1" ]; do sleep 0.2; done' merge-gate.sh "$root/gate-done" &
gate=$!
printf '%s\nanother-branch since 12:00:00\n' "$gate" >"$lock/owner"
"$script" held >/dev/null 2>&1
log="$root/repo-worktrees/held/target/warm-start.log"
for _ in $(seq 25); do
    grep -qs "waiting for a merge gate" "$log" && break
    sleep 0.2
done
sleep 1
if grep -qs "waiting for a merge gate" "$log" && ! grep -q "^held " "$root/calls"; then
    echo "ok: no build starts while a gate runs"
else
    echo "FAIL: a build started while a gate ran: $(cat "$log" 2>&1)"
    failed=1
fi
# The gate ends without taking its lock away, as a killed one does.
touch "$root/gate-done"
wait "$gate"
finished() { # log
    for _ in $(seq 50); do
        grep -qs "warm start: done" "$1" && return 0
        sleep 0.2
    done
    return 1
}
if finished "$log" && [ "$(grep -c "^held " "$root/calls")" -eq 4 ]; then
    echo "ok: the builds go on once the gate is gone"
else
    echo "FAIL: the builds did not go on after the gate: $(cat "$log" 2>&1)"
    failed=1
fi

"$script" pages --siloxide >/dev/null 2>&1
if finished "$root/repo-worktrees/pages/target/warm-start.log" &&
    [ "$(grep "^pages " "$root/calls")" = "pages build -p cotoroid-cli" ]; then
    echo "ok: --siloxide builds the CLI alone"
else
    echo "FAIL: --siloxide ran: $(grep "^pages " "$root/calls")"
    failed=1
fi

[ "$failed" -eq 0 ] && echo "new-worktree-test: all passed"
exit "$failed"
