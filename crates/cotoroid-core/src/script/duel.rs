// SPDX-License-Identifier: GPL-3.0-or-later

//! The rules a script sets for the area it runs in (KotOR II):
//! the duel conditions of `SetForfeitConditions`
//! and the area-transit switch of `SetDisableTransit`.
//!
//! # Duel conditions
//!
//! `SetForfeitConditions(nFlags)` names what a party member must not do
//! (the `FORFEIT_*` flags, OR'ed). The engine watches four moments and, each
//! time one breaks a set flag, remembers that flag
//! (`GetLastForfeitViolation`) and queues the area's `OnUserDefined` script
//! with the event number [`FORFEIT_EVENT`]:
//!
//! * a power or an item starts to be cast or used
//!   ([`World::forfeit_on_cast`]): flag 1 for a Force power, 2 for an item,
//!   128 for an item whose base item is not a shield (`itemtype` 20);
//! * a party member equips something ([`World::forfeit_on_equip`]): the
//!   weapon flags 4, 8, 32, 64 in a hand slot of the first set, 16 on the
//!   body;
//! * a party member starts a round of attacks ([`World::forfeit_on_attack`]):
//!   what it holds in its hands is read the same way. Armour is read
//!   only as it is put on.
//!
//! Setting the conditions does not read what is already worn. Every offence
//! is reported, and the conditions stay in force until a script sets them
//! again; each duel script of the content clears them on the first.
//!
//! The state is saved with the script state, left out while it is all at
//! its defaults, so a save made without it is byte for byte what it was. The
//! duel conditions and the last violation go with the party to the next area
//! (the original keeps them in the party table); the transit
//! switch is the area's.
//!
//! Nothing here names a module, tag or resref of the game; the sword tag of
//! flag 8 is the engine's own contract with the content
//! ([`FORFEIT_SWORD_TAG`]).

use cotoroid_protocol::{EntityId, ItemId, ScriptHook, ScriptObject};
use serde::{Deserialize, Serialize};

use super::state::{EventData, Job};
use crate::items::slots;
use crate::world::World;

/// `FORFEIT_NO_FORCE_POWERS`: no Force powers.
pub const FORFEIT_NO_FORCE_POWERS: i32 = 1;
/// `FORFEIT_NO_ITEMS`: no items (medpacs, grenades, stims).
pub const FORFEIT_NO_ITEMS: i32 = 2;
/// `FORFEIT_NO_WEAPONS`: fight unarmed; equipping a weapon is a forfeit.
pub const FORFEIT_NO_WEAPONS: i32 = 4;
/// `FORFEIT_DXUN_SWORD_ONLY`: only the sword with the tag
/// [`FORFEIT_SWORD_TAG`], or no weapon.
pub const FORFEIT_SWORD_ONLY: i32 = 8;
/// `FORFEIT_NO_ARMOR`: no armour.
pub const FORFEIT_NO_ARMOUR: i32 = 16;
/// `FORFEIT_NO_RANGED`: no ranged weapons.
pub const FORFEIT_NO_RANGED: i32 = 32;
/// `FORFEIT_NO_LIGHTSABER`: no lightsabers.
pub const FORFEIT_NO_LIGHTSABER: i32 = 64;
/// `FORFEIT_NO_ITEM_BUT_SHIELD`: no items except shields.
pub const FORFEIT_NO_ITEM_BUT_SHIELD: i32 = 128;

/// The tag of the one sword flag [`FORFEIT_SWORD_ONLY`] allows. The routine's
/// header comment names it (the contract between the content and the engine;
/// compared without regard to case).
pub const FORFEIT_SWORD_TAG: &str = "pl_sword";

/// The user-defined event number the area is sent for a violation (every
/// duel area script of the content switches on it, and no script sends it).
pub const FORFEIT_EVENT: i32 = 4001;

/// The `itemtype` of `baseitems.2da` flag [`FORFEIT_NO_ITEM_BUT_SHIELD`]
/// allows.
const SHIELD_ITEM_TYPE: i32 = 20;

fn is_zero(v: &i32) -> bool {
    *v == 0
}

/// What scripts set for the area. Saved with the script state, left out
/// while default.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AreaRules {
    /// The `FORFEIT_*` flags in force (0: none).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub forfeit_flags: i32,
    /// The flag last broken (`GetLastForfeitViolation`), 0 for none.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub last_violation: i32,
    /// `SetDisableTransit(TRUE)` is in force, or the area is authored so: the
    /// map's return button is refused.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub transit_disabled: bool,
}

impl AreaRules {
    /// Whether every field is at its default (the state is then not saved).
    #[must_use]
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

impl World {
    /// The `FORFEIT_*` flags in force now (0 when none, or without scripts).
    #[must_use]
    pub fn forfeit_conditions(&self) -> i32 {
        self.script.as_deref().map_or(0, |s| s.rules.forfeit_flags)
    }

    /// `GetLastForfeitViolation`: the flag last broken, 0 for none.
    #[must_use]
    pub fn last_forfeit_violation(&self) -> i32 {
        self.script.as_deref().map_or(0, |s| s.rules.last_violation)
    }

