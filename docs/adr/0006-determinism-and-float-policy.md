# ADR 0006: Determinism and float policy

- **Title:** Determinism and floating-point policy for the simulation crates
- **Status:** Accepted
- **Date:** 2026-10-22 (amended 2026-10-22: script transcendentals)

## Context

ADR-0001 (decision 8) requires same-binary determinism and says that bit-exact floating-point results across platforms are not a goal, and that the float policy would be recorded here. Replay tests, the determinism hash, saves and the walkmesh all depend on it. The core-side walkmesh is built (pathfinding, collision, line of sight) on this policy, so it has to be fixed before that code exists.

The situation today:

- Original content is float-heavy. Positions and orientations in GFF, walkmesh vertices, LYT room offsets and the `ValLocation` records in saves are all `f32` metres or radians. `cotoroid-formats` mirrors those values as stored, and `cotoroid-save` reads them as `f32`.
- The core's state is already integer. `cotoroid-protocol::Position` holds `i64` millimetres, `World` moves entities with integer steps, `MAX_ABS_COORD_MM` (1000 km) bounds every coordinate so that intermediate integer maths stays in range, and `determinism_hash` is SHA-256 over the JSON of integer-only events and snapshots.
- Floats are not a problem in themselves. IEEE 754 requires `+`, `-`, `*`, `/` and `sqrt` to be correctly rounded, so every conforming platform returns the same bits for the same inputs. Rust does not contract `a * b + c` into a fused multiply-add on its own, and it has no `-ffast-math`. What is not reproducible is everything else: `sin`, `cos`, `atan2`, `exp`, `powf` and friends are forwarded to the platform's `libm` (or to compiler intrinsics that end up there), whose results differ in the last bit between operating systems, C libraries and library versions. `f32::mul_add` is a fused operation that falls back to a software or `libm` path where the hardware has no FMA.
- Geometric predicates evaluated in floating point are fragile independently of platform: the sign of a cross product of nearly collinear points can be wrong, and "inside the triangle" then depends on rounding. A walkmesh test that is right on one machine and wrong on another, or that flips between two builds of the same source, would be an unreproducible gameplay bug.

The decision is about where floats may exist, where they must be turned into integers, and how the rule is enforced rather than relied upon.

## Decision

1. **Determinism target.** The same binary, given the same seed and command sequence, produces the same events and snapshots and therefore the same determinism hash. That is required and tested. Bit-exact equality *between* platforms or compiler versions is **not** a goal (ADR-0001, decision 8). Designs are preferred that get cross-platform equality for free, and the rules below are chosen so that the state path has no platform-dependent operation in it.

2. **Core state is integer.** Positions are `i64` millimetres in the protocol and `i32` millimetres in the geometry helpers (a coordinate is at most `MAX_ABS_COORD_MM` = 10^9, which fits `i32`). Orientations are **fixed-point integers** (an angle as a fraction of a turn); the exact unit is fixed by the ADR or amendment that first puts an orientation into core state, and it is never a float. No `f32` or `f64` is stored in the world, in an entity, in a command, an event or a snapshot.

3. **Quantise once, at the boundary, and the integer is the authority.** A float read from content (or received from a frontend) is converted exactly once, when it enters the core, by `cotoroid_core::quantise_mm(f32) -> i32`:
   - input unit is metres; `mm = value * 1000`, computed in `f64`. This product is exact: an `f32` has a 24-bit mantissa, 1000 is below 2^10, so the product fits in 34 bits and an `f64` holds it without rounding;
   - the result is rounded to the nearest integer, **ties to even** (`0.5 -> 0`, `1.5 -> 2`, `2.5 -> 2`, `-0.5 -> 0`, `-1.5 -> -2`; for example 0.0625 m is exactly 62.5 mm and becomes 62, while 0.1875 m is 187.5 mm and becomes 188). The rounding is written out with integer conversions and one exact subtraction. It does not call `f64::round`, `round_ties_even` or any `libm` function;
   - the result **saturates** to `+/-MAX_ABS_COORD_MM`; `+inf` and `-inf` map to the bounds; **`NaN` maps to `0`**;
   - the function is symmetric (`q(-x) == -q(x)`) and monotonic.

   From that point the integer is the value. The original float is never re-read, re-derived or compared against; saving, hashing, comparing and replaying all use the integer. Converting back to a float for a frontend (`mm / 1000`) is a presentation step and never feeds back.

