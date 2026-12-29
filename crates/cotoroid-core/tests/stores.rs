// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! Stores (ADR-0037, protocol v19) on the synthetic module: the UTM read at
//! load, prices, `Buy`, `Sell` and `CloseStore` with every refusal, the credit
//! routines, `ChangeItemCost`, determinism and a checkpoint round trip.
//! Tests that pin a provisional choice say so. Nothing here comes from game content.

use crate::interact_common;
use crate::items_common;
use crate::scripts_common;

use std::collections::BTreeMap;

use cotoroid_core::items::ItemLocation;
use cotoroid_core::script::ScriptMode;
use cotoroid_core::world_save::{RestoreContext, SaveInfo, restore_world, save_world};
use cotoroid_core::{World, determinism_hash};
use cotoroid_formats::gff::{ResRef, Struct, Value};
use cotoroid_protocol::{
    CommandOutcome, CoreCommand, CoreEvent, EntityId, ItemId, Query, QueryResult, RejectReason,
    TradeRefusal,
};
use cotoroid_resources::ResourceManager;
use cotoroid_save::native::NativeSave;

use interact_common::{cmd, outcome, player};
use items_common::{BLASTER, GREAT, MEDPAC, SWORD, items_module};
use scripts_common::{E, St, TestModule, call, d, s, tag};

const STORE_TAG: &str = "SYN_STORE";

/// A `Struct` for a UTM `ItemList` entry.
fn stock_entry(res: &str, infinite: u8) -> Struct {
    let mut e = Struct::new(0);
    e.push("InventoryRes", Value::ResRef(ResRef::new(res)));
    e.push("Infinite", Value::Byte(infinite));
    e
}

/// What the script of the test does at module load.
#[derive(Clone, Copy)]
struct Setup {
    /// `GiveGoldToCreature(player, gold)` first.
    gold: i32,
    /// `OpenStore(store, player, up, down)` last; `None` leaves it shut.
    open: Option<(i32, i32)>,
    /// `BuySellFlag`.
    flag: u8,
    /// Items put in the player's pack: a medpac stack, a blaster, a sword
    /// (plot) and armour.
    pack: bool,
}

const DEFAULT: Setup = Setup {
    gold: 1_000,
    open: Some((0, 0)),
    flag: 3,
    pack: true,
};

/// The synthetic item module with prices on its templates and a store
/// stocking a blaster (finite), medpacs (infinite) and a great sword
/// (finite); `MarkUp` 150, `MarkDown` 40.
fn stores_module(setup: Setup) -> TestModule {
    let mut m = items_module();
    for (file, cost, add) in [
        ("syn_blaster.uti", 100u32, 20u32),
        ("syn_medpac.uti", 10, 0),
        ("syn_great.uti", 400, 0),
        ("syn_sword.uti", 30, 0),
        ("syn_armour.uti", 50, 0),
    ] {
        m.set(file, "Cost", Value::Dword(cost));
        m.set(file, "AddCost", Value::Dword(add));
    }
    m.set("syn_m.utm", "MarkUp", Value::Int(150));
    m.set("syn_m.utm", "MarkDown", Value::Int(40));
    m.set("syn_m.utm", "BuySellFlag", Value::Byte(setup.flag));
    m.set(
        "syn_m.utm",
        "ItemList",
        Value::List(vec![
            stock_entry("syn_blaster", 0),
            stock_entry("syn_medpac", 1),
            stock_entry("syn_great", 0),
        ]),
    );
    let pc = || call("GetFirstPC", vec![]);
    let mut body: Vec<St> = Vec::new();
    if setup.gold > 0 {
        body.push(d("GiveGoldToCreature", vec![pc(), E::I(setup.gold)]));
    }
    if setup.pack {
        for (res, n) in [
            ("syn_medpac", 5),
            ("syn_blaster", 1),
            ("syn_sword", 1),
            ("syn_armour", 1),
        ] {
            body.push(d("CreateItemOnObject", vec![s(res), pc(), E::I(n)]));
        }
    }
    if let Some((up, down)) = setup.open {
        body.push(d(
            "OpenStore",
            vec![tag(STORE_TAG), pc(), E::I(up), E::I(down)],
        ));
    }
    m.script("syn_shop", body);
    m.on_module_load("syn_shop");
    m
}

fn world_of(setup: Setup) -> (World, TestModule) {
    let m = stores_module(setup);
    let mut w = m.load(ScriptMode::Strict).world;
    // The module-load script runs in the first step.
    w.step(&[]);
    (w, m)
}

fn store_of(w: &World) -> EntityId {
    w.store_entities()[0]
}

/// The store entity of the synthetic module (the same in every world).
fn store_id() -> EntityId {
    static ID: std::sync::OnceLock<EntityId> = std::sync::OnceLock::new();
    *ID.get_or_init(|| {
        let m = stores_module(Setup {
            open: None,
            ..DEFAULT
        });
        store_of(&m.load(ScriptMode::Strict).world)
    })
}

fn credits(w: &World) -> u32 {
    match &w.query(&[Query::Credits])[0] {
        QueryResult::Credits(c) => *c,
        other => panic!("{other:?}"),
    }
}

