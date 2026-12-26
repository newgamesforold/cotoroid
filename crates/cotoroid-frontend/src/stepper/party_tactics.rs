// SPDX-License-Identifier: GPL-3.0-or-later

//! The party tactics settings in the stepper (ADR-0056). Engine-free; the
//! settings are the core's: [`CoreCommand::SetPartyTactics`],
//! [`CoreCommand::SetPartyStance`] and [`CoreCommand::SetEnemyTactics`] set
//! them and the snapshot reports them, with each companion's intent
//! (decision 13). Nothing here chooses an attack; this file only words the
//! intent with names from content.

use cotoroid_protocol::{
    CommandId, CompanionItems, CoreCommand, EnemyTactics, EntityId, ItemId, PartyIntent,
    PartyStance, PartyTactics,
};

use super::Stepper;

/// A companion's intent (ADR-0056 decision 13), ready for the HUD.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IntentRow {
    /// `attack`, `join`, `power`, `heal`, `buff` or `retreat`.
    pub kind: &'static str,
    /// The creature it is aimed at.
    pub target: Option<EntityId>,
    /// The target's display name ("" when none).
    pub target_name: String,
    /// The attack mode's feat row.
    pub feat: Option<i32>,
    /// The feat's display name ("" when none).
    pub feat_name: String,
    /// The power's `spells.2da` row.
    pub power: Option<i32>,
    /// The power's display name ("" when none).
    pub power_name: String,
    /// The item used (a pack, a stim, a worn item's power).
    pub item: Option<ItemId>,
    /// The item's display name ("" when none).
    pub item_name: String,
    /// One ready line ("Healing Carth (Cure)").
    pub line: String,
}

/// The word GDScript gets for an intent's kind.
#[must_use]
pub const fn intent_kind_word(intent: &PartyIntent) -> &'static str {
    match intent {
        PartyIntent::Attack { .. } => "attack",
        PartyIntent::Join { .. } => "join",
        PartyIntent::Power { .. } => "power",
        PartyIntent::Heal { .. } => "heal",
        PartyIntent::Buff { .. } => "buff",
        PartyIntent::Retreat => "retreat",
        _ => "other",
    }
}

/// The ready line of an intent from its kind and names.
#[must_use]
pub fn intent_line(kind: &str, target: &str, what: &str) -> String {
    let with = |s: String| {
        if what.is_empty() {
            s
        } else {
            format!("{s} ({what})")
        }
    };
    let on = |verb: &str| {
        if target.is_empty() {
            verb.to_owned()
        } else {
            format!("{verb} {target}")
        }
    };
    match kind {
        "attack" => with(on("Attacking")),
        "join" => on("Joining the fight against"),
        "power" => with(on("Using a power on")),
        "heal" => with(on("Healing")),
        "buff" => with(on("Strengthening")),
        "retreat" => "Falling back".to_owned(),
        _ => String::new(),
    }
}

impl Stepper {
    /// Queues `SetPartyTactics`. The core accepts it at any time; it takes
    /// effect for the next combat choice a companion's script makes.
    pub fn set_party_tactics(&mut self, tactics: PartyTactics) -> CommandId {
        self.queue(CoreCommand::SetPartyTactics { tactics })
    }

    /// The party tactics setting in the latest snapshot.
    #[must_use]
    pub fn party_tactics(&self) -> PartyTactics {
        self.snapshot().party_tactics
    }

    /// Queues `SetPartyStance` for `member` (ADR-0056 decision 13). The core
    /// refuses it only for a creature that is not a party member.
    pub fn set_party_stance(&mut self, member: EntityId, stance: PartyStance) -> CommandId {
        self.queue(CoreCommand::SetPartyStance { member, stance })
    }

    /// Queues `SetSlotStance` for party-table slot `npc` (ADR-0056 decision
    /// 14): the stance of a companion whether or not it is in the party. The
    /// core refuses it only for a slot the party table does not have. The
    /// party selection screen's slots report it (`party_screen_view`).
    pub fn set_slot_stance(&mut self, npc: i32, stance: PartyStance) -> CommandId {
        self.queue(CoreCommand::SetSlotStance { npc, stance })
    }

    /// The stance of `member` in the latest snapshot (Balanced when it lists
    /// none for it).
    #[must_use]
    pub fn party_stance(&self, member: EntityId) -> PartyStance {
        self.snapshot()
            .party_stances
            .iter()
            .find(|v| v.member == member)
            .map_or(PartyStance::Balanced, |v| v.stance)
    }

