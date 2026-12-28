// SPDX-License-Identifier: GPL-3.0-or-later

//! Synthetic tests of the reply record (ADR-0046): a reply is shown as
//! exhausted once it and everything known further down its branch was taken.
//! Hand-built fixtures only.

use crate::dialogue_common;
use crate::scripts_common::{E, St, TestModule, call, d, s};

use cotoroid_core::World;
use cotoroid_core::dialogue::ReplyRecord;
use cotoroid_core::world_save::{RestoreContext, SaveInfo, restore_world, save_world, state_hash};
use cotoroid_formats::gff::ResRef;
use cotoroid_protocol::DialoguePhase;
use cotoroid_save::native::{CsbValue, NativeSave, csb};
use dialogue_common::*;

/// Waits for the replies and returns each one's `exhausted`.
fn spent(world: &mut World) -> Vec<bool> {
    let (_, snap) = until_awaiting(world, 2000);
    let view = snap.dialogue.expect("a conversation");
    assert_eq!(view.phase, DialoguePhase::AwaitingReply);
    view.replies.iter().map(|r| r.exhausted).collect()
}

/// Waits for the replies and takes offered reply `i`.
fn take(world: &mut World, i: u32) {
    let (_, snap) = until_awaiting(world, 2000);
    let node = snap.dialogue.expect("a conversation").node;
    let (events, _) = world.step(&[cmd(1, select(node, i))]);
    assert!(outcome(&events, 1).is_some());
}

/// A menu of a topic (which answers, then "Back") and a reply that ends it.
fn menu() -> cotoroid_formats::dlg::Dlg {
    conversation(
        vec![
            entry(strref(1), vec![link(0), link(1)]),
            entry(strref(2), vec![link(2)]),
        ],
        vec![
            reply(strref(3), vec![link(1)]),
            reply(strref(4), vec![]),
            reply(strref(5), vec![link(0)]),
        ],
        vec![link(0)],
    )
}

#[test]
fn a_topic_that_returns_to_its_menu_is_spent_without_the_other_topics() {
    let mut world = load(&module_with(&menu())).world;
    assert_eq!(spent(&mut world), [false, false]);
    take(&mut world, 0);
    assert_eq!(spent(&mut world), [false], "Back was never taken");
    take(&mut world, 0);
    assert_eq!(spent(&mut world), [true, false]);
}

#[test]
fn a_reply_stays_open_until_every_option_below_it_was_taken() {
    let dlg = conversation(
        vec![
            entry(strref(1), vec![link(0), link(1)]),
            entry(strref(2), vec![link(2), link(3)]),
        ],
        vec![
            reply(strref(3), vec![link(1)]),
            reply(strref(4), vec![]),
            reply(strref(5), vec![link(0)]),
            reply(strref(6), vec![link(0)]),
        ],
        vec![link(0)],
    );
    let module = module_with(&dlg);
    let mut world = load(&module).world;
    take(&mut world, 0);
    assert_eq!(spent(&mut world), [false, false]);
    let mut world = restore_with_old_history(&module, &world);
    take(&mut world, 0);
    assert_eq!(
        spent(&mut world),
        [false, false],
        "the option left after coming back from a restored submenu still counts"
    );
    take(&mut world, 0);
    assert_eq!(spent(&mut world), [true, false], "one way back is spent");
    take(&mut world, 1);
    assert_eq!(spent(&mut world), [true, false], "nothing left below");
}

#[test]
fn replies_in_a_submenu_go_grey_when_their_branch_returns_to_an_earlier_menu() {
    let dlg = conversation(
        vec![
            entry(strref(1), vec![link(0), link(1)]),
            entry(strref(2), vec![link(2), link(3)]),
            entry(strref(3), vec![link(4)]),
        ],
        vec![
            reply(strref(4), vec![link(1)]),
            reply(strref(5), vec![]),
            reply(strref(6), vec![link(2)]),
            reply(strref(7), vec![]),
            reply(strref(8), vec![link(0)]),
        ],
        vec![link(0)],
    );
    let module = module_with(&dlg);
    let mut world = load(&module).world;
    take(&mut world, 0);
    take(&mut world, 0);
    assert_eq!(spent(&mut world), [false], "Back is new");
    take(&mut world, 0);
    assert_eq!(
        spent(&mut world),
        [false, false],
        "both menus have new topics"
    );
    take(&mut world, 0);
    assert_eq!(
        spent(&mut world),
        [true, false],
        "the topic loops to the earlier menu"
    );
    let mut world = save_and_restore(&module, &world);
    assert_eq!(
        spent(&mut world),
        [true, false],
        "the menu route survives a save"
    );
    take(&mut world, 0);
    assert_eq!(spent(&mut world), [true], "the Back reply is also spent");
}

