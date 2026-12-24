// SPDX-License-Identifier: GPL-3.0-or-later

//! `module run ... --set-leader TICK:TARGET [--party-trace]` (ADR-0027,
//! `specs/party.md`).
//!
//! Output is entity ids, NPC ids (party table slots), counts and ticks;
//! never a name or text from the files.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use anyhow::{Context, bail};
use cotoroid_core::{CommandId, ScheduledCommand, World};
use cotoroid_protocol::{
    CoreCommand, CoreEvent, EntityId, LeaderCause, ModuleView, PartyLeaveReason, PartySelectionEnd,
};

use crate::module_deferred::Pending;

/// Parses `TICK:TARGET` into a `SetLeader`. TARGET is `#N` or `N` (an entity
/// index, generation 0: the creature need not exist yet, a member that
/// arrives through a transition gets its handle then) or a tag of the
/// loaded module (a tag that names nothing there waits for its tick, see
/// `module_deferred`; a number is never deferred). The id is given later
/// (`number_commands`).
///
/// # Errors
///
/// A malformed word.
pub fn parse_set_leader(
    text: &str,
    view: &ModuleView,
    pending: &mut Pending,
) -> anyhow::Result<ScheduledCommand> {
    let mut parts = text.split(':');
    let (Some(tick), Some(target)) = (parts.next(), parts.next()) else {
        bail!("expected TICK:TARGET, got `{text}`");
    };
    if parts.next().is_some() {
        bail!("expected TICK:TARGET, got `{text}`");
    }
    let tick: u64 = tick
        .trim()
        .parse()
        .with_context(|| format!("`{tick}` is not a tick number"))?;
    let w = target.trim();
    let digits = w.strip_prefix('#').unwrap_or(w);
    let actor = match digits.parse::<u32>() {
        Ok(index) => EntityId::new(index, 0),
        Err(_) => pending.entity(view, w)?,
    };
    Ok(ScheduledCommand {
        tick,
        id: CommandId(0),
        command: CoreCommand::SetLeader { actor },
    })
}

/// Parses `TICK:on|off[@ACTOR]` into a `SetStealth` (67c) of the actor, the
/// player by default; the core refuses an actor that is not the leader.
///
/// # Errors
///
/// A malformed word.
pub fn parse_stealth(
    text: &str,
    view: &ModuleView,
    player: EntityId,
    pending: &mut Pending,
) -> anyhow::Result<ScheduledCommand> {
    let (body, who) = crate::module_inventory::split_actor(text);
    let Some((tick, mode)) = body.split_once(':') else {
        bail!("expected TICK:on|off[@ACTOR], got `{text}`");
    };
    let tick: u64 = tick
        .trim()
        .parse()
        .with_context(|| format!("`{tick}` is not a tick number"))?;
    let enabled = match mode.trim().to_ascii_lowercase().as_str() {
        "on" => true,
        "off" => false,
        _ => bail!("expected `on` or `off`, got `{mode}`"),
    };
    let actor = crate::module_inventory::word_actor(who, player, view, pending)?;
    Ok(ScheduledCommand {
        tick,
        id: CommandId(0),
        command: CoreCommand::SetStealth { actor, enabled },
    })
}

