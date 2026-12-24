// SPDX-License-Identifier: GPL-3.0-or-later

//! Factions and reputation (ADR-0024, `specs/perception.md` section 1): a
//! synthetic `repute.2da`, creature templates with faction ids, `hostility`,
//! every faction routine through `Ncs::assemble` and the synthetic
//! `nwscript.nss`, adjustments, serde and determinism. Nothing here comes
//! from game content.

use crate::perception_common;
use crate::scripts_common;

use cotoroid_core::{Hostility, hostility};
use cotoroid_formats::gff::Value;
use cotoroid_protocol::EntityId;

use perception_common::*;
use scripts_common::{E, TestModule, call, d, h};

const A: &str = "SYN_A";
const B: &str = "SYN_B";
const C: &str = "SYN_C3";

/// Player (faction 0); `SYN_CREATURE` (faction 3); `SYN_A` (faction 1: hostile
/// to the player); `SYN_B` (2: friendly); `SYN_C3` (3: neutral); a second
/// faction-1 creature `SYN_A2`.
fn fixture() -> TestModule {
    let mut m = module();
    add_creature(&mut m, "syn_a", A, (1.5, 0.5, 0.0), 1, None);
    add_creature(&mut m, "syn_b", B, (0.5, 2.5, 0.0), 2, None);
    add_creature(&mut m, "syn_c3", C, (2.5, 0.5, 0.0), 3, None);
    add_creature(&mut m, "syn_a2", "SYN_A2", (1.5, 3.5, 0.0), 1, None);
    m
}

fn id(world: &cotoroid_core::World, tag: &str) -> EntityId {
    by_tag(world, tag)
}

#[test]
fn hostility_follows_the_matrix_and_the_player_row_is_mirrored() {
    let w = load(&fixture()).world;
    let (a, b, c) = (id(&w, A), id(&w, B), id(&w, C));
    assert_eq!(hostility(&w, PLAYER, a), Hostility::Hostile);
    assert_eq!(
        hostility(&w, a, PLAYER),
        Hostility::Hostile,
        "mirrored column"
    );
    assert_eq!(hostility(&w, PLAYER, b), Hostility::Friendly);
    assert_eq!(hostility(&w, b, PLAYER), Hostility::Friendly);
    assert_eq!(hostility(&w, PLAYER, c), Hostility::Neutral);
    assert_eq!(hostility(&w, c, PLAYER), Hostility::Neutral);
}

#[test]
fn hostility_is_directed() {
    let w = load(&fixture()).world;
    let (b, c) = (id(&w, B), id(&w, C));
    // Faction 3 feels hostile to faction 2; faction 2 is neutral to faction 3.
    assert_eq!(hostility(&w, c, b), Hostility::Hostile);
    assert_eq!(hostility(&w, b, c), Hostility::Neutral);
}

#[test]
fn a_creature_and_its_own_faction_are_friendly() {
    let w = load(&fixture()).world;
    let a = id(&w, A);
    let a2 = id(&w, "SYN_A2");
    assert_eq!(hostility(&w, a, a2), Hostility::Friendly);
    assert_eq!(hostility(&w, a, a), Hostility::Friendly);
    assert!(w.same_faction(a, a2));
    assert!(!w.same_faction(a, PLAYER));
}

#[test]
fn objects_without_a_faction_and_unknown_handles_are_neutral() {
    let w = load(&fixture()).world;
    let door = id(&w, "SYN_DOOR");
    let ghost = EntityId::new(9_999, 0);
    for (x, y) in [
        (PLAYER, door),
        (door, PLAYER),
        (door, door),
        (PLAYER, ghost),
        (ghost, PLAYER),
        (ghost, ghost),
    ] {
        assert_eq!(hostility(&w, x, y), Hostility::Neutral, "{x:?} {y:?}");
    }
    assert_eq!(w.faction_of(door), None);
    assert_eq!(w.reputation_of(PLAYER, door), None);
}

#[test]
fn a_faction_outside_the_table_is_neutral_and_counted() {
    let mut m = fixture();
    add_creature(&mut m, "syn_far", "SYN_FAR", (3.0, 3.5, 0.0), 17, None);
    let loaded = load(&m);
    let far = id(&loaded.world, "SYN_FAR");
    assert_eq!(hostility(&loaded.world, PLAYER, far), Hostility::Neutral);
    assert_eq!(hostility(&loaded.world, far, PLAYER), Hostility::Neutral);
    assert_eq!(loaded.report.factions.creatures_outside_table, 1);
}

