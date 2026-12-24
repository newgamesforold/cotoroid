// SPDX-License-Identifier: GPL-3.0-or-later

//! Four routines the Endar Spire runs still answered
//! with the typed default (`specs/engine-actions.md` section 9),
//! and the getter/setter pair that makes one of them observable. Bound by
//! name and signature with the core's other world routines (registered from
//! `routines.rs`).
//!
//! * `GetStringByStrRef` reads the attached talk table. No table, a string
//!   reference outside it, or an entry without text answers the empty
//!   string, counted. The text is the table's raw text: `<CUSTOMn>` and the
//! * `AwardStealthXP` gives the target creature the area's current stealth
//!   experience through the ADR-0026 award, as `GivePlotXP` does for a plot,
//!   when the area's stealth XP is enabled (`SetStealthXPEnabled`), and
//!   empties the pool (67c). `SetCurrentStealthXP` / `GetCurrentStealthXP`
//!   write and read the pool; `SetMaxStealthXP` lowers it to the maximum
//!   (`script/stealth_routines.rs`).
//!   nothing else changes it).
//! * `GetLoadFromSaveGame` is TRUE only during the module-load tick of a
//!   world that was started from a save (an original save, or a Cotoroid
//!   save restored before its first tick).
//! * `PlayRoomAnimation` is presentation, counted and observable through
//!   a `RoomAnimation` presentation change; the last loop per room is saved
//!   presentation state and in the snapshot view (ADR-0029 amendment 4).
//!   `PresentationStats::room_animations` still counts every call.
//!
//! Nothing here names a module, tag or resref of the game.

use cotoroid_ncs::NssType;
use cotoroid_ncs::vm::{ActionCall, ActionHandler, HostError, HostValue, ScriptString};
use cotoroid_protocol::ScriptObject;

use super::objects;
use crate::world::World;

type R = Result<HostValue, HostError>;

use NssType::{Int as I, Object as O, String as S, Void};

/// `(name, return type, parameter types, handler)` of the routines of this
/// file (K1 `nwscript.nss` signatures).
pub(super) const TABLE: &[(&str, NssType, &[NssType], ActionHandler<World>)] = &[
    ("GetStringByStrRef", S, &[I], get_string_by_str_ref),
    ("AwardStealthXP", Void, &[O], award_stealth_xp),
    ("GetCurrentStealthXP", I, &[], get_current_stealth_xp),
    ("SetCurrentStealthXP", Void, &[I], set_current_stealth_xp),
    ("GetLoadFromSaveGame", I, &[], get_load_from_save_game),
    ("PlayRoomAnimation", Void, &[S, I], play_room_animation),
];

fn arg_int(c: &ActionCall<'_>, i: usize) -> i32 {
    match c.args.get(i) {
        Some(HostValue::Int(v)) => *v,
        _ => 0,
    }
}

fn arg_text(c: &ActionCall<'_>, i: usize) -> String {
    match c.args.get(i) {
        Some(HostValue::String(s)) => String::from_utf8_lossy(s.as_bytes()).trim().to_owned(),
        _ => String::new(),
    }
}

/// `GetStringByStrRef(nStrRef)`: the talk table's text of the entry, else
/// the empty string (counted).
fn get_string_by_str_ref(w: &mut World, c: ActionCall<'_>) -> R {
    w.objects.stats.strref_calls += 1;
    let text = u32::try_from(arg_int(&c, 0))
        .ok()
        .and_then(|strref| w.talk_table().and_then(|t| t.text(strref)));
    match text {
        Some(text) => Ok(HostValue::String(ScriptString::new(text.as_bytes()))),
        None => {
            w.objects.stats.strref_missing += 1;
            Ok(HostValue::String(ScriptString::default()))
        }
    }
}

/// `AwardStealthXP(oTarget)`: the area's current stealth experience to a
/// creature through the experience award of `GiveXPToCreature`, when the
/// area's stealth XP is enabled (`SetStealthXPEnabled`; 67c). A target that
/// is not a creature, a disabled area or an amount of 0 gives nothing
/// (counted; no `ExperienceChanged` event for 0). The award empties the
/// pool and clears the enabled flag,
/// so a second award pays nothing until a script enables it again.
fn award_stealth_xp(w: &mut World, c: ActionCall<'_>) -> R {
    w.objects.stats.stealth_calls += 1;
    let target = match c.args.first() {
        Some(HostValue::Object(o)) => objects::decode(*o),
        _ => None,
    };
    let amount = if w.stealth.xp_enabled {
        w.objects.stealth_xp
    } else {
        0
    };
    match target {
        Some(ScriptObject::Entity(e)) if w.contains(e) && w.sheet(e).is_some() => {
            if amount > 0 && w.earn_experience(e, amount) {
                w.objects.stats.stealth_xp_given += i64::from(amount);
                w.objects.stealth_xp = 0;
                w.stealth.xp_enabled = false;
            } else {
                w.objects.stats.stealth_zero += 1;
            }
        }
        _ => w.objects.stats.stealth_not_creature += 1,
    }
    Ok(HostValue::Void)
}

/// `GetCurrentStealthXP()`: the area's stealth experience available.
fn get_current_stealth_xp(w: &mut World, _c: ActionCall<'_>) -> R {
    Ok(HostValue::Int(w.objects.stealth_xp))
}

/// `SetCurrentStealthXP(nCurrent)`: a negative value is kept as 0, a value above the maximum as the maximum.
fn set_current_stealth_xp(w: &mut World, c: ActionCall<'_>) -> R {
    w.objects.stealth_xp = arg_int(&c, 0).clamp(0, w.stealth.max_xp.max(0));
    Ok(HostValue::Void)
}

/// `GetLoadFromSaveGame()`: see the module docs.
fn get_load_from_save_game(w: &mut World, _c: ActionCall<'_>) -> R {
    w.objects.stats.load_from_save_reads += 1;
    let loading = w.objects.load_from_save;
    if loading {
        w.objects.stats.load_from_save_true += 1;
    }
    Ok(HostValue::Int(i32::from(loading)))
}

/// `PlayRoomAnimation(sRoom, nAnimation)`: counted; the last loop per room
/// (1 to 20) is presentation state and a `RoomAnimation` change.
fn play_room_animation(w: &mut World, c: ActionCall<'_>) -> R {
    let room = arg_text(&c, 0);
    let animation = arg_int(&c, 1);
    w.room_animation(&room, animation);
    Ok(HostValue::Void)
}
