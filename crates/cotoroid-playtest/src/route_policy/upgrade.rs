// SPDX-License-Identifier: GPL-3.0-or-later

//! Upgrading gear at a workbench (route-v45).
//!
//! Custom upgraded weapons are the strongest gear of the game, and until
//! route-v45 the bot closed the upgrade screen without installing anything and
//! never went to a workbench. Two parts:
//!
//! * **The screen.** While the upgrade screen is open the bot reads
//!   `Query::UpgradeScreen`, then `Query::UpgradeItem` for the items with an
//!   empty slot, and installs a fitting pack upgrade into an empty ordinary
//!   slot (never a colour slot). Worn items come
//!   first (main hand, off hand, body, the rest), then pack items, weapons
//!   first. An upgrade that turns a hidden property on is preferred. Each
//!   `(host, slot, upgrade)` is tried once, so a refusal cannot loop; when
//!   nothing is left to try the screen is closed.
//!   (route-v164) Of several fits the one worth most goes in, the leader's gear
//!   is served first, and a part of worn gear is taken out when the pack holds
//!   a dearer one of its type: within a type the game prices parts by strength.
//! * **Crafting (route-v122, KotOR II).** When nothing is left to install, the
//!   bot reads `Query::CraftScreen` and makes an upgrade for an empty slot of
//!   what the party wears, the leader's gear first, sharing the components out
//!   over the slots it can fill. The new upgrade is installed as any other; a
//!   recipe is used once.
//! * **The bench.** A placeable whose event script (or one it runs) calls
//!   `ShowUpgradeScreen` is read from the plot graph, as healers are, never
//!   by tag. Out of a fight, in a module with one, the bot asks
//!   `Query::UpgradeItem` of what the party wears (a query that answers with
//!   the screen shut) and walks to the bench when a pack item fits an empty
//!   slot. A bench is not used again in a module until the party's pack has
//!   changed.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};

use cotoroid_content::plot::{NodeId, PLOT_PART_COST, PlotGraph};
use cotoroid_protocol::PackOffer;
use cotoroid_protocol::{
    CoreCommand, CraftScreenView, EntityId, ItemId, ItemView, PlayContext, Query, QueryResult,
    QueueMode, UpgradeHostView, UpgradeItemView, UpgradeSlotKind,
};

use super::shop::SalePick;
use super::{
    ActiveIntent, Decision, DecisionReason, Fight, Frame, GoalInfo, Observation, RoutePolicy,
};

/// The most items asked about in one round of the screen.
const MAX_HOSTS_ASKED: usize = 40;
/// The most orders to walk to a bench in one module.
const MAX_BENCH_ORDERS: u32 = 4;
/// `INVENTORY_SLOT_*` numbers of the main hand, the off hand and the body.
const SLOT_MAIN_HAND: u32 = 4;
const SLOT_OFF_HAND: u32 = 5;
const SLOT_BODY: u32 = 1;

/// What a part is made for: a slot of this type, and (route-v169) what the part
/// has to be worth, more than 0 where a weak one is in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct CraftWant {
    upgrade_type: u8,
    above: u32,
}

/// What the upgrade rules remember.
#[derive(Debug, Default)]
pub(super) struct UpgradeState {
    /// `(host, slot, upgrade)` installs ordered; none is ordered twice.
    tried: BTreeSet<(ItemId, u8, ItemId)>,
    /// (route-v164) `(host, slot, row)` parts taken out for a better one.
    taken_out: BTreeSet<(ItemId, u8, u16)>,
    /// (route-v166) Spare items broken down for their pieces.
    broken: BTreeSet<ItemId>,
    /// (route-v166) Gear options to read before something is broken down.
    break_ask: Option<(EntityId, Vec<ItemId>)>,
    /// (route-v164) The tags of the pack the bench probe was asked for.
    probed_tags: BTreeSet<String>,
    /// (route-v122) The upgrade types of the empty slots to craft for, best
    /// first, while the recipes are asked for.
    craft_wants: Option<Vec<CraftWant>>,
    /// (route-v122) The open screen refuses installs (the half of a KotOR II
    /// workbench that only makes items) or making (the other half).
    no_install: bool,
    no_making: bool,
    /// (route-v122) The recipes made; none is made twice.
    crafted: BTreeSet<u16>,
    /// The pack the bench probe was asked for, until it is answered.
    probing: Option<Vec<ItemId>>,
    /// The pack the bench probe was last answered for.
    probed: Option<Vec<ItemId>>,
    /// The pack for which an untried fit exists: worth a trip to a bench.
    wanted: Option<Vec<ItemId>>,
    /// The pack seen by the bench rule this module visit.
    last_pack: Vec<ItemId>,
    /// (v46) `(slot, row)` swoop equips ordered; none is ordered twice.
    swoop_tried: BTreeSet<(i32, i32)>,
    /// Per module, the pack the party had when a screen was last opened there.
    visited: BTreeMap<String, Vec<ItemId>>,
    /// Orders to walk to a bench, per module.
    bench_orders: BTreeMap<String, u32>,
    /// The workbench nodes of the module last read.
    bench_nodes: Option<(String, Vec<NodeId>)>,
}