#[test]
fn without_repute_everything_is_neutral() {
    let mut m = fixture();
    m.remove("repute.2da");
    let loaded = load(&m);
    assert!(!loaded.report.factions.table_read);
    let a = id(&loaded.world, A);
    assert_eq!(hostility(&loaded.world, PLAYER, a), Hostility::Neutral);
}

#[test]
fn the_report_counts_the_table() {
    let r = load(&fixture()).report.factions;
    assert!(r.table_read);
    assert_eq!((r.factions, r.columns, r.cells), (4, 3, 12));
    assert_eq!((r.cells_unreadable, r.cells_clamped), (0, 0));
    // The synthetic columns are named a, b, c; the rows A, B, C: they match.
    assert_eq!(r.header_mismatches, 0);
}

#[test]
fn a_creature_template_faction_is_the_sheet_faction() {
    let w = load(&fixture()).world;
    assert_eq!(w.faction_of(PLAYER), Some(0));
    assert_eq!(w.faction_of(SYN_CREATURE), Some(3));
    assert_eq!(w.faction_of(id(&w, A)), Some(1));
    assert_eq!(w.sheet(id(&w, B)).expect("sheet").faction, 2);
}

// ---- routines ----------------------------------------------------------------------------

fn object(tag: &str) -> E {
    obj(tag)
}

#[test]
fn get_is_enemy_friend_neutral_read_how_the_source_feels() {
    let mut m = fixture();
    let (_, n) = probe(
        &mut m,
        vec![
            call("GetIsEnemy", vec![object(A), pc()]),
            call("GetIsEnemy", vec![object(B), pc()]),
            call("GetIsFriend", vec![object(B), pc()]),
            call("GetIsFriend", vec![object(A), pc()]),
            call("GetIsNeutral", vec![object(C), pc()]),
            call("GetIsNeutral", vec![object(A), pc()]),
            // Directed: source SYN_C3 (faction 3) towards SYN_B (2) is hostile.
            call("GetIsEnemy", vec![object(B), object(C)]),
            call("GetIsEnemy", vec![object(C), object(B)]),
        ],
    );
    assert_eq!(n, vec![1, 0, 1, 0, 1, 0, 1, 0]);
}

#[test]
fn the_faction_routines_answer_false_for_invalid_objects_and_neutral_for_non_creatures() {
    let mut m = fixture();
    let (_, n) = probe(
        &mut m,
        vec![
            call("GetIsEnemy", vec![E::Invalid, pc()]),
            call("GetIsEnemy", vec![object(A), E::Invalid]),
            call("GetIsFriend", vec![object("SYN_DOOR"), pc()]),
            call("GetIsNeutral", vec![object("SYN_DOOR"), pc()]),
            call("GetFactionEqual", vec![E::Invalid, pc()]),
            call(
                "GetFactionEqual",
                vec![object("SYN_DOOR"), object("SYN_DOOR")],
            ),
        ],
    );
    // An invalid object is nobody's enemy, friend or neutral. A door has no
    // faction: not a friend, neutral (the attitude of `hostility`), and not
    // "equal" to anything.
    assert_eq!(n, vec![0, 0, 0, 1, 0, 0]);
}

#[test]
fn get_faction_equal_compares_faction_ids() {
    let mut m = fixture();
    let (_, n) = probe(
        &mut m,
        vec![
            call("GetFactionEqual", vec![object(A), object("SYN_A2")]),
            call("GetFactionEqual", vec![object(A), object(B)]),
            call("GetFactionEqual", vec![object(C), object("SYN_CREATURE")]),
            call("GetFactionEqual", vec![pc(), object(A)]),
        ],
    );
    assert_eq!(n, vec![1, 0, 1, 0]);
}

#[test]
fn get_reputation_returns_zero_to_a_hundred_and_minus_one_for_invalid() {
    let mut m = fixture();
    let (_, n) = probe(
        &mut m,
        vec![
            call("GetReputation", vec![pc(), object(A)]),
            call("GetReputation", vec![object(A), pc()]),
            call("GetReputation", vec![pc(), object(B)]),
            call("GetReputation", vec![object(C), object(B)]),
            call("GetReputation", vec![object(B), object(C)]),
            call("GetReputation", vec![E::Invalid, pc()]),
            call("GetReputation", vec![pc(), E::Invalid]),
            // A valid object with no faction: the neutral 50.
            call("GetReputation", vec![object("SYN_DOOR"), pc()]),
        ],
    );
    assert_eq!(n, vec![0, 0, 100, 0, 50, -1, -1, 50]);
}

