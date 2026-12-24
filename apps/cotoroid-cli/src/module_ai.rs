// SPDX-License-Identifier: GPL-3.0-or-later

//! The AI counters of a `module run` (ADR-0022 amendment 1,
//! `specs/combat.md` section 11): which talent, style, shout and state
//! routines the content's combat scripts reached, as numbers.

use std::collections::BTreeMap;
use std::fmt::Display;

use cotoroid_core::World;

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

/// The AI counters of a world, two lines.
#[must_use]
pub fn render_stats(world: &World) -> String {
    let s = world.ai_stats();
    let known = world.ai_state().known.len();
    let feats: usize = world.ai_state().known.values().map(|k| k.feats.len()).sum();
    let spells: usize = world
        .ai_state()
        .known
        .values()
        .map(|k| k.spells.len())
        .sum();
    format!(
        "ai: creatures with talents {known} (feats {feats}, powers {spells}); talent searches {} (found {}, creature without talents {}, inclusion ignored {}, rules unavailable {}), categories asked [{}]; has talent {}/{} yes, has spell {}/{} yes; talent uses [{}], feat modes not modelled [{}], powers refused [{}]\n\
         ai: styles calls {}, current action [{}], user actions pending {}/{} yes, debilitated calls {}, names {}/{} found, cancel combat {}, listen calls {}; spoken [{}], heard by pattern [{}], unheard {}, spoken by volume [{}], heard in a conversation {}, dropped at a conversation start {}\n",
        s.searches,
        s.searches_found,
        s.searches_without_talents,
        s.inclusion_ignored,
        s.rules_unavailable,
        join(&s.categories_requested),
        s.has_talent_yes,
        s.has_talent_calls,
        s.has_spell_yes,
        s.has_spell_calls,
        join(&s.talent_uses),
        join(&s.feat_modes_unmodelled),
        join(&s.spells_refused),
        s.style_calls,
        join(&s.current_action),
        s.user_actions_yes,
        s.user_actions_calls,
        s.debilitated_calls,
        s.name_found,
        s.name_calls,
        s.cancel_combat_calls,
        s.listen_calls,
        join(&s.spoken),
        join(&s.heard),
        s.unheard,
        join(&s.spoken_by_volume),
        s.heard_in_conversation,
        s.dropped_at_conversation,
    ) + &render_tactics(s)
        + &render_phase5(s)
}

/// The party tactician's counters (ADR-0056), one line; nothing while all
/// are zero (always, under Classic).
fn render_tactics(s: &cotoroid_core::ai::AiStats) -> String {
    let all = [
        ("kept", s.tactics_kept),
        ("changed", s.tactics_changed),
        ("talents chosen", s.tactics_talents_chosen),
        ("talents refused", s.tactics_talents_refused),
        ("attacks replaced", s.tactics_attacks_replaced),
        ("probe runs", s.tactics_probe_runs),
        ("heals", s.tactics_heals),
        ("buffs", s.tactics_buffs),
        ("retargets", s.tactics_retargets),
        ("joins", s.tactics_joins),
        ("rest heals", s.tactics_rest_heals),
        ("mine detours", s.tactics_mine_detours),
        ("mine kept", s.tactics_mine_kept),
        ("retreats", s.tactics_retreats),
        ("retreats blocked", s.tactics_retreats_blocked),
        ("self heals", s.tactics_self_heals),
        ("resumes", s.tactics_resumes),
        ("friendly fire refused", s.tactics_friendly_fire_refused),
        ("grenades withheld", s.tactics_grenades_withheld),
        ("leader talents withheld", s.tactics_leader_talents_withheld),
    ];
    if all.iter().all(|(_, v)| *v == 0) {
        return String::new();
    }
    let parts: Vec<String> = all.iter().map(|(k, v)| format!("{k} {v}")).collect();
    format!("ai: party tactics {}\n", parts.join(", "))
}

/// (ADR-0056 decision 13) The stance and enemy tactician counters, one line
/// each; nothing while all of a line are zero (always, with every stance
/// Balanced and the enemy tactics Classic).
fn render_phase5(s: &cotoroid_core::ai::AiStats) -> String {
    let line = |name: &str, all: &[(&str, u64)]| {
        if all.iter().all(|(_, v)| *v == 0) {
            return String::new();
        }
        let parts: Vec<String> = all.iter().map(|(k, v)| format!("{k} {v}")).collect();
        format!("ai: {name} {}\n", parts.join(", "))
    };
    line(
        "stances",
        &[
            ("aggressive", s.tactics_aggressive_decisions),
            ("support", s.tactics_support_decisions),
            ("conserve", s.tactics_conserve_decisions),
        ],
    ) + &line(
        "enemy tactics",
        &[
            ("kept", s.enemy_tactics_kept),
            ("changed", s.enemy_tactics_changed),
            ("attacks replaced", s.enemy_tactics_attacks_replaced),
            ("talents chosen", s.enemy_tactics_talents_chosen),
            ("talents refused", s.enemy_tactics_talents_refused),
        ],
    ) + &line(
        "companion engagement",
        &[
            ("retargets", s.engage_retargets),
            ("refused", s.engage_refused),
        ],
    )
}