#[test]
fn a_reply_only_counts_the_destinations_it_has_actually_taken() {
    let dlg = conversation(
        vec![
            entry(strref(1), vec![link(0), link(1)]),
            entry(strref(2), vec![link(2)]),
            entry(strref(3), vec![link(3), link(4)]),
        ],
        vec![
            reply(strref(4), vec![cond_link(2, "syn_false"), link(1)]),
            reply(strref(5), vec![link(2)]),
            reply(strref(6), vec![link(0)]),
            reply(strref(7), vec![link(0)]),
            reply(strref(8), vec![]),
        ],
        vec![link(0)],
    );
    let mut module = module_with(&dlg);
    module.script("syn_false", const_condition(0));
    let mut world = load(&module).world;
    take(&mut world, 1);
    take(&mut world, 0);
    take(&mut world, 0);
    take(&mut world, 0);
    assert_eq!(spent(&mut world), [true, false]);
    let mut world = save_and_restore(&module, &world);
    assert_eq!(
        spent(&mut world),
        [true, false],
        "the observed destination survives a save"
    );
}

#[test]
fn replies_still_on_screen_do_not_hold_a_reply_open() {
    // An answer that offers the same list again, with no entry to come back to.
    let dlg = conversation(
        vec![
            entry(strref(1), vec![link(0), link(1)]),
            entry(strref(2), vec![link(0), link(1)]),
        ],
        vec![reply(strref(3), vec![link(1)]), reply(strref(4), vec![])],
        vec![link(0)],
    );
    let mut world = load(&module_with(&dlg)).world;
    take(&mut world, 0);
    assert_eq!(spent(&mut world), [true, false]);
}

#[test]
fn an_automatic_reply_counts_as_taken() {
    let dlg = conversation(
        vec![
            entry(strref(1), vec![link(0), link(1)]),
            entry(strref(2), vec![link(2)]),
        ],
        vec![
            reply(strref(3), vec![link(1)]),
            reply(strref(4), vec![]),
            reply(None, vec![link(0)]),
        ],
        vec![link(0)],
    );
    let mut world = load(&module_with(&dlg)).world;
    take(&mut world, 0);
    assert_eq!(spent(&mut world), [true, false]);
}

#[test]
fn a_reply_no_longer_offered_stops_counting() {
    let dlg = conversation(
        vec![
            entry(strref(1), vec![link(0)]),
            entry(strref(2), vec![link(1)]),
        ],
        vec![reply(strref(3), vec![link(1)]), reply(strref(4), vec![])],
        vec![link(0)],
    );
    let world = load(&module_with(&dlg)).world;
    let library = world.dialogue_library().expect("dialogues");
    let d = library.dialogues().values().next().expect("one dialogue");
    let mut record = ReplyRecord::default();
    record.chosen.insert(0);
    record.offered.insert(1, vec![1]);
    assert!(
        !record.exhausted(d, 0, &[0], &[]),
        "reply 1 was offered, not taken"
    );
    record.offered.insert(1, Vec::new());
    assert!(
        record.exhausted(d, 0, &[0], &[]),
        "the last visit no longer offers it"
    );
    assert!(!record.exhausted(d, 1, &[0], &[]), "never taken");
}

#[test]
fn the_record_survives_a_save() {
    let m = module_with(&menu());
    let mut world = load(&m).world;
    take(&mut world, 0);
    take(&mut world, 0);
    assert_eq!(spent(&mut world), [true, false]);

    let mut world = save_and_restore(&m, &world);
    assert_eq!(spent(&mut world), [true, false]);
}

#[test]
fn a_save_with_only_the_old_reply_history_still_restores_exactly() {
    let module = module_with(&menu());
    let mut world = load(&module).world;
    take(&mut world, 0);
    take(&mut world, 0);
    assert_eq!(spent(&mut world), [true, false]);
    let mut world = restore_with_old_history(&module, &world);
    assert_eq!(spent(&mut world), [true, false]);
}

