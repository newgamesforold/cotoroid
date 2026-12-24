// SPDX-License-Identifier: GPL-3.0-or-later

//! Alignment consequences and the class change to Jedi
//! (ADR-0019 amendment 3, ADR-0026 amendment 7, `specs/creature.md` section
//! 9, `specs/powers.md` section 10). Synthetic module
//! and tables; every script is compiled by `Ncs::assemble`. The expected
//! numbers are computed by hand from `cotoroid_rules::testing`. No game
//! content.

use crate::combat_common;
use crate::scripts_common;

use cotoroid_core::script::{ScriptConfig, ScriptMode};
use cotoroid_core::synthetic::SYNTHETIC_MODULE;
use cotoroid_core::world_save::{RestoreContext, SaveInfo, restore_world, save_world};
use cotoroid_core::{
    AbilityScores, CreatureSheet, LoadOptions, PlayerSpec, World, load_module_with_player,
};
use cotoroid_formats::twoda::TwoDa;
use cotoroid_protocol::{CastFailure, CoreCommand, CoreEvent, LevelUpChoices};
use cotoroid_save::native::NativeSave;

use combat_common::{cmd, creature, module, num, player};
use scripts_common::{E, St, TestModule, act, call, d, s, tag};

fn base() -> TestModule {
    let mut m = module();
    let mut cat = TwoDa::new(vec!["name".into(), "type".into()]);
    for i in 0..10 {
        cat.push_row(vec![Some(format!("n{i}")), Some("Number".into())]);
    }
    m.file("globalcat.2da", cat.to_binary().expect("2da"));
    m
}

fn with_load(mut m: TestModule, body: Vec<St>) -> TestModule {
    m.script("syn_load", body);
    m.on_module_load("syn_load");
    m
}

fn pc() -> E {
    call("GetFirstPC", vec![])
}

fn set(n: usize, value: E) -> St {
    d("SetGlobalNumber", vec![s(&format!("n{n}")), value])
}

fn load_with(m: &TestModule, spec: &PlayerSpec) -> World {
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
        spec,
    )
    .expect("loads")
    .world
}

fn spec(classes: &[&str]) -> PlayerSpec {
    PlayerSpec {
        classes: classes.iter().map(|c| c.parse().expect("class")).collect(),
        appearance: Some(0),
        abilities: Some(AbilityScores::from_array([10, 10, 12, 14, 10, 10])),
        ..PlayerSpec::default()
    }
}

fn run(world: &mut World, ticks: u32) -> Vec<CoreEvent> {
    let mut all = Vec::new();
    for _ in 0..ticks {
        all.extend(world.step(&[]).0);
    }
    let stats = world.script_stats().expect("scripts are on");
    assert!(stats.aborted.is_empty(), "aborted: {:?}", stats.aborted);
    assert_eq!(stats.fallback_calls, 0, "{:?}", stats.fallback_by_routine);
    all
}

fn sheet(world: &World) -> CreatureSheet {
    world.sheet(player()).expect("sheet").clone()
}

// ---- alignment: shifts, bounds, bands -------------------------------------------------

/// The automatic fill spends every pick, as a level needs.
fn auto_fill() -> LevelUpChoices {
    LevelUpChoices {
        fill_automatic: true,
        ..LevelUpChoices::default()
    }
}

