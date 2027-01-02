// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! The routines KotOR II's scripts call for something to be seen, heard or
//! followed: `ActionForceFollowObject` (ADR-0012 amendment 46),
//! `DisplayMessageBox`, `DisplayDatapad`, `EnableRendering`,
//! `SoundObjectSetPosition` (ADR-0029 amendment 28), `YavinHackDoorClose`,
//! `SendMessageToPC` and `UnlockAllSongs`. Each is called as the content does:
//! at once, delayed, or assigned to another object. Synthetic modules only.

use crate::combat_common;
use crate::items_common::items_module;
use crate::k2_common::{K2Module, saved};
use crate::party_common::{B, C, D, add_creature, at, by_tag, catalogue, ground};
use crate::scripts_common::{E, St, TestModule, act, call, d, s, tag};
use crate::transition_common::{self, MOD_A, MOD_B, WP_B_IN};

use cotoroid_core::World;
use cotoroid_core::script::{Action, ScriptMode};
use cotoroid_formats::gff::{FileType, Gff, LocString, Struct, Value};
use cotoroid_formats::twoda::TwoDa;
use cotoroid_protocol::{
    CoreEvent, EntityId, EntityKind, Position, PresentationChange, ScriptObject, SoundCue,
};

fn pc() -> E {
    call("GetFirstPC", vec![])
}

fn after(seconds: f32, body: Vec<St>) -> St {
    d("DelayCommand", vec![E::F(seconds), act(body)])
}

fn as_object(who: E, body: Vec<St>) -> St {
    d("AssignCommand", vec![who, act(body)])
}

/// `m` with `body` as its load script.
fn with_load(m: &mut TestModule, body: Vec<St>) {
    m.k2_script("k2_load", body);
    m.on_module_load("k2_load");
}

fn load(m: &mut TestModule, body: Vec<St>) -> World {
    with_load(m, body);
    m.load(ScriptMode::Strict).world
}

fn run(w: &mut World, n: u64) -> Vec<CoreEvent> {
    let mut out = Vec::new();
    for _ in 0..n {
        out.extend(w.step(&[]).0);
    }
    out
}

fn clean(w: &World) {
    let stats = &w.scripts().unwrap().stats;
    assert!(stats.aborted.is_empty(), "{:?}", stats.aborted);
    assert!(
        stats.fallback_by_routine.is_empty(),
        "{:?}",
        stats.fallback_by_routine
    );
}

/// The presentation changes of `events`, with their ticks.
fn shown(events: &[CoreEvent]) -> Vec<(u64, PresentationChange)> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::Presentation { tick, change } => Some((tick.0, change.clone())),
            _ => None,
        })
        .collect()
}

fn queue_of(w: &World, id: EntityId) -> Vec<Action> {
    w.scripts()
        .and_then(|s| s.objects.get(&id))
        .map(|o| o.actions.iter().map(|q| q.action.clone()).collect())
        .unwrap_or_default()
}

fn moving(w: &World, id: EntityId) -> bool {
    let snap = w.snapshot();
    snap.entities.iter().any(|e| e.id == id && e.gait.is_some())
}

// ---- ActionForceFollowObject ------------------------------------------------------

/// `PA_D` follows the player, who is moved to the companion `PA_B`'s place and
/// back by the script.
fn follow_module() -> TestModule {
    let mut m = TestModule::new();
    for (tag, at) in [B, C, D] {
        add_creature(&mut m, tag, at);
    }
    catalogue(&mut m);
    with_load(
        &mut m,
        vec![
            as_object(
                tag(D.0),
                vec![
                    d("ActionForceFollowObject", vec![pc(), E::F(0.5)]),
                    // Waits behind the follow for as long as it lasts.
                    d("SetGlobalNumber", vec![s("pa_2"), E::I(1)]),
                    d("ActionWait", vec![E::F(0.1)]),
                ],
            ),
            after(
                6.0,
                vec![d(
                    "SetGlobalNumber",
                    vec![s("pa_1"), call("GetCurrentAction", vec![tag(D.0)])],
                )],
            ),
            after(
                6.0,
                vec![as_object(
                    pc(),
                    vec![d("JumpToObject", vec![tag("SYN_DOOR"), E::I(0)])],
                )],
            ),
            after(
                14.0,
                vec![as_object(tag(D.0), vec![d("ClearAllActions", vec![])])],
            ),
            after(
                14.5,
                vec![as_object(
                    pc(),
                    vec![d("JumpToObject", vec![tag(B.0), E::I(0)])],
                )],
            ),
        ],
    );
    m
}

