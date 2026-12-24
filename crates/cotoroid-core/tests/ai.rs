// SPDX-License-Identifier: GPL-3.0-or-later

//! The routines the content's combat AI calls (ADR-0022 amendment 1,
//! `specs/combat.md` section 11): the talent API, the AI styles and state
//! routines, and shouts between creatures, on the synthetic module with
//! synthetic `feat` and `spells` tables that carry the `category`, `maxcr`
//! and `targetself` columns. Tests that pin a provisional choice say so in their doc comment.

use crate::combat_common;
use crate::dialogue_common;
use crate::interact_common;
use crate::perception_common;
use crate::scripts_common;

use cotoroid_core::ai::{AiSnapshot, KnownTalents};
use cotoroid_core::script::ScriptMode;
use cotoroid_core::{PERCEPTION_PERIOD_TICKS, World};
use cotoroid_formats::gff::{LocString, LocSubstring, Struct, Value};
use cotoroid_formats::twoda::TwoDa;
use cotoroid_protocol::{CoreEvent, EntityId, ScriptHook, ScriptSource};

use combat_common::{add_rules_tables, combat_model};
use interact_common::move_object;
use perception_common::{add_creature, by_tag, set_creature};
use scripts_common::{E, St, TestModule, act, call, d, s, tag};

/// `TALENT_CATEGORY` masks the synthetic tables use (the shape of the
/// profile's: `feat.2da` and `spells.2da` carry hex masks).
const MELEE: i32 = 0x1104;
const RANGED: i32 = 0x1111;
const SELF_MODE: i32 = 0x1808;
const POWER: i32 = 0x1101;

fn player() -> EntityId {
    EntityId::new(0, 0)
}

fn creature() -> EntityId {
    EntityId::new(1, 0)
}

/// `table` with columns appended: one cell per row, `****` for blank.
fn with_columns(mut table: TwoDa, columns: &[(&str, &[&str])]) -> Vec<u8> {
    for (name, values) in columns {
        assert_eq!(values.len(), table.rows.len(), "{name}");
        table.columns.push((*name).to_owned());
        for (row, v) in table.rows.iter_mut().zip(*values) {
            row.cells.push((*v != "****").then(|| (*v).to_owned()));
        }
    }
    table.to_binary().expect("2da")
}

/// The synthetic `feat` and `spells` tables with the AI columns:
///
/// | feat | category | maxcr | targetself |
/// |---|---|---|---|
/// | 0 | melee mode | 3 | |
/// | 1 | melee mode | 6 | |
/// | 2 | ranged mode | 9 | |
/// | 3 | self mode | 3 | 1 |
/// | 4, 5 | none | | |
///
/// Spells: 0 and 1 are attack powers (maxcr 3 and 6), 2 a self power (9).
fn talent_tables(m: &mut TestModule) {
    let mut source = cotoroid_rules::testing::synthetic_source();
    let feat = source.remove("feat").expect("feat");
    let spells = source.remove("spells").expect("spells");
    m.file(
        "feat.2da",
        with_columns(
            feat,
            &[
                (
                    "category",
                    &["0x1104", "0x1104", "0x1111", "0x1808", "****", "****"],
                ),
                ("maxcr", &["3", "6", "9", "3", "****", "****"]),
                ("targetself", &["****", "****", "****", "1", "****", "****"]),
            ],
        ),
    );
    m.file(
        "spells.2da",
        with_columns(
            spells,
            &[
                ("category", &["0x1101", "0x1101", "0x1808"]),
                ("maxcr", &["3", "6", "9"]),
            ],
        ),
    );
}

fn feat_entry(f: u16) -> Struct {
    let mut e = Struct::new(0);
    e.push("Feat", Value::Word(f));
    e
}

fn spell_entry(sp: u16) -> Struct {
    let mut e = Struct::new(0);
    e.push("Spell", Value::Word(sp));
    e
}

/// Gives a creature template feats and Force powers (`KnownList0` of its
/// one class).
fn give_talents(m: &mut TestModule, file: &str, feats: &[u16], spells: &[u16]) {
    m.set(
        file,
        "FeatList",
        Value::List(feats.iter().map(|f| feat_entry(*f)).collect()),
    );
    let mut class = Struct::new(0);
    class.push("Class", Value::Int(1));
    class.push("ClassLevel", Value::Short(1));
    class.push(
        "KnownList0",
        Value::List(spells.iter().map(|x| spell_entry(*x)).collect()),
    );
    m.set(file, "ClassList", Value::List(vec![class]));
}

/// The perception module (hostility, ranges, a wall) with the rules tables,
/// the AI columns and the combat model; `SYN_CREATURE` knows feats 0 to 4
/// and powers 0 to 2, and has 20 Force points (a talent search skips a power
/// the creature cannot pay for, ADR-0028).
fn base() -> TestModule {
    let mut m = perception_common::module();
    add_rules_tables(&mut m);
    talent_tables(&mut m);
    m.file("syn_mc.mdl", combat_model());
    give_talents(&mut m, "syn_c.utc", &[0, 1, 2, 3, 4], &[0, 1, 2]);
    m.set("syn_c.utc", "ForcePoints", Value::Short(20));
    m.set("syn_c.utc", "CurrentForce", Value::Short(20));
    move_object(&mut m, "Creature List", 0, 2.0, 0.5);
    m
}

fn load(m: &TestModule) -> World {
    m.load(ScriptMode::Strict).world
}

/// Steps `n` ticks; no script may abort or call an unimplemented routine.
fn run(world: &mut World, n: u64) -> Vec<CoreEvent> {
    let events = perception_common::run(world, n);
    let stats = world.script_stats().expect("scripts are on");
    assert!(stats.aborted.is_empty(), "aborted: {:?}", stats.aborted);
    assert_eq!(stats.fallback_calls, 0, "{:?}", stats.fallback_by_routine);
    events
}

/// A module-load script's statements.
fn on_load(m: &mut TestModule, body: Vec<St>) {
    m.script("syn_ai_load", body);
    m.on_module_load("syn_ai_load");
}

fn module_obj() -> E {
    call("GetModule", vec![])
}

/// `SetLocalNumber(object, i % 8, e)`: slots 0 to 7 live on the module and 8
/// to 15 on `SYN_CREATURE` (an object keeps eight local numbers).
fn put(i: i32, e: E) -> St {
    let object = if i < 8 { module_obj() } else { syn_creature() };
    d("SetLocalNumber", vec![object, E::I(i % 8), e])
}

/// The number the scripts put at module-local index `i`.
fn got(world: &World, i: u8) -> Option<i8> {
    let s = world.scripts()?;
    let locals = if i < 8 {
        &s.module.locals
    } else {
        &s.objects.get(&creature())?.locals
    };
    Some(locals.numbers.get(&(i % 8)).copied().unwrap_or(0))
}

fn syn_creature() -> E {
    tag("SYN_CREATURE")
}

fn best(category: i32, cr: i32, exclude: (i32, i32)) -> E {
    call(
        "GetCreatureTalentBest",
        vec![
            E::I(category),
            E::I(cr),
            syn_creature(),
            E::I(0),
            E::I(exclude.0),
            E::I(exclude.1),
        ],
    )
}

fn id_of(t: E) -> E {
    call("GetIdFromTalent", vec![t])
}

fn valid(t: E) -> E {
    call("GetIsTalentValid", vec![t])
}

fn attacks_by(events: &[CoreEvent], attacker: EntityId) -> Vec<EntityId> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::AttackResolved {
                attacker: a,
                target,
                ..
            } if *a == attacker => Some(*target),
            _ => None,
        })
        .collect()
}

// ---- the talent search ----------------------------------------------------------

#[test]
fn the_best_talent_is_the_highest_challenge_rating_and_the_ceiling_is_a_flag() {
    let mut m = base();
    on_load(
        &mut m,
        vec![
            // 0, 1, 2: melee feats (only feats match): the highest cr, feat 1
            // (6); the ceiling is a flag, not a limit.
            put(0, id_of(best(MELEE, 20, (-1, -1)))),
            put(1, id_of(best(MELEE, 4, (-1, -1)))),
            put(2, valid(best(MELEE, 2, (-1, -1)))),
            // 3: ranged feats: feat 2.
            put(3, id_of(best(RANGED, 20, (-1, -1)))),
            // 4: a request of 0 names the blank categories: feat 4.
            put(4, valid(best(0, 20, (-1, -1)))),
            // 5, 6: feat 1 excluded by id: feat 0; every feat excluded: none.
            put(5, id_of(best(MELEE, 20, (1, 1)))),
            put(6, valid(best(MELEE, 20, (1, -1)))),
            // 7, 8: class powers of 0x1101: the last in list order, spell 1,
            // type 0 (spell).
            put(7, id_of(best(POWER, 20, (-1, -1)))),
            put(
                8,
                call("GetTypeFromTalent", vec![best(POWER, 20, (-1, -1))]),
            ),
            // 9: the type of a feat is 1.
            put(
                9,
                call("GetTypeFromTalent", vec![best(MELEE, 20, (-1, -1))]),
            ),
            // 10, 11: 0xF8FF names 0x1808: with the feats excluded, spell 2;
            // with the powers excluded, feat 3.
            put(10, id_of(best(0xF8FF, 20, (1, -1)))),
            put(11, id_of(best(0xF8FF, 20, (0, -1)))),
            // 12: every category named, powers excluded: a feat is found.
            put(12, valid(best(0xFFFF, 20, (0, -1)))),
        ],
    );
    let mut world = load(&m);
    run(&mut world, 2);
    let expected: [(u8, i8); 13] = [
        (0, 1),
        (1, 1),
        (2, 1),
        (3, 2),
        (4, 1),
        (5, 0),
        (6, 0),
        (7, 1),
        (8, 0),
        (9, 1),
        (10, 2),
        (11, 3),
        (12, 1),
    ];
    for (i, v) in expected {
        assert_eq!(got(&world, i), Some(v), "slot {i}");
    }
    let stats = world.ai_stats();
    assert_eq!(stats.searches, 13, "every search counted");
    assert_eq!(stats.searches_without_talents, 0);
    assert!(stats.categories_requested.contains_key(&MELEE));
    assert_eq!(stats.categories_requested.get(&0), Some(&1));
}

