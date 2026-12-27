<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# ADR 0049: The real minigames

- **Title:** The swoop race and the turret game played tick by tick in the core, on integer state, from the area's `MiniGame` struct, its layout, its track models and its scripts
- **Status:** Accepted (2026-11-04). The open decisions below stay on their provisional defaults until answered. Every value not marked as content is provisional.
- **Date:** 2026-11-04
- **Protocol:** v35 to **v36** (reserved for this). Additions only; no existing encoding changes.
- **Save / fingerprint:** the container and the content fingerprint do not change. A session is not saved (decision 8). As with every bump, ADR-0031 decision 5 refuses every checkpoint, Cotoroid save and recording made under v35.
- **Amends:** ADR-0041 (the option gains a fourth value; the stand-in itself is frozen), ADR-0014 and ADR-0016 (one more context row), ADR-0013 decision 6 (one more admissible command), ADR-0012 (what the minigame phase of the tick does), ADR-0031 (one more save refusal; the declaration is read again on restore).
- **Applies without amending:** ADR-0006 (numeric policy; decision 4 fixes the units), ADR-0001 (the core contract).
- **Sources, in rank:** the content; a behaviour description (provisional and unverified throughout); reference engines (read only for structure, nothing taken or ported, so no `docs/THIRD_PARTY.md` entry).

## Context

ADR-0041 ends a minigame module without playing it: one synchronous session inside a single tick, on a virtual clock and `f32` state in a host field that no snapshot, save or hash sees. Its results are numbers the content computes from a craft that nobody steers. PLAN §7 item 12 asks for the real game, with the stand-in kept as a Settings option.

Most of the rules are already the content's (ADR-0041 amendment 1). What the engine owes is motion, input, collision, shots and the routines, in real ticks. Three things found while drafting this change the design.

### Found: forward motion and fighter paths are in the track models

The forward scale and the fighters' durations are not engine constants. They are the keyframes of the follower's `Track` model.

The player's track model on each of the three race areas is a `track` animation of two keys over 48 s, whose hook node travels 4980 units on one race (a rate of 103.75 units per second at animation rate 1, a scale of 1.0375 against a nominal 100) and 4699.82 units on the other two (97.9129 per second, a scale of 0.97912913). The six turret fighters have `track` animations of 425 to 753 position keys, 15.5 to 561 units from the origin, lasting 43.033, 48.8, 51.3, 61.7, 84.1 and 54.567 s.

`MovementPerSec` is 100 in all four areas. So the race's forward motion is playback of the player's track at rate `speed / MovementPerSec`, with no per-module constant (rule 7), and `FORWARD_SCALE` is not needed by the real game. It also means the fighters' motion curves are readable content. The reading is an inference from an exact numeric match, and stays provisional (Q1).

### Found: the layout and collision geometry exist

- **Four modules** declare a `MiniGame` struct: three swoop-race modules (`Type` 1) and the turret module (`Type` 2). All modules of the profile were loaded and scanned.
- **The LYT** places them: 30, 31 and 31 tracks with 22 obstacles each on the three race tracks, 7 tracks and 1 obstacle on the turret. `cotoroid-formats::lyt` already parses both lists; the core does not use them.
- **Race obstacles have no radius in the area file.** The three obstacle and pad models read each have a node `hitbump`, a 12-face mesh with an AABB tree (flags `0x221`), offset in the model: obstacle boxes 4.8 × 8.4 × 17.1, the pad's 10.8 × 113.8 × 11.3. Followers do have `Sphere_Radius` (craft 3; pads 2 or 3; turret craft 40, fighters 20).
- **Tunnelling.** At the nominal gear-5 speed of 435.75 units per second the craft moves 7.26 units per 60 Hz tick, more than craft radius plus pad radius (5 or 6). A per-tick overlap test would miss pads, so the tests are swept (decision 7).

| Field of the area file | Races | Turret |
|---|---|---|
| `LateralAccel`, `UseInertia` | 300, 1 | 1200, 0 |
| Clip, `CameraViewAngle` | 0.1 to 40000, 65 | 0.1 to 2000, 65 |
| Enemies | 29, 30, 30, all `Trigger` | 6, none `Trigger` |
| Player `Invince_Period`, `Hit_Points` | 0.3; 999 (first race), 9999 | 0; 3000 |
| Player `Num_Loops` | 1 (first and third race), -1 (second) | -1 |
| Player script slots filled | `OnCreate`, `OnHeartbeat`, `OnFire`, `OnHitFollower`, `OnHitObstacle` | `OnHeartbeat`, `OnDamage` |
| Enemy script slots filled | none | `OnCreate`, `OnDeath` |
| Player tunnel | 0 (the content sets ±20 in gear 1) | X +45 / -2, Z ±9999, `TunnelInfinite` (0,0,1), `Start_Offset_X` 7 |
| Banks | one, damage 0 | player 2 × (30, every 0.3 s, speed 300, life 3); fighter 1 × (10, 0.4, 200, 2), `Sensing_Radius` 200, `Inaccuracy` 0.01, spreads 70 |
| `DoBumping` | 0 | 0 |

Turret aim: the numbers fit the player's offset being a rotation in degrees (start 7, range -2 to 45, Z unbounded). That is an inference (Q5).

### Found: the engine does not know the gear

The gear, the race state and the time origin live in the content's scripts and globals. The engine sees target speeds and acceleration. The craft's `Models` list holds camera, damage and, on the turret, HUD models, and `SWMG_PlayAnimation` has 111 call sites in 23 scripts. The race scripts also format numbers into strings. So the content probably draws its own readouts through model animations. That is inferred from the routine mix; no script text was read.

## Decision

### 1. The option becomes a mode

```rust
pub enum MinigameMode { #[default] Off, Win, Lose, Play } // was MinigameStandIn; the words off, win, lose, play
```

Still a host option: not saved, hashed or in a snapshot, kept by a transition, applied again after a load.

- **`Off` stays the default of a `World`** and still means an inert module. So no run changes unless it asks for `Play`.
- `Win` and `Lose` are the frozen stand-in (decision 13).
- `from_word("play")`, today an alias of `Off`, now means `Play`. Existing scripted runs pass `--minigame=win`, and none passes `--minigame=play`.
- Godot keeps the key `minigames/stand_in`: on is `Win`, off is now `Play` (it was `Off`). The empty module is no longer reachable from Settings. Its default is the first open decision below.

### 2. Where it lives

In `cotoroid-core`, since it needs the world, the scripts and the transition path.

```
crates/cotoroid-core/src/minigame/
  mod.rs        MinigameMode, MinigameHost, phase dispatch, follower handles, stats
  decl.rs       MinigameDecl and parse (moved, extended); f32 as stored
  standin.rs    the ADR-0041 session (moved, behaviour frozen; keeps its f32)
  play/
    assets.rs   tracks, layout and hitboxes read at module load
    compile.rs  the one quantisation boundary from decl and assets to integers
    fixed.rs    Micro arithmetic, track sampling, rotation
    collide.rs  swept sphere and box tests
    session.rs  PlaySession and one step
    guns.rs     banks, bullets, enemy fire
    view.rs     MinigameView, MinigameSceneView
    policy.rs   headless policies, functions of the view
```

Followers are not entities: no walkmesh, perception or combat. The follower handles of ADR-0041 decision 4 stay.

### 3. How it steps

The core contract is unchanged: `step(commands) -> (events, snapshot)` at 60 Hz, one simulation step per world tick. `minigame_phase` keeps its slot (after the script, dialogue and presentation phases, before the transition phase).

**Opening.** As the stand-in: armed on entry, opened in the tick after the entry once the load and enter scripts have run. `OnCreate` runs for enemies, obstacles, then the player. `PlayContext::Minigame { kind }` and `CameraOwner::Content` are set; a steer stops (`SteerStopReason::Minigame`); `CoreEvent::MinigameOpened` is sent. Steps start in the next tick.

**One step**, in this total order:

1. `clock_ticks += 1`.
2. The craft, from the held input: forward (decision 5), then offset or aim.
3. Followers with a moving track advance, in index order; a wrap runs `OnTrackLoop`.
4. If fire is held and the craft lives: player banks whose timers are due fire, then the player's `OnFire` runs.
5. The player's `OnHeartbeat`, then the other followers' in index order. Every step.
6. Enemy banks fire, in index then bank order (decision 6).
7. Bullets move, in id order, and hit what they cross (decision 7).
8. The craft's swept contacts: enemies in index order, then obstacles (decision 7).
9. Deaths: every follower at 0 hit points or less and not yet dead, in index order: `OnDeath`, `MinigameFollowerDied`.

Commands act in phase 1 of the tick, so input reaches the same tick's step. Continuations queued by these scripts are due no earlier than the next tick's script phase, since the phase comes after that one.

**The end is the content's, and it needs no detection.** `StartNewModule` is performed by the transition phase; the session dies with the module (`MinigameClosed`, then the ordinary transition). After `EndGame` steps stop. There is no `mg_enders` scan and no session limit, since a player may sit for as long as they like. Until the module changes the craft goes on moving and its scripts go on running, so their own finished state governs them.

| | Stand-in (ADR-0041) | Play |
|---|---|---|
| Runs | a loop inside one tick | one step per tick |
| Clock | virtual, 10 ms | `clock_ticks`, 1/60 s |
| Input | a virtual player | commands |
| State | `f32`, host | integers, core state, in the snapshot |
| Forward | `FORWARD_SCALE` 1.0 | the track model |
| Shots | every shot hits | bullets fly |
| Pads, obstacles | none | swept contacts |
| The end | a scan for ender programs, 10 minutes at most | the module changes |

**Pause.** The core does not know a minigame is paused: the frontend stops stepping, as with any pause, and that is deterministic because no tick runs. `MinigameInput` is admissible while paused, so a key released during a pause is not stale; `MinigameAim` is not (`NotWhilePaused`).

