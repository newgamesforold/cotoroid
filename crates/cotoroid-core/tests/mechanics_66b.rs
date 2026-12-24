// SPDX-License-Identifier: GPL-3.0-or-later

//! Party and faction state (`specs/party.md` section 14,
//! ADR-0031 amendment 18). The 24 routines through assembled scripts on the
//! synthetic module, the new saved state through a save and restore, and the
//! bytes of a world that never meets the new state. Nothing here comes from
//! game content.

use crate::perception_common;
use crate::scripts_common;

use cotoroid_core::world_save::without_debug;
use cotoroid_core::world_save::{
    RestoreContext, SaveInfo, restore_world, save_world, snapshot_hash,
};
use cotoroid_core::{Hostility, World, hostility};
use cotoroid_protocol::{CoreCommand, CoreEvent, EntityId};
use cotoroid_save::native::NativeSave;

use perception_common::{PLAYER, add_creature, by_tag, load, module, obj, pc, run};
use scripts_common::{E, St, TestModule, act, call, d};

const B: &str = "SYN_B";
const C: &str = "SYN_C3";
const A: &str = "SYN_A";

/// B (faction 2), C (3), A (1) and A2 (1) beside the synthetic module.
fn fixture() -> TestModule {
    let mut m = module();
    add_creature(&mut m, "syn_a", A, (1.5, 0.5, 0.0), 1, None);
    add_creature(&mut m, "syn_b", B, (0.5, 2.5, 0.0), 2, None);
    add_creature(&mut m, "syn_c3", C, (2.5, 0.5, 0.0), 3, None);
    add_creature(&mut m, "syn_a2", "SYN_A2", (1.5, 3.5, 0.0), 1, None);
    m
}

/// `SetLocalNumber(GetModule(), k, e)`: records a result.
fn set(k: i32, e: E) -> St {
    d(
        "SetLocalNumber",
        vec![call("GetModule", vec![]), E::I(k), e],
    )
}

fn numbers(w: &World) -> Vec<i8> {
    let st = w.scripts().expect("scripts on");
    (0..8u8)
        .map(|i| st.module.locals.numbers.get(&i).copied().unwrap_or(0))
        .collect()
}

/// Runs `body` at module load on `m`; the world after `ticks` ticks.
fn run_script(m: &mut TestModule, body: Vec<St>, ticks: u64) -> World {
    m.script("t_66b", body);
    m.on_module_load("t_66b");
    let mut w = load(m).world;
    run(&mut w, ticks);
    w
}

fn id(w: &World, tag: &str) -> EntityId {
    by_tag(w, tag)
}

fn actions_of(w: &World, e: EntityId) -> usize {
    w.scripts()
        .and_then(|s| s.objects.get(&e))
        .map_or(0, |o| o.actions.len())
}

// ---- party ------------------------------------------------------------------------

#[test]
fn party_routines_add_remove_switch_and_save_state() {
    let mut m = fixture();
    let w = run_script(
        &mut m,
        vec![
            d("AddAvailableNPCByObject", vec![E::I(2), obj(B)]),
            d("SaveNPCState", vec![E::I(2)]),
            // A slot the table lacks: counted, nothing else happens.
            d("SaveNPCState", vec![E::I(9)]),
            // No such slot (a non-member switches: the next test).
            set(0, call("SwitchPlayerCharacter", vec![E::I(9)])),
            d("AddToParty", vec![obj(B), pc()]),
            set(1, call("IsObjectPartyMember", vec![obj(B)])),
            set(2, call("SwitchPlayerCharacter", vec![E::I(2)])),
            set(
                3,
                call(
                    "GetIsPC",
                    vec![call("GetPartyMemberByIndex", vec![E::I(0)])],
                ),
            ),
            set(4, call("SwitchPlayerCharacter", vec![E::I(-1)])),
            set(
                5,
                call(
                    "GetIsPC",
                    vec![call("GetPartyMemberByIndex", vec![E::I(0)])],
                ),
            ),
            d("RemoveFromParty", vec![obj(B)]),
            set(6, call("IsObjectPartyMember", vec![obj(B)])),
            set(7, call("GetIsObjectValid", vec![call("GetNextPC", vec![])])),
        ],
        3,
    );
    // Index 3: the companion leads, so GetIsPC is true for it.
    assert_eq!(numbers(&w), [0, 1, 1, 1, 1, 1, 0, 0]);
    assert!(w.party().slot(2).expect("slot").state_saved);
    assert!(w.party().slot(9).is_none());
}