#[test]
fn a_follower_comes_near_goes_after_and_stops_only_when_its_queue_is_cleared() {
    let m = follow_module();
    let mut w = m.load(ScriptMode::Strict).world;
    let (me, who) = (by_tag(&w, D.0), w.player().unwrap());
    let gap = |w: &World| ground(at(w, me), at(w, who));
    let first = gap(&w);
    assert!(first > 2_000, "starts apart: {first} mm");
    run(&mut w, 350);
    assert!(gap(&w) <= 1_000, "comes near: {} mm", gap(&w));
    assert!(!moving(&w, me), "and stands");
    assert!(matches!(queue_of(&w, me)[0], Action::FollowObject(_)));
    assert_eq!(queue_of(&w, me).len(), 2, "what is queued behind it waits");
    // The player is elsewhere from 6 s on.
    run(&mut w, 20);
    assert!(gap(&w) > 1_000, "the player went: {} mm", gap(&w));
    run(&mut w, 430);
    assert!(gap(&w) <= 1_000, "goes after: {} mm", gap(&w));
    assert_eq!(crate::party_common::pa(&w, 1), Some(35), "ACTION_FOLLOW");
    // Cleared at 14 s; the player goes at 14.5 s and is not followed.
    run(&mut w, 100);
    assert!(queue_of(&w, me).is_empty());
    let stood = at(&w, me);
    run(&mut w, 300);
    assert_eq!(at(&w, me), stood);
    assert!(gap(&w) > 1_000);
    clean(&w);
}

#[test]
fn a_follow_goes_on_through_a_save() {
    let m = follow_module();
    let mut w = m.load(ScriptMode::Strict).world;
    let me = by_tag(&w, D.0);
    run(&mut w, 30);
    assert!(moving(&w, me), "under way");
    let mut again = saved(&w, &m);
    for t in 0..700 {
        assert_eq!(w.step(&[]), again.step(&[]), "tick {t}");
    }
    assert!(matches!(queue_of(&again, me)[0], Action::FollowObject(_)));
}

#[test]
fn a_follower_stands_clear_of_the_body_it_follows_and_does_not_shuffle() {
    let mut m = combat_common::module();
    // Nobody fights: the creature is of the player's side.
    m.remove("repute.2da");
    m.set("syn_c.utc", "FactionID", Value::Word(2));
    let mut t = TwoDa::new(
        ["label", "modeltype", "race", "perspace", "creperspace"]
            .iter()
            .map(|c| (*c).to_owned())
            .collect(),
    );
    t.push_row(
        ["own", "F", "syn_mc", "0.4", "0.4"]
            .iter()
            .map(|c| Some((*c).to_owned()))
            .collect(),
    );
    m.file("appearance.2da", t.to_binary().unwrap());
    with_load(
        &mut m,
        vec![as_object(
            tag("SYN_CREATURE"),
            vec![d("ActionForceFollowObject", vec![pc(), E::F(0.0)])],
        )],
    );
    let mut w = combat_common::load(&m, 1);
    let (me, who) = (combat_common::creature(), combat_common::player());
    let bodies = w.body_radius_mm(me).unwrap() + w.body_radius_mm(who).unwrap();
    assert!(bodies > 0, "both have a body");
    run(&mut w, 300);
    let stood = at(&w, me);
    let gap = ground(stood, at(&w, who));
    assert!(gap >= bodies, "{gap} mm apart, bodies {bodies} mm");
    assert!(gap <= bodies + 700, "{gap} mm apart, bodies {bodies} mm");
    for _ in 0..180 {
        w.step(&[]);
        assert_eq!(at(&w, me), stood);
        assert!(!moving(&w, me));
    }
    clean(&w);
}

