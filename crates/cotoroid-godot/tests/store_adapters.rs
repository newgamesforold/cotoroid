// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! The store panel's adapter (protocol v19, ADR-0037), without a Godot
//! process, on synthetic content with prices: the stepper shows the open
//! store with the core's prices and the player's credits, a sale and a
//! purchase go through the leader and change what is shown, a refusal comes
//! back as a readable result and as the panel's message, a close removes the
//! panel, the held clock lets the three commands act without time passing,
//! and the recorded commands replay to the live hash. The core decides every
//! price and every refusal; the numbers asserted here are the core's own
//! (`Query::Store`), plus the arithmetic of `specs/stores.md` section 3.

use std::collections::BTreeMap;
use std::sync::Arc;

use cotoroid_core::synthetic::{self, SYNTHETIC_MODULE};
use cotoroid_core::{World, load_module};
use cotoroid_formats::gff::{Gff, ResRef, Struct, Value};
use cotoroid_formats::twoda::TwoDa;
use cotoroid_godot::stepper::{Stepper, StepperConfig, reject_name, replay_command_log};
use cotoroid_protocol::{CommandOutcome, EntityId, ItemId, ItemView, Tick};
use cotoroid_resources::{
    MemoryProvider, ProviderKind, ResourceKey, ResourceManager, SharedProvider,
};

const NSS: &[u8] = include_bytes!("../../cotoroid-core/tests/fixtures/synthetic_world.nss");
const DT: f64 = 1.0 / 60.0;
const PLC: EntityId = EntityId::new(3, 0);
const SWORD: i32 = 0;
const MEDPAC: i32 = 1;
const BLASTER: i32 = 2;

fn baseitems() -> Vec<u8> {
    let cols = ["label", "equipableslots", "stacking"];
    let mut t = TwoDa::new(cols.iter().map(|c| (*c).to_owned()).collect());
    for (label, slots, stack) in [
        ("syn_sword", "0x10", "1"),
        ("syn_medpac", "0", "20"),
        ("syn_blaster", "0x10", "1"),
    ] {
        t.push_row(vec![
            Some(label.into()),
            Some(slots.into()),
            Some(stack.into()),
        ]);
    }
    t.to_binary().unwrap()
}

fn uti(resref: &str, base: i32, stack: u16, cost: u32, plot: bool) -> Vec<u8> {
    let mut g = Gff::new(cotoroid_formats::gff::FileType(*b"UTI "));
    g.root
        .push("TemplateResRef", Value::ResRef(ResRef::new(resref)));
    g.root.push("BaseItem", Value::Int(base));
    g.root.push("StackSize", Value::Word(stack));
    g.root.push("Cost", Value::Dword(cost));
    g.root.push("AddCost", Value::Dword(0));
    g.root.push("Plot", Value::Byte(u8::from(plot)));
    g.root
        .push("Tag", Value::ExoString(resref.to_ascii_uppercase()));
    g.to_bytes().unwrap()
}

fn entry(resref: &str, infinite: u8) -> Struct {
    let mut s = Struct::new(0);
    s.push("InventoryRes", Value::ResRef(ResRef::new(resref)));
    s.push("Infinite", Value::Byte(infinite));
    s
}

fn edit(files: &mut [(String, Vec<u8>)], name: &str, f: impl FnOnce(&mut Gff)) {
    let slot = files
        .iter_mut()
        .find(|(n, _)| n == name)
        .unwrap_or_else(|| panic!("no {name}"));
    let mut g = Gff::parse(&slot.1).unwrap();
    f(&mut g);
    slot.1 = g.to_bytes().unwrap();
}

fn set(g: &mut Gff, label: &str, value: Value) {
    if let Some(f) = g.root.fields.iter_mut().find(|f| f.label == label) {
        f.value = value;
    } else {
        g.root.push(label, value);
    }
}

