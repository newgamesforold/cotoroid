// SPDX-License-Identifier: GPL-3.0-or-later

//! `module run ... --attack TICK:ATTACKER:TARGET[:append] [--combat-trace]`
//! (ADR-0022, `specs/combat.md`).
//!
//! Output is entity ids, template resrefs, faction ids, numbers (rolls,
//! modifiers, defences, damage, hit points), ticks and hook names; never
//! text from the files.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use anyhow::{Context, bail};
use cotoroid_core::combat::{end_name, hook_name};
use cotoroid_core::{Hostility, ScheduledCommand, World, hostility};
use cotoroid_protocol::{
    CommandId, CommandOutcome, CoreCommand, CoreEvent, DamageCause, DamagePrevented, DeathCause,
    EntityId, EntityKind, Modifier, ModifierSource, ModuleView, QueueMode, ScriptObject,
    ScriptOutcome, ScriptSource, WeaponSource,
};

use crate::module_deferred::Pending;

/// Parses `TICK:ATTACKER:TARGET[:append]` into an `Attack` (`Replace`
/// unless `:append`). ATTACKER and TARGET are `#N` / `N` (an entity index)
/// or a tag. A word that names no entity of the loaded module waits for
/// its tick (`Pending`). The id is given later (`number_commands`).
///
/// # Errors
///
/// A malformed word.
pub fn parse_attack(
    text: &str,
    view: &ModuleView,
    pending: &mut Pending,
) -> anyhow::Result<ScheduledCommand> {
    let mut parts = text.split(':');
    let (Some(tick), Some(actor), Some(target)) = (parts.next(), parts.next(), parts.next()) else {
        bail!("expected TICK:ATTACKER:TARGET[:append], got `{text}`");
    };
    let queue = match parts.next() {
        None => QueueMode::Replace,
        Some(m) if m.eq_ignore_ascii_case("append") => QueueMode::Append,
        Some(m) if m.eq_ignore_ascii_case("replace") => QueueMode::Replace,
        Some(m) => bail!("`{m}` is not append or replace"),
    };
    if parts.next().is_some() {
        bail!("expected TICK:ATTACKER:TARGET[:append], got `{text}`");
    }
    let tick: u64 = tick
        .trim()
        .parse()
        .with_context(|| format!("`{tick}` is not a tick number"))?;
    Ok(ScheduledCommand {
        tick,
        id: CommandId(0),
        command: CoreCommand::Attack {
            actor: pending.entity(view, actor)?,
            target: pending.entity(view, target)?,
            queue,
        },
    })
}

/// The player's attacks of a script as headless Godot words
/// (`--attack=TICK:INDEX[:append]`, INDEX the target's descriptor index;
/// the Godot adapter attacks with the leader only).
#[must_use]
pub fn attack_words(script: &[ScheduledCommand], view: &ModuleView) -> String {
    script
        .iter()
        .filter_map(|c| match &c.command {
            CoreCommand::Attack {
                actor,
                target,
                queue,
            } if *actor == view.player => {
                let index = view.entities.iter().position(|d| d.id == *target)?;
                let suffix = if *queue == QueueMode::Append {
                    ":append"
                } else {
                    ""
                };
                Some(format!("{}:{index}{suffix}", c.tick))
            }
            _ => None,
        })
        .collect::<Vec<_>>()
        .join(" ")
}

const fn hostility_name(h: Hostility) -> &'static str {
    match h {
        Hostility::Hostile => "hostile",
        Hostility::Neutral => "neutral",
        Hostility::Friendly => "friendly",
    }
}