/// How early a host is upgraded: worn before packed, then main hand, off hand,
/// body, the rest; of two alike, the leader's first (route-v164).
fn host_rank(h: &UpgradeHostView, leader: EntityId) -> (u8, u8, u8) {
    let mask = h.item.equip_slots;
    let has = |slot: u32| mask & (1 << slot) != 0;
    let kind = if has(SLOT_MAIN_HAND) {
        0
    } else if has(SLOT_OFF_HAND) {
        1
    } else if has(SLOT_BODY) {
        2
    } else {
        3
    };
    (
        u8::from(h.equipped_by.is_none()),
        kind,
        u8::from(h.equipped_by != Some(leader)),
    )
}

/// (route-v170) Whether the part `row` in `it` gives way to one worth `cost`. A
/// part that turns a property of its host on stays in, but for a plot part (the
/// personal crystal), and that one goes to the main character's gear only.
fn gives_way(it: &UpgradeItemView, row: u16, cost: u32, player: EntityId, g: &PlotGraph) -> bool {
    let plot = cost >= PLOT_PART_COST;
    g.upgrade_cost(row) < cost
        && (!plot || it.equipped_by == Some(player))
        && (plot || !it.gates.iter().any(|g| g.active && g.row == row))
}

/// (route-v164) The worn part to take out, as `(host, slot, row)`: the pack
/// holds a dearer one of its type ([`gives_way`]) and the item has no empty slot
/// for it. The cheapest goes first.
fn next_removal(
    taken_out: &BTreeSet<(ItemId, u8, u16)>,
    items: &[&UpgradeItemView],
    pack: &BTreeSet<String>,
    graph: &PlotGraph,
    player: EntityId,
) -> Option<(ItemId, u8, u16)> {
    let worn = items.iter().filter(|i| i.equipped_by.is_some());
    worn.flat_map(|it| it.slots.iter().map(move |s| (it, s)))
        .filter(|(_, s)| s.kind == UpgradeSlotKind::Upgrade)
        .filter_map(|(it, s)| s.installed.as_ref().map(|i| (it, s, i.row)))
        .filter(|(it, s, row)| {
            !taken_out.contains(&(it.item.item, s.slot, *row))
                && graph.upgrade_parts.contains_key(row)
                && !it.slots.iter().any(|o| {
                    o.kind == UpgradeSlotKind::Upgrade
                        && o.upgrade_type == s.upgrade_type
                        && o.installed.is_none()
                })
                && graph.upgrade_parts.values().any(|p| {
                    p.upgrade_type == s.upgrade_type
                        && pack.contains(&p.tag)
                        && gives_way(it, *row, p.cost, player, graph)
                })
        })
        .min_by_key(|(_, _, row)| graph.upgrade_cost(*row))
        .map(|(it, s, row)| (it.item.item, s.slot, row))
}

