// SPDX-License-Identifier: GPL-3.0-or-later

//! The party tactics calls of `CotoroidWorld` (ADR-0056): the setting, each
//! companion's stance and intent, and the enemy tactics (decision 13). A
//! secondary `#[godot_api]` block; glue only. The Settings and party screens
//! are GDScript. Entities are frontend entity indices.

use godot::prelude::*;

use super::{CotoroidWorld, saturating_i64};
use cotoroid_protocol::{CompanionItems, EnemyTactics, PartyStance, PartyTactics};

fn text(s: &str) -> Variant {
    GString::from(s).to_variant()
}

#[godot_api(secondary)]
impl CotoroidWorld {
    /// Queues `SetPartyTactics` with `name` (`classic` or `smart`, any case).
    /// Returns the command's id, or -1 when no module is loaded or the name
    /// is neither. The core accepts it at any time.
    #[func]
    fn set_party_tactics(&mut self, name: GString) -> i64 {
        let Some(tactics) = PartyTactics::from_name(&name.to_string()) else {
            return -1;
        };
        self.stepper
            .as_mut()
            .map_or(-1, |s| saturating_i64(s.set_party_tactics(tactics).0))
    }

    /// The party tactics setting in the latest snapshot: `classic` or `smart`
    /// (`classic`, the core's own value, when no module is loaded).
    #[func]
    fn party_tactics(&self) -> GString {
        let tactics = self.stepper.as_ref().map_or(
            PartyTactics::Classic,
            crate::stepper::Stepper::party_tactics,
        );
        GString::from(tactics.name())
    }

    /// (ADR-0056 decision 13) Queues `SetPartyStance` for the party member at
    /// entity index `entity_index` with `name` (`balanced`, `aggressive`,
    /// `support` or `conserve`, any case). Returns the command's id, or -1
    /// when no module is loaded, the index names no entity or the name is
    /// none of those. The core refuses it (outcome `NotInParty`) for a
    /// creature that is not a party member.
    #[func]
    fn set_party_stance(&mut self, entity_index: i64, name: GString) -> i64 {
        let Some(stance) = PartyStance::from_name(&name.to_string()) else {
            return -1;
        };
        let Some(stepper) = self.stepper.as_mut() else {
            return -1;
        };
        let Some(member) = usize::try_from(entity_index)
            .ok()
            .and_then(|i| stepper.entity_id(i))
        else {
            return -1;
        };
        saturating_i64(stepper.set_party_stance(member, stance).0)
    }

    /// (ADR-0056 decision 14) Queues `SetSlotStance` for party-table slot
    /// `npc` with `name` (as `set_party_stance`): the stance of a companion
    /// whether or not it is in the party, for the party selection screen. The
    /// screen's slots report it (`party_screen_slots`, `stance`). Returns the
    /// command's id, or -1 when no module is loaded, `npc` is out of range or
    /// the name is no stance. The core refuses a slot the party table lacks.
    #[func]
    fn set_party_slot_stance(&mut self, npc: i64, name: GString) -> i64 {
        let Some(stance) = PartyStance::from_name(&name.to_string()) else {
            return -1;
        };
        let (Some(stepper), Ok(npc)) = (self.stepper.as_mut(), i32::try_from(npc)) else {
            return -1;
        };
        saturating_i64(stepper.set_slot_stance(npc, stance).0)
    }

    /// (Decision 13) The stance of the party member at `entity_index` in the
    /// latest snapshot: `balanced`, `aggressive`, `support` or `conserve`
    /// (`balanced` when none is set, the index names nothing, or no module is
    /// loaded).
    #[func]
    fn party_stance(&self, entity_index: i64) -> GString {
        let stance = self
            .stepper
            .as_ref()
            .and_then(|s| {
                let id = s.entity_id(usize::try_from(entity_index).ok()?)?;
                Some(s.party_stance(id))
            })
            .unwrap_or_default();
        GString::from(stance.name())
    }

