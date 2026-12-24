// SPDX-License-Identifier: GPL-3.0-or-later

//! Companions as strong as the original's (ADR-0027 amendment 4) on the synthetic module with the synthetic rules
//! tables of `cotoroid-rules` (see `cotoroid_rules::testing` for the numbers
//! every expectation below was computed from by hand). Every script is
//! compiled by `Ncs::assemble`. No game content.
//!
//! The companions are Betas (class row 1; hit die 8, Force die 6) with
//! Constitution 10 (+0), Intelligence 10 (+0) and Dexterity 16 as their
//! highest ability. The experience table is 0, 1,000, 3,000, 6,000, 10,000,
//! 15,000 for levels 1 to 6.

use crate::combat_common;
use crate::party_common;
use crate::scripts_common;

use cotoroid_core::script::{ScriptConfig, ScriptMode};
use cotoroid_core::synthetic::SYNTHETIC_MODULE;
use cotoroid_core::{
    LevelUpPolicy, LoadOptions, PlayerSpec, World, determinism_hash, load_module_with_player,
};
use cotoroid_formats::gff::{Struct, Value};
use cotoroid_formats::twoda::TwoDa;
use cotoroid_protocol::{CommandOutcome, CoreCommand, CoreEvent, EntityId, LevelUpChoices};

use combat_common::add_rules_tables;
use party_common::{B, C, add_creature, by_tag, catalogue, player, run};
use scripts_common::{E, TestModule, call, d, s};

fn class_entry(class: i32, level: i16) -> Struct {
    let mut c = Struct::new(0);
    c.push("Class", Value::Int(class));
    c.push("ClassLevel", Value::Short(level));
    c
}

/// The module: the synthetic rules tables, two companions `B` and `C` (a
/// Beta of `level` with `experience`), a plot table.
fn module(level: i16, experience: i32) -> TestModule {
    let mut m = TestModule::new();
    add_rules_tables(&mut m);
    for (tag, at) in [B, C] {
        add_creature(&mut m, tag, at);
    }
    catalogue(&mut m);
    m.set(
        "syn_c.utc",
        "ClassList",
        Value::List(vec![class_entry(1, level)]),
    );
    m.set("syn_c.utc", "Experience", Value::Int(experience));
    for label in ["HitPoints", "CurrentHitPoints", "MaxHitPoints"] {
        m.set("syn_c.utc", label, Value::Short(20));
    }
    for (label, v) in [("Str", 10u8), ("Dex", 16), ("Con", 10), ("Int", 10)] {
        m.set("syn_c.utc", label, Value::Byte(v));
    }
    let mut plot = TwoDa::new(vec!["xp".into(), "label".into()]);
    plot.push_row(vec![Some("300".into()), Some("plot_a".into())]);
    m.file("plot.2da", plot.to_binary().expect("2da"));
    m
}

fn spec() -> PlayerSpec {
    PlayerSpec {
        classes: vec!["beta".parse().expect("class")],
        appearance: Some(0),
        ..PlayerSpec::default()
    }
}

fn load(m: &TestModule) -> World {
    load_module_with_player(
        &m.manager(),
        SYNTHETIC_MODULE,
        0,
        &LoadOptions {
            scripts: ScriptConfig {
                mode: ScriptMode::Strict,
                ..ScriptConfig::default()
            },
        },
        &spec(),
    )
    .expect("loads")
    .world
}

fn xp(w: &World, e: EntityId) -> i32 {
    w.sheet(e).expect("sheet").progression.experience
}

fn level(w: &World, e: EntityId) -> i32 {
    w.sheet(e).expect("sheet").hit_dice()
}

fn levels_gained(events: &[CoreEvent], who: EntityId) -> Vec<(i32, bool)> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::LevelGained {
                creature,
                level,
                automatic,
                ..
            } if *creature == who => Some((*level, *automatic)),
            _ => None,
        })
        .collect()
}

