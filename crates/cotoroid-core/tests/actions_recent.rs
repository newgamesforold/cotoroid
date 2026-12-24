// SPDX-License-Identifier: GPL-3.0-or-later

//! The recent action-queue events a save carries as `actions.recent`
//! (ADR-0059 amendment 1): which script queued an action, when it started,
//! what took it away, and that a save keeps them and a restore watches the
//! actions still queued.

use crate::dialogue_common;
use crate::scripts_common;

use cotoroid_core::World;
use cotoroid_core::debug_actions::{ActionNote, ActionRecord};
use cotoroid_core::world_save::{
    RestoreContext, SaveInfo, restore_world, save_actions, save_world,
};
use cotoroid_protocol::ScriptObject;
use cotoroid_save::native::NativeSave;

use dialogue_common::{creature, load, run};
use scripts_common::{E, St, TestModule, act, d, tag};

fn module(body: Vec<St>) -> TestModule {
    let mut m = TestModule::new();
    m.script("syn_start", body);
    m.on_module_load("syn_start");
    m
}

fn on_creature(body: Vec<St>) -> St {
    d("AssignCommand", vec![tag("SYN_CREATURE"), act(body)])
}

fn later(seconds: f32, body: Vec<St>) -> St {
    d("DelayCommand", vec![E::F(seconds), act(body)])
}

/// The creature's records as `(kind, note)`.
fn notes(w: &World) -> Vec<(String, ActionNote)> {
    w.debug_actions()
        .iter()
        .filter(|r| r.owner == ScriptObject::Entity(creature()))
        .map(|r| (r.kind.clone(), r.note.clone()))
        .collect()
}

fn queued(by: &str) -> ActionNote {
    ActionNote::Queued { by: by.to_owned() }
}

#[test]
fn a_script_clear_is_noted_with_the_script_that_ran_it_adr0059() {
    let m = module(vec![
        on_creature(vec![d("ActionWait", vec![E::F(5.0)])]),
        later(
            0.5,
            vec![on_creature(vec![
                d("ClearAllActions", vec![]),
                d("ActionWait", vec![E::F(0.1)]),
            ])],
        ),
    ]);
    let mut w = load(&m).world;
    run(&mut w, 120);
    assert_eq!(
        notes(&w),
        [
            ("wait".to_owned(), queued("syn_start")),
            ("wait".to_owned(), ActionNote::Started),
            (
                "wait".to_owned(),
                ActionNote::Cleared {
                    how: "script".to_owned(),
                    by: "syn_start".to_owned()
                }
            ),
            ("wait".to_owned(), queued("syn_start")),
            ("wait".to_owned(), ActionNote::Started),
            ("wait".to_owned(), ActionNote::Done),
        ]
    );
    let first: Vec<&ActionRecord> = w.debug_actions().iter().take(3).collect();
    assert!(
        first.iter().all(|r| r.action == first[0].action),
        "one action id: {first:?}"
    );
    assert_eq!(first[0].tag, "SYN_CREATURE");
}

#[test]
fn play_animation_names_its_own_clear_adr0059() {
    let m = module(vec![
        on_creature(vec![d("ActionWait", vec![E::F(5.0)])]),
        later(
            0.5,
            vec![on_creature(vec![d(
                "PlayAnimation",
                vec![E::I(12), E::F(1.0), E::F(1.0)],
            )])],
        ),
    ]);
    let mut w = load(&m).world;
    run(&mut w, 60);
    assert!(
        notes(&w).contains(&(
            "wait".to_owned(),
            ActionNote::Cleared {
                how: "play_animation".to_owned(),
                by: "syn_start".to_owned()
            }
        )),
        "{:?}",
        notes(&w)
    );
    assert!(
        !notes(&w).iter().any(|(k, _)| k == "animate"),
        "ambient animations are not watched: {:?}",
        notes(&w)
    );
}

#[test]
fn an_action_refused_by_an_uncommandable_owner_is_noted_adr0059() {
    let m = module(vec![
        d("SetCommandable", vec![E::I(0), tag("SYN_CREATURE")]),
        on_creature(vec![d("ActionWait", vec![E::F(1.0)])]),
    ]);
    let mut w = load(&m).world;
    run(&mut w, 5);
    let records: Vec<&ActionRecord> = w
        .debug_actions()
        .iter()
        .filter(|r| r.owner == ScriptObject::Entity(creature()))
        .collect();
    assert_eq!(records.len(), 1, "{records:?}");
    assert_eq!(records[0].action, 0);
    assert_eq!(
        records[0].note,
        ActionNote::Refused {
            reason: "not_commandable".to_owned(),
            by: "syn_start".to_owned()
        }
    );
}

#[test]
fn a_save_keeps_the_events_and_a_restore_watches_what_is_still_queued_adr0059() {
    let m = module(vec![on_creature(vec![d("ActionWait", vec![E::F(2.0)])])]);
    let mut w = load(&m).world;
    run(&mut w, 30);
    assert_eq!(
        notes(&w),
        [
            ("wait".to_owned(), queued("syn_start")),
            ("wait".to_owned(), ActionNote::Started),
        ]
    );
    let info = SaveInfo {
        profile: "synthetic".into(),
        origin: cotoroid_core::world_save::RunOrigin::tool("start content"),
        driver: None,
        mod_set: None,
    };
    let bytes = save_world(&w, &info)
        .expect("saves")
        .to_bytes()
        .expect("writes");
    let save = NativeSave::parse(&bytes).expect("parses");

    // Read from the file alone: the queue as it stands and the events.
    let read = save_actions(&save).expect("decodes");
    assert_eq!(read.recent, *w.debug_actions());
    let queue = read
        .queues
        .iter()
        .find(|q| q.owner == ScriptObject::Entity(creature()))
        .expect("the creature's queue");
    assert_eq!(queue.tag, "SYN_CREATURE");
    assert_eq!(queue.actions.len(), 1);
    assert_eq!(
        (queue.actions[0].kind.as_str(), queue.actions[0].started),
        ("wait", true)
    );

    let mut manager = m.manager();
    let mut back = restore_world(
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
    assert_eq!(back.debug_actions(), w.debug_actions());
    run(&mut back, 200);
    assert_eq!(
        notes(&back).last(),
        Some(&("wait".to_owned(), ActionNote::Done)),
        "the wait queued before the save is still watched: {:?}",
        notes(&back)
    );
}
