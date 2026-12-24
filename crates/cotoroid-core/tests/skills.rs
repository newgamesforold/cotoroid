// SPDX-License-Identifier: GPL-3.0-or-later

//! Skills as player actions (ADR-0042, `specs/skills.md`) on
//! the synthetic combat module with an eight-row synthetic `skills.2da`
//! (rows: 0 computer use, 1 security, 2 repair, 3 demolitions, 4 stealth,
//! 5 awareness, 6 persuade, 7 treat injury). Items are made with
//! `add_item`; the base item numbers are the fallbacks of the core
//! (55 medical, 56 repair, 60 spikes). Every value pinned here that the
//! content does not give is provisional.

use crate::combat_common;
use crate::interact_common;
use crate::scripts_common;
use crate::use_common;

use cotoroid_core::items::store::{Item, ItemLocation};
use cotoroid_core::use_actions::ItemProp;
use cotoroid_core::use_actions::skill::{SKILL_REPAIR_BASE, SKILL_TREAT_BASE};
use cotoroid_core::world_save::{RestoreContext, SaveInfo, restore_world, save_world};
use cotoroid_core::{PlayerSpec, World, determinism_hash};
use cotoroid_formats::gff::Value;
use cotoroid_protocol::{
    CommandOutcome, CoreCommand, CoreEvent, EntityId, ItemId, QueueMode, RejectReason, SkillEffect,
    SkillRefusal,
};
use cotoroid_save::native::NativeSave;

use combat_common::{creature, player};
use interact_common::{move_object, plc};
use scripts_common::{E, TestModule, act, call, d, s, tag};
use use_common::*;

const COMPUTER: i32 = 0;
const REPAIR: i32 = 2;
const DEMOLITIONS: i32 = 3;
const PERSUADE: i32 = 6;
const TREAT: i32 = 7;
const MEDICAL: i32 = 55;
const REPAIR_PARTS: i32 = 56;
const SPIKES: i32 = 60;
const DROID: u8 = 5;

fn skills_2da() -> Vec<u8> {
    let rows: Vec<Vec<String>> = [
        ("CompUse", "1", "S_CU"),
        ("Sec", "0", "S_SEC"),
        ("Repair", "1", "S_REP"),
        ("Demo", "0", "S_DEM"),
        ("Stealth", "0", "S_STE"),
        ("Aware", "1", "S_AWA"),
        ("Persuade", "1", "S_PER"),
        ("Treat", "1", "S_TRE"),
    ]
    .iter()
    .map(|(label, untrained, constant)| {
        [
            label, "20", "21", "s0", untrained, "INT", "0", "1", "0", constant, "1", "1", "0",
            "****", "0", "****", "1", "1",
        ]
        .iter()
        .map(|v| (*v).to_owned())
        .collect()
    })
    .collect();
    let refs: Vec<Vec<&str>> = rows
        .iter()
        .map(|r| r.iter().map(String::as_str).collect())
        .collect();
    let rows: Vec<&[&str]> = refs.iter().map(Vec::as_slice).collect();
    cotoroid_rules::testing::table(
        &[
            "label",
            "name",
            "description",
            "icon",
            "untrained",
            "keyability",
            "armorcheckpenalty",
            "allclassescanuse",
            "hostileskill",
            "constant",
            "aa_class",
            "aa_reco",
            "bb_class",
            "bb_reco",
            "cc_class",
            "cc_reco",
            "droidcanuse",
            "npccanuse",
        ],
        &rows,
    )
    .to_binary()
    .expect("2da")
}

fn skill_module() -> TestModule {
    let mut m = module();
    m.file("skills.2da", skills_2da());
    // The creature is a friendly droid.
    m.set("syn_c.utc", "FactionID", Value::Word(0));
    m.set("syn_c.utc", "Race", Value::Byte(DROID));
    m.script(
        "syn_used",
        vec![d("SetGlobalNumber", vec![s("syn_num"), E::I(4)])],
    );
    m.hook("syn_p.utp", "OnUsed", "syn_used");
    m.set("syn_p.utp", "Useable", Value::Byte(1));
    m
}

fn hurt_on_load(m: &mut TestModule, who: E, n: i32) {
    m.script(
        "syn_sk_hurt",
        vec![d(
            "ApplyEffectToObject",
            vec![E::I(0), call("EffectDamage", vec![E::I(n)]), who, E::F(0.0)],
        )],
    );
    m.on_module_load("syn_sk_hurt");
}