#[test]
fn alignment_shifts_are_bounded_and_the_band_is_read() {
    let adjust = |kind: i32, shift: i32| d("AdjustAlignment", vec![pc(), E::I(kind), E::I(shift)]);
    let value = || call("GetGoodEvilValue", vec![pc()]);
    let band = || call("GetAlignmentGoodEvil", vec![pc()]);
    let body = vec![
        d("SetGoodEvilValue", vec![pc(), E::I(50)]),
        adjust(2, 80),
        set(0, value()), // 130 is kept at 100
        adjust(3, 30),
        set(1, value()), // 70
        adjust(1, 100),
        set(2, value()), // towards 50, not past it
        adjust(3, -200),
        set(3, value()), // the magnitude: 50 - 200 is kept at 0
        adjust(0, 50),
        set(4, value()), // ALIGNMENT_ALL changes nothing
        d("SetGoodEvilValue", vec![pc(), E::I(90)]),
        set(5, band()),
        d("SetGoodEvilValue", vec![pc(), E::I(10)]),
        set(6, band()),
        d("SetGoodEvilValue", vec![pc(), E::I(50)]),
        set(7, band()),
        set(8, call("GetAlignmentGoodEvil", vec![tag("SYN_DOOR")])),
    ];
    let mut world = load_with(&with_load(base(), body), &spec(&["beta:1"]));
    run(&mut world, 3);
    let got: Vec<_> = (0..9).map(|i| num(&world, &format!("n{i}"))).collect();
    // ALIGNMENT_LIGHT_SIDE 2, ALIGNMENT_DARK_SIDE 3, ALIGNMENT_NEUTRAL 1;
    // -1 for a door.
    assert_eq!(
        got,
        [100, 70, 50, 0, 0, 2, 3, 1, -1].map(Some).to_vec(),
        "{got:?}"
    );
}

// ---- alignment: the Force-power cost ----------------------------------------------------

/// The synthetic powers: 0 a light power (`G`), 1 a dark power (`E`), 2 a
/// neutral power (`-`); each costs 20, is personal and has no times (an
/// instant cast would pay nothing).
fn alignment_spells() -> Vec<u8> {
    let row = |label: &str, side: &str| {
        [
            label, "50", "20", "****", "1", "ip0", "P", "****", "0", "0", "0", side, "0",
        ]
        .map(str::to_owned)
    };
    let rows = [row("Light", "G"), row("Dark", "E"), row("Plain", "-")];
    let refs: Vec<Vec<&str>> = rows
        .iter()
        .map(|r| r.iter().map(String::as_str).collect())
        .collect();
    let slices: Vec<&[&str]> = refs.iter().map(Vec::as_slice).collect();
    cotoroid_rules::testing::table(
        &[
            "label",
            "name",
            "forcepoints",
            "masterspell",
            "usertype",
            "iconresref",
            "range",
            "impactscript",
            "conjtime",
            "casttime",
            "catchtime",
            "goodevil",
            "hostilesetting",
        ],
        &slices,
    )
    .to_binary()
    .expect("2da")
}

fn cast_self(spell: i32) -> St {
    d(
        "AssignCommand",
        vec![
            pc(),
            act(vec![d(
                "ActionCastSpellAtObject",
                vec![
                    E::I(spell),
                    pc(),
                    E::I(0),
                    E::I(0),
                    E::I(0),
                    E::I(0),
                    E::I(0),
                ],
            )]),
        ],
    )
}

/// The synthetic classes with a fourth row, a copy of Beta at row 3: the
/// default of `CLASS_TYPE_JEDIGUARDIAN`, so a creature of it is a Jedi for
/// the cost rule.
fn classes_with_jedi() -> Vec<u8> {
    let mut t = cotoroid_rules::testing::classes();
    let row = (0..t.column_count())
        .map(|c| match c {
            0 => Some("Jedi".to_owned()),
            _ => t.cell(1, c).map(str::to_owned),
        })
        .collect();
    t.push_row(row);
    t.to_binary().expect("2da")
}

/// Casts the powers `spells` at alignment `good_evil` with `points` Force
/// points, as a Jedi (class row 3); the cost of every `CastStarted` and
/// every failure.
fn casts(good_evil: i32, points: i32, spells: &[i32]) -> (Vec<i32>, Vec<CastFailure>, World) {
    casts_as("3:2", good_evil, points, spells)
}

fn casts_as(
    class: &str,
    good_evil: i32,
    points: i32,
    spells: &[i32],
) -> (Vec<i32>, Vec<CastFailure>, World) {
    let mut m = base();
    m.file("spells.2da", alignment_spells());
    m.file("classes.2da", classes_with_jedi());
    let mut body = vec![d("SetGoodEvilValue", vec![pc(), E::I(good_evil)])];
    body.extend(spells.iter().map(|s| cast_self(*s)));
    let m = with_load(m, body);
    let spec = spec(&[class]).with_force(vec![0, 1, 2], points);
    let mut world = load_with(&m, &spec);
    let events = run(&mut world, 120);
    let costs = events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::CastStarted { cost, .. } => Some(*cost),
            _ => None,
        })
        .collect();
    let failures = events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::CastFailed { reason, .. } => Some(*reason),
            _ => None,
        })
        .collect();
    (costs, failures, world)
}

