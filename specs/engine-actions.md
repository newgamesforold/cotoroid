<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Engine actions: classification and the world-free handlers

Implementation: `crates/cotoroid-ncs/src/actions/` (`mod.rs` the framework and binding helpers, `env.rs` the random source, log sink and structure store, `math.rs`, `convert.rs`, `string.rs`, `vector.rs`, `units.rs`, `random.rs`, `log.rs`, `structs.rs`, `engine.rs`).
Decisions: ADR-0009 (registry and binding by name and signature), ADR-0006 (float policy; amended for script transcendentals), ADR-0011 (how a call reaches a handler).
Tests: `crates/cotoroid-ncs/tests/actions_{math,convert,string,vector,misc,structs,vm}.rs` (shared helpers in `tests/actions_common/`); `apps/cotoroid-cli/tests/t1_ncs.rs` (local only). Fuzz target: `fuzz/fuzz_targets/ncs_actions.rs`.

This file says which engine actions are implemented without a world, how the rest are classified, and what each world-free handler does where the references disagree or are silent. It contains rules and decisions only. The per-routine table is derived from the install's `nwscript.nss` and is not published (ADR-0009 decision 3); routine names appear here only where a decision is about that routine.

## 1. Classification

Every routine of the active profile's registry falls in exactly one class.

| Class | Definition | Who implements it |
|---|---|---|
| **world-free** | The result depends only on the arguments, on an injected deterministic random source, or on a value the host owns *by convention* and that the handler is given (the structure store). Nothing is read from or written to objects, areas, scripts' queues, globals, the clock, the party, 2DA data or the TLK. Writing to the host's log sink counts as world-free (the sink is injected and has no effect on the simulation). | `cotoroid-ncs::actions`, in this crate |
| **presentation** | The effect is only what the player sees or hears, or what the UI shows: music, ambient sound and sound objects, movies, GUI panels and text, camera and fades, floating text, rumble. The simulation does not read the result. | The core, as an event for the frontend or a no-op. Routines of this class with a non-`void` return value (for example a "movie playing" query or a GUI result) are answered by the frontend through a core command; until then the core answers a fixed default. |
| **world** | Everything else: it reads or writes objects, areas, variables, journal, party, the module clock, effects as applied, scripts' action queues, 2DA-driven rules, TLK strings, the creature state, saves or the mini-games. | The core, when it implements its host (later) |

Rules used to decide, in order:

1. **World-free by construction.** A routine is world-free if it is (a) arithmetic on its arguments (conversions, math, string, vector, unit conversion); (b) a draw from the random source; (c) a constructor of the four engine structures (`effect`, `event`, `location`, `talent`) that only stores its arguments; (d) an accessor of such a structure that reads only what the constructor stored; (e) a logging routine; (f) a constant of the engine build.
2. **Not world-free although it looks pure.** A routine whose result depends on state that the *world* owns is world, even if its arguments are plain numbers: the module clock (`GetTime*`, `HoursToSeconds`, whose result depends on the minutes per hour the module sets), a stored setting (difficulty, AI style), a rules table, the TLK, the effect state that the engine sets when an effect is applied (`GetEffectType`, duration type, creator, spell id), the validity of an object id, and anything whose answer changes when something in the world changes.
3. **Presentation** is decided by name and by effect (audio, video, camera, GUI, text above a creature). Animation routines are **not** presentation: animation lengths and events are timing authority in the core (AGENTS.md architecture).
4. **World** is the rest.

The classification table is produced by a script over the output of `ncs actions --handlers-out` and `ncs frequency` (the CSV has an `implemented` column); the per-routine table and the script are not published.

Three routines are world-free by rule 1 and **not implemented**: `TestStringAgainstPattern`, `GetMatchedSubstring` and `GetMatchedSubstringsCount`. They are the listen-pattern matcher (a pattern syntax that no reference engine implements, plus per-run "last match" state); they have **zero call sites in both profiles**. They stay unbound, so a script that calls them aborts with `unimplemented action` (ADR-0009), and the T2 invariant "no reachable script calls an unimplemented action" would report it. `HoursToSeconds` is classified world (rule 2); the core registers it with the module clock.

## 2. The framework

