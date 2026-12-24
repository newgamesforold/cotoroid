// SPDX-License-Identifier: GPL-3.0-or-later

//! KotOR II routines of the batch (ADR-0012 amendment 32)
//! that were bound to nothing; the mines, the duel conditions, the attributes
//! and the transit switch are in `k2_world_routines.rs`.
//!
//! * `IsMeditating`: the core has no stances, so nobody meditates.
//! * `DisableMap`: a stored flag; the map screen follows it, as the
//!   routine's comment in `nwscript.nss` says.
//! * `SetInputClass`: accepted and counted. Which input is taken
//!   follows from the play context here.
//! * `ChangeObjectAppearance`: [`World::change_appearance`].
//! * `PlayOverlayAnimation`: counted, no overlay is drawn.
//! * `RebuildPartyTable`: [`World::party_rebuild_table`].
//! * `DisplayMessageBox`, `DisplayDatapad`: a popup (ADR-0029 amendment 28);
//!   the text and its look are the frontend's.
//! * `EnableRendering`: [`World::set_object_rendered`].
//! * `UnlockAllSongs`: counted, there is no list of songs to unlock.
//!
//! All are optional against a registry
//! ([`ONE_GAME_ROUTINES`](super::routines::ONE_GAME_ROUTINES)). Nothing here
//! names a module, tag, resref or script of the game.

use cotoroid_ncs::NssType;
use cotoroid_ncs::vm::{ActionCall, ActionHandler, HostError, HostValue, ObjectId};
use cotoroid_protocol::{EntityId, ScriptObject};

use super::objects;
use crate::world::World;

type R = Result<HostValue, HostError>;

use NssType::{Int as I, Object as O, String as S, Void};

/// `(name, return type, parameter types, handler)` of every routine of this
/// file (KotOR II `nwscript.nss` prototypes).
pub(super) const TABLE: &[(&str, NssType, &[NssType], ActionHandler<World>)] = &[
    ("IsMeditating", I, &[O], is_meditating),
    ("DisableMap", Void, &[I], disable_map),
    ("SetInputClass", Void, &[I], set_input_class),
    (
        "ChangeObjectAppearance",
        Void,
        &[O, I],
        change_object_appearance,
    ),
    (
        "PlayOverlayAnimation",
        Void,
        &[O, I],
        play_overlay_animation,
    ),
    ("RebuildPartyTable", Void, &[], rebuild_party_table),
    ("UnlockAllSongs", Void, &[], unlock_all_songs),
    ("DisplayMessageBox", Void, &[I, S], display_message_box),
    ("DisplayDatapad", Void, &[O], display_datapad),
    ("EnableRendering", Void, &[O, I], enable_rendering),
];

/// The input classes `SetInputClass` takes.
const INPUT_CLASSES: std::ops::RangeInclusive<i32> = 0..=5;

fn int(c: &ActionCall<'_>, i: usize) -> i32 {
    match c.args.get(i) {
        Some(HostValue::Int(v)) => *v,
        _ => 0,
    }
}

/// The live entity an argument names.
fn entity(w: &World, c: &ActionCall<'_>, i: usize) -> Option<EntityId> {
    let raw = match c.args.get(i) {
        Some(HostValue::Object(o)) => *o,
        _ => ObjectId::INVALID,
    };
    match objects::decode(raw) {
        Some(ScriptObject::Entity(e)) if w.contains(e) => Some(e),
        _ => None,
    }
}

/// Counts a call the core answered with a default.
fn defaulted(w: &mut World, routine: &str) {
    *w.party
        .stats
        .routine_defaults
        .entry(routine.to_owned())
        .or_insert(0) += 1;
}

/// `IsMeditating(oCreature)`: the meditation stance is not modelled.
fn is_meditating(w: &mut World, _c: ActionCall<'_>) -> R {
    defaulted(w, "IsMeditating");
    Ok(HostValue::Int(0))
}

/// `DisableMap(nFlag)`: stays until a script turns the map on again.
fn disable_map(w: &mut World, c: ActionCall<'_>) -> R {
    w.party.map_disabled = int(&c, 0) != 0;
    Ok(HostValue::Void)
}

/// `SetInputClass(nClass)`.
fn set_input_class(w: &mut World, c: ActionCall<'_>) -> R {
    if INPUT_CLASSES.contains(&int(&c, 0)) {
        defaulted(w, "SetInputClass");
    }
    Ok(HostValue::Void)
}

/// `ChangeObjectAppearance(oObject, nAppearance)`: a creature only.
fn change_object_appearance(w: &mut World, c: ActionCall<'_>) -> R {
    if let Some(e) = entity(w, &c, 0) {
        w.change_appearance(e, int(&c, 1));
    }
    Ok(HostValue::Void)
}

/// `PlayOverlayAnimation(oTarget, nAnimation)`: nothing draws an
/// animation over another yet, so this is a counted no-op.
fn play_overlay_animation(w: &mut World, _c: ActionCall<'_>) -> R {
    defaulted(w, "PlayOverlayAnimation");
    Ok(HostValue::Void)
}

/// `RebuildPartyTable`.
fn rebuild_party_table(w: &mut World, _c: ActionCall<'_>) -> R {
    w.party_rebuild_table();
    Ok(HostValue::Void)
}

/// `UnlockAllSongs()`: a counted no-op. The original's main menu plays the
/// games' music from a list that fills as the story goes, and the end of the
/// game opens the rest of it. Cotoroid has no such list, so there is nothing
/// to unlock.
fn unlock_all_songs(w: &mut World, _c: ActionCall<'_>) -> R {
    defaulted(w, "UnlockAllSongs");
    Ok(HostValue::Void)
}

/// `DisplayMessageBox(nStrRef, sIcon)`: a popup with the text and, when
/// `sIcon` names one, the picture.
fn display_message_box(w: &mut World, c: ActionCall<'_>) -> R {
    let icon = match c.args.get(1) {
        Some(HostValue::String(s)) => String::from_utf8_lossy(s.as_bytes())
            .trim()
            .to_ascii_lowercase(),
        _ => String::new(),
    };
    w.show_message_box(int(&c, 0), icon);
    Ok(HostValue::Void)
}

/// `DisplayDatapad(oDatapad)`: a popup with the item's name and description,
/// whoever holds it. Anything but an item is ignored (counted).
fn display_datapad(w: &mut World, c: ActionCall<'_>) -> R {
    let item = match c.args.first() {
        Some(HostValue::Object(o)) => objects::decode_item(*o),
        _ => None,
    };
    if !item.is_some_and(|i| w.show_datapad(i)) {
        w.presentation.stats.bump("ignored_datapad_no_item");
    }
    Ok(HostValue::Void)
}

/// `EnableRendering(oObject, bEnable)`.
fn enable_rendering(w: &mut World, c: ActionCall<'_>) -> R {
    match entity(w, &c, 0) {
        Some(e) => {
            w.set_object_rendered(e, int(&c, 1) != 0);
        }
        None => w.presentation.stats.bump("ignored_rendering_no_object"),
    }
    Ok(HostValue::Void)
}