#[test]
fn a_power_costs_by_the_casters_alignment_against_its_side() {
    // By hand (`adjusted_power_cost`): the table's cost is 20.
    for (good_evil, expected) in [
        (50, [20, 20, 20]),
        (100, [10, 35, 20]),
        (0, [35, 10, 20]),
        (75, [17, 25, 20]),
    ] {
        let (costs, failures, world) = casts(good_evil, 100, &[0, 1, 2]);
        assert_eq!(costs, expected, "alignment {good_evil}");
        assert!(failures.is_empty(), "{failures:?}");
        // Paid at each start; the party member also recovers 1 % of 100 a
        // second out of combat, at most 2 points in 120
        // ticks.
        let left = world.sheet(player()).map_or(-1, |s| s.force_points);
        let paid = 100 - expected.iter().sum::<i32>();
        assert!(
            (paid..=paid + 2).contains(&left),
            "alignment {good_evil}: the points spent are the cost shown ({left} vs {paid})"
        );
        // The row the screens read agrees.
        assert_eq!(
            [0, 1, 2].map(|p| world.power_for(player(), p).map_or(-1, |r| r.cost)),
            expected
        );
        assert_eq!(world.power(0).map(|r| r.cost), Some(20), "the table's row");
    }
}

/// (Replacing the Jedi-class rule.) The
/// player's cost follows its alignment whatever its class; a creature
/// outside the party pays the table's 20 at any alignment.
#[test]
fn the_party_pays_by_alignment_and_a_creature_outside_it_pays_the_table() {
    for (good_evil, expected) in [(0, [35, 10, 20]), (100, [10, 35, 20])] {
        let (costs, failures, world) = casts_as("beta:2", good_evil, 100, &[0, 1, 2]);
        assert_eq!(costs, expected, "alignment {good_evil}");
        assert!(failures.is_empty(), "{failures:?}");
        assert_eq!(
            [0, 1, 2].map(|p| world.power_for(player(), p).map_or(-1, |r| r.cost)),
            expected
        );
    }
    let mut m = base();
    m.file("spells.2da", alignment_spells());
    m.file("classes.2da", classes_with_jedi());
    let m = with_load(
        m,
        vec![d("SetGoodEvilValue", vec![tag("SYN_CREATURE"), E::I(0)])],
    );
    let mut world = load_with(&m, &spec(&["3:2"]).with_force(vec![0, 1, 2], 100));
    run(&mut world, 3);
    assert_eq!(world.sheet(creature()).map(|s| s.good_evil), Some(0));
    assert!(!world.control().in_party(creature()));
    assert_eq!(
        [0, 1, 2].map(|p| world.power_for(creature(), p).map_or(-1, |r| r.cost)),
        [20, 20, 20]
    );
}

#[test]
fn the_cost_check_uses_the_adjusted_cost() {
    // A full light-side caster with 16 points affords the light power (10)
    // and not the dark one (35).
    let (costs, failures, _) = casts(100, 16, &[0]);
    assert_eq!(costs, [10]);
    assert!(failures.is_empty());
    let (costs, failures, world) = casts(100, 16, &[1]);
    assert!(costs.is_empty());
    assert_eq!(
        failures,
        [CastFailure::NotEnoughForcePoints {
            needed: 35,
            had: 16
        }]
    );
    assert!(world.can_afford(player(), 0));
    assert!(!world.can_afford(player(), 1));
}

// ---- the class change ------------------------------------------------------------------

fn give_xp(amount: i32) -> St {
    d("GiveXPToCreature", vec![pc(), E::I(amount)])
}

fn add_multi(class: i32) -> St {
    d("AddMultiClass", vec![E::I(class), pc()])
}

fn level_up(world: &mut World, id: u64, choices: LevelUpChoices) -> Vec<CoreEvent> {
    world
        .step(&[cmd(
            id,
            CoreCommand::LevelUp {
                actor: player(),
                choices,
            },
        )])
        .0
}