/// `AddPartyMember(2, B)` as a script statement.
fn join_b() -> scripts_common::St {
    d(
        "AddPartyMember",
        vec![E::I(2), call("GetObjectByTag", vec![s(B.0)])],
    )
}

fn pc() -> E {
    call("GetFirstPC", vec![])
}

fn tag_b() -> E {
    call("GetObjectByTag", vec![s(B.0)])
}

#[test]
fn a_member_who_joins_gets_the_share_of_the_players_experience_and_its_levels_follow_the_policy_cp_2()
 {
    let build = |policy| {
        let mut m = module(1, 0);
        m.script(
            "pa_load",
            vec![d("GiveXPToCreature", vec![pc(), E::I(6000)]), join_b()],
        );
        m.on_module_load("pa_load");
        let mut w = load(&m);
        w.set_level_up_policy(policy);
        w
    };
    // Manual: the join lifts the experience only. 6,000 * 80 % = 4,800,
    // which the table puts at level 3: the member has a pending level, like
    // the player, and nobody levels by itself.
    let mut w = build(LevelUpPolicy::Manual);
    let (p, b) = (player(), by_tag(&w, B.0));
    assert_eq!((level(&w, p), level(&w, b), xp(&w, b)), (1, 1, 0));
    let (events, _) = w.step(&[]);
    assert_eq!(xp(&w, b), 4800);
    assert_eq!((level(&w, b), level(&w, p)), (1, 1));
    assert_eq!(w.pending_level(b), Some(3));
    assert_eq!(w.pending_level(p), Some(4));
    assert_eq!(w.level_up_stats().xp_synced, 4800);
    assert!(levels_gained(&events, b).is_empty());
    // Automatic: both take their levels at the end of the tick, the member
    // by the recommended picks.
    let mut w = build(LevelUpPolicy::Automatic);
    let (p, b) = (player(), by_tag(&w, B.0));
    let (events, _) = w.step(&[]);
    assert_eq!((level(&w, b), level(&w, p)), (3, 4));
    assert_eq!(levels_gained(&events, b), vec![(2, true), (3, true)]);
    assert_eq!(w.level_up_stats().taken_for_members, 2);
    // Hit points: the template's 20 and 8 for each of the two levels, the
    // current points rise with the maximum.
    let sheet = w.sheet(b).expect("sheet");
    assert_eq!((sheet.max_hit_points, sheet.hit_points), (36, 36));
    // Granted feat 4 (`bb` at class level 2).
    assert!(sheet.progression.feats.contains(&4));
}

#[test]
fn experience_added_to_the_player_is_shared_with_the_members_at_eighty_percent_cp_1() {
    let mut m = module(1, 0);
    m.script(
        "pa_load",
        vec![
            join_b(),
            d("GiveXPToCreature", vec![pc(), E::I(2500)]),
            // Rounded down: 804.
            d("GiveXPToCreature", vec![pc(), E::I(1005)]),
            // Given to a member, and set: not shared.
            d("GiveXPToCreature", vec![tag_b(), E::I(100)]),
            d("SetXP", vec![pc(), E::I(4000)]),
        ],
    );
    m.on_module_load("pa_load");
    let mut w = load(&m);
    let (p, b, c) = (player(), by_tag(&w, B.0), by_tag(&w, C.0));
    let (events, _) = w.step(&[]);
    // C is not in the party and got nothing.
    assert_eq!((xp(&w, p), xp(&w, b), xp(&w, c)), (4000, 2904, 0));
    assert_eq!(w.level_up_stats().xp_shared, 2000 + 804);
    let member_changes: Vec<i32> = events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::ExperienceChanged {
                creature, change, ..
            } if *creature == b => Some(*change),
            _ => None,
        })
        .collect();
    assert_eq!(member_changes, vec![2000, 804, 100]);
}

