// SPDX-License-Identifier: GPL-3.0-or-later

//! Shared content for the workbench tests (ADR-0030 amendment 5):
//! a synthetic `baseitems.2da`, cost tables and `upgrade.2da`, a pistol with
//! gated properties, upgrade items and the screen helpers. Nothing here comes
//! from game content.

#![allow(dead_code, unreachable_pub, clippy::unwrap_used)]

use cotoroid_core::items::{Item, ItemLocation, slots};
use cotoroid_core::{EffectKind, ItemProp, World};
use cotoroid_formats::twoda::TwoDa;
use cotoroid_protocol::{
    CommandOutcome, CoreCommand, CoreEvent, EntityId, ItemId, Query, QueryResult, RejectReason,
    UpgradeItemView, UpgradeScreenView,
};

use crate::combat_common::{self, cmd, module, outcome, player};
use crate::scripts_common;

// ---- the synthetic tables ---------------------------------------------------------

pub const BLADE: i32 = 0;
pub const GREAT: i32 = 1;
pub const PLATE: i32 = 2;
pub const DROID_PLATE: i32 = 3;
pub const GAUNTLETS: i32 = 4;
pub const ROBE: i32 = 5;
pub const BELT: i32 = 6;
pub const PISTOL: i32 = 7;

/// The feat the blade needs.
pub const BLADE_FEAT: i32 = 20;

// Property ids of the K1 declarations (the synthetic registry has none, so the
// layer's fallbacks are what these are).
pub const P_ABILITY: i32 = 0;
pub const P_AC: i32 = 1;
pub const P_ENHANCE: i32 = 5;
pub const P_ATTACK_PENALTY: i32 = 8;
pub const P_FEAT: i32 = 9;
pub const P_DAMAGE: i32 = 11;
pub const P_IMMUNITY: i32 = 24;
pub const P_SAVE_ELEMENT: i32 = 26;
pub const P_SAVE_SPECIFIC: i32 = 27;
pub const P_SKILL: i32 = 36;
pub const P_ATTACK: i32 = 38;
pub const P_LIMIT_ALIGN: i32 = 43;
pub const P_LIMIT_CLASS: i32 = 44;
pub const P_LIMIT_RACE: i32 = 45;
pub const P_DECR_ABILITY: i32 = 19;
pub const P_LIMIT_FEAT: i32 = 57;

// Cost tables (rows of the synthetic `iprp_costtable.2da`).
pub const T_BONUS: i32 = 1;
pub const T_MELEE: i32 = 2;
pub const T_DAMAGE: i32 = 4;
pub const T_NEG5: i32 = 20;

pub fn table(cols: &[&str], rows: &[&[&str]]) -> Vec<u8> {
    let mut t = TwoDa::new(cols.iter().map(|c| (*c).to_owned()).collect());
    for r in rows {
        t.push_row(
            r.iter()
                .map(|c| (*c != "****").then(|| (*c).to_owned()))
                .collect(),
        );
    }
    t.to_binary().unwrap()
}

