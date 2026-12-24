// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! Stealth mode (ADR-0024 amendment 7, `specs/perception.md`
//! section 9) on the synthetic combat module with a synthetic eight-row
//! `skills.2da` (row 4 is Stealth, 5 Awareness, 7 Treat Injury), a
//! synthetic `spells.2da` whose row 3 carries the cloaking-device label, and
//! the synthetic `ranges.2da`. Every value pinned here that the content does
//! not give is provisional. Nothing here
//! comes from game content.

use crate::combat_common;
use crate::dialogue_common;
use crate::perception_common;
use crate::scripts_common;
use crate::use_common;

use cotoroid_core::items::slots;
use cotoroid_core::items::store::{Item, ItemLocation};
use cotoroid_core::world_save::{RestoreContext, SaveInfo, restore_world, save_world};
use cotoroid_core::{ItemProp, PlayerSpec, World, determinism_hash};
use cotoroid_formats::gff::{Struct, Value};
use cotoroid_protocol::{
    CommandOutcome, CoreCommand, CoreEvent, EntityId, ItemId, Position, QueueMode, RejectReason,
    SkillEffect, SkillRefusal, StealthCause, StealthRefusal,
};
use cotoroid_resources::GameId;
use cotoroid_save::native::NativeSave;

use combat_common::{attack, creature, flag, num, player};
use scripts_common::{E, TestModule, act, call, d, s};
use use_common::*;

const STEALTH: i32 = 4;
const TREAT: i32 = 7;
const MEDICAL: i32 = 55;
const CLOAK_SPELL: i32 = 3;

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

/// `use_common`'s three powers plus row 3, the cloaking device.
fn spells_2da_with_cloak() -> Vec<u8> {
    cotoroid_rules::testing::table(
        &[
            "label",
            "name",
            "forcepoints",
            "masterspell",
            "usertype",
            "iconresref",
            "category",
            "maxcr",
            "range",
            "impactscript",
            "conjtime",
            "casttime",
            "catchtime",
            "conjanim",
            "hostilesetting",
        ],
        &[
            &[
                "Zap", "50", "5", "****", "1", "ip0", "0x1101", "3", "M", "syn_zap", "170", "1330",
                "0", "hand", "1",
            ],
            &[
                "ItemMed", "51", "0", "****", "4", "ip1", "0x1408", "3", "T", "syn_heal", "170",
                "1330", "0", "hand", "0",
            ],
            &[
                "ItemNade", "52", "0", "****", "4", "ip2", "0x1101", "3", "L", "syn_nade", "170",
                "1330", "0", "throw", "1",
            ],
            &[
                "ITEM_ABILITY_CLOAKING_DEVICE",
                "53",
                "0",
                "****",
                "4",
                "ip3",
                "0x1808",
                "3",
                "T",
                "syn_heal",
                "170",
                "1330",
                "0",
                "hand",
                "0",
            ],
        ],
    )
    .to_binary()
    .expect("2da")
}

/// The creature's skill list: ranks in Stealth (row 4) and Awareness (row 5).
fn skill_list(stealth: u8, awareness: u8) -> Value {
    let entry = |n: u8| {
        let mut s = Struct::new(0);
        s.push("Rank", Value::Byte(n));
        s
    };
    Value::List(vec![
        entry(0),
        entry(0),
        entry(0),
        entry(0),
        entry(stealth),
        entry(awareness),
    ])
}

/// The combat module with the skills, the cloak spell and perception
/// ranges. The creature (hostile, 1.5 m from the player) has the default
/// range row (20 m sight, 20 m hearing), one rank of Stealth and no Awareness.
fn module() -> TestModule {
    module_with(1, 0)
}

fn module_with(stealth: u8, awareness: u8) -> TestModule {
    let mut m = use_common::module();
    m.file("skills.2da", skills_2da());
    m.file("spells.2da", spells_2da_with_cloak());
    m.file("ranges.2da", perception_common::ranges());
    m.set("syn_c.utc", "PerceptionRange", Value::Byte(1));
    m.set("syn_c.utc", "SkillList", skill_list(stealth, awareness));
    m
}

fn spec_with(stealth_ranks: i32) -> PlayerSpec {
    let mut p = spec(10, 10);
    p.skills = vec![(1, 10), (TREAT, 1)];
    if stealth_ranks > 0 {
        p.skills.push((STEALTH, stealth_ranks));
    }
    p
}

fn set_stealth(enabled: bool) -> CoreCommand {
    CoreCommand::SetStealth {
        actor: player(),
        enabled,
    }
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

fn changes(events: &[CoreEvent]) -> Vec<(EntityId, bool, StealthCause)> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::StealthChanged {
                entity,
                active,
                cause,
                ..
            } => Some((*entity, *active, *cause)),
            _ => None,
        })
        .collect()
}

fn detections(events: &[CoreEvent]) -> Vec<(EntityId, EntityId, u32, i32, i32)> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::StealthDetected {
                observer,
                target,
                roll,
                bonus,
                dc,
                ..
            } => Some((*observer, *target, *roll, *bonus, *dc)),
            _ => None,
        })
        .collect()
}

fn refusal(outcome: CommandOutcome) -> RejectReason {
    rejected(outcome)
}

fn equip_generator(world: &mut World, spell: i32, slot: u8) -> ItemId {
    world
        .add_item(Item {
            template: None,
            tag: "SYN_GEN".into(),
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
                name: ACTIVATE,
                subtype: spell,
                uses_per_day: None,
                upgrade: None,
                ..Default::default()
            }],
            model_variation: 1,
            texture_variation: 0,
            value: 0,
            text: None,
            upgrades: Vec::new(),
            arrived: 0,
            location: ItemLocation::Equipped {
                owner: player(),
                slot,
            },
        })
        .expect("equipped")
}

