# ADR 0009: Engine-action registry

- **Title:** Engine-action registry: where routine ids come from, how handlers bind, what happens on mismatch
- **Status:** Accepted
- **Date:** 2026-10-22

## Context

A compiled script reaches the engine through `ACTION <routine id>, <argument count>`. The id is a bare `u16`; its meaning (name, return type, parameters, default values) lives in `nwscript.nss`, the declaration file that the script compiler used. The id space is therefore an interface between content and engine: 772 routines in KotOR I, 466 of which the scripts of the vanilla install call and 471 of which the K1CP install calls. `AGENTS.md` rule 9 lists the engine-action registry among the shared contracts that change only by ADR, and rules 1 and 7 forbid committing anything derived from game content and forbid content-specific engine code.

The format and the verification of the id rule are in `specs/formats/ncs.md` sections 5 and 9. The following was measured on a KotOR I install and its K1CP patch:

- `nwscript.nss` is a resource of `scripts.bif`. `resources trace nwscript.nss` shows a single candidate in both profiles: the same 216,650-byte file (SHA-256 starting `13e64e3d`), no copy in Override, `patch.erf` or any capsule. K1CP 1.10.1 does not ship its own.
- The file declares 1,490 constants and 772 prototypes. **A routine's id is its 0-based position among the prototypes.** The names at all 772 ids equal xoreos's explicit id table and KotOR.js's id-keyed table, and the signature types equal KotOR.js's at all 772; reone registers 553 of them and 552 agree.
- Over 12,647 (vanilla) and 12,922 (K1CP) winning scripts no `ACTION` carries an id outside the registry.

## Decision

1. **The source of truth is the active profile's own `nwscript.nss`**, read through the resource stack at run time (the winner of `nwscript.nss`, ADR-0007). The registry is built from those bytes by `cotoroid_ncs::ActionRegistry::from_nss_bytes` in the simulation crate `cotoroid-ncs`. There is no other source of ids, and no id appears anywhere in Rust code.

2. **Ids are declaration order.** The parser reads the declaration subset (constants with literal values, prototypes with typed parameters and defaults) and numbers prototypes from 0 in file order. Ids must fit `u16`. Duplicate routine or constant names, an unparsable declaration and inputs beyond the parser's limits are errors; nothing is guessed.

3. **Nothing derived from `nwscript.nss` is committed.** The registry exists in memory and, on request, as JSON in the private import cache; frequency reports stay outside the repository. Tests use a hand-written synthetic file with invented names. Engine-action names and signatures may appear in reports and documents (they are an interface and public in the reference engines); comments of `nwscript.nss` are never copied.

4. **Fingerprint.** Every registry carries `Fingerprint`, the SHA-256 of the exact source bytes. Any component that depends on ids (a saved game, a recorded replay, a conformance trace, a cache) records the fingerprint and calls `ActionRegistry::verify_fingerprint` before using the registry; a mismatch is refused with `FingerprintMismatch`, never repaired. The fingerprint is a property of the profile.

5. **Handlers bind by name and signature, never by id.** Phase 2 registers Rust handlers with `Binder::register(name, Signature, handler)` (the handler type is generic, so the VM defines it). `Binder::bind(&registry)` produces a `Binding` (id to handler) and a `BindReport`:
   - **missing**: a routine in the registry without a handler. Allowed. Calling it raises a defined `unimplemented action <id> <name>` error at run time; content-invariant checks (T2) fail if a script reachable from the modules under test calls one.
   - **extra**: a handler whose name is not in the registry. An error (`BindReport::has_errors`): the engine refuses to start, because the profile's `nwscript.nss` is not the one the handlers were written for.
   - **mismatched**: the handler's `Signature` (return type and parameter types; defaults are not part of it) differs from the registry's. An error; the handler is **not** bound.
   Duplicate registration of one name is a `BindError`.

6. **Calls.** The VM takes the argument count from the instruction and the default values from the registry: the compiler omits trailing arguments that have defaults (1,020 K1CP call sites do), and 16 sites in both profiles pass a count outside the declared range (`specs/formats/ncs.md` section 5), so the registry's parameter count is a bound to check, not the count to use. An `ACTION` whose id is outside the registry is a script load error.

7. **What K1CP may change.** Nothing about ids today: K1CP ships no `nwscript.nss`, and its scripts use the same 772 ids as vanilla. If a future K1CP release or a mod placed a different `nwscript.nss` in Override, the stack would make it the winner and the fingerprint would differ. That is a different registry, not a variant of this one: the fingerprint check above stops any saved or recorded state from being reused, and `ncs frequency` reports call sites whose id is outside the registry. Whether such a file is trustworthy (the executable's own table does not change) is decided by an ADR when it happens, not by code.

8. **Tooling.** `cotoroid-cli ncs actions [--json]` builds and summarises the registry (counts and fingerprint); `ncs frequency` ranks routines by call sites over the winning scripts and reports the frequency-weighted implemented share (0% while no handlers exist); `ncs scan` and `inspect ncs` use the decoder only. The script disassembler tool resolves names through the small `ActionNames` trait, which the registry satisfies through an adapter; `cotoroid-formats` does not depend on `cotoroid-ncs`.

## Consequences

- The core can be started against either profile with no content-specific tables. Adding a handler is one registration; nothing in the registry can drift from the install because it is rebuilt from it.
- Implementation priority is data-driven: the frequency report (K1CP: 353,806 call sites over 471 routines; 17 routines cover half of the call sites, 88 cover 90% and 201 cover 99%; 301 routines are never called) orders the Phase 2 work, and the "implemented share of call sites" figure becomes the progress measure.
- A profile whose `nwscript.nss` has a different fingerprint cannot silently load saves or replays recorded under another. This costs a recorded fingerprint in each such artefact (Cotoroid saves, traces, caches).
- The parser depends on the shape of the shipped file (one prototype per statement, the declared literal forms, the two upper-case type aliases `INT` and `OBJECT_ID` in one prototype). A mod's `nwscript.nss` with other syntax is a parse error, which is the intended behaviour.
- Signature checking uses the types the file declares. It cannot detect a handler that implements the wrong semantics under the right signature; that is the job of the conformance tests with compiled synthetic scripts.

## Alternatives considered

- **Generate a Rust table (names, ids, signatures) and commit it.** Rejected: it is derived game content (rule 1), it can drift from the install, and it hides a profile mismatch instead of reporting it.
- **Hard-code ids per handler (`const GET_IS_OBJECT_VALID: u16 = 42`).** Rejected: a content-specific constant in engine code (rule 7), and a silent wrong call if the file ever differs.
- **Take ids from a reference engine's table (xoreos).** Rejected as the source (it is a copy of the same information and needs a licence entry), kept as a cross-check: the comparison above is the evidence for the declaration-order rule.
- **Pin the expected fingerprint in the repository and refuse any other.** Rejected for now: it would commit a hash of game content (allowed only in private manifests) and block legitimate mods. The fingerprint is recorded by artefacts instead, and the profile record may later pin one.
- **Bind handlers by id with a compile-time table.** Rejected: nothing would tell a missing handler from a misnumbered one.
- **Treat a missing handler as an error at start-up.** Rejected for development; the T2 invariant "no reachable script calls an unimplemented action" is the real gate and is run per module under test.
