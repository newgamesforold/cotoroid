// SPDX-License-Identifier: GPL-3.0-or-later

//! KotOR II sets the main character aside at a `SwitchPlayerCharacter` to a
//! companion (ADR-0027 amendment 23): the main
//! character is kept as a snapshot and leaves the module, the companion is
//! the player creature and holds the pack, and `SwitchPlayerCharacter(-1)`
//! makes the main character again where the companion stands, with its worn
//! gear. KotOR I keeps amendment 15: the main character stays in the module.

use crate::interact_common;
use crate::items_common;
use crate::party_common;
use crate::scripts_common;
use crate::transition_common;

use cotoroid_core::World;
use cotoroid_core::items::slots;
use cotoroid_core::script::ScriptMode;
use cotoroid_core::world_save::{RestoreContext, SaveInfo, restore_world, save_world};
use cotoroid_formats::gff::{LocString, LocSubstring, Value};
use cotoroid_formats::twoda::TwoDa;
use cotoroid_protocol::{CoreEvent, EntityId};
use cotoroid_resources::GameId;
use cotoroid_save::native::NativeSave;

use items_common::{
    ARMOUR, MEDPAC, SWORD, baseitems, baseitems_table, inventory_entry, tag_of, uti,
};
use party_common::*;
use scripts_common::{E, TestModule, act, call, d, s};
use transition_common::{MOD_B, WP_B_IN, module_b, source};

const TMPL: &str = "sw_t";
const TMPL_TAG: &str = "SW_T";

/// Module A: a companion template made available in slot 2 at load, item
/// templates, and a probe that records the tag of `GetFirstPC` in
/// `SYN_Text` one second after load.
fn module_a() -> TestModule {
    module_with(&baseitems(), false)
}

/// The item templates and `table` as `baseitems.2da`, in `m`.
fn add_items(m: &mut TestModule, table: &[u8]) {
    m.file("baseitems.2da", table.to_vec());
    for (name, base) in [
        ("syn_sword", SWORD),
        ("syn_armour", ARMOUR),
        ("syn_medpac", MEDPAC),
    ] {
        m.file(
            &format!("{name}.uti"),
            uti(
                name,
                vec![("BaseItem", Value::Int(base)), ("Tag", tag_of(name))],
            ),
        );
    }
    // A container names the templates, so the module reads them.
    m.set("syn_p.utp", "HasInventory", Value::Byte(1));
    m.set(
        "syn_p.utp",
        "ItemList",
        Value::List(vec![
            inventory_entry("syn_sword"),
            inventory_entry("syn_armour"),
            inventory_entry("syn_medpac"),
        ]),
    );
}

/// [`module_a`] with `table` as `baseitems.2da`; `switch_at_load` has the
/// load script switch to slot 2 half a second in.
fn module_with(table: &[u8], switch_at_load: bool) -> TestModule {
    let mut a = module();
    let utc = a.current("syn_c.utc").expect("template");
    a.file(&format!("{TMPL}.utc"), utc);
    a.set(
        &format!("{TMPL}.utc"),
        "Tag",
        Value::ExoString(TMPL_TAG.to_owned()),
    );
    add_items(&mut a, table);
    let mut body = vec![
        d("AddAvailableNPCByTemplate", vec![E::I(2), s(TMPL)]),
        d(
            "DelayCommand",
            vec![
                E::F(1.0),
                act(vec![d(
                    "SetGlobalString",
                    vec![
                        s("SYN_Text"),
                        call("GetTag", vec![call("GetFirstPC", vec![])]),
                    ],
                )]),
            ],
        ),
    ];
    if switch_at_load {
        body.push(d(
            "DelayCommand",
            vec![
                E::F(0.5),
                act(vec![d("SwitchPlayerCharacter", vec![E::I(2)])]),
            ],
        ));
    }
    a.script("sw_load", body).on_module_load("sw_load");
    a
}

struct Gear {
    armour: cotoroid_core::items::ItemId,
    sword: cotoroid_core::items::ItemId,
    medpac: cotoroid_core::items::ItemId,
}