#[test]
fn a_coin_chooses_between_the_feats_and_the_powers() {
    // 0xF8FF names feat 3 and spell 2 (both 0x1808): the type drawn follows
    // the coin, and both families come up over the seeds.
    let types = |seed: u64| -> Vec<i8> {
        let mut m = base();
        let body = (0..8)
            .map(|i| {
                put(
                    i,
                    call(
                        "GetTypeFromTalent",
                        vec![call(
                            "GetCreatureTalentRandom",
                            vec![E::I(0xF8FF), syn_creature(), E::I(0)],
                        )],
                    ),
                )
            })
            .collect();
        on_load(&mut m, body);
        let mut world = m
            .load_seeded(
                cotoroid_core::script::ScriptConfig {
                    mode: ScriptMode::Strict,
                    ..Default::default()
                },
                seed,
            )
            .world;
        run(&mut world, 2);
        (0..8).map(|i| got(&world, i).expect("drawn")).collect()
    };
    let a = types(3);
    assert_eq!(a, types(3), "the same seed draws the same");
    let mut seen = std::collections::BTreeSet::new();
    for seed in 0..4 {
        seen.extend(types(seed));
    }
    assert_eq!(
        seen,
        [0, 1].into_iter().collect(),
        "powers (0) and feats (1)"
    );
}

#[test]
fn a_creature_without_talents_finds_none() {
    let mut m = base();
    on_load(
        &mut m,
        vec![
            put(
                0,
                valid(call(
                    "GetCreatureTalentBest",
                    vec![
                        E::I(MELEE),
                        E::I(20),
                        call("GetFirstPC", vec![]),
                        E::I(0),
                        E::I(-1),
                        E::I(-1),
                    ],
                )),
            ),
            put(
                1,
                valid(call(
                    "GetCreatureTalentRandom",
                    vec![E::I(MELEE), call("GetFirstPC", vec![]), E::I(0)],
                )),
            ),
            put(
                2,
                valid(call(
                    "GetCreatureTalentRandom",
                    vec![E::I(MELEE), E::Invalid, E::I(0)],
                )),
            ),
        ],
    );
    let mut world = load(&m);
    run(&mut world, 2);
    // The default player takes its level-1 feat pick (ADR-0044):
    // feat 0, a melee talent, so its searches find it; an invalid object
    // still knows none. (The player has no talent record of a template, so
    // every search counts as one without talents.)
    assert_eq!(world.sheet(player()).unwrap().progression.feats, vec![3, 0]);
    assert_eq!(
        [got(&world, 0), got(&world, 1), got(&world, 2)],
        [Some(1), Some(1), Some(0)]
    );
    assert_eq!(world.ai_stats().searches_without_talents, 3);
    assert_eq!(world.ai_stats().searches_found, 2);
}

#[test]
fn a_random_talent_is_drawn_from_the_script_stream_and_replays() {
    let draws = |seed: u64| -> Vec<i8> {
        let mut m = base();
        let mut body = Vec::new();
        for i in 0..12 {
            body.push(put(
                i,
                id_of(call(
                    "GetCreatureTalentRandom",
                    vec![E::I(MELEE), syn_creature(), E::I(0)],
                )),
            ));
        }
        on_load(&mut m, body);
        let mut world = m
            .load_seeded(
                cotoroid_core::script::ScriptConfig {
                    mode: ScriptMode::Strict,
                    ..Default::default()
                },
                seed,
            )
            .world;
        run(&mut world, 2);
        (0..12).map(|i| got(&world, i).expect("drawn")).collect()
    };
    let a = draws(5);
    assert_eq!(a, draws(5), "the same seed draws the same talents");
    assert!(a.iter().all(|id| *id == 0 || *id == 1), "melee feats only");
    let mut seen = std::collections::BTreeSet::new();
    for seed in 0..8 {
        seen.extend(draws(seed));
    }
    assert_eq!(seen.len(), 2, "both feats come up over the seeds");
}

#[test]
fn has_talent_has_spell_and_category_read_the_creatures_lists_and_the_tables() {
    let mut m = base();
    let self_cat = E::EqI(
        Box::new(call(
            "GetCategoryFromTalent",
            vec![call("TalentFeat", vec![E::I(3)])],
        )),
        Box::new(E::I(SELF_MODE)),
    );
    let power_cat = E::EqI(
        Box::new(call(
            "GetCategoryFromTalent",
            vec![call("TalentSpell", vec![E::I(2)])],
        )),
        Box::new(E::I(SELF_MODE)),
    );
    on_load(
        &mut m,
        vec![
            put(
                0,
                call(
                    "GetCreatureHasTalent",
                    vec![call("TalentFeat", vec![E::I(3)]), syn_creature()],
                ),
            ),
            // Feat 5 is a row the creature does not have.
            put(
                1,
                call(
                    "GetCreatureHasTalent",
                    vec![call("TalentFeat", vec![E::I(5)]), syn_creature()],
                ),
            ),
            put(
                2,
                call(
                    "GetCreatureHasTalent",
                    vec![call("TalentSpell", vec![E::I(1)]), syn_creature()],
                ),
            ),
            // The player's class grants feat 3 (ADR-0026: talents read the
            // sheet's feat list, the one `GetHasFeat` reads).
            put(
                3,
                call(
                    "GetCreatureHasTalent",
                    vec![
                        call("TalentFeat", vec![E::I(3)]),
                        call("GetFirstPC", vec![]),
                    ],
                ),
            ),
            put(4, call("GetHasSpell", vec![E::I(2), syn_creature()])),
            put(5, call("GetHasSpell", vec![E::I(7), syn_creature()])),
            put(
                6,
                call("GetHasSpell", vec![E::I(0), call("GetFirstPC", vec![])]),
            ),
            put(7, self_cat),
            put(8, power_cat),
            // The invalid talent, a skill and an unknown row have category 0.
            put(
                9,
                call(
                    "GetCategoryFromTalent",
                    vec![call("TalentSkill", vec![E::I(1)])],
                ),
            ),
            put(
                10,
                call(
                    "GetCategoryFromTalent",
                    vec![call("TalentFeat", vec![E::I(99)])],
                ),
            ),
            put(
                11,
                call(
                    "GetCategoryFromTalent",
                    vec![call("TalentFeat", vec![E::I(4)])],
                ),
            ),
        ],
    );
    let mut world = load(&m);
    run(&mut world, 2);
    let got_all: Vec<_> = (0..12).map(|i| got(&world, i)).collect();
    assert_eq!(
        got_all,
        [1, 0, 1, 1, 1, 0, 0, 1, 1, 0, 0, 0].map(Some).to_vec()
    );
    let st = world.ai_stats();
    assert_eq!((st.has_talent_calls, st.has_talent_yes), (4, 3));
    assert_eq!((st.has_spell_calls, st.has_spell_yes), (3, 1));
}

#[test]
fn the_known_talents_come_from_the_utc_and_instance_lists_replace_the_template() {
    let m = base();
    let world = load(&m);
    let k = world.known_talents(creature()).expect("known");
    assert_eq!(k.feats.iter().copied().collect::<Vec<_>>(), [0, 1, 2, 3, 4]);
    assert_eq!(k.spells.iter().copied().collect::<Vec<_>>(), [0, 1, 2]);
    assert!(world.known_talents(player()).is_none());
    assert!(world.knows_feat(creature(), 3) && !world.knows_feat(creature(), 5));

    // The instance's list replaces the template's.
    let mut template = Struct::new(0);
    template.push("FeatList", Value::List(vec![feat_entry(1), feat_entry(2)]));
    let mut instance = Struct::new(0);
    instance.push("FeatList", Value::List(vec![feat_entry(7)]));
    let from_instance = KnownTalents::from_utc(Some(&template), Some(&instance));
    assert_eq!(from_instance.feats.iter().copied().collect::<Vec<_>>(), [7]);
    let from_template = KnownTalents::from_utc(Some(&template), None);
    assert_eq!(
        from_template.feats.iter().copied().collect::<Vec<_>>(),
        [1, 2]
    );
    assert!(KnownTalents::from_utc(None, None).is_empty());
}

