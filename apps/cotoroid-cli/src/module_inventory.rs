// SPDX-License-Identifier: GPL-3.0-or-later

//! `module run ... --take TICK:CONTAINER[:ITEM|all] --equip TICK:ITEM[:SLOT]
//! --inventory --item-trace` (ADR-0025 amendment 1, `specs/items.md`
//! section 9).
//!
//! * `--take` schedules `TakeItem` (or `TakeAll`) for the player; the
//!   container must be open and in range at that tick (schedule an
//!   `--interact` on it earlier). CONTAINER is `#N` / `N` (an entity index)
//!   or a tag; ITEM is `#N` / `N` (an item id) or a tag, `all` (the default)
//!   takes everything.
//! * `--close-container` schedules `CloseContainer` (v47, ADR-0045 amendment 1).
//! * `--put` schedules `PutItem` (v33, ADR-0045): ITEM (`#N` / `N` or a tag,
//!   searched in the actor's pack, then the player's) goes from the party's
//!   pack into the open CONTAINER; `@ACTOR` names the leader that does it.
//! * `--equip` schedules `Equip` for the player; ITEM as above (the first
//!   match is searched in the container, then the player's pack, then every
//!   item in id order, all as they are at the **load**); SLOT is a slot
//!   number or a name (`body`, `rightweapon`, ...) and defaults to the first
//!   slot the item's base item allows.
//! * `--inventory` prints the player's pack and equipment at the end.
//!
//! Output is entity ids, item ids, base item ids, slot names and counts;
//! never text from the files.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use anyhow::{Context, bail};
use cotoroid_core::items::{commands::equip_refusal_name, commands::take_refusal_name, slots};
use cotoroid_core::{ScheduledCommand, World};
use cotoroid_protocol::{
    CommandId, CommandOutcome, CoreCommand, CoreEvent, EntityId, ItemId, ItemPlace, ItemView,
    ModuleView, RejectReason, ScriptHook, ScriptObject, ScriptSource,
};

use crate::module_deferred::{Pending, is_placeholder};

/// A slot word: a number, or a K1 slot name (`rightweapon`, `body`, ...).
///
/// # Errors
///
/// A word that is neither.
pub fn parse_slot(word: &str) -> anyhow::Result<u8> {
    let w = word.trim().to_ascii_lowercase();
    if let Ok(n) = w.parse::<u8>() {
        return Ok(n);
    }
    slots::K1_SLOTS
        .iter()
        .find(|(_, n)| slots::slot_name(*n) == w)
        .map(|(_, n)| *n)
        .with_context(|| format!("`{word}` is not a slot number or name"))
}

/// Resolves an item word against the world: `#N` / `N` an item id (not
/// checked: scripts create items during a run), else a tag (ASCII case
/// ignored) of an item that exists at the load. A tag is searched in `prefer`'s holdings first,
/// then in the player's, then over every item in id order.
///
/// # Errors
///
/// No such item.
pub fn resolve_item(
    world: &World,
    word: &str,
    prefer: &[EntityId],
    pending: &mut Pending,
) -> anyhow::Result<ItemId> {
    if let Some(id) = pending.item(word) {
        return Ok(id);
    }
    let w = word.trim();
    let digits = w.strip_prefix('#').unwrap_or(w);
    if let Ok(n) = digits.parse::<u32>() {
        // Not checked against the load: scripts create items during a run
        // (the `--item-trace` lines list their ids) and the core refuses an
        // id that does not exist when the command arrives.
        return Ok(ItemId(n));
    }
    let tagged = |id: ItemId| {
        world
            .item(id)
            .is_some_and(|i| i.tag.eq_ignore_ascii_case(w))
    };
    for owner in prefer {
        if let Some(id) = world
            .inventory_of(*owner)
            .iter()
            .copied()
            .chain(world.items().equipment(*owner).into_iter().map(|(_, i)| i))
            .find(|id| tagged(*id))
        {
            return Ok(id);
        }
    }
    world
        .items()
        .iter()
        .map(|(id, _)| id)
        .find(|id| tagged(*id))
        .with_context(|| {
            format!(
                "no item tagged `{w}` at the load (an item a script creates during the run is named by its id, `#N`)"
            )
        })
}