/// One line per creature: entity id, template, faction id, hit points,
/// flags, hostility to the player and the player's default action on it
/// (to pick a hostile and a friendly target from content).
#[must_use]
pub fn render_creatures(world: &World) -> String {
    let Some(view) = world.module_view() else {
        return "combat: no module\n".into();
    };
    let player = view.player;
    let mut out = String::new();
    let mut by: BTreeMap<&str, usize> = BTreeMap::new();
    for d in view
        .entities
        .iter()
        .filter(|d| d.kind == EntityKind::Creature)
    {
        let Some(s) = world.sheet(d.id) else {
            continue;
        };
        let h = hostility(world, player, d.id);
        *by.entry(hostility_name(h)).or_insert(0) += 1;
        let action = match world.default_action(player, d.id) {
            Ok(a) => cotoroid_core::interact::action_name(a).to_owned(),
            Err(r) => format!("none:{}", cotoroid_core::control::reject_name(r)),
        };
        let _ = writeln!(
            out,
            "combat: creature #{} template {} faction {} hp {}/{} plot {} min1hp {} {} action {action} classes {} at {} mm",
            d.id.index,
            d.template.as_deref().unwrap_or("-"),
            s.faction,
            s.hit_points,
            world.max_vitality(d.id).map_or(s.max_hit_points, |v| v.0),
            u8::from(s.plot),
            u8::from(s.min_one_hp),
            hostility_name(h),
            s.classes
                .iter()
                .map(|c| format!("{}:{}", c.class, c.level))
                .collect::<Vec<_>>()
                .join(","),
            world.placement(d.id).map_or_else(
                || "-".to_owned(),
                |(p, _)| format!("{},{},{}", p.x_mm, p.y_mm, p.z_mm)
            )
        );
    }
    let _ = writeln!(
        out,
        "combat: creatures by hostility to the player: {}",
        if by.is_empty() {
            "none".to_owned()
        } else {
            by.iter()
                .map(|(k, v)| format!("{k} {v}"))
                .collect::<Vec<_>>()
                .join(", ")
        }
    );
    out
}

const fn source_name(s: ModifierSource) -> &'static str {
    match s {
        ModifierSource::BaseAttackBonus => "bab",
        ModifierSource::Strength => "str",
        ModifierSource::Dexterity => "dex",
        ModifierSource::DefenceBase => "base",
        ModifierSource::ClassDefence => "class",
        ModifierSource::ClassSave => "save",
        ModifierSource::Constitution => "con",
        ModifierSource::Wisdom => "wis",
        ModifierSource::TemplateBonus => "template",
        ModifierSource::Effect => "effect",
        ModifierSource::Armour => "armour",
        ModifierSource::NaturalArmour => "natural",
        _ => "other",
    }
}

fn modifiers(m: &[Modifier]) -> String {
    m.iter()
        .map(|m| format!("{}{:+}", source_name(m.source), m.value))
        .collect::<Vec<_>>()
        .join(" ")
}

fn weapon_name(w: WeaponSource) -> String {
    match w {
        WeaponSource::Unarmed => "unarmed".into(),
        WeaponSource::CreatureWeapon => "creature_weapon".into(),
        WeaponSource::Item { base_item } => format!("item:{base_item}"),
        WeaponSource::Test => "test".into(),
        _ => "other".into(),
    }
}

fn combat_hook(source: ScriptSource) -> Option<&'static str> {
    match source {
        ScriptSource::Hook(h) => match hook_name(h) {
            "other" => None,
            n => Some(n),
        },
        _ => None,
    }
}

