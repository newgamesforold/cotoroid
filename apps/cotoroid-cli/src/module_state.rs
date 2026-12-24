// SPDX-License-Identifier: GPL-3.0-or-later

//! `--state-report`: where the party stands at the end of a `module run`, for
//! whoever writes the chain's next words: hit points, levels, credits, the
//! pack by item, the living hostile creatures and, with `all`, the doors and
//! containers of the module. Tags, resrefs and numbers only.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use cotoroid_core::World;
use cotoroid_protocol::{EntityKind, WorldSnapshot};

/// Reputation at or below this is hostile (the table's `REPUTATION_HOSTILE`).
const HOSTILE_AT_MOST: u8 = 10;

/// The effects on `id`, one `kind/duration/spell/creator` entry each.
fn effects_line(world: &World, id: cotoroid_protocol::EntityId) -> String {
    let list: Vec<String> = world
        .effects_of(id)
        .iter()
        .map(|e| {
            format!(
                "{:?} {:?} spell {} creator {} applied {}",
                e.kind,
                e.duration,
                e.spell_id,
                e.creator.map_or(-1, |c| i64::from(c.index)),
                e.applied
            )
        })
        .collect();
    format!("#{} {}: {}", id.index, list.len(), list.join("; "))
}

fn name_of(world: &World, id: cotoroid_protocol::EntityId) -> String {
    let loaded = world.module_view().map(|v| v.entities.iter());
    loaded
        .into_iter()
        .flatten()
        .chain(world.created_descriptors().iter())
        .find(|d| d.id == id)
        .and_then(|d| {
            d.tag
                .clone()
                .filter(|t| !t.is_empty())
                .or(d.template.clone())
        })
        .unwrap_or_else(|| format!("#{}", id.index))
}