/// Parses `TICK:CONTAINER[:ITEM|all]` into a `TakeItem` or `TakeAll` of
/// `actor`.
///
/// # Errors
///
/// A malformed word, an unknown container or item.
pub fn parse_take(
    text: &str,
    world: &World,
    view: &ModuleView,
    actor: EntityId,
    pending: &mut Pending,
) -> anyhow::Result<ScheduledCommand> {
    let parts: Vec<&str> = text.split(':').collect();
    if !(2..=3).contains(&parts.len()) {
        bail!("expected TICK:CONTAINER[:ITEM|all], got `{text}`");
    }
    let tick: u64 = parts[0]
        .trim()
        .parse()
        .with_context(|| format!("`{}` is not a tick number", parts[0]))?;
    let container = pending.entity(view, parts[1])?;
    let owners: &[EntityId] = if is_placeholder(container) {
        &[]
    } else {
        &[container]
    };
    let command = match parts.get(2).map(|p| p.trim()) {
        None | Some("") => CoreCommand::TakeAll { actor, container },
        Some(p) if p.eq_ignore_ascii_case("all") => CoreCommand::TakeAll { actor, container },
        Some(p) => CoreCommand::TakeItem {
            actor,
            container,
            item: resolve_item(world, p, owners, pending)?,
        },
    };
    Ok(ScheduledCommand {
        tick,
        id: CommandId(0),
        command,
    })
}

/// Parses `TICK:CONTAINER:ITEM[@ACTOR]` into a `PutItem` of the actor (the
/// player by default).
///
/// # Errors
///
/// A malformed word, an unknown container or item.
pub fn parse_put(
    text: &str,
    world: &World,
    view: &ModuleView,
    player: EntityId,
    pending: &mut Pending,
) -> anyhow::Result<ScheduledCommand> {
    let (body, who) = split_actor(text);
    let parts: Vec<&str> = body.split(':').collect();
    if parts.len() != 3 || parts[2].trim().is_empty() {
        bail!("expected TICK:CONTAINER:ITEM[@ACTOR], got `{text}`");
    }
    let tick: u64 = parts[0]
        .trim()
        .parse()
        .with_context(|| format!("`{}` is not a tick number", parts[0]))?;
    let container = pending.entity(view, parts[1])?;
    let actor = word_actor(who, player, view, pending)?;
    let mut owners = vec![player];
    if !is_placeholder(actor) && actor != player {
        owners.insert(0, actor);
    }
    let item = resolve_item(world, parts[2], &owners, pending)?;
    Ok(ScheduledCommand {
        tick,
        id: CommandId(0),
        command: CoreCommand::PutItem {
            actor,
            container,
            item,
        },
    })
}

/// Parses `TICK:CONTAINER[@ACTOR]` into a `CloseContainer` of the actor (the
/// player by default).
///
/// # Errors
///
/// A malformed word or an unknown container.
pub fn parse_close_container(
    text: &str,
    view: &ModuleView,
    player: EntityId,
    pending: &mut Pending,
) -> anyhow::Result<ScheduledCommand> {
    let (body, who) = split_actor(text);
    let Some((tick, container)) = body.split_once(':') else {
        bail!("expected TICK:CONTAINER[@ACTOR], got `{text}`");
    };
    let tick: u64 = tick
        .trim()
        .parse()
        .with_context(|| format!("`{tick}` is not a tick number"))?;
    let container = pending.entity(view, container)?;
    let actor = word_actor(who, player, view, pending)?;
    Ok(ScheduledCommand {
        tick,
        id: CommandId(0),
        command: CoreCommand::CloseContainer { actor, container },
    })
}

/// Splits an optional `@ACTOR` suffix off a word: the text after the last
/// `@`, when it is not empty and has no path separator, `:` or `.` in it (a
/// choices-file path may contain an `@`).
#[must_use]
pub fn split_actor(text: &str) -> (&str, Option<&str>) {
    match text.rsplit_once('@') {
        Some((head, actor))
            if !actor.trim().is_empty() && !actor.contains(['/', '\\', ':', '.']) =>
        {
            (head, Some(actor))
        }
        _ => (text, None),
    }
}

/// The actor of a word's `@ACTOR` suffix (`#N` / `N` or a tag, deferred to
/// its tick when the entity does not exist at the load, as every entity
/// word), else `default`.
///
/// # Errors
///
/// A suffix that cannot be an entity word.
pub fn word_actor(
    actor: Option<&str>,
    default: EntityId,
    view: &ModuleView,
    pending: &mut Pending,
) -> anyhow::Result<EntityId> {
    match actor {
        Some(w) => pending.entity(view, w),
        None => Ok(default),
    }
}