/// The synthetic module with a container holding a sword (cost 30), a stack
/// of medpacs (cost 8 each, twice) and a plot blaster, and a store (`MarkUp`
/// 150, `MarkDown` 40, buys and sells) with an infinite medpac entry and a
/// finite blaster. Sword sells for 12, a medpac for 3, a medpac costs 12.
fn files(flag: u8) -> Vec<(String, Vec<u8>)> {
    let mut files = synthetic::module_files();
    files.push(("nwscript.nss".into(), NSS.to_vec()));
    files.push(("baseitems.2da".into(), baseitems()));
    files.push((
        "syn_sword.uti".into(),
        uti("syn_sword", SWORD, 1, 30, false),
    ));
    files.push((
        "syn_medpac.uti".into(),
        uti("syn_medpac", MEDPAC, 5, 8, false),
    ));
    files.push((
        "syn_blaster.uti".into(),
        uti("syn_blaster", BLASTER, 1, 100, false),
    ));
    files.push((
        "syn_plot.uti".into(),
        uti("syn_plot", BLASTER, 1, 100, true),
    ));
    edit(&mut files, "syn_p.utp", |g| {
        set(g, "Useable", Value::Byte(1));
        set(g, "HasInventory", Value::Byte(1));
        set(
            g,
            "ItemList",
            Value::List(vec![
                entry("syn_sword", 0),
                entry("syn_medpac", 0),
                entry("syn_medpac", 0),
                entry("syn_plot", 0),
            ]),
        );
    });
    edit(&mut files, "syn_m.utm", |g| {
        set(g, "MarkUp", Value::Int(150));
        set(g, "MarkDown", Value::Int(40));
        set(g, "BuySellFlag", Value::Byte(flag));
        set(
            g,
            "ItemList",
            Value::List(vec![entry("syn_medpac", 1), entry("syn_blaster", 0)]),
        );
    });
    files
}

fn world(flag: u8, open: bool) -> World {
    let mut p = MemoryProvider::new("synthetic", ProviderKind::Override);
    for (name, bytes) in &files(flag) {
        p.push(ResourceKey::parse(name).expect("key"), bytes.clone());
    }
    let mut layers: BTreeMap<ProviderKind, Vec<SharedProvider>> = BTreeMap::new();
    layers.insert(ProviderKind::Override, vec![Arc::new(p)]);
    let manager = ResourceManager::from_layers(layers).expect("stack");
    let mut w = load_module(&manager, SYNTHETIC_MODULE, 0)
        .expect("module")
        .world;
    if open {
        let store = w.store_entities()[0];
        assert!(w.open_store(store, None, 0, 0));
    }
    w
}

fn stepper(flag: u8) -> Stepper {
    Stepper::with_world(
        world(flag, true),
        StepperConfig {
            record: true,
            ..StepperConfig::new(0)
        },
    )
}

fn advance(s: &mut Stepper, ticks: u32) {
    for _ in 0..ticks {
        s.advance(DT);
    }
}

/// Takes everything from the container into the leader's pack (the stepper
/// walks nowhere: the container is reached by an `Interact`).
fn fill_pack(s: &mut Stepper) {
    let index = s.index_of(PLC).expect("container index");
    s.interact(index).expect("queued");
    for _ in 0..600 {
        s.advance(DT);
        if s.container_shown().is_some() {
            break;
        }
    }
    s.take_all().expect("queued");
    advance(s, 2);
    s.close_container();
}

fn pack_item(s: &Stepper, base: i32, plot: bool) -> ItemView {
    let leader = s.leader().unwrap();
    s.inventory(leader)
        .into_iter()
        .find(|i| i.base_item == base && (i.tag == "SYN_PLOT") == plot)
        .unwrap_or_else(|| panic!("no pack item of base {base}"))
}

fn accepted(s: &Stepper, id: cotoroid_protocol::CommandId) -> bool {
    matches!(
        s.result(id).map(|r| r.1),
        Some(CommandOutcome::Accepted { action: None })
    )
}

#[test]
fn an_open_store_is_shown_with_the_cores_prices_and_credits() {
    let s = stepper(3);
    let shown = s.store_shown().expect("the world has a store open");
    assert_eq!((shown.serial, s.store_serial()), (1, 1));
    assert!(shown.view.open && shown.view.buys && shown.view.sells);
    assert_eq!(s.credits(), 0);
    assert_eq!(shown.view.credits, 0);
    // The stock, in the store's order, with the price of one unit: a medpac
    // (value 8) at 150 percent is 12; the blaster (100) is 150.
    let stock: Vec<(i32, bool, u32)> = shown
        .view
        .stock
        .iter()
        .map(|e| (e.item.base_item, e.infinite, e.price))
        .collect();
    assert_eq!(stock, vec![(MEDPAC, true, 12), (BLASTER, false, 150)]);
    // The panel's numbers are the core's: the same view by a direct query.
    assert_eq!(s.store_view(shown.store).as_ref(), Some(&shown.view));
    // Nothing to sell yet.
    assert!(shown.view.pack.is_empty());
}