fn pack(w: &World) -> Vec<(ItemId, i32, u32)> {
    w.inventory_view(player())
        .iter()
        .map(|i| (i.item, i.base_item, i.stack))
        .collect()
}

fn stock_item(w: &World, base: i32) -> ItemId {
    w.stock_view(store_of(w))
        .iter()
        .find(|s| s.item.base_item == base)
        .unwrap_or_else(|| panic!("no stock of base {base}"))
        .item
        .item
}

fn pack_item(w: &World, base: i32) -> ItemId {
    pack(w)
        .iter()
        .find(|(_, b, _)| *b == base)
        .unwrap_or_else(|| panic!("no pack item of base {base}"))
        .0
}

fn run(w: &mut World, body: CoreCommand) -> (CommandOutcome, Vec<CoreEvent>) {
    let (events, _) = w.step(&[cmd(90, body)]);
    (outcome(&events, 90).expect("result"), events)
}

fn rejected(w: &mut World, body: CoreCommand) -> RejectReason {
    match run(w, body).0 {
        CommandOutcome::Rejected(r) => r,
        other => panic!("expected a rejection, got {other:?}"),
    }
}

fn accepted(w: &mut World, body: CoreCommand) -> Vec<CoreEvent> {
    let (outcome, events) = run(w, body);
    assert_eq!(outcome, CommandOutcome::Accepted { action: None });
    events
}

fn buy(item: ItemId, count: u32) -> CoreCommand {
    CoreCommand::Buy {
        actor: player(),
        store: store_id(),
        item,
        count,
    }
}

fn sell(item: ItemId, count: u32) -> CoreCommand {
    CoreCommand::Sell {
        actor: player(),
        store: store_id(),
        item,
        count,
    }
}

fn refusal(r: TradeRefusal) -> RejectReason {
    RejectReason::CannotTrade(r)
}

// ---- the UTM at load ------------------------------------------------------------

#[test]
fn a_store_reads_its_rates_flags_and_stock_from_the_utm() {
    let m = stores_module(Setup {
        open: None,
        ..DEFAULT
    });
    let loaded = m.load(ScriptMode::Strict);
    let w = &loaded.world;
    let items = &loaded.report.items;
    assert_eq!(
        (
            items.stores,
            items.store_entries,
            items.store_entries_infinite,
            items.store_items_loaded
        ),
        (1, 3, 1, 3)
    );
    let store = store_of(w);
    let state = w.store_state(store).expect("a store");
    assert_eq!((state.mark_up, state.mark_down), (150, 40));
    assert!(state.buys && state.sells);
    assert_eq!(state.template.as_deref(), Some("syn_m"));
    let stock: Vec<(i32, bool)> = state
        .stock
        .iter()
        .map(|e| (w.item(e.item).unwrap().base_item, e.infinite))
        .collect();
    assert_eq!(
        stock,
        vec![(BLASTER, false), (MEDPAC, true), (GREAT, false)]
    );
    // The stock is held by the store, in the item store.
    for e in &state.stock {
        assert_eq!(
            w.item(e.item).unwrap().location,
            ItemLocation::Inventory(store)
        );
    }
    assert_eq!(w.inventory_of(store).len(), 3);
    // Not open until a script opens it; credits start at 0.
    assert!(w.open_store_session().is_none());
    assert_eq!(w.credits(), 0);
}

#[test]
fn a_store_without_a_flag_sells_and_buys_nothing_and_rates_default_to_zero() {
    let mut m = stores_module(Setup {
        open: None,
        flag: 0,
        ..DEFAULT
    });
    m.set("syn_m.utm", "MarkUp", Value::Int(0));
    let w = m.load(ScriptMode::Strict).world;
    let state = w.store_state(store_of(&w)).unwrap();
    assert!(!state.buys && !state.sells);
    assert_eq!(state.mark_up, 0);
}

// ---- opening ----------------------------------------------------------------------

#[test]
fn open_store_reports_the_stock_with_prices_and_the_credits() {
    let m = stores_module(DEFAULT);
    let mut w = m.load(ScriptMode::Strict).world;
    let (events, _) = w.step(&[]);
    let opened: Vec<_> = events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::StoreOpened {
                store,
                customer,
                credits,
                buys,
                sells,
                stock,
                ..
            } => Some((*store, *customer, *credits, *buys, *sells, stock.clone())),
            _ => None,
        })
        .collect();
    assert_eq!(opened.len(), 1, "{events:?}");
    let (store, customer, credits, buys, sells, stock) = &opened[0];
    assert_eq!((*store, *customer), (store_of(&w), player()));
    assert_eq!((*credits, *buys, *sells), (1_000, true, true));
    // Value x MarkUp / 100: blaster 120 -> 180, medpac 10 -> 15, great 400 -> 600.
    let prices: Vec<(i32, u32, bool)> = stock
        .iter()
        .map(|s| (s.item.base_item, s.price, s.infinite))
        .collect();
    assert_eq!(
        prices,
        vec![
            (BLASTER, 180, false),
            (MEDPAC, 15, true),
            (GREAT, 600, false)
        ]
    );
    assert_eq!(w.open_store_session().unwrap().store, store_of(&w));
}

