// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! The plain routines of KotOR II (K2ROUTINES, `plain_routines.rs`) on the
//! synthetic combat module with the synthetic rules tables: the routines
//! whose behaviour `nwscript.nss` states and the core already has the
//! machinery for. Scripts are compiled against the synthetic `nwscript.nss`
//! with those routines declared last (`k2_common`). Tests that pin a
//! provisional choice say so. No game content.

use crate::combat_common;
use crate::k2_common::K2Module;
use crate::scripts_common::{E, St, TestModule, act, call, d, s, tag};
use crate::transition_common;

use cotoroid_core::items::{Item, ItemLocation};
use cotoroid_core::world_save::{RestoreContext, SaveInfo, restore_world, save_world};
use cotoroid_core::{ItemProp, World};
use cotoroid_formats::gff::{LocString, LocSubstring, Struct, Value};
use cotoroid_formats::twoda::TwoDa;
use cotoroid_protocol::{CoreCommand, Difficulty, Facing, Gait};
use cotoroid_save::native::NativeSave;

use combat_common::{cmd, creature, door, idle, num, player};

// ---- helpers --------------------------------------------------------------------

/// The combat module with the global numbers `n0`..`n9`, the string
/// `syn_text` and the K2 declarations.
fn base() -> TestModule {
    let mut m = combat_common::module();
    let mut cat = TwoDa::new(vec!["name".into(), "type".into()]);
    for i in 0..10 {
        cat.push_row(vec![Some(format!("n{i}")), Some("Number".into())]);
    }
    cat.push_row(vec![Some("syn_text".into()), Some("String".into())]);
    m.file("globalcat.2da", cat.to_binary().expect("2da"));
    m.with_k2_nss();
    m
}

/// `body` as the module-load script.
fn on_load(m: &mut TestModule, body: Vec<St>) {
    m.k2_script("k2_load", body);
    m.on_module_load("k2_load");
}

/// `body` one second after the module loads.
fn after_a_second(m: &mut TestModule, body: Vec<St>) {
    on_load(m, vec![d("DelayCommand", vec![E::F(1.0), act(body)])]);
}

fn pc() -> E {
    call("GetFirstPC", vec![])
}

fn cr() -> E {
    tag("SYN_CREATURE")
}

fn set(n: usize, value: E) -> St {
    d("SetGlobalNumber", vec![s(&format!("n{n}")), value])
}

fn numbers(world: &World, n: usize) -> Vec<Option<i8>> {
    (0..n).map(|i| num(world, &format!("n{i}"))).collect()
}

fn text(world: &World, name: &str) -> String {
    let bytes = world
        .scripts()
        .unwrap()
        .globals
        .strings
        .get(name)
        .map(|v| v.as_bytes().to_vec())
        .unwrap_or_default();
    String::from_utf8(bytes).unwrap()
}

fn world(m: &TestModule) -> World {
    combat_common::load(m, 1)
}

/// No script of the world aborted, and `routine` was implemented once.
fn assert_ran_clean(world: &World, routines: &[&str]) {
    let stats = &world.scripts().unwrap().stats;
    assert!(stats.aborted.is_empty(), "{:?}", stats.aborted);
    for r in routines {
        assert!(
            stats.implemented_by_routine.get(*r).copied().unwrap_or(0) >= 1,
            "{r} did not run implemented: {:?}",
            stats.fallback_by_routine
        );
    }
}

fn rank_entry(n: u8) -> Struct {
    let mut s = Struct::new(0);
    s.push("Rank", Value::Byte(n));
    s
}

fn twoda(columns: &[&str], rows: &[&[&str]]) -> Vec<u8> {
    let mut t = TwoDa::new(columns.iter().map(|c| (*c).to_owned()).collect());
    for r in rows {
        t.push_row(
            r.iter()
                .map(|c| (*c != "****").then(|| (*c).to_owned()))
                .collect(),
        );
    }
    t.to_binary().unwrap()
}