/// `(class, class level, level, hit points gained, maximum hit points, Force
/// points gained, attack bonus change, saves)` of every `LevelGained`.
type Gain = (i32, i32, i32, i32, i32, i32, i32, [i32; 3]);

fn gains(events: &[CoreEvent]) -> Vec<Gain> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::LevelGained {
                class,
                class_level,
                level,
                hit_points,
                max_hit_points,
                force_points,
                attack_bonus,
                saves,
                ..
            } => Some((
                *class,
                *class_level,
                *level,
                *hit_points,
                *max_hit_points,
                *force_points,
                *attack_bonus,
                *saves,
            )),
            _ => None,
        })
        .collect()
}

fn reads() -> Vec<St> {
    vec![
        set(0, call("GetHitDice", vec![pc()])),
        set(1, call("GetClassByPosition", vec![E::I(1), pc()])),
        set(2, call("GetClassByPosition", vec![E::I(2), pc()])),
        set(3, call("GetLevelByPosition", vec![E::I(1), pc()])),
        set(4, call("GetLevelByPosition", vec![E::I(2), pc()])),
        set(5, call("GetClassByPosition", vec![E::I(3), pc()])),
        set(6, call("GetMaxForcePoints", vec![pc()])),
    ]
}

#[test]
fn add_multi_class_then_the_next_level_is_taken_in_the_new_class() {
    // Beta 1 (a player class) with 3000 XP: the first threshold above is
    // 6000, so 3000 more. Alpha (row 0) joins at class level 0.
    let mut body = vec![give_xp(3000), add_multi(0)];
    body.push(d("DelayCommand", vec![E::F(2.0), act(reads())]));
    let mut world = load_with(&with_load(base(), body), &spec(&["beta:1"]));
    run(&mut world, 3);
    assert_eq!(world.pending_level(player()), Some(4));
    let before = sheet(&world);
    assert_eq!(before.progression.experience, 6000);
    assert_eq!(
        before
            .classes
            .iter()
            .map(|c| (c.class, c.level))
            .collect::<Vec<_>>(),
        vec![(1, 1), (0, 0)],
        "on the list at level 0"
    );
    assert_eq!(before.hit_dice(), 1, "no level was taken");

    // Naming another class is refused: a third one, and the old one.
    for class in [2, 1] {
        let events = level_up(
            &mut world,
            1,
            LevelUpChoices {
                class: Some(class),
                ..LevelUpChoices::default()
            },
        );
        assert!(gains(&events).is_empty());
        assert_eq!(sheet(&world), before, "a refusal changes nothing");
    }

    // The default class is the named one. Alpha 1 by hand: 10 +
    // 1 hit points, no Force die, attack 0 -> 1, saves 2/0/0.
    let events = level_up(&mut world, 2, auto_fill());
    assert_eq!(
        gains(&events),
        vec![(0, 1, 2, 11, 20, 0, 1, [2, 0, 0])],
        "{events:?}"
    );
    let mid = sheet(&world);
    assert_eq!(
        mid.classes
            .iter()
            .map(|c| (c.class, c.level))
            .collect::<Vec<_>>(),
        vec![(1, 1), (0, 1)]
    );

    // The next level continues in the last class: Alpha 2, hit
    // points 11, attack 1 -> 2, fortitude 2 -> 3.
    let events = level_up(&mut world, 3, auto_fill());
    assert_eq!(gains(&events), vec![(0, 2, 3, 11, 31, 0, 1, [1, 0, 0])]);
}

#[test]
fn the_grant_reaches_the_first_threshold_above_the_experience_held() {
    let xp_after = |give: i32| {
        let body = vec![give_xp(give), add_multi(0)];
        let mut world = load_with(&with_load(base(), body), &spec(&["beta:1"]));
        run(&mut world, 3);
        sheet(&world).progression.experience
    };
    assert_eq!(xp_after(0), 1000);
    assert_eq!(xp_after(999), 1000);
    assert_eq!(
        xp_after(1000),
        3000,
        "strictly above: a threshold held counts"
    );
    assert_eq!(xp_after(1001), 3000);
    assert_eq!(xp_after(4000), 6000, "banked experience matters");
}