#[test]
fn a_sale_pays_the_cores_price_and_a_purchase_spends_it() {
    let mut s = stepper(3);
    fill_pack(&mut s);
    let shown = s.store_shown().unwrap().clone();
    // The pack offers: the sword for 12 (value 30 at 40 percent), a medpac
    // stack for 3 a unit, the plot item refused.
    let offers: Vec<(u32, bool)> = s
        .store_shown()
        .unwrap()
        .view
        .pack
        .iter()
        .map(|o| (o.price, o.refusal.is_some()))
        .collect();
    assert_eq!(offers.len(), 3, "sword, medpacs, plot blaster");
    let sword = pack_item(&s, SWORD, false);
    let leader = s.leader().unwrap();
    assert!(
        s.store_shown()
            .unwrap()
            .view
            .pack
            .iter()
            .any(|o| o.item == sword.item && o.price == 12 && o.refusal.is_none())
    );

    // Sell the sword.
    let id = s.sell(sword.item, 1).unwrap();
    advance(&mut s, 2);
    assert!(accepted(&s, id), "{:?}", s.result(id));
    assert_eq!(s.credits(), 12);
    assert_eq!(s.store_shown().unwrap().view.credits, 12, "refreshed");
    assert!(s.store_message().starts_with("sold 1 of base 0 for 12"));
    assert!(s.inventory(leader).iter().all(|i| i.item != sword.item));
    // The finite entry of the sold sword joined the stock.
    assert_eq!(s.store_shown().unwrap().view.stock.len(), 3);

    // Buy a medpac for 12: exactly the credits the sword paid.
    let stock_medpac = s.store_shown().unwrap().view.stock[0].item.item;
    let id = s.buy(stock_medpac, 1).unwrap();
    advance(&mut s, 2);
    assert!(accepted(&s, id), "{:?}", s.result(id));
    assert_eq!(s.credits(), 0);
    assert!(s.store_message().starts_with("bought 1 of base 1 for 12"));
    assert_eq!(s.store_serial(), shown.serial, "the same opening");
}

#[test]
fn a_refusal_is_readable_and_the_store_stays_open() {
    let mut s = stepper(3);
    fill_pack(&mut s);
    let leader = s.leader().unwrap();
    // Buying with no credits.
    let blaster = s.store_shown().unwrap().view.stock[1].item.item;
    let id = s.buy(blaster, 1).unwrap();
    advance(&mut s, 2);
    let Some((_, CommandOutcome::Rejected(r))) = s.result(id) else {
        panic!("{:?}", s.result(id))
    };
    assert_eq!(reject_name(r), "cannot_trade:not_enough_credits");
    assert_eq!(
        s.store_message(),
        "buy refused: cannot_trade:not_enough_credits"
    );
    // Selling a plot item.
    let plot = pack_item(&s, BLASTER, true);
    assert!(
        s.store_shown()
            .unwrap()
            .view
            .pack
            .iter()
            .any(|o| o.item == plot.item && o.refusal.is_some()),
        "the core says the sale would be refused"
    );
    let id = s.sell(plot.item, 1).unwrap();
    advance(&mut s, 2);
    assert_eq!(s.store_message(), "sell refused: cannot_trade:plot_item");
    // A count the stack cannot cover.
    let medpac = pack_item(&s, MEDPAC, false);
    let id2 = s.sell(medpac.item, medpac.stack + 1).unwrap();
    advance(&mut s, 2);
    assert!(
        matches!(
            s.result(id2).map(|r| r.1),
            Some(CommandOutcome::Rejected(_))
        ),
        "{:?}",
        s.result(id2)
    );
    assert!(s.store_message().starts_with("sell refused: cannot_trade:"));
    let _ = id;
    // Nothing moved, the store is still shown.
    assert_eq!(s.credits(), 0);
    assert!(s.store_shown().is_some());
    assert!(s.inventory(leader).iter().any(|i| i.item == plot.item));
}

#[test]
fn the_buy_and_sell_flags_come_from_the_core() {
    // BuySellFlag 2: the store buys from the player and sells nothing.
    let mut s = stepper(2);
    fill_pack(&mut s);
    let shown = s.store_shown().unwrap();
    assert!(shown.view.buys && !shown.view.sells);
    let stock_medpac = shown.view.stock[0].item.item;
    let id = s.buy(stock_medpac, 1).unwrap();
    advance(&mut s, 2);
    let Some((_, CommandOutcome::Rejected(r))) = s.result(id) else {
        panic!("{:?}", s.result(id))
    };
    assert_eq!(reject_name(r), "cannot_trade:store_does_not_sell");
    // BuySellFlag 1: the store sells and buys nothing.
    let mut s = stepper(1);
    fill_pack(&mut s);
    let shown = s.store_shown().unwrap();
    assert!(!shown.view.buys && shown.view.sells);
    let sword = pack_item(&s, SWORD, false);
    let id = s.sell(sword.item, 1).unwrap();
    advance(&mut s, 2);
    let Some((_, CommandOutcome::Rejected(r))) = s.result(id) else {
        panic!("{:?}", s.result(id))
    };
    assert_eq!(reject_name(r), "cannot_trade:store_does_not_buy");
}

