// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! The swoop upgrades of KotOR II (`minigame/swoop_upgrade.rs`,
//! `script/swoop_routines.rs`; `specs/minigame.md` section 11):
//! the table, the three equipped rows, `SWMG_GetSwoopUpgrade`,
//! `ShowSwoopUpgradeScreen`, and (v46, ADR-0066) the screen: what it lists,
//! `EquipSwoopPart`, `CloseSwoopUpgradeScreen`. Synthetic table only; no game
//! content.

use crate::k2_common::K2Module;
use crate::party_common::*;
use crate::scripts_common::{E, TestModule, call, d};

use cotoroid_core::World;
use cotoroid_core::minigame::SWOOP_SLOTS;
use cotoroid_core::world_save::{RestoreContext, SaveInfo, restore_world, save_world};
use cotoroid_formats::twoda::TwoDa;
use cotoroid_save::native::NativeSave;

/// The 13 rows of the table: row 0 stock, then three groups of levels 1..4.
fn table() -> Vec<u8> {
    let mut t = TwoDa::new(vec!["label".into(), "group".into(), "level".into()]);
    t.push_row(vec![
        Some("stock".into()),
        Some("0".into()),
        Some("0".into()),
    ]);
    for group in 0..3 {
        for level in 1..=4 {
            t.push_row(vec![
                Some(format!("part_{group}_{level}")),
                Some(group.to_string()),
                Some(level.to_string()),
            ]);
        }
    }
    t.to_binary().expect("2da")
}

fn base(with_table: bool) -> TestModule {
    let mut m = module();
    if with_table {
        m.file("swoopupgrade.2da", table());
    }
    m.with_k2_nss();
    m
}

fn level(slot: i32) -> E {
    call("SWMG_GetSwoopUpgrade", vec![E::I(slot)])
}

fn round_trip(w: &World, m: &TestModule) -> World {
    let info = SaveInfo {
        profile: "synthetic".into(),
        origin: cotoroid_core::world_save::RunOrigin::tool("start content"),
        driver: None,
        mod_set: None,
    };
    let bytes = save_world(w, &info).unwrap().to_bytes().unwrap();
    let save = NativeSave::parse(&bytes).unwrap();
    let mut manager = m.manager();
    restore_world(
        &save,
        RestoreContext {
            manager: &mut manager,
            profile: "synthetic",
            talk: None,
            module_source: None,
        },
    )
    .unwrap()
    .world
}

#[test]
fn the_level_is_the_level_column_of_the_equipped_row() {
    let m = base(true);
    let mut w = load(&m);
    assert_eq!(SWOOP_SLOTS, 3);
    assert_eq!(w.swoop_equipped(), [0, 0, 0]);
    assert_eq!((0..3).map(|s| w.swoop_upgrade_level(s)).sum::<i32>(), 0);
    assert!(w.set_swoop_equipped(0, 3)); // an engine, level 3
    assert!(w.set_swoop_equipped(1, 8)); // an accelerator, level 4
    assert!(w.set_swoop_equipped(2, 9)); // a frame, level 1
    assert_eq!(w.swoop_equipped(), [3, 8, 9]);
    assert_eq!([0, 1, 2].map(|s| w.swoop_upgrade_level(s)), [3, 4, 1]);
    // A slot out of range, or a row the table does not have, reads 0.
    assert_eq!(w.swoop_upgrade_level(3), 0);
    assert_eq!(w.swoop_upgrade_level(-1), 0);
    assert!(w.set_swoop_equipped(0, 99));
    assert_eq!(w.swoop_upgrade_level(0), 0);
    // Refused: a slot out of range, a negative row.
    assert!(!w.set_swoop_equipped(3, 1));
    assert!(!w.set_swoop_equipped(0, -1));
}

#[test]
fn an_absent_table_reads_level_zero() {
    let m = base(false);
    let mut w = load(&m);
    assert!(w.set_swoop_equipped(0, 3));
    assert_eq!(w.swoop_upgrade_level(0), 0);
}