#[test]
fn a_follow_ends_when_its_object_is_gone_and_none_starts_without_one() {
    let mut m = TestModule::new();
    for (tag, at) in [B, C, D] {
        add_creature(&mut m, tag, at);
    }
    catalogue(&mut m);
    let mut w = load(
        &mut m,
        vec![
            as_object(
                tag(D.0),
                vec![d("ActionForceFollowObject", vec![tag(B.0), E::F(0.5)])],
            ),
            as_object(
                tag(C.0),
                vec![d("ActionForceFollowObject", vec![E::Invalid, E::F(0.5)])],
            ),
            after(1.0, vec![d("DestroyObject", vec![tag(B.0)])]),
        ],
    );
    let (dee, cee) = (by_tag(&w, D.0), by_tag(&w, C.0));
    run(&mut w, 30);
    assert_eq!(queue_of(&w, dee).len(), 1);
    assert!(queue_of(&w, cee).is_empty());
    run(&mut w, 60);
    assert!(queue_of(&w, dee).is_empty());
    assert!(!moving(&w, dee));
    clean(&w);
}

// ---- the popups --------------------------------------------------------------------

#[test]
fn a_message_box_shows_at_every_call_with_its_text_and_picture() {
    let mut m = TestModule::new();
    let mut w = load(
        &mut m,
        vec![
            d("DisplayMessageBox", vec![E::I(7), s("")]),
            as_object(
                pc(),
                vec![d("DisplayMessageBox", vec![E::I(8), s(" Syn_Icon ")])],
            ),
            after(1.0, vec![d("DisplayMessageBox", vec![E::I(8), s("")])]),
        ],
    );
    let events = run(&mut w, 90);
    let message = |strref, icon: &str| PresentationChange::MessageBox {
        strref,
        icon: icon.into(),
    };
    let got = shown(&events);
    assert_eq!(
        got.iter().map(|(_, c)| c.clone()).collect::<Vec<_>>(),
        [message(7, ""), message(8, "syn_icon"), message(8, "")]
    );
    assert_eq!(got[2].0 - got[0].0, 60, "a second later");
    clean(&w);
}

#[test]
fn a_datapad_shows_the_references_of_the_items_text() {
    let mut m = items_module();
    let text = |r| {
        Value::LocString(LocString {
            strref: Some(r),
            substrings: Vec::new(),
        })
    };
    m.set("syn_blaster.uti", "LocalizedName", text(11));
    m.set("syn_blaster.uti", "Description", text(12));
    m.set("syn_blaster.uti", "DescIdentified", text(13));
    m.set("syn_blaster.uti", "Identified", Value::Byte(1));
    m.set("syn_blaster.uti", "Tag", Value::ExoString("PAD".into()));
    m.set("syn_p.utp", "ItemList", Value::List(Vec::<Struct>::new()));
    let mut w = load(
        &mut m,
        vec![
            // Given and shown half a second later, found by its tag.
            d("CreateItemOnObject", vec![s("syn_blaster"), pc(), E::I(1)]),
            after(0.5, vec![d("DisplayDatapad", vec![tag("PAD")])]),
            // No item: nothing to show.
            d("DisplayDatapad", vec![tag("SYN_DOOR")]),
            d("DisplayDatapad", vec![E::Invalid]),
        ],
    );
    let events = run(&mut w, 60);
    let got = shown(&events);
    let [(_, PresentationChange::Datapad { item, text })] = &got[..] else {
        panic!("one datapad: {got:?}");
    };
    assert!(w.item_view(*item).is_some_and(|v| v.tag == "PAD"));
    assert!(text.identified);
    assert_eq!((text.name_ref, text.description_ref), (Some(11), Some(13)));
    assert_eq!((&text.name, &text.description), (&None, &None));
    assert_eq!(w.presentation_stats().count("ignored_datapad_no_item"), 2);
    clean(&w);
}

// ---- EnableRendering ---------------------------------------------------------------

