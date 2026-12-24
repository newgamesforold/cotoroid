// SPDX-License-Identifier: GPL-3.0-or-later

//! Animation actions: which animation a script constant names, how long it
//! plays, and how long it occupies the action queue (ADR-0012 amendment 1,
//! `specs/scheduler.md` section 7).
//!
//! Timing authority is in the core (AGENTS.md): the length of an animation
//! comes from the entity's MDL, parsed here without geometry
//! ([`cotoroid_formats::mdl::ModelTiming`]) and followed up the supermodel
//! chain the way the reference engines resolve an animation (the model's
//! own animations first, then its supermodel's, and so on). Nothing here
//! depends on a frontend's animation player.
//!
//! # Names
//!
//! A script names an animation by an `ANIMATION_*` constant; the engine maps
//! it to an animation name in the entity's model. No game file holds that
//! mapping: the references hard-code it, so this table does. Sources
//! (`docs/UPSTREAM.md` pins): reone `src/libs/game/object/creature.cpp`
//! `Creature::getAnimationName(AnimationType)` and
//! `include/reone/game/types.h` `AnimationType` for the creature names
//! (including the `c`-prefixed variants of non-humanoid models), and KotOR.js
//! `src/module/ModuleObject.ts` / `ModulePlaceable.ts`
//! `animationConstantToAnimation` for the remaining ones, read as rows of
//! `animations.2da` (whose `name` column is the animation name). Where a
//! humanoid and a non-humanoid name exist the table lists both and the
//! first one the entity's model has is used, so the choice follows the
//! model, not a guess about it. Constants the K1 `nwscript.nss` declares and
//! no reference maps are absent: an absent constant is an unknown animation
//! (the action fails at once, takes no time, emits no event and is counted per
//! constant; KotOR.js fails an unknown animation the same way).
//!
//! The looping/once kind follows the constant's name, except for
//! `ANIMATION_LOOPING_GET_LOW`, `_GET_MID` and `_DEACTIVATE`, whose clips
//! `animations.2da` marks fire-and-forget (the content wins over the name).
//! The placeable constants `ACTIVATE`, `DEACTIVATE`, `OPEN` and `CLOSE` are
//! marked looping there but are state transitions and are kept as once.
//! `ACTIVATE` and `DEACTIVATE` play the model's switching clip (`off2on`,
//! `on2off`, rows 315 and 314) when it has one and the placeable is not
//! already in that state, then rest in `on` or `off`; a model without the
//! clip, or a placeable already switched, goes straight to `on` or `off`
//! ([`placeable_switch_spec`]). `OPEN` and `CLOSE` do the same with
//! `close2open` and `open2close` (rows 312 and 313), resting in `open` and
//! `close`. The content times its scenes on these
//! clips: the star map cutscenes wait the 13.1 s of `plc_starmap`'s `off2on`
//! after activating it. xoreos maps the constants to the
//! same clips; KotOR.js plays `on` and `off` at once.
//!
//! No algorithm is ported; the table is data (names), and `docs/THIRD_PARTY.md`
//! lists it.
//!
//! # Timing (ADR-0012 amendment 10)
//!
//! Script animation follows the original as follows:
//!
//! * **Which clip, and how long.** [`ModelAnimations::resolve`] is the one
//!   resolver: the first candidate name the model has, else the terminal
//!   [`TERMINAL_CLIP`] (`default`). [`plan`] uses it for the length and the
//!   frontend's candidate lists end in the same terminal
//!   ([`candidate_list`]), so the core and the presentation agree on what
//!   plays and for how long.
//! * **Unavailable length.** No clip, or a clip whose length is
//!   zero, negative or not finite, takes [`UNAVAILABLE_ANIMATION_TICKS`].
//! * **Speed.** The occupancy of a clip is its length divided by the
//!   magnitude of the speed; a speed of exactly zero gives the clip length.
//!   Reverse playback is not copied (the protocol's speed is unsigned): the
//!   magnitude plays forward.
//! * **Occupancy.** A looping clip with a positive duration
//!   holds the queue for that duration whatever the speed; a one-shot clip
//!   ignores the duration; a duration of zero takes the clip length.
//! * **Direct request.** A creature animation with a negative
//!   duration and a constant of `0..=32` is requested at call time: no
//!   action, nothing cleared, the speed argument not applied ([`plan`] with
//!   `direct`).
//!
//! Not copied: the same-pass chaining of zero-cost actions (which would
//! change the tick model), binary32 arithmetic for the budget (the budget is
//! whole ticks), and reverse playback.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use cotoroid_formats::mdl::{MAX_SUPERMODEL_DEPTH, ModelTiming};
use cotoroid_protocol::{EntityId, EntityKind};

use crate::geometry::round_half_even_saturating;
use crate::world::TICK_RATE_HZ;

/// How many ticks an animation takes when its length is unavailable (the
/// entity has no model, neither the model nor its supermodels have the
/// animation, or the clip's length is not positive): one second
/// ("1000 milliseconds"). Documented rule, counted in
/// `ScriptStats::animation_length_unavailable`, pinned by a test.
pub const UNAVAILABLE_ANIMATION_TICKS: u64 = 60;

/// The clip every resolution ends in when none of its names is in the model.
pub const TERMINAL_CLIP: &str = "default";

/// A duration of at least this many seconds makes the consecutive following
/// animation actions with the same clip and speed redundant.
pub const LONG_REQUEST_SECONDS: u64 = 30;

/// A script's action queue never grows past this many actions (counted
/// refusals): a safety net for an ambient script that queues the
/// same animation again and again.
pub const MAX_QUEUED_ACTIONS: usize = 1024;

/// Counters of the script animation rules (tooling; not saved and not
/// hashed: they restart at zero on a restore, like the other `serde(skip)`
/// counters of ADR-0031).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AnimationCounters {
    /// `PlayAnimation` calls that cleared the caller's queue and put an
    /// `Animate` at its head.
    pub immediate_plays: u64,
    /// Actions removed by those calls.
    pub immediate_cleared: u64,
    /// Committed actions an immediate play left in place.
    pub immediate_kept_committed: u64,
    /// Requests taken directly.
    pub direct_requests: u64,
    /// Animations whose clip is not in the model but `default` is.
    pub fell_back_to_default: u64,
    /// Animations whose clip has a length that is not positive.
    pub nonpositive_length: u64,
    /// Requests with a negative speed (played forward at the magnitude).
    pub negative_speed: u64,
    /// Requests with a speed of exactly zero.
    pub zero_speed: u64,
    /// Redundant followers of a long request that were dropped.
    pub followers_dropped: u64,
    /// Actions refused because the queue was full.
    pub queue_cap_refused: u64,
}

/// Whether an animation repeats.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnimationKind {
    /// Repeats until replaced (or for a given duration).
    Loop,
    /// Plays once ("fire and forget"); a duration argument is ignored.
    Once,
}

/// One `ANIMATION_*` constant.
#[derive(Debug, Clone, Copy)]
pub struct AnimationSpec {
    /// The constant's value.
    pub id: i32,
    /// Looping or fire-and-forget.
    pub kind: AnimationKind,
    /// Candidate animation names, preferred first.
    pub names: &'static [&'static str],
}

use AnimationKind::{Loop, Once};

const fn spec(id: i32, kind: AnimationKind, names: &'static [&'static str]) -> AnimationSpec {
    AnimationSpec { id, kind, names }
}

