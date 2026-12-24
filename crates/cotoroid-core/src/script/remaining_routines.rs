// SPDX-License-Identifier: GPL-3.0-or-later

//! The routines K1CP called that had no handler at first
//! (`ncs frequency --profile k1-patched`; `specs/engine-actions.md`
//! section 10). Bound by name and signature
//! with the core's other world routines (registered from `routines.rs`).
//! Every answer is a count by name in `ObjectsStats::remaining` (tooling,
//! not saved).
//!
//! | Routine | What it does now |
//! |---|---|
//! | `YavinHackCloseDoor` | closes an open door at once with its event and `OnClosed` hook |
//! | `SetMaxHitPoints` | sets the maximum and the current hit points so the derived maximum is the number |
//! | `GetCreatureMovmentType` | `MOVEMENT_SPEED_*` of a creature from its state (provisional) |
//! | `HoursToSeconds` | `3600` seconds an hour (the core's clock has no minutes-per-hour scale) |
//! | `MusicBackgroundGetBattleTrack` | the battle track a script set, else the area's own, else -1 |
//! | `GetLastPlayerDied` | the dead player character, else the highest dead party member |
//! | `GetFoundEnemyCreature` | the nearest living hostile creature the target perceives |
//! | `PauseGame`, `SetButtonMashCheck`, `GetButtonMashCheck` | flags kept (saved while set); nothing reads them |
//! | `GetMetaMagicFeat` | 0 for a valid caster (no metamagic in KotOR), -1 otherwise |
//! | `PlayVisualAreaEffect`, `DuplicateHeadAppearance` | presentation or host concerns with no core state: counted defaults |
//! | `DoSinglePlayerAutoSave` | counted, and emits `CoreEvent::AutoSaveRequested` (ADR-0058); the host decides when and where to save |
//! | `GetCheatCode` | FALSE (no cheat is ever enabled), counted |
//! | `StartCreditSequence`, `IsCreditSequenceInProgress` | **excluded** (the credits are presentation): counted, no sequence runs, never in progress; `StartCreditSequence` also notes the tick, so that `EndGame` after it is the campaign's end (ADR-0050) |
//!
//! Nothing here names a module, tag or resref of the game.

use cotoroid_ncs::NssType;
use cotoroid_ncs::vm::{ActionCall, ActionHandler, HostError, HostValue, ObjectId};
use cotoroid_protocol::{CoreEvent, EntityId, EntityKind, ScriptObject};

use super::objects;
use crate::faction::{Hostility, hostility};
use crate::world::World;

type R = Result<HostValue, HostError>;

use NssType::{Int as I, Location as L, Object as O, Void};

/// `(name, return type, parameter types, handler)` of the routines of this
/// file (K1 `nwscript.nss` signatures).
pub(super) const TABLE: &[(&str, NssType, &[NssType], ActionHandler<World>)] = &[
    ("YavinHackCloseDoor", Void, &[O], yavin_hack_close_door),
    ("YavinHackDoorClose", Void, &[O], yavin_hack_close_door),
    ("StartCreditSequence", Void, &[I], start_credit_sequence),
    (
        "IsCreditSequenceInProgress",
        I,
        &[],
        is_credit_sequence_in_progress,
    ),
    (
        "PlayVisualAreaEffect",
        Void,
        &[I, L],
        play_visual_area_effect,
    ),
    ("PauseGame", Void, &[I], pause_game),
    ("SetMaxHitPoints", Void, &[O, I], set_max_hit_points),
    ("SetButtonMashCheck", Void, &[I], set_button_mash_check),
    ("GetButtonMashCheck", I, &[], get_button_mash_check),
    (
        "MusicBackgroundGetBattleTrack",
        I,
        &[O],
        music_background_get_battle_track,
    ),
    ("HoursToSeconds", NssType::Float, &[I], hours_to_seconds),
    ("GetMetaMagicFeat", I, &[], get_meta_magic_feat),
    ("GetLastPlayerDied", O, &[], get_last_player_died),
    ("GetFoundEnemyCreature", O, &[O], get_found_enemy_creature),
    ("GetCreatureMovmentType", I, &[O], get_creature_movment_type),
    ("GetCheatCode", I, &[I], get_cheat_code),
    (
        "DuplicateHeadAppearance",
        Void,
        &[O, O],
        duplicate_head_appearance,
    ),
    (
        "DoSinglePlayerAutoSave",
        Void,
        &[],
        do_single_player_auto_save,
    ),
];

/// Seconds in a game hour (provisional): the core's clock
/// (`GetTimeHour`) runs at real time.
pub(super) const SECONDS_PER_HOUR: f32 = 3_600.0;

fn bump(w: &mut World, key: &str) {
    *w.objects.stats.remaining.entry(key.to_owned()).or_insert(0) += 1;
}