#[test]
fn add_to_party_takes_the_lowest_free_id_and_needs_a_member_leader() {
    let mut m = fixture();
    let w = run_script(
        &mut m,
        vec![
            // The leader argument is no member: refused.
            d("AddToParty", vec![obj(B), obj(C)]),
            set(0, call("IsObjectPartyMember", vec![obj(B)])),
            d("AddToParty", vec![obj(B), pc()]),
            set(1, call("IsObjectPartyMember", vec![obj(B)])),
            // The player is never taken out by RemoveFromParty.
            d("RemoveFromParty", vec![pc()]),
            set(2, call("IsObjectPartyMember", vec![pc()])),
        ],
        3,
    );
    assert_eq!(&numbers(&w)[..3], [0, 1, 1]);
    assert_eq!(w.party().npc_of(id(&w, B)), Some(0));
}

#[test]
fn a_switch_asked_during_a_scene_waits_for_its_end_and_can_be_cancelled() {
    let mut m = fixture();
    m.script(
        "t_66b",
        vec![
            d("AddPartyMember", vec![E::I(2), obj(B)]),
            d(
                "ShowPartySelectionGUI",
                vec![scripts_common::s(""), E::I(-1), E::I(-1)],
            ),
        ],
    );
    m.on_module_load("t_66b");
    let mut w = load(&m).world;
    run(&mut w, 3);
    let b = id(&w, B);
    assert!(
        !matches!(w.control().context(), cotoroid_protocol::PlayContext::World),
        "the party screen is open"
    );
    // The player leads; asking for B waits.
    assert!(w.party_switch_character(2));
    assert_eq!(w.party_member_by_index(0), Some(PLAYER));
    assert!(w.party_cancel_pending_switch());
    assert!(!w.party_cancel_pending_switch(), "nothing left to cancel");
    // Ask again and let the screen close: the switch is applied.
    assert!(w.party_switch_character(2));
    let events = w
        .step(&[scripts_common_cmd(1, CoreCommand::CancelPartySelection)])
        .0;
    assert!(
        events
            .iter()
            .any(|e| matches!(e, CoreEvent::PartySelectionClosed { .. }))
    );
    run(&mut w, 2);
    assert_eq!(w.party_member_by_index(0), Some(b));
}

fn scripts_common_cmd(id: u64, body: CoreCommand) -> cotoroid_core::Command {
    cotoroid_core::Command::new(cotoroid_core::CommandId(id), body)
}

// ---- factions ---------------------------------------------------------------------

#[test]
fn change_faction_by_faction_moves_a_group_and_keeps_its_actions() {
    let mut m = fixture();
    let w = run_script(
        &mut m,
        vec![
            d(
                "AssignCommand",
                vec![obj(A), act(vec![d("ActionWait", vec![E::F(30.0)])])],
            ),
            d("ChangeFactionByFaction", vec![E::I(1), E::I(2)]),
        ],
        3,
    );
    let (a, a2) = (id(&w, A), id(&w, "SYN_A2"));
    assert_eq!((w.faction_of(a), w.faction_of(a2)), (Some(2), Some(2)));
    assert_eq!(hostility(&w, PLAYER, a), Hostility::Friendly);
    assert_eq!(w.faction_of(id(&w, B)), Some(2), "others are untouched");
    assert_eq!(w.faction_of(PLAYER), Some(0), "the player never moves");
    assert_eq!(actions_of(&w, a), 1, "a plain change clears no action");
}

#[test]
fn surrender_by_faction_moves_the_group_and_clears_its_actions() {
    let mut m = fixture();
    let w = run_script(
        &mut m,
        vec![
            d(
                "AssignCommand",
                vec![obj(A), act(vec![d("ActionWait", vec![E::F(30.0)])])],
            ),
            // After the queued wait has started.
            d(
                "DelayCommand",
                vec![
                    E::F(0.5),
                    act(vec![d("SurrenderByFaction", vec![E::I(1), E::I(2)])]),
                ],
            ),
        ],
        60,
    );
    let a = id(&w, A);
    assert_eq!(w.faction_of(a), Some(2));
    assert_eq!(actions_of(&w, a), 0);
    // A faction nobody belongs to changes nothing.
    let mut m = fixture();
    let w = run_script(
        &mut m,
        vec![d("SurrenderByFaction", vec![E::I(9), E::I(2)])],
        3,
    );
    assert_eq!(w.faction_of(id(&w, A)), Some(1));
}