/// Creatures (and the player).
const CREATURE: &[AnimationSpec] = &[
    spec(0, Loop, &["pause1", "cpause1"]),
    spec(1, Loop, &["pause2", "cpause2"]),
    spec(2, Loop, &["listen"]),
    spec(3, Loop, &["meditate"]),
    spec(5, Loop, &["tlknorm"]),
    spec(6, Loop, &["tlkplead"]),
    spec(7, Loop, &["tlkforce"]),
    spec(8, Loop, &["tlklaugh"]),
    spec(9, Loop, &["tlksad"]),
    spec(10, Once, &["getfromgnd"]),
    spec(11, Once, &["getfromtbl"]),
    spec(12, Loop, &["pausetrd"]),
    spec(13, Loop, &["pausepsn"]),
    spec(14, Loop, &["flirt"]),
    spec(15, Loop, &["usecomplp"]),
    spec(16, Loop, &["dance"]),
    spec(17, Loop, &["dance1"]),
    spec(18, Loop, &["horror"]),
    spec(19, Loop, &["g8r1", "creadyr"]),
    spec(20, Once, &["deactivate", "disabled"]),
    spec(21, Loop, &["spasm", "cspasm"]),
    spec(22, Loop, &["sleep"]),
    spec(23, Loop, &["prone"]),
    spec(24, Loop, &["pause3"]),
    spec(25, Loop, &["weld"]),
    spec(26, Loop, &["dead", "cdead"]),
    spec(27, Loop, &["talkinj"]),
    spec(28, Loop, &["listeninj"]),
    spec(29, Loop, &["treatinjlp"]),
    spec(30, Loop, &["dead3"]),
    spec(31, Loop, &["kdtlkangry"]),
    spec(32, Loop, &["kdtlksad"]),
    // 33 to 46 and 121 to 124 are KotOR II's own (ADR-0031 amendments 40
    // and 41). The clip's row in
    // `animations.2da` says whether it loops, not the constant's name
    // (33, 34 and 41 are called looping, 121 and 122 fire-and-forget). 43
    // (CLOSED) is a placeable's and stays unknown on a creature.
    spec(33, Once, &["disablemine"]),
    spec(34, Once, &["unlockdr"]),
    spec(35, Loop, &["meditatesit", "meditate"]),
    spec(36, Loop, SIT_CHAIR),
    spec(37, Loop, SIT_CHAIR_DRINK),
    spec(38, Loop, SIT_CHAIR_PAZAAK),
    spec(39, Loop, SIT_CHAIR_COMP1),
    spec(40, Loop, SIT_CHAIR_COMP2),
    spec(41, Once, &["forcerage"]),
    spec(44, Loop, &["stealth"]),
    spec(45, Loop, &["choke"]),
    spec(46, Loop, &["meditatestand"]),
    spec(100, Once, &["hturnl", "chturnl"]),
    spec(101, Once, &["hturnr", "chturnr"]),
    spec(102, Once, &["pausesh"]),
    spec(103, Once, &["pausebrd"]),
    spec(104, Once, &["salute"]),
    spec(105, Once, &["bow"]),
    spec(106, Once, &["greeting"]),
    spec(107, Once, &["taunt", "ctaunt"]),
    spec(108, Once, &["victory", "cvictory"]),
    // 109 and 110 (ANIMATION_FIREFORGET_VICTORY2, _VICTORY3): KotOR.js
    // `animationConstantToAnimation` maps both to the state of 108 (VICTORY1),
    // the same clip. reone leaves them unsupported.
    // ANIMATION_LOOPING_WORSHIP (4) is unknown in KotOR I and `WORSHIP` in
    // KotOR II.
    spec(109, Once, &["victory", "cvictory"]),
    spec(110, Once, &["victory", "cvictory"]),
    spec(112, Once, &["inject"]),
    spec(113, Once, &["usecomp"]),
    spec(114, Once, &["persuade"]),
    spec(115, Once, &["activate"]),
    spec(116, Loop, &["choke"]),
    spec(117, Once, &["throwgren"]),
    spec(118, Once, &["throwgren1"]),
    spec(119, Once, &["usecomp"]),
    spec(120, Once, &["treatinj"]),
    spec(121, Loop, &["castoutlp1"]),
    spec(122, Loop, &["open"]),
    spec(123, Once, &["diveroll"]),
    spec(124, Once, &["forcerage"]),
];

/// KotOR II's five poses on a chair (`ANIMATION_LOOPING_SIT_CHAIR` and the
/// four after it, `Sit_Chair` to `Sit_Chair_Comp2` in
/// `dialoganimations.2da`). Its humanoid supermodel has five loops for them,
/// in order; KotOR.js maps the first three so and plays the first for the
/// two computer poses, which play the fourth and fifth.
const SIT_CHAIR: &[&str] = &["animloop01"];
const SIT_CHAIR_DRINK: &[&str] = &["animloop02"];
const SIT_CHAIR_PAZAAK: &[&str] = &["animloop03"];
const SIT_CHAIR_COMP1: &[&str] = &["animloop04"];
const SIT_CHAIR_COMP2: &[&str] = &["animloop05"];

/// Doors and placeables.
const OBJECT: &[AnimationSpec] = &[
    // KotOR II's `ANIMATION_LOOPING_CLOSED`.
    spec(43, Loop, &["closed", "close"]),
    spec(200, Once, &["off2on", "on"]),
    spec(201, Once, &["on2off", "off"]),
    spec(202, Once, &["close2open", "open"]),
    spec(203, Once, &["open2close", "close"]),
    spec(204, Loop, &["animloop01"]),
    spec(205, Loop, &["animloop02"]),
    spec(206, Loop, &["animloop03"]),
    spec(207, Loop, &["animloop04"]),
    spec(208, Loop, &["animloop05"]),
    spec(209, Loop, &["animloop06"]),
    spec(210, Loop, &["animloop07"]),
    spec(211, Loop, &["animloop08"]),
    spec(212, Loop, &["animloop09"]),
    spec(213, Loop, &["animloop10"]),
];

/// `ANIMATION_PLACEABLE_ACTIVATE` on a placeable that is already on,
/// `_DEACTIVATE` on one already off, `_OPEN` on one already open and `_CLOSE`
/// on one already closed: the resting clip, no switching clip.
const SETTLED_ON: AnimationSpec = spec(200, Once, &["on"]);
const SETTLED_OFF: AnimationSpec = spec(201, Once, &["off"]);
const SETTLED_OPEN: AnimationSpec = spec(202, Once, &["open"]);
const SETTLED_CLOSED: AnimationSpec = spec(203, Once, &["close"]);

/// The spec of a placeable's `ACTIVATE` (200), `DEACTIVATE` (201), `OPEN`
/// (202) or `CLOSE` (203) given its current `AnimationState` (4 activated,
/// 5 deactivated) and whether it is shown open (`open`: opened, or resting
/// in the open pose): the switching clip unless the placeable is already in
/// the target state. `None` for any other constant.
#[must_use]
pub fn placeable_switch_spec(
    animation: i32,
    state: u8,
    open: bool,
) -> Option<&'static AnimationSpec> {
    match (animation, state, open) {
        (200, 4, _) => Some(&SETTLED_ON),
        (201, 5, _) => Some(&SETTLED_OFF),
        (202, _, true) => Some(&SETTLED_OPEN),
        (203, _, false) => Some(&SETTLED_CLOSED),
        (200..=203, _, _) => spec_for(EntityKind::Placeable, animation),
        _ => None,
    }
}