/// (route-v166) The part to take out of gear nobody wears, as `(host, slot,
/// row)`: a worn item has room for its type, empty or with a cheaper part, and
/// the loose parts hold none as good. The dearest comes first. New armour was
/// worn bare while the old kept its parts in the pack. (route-v170) A plot part
/// comes out of a companion's gear too.
fn next_recovery(
    taken_out: &BTreeSet<(ItemId, u8, u16)>,
    items: &[&UpgradeItemView],
    pack: &BTreeSet<String>,
    graph: &PlotGraph,
    player: EntityId,
) -> Option<(ItemId, u8, u16)> {
    let loose = |t: u8| {
        let held = graph.upgrade_parts.values();
        held.filter(|p| p.upgrade_type == t && pack.contains(&p.tag))
            .map(|p| p.cost)
            .max()
            .unwrap_or(0)
    };
    let parts = || {
        items
            .iter()
            .flat_map(|i| i.slots.iter().map(move |s| (i, s)))
            .filter(|(_, s)| s.kind == UpgradeSlotKind::Upgrade)
    };
    parts()
        .filter_map(|(it, s)| s.installed.as_ref().map(|i| (it, s, i.row)))
        .filter(|(it, s, row)| {
            let cost = graph.upgrade_cost(*row);
            let plot = cost >= PLOT_PART_COST;
            let spare = it.equipped_by.is_none_or(|o| plot && o != player);
            spare
                && !taken_out.contains(&(it.item.item, s.slot, *row))
                && cost > loose(s.upgrade_type)
                && parts().any(|(w, ws)| {
                    ws.upgrade_type == s.upgrade_type
                        && (w.equipped_by == Some(player) || !plot && w.equipped_by.is_some())
                        && ws
                            .installed
                            .as_ref()
                            .is_none_or(|i| gives_way(w, i.row, cost, player, graph))
                })
        })
        .min_by_key(|(_, _, row)| Reverse(graph.upgrade_cost(*row)))
        .map(|(it, s, row)| (it.item.item, s.slot, row))
}

/// The tags of these items, as the graph writes them.
fn tags<'a>(items: impl Iterator<Item = &'a ItemView>) -> BTreeSet<String> {
    items.map(|i| i.tag.to_ascii_lowercase()).collect()
}

/// The next install in the items, in the order they were asked: the first
/// empty ordinary slot with an untried fit, the best fit of it.
fn next_install(
    tried: &BTreeSet<(ItemId, u8, ItemId)>,
    items: &[&UpgradeItemView],
    graph: &PlotGraph,
    player: EntityId,
) -> Option<(ItemId, u8, ItemId)> {
    let plot = |row: u16| graph.upgrade_cost(row) >= PLOT_PART_COST;
    for it in items {
        for slot in &it.slots {
            if slot.kind != UpgradeSlotKind::Upgrade || slot.installed.is_some() {
                continue;
            }
            let fit = slot
                .fits
                .iter()
                .filter(|c| !tried.contains(&(it.item.item, slot.slot, c.item.item)))
                // (route-v170) The personal crystal is of use to its owner only.
                .filter(|c| !plot(c.row) || it.equipped_by == Some(player))
                // `false < true`: a plot part, then the one that activates a
                // property, then (route-v164) the one worth most.
                .min_by_key(|c| {
                    let cost = graph.upgrade_cost(c.row);
                    (!plot(c.row), !c.activates, Reverse(cost))
                });
            if let Some(c) = fit {
                return Some((it.item.item, slot.slot, c.item.item));
            }
        }
    }
    None
}

/// (route-v122) The upgrade types of the empty ordinary slots of worn items,
/// the leader's first, then as [`host_rank`] orders the items. With
/// `kept_for_later` (a screen without installs) a slot some pack item fits is
/// no longer empty; each pack item fills one.
fn empty_worn_slots(
    items: &[&UpgradeItemView],
    leader: EntityId,
    kept_for_later: bool,
) -> Vec<CraftWant> {
    let mut placed: BTreeSet<ItemId> = BTreeSet::new();
    let mut worn: Vec<_> = items.iter().filter(|i| i.equipped_by.is_some()).collect();
    // Stable: the items were asked in the order of their rank.
    worn.sort_by_key(|i| i.equipped_by != Some(leader));
    worn.iter()
        .flat_map(|i| &i.slots)
        .filter(|s| s.kind == UpgradeSlotKind::Upgrade && s.installed.is_none())
        .filter(|s| {
            let next = s.fits.iter().map(|c| c.item.item);
            !(kept_for_later
                && next
                    .into_iter()
                    .any(|i| !placed.contains(&i) && placed.insert(i)))
        })
        .map(|s| CraftWant {
            upgrade_type: s.upgrade_type,
            above: 0,
        })
        .collect()
}

