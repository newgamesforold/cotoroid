// SPDX-License-Identifier: GPL-3.0-or-later

//! A member the party screen leaves out keeps what they are (ADR-0027
//! amendment 10), their pack is the party's, a member's own
//! conversation travels with them, and a walk the player ordered ends
//! at a conversation. Synthetic content only.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::dialogue_common;
use crate::items_common;
use crate::party_common;
use crate::scripts_common;
use crate::transition_common;

use cotoroid_core::items::slots;
use cotoroid_core::script::ScriptMode;
use cotoroid_core::{PartyState, World};
use cotoroid_formats::gff::{LocString, LocSubstring, Value};
use cotoroid_protocol::{CommandOutcome, CoreCommand, CoreEvent, DialogueKind, Position};

use items_common::{SWORD, items_module};
use party_common::{by_tag, cmd, outcome, player, run};
use scripts_common::{E, St, TestModule, act, d, s};

const TMPL: &str = "pa_t";
const TAG: &str = "PA_T";

fn screen(force: i32) -> E {
    act(vec![d(
        "ShowPartySelectionGUI",
        vec![s("pa_exit"), E::I(force), E::I(-1)],
    )])
}

/// A companion template, a first screen at load that must make it, and two
/// more screens later.
fn bench_module() -> TestModule {
    let mut m = items_module();
    let utc = m.current("syn_c.utc").expect("template");
    m.file(&format!("{TMPL}.utc"), utc);
    m.set(
        &format!("{TMPL}.utc"),
        "Tag",
        Value::ExoString(TAG.to_owned()),
    );
    m.script("pa_exit", vec![]);
    let body: Vec<St> = vec![
        d("AddAvailableNPCByTemplate", vec![E::I(0), s(TMPL)]),
        d(
            "ShowPartySelectionGUI",
            vec![s("pa_exit"), E::I(0), E::I(-1)],
        ),
        d("DelayCommand", vec![E::F(2.0), screen(-1)]),
        d("DelayCommand", vec![E::F(4.0), screen(-1)]),
    ];
    m.script("pa_load", body).on_module_load("pa_load");
    m
}

fn choose(w: &mut World, id: u64, members: &[i32]) {
    let events = w
        .step(&[cmd(
            id,
            CoreCommand::ChooseParty {
                members: members.to_vec(),
            },
        )])
        .0;
    assert!(
        matches!(outcome(&events, id), Some(CommandOutcome::Accepted { .. })),
        "{events:?}"
    );
}

fn until_screen(w: &mut World) {
    for _ in 0..400 {
        if w.party_screen_open() {
            return;
        }
        w.step(&[]);
    }
    panic!("no screen");
}

#[test]
fn a_companions_alignment_is_known_in_the_party_and_on_the_bench() {
    let (mut w, t) = joined();
    let standing = w.sheet(t).map(|s| s.good_evil);
    assert!(standing.is_some());
    assert_eq!(w.companion_alignment(0), standing);
    assert_eq!(w.companion_alignment(1), None, "no such companion");
    until_screen(&mut w);
    choose(&mut w, 2, &[]);
    assert!(!w.contains(t));
    assert_eq!(w.companion_alignment(0), standing, "kept on the bench");
}

/// A companion whose template is in another module's archive (the spawn kit
/// came along) was "Companion 1" on the party screen: the world itself names
/// them, in the party and on the bench, and from the kit before that.
#[test]
fn a_companion_is_named_without_the_template_file() {
    let mut m = bench_module();
    let utc = format!("{TMPL}.utc");
    for (field, text) in [("FirstName", "Ubi"), ("LastName", "Tester")] {
        m.set(
            &utc,
            field,
            Value::LocString(LocString {
                strref: None,
                substrings: vec![LocSubstring {
                    id: 0,
                    text: text.to_owned(),
                }],
            }),
        );
    }
    let mut w = m.load(ScriptMode::Strict).world;
    until_screen(&mut w);
    let known = |w: &World| (w.companion_first_name(0), w.companion_body(0));
    let expected = (Some("Ubi".to_owned()), Some((0, Some((2, 1)))));
    let slot_entity = |w: &World| w.party().slot(0).and_then(|s| s.entity);
    assert_eq!(slot_entity(&w), None, "not made yet");
    assert_eq!(known(&w), expected, "from the spawn kit");
    choose(&mut w, 1, &[0]);
    assert!(slot_entity(&w).is_some());
    assert_eq!(known(&w), expected, "in the party");
    until_screen(&mut w);
    choose(&mut w, 2, &[]);
    assert_eq!(slot_entity(&w), None, "left out");
    assert_eq!(known(&w), expected, "on the bench");
    assert_eq!(w.companion_first_name(1), None, "no such companion");
    assert_eq!(w.companion_body(1), None, "no such companion");
}

