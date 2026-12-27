// SPDX-License-Identifier: GPL-3.0-or-later

//! The combat hint of the stepper (protocol v39, ADR-0047 am. 4): whether an
//! attack would be wasted on the target's defences, as one ready line, and the
//! notice a party member's wasted attack raises. Presentation only: the
//! verdict, the reasons and the better option all come from the core's
//! `Query::AttackEffectiveness`; this file words them with names from content.
//! Engine-free, like the rest of the stepper.

use std::collections::{BTreeMap, BTreeSet};

use cotoroid_protocol::{
    AttackMode, CombatActionKind, EffectivenessView, EntityId, HintAlternative, HintAttack,
    HintReason, HintVerdict, ItemId, Query, QueryResult,
};

use super::Stepper;
use super::combat_ui::{CombatNotice, snake_word};
use crate::item_text::damage_type_text;

/// What a hint judges, as the frontend names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HintUse {
    /// The weapon in hand, with a mode or a plain attack.
    Weapon(Option<AttackMode>),
    /// A Force power (a row of `spells.2da`).
    Power(i32),
    /// A pack item (a grenade).
    Item(ItemId),
}

impl HintUse {
    fn attack(self) -> HintAttack {
        match self {
            Self::Weapon(mode) => HintAttack::Weapon { mode },
            Self::Power(power) => HintAttack::Power { power },
            Self::Item(item) => HintAttack::Item { item },
        }
    }
}

/// The better option a hint names, with its display name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HintBetter {
    /// `weapon`, `power` or `item`.
    pub kind: &'static str,
    /// The item id, or the power row.
    pub id: i64,
    /// The display name ("" when content gives none).
    pub name: String,
}

/// The answer to a hint query, ready for the HUD.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HintRow {
    /// The core's view.
    pub view: EffectivenessView,
    /// One ready line; empty for a full verdict.
    pub line: String,
    /// The better option, if any.
    pub better: Option<HintBetter>,
}

/// `verdict` as the word GDScript gets.
#[must_use]
pub fn verdict_word(v: HintVerdict) -> &'static str {
    match v {
        HintVerdict::Wasted => "wasted",
        HintVerdict::Reduced => "reduced",
        _ => "full",
    }
}

/// The lower-case name of a `DAMAGE_TYPE_*` value for a sentence ("blaster");
/// "that kind of" when it has no single name.
#[must_use]
pub fn damage_type_name(bits: i32) -> String {
    let text = damage_type_text(Some(i64::from(bits)));
    if text.is_empty() || text == "Mixed" {
        "that kind of".to_owned()
    } else {
        text.to_lowercase()
    }
}

fn reason_rank(r: &HintReason) -> u8 {
    match r {
        HintReason::SpellImmune => 0,
        HintReason::EffectImmune { .. } => 1,
        HintReason::Immune { .. } => 2,
        HintReason::Shield { .. } => 3,
        HintReason::Deflected => 4,
        HintReason::ForceResisted { .. } => 5,
        HintReason::DamageReduction { .. } => 6,
        _ => 7,
    }
}

/// The ready line of a hint, or "" for a full verdict. `better` is the name of
/// the better option ("" for none).
#[must_use]
pub fn hint_line(view: &EffectivenessView, better: &str) -> String {
    if view.verdict == HintVerdict::Full {
        return String::new();
    }
    let wasted = view.verdict == HintVerdict::Wasted;
    let Some(main) = view.reasons.iter().min_by_key(|r| reason_rank(r)) else {
        return String::new();
    };
    let mut line = match *main {
        HintReason::SpellImmune | HintReason::EffectImmune { .. } => {
            "Immune to this power".to_owned()
        }
        HintReason::Immune { damage_type } if wasted => {
            format!("Immune to {} damage", damage_type_name(damage_type))
        }
        HintReason::Immune { damage_type } => {
            format!("Resists most {} damage", damage_type_name(damage_type))
        }
        HintReason::Shield { damage_type } => format!(
            "Energy shield absorbs {} damage",
            damage_type_name(damage_type)
        ),
        HintReason::Deflected => "Deflects blaster bolts".to_owned(),
        HintReason::ForceResisted { percent } => {
            format!("Force resistance: {percent}% to resist")
        }
        HintReason::DamageReduction { amount } => {
            format!("Damage reduction {amount} absorbs most of each hit")
        }
        HintReason::Resisted { amount } => {
            format!("Damage resistance absorbs {amount} of each hit")
        }
        _ => "Most of this attack is lost".to_owned(),
    };
    if !better.is_empty() {
        line.push_str(" - try ");
        line.push_str(better);
    }
    line
}

/// What the stepper remembers for the companion notices.
#[derive(Debug, Default)]
pub(super) struct HintMemory {
    /// What each member was last seen attacking with.
    last: BTreeMap<EntityId, (Option<EntityId>, Option<ItemId>)>,
    /// (member, target, weapon) already warned of in this encounter.
    warned: BTreeSet<(EntityId, EntityId, Option<ItemId>)>,
}