#[test]
fn a_member_has_a_pending_level_that_the_level_up_command_takes_like_the_player_cp_3() {
    let m = module(1, 0);
    let mut w = load(&m);
    run(&mut w, 2);
    let (p, b) = (player(), by_tag(&w, B.0));
    assert_eq!(w.level_up_policy(), LevelUpPolicy::Manual);
    w.party_add_member(2, b).expect("joins");
    // 1,250 for the player, 1,000 for the member: both have level 2 pending
    // and nothing levels by itself.
    w.change_experience(p, 1250, false);
    run(&mut w, 3);
    assert_eq!((level(&w, b), level(&w, p)), (1, 1));
    assert_eq!((w.pending_level(b), w.pending_level(p)), (Some(2), Some(2)));
    // The screen's command takes the member's level, and the player's waits.
    let (events, _) = w.step(&[party_common::cmd(
        1,
        CoreCommand::LevelUp {
            actor: b,
            choices: LevelUpChoices {
                fill_automatic: true,
                ..LevelUpChoices::default()
            },
        },
    )]);
    assert_eq!(
        party_common::outcome(&events, 1),
        Some(CommandOutcome::Accepted { action: None })
    );
    assert_eq!(levels_gained(&events, b), vec![(2, false)]);
    // The screen's auto-fill for a member is the recommended picks too: one
    // rank in the class skill and one in the cross-class skill (the
    // table-order fill would put all three points into the class skill).
    let ranks = w.sheet(b).expect("sheet").progression.skills.clone();
    assert_eq!((ranks[0], ranks[1]), (1, 1), "{ranks:?}");
    assert_eq!((level(&w, b), level(&w, p)), (2, 1));
    assert_eq!((w.pending_level(b), w.pending_level(p)), (None, Some(2)));
    // A member outside the party is refused by the party check.
    let c = by_tag(&w, C.0);
    w.change_experience(c, 5000, false);
    let (events, _) = w.step(&[party_common::cmd(
        2,
        CoreCommand::LevelUp {
            actor: c,
            choices: LevelUpChoices::default(),
        },
    )]);
    assert!(matches!(
        party_common::outcome(&events, 2),
        Some(CommandOutcome::Rejected(_))
    ));
    assert_eq!(level(&w, c), 1);
}

#[test]
fn under_the_automatic_policy_a_member_levels_when_its_experience_arrives_and_a_dead_one_waits_cp_3()
 {
    let m = module(1, 0);
    let mut w = load(&m);
    w.set_level_up_policy(LevelUpPolicy::Automatic);
    run(&mut w, 2);
    let (p, b) = (player(), by_tag(&w, B.0));
    w.party_add_member(2, b).expect("joins");
    w.change_experience(p, 1250, false);
    assert_eq!(level(&w, b), 1, "not before the end of the tick");
    let (events, _) = w.step(&[]);
    assert_eq!(levels_gained(&events, b), vec![(2, true)]);
    assert_eq!((level(&w, b), level(&w, p)), (2, 2));
    // A creature outside the party does not level.
    let c = by_tag(&w, C.0);
    w.change_experience(c, 5000, false);
    run(&mut w, 2);
    assert_eq!(level(&w, c), 1);
    // A dead member waits: no refusal is counted. (69a: it gets up at the end
    // of that tick, after the policy ran, and takes its levels from the next.)
    w.change_experience(p, 10000, false);
    assert!(w.set_test_hit_points(b, 0));
    run(&mut w, 1);
    assert_eq!(level(&w, b), 2);
    assert!(w.level_up_stats().policy_refused.is_empty());
}

#[test]
fn a_member_is_never_lowered_and_a_template_above_its_experience_is_raised_to_its_level_cp_2() {
    // A level-3 template with no experience: the table's 3,000.
    let m = module(3, 0);
    let mut w = load(&m);
    run(&mut w, 2);
    let b = by_tag(&w, B.0);
    w.party_add_member(2, b).expect("joins");
    assert_eq!((xp(&w, b), level(&w, b)), (3000, 3));
    assert!(levels_gained(&w.step(&[]).0, b).is_empty());
    // A member whose own experience is above the share keeps it (a level-1
    // template with 9,000, which is level 4 by the table).
    let m = module(1, 9000);
    let mut w = load(&m);
    run(&mut w, 2);
    let (p, b) = (player(), by_tag(&w, B.0));
    w.change_experience(p, 1000, false);
    w.party_add_member(2, b).expect("joins");
    assert_eq!(xp(&w, b), 9000);
    assert_eq!((level(&w, b), w.pending_level(b)), (1, Some(4)));
}

