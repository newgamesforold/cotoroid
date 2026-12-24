// SPDX-License-Identifier: GPL-3.0-or-later

//! `module run ... --buy TICK:STORE:ITEM[:COUNT] --sell TICK:[STORE:]ITEM[:COUNT]
//! --close-store TICK --store-trace` (ADR-0037, `specs/stores.md` section 8).
//!
//! * `--buy` schedules `Buy` for the player. STORE is `#N` / `N` (an entity
//!   index) or a tag; ITEM is `#N` / `N` (an item id) or a tag, searched in the
//!   store's stock as it is at the load; COUNT defaults to 1. A store opens
//!   when a script calls `OpenStore` (a conversation's end script, usually),
//!   so schedule the buy after it: `--store-trace` prints the open.
//! * `--sell` schedules `Sell` for the player. With two parts (`TICK:ITEM`)
//!   the store is the module's only store; ITEM is `#N` / `N` or a tag in the
//!   player's pack at the load.
//! * `--close-store` schedules `CloseStore`.
//! * `--store-trace` prints one line per store fact (opens, closes,
//!   purchases, sales, credit changes, the results of the trade commands).
//!
//! A store report line is printed after every run in which a store or the
//! credits were touched, and `module load` prints the stores of the module.
//! Output is entity ids, item ids and tags, base item ids and numbers; never
//! text from the files.

use std::fmt::Write as _;

use anyhow::{Context, bail};
use cotoroid_core::stores::commands::trade_refusal_name;
use cotoroid_core::{LoadedModule, ScheduledCommand, World};
use cotoroid_protocol::{
    CommandId, CommandOutcome, CoreCommand, CoreEvent, EntityId, ItemId, ModuleView, RejectReason,
};

use crate::module_deferred::{Pending, is_placeholder};
use crate::module_inventory::resolve_item;

fn tick_of(word: &str) -> anyhow::Result<u64> {
    word.trim()
        .parse()
        .with_context(|| format!("`{word}` is not a tick number"))
}

fn count_of(word: Option<&&str>) -> anyhow::Result<u32> {
    match word.map(|w| w.trim()) {
        None | Some("") => Ok(1),
        // As many as the credits buy, worked out when a live word is sent.
        Some("max") => Ok(u32::MAX),
        Some(w) => w
            .parse()
            .with_context(|| format!("`{w}` is not a unit count")),
    }
}

/// The module's only store, for `--sell TICK:ITEM`.
fn only_store(world: &World) -> anyhow::Result<EntityId> {
    match world.store_entities().as_slice() {
        [one] => Ok(*one),
        [] => bail!("the module has no store"),
        many => bail!(
            "the module has {} stores: name one (`--sell TICK:STORE:ITEM`)",
            many.len()
        ),
    }
}

/// Parses `TICK:STORE:ITEM[:COUNT]` into a `Buy` of `actor`.
///
/// # Errors
///
/// A malformed word, an unknown store or item.
pub fn parse_buy(
    text: &str,
    world: &World,
    view: &ModuleView,
    actor: EntityId,
    pending: &mut Pending,
) -> anyhow::Result<ScheduledCommand> {
    let parts: Vec<&str> = text.split(':').collect();
    if !(3..=4).contains(&parts.len()) {
        bail!("expected TICK:STORE:ITEM[:COUNT], got `{text}`");
    }
    let tick = tick_of(parts[0])?;
    let store = pending.entity(view, parts[1])?;
    let owners: &[EntityId] = if is_placeholder(store) { &[] } else { &[store] };
    let item = resolve_item(world, parts[2], owners, pending)?;
    Ok(ScheduledCommand {
        tick,
        id: CommandId(0),
        command: CoreCommand::Buy {
            actor,
            store,
            item,
            count: count_of(parts.get(3))?,
        },
    })
}