    /// (Decision 13) What the companion at `entity_index` is doing, as the
    /// tactician decided (the intent line). Every key is always present:
    /// `kind` (`none`, `attack`, `join`, `power`, `heal`, `buff`,
    /// `retreat`), `target` (entity index, -1 for none), `target_name`,
    /// `feat` (feat row, -1), `feat_name`, `power` (`spells.2da` row, -1),
    /// `power_name`, `item` (item id, -1), `item_name` and `line` (one ready
    /// line, "" for `none`). `none` when the tactician does not decide for it
    /// (Classic, the leader, an order of the player's queued) or it carries
    /// out nothing it decided.
    #[func]
    fn party_intent(&self, entity_index: i64) -> VarDictionary {
        let row = self.stepper.as_ref().and_then(|s| {
            let id = s.entity_id(usize::try_from(entity_index).ok()?)?;
            s.party_intent_row(id).map(|r| {
                let target = r
                    .target
                    .and_then(|t| s.index_of(t))
                    .and_then(|i| i64::try_from(i).ok())
                    .unwrap_or(-1);
                (r, target)
            })
        });
        let mut d = VarDictionary::new();
        let (kind, target) = row.as_ref().map_or(("none", -1), |(r, t)| (r.kind, *t));
        d.set("kind", &text(kind));
        d.set("target", target);
        let r = row.map(|(r, _)| r);
        let get =
            |f: fn(&crate::stepper::IntentRow) -> String| r.as_ref().map_or_else(String::new, f);
        d.set("target_name", &text(&get(|r| r.target_name.clone())));
        d.set(
            "feat",
            r.as_ref().and_then(|r| r.feat).map_or(-1, i64::from),
        );
        d.set("feat_name", &text(&get(|r| r.feat_name.clone())));
        d.set(
            "power",
            r.as_ref().and_then(|r| r.power).map_or(-1, i64::from),
        );
        d.set("power_name", &text(&get(|r| r.power_name.clone())));
        d.set(
            "item",
            r.as_ref()
                .and_then(|r| r.item)
                .map_or(-1, |i| i64::from(i.0)),
        );
        d.set("item_name", &text(&get(|r| r.item_name.clone())));
        d.set("line", &text(&get(|r| r.line.clone())));
        d
    }

    /// (Decision 13) Queues `SetEnemyTactics` with `name` (`classic` or
    /// `smart`, any case). Returns the command's id, or -1 when no module is
    /// loaded or the name is neither. The core accepts it at any time.
    #[func]
    fn set_enemy_tactics(&mut self, name: GString) -> i64 {
        let Some(tactics) = EnemyTactics::from_name(&name.to_string()) else {
            return -1;
        };
        self.stepper
            .as_mut()
            .map_or(-1, |s| saturating_i64(s.set_enemy_tactics(tactics).0))
    }

    /// (Decision 13) The enemy tactics setting in the latest snapshot:
    /// `classic` or `smart` (`classic` when no module is loaded).
    #[func]
    fn enemy_tactics(&self) -> GString {
        let tactics = self.stepper.as_ref().map_or(
            EnemyTactics::Classic,
            crate::stepper::Stepper::enemy_tactics,
        );
        GString::from(tactics.name())
    }

    /// Queues `SetCompanionItems` with the two flags (companions may use healing items / buff items from the pack).
    /// Returns the command's id, or -1 when no module is loaded. The core accepts it at any time.
    #[func]
    fn set_companion_items(&mut self, healing: bool, buffs: bool) -> i64 {
        self.stepper.as_mut().map_or(-1, |s| {
            saturating_i64(s.set_companion_items(CompanionItems { healing, buffs }).0)
        })
    }

    /// The companion healing items setting in the latest snapshot (true when no module is loaded).
    #[func]
    fn companion_healing_items(&self) -> bool {
        self.stepper
            .as_ref()
            .is_none_or(|s| s.companion_items().healing)
    }

    /// The companion buff items setting in the latest snapshot (true when no module is loaded).
    #[func]
    fn companion_buff_items(&self) -> bool {
        self.stepper
            .as_ref()
            .is_none_or(|s| s.companion_items().buffs)
    }
}