/// The world with the companion joined, wounded, holding a sword in hand and
/// a medpac in the pack.
fn joined() -> (World, cotoroid_protocol::EntityId) {
    let m = bench_module();
    let mut w = m.load(ScriptMode::Strict).world;
    until_screen(&mut w);
    choose(&mut w, 1, &[0]);
    let t = by_tag(&w, TAG);
    assert!(w.control().in_party(t));
    w.set_test_hit_points(t, 7);
    let sword = w.create_item_on("syn_sword", t, 1).expect("sword");
    w.equip_item(t, sword, slots::RIGHT_WEAPON).expect("wields");
    w.create_item_on("syn_medpac", t, 1).expect("medpac");
    (w, t)
}

#[test]
fn a_member_left_out_comes_back_with_their_gear_and_wounds() {
    let (mut w, t) = joined();
    let sword = w.item_in_slot(t, slots::RIGHT_WEAPON).expect("in hand");
    until_screen(&mut w);
    choose(&mut w, 2, &[]);
    assert!(!w.contains(t), "the creature leaves the area");
    assert_eq!(w.party().stats().benched, 1);
    run(&mut w, 2);
    until_screen(&mut w);
    choose(&mut w, 3, &[0]);
    let back = by_tag(&w, TAG);
    assert!(w.control().in_party(back));
    assert_eq!(w.sheet(back).map(|s| s.hit_points), Some(7), "the wound");
    let worn = w.item_in_slot(back, slots::RIGHT_WEAPON);
    assert_eq!(worn, Some(sword), "the very item, in the same hand");
    assert_eq!(w.item(sword).map(|i| i.base_item), Some(SWORD));
    assert_eq!(w.party().stats().benched_returned, 1);
    assert_eq!(w.party().stats().spawned, 1, "made from the kit only once");
    let copies = w
        .scripts()
        .and_then(|s| s.tags.get(&TAG.to_ascii_lowercase()))
        .map_or(0, Vec::len);
    assert_eq!(copies, 1);
}

#[test]
fn a_members_pack_stays_with_the_party_when_they_leave() {
    let (mut w, t) = joined();
    let medpac = w.pack_of(t)[w.pack_of(t).len() - 1];
    // What a member is given is in the party pack already (ADR-0058).
    assert!(w.inventory_of(t).is_empty());
    let held_before = w.inventory_of(player()).to_vec();
    until_screen(&mut w);
    choose(&mut w, 2, &[]);
    assert_eq!(w.inventory_of(player()), &held_before[..]);
    let from_member = w.item(medpac).expect("kept");
    assert_eq!(from_member.base_item, items_common::MEDPAC);
    assert!(w.inventory_of(player()).contains(&medpac));
}

#[test]
fn the_bench_is_saved_state_and_a_save_without_one_reads_empty() {
    let (mut w, _) = joined();
    let empty = serde_json::to_string(w.party()).expect("serialises");
    assert!(!empty.contains("benched"), "left out while empty");
    until_screen(&mut w);
    choose(&mut w, 2, &[]);
    let json = serde_json::to_string(w.party()).expect("serialises");
    assert!(json.contains("benched"));
    let back: PartyState = serde_json::from_str(&json).expect("reads");
    assert_eq!(serde_json::to_string(&back).expect("again"), json);
}

#[test]
fn the_bench_travels_with_the_party_and_removing_the_slot_empties_it() {
    use transition_common::{MOD_B, WP_B_IN, module_b, source};
    let a = bench_module();
    let b = module_b();
    let mut w = a.load(ScriptMode::Strict).world;
    w.attach_module_source(source(&a, &b, ScriptMode::Strict));
    until_screen(&mut w);
    choose(&mut w, 1, &[0]);
    let t = by_tag(&w, TAG);
    w.set_test_hit_points(t, 7);
    until_screen(&mut w);
    choose(&mut w, 2, &[]);
    w.force_transition(MOD_B, WP_B_IN);
    run(&mut w, 1);
    assert!(
        serde_json::to_string(w.party())
            .unwrap()
            .contains("benched")
    );
    assert!(w.party_remove_available(0));
    assert!(
        !serde_json::to_string(w.party())
            .unwrap()
            .contains("benched")
    );
}