fn stuff(world: &mut World, base_item: i32, stack: u32) -> ItemId {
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
            properties: 0,
            props: Vec::new(),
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

fn delayed(m: &mut TestModule, name: &str, seconds: f32, body: Vec<scripts_common::St>) {
    m.script(
        name,
        vec![d("DelayCommand", vec![E::F(seconds), act(body)])],
    );
    m.on_module_load(name);
}

fn xp(world: &World) -> i32 {
    world.sheet(player()).unwrap().progression.experience
}

// ---- entering and leaving --------------------------------------------------

#[test]
fn stealth_is_entered_and_left_by_command() {
    let mut world = load_with(&module(), &spec_with(3), 0);
    run(&mut world, 3);
    equip_generator(&mut world, CLOAK_SPELL, slots::BELT);
    assert!(!world.is_stealthed(player()));
    let (o, ev) = send(&mut world, 1, set_stealth(true));
    assert!(matches!(o, CommandOutcome::Accepted { .. }), "{o:?}");
    assert_eq!(changes(&ev), vec![(player(), true, StealthCause::Command)]);
    assert!(world.is_stealthed(player()));
    assert_eq!(world.snapshot().stealthed, vec![player()]);
    // Entering again is a no-op: accepted, no event.
    let (o, ev) = send(&mut world, 2, set_stealth(true));
    assert!(matches!(o, CommandOutcome::Accepted { .. }), "{o:?}");
    assert!(changes(&ev).is_empty());
    let (o, ev) = send(&mut world, 3, set_stealth(false));
    assert!(matches!(o, CommandOutcome::Accepted { .. }), "{o:?}");
    assert_eq!(changes(&ev), vec![(player(), false, StealthCause::Command)]);
    assert!(world.snapshot().stealthed.is_empty());
}

#[test]
fn the_stealth_skill_toggles_the_mode_on_the_actor() {
    let mut world = load_with(&module(), &spec_with(3), 0);
    run(&mut world, 3);
    equip_generator(&mut world, CLOAK_SPELL, slots::BELT);
    let (o, mut ev) = send(&mut world, 1, use_skill(STEALTH, player(), None));
    assert!(matches!(o, CommandOutcome::Accepted { .. }), "{o:?}");
    ev.extend(run(&mut world, 3));
    assert!(world.is_stealthed(player()));
    assert!(ev.iter().any(|e| matches!(
        e,
        CoreEvent::SkillUsed {
            skill: STEALTH,
            effect: SkillEffect::Stealth { active: true },
            ..
        }
    )));
    // The Stealth use itself does not break the mode it just made.
    assert_eq!(changes(&ev), vec![(player(), true, StealthCause::Command)]);
    let (_, mut ev) = send(&mut world, 2, use_skill(STEALTH, player(), None));
    ev.extend(run(&mut world, 3));
    assert!(!world.is_stealthed(player()));
    // Another target is refused.
    let (o, _) = send(&mut world, 3, use_skill(STEALTH, creature(), None));
    assert_eq!(
        refusal(o),
        RejectReason::CannotUseSkill(SkillRefusal::WrongTarget)
    );
}

#[test]
fn entering_needs_the_skill_and_a_generator() {
    // Neither.
    let mut world = load_with(&module(), &spec_with(0), 0);
    run(&mut world, 3);
    let not_allowed = RejectReason::CannotStealth(StealthRefusal::NotAllowed);
    let (o, _) = send(&mut world, 1, set_stealth(true));
    assert_eq!(refusal(o), not_allowed);
    let (o, _) = send(&mut world, 2, use_skill(STEALTH, player(), None));
    assert_eq!(
        refusal(o),
        RejectReason::CannotUseSkill(SkillRefusal::Untrained)
    );
    // An item with another power does not help.
    equip_generator(&mut world, 1, slots::IMPLANT);
    let (o, _) = send(&mut world, 3, set_stealth(true));
    assert_eq!(refusal(o), not_allowed);
    // The cloaking device without ranks is refused too.
    equip_generator(&mut world, CLOAK_SPELL, slots::BELT);
    assert!(world.has_stealth_generator(player()));
    let (o, _) = send(&mut world, 4, set_stealth(true));
    assert_eq!(refusal(o), not_allowed);
    assert!(!world.is_stealthed(player()));
    // Ranks without the generator are refused.
    let mut trained = load_with(&module(), &spec_with(3), 0);
    run(&mut trained, 3);
    let (o, _) = send(&mut trained, 1, set_stealth(true));
    assert_eq!(refusal(o), not_allowed);
    // Both: allowed.
    equip_generator(&mut trained, CLOAK_SPELL, slots::BELT);
    let (o, _) = send(&mut trained, 2, set_stealth(true));
    assert!(matches!(o, CommandOutcome::Accepted { .. }), "{o:?}");
    assert!(trained.is_stealthed(player()));
}

#[test]
fn entering_stealth_engages_solo_and_leaving_keeps_it_on() {
    let mut world = load_with(&module(), &spec_with(3), 0);
    run(&mut world, 3);
    equip_generator(&mut world, CLOAK_SPELL, slots::BELT);
    assert!(!world.control().solo());
    let _ = send(&mut world, 1, set_stealth(true));
    assert!(world.control().solo(), "stealth engages solo");
    let _ = send(&mut world, 2, set_stealth(false));
    assert!(
        world.control().solo(),
        "leaving does not restore the state from before (v0.6.0)"
    );
}

#[test]
fn leaving_stealth_keeps_solo_when_it_was_on() {
    let mut world = load_with(&module(), &spec_with(3), 0);
    run(&mut world, 3);
    equip_generator(&mut world, CLOAK_SPELL, slots::BELT);
    world.party_set_solo(true);
    let _ = send(&mut world, 1, set_stealth(true));
    assert!(world.control().solo());
    let _ = send(&mut world, 2, set_stealth(false));
    assert!(world.control().solo(), "Solo Mode stays on");
}

#[test]
fn a_manual_solo_toggle_does_not_end_stealth() {
    let mut world = load_with(&module(), &spec_with(3), 0);
    run(&mut world, 3);
    equip_generator(&mut world, CLOAK_SPELL, slots::BELT);
    let _ = send(&mut world, 1, set_stealth(true));
    world.party_set_solo(false);
    run(&mut world, 3);
    assert!(world.is_stealthed(player()));
    let _ = send(&mut world, 2, set_stealth(false));
    assert!(!world.control().solo(), "a manual toggle is the player's");
}

#[test]
fn selecting_another_party_member_keeps_solo_mode_and_stealth() {
    let mut m = module();
    perception_common::add_creature(&mut m, "syn_mate", "SYN_MATE", (0.5, 2.0, 0.0), 2, None);
    let mut world = load_with(&m, &spec_with(3), 0);
    run(&mut world, 3);
    equip_generator(&mut world, CLOAK_SPELL, slots::BELT);
    let mate = world
        .scripts()
        .and_then(|s| s.tags.get("syn_mate"))
        .and_then(|l| l.first().copied())
        .expect("mate");
    world.party_add_member(2, mate).expect("joins");
    let _ = send(&mut world, 1, set_stealth(true));
    assert!(world.control().solo());
    let (r, _) = send(&mut world, 2, CoreCommand::SetLeader { actor: mate });
    assert!(matches!(r, CommandOutcome::Accepted { .. }), "{r:?}");
    run(&mut world, 3);
    assert_eq!(world.control().leader(), Some(mate));
    assert!(world.control().solo(), "the switch leaves Solo Mode on");
    assert!(world.is_stealthed(player()), "and the stealth of the other");
    let (r, _) = send(&mut world, 3, CoreCommand::SetLeader { actor: player() });
    assert!(matches!(r, CommandOutcome::Accepted { .. }), "{r:?}");
    assert!(world.control().solo());
    assert!(world.is_stealthed(player()));
}

#[test]
fn combat_starting_ends_stealth() {
    let mut world = load_with(&module(), &spec_with(3), 0);
    run(&mut world, 3);
    equip_generator(&mut world, CLOAK_SPELL, slots::BELT);
    let _ = send(&mut world, 1, set_stealth(true));
    assert!(world.is_stealthed(player()));
    world.force_in_combat(player());
    let ev = run(&mut world, 2);
    assert!(!world.is_stealthed(player()));
    assert!(changes(&ev).contains(&(player(), false, StealthCause::Combat)));
    assert!(world.control().solo(), "Solo Mode stays on");
}

#[test]
fn stealth_and_solo_mode_survive_a_cotoroid_save() {
    let m = module();
    let mut w = load_with(&m, &spec_with(3), 0);
    run(&mut w, 3);
    equip_generator(&mut w, CLOAK_SPELL, slots::BELT);
    w.party_set_solo(true);
    let _ = send(&mut w, 1, set_stealth(true));
    run(&mut w, 30);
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
    assert!(restored.is_stealthed(player()));
    assert!(restored.control().solo());
    // Leaving after the load leaves Solo Mode on in both.
    let _ = send(&mut w, 2, set_stealth(false));
    let _ = send(&mut restored, 2, set_stealth(false));
    assert!(w.control().solo());
    assert!(restored.control().solo());
    // And with it off beforehand.
    let mut w = load_with(&m, &spec_with(3), 0);
    run(&mut w, 3);
    equip_generator(&mut w, CLOAK_SPELL, slots::BELT);
    let _ = send(&mut w, 1, set_stealth(true));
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
    let _ = send(&mut restored, 2, set_stealth(false));
    assert!(restored.control().solo(), "no restore of the earlier off");
}

/// [`module`] with one more base item: a stealth unit, known by its label
/// alone. Returns its row too.
fn module_with_a_stealth_unit() -> (TestModule, i32) {
    let mut table = cotoroid_rules::testing::synthetic_source()
        .remove("baseitems")
        .expect("synthetic table");
    let row = i32::try_from(table.row_count()).expect("small");
    let label = table.column_index("label").expect("label column");
    let mut cells = vec![None; table.column_count()];
    cells[label] = Some("Stealth_Unit".to_owned());
    table.push_row(cells);
    let mut m = module();
    m.file("baseitems.2da", table.to_binary().expect("2da"));
    (m, row)
}

/// Equips a belt of this base item with no property at all.
fn equip_plain_belt(world: &mut World, base_item: i32) {
    let belt = stuff(world, base_item, 1);
    let mut item = world.item(belt).expect("the belt").clone();
    item.location = ItemLocation::Equipped {
        owner: player(),
        slot: slots::BELT,
    };
    world.add_item(item).expect("equipped");
}

#[test]
fn a_worn_stealth_unit_needs_no_property_of_its_own_in_either_game() {
    let (m, unit) = module_with_a_stealth_unit();
    for game in [GameId::K1, GameId::K2] {
        let mut world = load_with(&m, &spec_with(3), 0);
        world.set_game_for_test(game);
        run(&mut world, 3);
        // Another belt does not help.
        equip_plain_belt(&mut world, 0);
        assert!(!world.has_stealth_generator(player()), "{game:?}");
        let (o, _) = send(&mut world, 1, set_stealth(true));
        assert_eq!(
            refusal(o),
            RejectReason::CannotStealth(StealthRefusal::NotAllowed),
            "{game:?}"
        );
        let mut world = load_with(&m, &spec_with(3), 0);
        world.set_game_for_test(game);
        run(&mut world, 3);
        // Nor does the unit in the pack.
        stuff(&mut world, unit, 1);
        assert!(!world.has_stealth_generator(player()), "{game:?}");
        equip_plain_belt(&mut world, unit);
        assert!(world.has_stealth_generator(player()), "{game:?}");
        let (o, _) = send(&mut world, 1, set_stealth(true));
        assert!(
            matches!(o, CommandOutcome::Accepted { .. }),
            "{game:?} {o:?}"
        );
        assert!(world.is_stealthed(player()), "{game:?}");
    }
}

#[test]
fn a_worn_stealth_unit_without_ranks_is_refused() {
    let (m, unit) = module_with_a_stealth_unit();
    let mut world = load_with(&m, &spec_with(0), 0);
    run(&mut world, 3);
    equip_plain_belt(&mut world, unit);
    let (o, _) = send(&mut world, 1, set_stealth(true));
    assert_eq!(
        refusal(o),
        RejectReason::CannotStealth(StealthRefusal::NotAllowed)
    );
}

#[test]
fn a_camouflage_power_or_the_cloaking_feat_hides_without_ranks_or_a_unit_in_kotor_two() {
    for (powers, feats) in [
        (&[156][..], &[][..]),
        (&[157], &[]),
        (&[158], &[]),
        (&[], &[201]),
    ] {
        for game in [GameId::K1, GameId::K2] {
            let mut world = load_with(&module(), &spec_with(0), 0);
            world.set_game_for_test(game);
            run(&mut world, 3);
            for power in powers {
                world.learn_power(player(), *power);
            }
            world.grant_test_feats(player(), feats);
            let (o, _) = send(&mut world, 1, set_stealth(true));
            let what = format!("{game:?} {powers:?} {feats:?}");
            if game == GameId::K1 {
                assert_eq!(
                    refusal(o),
                    RejectReason::CannotStealth(StealthRefusal::NotAllowed),
                    "{what}"
                );
            } else {
                assert!(matches!(o, CommandOutcome::Accepted { .. }), "{what} {o:?}");
                assert!(world.is_stealthed(player()), "{what}");
            }
        }
    }
}

#[test]
fn the_upper_camouflage_powers_raise_stealth_at_all_times_in_kotor_two() {
    // (ranks, powers learned, what KotOR II adds; KotOR I adds nothing)
    for (ranks, powers, added) in [
        (0, &[156][..], 1),
        (3, &[156], 0),
        (0, &[157], 5),
        (3, &[157], 4),
        (0, &[156, 157, 158], 9),
        (3, &[157, 158], 8),
    ] {
        for game in [GameId::K1, GameId::K2] {
            let mut world = load_with(&module(), &spec_with(ranks), 0);
            world.set_game_for_test(game);
            run(&mut world, 3);
            let before = world.skill_value(player(), STEALTH).unwrap_or(0);
            for power in powers {
                world.learn_power(player(), *power);
            }
            let after = world.skill_value(player(), STEALTH).unwrap_or(0);
            let want = if game == GameId::K2 { added } else { 0 };
            assert_eq!(after - before, want, "{game:?} {ranks} {powers:?}");
            assert!(!world.is_stealthed(player()));
        }
    }
}

#[test]
fn a_generator_in_the_pack_does_not_count() {
    let mut world = load_with(&module(), &spec_with(0), 0);
    run(&mut world, 3);
    equip_generator(&mut world, CLOAK_SPELL, slots::BELT);
    assert!(world.has_stealth_generator(player()));
    // Not equipped: a plain pack item with the property.
    let mut w2 = load_with(&module(), &spec_with(0), 0);
    run(&mut w2, 3);
    w2.add_item(Item {
        template: None,
        tag: "SYN_GEN".into(),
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
            name: ACTIVATE,
            subtype: CLOAK_SPELL,
            uses_per_day: None,
            upgrade: None,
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
    .expect("pack");
    assert!(!w2.has_stealth_generator(player()));
}

#[test]
fn entering_is_refused_in_combat() {
    let mut world = load_with(&module(), &spec_with(3), 0);
    run(&mut world, 3);
    equip_generator(&mut world, CLOAK_SPELL, slots::BELT);
    let (o, _) = send(&mut world, 1, attack(creature(), QueueMode::Replace));
    assert!(matches!(o, CommandOutcome::Accepted { .. }), "{o:?}");
    run(&mut world, 100);
    assert!(world.in_combat(player()));
    let (o, _) = send(&mut world, 2, set_stealth(true));
    assert_eq!(
        refusal(o),
        RejectReason::CannotStealth(StealthRefusal::InCombat)
    );
}

#[test]
fn entering_is_refused_in_a_conversation() {
    let mut m = module();
    m.file(
        &format!("{}.dlg", dialogue_common::DLG),
        dialogue_common::bytes(&dialogue_common::two_step()),
    );
    m.script(
        "syn_conv",
        dialogue_common::start_from_creature(dialogue_common::DLG),
    );
    m.on_module_load("syn_conv");
    let mut world = load_with(&m, &spec_with(3), 0);
    run(&mut world, 5);
    equip_generator(&mut world, CLOAK_SPELL, slots::BELT);
    let (o, _) = send(&mut world, 1, set_stealth(true));
    assert!(matches!(o, CommandOutcome::Rejected(_)), "{o:?}");
    assert!(!world.is_stealthed(player()));
}

// ---- movement --------------------------------------------------------------

fn step_lengths(events: &[CoreEvent], who: EntityId) -> Vec<i64> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::EntityMoved {
                entity, from, to, ..
            } if *entity == who => {
                let dx = to.x_mm - from.x_mm;
                let dy = to.y_mm - from.y_mm;
                Some((dx * dx + dy * dy).isqrt())
            }
            _ => None,
        })
        .collect()
}