/// A loaded world of `game` whose main character wears armour and a sword
/// and holds a medpac in the party pack.
fn world_of(a: &TestModule, game: GameId) -> (World, Gear) {
    let mut b = module_b();
    add_items(&mut b, &baseitems());
    let mut w = a.load(ScriptMode::Strict).world;
    w.attach_module_source(source(a, &b, ScriptMode::Strict));
    w.set_game_for_test(game);
    run(&mut w, 2);
    let pc = w.player().expect("a player");
    let armour = w.create_item_on("syn_armour", pc, 1).expect("armour");
    w.equip_item(pc, armour, slots::BODY).expect("worn");
    let sword = w.create_item_on("syn_sword", pc, 1).expect("sword");
    w.equip_item(pc, sword, slots::RIGHT_WEAPON)
        .expect("in hand");
    let medpac = w.create_item_on("syn_medpac", pc, 1).expect("medpac");
    (
        w,
        Gear {
            armour,
            sword,
            medpac,
        },
    )
}

fn save_bytes(w: &World) -> Vec<u8> {
    let info = SaveInfo {
        profile: "synthetic".into(),
        origin: cotoroid_core::world_save::RunOrigin::tool("start content"),
        driver: None,
        mod_set: None,
    };
    save_world(w, &info)
        .expect("saves")
        .to_bytes()
        .expect("writes")
}

fn saved_holds(w: &World, name: &str) -> bool {
    let payload = NativeSave::parse(&save_bytes(w)).expect("parses").payload;
    payload.windows(name.len()).any(|x| x == name.as_bytes())
}

/// Saves `w` and restores it from `m`'s content; the game is read again
/// from the profile on a real load, so a synthetic one is set again.
fn save_and_restore(w: &World, m: &TestModule, game: GameId) -> World {
    let save = NativeSave::parse(&save_bytes(w)).expect("parses");
    let mut manager = m.manager();
    let mut restored = restore_world(
        &save,
        RestoreContext {
            manager: &mut manager,
            profile: "synthetic",
            talk: None,
            module_source: None,
        },
    )
    .expect("restores")
    .world;
    restored.set_game_for_test(game);
    restored
}

/// `table` with a new column, empty but for one row.
fn with_column(table: &TwoDa, column: &str, row: usize, value: &str) -> TwoDa {
    let mut out = table.clone();
    out.columns.push(column.to_owned());
    for (r, cells) in out.rows.iter_mut().enumerate() {
        cells.cells.push((r == row).then(|| value.to_owned()));
    }
    out
}

fn first_pc_tag(w: &World) -> Vec<u8> {
    w.scripts()
        .and_then(|s| s.globals.strings.get("syn_text"))
        .map(|t| t.as_bytes().to_vec())
        .unwrap_or_default()
}

fn exists(w: &World, e: EntityId) -> bool {
    w.placement(e).is_some()
}

#[test]
fn a_kotor_two_switch_sets_the_main_character_aside() {
    let (mut w, gear) = world_of(&module_a(), GameId::K2);
    let pc = w.player().expect("a player");
    assert!(w.party_switch_character(2));
    run(&mut w, 1);
    let t = by_tag(&w, TMPL_TAG);
    // The main character's creature is gone, the companion plays.
    assert!(!exists(&w, pc), "the main character left the module");
    assert_eq!(w.player(), Some(t));
    assert_eq!(w.control().party(), [t]);
    assert_eq!(w.control().leader(), Some(t));
    assert_eq!(w.module_view().map(|v| v.player), Some(t));
    assert!(saved_holds(&w, "left_player"), "the snapshot is kept");
    // The companion is not the character the player made.
    assert!(!w.is_player_made(t));
    assert_eq!(w.party().stats().switched_aside, 1);
    // The pack stays the pack; its possessor is the companion.
    assert!(w.inventory_of(t).contains(&gear.medpac));
    assert_eq!(w.pack_of(t), w.inventory_of(t));
    // The worn items went with the snapshot.
    assert!(w.item(gear.armour).is_none());
    assert!(w.item(gear.sword).is_none());
    // GetFirstPC names the companion.
    run(&mut w, 70);
    assert_eq!(first_pc_tag(&w), TMPL_TAG.as_bytes());
}