#[test]
fn action_surrender_to_enemies_runs_at_the_front_of_the_queue() {
    let mut m = fixture();
    let w = run_script(
        &mut m,
        vec![d(
            "AssignCommand",
            vec![obj(B), act(vec![d("ActionSurrenderToEnemies", vec![])])],
        )],
        4,
    );
    // The same result as `SurrenderToEnemies` (tests/factions.rs): the
    // enemies of B in reach are neutral with it, and the table is untouched
    // (ADR-0012 amendment 14).
    assert!(w.factions().adjustments().is_empty());
    assert_eq!(hostility(&w, id(&w, C), id(&w, B)), Hostility::Neutral);
}

#[test]
fn surrender_retain_buffs_surrenders_the_caller_at_once() {
    let mut m = fixture();
    let w = run_script(
        &mut m,
        vec![d(
            "AssignCommand",
            vec![obj(B), act(vec![d("SurrenderRetainBuffs", vec![])])],
        )],
        4,
    );
    assert!(w.factions().adjustments().is_empty());
    assert_eq!(hostility(&w, id(&w, C), id(&w, B)), Hostility::Neutral);
}

// ---- map pins and encounters --------------------------------------------------------

#[test]
fn encounter_active_is_kept_and_defaults_to_active() {
    let mut m = fixture();
    let w = run_script(
        &mut m,
        vec![
            set(0, call("GetEncounterActive", vec![obj("SYN_ENC")])),
            d("SetEncounterActive", vec![E::I(0), obj("SYN_ENC")]),
            set(1, call("GetEncounterActive", vec![obj("SYN_ENC")])),
            d(
                "AssignCommand",
                vec![
                    obj("SYN_ENC"),
                    act(vec![d("SetEncounterActive", vec![E::I(1)])]),
                ],
            ),
            // Not an encounter: 0.
            set(2, call("GetEncounterActive", vec![obj(B)])),
        ],
        3,
    );
    let n = numbers(&w);
    assert_eq!((n[0], n[1], n[2]), (1, 0, 0));
    // The block ran later with the encounter as self: active again.
    let enc = id(&w, "SYN_ENC");
    let o = w.scripts().expect("on").objects.get(&enc).expect("state");
    assert!(!o.encounter_inactive);
}

#[test]
fn an_inactive_encounter_fires_no_enter_event() {
    let enter = |inactive: bool| {
        let mut m = fixture();
        let mut body = vec![];
        if inactive {
            body.push(d("SetEncounterActive", vec![E::I(0), obj("SYN_ENC")]));
        }
        // The creature steps into the encounter's polygon.
        body.push(d(
            "AssignCommand",
            vec![
                obj(B),
                act(vec![d("JumpToObject", vec![obj("SYN_ENC"), E::I(1)])]),
            ],
        ));
        m.script("t_66b", body);
        m.on_module_load("t_66b");
        let mut w = load(&m).world;
        let enc = id(&w, "SYN_ENC");
        run(&mut w, 6)
            .into_iter()
            .filter(|e| matches!(e, CoreEvent::TriggerEntered { trigger, .. } if *trigger == enc))
            .count()
    };
    assert!(
        enter(false) >= 1,
        "an active encounter notices the creature"
    );
    assert_eq!(enter(true), 0, "an inactive one is silent");
}

#[test]
fn map_pins_are_kept_on_a_waypoint_and_other_objects_are_ignored() {
    let mut m = fixture();
    let w = run_script(
        &mut m,
        vec![
            d("SetMapPinEnabled", vec![obj("SYN_WP"), E::I(1)]),
            d("SetMapPinEnabled", vec![obj(B), E::I(1)]),
        ],
        3,
    );
    let wp = id(&w, "SYN_WP");
    let st = w.scripts().expect("on");
    assert_eq!(
        st.objects.get(&wp).and_then(|o| o.map_pin_enabled),
        Some(true)
    );
    assert_eq!(
        st.objects.get(&id(&w, B)).and_then(|o| o.map_pin_enabled),
        None
    );
}

// ---- small routines -----------------------------------------------------------------