/// What a benched member wears is made from templates the module entered
/// may not have read: the bench carries them across a module change, so the
/// item keeps its own name there (without it, Mission's armour showed
/// by its base item's name after she waited on the bench).
#[test]
fn the_bench_carries_the_templates_of_its_members_items() {
    use transition_common::{MOD_B, WP_B_IN, module_b, source};
    let a = bench_module();
    let b = module_b();
    let mut w = a.load(ScriptMode::Strict).world;
    w.attach_module_source(source(&a, &b, ScriptMode::Strict));
    until_screen(&mut w);
    choose(&mut w, 1, &[0]);
    let t = by_tag(&w, TAG);
    assert!(w.item_in_slot(t, slots::BODY).is_some(), "wears its armour");
    until_screen(&mut w);
    choose(&mut w, 2, &[]);
    w.force_transition(MOD_B, WP_B_IN);
    run(&mut w, 1);
    assert_eq!(w.module_name(), Some(MOD_B));
    // Module B reads no item template of its own: the armour's came with the bench.
    assert!(w.create_item_on("syn_armour", player(), 1).is_ok());
}

#[test]
fn a_scene_that_removes_and_destroys_a_member_loses_nothing() {
    let (mut w, t) = joined();
    let sword = w.item_in_slot(t, slots::RIGHT_WEAPON).expect("in hand");
    let medpac = w.pack_of(t)[w.pack_of(t).len() - 1];
    w.party_remove_member(0).expect("a member");
    w.destroy_entity(t);
    assert!(!w.contains(t));
    assert_eq!(w.party().stats().benched, 1);
    assert!(w.inventory_of(player()).contains(&medpac), "the pack stays");
    until_screen(&mut w);
    choose(&mut w, 2, &[0]);
    let back = by_tag(&w, TAG);
    assert_eq!(w.sheet(back).map(|s| s.hit_points), Some(7), "the wound");
    assert_eq!(w.item_in_slot(back, slots::RIGHT_WEAPON), Some(sword));
    assert_eq!(w.party().stats().benched_returned, 1);
    assert_eq!(w.party().stats().spawned, 1, "made from the kit only once");
}

#[test]
fn a_member_removed_and_left_in_the_module_is_on_the_bench_after_it() {
    use transition_common::{MOD_B, WP_B_IN, module_b, source};
    let a = bench_module();
    let b = module_b();
    let mut w = a.load(ScriptMode::Strict).world;
    w.attach_module_source(source(&a, &b, ScriptMode::Strict));
    until_screen(&mut w);
    choose(&mut w, 1, &[0]);
    let t = by_tag(&w, TAG);
    w.set_test_hit_points(t, 7);
    w.party_remove_member(0).expect("a member");
    assert!(w.contains(t), "still in the area");
    assert_eq!(w.party().stats().benched, 0);
    w.force_transition(MOD_B, WP_B_IN);
    run(&mut w, 1);
    assert_eq!(w.party().stats().benched, 1);
}

/// (ADR-0027 amendment 46) A scene that removes and destroys a companion who
/// lies fallen keeps them: they come back on their feet, though the module
/// has nothing to make them from.
#[test]
fn a_fallen_companion_a_scene_takes_away_is_kept() {
    let mut m = bench_module();
    m.set(&format!("{TMPL}.utc"), "MaxHitPoints", Value::Short(20));
    let mut w = m.load(ScriptMode::Strict).world;
    until_screen(&mut w);
    choose(&mut w, 1, &[0]);
    let t = by_tag(&w, TAG);
    w.set_test_hit_points(t, 0);
    assert!(w.is_dead(t), "the companion has fallen");
    w.party_remove_member(0).expect("a member");
    w.destroy_entity(t);
    assert_eq!(w.party().stats().benched, 1);
    until_screen(&mut w);
    choose(&mut w, 2, &[0]);
    run(&mut w, 1);
    let back = w.party().slot(0).and_then(|s| s.entity).expect("is back");
    assert!(w.control().in_party(back));
    assert!(!w.is_dead(back), "on their feet");
    assert_eq!(w.party().stats().benched_returned, 1);
}

