// SPDX-License-Identifier: GPL-3.0-or-later

//! `module run ... --interact TICK:TARGET[:append] [--interact-trace]` and
//! `content interact <module>` (ADR-0020, `specs/interaction.md`).
//!
//! Output is entity ids, kinds, template and script resref names, counts,
//! ticks and millimetres; never text from the files.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use anyhow::{Context, bail};
use cotoroid_core::interact::{
    action_name,
    approach::{self, approach_point},
    effect_name, failure_name, hook_name, range_of, unavailable_name,
};
use cotoroid_core::{LoadedModule, ScheduledCommand, World};
use cotoroid_protocol::{
    CommandId, CommandOutcome, CoreCommand, CoreEvent, EntityId, EntityKind, ModuleView, Position,
    QueueMode, RejectReason, ScriptObject, ScriptSource,
};

fn kind_name(k: EntityKind) -> &'static str {
    match k {
        EntityKind::Creature => "creature",
        EntityKind::Door => "door",
        EntityKind::Placeable => "placeable",
        EntityKind::Player => "player",
        _ => "other",
    }
}

/// Resolves a target word: `#N` or `N` (an entity index), else a tag
/// (ASCII case ignored; the first match in id order).
///
/// # Errors
///
/// No entity has that index or tag.
pub fn resolve_target(view: &ModuleView, word: &str) -> anyhow::Result<EntityId> {
    let w = word.trim();
    let digits = w.strip_prefix('#').unwrap_or(w);
    if let Ok(index) = digits.parse::<u32>() {
        return view
            .entities
            .iter()
            .find(|d| d.id.index == index)
            .map(|d| d.id)
            .with_context(|| format!("no entity #{index}"));
    }
    view.entities
        .iter()
        .find(|d| d.tag.as_deref().is_some_and(|t| t.eq_ignore_ascii_case(w)))
        .map(|d| d.id)
        .with_context(|| format!("no entity tagged `{w}`"))
}

/// Parses `TICK:TARGET[:append]` into an `Interact` of `actor` (`Replace`
/// unless `:append`). The id is given later (`number_commands`).
/// An `@ACTOR` suffix (`#N`) names another actor than `actor` (a party
/// member that leads after a `--set-leader`).
///
/// # Errors
///
/// A malformed word (a target that names nothing in the loaded module waits
/// for its tick, see `module_deferred`).
pub fn parse_interact(
    text: &str,
    view: &ModuleView,
    actor: EntityId,
    pending: &mut crate::module_deferred::Pending,
) -> anyhow::Result<ScheduledCommand> {
    let (text, acting) = crate::module_party::split_actor_named(text, view, pending)?;
    let actor = acting.unwrap_or(actor);
    let mut parts = text.split(':');
    let (Some(tick), Some(target)) = (parts.next(), parts.next()) else {
        bail!("expected TICK:TARGET[:append], got `{text}`");
    };
    let queue = match parts.next() {
        None => QueueMode::Replace,
        Some(m) if m.eq_ignore_ascii_case("append") => QueueMode::Append,
        Some(m) if m.eq_ignore_ascii_case("replace") => QueueMode::Replace,
        Some(m) => bail!("`{m}` is not append or replace"),
    };
    if parts.next().is_some() {
        bail!("expected TICK:TARGET[:append], got `{text}`");
    }
    let tick: u64 = tick
        .trim()
        .parse()
        .with_context(|| format!("`{tick}` is not a tick number"))?;
    Ok(ScheduledCommand {
        tick,
        id: CommandId(0),
        command: CoreCommand::Interact {
            actor,
            target: pending.entity(view, target)?,
            queue,
        },
    })
}

