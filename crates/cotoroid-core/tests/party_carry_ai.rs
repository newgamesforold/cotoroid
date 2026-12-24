// SPDX-License-Identifier: GPL-3.0-or-later

//! A party member that crosses a module change keeps what its own scripts
//! gave it (ADR-0027 amendment 3): the
//! `OnSpawn` hook that was queued and had not run when the module changed,
//! and the AI state that script set (the listen patterns that carry the
//! shouts, the NPC AI style). Before, a companion made by the party screen
//! in the tick the module changed in never spawned in the module entered, so
//! it never listened and the content's party AI never heard a shout.

use crate::party_common;
use crate::scripts_common;
use crate::transition_common;

use cotoroid_core::World;
use cotoroid_core::script::ScriptMode;
use cotoroid_formats::gff::Value;

use party_common::*;
use scripts_common::{E, d, s};
use transition_common::{MOD_B, WP_B_IN, module_b, runs_of, source};

const TMPL: &str = "pa_t";
const TMPL_TAG: &str = "PA_T";
const PATTERN: &str = "HELP**";

/// Module A with the template of a companion whose `OnSpawn` records slot 5
/// and sets what a companion's spawn script sets: listening, one pattern and
/// an NPC AI style. The exit script `pa_go_exit` changes the module.
fn base() -> scripts_common::TestModule {
    let mut m = module();
    let utc = m.current("syn_c.utc").expect("template");
    m.file(&format!("{TMPL}.utc"), utc);
    m.set(
        &format!("{TMPL}.utc"),
        "Tag",
        Value::ExoString(TMPL_TAG.to_owned()),
    );
    m.hook(&format!("{TMPL}.utc"), "ScriptSpawn", "pa_spawn");
    m.script(
        "pa_spawn",
        vec![
            record(5, E::I(1)),
            d("SetListening", vec![E::SelfObj, E::I(1)]),
            d("SetListenPattern", vec![E::SelfObj, s(PATTERN), E::I(4)]),
            d("SetNPCAIStyle", vec![E::SelfObj, E::I(3)]),
        ],
    );
    m.script("pa_stay_exit", vec![record(3, E::I(1))]);
    m.script(
        "pa_go_exit",
        vec![
            record(3, E::I(1)),
            d("StartNewModule", vec![s(MOD_B), s(WP_B_IN)]),
        ],
    );
    m
}

fn screen_body(exit: &str) -> Vec<scripts_common::St> {
    vec![
        d("AddAvailableNPCByTemplate", vec![E::I(0), s(TMPL)]),
        d("ShowPartySelectionGUI", vec![s(exit), E::I(0), E::I(-1)]),
    ]
}

fn world_with_screen(exit: &str) -> World {
    let mut a = base();
    a.script("pa_load", screen_body(exit))
        .on_module_load("pa_load");
    let b = module_b();
    let mut w = a.load(ScriptMode::Strict).world;
    w.attach_module_source(source(&a, &b, ScriptMode::Strict));
    run(&mut w, 2);
    assert!(w.party_screen_open());
    w
}

fn choose_member(w: &mut World) {
    let events = w
        .step(&[cmd(
            1,
            cotoroid_protocol::CoreCommand::ChooseParty { members: vec![0] },
        )])
        .0;
    assert!(matches!(
        outcome(&events, 1),
        Some(cotoroid_protocol::CommandOutcome::Accepted { .. })
    ));
}

#[test]
fn a_member_made_in_the_tick_the_module_changes_still_runs_its_spawn_hook() {
    let mut w = world_with_screen("pa_go_exit");
    choose_member(&mut w);
    // The exit script changed the module in the tick the member was made.
    run(&mut w, 3);
    assert_eq!(w.module_name(), Some(MOD_B), "the module changed");
    run(&mut w, 3);
    let t = by_tag(&w, TMPL_TAG);
    assert!(w.control().party().contains(&t));
    // Its OnSpawn ran in the module entered ...
    assert_eq!(pa(&w, 5), Some(1), "OnSpawn ran");
    // ... and set what it sets.
    let l = w.ai_state().listeners.get(&t).expect("a listener");
    assert!(l.listening);
    assert_eq!(l.patterns, vec![(PATTERN.to_owned(), 4)]);
    assert_eq!(w.ai_state().npc_style.get(&t), Some(&3));
}