fn walk_north(stealthed: bool) -> (Vec<i64>, i64, i64) {
    let mut world = load_with(&module(), &spec_with(3), 0);
    run(&mut world, 3);
    equip_generator(&mut world, CLOAK_SPELL, slots::BELT);
    if stealthed {
        let (o, _) = send(&mut world, 1, set_stealth(true));
        assert!(matches!(o, CommandOutcome::Accepted { .. }), "{o:?}");
    }
    let (o, mut ev) = send(
        &mut world,
        2,
        CoreCommand::MoveIntent {
            entity: player(),
            target: Position::new(500, 3_500, 0),
        },
    );
    assert!(matches!(o, CommandOutcome::Accepted { .. }), "{o:?}");
    ev.extend(run(&mut world, 60));
    let speeds = world.gait_speeds(player()).expect("speeds");
    (
        step_lengths(&ev, player()),
        speeds.walk_mm_per_tick,
        speeds.run_mm_per_tick,
    )
}

#[test]
fn a_stealthed_creature_moves_at_walking_speed() {
    let (free, walk, run_speed) = walk_north(false);
    let (hidden, walk2, _) = walk_north(true);
    assert_eq!(walk, walk2);
    let last_free = *free.iter().max().expect("moved");
    let last_hidden = *hidden.iter().max().expect("moved");
    assert_eq!(last_free, run_speed, "unhidden: the run speed");
    assert_eq!(last_hidden, walk, "stealthed: the walk speed");
    assert!(walk <= run_speed);
}