4. **Geometric predicates are exact integer arithmetic.** Point-in-triangle, orientation (`orient2d`), segment crossing and intersection, and line of sight use the quantised integer coordinates with widened intermediates (`i64` where the bound proves it fits, `i128` otherwise), so the answer is exact and the same for every build. With `|coord| <= MAX_ABS_COORD_MM`, a cross product has magnitude at most 8x10^18 by the loose bound (4x10^18 in fact), below `i64::MAX`; for arbitrary `i32` inputs the helpers use `i128` and never overflow or panic. Distances are compared as squared integers (`i128`), not by taking square roots. Boundary cases (points on an edge, collinear overlap, touching endpoints) have a defined, tested answer: containment is inclusive of edges and independent of winding.

5. **Where floats are allowed.**
   - In `cotoroid-formats`: the readers and writers mirror the files, so they hold `f32` exactly as stored. They do no maths on them beyond what a format needs.
   - In `cotoroid-save` and `cotoroid-resources` as *carried data* (for example the `f32` fields of a saved location). They are converted with `quantise_mm` when they enter core state.
   - In frontends (`cotoroid-godot`), where Godot's own types are `f32`/`f64`, for interpolation and rendering. Values going back to the core are quantised with the rule in decision 3.
   - **Inside the simulation crates** (`cotoroid-core`, `-ncs`, `-rules`, `-save`, `-resources`, `-protocol`), a float in a state-affecting path is limited to IEEE basic operations: `+ - * /`, unary minus, `sqrt`, `abs`, comparisons, `min`/`max`, conversions, and exact rounding to an integer value (`floor`, `ceil`, `trunc`, `round`). Any value computed this way is quantised before it enters state. The NCS VM, which has a float type, follows this too.
   - **Banned in simulation code, in any build:** every non-basic float function: `sin`, `cos`, `tan`, `asin`, `acos`, `atan`, `atan2`, `sinh`, `cosh`, `tanh`, `asinh`, `acosh`, `atanh`, `exp`, `exp2`, `exp_m1`, `ln`, `ln_1p`, `log`, `log2`, `log10`, `powf`, `powi`, `cbrt`, `hypot`, `sin_cos`, and `mul_add`, for both `f32` and `f64`. If a transcendental is ever needed, it is implemented over integers or fixed-point (lookup table with integer interpolation) or taken from a pinned pure-Rust implementation that does not call `libm`, and it is introduced by an amendment to this ADR with tests.
   - **No `f32` or `f64` in the determinism hash input.** The hash covers protocol events and snapshots, which therefore contain no float fields.

6. **Why `sqrt` stays allowed but `mul_add` does not.** `sqrt` is a basic IEEE operation and correctly rounded everywhere. `mul_add` is the one explicit fused operation: it is deterministic in value (a single rounding) but its implementation falls back to the platform when there is no FMA instruction, and an optimiser contraction of `a * b + c` is not something Rust does today and must not become something we rely on. Banning `mul_add` keeps a future "optimise with FMA" change from silently altering state.

7. **Tick ordering is unchanged.** The order in which entities are updated within a tick, the fixed tick and the batching of commands remain as ADR-0001 states. This ADR only adds that none of those steps may consult a float outside the rules above.

## Enforcement

