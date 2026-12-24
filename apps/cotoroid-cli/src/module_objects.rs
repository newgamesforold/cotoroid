// SPDX-License-Identifier: GPL-3.0-or-later

//! `module run` reports and test-only flags for the object routines
//! (ADR-0012 amendment 5, `specs/scheduler.md` sections 15 to 18): objects
//! made by `CreateObject`, shape and persistent-object queries, forced and
//! away moves, effects at a location, plot experience and the map, as
//! numbers and template names. Also `--load-script`, `--run-script` and
//! `--call-sites`, which a tool uses to reach content scripts that the chain
//! of events would reach later. Never prints dialogue or text.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use anyhow::{Context, bail};
use cotoroid_core::World;
use cotoroid_protocol::{CoreEvent, ScriptObject};

use crate::module_interact::resolve_target;

fn pairs(map: &BTreeMap<String, u64>) -> String {
    if map.is_empty() {
        return "none".to_owned();
    }
    map.iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join(" ")
}

/// A `--run-script TICK:SCRIPT[:TARGET]` word: the tick, the script name and
/// the object that runs it (`#N`, an entity index, or a tag; the player when
/// absent).
///
/// # Errors
///
/// A malformed word or an unknown target.
pub fn parse_run_script(text: &str, world: &World) -> anyhow::Result<(u64, String, ScriptObject)> {
    let mut parts = text.split(':');
    let (Some(tick), Some(script)) = (parts.next(), parts.next()) else {
        bail!("expected TICK:SCRIPT[:TARGET], got `{text}`");
    };
    let target = parts.next();
    if parts.next().is_some() {
        bail!("expected TICK:SCRIPT[:TARGET], got `{text}`");
    }
    let tick: u64 = tick
        .trim()
        .parse()
        .with_context(|| format!("`{tick}` is not a tick number"))?;
    let view = world
        .module_view()
        .context("the loaded world has no module view")?;
    let target = match target {
        Some(word) => resolve_target(view, word)?,
        None => view.player,
    };
    Ok((
        tick,
        script.trim().to_ascii_lowercase(),
        ScriptObject::Entity(target),
    ))
}

/// Installs the forced scripts; fails when one is not loaded (name it in
/// `--load-script` too). A script named by `--load-script` that the first
/// module cannot supply (it lives in a module the run reaches later, such as
/// the Undercity healer's) is queued all the same and runs if it has been
/// loaded by the tick it is due.
///
/// # Errors
///
/// A script that the world did not load.
pub fn install_run_scripts(
    world: &mut World,
    words: &[(u64, String, ScriptObject)],
    declared: &[String],
) -> anyhow::Result<()> {
    for (tick, name, target) in words {
        if !world.force_script(*tick, name, *target) {
            if declared.iter().any(|d| d.trim().eq_ignore_ascii_case(name)) {
                world.force_script_later(*tick, name, *target);
                continue;
            }
            bail!("the script `{name}` is not loaded; add `--load-script {name}`");
        }
    }
    Ok(())
}

/// The loaded programs that call each routine, with their site counts.
#[must_use]
pub fn render_call_sites(world: &World, routines: &[String]) -> String {
    let mut out = String::new();
    for routine in routines {
        let sites = world.call_sites(routine);
        let total: usize = sites.iter().map(|(_, n)| n).sum();
        let list = sites
            .iter()
            .map(|(name, n)| format!("{name}={n}"))
            .collect::<Vec<_>>()
            .join(" ");
        let _ = writeln!(
            out,
            "call sites of {routine}: {total} in {} loaded scripts: {}",
            sites.len(),
            if list.is_empty() { "none" } else { &list }
        );
    }
    out
}

/// The action queues that are not empty at the end of a run: entity index
/// and the kinds of the queued actions, front first (the front one marked
/// '*' when it has started).
#[must_use]
pub fn render_queues(world: &World) -> String {
    let Some(state) = world.scripts() else {
        return String::new();
    };
    let kind = |a: &cotoroid_core::script::Action| {
        let text = format!("{a:?}");
        text.split(['(', ' ', '{'])
            .next()
            .unwrap_or_default()
            .to_owned()
    };
    let queues: Vec<String> = state
        .objects
        .iter()
        .filter(|(_, o)| !o.actions.is_empty())
        .map(|(id, o)| {
            let kinds: Vec<String> = o
                .actions
                .iter()
                .enumerate()
                .map(|(i, q)| {
                    format!(
                        "{}{}",
                        kind(&q.action),
                        if i == 0 && q.started { "*" } else { "" }
                    )
                })
                .collect();
            format!("#{}=[{}]", id.index, kinds.join(","))
        })
        .collect();
    if queues.is_empty() {
        String::new()
    } else {
        format!(
            "action queues at the end: {}
",
            queues.join(" ")
        )
    }
}