#[test]
fn minus_one_makes_the_main_character_where_the_companion_stands_with_its_gear() {
    let (mut w, gear) = world_of(&module_a(), GameId::K2);
    assert!(w.party_switch_character(2));
    run(&mut w, 1);
    let t = by_tag(&w, TMPL_TAG);
    let spot = at(&w, t);
    assert!(w.party_switch_character(-1));
    run(&mut w, 2);
    let pc = w.player().expect("the main character");
    assert_ne!(pc, t);
    assert!(w.is_player_made(pc));
    assert_eq!(w.module_view().map(|v| v.player), Some(pc));
    assert_eq!(w.control().party(), [pc]);
    assert_eq!(w.control().leader(), Some(pc));
    assert!(ground(at(&w, pc), spot) < 100, "where the companion stood");
    // The worn gear is back in its slots, with its handles.
    assert_eq!(w.item_in_slot(pc, slots::BODY), Some(gear.armour));
    assert_eq!(w.item_in_slot(pc, slots::RIGHT_WEAPON), Some(gear.sword));
    assert_eq!(w.party().stats().gear_unfitted, 0);
    // The pack is the main character's again.
    assert!(w.inventory_of(pc).contains(&gear.medpac));
    // The companion waits at the table (amendment 40).
    assert!(!exists(&w, t));
    assert_eq!(w.party().slot(2).and_then(|s| s.entity), None);
    assert!(!saved_holds(&w, "left_player"));
    assert!(!saved_holds(&w, "switched"));
}

#[test]
fn a_member_switched_to_is_a_member_again_after_minus_one() {
    let (mut w, _) = world_of(&module_a(), GameId::K2);
    let pc = w.player().expect("a player");
    let b = by_tag(&w, B.0);
    w.party_add_member(1, b).expect("b joins");
    let (spot, facing) = w.placement(pc).expect("placed");
    let t = w.spawn_from_kit(TMPL, spot, facing).expect("spawned");
    w.party_add_member(2, t).expect("t joins");
    assert!(w.party_switch_character(2));
    run(&mut w, 1);
    assert!(!exists(&w, pc));
    assert_eq!(w.player(), Some(t));
    assert_eq!(w.control().party(), [t], "the party is set aside");
    assert!(w.party_switch_character(-1));
    run(&mut w, 2);
    let pc = w.player().expect("the main character");
    let again = by_tag(&w, TMPL_TAG);
    let party = w.control().party();
    assert_eq!(party.first(), Some(&pc));
    assert!(party.contains(&b), "the set-aside member is back");
    assert!(party.contains(&again), "the companion is a member again");
    assert_eq!(w.control().leader(), Some(pc));
}

/// `GetNPCSelectability` tells a member, an available NPC and one who never
/// joined apart in KotOR II, whatever `SetNPCSelectability` says; KotOR I
/// answers that flag.
#[test]
fn selectability_tells_who_is_in_the_party_and_who_never_joined() {
    for (game, want) in [(GameId::K2, [1, 0, 0, -1]), (GameId::K1, [1, 1, 0, 0])] {
        let mut m = module_a();
        let mut body = vec![
            d("AddAvailableNPCByTemplate", vec![E::I(2), s(TMPL)]),
            d("AddAvailableNPCByTemplate", vec![E::I(3), s(TMPL)]),
            d("SetNPCSelectability", vec![E::I(3), E::I(0)]),
        ];
        let ask = |npc: u32| {
            let n = i32::try_from(npc).expect("small");
            record(npc, call("GetNPCSelectability", vec![E::I(n)]))
        };
        body.push(d(
            "DelayCommand",
            vec![E::F(1.0), act((1..=4).map(ask).collect())],
        ));
        m.script("sw_load", body);
        let (mut w, _) = world_of(&m, game);
        let b = by_tag(&w, B.0);
        w.party_add_member(1, b).expect("b joins");
        run(&mut w, 120);
        let got = [1, 2, 3, 4].map(|i| pa(&w, i).expect("recorded"));
        assert_eq!(got, want, "{game:?}");
    }
}

