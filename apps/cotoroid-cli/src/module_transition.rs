// SPDX-License-Identifier: GPL-3.0-or-later

//! `module run ... --transition-trace [--force-transition TICK:MODULE[:WAYPOINT]]`
//! and `content transitions <module>` (ADR-0023, `specs/transitions.md`).
//!
//! Output is module and waypoint resref names, entity ids, counts, ticks
//! and millimetres; never text from the files.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::sync::Arc;

use anyhow::{Context, bail};
use cotoroid_core::interact::approach::approach_point;
use cotoroid_core::transition::{refusal_name, source_name, start_module_sites};
use cotoroid_core::{
    Arrival, BuiltPlayer, ForcedTransition, LoadedModule, ModuleSource, SourceError,
    TransitionStats, World,
};
use cotoroid_protocol::{CoreEvent, EntityKind, Position};

/// Parses `TICK:MODULE[:WAYPOINT]`.
///
/// # Errors
///
/// A malformed word.
pub fn parse_force(text: &str) -> anyhow::Result<ForcedTransition> {
    let mut parts = text.split(':');
    let (Some(tick), Some(module)) = (parts.next(), parts.next()) else {
        bail!("expected TICK:MODULE[:WAYPOINT], got `{text}`");
    };
    let waypoint = parts.next().unwrap_or_default();
    if parts.next().is_some() {
        bail!("expected TICK:MODULE[:WAYPOINT], got `{text}`");
    }
    let tick: u64 = tick
        .trim()
        .parse()
        .with_context(|| format!("`{tick}` is not a tick number"))?;
    if module.trim().is_empty() {
        bail!("the module name is empty in `{text}`");
    }
    Ok(ForcedTransition {
        tick,
        module: module.trim().to_owned(),
        waypoint: waypoint.trim().to_owned(),
    })
}

fn mm(p: Position) -> String {
    format!("({}, {}, {})", p.x_mm, p.y_mm, p.z_mm)
}

/// One line per module change or refusal in `events`, in order.
#[must_use]
pub fn render_trace(events: &[CoreEvent]) -> String {
    let mut out = String::new();
    for e in events {
        match e {
            CoreEvent::ModuleChanged {
                tick,
                source,
                from,
                module,
                area,
                reentered,
                waypoint,
                arrival,
                facing,
            } => {
                let _ = writeln!(
                    out,
                    "transition: tick {} {} {from} -> {module} ({}) area {area} waypoint {} arrival {} mm facing {}",
                    tick.0,
                    source_name(*source),
                    if *reentered {
                        "restored"
                    } else {
                        "first entry"
                    },
                    if waypoint.is_empty() {
                        "-"
                    } else {
                        waypoint.as_str()
                    },
                    mm(*arrival),
                    facing.0
                );
            }
            CoreEvent::ModuleTransitionRefused {
                tick,
                source,
                module,
                waypoint,
                reason,
            } => {
                let _ = writeln!(
                    out,
                    "transition refused: tick {} {} module {module} waypoint {}: {}",
                    tick.0,
                    source_name(*source),
                    if waypoint.is_empty() {
                        "-"
                    } else {
                        waypoint.as_str()
                    },
                    refusal_name(*reason)
                );
            }
            _ => {}
        }
    }
    out
}

fn map(m: &BTreeMap<String, u64>) -> String {
    if m.is_empty() {
        return "-".into();
    }
    m.iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join(" ")
}