#[test]
fn a_class_already_on_the_list_gives_nothing_again() {
    let body = vec![add_multi(0), add_multi(0), add_multi(1)];
    let mut world = load_with(&with_load(base(), body), &spec(&["beta:1"]));
    run(&mut world, 3);
    let sh = sheet(&world);
    assert_eq!(sh.progression.experience, 1000, "one grant");
    assert_eq!(sh.classes.len(), 2);
    assert_eq!(sh.classes.last().map(|c| c.class), Some(0));
}

#[test]
fn the_character_sheet_shows_a_class_from_its_first_level() {
    let m = with_load(base(), vec![add_multi(0)]);
    let mut world = load_with(&m, &spec(&["beta:1"]));
    run(&mut world, 3);
    let classes = |w: &World| {
        w.character_sheet_view(player())
            .expect("sheet")
            .classes
            .len()
    };
    assert_eq!(classes(&world), 1, "level 0 is not shown");
    level_up(&mut world, 1, auto_fill());
    assert_eq!(classes(&world), 2);
}

#[test]
fn the_content_reads_both_classes_after_the_change() {
    let body = vec![
        give_xp(1000),
        add_multi(0),
        d("DelayCommand", vec![E::F(2.0), act(reads())]),
    ];
    let mut world = load_with(&with_load(base(), body), &spec(&["beta:1"]));
    run(&mut world, 3);
    // Level before the delayed reads run.
    level_up(&mut world, 1, auto_fill());
    run(&mut world, 150);
    // Hit dice 2; position 1 Beta (1), position 2 Alpha (0); one level each;
    // no third class (CLASS_TYPE_INVALID 255 is stored as -1 in an i8); the
    // Alpha level has no Force die, so no Force points.
    let got: Vec<_> = (0..7).map(|i| num(&world, &format!("n{i}"))).collect();
    assert_eq!(got, [2, 1, 0, 1, 1, -1, 0].map(Some).to_vec(), "{got:?}");
}

#[test]
fn the_jedi_levels_give_force_points_and_add_to_the_summed_bonuses() {
    // Alpha 1 (no Force die) changes to Beta (Force die 6, hit die 8).
    let mut world = load_with(
        &with_load(base(), vec![give_xp(1000), add_multi(1)]),
        &spec(&["alpha:1"]),
    );
    run(&mut world, 3);
    let hp = sheet(&world).max_hit_points; // 10 + 1
    assert_eq!((hp, sheet(&world).max_force_points), (11, 0));
    let events = level_up(&mut world, 1, auto_fill());
    // Beta 1 by hand: 8 + 1 hit points, 6 Force points, attack 1 -> 1 (the
    // Beta table starts at 0), saves +0/+2/+2.
    assert_eq!(
        gains(&events),
        vec![(1, 1, 2, 9, 20, 6, 0, [0, 2, 2])],
        "{events:?}"
    );
    let sh = sheet(&world);
    assert_eq!((sh.max_force_points, sh.force_points), (6, 6));
    assert_eq!(sh.hit_dice(), 2);
    // The derived attack bonus is the sum over both classes: 1 + 0.
    let bab = world.derived(player()).map(|v| v.values.base_attack_bonus);
    assert_eq!(bab, Some(1));
}

#[test]
fn a_call_that_cannot_apply_changes_nothing_and_is_counted() {
    let body = vec![
        give_xp(1000),
        add_multi(99),                                      // not a class row
        d("AddMultiClass", vec![E::I(0), tag("SYN_DOOR")]), // not a creature
    ];
    let mut world = load_with(&with_load(base(), body), &spec(&["beta:1"]));
    run(&mut world, 3);
    assert_eq!(sheet(&world).classes.len(), 1);
    assert_eq!(sheet(&world).progression.experience, 1000, "no grant");
    let stats = &world.level_up_stats().class_changes;
    assert_eq!(stats.get("ignored:bad_class"), Some(&1), "{stats:?}");
    assert_eq!(stats.get("ignored:not_a_creature"), Some(&1), "{stats:?}");
    // Nothing is forced: the level still goes in the last class.
    let events = level_up(&mut world, 1, auto_fill());
    assert_eq!(gains(&events).iter().map(|g| g.0).collect::<Vec<_>>(), [1]);
}