impl HintMemory {
    /// Notes what `member` attacks with now. True when it has a target and the
    /// target or weapon changed since the last call and no warning was given
    /// for the combination in this encounter.
    pub(super) fn consider(
        &mut self,
        member: EntityId,
        target: Option<EntityId>,
        weapon: Option<ItemId>,
    ) -> bool {
        let now = (target, weapon);
        if self.last.insert(member, now) == Some(now) {
            return false;
        }
        target.is_some_and(|t| !self.warned.contains(&(member, t, weapon)))
    }

    /// Records the warning given for the combination.
    pub(super) fn warned(&mut self, member: EntityId, target: EntityId, weapon: Option<ItemId>) {
        self.warned.insert((member, target, weapon));
    }

    /// A new encounter: warn again, and look again at what everyone attacks.
    pub(super) fn reset(&mut self) {
        self.last.clear();
        self.warned.clear();
    }
}

fn index_i64(i: Option<usize>) -> i64 {
    i.and_then(|i| i64::try_from(i).ok()).unwrap_or(-1)
}

impl Stepper {
    /// The display name of an item of the party's packs or worn gear.
    pub(super) fn hint_item_name(&self, item: ItemId) -> String {
        for m in self.world.party_pack_holders() {
            let worn = self.equipment(m).into_iter().map(|e| e.item);
            if let Some(v) = self
                .inventory(m)
                .into_iter()
                .chain(worn)
                .find(|v| v.item == item)
            {
                return v.text.name.unwrap_or_default();
            }
        }
        String::new()
    }

    fn hint_better(&self, alt: HintAlternative) -> HintBetter {
        match alt {
            HintAlternative::Power { power } => HintBetter {
                kind: "power",
                id: i64::from(power),
                name: self.power_name(power).unwrap_or_default(),
            },
            HintAlternative::Item { item } => HintBetter {
                kind: "item",
                id: i64::from(item.0),
                name: self.hint_item_name(item),
            },
            HintAlternative::Weapon { item } => HintBetter {
                kind: "weapon",
                id: i64::from(item.0),
                name: self.hint_item_name(item),
            },
            _ => HintBetter {
                kind: "other",
                id: -1,
                name: String::new(),
            },
        }
    }

    fn hint_for(
        &self,
        actor: EntityId,
        target: EntityId,
        what: HintUse,
    ) -> Result<HintRow, String> {
        let answer = self
            .world
            .query(&[Query::AttackEffectiveness {
                actor,
                target,
                attack: what.attack(),
            }])
            .into_iter()
            .find_map(|r| match r {
                QueryResult::AttackEffectiveness(a) => Some(a),
                _ => None,
            })
            .ok_or_else(|| "no_answer".to_owned())?;
        let view = answer.map_err(|r| snake_word(&format!("{r:?}")))?;
        let better = view.better.map(|alt| self.hint_better(alt));
        let line = hint_line(&view, better.as_ref().map_or("", |b| b.name.as_str()));
        Ok(HintRow { view, line, better })
    }

    /// Whether the leader's `what` on entity `index` is wasted on the target's
    /// defences (`Query::AttackEffectiveness`).
    ///
    /// # Errors
    ///
    /// A snake-case word: `no_leader`, `unknown_target` or the core's refusal.
    pub fn attack_effectiveness(&self, index: usize, what: HintUse) -> Result<HintRow, String> {
        let actor = self
            .current
            .control
            .leader
            .ok_or_else(|| "no_leader".to_owned())?;
        let target = self
            .slots
            .get(index)
            .copied()
            .ok_or_else(|| "unknown_target".to_owned())?;
        self.hint_for(actor, target, what)
    }

