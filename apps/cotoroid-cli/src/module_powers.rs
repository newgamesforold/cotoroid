// SPDX-License-Identifier: GPL-3.0-or-later

//! The Force power report of a `module run` (ADR-0028, `specs/powers.md`):
//! one line per cast fact with `--power-trace`, and the power counters with
//! `--combat-trace` or `--power-trace`.
//!
//! Output is entity ids, `spells.2da` rows, ticks, Force points, effect
//! constructors and script resrefs; never text from the files.

use std::collections::BTreeMap;
use std::fmt::Display;
use std::fmt::Write as _;

use cotoroid_core::World;
use cotoroid_core::powers::failure_name;
use cotoroid_protocol::{CoreEvent, Position, ScriptSource};

fn join<K: Display>(m: &BTreeMap<K, u64>) -> String {
    if m.is_empty() {
        "none".to_owned()
    } else {
        m.iter()
            .map(|(k, v)| format!("{k} {v}"))
            .collect::<Vec<_>>()
            .join(", ")
    }
}

fn aim(target: Option<cotoroid_protocol::EntityId>, location: Option<Position>) -> String {
    match (target, location) {
        (Some(t), _) => format!("#{}", t.index),
        (None, Some(p)) => format!("({},{},{})", p.x_mm, p.y_mm, p.z_mm),
        (None, None) => "-".to_owned(),
    }
}

/// One line per cast fact of the run.
#[must_use]
pub fn render_trace(events: &[CoreEvent]) -> String {
    let mut out = String::new();
    for e in events {
        match e {
            CoreEvent::CastStarted {
                tick,
                action,
                caster,
                spell,
                target,
                location,
                cost,
                impact_tick,
                end_tick,
                ..
            } => {
                let _ = writeln!(
                    out,
                    "power: tick {} action {} #{} casts {} at {} cost {} impact {} end {}",
                    tick.0,
                    action.0,
                    caster.index,
                    spell,
                    aim(*target, *location),
                    cost,
                    impact_tick.0,
                    end_tick.0
                );
            }
            CoreEvent::CastCompleted {
                tick,
                action,
                caster,
                spell,
                spent,
                force_points,
                impact_ran,
                ..
            } => {
                let _ = writeln!(
                    out,
                    "power: tick {} action {} #{} power {} took effect: spent {} left {} impact script {}",
                    tick.0,
                    action.0,
                    caster.index,
                    spell,
                    spent,
                    force_points,
                    if *impact_ran { "ran" } else { "none" }
                );
            }
            CoreEvent::CastFailed {
                tick,
                action,
                caster,
                spell,
                reason,
            } => {
                let _ = writeln!(
                    out,
                    "power: tick {} action {} #{} power {} failed {} ({reason:?})",
                    tick.0,
                    action.0,
                    caster.index,
                    spell,
                    failure_name(*reason)
                );
            }
            CoreEvent::EffectApplied {
                tick,
                target,
                kind,
                values,
                creator,
                spell,
                ..
            } if *spell >= 0 => {
                let _ = writeln!(
                    out,
                    "power: tick {} effect {kind:?} {values:?} of power {spell} on #{} by {}",
                    tick.0,
                    target.index,
                    creator.map_or_else(|| "-".to_owned(), |c| format!("#{}", c.index))
                );
            }
            _ => {}
        }
    }
    out
}

/// What the impact scripts of the run did, from the event stream: the
/// effects applied and the saving throws rolled between a cast taking effect
/// and its impact script's end.
fn impact_facts(events: &[CoreEvent]) -> (BTreeMap<String, u64>, BTreeMap<String, u64>) {
    let mut effects = BTreeMap::new();
    let mut saves = BTreeMap::new();
    let mut inside = false;
    for e in events {
        match e {
            CoreEvent::CastCompleted { impact_ran, .. } => inside = *impact_ran,
            CoreEvent::ScriptRan {
                source: ScriptSource::Spell(_),
                ..
            } => inside = false,
            CoreEvent::EffectApplied { kind, .. } if inside => {
                *effects.entry(format!("{kind:?}")).or_insert(0) += 1;
            }
            CoreEvent::SavingThrowRolled { save, result, .. } if inside => {
                *saves.entry(format!("{save:?}:{result:?}")).or_insert(0) += 1;
            }
            _ => {}
        }
    }
    (effects, saves)
}

/// The power counters of a world, as numbers.
#[must_use]
pub fn render_stats(world: &World, events: &[CoreEvent]) -> String {
    let s = world.power_stats();
    let (effects, saves) = impact_facts(events);
    let by_caster: BTreeMap<String, u64> = s
        .points_by_caster
        .iter()
        .map(|(k, v)| (format!("#{}", k.index), u64::try_from(*v).unwrap_or(0)))
        .collect();
    format!(
        "powers: casts queued [{}], refused [{}], started by power [{}], took effect by power [{}], failed [{}]; force points spent {} [{}]; impact scripts run [{}], powers without one [{}]; fake casts {}; steers waited {}; unaffordable powers skipped by talent searches {}; spell-cast-at signalled {} (hooks run {}); marked unsuccessful {}\n\
         powers: impact effects applied [{}] (events [{}]); impact saving throws [{}]; resist checks {} (none resisted), link-immunity checks {} (none immune), feedback texts {}\n",
        join(&s.queued),
        join(&s.refused),
        join(&s.started),
        join(&s.completed),
        join(&s.failed),
        s.points_spent,
        join(&by_caster),
        join(&s.impact_scripts),
        join(&s.impact_missing),
        s.fake,
        s.steers_suppressed,
        s.unaffordable_skipped,
        s.cast_at_signalled,
        s.cast_at_fired,
        s.marked_unsuccessful,
        join(&s.impact_effects),
        join(&effects),
        join(&saves),
        s.resist_checks,
        s.immunity_checks,
        s.feedback_texts,
    )
}