/// (ADR-0031) Mappings from dialoganimations.2da row indices to AnimationSpec.
pub const DIALOG_ANIMS: &[AnimationSpec] = &[
    spec(0, Loop, &["pause1", "cpause1"]),
    spec(1, Loop, &["g8r1", "creadyr"]),
    spec(6, Loop, &["dead", "cdead"]),
    spec(8, Loop, &["dead1", "dead", "cdead"]),
    spec(11, Once, &["g8g1", "cdodgeg"]),
    spec(23, Loop, &["spasm", "cspasm"]),
    spec(28, Once, &["taunt", "ctaunt"]),
    spec(29, Once, &["greeting"]),
    spec(30, Loop, &["listen"]),
    spec(32, Loop, &["meditate"]),
    spec(33, Loop, &["worship"]),
    spec(34, Once, &["salute"]),
    spec(35, Once, &["bow"]),
    spec(38, Loop, &["tlknorm"]),
    spec(39, Loop, &["tlkplead"]),
    spec(40, Loop, &["tlkforce"]),
    spec(41, Loop, &["tlklaugh"]),
    spec(42, Loop, &["tlksad"]),
    spec(44, Once, &["victory", "cvictory"]),
    spec(52, Loop, &["pause2", "cpause2"]),
    spec(53, Once, &["hturnl", "chturnl"]),
    spec(54, Once, &["hturnr", "chturnr"]),
    spec(55, Once, &["pausesh"]),
    spec(56, Once, &["pausebrd"]),
    spec(57, Loop, &["pausetrd"]),
    spec(58, Loop, &["pausepsn"]),
    spec(59, Once, &["getfromgnd"]),
    spec(60, Once, &["getfromtbl"]),
    spec(70, Once, &["inject"]),
    spec(92, Loop, &["pauseinj"]),
    spec(112, Loop, &["usecomplp"]),
    spec(118, Once, &["deactivate", "disabled"]),
    spec(120, Loop, &["flirt"]),
    spec(121, Once, &["usecomp"]),
    spec(122, Loop, &["dance"]),
    spec(123, Loop, &["dance1"]),
    spec(124, Loop, &["horror"]),
    spec(125, Once, &["usecomp"]),
    spec(126, Once, &["persuade"]),
    spec(127, Once, &["activate"]),
    spec(129, Once, &["throwgren"]),
    spec(130, Once, &["throwgren1"]),
    spec(137, Loop, &["sleep"]),
    spec(138, Loop, &["paralyzed"]),
    spec(139, Loop, &["prone"]),
    spec(148, Loop, &["g8r1", "creadyr"]),
    spec(149, Loop, &["pause1", "cpause1"]),
    spec(150, Loop, &["choke"]),
    spec(151, Loop, &["pause3"]),
    spec(152, Loop, &["weld"]),
    spec(154, Loop, &["talkinj"]),
    spec(155, Loop, &["listeninj"]),
    spec(156, Loop, &["dead3"]),
    spec(159, Once, &["treatinj"]),
    spec(160, Loop, &["treatinjlp"]),
    spec(163, Loop, &["kdtlkangry"]),
    spec(164, Loop, &["kdtlksad"]),
    spec(221, Once, &["die", "cdie"]),
    // KotOR II's own rows (ADR-0031 amendment 39): `name` there is the
    // `description` of the clip's row in `animations.2da`. KotOR I's table
    // ends before them.
    spec(403, Once, &["touchheart"]),
    spec(404, Once, &["rolleyes"]),
    spec(405, Once, &["itemequip"]),
    spec(406, Loop, &["standstill"]),
    spec(407, Once, &["nodyes"]),
    spec(408, Once, &["nodno"]),
    spec(409, Once, &["point"]),
    spec(410, Loop, &["pointloop"]),
    spec(411, Once, &["pointdown"]),
    spec(412, Once, &["scanning"]),
    spec(413, Once, &["shrug"]),
    spec(424, Loop, SIT_CHAIR),
    spec(425, Loop, SIT_CHAIR_DRINK),
    spec(426, Loop, SIT_CHAIR_PAZAAK),
    spec(427, Loop, SIT_CHAIR_COMP1),
    spec(428, Loop, SIT_CHAIR_COMP2),
    spec(499, Once, &["cuthand"]),
    spec(500, Once, &["lhandchop"]),
    spec(501, Once, &["collapse"]),
    spec(503, Once, &["collapsestand"]),
    spec(504, Once, &["powerpunch"]),
    spec(505, Once, &["uppoint"]),
    spec(506, Once, &["downpoint"]),
    spec(507, Once, &["offhood"]),
    spec(508, Once, &["onhood"]),
    spec(510, Loop, &["talkprone"]),
    spec(511, Once, &["talkpronedie"]),
];

/// The table for an entity kind (`None`: the kind has no model to animate).
#[must_use]
pub fn table_for(kind: EntityKind) -> Option<&'static [AnimationSpec]> {
    match kind {
        EntityKind::Creature | EntityKind::Player | EntityKind::Generic => Some(CREATURE),
        EntityKind::Door | EntityKind::Placeable => Some(OBJECT),
        _ => None,
    }
}

/// The animation a constant names on an entity of `kind`.
#[must_use]
pub fn spec_for(kind: EntityKind, id: i32) -> Option<&'static AnimationSpec> {
    table_for(kind)?.iter().find(|s| s.id == id)
}

/// The numbers an original save holds for a creature's queued animations, and
/// the constant a script gave for each. The original turns the constant into a
/// number of its own when it queues the animation. The numbers are KotOR.js
/// `ModuleCreatureAnimState` (`docs/THIRD_PARTY.md`); each one found in a
/// save agrees with the constants of the script that queued it, which put
/// 10121 and 10125 where they are here and add 10165 (`specs/saves.md` 12.6).
const SAVED_CREATURE: &[(i32, i32)] = &[
    (10_000, 0),
    (10_001, 19),
    (10_006, 26),
    (10_023, 21),
    (10_028, 107),
    (10_029, 106),
    (10_030, 2),
    (10_032, 3),
    (10_033, 4),
    (10_034, 104),
    (10_035, 105),
    (10_038, 5),
    (10_039, 6),
    (10_040, 7),
    (10_041, 8),
    (10_042, 9),
    (10_044, 108),
    (10_052, 1),
    (10_053, 100),
    (10_054, 101),
    (10_055, 102),
    (10_056, 103),
    (10_057, 12),
    (10_058, 13),
    (10_059, 10),
    (10_060, 11),
    (10_070, 112),
    (10_112, 15),
    (10_118, 20),
    (10_120, 14),
    (10_121, 15),
    (10_122, 16),
    (10_123, 17),
    (10_124, 18),
    (10_125, 113),
    (10_126, 114),
    (10_127, 115),
    (10_129, 117),
    (10_130, 118),
    (10_133, 44),
    (10_137, 22),
    (10_139, 23),
    (10_150, 116),
    (10_151, 24),
    (10_152, 25),
    (10_154, 27),
    (10_155, 28),
    (10_156, 30),
    (10_159, 120),
    (10_160, 29),
    (10_163, 31),
    (10_164, 32),
    (10_165, 33),
];

/// As [`SAVED_CREATURE`], for doors and placeables (KotOR.js
/// `ModulePlaceableAnimState`).
const SAVED_OBJECT: &[(i32, i32)] = &[
    (10_073, 200),
    (10_074, 201),
    (10_075, 202),
    (10_076, 203),
    (10_106, 204),
    (10_107, 205),
    (10_108, 206),
    (10_110, 207),
    (10_111, 208),
    (10_112, 209),
    (10_113, 210),
    (10_114, 211),
    (10_115, 212),
    (10_116, 213),
];