#[test]
fn a_member_who_leaves_and_rejoins_catches_up_to_the_share_cp_2() {
    let m = module(1, 0);
    let mut w = load(&m);
    run(&mut w, 2);
    let (p, b) = (player(), by_tag(&w, B.0));
    w.party_add_member(2, b).expect("joins");
    w.change_experience(p, 1000, false);
    assert_eq!(xp(&w, b), 800);
    w.party_remove_member(2).expect("leaves");
    w.change_experience(p, 4000, false);
    assert_eq!(xp(&w, b), 800, "no share outside the party");
    w.party_add_member(2, b).expect("rejoins");
    assert_eq!(xp(&w, b), 4000, "80 % of 5,000");
    assert_eq!(w.pending_level(b), Some(3));
}

#[test]
fn members_pick_by_the_recommendation_and_the_player_keeps_the_table_policy_cp_4() {
    let m = module(1, 0);
    let mut w = load(&m);
    w.set_level_up_policy(LevelUpPolicy::Automatic);
    run(&mut w, 2);
    let (p, b) = (player(), by_tag(&w, B.0));
    w.party_add_member(2, b).expect("joins");
    // 12,500 for the player (level 5), 10,000 for the member (level 5).
    w.change_experience(p, 12500, false);
    run(&mut w, 2);
    assert_eq!((level(&w, p), level(&w, b)), (5, 5));
    let ranks = |e| w.sheet(e).expect("sheet").progression.skills.clone();
    // Skill 1 is Beta's one class skill (recommendation 1). The player's
    // table-order policy puts every point into it first; the member spreads
    // one rank a pass in recommendation order over the class skill and the
    // other skills (cross-class, cost 2).
    let (player_ranks, member_ranks) = (ranks(p), ranks(b));
    assert!(
        player_ranks[1] > member_ranks[1],
        "{player_ranks:?} {member_ranks:?}"
    );
    assert!(member_ranks[0] >= 1, "{member_ranks:?}");
    assert_eq!(w.level_up_stats().taken_by_policy, 4 + 4);
    assert_eq!(w.level_up_stats().taken_for_members, 4);
}

#[test]
fn a_members_ability_points_go_to_its_highest_ability_cp_7() {
    let m = module(1, 0);
    let mut w = load(&m);
    w.set_level_up_policy(LevelUpPolicy::Automatic);
    run(&mut w, 2);
    let (p, b) = (player(), by_tag(&w, B.0));
    w.change_experience(p, 10000, false);
    w.party_add_member(2, b).expect("joins");
    run(&mut w, 1);
    // 8,000: level 4, whose level grants one ability point (Dexterity 16).
    assert_eq!(level(&w, b), 4);
    let abilities = w.sheet(b).expect("sheet").abilities.to_array();
    assert_eq!(abilities, [10, 17, 10, 10, 10, 10]);
}

#[test]
fn plot_experience_goes_to_the_player_and_the_members_get_their_share_cp_1() {
    let mut m = module(1, 0);
    m.script(
        "pa_load",
        vec![
            d(
                "AddPartyMember",
                vec![E::I(2), call("GetObjectByTag", vec![s(B.0)])],
            ),
            d("GivePlotXP", vec![s("plot_a"), E::I(100)]),
        ],
    );
    m.on_module_load("pa_load");
    let mut w = load(&m);
    run(&mut w, 2);
    let (p, b) = (player(), by_tag(&w, B.0));
    // 300 for the player, 240 for the member (not 300 each).
    assert_eq!((xp(&w, p), xp(&w, b)), (300, 240));
}

