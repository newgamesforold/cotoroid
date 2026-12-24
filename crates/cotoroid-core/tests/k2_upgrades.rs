// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! KotOR II upgrade slots by item category, the `UpgradeLevel` gate and the
//! worn-item confirmation (ADR-0065 amendment 1,
//! `specs/items.md` sections 16 and 18) on the synthetic workbench content;
//! KotOR I keeps reading an item's slots from its own gated properties.
//! No game content.

use crate::combat_common::{self, player};
use crate::items_common::uti;
use crate::scripts_common::TestModule;
use crate::upgrades_common::{
    CELL, P_AC, P_LIMIT_FEAT, PLATE, SCOPE, T_MELEE, UPGRADE, accepted, content, gated,
    give_upgrade, install, open_screen, plain, refusal, remove, table,
};

use cotoroid_core::World;
use cotoroid_core::items::{ItemLocation, slots};
use cotoroid_formats::gff::Value;
use cotoroid_protocol::{
    CoreCommand, ItemId, RejectReason, UpgradeItemView, UpgradeRefusal, UpgradeSlotKind,
};
use cotoroid_resources::GameId;

/// The upgrade content with three templates that carry an `UpgradeLevel`:
/// a host (level 2), a scope (level 3) and a cell (level 1). They are read
/// at module load because `itemcreate.2da` lists them.
fn k2_content() -> TestModule {
    let mut m = content();
    m.file(
        "itemcreate.2da",
        table(
            &["label", "skill", "group", "base_skill"],
            &[
                &["syn_host", "0", "0", "0"],
                &["syn_scope", "0", "0", "0"],
                &["syn_cell", "0", "0", "0"],
            ],
        ),
    );
    for (name, base, level) in [
        ("syn_host", PLATE, 2),
        ("syn_scope", UPGRADE, 3),
        ("syn_cell", UPGRADE, 1),
    ] {
        m.file(
            &format!("{name}.uti"),
            uti(
                name,
                vec![
                    ("BaseItem", Value::Int(base)),
                    ("Cost", Value::Dword(1)),
                    ("StackSize", Value::Word(1)),
                    ("Identified", Value::Byte(1)),
                    ("Tag", Value::ExoString(name.to_ascii_uppercase())),
                    ("UpgradeLevel", Value::Byte(level)),
                ],
            ),
        );
    }
    m
}

fn world(game: GameId) -> World {
    let mut w = combat_common::load(&k2_content(), 1);
    w.set_game_for_test(game);
    w
}

fn host_of(w: &mut World, props: Vec<cotoroid_core::ItemProp>) -> ItemId {
    w.add_item(plain(PLATE, Some("syn_host"), props, player()))
        .unwrap()
}

/// A property that waits for no upgrade.
fn prop(name: i32, subtype: i32, table: i32, value: i32) -> cotoroid_core::ItemProp {
    cotoroid_core::ItemProp {
        upgrade: None,
        ..gated(name, subtype, table, value, 0)
    }
}

/// An upgrade item with properties of its own.
fn part(w: &mut World, row: u16, props: Vec<cotoroid_core::ItemProp>) -> ItemId {
    let id = give_upgrade(w, player(), row);
    w.update_item(id, |i| i.props = props);
    id
}

fn defence(w: &World) -> i32 {
    w.derived(player()).unwrap().values.defence.effects
}

fn view(w: &World, host: ItemId) -> UpgradeItemView {
    w.upgrade_item_view(host).expect("a view")
}

#[test]
fn a_kotor_two_item_has_the_slots_of_its_category() {
    let mut w = world(GameId::K2);
    // No gated property at all: the category gives the slots.
    let host = host_of(&mut w, Vec::new());
    open_screen(&mut w);
    let v = view(&w, host);
    let types: Vec<u8> = v.slots.iter().map(|s| s.upgrade_type).collect();
    assert_eq!(types, [4, 5, 6], "a blaster-category item (itemtype 3)");
    assert!(v.slots.iter().all(|s| s.kind == UpgradeSlotKind::Upgrade));

    // KotOR I: the same item has no slot (nothing waits for an upgrade).
    let mut w = world(GameId::K1);
    let host = host_of(&mut w, Vec::new());
    open_screen(&mut w);
    assert!(view(&w, host).slots.is_empty());
}

#[test]
fn an_upgrade_above_the_hosts_level_is_refused() {
    let mut w = world(GameId::K2);
    let host = host_of(&mut w, Vec::new());
    let scope = give_upgrade(&mut w, player(), SCOPE);
    let cell = give_upgrade(&mut w, player(), CELL);
    open_screen(&mut w);
    assert_eq!(
        refusal(&mut w, install(host, 0, scope)),
        RejectReason::CannotUpgrade(UpgradeRefusal::LevelTooHigh)
    );
    // Level 1 into the host of level 2: the second slot (type 5).
    accepted(&mut w, install(host, 1, cell));
    assert_eq!(w.items().get(host).unwrap().upgrades.len(), 1);

    // KotOR I has no level gate (and its slots need a gate property).
    let mut w = world(GameId::K1);
    let host = host_of(
        &mut w,
        vec![gated(0, 0, 0, 0, SCOPE), gated(0, 0, 0, 0, CELL)],
    );
    let scope = give_upgrade(&mut w, player(), SCOPE);
    open_screen(&mut w);
    accepted(&mut w, install(host, 0, scope));
}