// ---- what breaks it --------------------------------------------------------

#[test]
fn attacking_breaks_stealth() {
    let mut world = load_with(&module(), &spec_with(3), 0);
    run(&mut world, 3);
    equip_generator(&mut world, CLOAK_SPELL, slots::BELT);
    let (_, _) = send(&mut world, 1, set_stealth(true));
    let (o, mut ev) = send(&mut world, 2, attack(creature(), QueueMode::Replace));
    assert!(matches!(o, CommandOutcome::Accepted { .. }), "{o:?}");
    ev.extend(run(&mut world, 120));
    assert!(
        changes(&ev).contains(&(player(), false, StealthCause::Attacked)),
        "{:?}",
        changes(&ev)
    );
    assert!(!world.is_stealthed(player()));
}

#[test]
fn being_hit_breaks_stealth() {
    let mut m = module();
    delayed(
        &mut m,
        "syn_hit",
        4.0,
        vec![d(
            "ApplyEffectToObject",
            vec![
                E::I(0),
                call("EffectDamage", vec![E::I(3)]),
                pc(),
                E::F(0.0),
            ],
        )],
    );
    let mut world = load_with(&m, &spec_with(3), 0);
    run(&mut world, 3);
    equip_generator(&mut world, CLOAK_SPELL, slots::BELT);
    let _ = send(&mut world, 1, set_stealth(true));
    assert!(world.is_stealthed(player()));
    let ev = run(&mut world, 300);
    assert!(
        changes(&ev).contains(&(player(), false, StealthCause::Hit)),
        "{:?}",
        changes(&ev)
    );
}

#[test]
fn a_conversation_breaks_stealth() {
    let mut m = module();
    m.file(
        &format!("{}.dlg", dialogue_common::DLG),
        dialogue_common::bytes(&dialogue_common::two_step()),
    );
    delayed(
        &mut m,
        "syn_conv",
        4.0,
        dialogue_common::start_from_creature(dialogue_common::DLG),
    );
    let mut world = load_with(&m, &spec_with(3), 0);
    run(&mut world, 3);
    equip_generator(&mut world, CLOAK_SPELL, slots::BELT);
    let _ = send(&mut world, 1, set_stealth(true));
    let ev = run(&mut world, 300);
    assert!(
        changes(&ev).contains(&(player(), false, StealthCause::Conversation)),
        "{:?}",
        changes(&ev)
    );
}

#[test]
fn a_skill_use_keeps_stealth() {
    let mut m = module();
    m.script(
        "syn_hurt_pc",
        vec![d(
            "ApplyEffectToObject",
            vec![
                E::I(0),
                call("EffectDamage", vec![E::I(3)]),
                pc(),
                E::F(0.0),
            ],
        )],
    );
    m.on_module_load("syn_hurt_pc");
    let mut world = load_with(&m, &spec_with(3), 0);
    run(&mut world, 3);
    equip_generator(&mut world, CLOAK_SPELL, slots::BELT);
    let _ = send(&mut world, 1, set_stealth(true));
    assert!(world.is_stealthed(player()));
    let kit = stuff(&mut world, MEDICAL, 1);
    let (o, mut ev) = send(&mut world, 2, use_skill(TREAT, player(), Some(kit)));
    assert!(matches!(o, CommandOutcome::Accepted { .. }), "{o:?}");
    ev.extend(run(&mut world, 10));
    assert!(
        !changes(&ev)
            .iter()
            .any(|(_, active, cause)| !*active && *cause == StealthCause::SkillUsed),
        "{:?}",
        changes(&ev)
    );
    assert!(
        world.is_stealthed(player()),
        "a skill use coexists with stealth (v0.6.0)"
    );
}

// ---- detection -------------------------------------------------------------

#[test]
fn a_high_stealth_is_never_detected_and_a_low_one_is() {
    // Stealth 40 ranks: the DC is above any roll.
    let mut hidden = load_with(&module(), &spec_with(40), 0);
    run(&mut hidden, 3);
    equip_generator(&mut hidden, CLOAK_SPELL, slots::BELT);
    let _ = send(&mut hidden, 1, set_stealth(true));
    let ev = run(&mut hidden, 60 * 30);
    assert!(detections(&ev).is_empty());
    assert!(!hidden.object_seen(creature(), player()));
    assert!(hidden.stealth_stats().rolls > 0, "rolled each pass");
    assert!(hidden.is_stealthed(player()), "nothing broke it");

    // One rank against a watchful observer: its roll gets through within a few windows.
    let mut seen = load_with(&module_with(1, 12), &spec_with(1), 0);
    run(&mut seen, 3);
    equip_generator(&mut seen, CLOAK_SPELL, slots::BELT);
    let _ = send(&mut seen, 1, set_stealth(true));
    let ev = run(&mut seen, 60 * 40);
    let found = detections(&ev);
    assert_eq!(found.len(), 1, "detected once: {found:?}");
    let (obs, target, roll, bonus, dc) = found[0];
    assert_eq!((obs, target), (creature(), player()));
    assert!(i64::from(roll) + i64::from(bonus) >= i64::from(dc));
    assert!(seen.object_seen(creature(), player()), "now perceived");
}