// ---- using a talent --------------------------------------------------------------

/// A script making `SYN_CREATURE` run `body` as its own statements.
fn as_creature(body: Vec<St>) -> Vec<St> {
    vec![d("AssignCommand", vec![syn_creature(), act(body)])]
}

#[test]
fn a_feat_mode_against_an_enemy_is_an_attack_and_is_the_last_combat_feat() {
    let mut m = base();
    on_load(
        &mut m,
        as_creature(vec![d(
            "ActionUseTalentOnObject",
            vec![
                call("TalentFeat", vec![E::I(0)]),
                call("GetFirstPC", vec![]),
            ],
        )]),
    );
    let mut world = load(&m);
    let events = run(&mut world, 200);
    let targets = attacks_by(&events, creature());
    assert!(!targets.is_empty() && targets.iter().all(|t| *t == player()));
    assert_eq!(world.last_combat_feat(creature()), Some(0));
    let st = world.ai_stats();
    assert_eq!(st.talent_uses.get("feat:attack"), Some(&1));
    assert_eq!(st.feat_modes_unmodelled.get(&0), Some(&1));
    assert_eq!(world.combat_stats().queued, 1);
}

#[test]
fn a_feat_attack_the_user_cannot_make_is_counted_and_not_recorded() {
    let mut m = base();
    // A dead creature cannot attack.
    m.set("syn_c.utc", "MaxHitPoints", Value::Short(10));
    m.set("syn_c.utc", "HitPoints", Value::Short(10));
    m.set("syn_c.utc", "CurrentHitPoints", Value::Short(0));
    on_load(
        &mut m,
        as_creature(vec![d(
            "ActionUseTalentOnObject",
            vec![
                call("TalentFeat", vec![E::I(0)]),
                call("GetFirstPC", vec![]),
            ],
        )]),
    );
    let mut world = load(&m);
    let events = run(&mut world, 100);
    assert!(attacks_by(&events, creature()).is_empty());
    assert_eq!(world.last_combat_feat(creature()), None);
    let uses = &world.ai_stats().talent_uses;
    assert_eq!(uses.get("feat:attack_refused"), Some(&1), "{uses:?}");
    assert_eq!(uses.get("feat:attack"), None);
}

#[test]
fn use_feat_is_the_same_as_the_feat_talent() {
    let mut m = base();
    on_load(
        &mut m,
        as_creature(vec![d(
            "ActionUseFeat",
            vec![E::I(2), call("GetFirstPC", vec![])],
        )]),
    );
    let mut world = load(&m);
    let events = run(&mut world, 200);
    let targets = attacks_by(&events, creature());
    assert!(!targets.is_empty() && targets.iter().all(|t| *t == player()));
    assert_eq!(world.last_combat_feat(creature()), Some(2));
}

#[test]
fn the_last_combat_feat_routine_reads_it() {
    let mut m = base();
    on_load(
        &mut m,
        vec![
            put(0, call("GetLastCombatFeatUsed", vec![syn_creature()])),
            d(
                "AssignCommand",
                vec![
                    syn_creature(),
                    act(vec![d(
                        "ActionUseTalentOnObject",
                        vec![
                            call("TalentFeat", vec![E::I(1)]),
                            call("GetFirstPC", vec![]),
                        ],
                    )]),
                ],
            ),
            d(
                "DelayCommand",
                vec![
                    E::F(0.5),
                    act(vec![put(
                        1,
                        call("GetLastCombatFeatUsed", vec![syn_creature()]),
                    )]),
                ],
            ),
        ],
    );
    let mut world = load(&m);
    run(&mut world, 60);
    assert_eq!(got(&world, 0), Some(-1), "-1 before one");
    assert_eq!(got(&world, 1), Some(1));
}

#[test]
fn a_skill_is_refused_and_a_power_is_cast() {
    let mut m = base();
    on_load(
        &mut m,
        as_creature(vec![
            d(
                "ActionUseTalentOnObject",
                vec![
                    call("TalentSpell", vec![E::I(1)]),
                    call("GetFirstPC", vec![]),
                ],
            ),
            d(
                "ActionUseTalentOnObject",
                vec![
                    call("TalentSkill", vec![E::I(0)]),
                    call("GetFirstPC", vec![]),
                ],
            ),
            // An invalid talent (0x1181 names no talent), and a
            // feat with no target.
            d(
                "ActionUseTalentOnObject",
                vec![best(0x1181, 20, (-1, -1)), call("GetFirstPC", vec![])],
            ),
            d(
                "ActionUseTalentOnObject",
                vec![call("TalentFeat", vec![E::I(0)]), E::Invalid],
            ),
            d(
                "ActionUseTalentAtLocation",
                vec![
                    call("TalentSpell", vec![E::I(0)]),
                    call("GetLocation", vec![call("GetFirstPC", vec![])]),
                ],
            ),
        ]),
    );
    let mut world = load(&m);
    let events = run(&mut world, 200);
    assert!(attacks_by(&events, creature()).is_empty(), "no attack");
    assert_eq!(world.combat_stats().queued, 0);
    assert_eq!(world.last_combat_feat(creature()), None);
    let st = world.ai_stats();
    let uses: Vec<(&str, u64)> = st
        .talent_uses
        .iter()
        .map(|(k, v)| (k.as_str(), *v))
        .collect();
    // A power talent is cast since ADR-0028 (it was refused before): at the
    // player and at the player's location.
    assert_eq!(
        uses,
        vec![
            ("feat:no_target", 1),
            ("invalid", 1),
            ("skill:refused", 1),
            ("spell:cast", 1),
            ("spell:cast_at_location", 1),
        ]
    );
    assert!(st.spells_refused.is_empty());
    assert_eq!(world.power_stats().queued.get("talent"), Some(&2));
    let started: Vec<i32> = events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::CastStarted { spell, caster, .. } if *caster == creature() => Some(*spell),
            _ => None,
        })
        .collect();
    assert_eq!(started, vec![1, 0], "both casts start, in queue order");
}

/// `ActionUseTalentOnObject(TalentFeat(3), target)` by the creature; feat 3
/// is a self-target feat that is no attack mode.
fn use_self_feat_on(m: &mut TestModule, target: E) {
    on_load(
        m,
        as_creature(vec![d(
            "ActionUseTalentOnObject",
            vec![call("TalentFeat", vec![E::I(3)]), target],
        )]),
    );
}

#[test]
fn a_feat_used_on_the_user_is_no_attack_and_no_combat() {
    let mut m = base();
    use_self_feat_on(&mut m, E::SelfObj);
    let mut world = load(&m);
    let events = run(&mut world, 200);
    assert!(attacks_by(&events, creature()).is_empty());
    assert_eq!(world.combat_stats().queued, 0);
    assert_eq!(world.last_combat_feat(creature()), None);
    assert_eq!(world.ai_stats().talent_uses.get("feat:on_friend"), Some(&1));
}

#[test]
fn a_feat_used_on_a_friend_is_no_attack() {
    let mut m = base();
    m.set("syn_c.utc", "FactionID", Value::Word(2));
    use_self_feat_on(&mut m, call("GetFirstPC", vec![]));
    let mut world = load(&m);
    let events = run(&mut world, 200);
    assert!(attacks_by(&events, creature()).is_empty());
    assert_eq!(world.combat_stats().queued, 0);
    assert_eq!(world.ai_stats().talent_uses.get("feat:on_friend"), Some(&1));
}

#[test]
fn a_feat_of_any_kind_used_on_someone_else_is_a_plain_attack() {
    let mut m = base();
    use_self_feat_on(&mut m, call("GetFirstPC", vec![]));
    let mut world = load(&m);
    let events = run(&mut world, 200);
    assert!(!attacks_by(&events, creature()).is_empty(), "it attacks");
    let st = world.ai_stats();
    assert_eq!(st.talent_uses.get("feat:attack"), Some(&1));
    assert_eq!(st.feat_modes_unmodelled.get(&3), Some(&1), "no mode");
}

// ---- a hostile that perceives the player ----------------------------------------