#[test]
fn adjust_reputation_changes_one_direction_and_stays_in_range() {
    let mut m = fixture();
    m.script(
        "t_adjust",
        vec![
            // How SYN_B's faction (2) feels about SYN_C3's (3): 50 - 60 -> 0.
            d("AdjustReputation", vec![object(C), object(B), E::I(-60)]),
            // How SYN_C3's faction feels about SYN_B's: 0 + 500 -> 100 (the
            // adjustment is limited to 100 first).
            d("AdjustReputation", vec![object(B), object(C), E::I(500)]),
            // Same faction on both sides: ignored.
            d(
                "AdjustReputation",
                vec![object("SYN_A2"), object(A), E::I(-100)],
            ),
            // Invalid object: ignored.
            d("AdjustReputation", vec![E::Invalid, object(A), E::I(-100)]),
            d(
                "SetLocalNumber",
                vec![
                    call("GetModule", vec![]),
                    E::I(0),
                    call("GetReputation", vec![object(B), object(C)]),
                ],
            ),
            d(
                "SetLocalNumber",
                vec![
                    call("GetModule", vec![]),
                    E::I(1),
                    call("GetReputation", vec![object(C), object(B)]),
                ],
            ),
            d(
                "SetLocalNumber",
                vec![
                    call("GetModule", vec![]),
                    E::I(2),
                    call("GetFactionAverageReputation", vec![object(B), object(C)]),
                ],
            ),
            d(
                "SetLocalNumber",
                vec![
                    call("GetModule", vec![]),
                    E::I(3),
                    call("GetReputation", vec![object(A), object("SYN_A2")]),
                ],
            ),
        ],
    );
    m.on_module_load("t_adjust");
    let mut loaded = load(&m);
    run(&mut loaded.world, 3);
    let n = &loaded
        .world
        .scripts()
        .expect("scripts")
        .module
        .locals
        .numbers;
    assert_eq!(n[&1], 100, "faction 3 towards faction 2 went from 0 to 100");
    assert_eq!(
        n.get(&0).copied().unwrap_or(0),
        0,
        "faction 2 towards 3 went to 0"
    );
    assert_eq!(n.get(&2).copied().unwrap_or(0), 0, "the faction average");
    assert_eq!(n[&3], 100, "same-faction adjustments are ignored");
    let w = &loaded.world;
    let (b, c) = (id(w, B), id(w, C));
    assert_eq!(hostility(w, b, c), Hostility::Hostile);
    assert_eq!(hostility(w, c, b), Hostility::Friendly);
    assert_eq!(w.factions().adjustments(), vec![((2, 3), 0), ((3, 2), 100)]);
}

/// ADR-0024 amendment 20: the player faction has no column, so a pair with it
/// has no direction. A script that turns a faction against the player (the
/// faction's view of the player) turns the player against it too, so the
/// party can fight back; the change is kept once, as the player's entry.
#[test]
fn a_faction_turned_against_the_player_is_hostile_both_ways() {
    let mut m = fixture();
    m.script(
        "t_turn",
        vec![d(
            "AdjustReputation",
            vec![call("GetFirstPC", vec![]), object(B), E::I(-100)],
        )],
    );
    m.on_module_load("t_turn");
    let mut loaded = load(&m);
    run(&mut loaded.world, 3);
    let w = &loaded.world;
    let b = id(w, B);
    assert_eq!(hostility(w, b, PLAYER), Hostility::Hostile);
    assert_eq!(
        hostility(w, PLAYER, b),
        Hostility::Hostile,
        "the player sees the faction as it sees the player"
    );
    assert_eq!(w.factions().adjustments(), vec![((0, 2), 0)]);
}

/// The other direction (the player's view of a faction) moves the faction's
/// view of the player too, and adjusting back to the table drops the pair.
#[test]
fn the_players_view_of_a_faction_moves_the_factions_view_of_the_player() {
    let mut m = fixture();
    m.script(
        "t_turn",
        vec![
            d(
                "AdjustReputation",
                vec![object(C), call("GetFirstPC", vec![]), E::I(-50)],
            ),
            d(
                "SetLocalNumber",
                vec![
                    call("GetModule", vec![]),
                    E::I(0),
                    call("GetReputation", vec![object(C), call("GetFirstPC", vec![])]),
                ],
            ),
            d(
                "AdjustReputation",
                vec![call("GetFirstPC", vec![]), object(C), E::I(50)],
            ),
        ],
    );
    m.on_module_load("t_turn");
    let mut loaded = load(&m);
    run(&mut loaded.world, 3);
    let n = &loaded
        .world
        .scripts()
        .expect("scripts")
        .module
        .locals
        .numbers;
    assert_eq!(
        n.get(&0).copied().unwrap_or(0),
        0,
        "the faction went hostile"
    );
    let w = &loaded.world;
    assert_eq!(hostility(w, PLAYER, id(w, C)), Hostility::Neutral);
    assert!(w.factions().adjustments().is_empty(), "back at the table");
}