fn arg_int(c: &ActionCall<'_>, i: usize) -> i32 {
    match c.args.get(i) {
        Some(HostValue::Int(v)) => *v,
        _ => 0,
    }
}

fn arg_object(c: &ActionCall<'_>, i: usize) -> ObjectId {
    match c.args.get(i) {
        Some(HostValue::Object(o)) => *o,
        _ => ObjectId::INVALID,
    }
}

fn live_entity(w: &World, id: ObjectId) -> Option<EntityId> {
    match objects::decode(id) {
        Some(ScriptObject::Entity(e)) if w.contains(e) => Some(e),
        _ => None,
    }
}

fn caller_entity(w: &World, c: &ActionCall<'_>) -> Option<EntityId> {
    live_entity(w, c.context.caller)
}

fn object_of(w: &World, e: Option<EntityId>) -> HostValue {
    let live = e.filter(|e| w.contains(*e));
    HostValue::Object(live.map_or(ObjectId::INVALID, |e| {
        objects::encode(ScriptObject::Entity(e))
    }))
}

fn is_creature(w: &World, e: EntityId) -> bool {
    w.entities
        .get(&e)
        .is_some_and(|x| matches!(x.kind, EntityKind::Creature | EntityKind::Player))
        && w.sheet(e).is_some()
}

/// `YavinHackCloseDoor(oidDoor)`: the declaration calls it a hack
/// that lets the doors of one module be closed properly. The door closes at
/// once, whoever stands near it, with the open-state event and the door's
/// `OnClosed` hook as an `ActionCloseDoor` made. A door that is already
/// closed, or an object that is not a door, changes nothing (counted).
///
/// KotOR II declares it as `YavinHackDoorClose(oCreature)`. PROVISIONAL that
/// it does the same there: its scripts pass a door that leads to another
/// module, as the party comes into the area or is moved away from the door,
/// and close other doors beside it with `ActionCloseDoor`.
fn yavin_hack_close_door(w: &mut World, c: ActionCall<'_>) -> R {
    let Some(door) = live_entity(w, arg_object(&c, 0)) else {
        bump(w, "YavinHackCloseDoor:invalid");
        return Ok(HostValue::Void);
    };
    let by = caller_entity(w, &c).unwrap_or(door);
    if w.close_door_now(door, by) {
        bump(w, "YavinHackCloseDoor:closed");
    } else {
        bump(w, "YavinHackCloseDoor:not_open_door");
    }
    Ok(HostValue::Void)
}

/// `StartCreditSequence(bTransparentBackground)`: **excluded** (the
/// credits are presentation like `PlayMovie`): counted, no sequence runs in
/// the core, but the world notes the tick (ADR-0050), so that the `EndGame`
/// that follows is told from a loss.
fn start_credit_sequence(w: &mut World, _c: ActionCall<'_>) -> R {
    bump(w, "StartCreditSequence:excluded");
    w.start_credit_sequence();
    Ok(HostValue::Void)
}

/// `IsCreditSequenceInProgress()`: FALSE always (excluded with
/// `StartCreditSequence`), counted.
fn is_credit_sequence_in_progress(w: &mut World, _c: ActionCall<'_>) -> R {
    bump(w, "IsCreditSequenceInProgress:excluded");
    Ok(HostValue::Int(0))
}

/// `PlayVisualAreaEffect(nEffectID, lTarget)`: the effect row is
/// not a `visualeffects.2da` row the core can name (the declaration gives no
/// table), so nothing is drawn: counted as `visual_area_effect` in the
/// presentation counters and here.
fn play_visual_area_effect(w: &mut World, _c: ActionCall<'_>) -> R {
    bump(w, "PlayVisualAreaEffect:counted");
    w.presentation.stats.bump("visual_area_effect");
    Ok(HostValue::Void)
}

/// `PauseGame(bPause)`: the flag is kept; the simulation has no
/// pause (a frontend pauses its own clock).
fn pause_game(w: &mut World, c: ActionCall<'_>) -> R {
    let on = arg_int(&c, 0) != 0;
    w.objects.paused = on;
    bump(w, if on { "PauseGame:on" } else { "PauseGame:off" });
    Ok(HostValue::Void)
}