/// A hostile creature `SYN_H` (faction 1, hostile to the player) near the
/// player whose perception hook runs the small AI of this file: with an
/// attack-mode feat it uses the best one on what it saw, otherwise it
/// attacks it.
fn hostile_module(feats: &[u16]) -> TestModule {
    let mut m = base();
    add_creature(&mut m, "syn_h", "SYN_H", (1.5, 3.5, 0.0), 1, None);
    set_creature(&mut m, "syn_h", "MaxHitPoints", Value::Short(30));
    set_creature(&mut m, "syn_h", "CurrentHitPoints", Value::Short(30));
    set_creature(&mut m, "syn_h", "HitPoints", Value::Short(30));
    give_talents(&mut m, "syn_h.utc", feats, &[]);
    let target = call("GetLastPerceived", vec![]);
    m.script(
        "syn_ai_notice",
        vec![
            St::Local(call(
                "GetCreatureTalentBest",
                vec![
                    E::I(MELEE),
                    E::I(20),
                    E::SelfObj,
                    E::I(0),
                    E::I(-1),
                    E::I(-1),
                ],
            )),
            St::If(
                call("GetLastPerceptionSeen", vec![]),
                vec![St::If(
                    call("GetIsEnemy", vec![target.clone(), E::SelfObj]),
                    vec![St::If(
                        call("GetIsTalentValid", vec![E::Var(0)]),
                        vec![d(
                            "ActionUseTalentOnObject",
                            vec![E::Var(0), target.clone()],
                        )],
                        vec![d("ActionAttack", vec![target.clone(), E::I(0)])],
                    )],
                    vec![],
                )],
                vec![],
            ),
        ],
    );
    m.hook("syn_h.utc", "ScriptOnNotice", "syn_ai_notice");
    m
}

#[test]
fn a_hostile_that_perceives_the_player_attacks_with_its_best_attack_mode() {
    let m = hostile_module(&[0, 1]);
    let mut world = load(&m);
    let h = by_tag(&world, "SYN_H");
    assert!(world.sheet(player()).expect("sheet").hit_points > 0);
    let events = run(&mut world, 600);
    // It perceived the player at the first pass (tick 60), ran its own
    // hook and fought.
    let hooks: Vec<u64> = events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::ScriptRan {
                tick,
                caller,
                source: ScriptSource::Hook(ScriptHook::Perception),
                ..
            } if *caller == cotoroid_protocol::ScriptObject::Entity(h) => Some(tick.0),
            _ => None,
        })
        .collect();
    assert!(
        hooks.contains(&PERCEPTION_PERIOD_TICKS),
        "the hook ran at the first pass: {hooks:?}"
    );
    let targets = attacks_by(&events, h);
    assert!(!targets.is_empty(), "it attacked");
    assert!(targets.iter().all(|t| *t == player()));
    // The best feat within the cap is feat 1 (cr 6).
    assert_eq!(world.last_combat_feat(h), Some(1));
    assert!(
        world
            .ai_stats()
            .talent_uses
            .get("feat:attack")
            .is_some_and(|n| *n >= 1)
    );
}

#[test]
fn a_hostile_without_an_attack_mode_attacks_plainly() {
    let m = hostile_module(&[4]);
    let mut world = load(&m);
    let h = by_tag(&world, "SYN_H");
    let events = run(&mut world, 600);
    assert!(!attacks_by(&events, h).is_empty(), "it attacked");
    assert_eq!(world.last_combat_feat(h), None, "no feat was used");
    assert!(world.ai_stats().talent_uses.is_empty());
    assert!(world.ai_stats().searches >= 1);
}

#[test]
fn the_same_seed_gives_the_same_fight_and_the_same_ai_counters() {
    let fight = |seed: u64| {
        let m = hostile_module(&[0, 1]);
        let mut world = m
            .load_seeded(
                cotoroid_core::script::ScriptConfig {
                    mode: ScriptMode::Strict,
                    ..Default::default()
                },
                seed,
            )
            .world;
        let events = run(&mut world, 800);
        let snapshot = world.ai_snapshot();
        let stats = world.ai_stats().clone();
        (events, snapshot, stats)
    };
    let (e1, s1, st1) = fight(3);
    let (e2, s2, st2) = fight(3);
    assert_eq!(e1, e2);
    assert_eq!(s1, s2);
    assert_eq!(st1, st2);
    assert!(
        e1.iter()
            .any(|e| matches!(e, CoreEvent::AttackResolved { .. }))
    );
}

// ---- styles and state ------------------------------------------------------------

#[test]
fn the_ai_styles_default_to_zero_and_are_stored() {
    let mut m = base();
    on_load(
        &mut m,
        vec![
            put(0, call("GetNPCAIStyle", vec![syn_creature()])),
            put(1, call("GetPartyAIStyle", vec![])),
            d("SetNPCAIStyle", vec![syn_creature(), E::I(5)]),
            d("SetPartyAIStyle", vec![E::I(2)]),
            put(2, call("GetNPCAIStyle", vec![syn_creature()])),
            put(3, call("GetPartyAIStyle", vec![])),
            // Another creature keeps the default; an invalid one answers 0.
            put(4, call("GetNPCAIStyle", vec![call("GetFirstPC", vec![])])),
            put(5, call("GetNPCAIStyle", vec![E::Invalid])),
        ],
    );
    let mut world = load(&m);
    run(&mut world, 2);
    let all: Vec<_> = (0..6).map(|i| got(&world, i)).collect();
    assert_eq!(all, [0, 0, 5, 2, 0, 0].map(Some).to_vec());
    assert_eq!(world.npc_ai_style(creature()), 5);
    // The mutable state round trips as data.
    let snapshot = world.ai_snapshot();
    let json = serde_json::to_string(&snapshot).expect("json");
    let back: AiSnapshot = serde_json::from_str(&json).expect("back");
    assert_eq!(back, snapshot);
    let mut other = load(&base());
    assert_eq!(other.npc_ai_style(creature()), 0);
    other.restore_ai(&back);
    assert_eq!(other.npc_ai_style(creature()), 5);
    assert_eq!(other.ai_snapshot(), snapshot);
}

#[test]
fn the_current_action_is_the_front_of_the_queue() {
    let mut m = base();
    on_load(
        &mut m,
        vec![
            put(
                0,
                E::EqI(
                    Box::new(call("GetCurrentAction", vec![syn_creature()])),
                    Box::new(E::I(65534)),
                ),
            ),
            put(
                1,
                E::EqI(
                    Box::new(call("GetCurrentAction", vec![E::Invalid])),
                    Box::new(E::I(65535)),
                ),
            ),
            d(
                "AssignCommand",
                vec![syn_creature(), act(vec![d("ActionWait", vec![E::F(20.0)])])],
            ),
            d(
                "DelayCommand",
                vec![
                    E::F(0.5),
                    act(vec![put(
                        2,
                        E::EqI(
                            Box::new(call("GetCurrentAction", vec![syn_creature()])),
                            Box::new(E::I(36)),
                        ),
                    )]),
                ],
            ),
            d(
                "AssignCommand",
                vec![
                    call("GetFirstPC", vec![]),
                    act(vec![d("ActionAttack", vec![syn_creature(), E::I(0)])]),
                ],
            ),
            d(
                "DelayCommand",
                vec![
                    E::F(0.5),
                    act(vec![put(
                        3,
                        E::EqI(
                            Box::new(call("GetCurrentAction", vec![call("GetFirstPC", vec![])])),
                            Box::new(E::I(3)),
                        ),
                    )]),
                ],
            ),
        ],
    );
    let mut world = load(&m);
    run(&mut world, 60);
    let all: Vec<_> = (0..4).map(|i| got(&world, i)).collect();
    assert_eq!(all, [1, 1, 1, 1].map(Some).to_vec());
}

#[test]
fn user_actions_are_pending_only_for_the_leader_with_a_queue() {
    let mut m = base();
    on_load(
        &mut m,
        vec![
            // Before anything is queued.
            d(
                "AssignCommand",
                vec![
                    call("GetFirstPC", vec![]),
                    act(vec![put(0, call("GetUserActionsPending", vec![]))]),
                ],
            ),
            d(
                "AssignCommand",
                vec![
                    call("GetFirstPC", vec![]),
                    act(vec![d("ActionWait", vec![E::F(20.0)])]),
                ],
            ),
            d(
                "AssignCommand",
                vec![syn_creature(), act(vec![d("ActionWait", vec![E::F(20.0)])])],
            ),
            d(
                "DelayCommand",
                vec![
                    E::F(0.5),
                    act(vec![
                        d(
                            "AssignCommand",
                            vec![
                                call("GetFirstPC", vec![]),
                                act(vec![put(1, call("GetUserActionsPending", vec![]))]),
                            ],
                        ),
                        d(
                            "AssignCommand",
                            vec![
                                syn_creature(),
                                act(vec![put(2, call("GetUserActionsPending", vec![]))]),
                            ],
                        ),
                    ]),
                ],
            ),
        ],
    );
    let mut world = load(&m);
    run(&mut world, 60);
    assert_eq!(
        [got(&world, 0), got(&world, 1), got(&world, 2)],
        [Some(0), Some(1), Some(0)]
    );
    assert_eq!(world.ai_stats().user_actions_calls, 3);
    assert_eq!(world.ai_stats().user_actions_yes, 1);
}

#[test]
fn debilitated_follows_holding_effects_and_no_spell_is_attempted() {
    let mut m = base();
    on_load(
        &mut m,
        vec![
            put(0, call("GetIsDebilitated", vec![syn_creature()])),
            // A permanent stun holds the creature (ADR-0026).
            d(
                "ApplyEffectToObject",
                vec![
                    E::I(2),
                    call("EffectStunned", vec![]),
                    syn_creature(),
                    E::F(0.0),
                ],
            ),
            put(2, call("GetIsDebilitated", vec![syn_creature()])),
            put(
                1,
                call(
                    "GetIsObjectValid",
                    vec![call("GetAttemptedSpellTarget", vec![])],
                ),
            ),
        ],
    );
    let mut world = load(&m);
    run(&mut world, 2);
    assert_eq!(
        [got(&world, 0), got(&world, 1), got(&world, 2)],
        [Some(0), Some(0), Some(1)]
    );
}