/// A save made before amendment 20 holds the faction's view of the player as
/// `(f, 0)`: it restores as it was and reads both ways.
#[test]
fn an_earlier_faction_to_player_adjustment_reads_both_ways() {
    let mut w = load(&fixture()).world;
    w.restore_faction_adjustments(&[((2, 0), 0)]);
    assert_eq!(w.factions().adjustments(), vec![((2, 0), 0)]);
    let b = id(&w, B);
    assert_eq!(hostility(&w, b, PLAYER), Hostility::Hostile);
    assert_eq!(hostility(&w, PLAYER, b), Hostility::Hostile);
}

#[test]
fn change_to_standard_faction_changes_hostility() {
    let m = fixture();
    let w = load(&m).world;
    assert_eq!(
        hostility(&w, PLAYER, id(&w, A)),
        Hostility::Hostile,
        "before"
    );
    let mut m2 = m.clone();
    m2.script(
        "t_join",
        vec![
            d("ChangeToStandardFaction", vec![object(A), E::I(2)]),
            d(
                "SetLocalNumber",
                vec![
                    call("GetModule", vec![]),
                    E::I(0),
                    call("GetIsFriend", vec![object(A), pc()]),
                ],
            ),
            d(
                "SetLocalNumber",
                vec![
                    call("GetModule", vec![]),
                    E::I(1),
                    call("GetFactionEqual", vec![object(A), object(B)]),
                ],
            ),
        ],
    );
    m2.on_module_load("t_join");
    let mut loaded = load(&m2);
    run(&mut loaded.world, 3);
    let n = &loaded
        .world
        .scripts()
        .expect("scripts")
        .module
        .locals
        .numbers;
    assert_eq!((n[&0], n[&1]), (1, 1));
    let a = id(&loaded.world, A);
    assert_eq!(hostility(&loaded.world, PLAYER, a), Hostility::Friendly);
}

#[test]
fn adjustments_round_trip_through_serde_and_restore() {
    let mut m = fixture();
    m.script(
        "t_adjust",
        vec![d("AdjustReputation", vec![object(C), object(B), E::I(-30)])],
    );
    m.on_module_load("t_adjust");
    let mut loaded = load(&m);
    run(&mut loaded.world, 2);
    let saved = loaded.world.factions().adjustments();
    assert_eq!(saved, vec![((2, 3), 20)]);
    let json = serde_json::to_string(&saved).expect("json");
    let back: Vec<((i32, i32), u8)> = serde_json::from_str(&json).expect("back");
    let mut fresh = load(&fixture());
    assert!(fresh.world.factions().adjustments().is_empty());
    fresh.world.restore_faction_adjustments(&back);
    assert_eq!(fresh.world.factions().adjustments(), saved);
    let (b, c) = (id(&fresh.world, B), id(&fresh.world, C));
    assert_eq!(fresh.world.reputation_of(b, c), Some(20));
    // A value equal to the table's is not stored; a value above 100 is
    // clamped.
    fresh
        .world
        .restore_faction_adjustments(&[((2, 3), 50), ((1, 2), 200)]);
    assert_eq!(fresh.world.factions().adjustments(), vec![((1, 2), 100)]);
}

#[test]
fn the_player_faction_of_the_default_player_is_zero_and_other_templates_keep_theirs() {
    let mut m = fixture();
    m.set("syn_a.utc", "FactionID", Value::Word(9));
    let w = load(&m).world;
    assert_eq!(w.faction_of(id(&w, A)), Some(9));
    assert_eq!(w.faction_of(PLAYER), Some(0));
    let _ = h::PLAYER;
}