fn render(who: E, on: i32) -> St {
    d("EnableRendering", vec![who, E::I(on)])
}

#[test]
fn a_hidden_object_is_only_not_drawn_until_it_is_shown_again() {
    let mut m = combat_common::module();
    with_load(
        &mut m,
        vec![
            render(tag("SYN_CREATURE"), 0),
            render(tag("SYN_CREATURE"), 0),
            render(tag("SYN_DOOR"), 1),
            render(E::Invalid, 0),
            as_object(
                tag("SYN_CREATURE"),
                vec![d(
                    "ActionMoveToObject",
                    vec![tag("SYN_DOOR"), E::I(1), E::F(1.0)],
                )],
            ),
            after(
                2.0,
                vec![as_object(tag("SYN_CREATURE"), vec![render(E::SelfObj, 1)])],
            ),
        ],
    );
    let mut w = combat_common::load(&m, 1);
    let id = combat_common::creature();
    let from = at(&w, id);
    let change = |shown| PresentationChange::Rendering { entity: id, shown };
    let events = run(&mut w, 30);
    let got: Vec<_> = shown(&events).into_iter().map(|(_, c)| c).collect();
    assert_eq!(got, [change(false)], "once, and only for a change");
    assert_eq!(w.snapshot().presentation.hidden, [id]);
    assert!(!w.object_rendered(id));
    assert_ne!(at(&w, id), from, "it goes on with what it does");
    assert_eq!(
        w.presentation_stats().count("ignored_rendering_no_object"),
        1
    );
    // Hidden in a save, and the delayed call shows it in the restored world.
    let mut w = saved(&w, &m);
    assert_eq!(w.snapshot().presentation.hidden, [id]);
    let events = run(&mut w, 120);
    assert!(shown(&events).iter().any(|(_, c)| *c == change(true)));
    assert!(w.snapshot().presentation.hidden.is_empty());
    assert!(w.object_rendered(id));
    clean(&w);
}

#[test]
fn a_creature_whose_template_says_so_starts_undrawn_until_a_script_shows_it() {
    let mut m = combat_common::module();
    m.set("syn_c.utc", "WillNotRender", Value::Byte(1));
    with_load(
        &mut m,
        vec![after(
            1.0,
            vec![as_object(tag("SYN_CREATURE"), vec![render(E::SelfObj, 1)])],
        )],
    );
    let mut w = combat_common::load(&m, 1);
    let id = combat_common::creature();
    assert_eq!(w.snapshot().presentation.hidden, [id], "from the first");
    assert_eq!(saved(&w, &m).snapshot().presentation.hidden, [id]);
    let events = run(&mut w, 90);
    let want = PresentationChange::Rendering {
        entity: id,
        shown: true,
    };
    assert!(shown(&events).iter().any(|(_, c)| *c == want));
    assert!(w.object_rendered(id));
    assert!(saved(&w, &m).object_rendered(id), "not hidden by a load");
    clean(&w);
}

#[test]
fn a_hidden_object_that_is_destroyed_leaves_no_fading_copy() {
    let fades = |hide: bool| {
        let mut m = TestModule::new();
        let mut body = vec![d(
            "DestroyObject",
            vec![tag("SYN_CREATURE"), E::F(0.0), E::I(0)],
        )];
        if hide {
            body.push(render(tag("SYN_CREATURE"), 0));
        }
        let mut w = load(&mut m, body);
        shown(&run(&mut w, 10))
            .iter()
            .any(|(_, c)| matches!(c, PresentationChange::FadeOut { .. }))
    };
    assert!(fades(false));
    assert!(!fades(true));
}