#[test]
fn a_two_class_creature_and_a_pending_change_save_and_restore() {
    let info = SaveInfo {
        profile: "synthetic".into(),
        origin: cotoroid_core::world_save::RunOrigin::tool("start content"),
        driver: None,
        mod_set: None,
    };
    let m = with_load(base(), vec![give_xp(3000), add_multi(0)]);
    let mut world = load_with(&m, &spec(&["beta:1"]));
    run(&mut world, 3);

    let restore = |w: &World| -> World {
        let bytes = save_world(w, &info)
            .expect("saves")
            .to_bytes()
            .expect("writes");
        let save = NativeSave::parse(&bytes).expect("parses");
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
    };

    // A pending change survives, and the restored world takes the same level.
    let mut back = restore(&world);
    assert_eq!(sheet(&back), sheet(&world));
    assert_eq!(
        sheet(&back).classes.last().map(|c| (c.class, c.level)),
        Some((0, 0))
    );
    let a = level_up(&mut world, 1, auto_fill());
    let b = level_up(&mut back, 1, auto_fill());
    assert_eq!(gains(&a), gains(&b));
    assert_eq!(gains(&a).len(), 1);

    // The two-class sheet survives too and keeps levelling the same.
    let mut back = restore(&world);
    assert_eq!(sheet(&back), sheet(&world));
    assert_eq!(sheet(&back).classes.len(), 2);
    assert_eq!(
        sheet(&back).classes.last().map(|c| (c.class, c.level)),
        Some((0, 1))
    );
    let a = level_up(&mut world, 2, auto_fill());
    let b = level_up(&mut back, 2, auto_fill());
    assert_eq!(gains(&a), gains(&b));
    assert_eq!(sheet(&back), sheet(&world));
}

#[test]
fn a_sheet_without_mastery_points_saves_the_bytes_it_saved_before() {
    let json = serde_json::to_string(&CreatureSheet::default()).expect("json");
    assert!(!json.contains("mastery_force"), "{json}");
    let held = CreatureSheet {
        mastery_force: 50,
        ..CreatureSheet::default()
    };
    let json = serde_json::to_string(&held).expect("json");
    let back: CreatureSheet = serde_json::from_str(&json).expect("back");
    assert_eq!(back, held);
}

#[test]
fn the_level_up_screen_offers_only_the_last_class_after_a_change() {
    let m = with_load(base(), vec![give_xp(1000)]);
    let mut world = load_with(&m, &spec(&["beta:1"]));
    run(&mut world, 3);
    let open = world
        .level_up_options(player())
        .expect("options")
        .classes
        .len();
    assert!(open > 1, "without a change every player class is offered");
    let m = with_load(base(), vec![give_xp(1000), add_multi(0)]);
    let mut world = load_with(&m, &spec(&["beta:1"]));
    run(&mut world, 3);
    let offered = |w: &World| {
        let view = w.level_up_options(player()).expect("options");
        view.classes.iter().map(|c| c.class.row).collect::<Vec<_>>()
    };
    assert_eq!(offered(&world), [0], "the new class");
    level_up(&mut world, 1, auto_fill());
    assert_eq!(sheet(&world).progression.experience, 3000);
    world.step(&[]);
    assert_eq!(offered(&world), [0], "and still only that one");
}

// ---- mastery (ADR-0052) -----------------------------------

const GUARDIAN: i32 = 3;
const CONSULAR: i32 = 4;
const SENTINEL: i32 = 5;

fn jedi(good_evil: i32, class: i32) -> World {
    let mut world = load_with(&base(), &spec(&["beta:1"]));
    run(&mut world, 1);
    world.test_add_class(player(), class);
    world.test_set_alignment(player(), good_evil);
    world
}

fn strength(world: &World) -> i32 {
    world
        .derived(player())
        .expect("derived")
        .values
        .abilities
        .str
}