#[test]
fn the_screen_benches_once() {
    let (mut w, _) = joined();
    until_screen(&mut w);
    choose(&mut w, 2, &[]);
    assert_eq!(w.party().stats().benched, 1, "not again at the destruction");
}

// ---- a member's own conversation ------------------------------------------------------

const OWN: &str = "pa_own";

/// Module A with a creature whose conversation only this module has.
fn party_conversation_module() -> TestModule {
    let mut a = transition_common::module_a();
    party_common::add_creature(&mut a, "PA_B", [1.0, 1.0, 0.0]);
    party_common::catalogue(&mut a);
    a.file(
        &format!("{OWN}.dlg"),
        dialogue_common::bytes(&dialogue_common::two_step()),
    );
    a.set(
        "syn_c.utc",
        "Conversation",
        Value::ResRef(cotoroid_formats::gff::ResRef::new(OWN)),
    );
    a
}

fn party_conversation_world() -> World {
    use transition_common::{module_b, source};
    let a = party_conversation_module();
    let b = module_b();
    let mut w = a.load(ScriptMode::Strict).world;
    w.attach_module_source(source(&a, &b, ScriptMode::Strict));
    run(&mut w, 1);
    let member = by_tag(&w, "PA_B");
    w.party_add_member(2, member).expect("joins");
    w
}

#[test]
fn a_members_own_conversation_is_in_the_library_of_the_module_entered() {
    use transition_common::{MOD_B, WP_B_IN};
    let mut w = party_conversation_world();
    assert!(w.dialogue_library().unwrap().get(OWN).is_some());
    w.force_transition(MOD_B, WP_B_IN);
    run(&mut w, 1);
    assert_eq!(w.module_name(), Some(MOD_B));
    assert!(
        w.dialogue_library().unwrap().get(OWN).is_some(),
        "the member brought it"
    );
}

/// Two modules may each have a conversation of one name (KotOR II's `mand`).
/// A world that keeps the one a member brought restores that one, whichever
/// module is looked in first; before, the save was refused by the very build
/// that made it (`content:dialogue`).
#[test]
fn a_carried_conversation_is_told_from_anothers_of_its_name_on_restore() {
    a_carried_conversation_is_restored(false, true);
}

/// The voice of a carried conversation may be in the module it comes from
/// only (KotOR II's `carth`): its length is read there on the restore.
#[test]
fn a_carried_conversation_keeps_the_voice_of_its_module_on_restore() {
    a_carried_conversation_is_restored(true, true);
}

/// The same when that module was left for good (`modulesave.2da`): no world
/// of the save names it, so the install's other modules are looked in.
#[test]
fn a_carried_conversation_keeps_the_voice_of_a_module_left_for_good_on_restore() {
    a_carried_conversation_is_restored(true, false);
}

/// Brought forward as well: the conversation and the script a member carried
/// out of a module left for good are the saved ones, not those of the same
/// name in the module of the save (ADR-0031 amendment 47).
#[test]
fn what_a_member_carried_out_of_a_module_left_for_good_is_brought_forward() {
    a_carried_conversation_is_restored(false, false);
}

