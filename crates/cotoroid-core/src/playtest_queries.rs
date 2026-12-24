// SPDX-License-Identifier: GPL-3.0-or-later

//! Implementation of public read-only playtest queries (ADR-0035).
//!
//! Exposes pure observation queries for character status, journal quest state,
//! item activation / classification / equipment comparisons, and dialogue identity.
//! None of these queries mutate simulation state, draw RNG, or advance time.

use std::collections::BTreeMap;

use cotoroid_protocol::{
    ActionKind, ActionPhase, ActionTargetView, CharacterStatusView, CurrentActionView,
    DialogueIdentityView, EquipmentSlotOption, ItemId, ItemOptionsView, ItemUseCategory,
    JournalEntryView, LegalTargetKinds, ScriptObject,
};

use crate::derived::weapon_ability_modifier;
use crate::items::slots;
use crate::powers::CastTarget;
use crate::script::{Action, MoveGoal};
use crate::world::World;

impl World {
    /// Character status: health, alive state, pending level, derived skills, and active action.
    #[must_use]
    pub fn character_status_view(
        &self,
        actor: cotoroid_protocol::EntityId,
    ) -> Option<CharacterStatusView> {
        let sheet = self.sheet(actor)?;
        let alive = !sheet.is_dead();
        let current_hp = sheet.hit_points;
        // The derived maximum (what healing stops at), not the stored base.
        let max_hp = self
            .max_vitality(actor)
            .map_or(sheet.max_hit_points, |(hp, _)| hp);
        let pending_level = self.pending_level(actor);

        let mut skills = BTreeMap::new();
        if let Some(derived) = self.derived(actor) {
            for (i, val) in derived.values.skills.iter().enumerate() {
                if let Ok(idx) = i32::try_from(i) {
                    skills.insert(idx, *val);
                }
            }
        }

        let current_action = self
            .script
            .as_deref()
            .and_then(|s| s.obj(ScriptObject::Entity(actor)))
            .and_then(|o| o.actions.front())
            .map(|queued| {
                let (kind, phase, target) = match &queued.action {
                    Action::DoCommand(_) => (
                        ActionKind::DoCommand,
                        if queued.started {
                            ActionPhase::Executing
                        } else {
                            ActionPhase::Queued
                        },
                        None,
                    ),
                    Action::Wait { .. } => (
                        ActionKind::Wait,
                        if queued.started {
                            ActionPhase::Executing
                        } else {
                            ActionPhase::Queued
                        },
                        None,
                    ),
                    Action::MoveTo { goal, started, .. } => {
                        let tgt = match goal {
                            MoveGoal::Object(ScriptObject::Entity(e)) => {
                                Some(ActionTargetView::Entity(*e))
                            }
                            MoveGoal::Object(_) => None,
                            MoveGoal::Point(p) => Some(ActionTargetView::Position(*p)),
                        };
                        (
                            ActionKind::MoveTo,
                            if *started {
                                ActionPhase::Approaching
                            } else {
                                ActionPhase::Queued
                            },
                            tgt,
                        )
                    }
                    Action::MoveAway { from, .. } => {
                        let tgt = match from {
                            ScriptObject::Entity(e) => Some(ActionTargetView::Entity(*e)),
                            _ => None,
                        };
                        (
                            ActionKind::MoveAway,
                            if queued.started {
                                ActionPhase::Approaching
                            } else {
                                ActionPhase::Queued
                            },
                            tgt,
                        )
                    }
                    Action::JumpTo { goal, .. } => {
                        let tgt = match goal {
                            MoveGoal::Object(ScriptObject::Entity(e)) => {
                                Some(ActionTargetView::Entity(*e))
                            }
                            MoveGoal::Object(_) => None,
                            MoveGoal::Point(p) => Some(ActionTargetView::Position(*p)),
                        };
                        (ActionKind::JumpTo, ActionPhase::Executing, tgt)
                    }
                    Action::Animate { .. } => (
                        ActionKind::Animate,
                        if queued.started {
                            ActionPhase::Executing
                        } else {
                            ActionPhase::Queued
                        },
                        None,
                    ),
                    Action::StartConversation { target, .. } => {
                        let tgt = target.and_then(|t| match t {
                            ScriptObject::Entity(e) => Some(ActionTargetView::Entity(e)),
                            _ => None,
                        });
                        (ActionKind::StartConversation, ActionPhase::Executing, tgt)
                    }
                    Action::PauseConversation(_) => {
                        (ActionKind::PauseConversation, ActionPhase::Executing, None)
                    }
                    Action::Interact(a) => {
                        let phase = if a.approach.is_some() {
                            ActionPhase::Approaching
                        } else {
                            ActionPhase::Executing
                        };
                        (
                            ActionKind::Interact,
                            phase,
                            Some(ActionTargetView::Entity(a.target)),
                        )
                    }
                    Action::Item(_) => (ActionKind::Item, ActionPhase::Executing, None),
                    Action::Attack(a) => {
                        let phase = if a.round.is_some() {
                            ActionPhase::Committed
                        } else if a.approach.is_some() {
                            ActionPhase::Approaching
                        } else {
                            ActionPhase::Executing
                        };
                        (
                            ActionKind::Attack,
                            phase,
                            Some(ActionTargetView::Entity(a.target)),
                        )
                    }
                    Action::Skill(a) => {
                        let phase = if a.approach.is_some() {
                            ActionPhase::Approaching
                        } else {
                            ActionPhase::Executing
                        };
                        (
                            ActionKind::Interact,
                            phase,
                            Some(ActionTargetView::Entity(a.target)),
                        )
                    }
                    Action::Cast(c) => {
                        let phase = if c.round.is_some() {
                            ActionPhase::Committed
                        } else if c.approach.is_some() {
                            ActionPhase::Approaching
                        } else {
                            ActionPhase::Executing
                        };
                        let tgt = match c.target {
                            CastTarget::Object(e) => Some(ActionTargetView::Entity(e)),
                            CastTarget::Location(l) => {
                                Some(ActionTargetView::Position(l.position()))
                            }
                        };
                        (ActionKind::Cast, phase, tgt)
                    }
                    // No kind of its own (no protocol change): a stroll reads
                    // as the move of its current leg.
                    Action::RandomWalk(rw) => (
                        ActionKind::MoveTo,
                        if rw.target.is_some() {
                            ActionPhase::Approaching
                        } else {
                            ActionPhase::Executing
                        },
                        rw.target.map(ActionTargetView::Position),
                    ),
                    // A follow reads as the move it is about to make.
                    Action::FollowOwner(_) => (ActionKind::MoveTo, ActionPhase::Executing, None),
                    Action::FollowObject(f) => (
                        ActionKind::MoveTo,
                        ActionPhase::Executing,
                        Some(ActionTargetView::Entity(f.target)),
                    ),
                    // A short action reads as a wait (no protocol change).
                    Action::Quick(_) => (ActionKind::Wait, ActionPhase::Executing, None),
                };
                CurrentActionView {
                    action_id: queued.id,
                    kind,
                    phase,
                    target,
                }
            });

        Some(CharacterStatusView {
            actor,
            alive,
            current_hp,
            max_hp,
            pending_level,
            skills,
            current_action,
        })
    }