#[test]
fn an_install_that_adds_a_feat_limit_to_a_worn_item_asks_first() {
    let props = || vec![gated(P_LIMIT_FEAT, 99, 0, 0, CELL)];
    let mut w = world(GameId::K2);
    let host = host_of(&mut w, Vec::new());
    // (am. 25) The limit is the upgrade's own.
    let cell = part(&mut w, CELL, vec![prop(P_LIMIT_FEAT, 99, 0, 0)]);
    accepted(
        &mut w,
        CoreCommand::Equip {
            actor: player(),
            item: host,
            slot: slots::BODY,
        },
    );
    assert!(matches!(
        w.items().get(host).unwrap().location,
        ItemLocation::Equipped { .. }
    ));
    open_screen(&mut w);
    assert_eq!(
        refusal(&mut w, install(host, 1, cell)),
        RejectReason::CannotUpgrade(UpgradeRefusal::WouldUnequip)
    );
    // Nothing changed.
    assert!(w.items().get(host).unwrap().upgrades.is_empty());
    assert!(matches!(
        w.items().get(host).unwrap().location,
        ItemLocation::Equipped { .. }
    ));
    // Confirmed: installed, and the item is off its wearer.
    accepted(
        &mut w,
        CoreCommand::InstallUpgradeUnequipping {
            actor: player(),
            host,
            slot: 1,
            upgrade: cell,
        },
    );
    let item = w.items().get(host).unwrap();
    assert_eq!(item.upgrades.len(), 1);
    assert!(
        matches!(item.location, ItemLocation::Inventory(_)),
        "{:?}",
        item.location
    );

    // KotOR I installs without asking and keeps the item worn.
    let mut w = world(GameId::K1);
    let host = host_of(&mut w, props());
    let cell = give_upgrade(&mut w, player(), CELL);
    accepted(
        &mut w,
        CoreCommand::Equip {
            actor: player(),
            item: host,
            slot: slots::BODY,
        },
    );
    open_screen(&mut w);
    accepted(&mut w, install(host, 0, cell));
    assert!(matches!(
        w.items().get(host).unwrap().location,
        ItemLocation::Equipped { .. }
    ));
}

// ---- ADR-0030 amendment 25: an upgrade brings its own properties -----------------------

#[test]
fn an_upgrade_brings_its_own_properties_in_kotor_two() {
    for (game, gain) in [(GameId::K2, 3), (GameId::K1, 1)] {
        let mut w = world(game);
        // The host's own entry waits for the cell's row (KotOR I's way); the
        // cell has a defence bonus of 3.
        let host = host_of(&mut w, vec![gated(P_AC, 0, T_MELEE, 1, CELL)]);
        let cell = part(&mut w, CELL, vec![prop(P_AC, 0, T_MELEE, 3)]);
        accepted(
            &mut w,
            CoreCommand::Equip {
                actor: player(),
                item: host,
                slot: slots::BODY,
            },
        );
        let before = defence(&w);
        open_screen(&mut w);
        let slot = if game == GameId::K2 { 1 } else { 0 };
        let offered = view(&w, host);
        assert!(offered.slots[usize::from(slot)].fits[0].activates);
        accepted(&mut w, install(host, slot, cell));
        assert_eq!(defence(&w), before + gain, "{game:?}");
        let card = w.item_card(host).unwrap();
        assert_eq!(card.defence_bonus, gain, "the card shows it, {game:?}");
        accepted(&mut w, remove(host, slot));
        assert_eq!(defence(&w), before, "taken out, {game:?}");
    }
}

/// An item as an original KotOR II save holds it: the upgrade's properties in
/// the item's own list, linked to the slot by `PropUpgrade`, beside one that
/// waits for a row and one of the item's own.
#[test]
fn an_original_kotor_two_save_item_keeps_its_upgrades_apart() {
    use cotoroid_formats::gff::Struct;
    let mut s = Struct::new(0);
    s.push("BaseItem", Value::Int(PLATE));
    s.push("Upgrades", Value::Dword(0));
    for slot in 0..6 {
        let row = if slot == 1 {
            i16::try_from(CELL).unwrap()
        } else {
            -1
        };
        s.push(format!("UpgradeSlot{slot}"), Value::Short(row));
    }
    let entry = |value: u8, upgrade: u8, link: u8| {
        let mut p = Struct::new(0);
        p.push("PropertyName", Value::Word(u16::try_from(P_AC).unwrap()));
        p.push("Subtype", Value::Word(0));
        p.push("CostTable", Value::Byte(u8::try_from(T_MELEE).unwrap()));
        p.push("CostValue", Value::Byte(value));
        p.push("UpgradeType", Value::Byte(upgrade));
        p.push("PropUpgrade", Value::Byte(link));
        p
    };
    let own = u8::MAX;
    s.push(
        "PropertiesList",
        Value::List(vec![
            entry(1, u8::MAX, own),
            entry(2, u8::try_from(CELL).unwrap(), own),
            entry(3, u8::MAX, 2),
        ]),
    );
    let item = cotoroid_core::items::Item::from_uti(
        &cotoroid_formats::uti::Uti::from_struct(&s).unwrap(),
        ItemLocation::Inventory(player()),
    );
    assert_eq!(item.props.len(), 2, "its own, the waiting one among them");
    assert_eq!(item.upgrades.len(), 1);
    assert_eq!(item.upgrades[0].row, CELL);
    assert_eq!(item.upgrades[0].item.props.len(), 1);

    let mut w = world(GameId::K2);
    let before = defence(&w);
    let host = w.add_item(item).unwrap();
    accepted(
        &mut w,
        CoreCommand::Equip {
            actor: player(),
            item: host,
            slot: slots::BODY,
        },
    );
    assert_eq!(defence(&w), before + 1 + 3, "never the waiting one");
}