fn a_carried_conversation_is_restored(voiced: bool, kept: bool) {
    use cotoroid_core::world_save::{
        RestoreContext, RestoreMode, restore_world, restore_world_with, save_world, snapshot_hash,
    };
    use transition_common::{MOD_A, MOD_B, WP_B_IN, module_b};

    // Looked in before module A, by its name.
    const MOD_C: &str = "syn_a";
    let mut a = party_conversation_module();
    a.script("pa_hook", vec![]);
    a.set(
        "syn_c.utc",
        "ScriptSpawn",
        Value::ResRef(cotoroid_formats::gff::ResRef::new("pa_hook")),
    );
    if voiced {
        let mut own = dialogue_common::two_step();
        own.entries[0].vo_resref = Some(cotoroid_formats::gff::ResRef::new("pa_own_v"));
        a.file(&format!("{OWN}.dlg"), dialogue_common::bytes(&own));
        a.file("pa_own_v.wav", dialogue_common::wav(1500));
    }
    if !kept {
        crate::transitions::module_saves(&mut a, &[(MOD_A, "0", "****", "****")]);
    }
    let mut b = module_b();
    let mut c = module_b();
    for (name, bytes) in a.files() {
        if name.ends_with(".2da") {
            b.file(&name, bytes.clone());
            c.file(&name, bytes);
        }
    }
    let mut other = dialogue_common::two_step();
    other.entries[1] = dialogue_common::entry(dialogue_common::strref(12), vec![]);
    c.file(&format!("{OWN}.dlg"), dialogue_common::bytes(&other));
    c.script(
        "pa_hook",
        vec![d("DelayCommand", vec![E::F(1.0), screen(-1)])],
    );
    let modules = || {
        let options = cotoroid_core::LoadOptions {
            scripts: cotoroid_core::script::ScriptConfig {
                mode: ScriptMode::Strict,
                ..Default::default()
            },
        };
        let mut s = cotoroid_core::FilesModuleSource::new(Vec::new(), options);
        for (name, m) in [(MOD_A, &a), (MOD_B, &b), (MOD_C, &c)] {
            s.add(name, m.files());
        }
        std::sync::Arc::new(s)
    };
    let mut w = a.load(ScriptMode::Strict).world;
    w.attach_module_source(modules());
    run(&mut w, 1);
    let member = by_tag(&w, "PA_B");
    w.party_add_member(2, member).expect("joins");
    // B is kept with the member's conversation, then C is visited.
    w.force_transition(MOD_B, WP_B_IN);
    run(&mut w, 1);
    assert!(w.dialogue_library().unwrap().get(OWN).is_some());
    w.force_transition(MOD_C, WP_B_IN);
    run(&mut w, 1);
    assert_eq!(w.module_name(), Some(MOD_C));
    assert_eq!(w.kept_modules().contains(&MOD_A), kept);

    let info = crate::item_transition::kept_info();
    let bytes = save_world(&w, &info)
        .expect("saves")
        .to_bytes()
        .expect("bytes");
    let save = cotoroid_save::native::NativeSave::parse(&bytes).expect("parses");
    let (_dir, mut manager) =
        crate::item_transition::install_all(&[(MOD_A, &a), (MOD_B, &b), (MOD_C, &c)]);
    manager
        .set_module_by_name(Some(&cotoroid_resources::ResRef::new(MOD_C).expect("name")))
        .expect("module C");
    let restored = restore_world(
        &save,
        RestoreContext {
            manager: &mut manager,
            profile: "synthetic",
            talk: None,
            module_source: Some(modules()),
        },
    )
    .expect("the build restores its own save");
    assert_eq!(
        snapshot_hash(&restored.world).expect("hash"),
        snapshot_hash(&w).expect("hash")
    );
    let forward = restore_world_with(
        &save,
        RestoreContext {
            manager: &mut manager,
            profile: "synthetic",
            talk: None,
            module_source: Some(modules()),
        },
        RestoreMode::BringForward,
    )
    .expect("brought forward")
    .world;
    let own = |w: &World| format!("{:?}", w.dialogue_library().unwrap().get(OWN));
    assert_eq!(own(&forward), own(&w), "the member's conversation");
    let hook = |w: &World| format!("{:?}", w.scripts().unwrap().engine.program("pa_hook"));
    assert!(
        hook(&w).starts_with("Some"),
        "the member brought the script"
    );
    assert_eq!(hook(&forward), hook(&w), "the member's script");
}

#[test]
fn a_kit_holds_its_creatures_conversation() {
    use transition_common::{MOD_B, WP_B_IN, module_b, source};
    let mut a = bench_module();
    a.file(
        &format!("{OWN}.dlg"),
        dialogue_common::bytes(&dialogue_common::two_step()),
    );
    a.set(
        &format!("{TMPL}.utc"),
        "Conversation",
        Value::ResRef(cotoroid_formats::gff::ResRef::new(OWN)),
    );
    let b = module_b();
    let mut w = a.load(ScriptMode::Strict).world;
    w.attach_module_source(source(&a, &b, ScriptMode::Strict));
    w.force_transition(MOD_B, WP_B_IN);
    run(&mut w, 1);
    assert!(w.dialogue_library().unwrap().get(OWN).is_none());
    let at = Position::new(0, 0, 0);
    assert!(w.has_spawn_kit(TMPL));
    w.party_add_available(0, Some(TMPL.to_owned()), None);
    let made = w
        .spawn_from_kit(TMPL, at, cotoroid_protocol::Facing::default())
        .expect("made");
    assert!(w.contains(made));
    assert!(
        w.dialogue_library().unwrap().get(OWN).is_some(),
        "the kit brought it"
    );
}