// For snapshots where both walks agree, the original hash is already valid.
fn restore_with_old_history(module: &TestModule, world: &World) -> World {
    let save = save(world);
    let mut payload = csb::to_value(&save.payload).expect("decodes");
    let Some(CsbValue::Some(script)) = payload.path_mut(&["world", "script"]) else {
        panic!("script state is saved");
    };
    let mut removed = 0;
    script
        .field_mut("dialogue")
        .expect("dialogue state")
        .walk_mut(&mut |value| {
            for field in ["entry_path", "destinations"] {
                removed += usize::from(value.remove_field(field).is_some());
            }
        });
    assert_eq!(removed, 2);
    let old = NativeSave::new(save.header, csb::from_value(&payload).expect("encodes"));
    restore(module, old)
}

fn save(world: &World) -> NativeSave {
    let info = SaveInfo {
        profile: "synthetic".into(),
        origin: cotoroid_core::world_save::RunOrigin::tool("start content"),
        driver: None,
        mod_set: None,
    };
    save_world(world, &info).expect("saves")
}

pub(crate) fn save_and_restore(module: &TestModule, world: &World) -> World {
    restore(module, save(world))
}

fn restore(module: &TestModule, mut save: NativeSave) -> World {
    let bytes = save.to_bytes().expect("writes");
    let save = NativeSave::parse(&bytes).expect("parses");
    let mut manager = module.manager();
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

/// `GetGlobalNumber("syn_num") == value`.
fn stage_is(value: i32) -> Vec<St> {
    vec![St::Local(E::EqI(
        Box::new(call("GetGlobalNumber", vec![s("syn_num")])),
        Box::new(E::I(value)),
    ))]
}

/// `SetGlobalNumber("syn_num", value);`
fn set_stage(value: i32) -> Vec<St> {
    vec![d("SetGlobalNumber", vec![s("syn_num"), E::I(value)])]
}

/// A party-chat hub (ADR-0046 amendment 2). Menu E0 offers the hub (R0),
/// a reply that unlocks the next chapter (R1) and an end (R5). The hub opens
/// chapter A at stage 0 (E1, which moves the stage to 1 and offers two
/// alternative answers, R2 and R3), chapter B at stage 2 (E3), and a
/// brush-off otherwise (E2).
fn staged_hub() -> TestModule {
    let mut dlg = conversation(
        vec![
            entry(strref(1), vec![link(0), link(1), link(5)]),
            entry(strref(2), vec![link(2), link(3)]),
            entry(strref(3), vec![link(4)]),
            entry(strref(4), vec![link(7)]),
            entry(strref(5), vec![link(6)]),
        ],
        vec![
            reply(
                strref(10),
                vec![cond_link(1, "syn_is0"), cond_link(3, "syn_is2"), link(2)],
            ),
            reply(strref(11), vec![link(4)]),
            reply(strref(12), vec![link(0)]),
            reply(strref(13), vec![link(0)]),
            reply(strref(14), vec![link(0)]),
            reply(strref(15), vec![]),
            reply(strref(16), vec![link(0)]),
            reply(strref(17), vec![link(0)]),
        ],
        vec![link(0)],
    );
    dlg.entries[1].script = Some(ResRef::new("syn_seta"));
    dlg.entries[4].script = Some(ResRef::new("syn_setb"));
    let mut module = module_with(&dlg);
    module.script("syn_is0", stage_is(0));
    module.script("syn_is2", stage_is(2));
    module.script("syn_seta", set_stage(1));
    module.script("syn_setb", set_stage(2));
    module
}

#[test]
fn a_hub_follows_its_last_chapter_and_wakes_when_a_new_one_opens() {
    let module = staged_hub();
    let mut world = load(&module).world;
    take(&mut world, 0); // the hub opens chapter A
    take(&mut world, 0); // one of its two answers
    assert_eq!(
        spent(&mut world),
        [false, false, false],
        "chapter A moved the stage, so the hub may open something new"
    );
    take(&mut world, 0); // the hub now gives the brush-off
    take(&mut world, 0);
    assert_eq!(
        spent(&mut world),
        [true, false, false],
        "the brush-off is all it has: chapter A's other answer no longer counts"
    );
    let mut world = save_and_restore(&module, &world);
    assert_eq!(
        spent(&mut world),
        [true, false, false],
        "the pick survives a save"
    );
    take(&mut world, 1); // the unlock
    take(&mut world, 0);
    assert_eq!(
        spent(&mut world),
        [false, true, false],
        "chapter B has opened behind the hub, unseen"
    );
    take(&mut world, 0); // the hub opens chapter B
    take(&mut world, 0);
    assert_eq!(spent(&mut world), [true, true, false]);
}

#[test]
fn a_pick_whose_conditions_change_the_world_keeps_the_old_rule() {
    let dlg = conversation(
        vec![
            entry(strref(1), vec![link(0), link(1)]),
            entry(strref(2), vec![link(2), link(3)]),
        ],
        vec![
            reply(strref(3), vec![cond_link(1, "syn_noisy")]),
            reply(strref(4), vec![]),
            reply(strref(5), vec![link(0)]),
            reply(strref(6), vec![link(0)]),
        ],
        vec![link(0)],
    );
    let mut module = module_with(&dlg);
    let mut noisy = set_stage(1);
    noisy.push(St::Local(E::I(1)));
    module.script("syn_noisy", noisy);
    let mut world = load(&module).world;
    take(&mut world, 0);
    take(&mut world, 0);
    let record = world.dialogue().expect("dialogue state").reply_records[DLG].clone();
    assert_eq!(record.picks[&0].entry, Some(1));
    assert!(
        record.picks[&0].reads.is_none(),
        "a setter cannot be replayed"
    );
    assert_eq!(
        spent(&mut world),
        [false, false],
        "the untaken answer still counts, as before"
    );
    take(&mut world, 0);
    take(&mut world, 1);
    assert_eq!(spent(&mut world), [true, false]);
}

#[test]
fn checking_a_pick_changes_nothing() {
    let module = staged_hub();
    let mut world = load(&module).world;
    take(&mut world, 0);
    take(&mut world, 0);
    let _ = spent(&mut world);
    let record = world.dialogue().expect("dialogue state").reply_records[DLG].clone();
    let reads = record.picks[&0].reads.clone().expect("getters only");
    assert!(!reads.is_empty());
    let owner = cotoroid_protocol::ScriptObject::Entity(creature());
    let before = state_hash(&world, None).expect("hashes");
    assert!(!world.reads_still_hold(owner, &reads), "the stage moved");
    assert_eq!(state_hash(&world, None).expect("hashes"), before);
}

#[test]
fn a_pick_that_reads_an_undeclared_global_cannot_be_checked() {
    let mut module = staged_hub();
    module.script(
        "syn_is0",
        vec![St::Local(call("GetGlobalNumber", vec![s("syn_nowhere")]))],
    );
    let mut world = load(&module).world;
    take(&mut world, 0);
    let record = world.dialogue().expect("dialogue state").reply_records[DLG].clone();
    assert!(
        record.picks[&0].reads.is_none(),
        "the undeclared count is saved state"
    );
}

/// Each getter of the list, called on a synthetic world with plain
/// arguments, leaves the state hash as it was.
#[test]
fn every_getter_in_the_synthetic_registry_changes_nothing() {
    use cotoroid_core::script::encode_object;
    use cotoroid_core::script::read_trace::{GETTERS, ReadCall, ReadValue};
    use cotoroid_ncs::NssType;
    let mut world = load(&module_with(&menu())).world;
    let engine = world.scripts().expect("scripts").engine.clone();
    let owner = cotoroid_protocol::ScriptObject::Entity(creature());
    let object = encode_object(owner).0;
    let before = state_hash(&world, None).expect("hashes");
    let mut called = 0;
    for name in GETTERS {
        let Some(routine) = engine
            .registry()
            .routines()
            .iter()
            .find(|r| r.name == *name)
        else {
            continue;
        };
        let args: Option<Vec<ReadValue>> = routine
            .params
            .iter()
            .map(|p| match p.ty {
                NssType::Int => Some(ReadValue::Int(0)),
                NssType::Float => Some(ReadValue::Float(0)),
                // A global getter is called with a declared name, as a
                // checkable trace always is.
                NssType::String => Some(ReadValue::Str(
                    match *name {
                        "GetGlobalBoolean" => "syn_flag",
                        "GetGlobalNumber" => "syn_num",
                        "GetGlobalString" => "syn_text",
                        _ => "",
                    }
                    .as_bytes()
                    .to_vec(),
                )),
                NssType::Object => Some(ReadValue::Object(object)),
                NssType::Vector => Some(ReadValue::Vector([0; 3])),
                _ => None,
            })
            .collect();
        let Some(args) = args else { continue };
        let call = ReadCall {
            routine: routine.id,
            supplied: u8::try_from(args.len()).expect("few"),
            args,
            answer: ReadValue::Void,
        };
        let _ = world.reads_still_hold(owner, &[call]);
        called += 1;
        let now = state_hash(&world, None).expect("hashes");
        assert_eq!(now, before, "{name} changed the world");
    }
    assert!(called > 10, "{called} getters called");
    assert_eq!(state_hash(&world, None).expect("hashes"), before);
}