#[test]
fn a_hidden_object_stays_hidden_in_its_area_and_a_member_and_the_player_take_it_along() {
    let mut a = transition_common::module_a();
    for (tag, at) in [B, C, D] {
        add_creature(&mut a, tag, at);
    }
    catalogue(&mut a);
    a.with_k2_nss();
    let b = transition_common::module_b();
    let mut w = transition_common::world(&a, &b);
    run(&mut w, 2);
    let (bee, dee, me) = (by_tag(&w, B.0), by_tag(&w, D.0), w.player().unwrap());
    w.party_add_member(2, dee).unwrap();
    for id in [bee, dee, me] {
        assert!(w.set_object_rendered(id, false));
        assert!(!w.set_object_rendered(id, false), "already hidden");
    }
    w.force_transition(MOD_B, WP_B_IN);
    run(&mut w, 2);
    assert_eq!(w.module_name(), Some(MOD_B));
    let mut party = w.control().party().to_vec();
    party.sort_unstable();
    assert_eq!(party.len(), 2);
    assert_eq!(w.snapshot().presentation.hidden, party);
    // Shown there, they are shown on the way back; what stayed is as it was.
    for id in party {
        assert!(w.set_object_rendered(id, true));
    }
    w.force_transition(MOD_A, "");
    run(&mut w, 2);
    assert_eq!(w.module_name(), Some(MOD_A));
    assert_eq!(w.snapshot().presentation.hidden, [by_tag(&w, B.0)]);
}

#[test]
fn a_companion_hidden_as_a_scene_takes_them_away_is_drawn_when_they_are_made_again() {
    let mut m = TestModule::new();
    for (tag, at) in [B, C, D] {
        add_creature(&mut m, tag, at);
    }
    catalogue(&mut m);
    let mut w = load(
        &mut m,
        vec![
            d("AddPartyMember", vec![E::I(2), tag(D.0)]),
            // The scene's order: out of the party, destroyed, hidden.
            d("RemovePartyMember", vec![E::I(2)]),
            d("DestroyObject", vec![tag(D.0), E::F(0.0), E::I(1)]),
            render(tag(D.0), 0),
            after(
                1.0,
                vec![d(
                    "SpawnAvailableNPC",
                    vec![E::I(2), call("GetLocation", vec![pc()])],
                )],
            ),
        ],
    );
    let first = by_tag(&w, D.0);
    run(&mut w, 30);
    assert!(!w.contains(first));
    assert_eq!(w.presentation_stats().count("rendering_off"), 1);
    run(&mut w, 60);
    let again = by_tag(&w, D.0);
    assert_ne!(again, first);
    assert!(w.object_rendered(again));
    clean(&w);
}

// ---- the sound object ---------------------------------------------------------------

#[test]
fn a_sound_object_is_placed_and_what_it_plays_starts_there() {
    let mut m = TestModule::new();
    let mut g = Gff::new(FileType(*b"UTS "));
    g.root.id = u32::MAX;
    g.root.push("Tag", Value::ExoString("SYN_SOUND".into()));
    m.file("syn_s.uts", g.to_bytes().expect("uts"));
    let mut w = load(
        &mut m,
        vec![
            d(
                "SoundObjectSetPosition",
                vec![tag("SYN_SOUND"), E::V(3.5, 1.25, 7.0)],
            ),
            d("SoundObjectPlay", vec![tag("SYN_SOUND")]),
            // Not a sound object, not a number.
            d(
                "SoundObjectSetPosition",
                vec![tag("SYN_DOOR"), E::V(1.0, 1.0, 0.0)],
            ),
            d(
                "SoundObjectSetPosition",
                vec![tag("SYN_SOUND"), E::V(f32::NAN, 1.0, 0.0)],
            ),
        ],
    );
    let id = by_tag(&w, "SYN_SOUND");
    let door = at(&w, by_tag(&w, "SYN_DOOR"));
    let events = run(&mut w, 2);
    // Exactly as given: nothing puts it on the ground.
    let there = Position::new(3_500, 1_250, 7_000);
    let sound = |cue| PresentationChange::Sound { entity: id, cue };
    let got: Vec<_> = shown(&events).into_iter().map(|(_, c)| c).collect();
    assert_eq!(
        got,
        [
            sound(SoundCue::Position { position: there }),
            sound(SoundCue::Play)
        ]
    );
    assert_eq!(at(&w, id), there);
    assert_eq!(at(&w, by_tag(&w, "SYN_DOOR")), door);
    let stats = w.presentation_stats();
    assert_eq!(stats.count("ignored_sound_not_a_sound_object"), 1);
    assert_eq!(stats.count("ignored_sound_position_not_finite"), 1);
    assert_eq!(at(&saved(&w, &m), id), there);
    clean(&w);
}