// ---- a walk at a conversation -----------------------------------------------------------

fn talk_world(start_after: f32) -> World {
    let mut m = dialogue_common::module_with(&dialogue_common::two_step());
    m.script(
        "syn_start",
        vec![d(
            "DelayCommand",
            vec![
                E::F(start_after),
                act(dialogue_common::start_from_creature(dialogue_common::DLG)),
            ],
        )],
    );
    dialogue_common::load(&m).world
}

fn walk(w: &mut World, id: u64, to: Position) {
    let events = w
        .step(&[cmd(
            id,
            CoreCommand::MoveIntent {
                entity: player(),
                target: to,
            },
        )])
        .0;
    assert!(
        matches!(outcome(&events, id), Some(CommandOutcome::Accepted { .. })),
        "{events:?}"
    );
}

#[test]
fn a_walk_the_player_ordered_ends_when_a_conversation_starts() {
    let mut w = talk_world(0.2);
    walk(&mut w, 1, Position::new(1_000, 2_500, 0));
    let mut started = None;
    for _ in 0..200 {
        let (events, _) = w.step(&[]);
        if events.iter().any(
            |e| matches!(e, CoreEvent::DialogueStarted { kind, .. } if *kind != DialogueKind::Bark),
        ) {
            started = Some(party_common::at(&w, player()));
            break;
        }
    }
    let at_start = started.expect("the conversation started");
    run(&mut w, 30);
    assert_eq!(party_common::at(&w, player()), at_start, "no more steps");
}

// ---- a companion from a module left for good, brought forward (ADR-0031 am. 47) --------

/// A third module, kept in the save.
const MOD_KEPT: &str = "syn_mod_kept";

/// `m` with the companion's template, whose first name is `name`.
fn with_companion_named(m: &TestModule, name: &str) -> TestModule {
    let utc = format!("{TMPL}.utc");
    let mut named = bench_module();
    named.set(
        &utc,
        "FirstName",
        Value::LocString(LocString {
            strref: None,
            substrings: vec![LocSubstring {
                id: 0,
                text: name.to_owned(),
            }],
        }),
    );
    let mut m = m.clone();
    m.file(&utc, named.current(&utc).expect("the template"));
    m
}

fn restore_in_b(
    save: &cotoroid_save::native::NativeSave,
    modules: &[(&str, &TestModule)],
    mode: cotoroid_core::world_save::RestoreMode,
) -> Result<World, cotoroid_core::world_save::RestoreError> {
    use cotoroid_core::world_save::{RestoreContext, restore_world_with};
    let (_dir, mut manager) = crate::item_transition::install_all(modules);
    manager
        .set_module_by_name(Some(
            &cotoroid_resources::ResRef::new(transition_common::MOD_B).expect("name"),
        ))
        .expect("module B");
    let ctx = RestoreContext {
        manager: &mut manager,
        profile: "synthetic",
        talk: None,
        module_source: None,
    };
    restore_world_with(save, ctx, mode).map(|r| r.world)
}