// ---- party ------------------------------------------------------------------------

#[test]
fn the_party_leader_is_the_creature_the_player_controls() {
    let mut m = base();
    on_load(
        &mut m,
        vec![
            set(0, call("GetIsPartyLeader", vec![pc()])),
            set(1, call("GetIsPartyLeader", vec![cr()])),
            set(
                2,
                call("GetIsObjectValid", vec![call("GetPartyLeader", vec![])]),
            ),
            set(3, call("GetIsPC", vec![call("GetPartyLeader", vec![])])),
            // The module script's own object (the default argument).
            set(4, call("GetIsPartyLeader", vec![E::SelfObj])),
            set(5, call("GetIsPartyLeader", vec![E::Invalid])),
        ],
    );
    let mut w = world(&m);
    idle(&mut w, 3);
    assert_eq!(
        numbers(&w, 6),
        [Some(1), Some(0), Some(1), Some(1), Some(0), Some(0)]
    );
    assert_ran_clean(&w, &["GetPartyLeader", "GetIsPartyLeader"]);
}

#[test]
fn the_character_the_player_made_is_the_module_player() {
    let mut m = base();
    on_load(
        &mut m,
        vec![
            set(0, call("GetIsPlayerMadeCharacter", vec![pc()])),
            set(1, call("GetIsPlayerMadeCharacter", vec![cr()])),
            set(2, call("GetIsPlayerMadeCharacter", vec![E::Invalid])),
        ],
    );
    let mut w = world(&m);
    idle(&mut w, 3);
    assert_eq!(numbers(&w, 3), [Some(1), Some(0), Some(0)]);
}

// ---- globals ----------------------------------------------------------------------

#[test]
fn increment_and_decrement_stay_in_the_signed_byte_and_fail_whole() {
    let mut m = base();
    on_load(
        &mut m,
        vec![
            d("SetGlobalNumber", vec![s("n0"), E::I(120)]),
            d("IncrementGlobalNumber", vec![s("n0"), E::I(7)]),
            d("SetGlobalNumber", vec![s("n1"), E::I(120)]),
            // 128 is past the maximum: the call fails and changes nothing.
            d("IncrementGlobalNumber", vec![s("n1"), E::I(8)]),
            d("DecrementGlobalNumber", vec![s("n2"), E::I(128)]),
            d("SetGlobalNumber", vec![s("n3"), E::I(-128)]),
            d("DecrementGlobalNumber", vec![s("n3"), E::I(1)]),
            d("IncrementGlobalNumber", vec![s("n4"), E::I(5)]),
            d("IncrementGlobalNumber", vec![s("n4"), E::I(-2)]),
            d("DecrementGlobalNumber", vec![s("n4"), E::I(-4)]),
            // A name the catalog lacks is an undeclared access.
            d("IncrementGlobalNumber", vec![s("Nope"), E::I(1)]),
        ],
    );
    let mut w = world(&m);
    idle(&mut w, 3);
    assert_eq!(
        numbers(&w, 5),
        [Some(127), Some(120), Some(-128), Some(-128), Some(7)]
    );
    assert_eq!(
        w.presentation_stats().count("global_number_out_of_range"),
        2
    );
    assert_eq!(
        w.scripts().unwrap().globals.undeclared.get("nope"),
        Some(&1)
    );
    assert_ran_clean(&w, &["IncrementGlobalNumber", "DecrementGlobalNumber"]);
}

// ---- the module -------------------------------------------------------------------

fn named(substrings: Vec<(u32, &str)>) -> Value {
    Value::LocString(LocString {
        strref: None,
        substrings: substrings
            .into_iter()
            .map(|(id, text)| LocSubstring {
                id,
                text: text.to_owned(),
            })
            .collect(),
    })
}

