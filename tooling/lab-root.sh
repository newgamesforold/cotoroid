#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Sourced by the tooling scripts: the lab root a developer configured, if any.
#
#   . tooling/lab-root.sh
#   lab="$(configured_lab_root "$main_checkout")" || lab=""
#
# A checkout is never a lab (ADR-0061 amendment 9). A lab exists only when
# KOTOR_LAB_ROOT is set, or when the main checkout's config/local.paths.toml
# sets a top-level `lab_root` (read here without a TOML parser: the first
# `lab_root = "..."` line before any `[table]`, a leading `~` expanded from
# HOME). Prints the path and returns 0, else prints nothing and returns 1.

configured_lab_root() {
    local checkout="${1:?configured_lab_root needs the main checkout}"
    if [ -n "${KOTOR_LAB_ROOT:-}" ]; then
        printf '%s\n' "$KOTOR_LAB_ROOT"
        return 0
    fi
    local file="$checkout/config/local.paths.toml"
    [ -f "$file" ] || return 1
    local value
    value="$(awk '
        /^[[:space:]]*\[/ { exit }
        /^[[:space:]]*lab_root[[:space:]]*=/ {
            sub(/^[^=]*=[[:space:]]*/, "")
            if ($0 ~ /^"/) { sub(/^"/, ""); sub(/".*$/, ""); gsub(/\\\\/, "/") }
            else if ($0 ~ /^'\''/) { sub(/^'\''/, ""); sub(/'\''.*$/, "") }
            else { sub(/[[:space:]]*#.*$/, "") }
            print
            exit
        }' "$file")"
    [ -n "$value" ] || return 1
    case "$value" in
        "~"*) value="${HOME:?}${value#\~}" ;;
    esac
    printf '%s\n' "$value"
}

# merge_gate_folder <main checkout>: where the merge gates of every worktree keep
# their logs and their lock (.lock, whose file `owner` starts with the process ID).
merge_gate_folder() {
    local lab
    if lab="$(configured_lab_root "$1")"; then
        printf '%s\n' "$lab/private/logs/merge-gate"
    else
        printf '%s\n' "$1/target/merge-gate"
    fi
}