#[test]
fn cancel_combat_ends_the_attack_and_clears_the_queue() {
    let mut m = base();
    on_load(
        &mut m,
        vec![
            d(
                "AssignCommand",
                vec![
                    syn_creature(),
                    act(vec![d(
                        "ActionAttack",
                        vec![call("GetFirstPC", vec![]), E::I(0)],
                    )]),
                ],
            ),
            d(
                "DelayCommand",
                vec![
                    E::F(1.0),
                    act(vec![
                        put(0, call("GetIsInCombat", vec![syn_creature()])),
                        d("CancelCombat", vec![syn_creature()]),
                        put(1, call("GetIsInCombat", vec![syn_creature()])),
                        put(
                            2,
                            E::EqI(
                                Box::new(call("GetCurrentAction", vec![syn_creature()])),
                                Box::new(E::I(65534)),
                            ),
                        ),
                    ]),
                ],
            ),
        ],
    );
    let mut world = load(&m);
    let events = run(&mut world, 400);
    assert_eq!(
        [got(&world, 0), got(&world, 1), got(&world, 2)],
        [Some(1), Some(0), Some(1)]
    );
    assert!(events.iter().any(|e| matches!(
        e,
        CoreEvent::AttackEnded {
            reason: cotoroid_protocol::AttackEndReason::Cancelled(
                cotoroid_protocol::CancelCause::ClearAllActions
            ),
            ..
        }
    )));
    assert_eq!(attacks_by(&events, creature()).len(), 1, "one round only");
    assert_eq!(world.ai_stats().cancel_combat_calls, 1);
}

/// `CancelCombat` ends the combat state at once even for an
/// uncommandable creature, whose queue clear is refused like a
/// `ClearAllActions`: it keeps attacking nothing new but its queue stays.
#[test]
fn cancel_combat_on_an_uncommandable_creature_ends_combat_and_keeps_the_queue() {
    let mut m = base();
    on_load(
        &mut m,
        vec![
            d(
                "AssignCommand",
                vec![
                    syn_creature(),
                    act(vec![d(
                        "ActionAttack",
                        vec![call("GetFirstPC", vec![]), E::I(0)],
                    )]),
                ],
            ),
            d(
                "DelayCommand",
                vec![
                    E::F(1.0),
                    act(vec![
                        d("SetCommandable", vec![E::I(0), syn_creature()]),
                        put(0, call("GetIsInCombat", vec![syn_creature()])),
                        d("CancelCombat", vec![syn_creature()]),
                        put(1, call("GetIsInCombat", vec![syn_creature()])),
                        put(
                            2,
                            E::EqI(
                                Box::new(call("GetCurrentAction", vec![syn_creature()])),
                                Box::new(E::I(65534)),
                            ),
                        ),
                    ]),
                ],
            ),
        ],
    );
    let mut world = load(&m);
    let events = run(&mut world, 400);
    assert_eq!(
        [got(&world, 0), got(&world, 1), got(&world, 2)],
        [Some(1), Some(0), Some(0)],
        "combat ends in the same script; the attack action is still queued"
    );
    assert!(!events.iter().any(|e| matches!(
        e,
        CoreEvent::AttackEnded {
            reason: cotoroid_protocol::AttackEndReason::Cancelled(
                cotoroid_protocol::CancelCause::ClearAllActions
            ),
            ..
        }
    )));
    assert_eq!(world.ai_stats().cancel_combat_calls, 1);
}

#[test]
fn a_name_is_the_embedded_text_when_no_talk_table_is_attached() {
    let mut m = base();
    m.set(
        "syn_c.utc",
        "FirstName",
        Value::LocString(LocString {
            strref: Some(3),
            substrings: vec![LocSubstring {
                id: 0,
                text: "Aleph".to_owned(),
            }],
        }),
    );
    m.set(
        "syn_c.utc",
        "LastName",
        Value::LocString(LocString {
            strref: None,
            substrings: vec![LocSubstring {
                id: 0,
                text: "Ro".to_owned(),
            }],
        }),
    );
    on_load(
        &mut m,
        vec![
            put(
                0,
                call(
                    "GetStringLength",
                    vec![call("GetName", vec![syn_creature()])],
                ),
            ),
            put(
                1,
                call(
                    "GetStringLength",
                    vec![call("GetName", vec![call("GetFirstPC", vec![])])],
                ),
            ),
        ],
    );
    let mut world = load(&m);
    run(&mut world, 2);
    // "Aleph Ro" is eight characters; the player has no name here.
    assert_eq!([got(&world, 0), got(&world, 1)], [Some(8), Some(0)]);
    assert_eq!(world.ai_stats().name_calls, 2);
    assert_eq!(world.ai_stats().name_found, 1);
}

/// A placeable answers `GetName` with its `LocName` (ADR-0024 amendment
/// 13): content reads numbers from the names of invisible placeables.
#[test]
fn a_placeable_answers_get_name_with_its_loc_name() {
    let mut m = base();
    m.set(
        "syn_p.utp",
        "LocName",
        Value::LocString(LocString {
            strref: None,
            substrings: vec![LocSubstring {
                id: 0,
                text: "37".to_owned(),
            }],
        }),
    );
    on_load(
        &mut m,
        vec![put(
            0,
            call(
                "GetStringLength",
                vec![call(
                    "GetName",
                    vec![call(
                        "GetObjectByTag",
                        vec![E::S("SYN_PLC".into()), E::I(0)],
                    )],
                )],
            ),
        )],
    );
    let mut world = load(&m);
    run(&mut world, 2);
    assert_eq!(got(&world, 0), Some(2), "\"37\" is two characters");
}

// ---- shouts ---------------------------------------------------------------------

/// `SYN_CREATURE` at (2.0, 0.5) m; listeners `SYN_B` 1 m away, `SYN_D` 6 m
/// away and `SYN_E` 38 m away. Each listener's dialogue hook records the
/// listen pattern number and a valid speaker.
fn shout_module(volume: i32) -> TestModule {
    shout_module_from(volume, syn_creature())
}

/// As [`shout_module`], with `speaker` doing the speaking.
fn shout_module_from(volume: i32, speaker: E) -> TestModule {
    let mut m = base();
    add_creature(&mut m, "syn_b", "SYN_B", (3.0, 0.5, 0.0), 2, None);
    add_creature(&mut m, "syn_d", "SYN_D", (8.0, 0.5, 0.0), 2, None);
    add_creature(&mut m, "syn_e", "SYN_E", (40.0, 0.5, 0.0), 2, None);
    m.script(
        "syn_heard",
        vec![
            d(
                "SetLocalNumber",
                vec![E::SelfObj, E::I(0), call("GetListenPatternNumber", vec![])],
            ),
            d(
                "SetLocalBoolean",
                vec![
                    E::SelfObj,
                    E::I(1),
                    call("GetIsObjectValid", vec![call("GetLastSpeaker", vec![])]),
                ],
            ),
        ],
    );
    for t in ["syn_b.utc", "syn_d.utc", "syn_e.utc"] {
        m.hook(t, "ScriptDialogue", "syn_heard");
    }
    on_load(
        &mut m,
        vec![
            d("SetListening", vec![tag("SYN_B"), E::I(1)]),
            d("SetListenPattern", vec![tag("SYN_B"), s("OTHER"), E::I(5)]),
            d("SetListenPattern", vec![tag("SYN_B"), s("CALL**"), E::I(7)]),
            d("SetListening", vec![tag("SYN_D"), E::I(1)]),
            d(
                "SetListenPattern",
                vec![tag("SYN_D"), s("CALL_OUT"), E::I(8)],
            ),
            d("SetListening", vec![tag("SYN_E"), E::I(1)]),
            d("SetListenPattern", vec![tag("SYN_E"), s("**OUT"), E::I(9)]),
            // After the first perception pass (1 s): a creature hears another
            // only through perception.
            d(
                "DelayCommand",
                vec![
                    E::F(1.5),
                    act(vec![d(
                        "AssignCommand",
                        vec![
                            speaker,
                            act(vec![d("SpeakString", vec![s("CALL_OUT"), E::I(volume)])]),
                        ],
                    )]),
                ],
            ),
        ],
    );
    m
}

/// `(heard number, valid speaker)` of the three listeners, `None` when the
/// hook did not run.
fn heard(world: &World) -> Vec<Option<(i8, bool)>> {
    ["SYN_B", "SYN_D", "SYN_E"]
        .iter()
        .map(|t| {
            let id = by_tag(world, t);
            let o = world.scripts()?.objects.get(&id)?;
            let ran = o.locals.booleans >> 1 & 1 == 1;
            ran.then(|| (o.locals.numbers.get(&0).copied().unwrap_or(0), true))
        })
        .collect()
}