fn spec_with(ranks: i32) -> PlayerSpec {
    let mut p = spec(10, 10);
    p.skills = vec![(1, 10), (0, ranks), (2, ranks), (7, ranks)];
    p
}

fn stuff(world: &mut World, base_item: i32, stack: u32) -> ItemId {
    stuff_casting(world, base_item, stack, None)
}

/// A kit whose activation property casts power row `spell`.
fn stuff_casting(world: &mut World, base_item: i32, stack: u32, spell: Option<i32>) -> ItemId {
    world
        .add_item(Item {
            template: None,
            tag: "SYN_STUFF".into(),
            base_item,
            stack_size: stack,
            charges: 0,
            plot: false,
            identified: true,
            stolen: false,
            droppable: true,
            non_equippable: false,
            properties: u32::from(spell.is_some()),
            props: spell
                .map(|subtype| ItemProp {
                    name: 10,
                    subtype,
                    ..Default::default()
                })
                .into_iter()
                .collect(),
            model_variation: 1,
            texture_variation: 0,
            value: 0,
            text: None,
            upgrades: Vec::new(),
            arrived: 0,
            location: ItemLocation::Inventory(player()),
        })
        .expect("the player holds items")
}

fn use_skill(skill: i32, target: EntityId, item: Option<ItemId>) -> CoreCommand {
    CoreCommand::UseSkill {
        actor: player(),
        skill,
        target,
        item,
        queue: QueueMode::Replace,
    }
}

fn skill_events(events: &[CoreEvent]) -> Vec<(i32, Option<u32>, i32, i32, SkillEffect)> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::SkillUsed {
                skill,
                roll,
                bonus,
                dc,
                effect,
                ..
            } => Some((*skill, *roll, *bonus, *dc, *effect)),
            _ => None,
        })
        .collect()
}

fn stack_of(world: &World, item: ItemId) -> u32 {
    world.item(item).map_or(0, |i| i.stack_size)
}

fn healed(e: &(i32, Option<u32>, i32, i32, SkillEffect)) -> i32 {
    match e.4 {
        SkillEffect::Healed { amount } => amount,
        other => panic!("not a heal: {other:?}"),
    }
}

fn refusal(outcome: CommandOutcome) -> SkillRefusal {
    match rejected(outcome) {
        RejectReason::CannotUseSkill(r) => r,
        other => panic!("not a skill refusal: {other:?}"),
    }
}

// ---- Treat Injury ---------------------------------------------------------------------

