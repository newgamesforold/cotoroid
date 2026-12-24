// SPDX-License-Identifier: GPL-3.0-or-later

//! `Query::AttackEffectiveness` (ADR-0047 amendment 4), the combat hint, on
//! the synthetic module: a shield that masks the weapon's type, damage
//! immunity and resistance, a power the target is immune to, a grenade
//! judged by its power, the better option, and that asking changes nothing.
//! Synthetic tables and items; nothing here comes from game content.

use crate::combat_common;
use crate::scripts_common;
use crate::use_common;

use cotoroid_core::combat::WeaponProfile;
use cotoroid_core::combat::effectiveness::{REDUCED_PERCENT, WASTED_PERCENT};
use cotoroid_core::effects::remaining::{ShieldRow, ShieldTable};
use cotoroid_core::items::store::{Item, ItemLocation};
use cotoroid_core::{EffectKind, ItemProp, ROUND_TICKS, World};
use cotoroid_formats::gff::Value;
use cotoroid_protocol::{
    AttackPreviewRefusal, AttackRefusal, CommandOutcome, CoreCommand, EffectDuration,
    EffectivenessView, EntityId, HintAlternative, HintAttack, HintReason, HintVerdict, ItemId,
    Query, QueryResult, QueueMode, WeaponSource,
};

use combat_common::{attack, cmd, creature, outcome, player};
use scripts_common::TestModule;
use use_common::{ACTIVATE, GRENADE, ZAP};

const SLASHING: i32 = 4;
const ELECTRICAL: i32 = 128;
const BLASTER: i32 = 4096;

/// Base items: 0 a thing no hand holds (the grenade's), 1 a blaster
/// (1d8 of blaster damage), 2 a vibroblade (1d8 slashing). No feats needed.
const GRENADE_ITEM: i32 = 0;
const BLASTER_ITEM: i32 = 1;
const VIBRO_ITEM: i32 = 2;

fn baseitems() -> Vec<u8> {
    let cols = [
        "label",
        "name",
        "equipableslots",
        "itemclass",
        "weaponwield",
        "weapontype",
        "damageflags",
        "weaponsize",
        "rangedweapon",
        "maxattackrange",
        "prefattackdist",
        "minrange",
        "maxrange",
        "numdice",
        "dietoroll",
        "critthreat",
        "crithitmult",
        "baseac",
        "dexbonus",
        "reqfeat0",
        "basecost",
        "itemtype",
        "droidorhuman",
    ];
    let weapon = |label: &str, flags: &str| -> Vec<Option<String>> {
        [
            label, "30", "0x0030", "i_w", "4", "3", flags, "3", "****", "****", "1.5", "0", "100",
            "1", "8", "1", "2", "****", "0", "****", "2.5", "1", "0",
        ]
        .iter()
        .map(|c| (*c != "****").then(|| (*c).to_owned()))
        .collect()
    };
    let grenade: Vec<Option<String>> = [
        "Grenade", "31", "0x0000", "i_g", "****", "****", "****", "****", "****", "****", "****",
        "0", "100", "****", "****", "****", "****", "****", "****", "****", "1", "5", "0",
    ]
    .iter()
    .map(|c| (*c != "****").then(|| (*c).to_owned()))
    .collect();
    let mut t = cotoroid_formats::twoda::TwoDa::new(cols.iter().map(|c| (*c).to_owned()).collect());
    t.push_row(grenade);
    t.push_row(weapon("Blaster", "4096"));
    t.push_row(weapon("Vibro", "4"));
    t.to_binary().expect("2da")
}

/// `use_common`'s powers with an `immunitytype` column: the grenade names
/// electricity.
fn spells_2da() -> Vec<u8> {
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
            "immunitytype",
        ],
        &[
            &[
                "Zap", "50", "5", "****", "1", "ip0", "0x1101", "3", "M", "syn_zap", "170", "1330",
                "0", "hand", "1", "****",
            ],
            &[
                "ItemMed", "51", "0", "****", "4", "ip1", "0x1408", "3", "T", "syn_heal", "170",
                "1330", "0", "hand", "0", "****",
            ],
            &[
                "ItemNade",
                "52",
                "0",
                "****",
                "4",
                "ip2",
                "0x1101",
                "3",
                "L",
                "syn_nade",
                "170",
                "1330",
                "0",
                "throw",
                "1",
                "Electricity",
            ],
        ],
    )
    .to_binary()
    .expect("2da")
}