/// What a script asked for when an original save holds the number `saved` for
/// a queued animation of an entity of `kind`: a constant, or, in a game
/// whose scripts can name rows of `animations.2da`, a number above
/// `rows_above`, of which the save keeps the bare row.
#[must_use]
pub fn from_saved(kind: EntityKind, saved: i32, rows_above: Option<i32>) -> Option<i32> {
    let table = match kind {
        EntityKind::Creature | EntityKind::Player | EntityKind::Generic => SAVED_CREATURE,
        EntityKind::Door | EntityKind::Placeable => SAVED_OBJECT,
        _ => return None,
    };
    if let Some((_, constant)) = table.iter().find(|(number, _)| *number == saved) {
        return Some(*constant);
    }
    let above = rows_above?;
    (0..above)
        .contains(&saved)
        .then_some(above + saved)
        .filter(|n| script_row(kind, *n, rows_above).is_some())
}

/// `ANIMATION_LOOPING_WORSHIP` (4) on a creature of KotOR II: the meditate
/// clip (`GameTraits::worship_meditates`).
const WORSHIP: AnimationSpec = spec(4, Loop, &["meditate"]);

/// The spec of [`WORSHIP`] when `id` is that constant on a creature.
#[must_use]
pub fn worship_spec(kind: EntityKind, id: i32) -> Option<&'static AnimationSpec> {
    (id == WORSHIP.id && matches!(kind, EntityKind::Creature | EntityKind::Player))
        .then_some(&WORSHIP)
}

/// The clip a script's animation number asks an entity for: its names,
/// preferred first, and whether it loops.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScriptClip {
    /// Looping or fire-and-forget.
    pub kind: AnimationKind,
    /// Candidate animation names, preferred first.
    pub names: Vec<String>,
}

impl From<&AnimationSpec> for ScriptClip {
    fn from(spec: &AnimationSpec) -> Self {
        Self {
            kind: spec.kind,
            names: spec.names.iter().map(|n| (*n).to_owned()).collect(),
        }
    }
}

/// The row of `animations.2da` a creature's animation number names in a game
/// where the numbers above `rows_above` are rows
/// (`GameTraits::script_animation_rows_above`).
#[must_use]
pub fn script_row(kind: EntityKind, animation: i32, rows_above: Option<i32>) -> Option<i32> {
    let creature = matches!(
        kind,
        EntityKind::Creature | EntityKind::Player | EntityKind::Generic
    );
    rows_above
        .filter(|above| creature && animation > *above)
        .map(|above| animation - above)
}

/// Every animation name any table can produce, sorted and distinct (for
/// tests and content checks).
#[must_use]
pub fn all_names() -> Vec<&'static str> {
    let set: BTreeSet<&'static str> = CREATURE
        .iter()
        .chain(OBJECT)
        .flat_map(|s| s.names.iter().copied())
        .collect();
    set.into_iter().collect()
}

/// What [`ModelAnimations::resolve`] found.
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedClip {
    /// The clip's name in the model.
    pub name: String,
    /// Its length in seconds as the model states it (it may be zero).
    pub length: f32,
    /// None of the names was in the model: this is the terminal `default`.
    pub fell_back: bool,
}

impl ResolvedClip {
    /// The length when it is usable: finite and positive.
    #[must_use]
    pub fn usable_length(&self) -> Option<f32> {
        (self.length.is_finite() && self.length > 0.0).then_some(self.length)
    }
}

/// The candidate list a frontend gives its animation player for `names`: the
/// names in order, each once, then the terminal [`TERMINAL_CLIP`]. The
/// same list [`ModelAnimations::resolve`] walks.
#[must_use]
pub fn candidate_list(names: &[&str]) -> Vec<String> {
    let mut out: Vec<String> = Vec::with_capacity(names.len() + 1);
    for n in names.iter().copied().filter(|n| *n != TERMINAL_CLIP) {
        if !out.iter().any(|o| o == n) {
            out.push(n.to_owned());
        }
    }
    out.push(TERMINAL_CLIP.to_owned());
    out
}

/// One animation of a model: name, length in seconds, events `(name, time)`.
pub type AnimationTimingEntry = (String, f32, Vec<(String, f32)>);

/// The animation lengths of one model, supermodels included, and the
/// times of their events (combat reads the `hit` event, ADR-0022).
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ModelAnimations {
    lengths: BTreeMap<String, f32>,
    /// Events per animation (lowercase names), in time order.
    events: BTreeMap<String, Vec<(String, f32)>>,
}

impl ModelAnimations {
    /// From `(name, length in seconds)` pairs; the first of a name wins.
    pub fn from_lengths<I: IntoIterator<Item = (String, f32)>>(pairs: I) -> Self {
        let mut lengths = BTreeMap::new();
        for (name, length) in pairs {
            lengths.entry(name).or_insert(length);
        }
        Self {
            lengths,
            events: BTreeMap::new(),
        }
    }

    /// As [`ModelAnimations::from_lengths`], with each animation's events
    /// `(name, time in seconds)`; the first animation of a name wins, with
    /// its events. Event names are lowercased; non-finite or negative
    /// times are dropped.
    pub fn from_timings<I: IntoIterator<Item = AnimationTimingEntry>>(timings: I) -> Self {
        let mut out = Self::default();
        for (name, length, events) in timings {
            if out.lengths.contains_key(&name) {
                continue;
            }
            let mut events: Vec<(String, f32)> = events
                .into_iter()
                .filter(|(_, t)| t.is_finite() && *t >= 0.0)
                .map(|(n, t)| (n.to_ascii_lowercase(), t))
                .collect();
            events.sort_by(|a, b| a.1.total_cmp(&b.1));
            out.lengths.insert(name.clone(), length);
            if !events.is_empty() {
                out.events.insert(name, events);
            }
        }
        out
    }

    /// The time in seconds of the first event `event` (lowercase) of
    /// animation `name`, if the model has both.
    #[must_use]
    pub fn event_time(&self, name: &str, event: &str) -> Option<f32> {
        self.events
            .get(name)?
            .iter()
            .find(|(n, _)| n == event)
            .map(|(_, t)| *t)
    }

    /// The times in seconds of every event `event` (lowercase) of
    /// animation `name`, in time order (the attacks of a round
    /// ride on a clip's `hit` events).
    #[must_use]
    pub fn event_times(&self, name: &str, event: &str) -> Vec<f32> {
        self.events.get(name).map_or_else(Vec::new, |list| {
            list.iter()
                .filter(|(n, _)| n == event)
                .map(|(_, t)| *t)
                .collect()
        })
    }

    /// The length in seconds of `name` (lowercase), if the model has it.
    #[must_use]
    pub fn length(&self, name: &str) -> Option<f32> {
        self.lengths.get(name).copied()
    }

    /// Whether the model has an animation with `name` (lowercase).
    #[must_use]
    pub fn contains(&self, name: &str) -> bool {
        self.lengths.contains_key(name)
    }

    /// The clip a list of candidate names plays on this model: the first
    /// name the model has, else the terminal [`TERMINAL_CLIP`]; `None` when
    /// the model has neither. The one resolver of the core (`plan`) and, by
    /// [`candidate_list`], of the frontend's candidate lists.
    #[must_use]
    pub fn resolve(&self, names: &[&str]) -> Option<ResolvedClip> {
        let (name, fell_back) = names
            .iter()
            .copied()
            .find(|n| self.contains(n))
            .map(|n| (n, false))
            .or_else(|| {
                self.contains(TERMINAL_CLIP)
                    .then_some((TERMINAL_CLIP, true))
            })?;
        Some(ResolvedClip {
            name: name.to_owned(),
            length: self.length(name)?,
            fell_back,
        })
    }