/// A companion who was no member and whoever followed them wait at the table
/// after the switch back; nobody of theirs is left standing in the area.
#[test]
fn the_companion_and_their_followers_go_to_the_table_after_minus_one() {
    let (mut w, _) = world_of(&module_a(), GameId::K2);
    let pc = w.player().expect("a player");
    let (spot, facing) = w.placement(pc).expect("placed");
    let t = w.spawn_from_kit(TMPL, spot, facing).expect("spawned");
    w.party_add_member(2, t).expect("t joins");
    w.party_remove_member(2).expect("t stands by");
    assert!(w.party_switch_character(2));
    run(&mut w, 1);
    assert_eq!(w.player(), Some(t));
    let b = by_tag(&w, B.0);
    w.party_add_member(1, b).expect("b follows the companion");
    assert!(w.party_switch_character(-1));
    run(&mut w, 2);
    let pc = w.player().expect("the main character");
    assert_eq!(w.control().party(), [pc], "alone");
    assert!(!exists(&w, b) && !exists(&w, t));
    for npc in [1, 2] {
        let slot = w.party().slot(npc).expect("still available");
        assert_eq!(slot.entity, None, "{npc} waits at the table");
    }
}

#[test]
fn a_save_during_the_switch_keeps_the_snapshot_for_minus_one() {
    let a = module_a();
    let (mut w, gear) = world_of(&a, GameId::K2);
    assert!(w.party_switch_character(2));
    run(&mut w, 1);
    let mut r = save_and_restore(&w, &a, GameId::K2);
    let t = by_tag(&r, TMPL_TAG);
    assert_eq!(
        r.player(),
        Some(t),
        "the companion is restored as the player"
    );
    assert_eq!(r.control().leader(), Some(t));
    assert!(r.inventory_of(t).contains(&gear.medpac));
    assert!(saved_holds(&r, "left_player"));
    let spot = at(&r, t);
    assert!(r.party_switch_character(-1));
    run(&mut r, 2);
    let pc = r.player().expect("the main character");
    assert_ne!(pc, t);
    assert!(ground(at(&r, pc), spot) < 100);
    assert_eq!(r.item_in_slot(pc, slots::BODY), Some(gear.armour));
    assert_eq!(r.item_in_slot(pc, slots::RIGHT_WEAPON), Some(gear.sword));
    assert!(r.inventory_of(pc).contains(&gear.medpac));
}

#[test]
fn worn_gear_that_no_longer_fits_its_slot_goes_to_the_pack() {
    // The sword's base item is barred to every body (`droidorhuman` 9), so
    // a party member cannot equip it. The main character puts it on while
    // out of the roster (a KotOR I switch to an NPC), then is set aside in
    // KotOR II wearing it.
    let table = with_column(
        &baseitems_table(),
        "droidorhuman",
        usize::try_from(SWORD).expect("row"),
        "9",
    );
    let a = module_with(&table.to_binary().expect("2da"), false);
    let mut b = module_b();
    add_items(&mut b, &baseitems());
    let mut w = a.load(ScriptMode::Strict).world;
    w.attach_module_source(source(&a, &b, ScriptMode::Strict));
    run(&mut w, 2);
    let pc = w.player().expect("a player");
    let armour = w.create_item_on("syn_armour", pc, 1).expect("armour");
    w.equip_item(pc, armour, slots::BODY).expect("worn");
    let sword = w.create_item_on("syn_sword", pc, 1).expect("sword");
    assert!(
        w.equip_item(pc, sword, slots::RIGHT_WEAPON).is_err(),
        "barred"
    );
    assert!(w.party_switch_character(2));
    run(&mut w, 1);
    w.equip_item(pc, sword, slots::RIGHT_WEAPON)
        .expect("out of the roster");
    assert!(w.party_switch_character(-1));
    run(&mut w, 1);
    assert_eq!(w.item_in_slot(pc, slots::RIGHT_WEAPON), Some(sword));
    w.set_game_for_test(GameId::K2);
    assert!(w.party_switch_character(2));
    run(&mut w, 1);
    assert!(!exists(&w, pc));
    assert!(w.party_switch_character(-1));
    run(&mut w, 2);
    let pc = w.player().expect("the main character");
    assert_eq!(w.item_in_slot(pc, slots::BODY), Some(armour), "fits");
    assert_eq!(w.item_in_slot(pc, slots::RIGHT_WEAPON), None);
    assert!(w.inventory_of(pc).contains(&sword), "in the pack");
    assert_eq!(w.party().stats().gear_unfitted, 1);
}

