// SPDX-License-Identifier: GPL-3.0-or-later

//! The effect lists of an original save (ADR-0026 decision 7; ADR-0021,
//! whose report counted them until now).
//!
//! A saved creature struct (the player in the module IFO or `pifo.ifo`, and
//! every creature of the saved GIT), placeable and door carries an `EffectList`. Each entry is a
//! struct with the engine's own effect type (`Type`), a combined duration
//! and sub type (`SubType`: duration type in bits 0 to 2, sub type in bits 3
//! and 4), the time left (`Duration`, seconds), `SkipOnLoad`, `CreatorId`,
//! `SpellId` and an `IntList` of `Value` structs. The type numbers and the
//! integer layouts are the ones KotOR.js reads and writes (`GameEffectType`,
//! `GameEffectFactory.EffectFromStruct` and the `Effect*` routines of
//! `NWScriptDefK1.ts`; `docs/THIRD_PARTY.md`), the one reference that
//! reads saved effects.
//!
//! What is applied: the kinds of [`super::EffectKind`] with a temporary or
//! permanent duration type. Temporary ones expire `Duration` seconds after
//! the save starts (KotOR.js counts `Duration` down, so it is the time left);
//! temporary points are not added again (the saved hit points already hold
//! them). What is counted and not applied: `SkipOnLoad` entries, the
//! equipped and innate duration types (effects from items wait for item
//! properties), and every other type, by its number. The creator is not
//! restored (a saved object id is the original engine's) and is counted.
//!
//! Lasting looks (ADR-0026 amendment 60) are read on creatures, placeables and
//! doors: a visual effect and a beam, whose first `ObjectList` entry is the
//! saved id of the object it starts from. The original writes a beam twice
//! under one id, the second time as a visual effect with `SkipOnLoad` set.
//!
//! A save is untrusted input: nothing here panics.

use std::collections::BTreeMap;

use cotoroid_formats::gff::{Gff, Struct, Value};
use cotoroid_protocol::{EffectDuration, EntityId, EntityKind};

use super::{Effect, EffectKind, StateKind};
use crate::saveload::SaveLoadReport;
use crate::world::World;

/// What the save start did with saved effects, feats and skills.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SavedRulesReport {
    /// Creature structs read (the player and the saved GIT's creatures that
    /// became entities).
    pub creatures: usize,
    /// Saved effects applied, by constructor of the kind.
    pub effects_applied: BTreeMap<String, u64>,
    /// Saved effects not applied, by reason (also in the report's
    /// not-applied counts).
    pub effects_not_applied: BTreeMap<String, u64>,
    /// Applied effects whose saved creator could not be restored.
    pub creators_dropped: usize,
    /// Feats on the sheets that came from the save.
    pub feats: usize,
    /// Creatures with at least one skill rank.
    pub with_skill_ranks: usize,
    /// Experience of the player.
    pub player_experience: i32,
}

/// The engine's effect type numbers this loader reads (KotOR.js
/// `GameEffectType`).
mod types {
    pub(super) const SET_STATE: i64 = 0x08;
    pub(super) const ATTACK_INCREASE: i64 = 0x0A;
    pub(super) const ATTACK_DECREASE: i64 = 0x0B;
    pub(super) const DAMAGE_INCREASE: i64 = 0x0D;
    pub(super) const DAMAGE_DECREASE: i64 = 0x0E;
    pub(super) const TEMPORARY_HIT_POINTS: i64 = 0x0F;
    pub(super) const SAVING_THROW_INCREASE: i64 = 0x1A;
    pub(super) const SAVING_THROW_DECREASE: i64 = 0x1B;
    pub(super) const MOVEMENT_SPEED_INCREASE: i64 = 0x1C;
    pub(super) const MOVEMENT_SPEED_DECREASE: i64 = 0x1D;
    pub(super) const VISUAL: i64 = 0x1E;
    pub(super) const BEAM: i64 = 0x20;
    pub(super) const ABILITY_INCREASE: i64 = 0x24;
    pub(super) const ABILITY_DECREASE: i64 = 0x25;
    pub(super) const AC_INCREASE: i64 = 0x30;
    pub(super) const AC_DECREASE: i64 = 0x31;
    pub(super) const SKILL_INCREASE: i64 = 0x37;
    pub(super) const SKILL_DECREASE: i64 = 0x38;
    pub(super) const TEMPORARY_FORCE: i64 = 0x5B;
}