    /// Alias for [`ModelAnimations::length`].
    #[must_use]
    pub fn clip_length(&self, name: &str) -> Option<f32> {
        self.length(name)
    }

    /// The lowercased clip names of all distinct animations.
    pub fn clip_names(&self) -> impl Iterator<Item = &str> {
        self.lengths.keys().map(String::as_str)
    }

    /// Number of distinct animations.
    #[must_use]
    pub fn len(&self) -> usize {
        self.lengths.len()
    }

    /// No animations.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.lengths.is_empty()
    }
}

/// What reading the models of a module found (counts only).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AnimationLoadReport {
    /// Distinct entity models looked up.
    pub models: usize,
    /// Of those, with at least one animation.
    pub with_animations: usize,
    /// MDLs (models or supermodels) that were not in the stack.
    pub missing: usize,
    /// MDLs the timing reader refused.
    pub unreadable: usize,
}

/// The animation tables of entities: reads each distinct model once.
/// `entities` pairs an entity with its model, when it has one.
pub(crate) fn load_for_entities<'a>(
    entities: impl IntoIterator<Item = (EntityId, Option<&'a str>)>,
    read_mdl: &mut dyn FnMut(&str) -> Option<Vec<u8>>,
) -> (
    BTreeMap<EntityId, Arc<ModelAnimations>>,
    AnimationLoadReport,
) {
    let entities: Vec<(EntityId, &str)> = entities
        .into_iter()
        .filter_map(|(id, m)| Some((id, m?)))
        .collect();
    let models: BTreeSet<String> = entities.iter().map(|(_, m)| (*m).to_owned()).collect();
    let (by_model, report) = load_models(&models, read_mdl);
    let per_entity = entities
        .into_iter()
        .filter_map(|(id, m)| Some((id, by_model.get(m)?.clone())))
        .collect();
    (per_entity, report)
}

/// The animations of one model (lowercase resref), supermodels included, or
/// `None` when the stack has no timing for it. The module load and the
/// restore of a Cotoroid save read a conversation's camera model with this
/// one function (ADR-0029 amendment 1, ADR-0031).
pub(crate) fn model_animations_of(
    name: &str,
    read_mdl: &mut dyn FnMut(&str) -> Option<Vec<u8>>,
) -> Option<Arc<ModelAnimations>> {
    let models = BTreeSet::from([name.to_owned()]);
    let (mut by_model, _) = load_models(&models, read_mdl);
    by_model.remove(name).filter(|a| !a.is_empty())
}

/// (v15, ADR-0033) Computes a SHA-256 digest covering the resolved animation source chain
/// of `model` (its MDL bytes and all supermodels in its chain).
pub fn stunt_chain_digest(
    model: &str,
    read_mdl: &mut dyn FnMut(&str) -> Option<Vec<u8>>,
) -> Option<String> {
    let mut visited = BTreeSet::new();
    let mut next = Some(model.to_ascii_lowercase());
    let mut depth = 0;
    let mut digest_input = String::new();
    let mut found_any = false;

    while let Some(name) = next.take() {
        if depth > MAX_SUPERMODEL_DEPTH || !visited.insert(name.clone()) {
            break;
        }
        depth += 1;
        let Some(bytes) = read_mdl(&name) else {
            break;
        };
        found_any = true;
        let hash = crate::dialogue::library::sha256_hex(&bytes);
        if !digest_input.is_empty() {
            digest_input.push(':');
        }
        digest_input.push_str(&name);
        digest_input.push(':');
        digest_input.push_str(&hash);

        if let Ok(timing) = ModelTiming::parse(&bytes)
            && let Some(supermodel) = timing.header.supermodel
        {
            let sm = supermodel.trim().to_ascii_lowercase();
            if !sm.is_empty() && sm != "null" && sm != "****" {
                next = Some(sm);
            }
        }
    }

    if found_any {
        Some(crate::dialogue::library::sha256_hex(
            digest_input.as_bytes(),
        ))
    } else {
        None
    }
}

/// Reads the animation timing of `models` (lowercase resrefs) through
/// `read_mdl` (bytes of `<name>.mdl`, or `None` when the stack has none),
/// following supermodels up to a fixed depth. Never panics on malformed
/// models: they are counted and contribute nothing.
pub fn load_models(
    models: &BTreeSet<String>,
    read_mdl: &mut dyn FnMut(&str) -> Option<Vec<u8>>,
) -> (BTreeMap<String, Arc<ModelAnimations>>, AnimationLoadReport) {
    let mut report = AnimationLoadReport::default();
    let mut timings: BTreeMap<String, Option<ModelTiming>> = BTreeMap::new();
    let mut out = BTreeMap::new();
    for model in models {
        report.models += 1;
        let mut pairs: Vec<AnimationTimingEntry> = Vec::new();
        let mut visited = BTreeSet::new();
        let mut next = Some(model.clone());
        let mut depth = 0;
        while let Some(name) = next.take() {
            if depth > MAX_SUPERMODEL_DEPTH || !visited.insert(name.clone()) {
                break;
            }
            depth += 1;
            if !timings.contains_key(&name) {
                let parsed = match read_mdl(&name) {
                    None => {
                        report.missing += 1;
                        None
                    }
                    Some(bytes) => match ModelTiming::parse(&bytes) {
                        Ok(t) => Some(t),
                        Err(_) => {
                            report.unreadable += 1;
                            None
                        }
                    },
                };
                timings.insert(name.clone(), parsed);
            }
            let Some(Some(timing)) = timings.get(&name) else {
                break;
            };
            pairs.extend(
                timing
                    .animations
                    .iter()
                    .filter(|a| a.length_s.is_finite() && a.length_s >= 0.0)
                    .map(|a| {
                        let events = a.events.iter().map(|e| (e.name.clone(), e.time)).collect();
                        (a.name.clone(), a.length_s, events)
                    }),
            );
            next = timing.header.supermodel.clone();
        }
        let anims = ModelAnimations::from_timings(pairs);
        if !anims.is_empty() {
            report.with_animations += 1;
        }
        out.insert(model.clone(), Arc::new(anims));
    }
    (out, report)
}

/// What starting an animation does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    /// The animation's name in the entity's model.
    pub name: String,
    /// Repeats.
    pub looping: bool,
    /// Ticks the animation plays (`None`: until replaced).
    pub play_ticks: Option<u64>,
    /// Ticks the action occupies the queue (0 and 1 both mean: the next
    /// action starts on the next tick).
    pub occupy_ticks: u64,
    /// A length was needed and the model did not supply a usable one
    /// ([`UNAVAILABLE_ANIMATION_TICKS`] at normal speed was used).
    pub length_missing: bool,
    /// None of the candidate names is in the model and the terminal
    /// `default` was used (`name` is `default`).
    pub fell_back: bool,
    /// The model has the clip but states a length that is not positive;
    /// a subset of `length_missing`.
    pub length_nonpositive: bool,
}

/// `seconds * 60 * 1000 / speed_milli` ticks, rounded half to even. The
/// product and the quotient are each one IEEE operation in `f64`.
pub(crate) fn scaled_ticks(seconds: f32, speed_milli: u32) -> u64 {
    let speed = f64::from(speed_milli.max(1));
    let ticks =
        round_half_even_saturating(f64::from(seconds) * f64::from(TICK_RATE_HZ) * 1000.0 / speed);
    u64::try_from(ticks.clamp(0, 1 << 42)).unwrap_or(0)
}

