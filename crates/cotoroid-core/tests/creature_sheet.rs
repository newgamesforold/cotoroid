// SPDX-License-Identifier: GPL-3.0-or-later

//! The creature sheet (ADR-0019, `specs/creature.md`): templates read with
//! the GFF writer, the player from a spec and a synthetic `classes.2da`,
//! every sheet routine through `Ncs::assemble` and the synthetic
//! `nwscript.nss`, a dialogue entry gated by the player's class level,
//! serde round trips and determinism. Nothing here comes from game content.

use crate::dialogue_common;
use crate::scripts_common;

use cotoroid_core::script::ScriptMode;
use cotoroid_core::synthetic::SYNTHETIC_MODULE;
use cotoroid_core::{
    AbilityScores, ClassEntry, CreatureSheet, LoadOptions, LoadedModule, PlayerSpec, SheetOrigin,
    load_module_with_player,
};
use cotoroid_formats::gff::{Struct, Value};
use cotoroid_formats::twoda::TwoDa;
use cotoroid_protocol::{CoreEvent, DialogueEndReason, EntityId};

const NO_CLASSES: &[&str] = &[];

use dialogue_common::*;
use scripts_common::{E, TestModule, call, d, h, tag};

const CREATURE: EntityId = EntityId::new(h::CREATURE, 0);
const PLAYER: EntityId = EntityId::new(h::PLAYER, 0);
const DOOR: EntityId = EntityId::new(h::DOOR, 0);

fn class_entry(class: i32, level: i16) -> Struct {
    let mut s = Struct::new(0xFFFF_FFFF);
    s.push("Class", Value::Int(class));
    s.push("ClassLevel", Value::Short(level));
    s
}

/// The synthetic creature template with a full sheet.
fn full_creature(m: &mut TestModule) {
    let fields: Vec<(&str, Value)> = vec![
        (
            "ClassList",
            Value::List(vec![class_entry(1, 3), class_entry(2, 2)]),
        ),
        ("Str", Value::Byte(12)),
        ("Dex", Value::Byte(14)),
        ("Con", Value::Byte(9)),
        ("Int", Value::Byte(8)),
        ("Wis", Value::Byte(13)),
        ("Cha", Value::Byte(15)),
        ("HitPoints", Value::Short(40)),
        ("CurrentHitPoints", Value::Short(35)),
        ("MaxHitPoints", Value::Short(45)),
        ("ForcePoints", Value::Short(20)),
        ("CurrentForce", Value::Short(11)),
        ("Gender", Value::Byte(1)),
        ("Race", Value::Byte(6)),
        ("SubraceIndex", Value::Byte(2)),
        ("FactionID", Value::Word(5)),
    ];
    for (label, value) in fields {
        m.set("syn_c.utc", label, value);
    }
}

/// A synthetic `classes.2da`: row 0 is not a player class, rows 1 and 2 are.
fn classes_2da() -> Vec<u8> {
    let mut t = TwoDa::new(
        [
            "label",
            "hitdie",
            "forcedie",
            "playerclass",
            "str",
            "dex",
            "con",
            "int",
            "wis",
            "cha",
        ]
        .map(String::from)
        .to_vec(),
    );
    let row = |cells: [&str; 10]| cells.map(|c| Some(c.to_owned())).to_vec();
    t.push_row(row([
        "alpha", "10", "0", "0", "16", "14", "14", "10", "10", "8",
    ]));
    t.push_row(row([
        "beta", "8", "0", "1", "12", "16", "13", "14", "10", "10",
    ]));
    t.push_row(row([
        "gamma", "6", "4", "1", "10", "10", "9", "10", "14", "12",
    ]));
    t.to_binary().expect("2da bytes")
}

fn load_pc(m: &TestModule, spec: &PlayerSpec) -> LoadedModule {
    let options = LoadOptions {
        scripts: cotoroid_core::script::ScriptConfig {
            mode: ScriptMode::Strict,
            ..Default::default()
        },
    };
    load_module_with_player(&m.manager(), SYNTHETIC_MODULE, 0, &options, spec).expect("loads")
}

fn spec(classes: &[&str]) -> PlayerSpec {
    PlayerSpec {
        classes: classes.iter().map(|c| c.parse().expect("class")).collect(),
        ..PlayerSpec::default()
    }
}

/// Runs a module-load script that stores `exprs` (at most 8) in the
/// module's local numbers 0.. and returns them.
fn probe(m: &mut TestModule, spec: &PlayerSpec, exprs: Vec<E>) -> Vec<i8> {
    let body = exprs
        .iter()
        .enumerate()
        .map(|(i, e)| {
            d(
                "SetLocalNumber",
                vec![
                    call("GetModule", vec![]),
                    E::I(i32::try_from(i).expect("small")),
                    e.clone(),
                ],
            )
        })
        .collect();
    m.script("t_probe", body);
    m.on_module_load("t_probe");
    let mut loaded = load_pc(m, spec);
    for _ in 0..3 {
        loaded.world.step(&[]);
    }
    let st = loaded.world.scripts().expect("scripts on");
    (0..exprs.len())
        .map(|i| {
            st.module
                .locals
                .numbers
                .get(&u8::try_from(i).expect("small"))
                .copied()
                .unwrap_or(0)
        })
        .collect()
}