#[test]
fn what_the_open_store_offers_is_compared_with_what_is_worn_adr35_a4() {
    let (mut w, _) = world_of(DEFAULT);
    let offered = stock_item(&w, BLASTER);
    let own = pack_item(&w, BLASTER);
    let main_hand = |w: &World, item| {
        let options = w.item_options_view(player(), item).expect("options");
        let slot = options.equipment.iter().find(|e| e.slot == 4);
        slot.map(|e| (e.legal, e.comparison)).expect("main hand")
    };
    // The same blaster is worth the same in the shop and in the pack, but
    // only the own one may be equipped.
    let (legal, worth) = main_hand(&w, own);
    assert!(legal && worth.is_some());
    assert_eq!(main_hand(&w, offered), (false, worth));
    // With the store shut its stock is nobody's to compare.
    accepted(&mut w, CoreCommand::CloseStore { actor: player() });
    assert_eq!(main_hand(&w, offered), (false, None));
}

#[test]
fn the_bonuses_of_open_store_add_to_the_rates_of_that_store_only() {
    // The bonus arguments add to MarkUp and MarkDown.
    let (w, _) = world_of(Setup {
        open: Some((10, 20)),
        ..DEFAULT
    });
    let store = store_of(&w);
    let blaster = stock_item(&w, BLASTER);
    assert_eq!(w.store_charges_each(store, blaster), 192, "120 x 160 / 100");
    let sword = pack_item(&w, BLASTER);
    assert_eq!(w.store_pays_each(store, sword), 72, "120 x 60 / 100");
    // The same store without the bonus (a closed store ignores them).
    let (mut w, _) = world_of(Setup {
        open: Some((10, 20)),
        ..DEFAULT
    });
    accepted(&mut w, CoreCommand::CloseStore { actor: player() });
    assert_eq!(
        w.store_charges_each(store_of(&w), stock_item(&w, BLASTER)),
        180
    );
}

#[test]
fn a_second_open_closes_the_first_and_a_non_store_is_refused_and_counted() {
    let (mut w, _) = world_of(DEFAULT);
    assert!(w.open_store(store_of(&w), None, 0, 0));
    w.step(&[]);
    // Opening a creature is not opening a store.
    assert!(!w.open_store(player(), None, 0, 0));
    assert_eq!(w.store_stats().open_refused["not_a_store"], 1);
    assert_eq!(w.store_stats().opened, 2);
    assert_eq!(w.store_stats().closed, 1);
    assert_eq!(w.store_stats().customer_defaulted, 1);
}

// ---- buying -----------------------------------------------------------------------

#[test]
fn buying_a_finite_item_pays_its_price_and_moves_the_whole_entry() {
    let (mut w, _) = world_of(DEFAULT);
    let blaster = stock_item(&w, BLASTER);
    let events = accepted(&mut w, buy(blaster, 1));
    assert_eq!(credits(&w), 820, "1000 - 180");
    // The stock entry is gone, the item is in the pack.
    assert!(
        w.stock_view(store_of(&w))
            .iter()
            .all(|s| s.item.item != blaster)
    );
    assert_eq!(
        w.item(blaster).unwrap().location,
        ItemLocation::Inventory(player())
    );
    let bought = events
        .iter()
        .find_map(|e| match e {
            CoreEvent::ItemBought {
                item,
                base_item,
                units,
                price,
                credits,
                buyer,
                store,
                ..
            } => Some((*item, *base_item, *units, *price, *credits, *buyer, *store)),
            _ => None,
        })
        .expect("ItemBought");
    assert_eq!(
        bought,
        (blaster, BLASTER, 1, 180, 820, player(), store_of(&w))
    );
    assert_eq!(w.store_stats().units_bought, 1);
    assert_eq!(w.store_stats().credits_spent, 180);
}

#[test]
fn buying_from_an_infinite_entry_copies_the_item_and_merges_into_a_stack() {
    let (mut w, _) = world_of(DEFAULT);
    let medpac = stock_item(&w, MEDPAC);
    let before: u32 = pack(&w).iter().filter(|p| p.1 == MEDPAC).map(|p| p.2).sum();
    assert_eq!(before, 5);
    accepted(&mut w, buy(medpac, 3));
    assert_eq!(credits(&w), 1_000 - 3 * 15);
    // 5 + 3 units merge into one stack (the largest stack of the row is 20).
    let stacks: Vec<u32> = pack(&w)
        .iter()
        .filter(|p| p.1 == MEDPAC)
        .map(|p| p.2)
        .collect();
    assert_eq!(stacks, vec![8]);
    // The store still has its entry.
    assert_eq!(
        w.item(medpac).unwrap().location,
        ItemLocation::Inventory(store_of(&w))
    );
    assert!(
        w.stock_view(store_of(&w))
            .iter()
            .any(|s| s.item.item == medpac && s.infinite)
    );
    // More than the largest stack at once is more than the store holds.
    assert_eq!(
        rejected(&mut w, buy(medpac, 21)),
        refusal(TradeRefusal::NotEnoughStock)
    );
}