### 4. Numbers (ADR-0006)

No `f32` or `f64` in a `PlaySession`, a command, an event or a view. Floats exist only in `decl.rs` and `assets.rs` as carried data, and at the routine boundary. They are quantised once, in `compile.rs` or by the setter, with `round_half_even_saturating` in `f64` (non-finite: NaN is 0, infinities saturate). Basic IEEE operations only.

| Quantity | Type | Unit | Note |
|---|---|---|---|
| Clock | `u64` | ticks | ms read as `ticks * 1000 / 60`, floor, plus noon |
| Speed, target, minimum, acceleration, lateral acceleration, lateral velocity | `i64` | `Micro`, 10⁻⁶ of the float | per second as content states it |
| Track time | `i64` | µs | |
| Track keys, LYT, follower positions, bullets, radii, box bounds | `i32`/`i64` | mm, 1 unit = 1000 mm | no claim that a unit is a metre |
| Offset | `[i64; 3]` | Micro of a unit or a degree | decision 5 |
| Rotation keys | `[i32; 4]` | Q30 | lower key, not interpolated: 54 to 95 keys per fighter path |
| Directions | `[i32; 3]` | Q30 unit vector | through `angle::unit_vector` and integer quaternion rotation |
| Damage, hit points | `i32` | | saturating |

All products go through `i128`; a division rounds half to even. A routine that reads a value returns `micro as f64 / 1e6` as `f32`; a routine that sets one quantises it. The content's own `speed * 1.05` therefore rounds at that boundary and nowhere else.

**Enforcement.** A conformance test scans `minigame/play/` for `f32` and `f64` outside `compile.rs` and the routine boundary; `float_policy.rs` already scans `cotoroid-core` for banned methods. `f32` stays in `standin.rs`: frozen, accepted by ADR-0041, never in a snapshot.

**RNG.** `MINIGAME_STREAM = 12` of the world's seed (the constants found use 1, 2, 3, 4, 7 and 11), a pure draw at word position `16 * draws`, as Pazaak does. Only enemy inaccuracy draws. No other stream moves. No wall clock.

### 5. The craft

**Forward.** As the stand-in's rule, no floor: speed moves toward target by `accel / 60` per tick and stops at it, above it falls toward it. Then `track_time += speed / M / 60`, `M` the area's `MovementPerSec` (100 when not positive). The position is the sample of the `modelhook` node in the track's `track` animation at `track_time`, plus the track's LYT position, plus the offset. `SWMG_GetPosition`'s `y` is what the content compares with 3800.

**End of the track**. `Num_Loops` -1 wraps, `n > 0` holds at the end after `n` passes; either runs `OnTrackLoop` at the wrap. The second race's -1 could wrap during the delay after the finish, since 4699.82 is only 899.82 past 3800.

**Across, `Type` 1.** With `UseInertia`, explicit Euler at 60 Hz: `w += (L u - (L / M) w) / 60`, `x += w / 60`, `x` clamped to origin ± the tunnel's magnitudes when either is set; the clamp leaves `w` and adds no bounce or damage. `L / M / 60` is clamped to 1, so a bad value cannot diverge. No solver is mandated.

**Aim, `Type` 2**. The offset is a rotation in degrees, started from `Start_Offset`, moved by `MinigameAim`, clamped to the tunnel per axis unless `TunnelInfinite` is set for that axis, which wraps. No inertia; `UseInertia` is 0 there anyway. A branch on `Type` is a branch on declared data, not on a module.

### 6. Guns

A bank with `Damage` 0 never fires, which covers the races' null banks. Timers count ticks: `round_half_even(Rate_Of_Fire * 60)`, at least 1.

- **Player.** While fire is held and the timer is due. A shot leaves the craft's position along the aim.
- **Enemies** (all provisional, only that eligibility qualifies firing is known). A living enemy's bank fires when the craft's centre is within `Sensing_Radius` and inside `Horiz_Spread` and `Vert_Spread` as full cone angles in degrees about the enemy's forward. The shot heads for the craft's centre, deviated by up to `Inaccuracy` of a radian per axis from `MINIGAME_STREAM`.
- **Bullets.** `{ id, shooter, bank, position, velocity per tick, ticks left, damage }`, life `round_half_even(Lifespan * 60)`. At most 1024; a shot beyond that is refused and counted. `Target_Type` 1 hits the player, 2 enemies that are not `Trigger`, others nothing.

### 7. Contacts and hits

All tests are exact and swept over the tick's segment, with squared distances in `i128` (ADR-0006 decision 4).