fn creature() -> E {
    tag("SYN_CREATURE")
}

fn pc() -> E {
    call("GetFirstPC", vec![])
}

fn eq(e: E, v: i32) -> E {
    E::EqI(Box::new(e), Box::new(E::I(v)))
}

fn lvl(class: i32, who: E) -> E {
    call("GetLevelByClass", vec![E::I(class), who])
}

// ---- templates ---------------------------------------------------------------

#[test]
fn a_template_fills_the_sheet_and_the_report_counts_nothing_missing() {
    let mut m = TestModule::new();
    full_creature(&mut m);
    force_user_rules(&mut m);
    m.set("syn_c.utc", "Plot", Value::Byte(1));
    let loaded = load_pc(&m, &PlayerSpec::default());
    let s = loaded.world.sheet(CREATURE).expect("creature sheet");
    assert_eq!(
        s.classes,
        [
            ClassEntry { class: 1, level: 3 },
            ClassEntry { class: 2, level: 2 }
        ]
    );
    assert_eq!(s.abilities.to_array(), [12, 14, 9, 8, 13, 15]);
    // Written 5 below its base: 5 below the derived maximum.
    assert_eq!((s.hit_points, s.max_hit_points), (30, 35));
    assert_eq!((s.force_points, s.max_force_points), (11, 20));
    assert_eq!((s.gender, s.race, s.subrace, s.faction), (1, 6, 2, 5));
    assert!(s.plot && !s.min_one_hp);
    assert_eq!(s.origin, SheetOrigin::Template);
    let r = &loaded.report.sheets;
    assert_eq!((r.sheets, r.with_template, r.without_template), (1, 1, 0));
    // Every field the sheet reads is present (the appearance already was).
    assert!(r.missing.is_empty(), "{:?}", r.missing);
    // Entities that are not creatures have no sheet.
    assert!(loaded.world.sheet(DOOR).is_none());
}

#[test]
fn a_bare_template_takes_defaults_and_every_gap_is_counted() {
    let m = TestModule::new();
    let loaded = load_pc(&m, &PlayerSpec::default());
    let s = loaded.world.sheet(CREATURE).expect("sheet");
    assert!(s.classes.is_empty());
    assert_eq!(s.abilities, AbilityScores::default());
    assert_eq!((s.hit_points, s.max_hit_points), (0, 0));
    let r = &loaded.report.sheets;
    assert_eq!(r.sheets_with_default_abilities, 1);
    assert_eq!(r.sheets_without_hit_points, 1);
    for label in [
        "ClassList",
        "Str",
        "Cha",
        "Gender",
        "Race",
        "FactionID",
        "ForcePoints",
    ] {
        assert_eq!(r.missing.get(label), Some(&1), "{label}");
    }
    assert_eq!(
        r.missing.get("Appearance_Type"),
        None,
        "the template has it"
    );
    assert_eq!(s.appearance, 0);
}

#[test]
fn a_creature_whose_template_is_missing_is_counted_and_gets_a_default_sheet() {
    let mut m = TestModule::new();
    m.remove("syn_c.utc");
    let loaded = load_pc(&m, &PlayerSpec::default());
    let r = &loaded.report.sheets;
    assert_eq!((r.sheets, r.with_template, r.without_template), (1, 0, 1));
    assert_eq!(
        loaded.world.sheet(CREATURE),
        Some(&CreatureSheet::default())
    );
}

#[test]
fn malformed_class_lists_are_counted_and_never_panic() {
    let mut m = TestModule::new();
    let mut odd = Struct::new(0);
    odd.push("Class", Value::Int(3));
    m.set(
        "syn_c.utc",
        "ClassList",
        Value::List(vec![
            class_entry(0, 1),
            class_entry(0, 2),
            odd,
            class_entry(1, 0),
            class_entry(1, 1),
            class_entry(2, 1),
            class_entry(4, 1),
        ]),
    );
    let loaded = load_pc(&m, &PlayerSpec::default());
    let s = loaded.world.sheet(CREATURE).unwrap();
    // Two classes at most: class 0 and class 1; the entries
    // for classes 2 and 4 are dropped.
    assert_eq!(s.classes.len(), 2);
    assert_eq!(s.level_by_class(0), 3);
    let r = &loaded.report.sheets;
    assert_eq!(
        (r.class_entries_unreadable, r.class_entries_dropped),
        (2, 2)
    );
}

#[test]
fn the_git_instance_wins_over_the_template() {
    let mut m = TestModule::new();
    full_creature(&mut m);
    // The instance is the first GIT creature entry; set a field in it.
    let git_name = format!("{}.git", cotoroid_core::synthetic::SYNTHETIC_AREA);
    let bytes = {
        let mut files: std::collections::BTreeMap<_, _> = cotoroid_core::synthetic::module_files()
            .into_iter()
            .collect();
        files.remove(&git_name).unwrap()
    };
    let mut g = cotoroid_formats::gff::Gff::parse(&bytes).unwrap();
    let list = g
        .root
        .fields
        .iter_mut()
        .find(|f| f.label == "Creature List")
        .expect("creature list");
    let Value::List(entries) = &mut list.value else {
        panic!("list")
    };
    entries[0].push("CurrentHitPoints", Value::Short(39));
    entries[0].push("Min1HP", Value::Byte(1));
    m.file(&git_name, g.to_bytes().unwrap());
    let loaded = load_pc(&m, &PlayerSpec::default());
    let s = loaded.world.sheet(CREATURE).unwrap();
    // The instance's value, one below the template's base.
    assert_eq!((s.hit_points, s.max_hit_points), (34, 35));
    assert!(s.min_one_hp);
}