#[test]
fn affordances_report_hostility_for_creatures_only() {
    let w = load(&fixture()).world;
    let entries = w.affordances(PLAYER);
    let hostile_of = |tag: &str| {
        let target = id(&w, tag);
        entries
            .iter()
            .find(|e| e.target == target)
            .map(|e| e.hostile)
            .expect("listed")
    };
    assert_eq!(hostile_of(A), Some(true));
    assert_eq!(hostile_of(B), Some(false));
    assert_eq!(hostile_of(C), Some(false), "neutral is not hostile");
    assert!(
        entries
            .iter()
            .filter(|e| e.kind != cotoroid_protocol::EntityKind::Creature)
            .all(|e| e.hostile.is_none()),
        "doors and placeables carry no hostility"
    );
}

// ---- SurrenderToEnemies ----------------------------------

/// Runs `SurrenderToEnemies` as `who` from the module-load script and returns
/// the world after a few ticks.
fn surrender_as(m: &mut TestModule, who: E) -> cotoroid_core::World {
    m.script(
        "t_surrender",
        vec![d(
            "AssignCommand",
            vec![
                who,
                scripts_common::act(vec![d("SurrenderToEnemies", vec![])]),
            ],
        )],
    );
    m.on_module_load("t_surrender");
    let mut loaded = load(m);
    run(&mut loaded.world, 4);
    loaded.world
}

/// `SYN_C3` (faction 3) is hostile to `SYN_B` (faction 2) and 2.8 m from it.
#[test]
fn surrender_to_enemies_makes_the_enemies_in_reach_neutral_towards_the_caller() {
    let mut m = fixture();
    let w = surrender_as(&mut m, object(B));
    let (b, c) = (id(&w, B), id(&w, C));
    assert_eq!(hostility(&w, c, b), Hostility::Neutral);
    // The faction table is untouched: the change stands between the creatures
    // (ADR-0012 amendment 14).
    assert_eq!(w.factions().adjustments(), vec![]);
    assert_eq!(hostility(&w, b, c), Hostility::Neutral);
}

#[test]
fn surrender_to_enemies_leaves_what_is_beyond_ten_metres_and_a_player_caller_alone() {
    // The caller is far from every enemy (the template creature of faction 3
    // stands near the origin).
    let mut m = module();
    add_creature(&mut m, "syn_b", B, (40.5, 40.5, 0.0), 2, None);
    add_creature(&mut m, "syn_c3", C, (41.5, 70.5, 0.0), 3, None);
    let w = surrender_as(&mut m, object(B));
    assert_eq!(w.factions().adjustments(), vec![]);
    assert_eq!(hostility(&w, id(&w, C), id(&w, B)), Hostility::Hostile);
    // The player calls it: nothing happens.
    let mut m = fixture();
    let w = surrender_as(&mut m, call("GetFirstPC", vec![]));
    assert_eq!(w.factions().adjustments(), vec![]);
    // A friend of the caller is not an enemy and is not touched.
    let mut m = fixture();
    let w = surrender_as(&mut m, object(C));
    assert_eq!(w.factions().adjustments(), vec![]);
}

/// The party is one side of a surrender at any distance (ADR-0012 amendment 15):
/// its actions are not cleared, but neither it nor the caller is hostile any more.
#[test]
fn a_surrender_reaches_the_party_beyond_ten_metres() {
    let mut m = module();
    add_creature(&mut m, "syn_a", A, (40.5, 40.5, 0.0), 1, None);
    let w = surrender_as(&mut m, object(A));
    let b = id(&w, A);
    assert_eq!(hostility(&w, PLAYER, b), Hostility::Neutral);
    assert_eq!(hostility(&w, b, PLAYER), Hostility::Neutral);
    assert_eq!(w.factions().adjustments(), vec![]);
}