- **Followers: sphere against sphere,** from `Sphere_Radius`, because the area declares a radius for them (the pad's long `hitbump` is the rival reading).
- **Obstacles: craft sphere against the `hitbump` box** of the obstacle's model at its LYT position, because the area declares no radius. An obstacle with no `hitbump` never collides.
- **Edges.** A pair fires on entry only, and may fire again after it has parted (a repeated callback is no second award). A dead follower does not collide.
- **Race hits.** Enemy contact: `SWMG_GetLastFollowerHit` is set, the player's `OnHitFollower` runs. Obstacle contact: `SWMG_GetLastObstacleHit` is set, the player's `OnHitObstacle` runs. The pad and obstacle multipliers, the invulnerability check and the pad's consumption are those scripts' work, and the engine repeats none of them. Death is the content's `SWMG_AdjustFollowerHitPoints` reaching step 9.
- **Bullet hits.** As ADR-0041 amendment 1 decision 6: `SWMG_GetLastHPChange` is the change, the target's `OnDamage` runs with the hit points from before the hit and `SWMG_OnDamage` applies it once; with no `OnDamage` it is applied at once. A target inside its invulnerability period takes no hit.
- **`OBJECT_SELF`.** ADR-0041 decision 4, with one difference: `current` is cleared after each script, so a continuation that reaches the module handle gets no follower, not a stale one.

### 8. Saves, replay and restore

**No save during a session**. `SaveError::MinigameInProgress`, for any save from the moment the session is armed in `Play` until the module changes. `World::minigame_session` stays `#[serde(skip)]`, so the fingerprint and bytes of every other save are unchanged. `Win` and `Lose` keep saving as they do. Godot disables its save entries. A player who quits loads a save from before the entry.

Why refuse: a run is at most a minute or so, and resuming one exactly needs tracks, boxes and a session in the manifest for no player value. It remains open to change, because the state is integers throughout.

**Restore.** `reattach` reads the `MiniGame` struct and assets again for the current module and every kept one. Today `set_minigame_decl` is called only from the module loader and `world_save` has no reference to it. So, as read and **not run**, a kept minigame module restored from a save has no declaration and re-entry does not arm. Piece 0 proves this with a test first. If it is real it affects the stand-in too (decision 13).

**Replay.** A run is its seed, the mode word and its commands. `MinigameInput` is a persistent intent, sent on change; `MinigameAim` is a delta, sent per tick while the mouse moves. Both go through the ordinary command stream, so they are in a `CommandRecord` and need no new format. Frontend sensitivity never reaches the core.

- **CLI.** `module run --minigame=play`, with words `--mg-input TICK:STEER:FIRE` and `--mg-aim TICK:X:Z`, or a policy by `--minigame-policy hold|seek|aim|weave` (functions of the view, in the run's driver, like `--pazaak play`).
- **Conformance.** `crates/cotoroid-conformance/tests/minigame_replay.rs` runs a synthetic race and turret by hand and through the packaged harness and compares hashes, as `replay_hash_is_independent_of_how_the_run_is_driven` does; a different seed changes only a run that draws.

### 9. Protocol v36

No float anywhere. All types are additions.

```rust
pub enum MinigameKind { Race, Turret, Other(i32) } // from Type

// PlayContext: a modal row, as Pazaak: only commands with no class.
PlayContext::Minigame { kind: MinigameKind }
SteerStopReason::Minigame

// CoreCommand, class none.
MinigameInput { steer: i16, fire: bool } // steer -1000..=1000; persists until changed; admissible while paused
MinigameAim { x_mdeg: i32, z_mdeg: i32 } // deltas, sum within a tick; not admissible while paused

// RejectReason
NoMinigame
CannotPlayMinigame(MinigameRefusal) // SteerOutOfRange, WrongKind, CraftDestroyed

// WorldSnapshot: left out of the wire form while None, so no other snapshot changes.
#[serde(default, skip_serializing_if = "Option::is_none")]
pub minigame: Option<MinigameView>,

pub struct MinigameView {
    pub kind: MinigameKind,
    pub clock_ticks: u64,
    pub craft: CraftView,
    pub followers: Vec<FollowerView>, // living followers on moving tracks, by index
    pub gone: Vec<u16>,               // dead follower indices, ascending
    pub bullets: Vec<BulletView>,     // by id
    pub speed_blur_milli: Option<u32>,
    pub clip_mm: (i64, i64),
}
pub struct CraftView {
    pub position: Position,
    pub offset_micro: [i64; 3],
    pub speed_milli: i64,
    pub target_speed_milli: i64,
    pub raises: u16, // times the content has raised the target: the only gear-like fact the engine has
    pub hit_points: i32,
    pub max_hit_points: i32,
    pub invulnerable: bool,
    pub rotation_q30: [i32; 4],
}
pub struct FollowerView { pub index: u16, pub position: Position, pub rotation_q30: [i32; 4], pub hit_points: i32 }
pub struct BulletView { pub id: u32, pub shooter: u16, pub bank: u8, pub position: Position }

// CoreEvent
MinigameOpened { tick, kind }
MinigameClosed { tick }
MinigameShot { tick, bullet: u32, shooter: u16, bank: u8 }
MinigameBulletEnded { tick, bullet: u32, hit: Option<u16> } // None: its life ran out
MinigameContact { tick, follower: Option<u16>, obstacle: Option<u16> } // exactly one is Some
MinigameDamaged { tick, follower: u16, change: i32 }
MinigameFollowerDied { tick, follower: u16 }
MinigameAnimation { tick, follower: u16, animation: String, looping: i32, queue: i32, overlay: i32 }
MinigameAnimationRemoved { tick, follower: u16, animation: String }

// Query, pure, not hashed. None unless a Play session is open.
Query::MinigameScene => QueryResult::MinigameScene(Option<MinigameSceneView>)
```

`MinigameSceneView` holds what never changes, as resrefs and integers: per follower its role, models (`RotatingModel`), track resref and LYT position, radius, `Sounds`, per bank its gun and bullet models and sounds; obstacles with model and position; `Camera`, `CameraRotate`, `CameraViewAngle`, `Music`. Static pads and obstacles are not in the per-tick view, so a snapshot stays small.

The three integer arguments of `SWMG_PlayAnimation` are carried as they come. Reference definitions give their types but no meaning, so the frontend's reading of them is provisional.

### 10. The frontend

**No authority.** It draws from the view and sends commands. It renders one tick behind, interpolating between the last two snapshots: positions linearly, rotations by slerp, bullets by id. There is no extrapolation, and nothing it computes goes back. A wrap of more than half a track length snaps. It never reads a hit from its own scene, and shots drawn from a gun model's muzzle converge on the core's position within a few frames.

**Files.** `frontends/godot/scripts/minigame_view.gd` builds the scene when `PlayContext::Minigame` opens: rooms as for any module, models from the private cache (the track, obstacle and pad models were checked present; bullet and gun models were not all checked), hidden party, camera from the scene view and the craft. `minigame_hud.gd` is an overlay in the terms of `specs/ui-design-language.md` §6.C. It holds what the content cannot show, and the pause hint. The content's own models and animations stay as they come.

**Audio and effects hooks.**

- `SoundObjectPlay` and the rest already run through the existing audio path (21 sites in the first race).
- `MinigameShot` plays `Fire_Sound`; `MinigameBulletEnded { hit: Some }` plays `Collision_Sound`; `MinigameFollowerDied` plays `Sounds.Death` and the effects tier's explosion.
- `Sounds.Engine` is a loop, pitched by the frontend from `speed_milli`.
- `speed_blur_milli` drives a post effect; the graphics tier decides how much.
- `SoundObjectSetFixedVariance` and `SoundObjectGetPitchVariance` stay stubs, which may lose the original's engine pitch.

**Input.** Default keys: A and D steer, W or Mouse Button 1 is fire, mouse aims. A context in the controls page. Controller excluded for now, as elsewhere.

### 11. Content drives it (rule 7)

`Type`, fields, scripts, track and layout are all that decide. No module, tag, resref or global appears in engine code. The node names `modelhook` and `hitbump` and the animation name `track` are conventions of the format, used alike in all four modules, and missing ones are counted, never fatal. A module whose struct has neither enemies nor track still opens and runs.

**The routines.** The registry has 97 `SWMG_*`: 62 bound today, 35 not. K1CP calls 25 of them.

| Routines | K1CP sites | In `Play` |
|---|---:|---|
| `GetTime*` (4) | 39 | session clock, also for continuations until the module changes |
| `EndGame` | 14 | as today; steps stop |
| `SWMG_PlayAnimation`, `RemoveAnimation` | 111, 15 | **real**: events (no-ops in the stand-in) |
| `SWMG_SetSpeedBlurEffect` | 6 | **real**: the view (no-op in the stand-in) |
| `SWMG_GetPlayerSpeed`, `SetPlayerSpeed`, `SetPlayerMinSpeed`, `SetPlayerMaxSpeed`, `GetPlayerAccelerationPerSecond`, `SetPlayerAccelerationPerSecond`, `SetLateralAccelerationPerSecond` | 12, 9, 18, 18, 3, 21, 6 | real, in Micro; each rise of the target counts `raises` |
| `SWMG_SetPlayerTunnelPos`, `SetPlayerTunnelNeg`, `GetPlayerOffset` | 6, 6, 1 | real, decision 5 |
| `SWMG_GetPosition` | 7 | **real for every follower** (the stand-in has only the player) |
| `SWMG_GetLastFollowerHit`, `GetIsInvulnerable`, `StartInvulnerability` | 3, 3, 3 | real, from contacts |
| `SWMG_GetPlayer`, `GetEnemy`, `GetEnemyCount`, `GetHitPoints`, `SetFollowerHitPoints`, `AdjustFollowerHitPoints`, `OnDamage`, `OnDeath` | 16, 2, 1, 2, 1, 3, 1, 6 | real, on `PlaySession` |
| Other bound routines with no K1CP site: `GetLastObstacleHit`, the follower queries, tunnel and origin getters, clip, invincibility | 0 | real, except `SetSphereRadius`, `SetNumLoops`, `GetLastEvent`, `GetLastEventModelName`, `OnBulletHit`, `OnObstacleHit`: still no-ops or typed defaults |
| The 35 unbound: gun-bank getters and setters, spreads, sensing, inaccuracy, sound frequency and volume, bullet queries | 0 | **remain unbound** |

`routines.rs` binds the same table. Each handler dispatches on `ActiveSession::{StandIn, Play}`; the stand-in arm is today's code unchanged. `OnAnimEvent` never fires, since `SWMG_GetLastEvent` has no K1CP call site.

### 12. Where each value comes from

| Value | Source |
|---|---|
| Gear table, thresholds | content, fire script (a behaviour description differs) |
| Race factor 0.8 + 0.2 | content |
| `L` = min(speed, 300), tunnel ±20 | content, scripts |
| `M` = 100 | content, area |
| Pad ×1.1, ×1.05, gear-5 exception | content, hit script |
| Invulnerability 0.3 s | content, area |
| Obstacle ×0.7, no clock reset | content, hit script |
| Race hit points | content, area |
| Countdown, GO origin | content, heartbeat |
| Finish 3800, recorded time | content, heartbeat |
| Target 38.43, −0.25, 30 s fallback, status, attempt 5 death | content, return scripts |
| Turret hit points, damage, intervals, speeds, lifespans | content, area |
| Fighter paths, durations | content, track models (measured) |
| Remaining count, completion | content, `OnCreate`, `OnDeath` |
| 2000 hit-point boundary, 4 s game over | content, `OnDamage` |
| Tier payouts, XP | content, return scripts |
| Forward rate | content, track model; rule from a behaviour description |
| Speed toward target, no floor | behaviour description |
| Lateral equation, clamp without bounce | behaviour description |
| Controls | behaviour description |
| Last sampled time at the finish | behaviour description |
| 60 Hz step, heartbeat every step | provisional |
| Euler integration | provisional, allowed by the behaviour description |
| Fire held repeats | provisional |
| Pad sphere, obstacle box, swept, entry edge | provisional |
| End of track | provisional |
| Aim as degrees | provisional, inferred from the area |
| Enemy firing, inaccuracy, `Target_Type` | provisional |
| Muzzle at the craft's centre | provisional |
| No save in a session; pause | provisional |
| Bullet cap 1024, stream 12 | engine, no effect on rules at any rate the content declares |

### 13. Scripted runs, the bot and the hashes

**They keep the stand-in.** Scripted runs pass `--minigame=win`; the bot sets nothing, so it has `Off`, and its routes meet no minigame. Neither is re-tuned for this ADR.

**The promise must be stated exactly, because a literal one cannot be kept.** `WorldSnapshot.protocol_version` is hashed (`determinism_hash` covers the events and the snapshot), so **every determinism hash moves once at v36**, as at every bump. What does not move is a *version-neutral* digest: the same hash with `protocol_version` set to 0.

Pinned:

1. **Piece 0, on v35, before anything else:** `replay::version_neutral_hash`, printed by `module run --hash-neutral`, and constants from a synthetic stand-in run, in `crates/cotoroid-core/tests/minigame_pin.rs`: `win` and `lose`, race and turret. Every later piece runs them unchanged.
2. **By hand at the bump:** the neutral hash of `module run <module> --minigame=win|lose --ticks 4500` on the four modules, from the last v35 build against the v36 build, and the same counters as ADR-0041 amendment 1's table; the neutral hash of the scripted runs' hash points.
3. `the_stand_in_and_off_never_write_a_minigame_view` (the JSON has no `minigame` key).
4. `stand_in_never_reads_the_track_or_touches_stream_12`.
5. `FORWARD_SCALE`, `STEP_MS` and `MAX_SESSION_MS` stay in `standin.rs`.

**The one exception.** If piece 0 shows the restore gap of decision 8 is real, closing it changes a resumed run through a kept minigame module, and only that run, which until now stood in an empty module. Scripted runs do not reach one (to be confirmed at the merge).

**Loading.** Assets are read at load for all modes, since the mode is set after the load. That raises the `reads:` line of those four modules only; it is in no hash.

**The stand-in's numbers now differ from the game's.** Its `FORWARD_SCALE` 1.0 is 3.75% slower on the first race than the track says, and it stays that way so as not to move its hash. A stand-in time is not a real-race time, as ADR-0041 already says.

**Saves.** v36 refuses the v35 saves, including those of scripted runs, which must be made again. A real minigame in a scripted run would be a later decision.

### 14. Build pieces

Each passes the merge gate on its own, with the mode defaulting to `Off`. Fixtures are synthetic: hand-built `Struct` areas, `mdl/synthetic.rs` models, LYT text and the compiled test scripts already used by `tests/minigame.rs`.

| Piece | Owns | Delivers | Tests | After |
|---|---|---|---|---|
| **P0** pin | `core/src/replay.rs`, `core/tests/minigame_pin.rs`, `apps/.../module_cmd.rs` (flag only) | Neutral hash, stand-in constants, the restore probe | `neutral_hash_ignores_only_the_version`, `stand_in_win_lose_race_turret_digests_are_pinned`, `a_kept_minigame_module_restored_from_a_save_arms_again` (ignored if it fails, then fixed in P3) | none; first, on v35 |
| **P1** protocol | `cotoroid-protocol`; the matching arms in `core/src/control.rs`, `core/src/world.rs` (`WrongContext`, `NoMinigame` only); `cotoroid-godot` match arms; `docs/adr/0049` to Accepted | v36; types of decision 9 | `v36_minigame_types_json_round_trip`, `a_snapshot_with_no_session_has_no_minigame_key`, `no_float_in_minigame_types` (the existing scan), `the_context_row_refuses_world_commands` | P0, acceptance |
| **P2** maths | `minigame/play/fixed.rs`, `collide.rs` (pure) | Micro, sampling, rotation, swept tests | Proptests: `sampling_never_panics_and_stays_within_key_bounds`, `micro_round_trip_of_f32_is_stable`, `a_fast_craft_does_not_tunnel_through_a_small_sphere`, `swept_box_agrees_with_dense_sampling`, `extreme_coordinates_do_not_overflow` | none; parallel with P3 |
| **P3** declaration and assets | `minigame/mod.rs`, `decl.rs`, `standin.rs` (pure move), `play/assets.rs`, `play/compile.rs`, `core/src/module.rs` (the hook), `world_save/content.rs` (`reattach`), `core/src/transition.rs` | All fields of the struct, tracks, hitboxes, layout; fuzz target for malformed input | `the_declaration_reads_models_sounds_banks_and_offsets`, `a_missing_track_or_hitbump_is_counted_not_fatal`, `malformed_track_keys_never_panic`, `compile_quantises_once`, `the_restore_probe_passes`, all P0 pins unchanged | P0 |
| **P4** race | `play/session.rs`, `play/view.rs`, `minigame/mod.rs` (dispatch), `script/minigame_routines.rs`, `core/src/world.rs` (save refusal, command arms), `world_save/mod.rs` | Opening, steps, forward, lateral, contacts, the routines | `speed_moves_toward_the_target_on_real_ticks`, `forward_rate_is_the_track_s_hook_rate_over_m`, `steering_follows_the_lateral_equation`, `the_clamp_leaves_the_velocity`, `a_pad_fires_on_hit_follower_once_per_contact`, `a_dead_pad_does_not_collide`, `an_obstacle_runs_on_hit_obstacle`, `the_content_s_delay_ends_the_session_through_the_transition`, `a_save_in_a_session_is_refused`, `the_end_of_a_track_holds_or_wraps`, `play_routines_leave_the_stand_in_digest_alone`, `no_float_in_play_state` | P1, P2, P3 |
| **P5** turret | `play/guns.rs`, `play/session.rs` (steps 4, 6, 7), `script/minigame_routines.rs` | Aim, banks, bullets, enemy fire, stream 12, followers on paths | `aim_clamps_and_wraps_by_axis`, `a_bank_fires_at_its_interval_only_while_held`, `a_bullet_hits_within_its_life_and_ends_after_it`, `on_damage_sees_hit_points_before_the_hit_in_real_ticks`, `an_enemy_fires_only_within_radius_and_spread`, `inaccuracy_is_seeded_and_moves_no_other_stream`, `fighters_follow_their_track_and_stop_when_dead` | P4 |
| **P6** CLI, policies, conformance | `play/policy.rs`, `apps/.../module_minigame.rs` (new), `module_cmd.rs`, `module_transition.rs` (counters), `conformance/tests/minigame_replay.rs`, `float_policy.rs` | Words, policies, replay; the measurement run over the four modules (private logs) | `race_replay_is_independent_of_how_it_is_driven`, `turret_replay_is_independent_of_how_it_is_driven`, `the_words_and_the_policy_give_the_same_hash_for_the_same_commands`, `a_policy_finishes_a_synthetic_race` | P5 |
| **P7** adapter | `cotoroid-frontend/src/stepper/minigame.rs` (new), `src/world/` (one new file), `src/session_save.rs`, `tests/` | Queries, input queue, setting mapping, save entries off | `stepper_sends_input_on_change_only`, `aim_deltas_quantise_half_even`, `the_setting_maps_to_win_or_play`, godot smoke | P4 for the race, P5 for the turret |
| **P8** scene | `frontends/godot/scripts/minigame_view.gd`, `minigame_hud.gd`, `module.gd` (one hook), `settings.gd`, `controls_page.gd`, `frontends/godot/smoke/` | The screens | Headless smoke of a synthetic session where the harness allows; **a look at the running game is the test** | P7; parallel with P9 |
| **P9** docs | `specs/minigame.md`; **not** `docs/PLAN.md` | The spec | none | P5 |

In parallel: P2 with P3; P8 with P9; P6 with P7 once P5 is in. Sequential: `script/minigame_routines.rs`, `play/session.rs` and `minigame/mod.rs` each have one author at a time.

## Open questions

Each stays open, with the provisional answer in use. The earlier follow-ups stay open too: the gear thresholds, and the payouts and experience of the first race.

1. **Q1, forward motion.** Is the race's forward motion playback of the player's track animation at rate speed / `MovementPerSec`? Confirm against 103.75 and 97.9129 units per second at rate 1. *Provisional: yes.*
2. **Q2, cadence.** How often does the player's `OnHeartbeat` run in a session: every frame, or a fixed period? Does the race time depend on frame rate? *Provisional: every 60 Hz tick.*
3. **Q3, collision shapes.** Does a pad contact use the spheres or the model's `hitbump`? Does an obstacle use `hitbump`? Is the test swept? What does `Bump_Plane` do with `DoBumping` 0? *Provisional: spheres, `hitbump`, swept.*
4. **Q4, fire.** Is `OnFire` per press or repeated while held? Do banks auto-repeat? *Provisional: repeated.*
5. **Q5, aim.** What are the turret's tunnel and offset: rotation in degrees, on which axes? `Start_Offset`, `Target_Offset`, `TunnelInfinite`, `CameraRotate`? Mouse scale in the original? *Provisional: decision 5.*
6. **Q6, enemy fire.** Units and meaning of `Sensing_Radius`, `Horiz_Spread`, `Vert_Spread`, `Inaccuracy`, `Target_Type`. Does a fighter fire along its forward, or at the craft? *Provisional: decision 6.*
7. **Q7, shots.** Where does a shot start (gun hooks), and do bullets strike obstacles? *Provisional: the craft's centre; no.*
8. **Q8, end of track.** What happens past the track's end, and what do `Num_Loops` 1 and -1 mean for the player? *Provisional: hold, wrap.*
9. **Q9, session policy.** Can the player pause, save, or quit a session in the original? *Provisional: pause yes, save no.*
10. **Q10, presentation.** The meaning of `SWMG_PlayAnimation`'s three integers; what `SoundObjectSetFixedVariance` does to the race's engine sound; whether readouts are all models or there is also a GUI. *Provisional: carried raw; stub; models.*

**Capture.** With a 60 fps capture: speed against time on a straight in each gear (Q1), a press against a hold (Q4), a turret run noting when fighters first fire (Q6), and the last few seconds after a finish (Q8). No dialogue.

## Open decisions

Each has a default that the build uses until answered.

| Question | Provisional default |
|---|---|
| Does Settings default to playing, or to the stand-in? | Play, from the merge of P8; until then the stand-in. A settings file that already stores `true` keeps the stand-in |
| Save during a run, and pause? | Save no, pause yes |
| Readouts: the content's own models, a kit overlay, or both? | The content's models as they come; a small kit overlay for what they do not show. It is a departure from "one modern GUI" only if the content's look is kept, to be judged after a first look |
| Controls and mouse sensitivity | The default keys, a sensitivity slider in Settings, rebindable in the controls page |
| When does the v36 merge fall, given that it refuses every v35 save? | With the next re-tuning, so saves are remade once |
| Should scripted runs ever play a real race, by policy, instead of the stand-in? | No: they stay on the stand-in |
| A "skip this race" action in the pause menu, or only the Setting? | Only the Setting; a skip mid-run would mix a stand-in with a real state |

## Probes in the original

Probes against the original game, all **open**. A real run answers them and replaces the provisional text.

| Probe in the original | Provisional |
|---|---|
| Hold fire or W through a race: does it shift by itself, or does each shift need a press? | Held repeats |
| Does the same run give the same time at 30 and 60 fps? | Every tick; 60 Hz |
| Graze a pad at its edge: how far off centre still boosts, and how far ahead of it? | Spheres |
| Pass an obstacle closely on each side: how close before a hit? | Craft sphere against the `hitbump` box |
| Race on after the finish: does the craft stop, wrap or fade, on each track? | `Num_Loops` |
| In the turret, how far up and down does the aim go? Does it go all the way round? | -2 to 45, unbounded |
| When do fighters start firing, and do their shots miss a craft you cannot move? | Decision 6 |
| Do your shots leave the guns visibly apart, and does it matter for aim? | Craft's centre |
| Does the engine sound rise with speed, and is it stepped or smooth? | Pitched by the frontend from speed |

## Consequences

- **A real race differs from the stand-in** in clock, forward rate, pads and obstacles. Whether a held throttle wins is now a real question, not a given, and the player can lose. The attempts branch is then reachable by play. The content decides all of it.
- **Hashes.** As decision 13: all move once at v36, and version-neutral digests of `Off`, `Win` and `Lose` runs do not.
- **Cost.** 60 script runs per second during a session, plus the view: not measured.
- **Two sessions share a routine table.** `ActiveSession` costs one dispatch and keeps the frozen stand-in from constraining the real game. A later removal of the stand-in would be a deletion, not a rewrite.
- **`specs/minigame.md` section 8 ("Not modelled")** shrinks; what it says stays true for everything under Open questions.

## Not decided

- **Pad and obstacle behaviour beyond what the hit scripts do,** every row marked provisional above, and all that the content does not answer.
- **Whether the second and third races run correctly from the content.** Their races have never been run, on any path (ADR-0041 "Not decided").
- **A stand-in that follows the track scale:** rejected for now (decision 13), available by amendment with its own hash change.
- **Controller input:** excluded until it is brought back.

## Alternatives considered

- **Keep the synchronous loop and feed it recorded input:** rejected. A player must see each step, and a frontend needs a view per tick.
- **Rewrite the stand-in on the new integer session, one implementation for both:** rejected. Its hashes would move, against the mandate. A `Win` policy over `Play` could replace it later, by decision.
- **A new crate:** rejected. It needs the world, the scripts and the transition path, and AGENTS.md's architecture has `cotoroid-core` owning movement and world state.
- **Floats in the session, given same-binary determinism:** rejected by ADR-0006 decision 2, and because the state is in the snapshot.
- **A constant forward scale per module (the measured numbers):** rejected by rule 7, and needless since the track holds it.
- **The camera and hit tests in Godot:** rejected. Pathfinding, collision and sight are core-side. The camera's placement alone is the frontend's, and it decides no outcome.
- **Taking KotOR.js's rules.** Read for structure at commit `002dfe03` (`src/module/ModuleMG*.ts`, GPL-3.0): tracks and obstacles from the layout, followers hung on `modelhook`, enemy tracks playing their first animation. Its craft moves `track.position` by `speed * delta` with a `speed_min` floor and its race fire jumps, which disagree with the content's rules and the behaviour descriptions. The content and those rank above it. reone implements no `SWMG_*` routine (`libs/game/script/routine/impl/minigame.cpp`, as ADR-0041 records). xoreos has no `hitbump` reference.
- **Saving a session, as Pazaak does:** rejected for now (decision 8). A Pazaak match is long and turn-based, with state small enough for the save; a race is short and needs its tracks reattached.

## What this rests on, and what was not checked

**Observed** (a release build, read-only commands; numbers and names of structure only):

- `cotoroid-cli module load` and `resources read --module ... --json` over all 117 module names, for the `MiniGame` scan and the area numbers; `ncs frequency` (whole profile and per module) and `ncs actions --handlers-out`, for routine sites and bindings.
- **Track rates, lengths and fighter distances** come from the converted glTF cache (the private model cache), read in memory; they are the converter's reading of the MDL, not the MDL's keys directly. Axes differ in the cache (its `-z` taken as the MDL's `y`).
- **LYT counts and ranges, and the `hitbump` node flags and bounds** come from `chitin.key`, the BIFs and the MDL headers, read in memory by a throwaway script. Only three models were read for `hitbump`: two obstacles and the pad. The other obstacles and the other races' models are not checked.

**NOT RUN.**

- Everything of this design: no code exists, no test was written.
- Any race or turret in `Play`.
- Scripted runs and the bot, and any hash, including the neutral hash, which does not exist yet.
- The restore gap of decision 8 was **read, not run**.
- `cargo` of any kind and `leak-check`.
- The original game (rule 4); the behaviour descriptions' claims are unverified.

**Not checked.**

- That stream 12 is free beyond a grep of constants named `*_STREAM`.
- Whether `Mdl::parse_animations` hands the `modelhook` keys in the form `assets.rs` needs.
- Whether the frontend can load the bullet and gun models.
- The time a real race takes.

## P0 result (2026-11-04, on v35)

Built: `replay::version_neutral_hash`, `module run --hash-neutral` (prints `neutral-hash=` after the ordinary `ticks= hash=` line), and `crates/cotoroid-core/tests/minigame_pin.rs` with the four stand-in digests. `determinism_hash` and every printed ordinary hash are untouched.

Observed for decision 8: **the restore gap is real.** A synthetic minigame module is entered, left for a second module (so it is kept) and the world saved and restored. The kept world has lost its declaration (`kept_module(..).minigame_decl()` is `None`, where it is `Some` before the save), so entering it again with the stand-in on runs no session: the control that was never saved ends one session and moves on to the next module; the restored world stays in the minigame module with no session. The probe `a_kept_minigame_module_restored_from_a_save_arms_again` is `#[ignore]`d with this reason and not fixed here, because the fix moves a resumed run through a kept minigame module. To be decided before P3.

The race fixture has no way for the player's craft to take damage, so its `lose` digest equals its `win` digest; the turret digests differ.

## Amendment 1 (2026-11-04): what the build changed or added, and the turret result

Rule 9 applies: none of these changes a shared contract beyond ADR-0049's own protocol v36 additions; each is listed so that each can be reviewed. One line of reason each.

1. **The routine boundary is `script/minigame_play_routines.rs`, not the file list of decision 14.** The `Play` session needs the world, so its routine answers live beside the frozen stand-in's handlers, and each of those handlers first offers the call to `dispatch`. The stand-in's behaviour and pins are untouched.
2. **Obstacle followers come from the LYT's obstacle placements** (one follower per placement, after the enemies). The area's `Obstacles` list names scripts but gives no place; the layout does.
3. **A `Num_Loops` of 0 is read as 1.** An unset count must not make the player's track wrap forever (Q8).
4. **A gun bank `Horiz_Spread` or `Vert_Spread` of 0 means no cone limit.** A zero cone would make the bank unable to fire at all, which no content intends (Q6).
5. **`OnTrackLoop`, `OnHitFollower` and `OnHitObstacle` run as `ScriptHook::UserDefined`.** No new hook kind, so no protocol change beyond decision 9.
6. **Follower indexing is fixed: 0 the player, then the enemies, then one obstacle per LYT placement.** The scene, the view and the routines share one numbering.
7. **The recorded-version guard in `minigame_pin.rs` is `>=`, not `==`.** The pinned digests are unchanged and still pass; the guard only had to stop failing on the version bump the ADR itself reserves.
8. **A fuzz target `fuzz/fuzz_targets/minigame_assets.rs` and a `cotoroid-core` dependency in `fuzz/Cargo.toml` are added.** Parsers never panic on malformed input (AGENTS.md). It is written; it was not built or run.
9. **The key map gains a `minigame` context** (A or Left, D or Right, Space; the left mouse button also fires) that clashes with nothing in the world. A, D and Space already mean strafe and tactical pause there.
10. **A Settings choice "Turret aim sensitivity" (degrees per pixel, default 0.1).** Decision 9 asks for a sensitivity that never reaches the core; a choice row is the existing way to offer it.
11. **The setting "Minigames: stand in (win)" off now means `Play`; on stays `Win`.** Off used to mean "enter the empty module and stay", which nobody wants once the game exists. `--minigame=off` stays available to the CLI.
12. **The setting's default is Play, from this change.** The open decision on the default gave it. It is set only because the turret game and the races end through the content (result below). A settings file that already stores `true` keeps the stand-in.
13. **The adapter keeps a short buffer of minigame events for the scene** (`take_minigame_events`, at most 512). The scene needs shots and damage once, not per snapshot; the buffer is presentation only and is not in any hash.
14. **The pause menu's Save is disabled while a session is open.** The core refuses it anyway (`SaveError::MinigameInProgress`); the menu should not offer what will fail.
15. **The restore gap of piece 0 is fixed in `rebuild_load_content`** (a kept minigame module re-reads its declaration, layout and models). Needed so a restored kept module arms again, in `Play` and for the stand-in.
16. **A conformance test scans `minigame/play/` for `f32` and `f64`** outside `assets.rs`, `compile.rs` and `fixed.rs`. It enforces decision 4's boundary.

**Result (turret ending, 2026-11-04).** The turret game ends through the content: the last fighter's death script sets a done flag and carries a copy of the heartbeat's closing code (the module heartbeat has the same code). 2.0 s later it chooses the next module from plot globals the content sets. With those globals unset, none of the branches matches and no module is started: that is the content's own table, not an engine fault. A loss ends through the player's damage script: below 2,000 hit points it calls `EndGame`.

## Amendment 2 (2026-11-04): a follower's place includes its hook's rest position

Rule 9 applies: this changes no protocol type, save or hash; it corrects decision 5's "the position is the sample of the `modelhook` node in the track's `track` animation at `track_time`, plus the track's LYT position, plus the offset". The animation's keys are offsets from the node's rest position in the model, which that sentence left out. The position is now the LYT position, plus the rest position of the `modelhook` node (the sum of the rest positions up its parents; zero when the model has no such node), plus the sample, plus the offset. For every follower, moving or not.

Why: in two of the race modules the player's track is placed at the layout's origin and its hook rests about 100 m off, so without the rest the craft flew 100 m beside every pad and obstacle and no contact could happen. The third places its track at x 95 m with a rest of (5, 0, 2) m, which is the same course. `SWMG_GetPosition`'s `y` now includes the rest (100 m in the two later races); the content's finish threshold of 3800 is far inside the 4699.82 m of travel. The stand-in is untouched. The frontend also reads the stage's `Far_Clip` (decision 9's `clip_mm`) to let the camera's far plane reach the sky box.

## Amendment 3 (2026-11-06): the engine sound's pitch

- **Status:** Accepted (2026-11-06). Presentation only. No protocol constant change (v39 stays), no saved state, no hash change.
- **Amends:** the stub of `SoundObjectSetFixedVariance`.
- **Decision.** A behaviour description says the race's engine sound receives a playback rate of `1 + M/3` for the script's meter value `M` in 0 to 9, and the rate path accepts 0.5 to 2.0. `SoundObjectSetFixedVariance(object, M)` now emits the presentation change `SoundCue::PlaybackRate { rate_milli }` with `rate_milli = 1000 + M * 1000 / 3`, clamped to 500..2000 (integer maths on `M` rounded to thousandths; a value that is not finite reads as 0). It is an additive `SoundCue` variant (ADR-0010's head variant is the precedent) and keeps no state: each call sends a new cue. Godot's `audio_frontend.gd` applies it as `pitch_scale` on the engine loop players. The GDScript has **not** been run in Godot yet.
- **Not built.** Wind volume (described as `speed / 4`). No race area carries a wind sound resource (the areas hold the loops `Engine01` to `Engine05` and `Idle`), and the script's own `SoundObjectSetVolume` already drives the volume. Audible latency and layering stay unspecified.
- **Other rows.** The content's shift thresholds above 60, 100, 150 and 210 now agree with the behaviour description. The first race itself pays no credits, bonds or experience. The track scale (1.0375 on the first race, about 0.979 on the other two) is as described in the spec; where the constant comes from stays unsaid.
- **Tests:** `playback_rate_tests` in `crates/cotoroid-core/src/presentation.rs`, `crates/cotoroid-core/tests/presentation.rs`, and the protocol round trip in `crates/cotoroid-protocol`.

## Amendment 4 (2026-11-18): still pads are in the per-tick view

- **Status:** Accepted (2026-11-18). No protocol type, constant (v40 stays), save or hash change: only which followers the snapshot's `MinigameView.followers` lists.
- **Problem.** No boost pads showed in the first race. `play_view` listed only enemies whose track model has a `track` animation, and decision 9 left still pads out of the per-tick view "so a snapshot stays small". The race pads stand still, so Godot never received a place for them and drew every pad at the scene origin, off the course. The scene view's `track_position` is the layout place only, without the hook's rest of amendment 2, so the frontend had no other source. The core met the pads all along (a headless run with `--minigame-policy hold`, 3,600 ticks: 13 contacts, 8 of them pads, 8 pad deaths).
- **Decision.** `MinigameView.followers` lists every living enemy follower, still or moving, at its full place (layout, hook rest, track sample, offset). About 30 more entries a tick in a race. A used pad dies (the content's pad script takes it to 0), so it leaves the list and enters `gone` as before.
- **Frontend.** A follower with no gun banks (a race pad) no longer gets the "destroyed" explosion when it dies; it keeps its own `die` clip and `Death` sound. Craft with gun banks (the turret's fighters) still explode. Not yet run in Godot.
- **Tests:** `a_still_pad_is_in_the_view_at_its_layout_place_plus_its_rest` (fails before the change), `a_dead_still_pad_leaves_the_view` in `crates/cotoroid-core/tests/minigame_play.rs`.

## Amendment 5 (2026-11-19): the race's own readouts are drawn (camera model, clip lanes)

- **Status:** Accepted (2026-11-19). Frontend only: no protocol, save or hash change.
- **Problem.** The race showed no start lights, a clock that counted up from the moment the session opened, and "Fighter down" notices. The content has all three readouts right: its heartbeat plays one clip per start light on the player's camera model (in a headless run with `--minigame-policy hold`: ticks 9, 183, 243 and 303) and from GO plays one clip per clock digit every step, with the gear lights beside them. Three frontend faults hid them:
  1. **Placement.** A camera-frame model (decision 9) was hung on the camera by its origin. Its readouts are authored about 1.5 m in front of its own `camera` node, which stands 6.6 m behind and 2.8 m above the origin, so every readout was 5 m behind the camera (measured headless: camera-space z +5.2).
  2. **One clip per model.** All of those clips are on one model, and a Godot `AnimationPlayer` holds one clip: each new clip replaced the last, so at most one digit or light ran.
  3. **Our clock and notice.** The HUD's clock is the session's tick count, not the race time, and its "Fighter down" notice fired for every follower death, which in a race is a used pad (amendment 4).
- **Decision.**
  1. A camera-frame model with a node named `camera` is placed so that node sits on the frontend camera. The node looks along the original's local -Z with +Y up; after the converter's axis change that is its local -Y with -Z up, so its frame as a Godot camera has columns (X, -Z, Y). A model with no such node keeps its origin on the camera (the turret's readout models, checked: unchanged).
  2. **Clip lanes.** Each clip the content plays runs on a lane, an `AnimationPlayer` of its own beside the model's: the lane whose clip moves any of the same nodes (replaced; the nodes it moved that the new clip does not are put back at their loaded pose), else a free or new lane. A lane's library holds only its own clips, so it never writes a node another lane moves. A clip shorter than one tick (a pose; the converter gives a zero-length clip a token 1 ms) holds only while the content plays it again: a lane whose pose clip was not played in a batch that played clips on its model is put back at rest. The content plays the empty clip for each digit place every step and the digit's own clip when it is not 0, so a 0 shows the model's rest pose.
  3. The HUD shows no clock of its own in a race (the content's is drawn); the turret game keeps it. "Fighter down" is shown only for a follower with gun banks.
- **Evidence (headless run of a real module).** After the change the start lights stand 1.7 m in front of the camera and in view, and at tick 926 one clip is held per digit place, reading 10.38 s after GO (623 ticks).
- **Observation, not acted on.** The camera model's `camera` node may be the original's race viewpoint relative to the craft. That would answer part of the open question on readouts (our chase camera is 7 m back and 2.6 m up). Not changed here.
- **Tests:** `godot_minigame_view_smoke_runs_and_passes` (`smoke/minigame_view.gd`): the model camera on the camera, a light and a digit running together, a digit replacing the last, a 0 when no digit clip is played, no race clock, no "Fighter down" for a pad.

## Amendment 6 (2026-11-19): the start lights fade in, and the readouts hold still while the view shakes

- **Status:** Accepted (2026-11-19). Converter version 23 (ADR-0004 section 33) and frontend; no protocol, save or hash change.
- **Problem.** After amendment 5 the HUD and the clock showed but still no start lights, and the shake on the readouts (at the start and on a pad) was too much.
  1. **No lights.** The six light meshes have a static alpha of 0, and the start-light clips key their alpha (and glow) up. The converter skipped every mesh whose static alpha is 0, so they had no geometry. The minigame's clip lanes were not driven by `mesh_fx.gd` either: the module drove the model's own player only.
  2. **Shake.** One hook node carries the `camera` node and every readout. Shake clips move it (up to about 5 cm) and a boost clip pulls it 0.6 m back and tilts it. The original's view is that camera, so the readouts hold still on the screen and the world shakes or falls back. Amendment 5 placed the model by its camera node once, at load, so the readouts moved and the view stayed still.
- **Decision.**
  1. The converter keeps a mesh whose static alpha is 0 when some clip keys its alpha above 0, written at full opacity. `mesh_fx.gd` starts it at opacity 0 (from `extras.kotor.static_controllers.alpha`) until a clip keys it, and gives it no hologram look.
  2. The module drives a model's emitters and keyed meshes through its clip lanes too, newest clip first (`_active_lanes`).
  3. Every frame, after the clips have posed the models (`RenderingServer.frame_pre_draw`), a camera-frame model is placed again with its `camera` node on the frontend camera, and the camera takes the node's move from its rest pose on the next frame. The shake and the boost pull-back are the content's, at full size; they now move the view, not the readouts.
- **Tests:** `godot_minigame_view_smoke_runs_and_passes`: the readouts hold still under a boost clip, the model camera stays on the camera, the camera takes the hook's move, a mesh with static alpha 0 starts unseen. `cotoroid-assets` `model_glb`: `a_mesh_that_starts_at_alpha_0_and_a_clip_fades_in_is_exported_opaque`, `a_mesh_at_alpha_0_that_no_clip_raises_stays_hidden`.

## Amendment 7 (2026-11-20): an obstacle's hit box is in the scene, and the bot plays the race

- **Status:** Accepted (2026-11-20). Protocol v40, appended within the version like the `PresentationChange` variants of ADR-0012 (no bump, no save refused); no hash change (a query result is in no snapshot).
- **Problem.** The bot reached the swoop race but could not play it: `playtest sweep` refused `--minigame play`, and the core's `seek` policy steered only toward pads, so it struck obstacles and drove the track in about 42 s against the 38.43 s to beat. Steering clear of obstacles needs their boxes. `ObstacleSceneView` gives only `position` (the layout place, where the model stands), and the `hitbump` box of each obstacle model lies elsewhere: for most it is about the layout place, but for some it is 65 to 213 m along the track, and for one 14 to 19 m to the side. A craft steered round `position` meets the box.
- **Decision.**
  1. `ObstacleSceneView` gains `hit_box: Option<[Position; 2]>`, the minimum and maximum corners of the box the contact test uses (the model's `hitbump` box plus the layout place), `None` when the model has none; `#[serde(default, skip_serializing_if = "Option::is_none")]`, so the old wire form still reads.
  2. A fourth headless policy, `weave` (`MinigamePolicy::Weave`, CLI `--minigame-policy weave`): fire held; every 2 m lane across the tunnel is scored by the boxes the craft's path to it would cross within 2.5 s of travel (heavily, nearer first; 4.5 m clearance) and the pads it would take (4 m reach), less a small cost for moving; the craft steers to the best lane with its lateral speed under feedback (`w' = L u - (L / M) w`, `M` taken as 100 m/s). `PolicyMemory::set_obstacles` takes the boxes from the scene. Integers only.
  3. `playtest run|sweep --minigame play` is accepted, and the bot (policy `route-v37`) plays an open race with `weave` (reading the scene once a session) and the turret game with `aim`. The word is recorded in the header and a replay applies it.
- **Result.** A headless run on the first race with `--minigame play --minigame-policy weave`: 24.94 s, no obstacle struck (seek: 42.0 s, 9 obstacles). In the bot sweeps, every run that reached the race won it and went on.
- **Tests:** `cotoroid-protocol` `v36_minigame_types_json_round_trip` (an obstacle with no box leaves `hit_box` out of the wire form); `cotoroid-core` `weave_steers_round_an_obstacle_ahead_toward_the_pad_side`; `cotoroid-playtest` `a_race_is_played_by_steering_to_the_pad_ahead_with_the_throttle_held`; `cotoroid-cli` `the_scenario_word_sets_the_minigame_option_and_empty_leaves_it_off` (now with `play`).

## Amendment 8 (2026-11-21): the turret view sits in the gun cockpit; aim mark on the shot line; readouts in their housings

- **Status:** Accepted (2026-11-21). Frontend only: no protocol, save or hash change.
- **Problem.** Screenshots of the turret module at 16:9 and 32:9 showed: the HUD's "+" was a label whose corner, not its middle, sat on the screen's centre (about 9 px right and 30 px low at 1080p); the camera was a guessed 1.4 m above the craft, so shots (from the craft's centre) passed under the mark at short range; the radar (a mark and six dots, one per fighter group, turned by rotation clips) and the hull gauge hung on the camera, so they floated beside the screen's centre with no frame. The scene's camera model was never read, and the craft's model (a gun cockpit: canopy, gunsight, two instrument housings with lenses) did not turn with the aim.
- **Decision.**
  1. **Camera from the content.** The turret camera's frame is the scene camera model's deepest `camera*` node relative to the model's origin, read as a Godot camera the way `_camera_frame` reads a `camera` node, and applied in the aim's frame: for the turret module 0.55 m up and 0.6 m back, 3 degrees down, inside the cockpit. Without such a node the old 1.4 m world-up lift stays.
  2. **The cockpit turns with the aim.** The craft's models in a turret game take `rotation * aim`; the content's gunsight now sits under the aim mark.
  3. **The aim mark is on the shot line.** It is drawn round its own origin at the screen point of `craft + aim * depth`, where `depth` follows (10/s) the distance along the aim of the living follower nearest the aim within 12 degrees, else 400 m. On a fighter under the mark, the core's shots go there.
  4. **Readouts with no `camera` node ride the craft.** They are authored in the cockpit's frame: the hull gauge's meshes have the right housing's place and rotation (within 6 mm), and the radar's mark stands at the left one. So they are models of the craft, turn with it and show in the housings. (A first build drew them as round screens in the bottom corners; the housings were preferred.)
- **Not done.** The gunsight plate and the radar mark draw as black squares round their lines: probably an additive blend the converter does not carry (follow-up). Shots still start at the craft's centre, not the model's gun-bank hooks (core).
- **Tests:** `godot_minigame_view_smoke_runs_and_passes` (`smoke/minigame_view.gd`): the camera on a synthetic hook, the cockpit and its readouts turning with a 10-degree pitch, readouts off the camera rig, the mark on the shot line and below the centre. Also looked at in windowed captures at 1920x1080 and 5120x1440.

## Amendment 9 (2026-11-21): the session's models get the material fix-ups; a glow sprite is not a force field

- **Status:** Accepted (2026-11-21). Frontend only: no protocol, save or hash change.
- **Problem.** Two causes, both in Godot. (1) `material_fixups.gd` runs once over the module when it loads, but a session's models are built later, when it opens, so their additive materials (TXI `blending additive`, `extras.kotor.blending`) stayed opaque: the turret's gunsight plate (lines on black) drew as a black square, and the cockpit's LEDs as lit panels. (2) The orange rectangles in the turret view are the party ship's engine exhaust (11 x 6 m, a soft orange-white spot on black). A clip keys their opacity (a flicker), so `mesh_fx.gd` took them for a force field (an additive mesh that keys `alpha`) and the shader's field look replaced the texture with bands over the whole sheet.
- **Decision.**
  1. `minigame_view.gd` runs `material_fixups.apply` on each model it builds: the craft's and followers' models, the camera-frame models and the bullets.
  2. `mesh_fx.is_holo_material`: an additive material whose texture is a glow sprite is not a field. A glow sprite is dark at its border (mean brightness under 0.06 on the outer ring of a 16 x 16 copy) and bright in its middle (over 0.4 on the centre 4 x 4); the exhaust texture measures 0.015 and 1.0. A force cage's texture covers its sheet and keeps the field look. Translucent (non-additive) holograms are unchanged.
- **Not done.** The radar's mark has no blending in its TXI, so it is drawn opaque, as converted; inside the dark lens it reads as a small cross. Not checked: whether any force field in the game has a glow-sprite texture (it would now lose the field look).
- **Tests:** `godot_minigame_view_smoke_runs_and_passes` (a session model's additive material is drawn additive); `fx_surface` smoke (an additive glow sprite that keys alpha is not a field; an additive sheet that keys alpha still is).

## Amendment 10 (2026-11-21): one aim mark; the cockpit's own gunsight is hidden until the original's aiming is known

- **Status:** Accepted (2026-11-21: hide the content's sight now, put the question to a behaviour description). Frontend only: no protocol, save or hash change.
- **Problem.** With amendment 9 the gun cockpit's gunsight plate (additive lines) became see-through, so two crosses showed: that plate, 1.27 m ahead and 1.8 degrees under the view's centre, and the HUD's mark on the shot line, 2 to 3 degrees over the centre for a fighter 30 m or more away. The core fires from the craft's centre along the aim (provisional), so only the HUD's mark shows where shots go.
- **Decision.** In a turret game, once the camera's place is read from the content (amendment 8), the craft's additive meshes that stand at rest within 3 m in front of the eye and within 8 degrees of its view axis are the cockpit's own sight and are hidden (`minigame_view._hide_own_sight`; found by place, not by name). The HUD's mark is the one aim mark. How the original aims, and whether its shots go through the gunsight, is an open question. When it is answered, the core's shots change and the gunsight can return as the only mark.
- **Tests:** `godot_minigame_view_smoke_runs_and_passes`: a synthetic cockpit's additive sight on the axis is hidden; an additive lamp off the axis and an opaque strut on it stay.

## Amendment 11 (2026-11-21): only the gun mount turns; the barrels are drawn; bolts face their flight

- **Status:** Accepted (2026-11-21). Frontend only: no protocol, save or hash change.
- **Problem.** (1) Amendment 8 turned all the craft's models with the aim, but the party ship's player entry lists the gun mount, a walkway model, the ship and the two readouts: the whole ship, its engine exhausts with it, swung with the aim. (2) The two gun banks each name a gun model (a barrel 1.4 m long with a `bullethook0` and `ready`/`fire` clips), and the gun mount has the hooks `gunbank0`/`gunbank1` at about (±1.30, 0.66, -0.06) m; the view drew no gun model. (3) A bolt node was placed each frame but never turned, so every bolt kept its model's rest heading (the ship's bolt model is a streak 10.6 m long along its -Z): bolts off that heading showed side-on.
- **Decision.**
  1. In a turret game only the player's model that holds `gunbank*` hooks (the gun mount) and the readouts with no camera node turn with the aim, about the craft's origin (each keeps its rest transform under the aim). The other models keep the craft's rotation.
  2. Each bank's `gun_model` is placed on the hook `gunbank<n>` of its follower's models (none when the hook or model is missing) and plays its `fire` clip when the core reports that bank's shot.
  3. A bolt faces the way it flies: its last move (the view gives positions only, and bolts fly straight), else its shooter's aim (the player in a turret game) or facing.
- **Found, not changed.** The two banks have the same rate and the second names no fire sound, which suggests both guns fire together with one sound; the core fires both on the same tick. The core starts both shots at the craft's centre, 0.55 m under the eye, so the player's bolts fly away nearly along the line of sight and their flat streak is seen edge-on, all but unseen; from the gun hooks they would show. The shot origin is a core change and waits on a behaviour description.
- **Tests:** `godot_minigame_view_smoke_runs_and_passes`: the gun mount, its readout and its gun turn with a 10-degree pitch while a hull model does not; the gun model stands on `gunbank0`; a bolt moving along +x faces +x.

## Amendment 12 (2026-11-21): shots leave their gun's muzzle (provisional); bolts roll to face the camera; the mark follows the guns

- **Status:** Accepted (2026-11-21: shots leave from the barrels now, without waiting for a behaviour description). Provisional. Core and frontend; no protocol, save or hash change outside a minigame session's outcome.
- **Decision.**
  1. **Core.** `PlayAssets::muzzles` (per follower, per bank, millimetres in the follower's frame) is read when the session's assets load: the hook `gunbank<BankID>` on the follower's `Models` plus the gun model's first `bullethook`, turned by the hook's rest orientation. `CompiledBank::muzzle_mm` carries it; `spawn_bullet` starts the shot there, turned by the aim (`fixed::rotate_by_aim`) for the turret player and by the follower's rotation for any other. Counted in `AssetCounts::muzzles_read`.
  2. **Frontend.** The aim mark's shot line starts between the player's mounted guns' `bullethook` nodes (the same muzzles). A bolt also rolls about its flight line so the ribbon's face turns to the camera: from the gunner's seat the party ship's bolts fly nearly along the line of sight and their flat ribbon (in its local YZ plane) was seen edge-on. The roll is presentation only.
- **Tests:** `godot_minigame_view_smoke_runs_and_passes` (the shot line starts at the mounted gun, above the eye; a bolt's face turns to the camera).


## Amendment 13 (2026-12-09): shots fly along their gun's own line; the cockpit's gunsight is the only mark (a behaviour description, provisional)

- **Status:** Accepted (adoption of a behaviour description, all requirements medium confidence and unverified in a live session; the shot-origin question stays open until it has been played). Core, headless policy and frontend; no protocol change and no save change (a minigame session cannot be saved, and nothing the core keeps for it changes shape).
- **Behaviour description.** A shot starts at the gun model's `bullethook0`, its world position and orientation; it flies along that orientation's forward axis (the guns do not re-aim at the cursor, convergence is only the static rotations of `gunbank0` and `gunbank1`); one input fires every due bank, and a bank's fire sound plays only if non-empty; the cockpit's `target` plate is the only mark, no 2D crosshair; the camera is on `camerahook` with its roughly 3 degree downward tilt, view angle 65, near 0.1, far 2000; a hit is the swept segment within the sum of the two `Sphere_Radius` values. Accuracy under the gunsight at short and long range is unknown and stays an open question for play.
- **Decision.**
  1. **Core, direction.** `PlayAssets::muzzle_forwards` holds, per follower and bank, the forward (+Y) axis of the gun model's `bullethook` turned by the `gunbank<BankID>` hook's rest rotation, a Q30 unit vector read with the muzzle from the same node frames (`assets::muzzles_of`); `CompiledBank::muzzle_forward_q30` carries it. In a turret game `play_player_fire` gives each due player bank the direction `rotate_by_aim(aim, forward)`: the whole cockpit turns with the aim, the gun line within it does not. A bank with no hook or gun model keeps the aim as its direction. Enemy shots, and any shot in a race, are unchanged (the research does not cover them).
  2. **Core, already as the behaviour description has it.** Both banks are due on one input and fire on the same tick (`bank_due` per bank); a hit is the exact swept test of the shot's segment against the target's segment with the radius sum (`collide::sphere_sphere_swept`, shot radius 0, so the target's `Sphere_Radius`). Neither changes.
  3. **Policy.** The `aim` policy cannot see the gun lines (they are not in the view), so it learns them: a player's bullet seen on two ticks with the aim unchanged flies along its bank's line, and that line's yaw and pitch less the aim's are the bank's offset; the policy turns the aim toward the nearest fighter less the mean offset of the banks seen. Until a shot is seen the offset is zero.
  4. **Frontend.** `minigame_view.gd` no longer hides the cockpit's own gunsight (`_hide_own_sight` removed) and draws no aim mark (`_aim_mark`, `_shot_origin` and the HUD's cross removed). The camera already sat on the camera model's deepest `camera*` node with its tilt (amendment 8) and the scene's view angle; the camera's near plane is now the area's near clip while a turret session is drawn, and the ordinary one is restored when it ends. The far plane stays the stage's, lifted by the existing ceiling.
- **Supersedes.** Amendment 10 (the sight hidden until the original's aiming is known) and the aim-mark parts of amendments 8 and 12.
- **Saves.** None change. A session holds no save (a save in a session is refused), and compiled banks are rebuilt from the content each time one opens.
- **Tests.** `cotoroid-core`: `a_gun_bank_muzzle_is_its_hook_plus_the_gun_s_bullet_hook_turned_by_the_hook` (the direction too), `a_gun_bank_tilted_by_its_hook_fires_down_and_inward`, `a_shot_hits_within_the_target_s_sphere_radius_along_its_whole_step`, `a_turret_shot_flies_along_its_gun_s_fixed_line_not_the_aim`, `a_policy_hits_a_fighter_with_guns_that_do_not_follow_the_aim`; `godot_minigame_view_smoke_runs_and_passes` (no HUD mark, the cockpit's sight shown, near clip from the area).

## Amendment 14 (2026-12-12): KotOR II's five race routines (provisional, KotOR II only)

- **Status:** Accepted (adoption of a behaviour description; every requirement unverified, medium confidence except where stated). Core only. No protocol change, no save change (a session is never saved), no change to KotOR I (the routines are `ONE_GAME_ROUTINES`, absent from its registry; the new `Craft` fields stay 0 and `false` without a call and `step_jump` returns first). See `specs/minigame.md` section 11.
- **Decision.**
  1. `Craft` gains `jump_velocity` (micro-units per second, up) and `airborne`. After the lateral step of a race tick, `step_jump` adds `v / 60` to `offset[2]` and then takes `45.8 / 60` from `v` (the described order); it ends at `origin.z - |TunnelZNeg|`, clamps to an upper bound without touching `v`, and never runs unless a routine set `airborne`.
  2. `SWMG_SetJumpSpeed` replaces `v` (no airborne guard); `SWMG_PlayerApplyForce` adds its x to the lateral velocity and its z to `v`; y is dropped and counted. The decay is unknown, so the core adds none: the lateral drag already in the lateral step and gravity are the only decays. This is a placeholder to be replaced by an answer, not a finding.
  3. `SWMG_GetTrackPosition` is `PlaySession::track_node` (the placement's own code, without the offset); `SWMG_SetFollowerPosition` sets the player's offset, clamped per bounded axis, clears both velocities and returns a zero vector; `SWMG_DestroyMiniGameObject` sets `dead` in the call, with no death script or event and no player guard.
  4. Contacts need no change: they already test three-dimensional segments with the offset in the place.
- **Not done.** The jump's input (the key is unknown: the content puts the jump in the player's `OnBrake` slot, which the core does not run, and `MinigameInput` has no such field; adding one is a protocol change needing its own ADR and its key); bumping (values are given, no rule); enemy pursuit and guns.
- **Tests.** `minigame_play::` `a_jump_rises_and_falls_under_gravity_to_the_floor`, `a_second_jump_in_the_air_replaces_the_velocity`, `driving_goes_on_in_the_air`, `a_high_jump_passes_over_a_pad_a_low_one_does_not`, the force, track-position, follower-position, destroy and default tests; `k2_shapes::the_synthetic_file_declares_every_handler`.

## Amendment 15 (2026-12-12, protocol v48): the held jump, and KotOR II's gear slot

- **Status:** Accepted. The slots are content facts; the key is ours (none is described).
- **Decision.**
  1. `SCRIPT_LABELS` gains `OnAccelerate` and `OnBrake`. Step 4 of a tick, while fire is held, runs the player's `OnFire`, then its `OnAccelerate`; while jump is held, its `OnBrake`. Every tick, like `OnFire`: the scripts guard themselves (a jump is refused above the ground). No content names both `OnFire` and `OnAccelerate`.
  2. `CoreCommand::MinigameInput` gains `jump` (left out while false). A replay word gains an optional fourth part, `TICK:STEER:FIRE:JUMP`. The policies never jump.
  3. The frontend binds `minigame_jump` to W and Up, and to X on a pad.
- **Open.** `OnHitWorld`: every KotOR II player leaves it empty, so it is not read.
- **Saves.** Step 47 to 48 changes nothing (a session is never saved).
- **Tests.** `minigame_play::held_fire_runs_the_gear_slots_and_held_jump_the_jump_slot_mg_r_1`, the policy word tests, `stepper_sends_input_on_change_only`.

## Amendment 16 (2026-12-13): bumping in KotOR II's races (medium, unverified live)

- **Status:** Accepted. No protocol change; the rule is content-driven by the area's `DoBumping`.
- **Decision.**
  1. A race whose area has `DoBumping` on tests every craft that is not an obstacle against every other by the swept sphere test of contacts. A touch between two followers that are not triggers pushes each to the two radii plus 1.1 units, averaged over its simultaneous touches, clamped to the tunnel, up to three passes. No speed is exchanged. Hit scripts and damage run on the first pass only. The rule is in `PlaySession::bump` and `World::play_bump_hits`; step 8 of a tick runs it.
  2. A rival gets an offset of its own (`FollowerState::offset`, zero until a bump moves it) added to its track place. The player is pushed across and up, a rival across only (ours: a rival has no gravity and would hang for good), and along the track nobody is pushed.
  3. A follower hurt by a bump goes through `play_hit` (its `OnDamage` or the native change) and starts its invincibility. The player also skips one step of its approach to the target speed (`Craft::speed_paused`).
  4. A trigger is tested like the others and gets its `OnHitFollower` when a touch begins, but is neither pushed nor hurt, and a touch with it pushes nobody (our reading of the behaviour description; it goes back as a question). The player's own `OnHitFollower` stays with its contact, so no hit script runs twice.
  5. KotOR I's races have `DoBumping` off, and gun turrets are not races: neither runs any of this.
- **Open.** Whether a trigger pushes a craft that touches it (ours: no, the reading is ours and goes back as a question; a non-trigger craft can still take a trigger's `Bump_Damage`, which the shipped triggers set to 0); whether a hit of 0 starts the invincibility (ours: no); whether the hit is decided before or after the hit scripts (ours: before); the order of the two pushes of one pair (ours: both at once from the positions after the step, so a pair ends further apart than 1.1 units); the start offset of a rival; the push along the track. The sideways push of a force and steering (low) and a rival's offset are as before.
- **Saves.** None: a session is never saved, and no field is added to a save.
- **Tests.** `minigame_play::*_swoop_su14` (the push, the average, the clamp, one hit a period with the speed pause, the damage script, the trigger, the rival's script, bumping off).

## Amendment 17 (2026-12-13): only the player's craft is bumped

- **Status:** Accepted (medium, unverified live). No protocol change. Replaces decisions 1 to 3 of amendment 16 where they differ.
- **Rule.**
  1. The player's craft alone is tested against the other followers. Two rivals never touch, and no rival is ever moved: `FollowerState::offset` is gone.
  2. The followers touched push the player across and up as before. A trigger pushes nobody (amendment 16's reading, now confirmed).
  3. Each rival touched whose invincibility has run out takes the **player's** `Bump_Damage` before any hit script runs, and starts its own period.
  4. After the hit scripts, if the player's invincibility has run out, the player takes the greatest `Bump_Damage` of the rivals touched, skips a step of its approach to the target speed, and starts **twice** its period.
  5. A hit of 0 counts as a hit: `OnDamage` runs and the period starts.
- **Confirmed as built.** A rival's `Start_Offset` is not read. A sideways push decays by the lateral drag alone, 3 per second in the shipped races (now medium).
- **Ours.** A hit script runs when a touch begins, not at every step of it. The push along the track is left out.
- **Tests.** `minigame_play::*_swoop_su14`.