// ---- the player --------------------------------------------------------------

/// Without a `scout` row the default player is the first player class, and
/// the run header says so (ADR-0019 amendment 1).
#[test]
fn without_a_scout_row_the_default_player_is_the_first_player_class_at_level_one() {
    let mut m = TestModule::new();
    m.file("classes.2da", classes_2da());
    let loaded = load_pc(&m, &PlayerSpec::default());
    let s = loaded.world.sheet(PLAYER).unwrap();
    assert_eq!(s.classes, [ClassEntry { class: 1, level: 1 }]);
    assert_eq!(s.abilities.to_array(), [12, 16, 13, 14, 10, 10]);
    // d8 and Constitution 13 (modifier +1).
    assert_eq!((s.hit_points, s.max_hit_points), (9, 9));
    assert_eq!((s.force_points, s.max_force_points), (0, 0));
    // Female and human (design decision).
    assert_eq!((s.gender, s.race), (1, 6));
    assert!(matches!(s.origin, SheetOrigin::Player(_)));
    assert!(!loaded.report.sheets.class_table_unavailable);
    assert!(loaded.report.sheets.player_class_fallback);
    let notes = loaded.report.sheets.header_notes();
    assert!(notes[0].contains("first player class"), "{notes:?}");
}

/// A `classes.2da` with a `scout` row that is not the first player class.
fn classes_with_scout_2da() -> Vec<u8> {
    let mut t = TwoDa::parse(&classes_2da()).expect("fixture");
    t.push_row(
        ["scout", "8", "0", "1", "13", "15", "12", "12", "11", "10"]
            .map(|c| Some(c.to_owned()))
            .to_vec(),
    );
    t.to_binary().expect("2da bytes")
}

/// A `portraits.2da` whose first female portrait for the player has
/// `appearance.2da` row 0 (the synthetic module's only body) in the number
/// column; the other builds point at rows the synthetic table lacks.
fn portraits_2da() -> Vec<u8> {
    let mut t = TwoDa::new(
        [
            "sex",
            "appearancenumber",
            "appearance_s",
            "appearance_l",
            "forpc",
        ]
        .map(String::from)
        .to_vec(),
    );
    for cells in [
        ["1", "5", "6", "7", "0"],
        ["1", "0", "8", "9", "1"],
        ["0", "3", "4", "5", "1"],
    ] {
        t.push_row(cells.map(|c| Some(c.to_owned())).to_vec());
    }
    t.to_binary().expect("2da bytes")
}

fn scout_module() -> TestModule {
    let mut m = TestModule::new();
    m.file("classes.2da", classes_with_scout_2da());
    m.file("portraits.2da", portraits_2da());
    m
}

/// The default player is a female human scout with a body.
#[test]
fn the_default_player_is_a_female_human_scout_with_a_body() {
    let m = scout_module();
    let loaded = load_pc(&m, &PlayerSpec::default());
    let s = loaded.world.sheet(PLAYER).unwrap();
    // Row 3 of the fixture, found by label (the first player class is row 1).
    assert_eq!(s.classes, [ClassEntry { class: 3, level: 1 }]);
    assert_eq!((s.gender, s.race, s.appearance), (1, 6, 0));
    // d8 with Constitution 12 (modifier +1).
    assert_eq!(s.abilities.to_array(), [13, 15, 12, 12, 11, 10]);
    assert_eq!((s.hit_points, s.max_hit_points), (9, 9));
    assert!(!loaded.report.sheets.player_class_fallback);
    assert!(loaded.report.sheets.header_notes().is_empty());
    let model = loaded.world.module_view().unwrap().entities[0]
        .model
        .clone();
    assert_eq!(model.as_deref(), Some("syn_mc"), "the player has a body");
    // Another gender takes its own portrait sex; a row the synthetic
    // appearance table lacks gives no model, not an error.
    let male = load_pc(
        &m,
        &PlayerSpec::from_args(NO_CLASSES, Some("male"), None, None).unwrap(),
    );
    assert_eq!(male.world.sheet(PLAYER).unwrap().appearance, 3);
    assert!(
        male.world.module_view().unwrap().entities[0]
            .model
            .is_none()
    );
    // An explicit class with no appearance still gets the pick for it: a
    // class that is not scout, scoundrel or soldier takes the number column.
    let other = load_pc(
        &m,
        &PlayerSpec::from_args(&["beta"], None, None, None).unwrap(),
    );
    assert_eq!(other.world.sheet(PLAYER).unwrap().appearance, 0);
}