/// The lines of the report; `all` adds the module's doors and containers.
#[must_use]
pub fn render_state(world: &World, snapshot: &WorldSnapshot, all: bool) -> String {
    let mut out = String::new();
    let module = world.module_name().unwrap_or("-");
    let _ = writeln!(
        out,
        "state: tick {} module {module} credits {}",
        world.tick().0,
        world.credits()
    );
    // The crafting pools (KotOR II).
    let (components, chemicals) = (world.commerce().components, world.commerce().chemicals);
    if components + chemicals > 0 {
        let _ = writeln!(out, "state: components {components} chemicals {chemicals}");
    }
    let influence: Vec<String> = (0..32)
        .filter_map(|npc| Some((npc, world.influence(npc)?)))
        .filter(|(_, value)| *value >= 0)
        .map(|(npc, value)| format!("{npc}:{value}"))
        .collect();
    if !influence.is_empty() {
        let _ = writeln!(out, "state: influence {}", influence.join(" "));
    }
    let leader = world.control().party().first().copied();
    let position = |id| {
        snapshot
            .entities
            .iter()
            .find(|e| e.id == id)
            .map(|e| (e.position.x_mm, e.position.y_mm))
    };
    let from = world
        .player()
        .and_then(position)
        .or_else(|| leader.and_then(position));
    for m in world.control().party() {
        let Some(s) = world.sheet(*m) else { continue };
        let worn: Vec<String> = world
            .equipment_view(*m)
            .iter()
            .map(|w| w.item.tag.to_ascii_lowercase())
            .collect();
        let _ = writeln!(
            out,
            "state: member #{} {} level {} xp {}{} hp {}/{} fp {}/{} faction {} worn [{}]",
            m.index,
            name_of(world, *m),
            sheet_level(s),
            s.progression.experience,
            world
                .pending_level(*m)
                .map_or(String::new(), |l| format!(" PENDING {l}")),
            s.hit_points,
            world.max_vitality(*m).map_or(s.max_hit_points, |v| v.0),
            s.force_points,
            world.max_vitality(*m).map_or(s.max_force_points, |v| v.1),
            s.faction,
            worn.join(" ")
        );
        if all {
            let _ = writeln!(out, "state: effects {}", effects_line(world, *m));
        }
        let powers = world.known_powers(*m);
        if !powers.is_empty() {
            let rows: Vec<String> = powers.iter().map(ToString::to_string).collect();
            let _ = writeln!(out, "state: powers #{} [{}]", m.index, rows.join(" "));
        }
    }
    let mut pack: BTreeMap<String, u64> = BTreeMap::new();
    for m in world.control().party() {
        for i in world.inventory_view(*m) {
            *pack.entry(i.tag.to_ascii_lowercase()).or_insert(0) += u64::from(i.stack);
        }
    }
    let text: Vec<String> = pack.iter().map(|(k, v)| format!("{k} {v}")).collect();
    let _ = writeln!(out, "state: pack {}", text.join(", "));
    let Some(player) = world.player() else {
        return out;
    };
    let dist = |p: Option<(i64, i64)>| match (p, from) {
        (Some(a), Some(b)) => {
            let (x, y) = ((a.0 - b.0) as f64, (a.1 - b.1) as f64);
            ((x * x + y * y).sqrt() / 1000.0) as i64
        }
        _ => -1,
    };
    let mut hostile = Vec::new();
    let mut hostile_effects = Vec::new();
    let mut other = Vec::new();
    for e in &snapshot.entities {
        if e.kind != EntityKind::Creature || e.dead || world.control().party().contains(&e.id) {
            continue;
        }
        let Some(s) = world.sheet(e.id) else { continue };
        let line = format!(
            "{} #{} {}/{} L{} @{},{} d{}",
            name_of(world, e.id),
            e.id.index,
            s.hit_points,
            world.max_vitality(e.id).map_or(s.max_hit_points, |v| v.0),
            sheet_level(s),
            e.position.x_mm,
            e.position.y_mm,
            dist(Some((e.position.x_mm, e.position.y_mm)))
        );
        if world
            .reputation_of(player, e.id)
            .is_some_and(|r| r <= HOSTILE_AT_MOST)
        {
            if all {
                hostile_effects.push(effects_line(world, e.id));
            }
            hostile.push(line);
        } else {
            other.push(line);
        }
    }
    let fade = &snapshot.presentation.fade;
    let _ = writeln!(
        out,
        "state: fade {:?} {:?} alpha {}",
        fade.phase, fade.direction, fade.alpha_permille
    );
    if let Some(c) = world.dialogue().and_then(|d| d.active.as_ref()) {
        let _ = writeln!(
            out,
            "state: conversation {} kind {:?} owner {:?} entry {} speaker {:?} listener {:?} phase {:?} paused {}",
            c.dialogue,
            c.kind,
            c.owner,
            c.entry,
            c.speaker.map(|e| e.index),
            c.node_listener.map(|e| e.index),
            c.phase,
            c.paused
        );
    }
    if all {
        for r in world.debug_conversations() {
            let _ = writeln!(
                out,
                "state: conversation recent {} owner {} kind {} started {} ended {:?} outcome {:?} last entry {:?} last reply {:?}",
                r.dialogue,
                r.owner,
                r.kind,
                r.started,
                r.ended,
                r.outcome,
                r.last_entry,
                r.last_reply
            );
        }
    }
    let _ = writeln!(
        out,
        "state: hostile {}: {}",
        hostile.len(),
        hostile.join("; ")
    );
    if all {
        for line in &hostile_effects {
            let _ = writeln!(out, "state: effects {line}");
        }
        let _ = writeln!(out, "state: others {}: {}", other.len(), other.join("; "));
        let mut objects = Vec::new();
        for e in &snapshot.entities {
            if !matches!(e.kind, EntityKind::Door | EntityKind::Placeable) {
                continue;
            }
            objects.push(format!(
                "{} #{} {:?}{} @{},{} d{}",
                name_of(world, e.id),
                e.id.index,
                e.kind,
                match e.open {
                    Some(true) => " open",
                    _ if world.is_locked(e.id) => " locked",
                    _ => "",
                },
                e.position.x_mm,
                e.position.y_mm,
                dist(Some((e.position.x_mm, e.position.y_mm)))
            ));
        }
        let triggers: Vec<String> = world
            .trigger_centres()
            .into_iter()
            .map(|(e, x, y, leaves)| {
                format!(
                    "{} #{}{} @{x},{y} d{}",
                    name_of(world, e),
                    e.index,
                    if leaves { " leaves" } else { "" },
                    dist(Some((i64::from(x), i64::from(y))))
                )
            })
            .collect();
        let _ = writeln!(
            out,
            "state: triggers {}: {}",
            triggers.len(),
            triggers.join("; ")
        );
        let stores: Vec<String> = world
            .store_entities()
            .iter()
            .map(|e| name_of(world, *e))
            .collect();
        let _ = writeln!(out, "state: stores {}", stores.join(", "));
        let _ = writeln!(
            out,
            "state: objects {}: {}",
            objects.len(),
            objects.join("; ")
        );
        render_actions(world, &mut out);
    }
    out
}