/// (route-v169) The filled slots of what the leader wears, the cheapest part
/// first: a part worth twice as much is made for one, unless the pack holds a
/// dearer one already or a property of the item waits for the one that is in.
fn weak_worn_slots(
    items: &[&UpgradeItemView],
    leader: EntityId,
    pack: &BTreeSet<String>,
    graph: &PlotGraph,
) -> Vec<CraftWant> {
    let mut weak: Vec<CraftWant> = items
        .iter()
        .filter(|i| i.equipped_by == Some(leader))
        .flat_map(|i| i.slots.iter().map(move |s| (i, s)))
        .filter(|(_, s)| s.kind == UpgradeSlotKind::Upgrade)
        .filter_map(|(i, s)| {
            let row = s.installed.as_ref()?.row;
            let cost = graph.upgrade_parts.get(&row)?.cost;
            let gated = i.gates.iter().any(|g| g.active && g.row == row);
            let loose = graph.upgrade_parts.values().any(|p| {
                p.upgrade_type == s.upgrade_type && p.cost > cost && pack.contains(&p.tag)
            });
            (!gated && !loose).then_some(CraftWant {
                upgrade_type: s.upgrade_type,
                above: cost.saturating_mul(2),
            })
        })
        .collect();
    weak.sort_by_key(|w| w.above);
    weak
}

/// (route-v122) The recipe to make for the first slot one can be made for: the
/// dearest within the slot's share of the pieces, else the cheapest.
fn recipe_to_make(
    view: &CraftScreenView,
    wants: &[CraftWant],
    made: &BTreeSet<u16>,
    graph: &PlotGraph,
) -> Option<u16> {
    if view.creation_disabled {
        return None;
    }
    let worth = |template: &str| {
        let mut parts = graph.upgrade_parts.values();
        parts
            .find(|p| p.template.eq_ignore_ascii_case(template))
            .map_or(0, |p| p.cost)
    };
    let fits = |want: CraftWant| {
        view.recipes.iter().filter(move |r| {
            r.upgrade_type == Some(want.upgrade_type)
                && (want.above == 0 || worth(&r.template) > want.above)
                && r.skill_met
                && r.affordable
                && r.template_known
                && !made.contains(&r.recipe)
        })
    };
    let open: Vec<CraftWant> = wants
        .iter()
        .copied()
        .filter(|w| fits(*w).next().is_some())
        .collect();
    let share = view.pieces / u32::try_from(open.len()).ok()?.max(1);
    let want = *open.first()?;
    fits(want)
        .filter(|r| r.cost <= share)
        .max_by_key(|r| (r.cost, Reverse(r.recipe)))
        .or_else(|| fits(want).min_by_key(|r| (r.cost, r.recipe)))
        .map(|r| r.recipe)
}

fn screen_decision(
    queries: Vec<Query>,
    commands: Vec<CoreCommand>,
    code: &str,
    explanation: String,
) -> Decision {
    Decision {
        queries,
        commands,
        reasons: vec![DecisionReason {
            code: code.to_string(),
            explanation,
        }],
        goal: Some(GoalInfo {
            kind: "screen".to_string(),
            target_node: None,
            entity_id: None,
            summary: "upgrade gear".to_string(),
        }),
        ..Decision::default()
    }
}

fn upgrade_items<'a>(obs: &'a Observation<'_>) -> Vec<&'a UpgradeItemView> {
    obs.query_results
        .iter()
        .filter_map(|r| match r {
            QueryResult::UpgradeItem(Some(v)) => Some(v),
            _ => None,
        })
        .collect()
}

impl RoutePolicy {
    /// A screen opened while something was under way. What was used is done
    /// with. (route-v69) What the leader was still walking to is not: a screen
    /// that a conversation opens comes a few ticks after it, when the next
    /// goal is already under way, and that goal keeps its try.
    fn screen_ends_intent(&mut self) {
        let Some(intent) = self.active_intent.take() else {
            return;
        };
        if self.last_completed.is_none_or(|t| t == intent.target) {
            self.visited_interacts.insert(intent.target);
        } else {
            self.placeable_uses.remove(&intent.target);
        }
    }