/// The default spec, the same spec again and the default spelled out give
/// one run hash; only the header differs.
#[test]
fn the_default_player_gives_the_same_hash_as_the_same_spec_spelled_out() {
    let m = scout_module();
    let hash = |s: &PlayerSpec| {
        let mut loaded = load_pc(&m, s);
        let mut events = Vec::new();
        let mut snap = loaded.world.snapshot();
        for _ in 0..120 {
            let (e, sn) = loaded.world.step(&[]);
            events.extend(e);
            snap = sn;
        }
        cotoroid_core::determinism_hash(&events, &snap).unwrap()
    };
    let default = hash(&PlayerSpec::default());
    assert_eq!(default, hash(&PlayerSpec::default()));
    let spelled = PlayerSpec::from_args(&["scout:1"], Some("female"), Some(0), None).unwrap();
    assert_ne!(spelled.header(), PlayerSpec::default().header());
    assert_eq!(hash(&spelled), default);
    // A different explicit appearance gives a different sheet, so an
    // explicit appearance is not ignored.
    let other = PlayerSpec::from_args(NO_CLASSES, None, Some(99), None).unwrap();
    assert_ne!(
        load_pc(&m, &other).world.sheet(PLAYER),
        load_pc(&m, &PlayerSpec::default()).world.sheet(PLAYER)
    );
}

#[test]
fn a_spec_chooses_classes_gender_and_abilities() {
    let mut m = TestModule::new();
    m.file("classes.2da", classes_2da());
    let s = PlayerSpec {
        classes: vec!["gamma:3".parse().unwrap(), "0:2".parse().unwrap()],
        gender: Some(1),
        appearance: Some(0),
        abilities: Some(AbilityScores::from_array([8, 9, 10, 11, 12, 13])),
        force: None,
        skills: Vec::new(),
        ..PlayerSpec::default()
    };
    let loaded = load_pc(&m, &s);
    let sheet = loaded.world.sheet(PLAYER).unwrap();
    assert_eq!(
        sheet.classes,
        [
            ClassEntry { class: 2, level: 3 },
            ClassEntry { class: 0, level: 2 }
        ]
    );
    assert_eq!(sheet.max_hit_points, 3 * 6 + 2 * 10);
    assert_eq!(sheet.gender, 1);
    assert_eq!(sheet.origin, SheetOrigin::Player(s));
}

#[test]
fn an_appearance_row_gives_the_player_a_model() {
    let m = TestModule::new();
    let none = load_pc(&m, &PlayerSpec::default());
    let with = load_pc(
        &m,
        &PlayerSpec {
            appearance: Some(0),
            ..PlayerSpec::default()
        },
    );
    let model = |l: &LoadedModule| l.world.module_view().unwrap().entities[0].model.clone();
    assert_eq!(model(&none), None);
    assert_eq!(model(&with).as_deref(), Some("syn_mc"));
    assert_eq!(with.report.with_model, none.report.with_model + 1);
    assert_eq!(
        with.report.no_model_by_kind + 1,
        none.report.no_model_by_kind
    );
}

#[test]
fn a_spec_the_table_cannot_satisfy_is_a_load_error() {
    let mut m = TestModule::new();
    m.file("classes.2da", classes_2da());
    let options = LoadOptions::default();
    for classes in [&["9"][..], &["nope"], &["0:0"][..]] {
        let r = load_module_with_player(
            &m.manager(),
            SYNTHETIC_MODULE,
            0,
            &options,
            &PlayerSpec {
                classes: classes
                    .iter()
                    .filter_map(|c| c.parse().ok())
                    .collect::<Vec<_>>(),
                ..PlayerSpec::default()
            },
        );
        // "0:0" does not parse (level 0), so that spec is the default.
        assert_eq!(r.is_err(), classes[0] != "0:0", "{classes:?}");
    }
    // Without a table a label cannot be resolved but a row can.
    let bare = TestModule::new();
    assert!(
        load_module_with_player(
            &bare.manager(),
            SYNTHETIC_MODULE,
            0,
            &options,
            &spec(&["beta"])
        )
        .is_err()
    );
    let ok = load_module_with_player(
        &bare.manager(),
        SYNTHETIC_MODULE,
        0,
        &options,
        &spec(&["4:2"]),
    )
    .unwrap();
    assert!(ok.report.sheets.class_table_unavailable);
    assert_eq!(
        ok.world.sheet(PLAYER).unwrap().classes,
        [ClassEntry { class: 4, level: 2 }]
    );
}

// ---- routines ----------------------------------------------------------------

fn full_module() -> TestModule {
    let mut m = TestModule::new();
    full_creature(&mut m);
    m.file("classes.2da", classes_2da());
    m
}