#[test]
fn the_routine_answers_the_level_and_counts_the_screen() {
    let mut m = base(true);
    m.k2_script(
        "pa_load",
        vec![d(
            "DelayCommand",
            vec![
                E::F(1.0),
                crate::scripts_common::act(vec![
                    record(1, level(0)),
                    record(2, level(1)),
                    record(3, level(2)),
                    record(4, level(3)),
                    record(5, level(-1)),
                    d("ShowSwoopUpgradeScreen", vec![]),
                ]),
            ],
        )],
    );
    m.on_module_load("pa_load");
    let mut w = load(&m);
    run(&mut w, 2);
    assert!(w.set_swoop_equipped(0, 4));
    assert!(w.set_swoop_equipped(1, 5));
    assert!(w.set_swoop_equipped(2, 12));
    run(&mut w, 100);
    let got: Vec<_> = (1..=5).map(|i| pa(&w, i).expect("recorded")).collect();
    assert_eq!(got, [4, 1, 4, 0, 0]);
    assert!(w.scripts().unwrap().stats.aborted.is_empty());
    let defaults = &w.party().stats().routine_defaults;
    assert_eq!(defaults.get("SWMG_GetSwoopUpgrade"), Some(&2));
    // (v46) The call asks for the screen; it is no default any more.
    assert_eq!(defaults.get("swoop_upgrade_screen"), None);
    assert!(w.swoop_screen_open());
}

#[test]
fn the_equipped_rows_are_saved_and_default_is_left_out() {
    let m = base(true);
    let mut w = load(&m);
    let json = serde_json::to_value(w.party()).unwrap();
    assert!(json.get("swoop_equipped").is_none(), "{json}");
    assert!(w.set_swoop_equipped(0, 2));
    assert!(w.set_swoop_equipped(2, 11));
    let restored = round_trip(&w, &m);
    assert_eq!(restored.swoop_equipped(), [2, 0, 11]);
    // The table is content: read again on the restore.
    assert_eq!(restored.swoop_upgrade_level(0), 2);
    assert_eq!(restored.swoop_upgrade_level(2), 3);
    // All stock round-trips as it began.
    let plain = load(&m);
    let back = round_trip(&plain, &m);
    assert_eq!(back.swoop_equipped(), [0, 0, 0]);
}

// ---- the screen (v46, ADR-0066) ---------------------------------------------------------

use crate::items_common::{flagged_entry, tag_of, uti};
use crate::scripts_common::act;
use cotoroid_core::dialogue::TalkTable;
use cotoroid_formats::gff::{LocString, LocSubstring, Value};
use cotoroid_formats::tlk::{Tlk, TlkRecord};
use cotoroid_protocol::{
    CommandOutcome, CoreCommand, CoreEvent, PlayContext, Query, QueryResult, RejectReason,
    SwoopPartRefusal, SwoopUpgradeScreenView,
};
use std::sync::Arc;

/// The table with the template and description columns: row 0 stock; 1 and 2
/// engines (levels 1, 2); 3 an accelerator; 4 a frame; 5 an accelerator whose
/// template is empty.
fn screen_table() -> Vec<u8> {
    let cols = ["label", "template", "level", "group", "desc_strref"];
    let mut t = TwoDa::new(cols.map(str::to_owned).to_vec());
    for r in [
        ["stock", "****", "0", "0", "****"],
        ["eng1", "SYN_ENG1", "1", "0", "0"],
        ["eng2", "syn_eng2", "2", "0", "****"],
        ["acc1", "syn_acc1", "1", "1", "****"],
        ["frm1", "syn_frm1", "1", "2", "****"],
        ["acc2", "****", "2", "1", "****"],
    ] {
        t.push_row(
            r.iter()
                .map(|c| (*c != "****").then(|| (*c).to_owned()))
                .collect(),
        );
    }
    t.to_binary().expect("2da")
}

fn named_uti(resref: &str, name: &str) -> Vec<u8> {
    uti(
        resref,
        vec![
            ("BaseItem", Value::Int(0)),
            ("Tag", tag_of(resref)),
            (
                "LocalizedName",
                Value::LocString(LocString {
                    strref: None,
                    substrings: vec![LocSubstring {
                        id: 0,
                        text: name.to_owned(),
                    }],
                }),
            ),
        ],
    )
}