/// The party is one side of a surrender as the party is now (ADR-0012
/// amendment 20): a companion that joins after the caller surrendered to the
/// player is neutral with the caller too, both ways, while another creature of
/// the caller's faction stays hostile to it.
#[test]
fn a_surrender_to_the_party_covers_a_member_who_joins_later() {
    // The companion-to-be stands beyond ten metres, so it makes no pair of
    // its own when the caller surrenders.
    let mut m = module();
    add_creature(&mut m, "syn_a", A, (1.5, 0.5, 0.0), 1, None);
    add_creature(&mut m, "syn_a2", "SYN_A2", (1.5, 3.5, 0.0), 1, None);
    add_creature(&mut m, "syn_b", B, (40.5, 40.5, 0.0), 2, None);
    m.script(
        "t_join",
        vec![
            d(
                "AssignCommand",
                vec![
                    object(A),
                    scripts_common::act(vec![d("SurrenderToEnemies", vec![])]),
                ],
            ),
            d(
                "DelayCommand",
                vec![
                    E::F(2.0),
                    scripts_common::act(vec![d("AddPartyMember", vec![E::I(2), object(B)])]),
                ],
            ),
        ],
    );
    m.on_module_load("t_join");
    let mut loaded = load(&m);
    run(&mut loaded.world, 30);
    {
        let w = &loaded.world;
        let (a, b) = (id(w, A), id(w, B));
        assert_eq!(hostility(w, PLAYER, a), Hostility::Neutral, "surrendered");
        assert!(!w.control().in_party(b), "not joined yet");
    }
    run(&mut loaded.world, 120);
    let w = &loaded.world;
    let (a, a2, b) = (id(w, A), id(w, "SYN_A2"), id(w, B));
    assert!(w.control().in_party(b), "the companion joined");
    assert_eq!(w.faction_of(b), Some(0), "in the player's faction");
    assert_eq!(hostility(w, b, a), Hostility::Neutral);
    assert_eq!(hostility(w, a, b), Hostility::Neutral);
    assert_eq!(hostility(w, b, a2), Hostility::Hostile);
    assert_eq!(hostility(w, a2, b), Hostility::Hostile);
    assert_eq!(w.factions().adjustments(), vec![]);
}

/// The cantina's duels take the companions out of the party for the fight and
/// put them back only after the closing scene (ADR-0012 amendment 21). A
/// companion out of the party keeps the player's faction, and a surrender to
/// the player covers it at once, before it rejoins; another creature of the
/// caller's faction stays hostile to it.
#[test]
fn a_surrender_to_the_party_covers_a_companion_out_of_the_party() {
    let mut m = module();
    add_creature(&mut m, "syn_a", A, (1.5, 0.5, 0.0), 1, None);
    add_creature(&mut m, "syn_a2", "SYN_A2", (1.5, 3.5, 0.0), 1, None);
    add_creature(&mut m, "syn_b", B, (40.5, 40.5, 0.0), 2, None);
    m.script(
        "t_duel",
        vec![
            d("AddPartyMember", vec![E::I(2), object(B)]),
            d("RemovePartyMember", vec![E::I(2)]),
            d(
                "AssignCommand",
                vec![
                    object(A),
                    scripts_common::act(vec![d("SurrenderToEnemies", vec![])]),
                ],
            ),
        ],
    );
    m.on_module_load("t_duel");
    let mut loaded = load(&m);
    run(&mut loaded.world, 30);
    let w = &loaded.world;
    let (a, a2, b) = (id(w, A), id(w, "SYN_A2"), id(w, B));
    assert!(!w.control().in_party(b), "out of the party");
    assert_eq!(w.faction_of(b), Some(0), "keeps the player's faction");
    assert_eq!(hostility(w, PLAYER, a), Hostility::Neutral, "surrendered");
    assert_eq!(hostility(w, b, a), Hostility::Neutral);
    assert_eq!(hostility(w, a, b), Hostility::Neutral);
    assert_eq!(hostility(w, b, a2), Hostility::Hostile);
    assert_eq!(hostility(w, a2, b), Hostility::Hostile);
}

/// A surrender stands between the caller and each enemy in reach, both ways
/// (ADR-0012 amendment 14): the faction table does not change, so another
/// creature of the caller's faction stays hostile, and a faction change of
/// the caller ends it.
#[test]
fn a_surrender_ends_the_hostility_both_ways_for_that_creature_only() {
    let mut m = fixture();
    let w = surrender_as(&mut m, object(A));
    let (a, a2) = (id(&w, A), id(&w, "SYN_A2"));
    assert_eq!(hostility(&w, PLAYER, a), Hostility::Neutral);
    assert_eq!(hostility(&w, a, PLAYER), Hostility::Neutral);
    assert_eq!(hostility(&w, PLAYER, a2), Hostility::Hostile);
    assert_eq!(hostility(&w, a2, PLAYER), Hostility::Hostile);
    assert_eq!(w.factions().adjustments(), vec![]);

    let mut m = fixture();
    m.script(
        "t_turn",
        vec![d(
            "AssignCommand",
            vec![
                object(A),
                scripts_common::act(vec![
                    d("SurrenderToEnemies", vec![]),
                    d("ChangeToStandardFaction", vec![object(A), E::I(1)]),
                ]),
            ],
        )],
    );
    m.on_module_load("t_turn");
    let mut loaded = load(&m);
    run(&mut loaded.world, 4);
    let a = id(&loaded.world, A);
    assert_eq!(hostility(&loaded.world, PLAYER, a), Hostility::Hostile);
    assert_eq!(hostility(&loaded.world, a, PLAYER), Hostility::Hostile);
}