    /// (route-v166) The next spare item to break down, or the gear options to
    /// read first: what a store would be sold, while the party has money enough.
    /// An upgrade part is never broken down.
    fn next_breakdown(&self, obs: &Observation<'_>, view: &CraftScreenView) -> Option<SalePick> {
        if !self.breaks_down() || view.creation_disabled {
            return None;
        }
        let part = |tag: &str| {
            let mut parts = obs.graph.upgrade_parts.values();
            parts.any(|p| p.tag.eq_ignore_ascii_case(tag))
        };
        let spare: Vec<_> = view
            .breakdown
            .iter()
            .filter(|b| !self.upgrades.broken.contains(&b.item.item) && !part(&b.item.tag))
            .collect();
        let pack: Vec<&ItemView> = spare.iter().map(|b| &b.item).collect();
        let offers: Vec<PackOffer> = spare
            .iter()
            .map(|b| PackOffer {
                item: b.item.item,
                price: b.gives,
                refusal: None,
            })
            .collect();
        Some(self.sale_pick(&offers, &pack, &obs.snapshot.control.party))
    }

    /// A workbench opened the upgrade screen: install what fits, then close
    /// it (route-v45; before, it was closed at once).
    pub(super) fn rule_upgrade_screen(
        &mut self,
        obs: &Observation<'_>,
        leader: EntityId,
    ) -> Option<Decision> {
        if obs.snapshot.control.context != PlayContext::UpgradeScreen {
            return None;
        }
        self.screen_ends_intent();
        // This bench is used for this pack, whatever comes of it.
        let module = obs.module.module.to_ascii_lowercase();
        let last = self.upgrades.last_pack.clone();
        self.upgrades.visited.insert(module, last);
        self.upgrades.wanted = None;

        let close = |why: &str| {
            screen_decision(
                Vec::new(),
                vec![CoreCommand::CloseUpgradeScreen { actor: leader }],
                "close_upgrade_screen",
                why.to_string(),
            )
        };
        // (route-v166) What the gear to break down is worth to its wearers.
        if let Some((actor, gear)) = self.upgrades.break_ask.take() {
            for item in &gear {
                self.gear_asked.insert((actor, *item));
            }
            let mut read = false;
            for r in obs.query_results {
                if let QueryResult::ItemOptions(o) = r {
                    read = true;
                    if let Some(o) = o {
                        self.gear_options.insert((actor, o.item), o.clone());
                    }
                }
            }
            let queries = gear
                .iter()
                .map(|item| Query::ItemOptions { actor, item: *item })
                .collect();
            if !read {
                self.upgrades.break_ask = Some((actor, gear));
            }
            return Some(screen_decision(
                if read { Vec::new() } else { queries },
                Vec::new(),
                "read_spare_gear",
                format!("reading the gear options for {actor:?}"),
            ));
        }
        // (route-v122) The recipes asked for below.
        if self.upgrades.craft_wants.is_some() && obs.query_results.is_empty() {
            return Some(screen_decision(
                if self.crafts {
                    vec![Query::CraftScreen, Query::Credits]
                } else {
                    vec![Query::CraftScreen]
                },
                Vec::new(),
                "read_recipes",
                "reading what could be made for the empty slots".to_string(),
            ));
        }
        if let Some(wants) = self.upgrades.craft_wants.take() {
            for r in obs.query_results {
                if let QueryResult::Credits(c) = r {
                    self.credits = Some(*c);
                }
            }
            let spare = obs.query_results.iter().find_map(|r| match r {
                QueryResult::CraftScreen(Some(v)) => self.next_breakdown(obs, v),
                _ => None,
            });
            match spare {
                Some(SalePick::Sell(item, gives, _)) => {
                    self.upgrades.broken.insert(item);
                    self.upgrades.craft_wants = Some(wants);
                    return Some(screen_decision(
                        Vec::new(),
                        vec![CoreCommand::BreakDownItem {
                            actor: leader,
                            item,
                        }],
                        "break_down_spare",
                        format!("breaking {item:?} down for {gives} piece(s)"),
                    ));
                }
                Some(SalePick::Ask(actor, items)) => {
                    self.upgrades.craft_wants = Some(wants);
                    self.upgrades.break_ask = Some((actor, items));
                    // Asked on the next tick: this one's questions are spent.
                    return Some(screen_decision(
                        Vec::new(),
                        Vec::new(),
                        "spare_gear_unread",
                        "gear options are read before anything is broken down".to_string(),
                    ));
                }
                _ => {}
            }
            let recipe = obs.query_results.iter().find_map(|r| match r {
                QueryResult::CraftScreen(Some(v)) => {
                    recipe_to_make(v, &wants, &self.upgrades.crafted, obs.graph)
                }
                _ => None,
            });
            let Some(recipe) = recipe else {
                return Some(close(
                    "nothing left to install or make; closing the upgrade screen",
                ));
            };
            self.upgrades.crafted.insert(recipe);
            return Some(screen_decision(
                Vec::new(),
                vec![CoreCommand::CraftItem {
                    actor: leader,
                    recipe,
                }],
                "craft_upgrade",
                format!("making recipe {recipe} for an empty slot of worn gear"),
            ));
        }
        let items = upgrade_items(obs);
        if !items.is_empty() {
            // Each install of a screen without installs would be refused, and the
            // refusal would mark a good fit as tried for the next bench.
            let player = obs.module.player;
            let install = (!self.upgrades.no_install)
                .then(|| next_install(&self.upgrades.tried, &items, obs.graph, player))
                .flatten();
            let out = &self.upgrades.taken_out;
            let pack = tags(obs.query_results.iter().flat_map(|r| match r {
                QueryResult::Inventory(pack) => pack.as_slice(),
                _ => &[],
            }));
            // Before any install, or the better part went into a spare weapon.
            if !self.upgrades.no_install
                && let Some((host, slot, row)) = next_removal(out, &items, &pack, obs.graph, player)
                    .or_else(|| next_recovery(out, &items, &pack, obs.graph, player))
            {
                self.upgrades.taken_out.insert((host, slot, row));
                return Some(screen_decision(
                    Vec::new(),
                    vec![CoreCommand::RemoveUpgrade {
                        actor: leader,
                        host,
                        slot,
                    }],
                    "remove_upgrade",
                    format!("taking part {row} out of slot {slot} of {host:?} for a better one"),
                ));
            }
            return Some(match install {
                Some((host, slot, upgrade)) => {
                    self.upgrades.tried.insert((host, slot, upgrade));
                    screen_decision(
                        Vec::new(),
                        vec![CoreCommand::InstallUpgrade {
                            actor: leader,
                            host,
                            slot,
                            upgrade,
                        }],
                        "install_upgrade",
                        format!("installing {upgrade:?} into slot {slot} of {host:?}"),
                    )
                }
                None => {
                    let mut wants = empty_worn_slots(&items, leader, self.upgrades.no_install);
                    if wants.is_empty() {
                        wants = weak_worn_slots(&items, leader, &pack, obs.graph);
                    }
                    if wants.is_empty() || self.upgrades.no_making {
                        close("nothing left to install; closing the upgrade screen")
                    } else {
                        self.upgrades.craft_wants = Some(wants);
                        // The next tick asks: a tick has two rounds of questions,
                        // and the screen and its items were both.
                        screen_decision(
                            Vec::new(),
                            Vec::new(),
                            "nothing_to_install",
                            "nothing left to install; what can be made comes next".to_string(),
                        )
                    }
                }
            });
        }
        let screen = obs.query_results.iter().find_map(|r| match r {
            QueryResult::UpgradeScreen(v) => Some(v),
            _ => None,
        });
        match screen {
            None if obs.query_results.is_empty() => Some(screen_decision(
                vec![Query::UpgradeScreen],
                Vec::new(),
                "read_upgrade_screen",
                "reading the upgrade screen".to_string(),
            )),
            // (route-v69) Every install here would be refused (ADR-0065).
            // (route-v122) Unless something can be made here.
            Some(Some(view)) if view.upgrade_disabled && view.creation_disabled => {
                Some(close("upgrading is off here; closing the upgrade screen"))
            }
            Some(Some(view)) => {
                self.upgrades.no_install = view.upgrade_disabled;
                self.upgrades.no_making = view.creation_disabled;
                let swaps = !view.upgrade_disabled && !obs.graph.upgrade_parts.is_empty();
                let mut hosts: Vec<&UpgradeHostView> = view
                    .hosts
                    .iter()
                    // (route-v164) A worn one that is full may take a better part;
                    // (route-v166) an unworn one may give its parts.
                    .filter(|h| h.filled < h.slot_count || swaps)
                    .collect();
                hosts.sort_by_key(|h| (host_rank(h, leader), h.item.item));
                let mut queries: Vec<Query> = hosts
                    .iter()
                    .take(MAX_HOSTS_ASKED)
                    .map(|h| Query::UpgradeItem { item: h.item.item })
                    .collect();
                if queries.is_empty() {
                    return Some(close(
                        "no item has an empty slot; closing the upgrade screen",
                    ));
                }
                if swaps {
                    queries.push(Query::Inventory {
                        owner: obs.module.player,
                    });
                }
                Some(screen_decision(
                    queries,
                    Vec::new(),
                    "read_upgrade_items",
                    format!(
                        "reading the slots of {} item(s)",
                        hosts.len().min(MAX_HOSTS_ASKED)
                    ),
                ))
            }
            _ => Some(close("the upgrade screen has nothing to read; closing it")),
        }
    }