#[test]
fn a_spoken_string_reaches_the_listeners_in_reach_with_their_pattern_number() {
    // TALKVOLUME_TALK (0): 1000 m. B (1 m) and D (6 m) hear; E (38 m) is out of
    // hearing (20 m) of the speaker, so it does not.
    // B's first pattern is another one; the second matches.
    let m = shout_module(0);
    let mut world = load(&m);
    run(&mut world, 120);
    assert_eq!(heard(&world), vec![Some((7, true)), Some((8, true)), None]);
    let st = world.ai_stats();
    assert_eq!(st.spoken.get("CALL_OUT"), Some(&1));
    assert_eq!(st.heard.get(&7), Some(&1));
    assert_eq!(st.heard.get(&8), Some(&1));
    assert_eq!(st.unheard, 0);
}

#[test]
fn a_whisper_is_heard_at_three_metres_and_a_shout_by_whoever_hears_the_speaker() {
    let m = shout_module(1);
    let mut world = load(&m);
    run(&mut world, 120);
    assert_eq!(heard(&world), vec![Some((7, true)), None, None], "whisper");

    // A shout reaches 1000 m, but a creature hears another creature only
    // through perception: E, 38 m away, is out of hearing.
    for volume in [2, 4] {
        let m = shout_module(volume);
        let mut world = load(&m);
        run(&mut world, 120);
        assert_eq!(
            heard(&world),
            vec![Some((7, true)), Some((8, true)), None],
            "volume {volume}"
        );
    }
}

#[test]
fn a_shout_arrives_one_tick_after_it_is_spoken() {
    let m = shout_module(4);
    let mut world = load(&m);
    let events = run(&mut world, 120);
    let speech = events.iter().find_map(|e| match e {
        CoreEvent::ScriptRan {
            tick,
            source: ScriptSource::Assign,
            ..
        } => Some(tick.0),
        _ => None,
    });
    let hooks: Vec<u64> = events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::ScriptRan {
                tick,
                source: ScriptSource::Hook(ScriptHook::Dialogue),
                ..
            } => Some(tick.0),
            _ => None,
        })
        .collect();
    let at = speech.expect("the speech ran");
    assert_eq!(hooks.len(), 2);
    assert!(hooks.iter().all(|t| *t == at + 1), "{at} {hooks:?}");
}

#[test]
fn a_listener_that_is_not_listening_dead_or_the_speaker_hears_nothing() {
    let mut m = shout_module(4);
    // B is told to stop listening before the speech; D is dead; E speaks too.
    m.script(
        "syn_ai_load",
        vec![
            d("SetListening", vec![tag("SYN_B"), E::I(1)]),
            d("SetListenPattern", vec![tag("SYN_B"), s("CALL**"), E::I(7)]),
            d("SetListening", vec![tag("SYN_B"), E::I(0)]),
            d("SetListening", vec![tag("SYN_D"), E::I(1)]),
            d(
                "SetListenPattern",
                vec![tag("SYN_D"), s("CALL_OUT"), E::I(8)],
            ),
            d(
                "SetListenPattern",
                vec![tag("SYN_E"), s("CALL_OUT"), E::I(9)],
            ),
            // The speaker listens for its own words.
            d("SetListening", vec![syn_creature(), E::I(1)]),
            d(
                "SetListenPattern",
                vec![syn_creature(), s("CALL_OUT"), E::I(1)],
            ),
            d(
                "AssignCommand",
                vec![
                    syn_creature(),
                    act(vec![d("SpeakString", vec![s("CALL_OUT"), E::I(4)])]),
                ],
            ),
        ],
    );
    set_creature(&mut m, "syn_d", "MaxHitPoints", Value::Short(10));
    set_creature(&mut m, "syn_d", "HitPoints", Value::Short(10));
    set_creature(&mut m, "syn_d", "CurrentHitPoints", Value::Short(0));
    let mut world = load(&m);
    let events = run(&mut world, 5);
    // E never had SetListening: its pattern alone does not make it hear.
    assert_eq!(heard(&world), vec![None, None, None]);
    assert!(!events.iter().any(|e| matches!(
        e,
        CoreEvent::ScriptRan {
            source: ScriptSource::Hook(ScriptHook::Dialogue),
            ..
        }
    )));
    assert_eq!(world.ai_stats().unheard, 1);
}

// ---- how far shouts carry, and who hears them -------------

/// `SYN_B` (1 m from `SYN_CREATURE`) listens for "CALL" and records, in its
/// local boolean 1, that its dialogue hook ran. With `conversation` the
/// speaker `SYN_CREATURE` speaks at tick 2 (`delay` `None`) or `delay` seconds
/// later, and `SYN_B` starts a conversation with the player in tick 2.
fn conversation_shout_module(conversation: bool, delay: Option<f32>) -> TestModule {
    let mut m = base();
    add_creature(&mut m, "syn_b", "SYN_B", (3.0, 0.5, 0.0), 2, None);
    m.file(
        &format!("{}.dlg", dialogue_common::DLG),
        dialogue_common::bytes(&dialogue_common::two_step()),
    );
    m.script(
        "syn_heard",
        vec![d("SetLocalBoolean", vec![E::SelfObj, E::I(1), E::I(1)])],
    );
    m.hook("syn_b.utc", "ScriptDialogue", "syn_heard");
    // Through the action queue, so that the speech is made in the tick in which
    // the conversation request below is handled (tick 2).
    let speak = act(vec![d(
        "ActionDoCommand",
        vec![act(vec![d("SpeakString", vec![s("CALL"), E::I(3)])])],
    )]);
    let speech = d("AssignCommand", vec![syn_creature(), speak]);
    let mut body = vec![
        d("SetListening", vec![tag("SYN_B"), E::I(1)]),
        d("SetListenPattern", vec![tag("SYN_B"), s("CALL"), E::I(5)]),
    ];
    match delay {
        None => body.push(d("DelayCommand", vec![E::F(1.5), act(vec![speech])])),
        Some(t) => body.push(d("DelayCommand", vec![E::F(t), act(vec![speech])])),
    }
    if conversation {
        let start = d(
            "AssignCommand",
            vec![
                tag("SYN_B"),
                act(vec![d(
                    "ActionStartConversation",
                    vec![call("GetFirstPC", vec![]), s(dialogue_common::DLG)],
                )]),
            ],
        );
        match delay {
            // Both together, after the first perception pass.
            None => body.push(d("DelayCommand", vec![E::F(1.5), act(vec![start])])),
            Some(_) => body.push(start),
        }
    }
    on_load(&mut m, body);
    m
}

fn b_heard(world: &World) -> bool {
    let id = by_tag(world, "SYN_B");
    world
        .scripts()
        .and_then(|s| s.objects.get(&id))
        .is_some_and(|o| o.locals.booleans >> 1 & 1 == 1)
}

/// A shout still on its way to the owner of a conversation that
/// starts is dropped (KotOR.js empties `heardStrings` of both parties in
/// `ActionDialogObject`); without the conversation the same shout arrives.
#[test]
fn a_shout_on_its_way_to_the_owner_is_dropped_when_the_conversation_starts() {
    let m = conversation_shout_module(false, None);
    let mut world = load(&m);
    run(&mut world, 120);
    assert!(b_heard(&world), "control: heard without a conversation");
    assert_eq!(world.ai_stats().dropped_at_conversation, 0);

    let m = conversation_shout_module(true, None);
    let mut world = load(&m);
    run(&mut world, 120);
    assert!(
        world.dialogue().is_some_and(|d| d.active.is_some()),
        "started"
    );
    assert!(!b_heard(&world), "the stale shout was dropped");
    assert_eq!(world.ai_stats().dropped_at_conversation, 1);
    assert_eq!(world.ai_stats().heard_in_conversation, 0);
}

/// A shout spoken while the listener is in the conversation in
/// progress is delivered (no evidence says a participant ignores shouts) and
/// counted, so the question can be answered from a run.
#[test]
fn a_shout_spoken_during_a_conversation_still_reaches_its_owner_and_is_counted() {
    let m = conversation_shout_module(true, Some(1.5));
    let mut world = load(&m);
    run(&mut world, 120);
    assert!(
        world.dialogue().is_some_and(|d| d.active.is_some()),
        "running"
    );
    assert!(b_heard(&world));
    assert_eq!(world.ai_stats().heard_in_conversation, 1);
    assert_eq!(world.ai_stats().dropped_at_conversation, 0);
}

/// The reach per volume, counted by volume. Silent
/// talk needs the speaker seen or within 10 m (B at 1 m and D at 6 m hear);
/// E, 38 m away, is out of hearing for both silent volumes.
#[test]
fn the_silent_volumes_need_the_speaker_heard() {
    let m = shout_module(3);
    let mut world = load(&m);
    run(&mut world, 120);
    assert_eq!(heard(&world), vec![Some((7, true)), Some((8, true)), None]);
    assert_eq!(world.ai_stats().spoken_by_volume.get(&3), Some(&1));

    let m = shout_module(4);
    let mut world = load(&m);
    run(&mut world, 120);
    assert_eq!(heard(&world), vec![Some((7, true)), Some((8, true)), None]);
    assert_eq!(world.ai_stats().spoken_by_volume.get(&4), Some(&1));
}