#[test]
fn object_type_appearance_and_size_queries() {
    let mut m = fixture();
    let w = run_script(
        &mut m,
        vec![
            set(0, call("GetObjectType", vec![obj(B)])),
            set(1, call("GetObjectType", vec![obj("SYN_DOOR")])),
            set(2, call("GetObjectType", vec![obj("SYN_PLC")])),
            set(3, call("GetObjectType", vec![obj("SYN_WP")])),
            set(4, call("GetObjectType", vec![obj("SYN_TRIG")])),
            set(5, call("GetObjectType", vec![E::Invalid])),
            set(6, call("GetAppearanceType", vec![obj("SYN_DOOR")])),
            set(7, call("GetCreatureSize", vec![obj("SYN_DOOR")])),
        ],
        3,
    );
    let n = numbers(&w);
    assert_eq!(&n[..5], [1, 8, 64, 32, 4]);
    assert_eq!(n[5], -1);
    assert_eq!((n[6], n[7]), (0, 0), "a door has no appearance or size");
}

#[test]
fn creature_appearance_matches_the_sheet() {
    let mut m = fixture();
    let w = run_script(
        &mut m,
        vec![set(0, call("GetAppearanceType", vec![obj(B)]))],
        3,
    );
    let sheet_row = w.sheet(id(&w, B)).expect("sheet").appearance;
    assert_eq!(i32::from(numbers(&w)[0]), sheet_row);
}

#[test]
fn defaults_poison_immunity_blocking_and_dialog_state() {
    let mut m = fixture();
    let w = run_script(
        &mut m,
        vec![
            set(0, call("GetIsPoisoned", vec![obj(B)])),
            set(1, call("GetIsImmune", vec![obj(B), E::I(2)])),
            d("ResetDialogState", vec![]),
            set(
                2,
                call("GetIsObjectValid", vec![call("GetBlockingDoor", vec![])]),
            ),
            set(
                3,
                call(
                    "GetIsObjectValid",
                    vec![call("GetBlockingCreature", vec![obj(B)])],
                ),
            ),
        ],
        3,
    );
    assert_eq!(&numbers(&w)[..4], [0, 0, 0, 0]);
}

#[test]
fn action_lock_object_locks_a_door_when_it_runs_and_do_door_action_queues_an_open() {
    let mut m = fixture();
    let w = run_script(
        &mut m,
        vec![
            d("SetLocked", vec![obj("SYN_DOOR"), E::I(0)]),
            d(
                "AssignCommand",
                vec![
                    obj(B),
                    act(vec![d("ActionLockObject", vec![obj("SYN_DOOR")])]),
                ],
            ),
        ],
        4,
    );
    let door = id(&w, "SYN_DOOR");
    assert!(w.is_locked(door));
    // A queued open is an interaction on the caller's queue.
    let mut m = fixture();
    let w = run_script(
        &mut m,
        vec![
            d("SetLocked", vec![obj("SYN_DOOR"), E::I(0)]),
            d(
                "AssignCommand",
                vec![
                    obj(B),
                    act(vec![d("DoDoorAction", vec![obj("SYN_DOOR"), E::I(0)])]),
                ],
            ),
        ],
        1,
    );
    assert!(actions_of(&w, id(&w, B)) >= 1 || w.interactable(id(&w, "SYN_DOOR")).is_some());
}

/// A door told to lock itself is locked in KotOR I (provisional) and
/// stays as it was in KotOR II (original saves); a creature locks it in both.
#[test]
fn a_door_that_locks_itself_stays_unlocked_in_kotor_ii() {
    use cotoroid_resources::GameId;
    let locked_by = |game: GameId, actor: &str| {
        let mut m = fixture();
        m.script(
            "t_66b",
            vec![
                d("SetLocked", vec![obj("SYN_DOOR"), E::I(0)]),
                d(
                    "AssignCommand",
                    vec![
                        obj(actor),
                        act(vec![d("ActionLockObject", vec![obj("SYN_DOOR")])]),
                    ],
                ),
            ],
        );
        m.on_module_load("t_66b");
        let mut w = load(&m).world;
        w.set_game_for_test(game);
        run(&mut w, 4);
        w.is_locked(id(&w, "SYN_DOOR"))
    };
    assert!(locked_by(GameId::K1, "SYN_DOOR"));
    assert!(!locked_by(GameId::K2, "SYN_DOOR"));
    assert!(locked_by(GameId::K1, B));
    assert!(locked_by(GameId::K2, B));
}