/// An observer's roll is held for 20 s, not drawn again
/// every pass, so over 60 s it changes three times at most (each pair on its
/// own phase) and at least twice.
#[test]
fn the_detection_roll_is_held_for_twenty_seconds() {
    let mut w = load_with(&module(), &spec_with(40), 0);
    run(&mut w, 3);
    equip_generator(&mut w, CLOAK_SPELL, slots::BELT);
    let _ = send(&mut w, 1, set_stealth(true));
    let mut rolls = Vec::new();
    for _ in 0..60 {
        rolls.push(
            w.stealth_held_roll(creature(), player())
                .expect("a hostile observer rolls"),
        );
        run(&mut w, 60);
    }
    let changes = rolls.windows(2).filter(|p| p[0] != p[1]).count();
    assert!(changes <= 3, "held, not redrawn each second: {rolls:?}");
    let distinct: std::collections::BTreeSet<u32> = rolls.iter().copied().collect();
    assert!(distinct.len() >= 2, "it does change: {rolls:?}");
}

#[test]
fn a_friendly_observer_does_not_roll() {
    let mut m = module();
    m.set("syn_c.utc", "FactionID", Value::Word(2));
    let mut world = load_with(&m, &spec_with(40), 0);
    run(&mut world, 3);
    equip_generator(&mut world, CLOAK_SPELL, slots::BELT);
    let _ = send(&mut world, 1, set_stealth(true));
    let ev = run(&mut world, 60 * 3);
    assert!(detections(&ev).is_empty());
    assert_eq!(world.stealth_stats().rolls, 0);
    assert!(world.object_seen(creature(), player()), "friends see you");
}

#[test]
fn detection_is_repeatable_for_the_same_seed() {
    let go = |seed: u64| {
        let mut w = load_with(&module(), &spec_with(1), seed);
        run(&mut w, 3);
        equip_generator(&mut w, CLOAK_SPELL, slots::BELT);
        let _ = send(&mut w, 1, set_stealth(true));
        let ev = run(&mut w, 60 * 40);
        (
            detections(&ev),
            determinism_hash(&ev, &w.snapshot()).unwrap(),
        )
    };
    assert_eq!(go(5), go(5));
}

// ---- stealth XP ------------------------------------------------------------

fn pool_script(m: &mut TestModule, enabled: bool, award_at: &[f32]) {
    let mut body = vec![
        d("SetMaxStealthXP", vec![E::I(60)]),
        d("SetCurrentStealthXP", vec![E::I(60)]),
    ];
    if enabled {
        body.push(d("SetStealthXPEnabled", vec![E::I(1)]));
    }
    for t in award_at {
        body.push(d(
            "DelayCommand",
            vec![E::F(*t), act(vec![d("AwardStealthXP", vec![pc()])])],
        ));
    }
    m.script("syn_pool", body);
    m.on_module_load("syn_pool");
}

#[test]
fn the_award_needs_the_enabled_flag() {
    let mut m = module();
    pool_script(&mut m, false, &[1.0]);
    let mut world = load_with(&m, &spec_with(3), 0);
    let before = xp(&world);
    run(&mut world, 120);
    assert_eq!(xp(&world), before, "disabled gives nothing");

    let mut m = module();
    pool_script(&mut m, true, &[1.0]);
    let mut world = load_with(&m, &spec_with(3), 0);
    let before = xp(&world);
    run(&mut world, 120);
    assert_eq!(xp(&world), before + 60);
}

#[test]
fn the_award_empties_the_pool_so_a_second_gives_nothing() {
    let mut m = module();
    pool_script(&mut m, true, &[1.0, 2.0]);
    let mut world = load_with(&m, &spec_with(3), 0);
    let before = xp(&world);
    run(&mut world, 240);
    assert_eq!(xp(&world), before + 60, "once");
}

#[test]
fn the_flags_read_back_through_their_routines() {
    let mut m = module();
    m.script(
        "syn_flags",
        vec![
            d("SetMaxStealthXP", vec![E::I(33)]),
            d("SetStealthXPDecrement", vec![E::I(7)]),
            d("SetStealthXPEnabled", vec![E::I(1)]),
            d(
                "SetGlobalNumber",
                vec![s("syn_num"), call("GetMaxStealthXP", vec![])],
            ),
            d(
                "SetGlobalBoolean",
                vec![s("syn_flag"), call("GetStealthXPEnabled", vec![])],
            ),
        ],
    );
    m.on_module_load("syn_flags");
    let mut world = load_with(&m, &spec_with(3), 0);
    run(&mut world, 3);
    assert_eq!(num(&world, "syn_num"), Some(33));
    assert_eq!(flag(&world, "syn_flag"), Some(true));
}

/// The pool script of the countdown tests: 100 in the pool, 30 per
/// deduction, awarded at 45 s; `flip_at` turns the creature hostile then.
fn countdown_module(faction: u16, flip_at: Option<f32>, attack_at: Option<f32>) -> TestModule {
    let mut m = module();
    m.set("syn_c.utc", "FactionID", Value::Word(faction));
    let mut body = vec![
        d("SetMaxStealthXP", vec![E::I(100)]),
        d("SetCurrentStealthXP", vec![E::I(100)]),
        d("SetStealthXPEnabled", vec![E::I(1)]),
        d("SetStealthXPDecrement", vec![E::I(30)]),
        d(
            "DelayCommand",
            vec![E::F(45.0), act(vec![d("AwardStealthXP", vec![pc()])])],
        ),
    ];
    if let Some(t) = attack_at {
        body.push(d(
            "DelayCommand",
            vec![
                E::F(t),
                act(vec![d(
                    "AssignCommand",
                    vec![
                        perception_common::obj("SYN_CREATURE"),
                        act(vec![d("ActionAttack", vec![pc(), E::I(0)])]),
                    ],
                )]),
            ],
        ));
    }
    if let Some(t) = flip_at {
        body.push(d(
            "DelayCommand",
            vec![
                E::F(t),
                act(vec![d(
                    "ChangeToStandardFaction",
                    vec![perception_common::obj("SYN_CREATURE"), E::I(1)],
                )]),
            ],
        ));
    }
    m.script("syn_pool", body);
    m.on_module_load("syn_pool");
    m
}

fn awarded(world: &mut World) -> i32 {
    let before = xp(world);
    run(world, 60 * 46);
    xp(world) - before
}

#[test]
fn an_attack_inside_the_countdown_costs_the_decrement_once() {
    // The hostile creature newly sees the player and attacks at once.
    let mut world = load_with(&countdown_module(1, None, Some(2.0)), &spec_with(1), 0);
    assert_eq!(awarded(&mut world), 70);
    assert_eq!(world.stealth_stats().deductions, 1);
    assert!(world.stealth_stats().countdowns_armed >= 1);
}

/// The 6 s timer subtracts the loss when it runs out, with no attack.
#[test]
fn a_hostile_sighting_costs_the_decrement_when_the_timer_runs_out() {
    let mut world = load_with(&countdown_module(1, None, None), &spec_with(1), 0);
    assert_eq!(awarded(&mut world), 70);
    assert_eq!(world.stealth_stats().countdowns_armed, 1);
    assert_eq!(world.stealth_stats().deductions, 1);
    assert!(world.stealth_countdowns_empty());
}

#[test]
fn a_friendly_sighting_arms_nothing_and_costs_nothing() {
    let mut world = load_with(&countdown_module(2, None, None), &spec_with(1), 0);
    assert_eq!(awarded(&mut world), 100);
    assert_eq!(world.stealth_stats().countdowns_armed, 0);
    assert_eq!(world.stealth_stats().deductions, 0);
}