- **Clippy.** `clippy.toml` lists the banned float methods under `disallowed-methods`, as `f32::<name>` and `f64::<name>`, each with a reason that cites ADR-0006. Both the method form (`x.sin()`) and the path form (`f32::sin(x)`) are caught. `cargo clippy --workspace --all-targets -- -D warnings` is a quality gate (AGENTS.md), so the ban applies to tests as well. A place that needs one of these methods for a legitimate reason (the Godot adapter, `cotoroid-formats`, a test that computes an expected value) carries a narrowly scoped `#[allow(clippy::disallowed_methods)]` with a comment pointing at this ADR. At the time of writing nothing needs one: no crate calls a banned method.
- **Conformance test.** `crates/cotoroid-conformance/tests/float_policy.rs` (a) scans the non-test sources of the simulation crates (core, protocol, resources, save, and ncs/rules when they exist) for the banned method names, as `.name(` and `f32::name`/`f64::name`, ignoring comments, string literals and `#[cfg(test)]` items, with a line-level `// float-policy: allow(<reason>)` marker and a file allowlist (empty) as the only exemptions; the scanner itself has a test proving it detects a violation; (b) checks that `clippy.toml` still contains every entry with a reason citing this ADR, so nobody removes them silently; (c) checks that no `f32`/`f64` type appears in `cotoroid-protocol`; (d) checks `quantise_mm` against an independent integer-only reference over a sweep of the whole `f32` range and over every sixteenth of a metre (where exact ties occur).
- **Unit and property tests** in `cotoroid-core::geometry`: rounding ties, NaN/inf, saturation, symmetry, monotonicity, antisymmetry and cyclic invariance of `orient2d`, containment independent of winding, segment crossing cases, and extreme `i32` coordinates that must not panic.
- **Review.** A new dependency on a math crate, or any `allow` of the lint in a simulation crate needs an explicit note in the pull request referring to this ADR.

## Consequences

- The state path contains no platform-dependent operation, so the replay hash is the same on every platform by construction, not by luck. The same-binary guarantee holds trivially, and cross-platform equality is available if wanted.
- Walkmesh queries are exact. There is no epsilon in the core: "on the edge" is decided by integer equality.
- A millimetre grid loses sub-millimetre detail of the original content. The original game works in `f32` metres, where float spacing near 100 m is about 8 micrometres, so quantisation is a deliberate approximation: it can move a point by up to 0.5 mm, and in rare cases it can change which side of a face edge a point falls on. Where that matters for fidelity, it is visible in conformance data and can be revisited by an amendment (for example a finer unit), because it is confined to `quantise_mm` and the stored unit.
- Content that is non-finite or very large is made safe at the boundary instead of poisoning state: NaN becomes 0 and extremes saturate. This hides some bad data, so loaders should count how often saturation or NaN replacement happens and report it.
- Authors of simulation code cannot reach for `atan2` for headings or `powf` for falloff. Angles need fixed-point tables and integer maths. This costs work when combat, steering and animation arrive, and that work is the price of reproducibility.
- Frontends keep full freedom to use floats and libm for rendering, but cannot influence state except through quantised commands.

## Alternatives considered

- **Floats in the core with epsilon comparisons.** Rejected. Epsilons hide, rather than remove, platform and build differences, make predicates non-transitive, and still need a rounding rule at every comparison.
- **Fixed-point everywhere with a finer unit (for example micrometres).** Rejected for now. Millimetres match the existing protocol, fit `i32` over the permitted range, and keep cross products inside `i64` for the permitted range. The unit is isolated enough to change by amendment.
- **Allow libm functions and rely on a single pinned toolchain.** Rejected. It satisfies same-binary determinism today but fails silently when the standard library or linker changes, and it forecloses cross-platform equality.
- **A softfloat crate (for example `libm` or `softfloat` in pure Rust) for all float maths.** Rejected as the default: it is slower and still leaves the geometry-predicate robustness problem. It stays available as the pinned pure-Rust option for the rare transcendental the core may need.
- **Robust adaptive floating-point predicates (Shewchuk).** Rejected. They solve exactness for floats but are complicated, and integer coordinates make exactness trivial.
- **Round half away from zero (`f64::round`) for quantisation.** Rejected. Half-to-even is unbiased, symmetric and has no sign special case; away-from-zero is also symmetric but biases magnitudes upward. Half-to-even is also what IEEE conversion uses by default, so a hand-written routine is easy to cross-check against any reference.
- **Unspecified rounding at each call site.** Rejected. Different loaders would quantise differently, and saves and replays would not agree.