/// `SetMaxHitPoints(oObject, nMaxHP)`: "the objects maximum AND
/// current hitpoints will be `nMaxHP`". The sheet's maximum is set so the
/// **derived** maximum (with the Constitution and feat adjustments) is the
/// number, never below 1; the current points become the derived maximum. A
/// number below 1, or an object without a sheet, changes nothing (counted).
fn set_max_hit_points(w: &mut World, c: ActionCall<'_>) -> R {
    let wanted = arg_int(&c, 1);
    let Some(id) = live_entity(w, arg_object(&c, 0)).filter(|e| w.sheet(*e).is_some()) else {
        bump(w, "SetMaxHitPoints:no_sheet");
        return Ok(HostValue::Void);
    };
    if wanted < 1 {
        bump(w, "SetMaxHitPoints:bad_value");
        return Ok(HostValue::Void);
    }
    let before = w.derived(id).map_or(0, |d| d.max_hit_points);
    let base = w.sheet(id).map_or(0, |s| s.max_hit_points);
    // The adjustments the derived view adds to the sheet's maximum.
    let adjustment = if base > 0 { before - base } else { 0 };
    if let Some(s) = w.sheet_mut(id) {
        s.max_hit_points = wanted.saturating_sub(adjustment).max(1);
        s.hit_points = wanted;
    }
    bump(w, "SetMaxHitPoints:set");
    Ok(HostValue::Void)
}

/// `SetButtonMashCheck(nCheck)`: kept for `GetButtonMashCheck`; the
/// combat tutorial's button-mash prompt is the frontend's.
fn set_button_mash_check(w: &mut World, c: ActionCall<'_>) -> R {
    w.objects.button_mash = arg_int(&c, 0);
    bump(w, "SetButtonMashCheck");
    Ok(HostValue::Void)
}

fn get_button_mash_check(w: &mut World, _c: ActionCall<'_>) -> R {
    Ok(HostValue::Int(w.objects.button_mash))
}

/// `MusicBackgroundGetBattleTrack(oArea)`: the track a script chose
/// (`MusicBattleChange`), else the area's own `MusicBattle`, else -1.
fn music_background_get_battle_track(w: &mut World, c: ActionCall<'_>) -> R {
    let is_area = matches!(objects::decode(arg_object(&c, 0)), Some(ScriptObject::Area));
    if !is_area {
        bump(w, "MusicBackgroundGetBattleTrack:not_area");
        return Ok(HostValue::Int(-1));
    }
    let track = w
        .presentation
        .music
        .battle_track
        .or_else(|| w.module_view().and_then(|v| v.audio.music_battle));
    bump(
        w,
        if track.is_some() {
            "MusicBackgroundGetBattleTrack:track"
        } else {
            "MusicBackgroundGetBattleTrack:no_track"
        },
    );
    Ok(HostValue::Int(track.unwrap_or(-1)))
}

/// `HoursToSeconds(nHours)`: see [`SECONDS_PER_HOUR`].
fn hours_to_seconds(w: &mut World, c: ActionCall<'_>) -> R {
    bump(w, "HoursToSeconds");
    #[allow(clippy::cast_precision_loss)]
    Ok(HostValue::Float(arg_int(&c, 0) as f32 * SECONDS_PER_HOUR))
}

/// `GetMetaMagicFeat`: KotOR has no metamagic. 0 (none) for a
/// valid caster, -1 when the caller is not an object (the declaration).
fn get_meta_magic_feat(w: &mut World, c: ActionCall<'_>) -> R {
    bump(w, "GetMetaMagicFeat");
    Ok(HostValue::Int(if caller_entity(w, &c).is_some() {
        0
    } else {
        -1
    }))
}

/// `GetLastPlayerDied`: for a module's player-death script.
/// The core keeps no list of deaths, so the answer is read from the state: the
/// player character when it is dead, else the dead party member with the
/// highest handle (the latest to join), else `OBJECT_INVALID`. Provisional.
fn get_last_player_died(w: &mut World, _c: ActionCall<'_>) -> R {
    // The record kept when the player died (69a, `ScriptHook::PlayerDeath`)
    // comes first; state is the fallback.
    let mut found = w
        .last_player_died()
        .or_else(|| w.player().filter(|p| w.is_dead(*p)));
    if found.is_none() {
        found = w
            .control
            .party()
            .iter()
            .copied()
            .filter(|e| w.is_dead(*e))
            .max();
    }
    bump(
        w,
        if found.is_some() {
            "GetLastPlayerDied:found"
        } else {
            "GetLastPlayerDied:none"
        },
    );
    Ok(object_of(w, found))
}