#[test]
fn the_module_name_is_the_english_text_of_its_name() {
    let mut m = base();
    m.set(
        "module.ifo",
        "Mod_Name",
        // Another language first, the feminine form second, the English
        // neutral form last: the English neutral one is the name.
        named(vec![(2, "autre"), (1, "she"), (0, "Syn Module")]),
    );
    on_load(
        &mut m,
        vec![
            d(
                "SetGlobalString",
                vec![s("syn_text"), call("GetModuleName", vec![])],
            ),
            set(0, call("GetIsXBox", vec![])),
        ],
    );
    let mut w = world(&m);
    idle(&mut w, 3);
    assert_eq!(text(&w, "syn_text"), "Syn Module");
    assert_eq!(num(&w, "n0"), Some(0));
    assert_eq!(w.module_display_name().as_deref(), Some("Syn Module"));
    assert_ran_clean(&w, &["GetModuleName", "GetIsXBox"]);

    // The name is read again from the profile on restore, never saved.
    let info = SaveInfo {
        profile: "synthetic".into(),
        origin: cotoroid_core::world_save::RunOrigin::tool("start content"),
        driver: None,
        mod_set: None,
    };
    let bytes = save_world(&w, &info).unwrap().to_bytes().unwrap();
    let save = NativeSave::parse(&bytes).unwrap();
    let mut manager = m.manager();
    let restored = restore_world(
        &save,
        RestoreContext {
            manager: &mut manager,
            profile: "synthetic",
            talk: None,
            module_source: None,
        },
    )
    .unwrap()
    .world;
    assert_eq!(
        restored.module_display_name().as_deref(),
        Some("Syn Module")
    );
}

/// Every KotOR II module names itself with a talk-table reference alone, and
/// the scripts that choose a companion's conversation compare with its text.
#[test]
fn a_module_name_that_is_a_talk_table_reference_is_looked_up() {
    let mut m = base();
    m.set(
        "module.ifo",
        "Mod_Name",
        Value::LocString(LocString {
            strref: Some(1),
            substrings: Vec::new(),
        }),
    );
    on_load(
        &mut m,
        vec![d(
            "SetGlobalString",
            vec![s("syn_text"), call("GetModuleName", vec![])],
        )],
    );
    let mut w = world(&m);
    w.attach_talk_table(crate::item_text::talk(0, &["other", "001SYN"]));
    idle(&mut w, 3);
    assert_eq!(text(&w, "syn_text"), "001SYN");
    // Without the table there is nothing to read.
    let mut bare = world(&m);
    idle(&mut bare, 3);
    assert_eq!(text(&bare, "syn_text"), "");
}

#[test]
fn a_module_name_without_english_text_is_empty() {
    let mut m = base();
    m.set("module.ifo", "Mod_Name", named(vec![(2, "autre")]));
    on_load(
        &mut m,
        vec![
            d("SetGlobalString", vec![s("syn_text"), s("before")]),
            d(
                "SetGlobalString",
                vec![s("syn_text"), call("GetModuleName", vec![])],
            ),
        ],
    );
    let mut w = world(&m);
    idle(&mut w, 3);
    assert_eq!(text(&w, "syn_text"), "");
}

#[test]
fn the_game_difficulty_follows_the_setting() {
    let mut m = base();
    after_a_second(&mut m, vec![set(0, call("GetGameDifficulty", vec![]))]);
    for (difficulty, expected) in [
        (Difficulty::Easy, 1),
        (Difficulty::Normal, 2),
        (Difficulty::Difficult, 4),
    ] {
        let mut w = world(&m);
        w.step(&[cmd(900, CoreCommand::SetDifficulty { difficulty })]);
        idle(&mut w, 100);
        assert_eq!(num(&w, "n0"), Some(expected), "{difficulty:?}");
    }
}

// ---- feats, powers, skills ---------------------------------------------------------