    /// Queues `SetEnemyTactics` (ADR-0056 decision 13).
    pub fn set_enemy_tactics(&mut self, tactics: EnemyTactics) -> CommandId {
        self.queue(CoreCommand::SetEnemyTactics { tactics })
    }

    /// The enemy tactics setting in the latest snapshot.
    #[must_use]
    pub fn enemy_tactics(&self) -> EnemyTactics {
        self.snapshot().enemy_tactics
    }

    /// Queues `SetCompanionItems`: whether companions may use healing and buff items from the pack.
    pub fn set_companion_items(&mut self, items: CompanionItems) -> CommandId {
        self.queue(CoreCommand::SetCompanionItems { items })
    }

    /// The companion item setting in the latest snapshot.
    #[must_use]
    pub fn companion_items(&self) -> CompanionItems {
        self.snapshot().companion_items
    }

    /// The intent of companion `member` in the latest snapshot (`None`: the
    /// tactician does not decide for it, or it carries out nothing it
    /// decided).
    #[must_use]
    pub fn party_intent(&self, member: EntityId) -> Option<PartyIntent> {
        self.snapshot()
            .party_intents
            .iter()
            .find(|v| v.member == member)
            .map(|v| v.intent)
    }

    /// The display name of power `spell`: the talk table's text of its
    /// `name` cell, else its label.
    fn intent_power_name(&self, spell: i32) -> String {
        let Some(row) = u32::try_from(spell)
            .ok()
            .and_then(|s| self.world.rules()?.spells.get(cotoroid_rules::SpellId(s)))
        else {
            return String::new();
        };
        row.extra
            .get("name")
            .and_then(|c| c.as_deref())
            .and_then(|c| c.trim().parse::<i32>().ok())
            .and_then(|strref| self.help_text(Some(strref)))
            .or_else(|| row.label.clone())
            .unwrap_or_default()
    }

    /// The display name of creature `id` ("" when it has none).
    fn intent_target_name(&self, id: EntityId) -> String {
        self.character_sheet(id)
            .and_then(|s| s.name)
            .unwrap_or_default()
    }

    /// The intent of `member`, worded with names from content.
    #[must_use]
    pub fn party_intent_row(&self, member: EntityId) -> Option<IntentRow> {
        let intent = self.party_intent(member)?;
        let kind = intent_kind_word(&intent);
        let (target, feat, power, item) = match intent {
            PartyIntent::Attack { target, feat } => (Some(target), feat, None, None),
            PartyIntent::Join { target } => (Some(target), None, None, None),
            PartyIntent::Power {
                power,
                target,
                item,
            }
            | PartyIntent::Heal {
                power,
                target,
                item,
            }
            | PartyIntent::Buff {
                power,
                target,
                item,
            } => (target, None, Some(power), item),
            _ => (None, None, None, None),
        };
        let target_name = target.map_or_else(String::new, |t| self.intent_target_name(t));
        let feat_name = feat
            .and_then(|f| u32::try_from(f).ok())
            .and_then(|f| self.feat_name_of(cotoroid_rules::FeatId(f)))
            .unwrap_or_default();
        let power_name = power.map_or_else(String::new, |p| self.intent_power_name(p));
        let item_name = item.map_or_else(String::new, |i| self.hint_item_name(i));
        let what = [&item_name, &power_name, &feat_name]
            .into_iter()
            .find(|s| !s.is_empty())
            .cloned()
            .unwrap_or_default();
        let line = intent_line(kind, &target_name, &what);
        Some(IntentRow {
            kind,
            target,
            target_name,
            feat,
            feat_name,
            power,
            power_name,
            item,
            item_name,
            line,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn intent_lines_read_plainly_adr0056() {
        assert_eq!(
            intent_line("attack", "Trooper", "Power Attack"),
            "Attacking Trooper (Power Attack)"
        );
        assert_eq!(intent_line("attack", "Trooper", ""), "Attacking Trooper");
        assert_eq!(
            intent_line("join", "Trooper", ""),
            "Joining the fight against Trooper"
        );
        assert_eq!(intent_line("heal", "Carth", "Cure"), "Healing Carth (Cure)");
        assert_eq!(intent_line("buff", "", "Valor"), "Strengthening (Valor)");
        assert_eq!(intent_line("retreat", "", ""), "Falling back");
        assert_eq!(intent_line("other", "x", "y"), "");
        assert_eq!(intent_kind_word(&PartyIntent::Retreat), "retreat");
        assert_eq!(
            intent_kind_word(&PartyIntent::Join {
                target: EntityId::new(1, 0)
            }),
            "join"
        );
    }
}
