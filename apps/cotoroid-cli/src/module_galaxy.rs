// SPDX-License-Identifier: GPL-3.0-or-later

//! `module run ... --galaxy-pick TICK:PLANET|TICK:cancel [--galaxy-trace]`
//! (ADR-0040, `specs/travel.md`).
//!
//! Output is planet rows, flag masks, module names, counts and ticks; never
//! a name or text from the files.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use anyhow::{Context, bail};
use cotoroid_core::{CommandId, ScheduledCommand, World};
use cotoroid_protocol::{CommandOutcome, CoreCommand, CoreEvent, GalaxyMapEnd};

/// Parses `TICK:PLANET` (a planet row) or `TICK:cancel` into a
/// `ChoosePlanet` or `CancelGalaxyMap` at that core tick. The id is given
/// later (`number_commands`).
///
/// # Errors
///
/// A malformed word.
pub fn parse_galaxy_pick(text: &str) -> anyhow::Result<ScheduledCommand> {
    let text = text.trim();
    let Some((tick, what)) = text.split_once(':') else {
        bail!("expected TICK:PLANET or TICK:cancel, got `{text}`");
    };
    let tick: u64 = tick
        .trim()
        .parse()
        .with_context(|| format!("`{tick}` is not a tick number"))?;
    let what = what.trim();
    let command = if what.eq_ignore_ascii_case("cancel") {
        CoreCommand::CancelGalaxyMap
    } else {
        CoreCommand::ChoosePlanet {
            planet: what
                .parse::<i32>()
                .with_context(|| format!("`{what}` is not a planet row"))?,
        }
    };
    Ok(ScheduledCommand {
        tick,
        id: CommandId(0),
        command,
    })
}

/// The galaxy commands of a script as headless Godot words
/// (`--galaxy-pick=TICK:PLANET`).
#[must_use]
pub fn galaxy_pick_words(script: &[ScheduledCommand]) -> String {
    script
        .iter()
        .filter_map(|c| match &c.command {
            CoreCommand::ChoosePlanet { planet } => Some(format!("{}:{planet}", c.tick)),
            CoreCommand::CancelGalaxyMap => Some(format!("{}:cancel", c.tick)),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// One line per galaxy-map fact in `events`, in order: the map opening and
/// closing, the results of the script's picks, the selection script's run
/// and the module changes that follow.
#[must_use]
pub fn render_trace(events: &[CoreEvent], script: &[ScheduledCommand]) -> String {
    let picks: BTreeMap<CommandId, String> = script
        .iter()
        .filter_map(|c| match &c.command {
            CoreCommand::ChoosePlanet { planet } => Some((c.id, format!("choose-planet {planet}"))),
            CoreCommand::CancelGalaxyMap => Some((c.id, "cancel-galaxy-map".to_owned())),
            _ => None,
        })
        .collect();
    let mut out = String::new();
    for e in events {
        match e {
            CoreEvent::CommandResult { tick, id, outcome } => {
                if let Some(what) = picks.get(id) {
                    let result = match outcome {
                        CommandOutcome::Accepted { .. } => "accepted".to_owned(),
                        CommandOutcome::Rejected(r) => {
                            format!("rejected {}", cotoroid_core::control::reject_name(*r))
                        }
                        _ => "other".to_owned(),
                    };
                    let _ = writeln!(out, "galaxy: tick {} {what} {result}", tick.0);
                }
            }
            CoreEvent::GalaxyMapOpened { tick, selected } => {
                let _ = writeln!(
                    out,
                    "galaxy: tick {} map opened on planet {selected}",
                    tick.0
                );
            }
            CoreEvent::GalaxyMapClosed { tick, reason } => {
                let why = match reason {
                    GalaxyMapEnd::Chosen { planet } => format!("chose planet {planet}"),
                    _ => "cancelled".to_owned(),
                };
                let _ = writeln!(out, "galaxy: tick {} map closed, {why}", tick.0);
            }
            CoreEvent::ScriptRan {
                tick,
                script,
                source: cotoroid_protocol::ScriptSource::GalaxyMap,
                ..
            } => {
                let _ = writeln!(out, "galaxy: tick {} selection script {script} ran", tick.0);
            }
            CoreEvent::ModuleChanged {
                tick,
                from,
                module,
                source,
                ..
            } => {
                let _ = writeln!(
                    out,
                    "galaxy: tick {} module {from} -> {module} ({source:?})",
                    tick.0
                );
            }
            _ => {}
        }
    }
    out
}

/// The state at the end of the run: the masks, the selected row and the
/// counters.
#[must_use]
pub fn render_stats(world: &World) -> String {
    let g = world.galaxy();
    let s = g.stats();
    let mut out = String::new();
    let _ = writeln!(
        out,
        "galaxy: available {:#07x} selectable {:#07x} selected {} points {} screen {}",
        g.available_mask(),
        g.selectable_mask(),
        g.selected(),
        g.points(),
        match g.screen() {
            Some(s) if s.is_open() => "open",
            Some(_) => "waiting",
            None => "none",
        }
    );
    let _ = writeln!(
        out,
        "galaxy: requested {} busy {} opened {} chosen {} cancelled {} scripts run {} missing {} live-content asks {}",
        s.requested,
        s.busy,
        s.opened,
        s.chosen,
        s.cancelled,
        s.scripts_run,
        s.scripts_missing,
        s.live_content_asked
    );
    for (k, v) in &s.commands {
        let _ = writeln!(out, "galaxy: command {k} {v}");
    }
    for (k, v) in &s.bad_planet {
        let _ = writeln!(out, "galaxy: planet number not a row in {k} {v}");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn galaxy_pick_words_parse_and_print_what_they_parse() {
        for w in ["120:3", "9000:cancel", "5:0"] {
            let c = parse_galaxy_pick(w).unwrap();
            assert_eq!(galaxy_pick_words(&[c]), w);
        }
        assert_eq!(
            parse_galaxy_pick(" 7 : CANCEL ").unwrap().command,
            CoreCommand::CancelGalaxyMap
        );
        for bad in ["", "7", "x:3", "7:", "7:alpha", "7:3:4"] {
            assert!(parse_galaxy_pick(bad).is_err(), "{bad}");
        }
    }
}