#[test]
fn a_switch_by_script_tells_the_frontend_the_main_character_left() {
    let a = module_with(&baseitems(), true);
    let mut w = a.load(ScriptMode::Strict).world;
    w.set_game_for_test(GameId::K2);
    let pc = w.module_view().map(|v| v.player).expect("a player");
    let events = run(&mut w, 70);
    let t = by_tag(&w, TMPL_TAG);
    assert_eq!(w.player(), Some(t));
    assert!(!exists(&w, pc));
    assert!(
        events
            .iter()
            .any(|e| matches!(e, CoreEvent::EntityDestroyed { entity, .. } if *entity == pc)),
        "the frontend is told"
    );
    assert_eq!(first_pc_tag(&w), TMPL_TAG.as_bytes());
}

#[test]
fn the_snapshot_crosses_a_module_change_and_minus_one_places_it_there() {
    let (mut w, gear) = world_of(&module_a(), GameId::K2);
    assert!(w.party_switch_character(2));
    run(&mut w, 1);
    w.force_transition(MOD_B, WP_B_IN);
    run(&mut w, 3);
    assert_eq!(w.module_name(), Some(MOD_B));
    w.set_game_for_test(GameId::K2);
    let here = by_tag(&w, TMPL_TAG);
    assert_eq!(w.player(), Some(here));
    assert!(w.inventory_of(here).contains(&gear.medpac));
    let spot = at(&w, here);
    assert!(w.party_switch_character(-1));
    run(&mut w, 2);
    let pc = w.player().expect("the main character");
    assert_ne!(pc, here);
    assert!(ground(at(&w, pc), spot) < 100);
    assert_eq!(w.item_in_slot(pc, slots::BODY), Some(gear.armour));
    assert!(w.inventory_of(pc).contains(&gear.medpac));
}

/// The last line of a conversation switches and leaves the module in one
/// script: the one switched to arrives, so the area's own triggers find it.
#[test]
fn a_switch_waiting_for_a_scene_comes_before_the_module_change_that_ends_it() {
    let mut a = interact_common::module();
    let utc = a.current("syn_c.utc").expect("template");
    a.file(&format!("{TMPL}.utc"), utc);
    a.set(
        &format!("{TMPL}.utc"),
        "Tag",
        Value::ExoString(TMPL_TAG.to_owned()),
    );
    a.script(
        "sw_load",
        vec![d("AddAvailableNPCByTemplate", vec![E::I(2), s(TMPL)])],
    )
    .on_module_load("sw_load");
    let mut w = a.load(ScriptMode::Strict).world;
    w.attach_module_source(source(&a, &module_b(), ScriptMode::Strict));
    w.set_game_for_test(GameId::K2);
    run(&mut w, 2);
    let talk = cotoroid_protocol::CoreCommand::Interact {
        actor: w.player().expect("a player"),
        target: interact_common::creature(),
        queue: cotoroid_protocol::QueueMode::Replace,
    };
    let _ = w.step(&[cotoroid_core::Command::new(
        cotoroid_core::CommandId(1),
        talk,
    )]);
    for _ in 0..900 {
        if w.dialogue().is_some_and(|d| d.active.is_some()) {
            break;
        }
        run(&mut w, 1);
    }
    assert!(w.dialogue().is_some_and(|d| d.active.is_some()), "a talk");
    let pc = w.player();
    assert!(w.party_switch_character(2));
    assert_eq!(w.player(), pc, "the switch waits for the scene");
    w.force_transition(MOD_B, WP_B_IN);
    run(&mut w, 1);
    assert_eq!(w.module_name(), Some(MOD_B));
    assert_eq!(w.player(), Some(by_tag(&w, TMPL_TAG)), "they arrive");
    assert!(w.snapshot().dialogue.is_none());
}

#[test]
fn kotor_one_keeps_the_main_character_in_the_module() {
    let (mut w, gear) = world_of(&module_a(), GameId::K1);
    let pc = w.player().expect("a player");
    assert!(w.party_switch_character(2));
    run(&mut w, 1);
    let t = by_tag(&w, TMPL_TAG);
    assert_eq!(w.player(), Some(t));
    assert!(exists(&w, pc), "the main character stays");
    assert_eq!(w.module_view().map(|v| v.player), Some(pc));
    assert_eq!(w.item_in_slot(pc, slots::BODY), Some(gear.armour));
    assert!(w.inventory_of(pc).contains(&gear.medpac));
    assert!(!saved_holds(&w, "left_player"));
    assert_eq!(w.party().stats().switched_aside, 0);
}

