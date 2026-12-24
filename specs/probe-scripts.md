<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Probe scripts

Implementation: `tooling/probe/probe_check.py` (compile, lint, run, compare), `tooling/probe/probe_lint.py` (the rules as code), `tooling/crosscheck/_pykotor.py` (finds and checks the maintained PyKotor).
Tests: `tooling/probe/test_probe_check.py` (the lint, the `.expected` format, and end-to-end runs on synthetic sources written in the test).
Pins: `docs/UPSTREAM.md` (the maintained PyKotor row).

Where this spec and the tool differ, the tool and its tests are authoritative.

A probe script is a small NSS program that a tester runs in the **original** game to answer a question the references leave open. A wrong probe wastes the tester's time and can produce a wrong answer that looks like evidence. These rules exist so that a probe reaches the tester only after Cotoroid's VM has run the same bytes and produced the result the author expected.

## 1. Rules

1. **Compile only with the maintained PyKotor at the pinned commit.** The checkout is `tools/PyKotor-openkotor`, run through its own venv, and its HEAD must equal the commit in `docs/UPSTREAM.md` (today `a17105870`) with no tracked file modified. The tool refuses to compile otherwise (exit 4). The legacy copy `tools/PyKotor` is retired and is not used for new probes. Call arguments must come out last-argument-first, as the shipped scripts have them; the pinned build does that, and a build without the engine-call fix does not.
2. **Prototypes: no limit.** The pinned build carries the forward-declaration fix (OpenKotOR/PyKotor#353), so two or more prototypes compile correctly (seven repros return the right values on the VM, 2026-10-22). `MAX_PROTOTYPES` in `tooling/probe/probe_lint.py` is `None`; it is set to a number again only if a pinned build regresses.
3. **No `switch` with a `default:` branch.** When the default branch runs, both compiler builds leave a stray stack cell, so a local declared before the `switch` reads off by one afterwards. Use `if` / `else`, or a final `case` that tests the remaining values, or compute the default before the `switch` and let a matching case overwrite it.
4. **Every probe ships with an expected trace** (`name.expected`, section 3), written by hand from the source before the run. Writing the expectation first is what turns the run into a check. The tool has no option that writes it from the observed output, on purpose.
5. **Every probe is self-checked before the tester gets it:** `probe_check.py` must exit 0 (all four steps of section 2). A probe whose check was not run is not handed over (rule 8 of `AGENTS.md`: report it as NOT RUN).
6. **The result must be observable on the VM and in the game.**
   - A computed value is returned from `int StartingConditional()`, so the VM's top of stack shows it. The CLI prints no argument values, so a value passed only to an engine routine cannot be checked on the VM side.
   - In the game the same value goes somewhere the tester can read it: `SpeakString` or `SendMessageToPC` for a number or a token, or a global read back with the console. Say in the probe's description which one.
   - Each routine call that matters appears in the expected trace by routine id and count.
7. **Synthetic only.** A probe contains no game text, resrefs of game resources it does not need, or dialogue. Inputs are numbers, tags and strings invented for the probe.

## 2. The tool

```
uv run --no-project --python <lab>/tools/PyKotor-openkotor/.venv/Scripts/python.exe \
    tooling/probe/probe_check.py [--cli PATH] [--include-dir DIR] [--lint-only] SOURCE.nss ...
```

It does, in this order, and stops at the first failure:

1. **Environment.** The maintained checkout is found (`<lab>/tools/PyKotor-openkotor`, `KOTOR_LAB_ROOT`, or `--pykotor`), imports from that venv, is at the pin and clean, and `cotoroid-cli` exists.
2. **Lint** of the source and its resolvable includes: prototype count against `MAX_PROTOTYPES`, `default:` count against 0. Comments and string literals are ignored; line numbers are reported.
3. **Compile** for K1 with `compile_nss`, include lookup in the source's directory and `--include-dir`. The bytes go to the probe cache folder (or `--out-dir`).
4. **Run** on the VM: `cotoroid-cli ncs run --profile k1-patched <ncs> --follow 2`.
5. **Compare** the observed summary with the `.expected` file next to the source (or `--expected`).

Output is counts and ids only. Exit status (the highest when several sources are given):

| Exit | Meaning |
|---|---|
| 0 | pass: the observed summary equals the `.expected` file (`--lint-only`: the lint passed) |
| 1 | fail: the summary differs, there is no `.expected` file, or it does not parse |
| 2 | lint: a rule of section 1 is broken; nothing was compiled |
| 3 | compile: the maintained compiler rejected the source |
| 4 | environment: pin mismatch, PyKotor or the CLI missing, or the CLI failed |

`--show` prints the observed summary in `.expected` form for debugging a failing probe. It is not a way to write the expectation: check what it prints against the source by hand.

## 3. The expected trace

`name.expected` sits next to `name.nss`. `#` starts a comment.

```
outcome: completed             # or aborted:<code>, for example aborted:call_depth
result: int 45                 # the top of stack as the VM prints it, or: empty
action: 581 3 SetGlobalNumber  # routine id, call count, optional name; one line per routine
continuations: 2               # continuations captured (default 0)
followed: completed 2          # followed continuations by outcome (default none)
```

Every field is exact. An action call the file does not list, or a listed one that did not happen, is a mismatch, and so is a different count. `result` is required when the outcome is `completed`. The routine ids are those of K1's `nwscript.nss`; the name is optional and, when present, must match the VM's.

The trace is the VM's observable summary, not an instruction-level trace: the number of executed instructions differs between compiler builds and is not compared. What the trace fixes is the outcome, the value left on the stack and the multiset of engine routines called, which is what a probe asks the game about.

## 4. What the check proves and what it does not

- It proves the compiler accepted the source, the bytes run on the Cotoroid VM to the outcome the author predicted, and the author's expectation matches the source.
- It does not prove the original engine behaves like Cotoroid on the routines under test; that is the question the probe asks. The VM answers only the routines it has handlers for; every other routine is recorded and answered with the typed default. A probe whose answer depends on such a routine has an expected result that says so (the default), and the tester's run supplies the real value.
- It does not see argument values (the CLI does not print them). Argument order is guaranteed by rule 1, not by the check.

## 5. Changing the rules

A rule leaves this file when the defect behind it is fixed in the pinned build: re-run the sweep, the 17 report cases and the repros, then move the pin in `docs/UPSTREAM.md` and the constants in `tooling/probe/` in the same change.