#[test]
fn a_purchase_with_too_few_credits_changes_nothing() {
    let (mut w, _) = world_of(Setup {
        gold: 100,
        ..DEFAULT
    });
    let blaster = stock_item(&w, BLASTER);
    let (pack_before, stock_before) = (pack(&w), w.stock_view(store_of(&w)));
    assert_eq!(
        rejected(&mut w, buy(blaster, 1)),
        refusal(TradeRefusal::NotEnoughCredits)
    );
    assert_eq!(credits(&w), 100);
    assert_eq!(pack(&w), pack_before);
    assert_eq!(w.stock_view(store_of(&w)), stock_before);
}

#[test]
fn every_buy_refusal_names_its_reason() {
    let (mut w, _) = world_of(DEFAULT);
    let blaster = stock_item(&w, BLASTER);
    let store = store_of(&w);
    // Not in the party / not the leader come first (ADR-0014 decision 3).
    assert_eq!(
        rejected(
            &mut w,
            CoreCommand::Buy {
                actor: interact_common::creature(),
                store,
                item: blaster,
                count: 1
            }
        ),
        RejectReason::NotInParty
    );
    assert_eq!(
        rejected(&mut w, buy(blaster, 0)),
        refusal(TradeRefusal::BadCount)
    );
    // A finite entry of one blaster.
    assert_eq!(
        rejected(&mut w, buy(blaster, 2)),
        refusal(TradeRefusal::NotEnoughStock)
    );
    // An item the store does not stock (one of the pack).
    let own = pack_item(&w, BLASTER);
    assert_eq!(
        rejected(&mut w, buy(own, 1)),
        refusal(TradeRefusal::NoSuchItem)
    );
    assert_eq!(
        rejected(&mut w, buy(ItemId(9_999), 1)),
        refusal(TradeRefusal::NoSuchItem)
    );
    // Another entity is not the open store.
    assert_eq!(
        rejected(
            &mut w,
            CoreCommand::Buy {
                actor: player(),
                store: interact_common::plc(),
                item: blaster,
                count: 1
            }
        ),
        refusal(TradeRefusal::WrongStore)
    );
    assert_eq!(credits(&w), 1_000);
}

#[test]
fn a_store_that_does_not_sell_refuses_to_sell_and_one_that_does_not_buy_refuses_to_buy() {
    // BuySellFlag 2: the store buys only.
    let (mut w, _) = world_of(Setup { flag: 2, ..DEFAULT });
    let blaster = stock_item(&w, BLASTER);
    assert_eq!(
        rejected(&mut w, buy(blaster, 1)),
        refusal(TradeRefusal::StoreDoesNotSell)
    );
    let medpac = pack_item(&w, MEDPAC);
    accepted(&mut w, sell(medpac, 1));
    // BuySellFlag 1: the store sells only.
    let (mut w, _) = world_of(Setup { flag: 1, ..DEFAULT });
    let medpac = pack_item(&w, MEDPAC);
    assert_eq!(
        rejected(&mut w, sell(medpac, 1)),
        refusal(TradeRefusal::StoreDoesNotBuy)
    );
    let blaster = stock_item(&w, BLASTER);
    accepted(&mut w, buy(blaster, 1));
}

#[test]
fn nothing_can_be_traded_while_no_store_is_open() {
    let (mut w, _) = world_of(Setup {
        open: None,
        ..DEFAULT
    });
    let blaster = stock_item(&w, BLASTER);
    assert_eq!(
        rejected(&mut w, buy(blaster, 1)),
        refusal(TradeRefusal::NoStoreOpen)
    );
    let own = pack_item(&w, BLASTER);
    assert_eq!(
        rejected(&mut w, sell(own, 1)),
        refusal(TradeRefusal::NoStoreOpen)
    );
    // Closing when nothing is open is accepted and changes nothing.
    let events = accepted(&mut w, CoreCommand::CloseStore { actor: player() });
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, CoreEvent::StoreClosed { .. }))
    );
}

// ---- selling ----------------------------------------------------------------------

#[test]
fn selling_part_of_a_stack_to_an_infinite_entry_pays_and_the_units_vanish() {
    let (mut w, _) = world_of(DEFAULT);
    let medpac = pack_item(&w, MEDPAC);
    let stock_before = w.stock_view(store_of(&w)).len();
    let events = accepted(&mut w, sell(medpac, 2));
    // Value 10 x MarkDown 40 / 100 = 4 each.
    assert_eq!(credits(&w), 1_000 + 8);
    assert_eq!(pack(&w).iter().find(|p| p.1 == MEDPAC).unwrap().2, 3);
    assert_eq!(
        w.stock_view(store_of(&w)).len(),
        stock_before,
        "no new entry"
    );
    let sold = events
        .iter()
        .find_map(|e| match e {
            CoreEvent::ItemSold {
                item,
                units,
                price,
                credits,
                ..
            } => Some((*item, *units, *price, *credits)),
            _ => None,
        })
        .expect("ItemSold");
    assert_eq!(sold, (medpac, 2, 8, 1_008));
    // Selling the rest removes the item.
    accepted(&mut w, sell(medpac, 3));
    assert!(w.item(medpac).is_none());
    assert_eq!(credits(&w), 1_020);
}