/// Parses `TICK:ITEM[:COUNT]` (the module's only store) or
/// `TICK:STORE:ITEM[:COUNT]` into a `Sell` of `actor`. Three parts are read
/// as `TICK:STORE:ITEM` when the middle word names an entity of the module
/// and as `TICK:ITEM:COUNT` otherwise.
///
/// # Errors
///
/// A malformed word, an unknown store or item.
pub fn parse_sell(
    text: &str,
    world: &World,
    view: &ModuleView,
    actor: EntityId,
    pending: &mut Pending,
) -> anyhow::Result<ScheduledCommand> {
    let parts: Vec<&str> = text.split(':').collect();
    if !(2..=4).contains(&parts.len()) {
        bail!("expected TICK:[STORE:]ITEM[:COUNT], got `{text}`");
    }
    let tick = tick_of(parts[0])?;
    let named_store = parts.len() == 4
        || (parts.len() == 3
            && crate::module_interact::resolve_target(view, parts[1]).is_ok()
            && parts[2].trim().parse::<u32>().is_err());
    let (store, item_word, count_word) = if named_store {
        (pending.entity(view, parts[1])?, parts[2], parts.get(3))
    } else {
        (only_store(world)?, parts[1], parts.get(2))
    };
    let item = resolve_item(world, item_word, &[actor], pending)?;
    Ok(ScheduledCommand {
        tick,
        id: CommandId(0),
        command: CoreCommand::Sell {
            actor,
            store,
            item,
            count: count_of(count_word)?,
        },
    })
}

/// Parses `TICK` into a `CloseStore` of `actor`.
///
/// # Errors
///
/// A word that is not a tick number.
pub fn parse_close(text: &str, actor: EntityId) -> anyhow::Result<ScheduledCommand> {
    Ok(ScheduledCommand {
        tick: tick_of(text)?,
        id: CommandId(0),
        command: CoreCommand::CloseStore { actor },
    })
}

/// The `--close-upgrade` word: `CloseUpgradeScreen` of the player at a tick.
///
/// # Errors
///
/// A word that is not a tick number.
pub fn parse_close_upgrade(text: &str, actor: EntityId) -> anyhow::Result<ScheduledCommand> {
    Ok(ScheduledCommand {
        tick: tick_of(text)?,
        id: CommandId(0),
        command: CoreCommand::CloseUpgradeScreen { actor },
    })
}

/// The `--install-upgrade` word, `TICK:item=UPGRADE`: an `InstallUpgrade` whose host and slot
/// are chosen when the live word is sent (the first empty slot that fits, worn items first;
/// `crate::live_words::resolve_command`). The slot is [`AUTO_SLOT`] until then.
///
/// # Errors
///
/// A malformed word.
pub fn parse_install_upgrade(
    text: &str,
    actor: EntityId,
    pending: &mut Pending,
) -> anyhow::Result<ScheduledCommand> {
    let Some((tick, item)) = text.split_once(':') else {
        bail!("expected TICK:item=UPGRADE, got `{text}`");
    };
    let upgrade = pending
        .item(item)
        .with_context(|| format!("expected item=UPGRADE, got `{item}`"))?;
    Ok(ScheduledCommand {
        tick: tick_of(tick)?,
        id: CommandId(0),
        command: CoreCommand::InstallUpgrade {
            actor,
            host: upgrade,
            slot: AUTO_SLOT,
            upgrade,
        },
    })
}

/// The `--remove-upgrade` word, `TICK:item=UPGRADE`: a `RemoveUpgrade` whose host and slot
/// are chosen when the live word is sent (the first slot holding an upgrade of that tag, worn
/// items first; `crate::live_words::resolve_command`). The host is the name placeholder and the
/// slot [`AUTO_SLOT`] until then.
///
/// # Errors
///
/// A malformed word.
pub fn parse_remove_upgrade(
    text: &str,
    actor: EntityId,
    pending: &mut Pending,
) -> anyhow::Result<ScheduledCommand> {
    let Some((tick, item)) = text.split_once(':') else {
        bail!("expected TICK:item=UPGRADE, got `{text}`");
    };
    let upgrade = pending
        .item(item)
        .with_context(|| format!("expected item=UPGRADE, got `{item}`"))?;
    Ok(ScheduledCommand {
        tick: tick_of(tick)?,
        id: CommandId(0),
        command: CoreCommand::RemoveUpgrade {
            actor,
            host: upgrade,
            slot: AUTO_SLOT,
        },
    })
}

/// The slot of an `--install-upgrade` word before it is sent: chosen then.
pub const AUTO_SLOT: u8 = u8::MAX;

fn command_name(c: &CoreCommand) -> Option<&'static str> {
    match c {
        CoreCommand::Buy { .. } => Some("buy"),
        CoreCommand::Sell { .. } => Some("sell"),
        CoreCommand::CloseStore { .. } => Some("close_store"),
        _ => None,
    }
}

fn reject_text(r: RejectReason) -> String {
    match r {
        RejectReason::CannotTrade(why) => format!("cannot trade: {}", trade_refusal_name(why)),
        other => cotoroid_core::control::reject_name(other),
    }
}