/// A placeable named as the source of `AdjustReputation` stands in for its
/// `Faction` (content does this with a faction marker object), and
/// `GetReputation` reads the marker the same way, since content adjusts by
/// the difference to a target value. The faction's feeling towards the player
/// changes; the placeable itself still carries no hostility (ADR-0024
/// amendment 9).
#[test]
fn reputation_routines_read_a_placeable_by_its_faction() {
    let mut m = fixture();
    // The placeable stands in for faction 1, hostile to the player.
    m.set("syn_p.utp", "Faction", Value::Dword(1));
    let pc = || call("GetFirstPC", vec![]);
    let store = |slot: i32| {
        d(
            "SetLocalNumber",
            vec![
                call("GetModule", vec![]),
                E::I(slot),
                call("GetReputation", vec![object("SYN_PLC"), pc()]),
            ],
        )
    };
    let keep = |slot: i32, value: E| {
        d(
            "SetLocalNumber",
            vec![call("GetModule", vec![]), E::I(slot), value],
        )
    };
    m.script(
        "t_marker",
        vec![
            store(0),
            keep(2, call("GetIsEnemy", vec![pc(), object("SYN_PLC")])),
            keep(
                4,
                call("GetFactionEqual", vec![object("SYN_PLC"), object(A)]),
            ),
            d("AdjustReputation", vec![pc(), object("SYN_PLC"), E::I(50)]),
            store(1),
            keep(3, call("GetIsEnemy", vec![pc(), object("SYN_PLC")])),
            // The other direction: how the player sees the marker. A door or
            // placeable target has no faction for a creature (the generic AI
            // asks this of the nearest object).
            keep(5, call("GetIsEnemy", vec![object("SYN_PLC"), pc()])),
        ],
    );
    m.on_module_load("t_marker");
    let before = load(&fixture()).world;
    assert_eq!(
        hostility(&before, id(&before, A), PLAYER),
        Hostility::Hostile
    );
    let mut loaded = load(&m);
    run(&mut loaded.world, 3);
    let n = &loaded
        .world
        .scripts()
        .expect("scripts")
        .module
        .locals
        .numbers;
    assert_eq!(
        n.get(&0).copied().unwrap_or(0),
        0,
        "the marker reads hostile"
    );
    assert_eq!(n[&1], 50, "the marker reads the adjusted value");
    assert_eq!(
        n[&2], 1,
        "GetIsEnemy: the marker's faction is hostile to the player"
    );
    assert_eq!(
        n.get(&3).copied().unwrap_or(0),
        0,
        "and is not after the adjustment"
    );
    assert_eq!(
        n[&4], 1,
        "GetFactionEqual: the marker and a faction-1 creature"
    );
    assert_eq!(
        n.get(&5).copied().unwrap_or(0),
        0,
        "a placeable target is never an enemy"
    );
    let w = &loaded.world;
    let a = id(w, A);
    assert_eq!(
        hostility(w, a, PLAYER),
        Hostility::Neutral,
        "faction 1 is now neutral to the player"
    );
    let plc = id(w, "SYN_PLC");
    assert_eq!(w.member_faction_of(plc), Some(1));
    assert_eq!(w.faction_of(plc), None, "perception still sees no faction");
    assert_eq!(hostility(w, PLAYER, plc), Hostility::Neutral);
}

/// `ChangeToStandardFaction` on a placeable sets its `Faction`, which
/// `GetFactionEqual` reads; hostility still ignores the placeable
/// (ADR-0024 amendment 14, provisional).
#[test]
fn a_placeable_changes_faction_for_get_faction_equal_only() {
    let mut m = fixture();
    m.set("syn_p.utp", "Faction", Value::Dword(5));
    let keep = |slot: i32, value: E| {
        d(
            "SetLocalNumber",
            vec![call("GetModule", vec![]), E::I(slot), value],
        )
    };
    m.script(
        "t_move",
        vec![
            keep(
                0,
                call("GetFactionEqual", vec![object("SYN_PLC"), object(A)]),
            ),
            d("ChangeToStandardFaction", vec![object("SYN_PLC"), E::I(1)]),
            keep(
                1,
                call("GetFactionEqual", vec![object("SYN_PLC"), object(A)]),
            ),
        ],
    );
    m.on_module_load("t_move");
    let mut loaded = load(&m);
    run(&mut loaded.world, 3);
    let w = &loaded.world;
    let n = &w.scripts().expect("scripts").module.locals.numbers;
    assert_eq!(n.get(&0).copied().unwrap_or(0), 0, "faction 5 is not 1");
    assert_eq!(n[&1], 1, "the placeable joined faction 1");
    let plc = id(w, "SYN_PLC");
    assert_eq!(hostility(w, PLAYER, plc), Hostility::Neutral);
    assert_eq!(hostility(w, plc, PLAYER), Hostility::Neutral);
    assert_eq!(w.interact_stats().object_faction_changes, 1);
}