/// A plot award reaches a
/// companion of the party table outside the party as well; experience the
/// player gains otherwise (a kill, `GiveXPToCreature`) does not.
#[test]
fn plot_experience_reaches_a_companion_outside_the_party() {
    let mut m = module(1, 0);
    m.script(
        "pa_load",
        vec![
            d(
                "AddPartyMember",
                vec![E::I(2), call("GetObjectByTag", vec![s(B.0)])],
            ),
            d(
                "AddAvailableNPCByObject",
                vec![E::I(3), call("GetObjectByTag", vec![s(C.0)])],
            ),
            d("GivePlotXP", vec![s("plot_a"), E::I(100)]),
        ],
    );
    m.on_module_load("pa_load");
    let mut w = load(&m);
    run(&mut w, 2);
    let (p, b, c) = (player(), by_tag(&w, B.0), by_tag(&w, C.0));
    assert!(!w.control().in_party(c), "C is available, not a member");
    assert_eq!((xp(&w, p), xp(&w, b), xp(&w, c)), (300, 240, 240));
    // Other experience of the player stays with the active party.
    w.change_experience(p, 1000, false);
    assert_eq!((xp(&w, p), xp(&w, b), xp(&w, c)), (1300, 1040, 240));
}

/// The module with slot 2 made available from the companion template.
fn with_available() -> TestModule {
    let mut m = module(1, 0);
    let utc = m.current("syn_c.utc").expect("template");
    m.file("sw_t.utc", utc);
    m.set("sw_t.utc", "Tag", Value::ExoString("SW_T".to_owned()));
    m.script(
        "pa_load",
        vec![d("AddAvailableNPCByTemplate", vec![E::I(2), s("sw_t")])],
    );
    m.on_module_load("pa_load");
    m
}

#[test]
fn a_switch_to_a_new_companion_raises_it_and_the_main_character_earns_in_full_meanwhile_cp_9() {
    let mut w = load(&with_available());
    w.set_game_for_test(cotoroid_resources::GameId::K2);
    run(&mut w, 2);
    w.change_experience(player(), 6000, false);
    assert!(w.party_switch_character(2));
    run(&mut w, 1);
    let c = by_tag(&w, "SW_T");
    assert_eq!(w.player(), Some(c));
    assert_eq!(xp(&w, c), 4800, "80 % of the main character's");
    assert_eq!(level(&w, c), 1, "the levels are pending");
    // What is earned now is the main character's, 80 % the companion's.
    assert!(w.change_experience(c, 1000, false));
    assert_eq!(xp(&w, c), 5600);
    assert!(w.award_plot_experience(500));
    assert_eq!(xp(&w, c), 6000);
    assert!(w.party_switch_character(-1));
    run(&mut w, 2);
    let pc = w.player().expect("the main character");
    assert_eq!(xp(&w, pc), 7500);
    // The companion waits at the table as it was (amendment 40); a switch to
    // it raises nothing.
    assert_eq!(w.party().slot(2).and_then(|s| s.entity), None);
    w.change_experience(pc, 10_000, false);
    assert!(w.party_switch_character(2));
    run(&mut w, 1);
    assert_eq!(xp(&w, by_tag(&w, "SW_T")), 6000);
}