/// One line per store fact: the results of the script's trade commands, opens,
/// closes, purchases, sales and credit changes.
#[must_use]
pub fn render_trace(events: &[CoreEvent], script: &[ScheduledCommand]) -> String {
    let mine: std::collections::BTreeMap<CommandId, &'static str> = script
        .iter()
        .filter_map(|c| Some((c.id, command_name(&c.command)?)))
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
                let _ = writeln!(out, "store: tick {} command {} {name} {what}", tick.0, id.0);
            }
            CoreEvent::StoreOpened {
                tick,
                store,
                customer,
                credits,
                buys,
                sells,
                stock,
            } => {
                let listed: Vec<String> = stock
                    .iter()
                    .map(|s| {
                        format!(
                            "{}:{}:{}x{}@{}{}",
                            s.item.item.0,
                            s.item.tag,
                            s.item.base_item,
                            s.item.stack,
                            s.price,
                            if s.infinite { "*" } else { "" }
                        )
                    })
                    .collect();
                let _ = writeln!(
                    out,
                    "store: tick {} #{} opened for #{} (credits {credits}, buys {buys}, sells {sells}): {} stock entries [id:tag:base x stack @ price, * infinite] [{}]",
                    tick.0,
                    store.index,
                    customer.index,
                    stock.len(),
                    listed.join(" ")
                );
            }
            CoreEvent::StoreClosed { tick, store } => {
                let _ = writeln!(out, "store: tick {} #{} closed", tick.0, store.index);
            }
            CoreEvent::ItemBought {
                tick,
                store,
                buyer,
                item,
                base_item,
                units,
                price,
                credits,
            } => {
                let _ = writeln!(
                    out,
                    "store: tick {} #{} bought {units} units of base {base_item} (item {}) from #{} for {price}; credits {credits}",
                    tick.0, buyer.index, item.0, store.index
                );
            }
            CoreEvent::ItemSold {
                tick,
                store,
                seller,
                item,
                base_item,
                units,
                price,
                credits,
            } => {
                let _ = writeln!(
                    out,
                    "store: tick {} #{} sold {units} units of base {base_item} (item {}) to #{} for {price}; credits {credits}",
                    tick.0, seller.index, item.0, store.index
                );
            }
            CoreEvent::CreditsChanged {
                tick,
                credits,
                delta,
            } => {
                let _ = writeln!(
                    out,
                    "store: tick {} credits changed by {delta} to {credits}",
                    tick.0
                );
            }
            _ => {}
        }
    }
    out
}

/// The stores of a loaded module (`module load`): counts and the rates.
#[must_use]
pub fn render_load(loaded: &LoadedModule) -> String {
    let r = &loaded.report.items;
    let world = &loaded.world;
    let mut out = String::new();
    let _ = writeln!(
        out,
        "stores: {} loaded ({} stock entries, {} infinite, {} stock items made)",
        r.stores, r.store_entries, r.store_entries_infinite, r.store_items_loaded
    );
    for id in world.store_entities() {
        if let Some(s) = world.store_state(id) {
            let _ = writeln!(
                out,
                "store: #{} MarkUp {} MarkDown {} buys {} sells {}; {} stock entries",
                id.index,
                s.mark_up,
                s.mark_down,
                s.buys,
                s.sells,
                s.stock.len()
            );
        }
    }
    out
}