#[test]
fn mastery_needs_exactly_an_end_of_the_scale_and_a_jedi_class() {
    use cotoroid_protocol::AlignmentMastery::{
        DarkConsular, DarkGuardian, DarkSentinel, LightConsular, LightGuardian, LightSentinel,
    };
    for (good_evil, class, want) in [
        (100, GUARDIAN, Some(LightGuardian)),
        (100, CONSULAR, Some(LightConsular)),
        (100, SENTINEL, Some(LightSentinel)),
        (0, GUARDIAN, Some(DarkGuardian)),
        (0, CONSULAR, Some(DarkConsular)),
        (0, SENTINEL, Some(DarkSentinel)),
        (99, GUARDIAN, None),
        (1, CONSULAR, None),
        (50, SENTINEL, None),
        (100, 2, None),
    ] {
        let world = jedi(good_evil, class);
        assert_eq!(world.mastery_of(player()), want, "{good_evil} {class}");
    }
    // A creature that is not the player has none.
    let mut world = load_with(&with_load(base(), vec![]), &spec(&["beta:1"]));
    run(&mut world, 1);
    assert_eq!(world.mastery_of(creature()), None);
}

#[test]
fn light_mastery_raises_the_ability_of_the_class_while_it_lasts() {
    let plain = strength(&jedi(99, GUARDIAN));
    let mut world = jedi(100, GUARDIAN);
    assert_eq!(strength(&world), plain + 3);
    let view = world.character_sheet_view(player()).expect("sheet");
    assert!(view.mastery.is_some());
    world.test_set_alignment(player(), 99);
    assert_eq!(strength(&world), plain, "leaving ends it");
    // Another class's ability is not raised.
    assert_eq!(strength(&jedi(100, CONSULAR)), plain);
    assert_eq!(strength(&jedi(0, GUARDIAN)), plain, "not on the dark side");
}

#[test]
fn dark_mastery_gives_a_consular_force_points_and_leaving_takes_them_back() {
    let mut world = jedi(50, CONSULAR);
    world.test_set_points(player(), 10, 30, 40);
    let points = |w: &World| (sheet(w).force_points, sheet(w).max_force_points);

    world.test_set_alignment(player(), 0);
    assert_eq!(points(&world), (80, 90));
    world.test_set_alignment(player(), 0);
    assert_eq!(points(&world), (80, 90), "staying there gives nothing more");

    world.test_set_alignment(player(), 1);
    assert_eq!(
        points(&world),
        (40, 40),
        "the maximum falls and cuts the rest"
    );
    world.test_set_alignment(player(), 0);
    assert_eq!(points(&world), (90, 90), "each arrival gives it again");

    // A light or other-class end gives none.
    let mut world = jedi(50, GUARDIAN);
    world.test_set_points(player(), 10, 30, 40);
    world.test_set_alignment(player(), 0);
    assert_eq!(points(&world), (30, 40));
}

#[test]
fn dark_mastery_makes_a_sentinel_immune_to_poison_only() {
    const IMMUNITY_POISON: i32 = 2;
    assert!(jedi(0, SENTINEL).is_immune_to(player(), IMMUNITY_POISON));
    assert!(!jedi(1, SENTINEL).is_immune_to(player(), IMMUNITY_POISON));
    assert!(!jedi(0, GUARDIAN).is_immune_to(player(), IMMUNITY_POISON));
    assert!(!jedi(0, SENTINEL).is_immune_to(player(), 3));
}