#[test]
fn the_companion_of_the_table_takes_the_place_of_a_stand_in() {
    let mut m = module(1, 0);
    // The body the script destroys goes; another copy of the template, left
    // standing, is the stand-in.
    m.script(
        "pa_load",
        vec![
            d("GiveXPToCreature", vec![pc(), E::I(6000)]),
            d("DestroyObject", vec![tag_b(), E::F(0.0)]),
            d("AddAvailableNPCByTemplate", vec![E::I(2), s("syn_c")]),
            d("SwitchPlayerCharacter", vec![E::I(2)]),
        ],
    );
    m.on_module_load("pa_load");
    let mut w = load(&m);
    w.set_game_for_test(cotoroid_resources::GameId::K2);
    let copies: Vec<EntityId> = w
        .module_view()
        .expect("a module")
        .entities
        .iter()
        .filter(|e| e.template.as_deref() == Some("syn_c"))
        .map(|e| e.id)
        .collect();
    let b = by_tag(&w, B.0);
    let spots: Vec<_> = copies.iter().map(|e| w.placement(*e)).collect();
    run(&mut w, 2);
    let plays = w.player().expect("a player");
    assert!(!copies.contains(&plays) && plays != player());
    assert_eq!(xp(&w, plays), 4800, "raised, as one made from the table");
    let gone: Vec<usize> = (0..copies.len())
        .filter(|i| w.placement(copies[*i]).is_none())
        .collect();
    assert_eq!(gone.len(), 2, "the destroyed one and the stand-in");
    let place = w.placement(plays).map(|p| p.0);
    assert!(
        gone.iter()
            .any(|i| copies[*i] != b && spots[*i].map(|p| p.0) == place)
    );
}

/// The script that switches takes the place of the creature it was given
/// before: another companion is made there (KotOR II's rescue on the yacht).
#[test]
fn the_handle_of_the_main_character_set_aside_still_has_a_place() {
    let mut m = with_available();
    let utc = m.current("syn_c.utc").expect("template");
    m.file("sw_u.utc", utc);
    m.set("sw_u.utc", "Tag", Value::ExoString("SW_U".to_owned()));
    let body = vec![
        scripts_common::St::Local(pc()),
        d("AddAvailableNPCByTemplate", vec![E::I(2), s("sw_t")]),
        d("AddAvailableNPCByTemplate", vec![E::I(3), s("sw_u")]),
        d("SwitchPlayerCharacter", vec![E::I(2)]),
        d(
            "SpawnAvailableNPC",
            vec![E::I(3), call("GetLocation", vec![E::Var(0)])],
        ),
    ];
    m.script("pa_load", body);
    let mut w = load(&m);
    w.set_game_for_test(cotoroid_resources::GameId::K2);
    let stood = w.placement(player()).map(|p| p.0);
    run(&mut w, 1);
    let made = by_tag(&w, "SW_U");
    assert_eq!(w.placement(made).map(|p| p.0), stood);
}

/// A module has the kits of the templates its scripts name, so a companion who
/// joined by object may have none: after the switch back they stand there as
/// they were, not lost.
#[test]
fn a_companion_added_by_object_is_kept_by_the_switch_back() {
    let mut m = module(1, 0);
    m.script(
        "pa_load",
        vec![d("AddAvailableNPCByObject", vec![E::I(2), tag_b()])],
    );
    m.on_module_load("pa_load");
    m.script(
        "pa_make",
        vec![d(
            "SpawnAvailableNPC",
            vec![E::I(2), call("GetLocation", vec![pc()])],
        )],
    );
    m.hook("module.ifo", "Mod_OnUsrDefined", "pa_make");
    let mut w = load(&m);
    w.set_game_for_test(cotoroid_resources::GameId::K2);
    run(&mut w, 2);
    let b = by_tag(&w, B.0);
    w.change_experience(b, 5000, true);
    assert!(w.set_test_hit_points(b, 7));
    assert!(w.party_switch_character(2));
    run(&mut w, 1);
    assert!(w.party_switch_character(-1));
    run(&mut w, 2);
    // (Amendment 40) In KotOR II they wait at the table until a script makes
    // them again.
    let standing = |w: &World| w.party().slot(2).and_then(|s| s.entity);
    assert_eq!(standing(&w), None);
    let next = w.tick().0 + 1;
    assert!(w.force_script(next, "pa_make", cotoroid_protocol::ScriptObject::Module));
    run(&mut w, 2);
    let back = standing(&w).expect("made again as they were");
    assert!(w.player() != Some(back) && !w.control().in_party(back));
    let sheet = w.sheet(back).expect("a sheet");
    assert_eq!((sheet.progression.experience, sheet.hit_points), (5000, 7));
}