fn sheet_level(s: &cotoroid_core::creature::CreatureSheet) -> i32 {
    s.hit_dice()
}

fn owner_text(owner: cotoroid_protocol::ScriptObject, tag: &str) -> String {
    use cotoroid_protocol::ScriptObject;
    let who = match owner {
        ScriptObject::Module => "module".to_owned(),
        ScriptObject::Area => "area".to_owned(),
        ScriptObject::Entity(id) => format!("#{}", id.index),
    };
    if tag.is_empty() {
        who
    } else {
        format!("{who} {tag}")
    }
}

/// Every action queue as it stands, then the recent action-queue events the
/// world keeps for the save's `actions.recent` (ADR-0059 amendment 1).
/// Ids, kinds, tags and script resrefs only.
pub fn render_actions(world: &World, out: &mut String) {
    render_action_lines(&world.action_queues(), world.debug_actions(), out);
}

/// The lines of [`render_actions`], from queues and events read anywhere (a
/// running world, or a save file).
pub fn render_action_lines(
    queues: &[cotoroid_core::debug_actions::QueueView],
    recent: &std::collections::VecDeque<cotoroid_core::debug_actions::ActionRecord>,
    out: &mut String,
) {
    use cotoroid_core::debug_actions::ActionNote;
    let _ = writeln!(out, "state: queues {}", queues.len());
    for q in queues {
        let items: Vec<String> = q
            .actions
            .iter()
            .map(|a| {
                format!(
                    "{} {}{}",
                    a.id,
                    a.kind,
                    if a.started { " (started)" } else { "" }
                )
            })
            .collect();
        let _ = writeln!(
            out,
            "state: queue {}: {}",
            owner_text(q.owner, &q.tag),
            items.join(", ")
        );
    }
    let _ = writeln!(out, "state: actions recent {}", recent.len());
    for r in recent {
        let note = match &r.note {
            ActionNote::Queued { by } => format!("queued by {}", or_none(by)),
            ActionNote::Refused { reason, by } => format!("refused {reason} in {}", or_none(by)),
            ActionNote::Started => "started".to_owned(),
            ActionNote::Done => "done".to_owned(),
            ActionNote::Cleared { how, by } => format!("cleared ({how}) in {}", or_none(by)),
            ActionNote::Gone => "gone".to_owned(),
        };
        let _ = writeln!(
            out,
            "state: action tick {} {} {} {} {note}",
            r.tick,
            owner_text(r.owner, &r.tag),
            r.action,
            r.kind
        );
    }
}

fn or_none(script: &str) -> &str {
    if script.is_empty() {
        "(no script)"
    } else {
        script
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cotoroid_core::debug_actions::{ActionNote, ActionRecord, QueueView, QueuedView};
    use cotoroid_protocol::{EntityId, ScriptObject};

    #[test]
    fn queues_and_recent_events_print_one_line_each() {
        let owner = ScriptObject::Entity(EntityId::new(3, 0));
        let queues = vec![QueueView {
            owner,
            tag: "kas25_hurt_01".to_owned(),
            actions: vec![QueuedView {
                id: 7,
                kind: "animate".to_owned(),
                started: true,
            }],
        }];
        let recent = [
            ActionRecord {
                tick: 10,
                owner,
                tag: "kas25_hurt_01".to_owned(),
                action: 6,
                kind: "start_conversation".to_owned(),
                note: ActionNote::Queued {
                    by: "k_x".to_owned(),
                },
            },
            ActionRecord {
                tick: 10,
                owner,
                tag: "kas25_hurt_01".to_owned(),
                action: 6,
                kind: "start_conversation".to_owned(),
                note: ActionNote::Cleared {
                    how: "play_animation".to_owned(),
                    by: String::new(),
                },
            },
        ]
        .into_iter()
        .collect();
        let mut out = String::new();
        render_action_lines(&queues, &recent, &mut out);
        assert_eq!(
            out,
            "state: queues 1\n\
             state: queue #3 kas25_hurt_01: 7 animate (started)\n\
             state: actions recent 2\n\
             state: action tick 10 #3 kas25_hurt_01 6 start_conversation queued by k_x\n\
             state: action tick 10 #3 kas25_hurt_01 6 start_conversation cleared (play_animation) in (no script)\n"
        );
    }
}