/// `GetFoundEnemyCreature(oTarget)`: "the found enemy creature on a
/// pathfind". The core's paths do not stop for an enemy, so the answer is
/// the nearest living creature hostile to the target that the target sees
/// or hears (by distance, then handle); `OBJECT_INVALID` for none.
fn get_found_enemy_creature(w: &mut World, c: ActionCall<'_>) -> R {
    let me = live_entity(w, arg_object(&c, 0)).or_else(|| caller_entity(w, &c));
    let found = me.and_then(|me| {
        let here = w.entities.get(&me)?.position;
        w.entities
            .iter()
            .filter(|(id, _)| **id != me && is_creature(w, **id) && !w.is_dead(**id))
            .filter(|(id, _)| {
                hostility(w, me, **id) == Hostility::Hostile
                    && (w.object_seen(me, **id) || w.object_heard(me, **id))
            })
            .map(|(id, e)| {
                let d = |p: i64, q: i64| i128::from(p) - i128::from(q);
                let (dx, dy, dz) = (
                    d(here.x_mm, e.position.x_mm),
                    d(here.y_mm, e.position.y_mm),
                    d(here.z_mm, e.position.z_mm),
                );
                (dx * dx + dy * dy + dz * dz, *id)
            })
            .min()
            .map(|(_, id)| id)
    });
    bump(
        w,
        if found.is_some() {
            "GetFoundEnemyCreature:found"
        } else {
            "GetFoundEnemyCreature:none"
        },
    );
    Ok(object_of(w, found))
}

/// `GetCreatureMovmentType(oidCreature)` (provisional): the
/// `MOVEMENT_SPEED_*` of the creature. Not a creature, or one held in place
/// by a state or an entangle, is `MOVEMENT_SPEED_IMMOBILE` (the declaration
/// for the first); a party member is `MOVEMENT_SPEED_PC`; any other creature
/// is `MOVEMENT_SPEED_NORMAL`. The creature's own `moverate` row is not kept
/// by the core.
fn get_creature_movment_type(w: &mut World, c: ActionCall<'_>) -> R {
    let immobile = w.script_constant("MOVEMENT_SPEED_IMMOBILE", 1);
    let pc = w.script_constant("MOVEMENT_SPEED_PC", 0);
    let normal = w.script_constant("MOVEMENT_SPEED_NORMAL", 4);
    let value = match live_entity(w, arg_object(&c, 0)).filter(|e| is_creature(w, *e)) {
        None => immobile,
        Some(e) if w.effects.holds(e) || w.effects.entangled(e) => immobile,
        Some(e) if w.control.party().contains(&e) => pc,
        Some(_) => normal,
    };
    bump(w, "GetCreatureMovmentType");
    Ok(HostValue::Int(value))
}

/// `GetCheatCode(nCode)`: FALSE; the core has no cheat console.
fn get_cheat_code(w: &mut World, _c: ActionCall<'_>) -> R {
    bump(w, "GetCheatCode");
    Ok(HostValue::Int(0))
}

/// `DuplicateHeadAppearance(oidCreatureToChange, oidCreatureToMatch)`
/// The head model is static in the module view and has no event
/// (a head swap would be a protocol change), so nothing changes: counted as
/// a presentation default when both are creatures, else as invalid.
fn duplicate_head_appearance(w: &mut World, c: ActionCall<'_>) -> R {
    let both = [0, 1]
        .iter()
        .all(|i| live_entity(w, arg_object(&c, *i)).is_some_and(|e| is_creature(w, e)));
    bump(
        w,
        if both {
            "DuplicateHeadAppearance:counted"
        } else {
            "DuplicateHeadAppearance:invalid"
        },
    );
    Ok(HostValue::Void)
}

/// `DoSinglePlayerAutoSave` (ADR-0058): counted, and
/// [`CoreEvent::AutoSaveRequested`] is emitted; saving is the host's
/// (Cotoroid saves are named and made by the frontend or the tools).
fn do_single_player_auto_save(w: &mut World, _c: ActionCall<'_>) -> R {
    bump(w, "DoSinglePlayerAutoSave");
    let tick = w.tick;
    w.out.push(CoreEvent::AutoSaveRequested { tick });
    Ok(HostValue::Void)
}

#[cfg(test)]
mod tests {
    use crate::spawn::ObjectsState;

    #[test]
    fn the_flags_are_left_out_of_a_save_while_clear_and_come_back_when_set() {
        let clear = serde_json::to_value(ObjectsState::default()).expect("encodes");
        assert!(clear.get("paused").is_none(), "{clear}");
        assert!(clear.get("button_mash").is_none(), "{clear}");
        // A save from before the fields existed reads as clear.
        let old: ObjectsState = serde_json::from_value(clear).expect("reads");
        assert!(!old.paused && old.button_mash == 0);

        let set = ObjectsState {
            paused: true,
            button_mash: 2,
            ..ObjectsState::default()
        };
        let json = serde_json::to_value(&set).expect("encodes");
        assert_eq!(json["paused"], true);
        assert_eq!(json["button_mash"], 2);
        let back: ObjectsState = serde_json::from_value(json).expect("reads");
        assert!(back.paused);
        assert_eq!(back.button_mash, 2);
    }

    #[test]
    fn an_hour_is_3600_seconds() {
        assert!((super::SECONDS_PER_HOUR - 3_600.0).abs() < f32::EPSILON);
    }
}