/// Positions 1 to 3 within the class list.
#[test]
fn class_and_level_routines_including_out_of_range_positions() {
    let mut m = full_module();
    let got = probe(
        &mut m,
        &PlayerSpec::default(),
        vec![
            lvl(1, creature()),
            lvl(2, creature()),
            lvl(7, creature()),
            call("GetLevelByPosition", vec![E::I(1), creature()]),
            call("GetLevelByPosition", vec![E::I(2), creature()]),
            call("GetLevelByPosition", vec![E::I(3), creature()]),
            call("GetHitDice", vec![creature()]),
            call("GetLevelByPosition", vec![E::I(0), creature()]),
        ],
    );
    assert_eq!(got, [3, 2, 0, 3, 2, 0, 5, 0]);
    let mut m = full_module();
    let got = probe(
        &mut m,
        &PlayerSpec::default(),
        vec![
            call("GetClassByPosition", vec![E::I(1), creature()]),
            call("GetClassByPosition", vec![E::I(2), creature()]),
            eq(call("GetClassByPosition", vec![E::I(3), creature()]), 255),
            eq(call("GetClassByPosition", vec![E::I(0), creature()]), 255),
            eq(call("GetClassByPosition", vec![E::I(4), creature()]), 255),
            eq(call("GetClassByPosition", vec![E::I(-1), creature()]), 255),
            eq(call("GetClassByPosition", vec![E::I(1), E::Invalid]), 255),
            call("GetLevelByPosition", vec![E::I(i32::MIN), creature()]),
        ],
    );
    assert_eq!(got, [1, 2, 1, 1, 1, 1, 1, 0]);
}

/// A non-creature is dead for `GetIsDead`; the other answers are the
/// interface constants.
#[test]
fn not_a_creature_answers_with_the_interface_constants() {
    let mut m = full_module();
    let door = || tag("SYN_DOOR");
    let got = probe(
        &mut m,
        &PlayerSpec::default(),
        vec![
            lvl(1, door()),
            lvl(1, E::Invalid),
            eq(call("GetRacialType", vec![door()]), 8),
            eq(call("GetGender", vec![E::Invalid]), 4),
            eq(call("GetStandardFaction", vec![door()]), -1),
            call("GetSubRace", vec![door()]),
            call("GetIsDead", vec![door()]),
            call("GetHitDice", vec![E::Invalid]),
        ],
    );
    assert_eq!(got, [0, 0, 1, 1, 1, 0, 1, 0]);
}

/// Base values only.
#[test]
fn stored_values_are_read_back() {
    let mut m = full_module();
    force_user_rules(&mut m);
    let ability = |a: i32| call("GetAbilityScore", vec![creature(), E::I(a)]);
    let got = probe(
        &mut m,
        &PlayerSpec::default(),
        vec![
            call("GetCurrentHitPoints", vec![creature()]),
            call("GetMaxHitPoints", vec![creature()]),
            call("GetCurrentForcePoints", vec![creature()]),
            call("GetMaxForcePoints", vec![creature()]),
            call("GetGender", vec![creature()]),
            call("GetRacialType", vec![creature()]),
            call("GetSubRace", vec![creature()]),
            call("GetStandardFaction", vec![creature()]),
        ],
    );
    assert_eq!(got, [30, 35, 11, 20, 1, 6, 2, 5]);
    let mut m = full_module();
    let got = probe(
        &mut m,
        &PlayerSpec::default(),
        vec![
            ability(0),
            ability(1),
            ability(2),
            ability(3),
            ability(4),
            ability(5),
            // Outside the six abilities the answer is 0.
            ability(6),
            ability(-1),
        ],
    );
    assert_eq!(got, [12, 14, 9, 8, 13, 15, 0, 0]);
}

#[test]
fn the_player_answers_from_its_spec() {
    let mut m = full_module();
    let got = probe(
        &mut m,
        &spec(&["gamma:2", "alpha:1"]),
        vec![
            lvl(2, pc()),
            lvl(0, pc()),
            lvl(1, pc()),
            call("GetHitDice", vec![pc()]),
            call("GetClassByPosition", vec![E::I(1), pc()]),
            call("GetClassByPosition", vec![E::I(2), pc()]),
            call("GetCurrentHitPoints", vec![pc()]),
            call("GetRacialType", vec![pc()]),
        ],
    );
    // gamma d6 and Constitution 9 (modifier -1): 2 * 5; alpha d10 adds 9
    // would only follow the first class's Constitution (9): 10 + 9 = 19.
    assert_eq!(got, [2, 1, 0, 3, 2, 0, 19, 6]);
}

#[test]
fn is_dead_follows_the_hit_points_and_a_creature_without_data_is_alive() {
    let mut m = TestModule::new();
    m.set("syn_c.utc", "MaxHitPoints", Value::Short(10));
    m.set("syn_c.utc", "HitPoints", Value::Short(10));
    m.set("syn_c.utc", "CurrentHitPoints", Value::Short(0));
    let dead = probe(
        &mut m,
        &PlayerSpec::default(),
        vec![call("GetIsDead", vec![creature()])],
    );
    assert_eq!(dead, [1]);
    let mut bare = TestModule::new();
    let alive = probe(
        &mut bare,
        &PlayerSpec::default(),
        vec![call("GetIsDead", vec![creature()])],
    );
    assert_eq!(alive, [0]);
}