#[test]
fn a_member_that_had_spawned_keeps_its_listen_patterns_and_style_across_the_change() {
    let mut w = world_with_screen("pa_stay_exit");
    choose_member(&mut w);
    run(&mut w, 3);
    let before = by_tag(&w, TMPL_TAG);
    assert_eq!(pa(&w, 5), Some(1), "OnSpawn ran in module A");
    assert!(w.ai_state().listeners.contains_key(&before));
    w.force_transition(MOD_B, WP_B_IN);
    run(&mut w, 3);
    assert_eq!(w.module_name(), Some(MOD_B));
    let after = by_tag(&w, TMPL_TAG);
    assert!(w.control().party().contains(&after));
    let l = w.ai_state().listeners.get(&after).expect("a listener");
    assert!(l.listening);
    assert_eq!(l.patterns, vec![(PATTERN.to_owned(), 4)]);
    assert_eq!(w.ai_state().npc_style.get(&after), Some(&3));
}

/// (ADR-0027 amendment 51) A faction a script gave a
/// member ends when the party arrives in another area.
#[test]
fn a_member_takes_the_players_faction_again_on_arrival() {
    let mut w = world_with_screen("pa_stay_exit");
    choose_member(&mut w);
    run(&mut w, 3);
    let t = by_tag(&w, TMPL_TAG);
    assert!(w.test_edit_sheet(t, |s| s.faction = 1));
    w.force_transition(MOD_B, WP_B_IN);
    run(&mut w, 3);
    let t = by_tag(&w, TMPL_TAG);
    assert!(w.control().in_party(t));
    assert_eq!(w.sheet(t).expect("sheet").faction, 0);
}

#[test]
fn a_member_whose_spawn_already_ran_is_not_spawned_again_by_the_change() {
    let mut w = world_with_screen("pa_stay_exit");
    choose_member(&mut w);
    run(&mut w, 3);
    w.force_transition(MOD_B, WP_B_IN);
    run(&mut w, 3);
    let t = by_tag(&w, TMPL_TAG);
    // The change queues no second OnSpawn for a creature that had spawned.
    let events = run(&mut w, 40);
    assert_eq!(runs_of(&events, "pa_spawn"), 0);
    assert!(w.control().party().contains(&t));
}