/// The leader switches of a script as headless Godot words
/// (`--set-leader=TICK:INDEX`, INDEX the entity's descriptor index in the
/// module view).
#[must_use]
pub fn set_leader_words(script: &[ScheduledCommand], view: &ModuleView) -> String {
    script
        .iter()
        .filter_map(|c| match &c.command {
            CoreCommand::SetLeader { actor } => {
                let index = view.entities.iter().position(|d| d.id == *actor)?;
                Some(format!("{}:{index}", c.tick))
            }
            _ => None,
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn map(m: &BTreeMap<String, u64>) -> String {
    if m.is_empty() {
        return "-".to_owned();
    }
    m.iter()
        .map(|(k, v)| format!("{k} {v}"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// One line per party fact in `events`, in order: joins, leaves, leader
/// changes, solo switches, and the results of the script's `SetLeader`
/// commands.
#[must_use]
pub fn render_trace(events: &[CoreEvent], script: &[ScheduledCommand]) -> String {
    let leaders: BTreeMap<CommandId, EntityId> = script
        .iter()
        .filter_map(|c| match &c.command {
            CoreCommand::SetLeader { actor } => Some((c.id, *actor)),
            _ => None,
        })
        .collect();
    let choices: BTreeMap<CommandId, String> = script
        .iter()
        .filter_map(|c| match &c.command {
            CoreCommand::ChooseParty { members } => Some((
                c.id,
                format!(
                    "choose-party [{}]",
                    members
                        .iter()
                        .map(ToString::to_string)
                        .collect::<Vec<_>>()
                        .join(" ")
                ),
            )),
            CoreCommand::CancelPartySelection => Some((c.id, "cancel-party-selection".to_owned())),
            _ => None,
        })
        .collect();
    let mut out = String::new();
    for e in events {
        match e {
            CoreEvent::CommandResult { tick, id, outcome } => {
                if let Some(what) = choices.get(id) {
                    let result = match outcome {
                        cotoroid_protocol::CommandOutcome::Accepted { .. } => "accepted".to_owned(),
                        cotoroid_protocol::CommandOutcome::Rejected(r) => {
                            format!("rejected {}", cotoroid_core::control::reject_name(*r))
                        }
                        _ => "other".to_owned(),
                    };
                    let _ = writeln!(
                        out,
                        "party: tick {} command {} {what} {result}",
                        tick.0, id.0
                    );
                }
                if let Some(actor) = leaders.get(id) {
                    let what = match outcome {
                        cotoroid_protocol::CommandOutcome::Accepted { .. } => "accepted".to_owned(),
                        cotoroid_protocol::CommandOutcome::Rejected(r) => {
                            format!("rejected {}", cotoroid_core::control::reject_name(*r))
                        }
                        _ => "other".to_owned(),
                    };
                    let _ = writeln!(
                        out,
                        "party: tick {} set-leader command {} actor #{} {what}",
                        tick.0, id.0, actor.index
                    );
                }
            }
            CoreEvent::PartyMemberJoined { tick, member, npc } => {
                let _ = writeln!(
                    out,
                    "party: tick {} joined #{} npc {npc}",
                    tick.0, member.index
                );
            }
            CoreEvent::PartyMemberLeft {
                tick,
                member,
                npc,
                reason,
            } => {
                let why = match reason {
                    PartyLeaveReason::Removed => "removed",
                    _ => "destroyed",
                };
                let _ = writeln!(
                    out,
                    "party: tick {} left #{} npc {npc} {why}",
                    tick.0, member.index
                );
            }
            CoreEvent::LeaderChanged {
                tick,
                from,
                to,
                cause,
            } => {
                let cause = match cause {
                    LeaderCause::Command => "command",
                    LeaderCause::Script => "script",
                    _ => "succession",
                };
                let _ = writeln!(
                    out,
                    "party: tick {} leader {} -> #{} ({cause})",
                    tick.0,
                    from.map_or_else(|| "-".to_owned(), |f| format!("#{}", f.index)),
                    to.index
                );
            }
            CoreEvent::PartySelectionOpened {
                tick,
                exit_script,
                forced,
            } => {
                let _ = writeln!(
                    out,
                    "party: tick {} selection screen opened, exit script {}, forced [{}]",
                    tick.0,
                    if exit_script.is_empty() {
                        "-"
                    } else {
                        exit_script
                    },
                    forced
                        .iter()
                        .map(ToString::to_string)
                        .collect::<Vec<_>>()
                        .join(" ")
                );
            }
            CoreEvent::PartySelectionClosed { tick, reason } => {
                let why = match reason {
                    PartySelectionEnd::Confirmed => "confirmed",
                    _ => "cancelled",
                };
                let _ = writeln!(out, "party: tick {} selection screen closed {why}", tick.0);
            }
            CoreEvent::NpcSpawned {
                tick,
                entity,
                npc,
                position,
                descriptor,
                ..
            } => {
                let _ = writeln!(
                    out,
                    "party: tick {} spawned #{} npc {npc} at {},{},{} template {} model {}",
                    tick.0,
                    entity.index,
                    position.x_mm,
                    position.y_mm,
                    position.z_mm,
                    descriptor.template.as_deref().unwrap_or("-"),
                    descriptor.model.as_deref().unwrap_or("-")
                );
            }
            CoreEvent::SoloModeChanged { tick, solo } => {
                let _ = writeln!(
                    out,
                    "party: tick {} solo {}",
                    tick.0,
                    if *solo { "on" } else { "off" }
                );
            }
            CoreEvent::ModuleChanged {
                tick, module, from, ..
            } => {
                let _ = writeln!(
                    out,
                    "party: tick {} module changed {from} -> {module}",
                    tick.0
                );
            }
            _ => {}
        }
    }
    out
}

/// The party at the end of a run, and its counters.
#[must_use]
pub fn render_stats(world: &World) -> String {
    let mut out = String::new();
    let view = world.party_view();
    let ids = |v: &[EntityId]| {
        v.iter()
            .map(|e| format!("#{}", e.index))
            .collect::<Vec<_>>()
            .join(" ")
    };
    let _ = writeln!(
        out,
        "party: members [{}] leader {} solo {} ai style {}",
        ids(&view.members),
        view.leader
            .map_or_else(|| "-".to_owned(), |l| format!("#{}", l.index)),
        if view.solo { "on" } else { "off" },
        world.party().ai_style()
    );
    for n in &view.available {
        let _ = writeln!(
            out,
            "party: npc {} template {} creature {} {} {}",
            n.npc,
            world
                .party()
                .slot(n.npc)
                .and_then(|s| s.template.as_deref())
                .unwrap_or("-"),
            n.entity
                .map_or_else(|| "-".to_owned(), |e| format!("#{}", e.index)),
            if n.in_party {
                "in party"
            } else {
                "not in party"
            },
            if n.selectable {
                "selectable"
            } else {
                "not selectable"
            }
        );
    }
    let s = world.party().stats();
    let _ = writeln!(
        out,
        "party: joined {} left [{}] refused [{}] leader changes [{}] refused [{}] solo switches {}",
        s.joined,
        map(&s.left),
        map(&s.refused),
        map(&s.leader_changes),
        map(&s.leader_refused),
        s.solo_changes
    );
    let _ = writeln!(
        out,
        "party: follow plans {} (fallbacks {}, unreachable {}), stops {}, held [{}]",
        s.follow_plans,
        s.follow_fallbacks,
        s.follow_unreachable,
        s.follow_stops,
        map(&s.follow_held)
    );
    let _ = writeln!(
        out,
        "party: carried {} arrived {} programs carried {} hooks dropped {}; saved members {} unbuilt {}; available npcs added {} removed {}; spawn unavailable {}; defaults [{}]",
        s.carried,
        s.arrived,
        s.programs_carried,
        s.hooks_dropped,
        s.saved_members,
        s.saved_unbuilt,
        s.npcs_added,
        s.npcs_removed,
        s.spawn_unavailable,
        map(&s.routine_defaults)
    );
    let _ = writeln!(
        out,
        "party: selection screens requested {} opened {} confirmed {} cancelled {} busy {}; forced dropped {}; left out and removed {}, kept {}, joined {}; commands [{}]",
        s.screens_requested,
        s.screens_opened,
        s.screens_confirmed,
        s.screens_cancelled,
        s.screens_busy,
        s.forced_dropped,
        s.screen_removed,
        s.screen_kept,
        s.screen_joined,
        map(&s.screen_commands)
    );
    let _ = writeln!(
        out,
        "party: exit scripts run {} missing [{}]; spawn kits {} built (failed {}), [{}]; spawned {}, refused [{}]",
        s.exit_scripts_run,
        map(&s.exit_scripts_missing),
        s.kits_built,
        s.kits_failed,
        world.spawn_kit_templates().collect::<Vec<_>>().join(" "),
        s.spawned,
        map(&s.spawn_refused)
    );
    if let Some(screen) = world.party_screen() {
        let _ = writeln!(
            out,
            "party: a selection screen is {} at the end: exit script {}, forced {:?}",
            if screen.is_open() { "open" } else { "waiting" },
            if screen.exit_script().is_empty() {
                "-"
            } else {
                screen.exit_script()
            },
            screen.forced()
        );
    }
    out
}

/// What `--party-select` asks for (ADR-0027 amendment 1): the automatic
/// policy, or one `ChooseParty` at a tick.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PartySelect {
    /// Answer every screen with the forced NPCs and nothing else
    /// ([`World::auto_party_choice`]), in the tick after it opens.
    Auto,
    /// A `ChooseParty` command at this tick.
    At(ScheduledCommand),
}

/// Parses `auto` or `TICK:SLOTS` (SLOTS a comma-separated list of NPC ids,
/// possibly empty). The id is given later (`number_commands`).
///
/// # Errors
///
/// A malformed word.
pub fn parse_party_select(text: &str) -> anyhow::Result<PartySelect> {
    let text = text.trim();
    if text.eq_ignore_ascii_case("auto") {
        return Ok(PartySelect::Auto);
    }
    let Some((tick, slots)) = text.split_once(':') else {
        bail!("expected `auto` or TICK:SLOTS, got `{text}`");
    };
    let tick: u64 = tick
        .trim()
        .parse()
        .with_context(|| format!("`{tick}` is not a tick number"))?;
    let members = slots
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| {
            s.parse::<i32>()
                .with_context(|| format!("`{s}` is not an NPC id"))
        })
        .collect::<anyhow::Result<Vec<_>>>()?;
    Ok(PartySelect::At(ScheduledCommand {
        tick,
        id: CommandId(0),
        command: CoreCommand::ChooseParty { members },
    }))
}

/// The driver of `--party-select auto`: when a screen is open, the choice of
/// the automatic policy.
pub fn auto_driver()
-> impl FnMut(u64, &World, &cotoroid_protocol::WorldSnapshot) -> Vec<CoreCommand> {
    |_, world, _| match world.auto_party_choice() {
        Some(members) => vec![CoreCommand::ChooseParty { members }],
        None => Vec::new(),
    }
}

/// The `ChooseParty` commands of a script as headless Godot words
/// (`--party-select=TICK:SLOTS`).
#[must_use]
pub fn party_select_words(script: &[ScheduledCommand]) -> String {
    script
        .iter()
        .filter_map(|c| match &c.command {
            CoreCommand::ChooseParty { members } => Some(format!(
                "{}:{}",
                c.tick,
                members
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(",")
            )),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Splits an optional `@ACTOR` suffix (`#N` or `N`, an entity index of
/// generation 0; a member that arrives later has its handle then) off a
/// scheduled-command word: `("6600:#32@#261")` gives `("6600:#32", Some(#261))`.
/// Used by `--interact` and `--move` to act as a party member other than the
/// player (the leader after a `--set-leader`).
///
/// # Errors
///
/// An actor that is not an entity index.
pub fn split_actor(text: &str) -> anyhow::Result<(&str, Option<EntityId>)> {
    let Some((head, actor)) = text.rsplit_once('@') else {
        return Ok((text, None));
    };
    let digits = actor
        .trim()
        .strip_prefix('#')
        .unwrap_or_else(|| actor.trim());
    let index: u32 = digits
        .parse()
        .with_context(|| format!("`{actor}` is not an entity index"))?;
    Ok((head, Some(EntityId::new(index, 0))))
}

/// [`split_actor`] where the actor may also be a name word (`role=leader`,
/// `living-tag=NAME`, see `live_names`), resolved when the word fires.
///
/// # Errors
///
/// An actor that is neither a name nor an entity index.
pub fn split_actor_named<'a>(
    text: &'a str,
    view: &ModuleView,
    pending: &mut Pending,
) -> anyhow::Result<(&'a str, Option<EntityId>)> {
    if let Some((head, actor)) = text.rsplit_once('@')
        && crate::live_names::is_name_word(actor)
    {
        return Ok((head, Some(pending.entity(view, actor)?)));
    }
    split_actor(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stealth_words_parse() {
        let l = cotoroid_core::load_module(
            &cotoroid_core::synthetic::manager().unwrap(),
            cotoroid_core::synthetic::SYNTHETIC_MODULE,
            0,
        )
        .unwrap();
        let view = l.world.module_view().unwrap();
        let p = view.player;
        let mut pending = Pending::default();
        let on = parse_stealth("30:on", view, p, &mut pending).unwrap();
        assert_eq!(on.tick, 30);
        assert_eq!(
            on.command,
            CoreCommand::SetStealth {
                actor: p,
                enabled: true
            }
        );
        let off = parse_stealth("31: OFF @#0", view, p, &mut pending).unwrap();
        assert!(matches!(
            off.command,
            CoreCommand::SetStealth { enabled: false, .. }
        ));
        assert!(pending.is_empty());
        let later = parse_stealth("40:on@carth", view, p, &mut pending).unwrap();
        assert!(matches!(
            later.command,
            CoreCommand::SetStealth { actor, .. } if crate::module_deferred::is_placeholder(actor)
        ));
        for bad in ["", "x", "5", "5:maybe", "x:on", "5:on@#abc"] {
            assert!(parse_stealth(bad, view, p, &mut pending).is_err(), "{bad}");
        }
    }

    #[test]
    fn party_select_words_parse() {
        assert_eq!(parse_party_select("auto").unwrap(), PartySelect::Auto);
        assert_eq!(parse_party_select(" AUTO ").unwrap(), PartySelect::Auto);
        let PartySelect::At(c) = parse_party_select("5951:0,2").unwrap() else {
            panic!("not scripted");
        };
        assert_eq!(c.tick, 5951);
        assert_eq!(
            c.command,
            CoreCommand::ChooseParty {
                members: vec![0, 2]
            }
        );
        let PartySelect::At(none) = parse_party_select("10:").unwrap() else {
            panic!("not scripted");
        };
        assert_eq!(none.command, CoreCommand::ChooseParty { members: vec![] });
        for bad in ["", "x", "x:1", "10:a", "10:1;2"] {
            assert!(parse_party_select(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn party_select_words_print_what_they_parse() {
        let mut script = Vec::new();
        for w in ["5951:0", "7000:1,2", "9000:"] {
            let PartySelect::At(c) = parse_party_select(w).unwrap() else {
                panic!("not scripted");
            };
            script.push(c);
        }
        assert_eq!(party_select_words(&script), "5951:0 7000:1,2 9000:");
    }

    #[test]
    fn an_actor_suffix_is_split_off() {
        assert_eq!(split_actor("6600:#32").unwrap(), ("6600:#32", None));
        assert_eq!(
            split_actor("6600:#32@#261").unwrap(),
            ("6600:#32", Some(EntityId::new(261, 0)))
        );
        assert_eq!(
            split_actor("1:2,3@7").unwrap(),
            ("1:2,3", Some(EntityId::new(7, 0)))
        );
        assert!(split_actor("1:2@x").is_err());
    }
}