* **Handlers** are plain functions `fn(&mut S, ActionCall) -> Result<HostValue, HostError>` over a host state `S: ActionEnv`. They are registered **by routine name and exact signature** with a `Binder` (ADR-0009); no routine id appears in the crate. `register_world_free(binder, registry)` registers all of them, `world_free_binding(registry)` binds them. The core uses the same functions when it implements its host and adds its own handlers for the world routines; a name registered twice is a `BindError`.
* **Binding errors.** A handler whose name is not in the registry (`extra`) or whose signature differs (`mismatched`) is an error in the sense of ADR-0009 decision 5; `cotoroid-cli ncs actions` prints both counts (informational), `ncs run` refuses to start on a mismatched signature (extra handlers are noted on stderr), and the local T1 test checks both profiles. Against the real `nwscript.nss` of both profiles: 0 extra, 0 mismatched.
* **`ActionEnv`** gives a handler three things: `rng()` (a `ScriptRng`), `write_log(entry)` and `structs()` (a `StructStore`). `SimpleEnv` implements all three in memory for tests and for the stub host; the simulation supplies its own.
* **Arguments** arrive type-checked against the prototype with defaults filled (ADR-0011 decision 4). The handlers still read them through helpers that return `HostError` on a mismatch, so a wrongly registered signature surfaces as an error and never as a panic. No handler panics, indexes unchecked, allocates without a bound or loops without a bound for any argument values (proptest per handler; fuzz target `ncs_actions`).
* **No handler reads a clock, an environment variable or a file, writes to stdout or stderr, iterates a hash container, or uses a platform `libm` function** (ADR-0006).

### Random source (replay contract)

All randomness comes from `ActionEnv::rng()`; `SeededRng` (SplitMix64) is the stub's generator. `ScriptRng::below(bound)` is unbiased by rejection sampling, so the number of `next_u32` calls per draw is a deterministic function of the generator state.

* `Random(n)`: `below(n)` for `n > 0`; for `n <= 0` the result is `0` and **no number is drawn** (the prototype comment: "Return value on error: 0").
* `dN(k)` (`d2` ... `d100`): the sum of `k` rolls, each `below(N) + 1`; a count below 1 rolls once (the declaration comment says a count below 1 uses 1; reone and KotOR.js agree); a count above 10,000 rolls 10,000 dice (a bound, not original behaviour: a hostile script cannot spin, and the sum stays below `i32::MAX`).
* The draw counts are pinned by tests with a scripted generator. Changing any of them changes every recorded replay and needs an ADR.

### Log sink

`PrintString`, `PrintInteger`, `PrintFloat`, `PrintObject`, `PrintVector` and `WriteTimestampedLogEntry` each hand one `LogEntry { kind, text }` to `write_log` and return `void`. Texts: decimal for ints, `FloatToString` formatting for floats, the object id as `ObjectToString` for objects, `x=<x> y=<y> z=<z>` (each component `%0.6f`) for vectors, prefixed with `PRINTVECTOR: ` when `bPrepend` is true. An entry is cut at 4,096 bytes. The host stamps a `Timestamped` entry from its own clock. `SimpleEnv` keeps at most 4,096 entries and counts the rest.

### Engine structures

A constructor stores a `StructRecord { ty, constructor, args }` in the host's `StructStore` and returns its handle. `constructor` is the routine's name and `args` are all arguments in declaration order, defaults filled in. Which routines are constructors is a rule over the registry, not a list of names:

1. a routine returning `effect` whose name starts with `Effect` (this includes `EffectLinkEffects`);
2. the effect wrappers `MagicalEffect`, `SupernaturalEffect`, `ExtraordinaryEffect`, `VersusAlignmentEffect`, `VersusRacialTypeEffect`, `VersusTrapEffect` and `SetEffectIcon`: each returns a **new** record whose `args[0]` is the inner effect's handle (the inner record is not changed);
3. a routine returning `event` whose name starts with `Event`;
4. `TalentSpell`, `TalentFeat` and `TalentSkill`;
5. `Location`.