/// A creature template of module B names a hook script B
/// does not have and A does. A companion carries A's programs into B, so B's
/// engine then holds that script; the template B's load built has no hook.
/// A save made in B restores, and saves the same bytes again: the restore
/// binds the template's hooks to B's own scripts, as the load did. Before,
/// the restore bound the carried script and refused the save
/// (`content:spawn template`, the Manaan Sith base's `man26_sithkol1`).
#[test]
fn a_hook_script_carried_in_by_the_party_is_not_bound_to_a_template_on_restore() {
    use cotoroid_core::world_save::{RestoreContext, restore_world, save_world};
    use scripts_common::call;

    const CARRIED: &str = "pa_carried";
    const MADE: &str = "pb_t";
    let mut a = base();
    a.hook(&format!("{TMPL}.utc"), "ScriptUserDefine", CARRIED);
    a.script(CARRIED, vec![record(7, E::I(1))]);
    a.script("pa_load", screen_body("pa_stay_exit"))
        .on_module_load("pa_load");
    let mut b = module_b();
    for (name, bytes) in a.files() {
        if name.ends_with(".2da") {
            b.file(&name, bytes);
        }
    }
    let utc = a.current("syn_c.utc").expect("template");
    b.file(&format!("{MADE}.utc"), utc);
    b.hook(&format!("{MADE}.utc"), "ScriptUserDefine", CARRIED);
    b.script(
        "pb_make",
        vec![d(
            "CreateObject",
            vec![
                E::I(1),
                s(MADE),
                call("Location", vec![E::V(2.0, 1.0, 0.0), E::F(0.0)]),
                E::I(0),
            ],
        )],
    );
    b.on_module_load("pb_make");
    assert!(b.current(&format!("{CARRIED}.ncs")).is_none(), "B lacks it");

    let mut w = a.load(ScriptMode::Strict).world;
    w.attach_module_source(source(&a, &b, ScriptMode::Strict));
    run(&mut w, 2);
    choose_member(&mut w);
    run(&mut w, 3);
    w.force_transition(MOD_B, WP_B_IN);
    run(&mut w, 5);
    assert_eq!(w.module_name(), Some(MOD_B));
    assert!(w.control().party().contains(&by_tag(&w, TMPL_TAG)));
    assert!(
        w.scripts()
            .expect("scripts")
            .engine
            .program(CARRIED)
            .is_some(),
        "the member carried A's script into B"
    );

    let info = crate::item_transition::kept_info();
    let bytes = save_world(&w, &info)
        .expect("saves")
        .to_bytes()
        .expect("bytes");
    let save = cotoroid_save::native::NativeSave::parse(&bytes).expect("parses");
    let (_dir, mut manager) = crate::item_transition::install(&a, &b);
    manager
        .set_module_by_name(Some(&cotoroid_resources::ResRef::new(MOD_B).expect("name")))
        .expect("module B");
    let restored = restore_world(
        &save,
        RestoreContext {
            manager: &mut manager,
            profile: "synthetic",
            talk: None,
            module_source: Some(source(&a, &b, ScriptMode::Strict)),
        },
    )
    .expect("restores");
    let made = |world: &World| {
        world
            .scripts()
            .expect("scripts")
            .spawn_templates
            .get(&(cotoroid_protocol::EntityKind::Creature, MADE.to_owned()))
            .map(|t| t.object.hooks.clone())
            .expect("B's template")
    };
    assert!(made(&w).is_empty(), "B's load bound no hook");
    assert_eq!(made(&restored.world), made(&w), "nor does the restore");
    assert_eq!(
        cotoroid_core::world_save::snapshot_hash(&restored.world).expect("hash"),
        cotoroid_core::world_save::snapshot_hash(&w).expect("hash")
    );
    save_world(&restored.world, &info).expect("the restored world saves");
}

/// ADR-0027 amendment 9: the player's spawn routine runs once, in the first
/// module, and what it set travels as a member's does.
#[test]
fn the_players_spawn_routine_runs_once_and_its_listening_travels() {
    let mut a = base();
    let spawn = vec![
        d("SetListening", vec![E::SelfObj, E::I(1)]),
        d("SetListenPattern", vec![E::SelfObj, s(PATTERN), E::I(4)]),
    ];
    a.script("k_hen_spawn01", spawn.clone());
    let mut b = module_b();
    b.script("k_hen_spawn01", spawn);
    let mut w = a.load(ScriptMode::Strict).world;
    w.attach_module_source(source(&a, &b, ScriptMode::Strict));
    let first = run(&mut w, 3);
    assert_eq!(runs_of(&first, "k_hen_spawn01"), 1);
    let before = w.player().expect("a player");
    assert!(
        w.ai_state()
            .listeners
            .get(&before)
            .expect("listens")
            .listening
    );
    w.force_transition(MOD_B, WP_B_IN);
    let events = run(&mut w, 40);
    assert_eq!(w.module_name(), Some(MOD_B));
    assert_eq!(runs_of(&events, "k_hen_spawn01"), 0, "not again");
    let after = w.player().expect("a player");
    let l = w.ai_state().listeners.get(&after).expect("carried");
    assert_eq!(l.patterns, vec![(PATTERN.to_owned(), 4)]);
}