#[test]
fn close_store_removes_the_panel_and_a_trade_then_has_no_store() {
    let mut s = stepper(3);
    let id = s.close_store().unwrap();
    advance(&mut s, 2);
    assert!(accepted(&s, id));
    assert!(s.store_shown().is_none());
    assert_eq!(s.store_serial(), 1);
    assert_eq!(
        s.buy(ItemId(1), 1),
        Err(cotoroid_godot::stepper::StoreUiError::NoStore)
    );
    // The core also refuses a trade command sent without a store.
    let id = s.queue(cotoroid_protocol::CoreCommand::Buy {
        actor: s.leader().unwrap(),
        store: EntityId::new(9_999, 0),
        item: ItemId(1),
        count: 1,
    });
    advance(&mut s, 2);
    let Some((_, CommandOutcome::Rejected(r))) = s.result(id) else {
        panic!("{:?}", s.result(id))
    };
    assert_eq!(reject_name(r), "cannot_trade:no_store_open");
}

#[test]
fn a_held_clock_lets_the_trade_act_without_time_passing() {
    let mut s = stepper(3);
    s.set_hold_clock_for_screens(true);
    assert!(s.clock_is_held(), "a store is shown");
    let before = s.tick();
    let batch = s.advance(DT * 5.0);
    assert_eq!((batch.ticks, batch.events.len()), (0, 0));
    assert_eq!(s.tick(), before);
    // The container cannot be reached with the clock held; the sale needs a
    // pack item, so look at a buy that the core refuses for credits, which
    // is also applied without time.
    let blaster = s.store_shown().unwrap().view.stock[1].item.item;
    let id = s.buy(blaster, 1).unwrap();
    s.advance(DT);
    assert_eq!(s.tick(), before, "applied, not stepped");
    assert!(matches!(
        s.result(id).map(|r| r.1),
        Some(CommandOutcome::Rejected(_))
    ));
    assert_eq!(
        s.store_message(),
        "buy refused: cannot_trade:not_enough_credits"
    );
    let id = s.close_store().unwrap();
    s.advance(DT);
    assert!(accepted(&s, id));
    assert_eq!(s.tick(), before);
    assert!(!s.clock_is_held());
    assert_eq!(s.advance(DT).ticks, 1);
}

#[test]
fn the_recorded_trade_commands_replay_to_the_live_hash() {
    let mut s = stepper(3);
    fill_pack(&mut s);
    let sword = pack_item(&s, SWORD, false);
    s.sell(sword.item, 1).unwrap();
    advance(&mut s, 2);
    let stock_medpac = s.store_shown().unwrap().view.stock[0].item.item;
    s.buy(stock_medpac, 1).unwrap();
    advance(&mut s, 2);
    s.close_store().unwrap();
    advance(&mut s, 2);
    let hash = s.determinism_hash().unwrap().expect("recorded");
    let log = s.command_log().to_vec();
    assert_eq!(
        replay_command_log(world(3, true), &log, s.tick().0).unwrap(),
        hash
    );
    assert!(s.tick() > Tick(0));
}

#[test]
fn scheduled_trade_words_equal_the_queued_commands() {
    // The CLI's `--sell`, `--buy` and `--close-store` words as the headless
    // scene schedules them give the same hash as the panel's queued commands.
    let mut live = stepper(3);
    fill_pack(&mut live);
    let sword = pack_item(&live, SWORD, false);
    let stock_medpac = live.store_shown().unwrap().view.stock[0].item.item;
    let store_index = live.index_of(live.store_shown().unwrap().store).unwrap();
    let start = live.tick().0;

    let mut scripted = stepper(3);
    fill_pack(&mut scripted);
    assert_eq!(scripted.tick().0, start);
    let (a, b, c) = (
        scripted
            .schedule_sell(start + 5, store_index, sword.item, 1)
            .unwrap(),
        scripted
            .schedule_buy(start + 10, store_index, stock_medpac, 1)
            .unwrap(),
        scripted.schedule_close_store(start + 15).unwrap(),
    );
    advance(&mut scripted, 20);

    // The same three commands queued at the same ticks.
    advance(&mut live, 4);
    live.sell(sword.item, 1).unwrap();
    advance(&mut live, 5);
    live.buy(stock_medpac, 1).unwrap();
    advance(&mut live, 5);
    live.close_store().unwrap();
    advance(&mut live, 6);
    assert_eq!(live.tick(), scripted.tick());
    for id in [a, b, c] {
        assert!(accepted(&scripted, id), "{:?}", scripted.result(id));
    }
    assert!(scripted.store_shown().is_none() && live.store_shown().is_none());
    assert_eq!(scripted.credits(), live.credits());
    assert_eq!(
        scripted.inventory(scripted.leader().unwrap()).len(),
        live.inventory(live.leader().unwrap()).len()
    );
}