/// A partly used item is not the one
/// the store has without end: it becomes an entry of its own.
#[test]
fn a_partly_used_item_is_sold_as_its_own_entry() {
    let (mut w, _) = world_of(DEFAULT);
    let medpac = pack_item(&w, MEDPAC);
    w.update_item(medpac, |i| i.charges += 1);
    let before = w.stock_view(store_of(&w)).len();
    accepted(&mut w, sell(medpac, 2));
    assert_eq!(w.stock_view(store_of(&w)).len(), before + 1);
}

/// A plain item sold does not grow an entry of upgraded ones, where it would
/// be bought back with their parts.
#[test]
fn a_sold_item_does_not_join_an_upgraded_one_in_the_stock() {
    let (mut w, _) = world_of(DEFAULT);
    let medpac = pack_item(&w, MEDPAC);
    // Its charges keep it apart from the entry without end.
    let part = w.item(medpac).unwrap().clone();
    w.update_item(medpac, |i| i.charges += 1);
    let before = w.stock_view(store_of(&w)).len();
    accepted(&mut w, sell(medpac, 1));
    let sold = w.stock_view(store_of(&w)).last().unwrap().item.item;
    w.update_item(sold, |i| {
        i.upgrades
            .push(cotoroid_core::items::upgrades::InstalledUpgrade {
                row: 0,
                item: Box::new(part),
            });
    });
    accepted(&mut w, sell(medpac, 1));
    assert_eq!(w.stock_view(store_of(&w)).len(), before + 2);
    assert_eq!(w.item(sold).unwrap().stack_size, 1);
    // Two plain ones are one entry.
    accepted(&mut w, sell(medpac, 1));
    assert_eq!(w.stock_view(store_of(&w)).len(), before + 2);
}

#[test]
fn a_sold_item_becomes_stock_and_can_be_bought_back_at_the_selling_markup() {
    let (mut w, _) = world_of(DEFAULT);
    let own = pack_item(&w, BLASTER);
    accepted(&mut w, sell(own, 1));
    // 120 x 40 / 100 = 48.
    assert_eq!(credits(&w), 1_048);
    assert_eq!(
        w.item(own).unwrap().location,
        ItemLocation::Inventory(store_of(&w))
    );
    let stock: Vec<i32> = w
        .stock_view(store_of(&w))
        .iter()
        .map(|s| s.item.base_item)
        .collect();
    assert_eq!(
        stock,
        vec![BLASTER, MEDPAC, GREAT, BLASTER],
        "a new entry at the end"
    );
    // Buying it back costs the markup (180), not what was paid.
    accepted(&mut w, buy(own, 1));
    assert_eq!(credits(&w), 1_048 - 180);
}

#[test]
fn every_sell_refusal_names_its_reason() {
    let (mut w, _) = world_of(DEFAULT);
    let sword = pack_item(&w, SWORD);
    // The sword's template is a plot item.
    assert!(w.item(sword).unwrap().plot);
    assert_eq!(
        rejected(&mut w, sell(sword, 1)),
        refusal(TradeRefusal::PlotItem)
    );
    let medpac = pack_item(&w, MEDPAC);
    assert_eq!(
        rejected(&mut w, sell(medpac, 0)),
        refusal(TradeRefusal::BadCount)
    );
    assert_eq!(
        rejected(&mut w, sell(medpac, 6)),
        refusal(TradeRefusal::NotInPack)
    );
    assert_eq!(
        rejected(&mut w, sell(ItemId(9_999), 1)),
        refusal(TradeRefusal::NoSuchItem)
    );
    // An item the store holds is not the player's.
    let theirs = stock_item(&w, GREAT);
    assert_eq!(
        rejected(&mut w, sell(theirs, 1)),
        refusal(TradeRefusal::NotPossessed)
    );
    // Worn armour must come off first.
    let armour = pack_item(&w, 2);
    accepted(
        &mut w,
        CoreCommand::Equip {
            actor: player(),
            item: armour,
            slot: 1,
        },
    );
    assert_eq!(
        rejected(&mut w, sell(armour, 1)),
        refusal(TradeRefusal::NotInPack)
    );
    assert_eq!(credits(&w), 1_000, "no refusal paid anything");
}

// ---- closing and the party's credits -----------------------------------------------

#[test]
fn close_store_shuts_the_store_and_trading_stops() {
    let (mut w, _) = world_of(DEFAULT);
    let events = accepted(&mut w, CoreCommand::CloseStore { actor: player() });
    let closed: Vec<EntityId> = events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::StoreClosed { store, .. } => Some(*store),
            _ => None,
        })
        .collect();
    assert_eq!(closed, vec![store_of(&w)]);
    assert!(w.open_store_session().is_none());
    let blaster = stock_item(&w, BLASTER);
    assert_eq!(
        rejected(&mut w, buy(blaster, 1)),
        refusal(TradeRefusal::NoStoreOpen)
    );
    // The query still reads the store, shut.
    match &w.query(&[Query::Store {
        store: store_of(&w),
    }])[0]
    {
        QueryResult::Store(Some(v)) => {
            assert!(!v.open && v.buys && v.sells);
            assert_eq!(v.credits, 1_000);
            assert_eq!(v.stock.len(), 3);
        }
        other => panic!("{other:?}"),
    }
    // A creature is no store.
    assert_eq!(
        w.query(&[Query::Store { store: player() }])[0],
        QueryResult::Store(None)
    );
}