    /// Looks at what each party member other than the leader attacks with and,
    /// on a change, warns once per (member, target, weapon) per encounter when
    /// the weapon is wasted on the target.
    pub(super) fn note_companion_hints(&mut self) {
        let leader = self.current.control.leader;
        // Out of combat no companion attacks: skip the status query.
        let fighting = self
            .current
            .control
            .party
            .iter()
            .any(|m| Some(*m) != leader && self.world.in_combat(*m));
        if !fighting {
            return;
        }
        let views = self
            .world
            .query(&[Query::CombatStatus])
            .into_iter()
            .find_map(|r| match r {
                QueryResult::CombatStatus(v) => Some(v),
                _ => None,
            })
            .unwrap_or_default();
        let tick = self.tick();
        for v in views {
            if Some(v.member) == leader {
                continue;
            }
            let target = v
                .current
                .as_ref()
                .filter(|a| a.kind == CombatActionKind::Attack)
                .and_then(|a| a.target);
            let weapon = cotoroid_core::items::equipped_weapon(&self.world, v.member);
            if !self.combat_ui.hints.consider(v.member, target, weapon) {
                continue;
            }
            let Some(target) = target else { continue };
            let Ok(row) = self.hint_for(v.member, target, HintUse::Weapon(None)) else {
                continue;
            };
            if row.view.verdict != HintVerdict::Wasted {
                continue;
            }
            self.combat_ui.hints.warned(v.member, target, weapon);
            let notice = CombatNotice {
                kind: "hint",
                tick: tick.0,
                hostile: index_i64(self.index_of(target)),
                observer: -1,
                actor: index_i64(self.index_of(v.member)),
                action: -1,
                reason: row.line,
                encounter_start: false,
            };
            self.combat_ui.push_notice(notice);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: EntityId = EntityId::new(1, 0);
    const B: EntityId = EntityId::new(2, 0);
    const C: EntityId = EntityId::new(3, 0);

    fn view(verdict: HintVerdict, reasons: Vec<HintReason>) -> EffectivenessView {
        EffectivenessView {
            actor: A,
            target: B,
            attack: HintAttack::Weapon { mode: None },
            verdict,
            reasons,
            removed_percent: 100,
            incoming: Some(8),
            expected: Some(0),
            better: None,
        }
    }

    #[test]
    fn a_full_verdict_has_no_line() {
        let v = view(HintVerdict::Full, vec![HintReason::Resisted { amount: 1 }]);
        assert_eq!(hint_line(&v, "Vibroblade"), "");
        assert_eq!(verdict_word(HintVerdict::Full), "full");
        assert_eq!(verdict_word(HintVerdict::Reduced), "reduced");
        assert_eq!(verdict_word(HintVerdict::Wasted), "wasted");
    }

    #[test]
    fn a_shield_line_names_the_damage_and_the_better_weapon() {
        let v = view(
            HintVerdict::Wasted,
            vec![HintReason::Shield { damage_type: 4096 }],
        );
        assert_eq!(
            hint_line(&v, "Vibroblade"),
            "Energy shield absorbs blaster damage - try Vibroblade"
        );
        assert_eq!(hint_line(&v, ""), "Energy shield absorbs blaster damage");
    }

    #[test]
    fn immunity_resistance_deflection_and_force_lines() {
        let w = |r| view(HintVerdict::Wasted, vec![r]);
        let imm = HintReason::Immune { damage_type: 2048 };
        assert_eq!(hint_line(&w(imm), ""), "Immune to ion damage");
        let part = view(HintVerdict::Reduced, vec![imm]);
        assert_eq!(hint_line(&part, ""), "Resists most ion damage");
        assert_eq!(
            hint_line(&w(HintReason::Deflected), ""),
            "Deflects blaster bolts"
        );
        assert_eq!(
            hint_line(&w(HintReason::ForceResisted { percent: 40 }), ""),
            "Force resistance: 40% to resist"
        );
        assert_eq!(
            hint_line(&w(HintReason::SpellImmune), "Force Push"),
            "Immune to this power - try Force Push"
        );
        assert_eq!(
            hint_line(&w(HintReason::EffectImmune { immunity_type: 6 }), ""),
            "Immune to this power"
        );
        assert_eq!(
            hint_line(&w(HintReason::DamageReduction { amount: 4 }), ""),
            "Damage reduction 4 absorbs most of each hit"
        );
        assert_eq!(
            hint_line(&w(HintReason::Resisted { amount: 3 }), ""),
            "Damage resistance absorbs 3 of each hit"
        );
        // Several reasons: the most decisive one is worded.
        let many = view(
            HintVerdict::Wasted,
            vec![
                HintReason::Resisted { amount: 3 },
                HintReason::Shield { damage_type: 4096 },
            ],
        );
        assert_eq!(hint_line(&many, ""), "Energy shield absorbs blaster damage");
        let mixed = view(
            HintVerdict::Wasted,
            vec![HintReason::Shield { damage_type: 12345 }],
        );
        assert_eq!(
            hint_line(&mixed, ""),
            "Energy shield absorbs that kind of damage"
        );
    }

    #[test]
    fn a_member_is_warned_once_per_target_and_weapon_until_the_encounter_resets() {
        let mut m = HintMemory::default();
        let w = Some(ItemId(7));
        // No target: nothing to warn of.
        assert!(!m.consider(A, None, w));
        // A target: warn, then record the warning.
        assert!(m.consider(A, Some(B), w));
        m.warned(A, B, w);
        // Unchanged: no re-evaluation.
        assert!(!m.consider(A, Some(B), w));
        // Another target, then back: already warned for (A, B, w).
        assert!(m.consider(A, Some(C), w));
        assert!(!m.consider(A, Some(B), w));
        // Another weapon on the same target warns again.
        assert!(m.consider(A, Some(B), Some(ItemId(8))));
        // Each member has its own memory.
        assert!(m.consider(C, Some(B), w));
        // A new encounter forgets all of it.
        m.reset();
        assert!(m.consider(A, Some(B), w));
    }
}