/// One module-load script that first changes the player's abilities
/// (`(effect, ability, amount)`; ability 3 is Intelligence, 4 is Wisdom)
/// and then wounds `who` for `n`, so the two modifiers of the heal
/// formulas differ.
fn buff_and_hurt_on_load(m: &mut TestModule, changes: &[(&'static str, i32, i32)], who: E, n: i32) {
    let mut body: Vec<_> = changes
        .iter()
        .map(|(effect, ability, amount)| {
            d(
                "ApplyEffectToObject",
                vec![
                    E::I(2),
                    call(effect, vec![E::I(*ability), E::I(*amount)]),
                    pc(),
                    E::F(0.0),
                ],
            )
        })
        .collect();
    body.push(d(
        "ApplyEffectToObject",
        vec![E::I(0), call("EffectDamage", vec![E::I(n)]), who, E::F(0.0)],
    ));
    m.script("syn_sk_buff", body);
    m.on_module_load("syn_sk_buff");
}

#[test]
fn treat_injury_heals_ten_plus_skill_plus_wisdom_and_spends_one_unit() {
    // The player has Intelligence 14 (modifier +2, the synthetic skills' key
    // ability) and Wisdom 14, raised by 2 to 16 (modifier +3), and 18 hit
    // points, hurt down to 1. The skill value S is ranks + 2; the heal is
    // 10 + S + 3 (the lowest medpac tier), worked out by
    // hand: 15, 16 and 19, which the 17 missing points cap.
    for (ranks, skill, heal, capped) in [(0, 2, 15, 15), (1, 3, 16, 16), (4, 6, 19, 17)] {
        let mut m = skill_module();
        buff_and_hurt_on_load(&mut m, &[("EffectAbilityIncrease", 4, 2)], pc(), 17);
        let mut world = load_with(&m, &spec_with(ranks), 0);
        run(&mut world, 3);
        assert_eq!(hp(&world, player()), 1, "hurt down to one hit point");
        let kit = stuff(&mut world, MEDICAL, 2);
        let (outcome, mut events) = send(&mut world, 1, use_skill(TREAT, player(), None));
        assert!(
            matches!(outcome, CommandOutcome::Accepted { .. }),
            "{outcome:?}"
        );
        events.extend(run(&mut world, 5));
        let used = skill_events(&events);
        assert_eq!(used.len(), 1);
        assert_eq!(used[0].1, None, "no die");
        assert_eq!(used[0].2, skill, "ranks {ranks}: the skill value");
        assert_eq!(SKILL_TREAT_BASE + skill + 3, heal, "the hand sum");
        assert_eq!(healed(&used[0]), capped, "ranks {ranks}");
        assert_eq!(hp(&world, player()), 1 + capped);
        assert_eq!(stack_of(&world, kit), 1, "one unit spent");
    }
}

#[test]
fn treat_injury_refusals() {
    let mut m = skill_module();
    hurt_on_load(&mut m, pc(), 5);
    let mut world = load_with(&m, &spec_with(2), 0);
    run(&mut world, 3);
    // No medical equipment.
    let (o, _) = send(&mut world, 1, use_skill(TREAT, player(), None));
    assert_eq!(refusal(o), SkillRefusal::NeedsItem);
    // A wrong item named.
    let spikes = stuff(&mut world, SPIKES, 1);
    let (o, _) = send(&mut world, 2, use_skill(TREAT, player(), Some(spikes)));
    assert_eq!(refusal(o), SkillRefusal::WrongItem);
    // A droid is not treated.
    let kit = stuff(&mut world, MEDICAL, 1);
    let (o, _) = send(&mut world, 3, use_skill(TREAT, creature(), Some(kit)));
    assert_eq!(refusal(o), SkillRefusal::WrongTarget);
    // A skill id outside the table.
    let (o, _) = send(&mut world, 4, use_skill(99, player(), None));
    assert_eq!(refusal(o), SkillRefusal::NotASkill);
    // Healthy target: nothing to do.
    let mut full = load_with(&skill_module(), &spec_with(2), 0);
    run(&mut full, 3);
    let kit = stuff(&mut full, MEDICAL, 1);
    let (o, _) = send(&mut full, 1, use_skill(TREAT, player(), Some(kit)));
    assert_eq!(refusal(o), SkillRefusal::NothingToDo);
}

#[test]
fn passive_skills_and_a_non_trap_for_demolitions_are_refused() {
    let m = skill_module();
    let mut world = load_with(&m, &spec_with(2), 0);
    let (o, _) = send(&mut world, 1, use_skill(PERSUADE, creature(), None));
    assert_eq!(refusal(o), SkillRefusal::Passive);
    // Demolitions works on traps now: a creature is no trap.
    let (o, _) = send(&mut world, 2, use_skill(DEMOLITIONS, creature(), None));
    assert_eq!(refusal(o), SkillRefusal::WrongTarget);
}

// ---- Repair ---------------------------------------------------------------------------

#[test]
fn repair_mends_a_droid_with_repair_parts() {
    let mut m = skill_module();
    hurt_on_load(&mut m, tag("SYN_CREATURE"), 15);
    let mut world = load_with(&m, &spec_with(3), 0);
    run(&mut world, 3);
    let before = hp(&world, creature());
    assert!(before < 20, "the droid is hurt");
    let parts = stuff(&mut world, REPAIR_PARTS, 1);
    // The medical kit does not repair; a living creature is not a droid.
    let (o, _) = send(&mut world, 1, use_skill(REPAIR, player(), Some(parts)));
    assert_eq!(refusal(o), SkillRefusal::WrongTarget);
    let (o, mut events) = send(&mut world, 2, use_skill(REPAIR, creature(), None));
    assert!(matches!(o, CommandOutcome::Accepted { .. }), "{o:?}");
    events.extend(run(&mut world, 600));
    let used = skill_events(&events);
    assert_eq!(used.len(), 1, "the leader walks up and repairs once");
    assert!(healed(&used[0]) > 0);
    assert!(hp(&world, creature()) > before);
    assert!(world.item(parts).is_none(), "the last part is gone");
}

#[test]
fn repair_heals_fifteen_plus_skill_plus_intelligence() {
    // The player's Intelligence 14 is lowered by 4 to 10 (modifier 0) and its
    // Wisdom raised by 2 (modifier +3), so a wrong modifier shows. The skill
    // value S is ranks + 0 (the key ability is Intelligence); the heal is
    // 15 + S + 0 (the lowest repair-kit tier): 15 with no
    // ranks, 17 with two. The droid has 20 hit points, hurt down to 1.
    for (ranks, skill, heal) in [(0, 0, 15), (2, 2, 17)] {
        let mut m = skill_module();
        buff_and_hurt_on_load(
            &mut m,
            &[
                ("EffectAbilityDecrease", 3, 4),
                ("EffectAbilityIncrease", 4, 2),
            ],
            tag("SYN_CREATURE"),
            19,
        );
        let mut world = load_with(&m, &spec_with(ranks), 0);
        run(&mut world, 3);
        assert_eq!(hp(&world, creature()), 1, "the droid is hurt to one");
        stuff(&mut world, REPAIR_PARTS, 1);
        let (o, mut events) = send(&mut world, 1, use_skill(REPAIR, creature(), None));
        assert!(matches!(o, CommandOutcome::Accepted { .. }), "{o:?}");
        events.extend(run(&mut world, 600));
        let used = skill_events(&events);
        assert_eq!(used.len(), 1, "the leader walks up and repairs once");
        assert_eq!(used[0].1, None, "no die");
        assert_eq!(used[0].2, skill, "ranks {ranks}: the skill value");
        assert_eq!(SKILL_REPAIR_BASE + skill, heal, "the hand sum");
        assert_eq!(healed(&used[0]), heal);
        assert_eq!(hp(&world, creature()), 1 + heal);
    }
}

// ---- Computer Use ---------------------------------------------------------------------

#[test]
fn computer_use_spends_a_spike_and_runs_the_terminal_on_success() {
    let mut world = load_with(&skill_module(), &spec_with(2), 0);
    let spikes = stuff(&mut world, SPIKES, 3);
    let (o, mut events) = send(&mut world, 1, use_skill(COMPUTER, plc(), None));
    assert!(matches!(o, CommandOutcome::Accepted { .. }), "{o:?}");
    events.extend(run(&mut world, 10));
    let used = skill_events(&events);
    assert_eq!(used.len(), 1);
    assert_eq!(used[0].4, SkillEffect::ComputerAccessed);
    assert_eq!(stack_of(&world, spikes), 2);
    assert_eq!(num(&world, "syn_num"), Some(4), "OnUsed ran");
}

#[test]
fn computer_use_fails_against_a_hard_terminal_and_still_spends() {
    let mut m = skill_module();
    m.set("syn_p.utp", "OpenLockDC", Value::Byte(60));
    m.set("syn_p.utp", "Lockable", Value::Byte(1));
    let mut world = load_with(&m, &spec_with(2), 0);
    let spikes = stuff(&mut world, SPIKES, 1);
    let (_, mut events) = send(&mut world, 1, use_skill(COMPUTER, plc(), None));
    events.extend(run(&mut world, 10));
    let used = skill_events(&events);
    assert_eq!(used[0].4, SkillEffect::Failed);
    assert!(used[0].1.is_some(), "a die was rolled");
    assert!(world.item(spikes).is_none());
    assert_ne!(num(&world, "syn_num"), Some(4), "OnUsed did not run");
    // Without a spike the command is refused.
    let (o, _) = send(&mut world, 2, use_skill(COMPUTER, plc(), None));
    assert_eq!(refusal(o), SkillRefusal::NeedsItem);
}

// ---- Security keeps its lock path -----------------------------------------------------

#[test]
fn use_skill_security_goes_the_lock_path() {
    let mut m = skill_module();
    locked_door(&mut m);
    let mut world = load_with(&m, &spec_with(2), 0);
    // Outside combat the roll is a fixed 20, so a skill value
    // of 10 or more beats DC 15 with no die drawn.
    let draws = world.combat_draws();
    let door = interact_common::door();
    let (o, _) = send(&mut world, 1, use_skill(1, door, None));
    assert!(matches!(o, CommandOutcome::Accepted { .. }), "{o:?}");
    run(&mut world, 240);
    assert!(!world.is_locked(door));
    assert_eq!(world.combat_draws(), draws, "no die drawn");
}

// ---- scripts and saves ----------------------------------------------------------------

#[test]
fn action_use_skill_queues_the_attempt_for_its_caller() {
    let mut m = skill_module();
    // Runs after the damage: the module-load hook runs one script, so this
    // one is a delayed command of the first.
    m.script(
        "syn_sk_both",
        vec![
            d(
                "ApplyEffectToObject",
                vec![
                    E::I(0),
                    call("EffectDamage", vec![E::I(3)]),
                    pc(),
                    E::F(0.0),
                ],
            ),
            d(
                "DelayCommand",
                vec![
                    E::F(0.2),
                    act(vec![d(
                        "AssignCommand",
                        vec![
                            pc(),
                            act(vec![d(
                                "ActionUseSkill",
                                vec![E::I(TREAT), pc(), E::I(0), E::Invalid],
                            )]),
                        ],
                    )]),
                ],
            ),
        ],
    );
    m.on_module_load("syn_sk_both");
    let mut world = load_with(&m, &spec_with(2), 0);
    let kit = stuff(&mut world, MEDICAL, 1);
    let events = run(&mut world, 60);
    assert_eq!(skill_events(&events).len(), 1);
    assert!(world.item(kit).is_none());
}

#[test]
fn a_queued_skill_action_survives_a_cotoroid_save() {
    let mut m = skill_module();
    // The terminal is far away: the action is still approaching at the save.
    move_object(&mut m, "Placeable List", 0, 9.0, 0.0);
    let mut w = load_with(&m, &spec_with(2), 0);
    stuff(&mut w, SPIKES, 2);
    let (o, _) = send(&mut w, 1, use_skill(COMPUTER, plc(), None));
    assert!(matches!(o, CommandOutcome::Accepted { .. }), "{o:?}");
    run(&mut w, 5);
    let info = SaveInfo {
        profile: "synthetic".into(),
        origin: cotoroid_core::world_save::RunOrigin::tool("start content"),
        driver: None,
        mod_set: None,
    };
    let bytes = save_world(&w, &info)
        .expect("saves")
        .to_bytes()
        .expect("writes");
    let save = NativeSave::parse(&bytes).expect("parses");
    let mut manager = m.manager();
    let mut restored = restore_world(
        &save,
        RestoreContext {
            manager: &mut manager,
            profile: "synthetic",
            talk: None,
            module_source: None,
        },
    )
    .expect("restores")
    .world;
    let a = run(&mut w, 600);
    let b = run(&mut restored, 600);
    assert_eq!(
        skill_events(&a).len(),
        1,
        "the original finishes the attempt"
    );
    assert_eq!(a, b, "the restored world finishes it the same way");
    assert_eq!(
        determinism_hash(&a, &w.snapshot()).expect("hash"),
        determinism_hash(&b, &restored.snapshot()).expect("hash")
    );
}

fn num(world: &World, name: &str) -> Option<i8> {
    world
        .scripts()
        .and_then(|s| s.globals.numbers.get(name).copied())
}

// ---- Kit tiers ------------------------------------------------------------------------

/// Heals `target` (hurt to one hit point with a big pool) with a kit casting
/// `spell`, and returns the amount with the skill value and the ability
/// modifier of the user (Intelligence and Wisdom are both 14 here: +2).
fn tiered_heal(skill: i32, base_item: i32, spell: i32, who: EntityId) -> (i32, i32) {
    let m = skill_module();
    let mut world = load_with(&m, &spec_with(1), 0);
    run(&mut world, 3);
    world.test_set_max_hit_points(who, 200);
    world.test_set_points(who, 1, 0, 0);
    let before = hp(&world, who);
    stuff_casting(&mut world, base_item, 1, Some(spell));
    let (o, mut events) = send(&mut world, 1, use_skill(skill, who, None));
    assert!(matches!(o, CommandOutcome::Accepted { .. }), "{o:?}");
    events.extend(run(&mut world, 600));
    let used = skill_events(&events);
    assert_eq!(used.len(), 1);
    assert_eq!(hp(&world, who) - before, healed(&used[0]));
    (healed(&used[0]), used[0].2)
}

#[test]
fn a_medical_kit_heals_by_the_tier_of_the_power_it_casts() {
    for (spell, tier) in [(64, 1), (65, 2), (66, 3)] {
        let (amount, s) = tiered_heal(TREAT, MEDICAL, spell, player());
        assert_eq!(amount, 10 * tier + tier * s + 2, "row {spell}");
    }
}

#[test]
fn a_droid_repair_kit_heals_by_the_tier_of_the_power_it_casts() {
    for (spell, base, tier) in [(84, 15, 1), (127, 25, 2), (128, 35, 3)] {
        let (amount, s) = tiered_heal(REPAIR, REPAIR_PARTS, spell, creature());
        assert_eq!(amount, base + tier * s + 2, "row {spell}");
    }
}