/// The transition counters and the modules entered, then the module the
/// world is in and the modules it keeps.
#[must_use]
pub fn render_stats(world: &World) -> String {
    let s: &TransitionStats = world.transition_stats();
    let mut out = String::new();
    let _ = writeln!(
        out,
        "transitions: requested {} performed {} (first entries {}, restored {}, same module {}) refused {} ignored while one was pending {}",
        map(&s.requested),
        s.performed,
        s.first_entries,
        s.reentries,
        s.in_place,
        map(&s.refused),
        s.ignored_while_pending
    );
    let _ = writeln!(
        out,
        "transitions: arrivals at a waypoint {}, at the entry point {}; area exit hooks run {}; conversations ended {}; links with flags {}; modules not kept {}, kept modules dropped {}",
        s.arrived_at_waypoint,
        s.arrived_at_entry,
        s.exit_hooks_run,
        s.conversations_ended,
        s.flagged_links,
        s.not_kept,
        s.kept_dropped
    );
    for e in &s.entered {
        let _ = writeln!(
            out,
            "entered: tick {} {} -> {} area {} entities {} scripts loaded {} jobs queued at load {} ({})",
            e.tick,
            e.from,
            e.module,
            e.area,
            e.entities,
            e.scripts_loaded,
            e.queued_at_load,
            if e.reentered {
                "restored"
            } else {
                "loaded from content"
            }
        );
    }
    let kept = world.kept_modules();
    let _ = writeln!(
        out,
        "module now: {}; kept: {}",
        world.module_name().unwrap_or("-"),
        if kept.is_empty() {
            "-".to_owned()
        } else {
            kept.join(", ")
        }
    );
    out
}

fn path_text(world: &World, from: Position, to: Position) -> String {
    let Some(mesh) = world.walkmesh() else {
        return "-".into();
    };
    let point = approach_point(
        mesh,
        [
            i32::try_from(to.x_mm).unwrap_or(0),
            i32::try_from(to.y_mm).unwrap_or(0),
            i32::try_from(to.z_mm).unwrap_or(0),
        ],
    )
    .map(|p| Position::new(i64::from(p[0]), i64::from(p[1]), i64::from(p[2])));
    match point {
        None => "none".into(),
        Some(p) => world
            .plan_path(from, p)
            .and_then(Result::ok)
            .map_or_else(|| "none".into(), |p| format!("{} mm", p.length_mm)),
    }
}

/// Opens `module` through the source once (a world to ask about waypoints),
/// remembering a failure as `None`.
fn open_target(
    targets: &mut BTreeMap<String, Option<World>>,
    source: Option<&Arc<dyn ModuleSource>>,
    world: &World,
    module: &str,
) {
    if targets.contains_key(module) {
        return;
    }
    let found = source.and_then(|s| {
        let player = world.player()?;
        let sheet = world.sheet(player)?.clone();
        let arrival = Arrival {
            waypoint: String::new(),
            player: BuiltPlayer {
                sheet,
                appearance: None,
            },
        };
        match s.load(module, &arrival) {
            Ok(l) => Some(l.world),
            Err(
                SourceError::NoSuchModule
                | SourceError::InvalidName
                | SourceError::NoSuchWaypoint
                | SourceError::Failed(_),
            ) => None,
        }
    });
    targets.insert(module.to_owned(), found);
}