    /// (v46, ADR-0066) A script opened the swoop upgrade screen: equip the
    /// highest-level held part of each slot that beats what it holds, then
    /// close it. Each `(slot, row)` is ordered once, so a refusal cannot loop.
    pub(super) fn rule_swoop_screen(&mut self, obs: &Observation<'_>) -> Option<Decision> {
        if obs.snapshot.control.context != PlayContext::SwoopUpgradeScreen {
            return None;
        }
        self.screen_ends_intent();
        let close = |why: &str| {
            screen_decision(
                Vec::new(),
                vec![CoreCommand::CloseSwoopUpgradeScreen],
                "close_swoop_upgrade_screen",
                why.to_string(),
            )
        };
        let screen = obs.query_results.iter().find_map(|r| match r {
            QueryResult::SwoopUpgradeScreen(v) => Some(v),
            _ => None,
        });
        match screen {
            None if obs.query_results.is_empty() => Some(screen_decision(
                vec![Query::SwoopUpgradeScreen],
                Vec::new(),
                "read_swoop_upgrade_screen",
                "reading the swoop upgrade screen".to_string(),
            )),
            Some(Some(view)) => {
                let mut equips = Vec::new();
                for slot in &view.slots {
                    let best = view
                        .parts
                        .iter()
                        .filter(|p| p.row != 0 && p.held && p.group == slot.slot)
                        .max_by_key(|p| (p.level, std::cmp::Reverse(p.row)));
                    if let Some(part) = best
                        && part.level > slot.level
                        && part.row != slot.equipped
                        && self.upgrades.swoop_tried.insert((slot.slot, part.row))
                    {
                        equips.push(CoreCommand::EquipSwoopPart {
                            slot: slot.slot,
                            row: part.row,
                        });
                    }
                }
                if equips.is_empty() {
                    return Some(close(
                        "no better swoop part to fit; closing the swoop upgrade screen",
                    ));
                }
                let n = equips.len();
                Some(screen_decision(
                    Vec::new(),
                    equips,
                    "equip_swoop_parts",
                    format!("equipping the best swoop part of {n} slot(s)"),
                ))
            }
            _ => Some(close(
                "the swoop upgrade screen has nothing to read; closing it",
            )),
        }
    }