/// One line per combat fact, as numbers: the results of the script's
/// `Attack` commands, every resolved attack (roll, modifiers, defence,
/// threat, confirmation, damage dice), damage, deaths, round ends, attack
/// ends, suppressed steers and the runs of the combat hooks.
#[must_use]
pub fn render_trace(events: &[CoreEvent], script: &[ScheduledCommand]) -> String {
    let attacks: BTreeMap<CommandId, (EntityId, EntityId)> = script
        .iter()
        .filter_map(|c| match &c.command {
            CoreCommand::Attack { actor, target, .. } => Some((c.id, (*actor, *target))),
            _ => None,
        })
        .collect();
    let mut out = String::new();
    for e in events {
        match e {
            CoreEvent::CommandResult { tick, id, outcome } => {
                let Some((actor, target)) = attacks.get(id) else {
                    continue;
                };
                let what = match outcome {
                    CommandOutcome::Accepted { action: Some(a) } => {
                        format!("accepted action {}", a.0)
                    }
                    CommandOutcome::Rejected(r) => {
                        format!("rejected {}", cotoroid_core::control::reject_name(*r))
                    }
                    _ => "other".to_owned(),
                };
                let _ = writeln!(
                    out,
                    "combat: tick {} command {} #{} -> #{} {what}",
                    tick.0, id.0, actor.index, target.index
                );
            }
            CoreEvent::AttackResolved {
                tick,
                action,
                attacker,
                target,
                round,
                roll,
                bonus,
                bonus_modifiers,
                defence,
                defence_modifiers,
                hit,
                threat,
                confirm_roll,
                critical,
                damage,
                weapon,
                hit_tick,
                round_end,
                ..
            } => {
                let damage = damage.as_ref().map_or_else(
                    || "-".to_owned(),
                    |d| {
                        format!(
                            "{}d{} {:?} {} x{} = {} type {}",
                            d.dice.len(),
                            d.sides,
                            d.dice,
                            modifiers(&d.modifiers),
                            d.multiplier,
                            d.total,
                            d.damage_type
                        )
                    },
                );
                let _ = writeln!(
                    out,
                    "combat: tick {} action {} #{} -> #{} round {round} d20 {roll} bonus {bonus} [{}] defence {defence} [{}] {} threat {} confirm {} critical {} damage {damage} weapon {} hit at {} round ends {}",
                    tick.0,
                    action.0,
                    attacker.index,
                    target.index,
                    modifiers(bonus_modifiers),
                    modifiers(defence_modifiers),
                    if *hit { "hit" } else { "miss" },
                    u8::from(*threat),
                    confirm_roll.map_or_else(|| "-".to_owned(), |c| c.to_string()),
                    u8::from(*critical),
                    weapon_name(*weapon),
                    hit_tick.0,
                    round_end.0
                );
            }
            CoreEvent::CombatRoundVisual {
                tick,
                action,
                attacker,
                target,
                round,
                attacker_wield,
                defender_wield,
                attack_clip,
                attack_ticks,
                hit_tick,
                reaction,
                skipped_reaction_reason,
                paired,
            } => {
                let rx_str = reaction.as_ref().map_or_else(
                    || {
                        skipped_reaction_reason.map_or("none", |r| match r {
                            cotoroid_protocol::ReactionSkippedReason::Dead => "skipped(dead)",
                            cotoroid_protocol::ReactionSkippedReason::Staged => "skipped(staged)",
                            cotoroid_protocol::ReactionSkippedReason::BusyCasting => {
                                "skipped(busy_casting)"
                            }
                            cotoroid_protocol::ReactionSkippedReason::BusyAttacking => {
                                "skipped(busy_attacking)"
                            }
                            cotoroid_protocol::ReactionSkippedReason::BusyMoving => {
                                "skipped(busy_moving)"
                            }
                            cotoroid_protocol::ReactionSkippedReason::BusyAnimating => {
                                "skipped(busy_animating)"
                            }
                            cotoroid_protocol::ReactionSkippedReason::BusyReactionActive => {
                                "skipped(busy_reaction_active)"
                            }
                            cotoroid_protocol::ReactionSkippedReason::MissingMapping => {
                                "skipped(missing_mapping)"
                            }
                            cotoroid_protocol::ReactionSkippedReason::MissingClip => {
                                "skipped(missing_clip)"
                            }
                            _ => "skipped(other)",
                        })
                    },
                    |r| r.clip.as_str(),
                );
                let _ = writeln!(
                    out,
                    "combat-anim: tick {} action {} #{} -> #{} round {round} wields {attacker_wield}->{defender_wield} attack {attack_clip} ({attack_ticks}t, hit {}) rx {rx_str} paired {paired}",
                    tick.0, action.0, attacker.index, target.index, hit_tick.0,
                );
            }
            CoreEvent::Damaged {
                tick,
                target,
                source,
                cause,
                amount,
                damage_type,
                applied,
                prevented,
                hit_points,
            } => {
                let _ = writeln!(
                    out,
                    "combat: tick {} damage #{} by {} {} amount {amount} type {damage_type} applied {applied}{} hp {hit_points}",
                    tick.0,
                    target.index,
                    source.map_or_else(|| "-".to_owned(), |s| format!("#{}", s.index)),
                    match cause {
                        DamageCause::Attack(a) => format!("attack {}", a.0),
                        _ => "effect".to_owned(),
                    },
                    match prevented {
                        Some(DamagePrevented::Plot) => " prevented plot",
                        Some(DamagePrevented::MinOneHp) => " prevented min1hp",
                        _ => "",
                    }
                );
            }
            CoreEvent::Died {
                tick,
                entity,
                killer,
                cause,
            } => {
                let _ = writeln!(
                    out,
                    "combat: tick {} died #{} killer {} cause {}",
                    tick.0,
                    entity.index,
                    killer.map_or_else(|| "-".to_owned(), |k| format!("#{}", k.index)),
                    if *cause == DeathCause::Damage {
                        "damage"
                    } else {
                        "effect"
                    }
                );
            }
            CoreEvent::CombatRoundEnded {
                tick,
                action,
                actor,
                target,
                round,
            } => {
                let _ = writeln!(
                    out,
                    "combat: tick {} round {round} of action {} #{} -> #{} ended",
                    tick.0, action.0, actor.index, target.index
                );
            }
            CoreEvent::AttackEnded {
                tick,
                action,
                actor,
                target,
                rounds,
                reason,
            } => {
                let _ = writeln!(
                    out,
                    "combat: tick {} action {} #{} -> #{} ended {} after {rounds} rounds",
                    tick.0,
                    action.0,
                    actor.index,
                    target.index,
                    end_name(*reason)
                );
            }
            CoreEvent::SteerSuppressed { tick, actor, until } => {
                let _ = writeln!(
                    out,
                    "combat: tick {} steer of #{} waits until tick {}",
                    tick.0, actor.index, until.0
                );
            }
            CoreEvent::ScriptRan {
                tick,
                script,
                caller,
                source,
                outcome,
                instructions,
            } => {
                if let (Some(hook), ScriptObject::Entity(id)) = (combat_hook(*source), caller) {
                    let ok = matches!(outcome, ScriptOutcome::Completed);
                    let _ = writeln!(
                        out,
                        "combat: tick {} hook {hook} script {script} on #{} {} ({instructions} instructions)",
                        tick.0,
                        id.index,
                        if ok { "completed" } else { "did not complete" }
                    );
                }
            }
            _ => {}
        }
    }
    out
}