#[test]
fn the_store_query_lists_what_the_store_would_pay_for_the_pack() {
    let (w, _) = world_of(DEFAULT);
    let QueryResult::Store(Some(view)) = &w.query(&[Query::Store {
        store: store_of(&w),
    }])[0] else {
        panic!("a store");
    };
    assert!(view.open);
    let offers: BTreeMap<i32, (u32, Option<TradeRefusal>)> = view
        .pack
        .iter()
        .map(|o| (w.item(o.item).unwrap().base_item, (o.price, o.refusal)))
        .collect();
    assert_eq!(offers[&MEDPAC], (4, None));
    assert_eq!(offers[&BLASTER], (48, None));
    assert_eq!(offers[&SWORD], (0, Some(TradeRefusal::PlotItem)));
}

#[test]
fn the_credit_routines_change_the_party_credits_and_clamp_at_zero() {
    // GetGold/Give/Take see the party's credits through any party member.
    let mut m = stores_module(Setup {
        gold: 0,
        open: None,
        pack: false,
        ..DEFAULT
    });
    let pc = || call("GetFirstPC", vec![]);
    m.script(
        "syn_shop",
        vec![
            d("GiveGoldToCreature", vec![pc(), E::I(300)]),
            // The creature is not in the party: nothing happens.
            d("GiveGoldToCreature", vec![tag("SYN_CREATURE"), E::I(999)]),
            d("TakeGoldFromCreature", vec![E::I(120), pc(), E::I(1)]),
            // A negative amount does nothing.
            d("GiveGoldToCreature", vec![pc(), E::I(-50)]),
        ],
    );
    let mut w = m.load(ScriptMode::Strict).world;
    let (events, _) = w.step(&[]);
    assert_eq!(credits(&w), 180);
    let deltas: Vec<(u32, i64)> = events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::CreditsChanged { credits, delta, .. } => Some((*credits, *delta)),
            _ => None,
        })
        .collect();
    assert_eq!(deltas, vec![(300, 300), (180, -120)]);
    assert_eq!(w.store_stats().gold_not_party["GiveGoldToCreature"], 1);

    // Taking more than the party has takes what there is.
    let mut m2 = m.clone();
    m2.script(
        "syn_shop",
        vec![
            d("GiveGoldToCreature", vec![pc(), E::I(50)]),
            d("TakeGoldFromCreature", vec![E::I(500), pc(), E::I(1)]),
        ],
    );
    let mut w2 = m2.load(ScriptMode::Strict).world;
    w2.step(&[]);
    assert_eq!(credits(&w2), 0);
    assert_eq!(w2.store_stats().gold_take_clamped, 1);
    assert_eq!(w2.store_stats().gold_taken, 50);
}

#[test]
fn change_item_cost_scales_the_value_of_one_template() {
    let mut m = stores_module(DEFAULT);
    let pc = || call("GetFirstPC", vec![]);
    m.script(
        "syn_shop",
        vec![
            d("GiveGoldToCreature", vec![pc(), E::I(1_000)]),
            d("ChangeItemCost", vec![s("syn_blaster"), E::F(0.5)]),
            d("ChangeItemCost", vec![s("syn_medpac"), E::F(-1.0)]),
            d("OpenStore", vec![tag(STORE_TAG), pc(), E::I(0), E::I(0)]),
        ],
    );
    let mut w = m.load(ScriptMode::Strict).world;
    w.step(&[]);
    let blaster = stock_item(&w, BLASTER);
    assert_eq!(w.item_unit_value(blaster), 60, "120 x 0.5");
    assert_eq!(w.store_charges_each(store_of(&w), blaster), 90);
    // A factor that cannot be used is refused and counted; the price stays.
    assert_eq!(w.item_unit_value(stock_item(&w, MEDPAC)), 10);
    assert_eq!(w.store_stats().cost_changes, 1);
    assert_eq!(w.store_stats().cost_changes_refused, 1);
}

// ---- determinism and checkpoints -----------------------------------------------------

fn trade_script(w: &World, t: u64) -> Vec<cotoroid_protocol::Command> {
    match t {
        3 => vec![cmd(1, buy(stock_item(w, BLASTER), 1))],
        5 => vec![cmd(2, buy(stock_item(w, MEDPAC), 4))],
        7 => vec![cmd(3, sell(pack_item(w, MEDPAC), 3))],
        9 => vec![cmd(4, CoreCommand::CloseStore { actor: player() })],
        _ => Vec::new(),
    }
}

fn run_trades() -> (String, World) {
    let (mut w, _) = world_of(DEFAULT);
    let mut hashes = String::new();
    for t in 2..=12 {
        let script = trade_script(&w, t);
        let (events, snapshot) = w.step(&script);
        hashes.push_str(&determinism_hash(&events, &snapshot).unwrap());
    }
    (hashes, w)
}

