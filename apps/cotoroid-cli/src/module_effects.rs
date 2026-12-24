// SPDX-License-Identifier: GPL-3.0-or-later

//! `module run ... --effects-report` (ADR-0026, `specs/effects.md`):
//! effects applied per kind and duration, removed per reason, constructors
//! not applied, saving throws, experience, feats and skills, and the derived
//! view of the player.
//!
//! Output is counts, entity ids, routine and constructor names and numbers;
//! never text from the files.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use cotoroid_core::World;
use cotoroid_protocol::{CoreEvent, EffectDuration, EntityId};

fn join<K: std::fmt::Display>(map: &BTreeMap<K, u64>) -> String {
    if map.is_empty() {
        "none".to_owned()
    } else {
        map.iter()
            .map(|(k, v)| format!("{k} {v}"))
            .collect::<Vec<_>>()
            .join(", ")
    }
}

/// The derived view of one creature as one line of numbers.
#[must_use]
pub fn render_derived(world: &World, id: EntityId) -> String {
    let Some(d) = world.derived(id) else {
        return format!("derived: #{} has no sheet\n", id.index);
    };
    let v = &d.values;
    let a = v.abilities;
    let m = v.modifiers;
    format!(
        "derived: #{} abilities {},{},{},{},{},{} (modifiers {:+},{:+},{:+},{:+},{:+},{:+}) bab {} attack effects {:+} damage effects {:+} defence {} (base {} dex {:+} class {:+} armour {:+} natural {:+} effects {:+}) saves fort {} reflex {} will {} skills [{}] max hp {} temporary hp {} speed {}% helpless {} feats {} armour row {}{}\n",
        id.index,
        a.str,
        a.dex,
        a.con,
        a.int,
        a.wis,
        a.cha,
        m.str,
        m.dex,
        m.con,
        m.int,
        m.wis,
        m.cha,
        v.base_attack_bonus,
        v.attack_effects,
        v.damage_effects,
        v.defence.total(),
        v.defence.base,
        v.defence.dexterity,
        v.defence.class,
        v.defence.armour,
        v.defence.natural,
        v.defence.effects,
        v.fortitude.total(),
        v.reflex.total(),
        v.will.total(),
        v.skills
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(","),
        d.max_hit_points,
        d.temporary_hit_points,
        d.speed_percent,
        u8::from(d.helpless),
        d.feats,
        d.armour.map_or_else(|| "-".to_owned(), |r| r.to_string()),
        if v.incomplete {
            " (rules incomplete)"
        } else {
            ""
        },
    )
}

/// The effect, saving-throw and experience report of a run.
#[must_use]
pub fn render_run(world: &World, events: &[CoreEvent]) -> String {
    let s = world.effect_stats();
    let mut out = String::new();
    let mut kinds: BTreeMap<String, u64> = BTreeMap::new();
    let mut targets: BTreeMap<u32, u64> = BTreeMap::new();
    let mut xp_by: BTreeMap<u32, i64> = BTreeMap::new();
    let mut saves = 0u64;
    for e in events {
        match e {
            CoreEvent::EffectApplied {
                kind,
                duration,
                target,
                ..
            } => {
                let d = match duration {
                    EffectDuration::Instant => "instant",
                    EffectDuration::Temporary => "temporary",
                    EffectDuration::Permanent => "permanent",
                };
                *kinds.entry(format!("{kind:?}/{d}")).or_insert(0) += 1;
                *targets.entry(target.index).or_insert(0) += 1;
            }
            CoreEvent::ExperienceChanged {
                creature, change, ..
            } => {
                *xp_by.entry(creature.index).or_insert(0) += i64::from(*change);
            }
            CoreEvent::SavingThrowRolled { .. } => saves += 1,
            _ => {}
        }
    }
    let _ = writeln!(
        out,
        "effects: applied by constructor [{}]; by kind and duration [{}]; by target [{}]",
        join(&s.applied),
        join(&kinds),
        join(&targets)
    );
    let _ = writeln!(
        out,
        "effects: not applied [{}]; removed [{}]; instant kinds given a duration {}, heal on the dead {}, resurrection of the living {}, dice damage bonuses {}, unmatched removals {}",
        join(&s.not_applied),
        join(&s.removed),
        s.instant_with_duration,
        s.heal_on_dead,
        s.resurrect_living,
        s.damage_bonus_dice,
        s.remove_unmatched
    );
    let on: usize = world
        .module_view()
        .map(|v| {
            v.entities
                .iter()
                .map(|d| world.effects_of(d.id).len())
                .sum()
        })
        .unwrap_or(0);
    let _ = writeln!(out, "effects: kept at the end {on}");
    let _ = writeln!(
        out,
        "saving throws: {saves} rolled [{}]; reflex-adjusted damage calls {}",
        join(&s.saves),
        s.reflex_adjusted
    );
    let player = world.module_view().map(|v| v.player);
    let _ = writeln!(
        out,
        "experience: GiveXPToCreature calls {}, given {} (to the player {}), SetXP calls {}, not a creature {}, changes that left a level pending {}; by creature [{}]; player experience at the end {}",
        s.xp_calls,
        s.xp_given,
        s.xp_to_player,
        s.xp_set_calls,
        s.xp_no_creature,
        s.levels_pending,
        if xp_by.is_empty() {
            "none".to_owned()
        } else {
            xp_by
                .iter()
                .map(|(k, v)| format!("#{k} {v}"))
                .collect::<Vec<_>>()
                .join(", ")
        },
        player
            .and_then(|p| world.sheet(p))
            .map_or(0, |s| s.progression.experience)
    );
    // Feats and skills on the sheets.
    let mut with_feats = 0usize;
    let mut feats = 0usize;
    let mut distinct: BTreeMap<i32, u64> = BTreeMap::new();
    let mut with_ranks = 0usize;
    let mut sheets = 0usize;
    for (_, sheet) in world.creature_sheets() {
        sheets += 1;
        let p = &sheet.progression;
        if !p.feats.is_empty() {
            with_feats += 1;
        }
        feats += p.feats.len();
        for f in &p.feats {
            *distinct.entry(*f).or_insert(0) += 1;
        }
        if p.skills.iter().any(|r| *r > 0) {
            with_ranks += 1;
        }
    }
    let _ = writeln!(
        out,
        "feats: {sheets} sheets, {with_feats} with feats, {feats} feats held, {} distinct; none changes the derived view (no feat.2da column states a bonus); sheets with skill ranks {with_ranks}",
        distinct.len()
    );
    if let Some(p) = player {
        out.push_str(&render_derived(world, p));
    }
    out
}