/// Modules A (left for good, the only one with the companion's template), B
/// (the current one) and C (kept), and a save made in B.
fn save_after_the_companions_module() -> ([TestModule; 3], cotoroid_save::native::NativeSave) {
    use transition_common::{MOD_A, MOD_B, WP_B_IN, module_b};
    let mut a = with_companion_named(&bench_module(), "Saved");
    // The companion is available and never made: the spawn kit names them.
    a.script(
        "pa_load",
        vec![d("AddAvailableNPCByTemplate", vec![E::I(0), s(TMPL)])],
    );
    crate::transitions::module_saves(&mut a, &[(MOD_A, "0", "****", "****")]);
    let (mut b, mut c) = (module_b(), module_b());
    for (name, bytes) in a.files() {
        if name.ends_with(".2da") {
            b.file(&name, bytes.clone());
            c.file(&name, bytes);
        }
    }
    let options = cotoroid_core::LoadOptions {
        scripts: cotoroid_core::script::ScriptConfig {
            mode: ScriptMode::Strict,
            ..Default::default()
        },
    };
    let mut source = cotoroid_core::FilesModuleSource::new(Vec::new(), options);
    for (name, m) in [(MOD_A, &a), (MOD_B, &b), (MOD_KEPT, &c)] {
        source.add(name, m.files());
    }
    let mut w = a.load(ScriptMode::Strict).world;
    w.attach_module_source(std::sync::Arc::new(source));
    run(&mut w, 1);
    for module in [MOD_KEPT, MOD_B] {
        w.force_transition(module, WP_B_IN);
        run(&mut w, 1);
        assert_eq!(w.module_name(), Some(module));
    }
    assert_eq!(w.kept_modules(), [MOD_KEPT], "A is gone for good");
    assert_eq!(w.companion_first_name(0).as_deref(), Some("Saved"));
    let bytes = cotoroid_core::world_save::save_world(&w, &crate::item_transition::kept_info())
        .expect("saves")
        .to_bytes()
        .expect("bytes");
    let save = cotoroid_save::native::NativeSave::parse(&bytes).expect("parses");
    ([a, b, c], save)
}

/// The companion's name after the save is brought forward onto `a`, `b`, `c`.
fn name_brought_forward(
    save: &cotoroid_save::native::NativeSave,
    a: &TestModule,
    b: &TestModule,
    c: &TestModule,
) -> Option<String> {
    use cotoroid_core::world_save::RestoreMode;
    use transition_common::{MOD_A, MOD_B};
    restore_in_b(
        save,
        &[(MOD_A, a), (MOD_B, b), (MOD_KEPT, c)],
        RestoreMode::BringForward,
    )
    .expect("brought forward")
    .companion_first_name(0)
}

/// The Star Forge autosave: Bastila's templates are in a module the run left
/// for good, and bringing the save forward was refused though an exact
/// restore worked.
#[test]
fn a_companion_of_a_module_left_for_good_is_brought_forward() {
    use cotoroid_core::world_save::RestoreMode;
    use transition_common::{MOD_A, MOD_B};
    let ([a, b, c], save) = save_after_the_companions_module();
    let all = [(MOD_A, &a), (MOD_B, &b), (MOD_KEPT, &c)];
    let exact = restore_in_b(&save, &all, RestoreMode::Exact).expect("restores exactly");
    assert_eq!(exact.companion_first_name(0).as_deref(), Some("Saved"));
    assert_eq!(
        name_brought_forward(&save, &a, &b, &c).as_deref(),
        Some("Saved")
    );
}

/// The saved version wins over another creature of the same name in the
/// world's own module or a kept one.
#[test]
fn the_saved_companion_is_preferred_to_anothers_of_the_name() {
    let ([a, b, c], save) = save_after_the_companions_module();
    let b = with_companion_named(&b, "Own");
    let c = with_companion_named(&c, "Kept");
    assert_eq!(
        name_brought_forward(&save, &a, &b, &c).as_deref(),
        Some("Saved")
    );
}

/// No module has the saved version: the world's own module gives the
/// companion, else the save's modules, else the install's others.
#[test]
fn a_changed_companion_comes_from_the_nearest_module() {
    let ([a, b, c], save) = save_after_the_companions_module();
    let a = with_companion_named(&a, "Changed");
    let own = with_companion_named(&b, "Own");
    let kept = with_companion_named(&c, "Kept");
    let name = |b: &TestModule, c: &TestModule| name_brought_forward(&save, &a, b, c);
    assert_eq!(name(&own, &kept).as_deref(), Some("Own"));
    assert_eq!(name(&b, &kept).as_deref(), Some("Kept"));
    assert_eq!(name(&b, &c).as_deref(), Some("Changed"));
}

/// No module has the template at all: still refused, by name.
#[test]
fn a_companion_no_module_has_is_still_refused() {
    use cotoroid_core::world_save::RestoreMode;
    use transition_common::{MOD_A, MOD_B};
    let ([_, b, c], save) = save_after_the_companions_module();
    let all = [(MOD_A, &b), (MOD_B, &b), (MOD_KEPT, &c)];
    let err = restore_in_b(&save, &all, RestoreMode::BringForward)
        .map(|_| ())
        .expect_err("refused");
    assert!(err.to_string().contains(TMPL), "{err}");
}