/// The faction write spares the player.
#[test]
fn flags_and_faction_writes() {
    let mut m = full_module();
    m.script(
        "t_probe",
        vec![
            d("SetPlotFlag", vec![creature(), E::I(1)]),
            d("SetMinOneHP", vec![creature(), E::I(1)]),
            d("SetPlotFlag", vec![tag("SYN_DOOR"), E::I(1)]),
            d("SetPlotFlag", vec![E::Invalid, E::I(1)]),
            d("ChangeToStandardFaction", vec![creature(), E::I(3)]),
            d("ChangeToStandardFaction", vec![pc(), E::I(3)]),
            d("ChangeToStandardFaction", vec![tag("SYN_DOOR"), E::I(3)]),
            d(
                "SetLocalNumber",
                vec![
                    call("GetModule", vec![]),
                    E::I(0),
                    call("GetPlotFlag", vec![creature()]),
                ],
            ),
            d(
                "SetLocalNumber",
                vec![
                    call("GetModule", vec![]),
                    E::I(1),
                    call("GetPlotFlag", vec![tag("SYN_DOOR")]),
                ],
            ),
            d(
                "SetLocalNumber",
                vec![
                    call("GetModule", vec![]),
                    E::I(2),
                    call("GetMinOneHP", vec![creature()]),
                ],
            ),
            d(
                "SetLocalNumber",
                vec![
                    call("GetModule", vec![]),
                    E::I(3),
                    call("GetMinOneHP", vec![E::Invalid]),
                ],
            ),
        ],
    );
    m.on_module_load("t_probe");
    let mut loaded = load_pc(&m, &PlayerSpec::default());
    for _ in 0..3 {
        loaded.world.step(&[]);
    }
    let w = &loaded.world;
    let n = &w.scripts().unwrap().module.locals.numbers;
    assert_eq!(
        [
            n[&0],
            n[&1],
            n.get(&2).copied().unwrap_or(0),
            n.get(&3).copied().unwrap_or(0)
        ],
        [1, 1, 1, 0]
    );
    let s = w.sheet(CREATURE).unwrap();
    assert!(s.plot && s.min_one_hp);
    assert_eq!(s.faction, 3, "an NPC changes faction");
    assert_eq!(w.sheet(PLAYER).unwrap().faction, 0, "the player does not");
    // A door's flag stays on its script object.
    assert!(w.scripts().unwrap().objects[&DOOR].plot);
}

// ---- alignment (ADR-0019 amendment 2) ------------------------------------------------

/// `store(i, e)`: a statement that keeps `e` in the module's local number `i`.
fn store(i: i32, e: E) -> scripts_common::St {
    d(
        "SetLocalNumber",
        vec![call("GetModule", vec![]), E::I(i), e],
    )
}

fn good_evil_of(who: E) -> E {
    call("GetGoodEvilValue", vec![who])
}

/// The template's `GoodEvil` is read (clamped to 0..=100), a sheet without it
/// is neutral, the player starts neutral, and a non-creature answers -1.
#[test]
fn good_evil_comes_from_the_template_and_defaults_to_neutral() {
    let mut m = full_module();
    m.set("syn_c.utc", "GoodEvil", Value::Byte(20));
    let got = probe(
        &mut m,
        &PlayerSpec::default(),
        vec![
            good_evil_of(creature()),
            good_evil_of(pc()),
            good_evil_of(tag("SYN_DOOR")),
            good_evil_of(E::Invalid),
        ],
    );
    assert_eq!(got, [20, 50, -1, -1]);
    // Above the range the value is held at 100.
    let mut m = full_module();
    m.set("syn_c.utc", "GoodEvil", Value::Byte(250));
    let got = probe(
        &mut m,
        &PlayerSpec::default(),
        vec![good_evil_of(creature())],
    );
    assert_eq!(got, [100]);
    // A template with no such field is neutral and is not counted as missing.
    let mut bare = TestModule::new();
    let got = probe(
        &mut bare,
        &PlayerSpec::default(),
        vec![good_evil_of(creature())],
    );
    assert_eq!(got, [50]);
}

/// The rule of the `AdjustAlignment` declaration: light adds, dark subtracts,
/// neutral moves towards 50 and stops there, the result stays in 0..=100.
#[test]
fn adjust_alignment_follows_the_declaration() {
    let mut m = full_module();
    let adjust =
        |kind: i32, shift: i32| d("AdjustAlignment", vec![creature(), E::I(kind), E::I(shift)]);
    let set = |v: i32| d("SetGoodEvilValue", vec![creature(), E::I(v)]);
    // (neutral 1, light 2, dark 3, all 0)
    m.script(
        "t_probe",
        vec![
            set(80),
            adjust(1, 15),
            store(0, good_evil_of(creature())), // 65
            adjust(1, 100),
            store(1, good_evil_of(creature())), // 50: not past neutral
            set(40),
            adjust(1, 15),
            store(2, good_evil_of(creature())), // 50: the evil side moves up
            set(45),
            adjust(1, 3),
            store(3, good_evil_of(creature())), // 48
            adjust(2, 30),
            store(4, good_evil_of(creature())), // 78
            adjust(3, 90),
            store(5, good_evil_of(creature())), // 0: held at the bottom
            adjust(2, 500),
            store(6, good_evil_of(creature())), // 100: held at the top
            adjust(0, 10),
            store(7, good_evil_of(creature())), // ALIGNMENT_ALL changes nothing
        ],
    );
    m.on_module_load("t_probe");
    let mut loaded = load_pc(&m, &PlayerSpec::default());
    for _ in 0..3 {
        loaded.world.step(&[]);
    }
    let n = &loaded.world.scripts().unwrap().module.locals.numbers;
    let got: Vec<i8> = (0..8u8).map(|i| n.get(&i).copied().unwrap_or(0)).collect();
    assert_eq!(got, [65, 50, 50, 48, 78, 0, 100, 100]);
}

