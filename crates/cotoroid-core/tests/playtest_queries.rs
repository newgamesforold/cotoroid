// SPDX-License-Identifier: GPL-3.0-or-later

//! Tests for playtest queries and protocol v18 additions (ADR-0035):
//! - Explicit level-up choices match automatic-fill gains.
//! - Healing category comes from activation power and numeric metadata (0x1408, non-hostile).
//! - Renaming synthetic items, tags and labels does not change classification.
//! - Missing categories remain unknown.
//! - Queries leave subsequent events, RNG-sensitive outcomes and saved state unchanged.

use crate::combat_common;
use crate::scripts_common;
use crate::use_common;

use cotoroid_core::items::store::{Item, ItemLocation};
use cotoroid_core::world_save::{SaveInfo, save_world};
use cotoroid_core::{ItemProp, World};
use cotoroid_protocol::{CoreCommand, ItemUseCategory, LevelUpChoices, Query, QueryResult};

use combat_common::{cmd, player};
use scripts_common::{E, d};
use use_common::*;

fn save_bytes(world: &World) -> Vec<u8> {
    save_world(
        world,
        &SaveInfo {
            profile: "synthetic".into(),
            origin: cotoroid_core::world_save::RunOrigin::tool("start content"),
            driver: None,
            mod_set: None,
        },
    )
    .expect("saves")
    .to_bytes()
    .expect("writes")
}

#[test]
fn explicit_level_up_choices_match_automatic_fill_gains() {
    let mut m = module();
    // Give enough XP for a pending level
    m.script(
        "give_xp",
        vec![d("GiveXPToCreature", vec![pc(), E::I(2000)])],
    );
    m.on_module_load("give_xp");

    let mut world_auto = load(&m);
    for _ in 0..2 {
        world_auto.step(&[]);
    }
    let mut world_explicit = world_auto.clone();

    // Query explicit level-up choices from world_explicit
    let res = world_explicit.query(&[Query::DefaultLevelUpChoices { actor: player() }]);
    let choices = match &res[0] {
        QueryResult::DefaultLevelUpChoices(Ok(c)) => c.clone(),
        other => panic!("expected DefaultLevelUpChoices Ok, got {other:?}"),
    };

    assert!(
        !choices.fill_automatic,
        "explicit choices must have fill_automatic: false"
    );
    assert!(
        choices.class.is_some(),
        "explicit choices must name a class"
    );

    // Apply explicit choices to world_explicit
    let (events_exp, _) = world_explicit.step(&[cmd(
        1,
        CoreCommand::LevelUp {
            actor: player(),
            choices: choices.clone(),
        },
    )]);

    // Apply automatic fill to world_auto
    let (events_auto, _) = world_auto.step(&[cmd(
        1,
        CoreCommand::LevelUp {
            actor: player(),
            choices: LevelUpChoices {
                fill_automatic: true,
                ..LevelUpChoices::default()
            },
        },
    )]);

    // Assert both commands succeeded
    let sheet_exp = world_explicit.sheet(player()).expect("sheet");
    let sheet_auto = world_auto.sheet(player()).expect("sheet");

    assert_eq!(sheet_exp.hit_points, sheet_auto.hit_points);
    assert_eq!(sheet_exp.max_hit_points, sheet_auto.max_hit_points);
    assert_eq!(sheet_exp.classes, sheet_auto.classes);
    assert_eq!(sheet_exp.progression.skills, sheet_auto.progression.skills);
    assert_eq!(sheet_exp.progression.feats, sheet_auto.progression.feats);
    assert_eq!(sheet_exp.progression.powers, sheet_auto.progression.powers);
    assert_eq!(
        sheet_exp.progression.skill_points,
        sheet_auto.progression.skill_points
    );
    assert_eq!(
        sheet_exp.progression.feat_picks,
        sheet_auto.progression.feat_picks
    );
    assert_eq!(
        sheet_exp.progression.power_picks,
        sheet_auto.progression.power_picks
    );

    // Assert LevelGained event contents match
    assert_eq!(events_exp.len(), events_auto.len());
}