#[test]
fn granting_a_feat_or_a_power_makes_it_acquired() {
    let mut m = base();
    on_load(
        &mut m,
        vec![
            set(0, call("GetFeatAcquired", vec![E::I(40), cr()])),
            d("GrantFeat", vec![E::I(40), cr()]),
            set(1, call("GetFeatAcquired", vec![E::I(40), cr()])),
            d("GrantFeat", vec![E::I(40), cr()]),
            d("GrantFeat", vec![E::I(-1), cr()]),
            set(2, call("GetHasFeat", vec![E::I(40), cr()])),
            set(3, call("GetSpellAcquired", vec![E::I(3), cr()])),
            d("GrantSpell", vec![E::I(3), cr()]),
            d("GrantSpell", vec![E::I(3), cr()]),
            set(4, call("GetSpellAcquired", vec![E::I(3), cr()])),
            // A door has no sheet: nothing to grant, nothing acquired.
            d("GrantFeat", vec![E::I(41), tag("SYN_DOOR")]),
            set(5, call("GetFeatAcquired", vec![E::I(41), tag("SYN_DOOR")])),
        ],
    );
    let mut w = world(&m);
    idle(&mut w, 3);
    assert_eq!(
        numbers(&w, 6),
        [Some(0), Some(1), Some(1), Some(0), Some(1), Some(0)]
    );
    let sheet = w.sheet(creature()).unwrap();
    assert_eq!(
        sheet.progression.feats.iter().filter(|f| **f == 40).count(),
        1
    );
    assert_eq!(
        sheet.progression.powers.iter().filter(|p| **p == 3).count(),
        1
    );
    assert_eq!(w.presentation_stats().count("grant_refused"), 2);
    assert_ran_clean(
        &w,
        &[
            "GrantFeat",
            "GrantSpell",
            "GetFeatAcquired",
            "GetSpellAcquired",
        ],
    );
}

#[test]
fn skill_ranks_base_adjust_as_a_byte() {
    let mut m = base();
    m.set(
        "syn_c.utc",
        "SkillList",
        Value::List(vec![rank_entry(2), rank_entry(0)]),
    );
    on_load(
        &mut m,
        vec![
            set(0, call("GetSkillRankBase", vec![E::I(0), cr()])),
            d("AdjustCreatureSkills", vec![cr(), E::I(0), E::I(3)]),
            set(1, call("GetSkillRankBase", vec![E::I(0), cr()])),
            d("AdjustCreatureSkills", vec![cr(), E::I(0), E::I(-10)]),
            set(2, call("GetSkillRankBase", vec![E::I(0), cr()])),
            set(3, call("GetSkillRankBase", vec![E::I(0), tag("SYN_DOOR")])),
            set(4, call("GetSkillRankBase", vec![E::I(-1), cr()])),
            // A row the table lacks is refused.
            d("AdjustCreatureSkills", vec![cr(), E::I(100), E::I(1)]),
        ],
    );
    let mut w = world(&m);
    idle(&mut w, 3);
    assert_eq!(
        numbers(&w, 5),
        [Some(2), Some(5), Some(127), Some(0), Some(0)],
        "251 is stored and read back as the largest signed byte"
    );
    assert_eq!(w.presentation_stats().count("adjust_skill_refused"), 1);
    assert_ran_clean(&w, &["GetSkillRankBase", "AdjustCreatureSkills"]);
}

