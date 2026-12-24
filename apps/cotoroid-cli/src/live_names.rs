// SPDX-License-Identifier: GPL-3.0-or-later

//! Stable names for the entity and item arguments of the `module run` words
//! (chain tools).
//!
//! A handle (`#160`, `#841`) drifts whenever an engine change makes or loses
//! one object earlier in a run. A name does not:
//!
//! * creatures and objects: `tag=NAME[/N]` and `template=NAME[/N]` (the Nth
//!   existing entity in handle order, 1 by default), `living-tag=` and
//!   `living-template=` (dead creatures do not count), and
//!   `role=leader`, `role=player`, `role=party/N`, `role=follower/N`, `role=store` (the open one), `role=bag/N` (the Nth body bag from the leader)
//!   (the Nth party member, or the Nth that is not the leader);
//! * items: `item=NAME[/N]`, a tag or a template resref, the Nth match in the
//!   place the word looks: the actor's pack and then the other party
//!   members' packs (`--use-item`, `--equip`, `--put`, `--sell`), the worn
//!   items (`--unequip`), the open container (`--take`) or the store's stock
//!   (`--buy`).
//!
//! Both resolve at the tick the word fires, in the world as it is then. A
//! plain tag (no `=`) keeps its old meaning, so no existing word changes.
//! [`name_entity`] and [`name_item`] go the other way (a handle to its name),
//! for converting existing words.

use cotoroid_core::World;
use cotoroid_protocol::{EntityId, EntityKind, ItemId};