    /// Journal quest entries in alphabetical order by lowercase tag.
    #[must_use]
    pub fn journal_entries_view(&self) -> Vec<JournalEntryView> {
        let Some(j) = self.journal() else {
            return Vec::new();
        };
        j.iter()
            .map(|(tag, state)| JournalEntryView {
                tag: tag.clone(),
                state: *state,
            })
            .collect()
    }

    /// Item options: activation power, category, target kinds, stack/charges, and slot comparisons.
    #[must_use]
    pub fn item_options_view(
        &self,
        actor: cotoroid_protocol::EntityId,
        item: ItemId,
    ) -> Option<ItemOptionsView> {
        let it = self.item(item)?;
        let _sheet = self.sheet(actor)?;

        let activation_power = self.item_activation_spell(item);
        let (raw_talent_category, hostile) = if let Some(power) = activation_power {
            let spell_row = self.rules.as_ref().and_then(|r| {
                u32::try_from(power)
                    .ok()
                    .and_then(|idx| r.spells.get(cotoroid_rules::SpellId(idx)))
            });
            let cat = spell_row.and_then(|r| {
                r.extra
                    .get("category")
                    .and_then(|c| c.as_deref())
                    .and_then(cotoroid_rules::cell::parse_int)
                    .and_then(|v| i32::try_from(v).ok())
            });
            let is_hostile = self.power(power).as_ref().is_some_and(|p| p.hostile);
            (cat, is_hostile)
        } else {
            (None, false)
        };

        // (ADR-0030 amendment 10) An item the actor's body cannot use (a
        // droid repair kit for a non-droid) has no legal target for it, and
        // is no healing item for it (ADR-0035 amendment 3).
        let body_fits = self.use_body_refusal(actor, item).is_none();
        let heals = raw_talent_category.is_some_and(crate::ai::is_healing_category) && !hostile;
        let use_category = if heals && body_fits {
            ItemUseCategory::HealingItem
        } else if activation_power.is_some() {
            ItemUseCategory::Other
        } else {
            ItemUseCategory::Unknown
        };

        let legal_target_kinds = if activation_power.is_some() && body_fits {
            if use_category == ItemUseCategory::HealingItem || !hostile {
                // (ADR-0028 amendment 8) An item used on oneself (an energy
                // shield) goes on no one else: `UseItem` refuses it there.
                let self_only = activation_power
                    .and_then(|p| self.power(p))
                    .is_some_and(|p| p.self_only);
                LegalTargetKinds {
                    self_target: true,
                    creature: !self_only,
                    placeable: false,
                    door: false,
                    item: false,
                }
            } else {
                LegalTargetKinds {
                    self_target: false,
                    creature: true,
                    placeable: false,
                    door: false,
                    item: false,
                }
            }
        } else {
            LegalTargetKinds {
                self_target: false,
                creature: false,
                placeable: false,
                door: false,
                item: false,
            }
        };

        let charges = if it.charges > 0 {
            Some(it.charges)
        } else {
            None
        };
        let stack_size = it.stack_size;

        let cand_base_item = self.items.stat.table.get(it.base_item);
        let allows_any = cand_base_item
            .as_ref()
            .is_some_and(|b| b.equipable_slots != 0);
        // (ADR-0035 amendment 4) What the open store offers is compared as if
        // it were bought already; it stays illegal to equip until it is.
        let offered = self
            .open_store_session()
            .is_some_and(|open| it.location.owner() == open.store);
        let mut equipment = Vec::new();
        if allows_any {
            for slot in 0..=slots::MAX_SLOT {
                let legal = self.check_equip(actor, item, slot).is_ok()
                    && !self.slot_locked(actor, slot)
                    && !self.worn_in_locked_slot(actor, item);
                if !legal && !cand_base_item.as_ref().is_some_and(|b| b.allows(slot)) {
                    continue;
                }
                let comparison = if legal || offered && self.check_fits(actor, item, slot).is_ok() {
                    Some(self.compare_equipment(actor, item, slot))
                } else {
                    None
                };
                equipment.push(EquipmentSlotOption {
                    slot,
                    legal,
                    comparison,
                });
            }
        }

        Some(ItemOptionsView {
            item,
            activation_power,
            raw_talent_category,
            use_category,
            legal_target_kinds,
            charges,
            stack_size,
            equipment,
        })
    }