/// The set-state numbers (KotOR.js `GameEffectSetStateType`).
fn state_of(state: i32, cutscene: bool) -> Option<StateKind> {
    Some(match (state, cutscene) {
        (3, _) => StateKind::DroidStun,
        (4, false) => StateKind::Stunned,
        (4, true) => StateKind::CutSceneStunned,
        (5, false) => StateKind::Paralyze,
        (5, true) => StateKind::CutSceneParalyze,
        (6, _) => StateKind::Sleep,
        (8, false) => StateKind::Horrified,
        (8, true) => StateKind::CutSceneHorrified,
        _ => return None,
    })
}

fn ints(s: &Struct) -> Vec<i32> {
    s.get_list("IntList")
        .unwrap_or(&[])
        .iter()
        .map(|v| {
            v.get_integer("Value")
                .and_then(|x| i32::try_from(x).ok())
                .unwrap_or(0)
        })
        .collect()
}

/// The saved object ids, with the entities they became.
pub(crate) type SavedIds = BTreeMap<i64, EntityId>;

fn object_id(s: &Struct) -> Option<i64> {
    i64::try_from(s.get_integer("ObjectId")?).ok()
}

/// The beam of one saved entry (`[look, body part, miss]`; the place of the
/// miss flag is provisional: no save has one set). `None` when what it starts
/// from is not in the world.
fn beam_of(s: &Struct, ids: &SavedIds) -> Option<EffectKind> {
    let from = s.get_list("ObjectList")?.first()?.get_integer("Value")?;
    let v = ints(s);
    let a = |i: usize| v.get(i).copied().unwrap_or(0);
    Some(EffectKind::Beam {
        vfx: a(0),
        effector: *ids.get(&i64::try_from(from).ok()?)?,
        body_part: a(1),
        miss: a(2) != 0,
    })
}

/// The kind of one saved entry, `None` for a type this loader does not
/// read (a beam is [`beam_of`]'s).
fn kind_of(ty: i64, v: &[i32]) -> Option<EffectKind> {
    let a = |i: usize| v.get(i).copied().unwrap_or(0);
    Some(match ty {
        types::ATTACK_INCREASE => EffectKind::AttackIncrease {
            amount: a(0),
            modifier_type: a(1),
        },
        types::ATTACK_DECREASE => EffectKind::AttackDecrease {
            amount: a(0),
            modifier_type: a(1),
        },
        types::DAMAGE_INCREASE => EffectKind::DamageIncrease {
            bonus: a(0),
            damage_type: a(1),
        },
        types::DAMAGE_DECREASE => EffectKind::DamageDecrease {
            penalty: a(0),
            damage_type: a(1),
        },
        types::TEMPORARY_HIT_POINTS => EffectKind::TemporaryHitPoints {
            amount: a(0),
            remaining: a(0),
        },
        types::SAVING_THROW_INCREASE => EffectKind::SaveIncrease {
            amount: a(0),
            save: a(1),
            save_type: a(2),
        },
        types::SAVING_THROW_DECREASE => EffectKind::SaveDecrease {
            amount: a(0),
            save: a(1),
            save_type: a(2),
        },
        types::MOVEMENT_SPEED_INCREASE => EffectKind::SpeedIncrease {
            percent: super::kind::speed_increase_percent(a(0)),
        },
        types::MOVEMENT_SPEED_DECREASE => EffectKind::SpeedDecrease { percent: a(0) },
        types::ABILITY_INCREASE => EffectKind::AbilityIncrease {
            ability: a(0),
            amount: a(1),
        },
        types::ABILITY_DECREASE => EffectKind::AbilityDecrease {
            ability: a(0),
            amount: a(1),
        },
        types::AC_INCREASE => EffectKind::DefenceIncrease {
            modify_type: a(0),
            amount: a(1),
            damage_type: a(5),
        },
        types::AC_DECREASE => EffectKind::DefenceDecrease {
            modify_type: a(0),
            amount: a(1),
            damage_type: a(5),
        },
        types::SKILL_INCREASE => EffectKind::SkillIncrease {
            skill: a(0),
            amount: a(1),
        },
        types::SKILL_DECREASE => EffectKind::SkillDecrease {
            skill: a(0),
            amount: a(1),
        },
        types::TEMPORARY_FORCE => EffectKind::TemporaryForcePoints {
            amount: a(0),
            remaining: a(0),
        },
        types::VISUAL => EffectKind::Visual { vfx: a(0) },
        types::SET_STATE => EffectKind::State(state_of(a(0), a(1) != 0)?),
        _ => return None,
    })
}

fn float(s: &Struct, label: &str) -> Option<f32> {
    match s.get(label)? {
        Value::Float(v) if v.is_finite() => Some(*v),
        Value::Double(v) if v.is_finite() => Some(*v as f32),
        _ => None,
    }
}

fn skip(world_report: &mut SaveLoadReport, reason: &str) {
    world_report.skip(&format!("effects.{reason}"), 1);
    *world_report
        .rules
        .effects_not_applied
        .entry(reason.to_owned())
        .or_insert(0) += 1;
}