/// What a name word asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Selector<'a> {
    Tag { name: &'a str, living: bool },
    Template { name: &'a str, living: bool },
    Role(Role),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Role {
    Leader,
    Player,
    Party,
    Follower,
    /// The store open now.
    Store,
    /// A body bag, nearest to the leader first.
    Bag,
}

const PREFIXES: [&str; 11] = [
    "outfit=",
    "patch=",
    "loot=",
    "rest=",
    "fight=",
    "tag=",
    "template=",
    "living-tag=",
    "living-template=",
    "role=",
    "item=",
];

/// Whether `word` is in one of the name forms of this module.
#[must_use]
pub fn is_name_word(word: &str) -> bool {
    let w = word.trim();
    PREFIXES.iter().any(|p| w.starts_with(p))
}

/// Whether a whole command-line word (`TICK:ARG:ARG...`) uses a name form in
/// any of its parts (parts are split at `:` and at the `@` of an actor).
#[must_use]
pub fn word_has_name(text: &str) -> bool {
    text.split([':', '@']).any(is_name_word)
}

fn split_count(rest: &str) -> Option<(&str, usize)> {
    match rest.rsplit_once('/') {
        Some((name, n)) => {
            let n: usize = n.trim().parse().ok()?;
            (n >= 1).then_some((name.trim(), n))
        }
        None => Some((rest.trim(), 1)),
    }
}

fn parse(word: &str) -> Option<(Selector<'_>, usize)> {
    let w = word.trim();
    for (prefix, living, template) in [
        ("tag=", false, false),
        ("template=", false, true),
        ("living-tag=", true, false),
        ("living-template=", true, true),
    ] {
        if let Some(rest) = w.strip_prefix(prefix) {
            let (name, n) = split_count(rest)?;
            if name.is_empty() {
                return None;
            }
            let selector = if template {
                Selector::Template { name, living }
            } else {
                Selector::Tag { name, living }
            };
            return Some((selector, n));
        }
    }
    let rest = w.strip_prefix("role=")?;
    let (name, n) = split_count(rest)?;
    let role = match name.to_ascii_lowercase().as_str() {
        "leader" => Role::Leader,
        "player" => Role::Player,
        "party" => Role::Party,
        "follower" => Role::Follower,
        "store" => Role::Store,
        "bag" => Role::Bag,
        _ => return None,
    };
    Some((Selector::Role(role), n))
}

pub(crate) fn descriptors(world: &World) -> Vec<&cotoroid_protocol::EntityDescriptor> {
    let loaded = world.module_view().map(|v| v.entities.iter());
    loaded
        .into_iter()
        .flatten()
        .chain(world.created_descriptors().iter())
        .collect()
}

/// `focus=TAG` of a fight word: whether `id` carries that tag (case-insensitive).
pub(crate) fn has_tag(world: &World, id: EntityId, tag: &str) -> bool {
    descriptors(world).into_iter().any(|d| {
        d.id == id
            && d.tag
                .as_deref()
                .is_some_and(|t| t.eq_ignore_ascii_case(tag))
    })
}

/// Whether `id`'s tag starts with `prefix` (any case).
pub(crate) fn has_tag_prefix(world: &World, id: EntityId, prefix: &str) -> bool {
    descriptors(world).into_iter().any(|d| {
        d.id == id
            && d.tag.as_deref().is_some_and(|t| {
                t.get(..prefix.len())
                    .is_some_and(|h| h.eq_ignore_ascii_case(prefix))
            })
    })
}

/// Resolves an entity name word in `world`. `None`: not a name word (the
/// caller treats it as a handle or a plain tag); `Some(None)`: a name word
/// that names nothing now; `Some(Some(id))`: the entity.
#[must_use]
pub fn resolve_entity_name(world: &World, word: &str) -> Option<Option<EntityId>> {
    if !is_name_word(word) || word.trim().starts_with("item=") {
        return None;
    }
    let Some((selector, n)) = parse(word) else {
        return Some(None);
    };
    let found = match selector {
        Selector::Role(role) => {
            let c = world.control();
            match role {
                Role::Leader => (n == 1).then(|| c.leader()).flatten(),
                Role::Player => (n == 1).then(|| world.player()).flatten(),
                Role::Party => c.party().get(n - 1).copied(),
                Role::Bag => {
                    let from = c.leader().and_then(|l| world.entity_position(l));
                    let mut bags: Vec<(i128, EntityId)> = descriptors(world)
                        .into_iter()
                        .filter(|d| {
                            // A bag has the body's index on a later generation and no name.
                            d.id.generation > 0
                                && d.kind == EntityKind::Placeable
                                && d.tag.as_deref().is_none_or(str::is_empty)
                                && world.contains(d.id)
                        })
                        .filter_map(|d| {
                            let (f, p) = (from?, world.entity_position(d.id)?);
                            let (x, y) = (i128::from(p.x_mm - f.x_mm), i128::from(p.y_mm - f.y_mm));
                            Some((x * x + y * y, d.id))
                        })
                        .collect();
                    bags.sort();
                    bags.get(n - 1).map(|(_, id)| *id)
                }
                Role::Store => (n == 1)
                    .then(|| world.open_store_session().map(|s| s.store))
                    .flatten(),
                Role::Follower => c
                    .party()
                    .iter()
                    .copied()
                    .filter(|m| Some(*m) != c.leader())
                    .nth(n - 1),
            }
        }
        Selector::Tag { name, living } | Selector::Template { name, living } => {
            let by_template = matches!(selector, Selector::Template { .. });
            let mut all: Vec<EntityId> = descriptors(world)
                .into_iter()
                .filter(|d| {
                    let field = if by_template { &d.template } else { &d.tag };
                    field
                        .as_deref()
                        .is_some_and(|t| t.eq_ignore_ascii_case(name))
                })
                .map(|d| d.id)
                .filter(|id| world.contains(*id) && !(living && world.is_dead(*id)))
                .collect();
            all.sort();
            all.dedup();
            all.get(n - 1).copied()
        }
    };
    Some(found)
}

/// Where an item word looks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemPlace {
    /// The actor's pack, then the other party members' packs.
    Pack(EntityId),
    /// The items the actor wears.
    Worn(EntityId),
    /// An open container's contents.
    Container(EntityId),
    /// A store's stock.
    Store(EntityId),
}

fn item_candidates(world: &World, place: ItemPlace) -> Vec<ItemId> {
    match place {
        ItemPlace::Pack(actor) => {
            let mut v: Vec<ItemId> = world.inventory_of(actor).to_vec();
            for m in world.control().party() {
                if *m != actor {
                    v.extend_from_slice(world.inventory_of(*m));
                }
            }
            v
        }
        ItemPlace::Worn(actor) => world
            .items()
            .equipment(actor)
            .into_iter()
            .map(|(_, i)| i)
            .collect(),
        ItemPlace::Container(c) => world.inventory_of(c).to_vec(),
        ItemPlace::Store(s) => world.stock_view(s).iter().map(|e| e.item.item).collect(),
    }
}

fn item_matches(world: &World, id: ItemId, name: &str) -> bool {
    world.item(id).is_some_and(|i| {
        i.tag.eq_ignore_ascii_case(name)
            || i.template
                .as_deref()
                .is_some_and(|t| t.eq_ignore_ascii_case(name))
    })
}

/// Every item that the name part of an item word (`NAME`, no `/N` rank) matches in `place`, in
/// the order of the place; `None` when the word carries a rank (`NAME/N`: that one item only).
#[must_use]
pub fn resolve_item_matches(world: &World, name: &str, place: ItemPlace) -> Option<Vec<ItemId>> {
    if name
        .trim()
        .rsplit_once('/')
        .is_some_and(|(_, n)| n.trim().parse::<usize>().is_ok())
    {
        return None;
    }
    Some(
        item_candidates(world, place)
            .into_iter()
            .filter(|id| item_matches(world, *id, name.trim()))
            .collect(),
    )
}

/// Resolves the name part of an item word (`NAME[/N]`, without `item=`).
#[must_use]
pub fn resolve_item_name(world: &World, name: &str, place: ItemPlace) -> Option<ItemId> {
    let (name, n) = split_count(name)?;
    item_candidates(world, place)
        .into_iter()
        .filter(|id| item_matches(world, *id, name))
        .nth(n - 1)
}

/// The name word for an entity as it is now (the converse of
/// [`resolve_entity_name`]): `role=player` for the player, else a tag (a
/// template when the tag is empty), `living-` for a living creature, with its
/// rank among the matches in handle order when there are several.
#[must_use]
pub fn name_entity(world: &World, id: EntityId) -> Option<String> {
    if world.player() == Some(id) {
        return Some("role=player".to_owned());
    }
    let all = descriptors(world);
    let me = all.iter().find(|d| d.id == id)?;
    let (by_template, key) = match (me.tag.as_deref(), me.template.as_deref()) {
        (Some(t), _) if !t.is_empty() => (false, t),
        (_, Some(t)) if !t.is_empty() => (true, t),
        _ => return None,
    };
    let living = me.kind == EntityKind::Creature && !world.is_dead(id);
    let mut same: Vec<EntityId> = all
        .iter()
        .filter(|d| {
            let f = if by_template { &d.template } else { &d.tag };
            f.as_deref().is_some_and(|t| t.eq_ignore_ascii_case(key))
        })
        .map(|d| d.id)
        .filter(|e| world.contains(*e) && !(living && world.is_dead(*e)))
        .collect();
    same.sort();
    same.dedup();
    let rank = same.iter().position(|e| *e == id)? + 1;
    let prefix = format!(
        "{}{}",
        if living { "living-" } else { "" },
        if by_template { "template" } else { "tag" }
    );
    Some(if same.len() == 1 {
        format!("{prefix}={key}")
    } else {
        format!("{prefix}={key}/{rank}")
    })
}

/// The name word for an item as it is now in `place`: `item=` and a template
/// resref (the tag when it has none), with its rank among the matches.
#[must_use]
pub fn name_item(world: &World, id: ItemId, place: ItemPlace) -> Option<String> {
    let it = world.item(id)?;
    let key = it
        .template
        .clone()
        .filter(|t| !t.is_empty())
        .unwrap_or_else(|| it.tag.clone());
    if key.is_empty() {
        return None;
    }
    let rank = item_candidates(world, place)
        .into_iter()
        .filter(|c| item_matches(world, *c, &key))
        .position(|c| c == id)?
        + 1;
    Some(if rank == 1 {
        format!("item={key}")
    } else {
        format!("item={key}/{rank}")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn name_forms_are_recognised_and_plain_words_are_not() {
        for w in [
            "tag=a",
            "template=x/2",
            "living-tag=a",
            "role=leader",
            "item=m/3",
        ] {
            assert!(is_name_word(w), "{w}");
        }
        for w in ["#160", "160", "end_reinforce1", "tagx", "after:combat-end"] {
            assert!(!is_name_word(w), "{w}");
        }
        assert!(word_has_name("5:#1:item=medpac/2"));
        assert!(word_has_name("5:#1:#2@role=leader"));
        assert!(!word_has_name("5:#1:#2"));
    }

    #[test]
    fn counts_and_roles_parse() {
        assert_eq!(
            parse("tag=Gamorrean/3"),
            Some((
                Selector::Tag {
                    name: "Gamorrean",
                    living: false
                },
                3
            ))
        );
        assert_eq!(
            parse("living-template=x"),
            Some((
                Selector::Template {
                    name: "x",
                    living: true
                },
                1
            ))
        );
        assert_eq!(
            parse("role=party/2"),
            Some((Selector::Role(Role::Party), 2))
        );
        assert_eq!(parse("role=store"), Some((Selector::Role(Role::Store), 1)));
        assert_eq!(parse("role=bag/2"), Some((Selector::Role(Role::Bag), 2)));
        assert_eq!(parse("role=boss"), None);
        assert_eq!(parse("tag=x/0"), None);
        assert_eq!(parse("tag="), None);
    }
}