#[test]
fn action_bark_string_is_an_event_when_it_runs() {
    let mut m = fixture();
    m.script(
        "t_66b",
        vec![d(
            "AssignCommand",
            vec![obj(B), act(vec![d("ActionBarkString", vec![E::I(1234)])])],
        )],
    );
    m.on_module_load("t_66b");
    let mut w = load(&m).world;
    run(&mut w, 4);
    assert_eq!(w.presentation_stats().count("bark"), 1);
}

// ---- save and restore -----------------------------------------------------------------

fn info() -> SaveInfo {
    SaveInfo {
        profile: "synthetic".into(),
        origin: cotoroid_core::world_save::RunOrigin::tool("start content"),
        driver: None,
        mod_set: None,
    }
}

fn bytes_of(w: &World) -> Vec<u8> {
    save_world(w, &info())
        .expect("saves")
        .to_bytes()
        .expect("writes")
}

fn restore(m: &TestModule, bytes: &[u8]) -> World {
    let save = NativeSave::parse(bytes).expect("parses");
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
    .expect("restores")
    .world
}

fn contains(hay: &[u8], needle: &str) -> bool {
    // ADR-0060: the file stores a zstd frame; search the payload.
    let payload = NativeSave::parse(hay).map_or_else(|_| hay.to_vec(), |s| s.payload);
    let hay = &payload[..];
    let n = needle.as_bytes();
    hay.windows(n.len()).any(|w| w == n)
}

const NEW_NAMES: [&str; 5] = [
    "state_saved",
    "pending_switch",
    "encounter_inactive",
    "map_pin_enabled",
    "last_door",
];

#[test]
fn a_world_that_never_meets_the_new_state_saves_none_of_its_fields() {
    let mut m = fixture();
    let mut w = run_script(
        &mut m,
        vec![
            d("AddPartyMember", vec![E::I(2), obj(B)]),
            d("SurrenderToEnemies", vec![]),
        ],
        6,
    );
    run(&mut w, 30);
    let bytes = bytes_of(&w);
    for n in NEW_NAMES {
        assert!(!contains(&bytes, n), "{n} in a world that never used it");
    }
    assert!(!contains(&bytes, "Quick"));
    assert!(!contains(&bytes, "last_creature"));
    // And it restores to the bytes it was read from.
    assert_eq!(
        without_debug(&bytes_of(&restore(&m, &bytes))),
        without_debug(&bytes)
    );
}

#[test]
fn the_new_state_survives_a_save_and_the_restored_world_runs_on_identically() {
    let mut m = fixture();
    m.script(
        "t_66b",
        vec![
            d("AddAvailableNPCByObject", vec![E::I(2), obj(B)]),
            d("AddPartyMember", vec![E::I(2), obj(B)]),
            d("SaveNPCState", vec![E::I(2)]),
            d("SetEncounterActive", vec![E::I(0), obj("SYN_ENC")]),
            d("SetMapPinEnabled", vec![obj("SYN_WP"), E::I(1)]),
            d(
                "AssignCommand",
                vec![
                    obj(C),
                    act(vec![
                        d("ActionWait", vec![E::F(30.0)]),
                        d("ActionBarkString", vec![E::I(77)]),
                    ]),
                ],
            ),
            d(
                "ShowPartySelectionGUI",
                vec![scripts_common::s(""), E::I(-1), E::I(-1)],
            ),
        ],
    );
    m.on_module_load("t_66b");
    let mut w = load(&m).world;
    run(&mut w, 3);
    // A switch asked while the party screen is open waits.
    assert!(w.party_switch_character(2));
    let bytes = bytes_of(&w);
    for n in NEW_NAMES.iter().take(4) {
        assert!(contains(&bytes, n), "{n} is saved");
    }
    assert!(contains(&bytes, "Quick"));

    let mut r = restore(&m, &bytes);
    assert_eq!(
        without_debug(&bytes_of(&r)),
        without_debug(&bytes),
        "the restored world re-encodes the same"
    );
    assert!(r.party().slot(2).expect("slot").state_saved);
    let enc = id(&r, "SYN_ENC");
    assert!(
        r.scripts()
            .expect("on")
            .objects
            .get(&enc)
            .expect("state")
            .encounter_inactive
    );
    // Both worlds close the screen, apply the waiting switch and run on.
    let cancel = [scripts_common_cmd(1, CoreCommand::CancelPartySelection)];
    let tail = |w: &mut World| {
        let mut ev = w.step(&cancel).0;
        for _ in 0..40 {
            ev.extend(w.step(&[]).0);
        }
        ev
    };
    let (e1, e2) = (tail(&mut w), tail(&mut r));
    assert_eq!(e1, e2, "the same events after the restore");
    assert_eq!(
        snapshot_hash(&w).expect("hash"),
        snapshot_hash(&r).expect("hash")
    );
    assert_eq!(w.party_member_by_index(0), r.party_member_by_index(0));
    assert_eq!(w.party_member_by_index(0), Some(id(&w, B)));
}