Routines that return these types *from the world* (`GetFirstEffect`, `GetNextEffect`, `GetLocation`, `GetCreatureTalent*`, `GetSpellTargetLocation`, ...) are world and are the core's. A full store fails the call (`HostError::Failed`, the script aborts). The handle `EngineHandle::EMPTY` is the default-constructed structure of any of the four types and is never handed out by a store.

Accessors that read only what a constructor stored are world-free: `GetIsEffectValid`, `GetIsTalentValid`, `GetTypeFromTalent`, `GetIdFromTalent`, `GetPositionFromLocation`, `GetFacingFromLocation`, `GetDistanceBetweenLocations` and `GetDistanceBetweenLocations2D`. The world makes some of the same values, so the **record conventions** below are a contract for any host that creates records itself:

* a **location** record has `args[0]` = `Vector` (position, metres) and `args[1]` = `Float` (facing, degrees as scripts see it), whatever its `constructor`; further arguments (an area, say) are ignored by the accessors here;
* a **talent** record's `constructor` is `TalentSpell`, `TalentFeat` or `TalentSkill` and `args[0]` is `Int` (the id).

Decisions: a valid effect or talent is a non-empty handle that the store knows with the right type; any other handle is invalid and never a panic. `GetTypeFromTalent` returns the game's `TALENT_TYPE_*` values (spell/force 0, feat 1, skill 2); an invalid talent gives type 0 and id 0 (KotOR.js). An invalid location is the origin with facing 0.0. Distances are `sqrt` of the sum of squared differences in single precision (the 2D routine drops `z`); NWN's "-1.0 for different areas" is **not** applied (the KotOR comments say nothing about areas, the references ignore them); a core that wants it registers its own handler.

### Engine constant

`ShipBuild()` returns `TRUE`. It takes no argument and nothing in the world can change it; scripts use it to switch debug output off, and Cotoroid reimplements the retail executable, which is a shipping build. KotOR.js returns `FALSE` (so debug branches run); PyKotor's script library uses it as `if (!ShipBuild())` around debug output, which is the intended reading. About 840 K1CP call sites test it, so the choice decides whether a lot of debug code runs; it is one constant in `actions/engine.rs`.

## 3. Decisions where the references disagree or are silent

References: xoreos `6774724d5c05e09ce0d01e00b8b62f956ddcb74b`, reone `9417f636f2d13c7b2f359308525009f286d765c0`, KotOR.js `002dfe03b9a59ad2adda6404d9632fc78d5bedff` (all GPL-compatible; no code was ported for these handlers, so there is no `docs/THIRD_PARTY.md` row). Every decision is pinned by a test in the file named in the last column.