#[test]
fn kotor_two_raises_a_companion_spawned_from_the_table_and_kotor_one_does_not_cp_9() {
    for (game, expected) in [
        (cotoroid_resources::GameId::K2, 4800),
        (cotoroid_resources::GameId::K1, 0),
    ] {
        let mut m = with_available();
        m.script(
            "pa_load",
            vec![
                d("AddAvailableNPCByTemplate", vec![E::I(2), s("sw_t")]),
                d("GiveXPToCreature", vec![pc(), E::I(6000)]),
                d(
                    "SpawnAvailableNPC",
                    vec![E::I(2), call("GetLocation", vec![pc()])],
                ),
            ],
        );
        let mut w = load(&m);
        w.set_game_for_test(game);
        run(&mut w, 2);
        let c = by_tag(&w, "SW_T");
        assert!(!w.control().in_party(c));
        assert_eq!(xp(&w, c), expected, "{game:?}");
    }
}

#[test]
fn the_levels_of_a_world_with_members_are_deterministic_cp_8() {
    let build = || {
        let m = module(1, 0);
        let mut w = load(&m);
        let mut events = Vec::new();
        events.extend(w.step(&[]).0);
        let (p, b) = (player(), by_tag(&w, B.0));
        w.party_add_member(2, b).expect("joins");
        w.change_experience(p, 9000, false);
        for _ in 0..5 {
            events.extend(w.step(&[]).0);
        }
        determinism_hash(&events, &w.snapshot()).expect("hash")
    };
    assert_eq!(build(), build());
}

#[test]
fn a_conversation_power_is_offered_to_the_player_and_never_to_a_member() {
    // PowerOne's blank `range` makes it a conversation power; PowerTwo has a
    // range. Both are learnable at level 2 by a Beta.
    let mut m = module(1, 0);
    let spells = cotoroid_rules::testing::table(
        &[
            "label",
            "name",
            "forcepoints",
            "masterspell",
            "usertype",
            "range",
        ],
        &[
            &["PowerOne", "50", "0", "****", "1", "****"],
            &["PowerTwo", "51", "1", "****", "1", "M"],
        ],
    );
    m.file("spells.2da", spells.to_binary().expect("2da"));
    let mut w = load(&m);
    run(&mut w, 2);
    let (p, b) = (player(), by_tag(&w, B.0));
    w.party_add_member(2, b).expect("joins");
    w.change_experience(p, 1250, false);
    run(&mut w, 3);
    let offered = |w: &World, who: EntityId| -> Vec<i32> {
        let view = w.level_up_options(who).expect("options");
        view.classes
            .iter()
            .find(|c| c.class.row == 1)
            .expect("beta")
            .powers
            .iter()
            .map(|r| r.row)
            .collect()
    };
    assert_eq!(offered(&w, p), vec![0, 1]);
    assert_eq!(offered(&w, b), vec![1]);
    // The member's automatic picks and a named pick leave it out too.
    let (events, _) = w.step(&[party_common::cmd(
        1,
        CoreCommand::LevelUp {
            actor: b,
            choices: LevelUpChoices {
                powers: vec![0],
                fill_automatic: true,
                ..LevelUpChoices::default()
            },
        },
    )]);
    assert!(matches!(
        party_common::outcome(&events, 1),
        Some(CommandOutcome::Rejected(_))
    ));
    let (events, _) = w.step(&[party_common::cmd(
        2,
        CoreCommand::LevelUp {
            actor: b,
            choices: LevelUpChoices {
                fill_automatic: true,
                ..LevelUpChoices::default()
            },
        },
    )]);
    assert_eq!(
        party_common::outcome(&events, 2),
        Some(CommandOutcome::Accepted { action: None })
    );
    assert!(!w.knows_power(b, 0));
}