## Follow-ups

- The core walkmesh (face lookup, adjacency, pathfinding, collision, line of sight) is built on `cotoroid-core::geometry` and this ADR. Walkmesh vertices from `cotoroid-formats` are quantised with `quantise_mm` at load, and face normals and plane distances are recomputed from the integer vertices rather than read from the file as floats.
- Evidence from a scan of real walkmesh files for the walkmesh design (`specs/formats/walkmesh.md`, "Real files"): of 1,202 vanilla WOK, 45 contain degenerate faces (112 zero-area faces, 3 with a repeated vertex index), 24 have AABB leaves whose box misses their triangle (worst overshoot 0.73 m) and 1 has an AABB tree that leaves 30 faces uncovered. The integer predicates must therefore define their answer for degenerate triangles (they do: a degenerate triangle contains only the points of its segments), and the core should build its own spatial index from the quantised faces instead of trusting the file's AABB tree. PWK files store no normals at all, which agrees with recomputing normals and plane distances from the integer vertices.
- The first change that stores an orientation in core state defines its fixed-point unit (a candidate is 1/65536 of a turn in an `i32`) and its trig tables, by amendment to this ADR.
- `cotoroid-godot::stepper::frontend_m_to_core` currently rounds frontend input with `f64::round` (half away from zero). Align it to the rule in decision 3, or route it through a shared helper, in the next change to the Godot adapter.
- Add loader counters for saturated and NaN coordinates, and surface them in `formats scan` or `doctor`.
- When `cotoroid-ncs` lands, its float opcodes are limited to the operations in decision 5; engine actions that need trigonometry go through the fixed-point tables.
- Consider a nightly CI job that builds and replays on a second platform to measure, not assume, cross-platform equality.

## Notes for review

- Decision 5 permits `floor`, `ceil`, `trunc` and `round` on floats in state paths. They are exact operations (the result is always representable) and implemented by hardware or an exact fallback, so they do not threaten reproducibility, but they are not on the intrinsic "basic operations" list. They are included deliberately and are not banned by the lint.
- The prompt asked for round-half-to-even and also named `f64::round_ties_even` as an option. I did not use it: whether it compiles to a native instruction or a `libm` call depends on the target's instruction set (for example x86-64 without SSE4.1), so a hand-written routine is the safe choice. This is why the ADR says the rounding is written out.
- The exact `|cross| <= 8x10^18` bound in decision 4 is loose: within the permitted square the true maximum is 4x10^18, since twice a triangle's area cannot exceed the square's area. The helpers do not rely on the tighter figure, and `orient2d` saturates rather than wraps outside the range.
- Existing code argues for one small change that this ADR does not make: `cotoroid-godot::stepper::frontend_m_to_core` rounds half away from zero in `f64`, which differs from the core's rule at exact ties. It is listed under Follow-ups and does not affect determinism, because the rounded integer is what enters the core.
- `cotoroid-save` carries `f32` locations and orientations. The ADR lets the reader keep them as stored and requires quantisation when they enter core state, which happens later, so there is no conflict today.

## Amendments

- **2026-10-22, ADR-0010.** The first orientation in core state is the entity facing of protocol v2: `Facing(u16)`, a binary angle with 65,536 units per turn (not the `i32` candidate named in "Follow-ups"; a `u16` holds exactly one turn and wraps). Direction vectors become facings through an integer CORDIC `atan2` (`cotoroid_core::angle`, constants checked against a float reference in a test); bearings through one multiplication, `floor` and half-to-even rounding. `cotoroid-godot::stepper::frontend_m_to_core` now rounds half to even through `cotoroid_core::round_half_even_saturating`, closing that follow-up.
- **2026-10-22.** Script transcendentals in software; see below.
- **2026-10-22, ADR-0015 (accepted).** The CORDIC gains its rotation mode: `cotoroid_core::angle::unit_vector(Facing)` turns a facing into an integer unit vector scaled by 2^30, with the existing constants (decision 2), checked against a float reference in a test (the oracle call scoped by `#[allow(clippy::disallowed_methods)]` that cites this ADR) and pinned by a checksum over all 65,536 facings. No rule changes; the lint list is unchanged. *Implemented:* rotation from `(2^62 / K, 0)` with the gain constant `2^62 / K` (checked against a float product in `cordic_gain_matches_float_reference`), nearest-quarter-turn reduction applied exactly, cardinal facings exact and opposite facings exactly antipodal; the worst error against the float reference over all 65,536 facings is 8.1 units of `2^-30` (the `ATAN_TABLE` rounding; the test allows 10), FNV-1a checksum `0xe69b2a1a24bb8421` (`unit_vector_checksum_is_pinned`).