#[test]
fn a_saving_throw_base_moves_its_value() {
    let mut m = base();
    on_load(
        &mut m,
        vec![
            set(0, call("GetFortitudeSavingThrow", vec![cr()])),
            set(1, call("GetReflexSavingThrow", vec![cr()])),
            set(2, call("GetWillSavingThrow", vec![cr()])),
            d("ModifyFortitudeSavingThrowBase", vec![cr(), E::I(1)]),
            d("ModifyReflexSavingThrowBase", vec![cr(), E::I(2)]),
            d("ModifyWillSavingThrowBase", vec![cr(), E::I(3)]),
            set(3, call("GetFortitudeSavingThrow", vec![cr()])),
            set(4, call("GetReflexSavingThrow", vec![cr()])),
            set(5, call("GetWillSavingThrow", vec![cr()])),
            // A door has no saves: refused, counted.
            d("ModifyWillSavingThrowBase", vec![tag("SYN_DOOR"), E::I(3)]),
        ],
    );
    let mut w = world(&m);
    idle(&mut w, 3);
    let n = numbers(&w, 6);
    let n: Vec<i32> = n.iter().map(|v| i32::from(v.unwrap())).collect();
    assert_eq!([n[3] - n[0], n[4] - n[1], n[5] - n[2]], [1, 2, 3]);
    assert_eq!(w.presentation_stats().count("modify_save_refused"), 1);
    assert_ran_clean(
        &w,
        &[
            "ModifyFortitudeSavingThrowBase",
            "ModifyReflexSavingThrowBase",
            "ModifyWillSavingThrowBase",
        ],
    );
}

// ---- creature state ----------------------------------------------------------------

#[test]
fn running_is_moving_at_the_run_gait() {
    let mut m = base();
    after_a_second(
        &mut m,
        vec![
            set(0, call("IsRunning", vec![cr()])),
            set(1, call("IsRunning", vec![pc()])),
            set(2, call("IsRunning", vec![tag("SYN_DOOR")])),
            set(3, call("IsStealthed", vec![pc()])),
            set(4, call("GetCombatActionsPending", vec![pc()])),
        ],
    );
    let mut w = world(&m);
    w.set_locomotion_for_test(
        creature(),
        cotoroid_core::Locomotion::Steer {
            heading: Facing(0),
            gait: Gait::Run,
        },
    );
    w.set_locomotion_for_test(
        player(),
        cotoroid_core::Locomotion::Steer {
            heading: Facing(0),
            gait: Gait::Walk,
        },
    );
    idle(&mut w, 100);
    assert_eq!(
        numbers(&w, 5),
        [Some(1), Some(0), Some(0), Some(0), Some(0)]
    );
    assert_ran_clean(&w, &["IsRunning", "IsStealthed", "GetCombatActionsPending"]);
}

#[test]
fn a_clear_line_of_sight_is_true() {
    let mut m = base();
    on_load(
        &mut m,
        vec![
            set(
                0,
                call(
                    "HasLineOfSight",
                    vec![
                        E::V(0.6, 0.5, 0.0),
                        E::V(1.5, 0.5, 0.0),
                        E::Invalid,
                        E::Invalid,
                    ],
                ),
            ),
            set(
                1,
                call(
                    "HasLineOfSight",
                    vec![E::V(0.6, 0.5, 0.0), E::V(1.5, 0.5, 0.0), pc(), cr()],
                ),
            ),
        ],
    );
    let mut w = world(&m);
    idle(&mut w, 3);
    assert_eq!(numbers(&w, 2), [Some(1), Some(1)]);
    assert_ran_clean(&w, &["HasLineOfSight"]);
    let _ = w.entity_position(creature());
}

// ---- positions ---------------------------------------------------------------------