/// `content transitions <module>`: the module's outgoing links as counts and
/// resrefs. `source` (when the profile gives one) opens the target modules
/// to say whether they and their waypoints exist.
#[must_use]
pub fn render_content(loaded: &LoadedModule, source: Option<&Arc<dyn ModuleSource>>) -> String {
    let world = &loaded.world;
    let mut out = String::new();
    let Some(view) = world.module_view() else {
        return "no module\n".into();
    };
    let _ = writeln!(
        out,
        "module {} area {} (areas in module: {}; only the entry area is loaded)",
        view.module, view.area, loaded.report.areas_in_module
    );
    // Targets are opened once each.
    let mut targets: BTreeMap<String, Option<World>> = BTreeMap::new();

    let mut door_module = 0;
    let mut door_inside = 0;
    let mut trigger_module = 0;
    let mut trigger_inside = 0;
    let mut lines = Vec::new();
    let mut destinations: BTreeMap<String, usize> = BTreeMap::new();
    for (id, link) in world.links() {
        let Some(d) = view.entities.iter().find(|d| d.id == id) else {
            continue;
        };
        let door = d.kind == EntityKind::Door;
        match (door, link.module.is_some()) {
            (true, true) => door_module += 1,
            (true, false) => door_inside += 1,
            (false, true) => trigger_module += 1,
            (false, false) => trigger_inside += 1,
        }
        let Some((pos, _)) = world.placement(id) else {
            continue;
        };
        let at = if door {
            pos
        } else {
            let pts: Vec<&Position> = view
                .polygons
                .iter()
                .filter(|p| p.entity == id)
                .flat_map(|p| p.points.iter())
                .collect();
            let n = i64::try_from(pts.len().max(1)).unwrap_or(1);
            Position::new(
                pts.iter().map(|p| p.x_mm).sum::<i64>() / n,
                pts.iter().map(|p| p.y_mm).sum::<i64>() / n,
                pts.iter().map(|p| p.z_mm).sum::<i64>() / n,
            )
        };
        let path = path_text(world, view.entry, at);
        let target = match &link.module {
            Some(module) => {
                *destinations.entry(module.clone()).or_insert(0) += 1;
                open_target(&mut targets, source, world, module);
                match (source.is_some(), targets.get(module)) {
                    (false, _) => "target not checked".to_owned(),
                    (true, Some(Some(w))) => {
                        let wp = link.target.as_deref().unwrap_or_default();
                        format!(
                            "module found, {}",
                            if wp.is_empty() {
                                "arrives at the entry point".to_owned()
                            } else if w.can_arrive_at(wp) {
                                "waypoint found".to_owned()
                            } else {
                                "WAYPOINT MISSING".to_owned()
                            }
                        )
                    }
                    (true, _) => "MODULE MISSING".to_owned(),
                }
            }
            None => "inside the module (not a module transition)".to_owned(),
        };
        let target = if link.module.is_some() && !link.leaves() {
            format!("{target}; flags 0: not a transition, its scripts decide")
        } else {
            target
        };
        lines.push(format!(
            "  #{} {} -> module {} waypoint {} flags {} path from entry {path}; {target}",
            id.index,
            if door { "door" } else { "trigger" },
            link.module.as_deref().unwrap_or("-"),
            link.target.as_deref().unwrap_or("-"),
            link.flags
        ));
    }
    let _ = writeln!(
        out,
        "links: doors to another module {door_module}, doors inside the module {door_inside}, triggers to another module {trigger_module}, triggers inside the module {trigger_inside}"
    );
    for l in lines {
        let _ = writeln!(out, "{l}");
    }
    let dest: Vec<String> = destinations
        .iter()
        .map(|(m, n)| format!("{m}={n}"))
        .collect();
    let _ = writeln!(
        out,
        "door and trigger destinations: {}",
        if dest.is_empty() {
            "-".to_owned()
        } else {
            dest.join(" ")
        }
    );

    // StartNewModule call sites over the scripts the module loaded.
    if let Some(state) = world.scripts() {
        let routine = state
            .engine
            .registry()
            .routine_by_name("StartNewModule")
            .map(|r| r.id);
        if let Some(routine) = routine {
            let mut sites: BTreeMap<(String, String), (usize, usize)> = BTreeMap::new();
            let mut computed = 0;
            let mut scripts_with_sites = 0;
            for program in state.engine.programs().values() {
                let (found, dynamic) = start_module_sites(program, routine);
                computed += dynamic;
                if !found.is_empty() || dynamic > 0 {
                    scripts_with_sites += 1;
                }
                let mut seen = std::collections::BTreeSet::new();
                for key in found {
                    let entry = sites.entry(key.clone()).or_insert((0, 0));
                    entry.0 += 1;
                    if seen.insert(key) {
                        entry.1 += 1;
                    }
                }
            }
            let total: usize = sites.values().map(|v| v.0).sum();
            let _ = writeln!(
                out,
                "StartNewModule call sites in the {} loaded scripts: constant {total} in {scripts_with_sites} scripts, computed {computed}",
                state.engine.programs().len()
            );
            for ((module, waypoint), (n, scripts)) in &sites {
                open_target(&mut targets, source, world, module);
                let checked = match (source.is_some(), targets.get(module)) {
                    (false, _) => "not checked".to_owned(),
                    (true, Some(Some(w))) => {
                        if waypoint.is_empty() || w.can_arrive_at(waypoint) {
                            "module found".to_owned()
                        } else {
                            "module found, WAYPOINT MISSING".to_owned()
                        }
                    }
                    (true, _) => "MODULE MISSING".to_owned(),
                };
                let _ = writeln!(
                    out,
                    "  script site -> module {module} waypoint {} : {n} site(s) in {scripts} script(s); {checked}",
                    if waypoint.is_empty() {
                        "-"
                    } else {
                        waypoint.as_str()
                    }
                );
            }
        }
    } else {
        let _ = writeln!(out, "scripts are off: StartNewModule sites not listed");
    }
    out
}