/// A negative shift counts as its magnitude; a set value is clamped; the
/// writes on a non-creature and on the invalid object do nothing.
#[test]
fn alignment_writes_clamp_and_spare_what_is_not_a_creature() {
    let mut m = full_module();
    m.script(
        "t_probe",
        vec![
            d("SetGoodEvilValue", vec![creature(), E::I(300)]),
            store(0, good_evil_of(creature())), // 100
            d("AdjustAlignment", vec![creature(), E::I(3), E::I(-10)]),
            store(1, good_evil_of(creature())), // 90: dark by the magnitude
            d("SetGoodEvilValue", vec![creature(), E::I(-5)]),
            store(2, good_evil_of(creature())), // 0
            d("SetGoodEvilValue", vec![tag("SYN_DOOR"), E::I(10)]),
            d("AdjustAlignment", vec![tag("SYN_DOOR"), E::I(2), E::I(10)]),
            d("AdjustAlignment", vec![E::Invalid, E::I(2), E::I(10)]),
            store(3, good_evil_of(tag("SYN_DOOR"))), // -1
            d("AdjustAlignment", vec![pc(), E::I(2), E::I(30)]),
            store(4, good_evil_of(pc())),       // 80
            store(5, good_evil_of(creature())), // the creature is untouched: 0
        ],
    );
    m.on_module_load("t_probe");
    let mut loaded = load_pc(&m, &PlayerSpec::default());
    for _ in 0..3 {
        loaded.world.step(&[]);
    }
    let n = &loaded.world.scripts().unwrap().module.locals.numbers;
    let got: Vec<i8> = (0..6u8).map(|i| n.get(&i).copied().unwrap_or(0)).collect();
    assert_eq!(got, [100, 90, 0, -1, 80, 0]);
    // The sheet holds it, and only a value other than neutral is written to a
    // save (a sheet that never had one keeps the bytes it had).
    let w = &loaded.world;
    assert_eq!(w.sheet(PLAYER).unwrap().good_evil, 80);
    let neutral = serde_json::to_string(&CreatureSheet::default()).unwrap();
    assert!(!neutral.contains("good_evil"), "{neutral}");
    let moved = serde_json::to_string(w.sheet(PLAYER).unwrap()).unwrap();
    assert!(moved.contains("\"good_evil\":80"), "{moved}");
    let back: CreatureSheet = serde_json::from_str(&moved).unwrap();
    assert_eq!(back.good_evil, 80);
    let old: CreatureSheet = serde_json::from_str("{}").unwrap();
    assert_eq!(old.good_evil, 50, "a save from before the field is neutral");
}
// ---- dialogue ----------------------------------------------------------------

/// A conversation whose only starting entry needs `GetLevelByClass(1, PC)`.
fn gated_module() -> TestModule {
    let dlg = conversation(
        vec![entry(strref(10), vec![])],
        vec![],
        vec![cond_link(0, "syn_cond")],
    );
    let mut m = module_with(&dlg);
    m.file("classes.2da", classes_2da());
    m.script("syn_cond", vec![scripts_common::St::Local(lvl(1, pc()))]);
    m
}

fn events_of(m: &TestModule, spec: &PlayerSpec) -> Vec<CoreEvent> {
    let mut loaded = load_pc(m, spec);
    let mut out = Vec::new();
    for _ in 0..6 {
        out.extend(loaded.world.step(&[]).0);
    }
    out
}

#[test]
fn the_players_class_level_gates_a_dialogue_entry() {
    let m = gated_module();
    // Default player: class row 1 level 1 passes the condition.
    let ev = events_of(&m, &PlayerSpec::default());
    assert_eq!(entries_entered(&ev), [0]);
    // A player of class row 2 only: the level in row 1 is 0.
    let ev = events_of(&m, &spec(&["gamma"]));
    assert!(entries_entered(&ev).is_empty());
    let ended: Vec<_> = ev
        .iter()
        .filter_map(|e| match e {
            CoreEvent::DialogueEnded { reason, .. } => Some(*reason),
            _ => None,
        })
        .collect();
    assert_eq!(ended, [DialogueEndReason::NoStartingEntry]);
}

// ---- saved state and determinism --------------------------------------------

#[test]
fn sheets_round_trip_through_serde_and_restore() {
    let m = full_module();
    let loaded = load_pc(&m, &spec(&["beta:2"]));
    let sheets = loaded.world.creature_sheets();
    assert_eq!(sheets.len(), 2, "the player and the creature");
    let json = serde_json::to_string(&sheets).unwrap();
    let back: Vec<(EntityId, CreatureSheet)> = serde_json::from_str(&json).unwrap();
    assert_eq!(back, sheets);
    // Restoring into a world loaded with another spec brings the saved
    // player back; a sheet for an unknown entity is skipped and counted.
    let mut other = load_pc(&m, &spec(&["gamma:4"]));
    let mut with_stray = back;
    with_stray.push((EntityId::new(999, 0), CreatureSheet::default()));
    assert_eq!(other.world.restore_sheets(with_stray), 1);
    assert_eq!(other.world.creature_sheets(), sheets);
}