fn screen_module() -> TestModule {
    let mut m = base(false);
    m.file("swoopupgrade.2da", screen_table());
    m.file("syn_eng1.uti", named_uti("syn_eng1", "Engine One"));
    m.file("syn_eng2.uti", named_uti("syn_eng2", "Engine Two"));
    m.file("syn_acc1.uti", named_uti("syn_acc1", "Accelerator One"));
    m.file("syn_frm1.uti", named_uti("syn_frm1", "Frame One"));
    // The templates are read at module load because a creature carries one
    // of each (the tests move what the party "holds" to the player).
    m.set(
        "syn_c.utc",
        "ItemList",
        Value::List(
            ["syn_eng1", "syn_eng2", "syn_acc1", "syn_frm1"]
                .map(flagged_entry)
                .to_vec(),
        ),
    );
    m
}

fn talk() -> Arc<TalkTable> {
    let mut tlk = Tlk::new(0);
    tlk.push(TlkRecord::with_text("A faster engine.").unwrap());
    Arc::new(TalkTable::parse(tlk.to_bytes().unwrap()).unwrap())
}

/// A world that holds the given templates (in the player's pack) with the
/// screen asked for and opened.
fn screen_world(held: &[&str]) -> World {
    let m = screen_module();
    let mut w = load(&m);
    w.attach_talk_table(talk());
    let carrier = by_tag(&w, B.0);
    for id in w.inventory_of(carrier).to_vec() {
        let template = w.items().get(id).and_then(|i| i.template.clone());
        if template.is_some_and(|t| held.contains(&t.as_str())) {
            w.transfer_item(id, player()).unwrap();
        }
    }
    assert!(w.test_show_swoop_screen());
    w.step(&[]);
    assert!(w.swoop_screen_open());
    w
}

fn screen(w: &World) -> Option<SwoopUpgradeScreenView> {
    match &w.query(&[Query::SwoopUpgradeScreen])[0] {
        QueryResult::SwoopUpgradeScreen(v) => v.clone(),
        other => panic!("{other:?}"),
    }
}

fn send(w: &mut World, body: CoreCommand) -> (CommandOutcome, Vec<CoreEvent>) {
    let (events, _) = w.step(&[crate::combat_common::cmd(77, body)]);
    (outcome(&events, 77).expect("result"), events)
}

fn equip(slot: i32, row: i32) -> CoreCommand {
    CoreCommand::EquipSwoopPart { slot, row }
}

fn refusal(r: SwoopPartRefusal) -> CommandOutcome {
    CommandOutcome::Rejected(RejectReason::CannotEquipSwoopPart(r))
}

#[test]
fn the_routine_opens_the_screen_in_the_world_context_swu_2_adr0066() {
    let mut m = screen_module();
    m.k2_script(
        "pa_load",
        vec![d(
            "DelayCommand",
            vec![E::F(0.5), act(vec![d("ShowSwoopUpgradeScreen", vec![])])],
        )],
    );
    m.on_module_load("pa_load");
    let mut w = load(&m);
    assert_eq!(screen(&w), None, "closed: no view");
    let events = run(&mut w, 60);
    let opened = events
        .iter()
        .filter(|e| matches!(e, CoreEvent::SwoopUpgradeScreenOpened { .. }))
        .count();
    assert_eq!(opened, 1);
    assert!(w.swoop_screen_open());
    let snap = w.snapshot();
    assert_eq!(snap.control.context, PlayContext::SwoopUpgradeScreen);
    assert!(screen(&w).is_some());
    // A second call while it is open is refused and counted.
    assert!(!w.test_show_swoop_screen());
}