/// The combat counters of a run.
#[must_use]
pub fn render_stats(world: &World) -> String {
    let s = world.combat_stats();
    let join = |m: &BTreeMap<String, u64>| {
        if m.is_empty() {
            "none".to_owned()
        } else {
            m.iter()
                .map(|(k, v)| format!("{k} {v}"))
                .collect::<Vec<_>>()
                .join(", ")
        }
    };
    format!(
        "combat: attacks queued {}, rounds {}, hits {}, criticals {}, misses {}, ends [{}], damage events {} (hp lost {}), prevented [{}], deaths {} (in a conversation {}), hooks [{}], hit tick from the model's event {}, attack animation unavailable {}, rules unavailable {}, script attacks refused {}, passive {}, effects applied [{}], effects not built [{}], dice drawn {}, attack-variant draws {}, reactions [{}], paired rounds {}, duel phase waits {}\n",
        s.queued,
        s.rounds,
        s.hits,
        s.criticals,
        s.misses,
        join(&s.ends),
        s.damage_events,
        s.damage_applied,
        join(&s.prevented),
        s.deaths,
        s.deaths_in_conversation,
        join(&s.hooks),
        s.hit_from_event,
        s.animation_unavailable,
        s.rules_unavailable,
        s.script_attacks_refused,
        s.passive_attacks,
        join(&s.effects_applied),
        join(&s.effects_unmodelled),
        world.combat_draws(),
        world.attack_variant_draws(),
        join(&s.reactions),
        s.paired_rounds,
        s.duel_phase_waits
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use cotoroid_core::load_module;
    use cotoroid_core::synthetic::{self, SYNTHETIC_MODULE};

    #[test]
    fn attack_words_parse_and_print_for_godot() {
        let m = synthetic::manager().expect("synthetic");
        let l = load_module(&m, SYNTHETIC_MODULE, 0).expect("module");
        let view = l.world.module_view().expect("view");
        let mut pending = Pending::default();
        let a = parse_attack("12:#0:#1", view, &mut pending).expect("indices");
        let b = parse_attack("13:0:syn_creature:append", view, &mut pending).expect("tag");
        let c = parse_attack("14:#1:#0", view, &mut pending).expect("creature attacks");
        assert!(pending.is_empty());
        assert!(matches!(
            b.command,
            CoreCommand::Attack {
                target,
                queue: QueueMode::Append,
                ..
            } if target == EntityId::new(1, 0)
        ));
        assert_eq!(attack_words(&[a, b, c], view), "12:1 13:1:append");
        assert!(parse_attack("x:#0:#1", view, &mut pending).is_err());
        assert!(parse_attack("1:#0", view, &mut pending).is_err());
        assert!(parse_attack("1:#0:#1:sideways", view, &mut pending).is_err());
        assert!(parse_attack("1:#0:#abc", view, &mut pending).is_err());
        assert!(parse_attack("1:#0:", view, &mut pending).is_err());
        assert!(pending.is_empty());
        // A target that names nothing in the load waits for its tick: the
        // Godot words skip it.
        let d = parse_attack("15:#0:#999", view, &mut pending).expect("deferred");
        assert_eq!(attack_words(&[d], view), "");
        assert!(!pending.is_empty());
        let creatures = render_creatures(&l.world);
        assert!(
            creatures.contains("creature #1 template syn_c faction 0"),
            "{creatures}"
        );
        assert!(creatures.contains("neutral 1"), "{creatures}");
        assert!(render_stats(&l.world).starts_with("combat: attacks queued 0"));
    }
}