fn module() -> TestModule {
    let mut m = use_common::module();
    m.file("baseitems.2da", baseitems());
    m.file("spells.2da", spells_2da());
    for key in ["MaxHitPoints", "CurrentHitPoints", "HitPoints"] {
        m.set("syn_c.utc", key, Value::Short(30_000));
    }
    m
}

/// The player with `points` Force points (the power `ZAP` costs 5).
fn world_with(points: i32, seed: u64) -> World {
    let mut w = use_common::load_with(&module(), &use_common::spec(points, 0), seed);
    w.set_shield_table(ShieldTable::from_rows(vec![
        ShieldRow {
            damage_flags: BLASTER,
            amount: 0,
            permanent: true,
            visual: None,
        },
        ShieldRow {
            damage_flags: BLASTER,
            amount: 6,
            permanent: false,
            visual: None,
        },
    ]));
    w
}

fn give(w: &mut World, base_item: i32, spell: Option<i32>) -> ItemId {
    let props: Vec<ItemProp> = spell
        .map(|s| ItemProp {
            name: ACTIVATE,
            subtype: s,
            uses_per_day: None,
            upgrade: None,
            ..Default::default()
        })
        .into_iter()
        .collect();
    w.add_item(Item {
        template: None,
        tag: "SYN_HINT".into(),
        base_item,
        stack_size: 1,
        charges: 0,
        plot: false,
        identified: true,
        stolen: false,
        droppable: true,
        non_equippable: false,
        properties: u32::try_from(props.len()).expect("small"),
        props,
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

fn equip(w: &mut World, item: ItemId) {
    let (events, _) = w.step(&[cmd(
        70,
        CoreCommand::Equip {
            actor: player(),
            item,
            slot: 4,
        },
    )]);
    assert_eq!(
        outcome(&events, 70),
        Some(CommandOutcome::Accepted { action: None }),
        "{events:?}"
    );
}

fn on_creature(w: &mut World, kind: EffectKind) {
    w.test_apply_effect(creature(), kind, EffectDuration::Permanent, 0, None)
        .expect("kept");
}

fn hint(w: &World, attack: HintAttack) -> Result<EffectivenessView, AttackPreviewRefusal> {
    let answers = w.query(&[Query::AttackEffectiveness {
        actor: player(),
        target: creature(),
        attack,
    }]);
    let [QueryResult::AttackEffectiveness(answer)] = answers.as_slice() else {
        panic!("{answers:?}");
    };
    answer.clone()
}

const WEAPON: HintAttack = HintAttack::Weapon { mode: None };

fn sword() -> WeaponProfile {
    WeaponProfile {
        source: WeaponSource::Test,
        dice: 2,
        sides: 6,
        damage_type: SLASHING,
        threat: 1,
        multiplier: 2,
        ranged: false,
        range_mm: 2_000,
        gap_mm: None,
        base_factor: 1,
    }
}

#[test]
fn a_shield_that_masks_the_blaster_wastes_it_and_the_vibroblade_is_suggested() {
    let mut w = world_with(10, 1);
    let blaster = give(&mut w, BLASTER_ITEM, None);
    let vibro = give(&mut w, VIBRO_ITEM, None);
    let _nade = give(&mut w, GRENADE_ITEM, Some(GRENADE));
    equip(&mut w, blaster);
    let plain = hint(&w, WEAPON).expect("a hint");
    assert_eq!(plain.verdict, HintVerdict::Full, "{plain:?}");
    assert_eq!(plain.better, None, "nothing to suggest for a full hit");
    assert!(plain.incoming.is_some_and(|i| i > 0));
    on_creature(
        &mut w,
        EffectKind::ForceShield {
            shield: 0,
            mask: 0,
            remaining: 0,
            permanent: false,
        },
    );
    let view = hint(&w, WEAPON).expect("a hint");
    assert_eq!(view.verdict, HintVerdict::Wasted, "{view:?}");
    assert_eq!(
        view.reasons,
        vec![HintReason::Shield {
            damage_type: BLASTER
        }]
    );
    assert_eq!((view.removed_percent, view.expected), (100, Some(0)));
    assert_eq!(view.better, Some(HintAlternative::Weapon { item: vibro }));
    // The suggestion is itself judged full.
    let mut swapped = w.clone();
    equip(&mut swapped, vibro);
    assert_eq!(
        hint(&swapped, WEAPON).expect("a hint").verdict,
        HintVerdict::Full
    );
}

#[test]
fn with_no_other_weapon_a_power_then_a_grenade_is_suggested() {
    // Points for the power: the power comes first.
    let mut w = world_with(10, 1);
    let blaster = give(&mut w, BLASTER_ITEM, None);
    let nade = give(&mut w, GRENADE_ITEM, Some(GRENADE));
    equip(&mut w, blaster);
    on_creature(
        &mut w,
        EffectKind::ForceShield {
            shield: 0,
            mask: 0,
            remaining: 0,
            permanent: false,
        },
    );
    let view = hint(&w, WEAPON).expect("a hint");
    assert_eq!(view.better, Some(HintAlternative::Power { power: ZAP }));
    // No points: the grenade.
    let mut w = world_with(0, 1);
    let blaster = give(&mut w, BLASTER_ITEM, None);
    let nade_2 = give(&mut w, GRENADE_ITEM, Some(GRENADE));
    assert_eq!(nade, nade_2);
    equip(&mut w, blaster);
    on_creature(
        &mut w,
        EffectKind::ForceShield {
            shield: 0,
            mask: 0,
            remaining: 0,
            permanent: false,
        },
    );
    let view = hint(&w, WEAPON).expect("a hint");
    assert_eq!(view.better, Some(HintAlternative::Item { item: nade }));
}

#[test]
fn full_damage_immunity_wastes_the_attack() {
    let mut w = world_with(0, 1);
    w.set_test_weapon(player(), sword());
    on_creature(
        &mut w,
        EffectKind::DamageImmunityIncrease {
            damage_type: SLASHING,
            percent: 100,
        },
    );
    let view = hint(&w, WEAPON).expect("a hint");
    assert_eq!(view.verdict, HintVerdict::Wasted, "{view:?}");
    assert_eq!(
        view.reasons,
        vec![HintReason::Immune {
            damage_type: SLASHING
        }]
    );
    assert_eq!(view.expected, Some(0));
    assert_eq!(view.better, None, "nothing else to use");
}

#[test]
fn a_partial_resistance_reduces_the_attack() {
    let mut w = world_with(0, 1);
    w.set_test_weapon(player(), sword());
    let incoming = hint(&w, WEAPON)
        .expect("a hint")
        .incoming
        .expect("a weapon");
    assert!(incoming >= 3, "{incoming}");
    let amount = incoming * 2 / 3;
    on_creature(
        &mut w,
        EffectKind::DamageResistance {
            damage_type: SLASHING,
            amount,
            limit: 0,
            absorbed: 0,
        },
    );
    let view = hint(&w, WEAPON).expect("a hint");
    assert_eq!(view.verdict, HintVerdict::Reduced, "{view:?}");
    assert!((REDUCED_PERCENT..WASTED_PERCENT).contains(&view.removed_percent));
    assert_eq!(view.reasons, vec![HintReason::Resisted { amount }]);
    assert_eq!(view.expected, Some(incoming - amount));
}

#[test]
fn a_power_the_target_is_immune_to_is_wasted() {
    let mut w = world_with(10, 1);
    let zap = HintAttack::Power { power: ZAP };
    assert_eq!(
        hint(&w, zap).expect("a hint").verdict,
        HintVerdict::Full,
        "nothing stops it yet"
    );
    on_creature(&mut w, EffectKind::SpellImmunity { power: ZAP });
    let view = hint(&w, zap).expect("a hint");
    assert_eq!(view.verdict, HintVerdict::Wasted, "{view:?}");
    assert_eq!(view.reasons, vec![HintReason::SpellImmune]);
    assert_eq!((view.incoming, view.expected), (None, None));
    // A power the actor does not know is no hint.
    assert_eq!(
        hint(&w, HintAttack::Power { power: GRENADE }),
        Err(AttackPreviewRefusal::Unavailable)
    );
}

#[test]
fn force_resistance_is_counted_over_the_twenty_faces() {
    let mut w = world_with(10, 1);
    // Level 2: a resistance of 12 stops faces 1 to 9, 45 per cent.
    on_creature(&mut w, EffectKind::ForceResistanceIncrease { value: 12 });
    assert_eq!(w.force_resist_percent(player(), creature(), ZAP), 45);
    let view = hint(&w, HintAttack::Power { power: ZAP }).expect("a hint");
    assert_eq!(view.verdict, HintVerdict::Full);
    assert_eq!(
        view.reasons,
        vec![HintReason::ForceResisted { percent: 45 }]
    );
    on_creature(&mut w, EffectKind::ForceResistanceIncrease { value: 20 });
    let view = hint(&w, HintAttack::Power { power: ZAP }).expect("a hint");
    assert_eq!(view.verdict, HintVerdict::Wasted);
    assert_eq!(view.removed_percent, 100);
}

#[test]
fn a_grenade_is_judged_by_its_power_and_the_immunity_its_row_names() {
    let mut w = world_with(0, 1);
    let nade = give(&mut w, GRENADE_ITEM, Some(GRENADE));
    let use_nade = HintAttack::Item { item: nade };
    assert_eq!(
        hint(&w, use_nade).expect("a hint").verdict,
        HintVerdict::Full
    );
    // The row's `immunitytype` names electricity: the target's immunity to
    // that damage type counts.
    let mut immune = w.clone();
    on_creature(
        &mut immune,
        EffectKind::DamageImmunityIncrease {
            damage_type: ELECTRICAL,
            percent: 100,
        },
    );
    let view = hint(&immune, use_nade).expect("a hint");
    assert_eq!(view.verdict, HintVerdict::Wasted, "{view:?}");
    assert_eq!(
        view.reasons,
        vec![HintReason::Immune {
            damage_type: ELECTRICAL
        }]
    );
    // Immunity to the grenade's power.
    on_creature(&mut w, EffectKind::SpellImmunity { power: GRENADE });
    let view = hint(&w, use_nade).expect("a hint");
    assert_eq!(view.verdict, HintVerdict::Wasted);
    assert_eq!(view.reasons, vec![HintReason::SpellImmune]);
    // Force resistance does not stop an item.
    on_creature(&mut w, EffectKind::ForceResistanceIncrease { value: 40 });
    assert!(
        !hint(&w, use_nade)
            .expect("a hint")
            .reasons
            .iter()
            .any(|r| matches!(r, HintReason::ForceResisted { .. }))
    );
    // An item that is not the party's is no hint.
    assert_eq!(
        hint(
            &w,
            HintAttack::Item {
                item: ItemId(9_999)
            }
        ),
        Err(AttackPreviewRefusal::Unavailable)
    );
}

#[test]
fn a_target_the_attack_would_refuse_is_a_refusal() {
    let w = world_with(0, 1);
    let answers = w.query(&[Query::AttackEffectiveness {
        actor: player(),
        target: player(),
        attack: WEAPON,
    }]);
    assert_eq!(
        answers,
        vec![QueryResult::AttackEffectiveness(Err(
            AttackPreviewRefusal::Attack(AttackRefusal::SelfTarget)
        ))]
    );
    let answers = w.query(&[Query::AttackEffectiveness {
        actor: EntityId::new(9_999, 0),
        target: creature(),
        attack: WEAPON,
    }]);
    assert_eq!(
        answers,
        vec![QueryResult::AttackEffectiveness(Err(
            AttackPreviewRefusal::UnknownActor
        ))]
    );
}

/// Asking every tick of a fight against a finite shield changes neither the
/// steps, the snapshot, the dice drawn nor the shield's counter.
#[test]
fn the_query_changes_nothing() {
    let run = |ask: bool| {
        let mut w = world_with(10, 7);
        let blaster = give(&mut w, BLASTER_ITEM, None);
        let _vibro = give(&mut w, VIBRO_ITEM, None);
        let nade = give(&mut w, GRENADE_ITEM, Some(GRENADE));
        equip(&mut w, blaster);
        on_creature(
            &mut w,
            EffectKind::ForceShield {
                shield: 1,
                mask: 0,
                remaining: 0,
                permanent: false,
            },
        );
        on_creature(
            &mut w,
            EffectKind::DamageResistance {
                damage_type: BLASTER,
                amount: 1,
                limit: 50,
                absorbed: 0,
            },
        );
        let mut log = Vec::new();
        let mut script = vec![vec![cmd(1, attack(creature(), QueueMode::Replace))]];
        script.extend((0..3 * ROUND_TICKS).map(|_| Vec::new()));
        for commands in script {
            if ask {
                let before = (
                    cotoroid_core::world_save::snapshot_hash(&w).expect("hash"),
                    w.effects_of(creature()).to_vec(),
                    w.effect_stats().clone(),
                    w.combat_draws(),
                );
                for attack in [
                    WEAPON,
                    HintAttack::Power { power: ZAP },
                    HintAttack::Item { item: nade },
                ] {
                    let _ = hint(&w, attack);
                }
                let after = (
                    cotoroid_core::world_save::snapshot_hash(&w).expect("hash"),
                    w.effects_of(creature()).to_vec(),
                    w.effect_stats().clone(),
                    w.combat_draws(),
                );
                assert_eq!(before, after);
            }
            log.push(w.step(&commands));
        }
        (
            log,
            w.snapshot(),
            w.combat_draws(),
            w.effects_of(creature()).to_vec(),
        )
    };
    let quiet = run(false);
    let asked = run(true);
    assert_eq!(quiet, asked);
}