/// Nothing arms while the area's stealth experience is disabled.
#[test]
fn nothing_arms_while_the_area_pool_is_disabled() {
    let mut m = module();
    m.set("syn_c.utc", "FactionID", Value::Word(1));
    m.script(
        "syn_pool",
        vec![
            d("SetMaxStealthXP", vec![E::I(100)]),
            d("SetCurrentStealthXP", vec![E::I(100)]),
            d("SetStealthXPDecrement", vec![E::I(30)]),
        ],
    );
    m.on_module_load("syn_pool");
    let mut world = load_with(&m, &spec_with(1), 0);
    run(&mut world, 60 * 12);
    assert_eq!(world.stealth_stats().countdowns_armed, 0);
    assert_eq!(world.stealth_xp_state().3, 100);
}

#[test]
fn an_attack_after_the_timer_ran_out_costs_nothing_more() {
    // A hostile creature sees the player at once (arms) and attacks at 9 s: the timer ran out
    // at 6 s and took the decrement once; the attack finds no countdown.
    let mut world = load_with(&countdown_module(1, None, Some(9.0)), &spec_with(1), 0);
    assert_eq!(awarded(&mut world), 70);
    assert_eq!(world.stealth_stats().deductions, 1);
}

#[test]
fn the_countdown_state_survives_a_cotoroid_save() {
    let m = countdown_module(1, None, None);
    let mut w = load_with(&m, &spec_with(1), 0);
    run(&mut w, 60);
    assert!(!w.stealth_countdowns_empty(), "armed and running");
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
    assert!(!restored.stealth_countdowns_empty());
    let a = run(&mut w, 600);
    let b = run(&mut restored, 600);
    assert_eq!(a, b);
    assert_eq!(
        determinism_hash(&a, &w.snapshot()).unwrap(),
        determinism_hash(&b, &restored.snapshot()).unwrap()
    );
    assert!(w.stealth_countdowns_empty() && restored.stealth_countdowns_empty());
}

// ---- save and restore ------------------------------------------------------

#[test]
fn stealth_survives_a_cotoroid_save() {
    let m = module();
    let mut w = load_with(&m, &spec_with(3), 0);
    run(&mut w, 3);
    equip_generator(&mut w, CLOAK_SPELL, slots::BELT);
    let _ = send(&mut w, 1, set_stealth(true));
    run(&mut w, 100);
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
    assert!(restored.is_stealthed(player()));
    assert_eq!(restored.snapshot().stealthed, vec![player()]);
    let a = run(&mut w, 600);
    let b = run(&mut restored, 600);
    assert_eq!(a, b);
    assert_eq!(
        determinism_hash(&a, &w.snapshot()).unwrap(),
        determinism_hash(&b, &restored.snapshot()).unwrap()
    );
}

#[test]
fn the_pool_and_flags_survive_a_cotoroid_save() {
    let mut m = module();
    m.script(
        "syn_pool",
        vec![
            d("SetMaxStealthXP", vec![E::I(40)]),
            d("SetCurrentStealthXP", vec![E::I(40)]),
            d("SetStealthXPEnabled", vec![E::I(1)]),
            d(
                "DelayCommand",
                vec![E::F(3.0), act(vec![d("AwardStealthXP", vec![pc()])])],
            ),
        ],
    );
    m.on_module_load("syn_pool");
    let mut w = load_with(&m, &spec_with(3), 0);
    let before = xp(&w);
    run(&mut w, 30);
    let info = SaveInfo {
        profile: "synthetic".into(),
        origin: cotoroid_core::world_save::RunOrigin::tool("start content"),
        driver: None,
        mod_set: None,
    };
    let bytes = save_world(&w, &info).unwrap().to_bytes().unwrap();
    let save = NativeSave::parse(&bytes).unwrap();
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
    .unwrap()
    .world;
    run(&mut restored, 300);
    assert_eq!(xp(&restored), before + 40);
}

// ---- opposed perception ---------------------

fn stealthed_world(m: &TestModule, ranks: i32) -> World {
    let mut w = load_with(m, &spec_with(ranks), 0);
    run(&mut w, 3);
    equip_generator(&mut w, CLOAK_SPELL, slots::BELT);
    let _ = send(&mut w, 1, set_stealth(true));
    w
}

/// An observer with no Stealth of its own gains nothing from that: the target's
/// Stealth decides. With a high Stealth neither sense detects it.
#[test]
fn an_observer_without_stealth_does_not_hear_through_a_high_stealth() {
    let mut w = stealthed_world(&module_with(0, 0), 40);
    let (see, hear, ..) = w.test_stealth_evaluate(creature(), player()).unwrap();
    assert!(!hear && !see, "neither hears nor sees");
    let ev = run(&mut w, 60 * 30);
    assert!(!w.object_heard(creature(), player()));
    assert!(!w.object_seen(creature(), player()));
    assert!(detections(&ev).is_empty(), "no detection");
}

/// With a Stealth of its own the observer's score decides both senses. A very high
/// Stealth hides the target from both; a very high Awareness shows it to both.
#[test]
fn each_sense_scores_on_its_own() {
    let w = stealthed_world(&module_with(1, 0), 40);
    let (see, hear, ..) = w.test_stealth_evaluate(creature(), player()).unwrap();
    assert!(!see && !hear, "stealth 40 against awareness 0");
    let w = stealthed_world(&module_with(1, 60), 1);
    let (see, hear, roll, bonus) = w.test_stealth_evaluate(creature(), player()).unwrap();
    assert!(see && hear, "awareness 60 against stealth 1");
    assert!(
        i64::from(roll) + i64::from(bonus) >= 1,
        "the score reaches 1"
    );
}

/// The pre-gates. Nothing is detected outside the ranges, in either sense.
#[test]
fn nothing_is_detected_outside_the_scan_radius() {
    let mut m = module_with(1, 60);
    m.file("ranges.2da", ranges_with_party_rows());
    // Row 0 of the table: 1 m sight, 1 m hearing; the creature is 1.5 m away.
    m.set("syn_c.utc", "PerceptionRange", Value::Byte(0));
    let w = stealthed_world(&m, 1);
    let (see, hear, ..) = w.test_stealth_evaluate(creature(), player()).unwrap();
    assert!(!see && !hear, "1.5 m is beyond a 1 m radius");
}

/// Sight is limited by the sight range alone, hearing by the hearing range alone; the
/// scan radius is the larger.
#[test]
fn sight_and_hearing_have_their_own_ranges() {
    let mut m = module_with(1, 60);
    m.file("ranges.2da", ranges_with_party_rows());
    // Row 4: sight 1 m, hearing 5 m. The creature is 1.5 m away: heard, not seen.
    m.set("syn_c.utc", "PerceptionRange", Value::Byte(4));
    let w = stealthed_world(&m, 1);
    let (see, hear, ..) = w.test_stealth_evaluate(creature(), player()).unwrap();
    assert!(hear && !see, "heard (5 m) but out of sight (1 m)");
}