    /// The answer to the bench probe arrives alone (the earlier results are
    /// replaced): note whether a pack item fits an empty slot of worn gear.
    pub(super) fn rule_upgrade_answer(&mut self, obs: &Observation<'_>) -> Option<Decision> {
        self.upgrades.probing.as_ref()?;
        let items = upgrade_items(obs);
        if items.is_empty() {
            // Stale: the answer did not come.
            self.upgrades.probing = None;
            return None;
        }
        let sig = self.upgrades.probing.take()?;
        let player = obs.module.player;
        let fits = next_install(&self.upgrades.tried, &items, obs.graph, player).is_some()
            || next_removal(
                &self.upgrades.taken_out,
                &items,
                &self.upgrades.probed_tags,
                obs.graph,
                player,
            )
            .is_some();
        self.upgrades.probed = Some(sig.clone());
        self.upgrades.wanted = fits.then_some(sig);
        Some(Decision {
            reasons: vec![DecisionReason {
                code: "upgrade_probe_read".to_string(),
                explanation: format!(
                    "worn gear read: {}",
                    if fits {
                        "a pack upgrade fits; a workbench is wanted"
                    } else {
                        "no pack upgrade fits"
                    }
                ),
            }],
            ..Decision::default()
        })
    }

    /// The workbenches of this module, as entities in the snapshot.
    fn workbench_entities(&mut self, f: &Frame<'_>) -> Vec<EntityId> {
        let obs = f.obs;
        let module = obs.module.module.to_ascii_lowercase();
        if self.upgrades.bench_nodes.as_ref().map(|(m, _)| m) != Some(&module) {
            let nodes = obs.graph.workbenches(&module);
            self.upgrades.bench_nodes = Some((module, nodes));
        }
        let mut out = Vec::new();
        if let Some((_, nodes)) = &self.upgrades.bench_nodes {
            for &node in nodes {
                for ent in self.binder.resolve_node(obs.graph, node, obs.module) {
                    let there = obs.snapshot.entities.iter().any(|e| e.id == ent);
                    if there {
                        out.push(ent);
                    }
                }
            }
        }
        out.sort();
        out.dedup();
        out
    }