#[test]
fn the_same_spec_gives_the_same_sheets_and_the_same_run() {
    let m = gated_module();
    let run = |s: &PlayerSpec| {
        let mut loaded = load_pc(&m, s);
        let mut events = Vec::new();
        let mut snap = loaded.world.snapshot();
        for _ in 0..200 {
            let (e, sn) = loaded.world.step(&[]);
            events.extend(e);
            snap = sn;
        }
        (
            loaded.world.creature_sheets(),
            cotoroid_core::determinism_hash(&events, &snap).unwrap(),
        )
    };
    let s = spec(&["beta:3"]);
    assert_eq!(run(&s), run(&s));
    // A different player changes the sheet and, through the condition, the run.
    let (sheets_a, hash_a) = run(&PlayerSpec::default());
    let (sheets_b, hash_b) = run(&spec(&["gamma"]));
    assert_ne!(sheets_a, sheets_b);
    assert_ne!(hash_a, hash_b);
    // The default spec spelled out gives the default run.
    assert_eq!(run(&spec(&["beta"])).1, hash_a);
}

#[test]
fn scripts_off_still_builds_sheets() {
    let m = full_module();
    let options = LoadOptions {
        scripts: cotoroid_core::script::ScriptConfig {
            mode: ScriptMode::Off,
            ..Default::default()
        },
    };
    let loaded = load_module_with_player(
        &m.manager(),
        SYNTHETIC_MODULE,
        0,
        &options,
        &spec(&["beta"]),
    )
    .unwrap();
    assert!(loaded.world.sheet(PLAYER).is_some());
    assert_eq!(loaded.world.sheet(CREATURE).unwrap().hit_dice(), 5);
}

// ---- properties --------------------------------------------------------------

mod props {
    use super::*;
    use proptest::prelude::*;

    const LABELS: [&str; 12] = [
        "ClassList",
        "Str",
        "Con",
        "HitPoints",
        "CurrentHitPoints",
        "MaxHitPoints",
        "ForcePoints",
        "CurrentForce",
        "Gender",
        "Race",
        "Plot",
        "Min1HP",
    ];

    fn value() -> impl Strategy<Value = Value> {
        prop_oneof![
            any::<u8>().prop_map(Value::Byte),
            any::<i16>().prop_map(Value::Short),
            any::<i32>().prop_map(Value::Int),
            any::<u32>().prop_map(Value::Dword),
            any::<f32>().prop_map(Value::Float),
            "[a-z]{0,5}".prop_map(Value::ExoString),
            proptest::collection::vec((any::<i32>(), any::<i16>()), 0..6).prop_map(|v| {
                Value::List(v.into_iter().map(|(c, l)| class_entry(c, l)).collect())
            }),
        ]
    }

    fn template() -> impl Strategy<Value = Struct> {
        proptest::collection::vec((0..LABELS.len(), value()), 0..14).prop_map(|fields| {
            let mut s = Struct::new(0);
            for (i, v) in fields {
                s.push(LABELS[i], v);
            }
            s
        })
    }

    proptest! {
        /// Any template, however malformed, gives a sheet within its
        /// invariants and never panics; the same input gives the same sheet.
        #[test]
        fn from_utc_never_panics_and_keeps_its_invariants(t in template(), i in template()) {
            let mut report = cotoroid_core::SheetReport::default();
            let a = CreatureSheet::from_utc(Some(&t), Some(&i), &mut report);
            let b = CreatureSheet::from_utc(Some(&t), Some(&i), &mut cotoroid_core::SheetReport::default());
            prop_assert_eq!(&a, &b);
            prop_assert!(a.classes.len() <= cotoroid_core::creature::MAX_CLASSES);
            prop_assert!(a.classes.iter().all(|e| e.level >= 1));
            let classes: std::collections::BTreeSet<_> = a.classes.iter().map(|e| e.class).collect();
            prop_assert_eq!(classes.len(), a.classes.len());
            prop_assert!(a.level_at(1) >= 0 && a.hit_dice() >= 0);
            let _ = a.is_dead();
        }
    }
}

/// Installs the synthetic rules tables and stores the Force points of
/// `full_creature` as the template base that settles to 20:
/// class 1 (Force die 6) has 3 levels, each adding Wisdom 13 (+1) and
/// Charisma 15 (+2), so the base is 11 and the current value, which moves
/// with the maximum, starts at 2 and settles to 11. Without class tables a
/// creature has no Force class and so no Force points.
fn force_user_rules(m: &mut TestModule) {
    let mut source = cotoroid_rules::testing::synthetic_source();
    for name in [
        "classes",
        "exptable",
        "xptable",
        "feat",
        "skills",
        "baseitems",
        "racialtypes",
        "creaturesize",
        "featgain",
        "classpowergain",
        "acbonus",
        "spells",
        "t_atk_a",
        "t_atk_b",
        "t_st_a",
        "t_st_b",
        "t_st_c",
    ] {
        let table = source.remove(name).expect("synthetic table");
        m.file(&format!("{name}.2da"), table.to_binary().expect("2da"));
    }
    m.set("syn_c.utc", "ForcePoints", Value::Short(11));
    m.set("syn_c.utc", "CurrentForce", Value::Short(2));
}