### 2026-10-22: script transcendentals

Status is unchanged (Accepted). This amendment introduces the "pinned pure-Rust implementation that does not call `libm`" that decision 5 allows, and settles the NCS follow-up above. Nothing in the decisions or the lint list changes.

**Context.** The scripts of the game call `sin`, `cos`, `tan`, `asin`, `acos`, `atan`, `log`, `pow`, `sqrt` and `fabs` as engine actions, and the vector routines need an arc tangent and a sine and cosine (`AngleToVector`, `VectorToAngle`). Their results enter script variables and can become timers, positions and branch conditions. The follow-up proposed fixed-point tables for such routines; that is the right tool for the core's own orientation state (defined by the ADR-0010 amendment above as the `Facing(u16)` binary angle) but it cannot reproduce what a script computes with an `f32`.

**Decision.**

1. The script math lives in `cotoroid-ncs::actions::math` and is written only with the operations of decision 5: `+ - * /`, unary minus, `sqrt`, comparisons, `abs`, `copysign`, `floor`, `trunc`, bit casts, int/float conversions and integer arithmetic. `f64` intermediates are allowed (the basic operations are exactly rounded in `f64` as well); a table of 2/pi (448 bits) is data, not a platform function. No `libm`, no new dependency, no `mul_add`; the clippy ban and the conformance scan (`float_policy.rs`, which already lists `cotoroid-ncs`) apply unchanged.
2. Each function evaluates in `f64` and rounds once to `f32`. `sin`, `cos` and `tan` use an exact Payne-Hanek reduction for every `|x| >= pi/4` (integer arithmetic on the `f32` mantissa and the 2/pi table, then a double-double reduced angle), so they are accurate over the whole finite range. The guaranteed error is at most 1 ulp (below 0.5 ulp plus 10^-6 ulp by analysis); the measured error over 2x10^7 stratified inputs per function, and over 4x10^5 arguments near multiples of pi/2, was 0 ulp against the correctly rounded `f32` of the `f64` reference.
3. **Edge cases are IEEE/C99.** Domain and pole errors return NaN or an infinity, the engine-action handlers pass them to the script unchanged (no abort, no clamping), and every NaN returned is the canonical positive quiet NaN `0x7fc00000` (an integer test on the bits, so it does not depend on the platform's default NaN or on optimiser choices). A non-finite value reaches core state only through the quantisation of decision 3 (NaN becomes 0).
4. **Float `%` (`fmod`)** is also admitted in simulation code where an argument must be reduced exactly (`AngleToVector` reduces degrees modulo 360). C requires `fmod` to be exact, so every implementation returns the same bits; it is not among the banned names.
5. The results are bit-identical on every platform by construction and in debug and release builds; `results_are_deterministic_and_pinned` hard-codes a checksum over a fixed sample of every function, so a change of algorithm is a deliberate edit of that constant.

**Consequences.** Script routines get platform-independent trigonometry and logarithms at the price of speed (not measured; the eleven math routines have 27 K1CP call sites in all) and of about 1,200 lines to maintain (documentation and unit tests included). The ban stays in force for everything else; a new transcendental needs the same treatment (software, tested against an `f64` oracle in tests, with the oracle call scoped by `#[allow(clippy::disallowed_methods)]` that cites this ADR). Orientation in core state is still a fixed-point integer (decision 2).