/// A script that hands the party back from a conversation asks for the main
/// character first and adds the companions after it. The switch waits for the
/// talk to end; those it added are in the main character's party then, and who
/// followed the companion before still goes to the table.
#[test]
fn companions_added_after_the_switch_was_asked_for_stay_in_the_party() {
    let mut a = interact_common::module();
    let utc = a.current("syn_c.utc").expect("template");
    a.file(&format!("{TMPL}.utc"), utc);
    a.set(
        &format!("{TMPL}.utc"),
        "Tag",
        Value::ExoString(TMPL_TAG.to_owned()),
    );
    a.set(&format!("{TMPL}.utc"), "FactionID", Value::Word(5));
    a.script(
        "sw_load",
        [1, 2, 3]
            .map(|n| d("AddAvailableNPCByTemplate", vec![E::I(n), s(TMPL)]))
            .to_vec(),
    )
    .on_module_load("sw_load");
    let mut w = a.load(ScriptMode::Strict).world;
    w.attach_module_source(source(&a, &module_b(), ScriptMode::Strict));
    w.set_game_for_test(GameId::K2);
    run(&mut w, 2);
    assert!(w.party_switch_character(2));
    run(&mut w, 1);
    let lead = w.player().expect("the companion plays");
    let (spot, facing) = w.placement(lead).expect("placed");
    let follower = w.spawn_from_kit(TMPL, spot, facing).expect("spawned");
    w.party_add_member(3, follower).expect("follows");
    let talk = cotoroid_protocol::CoreCommand::Interact {
        actor: lead,
        target: interact_common::creature(),
        queue: cotoroid_protocol::QueueMode::Replace,
    };
    let _ = w.step(&[cotoroid_core::Command::new(
        cotoroid_core::CommandId(1),
        talk,
    )]);
    for _ in 0..900 {
        if w.dialogue().is_some_and(|d| d.active.is_some()) {
            break;
        }
        run(&mut w, 1);
    }
    assert!(w.dialogue().is_some_and(|d| d.active.is_some()), "a talk");
    assert!(w.party_switch_character(-1));
    let back = w.spawn_from_kit(TMPL, spot, facing).expect("spawned");
    w.party_add_member(1, back).expect("joins");
    assert_eq!(w.player(), Some(lead), "the switch waits for the talk");
    let abort = cotoroid_protocol::CoreCommand::AbortConversation { actor: lead };
    let _ = w.step(&[cotoroid_core::Command::new(
        cotoroid_core::CommandId(2),
        abort,
    )]);
    run(&mut w, 3);
    let pc = w.player().expect("the main character");
    assert_ne!(pc, lead, "the talk ended");
    assert_eq!(w.control().party(), [back, pc]);
    let faction = |e: EntityId| w.sheet(e).map(|s| s.faction);
    assert_ne!(faction(pc), Some(5));
    assert_eq!(faction(back), faction(pc), "not the played one's (am. 44)");
    assert!(!exists(&w, follower), "the follower waits at the table");
    assert!(!saved_holds(&w, "joined_for_switch"));
}

#[test]
fn a_companion_switched_to_is_still_known_by_name_and_table_slot() {
    let mut a = module_a();
    a.set(
        &format!("{TMPL}.utc"),
        "FirstName",
        Value::LocString(LocString {
            strref: None,
            substrings: vec![LocSubstring {
                id: 0,
                text: "Synthetic".to_owned(),
            }],
        }),
    );
    let (mut w, _) = world_of(&a, GameId::K2);
    assert!(w.party_switch_character(2));
    run(&mut w, 2);
    let player = w.player().expect("a player");
    assert_eq!(w.party().npc_of(player), None);
    assert_eq!(w.party().table_npc(player), Some(2));
    assert_eq!(w.companion_first_name(2).as_deref(), Some("Synthetic"));
    assert!(w.companion_body(2).is_some());
}