/// `nwscript.nss` says `GetLastHostileActor` "will never be a
/// dead/destroyed creature". The creature, made hostile, hurts the player
/// (the answer is a valid object), then dies (the answer is invalid); the
/// record itself is kept. (A neutral's hit outside combat is no hostile
/// actor at all.)
#[test]
fn the_last_hostile_actor_is_never_a_dead_creature() {
    let mut m = base();
    m.set("syn_c.utc", "MaxHitPoints", Value::Short(10));
    m.set("syn_c.utc", "HitPoints", Value::Short(10));
    m.set("syn_c.utc", "CurrentHitPoints", Value::Short(10));
    let valid = || {
        call(
            "GetIsObjectValid",
            vec![call(
                "GetLastHostileActor",
                vec![call("GetFirstPC", vec![])],
            )],
        )
    };
    on_load(
        &mut m,
        vec![
            d("ChangeToStandardFaction", vec![syn_creature(), E::I(1)]),
            d(
                "AssignCommand",
                vec![
                    syn_creature(),
                    act(vec![d(
                        "ApplyEffectToObject",
                        vec![
                            E::I(0),
                            call("EffectDamage", vec![E::I(1), E::I(4)]),
                            call("GetFirstPC", vec![]),
                        ],
                    )]),
                ],
            ),
            d("DelayCommand", vec![E::F(1.0), act(vec![put(0, valid())])]),
            d(
                "DelayCommand",
                vec![
                    E::F(2.0),
                    act(vec![d(
                        "ApplyEffectToObject",
                        vec![E::I(0), call("EffectDeath", vec![]), syn_creature()],
                    )]),
                ],
            ),
            d("DelayCommand", vec![E::F(3.0), act(vec![put(1, valid())])]),
        ],
    );
    let mut world = load(&m);
    run(&mut world, 240);
    assert!(world.is_dead(creature()));
    assert_eq!(got(&world, 0), Some(1), "valid while it lives");
    assert_eq!(got(&world, 1), Some(0), "invalid once it is dead");
    assert_eq!(
        world.combatant(player()).and_then(|c| c.last_hostile_actor),
        Some(creature()),
        "the record is kept"
    );
}

/// (provisional): once the fight is over, a living last hostile actor
/// is no longer one. The creature hurts the player while hostile (valid),
/// changes to a neutral faction, as a duel loser does (invalid; the record is
/// kept), then turns hostile again (valid again). The Shadowlands encounter
/// trigger (`k_pkas_mandenc2`) waits for this answer to be invalid.
#[test]
fn a_last_hostile_actor_that_made_peace_is_none() {
    let mut m = base();
    m.set("syn_c.utc", "MaxHitPoints", Value::Short(10));
    m.set("syn_c.utc", "HitPoints", Value::Short(10));
    m.set("syn_c.utc", "CurrentHitPoints", Value::Short(10));
    let valid = || {
        call(
            "GetIsObjectValid",
            vec![call(
                "GetLastHostileActor",
                vec![call("GetFirstPC", vec![])],
            )],
        )
    };
    let faction = |n: i32| d("ChangeToStandardFaction", vec![syn_creature(), E::I(n)]);
    on_load(
        &mut m,
        vec![
            faction(1),
            d(
                "AssignCommand",
                vec![
                    syn_creature(),
                    act(vec![d(
                        "ApplyEffectToObject",
                        vec![
                            E::I(0),
                            call("EffectDamage", vec![E::I(1), E::I(4)]),
                            call("GetFirstPC", vec![]),
                        ],
                    )]),
                ],
            ),
            d("DelayCommand", vec![E::F(1.0), act(vec![put(0, valid())])]),
            d("DelayCommand", vec![E::F(2.0), act(vec![faction(5)])]),
            d("DelayCommand", vec![E::F(3.0), act(vec![put(1, valid())])]),
            d("DelayCommand", vec![E::F(4.0), act(vec![faction(1)])]),
            d("DelayCommand", vec![E::F(5.0), act(vec![put(2, valid())])]),
        ],
    );
    let mut world = load(&m);
    run(&mut world, 360);
    assert!(!world.is_dead(creature()));
    assert_eq!(got(&world, 0), Some(1), "valid while they are enemies");
    assert_eq!(got(&world, 1), Some(0), "invalid once neither is hostile");
    assert_eq!(got(&world, 2), Some(1), "valid again once hostile again");
    assert_eq!(
        world.combatant(player()).and_then(|c| c.last_hostile_actor),
        Some(creature()),
        "the record is kept"
    );
}

#[test]
fn a_pattern_set_again_takes_the_new_number() {
    let mut m = base();
    on_load(
        &mut m,
        vec![
            d("SetListening", vec![syn_creature(), E::I(1)]),
            d("SetListenPattern", vec![syn_creature(), s("A"), E::I(1)]),
            d("SetListenPattern", vec![syn_creature(), s("A"), E::I(4)]),
            put(0, call("GetIsListening", vec![syn_creature()])),
            put(1, call("GetIsListening", vec![call("GetFirstPC", vec![])])),
        ],
    );
    let mut world = load(&m);
    run(&mut world, 2);
    assert_eq!([got(&world, 0), got(&world, 1)], [Some(1), Some(0)]);
    let l = &world.ai_snapshot().listeners;
    assert_eq!(l.len(), 1);
    assert_eq!(l[0].1.patterns, vec![("A".to_owned(), 4)]);
}

#[test]
fn test_string_against_pattern_uses_the_double_star_wildcard() {
    let mut m = base();
    let t = |i: i32, p: &str, x: &str| put(i, call("TestStringAgainstPattern", vec![s(p), s(x)]));
    on_load(
        &mut m,
        vec![
            t(0, "GEN_I_WAS_ATTACKED", "GEN_I_WAS_ATTACKED"),
            t(1, "GEN_I_WAS_ATTACKED", "GEN_I_AM_DEAD"),
            t(2, "GEN_**", "GEN_I_AM_DEAD"),
            t(3, "**DEAD", "GEN_I_AM_DEAD"),
            t(4, "**", ""),
            t(5, "GEN_**_DEAD", "GEN_I_AM_DEAD"),
            t(6, "GEN_**_DEAD", "GEN_I_AM"),
        ],
    );
    let mut world = load(&m);
    run(&mut world, 2);
    let all: Vec<_> = (0..7).map(|i| got(&world, i)).collect();
    assert_eq!(all, [1, 0, 1, 1, 1, 1, 0].map(Some).to_vec());
}

// ---- the world without scripts or tables ------------------------------------------

#[test]
fn a_world_without_rules_tables_finds_no_talent_and_counts_it() {
    // The perception module alone: no feat or spells table in the module.
    let mut m = perception_common::module();
    give_talents(&mut m, "syn_c.utc", &[0, 1], &[0]);
    on_load(
        &mut m,
        vec![
            put(0, valid(best(MELEE, 20, (-1, -1)))),
            put(
                1,
                call(
                    "GetCreatureHasTalent",
                    vec![call("TalentFeat", vec![E::I(0)]), syn_creature()],
                ),
            ),
        ],
    );
    let mut world = load(&m);
    run(&mut world, 2);
    // The creature still knows its feats (the lists are content), but no
    // table says what they are.
    assert_eq!([got(&world, 0), got(&world, 1)], [Some(0), Some(1)]);
    assert!(world.ai_stats().rules_unavailable >= 1);
}

// ---- properties ---------------------------------------------------------------

mod props {
    use super::*;
    use cotoroid_core::ai::{AiStats, category_matches, pattern_matches};
    use proptest::prelude::*;

    /// A reference matcher over folded text: `**` is any run, a star and a
    /// class letter one character of the class, everything else literal.
    fn reference(pattern: &[char], text: &[char]) -> bool {
        match pattern {
            [] => text.is_empty(),
            ['*', '*', rest @ ..] => (0..=text.len()).any(|k| reference(rest, &text[k..])),
            ['*', class, rest @ ..] => {
                let ok = |c: char| match class {
                    'a' => c.is_ascii_alphabetic(),
                    'n' => c.is_ascii_digit(),
                    'p' => matches!(c, '.' | '?' | '!'),
                    'w' => c == ' ',
                    _ => false,
                };
                text.first().is_some_and(|c| ok(*c)) && reference(rest, &text[1..])
            }
            [c, rest @ ..] => text.first() == Some(c) && reference(rest, &text[1..]),
        }
    }

    /// Literal letters (either case), double stars and class letters.
    fn word() -> impl Strategy<Value = String> {
        proptest::collection::vec(
            prop_oneof![
                Just("a".to_owned()),
                Just("B".to_owned()),
                Just("**".to_owned()),
                Just("_".to_owned()),
                Just("*a".to_owned()),
                Just("*A".to_owned()),
                Just("*n".to_owned()),
                Just("*p".to_owned()),
                Just("*w".to_owned()),
                Just(" ".to_owned()),
            ],
            0..8,
        )
        .prop_map(|c| c.concat())
    }