#[test]
fn the_screen_lists_every_part_with_a_level_and_says_which_are_held_swu_7_adr0066() {
    let mut w = screen_world(&["syn_eng1", "syn_acc1"]);
    let v = screen(&w).unwrap();
    let rows: Vec<i32> = v.parts.iter().map(|p| p.row).collect();
    assert_eq!(rows, vec![0, 1, 2, 3, 4, 5]);
    // The stock part can always be fitted; 2 and 4 are not in the pack, 5
    // names no template.
    let held: Vec<i32> = v.parts.iter().filter(|p| p.held).map(|p| p.row).collect();
    assert_eq!(held, vec![0, 1, 3]);
    let names: Vec<&str> = v.parts.iter().map(|p| p.name.as_str()).collect();
    // A part is named by its template, held or not; a row without one, by its
    // label.
    assert_eq!(
        names,
        vec![
            "stock",
            "Engine One",
            "Engine Two",
            "Accelerator One",
            "Frame One",
            "acc2"
        ]
    );
    assert_eq!(v.parts[1].description, "A faster engine.");
    assert_eq!(v.parts[2].description, "");
    assert_eq!((v.parts[1].group, v.parts[1].level), (0, 1));
    assert_eq!(
        v.slots
            .iter()
            .map(|s| (s.slot, s.equipped, s.level))
            .collect::<Vec<_>>(),
        vec![(0, 0, 0), (1, 0, 0), (2, 0, 0)]
    );
    assert_eq!(
        v.parts[0].equipped_in,
        Some(0),
        "stock sits in slot 0 first"
    );
    // A part equipped but not held says both.
    assert!(w.set_swoop_equipped(1, 5));
    let v = screen(&w).unwrap();
    let five = v.parts.iter().find(|p| p.row == 5).expect("listed");
    assert_eq!((five.equipped_in, five.held), (Some(1), false));
}

#[test]
fn a_part_equipped_but_not_held_is_named_from_its_template_swu_7_adr0066() {
    let mut w = screen_world(&[]);
    assert!(w.set_swoop_equipped(0, 2)); // eng2, never held
    let v = screen(&w).unwrap();
    let two = v
        .parts
        .iter()
        .find(|p| p.row == 2)
        .expect("equipped: listed");
    assert_eq!(two.name, "Engine Two");
}

#[test]
fn equipping_fits_the_slot_of_the_group_and_takes_the_item_swu_6_swu_8_adr0066() {
    let mut w = screen_world(&["syn_eng1", "syn_acc1", "syn_frm1"]);
    let pack = w.inventory_of(player()).len();
    let (out, _) = send(&mut w, equip(0, 1));
    assert_eq!(out, CommandOutcome::Accepted { action: None });
    assert_eq!(w.swoop_equipped(), [1, 0, 0]);
    assert_eq!(w.swoop_upgrade_level(0), 1);
    // Equipping takes the held item.
    assert_eq!(w.inventory_of(player()).len(), pack - 1);
    let v = screen(&w).unwrap();
    assert_eq!(v.slots[0].equipped, 1);
    assert_eq!(v.slots[0].level, 1);
    let eng = v.parts.iter().find(|p| p.row == 1).unwrap();
    assert_eq!(eng.equipped_in, Some(0));
    // The right slots for the others.
    assert!(matches!(
        send(&mut w, equip(1, 3)).0,
        CommandOutcome::Accepted { .. }
    ));
    assert!(matches!(
        send(&mut w, equip(2, 4)).0,
        CommandOutcome::Accepted { .. }
    ));
    assert_eq!(w.swoop_equipped(), [1, 3, 4]);
    // The wrong slot, a slot out of range, a part not held, rows not listed.
    assert_eq!(
        send(&mut w, equip(1, 1)).0,
        refusal(SwoopPartRefusal::WrongSlot)
    );
    assert_eq!(
        send(&mut w, equip(3, 1)).0,
        refusal(SwoopPartRefusal::NoSuchSlot)
    );
    assert_eq!(
        send(&mut w, equip(-1, 1)).0,
        refusal(SwoopPartRefusal::NoSuchSlot)
    );
    assert_eq!(
        send(&mut w, equip(0, 2)).0,
        refusal(SwoopPartRefusal::NotHeld)
    );
    assert_eq!(
        send(&mut w, equip(0, 99)).0,
        refusal(SwoopPartRefusal::NotListed)
    );
    assert_eq!(
        send(&mut w, equip(0, -1)).0,
        refusal(SwoopPartRefusal::NotListed)
    );
    assert_eq!(w.swoop_equipped(), [1, 3, 4], "refusals change nothing");
    // The stock part fits any slot.
    assert!(matches!(
        send(&mut w, equip(2, 0)).0,
        CommandOutcome::Accepted { .. }
    ));
    assert_eq!(w.swoop_equipped(), [1, 3, 0]);
    // The frame came back to the pack; the other two are still in.
    assert_eq!(w.inventory_of(player()).len(), pack - 3 + 1);
}