/// The synthetic `baseitems.2da`: the columns the rules read, plus the
/// restriction columns.
pub fn baseitems() -> Vec<u8> {
    let cols = [
        "label",
        "name",
        "equipableslots",
        "itemclass",
        "weaponwield",
        "weapontype",
        "damageflags",
        "weaponsize",
        "rangedweapon",
        "maxattackrange",
        "prefattackdist",
        "minrange",
        "maxrange",
        "numdice",
        "dietoroll",
        "critthreat",
        "crithitmult",
        "baseac",
        "dexbonus",
        "reqfeat0",
        "reqfeat1",
        "reqfeat2",
        "reqfeat3",
        "reqfeat4",
        "ammunitiontype",
        "specfeat",
        "focfeat",
        "basecost",
        "itemtype",
        "droidorhuman",
        "denysubrace",
    ];
    let weapon = |label: &str, slots: &str, wield: &str, req: &str| -> Vec<String> {
        [
            label, "30", slots, "i_blade", wield, "3", "1", "3", "****", "****", "1.5", "0", "100",
            "1", "8", "2", "2", "****", "0", req, "****", "****", "****", "****", "****", "2", "1",
            "2.5", "1", "0", "0",
        ]
        .map(str::to_owned)
        .to_vec()
    };
    let other = |label: &str, slots: &str, baseac: &str, dex: &str, droid: &str, deny: &str| {
        [
            label, "32", slots, "i_plate", "****", "****", "****", "****", "****", "****", "****",
            "0", "100", "****", "****", "****", "****", baseac, dex, "****", "****", "****",
            "****", "****", "****", "****", "****", "9", "3", droid, deny,
        ]
        .map(str::to_owned)
        .to_vec()
    };
    let rows = [
        weapon("Blade", "0x0030", "2", "20"),
        weapon("Great", "0x0010", "3", "****"),
        other("Plate", "0x0002", "5", "2", "0", "0"),
        other("DroidPlate", "0x0002", "3", "6", "2", "0"),
        other("Gauntlets", "0x0008", "****", "****", "1", "0"),
        other("Robe", "0x0002", "****", "8", "0", "0x00000002"),
        other("Belt", "0x0400", "****", "****", "0", "0"),
        weapon("Pistol", "0x0030", "4", "****"),
        other("Upgrade", "0x0000", "****", "****", "0", "0"),
    ];
    let mut t = TwoDa::new(cols.iter().map(|c| (*c).to_owned()).collect());
    for r in rows {
        t.push_row(r.iter().map(|c| (c != "****").then(|| c.clone())).collect());
    }
    t.to_binary().unwrap()
}

pub fn add_tables(m: &mut scripts_common::TestModule) {
    m.file(
        "upgrade.2da",
        table(
            &["label", "template", "upgradetype"],
            &[
                &["CrystalA", "syn_crystal_a", "0"],
                &["CrystalB", "syn_crystal_b", "0"],
                &["Scope", "syn_scope", "4"],
                &["Cell", "syn_cell", "5"],
            ],
        ),
    );
    m.file("baseitems.2da", baseitems());
    let mut names = vec!["****"; 22];
    names[1] = "iprp_bonuscost";
    names[2] = "iprp_meleecost";
    names[4] = "iprp_damagecost";
    names[20] = "iprp_neg5cost";
    let rows: Vec<Vec<&str>> = names.iter().map(|n| vec![*n]).collect();
    let refs: Vec<&[&str]> = rows.iter().map(Vec::as_slice).collect();
    m.file("iprp_costtable.2da", table(&["name"], &refs));
    let plus = table(
        &["label", "value"],
        &[
            &["Random", "0"],
            &["1", "1"],
            &["2", "2"],
            &["3", "3"],
            &["4", "4"],
            &["5", "5"],
        ],
    );
    m.file("iprp_bonuscost.2da", plus.clone());
    m.file("iprp_meleecost.2da", plus);
    m.file(
        "iprp_damagecost.2da",
        table(
            &["label", "numdice", "die"],
            &[
                &["Random", "****", "****"],
                &["1", "****", "****"],
                &["2", "****", "****"],
                &["3", "****", "****"],
                &["4", "****", "****"],
                &["5", "****", "****"],
                &["1d4", "1", "4"],
            ],
        ),
    );
    m.file(
        "iprp_neg5cost.2da",
        table(
            &["label", "value"],
            &[
                &["Random", "0"],
                &["-1", "-1"],
                &["-2", "-2"],
                &["-3", "-3"],
            ],
        ),
    );
}

pub fn content() -> scripts_common::TestModule {
    let mut m = module();
    add_tables(&mut m);
    m
}

pub fn world() -> World {
    combat_common::load(&content(), 1)
}

// ---- items ---------------------------------------------------------------------------

pub const UPGRADE: i32 = 8;
pub const CRYSTAL_A: u16 = 0;
pub const CRYSTAL_B: u16 = 1;
pub const SCOPE: u16 = 2;
pub const CELL: u16 = 3;
pub const TEMPLATES: [&str; 4] = ["syn_crystal_a", "syn_crystal_b", "syn_scope", "syn_cell"];

pub fn gated(name: i32, subtype: i32, table: i32, value: i32, row: u16) -> ItemProp {
    ItemProp {
        name,
        subtype,
        cost_table: Some(table),
        cost_value: Some(value),
        upgrade: Some(i32::from(row)),
        ..Default::default()
    }
}