/// The interactions of a script as headless Godot words
/// (`--interact=TICK:INDEX[:append]`, INDEX the entity's descriptor index).
#[must_use]
pub fn interact_words(script: &[ScheduledCommand], view: &ModuleView) -> String {
    script
        .iter()
        .filter_map(|c| match &c.command {
            CoreCommand::Interact { target, queue, .. } => {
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

fn reject_text(r: RejectReason) -> String {
    cotoroid_core::control::reject_name(r)
}

fn hook_of(source: ScriptSource) -> Option<&'static str> {
    match source {
        ScriptSource::Hook(h) => match hook_name(h) {
            "other" => None,
            n => Some(n),
        },
        _ => None,
    }
}

/// One line per interaction fact: the results of the script's `Interact`
/// commands (with their action ids), approach paths of the actor, acts,
/// failures, open-state changes and the runs of the interaction hooks.
#[must_use]
pub fn render_trace(events: &[CoreEvent], script: &[ScheduledCommand]) -> String {
    let interacts: BTreeMap<CommandId, (EntityId, EntityId)> = script
        .iter()
        .filter_map(|c| match &c.command {
            CoreCommand::Interact { actor, target, .. } => Some((c.id, (*actor, *target))),
            _ => None,
        })
        .collect();
    let mut out = String::new();
    let mut actors: Vec<EntityId> = interacts.values().map(|(a, _)| *a).collect();
    actors.dedup();
    for e in events {
        match e {
            CoreEvent::CommandResult { tick, id, outcome } => {
                let Some((_, target)) = interacts.get(id) else {
                    continue;
                };
                let what = match outcome {
                    CommandOutcome::Accepted { action: Some(a) } => {
                        format!("accepted action {}", a.0)
                    }
                    CommandOutcome::Accepted { action: None } => "accepted".to_owned(),
                    CommandOutcome::Rejected(r) => format!("rejected {}", reject_text(*r)),
                    CommandOutcome::Superseded => "superseded".to_owned(),
                    _ => "other".to_owned(),
                };
                let _ = writeln!(
                    out,
                    "interact: tick {} command {} target #{} {what}",
                    tick.0, id.0, target.index
                );
            }
            CoreEvent::PathPlanned {
                tick,
                entity,
                corners,
            } if actors.contains(entity) => {
                let goal = corners.last().map_or_else(
                    || "-".to_owned(),
                    |p| format!("{},{},{}", p.x_mm, p.y_mm, p.z_mm),
                );
                let _ = writeln!(
                    out,
                    "interact: tick {} path #{} corners {} goal {goal} mm",
                    tick.0,
                    entity.index,
                    corners.len()
                );
            }
            CoreEvent::InteractionCompleted {
                tick,
                action,
                actor,
                target,
                act,
                effect,
                approach_ticks,
                hooks,
            } => {
                let hooks: Vec<&str> = hooks.iter().map(|h| hook_name(*h)).collect();
                let _ = writeln!(
                    out,
                    "interact: tick {} action {} #{} -> #{} act {} effect {} approach {} ticks hooks [{}]",
                    tick.0,
                    action.0,
                    actor.index,
                    target.index,
                    action_name(*act),
                    effect_name(*effect),
                    approach_ticks,
                    hooks.join(" ")
                );
            }
            CoreEvent::InteractionFailed {
                tick,
                action,
                actor,
                target,
                reason,
            } => {
                let _ = writeln!(
                    out,
                    "interact: tick {} action {} #{} -> #{} failed {}",
                    tick.0,
                    action.0,
                    actor.index,
                    target.index,
                    failure_name(*reason)
                );
            }
            CoreEvent::OpenStateChanged {
                tick,
                entity,
                open,
                by,
            } => {
                let _ = writeln!(
                    out,
                    "interact: tick {} #{} {} by {}",
                    tick.0,
                    entity.index,
                    if *open { "opened" } else { "closed" },
                    by.map_or_else(|| "-".to_owned(), |b| format!("#{}", b.index))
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
                if let (Some(hook), ScriptObject::Entity(id)) = (hook_of(*source), caller) {
                    let ok = matches!(outcome, cotoroid_protocol::ScriptOutcome::Completed);
                    let _ = writeln!(
                        out,
                        "interact: tick {} hook {hook} script {script} on #{} {} ({instructions} instructions)",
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

/// The interaction counters of a run.
#[must_use]
pub fn render_stats(world: &World) -> String {
    let s = world.interact_stats();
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
        "interactions: queued {}, acts [{}], failures [{}], approach paths {}, hooks [{}], containers opened {}, object faction changes {}\n",
        s.queued,
        join(&s.acts),
        join(&s.failures),
        s.plans,
        join(&s.hooks),
        s.containers_opened,
        s.object_faction_changes
    )
}

fn ground_mm(a: Position, b: Position) -> u64 {
    let dx = i128::from(a.x_mm - b.x_mm);
    let dy = i128::from(a.y_mm - b.y_mm);
    u64::try_from((dx * dx + dy * dy).isqrt()).unwrap_or(u64::MAX)
}

/// `content interact <module>`: per kind, the objects with a default
/// action and why the others have none, then one line per creature, door
/// and placeable: entity id, template, action or reason, lock and open
/// flags, conversation resref, the gap from the object to its nearest
/// walkable point, and the path length from the entry point to that point.
#[must_use]
pub fn render_content(loaded: &LoadedModule) -> String {
    let world = &loaded.world;
    let mut out = String::new();
    let Some(view) = world.module_view() else {
        return "no module\n".into();
    };
    let player = view.player;
    let mut counts: BTreeMap<(&str, String), usize> = BTreeMap::new();
    let mut lines = Vec::new();
    for d in &view.entities {
        if !matches!(
            d.kind,
            EntityKind::Creature | EntityKind::Door | EntityKind::Placeable
        ) {
            continue;
        }
        let action = world.default_action(player, d.id);
        let key = match action {
            Ok(a) => action_name(a).to_owned(),
            Err(RejectReason::CannotInteract(u)) => format!("none:{}", unavailable_name(u)),
            Err(r) => format!("none:{}", reject_text(r)),
        };
        *counts.entry((kind_name(d.kind), key.clone())).or_insert(0) += 1;
        let data = world.interactable(d.id);
        let Some((pos, _)) = world.placement(d.id) else {
            continue;
        };
        let (gap, path) = match world.walkmesh() {
            Some(mesh) => {
                let point = approach_point(
                    mesh,
                    [
                        i32::try_from(pos.x_mm).unwrap_or(0),
                        i32::try_from(pos.y_mm).unwrap_or(0),
                        i32::try_from(pos.z_mm).unwrap_or(0),
                    ],
                )
                .map(|p| Position::new(i64::from(p[0]), i64::from(p[1]), i64::from(p[2])));
                match point {
                    Some(p) => {
                        let path = world
                            .plan_path(view.entry, p)
                            .and_then(Result::ok)
                            .map_or_else(|| "none".to_owned(), |p| format!("{} mm", p.length_mm));
                        // No walk reaches it: the reachable point nearest to it.
                        let path = if path == "none" {
                            let e = view.entry;
                            match approach::nearest_reachable_point(
                                mesh,
                                [
                                    i32::try_from(e.x_mm).unwrap_or(0),
                                    i32::try_from(e.y_mm).unwrap_or(0),
                                    i32::try_from(e.z_mm).unwrap_or(0),
                                ],
                                [
                                    i32::try_from(pos.x_mm).unwrap_or(0),
                                    i32::try_from(pos.y_mm).unwrap_or(0),
                                    i32::try_from(pos.z_mm).unwrap_or(0),
                                ],
                            ) {
                                Some(r) => format!(
                                    "none, nearest reachable point {} mm away",
                                    ground_mm(
                                        pos,
                                        Position::new(
                                            i64::from(r[0]),
                                            i64::from(r[1]),
                                            i64::from(r[2])
                                        )
                                    )
                                ),
                                None => path,
                            }
                        } else {
                            path
                        };
                        (ground_mm(pos, p).to_string(), path)
                    }
                    None => ("-".to_owned(), "none".to_owned()),
                }
            }
            None => ("-".to_owned(), "-".to_owned()),
        };
        let range = action
            .ok()
            .map_or_else(|| "-".to_owned(), |a| range_of(a).to_string());
        let flag = |b: bool| if b { "yes" } else { "no" };
        let situated = d.kind != EntityKind::Creature;
        lines.push(format!(
            "  #{} {} template {} action {key} range {range} locked {} open {} conversation {} gap {gap} mm path from entry {path}{}",
            d.id.index,
            kind_name(d.kind),
            d.template.as_deref().unwrap_or("-"),
            if situated { flag(world.is_locked(d.id)) } else { "-" },
            if situated { flag(data.is_some_and(|i| i.open)) } else { "-" },
            data.and_then(|i| i.conversation.as_deref()).unwrap_or("-"),
            if data.is_some_and(|i| i.linked_to) { " linked_to" } else { "" },
        ));
    }
    let _ = writeln!(out, "module: {}", view.module);
    for ((kind, key), n) in &counts {
        let _ = writeln!(out, "{kind}: {key} {n}");
    }
    let _ = writeln!(out, "objects:");
    for l in lines {
        let _ = writeln!(out, "{l}");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use cotoroid_core::load_module;
    use cotoroid_core::synthetic::{self, SYNTHETIC_MODULE};

    fn loaded() -> LoadedModule {
        let m = synthetic::manager().expect("synthetic");
        load_module(&m, SYNTHETIC_MODULE, 0).expect("module")
    }

    #[test]
    fn interact_words_parse_and_print_for_godot() {
        let l = loaded();
        let view = l.world.module_view().expect("view");
        let player = view.player;
        let mut pending = crate::module_deferred::Pending::default();
        let a = parse_interact("12:#2", view, player, &mut pending).expect("index");
        let b = parse_interact("13:syn_door:append", view, player, &mut pending).expect("tag");
        assert_eq!(a.tick, 12);
        assert!(matches!(
            b.command,
            CoreCommand::Interact {
                target,
                queue: QueueMode::Append,
                ..
            } if target == EntityId::new(2, 0)
        ));
        assert_eq!(interact_words(&[a, b], view), "12:2 13:2:append");
        // Words that name entities of the load never wait for their tick.
        assert!(pending.is_empty());
        assert!(parse_interact("x:#2", view, player, &mut pending).is_err());
        assert!(parse_interact("1:#2:sideways", view, player, &mut pending).is_err());
        assert!(parse_interact("1", view, player, &mut pending).is_err());
        // A malformed entity word is still an error at parse time.
        assert!(parse_interact("1:#abc", view, player, &mut pending).is_err());
        assert!(parse_interact("1:", view, player, &mut pending).is_err());
        assert!(pending.is_empty());
        // One that names nothing in the load waits for its tick.
        let c = parse_interact("1:#999", view, player, &mut pending).expect("deferred");
        assert!(matches!(
            c.command,
            CoreCommand::Interact { target, .. } if crate::module_deferred::is_placeholder(target)
        ));
        assert!(!pending.is_empty());
    }

    #[test]
    fn content_listing_has_counts_and_no_text() {
        let out = render_content(&loaded());
        assert!(out.contains("door: open 1"), "{out}");
        assert!(out.contains("creature: none:no_dialogue 1"), "{out}");
        assert!(out.contains("placeable: none:not_useable 2"), "{out}");
        assert!(out.contains("#2 door template syn_d"), "{out}");
    }
}