/// Plans the animation `spec` on a model with `models`' timing (the module docs list the rules).
///
/// `speed_milli` is the magnitude of the script's speed in thousandths; zero
/// is a speed of exactly zero, which occupies the queue for the clip length.
/// `duration_ticks` is the script's duration argument in ticks:
/// negative (the script gave a negative duration, `-1.0` in content) means
/// "until the next animation", zero is "not given", positive is a duration.
///
/// * A fire-and-forget animation plays its length (divided by the speed) and
///   ignores the duration (the declaration of `ActionPlayAnimation`).
/// * A looping animation with a negative duration loops until the next
///   animation is applied and does not hold the queue.
/// * A looping animation with a positive duration loops for that long,
///   whatever the speed.
/// * A looping animation without a duration plays one cycle (KotOR.js).
/// * When no usable length is available, one second ([`UNAVAILABLE_ANIMATION_TICKS`]
///   at normal speed: it divides it by the speed like a clip length).
#[must_use]
pub fn plan(
    spec: &AnimationSpec,
    model: Option<&ModelAnimations>,
    speed_milli: u32,
    duration_ticks: i64,
) -> Plan {
    plan_names(spec.kind, spec.names, model, speed_milli, duration_ticks)
}

/// [`plan`] for a clip a script asked for.
#[must_use]
pub fn plan_clip(
    clip: &ScriptClip,
    model: Option<&ModelAnimations>,
    speed_milli: u32,
    duration_ticks: i64,
) -> Plan {
    let names: Vec<&str> = clip.names.iter().map(String::as_str).collect();
    plan_names(clip.kind, &names, model, speed_milli, duration_ticks)
}

fn plan_names(
    kind: AnimationKind,
    names: &[&str],
    model: Option<&ModelAnimations>,
    speed_milli: u32,
    duration_ticks: i64,
) -> Plan {
    let resolved = model.and_then(|m| m.resolve(names));
    let (name, fell_back, length, nonpositive) = match &resolved {
        Some(r) => (
            r.name.clone(),
            r.fell_back,
            r.usable_length(),
            r.usable_length().is_none(),
        ),
        None => (
            names.first().copied().unwrap_or_default().to_owned(),
            false,
            None,
            false,
        ),
    };
    // The budget is L / |speed|, with L one second when the length is
    // unavailable; a speed of exactly zero gives L.
    let occupancy_speed = if speed_milli == 0 { 1000 } else { speed_milli };
    let one_cycle = scaled_ticks(length.unwrap_or(1.0), occupancy_speed);
    let (looping, play_ticks, occupy_ticks) = match kind {
        Once => (false, Some(one_cycle), one_cycle),
        Loop if duration_ticks < 0 => (true, None, 0),
        Loop if duration_ticks > 0 => {
            let d = u64::try_from(duration_ticks).unwrap_or(0);
            (true, Some(d), d)
        }
        Loop => (true, Some(one_cycle), one_cycle),
    };
    let length_needed = kind == Once || duration_ticks == 0;
    Plan {
        name,
        looping,
        play_ticks,
        occupy_ticks,
        length_missing: length.is_none() && length_needed,
        fell_back,
        length_nonpositive: nonpositive && length_needed,
    }
}

/// Plans a direct state request: the animation is started at call
/// time with no action. The playback speed is the creature's own (normal; the
/// core keeps none), a looping animation repeats until replaced and a
/// one-shot plays its length once. It never occupies a queue.
#[must_use]
pub fn plan_direct(clip: &ScriptClip, model: Option<&ModelAnimations>) -> Plan {
    Plan {
        occupy_ticks: 0,
        ..plan_clip(clip, model, 1000, -1)
    }
}

/// Whether a constant is one that is taken directly when the duration is
/// negative: a creature animation of 0 to `last`
/// (`GameTraits::last_direct_animation`).
#[must_use]
pub fn is_direct_candidate(kind: EntityKind, animation: i32, last: i32) -> bool {
    matches!(
        kind,
        EntityKind::Creature | EntityKind::Player | EntityKind::Generic
    ) && (0..=last).contains(&animation)
}