#[test]
fn closing_ends_the_context_and_the_commands_need_the_screen_adr0066() {
    let mut w = screen_world(&["syn_eng1"]);
    let (out, events) = send(&mut w, CoreCommand::CloseSwoopUpgradeScreen);
    assert_eq!(out, CommandOutcome::Accepted { action: None });
    assert!(
        events
            .iter()
            .any(|e| matches!(e, CoreEvent::SwoopUpgradeScreenClosed { .. }))
    );
    assert!(!w.swoop_screen_open());
    assert_eq!(w.snapshot().control.context, PlayContext::World);
    assert_eq!(screen(&w), None);
    let none = CommandOutcome::Rejected(RejectReason::NoSwoopUpgradeScreen);
    assert_eq!(send(&mut w, CoreCommand::CloseSwoopUpgradeScreen).0, none);
    assert_eq!(send(&mut w, equip(0, 1)).0, none);
    // It can be asked for again.
    assert!(w.test_show_swoop_screen());
    w.step(&[]);
    assert!(w.swoop_screen_open());
}

#[test]
fn the_request_and_the_open_screen_are_saved_swu_3_adr0066() {
    let m = screen_module();
    let mut w = load(&m);
    // Nothing asked for: nothing restored.
    let none = round_trip(&w, &m);
    assert!(!none.swoop_screen_open());
    assert!(w.test_show_swoop_screen());
    // Waiting: restored as waiting, then it opens.
    let mut back = round_trip(&w, &m);
    assert!(!back.swoop_screen_open());
    back.step(&[]);
    assert!(back.swoop_screen_open());
    // Open: restored open.
    let again = round_trip(&back, &m);
    assert!(again.swoop_screen_open());
    // Closed again: nothing restored.
    let mut closed = again;
    send(&mut closed, CoreCommand::CloseSwoopUpgradeScreen);
    assert!(!round_trip(&closed, &m).swoop_screen_open());
}

// ---- the party's pack ----------------------------------------------------------------

/// How many items of `template` the party's pack holds (stack sizes added).
fn held(w: &World, template: &str) -> u32 {
    w.inventory_of(player())
        .iter()
        .filter_map(|id| w.items().get(*id))
        .filter(|i| i.template.as_deref() == Some(template))
        .map(|i| i.stack_size)
        .sum()
}

#[test]
fn a_swapped_or_cleared_part_returns_to_the_pack() {
    let mut w = screen_world(&["syn_eng1", "syn_eng2"]);
    assert_eq!((held(&w, "syn_eng1"), held(&w, "syn_eng2")), (1, 1));
    assert!(matches!(
        send(&mut w, equip(0, 1)).0,
        CommandOutcome::Accepted { .. }
    ));
    assert_eq!((held(&w, "syn_eng1"), held(&w, "syn_eng2")), (0, 1));
    // Swapping: the new part goes in, the old comes back.
    assert!(matches!(
        send(&mut w, equip(0, 2)).0,
        CommandOutcome::Accepted { .. }
    ));
    assert_eq!(w.swoop_equipped(), [2, 0, 0]);
    assert_eq!((held(&w, "syn_eng1"), held(&w, "syn_eng2")), (1, 0));
    // The same part again changes nothing and takes nothing.
    assert!(matches!(
        send(&mut w, equip(0, 2)).0,
        CommandOutcome::Accepted { .. }
    ));
    assert_eq!((held(&w, "syn_eng1"), held(&w, "syn_eng2")), (1, 0));
    // Clearing with the stock part gives it back.
    assert!(matches!(
        send(&mut w, equip(0, 0)).0,
        CommandOutcome::Accepted { .. }
    ));
    assert_eq!(w.swoop_equipped(), [0, 0, 0]);
    assert_eq!((held(&w, "syn_eng1"), held(&w, "syn_eng2")), (1, 1));
    // Clearing a slot that holds the stock part changes nothing.
    assert!(matches!(
        send(&mut w, equip(1, 0)).0,
        CommandOutcome::Accepted { .. }
    ));
    assert_eq!((held(&w, "syn_eng1"), held(&w, "syn_eng2")), (1, 1));
}