// ---- the door, the message and the songs ----------------------------------------------

#[test]
fn the_second_games_door_hack_closes_an_open_door_at_once_and_after_a_delay() {
    let mut m = TestModule::new();
    m.set("syn_d.utd", "OpenState", Value::Byte(1));
    m.k2_script("k2_closed", vec![d("PrintString", vec![s("closed")])]);
    m.hook("syn_d.utd", "OnClosed", "k2_closed");
    let close = || d("YavinHackDoorClose", vec![tag("SYN_DOOR")]);
    let mut w = load(&mut m, vec![after(1.0, vec![close()])]);
    let door = by_tag(&w, "SYN_DOOR");
    assert_eq!(
        w.snapshot().entities[door.index as usize].kind,
        EntityKind::Door
    );
    let open = |w: &World| w.interactable(door).unwrap().open;
    run(&mut w, 30);
    assert!(open(&w));
    run(&mut w, 60);
    assert!(!open(&w));
    assert_eq!(logged(&w), ["closed"], "with its OnClosed script");
    clean(&w);
    let mut w = load(&mut m, vec![close()]);
    run(&mut w, 3);
    assert!(!open(&w));
    // Closed again: nothing.
    assert!(w.force_script(w.tick().0 + 1, "k2_load", ScriptObject::Module));
    run(&mut w, 3);
    assert_eq!(logged(&w), ["closed"]);
}

fn logged(w: &World) -> Vec<&str> {
    let log = &w.scripts().unwrap().log;
    log.iter().map(|(_, text)| text.as_str()).collect()
}

#[test]
fn a_message_to_the_player_waits_for_the_message_log_and_is_no_event() {
    let mut m = TestModule::new();
    let mut w = load(
        &mut m,
        vec![
            d("SendMessageToPC", vec![pc(), s("syn counter 3")]),
            d("SendMessageToPC", vec![pc(), s("")]),
        ],
    );
    let events = run(&mut w, 3);
    assert_eq!(logged(&w), ["syn counter 3", ""]);
    assert_eq!(w.take_player_messages(), ["syn counter 3"], "no blank line");
    assert!(w.take_player_messages().is_empty(), "taken once");
    assert!(shown(&events).is_empty());
    assert_eq!(w.presentation_stats().count("message_to_pc_logged"), 2);
    clean(&w);
}

#[test]
fn unlocking_the_songs_is_counted_and_does_nothing() {
    let mut m = TestModule::new();
    let mut w = load(&mut m, vec![d("UnlockAllSongs", vec![])]);
    let events = run(&mut w, 3);
    assert!(shown(&events).is_empty());
    let counts = &w.party().stats().routine_defaults;
    assert_eq!(counts.get("UnlockAllSongs"), Some(&1));
    clean(&w);
}

/// One that came near rests until its object is three metres farther off.
#[test]
fn a_follower_that_came_near_rests_until_its_object_is_three_metres_farther_off() {
    let m = follow_module();
    let mut w = m.load(ScriptMode::Strict).world;
    let (me, who) = (by_tag(&w, D.0), w.player().unwrap());
    run(&mut w, 300);
    let stood = at(&w, me);
    assert!(!moving(&w, me), "came near");
    // So far from the follower, towards the middle of the room.
    let off = |mm: i64| {
        let each = mm * 707 / 1_000;
        cotoroid_protocol::Position::new(stood.x_mm + each, stood.y_mm + each, stood.z_mm)
    };
    assert!(w.test_set_position(who, off(2_500)));
    run(&mut w, 20);
    assert_eq!(at(&w, me), stood, "a little way off it rests");
    // The script sends the player to the door at 6 s.
    run(&mut w, 60);
    assert!(ground(stood, at(&w, who)) > 4_000);
    assert_ne!(at(&w, me), stood, "farther off it goes after");
}