#[test]
fn trading_is_deterministic() {
    let (a, wa) = run_trades();
    let (b, wb) = run_trades();
    assert_eq!(a, b);
    assert_eq!(credits(&wa), credits(&wb));
    // 1000 - 180 (blaster) - 60 (4 medpacs) + 12 (3 sold) = 772.
    assert_eq!(credits(&wa), 772);
}

fn info() -> SaveInfo {
    SaveInfo {
        profile: "synthetic".into(),
        origin: cotoroid_core::world_save::RunOrigin::tool("start content"),
        driver: None,
        mod_set: None,
    }
}

fn restore(bytes: &[u8], m: &TestModule) -> World {
    let save = NativeSave::parse(bytes).expect("parses");
    let mut manager: ResourceManager = m.manager();
    restore_world(
        &save,
        RestoreContext {
            manager: &mut manager,
            profile: "synthetic",
            talk: None,
            module_source: None,
        },
    )
    .expect("restores")
    .world
}

#[test]
fn a_checkpoint_with_an_open_store_resumes_exactly() {
    let (mut w, m) = world_of(DEFAULT);
    for t in 2..=6 {
        let script = trade_script(&w, t);
        w.step(&script);
    }
    assert!(w.open_store_session().is_some());
    let bytes = save_world(&w, &info())
        .expect("saves")
        .to_bytes()
        .expect("bytes");
    let again = save_world(&w, &info())
        .expect("saves")
        .to_bytes()
        .expect("bytes");
    assert_eq!(bytes, again, "the encoding is deterministic");
    let mut restored = restore(&bytes, &m);
    assert_eq!(restored.snapshot(), w.snapshot());
    assert_eq!(restored.credits(), w.credits());
    assert_eq!(
        restored.store_state(store_of(&w)),
        w.store_state(store_of(&w))
    );
    assert_eq!(restored.open_store_session(), w.open_store_session());
    for t in 7..=12 {
        let script = trade_script(&w, t);
        let (e1, s1) = w.step(&script);
        let (e2, s2) = restored.step(&trade_script(&restored, t));
        assert_eq!(
            determinism_hash(&e1, &s1).unwrap(),
            determinism_hash(&e2, &s2).unwrap(),
            "tick {t}"
        );
    }
    assert_eq!(credits(&w), credits(&restored));
}

#[test]
fn a_changed_stock_template_is_refused_on_restore() {
    let (w, mut m) = world_of(DEFAULT);
    let bytes = save_world(&w, &info())
        .expect("saves")
        .to_bytes()
        .expect("bytes");
    m.set("syn_great.uti", "Cost", Value::Dword(1));
    let save = NativeSave::parse(&bytes).expect("parses");
    let mut manager = m.manager();
    let err = restore_world(
        &save,
        RestoreContext {
            manager: &mut manager,
            profile: "synthetic",
            talk: None,
            module_source: None,
        },
    )
    .expect_err("a changed price is a changed template");
    assert_eq!(err.code(), "content:item template");
}

#[test]
fn a_world_that_never_met_a_store_saves_no_commerce_state() {
    // ADR-0031 amendment 4: the field is left out while it is at its default,
    // so a checkpoint of such a world is the bytes it was before stores.
    let world = World::synthetic(7);
    assert!(world.commerce().is_default());
    let bytes = save_world(&world, &info()).expect("saves").payload;
    let text = String::from_utf8_lossy(&bytes);
    assert!(
        !text.contains("commerce"),
        "no name for the field in the payload"
    );
    // A world with a store has the state.
    let (w, _) = world_of(DEFAULT);
    assert!(!w.commerce().is_default());
    let bytes = save_world(&w, &info()).expect("saves").payload;
    assert!(String::from_utf8_lossy(&bytes).contains("commerce"));
}

// ---- credits items ---------------------------------------------------------------------

#[test]
fn an_item_of_the_credits_base_item_becomes_credits_when_it_reaches_the_party() {
    // KotOR.js turns the item into credits when it is added to the
    // party's inventory; Cotoroid does so for a create and for a transfer.
    const CREDITS: i32 = 57;
    let mut m = stores_module(Setup {
        gold: 0,
        open: None,
        pack: false,
        ..DEFAULT
    });
    m.file(
        "syn_credits.uti",
        items_common::uti(
            "syn_credits",
            vec![
                ("BaseItem", Value::Int(CREDITS)),
                ("Tag", Value::ExoString("SYN_CREDITS".into())),
                ("StackSize", Value::Word(250)),
            ],
        ),
    );
    let pc = || call("GetFirstPC", vec![]);
    m.script(
        "syn_shop",
        vec![
            // A create on the party: credits at once, no item.
            d(
                "CreateItemOnObject",
                vec![s("syn_credits"), pc(), E::I(100)],
            ),
            // A create on a creature outside the party: an item (the synthetic
            // table has no row for it, so it is made once, whatever the count).
            d(
                "CreateItemOnObject",
                vec![s("syn_credits"), tag("SYN_CREATURE"), E::I(7)],
            ),
            // Giving it to the party turns it into credits.
            d(
                "GiveItem",
                vec![
                    call(
                        "GetItemPossessedBy",
                        vec![tag("SYN_CREATURE"), s("SYN_CREDITS")],
                    ),
                    pc(),
                ],
            ),
        ],
    );
    let mut w = m.load(ScriptMode::Strict).world;
    let (events, _) = w.step(&[]);
    assert_eq!(credits(&w), 101);
    assert!(pack(&w).is_empty(), "no credits item is left in the pack");
    assert!(
        w.inventory_view(interact_common::creature())
            .iter()
            .all(|i| i.base_item != CREDITS),
        "the creature gave its credits item away"
    );
    let changes: Vec<(u32, i64)> = events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::CreditsChanged { credits, delta, .. } => Some((*credits, *delta)),
            _ => None,
        })
        .collect();
    assert_eq!(changes, vec![(100, 100), (101, 1)]);
    assert_eq!(w.store_stats().credit_items_absorbed, 2);
    assert_eq!(w.store_stats().credit_units_absorbed, 101);
}