#[test]
fn a_stack_of_parts_loses_one_unit() {
    // The part's base item stacks to 20 (a row added to the shared table).
    let mut base = crate::items_common::baseitems_table();
    let row = i32::try_from(base.row_count()).unwrap();
    let mut cells: Vec<Option<String>> = vec![None; 9];
    cells[0] = Some("syn_part".into());
    cells[2] = Some("20".into());
    base.push_row(cells);
    let mut m = screen_module();
    m.file("baseitems.2da", base.to_binary().unwrap());
    let stacked = uti(
        "syn_eng1",
        vec![("BaseItem", Value::Int(row)), ("Tag", tag_of("syn_eng1"))],
    );
    m.file("syn_eng1.uti", stacked);
    let mut w = load(&m);
    let carrier = by_tag(&w, B.0);
    for id in w.inventory_of(carrier).to_vec() {
        let template = w.items().get(id).and_then(|i| i.template.clone());
        if template.is_some_and(|t| t == "syn_eng1") {
            w.transfer_item(id, player()).unwrap();
        }
    }
    assert!(w.test_show_swoop_screen());
    w.step(&[]);
    let id = w
        .inventory_of(player())
        .iter()
        .copied()
        .find(|i| w.items().get(*i).and_then(|x| x.template.as_deref()) == Some("syn_eng1"))
        .unwrap();
    assert!(w.set_stack_size(id, 3));
    assert_eq!(held(&w, "syn_eng1"), 3);
    assert!(matches!(
        send(&mut w, equip(0, 1)).0,
        CommandOutcome::Accepted { .. }
    ));
    assert_eq!(held(&w, "syn_eng1"), 2);
    assert!(matches!(
        send(&mut w, equip(0, 0)).0,
        CommandOutcome::Accepted { .. }
    ));
    assert_eq!(held(&w, "syn_eng1"), 3);
}

#[test]
fn a_part_with_level_zero_is_not_offered() {
    // A held template whose row has level 0 is not a part (only the stock
    // part has none): the table of this fixture gets one.
    let mut t = TwoDa::new(
        ["label", "template", "level", "group", "desc_strref"]
            .map(str::to_owned)
            .to_vec(),
    );
    for r in [
        ["stock", "****", "0", "0", "****"],
        ["eng0", "syn_eng1", "0", "0", "****"],
    ] {
        t.push_row(
            r.iter()
                .map(|c| (*c != "****").then(|| (*c).to_owned()))
                .collect(),
        );
    }
    let mut m = screen_module();
    m.file("swoopupgrade.2da", t.to_binary().expect("2da"));
    let mut w = load(&m);
    let carrier = by_tag(&w, B.0);
    for id in w.inventory_of(carrier).to_vec() {
        w.transfer_item(id, player()).unwrap();
    }
    assert!(w.test_show_swoop_screen());
    w.step(&[]);
    let rows: Vec<i32> = screen(&w).unwrap().parts.iter().map(|p| p.row).collect();
    assert_eq!(rows, vec![0]);
    assert_eq!(
        send(&mut w, equip(0, 1)).0,
        refusal(SwoopPartRefusal::NotListed)
    );
}

#[test]
fn a_part_equipped_but_not_held_is_not_taken_twice() {
    // Row 2 sits in slot 0 without a held copy (a save, a script): swapping it
    // out returns one; equipping it again is refused while none is held.
    let mut w = screen_world(&["syn_eng1"]);
    assert!(w.set_swoop_equipped(0, 2));
    assert_eq!(held(&w, "syn_eng2"), 0);
    assert!(matches!(
        send(&mut w, equip(0, 1)).0,
        CommandOutcome::Accepted { .. }
    ));
    assert_eq!(held(&w, "syn_eng2"), 1, "the part that left is back");
    assert_eq!(held(&w, "syn_eng1"), 0);
}