#[test]
fn personal_space_is_the_creature_personal_space_of_the_appearance() {
    let columns = [
        "label",
        "modeltype",
        "race",
        "modela",
        "perspace",
        "creperspace",
    ];
    // Not `perspace`.
    let mut m = base();
    m.file(
        "appearance.2da",
        twoda(&columns, &[&["syn", "F", "syn_mc", "****", "0.5", "0.25"]]),
    );
    on_load(
        &mut m,
        vec![
            set(
                0,
                call(
                    "FloatToInt",
                    vec![call("GetObjectPersonalSpace", vec![cr()])],
                ),
            ),
            set(
                1,
                call(
                    "FloatToInt",
                    vec![call("GetObjectPersonalSpace", vec![tag("SYN_DOOR")])],
                ),
            ),
        ],
    );
    let mut w = world(&m);
    idle(&mut w, 3);
    assert_eq!(w.personal_space_mm(creature()), 250);
    assert_eq!(w.personal_space_mm(door()), 0);
    assert_eq!(numbers(&w, 2), [Some(0), Some(0)]);
    assert_ran_clean(&w, &["GetObjectPersonalSpace"]);

    // It is not capped as the body is.
    let mut m = base();
    m.file(
        "appearance.2da",
        twoda(&columns, &[&["syn", "F", "syn_mc", "****", "****", "2.5"]]),
    );
    assert_eq!(world(&m).personal_space_mm(creature()), 2500);
    // A row without one.
    let mut m = base();
    m.file(
        "appearance.2da",
        twoda(&columns, &[&["syn", "F", "syn_mc", "****", "2.0", "****"]]),
    );
    assert_eq!(world(&m).personal_space_mm(creature()), 0);
}

#[test]
fn a_random_destination_is_near_and_drawn_from_the_seed() {
    let mut m = base();
    let far = |range: i32| {
        call(
            "FloatToInt",
            vec![call(
                "GetDistanceBetweenLocations",
                vec![
                    call("GetLocation", vec![cr()]),
                    call(
                        "Location",
                        vec![
                            call("GetRandomDestination", vec![cr(), E::I(range)]),
                            E::F(0.0),
                        ],
                    ),
                ],
            )],
        )
    };
    on_load(
        &mut m,
        vec![
            set(0, far(3)),
            set(1, far(0)),
            set(2, far(6)),
            // No creature: no destination, no abort.
            d("GetRandomDestination", vec![E::Invalid, E::I(3)]),
        ],
    );
    let mut seen = std::collections::BTreeSet::new();
    for seed in 0..8 {
        let mut w = combat_common::load(&m, seed);
        idle(&mut w, 3);
        // At most 3 m either way on each axis: 4.24 m across.
        let n0 = num(&w, "n0").unwrap();
        assert!((0..=4).contains(&n0), "seed {seed}: {n0}");
        assert_eq!(num(&w, "n1"), Some(0), "no range: where it stands");
        seen.insert(num(&w, "n2").unwrap());
        assert_ran_clean(&w, &["GetRandomDestination"]);
        // The same seed answers the same.
        let mut again = combat_common::load(&m, seed);
        idle(&mut again, 3);
        assert_eq!(numbers(&w, 3), numbers(&again, 3));
    }
    assert!(
        seen.len() > 1,
        "the draw does not vary with the seed: {seen:?}"
    );
}

#[test]
fn facing_away_turns_to_the_direction_from_the_other_object() {
    let probe = world(&base());
    let c = probe.entity_position(creature()).unwrap();
    let p = probe.entity_position(player()).unwrap();
    let point = |x: i64, y: i64| E::V(x as f32 / 1000.0, y as f32 / 1000.0, 0.0);
    // The point as far on the far side of the creature as the player is.
    let away = point(2 * c.x_mm - p.x_mm, 2 * c.y_mm - p.y_mm);
    // The creature turns to the player first, and a second later what is
    // under test runs.
    let facing = |later: Vec<St>| {
        let mut m = base();
        on_load(
            &mut m,
            vec![
                d(
                    "AssignCommand",
                    vec![
                        cr(),
                        act(vec![d("SetFacingPoint", vec![point(p.x_mm, p.y_mm)])]),
                    ],
                ),
                d("DelayCommand", vec![E::F(1.0), act(later)]),
            ],
        );
        let mut w = world(&m);
        idle(&mut w, 100);
        w.placement(creature()).unwrap().1
    };
    let by_routine = facing(vec![d("FaceObjectAwayFromObject", vec![cr(), pc()])]);
    let by_point = facing(vec![d(
        "AssignCommand",
        vec![cr(), act(vec![d("SetFacingPoint", vec![away])])],
    )]);
    let towards = facing(vec![]);
    assert_eq!(by_routine, by_point);
    assert_ne!(by_routine, towards);
}