| Routine | Decision | Evidence | Test file |
|---|---|---|---|
| `FloatToString`, `PrintFloat` | C `%*.*f`: exact decimal expansion rounded half to even (`0.125` with 2 decimals gives `0.12`, `2.5` with 0 gives `2.`); with 0 decimals the point is kept (`%#.0f`, provisional from content: all nine 0-decimal call sites, the swoop races' meter, camera-shake and distance clip names, drop the last character, so the original's text has one after the digits); width is a minimum, right-aligned with spaces; a negative width left-justifies in its magnitude; a negative `decimals` means 6; negative zero keeps its sign; `NaN` is `nan`, infinities `inf` / `-inf`; width and decimals are capped so the text is at most 65,536 bytes. The documented ranges (width 0..18, decimals 0..9) are not enforced. | xoreos uses `printf("%*.*f")`; reone ignores both arguments; KotOR.js hand-rolls something else. The non-finite spellings are a guess. | `actions_convert.rs` |
| `FloatToInt` | Truncate toward zero; `NaN` is 0; out of range saturates. | The comment says "nearest" but reone (`static_cast`) and KotOR.js truncate. The x87 instruction would give `i32::MIN` for NaN and overflow; ADR-0006 decision 3 prefers saturation. | `actions_convert.rs` |
| `IntToFloat` | `as f32`, nearest even. | | `actions_convert.rs` |
| `StringToInt` | `strtol` base 10: leading ASCII white space, optional sign, digits, stop at the first other byte; no digits give 0; no hexadecimal; overflow saturates. | reone's `stoi` throws, xoreos throws (script gets 0), KotOR.js uses `parseInt`. | `actions_convert.rs` |
| `StringToFloat` | The decimal part of `strtod`: white space, sign, digits with an optional point, optional exponent (a trailing `e` is ignored); `inf`, `nan` and hex give 0.0; correctly rounded once to `f32`; overflow gives `+-f32::MAX`; locale-free. | KotOR.js `parseFloat` would parse `Infinity`; reone throws. Keeping non-finite values out of text input is deliberate. | `actions_convert.rs` |
| `IntToHexString` | `0x` and eight lower-case hex digits of the two's complement. | The comment documents `0x` and 8 digits; xoreos `0x%08x`; KotOR.js differs. | `actions_convert.rs` |
| `ObjectToString` | The object id in lower-case hex without padding; `OBJECT_INVALID` is `7f000000`. | reone `%x`; xoreos prints a debug string; KotOR.js the name. | `actions_convert.rs` |
| Strings (all) | Byte strings: no UTF-8, NUL is an ordinary byte, ASCII-only case mapping (bytes >= 0x80 unchanged). | Single-byte code page; "C" locale. | `actions_string.rs` |
| `GetStringLeft`, `GetStringRight` | Count < 0 or > length gives `""`; count 0 gives `""`; count = length gives the string. | xoreos and reone for "> length"; KotOR.js returns the whole string; xoreos's `Left` also returns `""` at count = length, treated as a bug. | `actions_string.rs` |
| `GetSubString` | `""` for a negative start, a start at or past the end, or a count <= 0; a count past the end is cut at the end. | xoreos; KotOR.js counts a negative start from the end (JavaScript `substr`); reone's version is buggy. | `actions_string.rs` |
| `InsertString` | Negative position gives `""`; a position past the end appends; a result over 65,536 bytes is a `HostError` (the script aborts, as the VM does for any longer string). | xoreos, KotOR.js. | `actions_string.rs` |
| `FindSubString` | Byte index of the first match or -1; the empty needle is found at 0; linear time (Knuth-Morris-Pratt). | reone, KotOR.js, C `strstr`. | `actions_string.rs` |
| `AngleToVector`, `VectorToAngle` | Angles are **degrees**; 0 is +x and angles grow counter-clockwise; `VectorToAngle` returns `[0, 360)` (a negative result that rounds to 360.0 is 0.0); `AngleToVector` reduces its argument modulo 360 first (`fmod`, exact). A NaN or infinite angle gives `(1, 0, 0)`; `VectorToAngle` of the zero vector or a NaN component is 0.0. | KotOR.js (the only reference with both directions); reone passes the angle to `cos`/`sin` as radians, an unfinished port. | `actions_vector.rs` |
| `VectorNormalize` | The zero vector, and any vector with a NaN or infinite component, gives the zero vector; vectors whose squared length under- or overflows are scaled by the largest component first, so the direction is right. | xoreos and reone give NaN (0/0); KotOR.js leaves the zero vector unchanged; a NaN would poison script state. | `actions_vector.rs` |
| `VectorMagnitude` | IEEE `sqrt(x*x + y*y + z*z)` in single precision, no special cases. | | `actions_vector.rs` |
| `RoundsToSeconds`, `TurnsToSeconds` | A round is **3** seconds and a turn **30** seconds. | The comments say 6.0 and 60.0 (inherited from NWN); KotOR.js notes in its source that a round is actually 3.0 seconds in KotOR and implements a turn as `n * 3 * 10`; reone divides by 6. **Low confidence**: it rests on one reference and contradicts the declaration file; confirm against a script whose timing is visible (an effect duration) before relying on it. The four unit routines have 3 K1CP call sites between them. | `actions_vector.rs` |
| `FeetToMeters`, `YardsToMeters` | `0.3048` and `0.9144`. | International units; KotOR.js. | `actions_vector.rs` |
| `abs` | Wraps at `i32::MIN` (two's complement), as the C `abs`. | | `actions_math.rs` |
| Math | See ADR-0006, "Script transcendentals" and section 4. | | `actions_math.rs` |

Open risks recorded by the tests, not resolved by evidence, remain open: the 3-second round and 30-second turn, `FloatToString` with negative arguments and the `nan`/`inf` spellings, `StringToInt` overflow, `GetStringLeft/Right` with a count above the length (if the original returns the whole string, some scripts differ), `ShipBuild` and the `PrintVector` layout.

## 4. Script math

`sin`, `cos`, `tan`, `asin`, `acos`, `atan`, `log`, `pow` and `sqrt`/`fabs`/`abs` are `cotoroid-ncs::actions::math` (`atan2` and `exp` are public for other callers). All are software implementations from IEEE basic operations (ADR-0006 amendment): each evaluates in `f64` and rounds once to `f32`, with an exact Payne-Hanek reduction for `sin`, `cos` and `tan` over the whole finite range. The guaranteed error is at most 1 ulp (below 0.5 ulp plus 10^-6 ulp by analysis); the measured error over 2x10^7 stratified inputs per function is 0 ulp against the correctly rounded `f32` of the `f64` reference. Results are bit-identical on every platform, in debug and release (a pinned checksum test).

**What a script receives at the edges.** The pure functions follow IEEE/C99 and return NaN or an infinity for domain and pole errors (`sqrt(-1)`, `log(0)`, `asin(2)`, `pow(0, -1)`, `tan` at a pole is finite for an `f32` argument); the handlers pass the value through. There is no abort and no clamping: the VM's comparison opcodes use IEEE semantics, `FloatToInt` maps NaN to 0, and the core quantises NaN to 0 at its boundary (ADR-0006 decision 3). Every NaN returned is the canonical quiet NaN `0x7fc00000`, so its bits do not depend on the platform. Full tables of special cases: the module documentation of `math.rs`.

## 5. Stub host

`StubHost::with_handlers(binding, env)` answers every routine that has a bound handler with that handler against a `SimpleEnv`, and every other routine with the typed default of its return type. `CallRecord::handled` says which. `cotoroid-cli ncs run` uses the world-free handlers by default (`--stub-only` restores the stub-only behaviour), seeds the random source with 0 for every script, and reports how many calls were answered by handlers. With the stub alone 34 K1CP scripts aborted on a `DIVFF` fed by a stub zero; with the handlers 25 still do, because their divisors come from world routines that the stub still answers with 0 (for example a creature's hit points).

## 6. Open points

* **Hosts follow the record conventions of section 2** when they create locations and talents; a test in the core should create them through `StructStore` and read them back through the accessors.
* **Presentation routines with a result** need a command from the frontend (movie playing, GUI results, cheat codes); until they are defined the core answers fixed defaults.
* **Pattern routines** are unimplemented until a script needs them.
* **Evidence from the original** for the 3-second round, the `nan`/`inf` spellings and the other open risks of section 3.
* **`HoursToSeconds`** belongs to the core with the module clock.

## 7. In the core's host (ADR-0012 amendment 1)

`cotoroid-core` binds the same handlers (`world_free_binder::<World>`) next to its own, with the core's handler winning when a name is in both (`PrintString`, `Location`, `GetPositionFromLocation`, `GetFacingFromLocation`, `GetDistanceBetweenLocations[2D]`, `EventUserDefined`). `World` is the `ActionEnv`:

* `rng()` is one ChaCha8 stream per world, derived from the world's seed (stream 1; the world's movement draws use stream 0). The draw counts of section 2 hold unchanged; the same seed and the same calls give the same numbers. The stream is world state (saved with it).
* `write_log` appends `(tick, text)` to the bounded script log (4,096 entries; `log_dropped` counts the rest); the entry kind is not kept and a `Timestamped` entry is stamped with the tick.
* `structs()` is a store of 131,072 records whose handles start at 2^32 + 1. The core's own `location` and `event` tables keep the dense handles from 1, so `SignalEvent` or a location accessor of the core never mistakes a store handle for a table entry, and the convention of section 2 for `location` records is not needed by the core (it creates its locations itself, and overrides the two `GetDistanceBetweenLocations` accessors that would otherwise read a store record). The engine builder lists any other un-overridden world-free handler that takes a `location` or `event` argument; for both shipped profiles the list is empty (local test `t1_worldfree_host`).

A call answered by a world-free handler is an implemented call in the core's counters and also counts as a world-free call.


## 8. Objects, shapes, forced moves and plot experience (ADR-0012 amendment 5)

Fourteen routines, in the core's world routines (`script/object_routines.rs`, `shape_routines.rs`, `move_routines.rs`), bound by name and signature (ADR-0009 decision 5). Signatures are the profile's `nwscript.nss`; the synthetic declaration file of the tests declares them with the K1 defaults. The rules are in `specs/scheduler.md` sections 15 to 18.

| Routine | Signature | Rule in one line |
|---|---|---|
| `CreateObject` | `object (int, string, location, int)` | A creature, placeable or waypoint made at run time (a waypoint bears its `.utw` template's tag, or the name given where there is no such template); an item is a floor item (as `CreateItemOnFloor`, ADR-0025 amendment 16); store: invalid; an invalid location: invalid, counted `invalid_location` |
| `GetFirstObjectInShape`, `GetNextObjectInShape` | `object (int, float, location, int, int, vector)` | The entities in a shape, nearest first; a cursor per script run |
| `GetFirstInPersistentObject`, `GetNextInPersistentObject` | `object (object, int, int)` | The occupants of a trigger or encounter |
| `ActionForceMoveToObject` | `void (object, int, float, float)` | A move with a time limit; at the limit the subject is placed at the goal |
| `ActionForceMoveToLocation` | `void (location, int, float)` | The same, to a place |
| `ActionMoveAwayFromObject` | `void (object, int, float)` | Walk to the point at the range on the line from the object |
| `ApplyEffectAtLocation` | `void (int, effect, location, float)` | Visual effects are presentation events; others do nothing |
| `GivePlotXP` | `void (string, int)` | `plot.2da` experience times the percentage to each party member |
| `RevealMap` | `void (vector, int)` | Map state in the snapshot |
| `GetSubScreenID` | `int ()` | `SUBSCREEN_ID_NONE` |
| `SetIsDestroyable` | `void (int, int, int)` | Three flags kept on the creature |
| `GetAttemptedMovementTarget` | `object ()` | The object of the front move, else the last |

K1CP call-site counts in the first module's two areas (`ncs frequency --module`): the two shape routines 32 (16 of each), `ActionForceMoveToObject` 18, `ApplyEffectAtLocation` 15, `ActionMoveAwayFromObject` 8, `CreateObject` 8, `GivePlotXP` 3, `RevealMap` 2, `GetSubScreenID` 1.

## 9. Routines found missing in the first module's scripted runs

Four routines answered with the typed default in scripted runs of the first module and were counted as fallbacks. They are in `script/loose_end_routines.rs`, bound by name and signature. Signatures are the profile's `nwscript.nss`; the synthetic declaration file of the tests declares them. Tests: `crates/cotoroid-core/tests/loose_ends.rs`.

| Routine | Signature | Rule in one line |
|---|---|---|
| `GetStringByStrRef` | `string (int)` | The attached talk table's raw text (no token substitution, KotOR.js); no table, a reference outside it, a negative one or an entry without text: the empty string, counted (`strref_calls`, `strref_missing`) |
| `AwardStealthXP` | `void (object)` | The area's current stealth experience to the target creature through the ADR-0026 award (as `GivePlotXP` does for a plot); a target that is not a creature, or an amount of 0, gives nothing, counted, and makes no `ExperienceChanged` event. The award now needs the enabled flag and empties the pool. |
| `GetCurrentStealthXP`, `SetCurrentStealthXP` | `int ()`, `void (int)` | That amount (starts at 0; a negative value is kept as 0). Stealth mode, the maximum, the enabled flag and the decrement: see the stealth flags below. The amount is saved in `ObjectsState` and left out of the payload while 0, so older Cotoroid saves restore |
| `GetLoadFromSaveGame` | `int ()` | TRUE only while the module-load tick of a world started from a save runs: a start from an original save (`load_from_save`), or a Cotoroid save restored before its first tick. FALSE in a content start, after a module change, and from tick 2 on (a delayed command of the load script sees FALSE). The flag is never saved |
| `PlayRoomAnimation` | `void (string, int)` | Presentation, counted: `room_animation` and the last animation per room (lowercase) in `PresentationStats::room_animations`. The room name is not checked against the module's rooms. No event and no snapshot view (those would be a protocol bump; ADR-0029 decision 8) |

K1CP call-site counts (`ncs frequency --scripts-of`): `AwardStealthXP` 9 scripts, `GetLoadFromSaveGame` 26, `PlayRoomAnimation` 8, `GetStringByStrRef` (the party scripts of the first module). Effect on recorded hashes: these four routines used to emit `ScriptActionUnimplemented` events, which are in the determinism hash; with them built those events are gone, so every first-module hash that reached a call moved.

### Stealth flags

`GetStealthXPEnabled`, `SetStealthXPEnabled`, `GetMaxStealthXP`, `SetMaxStealthXP`, `GetStealthXPDecrement`, `SetStealthXPDecrement` are real (`script/stealth_routines.rs`); `SetMaxStealthXP(n)` lowers the pool to `n` when it is above it (it no longer fills it) and `SetCurrentStealthXP` stops at the maximum (ADR-0024 amendment 22); the decrement is subtracted from the pool for each detection of a party member. `AwardStealthXP` now gives the pool only when the enabled flag is set and then empties it (it used to give it always and keep it). Provisional; see `specs/perception.md` section 9.

## 10. The routines K1CP called with no handler

At the start of this work `ncs frequency --profile k1-patched` listed 16 routines with call sites and no handler (23 of 353,806 call sites). They are in `script/remaining_routines.rs`, bound by name and signature; `GetButtonMashCheck` (no call site) is bound with its setter. Every answer is counted by name in `ObjectsStats::remaining` (tooling, not saved). Tests: `crates/cotoroid-core/tests/mechanics_69c.rs`, `mechanics_69c_perception.rs`, the unit tests of the file. Every rule below is **provisional** unless a source is named.

| Routine (K1CP sites) | Signature | Rule in one line |
|---|---|---|
| `YavinHackCloseDoor` (4) | `void (object)` | The declaration calls it a hack that closes doors properly. An open door closes at once with its `OpenStateChanged` event (by the caller, else the door) and its `OnClosed` hook; a closed door or a non-door changes nothing, counted |
| `PauseGame` (2) | `void (int)` | The flag is kept (`ObjectsState::paused`, saved while set); the simulation has no pause, a frontend pauses its own clock |
| `SetButtonMashCheck` (1), `GetButtonMashCheck` (0) | `void (int)`, `int ()` | The number is kept and read back; the combat tutorial's prompt is the frontend's |
| `HoursToSeconds` (1) | `float (int)` | 3,600 seconds an hour: the core's clock (`GetTimeHour`) runs at real time and the declaration says only that the result depends on the module's minutes per hour, which the core does not read |
| `StartCreditSequence` (2), `IsCreditSequenceInProgress` (2) | `void (int)`, `int ()` | **Excluded** (the credits are a movie, as `PlayMovie`): counted, nothing runs, never in progress |
| `PlayVisualAreaEffect` (2) | `void (int, location)` | Counted only (`visual_area_effect` in the presentation counters): the effect id names no table the declaration gives, and a wrong `visualeffects.2da` row would draw the wrong effect |
| `SetMaxHitPoints` (1) | `void (object, int)` | "Maximum AND current hit points will be `nMaxHP`": the sheet's maximum is set so the **derived** maximum is the number (the Constitution and feat adjustments are taken off), the current points become the number. A number below 1 or an object with no sheet changes nothing, counted |
| `MusicBackgroundGetBattleTrack` (1) | `int (object)` | The track a script chose (`MusicBattleChange`), else the area's `MusicBattle`, else -1; not an area: -1, counted |
| `GetMetaMagicFeat` (1) | `int ()` | KotOR has no metamagic: 0 for a caller object, -1 for none (the declaration) |
| `GetLastPlayerDied` (1) | `object ()` | The dead player character, else the dead party member with the highest handle, else `OBJECT_INVALID`. The core keeps no death list and does not fire a module player-death hook |
| `GetFoundEnemyCreature` (1) | `object (object)` | "The found enemy creature on a pathfind": the nearest living creature hostile to the target that it sees or hears (distance, then handle). Core paths do not stop for enemies |
| `GetCreatureMovmentType` (1) | `int (object)` | `MOVEMENT_SPEED_IMMOBILE` for a non-creature (the declaration) and for a held or entangled creature, `MOVEMENT_SPEED_PC` for a party member, else `MOVEMENT_SPEED_NORMAL`; the creature's own `moverate` row is not kept |
| `GetCheatCode` (1) | `int (int)` | FALSE; no cheat console, counted |
| `DuplicateHeadAppearance` (1) | `void (object, object)` | Counted: the head model is static in the module view and a head swap has no event (it would be a protocol change). Both must be creatures, else counted invalid |
| `DoSinglePlayerAutoSave` (1) | `void ()` | Counted, and `CoreEvent::AutoSaveRequested { tick }` is emitted (ADR-0057): saving is the host's, and Cotoroid saves are named |

After it `ncs frequency --profile k1-patched` lists 0 routines with call sites and no handler, apart from none: the two credit routines are bound as counted exclusions, so they are handled in the table's sense.

## 11. Getters (ADR-0046 amendment 2)

`script::read_trace::GETTERS` lists the core routines that read the world and change nothing saved or hashed, so the core may call one again to see whether its answer moved (the reply record checks a hub's last pick this way). Counters in `#[serde(skip)]` fields and the run's own frame iterators are allowed. A routine joins only after its handler and helpers have been read. Left out on 2026-12-07: `GetFirstItemInInventory` and `GetNextItemInInventory` (they move the item store's saved cursor). `GetGlobalNumber`, `GetGlobalBoolean` and `GetGlobalString` count an undeclared name in saved state, so a read trace that meets one is not checkable. `cotoroid_ncs::actions::pure_routine_names` lists the world-free routines whose answer follows from their arguments (maths, vectors, units, conversions, strings).

## 12. KotOR II routines that change the world's rules or objects (`k2_world_routines.rs`, `script/duel.rs`; ADR-0012 amendments 31 and 34)

All nine are KotOR II's only (`ONE_GAME_ROUTINES`). Every rule marked PROVISIONAL is an open question.

| Routine | Signature | Rule in one line |
|---|---|---|
| `AdjustCreatureAttributes` (833) | `void (object, int, int)` | The creature's base ability (`ABILITY_*` 0 to 5) moves by the amount and wraps as a byte, any creature with a sheet; maximum hit and Force points follow as for a level-up ability point (`follow_base_abilities`); a bad ability or object is counted `adjust_attribute_refused` |
| `SetForfeitConditions` (826) | `void (int)` | The `FORFEIT_*` flags in force (0 clears); saved in `ScriptState::rules`, and taken along to the next area |
| `GetLastForfeitViolation` (827) | `int ()` | The single flag last broken, 0 for none |
| `SpawnMine` (788) | `void (int, location, int, int, object)` | A trigger mine of `traps.2da` row n; DCs are base plus `detectdcmod`/`disarmdcmod`; no creator: `STANDARD_FACTION_HOSTILE_1`, hidden until found; a creator: its faction and creator, known to the party if the creator is in it; a missing row or location: counted `spawn_refused` |
| `GetOwnerDemolitionsSkill` (793) | `int (object)` | The creator's Demolitions as `GetSkillRank` read it when the mine was placed; 0 with no creator or for a non-mine |
| `DetonateMine` (857) | `void (object)` | The trap can no longer fire; a trigger or placeable is removed at once; no damage, no script (a behaviour description says the script runs: open); a non-trap: counted `detonate_refused` |
| `RemoveEffectByID` (867) | `void (object, int)` | Removes every effect of the creature whose first number it is, of any type (ADR-0012 amendment 34); an effect a worn item gives stays |
| `RemoveEffectByExactMatch` (868) | `void (object, effect)` | Removes the first effect of the same kind and the same first two numbers |
| `SetDisableTransit` (860) | `void (int)` | TRUE: the map's return button is refused. Doors, transition triggers and `StartNewModule` do not read it. Starts as the area's `DisableTransit` field says; ends with the area (medium; ADR-0012 am. 35) |

The duel flags are read where the party acts: `start_cast` (1, 2, 128), `equip_item` (4, 8, 16, 32, 64) and `start_round` (from what is in the hands only; what is worn on the body is read when it is put on). Every offence queues the area's `OnUserDefined` with event 4001 (`FORFEIT_EVENT`).
