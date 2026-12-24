// SPDX-License-Identifier: GPL-3.0-or-later

//! A companion a script made (`CreateObject`) keeps its looks, tag and
//! template when the party leaves the module and when it waits on the bench
//! (ADR-0027 amendment 26), and can start the conversations of the module they
//! are in that their own scripts name (amendment 27). Synthetic content only.

use crate::dialogue_common;
use crate::party_common;
use crate::scripts_common;
use crate::transition_common;

use cotoroid_core::World;
use cotoroid_core::script::ScriptMode;
use cotoroid_formats::gff::Value;
use cotoroid_protocol::EntityDescriptor;

use party_common::*;
use scripts_common::{E, St, call, d, s};
use transition_common::{MOD_B, WP_B_IN, module_b, source};

const TMPL: &str = "mk_t";
const TMPL_TAG: &str = "MK_T";
const TALK: &str = "mk_talk";
const THERE: &str = "mk_b_dlg";

/// Module A, whose load script makes a creature and registers it as NPC 2,
/// then runs `body`; the party goes on to module B, whose load script is
/// `there`.
fn arrived(body: Vec<St>, there: Vec<St>) -> (EntityDescriptor, World) {
    let mut a = module();
    let utc = a.current("syn_c.utc").expect("template");
    a.file(&format!("{TMPL}.utc"), utc);
    a.set(
        &format!("{TMPL}.utc"),
        "Tag",
        Value::ExoString(TMPL_TAG.to_owned()),
    );
    // They choose their conversation themselves: one only module B has.
    a.script(
        TALK,
        vec![d("BeginConversation", vec![s(THERE), E::Invalid])],
    );
    a.hook(&format!("{TMPL}.utc"), "ScriptDialogue", TALK);
    let mut load = vec![
        d(
            "CreateObject",
            vec![
                E::I(1),
                s(TMPL),
                call("Location", vec![E::V(2.0, 1.0, 0.0), E::F(0.0)]),
                E::I(0),
            ],
        ),
        d("AddAvailableNPCByObject", vec![E::I(2), obj(TMPL_TAG)]),
    ];
    load.extend(body);
    a.script("mk_load", load).on_module_load("mk_load");
    let mut b = module_b();
    b.script("mk_there", there).on_module_load("mk_there");
    b.file(
        &format!("{THERE}.dlg"),
        dialogue_common::bytes(&dialogue_common::two_step()),
    );
    let mut w = a.load(ScriptMode::Strict).world;
    w.attach_module_source(source(&a, &b, ScriptMode::Strict));
    run(&mut w, 2);
    let made = by_tag(&w, TMPL_TAG);
    let before = w.descriptor_of(made).cloned().expect("described");
    assert_eq!(before.template.as_deref(), Some(TMPL));
    assert_eq!(
        w.party().slot(2).and_then(|x| x.template.as_deref()),
        Some(TMPL),
        "the table knows what they are made from"
    );
    w.force_transition(MOD_B, WP_B_IN);
    run(&mut w, 3);
    assert_eq!(w.module_name(), Some(MOD_B));
    (before, w)
}

/// What a frontend draws is the same, whatever the entity id is now.
fn same_looks(before: &EntityDescriptor, w: &World) {
    let id = by_tag(w, TMPL_TAG);
    let now = w.descriptor_of(id).expect("described");
    assert_eq!(now.tag, before.tag);
    assert_eq!(now.template, before.template);
    assert_eq!(now.model, before.model);
    assert_eq!(now.head, before.head);
}

#[test]
fn a_member_a_script_made_keeps_its_looks_across_a_module_change() {
    let (before, w) = arrived(
        vec![d("AddPartyMember", vec![E::I(2), obj(TMPL_TAG)])],
        Vec::new(),
    );
    assert_eq!(w.control().party().len(), 2);
    same_looks(&before, &w);
}

#[test]
fn one_a_script_made_keeps_its_looks_on_the_bench() {
    // Available, not in the party: they wait on the bench when the module goes.
    let there = vec![d(
        "SpawnAvailableNPC",
        vec![
            E::I(2),
            call("Location", vec![E::V(2.0, 1.0, 0.0), E::F(0.0)]),
        ],
    )];
    let (before, w) = arrived(Vec::new(), there);
    assert_eq!(w.control().party().len(), 1);
    same_looks(&before, &w);
}

/// The script and the conversation it names are both there.
fn can_talk(w: &World) {
    let scripts = w.scripts().expect("scripts");
    assert!(scripts.engine.program(TALK).is_some(), "their script");
    let id = by_tag(w, TMPL_TAG);
    assert!(
        scripts.objects[&id].hooks.values().any(|h| h == TALK),
        "and the hook that runs it"
    );
    assert!(
        w.dialogue_library().expect("library").get(THERE).is_some(),
        "the conversation of this module it names"
    );
}

#[test]
fn a_members_script_finds_its_conversation_in_the_module_entered() {
    let (_, w) = arrived(
        vec![d("AddPartyMember", vec![E::I(2), obj(TMPL_TAG)])],
        Vec::new(),
    );
    can_talk(&w);
}

#[test]
fn so_does_the_script_of_one_who_comes_off_the_bench_there() {
    let there = vec![d(
        "SpawnAvailableNPC",
        vec![
            E::I(2),
            call("Location", vec![E::V(2.0, 1.0, 0.0), E::F(0.0)]),
        ],
    )];
    let (_, w) = arrived(Vec::new(), there);
    can_talk(&w);
}