// ---- items, hooks, the fade ----------------------------------------------------------

#[test]
fn an_item_has_the_properties_it_carries() {
    let mut m = base();
    on_load(
        &mut m,
        vec![
            set(
                0,
                call(
                    "GetItemHasItemProperty",
                    vec![
                        call("GetItemPossessedBy", vec![pc(), s("k2_item")]),
                        E::I(5),
                    ],
                ),
            ),
            set(
                1,
                call(
                    "GetItemHasItemProperty",
                    vec![
                        call("GetItemPossessedBy", vec![pc(), s("k2_item")]),
                        E::I(6),
                    ],
                ),
            ),
            set(2, call("GetItemHasItemProperty", vec![cr(), E::I(5)])),
            set(3, call("GetItemHasItemProperty", vec![E::Invalid, E::I(5)])),
        ],
    );
    let mut w = world(&m);
    w.add_item(Item {
        template: None,
        tag: "k2_item".into(),
        base_item: 0,
        stack_size: 1,
        charges: 0,
        plot: false,
        identified: true,
        stolen: false,
        droppable: true,
        non_equippable: false,
        properties: 1,
        props: vec![ItemProp {
            name: 5,
            ..Default::default()
        }],
        model_variation: 1,
        texture_variation: 0,
        value: 0,
        text: None,
        upgrades: Vec::new(),
        arrived: 0,
        location: ItemLocation::Inventory(player()),
    })
    .expect("the player holds items");
    idle(&mut w, 3);
    assert_eq!(numbers(&w, 4), [Some(1), Some(0), Some(0), Some(0)]);
    assert_ran_clean(&w, &["GetItemHasItemProperty"]);
}

#[test]
fn removing_a_placeables_heartbeat_stops_it() {
    // Every beat counts up `n0`; the placeable's own script is the counter.
    let counted = |remove: bool| {
        let mut m = base();
        m.k2_script(
            "k2_beat",
            vec![d("IncrementGlobalNumber", vec![s("n0"), E::I(1)])],
        );
        m.hook("syn_p.utp", "OnHeartbeat", "k2_beat");
        let mut body = vec![];
        if remove {
            body.push(d("RemoveHeartbeat", vec![tag("SYN_PLC")]));
            // Anything but a placeable is refused, and keeps what it has.
            body.push(d("RemoveHeartbeat", vec![cr()]));
        }
        on_load(&mut m, body);
        let mut w = world(&m);
        idle(&mut w, 1500);
        (num(&w, "n0").unwrap_or(0), w)
    };
    let (beats, _) = counted(false);
    assert!(beats > 0, "the placeable's heartbeat runs");
    let (removed, w) = counted(true);
    assert_eq!(removed, 0);
    assert_eq!(w.presentation_stats().count("remove_heartbeat_refused"), 1);
}

#[test]
fn a_fade_until_script_keeps_the_entry_fade_in_away_until_the_script_fades_in() {
    let mut a = transition_common::module_a();
    let mut b = transition_common::module_b();
    a.with_k2_nss();
    b.with_k2_nss();
    a.k2_script(
        "go_b",
        vec![
            d(
                "SetGlobalFadeOut",
                vec![E::F(0.0), E::F(0.0), E::F(1.0), E::F(0.0), E::F(0.0)],
            ),
            d(
                "StartNewModule",
                vec![s(transition_common::MOD_B), s("WP_B_IN")],
            ),
        ],
    );
    a.on_module_load("go_b");
    // B holds the fade, and fades in on its own ten seconds later.
    b.k2_script(
        "b_load",
        vec![
            d("SetFadeUntilScript", vec![]),
            d(
                "DelayCommand",
                vec![
                    E::F(10.0),
                    act(vec![d("SetGlobalFadeIn", vec![E::F(0.0), E::F(1.0)])]),
                ],
            ),
        ],
    );
    b.on_module_load("b_load");
    let mut w = transition_common::world(&a, &b);
    let alpha = |w: &World| w.snapshot().presentation.fade.alpha_permille;
    transition_common::run(&mut w, 300);
    assert_eq!(alpha(&w), 1000, "still covered: no entry fade-in");
    assert_eq!(w.presentation_stats().count("entry_fade_in"), 0);
    assert_eq!(w.presentation_stats().count("fade_until_script"), 1);
    transition_common::run(&mut w, 600);
    assert_eq!(alpha(&w), 0, "the script's own fade in lifts it");
}