/// `ranges.2da` with rows for the party (11, 12) and combat (18), and two short rows.
fn ranges_with_party_rows() -> Vec<u8> {
    let mut rows: Vec<[String; 3]> = Vec::new();
    for i in 0..19 {
        let (label, a, b) = match i {
            0 => ("tiny".to_owned(), "1", "1"),
            1 => ("percepRngDefault".to_owned(), "20", "20"),
            2 => ("percepRngPlayer".to_owned(), "30", "15"),
            4 => ("sight1hear5".to_owned(), "1", "5"),
            11 => ("follower".to_owned(), "7", "8"),
            12 => ("leader".to_owned(), "9", "10"),
            18 => ("combat".to_owned(), "3", "4"),
            n => (format!("filler{n}"), "20", "20"),
        };
        rows.push([label, a.to_owned(), b.to_owned()]);
    }
    let refs: Vec<[&str; 3]> = rows
        .iter()
        .map(|r| [r[0].as_str(), r[1].as_str(), r[2].as_str()])
        .collect();
    let slices: Vec<&[&str]> = refs.iter().map(|r| &r[..]).collect();
    perception_common::twoda(&["label", "primaryrange", "secondaryrange"], &slices)
}

/// The leader uses row 12, a non-leader in combat row 18; others their own.
#[test]
fn the_party_and_combat_ranges_come_from_rows_12_and_18() {
    let mut m = module_with(1, 0);
    m.file("ranges.2da", ranges_with_party_rows());
    let mut w = load_with(&m, &spec_with(1), 0);
    run(&mut w, 3);
    assert_eq!(
        w.test_perception_ranges(player()),
        Some((9_000, 10_000)),
        "leader row 12"
    );
    assert_eq!(
        w.test_perception_ranges(creature()),
        Some((20_000, 20_000)),
        "its own"
    );
    w.force_in_combat(creature());
    assert_eq!(
        w.test_perception_ranges(creature()),
        Some((3_000, 4_000)),
        "a non-leader in combat: row 18"
    );
}

/// An active observer evaluates every 300..699 ms, each gap seeded; the gaps are not
/// all the same.
#[test]
fn an_observer_evaluates_every_300_to_699_ms() {
    let mut w = stealthed_world(&module(), 1);
    let mut nexts: Vec<u64> = Vec::new();
    for _ in 0..1200 {
        run(&mut w, 1);
        if let Some(n) = w.test_stealth_scan_next(creature())
            && nexts.last() != Some(&n)
        {
            nexts.push(n);
        }
    }
    let gaps: Vec<u64> = nexts.windows(2).map(|p| p[1] - p[0]).collect();
    assert!(gaps.len() >= 30, "about 1200 / 30 evaluations: {gaps:?}");
    assert!(gaps.iter().all(|g| (18..=41).contains(g)), "{gaps:?}");
    let distinct: std::collections::BTreeSet<u64> = gaps.iter().copied().collect();
    assert!(distinct.len() >= 4, "jittered: {gaps:?}");
}

/// (ADR-0051) The timers and results are part of the saved state and restore exactly.
#[test]
fn the_scan_timers_survive_a_cotoroid_save() {
    let m = module();
    let mut w = stealthed_world(&m, 1);
    run(&mut w, 100);
    let next = w.test_stealth_scan_next(creature());
    assert!(next.is_some());
    let info = SaveInfo {
        profile: "synthetic".into(),
        origin: cotoroid_core::world_save::RunOrigin::tool("start content"),
        driver: None,
        mod_set: None,
    };
    let bytes = save_world(&w, &info).unwrap().to_bytes().unwrap();
    let save = NativeSave::parse(&bytes).unwrap();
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
    .unwrap()
    .world;
    assert_eq!(restored.test_stealth_scan_next(creature()), next);
    let a = run(&mut w, 900);
    let b = run(&mut restored, 900);
    assert_eq!(a, b);
    assert_eq!(
        determinism_hash(&a, &w.snapshot()).unwrap(),
        determinism_hash(&b, &restored.snapshot()).unwrap()
    );
}

/// The scan records vanish once nothing is stealthed.
#[test]
fn the_scan_records_go_when_stealth_ends() {
    let mut w = stealthed_world(&module(), 1);
    run(&mut w, 60);
    assert!(w.test_stealth_scan_next(creature()).is_some());
    let _ = send(&mut w, 1, set_stealth(false));
    run(&mut w, 2);
    assert!(w.test_stealth_scan_next(creature()).is_none());
}

/// A stationary observer rolls 1..20, so over many windows it exceeds 10; its rolls
/// never leave 1..20.
#[test]
fn a_stationary_observer_rolls_one_to_twenty() {
    let mut w = stealthed_world(&module(), 1);
    let mut seen = std::collections::BTreeSet::new();
    for _ in 0..60 {
        let r = w.stealth_held_roll(creature(), player()).unwrap();
        assert!((1..=20).contains(&r), "{r}");
        seen.insert(r);
        run(&mut w, 1200);
    }
    assert!(seen.iter().any(|r| *r > 10), "a full 1..20 range: {seen:?}");
}

#[test]
fn an_area_change_leaves_the_party_unstealthed_with_solo_on() {
    use cotoroid_core::script::{ScriptConfig, ScriptMode};
    use cotoroid_core::synthetic::SYNTHETIC_MODULE;
    use cotoroid_core::{FilesModuleSource, LoadOptions};

    let mut m = module();
    perception_common::add_creature(&mut m, "syn_mate", "SYN_MATE", (0.5, 2.0, 0.0), 2, None);
    let mut world = load_with(&m, &spec_with(3), 0);
    let mut src = FilesModuleSource::new(
        Vec::new(),
        LoadOptions {
            scripts: ScriptConfig {
                mode: ScriptMode::Strict,
                ..ScriptConfig::default()
            },
        },
    );
    src.add(SYNTHETIC_MODULE, m.files());
    src.add("syn_b", m.files());
    world.attach_module_source(std::sync::Arc::new(src));
    run(&mut world, 3);
    equip_generator(&mut world, CLOAK_SPELL, slots::BELT);
    let mate = world
        .scripts()
        .and_then(|s| s.tags.get("syn_mate"))
        .and_then(|l| l.first().copied())
        .expect("mate");
    world.party_add_member(2, mate).expect("joins");
    let _ = send(&mut world, 1, set_stealth(true));
    assert!(world.is_stealthed(player()));
    assert!(world.control().solo());
    // To the other module, and back to the first (a kept world).
    for target in ["syn_b", SYNTHETIC_MODULE] {
        world.force_transition(target, "");
        run(&mut world, 3);
        assert_eq!(world.module_name(), Some(target));
        let p = world.player().expect("player");
        assert!(!world.is_stealthed(p), "arrives out of stealth in {target}");
        assert!(world.control().solo(), "Solo Mode stays on in {target}");
        assert!(
            world.stealthed().is_empty(),
            "nobody is stealthed in {target}"
        );
    }
    // The followers stay where they were placed.
    let members: Vec<EntityId> = world
        .control()
        .party()
        .iter()
        .copied()
        .filter(|e| Some(*e) != world.player())
        .collect();
    assert!(!members.is_empty(), "the member travelled");
    let before: Vec<_> = members.iter().map(|e| world.placement(*e)).collect();
    run(&mut world, 60);
    let after: Vec<_> = members.iter().map(|e| world.placement(*e)).collect();
    assert_eq!(before, after, "followers are stationary");
    assert!(world.control().solo());
}

// ---- following ---------------------------------------------