/// The run part: the credits, the open store and the counters. Empty when no
/// store was loaded and the credits were never touched.
#[must_use]
pub fn render_run(world: &World) -> String {
    let c = world.commerce();
    if c.is_default() {
        return String::new();
    }
    let st = world.store_stats();
    let mut out = String::new();
    let open = world.open_store_session().map_or_else(
        || "none".to_owned(),
        |s| format!("#{} for #{}", s.store.index, s.customer.index),
    );
    let _ = writeln!(
        out,
        "stores at the end: {} in the module, open {open}; credits {}",
        c.stores.len(),
        world.credits()
    );
    let _ = writeln!(
        out,
        "store counters: opened {}, closed {}, bought {} units for {} credits, sold {} units for {} credits, scripts gave {} and took {} credits (clamped {}, returned to a party caller {})",
        st.opened,
        st.closed,
        st.units_bought,
        st.credits_spent,
        st.units_sold,
        st.credits_earned,
        st.gold_given,
        st.gold_taken,
        st.gold_take_clamped,
        st.gold_returned
    );
    if !st.commands.is_empty() {
        let _ = writeln!(
            out,
            "store commands: {}",
            st.commands
                .iter()
                .map(|(k, n)| format!("{k}={n}"))
                .collect::<Vec<_>>()
                .join(" ")
        );
    }
    if !st.open_refused.is_empty() || !st.gold_not_party.is_empty() {
        let _ = writeln!(
            out,
            "store notes: open refused [{}]; gold routines on a non-party creature [{}]; cost changes {} (refused {}); customer defaulted to the leader {}; bonus calls {}; unpriced trades {}",
            st.open_refused
                .iter()
                .map(|(k, n)| format!("{k}={n}"))
                .collect::<Vec<_>>()
                .join(" "),
            st.gold_not_party
                .iter()
                .map(|(k, n)| format!("{k}={n}"))
                .collect::<Vec<_>>()
                .join(" "),
            st.cost_changes,
            st.cost_changes_refused,
            st.customer_defaulted,
            st.bonus_calls,
            st.unpriced_items
        );
    }
    out
}

/// The item the stock entry holds, for reports (`id`).
#[must_use]
pub fn stock_ids(world: &World, store: EntityId) -> Vec<ItemId> {
    world
        .store_state(store)
        .map(|s| s.stock.iter().map(|e| e.item).collect())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tick_and_a_count_are_numbers_and_the_count_defaults_to_one() {
        assert_eq!(tick_of(" 133200 ").unwrap(), 133_200);
        assert!(tick_of("soon").is_err());
        assert_eq!(count_of(None).unwrap(), 1);
        assert_eq!(count_of(Some(&"")).unwrap(), 1);
        assert_eq!(count_of(Some(&"4")).unwrap(), 4);
        assert!(count_of(Some(&"-1")).is_err());
        assert_eq!(count_of(Some(&"max")).unwrap(), u32::MAX);
    }

    #[test]
    fn close_upgrade_takes_a_tick_only() {
        let actor = EntityId::new(0, 0);
        let c = parse_close_upgrade("77", actor).expect("a tick");
        assert_eq!(c.tick, 77);
        assert!(matches!(c.command, CoreCommand::CloseUpgradeScreen { .. }));
        assert!(parse_close_upgrade("x", actor).is_err());
    }

    #[test]
    fn remove_upgrade_names_the_upgrade_and_waits_for_its_slot() {
        let actor = EntityId::new(0, 0);
        let mut pending = Pending::default();
        let c = parse_remove_upgrade("12:item=g_w_x06", actor, &mut pending).expect("a word");
        assert_eq!(c.tick, 12);
        let CoreCommand::RemoveUpgrade { host, slot, .. } = c.command else {
            panic!("not a RemoveUpgrade: {:?}", c.command);
        };
        assert_eq!(slot, AUTO_SLOT);
        assert_eq!(pending.item_name(host), Some("g_w_x06"));
        assert!(parse_remove_upgrade("12", actor, &mut pending).is_err());
        assert!(parse_remove_upgrade("12:g_w_x06", actor, &mut pending).is_err());
    }

    #[test]
    fn close_store_takes_a_tick_only() {
        let actor = EntityId::new(0, 0);
        let c = parse_close("90", actor).unwrap();
        assert_eq!(c.tick, 90);
        assert_eq!(c.command, CoreCommand::CloseStore { actor });
        assert!(parse_close("90:1", actor).is_err());
    }

    #[test]
    fn the_trace_names_a_refusal_and_a_trade() {
        let script = vec![ScheduledCommand {
            tick: 5,
            id: CommandId(7),
            command: CoreCommand::CloseStore {
                actor: EntityId::new(0, 0),
            },
        }];
        let events = vec![
            CoreEvent::CommandResult {
                tick: cotoroid_protocol::Tick(5),
                id: CommandId(7),
                outcome: CommandOutcome::Rejected(RejectReason::CannotTrade(
                    cotoroid_protocol::TradeRefusal::NoStoreOpen,
                )),
            },
            CoreEvent::CreditsChanged {
                tick: cotoroid_protocol::Tick(6),
                credits: 9,
                delta: -3,
            },
        ];
        let text = render_trace(&events, &script);
        assert!(text.contains("command 7 close_store rejected cannot trade: no_store_open"));
        assert!(text.contains("credits changed by -3 to 9"));
    }
}