/// Applies the saved effects of one object struct to `id`: all that are read
/// to a creature, the lasting looks alone to a placeable or a door.
fn apply_one(world: &mut World, id: EntityId, s: &Struct, ids: &SavedIds, r: &mut SaveLoadReport) {
    // By kind, not by sheet: a creature may have none at this point.
    let creature = !world
        .entities
        .get(&id)
        .is_some_and(|e| matches!(e.kind, EntityKind::Placeable | EntityKind::Door));
    r.rules.creatures += usize::from(creature);
    if let Some(sheet) = world.sheet(id) {
        r.rules.feats += sheet.progression.feats.len();
        r.rules.with_skill_ranks += usize::from(sheet.progression.skills.iter().any(|v| *v > 0));
    }
    let now = world.tick().0;
    for entry in s.get_list("EffectList").unwrap_or(&[]) {
        if !creature
            && !matches!(
                entry
                    .get_integer("Type")
                    .and_then(|v| i64::try_from(v).ok()),
                Some(types::VISUAL | types::BEAM)
            )
        {
            r.skip("effects.not_a_creature", 1);
            continue;
        }
        if entry.get_integer("SkipOnLoad").is_some_and(|v| v != 0) {
            skip(r, "skip_on_load");
            continue;
        }
        let Some(ty) = entry
            .get_integer("Type")
            .and_then(|v| i64::try_from(v).ok())
        else {
            skip(r, "no_type");
            continue;
        };
        let combined = entry.get_integer("SubType").unwrap_or(0);
        let duration = match combined & 0x07 {
            1 => EffectDuration::Temporary,
            2 => EffectDuration::Permanent,
            0 => {
                skip(r, "instant");
                continue;
            }
            3 => {
                skip(r, "equipped");
                continue;
            }
            4 => {
                skip(r, "innate");
                continue;
            }
            _ => {
                skip(r, "unknown_duration_type");
                continue;
            }
        };
        let kind = if ty == types::BEAM {
            beam_of(entry, ids).ok_or_else(|| "beam_no_effector".to_owned())
        } else {
            kind_of(ty, &ints(entry)).ok_or_else(|| format!("type_{ty}"))
        };
        let kind = match kind {
            Ok(kind) => kind,
            Err(reason) => {
                skip(r, &reason);
                continue;
            }
        };
        let expires = (duration == EffectDuration::Temporary).then(|| {
            now.saturating_add(crate::script::delay_ticks_of(
                float(entry, "Duration").unwrap_or(0.0),
            ))
        });
        let creator_saved = entry
            .get_integer("CreatorId")
            .is_some_and(|v| v != 0x7F00_0000 && v != 0);
        if creator_saved {
            r.rules.creators_dropped += 1;
        }
        let sub_type = i32::try_from(combined & 0x18).unwrap_or(0);
        world.effects.next_id = world.effects.next_id.saturating_add(1);
        let effect = Effect {
            id: world.effects.next_id,
            kind,
            creator: None,
            spell_id: entry
                .get_integer("SpellId")
                .and_then(|v| i32::try_from(v).ok())
                .unwrap_or(-1),
            duration,
            expires,
            sub_type,
            link: None,
            source: None,
            applied: now,
            icon: None,
        };
        *r.rules
            .effects_applied
            .entry(kind.constructor().to_owned())
            .or_insert(0) += 1;
        world.effects.lists.entry(id).or_default().push(effect);
    }
}

/// The placeables or doors of the saved GIT with the entities they became. The
/// loader makes one entity of each, in the list's order; their `git_index` is
/// the content's, not the save's. Empty when the numbers differ: nothing is
/// put on an object that may be another one.
pub(crate) fn objects_of<'a>(
    world: &World,
    git: &'a Gff,
    kind: EntityKind,
    label: &str,
) -> Vec<(EntityId, &'a Struct)> {
    let saved = git.root.get_list(label).unwrap_or(&[]);
    let ids: Vec<EntityId> = world.module_view().map_or_else(Vec::new, |v| {
        v.entities
            .iter()
            .filter(|d| d.kind == kind)
            .map(|d| d.id)
            .collect()
    });
    if ids.len() == saved.len() {
        ids.into_iter().zip(saved).collect()
    } else {
        Vec::new()
    }
}

/// The lists of the saved GIT whose objects [`objects_of`] reads.
pub(crate) const OBJECT_LISTS: [(EntityKind, &str); 2] = [
    (EntityKind::Door, "Door List"),
    (EntityKind::Placeable, "Placeable List"),
];