/// The minigame stand-in's counters (ADR-0041): printed when it ran or was
/// asked for; empty otherwise.
#[must_use]
pub fn render_minigame(world: &World) -> String {
    let s = world.minigame_stats();
    let mut out = String::new();
    if world.minigame_stand_in() == cotoroid_core::minigame::MinigameStandIn::Off
        && s.sessions.is_empty()
    {
        return out;
    }
    let _ = writeln!(
        out,
        "minigame: stand-in {}; sessions {}; steps {}, virtual time {} ms, script runs {}, scripts missing {}; EndGame calls {}",
        world.minigame_stand_in().word(),
        map(&s.sessions),
        s.steps,
        s.virtual_ms,
        s.script_runs,
        s.scripts_missing,
        s.end_game
            .iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join(" ")
    );
    for line in &s.log {
        let _ = writeln!(out, "minigame: {line}");
    }
    if let Some(tick) = world.game_ended() {
        let _ = writeln!(out, "minigame: EndGame ended the game at tick {}", tick.0);
    }
    let calls = s
        .routine_calls
        .iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join(" ");
    if !calls.is_empty() {
        let _ = writeln!(out, "minigame: routines {calls}");
    }
    out
}

/// How the game ended, if it did (ADR-0050): the tick, the kind the core
/// sent with `GameEnded` (`over` for a loss, `credits` for the campaign's
/// end) and the tick the credit sequence was started at. Empty while the
/// game goes on and no script started the credit sequence.
#[must_use]
pub fn render_game_end(world: &World) -> String {
    let started = world.credits_started();
    let (Some(tick), Some(kind)) = (world.game_ended(), world.game_end_kind()) else {
        return started.map_or_else(String::new, |t| {
            format!(
                "game end: the credit sequence was started at tick {}; the game has not ended\n",
                t.0
            )
        });
    };
    let word = match kind {
        cotoroid_protocol::GameEndKind::Credits => "credits",
        _ => "over",
    };
    format!(
        "game end: {word} at tick {}; credit sequence started {}\n",
        tick.0,
        started.map_or_else(|| "never".to_owned(), |t| format!("at tick {}", t.0))
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn force_words_parse() {
        let f = parse_force("12:end_mod:wp_in").expect("parses");
        assert_eq!(
            (f.tick, f.module.as_str(), f.waypoint.as_str()),
            (12, "end_mod", "wp_in")
        );
        let g = parse_force("3:m").expect("parses");
        assert_eq!(g.waypoint, "");
        assert!(parse_force("x:m").is_err());
        assert!(parse_force("5").is_err());
        assert!(parse_force("5:").is_err());
        assert!(parse_force("5:m:w:extra").is_err());
    }

    #[test]
    fn the_trace_lists_changes_and_refusals_only() {
        use cotoroid_protocol::{Facing, Tick, TransitionRefusal, TransitionSource};
        let events = vec![
            CoreEvent::TargetReached {
                tick: Tick(1),
                entity: cotoroid_protocol::EntityId::new(0, 0),
            },
            CoreEvent::ModuleChanged {
                tick: Tick(2),
                source: TransitionSource::Door,
                from: "a".into(),
                module: "b".into(),
                area: "b_area".into(),
                reentered: false,
                waypoint: "wp".into(),
                arrival: Position::new(1, 2, 3),
                facing: Facing(9),
            },
            CoreEvent::ModuleTransitionRefused {
                tick: Tick(3),
                source: TransitionSource::Script,
                module: "c".into(),
                waypoint: String::new(),
                reason: TransitionRefusal::ModuleNotFound,
            },
        ];
        let text = render_trace(&events);
        assert_eq!(
            text,
            "transition: tick 2 door a -> b (first entry) area b_area waypoint wp arrival (1, 2, 3) mm facing 9\n\
             transition refused: tick 3 script module c waypoint -: module_not_found\n"
        );
    }
}