#[test]
fn without_a_fade_until_script_the_entry_fade_in_comes() {
    let mut a = transition_common::module_a();
    let b = transition_common::module_b();
    a.with_k2_nss();
    a.k2_script(
        "go_b",
        vec![
            d(
                "SetGlobalFadeOut",
                vec![E::F(0.0), E::F(0.0), E::F(1.0), E::F(0.0), E::F(0.0)],
            ),
            d(
                "StartNewModule",
                vec![s(transition_common::MOD_B), s("WP_B_IN")],
            ),
        ],
    );
    a.on_module_load("go_b");
    let mut w = transition_common::world(&a, &b);
    transition_common::run(&mut w, 300);
    assert_eq!(w.snapshot().presentation.fade.alpha_permille, 0);
    assert_eq!(w.presentation_stats().count("entry_fade_in"), 1);
}

#[test]
fn a_closed_door_blocks_sight_unless_it_is_one_of_the_ends() {
    // The perception module: a closed door on the plane x = 6 m, spanning
    // y 1 to 3 m.
    let probe = |open: bool| {
        let mut m = crate::perception_common::module();
        if open {
            m.set("syn_d.utd", "OpenState", Value::Byte(1));
        }
        let mut cat = TwoDa::new(vec!["name".into(), "type".into()]);
        for i in 0..10 {
            cat.push_row(vec![Some(format!("n{i}")), Some("Number".into())]);
        }
        m.file("globalcat.2da", cat.to_binary().expect("2da"));
        m.with_k2_nss();
        let sight = |from: E, to: E, a: E| call("HasLineOfSight", vec![from, to, a, E::Invalid]);
        on_load(
            &mut m,
            vec![
                set(
                    0,
                    sight(E::V(5.0, 2.0, 0.0), E::V(7.0, 2.0, 0.25), E::Invalid),
                ),
                set(
                    1,
                    sight(E::V(5.0, 3.6, 0.0), E::V(7.0, 3.6, 0.25), E::Invalid),
                ),
                set(
                    2,
                    sight(E::V(5.0, 2.0, 0.0), E::V(7.0, 2.0, 0.25), tag("SYN_DOOR")),
                ),
            ],
        );
        let mut w = crate::perception_common::load(&m).world;
        idle(&mut w, 3);
        numbers(&w, 3)
    };
    // Across the closed door: blocked; beside it: clear; with the door as
    // an end of the line: it does not block its own sight.
    assert_eq!(probe(false), [Some(0), Some(1), Some(1)]);
    assert_eq!(probe(true), [Some(1), Some(1), Some(1)]);
}

#[test]
fn disable_health_regen_sets_and_clears_the_world_flag() {
    let mut m = base();
    after_a_second(
        &mut m,
        vec![
            d("DisableHealthRegen", vec![E::I(1)]),
            d(
                "DelayCommand",
                vec![E::F(1.0), act(vec![d("DisableHealthRegen", vec![E::I(0)])])],
            ),
        ],
    );
    let mut w = world(&m);
    assert!(!w.health_regen_disabled());
    idle(&mut w, 90);
    assert!(w.health_regen_disabled(), "set one second in");
    idle(&mut w, 90);
    assert!(!w.health_regen_disabled(), "cleared a second later");
    assert_ran_clean(&w, &["DisableHealthRegen"]);
}