/// Parses `TICK:ITEM[:SLOT][@ACTOR]` into an `Equip` of the actor (the
/// player by default).
///
/// # Errors
///
/// A malformed word, an unknown item or slot, or an item no slot takes.
pub fn parse_equip(
    text: &str,
    world: &World,
    view: &ModuleView,
    player: EntityId,
    pending: &mut Pending,
) -> anyhow::Result<ScheduledCommand> {
    let (body, who) = split_actor(text);
    let parts: Vec<&str> = body.split(':').collect();
    if !(2..=3).contains(&parts.len()) {
        bail!("expected TICK:ITEM[:SLOT][@ACTOR], got `{text}`");
    }
    let tick: u64 = parts[0]
        .trim()
        .parse()
        .with_context(|| format!("`{}` is not a tick number", parts[0]))?;
    let actor = word_actor(who, player, view, pending)?;
    let item = resolve_item(
        world,
        parts[1],
        &search_order(world, view, actor, player),
        pending,
    )?;
    let slot = match parts.get(2) {
        Some(s) if !s.trim().is_empty() => parse_slot(s)?,
        _ => {
            let view = world.item_view(item).with_context(|| {
                format!("item #{} is not there at the load: give a SLOT", item.0)
            })?;
            slots::first_slot(view.equip_slots)
                .with_context(|| format!("item #{} has no equipable slot", item.0))?
        }
    };
    Ok(ScheduledCommand {
        tick,
        id: CommandId(0),
        command: CoreCommand::Equip { actor, item, slot },
    })
}

/// Parses `TICK:ITEM[@ACTOR]` into an `Unequip` of the actor (the player by
/// default).
///
/// # Errors
///
/// A malformed word or an unknown item.
pub fn parse_unequip(
    text: &str,
    world: &World,
    view: &ModuleView,
    player: EntityId,
    pending: &mut Pending,
) -> anyhow::Result<ScheduledCommand> {
    let (body, who) = split_actor(text);
    let parts: Vec<&str> = body.split(':').collect();
    if parts.len() != 2 {
        bail!("expected TICK:ITEM[@ACTOR], got `{text}`");
    }
    let tick: u64 = parts[0]
        .trim()
        .parse()
        .with_context(|| format!("`{}` is not a tick number", parts[0]))?;
    let actor = word_actor(who, player, view, pending)?;
    let item = resolve_item(
        world,
        parts[1],
        &search_order(world, view, actor, player),
        pending,
    )?;
    Ok(ScheduledCommand {
        tick,
        id: CommandId(0),
        command: CoreCommand::Unequip { actor, item },
    })
}

/// Where a tag is looked for first: the actor (when it exists at the load),
/// the player, then the module's containers.
fn search_order(
    world: &World,
    view: &ModuleView,
    actor: EntityId,
    player: EntityId,
) -> Vec<EntityId> {
    let mut prefer: Vec<EntityId> = view
        .entities
        .iter()
        .filter(|d| world.interactable(d.id).is_some_and(|i| i.has_inventory))
        .map(|d| d.id)
        .collect();
    prefer.insert(0, player);
    if !is_placeholder(actor) && actor != player {
        prefer.insert(0, actor);
    }
    prefer
}