// ---- script walks and creation (ADR-0025 amendment 30) -----------------------------

fn flag_local(w: &World, i: u8) -> bool {
    w.scripts().unwrap().objects[&player()].locals.booleans & (1u128 << i) != 0
}

fn set_flag_local(i: i32, value: E) -> St {
    d(
        "SetLocalBoolean",
        vec![call("GetFirstPC", vec![]), E::I(i), value],
    )
}

fn valid(e: E) -> E {
    call("GetIsObjectValid", vec![e])
}

/// A world whose module-load script is `body`, over a store of finite
/// medpacs (a stack of 3) and a blaster; the pack starts empty.
fn script_world(body: Vec<St>) -> World {
    let mut m = stores_module(Setup {
        open: None,
        pack: false,
        ..DEFAULT
    });
    m.set(
        "syn_m.utm",
        "ItemList",
        Value::List(vec![
            stock_entry("syn_medpac", 0),
            stock_entry("syn_blaster", 0),
        ]),
    );
    m.script("syn_shop", body);
    let mut w = m.load(ScriptMode::Strict).world;
    w.step(&[]);
    w
}

fn stock_stacks(w: &World, base: i32) -> Vec<u32> {
    w.stock_view(store_of(w))
        .iter()
        .filter(|s| s.item.base_item == base)
        .map(|s| s.item.stack)
        .collect()
}

#[test]
fn an_inventory_walk_over_a_store_answers_invalid_whatever_it_stocks() {
    let pc = || call("GetFirstPC", vec![]);
    let w = script_world(vec![
        d("CreateItemOnObject", vec![s("syn_medpac"), pc(), E::I(2)]),
        set_flag_local(
            1,
            valid(call("GetFirstItemInInventory", vec![tag(STORE_TAG)])),
        ),
        set_flag_local(
            2,
            valid(call("GetNextItemInInventory", vec![tag(STORE_TAG)])),
        ),
        // The walk over a creature is not touched.
        set_flag_local(3, valid(call("GetFirstItemInInventory", vec![pc()]))),
    ]);
    assert!(!flag_local(&w, 1), "first item of a stocked store");
    assert!(!flag_local(&w, 2), "next item of a store");
    assert!(flag_local(&w, 3), "first item of a creature's pack");
}

#[test]
fn creating_an_item_on_an_item_answers_invalid_and_makes_nothing() {
    let pc = || call("GetFirstPC", vec![]);
    let w = script_world(vec![
        d("CreateItemOnObject", vec![s("syn_medpac"), pc(), E::I(2)]),
        set_flag_local(
            1,
            valid(call(
                "CreateItemOnObject",
                vec![
                    s("syn_medpac"),
                    call("GetItemPossessedBy", vec![pc(), s("syn_medpac")]),
                    E::I(1),
                ],
            )),
        ),
    ]);
    assert!(!flag_local(&w, 1));
    assert_eq!(pack(&w).iter().map(|(_, _, n)| *n).sum::<u32>(), 2);
}

#[test]
fn items_created_on_a_store_grow_an_identical_stack_in_place() {
    let w = script_world(vec![
        d(
            "CreateItemOnObject",
            vec![s("syn_medpac"), tag(STORE_TAG), E::I(2)],
        ),
        d(
            "CreateItemOnObject",
            vec![s("syn_medpac"), tag(STORE_TAG), E::I(1)],
        ),
        // A different item starts its own entry.
        d(
            "CreateItemOnObject",
            vec![s("syn_great"), tag(STORE_TAG), E::I(1)],
        ),
    ]);
    // The stock entry held 5 medpacs; the two creations grew it by 3.
    let medpacs = stock_stacks(&w, MEDPAC);
    assert_eq!(medpacs, [8], "one stack, not one per creation");
    assert_eq!(stock_stacks(&w, GREAT).len(), 1);
}

#[test]
fn items_created_on_a_store_that_has_them_without_end_are_discarded() {
    let mut m = stores_module(Setup {
        open: None,
        pack: false,
        ..DEFAULT
    });
    m.script(
        "syn_shop",
        vec![d(
            "CreateItemOnObject",
            vec![s("syn_medpac"), tag(STORE_TAG), E::I(5)],
        )],
    );
    let mut w = m.load(ScriptMode::Strict).world;
    w.step(&[]);
    assert_eq!(stock_stacks(&w, MEDPAC).len(), 1);
}