pub fn plain(base: i32, template: Option<&str>, props: Vec<ItemProp>, owner: EntityId) -> Item {
    Item {
        template: template.map(str::to_owned),
        tag: format!("t{base}"),
        base_item: base,
        stack_size: 1,
        charges: 0,
        plot: false,
        identified: true,
        stolen: false,
        droppable: true,
        non_equippable: false,
        properties: u32::try_from(props.len()).unwrap(),
        props,
        model_variation: 1,
        texture_variation: 0,
        value: 0,
        text: None,
        upgrades: Vec::new(),
        arrived: 0,
        location: ItemLocation::Inventory(owner),
    }
}

/// A pistol whose attack bonus waits for crystal A, whose damage bonus waits
/// for crystal B and whose second attack bonus waits for the scope: the
/// crystal slot (type 0) and the scope slot (type 4).
pub fn pistol_props() -> Vec<ItemProp> {
    vec![
        gated(P_ATTACK, 0, T_MELEE, 2, CRYSTAL_A),
        gated(P_DAMAGE, 2, T_DAMAGE, 3, CRYSTAL_B),
        gated(P_ATTACK, 0, T_MELEE, 1, SCOPE),
    ]
}

pub fn give_host(w: &mut World, owner: EntityId, props: Vec<ItemProp>) -> ItemId {
    w.add_item(plain(PISTOL, None, props, owner)).unwrap()
}

pub fn give_upgrade(w: &mut World, owner: EntityId, row: u16) -> ItemId {
    w.add_item(plain(
        UPGRADE,
        Some(TEMPLATES[usize::from(row)]),
        Vec::new(),
        owner,
    ))
    .unwrap()
}

pub fn run(w: &mut World, body: CoreCommand) -> (CommandOutcome, Vec<CoreEvent>) {
    let (events, _) = w.step(&[cmd(90, body)]);
    (outcome(&events, 90).expect("result"), events)
}

pub fn accepted(w: &mut World, body: CoreCommand) -> Vec<CoreEvent> {
    let (o, events) = run(w, body);
    assert_eq!(o, CommandOutcome::Accepted { action: None }, "{events:?}");
    events
}

pub fn install(host: ItemId, slot: u8, upgrade: ItemId) -> CoreCommand {
    CoreCommand::InstallUpgrade {
        actor: player(),
        host,
        slot,
        upgrade,
    }
}

pub fn remove(host: ItemId, slot: u8) -> CoreCommand {
    CoreCommand::RemoveUpgrade {
        actor: player(),
        host,
        slot,
    }
}

pub fn refusal(w: &mut World, body: CoreCommand) -> RejectReason {
    match run(w, body).0 {
        CommandOutcome::Rejected(r) => r,
        other => panic!("expected a refusal, got {other:?}"),
    }
}

pub fn open_screen(w: &mut World) {
    assert!(w.test_show_upgrade_screen(None));
    w.step(&[]);
    assert!(w.upgrade_screen_open());
}

pub fn equip_host(w: &mut World, host: ItemId) {
    accepted(
        w,
        CoreCommand::Equip {
            actor: player(),
            item: host,
            slot: slots::RIGHT_WEAPON,
        },
    );
}

pub fn item_view(w: &World, item: ItemId) -> UpgradeItemView {
    match &w.query(&[Query::UpgradeItem { item }])[0] {
        QueryResult::UpgradeItem(Some(v)) => v.clone(),
        other => panic!("{other:?}"),
    }
}

pub fn screen_view(w: &World) -> Option<UpgradeScreenView> {
    match &w.query(&[Query::UpgradeScreen])[0] {
        QueryResult::UpgradeScreen(v) => v.clone(),
        other => panic!("{other:?}"),
    }
}

pub fn kinds(w: &World, id: EntityId) -> Vec<EffectKind> {
    w.effects_of(id).iter().map(|e| e.kind).collect()
}

pub fn derived(w: &World) -> cotoroid_core::Derived {
    w.derived(player()).expect("sheet")
}

pub fn pack(w: &World) -> Vec<ItemId> {
    w.inventory_of(player()).to_vec()
}