/// KotOR II: six prestige classes belong to the
/// three families, every family held counts once, light Consulars gain
/// Wisdom and dark Sentinels Dexterity.
#[test]
fn kotor_ii_gives_mastery_for_every_family_held() {
    const IMMUNITY_POISON: i32 = 2;
    fn hold(w: &mut World, classes: &[i32]) {
        w.test_edit_sheet(player(), |s| {
            s.classes = classes
                .iter()
                .map(|c| cotoroid_core::ClassEntry {
                    class: *c,
                    level: 1,
                })
                .collect();
        });
    }
    let scores = |good_evil: i32, classes: &[i32]| {
        let mut w = jedi(50, classes[0]);
        w.set_game_for_test(cotoroid_resources::GameId::K2);
        hold(&mut w, classes);
        let of = |w: &World| {
            let a = w.derived(player()).expect("derived").values.abilities;
            [a.str, a.dex, a.con, a.int, a.wis, a.cha]
        };
        let before = of(&w);
        w.test_set_alignment(player(), good_evil);
        let after = of(&w);
        (
            [0, 1, 2, 3, 4, 5].map(|i| after[i] - before[i]),
            w.is_immune_to(player(), IMMUNITY_POISON),
        )
    };
    // Sentinel and weapon master: both families.
    assert_eq!(scores(100, &[SENTINEL, 11]), ([3, 0, 3, 0, 0, 0], false));
    // Guardian and weapon master: one family, once.
    assert_eq!(scores(100, &[GUARDIAN, 11]), ([3, 0, 0, 0, 0, 0], false));
    assert_eq!(scores(100, &[CONSULAR, 12]), ([0, 0, 0, 0, 3, 0], false));
    assert_eq!(scores(0, &[SENTINEL, 16]), ([0, 3, 0, 0, 0, 0], false));
    assert_eq!(scores(99, &[SENTINEL, 11]), ([0; 6], false));

    // A Guardian who became a Sith Lord has the Consular's Force points too.
    let mut w = jedi(50, GUARDIAN);
    w.set_game_for_test(cotoroid_resources::GameId::K2);
    hold(&mut w, &[GUARDIAN, 15]);
    w.test_set_points(player(), 10, 30, 40);
    w.test_set_alignment(player(), 0);
    assert_eq!(sheet(&w).max_force_points, 90);
}

#[test]
fn the_player_is_told_of_a_shift_and_of_mastery_gained_and_lost() {
    use cotoroid_protocol::AlignmentMastery::LightGuardian;
    let at = |seconds: f32, to: i32| {
        let set = d("SetGoodEvilValue", vec![pc(), E::I(to)]);
        d("DelayCommand", vec![E::F(seconds), act(vec![set])])
    };
    let body = vec![at(0.1, 60), at(0.2, 60), at(0.3, 100), at(0.4, 90)];
    let mut world = load_with(&with_load(base(), body), &spec(&["beta:1"]));
    world.test_add_class(player(), GUARDIAN);
    let told: Vec<_> = run(&mut world, 60)
        .into_iter()
        .filter_map(|e| match e {
            CoreEvent::AlignmentChanged {
                alignment,
                change,
                mastery_gained,
                mastery_lost,
                ..
            } => Some((alignment, change, mastery_gained, mastery_lost)),
            _ => None,
        })
        .collect();
    assert_eq!(
        told,
        [
            (60, 10, None, None),
            (100, 40, Some(LightGuardian), None),
            (90, -10, None, Some(LightGuardian)),
        ],
        "no change, no word"
    );
}

/// KotOR II's companions hold mastery: the
/// abilities, but not the hit points of a raised Constitution.
#[test]
fn kotor_two_companions_hold_mastery_without_the_hit_points() {
    let of = |game: cotoroid_resources::GameId, class: i32, good_evil: i32, joins: bool| {
        let mut w = load_with(&base(), &spec(&["beta:1"]));
        w.set_game_for_test(game);
        run(&mut w, 1);
        if joins {
            w.party_add_member(2, creature()).expect("joins");
        }
        w.test_edit_sheet(creature(), |s| {
            s.classes = vec![cotoroid_core::ClassEntry { class, level: 4 }];
            (s.hit_points, s.max_hit_points) = (40, 40);
        });
        w.test_set_alignment(creature(), good_evil);
        let d = w.derived(creature()).expect("derived");
        let a = d.values.abilities;
        (
            a.str,
            a.con,
            d.max_hit_points,
            w.mastery_of(creature()).is_some(),
        )
    };
    use cotoroid_resources::GameId::{K1, K2};
    let plain = of(K2, SENTINEL, 50, true);
    assert!(!plain.3);
    assert_eq!(
        of(K2, SENTINEL, 100, true),
        (plain.0, plain.1 + 3, plain.2, true)
    );
    let plain = of(K2, GUARDIAN, 50, true);
    assert_eq!(
        of(K2, GUARDIAN, 100, true),
        (plain.0 + 3, plain.1, plain.2, true)
    );
    assert!(!of(K2, GUARDIAN, 100, false).3, "not a companion");
    assert!(!of(K1, GUARDIAN, 100, true).3, "KotOR I: the player alone");
}