/// What the object routines did in a run: empty when none was called and
/// the world holds no catalog.
#[must_use]
pub fn render_run(world: &World, events: &[CoreEvent]) -> String {
    let s = world.objects_stats();
    let catalog = world.spawn_catalog().len();
    let created = world.created_objects();
    let touched = s.create_calls
        + s.effect_at_location_calls
        + s.plot_calls
        + s.reveal_map_calls
        + s.sub_screen_reads
        + s.shape_first_calls
        + s.area_first_calls
        + s.area_next_calls
        + s.shape_next_calls
        + s.resident_first_calls
        + s.resident_next_calls
        + s.forced_queued
        + s.move_away_queued
        + s.random_walk_queued
        + world.item_stats().floor_created
        + world.item_stats().floor_refused;
    if touched == 0 && catalog == 0 {
        return String::new();
    }
    let mut out = String::new();
    let _ = writeln!(
        out,
        "objects: catalog {catalog} templates; CreateObject calls {}, made {} ({}) from [{}], refused ({}), appear animation ignored {}, placeables unblocked {}, items given {} (entries missing {})",
        s.create_calls,
        created.len(),
        pairs(&s.created),
        pairs(&s.created_by_template),
        pairs(&s.refused),
        s.appear_animation_ignored,
        s.placeables_unblocked,
        s.items_loaded,
        s.item_entries_missing
    );
    let announced = events
        .iter()
        .filter(|e| matches!(e, CoreEvent::ObjectCreated { .. }))
        .count();
    let _ = writeln!(
        out,
        "objects created: {announced} announced; first at tick {}; handles {}",
        created.first().map_or(0, |r| r.tick),
        created
            .iter()
            .map(|r| format!("#{}", r.id.index))
            .collect::<Vec<_>>()
            .join(" ")
    );
    let _ = writeln!(
        out,
        "plot experience: calls {}, given {} (to each party member), unknown plots ({}); table rows {}",
        s.plot_calls,
        s.plot_xp_given,
        pairs(&s.plot_unknown),
        world.plot_table().len()
    );
    let _ = writeln!(
        out,
        "effects at a location: calls {}, visual {}, other ({}), invalid {}; map reveals {}; sub-screen reads {}",
        s.effect_at_location_calls,
        s.visual_effects,
        pairs(&s.effect_at_location_other),
        s.effect_at_location_invalid,
        s.reveal_map_calls,
        s.sub_screen_reads
    );
    let _ = writeln!(
        out,
        "area: first {}, next {} (without first {}), unknown areas {}, objects listed {}",
        s.area_first_calls,
        s.area_next_calls,
        s.area_next_without_first,
        s.area_unknown,
        s.area_objects
    );
    let _ = writeln!(
        out,
        "shapes: first {}, next {} (without first {}), unknown shapes {}, objects listed {}, origin from the caller {}; persistent: first {}, next {} (without first {}), not a zone {}",
        s.shape_first_calls,
        s.shape_next_calls,
        s.shape_next_without_first,
        s.shape_unknown,
        s.shape_objects,
        s.shape_origin_from_caller,
        s.resident_first_calls,
        s.resident_next_calls,
        s.resident_next_without_first,
        s.resident_not_a_zone
    );
    let _ = writeln!(
        out,
        "moves: forced queued {} (planned {}, unplannable {}, timeouts {}); move away queued {} (nothing to do {})",
        s.forced_queued,
        s.forced_started,
        s.forced_unplannable,
        s.forced_timeouts,
        s.move_away_queued,
        s.move_away_nothing
    );
    let _ = writeln!(
        out,
        "random walks: queued {} (redundant {}); legs started {}, ended {} (arrived {}), no reachable point {}; ended by another action {} ({}), held for a conversation {}",
        s.random_walk_queued,
        s.random_walk_redundant,
        s.random_walk_legs_started,
        s.random_walk_legs_ended,
        s.random_walk_legs_arrived,
        s.random_walk_legs_unplannable,
        s.random_walk_yielded,
        pairs(&s.random_walk_behind),
        s.random_walk_held
    );
    let floor = world.item_stats();
    let _ = writeln!(
        out,
        "floor items: made {}, refused {}, emptied {}",
        floor.floor_created, floor.floor_refused, floor.floor_emptied
    );
    out.push_str(&render_queues(world));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_run_script_word_needs_a_tick_and_a_script() {
        let world = cotoroid_core::World::new(1);
        assert!(parse_run_script("5", &world).is_err());
        assert!(parse_run_script("x:script", &world).is_err());
        // No module view: the target cannot be resolved.
        assert!(parse_run_script("5:script", &world).is_err());
    }

    #[test]
    fn nothing_is_printed_for_a_world_that_did_not_use_the_routines() {
        let world = cotoroid_core::World::new(1);
        assert_eq!(render_run(&world, &[]), "");
        assert!(render_call_sites(&world, &["CreateObject".to_owned()]).contains("none"));
    }
}