    /// Priority 7x2: go to a workbench of this module when a pack upgrade fits
    /// something the party wears and no fight is on (route-v45).
    pub(super) fn rule_visit_workbench(
        &mut self,
        f: &Frame<'_>,
        fight: &Fight<'_>,
    ) -> Option<Decision> {
        // (route-v175) Nor on a run past foes the plan spares: they are no
        // fight, and the party stood at the bench while they shot.
        if fight.in_combat || !fight.hostiles.is_empty() || self.goal_runs_past_foes() {
            return None;
        }
        let module = f.obs.module.module.to_ascii_lowercase();
        if self
            .upgrades
            .bench_orders
            .get(&module)
            .is_some_and(|n| *n >= MAX_BENCH_ORDERS)
        {
            return None;
        }
        let benches = self.workbench_entities(f);
        if benches.is_empty() {
            return None;
        }
        let mut pack: Vec<ItemId> = f.gear_pool.iter().map(|i| i.item).collect();
        pack.sort();
        pack.dedup();
        if pack.is_empty() || self.upgrades.visited.get(&module) == Some(&pack) {
            return None;
        }
        self.upgrades.last_pack.clone_from(&pack);
        if self.upgrades.wanted.as_ref() != Some(&pack) {
            if self.upgrades.probed.as_ref() == Some(&pack) {
                return None;
            }
            // Ask what fits what the party wears (answers with the screen shut).
            let mut worn: Vec<ItemId> = f
                .obs
                .query_results
                .iter()
                .filter_map(|r| match r {
                    QueryResult::Equipment(eq) => Some(eq),
                    _ => None,
                })
                .flatten()
                .map(|e| e.item.item)
                .collect();
            worn.sort();
            worn.dedup();
            if worn.is_empty() {
                return None;
            }
            self.upgrades.probing = Some(pack);
            self.upgrades.probed_tags = tags(f.gear_pool.iter().copied());
            return Some(screen_decision(
                worn.into_iter()
                    .take(MAX_HOSTS_ASKED)
                    .map(|item| Query::UpgradeItem { item })
                    .collect(),
                Vec::new(),
                "probe_upgrades",
                "asking whether a pack upgrade fits what the party wears".to_string(),
            ));
        }
        let leader = f.leader;
        let bench = benches.iter().copied().min_by_key(|b| {
            let dist = f
                .leader_affordances
                .iter()
                .find(|a| a.target == *b && a.unavailable.is_none())
                .map_or(u64::MAX, |a| a.distance_mm);
            (dist, *b)
        })?;
        let goal = GoalInfo {
            kind: "upgrade".to_string(),
            target_node: None,
            entity_id: Some(bench),
            summary: "use a workbench".to_string(),
        };
        if f.interacting_with(bench) {
            return Some(Decision {
                goal: Some(goal),
                reasons: vec![DecisionReason {
                    code: "workbench_approach_committed".to_string(),
                    explanation: format!("walking to workbench {bench:?}"),
                }],
                ..Decision::default()
            });
        }
        *self.upgrades.bench_orders.entry(module).or_default() += 1;
        self.active_intent = Some(ActiveIntent {
            target: bench,
            command_name: "interact".to_string(),
            ticks: 0,
        });
        Some(Decision {
            commands: vec![CoreCommand::Interact {
                actor: leader,
                target: bench,
                queue: QueueMode::Replace,
            }],
            goal: Some(goal),
            reasons: vec![DecisionReason {
                code: "visit_workbench".to_string(),
                explanation: format!("a pack upgrade fits worn gear; using workbench {bench:?}"),
            }],
            ..Decision::default()
        })
    }
}