    /// Whether the area refuses the map's return button (`SetDisableTransit`).
    #[must_use]
    pub fn transit_disabled(&self) -> bool {
        self.script
            .as_deref()
            .is_some_and(|s| s.rules.transit_disabled)
    }

    /// `SetForfeitConditions`: sets the flags.
    pub(crate) fn set_forfeit_conditions(&mut self, flags: i32) {
        if let Some(s) = self.script.as_deref_mut() {
            s.rules.forfeit_flags = flags;
        }
    }

    /// `SetDisableTransit`, and the area's own setting at load.
    pub(crate) fn set_transit_disabled(&mut self, disabled: bool) {
        if let Some(s) = self.script.as_deref_mut() {
            s.rules.transit_disabled = disabled;
        }
    }

    /// The flags in force when `who` is a party member; 0 otherwise.
    fn forfeit_watch(&self, who: EntityId) -> i32 {
        match self.script.as_deref() {
            Some(s) if self.control.in_party(who) => s.rules.forfeit_flags,
            _ => 0,
        }
    }

    /// Records a violation of `flag` and queues the area's user-defined
    /// event.
    fn forfeit_violation(&mut self, flag: i32) {
        let Some(s) = self.script.as_deref_mut() else {
            return;
        };
        s.rules.last_violation = flag;
        let now = self.now();
        self.queue_job(
            now,
            Job::Hook {
                owner: ScriptObject::Area,
                hook: ScriptHook::UserDefined,
                data: EventData {
                    user_event: Some(FORFEIT_EVENT),
                    ..EventData::default()
                },
            },
        );
    }

    /// A power or an item starts to be cast (`start_cast`): `item` is the
    /// item used, if any; a fake cast is only shown and breaks nothing.
    pub(crate) fn forfeit_on_cast(&mut self, who: EntityId, item: Option<ItemId>, fake: bool) {
        let flags = self.forfeit_watch(who);
        if flags == 0 || fake {
            return;
        }
        let broken = match item {
            None => (flags & FORFEIT_NO_FORCE_POWERS != 0).then_some(FORFEIT_NO_FORCE_POWERS),
            Some(item) => {
                if flags & FORFEIT_NO_ITEMS != 0 {
                    Some(FORFEIT_NO_ITEMS)
                } else if flags & FORFEIT_NO_ITEM_BUT_SHIELD != 0 && !self.shield_by_item_type(item)
                {
                    Some(FORFEIT_NO_ITEM_BUT_SHIELD)
                } else {
                    None
                }
            }
        };
        if let Some(flag) = broken {
            self.forfeit_violation(flag);
        }
    }

    /// Whether the base item of `item` is of the shield type.
    fn shield_by_item_type(&self, item: ItemId) -> bool {
        self.base_item_of(item)
            .is_some_and(|row| row.item_type == Some(SHIELD_ITEM_TYPE))
    }

    /// The flag that `item` held in `slot` breaks under `flags`, if any.
    fn forfeit_gear_flag(&self, item: ItemId, slot: u8, flags: i32) -> Option<i32> {
        if slot == slots::BODY {
            return (flags & FORFEIT_NO_ARMOUR != 0).then_some(FORFEIT_NO_ARMOUR);
        }
        if slot != slots::RIGHT_WEAPON && slot != slots::LEFT_WEAPON {
            return None;
        }
        let it = self.items.store.get(item)?;
        let row = self.base_item_of(item)?;
        let not_the_sword = !it.tag.eq_ignore_ascii_case(FORFEIT_SWORD_TAG);
        let ranged = row.ranged;
        let saber = self.is_lightsaber_base(it.base_item);
        [
            (FORFEIT_NO_WEAPONS, true),
            (FORFEIT_SWORD_ONLY, not_the_sword),
            (FORFEIT_NO_RANGED, ranged),
            (FORFEIT_NO_LIGHTSABER, saber),
        ]
        .into_iter()
        .find(|(flag, applies)| flags & flag != 0 && *applies)
        .map(|(flag, _)| flag)
    }

    /// A party member equipped `item` in `slot` (`equip_item`).
    pub(crate) fn forfeit_on_equip(&mut self, who: EntityId, item: ItemId, slot: u8) {
        let flags = self.forfeit_watch(who);
        if flags == 0 {
            return;
        }
        if let Some(flag) = self.forfeit_gear_flag(item, slot, flags) {
            self.forfeit_violation(flag);
        }
    }

    /// A party member starts a round of attacks (`start_round`): what it
    /// holds in its hands is read.
    pub(crate) fn forfeit_on_attack(&mut self, who: EntityId) {
        let flags = self.forfeit_watch(who);
        if flags == 0 {
            return;
        }
        let broken = [slots::RIGHT_WEAPON, slots::LEFT_WEAPON]
            .into_iter()
            .find_map(|slot| {
                let item = self.items.store.equipped(who, slot)?;
                self.forfeit_gear_flag(item, slot, flags)
            });
        if let Some(flag) = broken {
            self.forfeit_violation(flag);
        }
    }
}