#[test]
fn a_stealthed_follower_is_capped_at_its_walk_whatever_the_follow_scale() {
    let mut m = module();
    crate::party_common::add_creature(&mut m, "PA_F", [5.5, 3.5, 0.0]);
    let mut world = load_with(&m, &spec_with(3), 0);
    run(&mut world, 3);
    equip_generator(&mut world, CLOAK_SPELL, slots::BELT);
    let (o, _) = send(&mut world, 1, set_stealth(true));
    assert!(matches!(o, CommandOutcome::Accepted { .. }), "{o:?}");
    let f = crate::party_common::by_tag(&world, "PA_F");
    world.party_add_member(2, f).expect("joins");
    world
        .party_set_leader(f, cotoroid_protocol::LeaderCause::Command)
        .expect("leads");
    // Stealth engaged solo mode, which holds followers; a script
    // may turn solo off again while the player stays stealthed.
    world.party_set_solo(false);
    assert!(world.is_stealthed(player()), "still stealthed");
    let walk = world.gait_speeds(player()).unwrap().walk_mm_per_tick;
    let run_speed = world.gait_speeds(player()).unwrap().run_mm_per_tick;
    assert!(walk * 12 / 10 < run_speed * 12 / 10);
    let mut prev = world.placement(player()).unwrap().0;
    let mut top = 0;
    let mut moved = 0;
    for _ in 0..40 {
        world.step(&[]);
        let now = world.placement(player()).unwrap().0;
        let dx = i128::from(now.x_mm - prev.x_mm);
        let dy = i128::from(now.y_mm - prev.y_mm);
        let step = i64::try_from((dx * dx + dy * dy).isqrt()).unwrap();
        top = top.max(step);
        moved += i64::from(step > 0);
        prev = now;
    }
    assert!(moved > 10, "the stealthed player followed ({moved} ticks)");
    assert!(top <= walk + 2, "stepped {top} > walk {walk}");
}

/// `IsStealthed` (KotOR II, `plain_routines.rs`) reads the mode of the
/// creature it is given: the player after the command, not the creature.
#[test]
fn is_stealthed_reads_the_stealth_mode_k2routines() {
    use crate::k2_common::K2Module;
    let mut m = module();
    m.k2_script(
        "k2_stealth",
        vec![d(
            "DelayCommand",
            vec![
                E::F(2.0),
                act(vec![
                    d(
                        "SetGlobalNumber",
                        vec![
                            s("syn_num"),
                            call("IsStealthed", vec![call("GetFirstPC", vec![])]),
                        ],
                    ),
                    d(
                        "SetGlobalBoolean",
                        vec![
                            s("syn_flag"),
                            call("IsStealthed", vec![scripts_common::tag("SYN_CREATURE")]),
                        ],
                    ),
                ]),
            ],
        )],
    );
    m.on_module_load("k2_stealth");
    let mut world = load_with(&m, &spec_with(3), 0);
    run(&mut world, 3);
    equip_generator(&mut world, CLOAK_SPELL, slots::BELT);
    let (o, _) = send(&mut world, 1, set_stealth(true));
    assert!(matches!(o, CommandOutcome::Accepted { .. }), "{o:?}");
    assert!(world.is_stealthed(player()));
    run(&mut world, 200);
    assert_eq!(num(&world, "syn_num"), Some(1));
    assert_eq!(flag(&world, "syn_flag"), Some(false));
}

// ---- stealth XP setters clamp (ADR-0024 amendment 22) -----------------------

fn pool_after(body: Vec<scripts_common::St>) -> (i32, i32) {
    let mut m = module();
    m.script("syn_pool", body);
    m.on_module_load("syn_pool");
    let mut world = load_with(&m, &spec_with(3), 0);
    run(&mut world, 3);
    let (_, max, _, cur) = world.stealth_xp_state();
    (cur, max)
}

#[test]
fn raising_the_stealth_maximum_leaves_the_current_pool_alone() {
    let (cur, max) = pool_after(vec![d("SetMaxStealthXP", vec![E::I(80)])]);
    assert_eq!((cur, max), (0, 80));
}

#[test]
fn lowering_the_stealth_maximum_lowers_the_current_pool_to_it() {
    let (cur, max) = pool_after(vec![
        d("SetMaxStealthXP", vec![E::I(100)]),
        d("SetCurrentStealthXP", vec![E::I(90)]),
        d("SetMaxStealthXP", vec![E::I(40)]),
    ]);
    assert_eq!((cur, max), (40, 40));
}

#[test]
fn setting_the_current_stealth_pool_stops_at_the_maximum() {
    let (cur, max) = pool_after(vec![
        d("SetMaxStealthXP", vec![E::I(50)]),
        d("SetCurrentStealthXP", vec![E::I(500)]),
    ]);
    assert_eq!((cur, max), (50, 50));
}

/// A target whose effective Stealth is 0 is heard at once, whatever the observer's
/// Awareness. A target with Stealth left is not.
#[test]
fn a_target_with_no_effective_stealth_is_heard_at_once() {
    let mut m = module_with(1, 0);
    m.script(
        "syn_drain",
        vec![d(
            "DelayCommand",
            vec![
                E::F(2.0),
                act(vec![d(
                    "ApplyEffectToObject",
                    vec![
                        E::I(2),
                        call("EffectSkillDecrease", vec![E::I(STEALTH), E::I(60)]),
                        pc(),
                        E::F(0.0),
                    ],
                )]),
            ],
        )],
    );
    m.on_module_load("syn_drain");
    let mut w = stealthed_world(&m, 5);
    run(&mut w, 60 * 4);
    let (_, hear, ..) = w.test_stealth_evaluate(creature(), player()).unwrap();
    assert!(hear, "Stealth 0 is heard at once");

    let w = stealthed_world(&module_with(1, 0), 40);
    let (_, hear, ..) = w.test_stealth_evaluate(creature(), player()).unwrap();
    assert!(!hear, "a high Stealth is not heard");
}

/// Sight reads who stands still in KotOR II, as hearing does in both games:
/// a target on the move in front of an observer at rest is worth 5 more.
#[test]
fn kotor_two_sight_reads_who_stands_still() {
    let sight = |w: &mut World, game| {
        w.set_game_for_test(game);
        let (see, _, _, bonus) = w.test_stealth_evaluate(creature(), player()).unwrap();
        assert!(see, "awareness 60 against stealth 1");
        bonus
    };
    let mut w = stealthed_world(&module_with(1, 60), 1);
    let still = [GameId::K1, GameId::K2].map(|g| sight(&mut w, g));
    assert_eq!(still[0], still[1], "both at rest: -5 and +5");
    w.set_game_for_test(GameId::K1);
    let _ = send(
        &mut w,
        2,
        CoreCommand::MoveIntent {
            entity: player(),
            target: Position::new(500, 3_500, 0),
        },
    );
    run(&mut w, 10);
    let moving = [GameId::K1, GameId::K2].map(|g| sight(&mut w, g));
    assert_eq!(moving[1] - moving[0], 5);
}

#[test]
fn in_kotor_two_an_observer_that_runs_sees_less() {
    use cotoroid_protocol::Gait;
    let sight = |gait| {
        let mut w = stealthed_world(&module_with(1, 60), 1);
        w.test_steer_ahead(creature(), gait);
        [GameId::K1, GameId::K2].map(|g| {
            w.set_game_for_test(g);
            w.test_stealth_evaluate(creature(), player()).unwrap().3
        })
    };
    let (walking, running) = (sight(Gait::Walk), sight(Gait::Run));
    assert_eq!(walking[0], running[0], "KotOR I does not tell them apart");
    assert_eq!(walking[1] - running[1], 5);
}