/// The world's creatures with their places in the saved GIT's list.
pub(crate) fn saved_creatures(world: &World) -> Vec<(EntityId, usize)> {
    world.module_view().map_or_else(Vec::new, |v| {
        v.entities
            .iter()
            .filter(|d| d.kind == EntityKind::Creature)
            .filter_map(|d| Some((d.id, usize::try_from(d.git_index?).ok()?)))
            .collect()
    })
}

/// The entities the save's object ids name: the player, the creatures, the
/// doors and the placeables.
pub(crate) fn saved_ids(world: &World, saved_git: Option<&Gff>, player: &Struct) -> SavedIds {
    let mut out = SavedIds::new();
    if let Some(g) = saved_git {
        for (kind, label) in OBJECT_LISTS {
            for (id, s) in objects_of(world, g, kind, label) {
                out.extend(object_id(s).map(|saved| (saved, id)));
            }
        }
    }
    if let (Some(id), Some(saved)) = (world.player(), object_id(player)) {
        out.insert(saved, id);
    }
    let creatures = saved_git
        .and_then(|g| g.root.get_list("Creature List"))
        .unwrap_or(&[]);
    for (id, index) in saved_creatures(world) {
        if let Some(saved) = creatures.get(index).and_then(object_id) {
            out.insert(saved, id);
        }
    }
    out
}

/// Applies the saved effects of the player and of every saved creature
/// that became an entity (matched by its index in the saved GIT, as the hit
/// points are), the lasting looks of placeables and doors, and counts what is
/// not applied.
pub(crate) fn apply(
    world: &mut World,
    saved_git: Option<&Gff>,
    player: &Struct,
    r: &mut SaveLoadReport,
) {
    let mut objects = Vec::new();
    let mut read = vec!["Creature List"];
    if let Some(g) = saved_git {
        for (kind, label) in OBJECT_LISTS {
            let found = objects_of(world, g, kind, label);
            if !found.is_empty() {
                read.push(label);
                objects.extend(found);
            }
        }
    }
    let saved_ids = saved_ids(world, saved_git, player);
    let creatures = saved_git
        .and_then(|g| g.root.get_list("Creature List"))
        .unwrap_or(&[]);
    let targets = saved_creatures(world);
    if let Some(id) = world.player() {
        apply_one(world, id, player, &saved_ids, r);
        r.rules.player_experience = world.sheet(id).map_or(0, |s| s.progression.experience);
    }
    let mut used = vec![false; creatures.len()];
    for (id, index) in targets {
        if let Some(s) = creatures.get(index) {
            apply_one(world, id, s, &saved_ids, r);
            if let Some(u) = used.get_mut(index) {
                *u = true;
            }
        }
    }
    for (id, s) in objects {
        apply_one(world, id, s, &saved_ids, r);
    }
    // Effects of saved creatures that did not become entities, and of the
    // objects not read above, are counted.
    for (s, u) in creatures.iter().zip(&used) {
        if !*u {
            r.skip(
                "effects.creature_not_spawned",
                s.get_list("EffectList").map_or(0, <[Struct]>::len),
            );
        }
    }
    if let Some(g) = saved_git {
        for field in &g.root.fields {
            if read.contains(&field.label.as_str()) {
                continue;
            }
            if let Value::List(items) = &field.value {
                for s in items {
                    r.skip(
                        "effects.not_a_creature",
                        s.get_list("EffectList").map_or(0, <[Struct]>::len),
                    );
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_types_map_to_kinds_with_the_reference_layouts() {
        assert_eq!(
            kind_of(types::ABILITY_INCREASE, &[0, 2]),
            Some(EffectKind::AbilityIncrease {
                ability: 0,
                amount: 2
            })
        );
        assert_eq!(
            kind_of(types::AC_INCREASE, &[0, 3, 7, 0, 0, 8199]),
            Some(EffectKind::DefenceIncrease {
                amount: 3,
                modify_type: 0,
                damage_type: 8199
            })
        );
        assert_eq!(
            kind_of(types::SAVING_THROW_INCREASE, &[2, 1, 0]),
            Some(EffectKind::SaveIncrease {
                save: 1,
                amount: 2,
                save_type: 0
            })
        );
        assert_eq!(
            kind_of(types::SET_STATE, &[5, 1]),
            Some(EffectKind::State(StateKind::CutSceneParalyze))
        );
        assert_eq!(kind_of(types::SET_STATE, &[1]), None);
        assert_eq!(
            kind_of(types::VISUAL, &[100]),
            Some(EffectKind::Visual { vfx: 100 })
        );
        assert_eq!(kind_of(0x02, &[100]), None);
        assert_eq!(
            kind_of(types::SKILL_DECREASE, &[]),
            Some(EffectKind::SkillDecrease {
                skill: 0,
                amount: 0
            })
        );
    }
}