    /// Integer comparison relative to currently equipped gear:
    /// positive if candidate is an upgrade, 0 if equal or incomparable, negative if downgrade.
    fn compare_equipment(
        &self,
        actor: cotoroid_protocol::EntityId,
        candidate: ItemId,
        slot: u8,
    ) -> i32 {
        let Some(cand_it) = self.item(candidate) else {
            return 0;
        };
        let Some(cand_base) = self.items.stat.table.get(cand_it.base_item) else {
            return 0;
        };
        let equipped_id = self.items.store.equipped(actor, slot);
        let equipped_it = equipped_id.and_then(|id| self.item(id));
        let equipped_base = equipped_it.and_then(|it| self.items.stat.table.get(it.base_item));

        // (v45) The main hand: the expected damage a round would deal with
        // each, the weapon's properties (upgrades) included, so an upgraded
        // or enchanted weapon rates above a plain one of the same base.
        if cand_base.is_weapon()
            && slot == slots::RIGHT_WEAPON
            && let Some(cand) = self.main_hand_worth(actor, Some(candidate))
            && let Some(held) = self.main_hand_worth(
                actor,
                equipped_id.filter(|_| equipped_base.is_some_and(|b| b.is_weapon())),
            )
        {
            return i32::try_from((cand - held).clamp(i64::from(i32::MIN), i64::from(i32::MAX)))
                .unwrap_or(0);
        }
        if cand_base.is_weapon() {
            let v = self.derived(actor).map(|d| d.values).unwrap_or_default();
            let cand_ability = weapon_ability_modifier(&v, cand_base.ranged);
            let cand_attack = v.base_attack_bonus + cand_ability + v.attack_effects;
            let cand_damage = cand_base.damage_halves();

            let (eq_attack, eq_damage) = if let Some(eq) = equipped_base
                && eq.is_weapon()
            {
                let eq_ability = weapon_ability_modifier(&v, eq.ranged);
                let eq_atk = v.base_attack_bonus + eq_ability + v.attack_effects;
                let eq_dmg = eq.damage_halves();
                (eq_atk, eq_dmg)
            } else {
                let eq_atk = v.base_attack_bonus + v.modifiers.str + v.attack_effects;
                (eq_atk, 0)
            };

            let attack_diff = cand_attack - eq_attack;
            if attack_diff != 0 {
                attack_diff
            } else {
                let cand_dmg = i32::try_from(cand_damage).unwrap_or(i32::MAX);
                let eq_dmg = i32::try_from(eq_damage).unwrap_or(i32::MAX);
                cand_dmg - eq_dmg
            }
        } else if slot == slots::BODY || slot == slots::CREATURE_ARMOUR {
            let Some(rules) = self.rules.as_ref() else {
                return 0;
            };
            let v = self.derived(actor).map(|d| d.values).unwrap_or_default();
            let cand_rules_base = u32::try_from(cand_it.base_item)
                .ok()
                .and_then(|b| rules.base_item(cotoroid_rules::BaseItemId(b)));
            let cand_ac = cand_rules_base.and_then(|r| r.base_ac).unwrap_or(0);
            let cand_dex_cap = cand_rules_base
                .and_then(|r| r.dex_cap())
                .map(|cap| cap + self.armour_dex_bonus(candidate));
            let cand_dex = match cand_dex_cap {
                Some(cap) => v.modifiers.dex.min(cap),
                None => v.modifiers.dex,
            };
            // What the item's own properties add counts too: a robe is worth its
            // defence bonus alone.
            let cand_eff_defense = cand_ac + cand_dex + self.worn_defence_bonus(candidate, slot);

            let eq_eff_defense = if let Some(eq_it) = equipped_it {
                let eq_rules_base = u32::try_from(eq_it.base_item)
                    .ok()
                    .and_then(|b| rules.base_item(cotoroid_rules::BaseItemId(b)));
                let eq_ac = eq_rules_base.and_then(|r| r.base_ac).unwrap_or(0);
                let eq_dex_cap = eq_rules_base
                    .and_then(|r| r.dex_cap())
                    .map(|cap| cap + equipped_id.map_or(0, |id| self.armour_dex_bonus(id)));
                let eq_dex = match eq_dex_cap {
                    Some(cap) => v.modifiers.dex.min(cap),
                    None => v.modifiers.dex,
                };
                eq_ac + eq_dex + equipped_id.map_or(0, |id| self.worn_defence_bonus(id, slot))
            } else {
                v.modifiers.dex
            };

            cand_eff_defense - eq_eff_defense
        } else {
            0
        }
    }

    /// Active conversation resource identity and current entry index, if active.
    #[must_use]
    pub fn dialogue_identity_view(&self) -> Option<DialogueIdentityView> {
        let s = self.script.as_deref()?;
        let c = s.dialogue.active.as_ref()?;
        Some(DialogueIdentityView {
            resref: c.dialogue.clone(),
            entry: c.entry,
            conversation_id: c.id,
        })
    }
}