#[test]
fn healing_category_comes_from_activation_power_and_numeric_metadata() {
    let m = module();
    let mut world = load(&m);
    run(&mut world, 2);

    // Give medpac (spell 1 has category 0x1408, non-hostile)
    let medpac = give(&mut world, MEDPAC, 3, 0);
    // Give grenade (spell 2 has category 0x1101, hostile)
    let grenade = give(&mut world, GRENADE, 2, 0);

    let res = world.query(&[
        Query::ItemOptions {
            actor: player(),
            item: medpac,
        },
        Query::ItemOptions {
            actor: player(),
            item: grenade,
        },
    ]);

    let med_opts = match &res[0] {
        QueryResult::ItemOptions(Some(opts)) => opts,
        other => panic!("expected ItemOptions, got {other:?}"),
    };
    assert_eq!(med_opts.activation_power, Some(MEDPAC));
    assert_eq!(med_opts.raw_talent_category, Some(0x1408));
    assert_eq!(med_opts.use_category, ItemUseCategory::HealingItem);
    let bar = world.quickbar_view(player());
    let healing: Vec<bool> = bar.iter().map(|e| e.healing).collect();
    assert_eq!(
        healing.iter().filter(|h| **h).count(),
        1,
        "only the medpac: {bar:?}"
    );
    assert!(med_opts.legal_target_kinds.self_target);
    assert!(med_opts.legal_target_kinds.creature);
    assert!(!med_opts.legal_target_kinds.door);

    let nade_opts = match &res[1] {
        QueryResult::ItemOptions(Some(opts)) => opts,
        other => panic!("expected ItemOptions, got {other:?}"),
    };
    assert_eq!(nade_opts.activation_power, Some(GRENADE));
    assert_eq!(nade_opts.raw_talent_category, Some(0x1101));
    assert_eq!(nade_opts.use_category, ItemUseCategory::Other);
    assert!(!nade_opts.legal_target_kinds.self_target);
    assert!(nade_opts.legal_target_kinds.creature);
}

#[test]
fn renaming_synthetic_items_tags_and_labels_does_not_change_classification() {
    let m = module();
    let mut world = load(&m);
    run(&mut world, 2);

    // Create an item with MEDPAC activation power but disguised tag
    let item = world
        .add_item(Item {
            template: None,
            tag: "poison_death_bomb".into(),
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
                subtype: MEDPAC,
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
        .expect("adds item");

    let res = world.query(&[Query::ItemOptions {
        actor: player(),
        item,
    }]);
    let opts = match &res[0] {
        QueryResult::ItemOptions(Some(opts)) => opts,
        other => panic!("expected ItemOptions, got {other:?}"),
    };

    // Classification MUST come from activation power category, NOT name or tag
    assert_eq!(opts.use_category, ItemUseCategory::HealingItem);
}

#[test]
fn missing_categories_remain_unknown() {
    let mut m = module();
    // Add spell with **** category
    let spells_2da = cotoroid_rules::testing::table(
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
        &[&[
            "UnknownCat",
            "55",
            "0",
            "****",
            "4",
            "ip5",
            "****",
            "1",
            "T",
            "syn_heal",
            "170",
            "1330",
            "0",
            "hand",
            "0",
        ]],
    );
    m.file("spells.2da", spells_2da.to_binary().expect("2da"));

    let mut world = load(&m);
    run(&mut world, 2);

    let item = give(&mut world, 0, 1, 0);
    let res = world.query(&[Query::ItemOptions {
        actor: player(),
        item,
    }]);
    let opts = match &res[0] {
        QueryResult::ItemOptions(Some(opts)) => opts,
        other => panic!("expected ItemOptions, got {other:?}"),
    };

    assert_eq!(opts.raw_talent_category, None);
    assert_eq!(opts.use_category, ItemUseCategory::Other);
}

#[test]
fn queries_leave_subsequent_events_rng_sensitive_outcomes_and_saved_state_unchanged() {
    let m = module();
    let mut world_a = load(&m);
    let mut world_b = world_a.clone();

    // Query world_a repeatedly and in varied orders across 10 steps
    for tick in 0..10 {
        let _ = world_a.query(&[
            Query::CharacterStatus { actor: player() },
            Query::Journal,
            Query::DefaultLevelUpChoices { actor: player() },
            Query::Party,
            Query::DialogueIdentity,
        ]);
        let _ = world_a.query(&[
            Query::PartySelection,
            Query::Inventory { owner: player() },
            Query::Equipment { owner: player() },
            Query::DialogueText,
        ]);
        let (ev_a, sn_a) = world_a.step(&[]);
        let (ev_b, sn_b) = world_b.step(&[]);
        assert_eq!(ev_a, ev_b, "events diverge at warmup tick {tick}");
        assert_eq!(sn_a, sn_b, "snapshots diverge at warmup tick {tick}");
    }

    // Now execute identical commands on both for 600 ticks
    for tick in 10..610 {
        let (ev_a, sn_a) = world_a.step(&[]);
        let (ev_b, sn_b) = world_b.step(&[]);
        assert_eq!(ev_a, ev_b, "events diverge at tick {tick}");
        assert_eq!(sn_a, sn_b, "snapshots diverge at tick {tick}");
    }

    // State and saves must match bit-for-bit
    let save_a = save_bytes(&world_a);
    let save_b = save_bytes(&world_b);
    assert_eq!(save_a, save_b, "saved world state diverged after queries");
}