/// (ADR-0031) Plans a dialogue animation from an AnimList animation ID.
#[must_use]
pub fn dialog_plan(id: u32, model: Option<&ModelAnimations>, line_ticks: u64) -> Option<Plan> {
    if !(1_000..10_000).contains(&id) {
        let row = i32::try_from(if id >= 10_000 { id - 10_000 } else { id }).ok()?;
        let spec = DIALOG_ANIMS.iter().find(|s| s.id == row)?;
        Some(plan(
            spec,
            model,
            1000,
            i64::try_from(line_ticks.max(1)).unwrap_or(i64::MAX),
        ))
    } else if (1_000..1_400).contains(&id) {
        // A scene clip plays once, with a weapon (`w`) or without; the ones
        // that loop have an `l` in their name and numbers of their own
        // (ADR-0018 amendment 52).
        let name = match id {
            1_000..1_200 => format!("cut{:03}", id - 1_000 + 1),
            _ => format!("cut{:03}w", id - 1_200 + 1),
        };
        let length = model
            .and_then(|m| m.length(&name))
            .filter(|l| l.is_finite() && *l > 0.0);
        let one_cycle = length.map_or(UNAVAILABLE_ANIMATION_TICKS, |l| scaled_ticks(l, 1000));
        Some(Plan {
            name,
            looping: false,
            play_ticks: Some(one_cycle),
            occupy_ticks: one_cycle,
            length_missing: length.is_none(),
            fell_back: false,
            length_nonpositive: false,
        })
    } else if (1_400..1_500).contains(&id) || (1_600..1_700).contains(&id) {
        let name = match id {
            1_400..1_500 => format!("cut{:03}l", id - 1_400 + 1),
            // KotOR II's looping clips with a weapon.
            _ => format!("cut{:03}wl", id - 1_600 + 1),
        };
        Some(Plan {
            name,
            looping: true,
            play_ticks: Some(line_ticks.max(1)),
            occupy_ticks: line_ticks.max(1),
            length_missing: false,
            fell_back: false,
            length_nonpositive: false,
        })
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model(pairs: &[(&str, f32)]) -> ModelAnimations {
        ModelAnimations::from_lengths(pairs.iter().map(|(n, l)| ((*n).to_owned(), *l)))
    }

    fn synthetic(name: &str, supermodel: Option<&str>, animations: &[(&str, f32)]) -> Vec<u8> {
        use cotoroid_formats::mdl::synthetic::{SynAnimation, SyntheticModel};
        let mut m = SyntheticModel::new(name);
        m.supermodel = supermodel.map(str::to_owned);
        for (n, l) in animations {
            m.animations.push(SynAnimation {
                name: (*n).to_owned(),
                length: *l,
                transition: 0.0,
                root: name.to_owned(),
                events: Vec::new(),
                nodes: vec![(name.to_owned(), None, Vec::new())],
            });
        }
        m.build().0
    }

    #[test]
    fn tables_have_distinct_ids_and_nonempty_lowercase_names() {
        for table in [CREATURE, OBJECT] {
            let ids: BTreeSet<i32> = table.iter().map(|s| s.id).collect();
            assert_eq!(ids.len(), table.len());
            for s in table {
                assert!(!s.names.is_empty());
                for n in s.names {
                    assert_eq!(*n, n.to_ascii_lowercase());
                    assert!(!n.is_empty());
                }
            }
        }
        assert!(spec_for(EntityKind::Creature, 25).is_some());
        assert!(spec_for(EntityKind::Placeable, 25).is_none());
        assert!(spec_for(EntityKind::Door, 204).is_some());
        assert!(spec_for(EntityKind::Waypoint, 0).is_none());
        assert!(spec_for(EntityKind::Creature, 9999).is_none());
    }

    /// ADR-0031 amendment 40: KotOR II's gestures and chair poses, by script
    /// constant and by conversation id, and its looping cut clips.
    #[test]
    fn kotor_ii_gestures_and_poses_have_their_clips() {
        let m = model(&[
            ("animloop01", 4.0),
            ("animloop03", 5.0),
            ("nodyes", 1.5),
            ("cut005wl", 2.0),
            ("cut014", 8.0),
            ("cut014l", 3.0),
        ]);
        let said = |id| dialog_plan(id, Some(&m), 600).map(|p| (p.name, p.looping));
        assert_eq!(said(10_424), Some(("animloop01".into(), true)));
        assert_eq!(said(10_426), Some(("animloop03".into(), true)));
        assert_eq!(said(10_407), Some(("nodyes".into(), false)));
        assert_eq!(said(1_604), Some(("cut005wl".into(), true)));
        // The clip and its looping twin: the first plays once, whatever the
        // line's length.
        assert_eq!(said(1_413), Some(("cut014l".into(), true)));
        let once = dialog_plan(1_013, Some(&m), 600).unwrap();
        assert_eq!(
            (once.name.as_str(), once.looping, once.play_ticks),
            ("cut014", false, Some(480))
        );
        assert_eq!(said(10_414), None, "a row with no name");
        // The script constant and the conversation id are one pose.
        for (constant, row) in [(36, 424), (37, 425), (38, 426), (39, 427), (40, 428)] {
            let by_script = spec_for(EntityKind::Creature, constant).unwrap();
            let by_line = DIALOG_ANIMS.iter().find(|s| s.id == row).unwrap();
            assert_eq!(by_script.names, by_line.names);
            assert_eq!(by_script.kind, Loop);
        }
    }

    #[test]
    fn once_ignores_the_duration_and_divides_by_the_speed() {
        let m = model(&[("bow", 1.5)]);
        let s = spec_for(EntityKind::Creature, 105).unwrap();
        let p = plan(s, Some(&m), 1000, 0);
        assert_eq!(
            (p.occupy_ticks, p.play_ticks, p.looping),
            (90, Some(90), false)
        );
        assert_eq!(plan(s, Some(&m), 1000, 600).occupy_ticks, 90);
        assert_eq!(plan(s, Some(&m), 1000, -1).occupy_ticks, 90);
        assert_eq!(plan(s, Some(&m), 2000, 0).occupy_ticks, 45);
        assert_eq!(plan(s, Some(&m), 500, 0).occupy_ticks, 180);
        assert!(!p.length_missing);
    }

    #[test]
    fn loops_follow_the_duration_argument() {
        let m = model(&[("weld", 2.0)]);
        let s = spec_for(EntityKind::Creature, 25).unwrap();
        let indefinite = plan(s, Some(&m), 1000, -1);
        assert_eq!(
            (
                indefinite.looping,
                indefinite.play_ticks,
                indefinite.occupy_ticks
            ),
            (true, None, 0)
        );
        let timed = plan(s, Some(&m), 1000, 300);
        assert_eq!((timed.play_ticks, timed.occupy_ticks), (Some(300), 300));
        let cycle = plan(s, Some(&m), 1000, 0);
        assert_eq!((cycle.play_ticks, cycle.occupy_ticks), (Some(120), 120));
    }

    #[test]
    fn the_first_candidate_the_model_has_is_used() {
        let m = model(&[("cpause1", 4.0)]);
        let s = spec_for(EntityKind::Creature, 0).unwrap();
        let p = plan(s, Some(&m), 1000, 0);
        assert_eq!(p.name, "cpause1");
        assert_eq!(p.occupy_ticks, 240);
        let both = model(&[("cpause1", 4.0), ("pause1", 2.0)]);
        assert_eq!(plan(s, Some(&both), 1000, 0).name, "pause1");
    }

    #[test]
    fn an_unavailable_length_is_one_second_and_flagged() {
        let s = spec_for(EntityKind::Creature, 105).unwrap();
        for m in [None, Some(model(&[("other", 9.0)]))] {
            let p = plan(s, m.as_ref(), 1000, 0);
            assert_eq!(p.name, "bow");
            assert_eq!(p.occupy_ticks, UNAVAILABLE_ANIMATION_TICKS);
            assert!(p.length_missing);
        }
        // An indefinite loop and a timed loop need no length.
        let l = spec_for(EntityKind::Creature, 25).unwrap();
        assert!(!plan(l, None, 1000, -1).length_missing);
        assert!(!plan(l, None, 1000, 30).length_missing);
        assert!(plan(l, None, 1000, 0).length_missing);
    }

    #[test]
    fn lengths_round_half_to_even_in_ticks() {
        // Exact halves in f32: 0.125 s = 7.5 ticks -> 8; 0.375 s = 22.5 ticks
        // -> 22 (to the even neighbour).
        assert_eq!(scaled_ticks(0.125, 1000), 8);
        assert_eq!(scaled_ticks(0.375, 1000), 22);
        assert_eq!(scaled_ticks(0.0, 1000), 0);
    }

    #[test]
    fn supermodel_animations_fill_in_and_the_model_wins() {
        let child = synthetic("child", Some("parent"), &[("bow", 2.0)]);
        let parent = synthetic("parent", None, &[("bow", 9.0), ("salute", 1.0)]);
        let files: BTreeMap<&str, Vec<u8>> =
            [("child", child), ("parent", parent)].into_iter().collect();
        let mut read = |n: &str| files.get(n).cloned();
        let wanted: BTreeSet<String> = ["child".to_owned(), "gone".to_owned()].into();
        let (map, report) = load_models(&wanted, &mut read);
        let c = &map["child"];
        assert_eq!(c.length("bow"), Some(2.0));
        assert_eq!(c.length("salute"), Some(1.0));
        assert_eq!(map["gone"].len(), 0);
        assert_eq!(
            (report.models, report.with_animations, report.missing),
            (2, 1, 1)
        );
    }

    #[test]
    fn the_resolver_is_the_first_name_the_model_has_then_the_terminal_default() {
        let m = model(&[("cpause1", 4.0), ("default", 0.5)]);
        let r = m.resolve(&["pause1", "cpause1"]).unwrap();
        assert_eq!(
            (r.name.as_str(), r.length, r.fell_back),
            ("cpause1", 4.0, false)
        );
        let r = m.resolve(&["bow"]).unwrap();
        assert_eq!(
            (r.name.as_str(), r.length, r.fell_back),
            ("default", 0.5, true)
        );
        assert_eq!(model(&[("other", 1.0)]).resolve(&["bow"]), None);
        // A name the model has wins over the default, in list order.
        assert_eq!(m.resolve(&["bow", "default"]).unwrap().name, "default");
    }

    #[test]
    fn a_frontend_candidate_list_is_the_resolvers_list_with_default_last() {
        assert_eq!(
            candidate_list(&["pause1", "cpause1"]),
            vec!["pause1", "cpause1", "default"]
        );
        // A default in the middle moves to the end; a repeat is dropped.
        assert_eq!(
            candidate_list(&["close", "default", "off", "close"]),
            vec!["close", "off", "default"]
        );
        assert_eq!(candidate_list(&[]), vec!["default"]);
        // The list and the resolver agree for every name in the tables.
        let m = model(&[("default", 1.0), ("walk", 1.0)]);
        for name in all_names() {
            let list = candidate_list(&[name]);
            let first = list.iter().find(|c| m.contains(c)).cloned();
            assert_eq!(first, m.resolve(&[name]).map(|r| r.name), "{name}");
        }
    }

    #[test]
    fn speed_is_a_magnitude_and_zero_gives_the_clip_length() {
        let m = model(&[("bow", 1.5), ("weld", 2.0)]);
        let once = spec_for(EntityKind::Creature, 105).unwrap();
        assert_eq!(plan(once, Some(&m), 0, 0).occupy_ticks, 90);
        assert_eq!(plan(once, Some(&m), 3000, 0).occupy_ticks, 30);
        // A timed loop is independent of the speed.
        let l = spec_for(EntityKind::Creature, 25).unwrap();
        for speed in [0, 500, 1000, 4000] {
            assert_eq!(plan(l, Some(&m), speed, 120).occupy_ticks, 120);
        }
    }

    #[test]
    fn a_length_that_is_not_positive_is_unavailable_at_every_speed() {
        for bad in [0.0_f32, -1.0, f32::NAN, f32::INFINITY] {
            let m = model(&[("bow", bad)]);
            let s = spec_for(EntityKind::Creature, 105).unwrap();
            let p = plan(s, Some(&m), 1000, 0);
            assert_eq!(p.occupy_ticks, UNAVAILABLE_ANIMATION_TICKS, "{bad}");
            assert!(p.length_missing && p.length_nonpositive, "{bad}");
            // The default is divided by the speed like a clip length.
            assert_eq!(plan(s, Some(&m), 2000, 0).occupy_ticks, 30, "{bad}");
        }
    }

    #[test]
    fn the_numbers_of_a_save_lead_back_to_what_the_script_asked_for() {
        let creature = |n, rows| from_saved(EntityKind::Creature, n, rows);
        assert_eq!(creature(10_160, None), Some(29));
        assert_eq!(creature(10_160, Some(10_000)), Some(29));
        assert_eq!(creature(74, None), None);
        // KotOR II: a script's 10074 is row 74, and the save keeps the row.
        assert_eq!(creature(74, Some(10_000)), Some(10_074));
        assert_eq!(creature(-1, Some(10_000)), None);
        assert_eq!(from_saved(EntityKind::Placeable, 10_107, None), Some(205));
        assert_eq!(from_saved(EntityKind::Placeable, 74, Some(10_000)), None);
        for (kind, table) in [
            (EntityKind::Creature, SAVED_CREATURE),
            (EntityKind::Placeable, SAVED_OBJECT),
        ] {
            for (number, constant) in table {
                assert!(
                    spec_for(kind, *constant).is_some() || worship_spec(kind, *constant).is_some(),
                    "{number} -> {constant}"
                );
            }
        }
    }

    #[test]
    fn a_direct_request_never_holds_a_queue() {
        let m = model(&[("weld", 2.0), ("getfromgnd", 1.0)]);
        let looped = plan_direct(
            &spec_for(EntityKind::Creature, 25).unwrap().into(),
            Some(&m),
        );
        assert_eq!(
            (looped.looping, looped.play_ticks, looped.occupy_ticks),
            (true, None, 0)
        );
        let once = plan_direct(
            &spec_for(EntityKind::Creature, 10).unwrap().into(),
            Some(&m),
        );
        assert_eq!(
            (once.looping, once.play_ticks, once.occupy_ticks),
            (false, Some(60), 0)
        );
        assert!(is_direct_candidate(EntityKind::Creature, 0, 32));
        assert!(is_direct_candidate(EntityKind::Player, 32, 32));
        assert!(!is_direct_candidate(EntityKind::Creature, 33, 32));
        assert!(!is_direct_candidate(EntityKind::Creature, -1, 32));
        assert!(!is_direct_candidate(EntityKind::Door, 5, 32));
    }

    #[test]
    fn two_constants_naming_the_same_clip_are_the_same_clip() {
        // 113 and 119 are both `usecomp`; 105 is not.
        let names = |id| spec_for(EntityKind::Creature, id).map(|s| s.names);
        assert_eq!(names(113), names(119));
        assert_ne!(names(105), names(104));
    }

    /// ADR-0031 amendment 43: KotOR II's numbers above 10000 are rows of
    /// `animations.2da`, for creatures only, and none in KotOR I.
    #[test]
    fn script_numbers_above_ten_thousand_are_rows() {
        use EntityKind::{Creature, Door, Player};
        assert_eq!(script_row(Creature, 10_074, Some(10_000)), Some(74));
        assert_eq!(script_row(Player, 10_001, Some(10_000)), Some(1));
        assert_eq!(script_row(Creature, 10_000, Some(10_000)), None);
        assert_eq!(script_row(Door, 10_074, Some(10_000)), None);
        assert_eq!(script_row(Creature, 10_074, None), None);
        // The clips of the constants that had none.
        for (id, kind, clip) in [
            (33, Once, "disablemine"),
            (121, Loop, "castoutlp1"),
            (122, Loop, "open"),
            (124, Once, "forcerage"),
        ] {
            let s = spec_for(Creature, id).expect("known");
            assert_eq!((s.kind, s.names), (kind, &[clip][..]));
        }
    }

    #[test]
    fn victory_two_and_three_are_the_clip_of_victory_one_and_worship_is_kotor_twos() {
        // KotOR.js maps 108, 109 and 110 to one state.
        // ANIMATION_LOOPING_WORSHIP (4) is not in the shared table: KotOR II
        // alone plays a clip for it.
        for id in [109, 110] {
            let s = spec_for(EntityKind::Creature, id).expect("known");
            assert_eq!(s.names, ["victory", "cvictory"]);
            assert_eq!(s.kind, Once);
        }
        assert!(spec_for(EntityKind::Creature, 4).is_none());
        let s = worship_spec(EntityKind::Creature, 4).expect("known");
        assert_eq!((s.kind, s.names), (Loop, &["meditate"][..]));
        assert!(worship_spec(EntityKind::Placeable, 4).is_none());
        assert!(worship_spec(EntityKind::Creature, 3).is_none());
    }
    #[test]
    fn garbage_and_cycles_do_not_panic() {
        let mut read = |_: &str| Some(vec![1u8, 2, 3]);
        let wanted: BTreeSet<String> = ["x".to_owned()].into();
        let (map, report) = load_models(&wanted, &mut read);
        assert!(map["x"].is_empty());
        assert_eq!(report.unreadable, 1);
    }

    #[test]
    fn supermodel_depth_follows_up_to_8_supermodels() {
        // Child is depth 0. Supermodels m1..m8 are depth 1..8 (8 supermodels above child).
        // m9 would be depth 9, which exceeds MAX_SUPERMODEL_DEPTH = 8 and should be ignored.
        let mut files: BTreeMap<String, Vec<u8>> = BTreeMap::new();
        files.insert(
            "child".to_owned(),
            synthetic("child", Some("m1"), &[("anim_child", 1.0)]),
        );
        for i in 1..=8 {
            let next = if i < 9 {
                format!("m{}", i + 1)
            } else {
                String::new()
            };
            let anim_name = format!("anim_m{i}");
            files.insert(
                format!("m{i}"),
                synthetic(&format!("m{i}"), Some(&next), &[(&anim_name, 1.0)]),
            );
        }
        files.insert("m9".to_owned(), synthetic("m9", None, &[("anim_m9", 1.0)]));

        let mut read = |n: &str| files.get(n).cloned();
        let wanted: BTreeSet<String> = ["child".to_owned()].into();
        let (map, _) = load_models(&wanted, &mut read);
        let c = &map["child"];
        assert_eq!(c.length("anim_child"), Some(1.0));
        assert_eq!(c.length("anim_m8"), Some(1.0));
        assert_eq!(
            c.length("anim_m9"),
            None,
            "9th supermodel above child must not be followed"
        );
    }
}