/// ADR-0027 amendment 15: a switch to an available NPC that is no member
/// gives it control alone, as the player character; `-1` gives the party
/// back, and the switched state goes through a save.
#[test]
fn a_switch_to_an_npc_that_is_no_member_plays_it_alone_until_minus_one() {
    let mut m = fixture();
    let mut w = run_script(
        &mut m,
        vec![
            d("AddAvailableNPCByObject", vec![E::I(2), obj(B)]),
            d("AddPartyMember", vec![E::I(3), obj(C)]),
        ],
        6,
    );
    let (b, c) = (id(&w, B), id(&w, C));
    assert!(!w.control().in_party(b));
    assert!(w.party_switch_character(2));
    assert_eq!(w.player(), Some(b), "GetFirstPC follows the switch");
    assert_eq!(w.control().party(), [b]);
    assert_eq!(w.control().leader(), Some(b));
    run(&mut w, 1);
    let bytes = bytes_of(&w);
    assert!(contains(&bytes, "switched"));
    let r = restore(&m, &bytes);
    assert_eq!(r.player(), Some(b));
    assert_eq!(without_debug(&bytes_of(&r)), without_debug(&bytes));

    assert!(w.party_switch_character(-1));
    run(&mut w, 1);
    assert_eq!(w.player(), Some(PLAYER));
    assert_eq!(w.control().party(), [PLAYER, c]);
    assert_eq!(w.control().leader(), Some(PLAYER));
    assert!(!contains(&bytes_of(&w), "switched"));
}

// ---- surrender strips effects -----------------------------------------------------

/// Loads the fixture with a permanent effect of `kind` on each of `who` (with the
/// creator named), runs a script that surrenders `caller` and returns the
/// world.
fn surrender_with_effects(
    form: &'static str,
    kind: cotoroid_core::EffectKind,
    caller: &str,
    who: &[(&str, Option<&str>)],
) -> (World, Vec<EntityId>) {
    let mut m = fixture();
    m.script(
        "t_strip",
        vec![d(
            "AssignCommand",
            vec![obj(caller), act(vec![d(form, vec![])])],
        )],
    );
    m.on_module_load("t_strip");
    let mut w = load(&m).world;
    let ids: Vec<EntityId> = who
        .iter()
        .map(|(tag, creator)| {
            let e = id(&w, tag);
            let creator = creator.map(|c| id(&w, c));
            w.test_apply_effect(
                e,
                kind,
                cotoroid_protocol::EffectDuration::Permanent,
                0,
                creator,
            );
            e
        })
        .collect();
    run(&mut w, 4);
    (w, ids)
}

#[test]
fn surrender_to_enemies_strips_the_effects_of_the_caller_and_of_those_in_reach() {
    // A disguise outlives death, not a surrender.
    for kind in [
        cotoroid_core::EffectKind::AssuredDeflection { returns: 1 },
        cotoroid_core::EffectKind::Disguise { appearance: 0 },
    ] {
        let (w, ids) = surrender_with_effects(
            "SurrenderToEnemies",
            kind,
            A,
            &[(A, Some(A)), (C, None), ("SYN_A2", None)],
        );
        for e in ids {
            assert!(w.effects_of(e).is_empty(), "{e:?} keeps {kind:?}");
        }
    }
}

#[test]
fn surrender_retain_buffs_spares_what_the_caller_applied_itself() {
    let (w, ids) = surrender_with_effects(
        "SurrenderRetainBuffs",
        cotoroid_core::EffectKind::AssuredDeflection { returns: 1 },
        A,
        &[(A, Some(A)), (A, None), (C, Some(A)), (C, None)],
    );
    // Own effects stay (on the caller and on the neighbour); the others go.
    assert_eq!(w.effects_of(ids[0]).len(), 1, "the caller's own buff stays");
    assert_eq!(
        w.effects_of(ids[2]).len(),
        1,
        "so does the one on a neighbour"
    );
}