/// The takes of a script as headless Godot words
/// (`--take=TICK:INDEX[:ITEM|all]`, INDEX the container's descriptor
/// index, ITEM an item id).
#[must_use]
pub fn take_words(script: &[ScheduledCommand], view: &ModuleView) -> String {
    script
        .iter()
        .filter_map(|c| match &c.command {
            CoreCommand::TakeAll { container, .. } => {
                let index = view.entities.iter().position(|d| d.id == *container)?;
                Some(format!("{}:{index}:all", c.tick))
            }
            CoreCommand::TakeItem {
                container, item, ..
            } => {
                let index = view.entities.iter().position(|d| d.id == *container)?;
                Some(format!("{}:{index}:{}", c.tick, item.0))
            }
            _ => None,
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// The equips of a script as headless Godot words
/// (`--equip=TICK:ITEM:SLOT`).
#[must_use]
pub fn equip_words(script: &[ScheduledCommand]) -> String {
    script
        .iter()
        .filter_map(|c| match &c.command {
            CoreCommand::Equip { item, slot, .. } => Some(format!("{}:{}:{slot}", c.tick, item.0)),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn reject_text(r: RejectReason) -> String {
    cotoroid_core::control::reject_name(r)
}

fn place_text(p: ItemPlace) -> String {
    match p {
        ItemPlace::Inventory(o) => format!("#{} pack", o.index),
        ItemPlace::Equipped { owner, slot } => {
            format!("#{} slot {}", owner.index, slots::slot_name(slot))
        }
    }
}

fn bases(items: &[ItemView]) -> String {
    let mut by_base: BTreeMap<i32, (u64, u64)> = BTreeMap::new();
    for i in items {
        let e = by_base.entry(i.base_item).or_default();
        e.0 += 1;
        e.1 += u64::from(i.stack);
    }
    if by_base.is_empty() {
        return "none".to_owned();
    }
    by_base
        .iter()
        .map(|(b, (s, u))| format!("{b}:{s}({u})"))
        .collect::<Vec<_>>()
        .join(" ")
}

fn item_command_name(c: &CoreCommand) -> Option<&'static str> {
    match c {
        CoreCommand::TakeItem { .. } => Some("take_item"),
        CoreCommand::TakeAll { .. } => Some("take_all"),
        CoreCommand::PutItem { .. } => Some("put_item"),
        CoreCommand::CloseContainer { .. } => Some("close_container"),
        CoreCommand::Equip { .. } => Some("equip"),
        CoreCommand::Unequip { .. } => Some("unequip"),
        _ => None,
    }
}

/// One line per item fact: the results of the script's item commands,
/// containers opened (with their contents as base items), moves, equips,
/// unequips and the runs of the item hooks.
#[must_use]
pub fn render_trace(events: &[CoreEvent], script: &[ScheduledCommand]) -> String {
    let mine: BTreeMap<CommandId, &'static str> = script
        .iter()
        .filter_map(|c| Some((c.id, item_command_name(&c.command)?)))
        .collect();
    let mut out = String::new();
    for e in events {
        match e {
            CoreEvent::CommandResult { tick, id, outcome } => {
                let Some(name) = mine.get(id) else { continue };
                let what = match outcome {
                    CommandOutcome::Accepted { .. } => "accepted".to_owned(),
                    CommandOutcome::Rejected(r) => format!("rejected {}", reject_text(*r)),
                    CommandOutcome::Superseded => "superseded".to_owned(),
                    _ => "other".to_owned(),
                };
                let _ = writeln!(
                    out,
                    "inventory: tick {} command {} {name} {what}",
                    tick.0, id.0
                );
            }
            CoreEvent::ContainerOpened {
                tick,
                container,
                actor,
                reopened,
                items,
            } => {
                let _ = writeln!(
                    out,
                    "inventory: tick {} container #{} {} by #{}: {} items [{}] ids [{}]",
                    tick.0,
                    container.index,
                    if *reopened { "shown again" } else { "opened" },
                    actor.index,
                    items.len(),
                    bases(items),
                    items
                        .iter()
                        .map(|i| i.item.0.to_string())
                        .collect::<Vec<_>>()
                        .join(" ")
                );
            }
            CoreEvent::ItemMoved {
                tick,
                item,
                held_as,
                from,
                to,
                units,
            } => {
                let _ = writeln!(
                    out,
                    "inventory: tick {} moved item {} (held as {}) from {} to {}, {} units",
                    tick.0,
                    item.0,
                    held_as.0,
                    place_text(*from),
                    place_text(*to),
                    units
                );
            }
            CoreEvent::ItemEquipped {
                tick,
                owner,
                item,
                slot,
                displaced,
            } => {
                let _ = writeln!(
                    out,
                    "inventory: tick {} #{} equipped item {} in slot {} (displaced {})",
                    tick.0,
                    owner.index,
                    item.0,
                    slots::slot_name(*slot),
                    displaced.map_or_else(|| "none".to_owned(), |d| d.0.to_string())
                );
            }
            CoreEvent::ItemUnequipped {
                tick,
                owner,
                item,
                slot,
                held_as,
            } => {
                let _ = writeln!(
                    out,
                    "inventory: tick {} #{} unequipped item {} from slot {} (held as {})",
                    tick.0,
                    owner.index,
                    item.0,
                    slots::slot_name(*slot),
                    held_as.0
                );
            }
            CoreEvent::ScriptRan {
                tick,
                script,
                caller,
                source: ScriptSource::Hook(h),
                outcome,
                instructions,
            } if matches!(
                h,
                ScriptHook::AcquireItem
                    | ScriptHook::UnacquireItem
                    | ScriptHook::InventoryDisturbed
            ) =>
            {
                let who = match caller {
                    ScriptObject::Entity(id) => format!("#{}", id.index),
                    ScriptObject::Module => "module".to_owned(),
                    _ => "area".to_owned(),
                };
                let ok = matches!(outcome, cotoroid_protocol::ScriptOutcome::Completed);
                let _ = writeln!(
                    out,
                    "inventory: tick {} hook {} script {script} on {who} {} ({instructions} instructions)",
                    tick.0,
                    cotoroid_core::items::hooks::hook_name(*h),
                    if ok { "completed" } else { "did not complete" }
                );
            }
            _ => {}
        }
    }
    out
}

/// `--inventory`: the player's pack and equipment as ids and counts.
#[must_use]
pub fn render_inventory(world: &World) -> String {
    let mut out = String::new();
    let Some(player) = world.player() else {
        return "inventory: no player\n".to_owned();
    };
    let pack = world.inventory_view(player);
    let worn = world.equipment_view(player);
    let units: u64 = pack.iter().map(|i| u64::from(i.stack)).sum();
    let _ = writeln!(
        out,
        "inventory: player #{}: pack {} items ({} units) [{}], equipment {} slots",
        player.index,
        pack.len(),
        units,
        bases(&pack),
        worn.len()
    );
    for i in &pack {
        let _ = writeln!(
            out,
            "inventory: pack item {} base {} stack {} tag {} slots 0x{:x}",
            i.item.0,
            i.base_item,
            i.stack,
            if i.tag.is_empty() { "-" } else { &i.tag },
            i.equip_slots
        );
    }
    for w in &worn {
        let _ = writeln!(
            out,
            "inventory: equipped slot {} item {} base {} tag {}",
            slots::slot_name(w.slot),
            w.item.item.0,
            w.item.base_item,
            if w.item.tag.is_empty() {
                "-"
            } else {
                &w.item.tag
            }
        );
    }
    let s = world.item_stats();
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
    let _ = writeln!(
        out,
        "inventory: commands [{}], hooks [{}], equips {}, unequips {}, transfers {}",
        join(&s.commands),
        join(&s.hooks),
        s.equips,
        s.unequips,
        s.transfers
    );
    out
}

/// Names of the two refusal enums, listed for the CLI help text.
#[must_use]
pub fn refusal_names() -> String {
    use cotoroid_protocol::{EquipRefusal, TakeRefusal};
    let take = [
        TakeRefusal::NotAContainer,
        TakeRefusal::NotOpen,
        TakeRefusal::Locked,
        TakeRefusal::OutOfRange,
        TakeRefusal::NoSuchItem,
        TakeRefusal::NotInContainer,
        TakeRefusal::Empty,
    ]
    .map(take_refusal_name);
    let equip = [
        EquipRefusal::NotACreature,
        EquipRefusal::NoSuchItem,
        EquipRefusal::NotPossessed,
        EquipRefusal::NotEquipped,
        EquipRefusal::NonEquippable,
        EquipRefusal::BadSlot,
        EquipRefusal::SlotNotAllowed,
    ]
    .map(equip_refusal_name);
    format!("take: {}; equip: {}", take.join(" "), equip.join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;
    use cotoroid_core::load_module;
    use cotoroid_core::synthetic::{self, SYNTHETIC_MODULE};

    fn loaded() -> cotoroid_core::LoadedModule {
        let m = synthetic::manager().expect("synthetic");
        load_module(&m, SYNTHETIC_MODULE, 0).expect("module")
    }

    #[test]
    fn slots_parse_by_number_and_name() {
        assert_eq!(parse_slot("4").unwrap(), 4);
        assert_eq!(parse_slot("RightWeapon").unwrap(), slots::RIGHT_WEAPON);
        assert_eq!(parse_slot("body").unwrap(), slots::BODY);
        assert!(parse_slot("elbow").is_err());
        assert!(parse_slot("300").is_err());
    }

    #[test]
    fn words_that_do_not_parse_are_errors() {
        let l = loaded();
        let view = l.world.module_view().unwrap();
        let p = view.player;
        let mut pending = crate::module_deferred::Pending::default();
        for bad in ["x:#2", "1", "1:#2:all:more", "1:#abc"] {
            assert!(
                parse_take(bad, &l.world, view, p, &mut pending).is_err(),
                "{bad}"
            );
        }
        for bad in ["x:#1", "1", "1:#0:body:x", "1:nothing"] {
            assert!(
                parse_equip(bad, &l.world, view, p, &mut pending).is_err(),
                "{bad}"
            );
            assert!(
                parse_unequip(bad, &l.world, view, p, &mut pending).is_err(),
                "{bad}"
            );
        }
        for bad in ["1:#2", "x:#2:#3", "1:#2:", "1:#2:#3:#4"] {
            assert!(
                parse_put(bad, &l.world, view, p, &mut pending).is_err(),
                "{bad}"
            );
        }
        for bad in ["9", "x:#2"] {
            assert!(
                parse_close_container(bad, view, p, &mut pending).is_err(),
                "{bad}"
            );
        }
        let close = parse_close_container("9:#2", view, p, &mut pending).unwrap();
        assert_eq!(close.tick, 9);
        assert!(matches!(
            close.command,
            CoreCommand::CloseContainer { actor, .. } if actor == p
        ));
        let put = parse_put("9:#2:#5", &l.world, view, p, &mut pending).unwrap();
        assert_eq!(put.tick, 9);
        assert!(matches!(
            put.command,
            CoreCommand::PutItem {
                item: ItemId(5),
                ..
            }
        ));
        let t = parse_take("7:#2", &l.world, view, p, &mut pending).unwrap();
        assert!(pending.is_empty());
        assert_eq!(t.tick, 7);
        assert!(matches!(t.command, CoreCommand::TakeAll { .. }));
        assert_eq!(take_words(&[t], view), "7:2:all");
    }

    #[test]
    fn actor_suffixes_split_and_resolve() {
        assert_eq!(split_actor("5:#9:body@#3"), ("5:#9:body", Some("#3")));
        assert_eq!(split_actor("5:#9"), ("5:#9", None));
        assert_eq!(
            split_actor("5:/tmp/a@b/c.json"),
            ("5:/tmp/a@b/c.json", None)
        );
        assert_eq!(split_actor("5:x@"), ("5:x@", None));
        let l = loaded();
        let view = l.world.module_view().unwrap();
        let p = view.player;
        let mut pending = crate::module_deferred::Pending::default();
        // The player by default; a number names the item, the slot is given.
        let e = parse_equip("12:#4:body", &l.world, view, p, &mut pending).unwrap();
        assert_eq!(
            e.command,
            CoreCommand::Equip {
                actor: p,
                item: ItemId(4),
                slot: slots::BODY
            }
        );
        // A member that is not there at the load is a placeholder.
        let m = parse_equip("12:#4:body@carth", &l.world, view, p, &mut pending).unwrap();
        let CoreCommand::Equip { actor, item, slot } = m.command else {
            panic!("not an equip");
        };
        assert!(is_placeholder(actor) && item == ItemId(4) && slot == slots::BODY);
        assert_eq!(pending.word(actor), Some("carth"));
        let u = parse_unequip("13:#4@#0", &l.world, view, p, &mut pending).unwrap();
        assert_eq!(
            u.command,
            CoreCommand::Unequip {
                actor: EntityId::new(0, 0),
                item: ItemId(4)
            }
        );
        let u = parse_unequip("13:#4@mission", &l.world, view, p, &mut pending).unwrap();
        assert!(matches!(
            u.command,
            CoreCommand::Unequip { actor, .. } if is_placeholder(actor)
        ));
        assert!(parse_unequip("13:#4:body", &l.world, view, p, &mut pending).is_err());
        assert!(parse_equip("1:#4:body@#x", &l.world, view, p, &mut pending).is_err());
    }

    #[test]
    fn the_inventory_of_an_empty_player_is_empty() {
        let l = loaded();
        let text = render_inventory(&l.world);
        assert!(
            text.starts_with(
                "inventory: player #0: pack 0 items (0 units) [none], equipment 0 slots"
            ),
            "{text}"
        );
        assert!(text.contains("commands [none], hooks [none]"), "{text}");
        assert!(refusal_names().contains("out_of_range"));
    }
}