    proptest! {
        #[test]
        fn patterns_agree_with_the_reference_matcher(p in word(), t in "[aAbB_1 .,?!]{0,8}") {
            let pc: Vec<char> = p.to_ascii_lowercase().chars().collect();
            let tc: Vec<char> = t.to_ascii_lowercase().chars().collect();
            let expected = !p.is_empty() && reference(&pc, &tc);
            prop_assert_eq!(pattern_matches(&p, &t), expected);
        }

        #[test]
        fn any_pattern_and_text_are_answered_without_a_panic(
            p in "[ab*()|wdnp \\PC]{0,24}", t in "[ab1 .\\PC]{0,16}",
        ) {
            let _ = pattern_matches(&p, &t);
        }

        #[test]
        fn a_plain_text_pattern_inside_a_group_matches_itself(t in "[ab_ ]{1,10}") {
            let grouped = format!("({t}|zz)");
            let bare = format!("zz|{t}");
            prop_assert!(pattern_matches(&grouped, &t));
            prop_assert!(pattern_matches(&bare, &t));
        }

        #[test]
        fn a_text_without_a_double_star_matches_itself(t in "[ab_]{1,10}") {
            prop_assert!(pattern_matches(&t, &t));
            prop_assert!(pattern_matches("**", &t));
        }

        #[test]
        fn a_category_matches_digit_by_digit(
            c in 0..0x1_0000_i32, r in 0..0x1_0000_i32, digit in 0..4_i32,
        ) {
            let expected = (0..4).all(|d| {
                let want = (r >> (4 * d)) & 0xF;
                want == 0xF || want == (c >> (4 * d)) & 0xF
            });
            prop_assert_eq!(category_matches(c, r), expected);
            prop_assert!(category_matches(c, 0xFFFF));
            prop_assert!(category_matches(c, c));
            // Widening one request digit to F never loses a match.
            if category_matches(c, r) {
                prop_assert!(category_matches(c, r | (0xF << (4 * digit))));
            }
        }
    }

    #[derive(Debug, Clone)]
    enum Op {
        Best {
            category: i32,
            cr: i32,
            exclude: (i32, i32),
        },
        Random {
            category: i32,
        },
        UseOn {
            feat: i32,
        },
        UseSpell {
            spell: i32,
        },
        Speak {
            volume: i32,
            text: u8,
        },
        Listen {
            who: u8,
            pattern: u8,
            number: i32,
        },
        Style {
            who: u8,
            style: i32,
        },
        Cancel,
        Wait,
    }

    fn op() -> impl Strategy<Value = Op> {
        let categories = prop_oneof![
            Just(MELEE),
            Just(RANGED),
            Just(SELF_MODE),
            Just(POWER),
            Just(0),
            Just(MELEE | RANGED | SELF_MODE | POWER),
            0..0x2000_i32,
        ];
        prop_oneof![
            (categories.clone(), -2..12_i32, (-1..3_i32, -1..6_i32)).prop_map(
                |(category, cr, exclude)| Op::Best {
                    category,
                    cr,
                    exclude
                }
            ),
            categories.prop_map(|category| Op::Random { category }),
            (0..8_i32).prop_map(|feat| Op::UseOn { feat }),
            (0..5_i32).prop_map(|spell| Op::UseSpell { spell }),
            (0..6_i32, 0..3_u8).prop_map(|(volume, text)| Op::Speak { volume, text }),
            (0..3_u8, 0..3_u8, 0..16_i32).prop_map(|(who, pattern, number)| Op::Listen {
                who,
                pattern,
                number
            }),
            (0..2_u8, 0..8_i32).prop_map(|(who, style)| Op::Style { who, style }),
            Just(Op::Cancel),
            Just(Op::Wait),
        ]
    }

    const TEXTS: [&str; 3] = ["CALL_OUT", "CALL_BACK", "OTHER"];
    const PATTERNS: [&str; 3] = ["CALL**", "**OUT", "OTHER"];
    const LISTENERS: [&str; 3] = ["SYN_B", "SYN_D", "SYN_CREATURE"];

    fn statement(o: &Op) -> St {
        let pc = call("GetFirstPC", vec![]);
        match o {
            Op::Best {
                category,
                cr,
                exclude,
            } => put(0, id_of(best(*category, *cr, *exclude))),
            Op::Random { category } => put(
                1,
                id_of(call(
                    "GetCreatureTalentRandom",
                    vec![E::I(*category), syn_creature(), E::I(0)],
                )),
            ),
            Op::UseOn { feat } => d(
                "AssignCommand",
                vec![
                    syn_creature(),
                    act(vec![d(
                        "ActionUseTalentOnObject",
                        vec![call("TalentFeat", vec![E::I(*feat)]), pc],
                    )]),
                ],
            ),
            Op::UseSpell { spell } => d(
                "AssignCommand",
                vec![
                    syn_creature(),
                    act(vec![d(
                        "ActionUseTalentOnObject",
                        vec![call("TalentSpell", vec![E::I(*spell)]), pc],
                    )]),
                ],
            ),
            Op::Speak { volume, text } => d(
                "AssignCommand",
                vec![
                    syn_creature(),
                    act(vec![d(
                        "SpeakString",
                        vec![s(TEXTS[usize::from(*text)]), E::I(*volume)],
                    )]),
                ],
            ),
            Op::Listen {
                who,
                pattern,
                number,
            } => d(
                "SetListenPattern",
                vec![
                    tag(LISTENERS[usize::from(*who)]),
                    s(PATTERNS[usize::from(*pattern)]),
                    E::I(*number),
                ],
            ),
            Op::Style { who, style } => {
                if *who == 0 {
                    d("SetPartyAIStyle", vec![E::I(*style)])
                } else {
                    d("SetNPCAIStyle", vec![syn_creature(), E::I(*style)])
                }
            }
            Op::Cancel => d("CancelCombat", vec![syn_creature()]),
            Op::Wait => d("ActionWait", vec![E::F(0.1)]),
        }
    }

    fn fight(ops: &[Op], seed: u64) -> (Vec<CoreEvent>, AiSnapshot, AiStats) {
        let mut m = hostile_module(&[0, 1, 3]);
        add_creature(&mut m, "syn_b", "SYN_B", (3.0, 0.5, 0.0), 2, None);
        add_creature(&mut m, "syn_d", "SYN_D", (8.0, 0.5, 0.0), 2, None);
        m.script(
            "syn_heard",
            vec![d(
                "SetLocalNumber",
                vec![E::SelfObj, E::I(0), call("GetListenPatternNumber", vec![])],
            )],
        );
        for t in ["syn_b.utc", "syn_d.utc", "syn_c.utc"] {
            m.hook(t, "ScriptDialogue", "syn_heard");
        }
        let mut body = vec![
            d("SetListening", vec![tag("SYN_B"), E::I(1)]),
            d("SetListening", vec![tag("SYN_D"), E::I(1)]),
            d("SetListening", vec![syn_creature(), E::I(1)]),
        ];
        body.extend(ops.iter().map(statement));
        on_load(&mut m, body);
        let mut world = m
            .load_seeded(
                cotoroid_core::script::ScriptConfig {
                    mode: ScriptMode::Strict,
                    ..Default::default()
                },
                seed,
            )
            .world;
        let events = perception_common::run(&mut world, 400);
        (events, world.ai_snapshot(), world.ai_stats().clone())
    }

    proptest! {
        #![proptest_config(ProptestConfig { cases: 24, ..ProptestConfig::default() })]

        /// Random AI routine calls never panic, replay exactly, and the
        /// counters stay consistent.
        #[test]
        fn random_ai_scripts_are_deterministic(
            ops in proptest::collection::vec(op(), 0..14),
            seed in 0..4_u64,
        ) {
            let (e1, s1, st1) = fight(&ops, seed);
            let (e2, s2, st2) = fight(&ops, seed);
            prop_assert_eq!(&e1, &e2);
            prop_assert_eq!(&s1, &s2);
            prop_assert_eq!(&st1, &st2);
            prop_assert!(st1.searches_found <= st1.searches);
            prop_assert!(st1.has_spell_yes <= st1.has_spell_calls);
        }
    }
}

/// The perception requirement is for creature to creature. A
/// placeable that speaks reaches every listener in its volume's range, in
/// hearing or not: talk reaches 1000 m (it used to stop at 20 m), so E at 38 m
/// hears it.
#[test]
fn a_placeable_speaker_needs_no_perception() {
    let m = shout_module_from(0, tag("SYN_PLC"));
    let mut world = load(&m);
    run(&mut world, 120);
    assert_eq!(
        heard(&world),
        vec![Some((7, true)), Some((8, true)), Some((9, true))]
    );
    // A whisper still stops at 3 m.
    let m = shout_module_from(1, tag("SYN_PLC"));
    let mut world = load(&m);
    run(&mut world, 120);
    assert!(heard(&world).iter().flatten().count() <= 1);
}