/// A placeable's `OnSpellCastAt` runs when a power is signalled at it, with
/// the caster and the power for `GetLastSpellCaster` / `GetLastSpell`
/// (ADR-0024 amendment 14).
#[test]
fn a_placeable_answers_a_power_cast_at_it() {
    let mut m = fixture();
    m.hook("syn_p.utp", "OnSpellCastAt", "t_hit");
    let keep = |slot: i32, value: E| {
        d(
            "SetLocalNumber",
            vec![call("GetModule", vec![]), E::I(slot), value],
        )
    };
    m.script(
        "t_hit",
        vec![
            keep(0, call("GetLastSpell", vec![])),
            keep(1, call("GetIsPC", vec![call("GetLastSpellCaster", vec![])])),
        ],
    );
    m.script(
        "t_cast",
        vec![d(
            "SignalEvent",
            vec![
                object("SYN_PLC"),
                call(
                    "EventSpellCastAt",
                    vec![call("GetFirstPC", vec![]), E::I(49), E::I(1)],
                ),
            ],
        )],
    );
    m.on_module_load("t_cast");
    let mut loaded = load(&m);
    run(&mut loaded.world, 3);
    let n = &loaded
        .world
        .scripts()
        .expect("scripts")
        .module
        .locals
        .numbers;
    assert_eq!(n.get(&0).copied(), Some(49), "GetLastSpell");
    assert_eq!(
        n.get(&1).copied(),
        Some(1),
        "GetLastSpellCaster is the player"
    );
}

// ---- ActionAttack and the faction table (ADR-0024 amendment 21) ----

/// `SYN_A2` (faction 1) runs `ActionAttack` on `target` from the module-load
/// script; returns what it attacks afterwards and the refusal counter.
type Adjustments = Vec<((i32, i32), u8)>;

fn scripted_attack_on(target: E) -> (Option<EntityId>, u64, Adjustments) {
    let mut m = fixture();
    m.script(
        "t_att",
        vec![d(
            "AssignCommand",
            vec![
                object("SYN_A2"),
                scripts_common::act(vec![d("ActionAttack", vec![target, E::I(0)])]),
            ],
        )],
    );
    m.on_module_load("t_att");
    let mut loaded = load(&m);
    let attacker = id(&loaded.world, "SYN_A2");
    run(&mut loaded.world, 1);
    let w = &loaded.world;
    let adjustments = w.factions().adjustments();
    (
        w.attempted_attack_target(attacker),
        w.combat_stats().script_attacks_refused,
        adjustments,
    )
}

/// A script's `ActionAttack` is refused when the target is friendly to the
/// actor (reputation 90 or more).
#[test]
fn a_scripted_attack_on_a_friendly_target_is_refused() {
    // SYN_A (faction 1) is the same faction as SYN_A2: friendly.
    let (target, refused, _) = scripted_attack_on(object(A));
    assert_eq!(target, None);
    assert_eq!(refused, 1);
}

/// Neutral and hostile targets are admitted, and the attack does not touch the
/// faction table.
#[test]
fn a_scripted_attack_on_a_neutral_target_is_admitted() {
    let w = load(&fixture()).world;
    let (a2, c) = (id(&w, "SYN_A2"), id(&w, C));
    let (attacked, refused, adjustments) = scripted_attack_on(object(C));
    // Whatever the matrix says for these pairs, the test is only meaningful
    // when the pair is not friendly.
    assert_ne!(hostility(&w, a2, c), Hostility::Friendly);
    assert_eq!(attacked, Some(c));
    assert_eq!(refused, 0);
    assert_eq!(adjustments, vec![]);
}

#[test]
fn a_scripted_attack_on_a_hostile_target_is_admitted() {
    // SYN_A2 (faction 1) is hostile to the player.
    let (attacked, refused, _) = scripted_attack_on(call("GetFirstPC", vec![]));
    assert_eq!(refused, 0);
    assert_eq!(attacked, Some(PLAYER));
}
