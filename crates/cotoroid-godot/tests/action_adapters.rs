// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! The player-action calls of the stepper (protocol v11, ADR-0030), without
//! a Godot process: the leader's power list and Force points, the Security
//! and Bash choices a locked door lists (with the core's reasons), the Use
//! of an item and the cast of a power through the leader, the core's
//! refusals read back as results, a scheduled use matching the core
//! reference run (so the headless Godot hash equals the CLI hash), and the
//! recorded command log replaying to the live hash.
//!
//! Synthetic module with the synthetic rules tables, a synthetic
//! `spells.2da` (a hostile Force power, a healing item power without an
//! impact script), a medpac item in the player's pack and a locked door.

use std::collections::BTreeMap;
use std::sync::Arc;

use cotoroid_core::items::store::{Item, ItemLocation};
use cotoroid_core::script::{ScriptConfig, ScriptMode};
use cotoroid_core::synthetic::{self, SYNTHETIC_AREA, SYNTHETIC_MODULE};
use cotoroid_core::{
    ItemProp, LoadOptions, PlayerSpec, ScheduledCommand, World, load_module_with_player,
};
use cotoroid_formats::gff::{Gff, Value};
use cotoroid_godot::stepper::{Stepper, StepperConfig, reject_name, replay_command_log};
use cotoroid_protocol::{
    CommandId, CommandOutcome, CoreCommand, CoreEvent, EntityId, ItemId, ObjectAction, QueueMode,
};
use cotoroid_resources::{
    MemoryProvider, ProviderKind, ResourceKey, ResourceManager, SharedProvider,
};

const NSS: &[u8] = include_bytes!("../../cotoroid-core/tests/fixtures/synthetic_world.nss");
const DT: f64 = 1.0 / 60.0;
const PLAYER: EntityId = EntityId::new(0, 0);
const DOOR: EntityId = EntityId::new(2, 0);
const ZAP: i32 = 0;
const MEDPAC: i32 = 1;

fn set(g: &mut Gff, label: &str, value: Value) {
    match g.root.fields.iter_mut().find(|f| f.label == label) {
        Some(f) => f.value = value,
        None => g.root.push(label, value),
    }
}

fn spells() -> Vec<u8> {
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
                "Zap", "50", "5", "****", "1", "ip0", "0x1101", "3", "M", "****", "170", "1330",
                "0", "hand", "1",
            ],
            &[
                "ItemMed", "51", "0", "****", "4", "ip1", "0x1408", "3", "T", "****", "170",
                "1330", "0", "hand", "0",
            ],
        ],
    )
    .to_binary()
    .expect("2da")
}

/// The synthetic module with the rules tables, the two powers, and the door
/// locked (Security DC 15).
fn world() -> World {
    build_world(false)
}

/// `repute.2da` (ADR-0024): faction 1 is hostile to the player.
fn repute() -> Vec<u8> {
    let mut t = cotoroid_formats::twoda::TwoDa::new(vec!["label".into(), "hostile".into()]);
    t.push_row(vec![Some("Player".into()), Some("0".into())]);
    t.push_row(vec![Some("Hostile".into()), Some("100".into())]);
    t.to_binary().expect("2da")
}

/// The world; `hostile` makes the creature a hostile one with hit points.
fn build_world(hostile: bool) -> World {
    let mut files: BTreeMap<String, Vec<u8>> = synthetic::module_files().into_iter().collect();
    files.insert("nwscript.nss".into(), NSS.to_vec());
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
        "t_atk_a",
        "t_atk_b",
        "t_st_a",
        "t_st_b",
        "t_st_c",
    ] {
        let table = source.remove(name).expect("synthetic table");
        files.insert(format!("{name}.2da"), table.to_binary().expect("2da"));
    }
    files.insert("spells.2da".into(), spells());
    if hostile {
        files.insert("repute.2da".into(), repute());
        let mut utc = Gff::parse(&files["syn_c.utc"]).expect("utc");
        set(&mut utc, "FactionID", Value::Word(1));
        set(&mut utc, "MaxHitPoints", Value::Short(30));
        set(&mut utc, "CurrentHitPoints", Value::Short(30));
        files.insert("syn_c.utc".into(), utc.to_bytes().expect("utc bytes"));
    }
    let mut utd = Gff::parse(&files["syn_d.utd"]).expect("utd");
    set(&mut utd, "Locked", Value::Byte(1));
    set(&mut utd, "OpenLockDC", Value::Byte(15));
    files.insert("syn_d.utd".into(), utd.to_bytes().expect("utd bytes"));
    let git_name = format!("{SYNTHETIC_AREA}.git");
    let mut git = Gff::parse(&files[&git_name]).expect("git");
    if let Some(f) = git.root.fields.iter_mut().find(|f| f.label == "Door List")
        && let Value::List(items) = &mut f.value
        && let Some(item) = items.get_mut(0)
    {
        for field in &mut item.fields {
            match field.label.as_str() {
                "X" => field.value = Value::Float(1.0),
                "Y" => field.value = Value::Float(-1.0),
                _ => {}
            }
        }
    }
    files.insert(git_name, git.to_bytes().expect("git bytes"));
    let mut p = MemoryProvider::new("synthetic", ProviderKind::Override);
    for (name, bytes) in files {
        p.push(ResourceKey::parse(&name).expect("key"), bytes);
    }
    let mut layers: BTreeMap<ProviderKind, Vec<SharedProvider>> = BTreeMap::new();
    layers.insert(ProviderKind::Override, vec![Arc::new(p)]);
    let manager = ResourceManager::from_layers(layers).expect("stack");
    let spec = PlayerSpec {
        classes: vec!["beta:2".parse().expect("class")],
        appearance: Some(0),
        skills: vec![(1, 12)],
        ..PlayerSpec::default()
    }
    .with_force(vec![ZAP], 12);
    let mut world = load_module_with_player(
        &manager,
        SYNTHETIC_MODULE,
        0,
        &LoadOptions {
            scripts: ScriptConfig {
                mode: ScriptMode::Strict,
                ..ScriptConfig::default()
            },
        },
        &spec,
    )
    .expect("synthetic module")
    .world;
    world
        .add_item(Item {
            template: None,
            tag: "SYN_MED".into(),
            base_item: 0,
            stack_size: 3,
            charges: 0,
            plot: false,
            identified: true,
            stolen: false,
            droppable: true,
            non_equippable: false,
            properties: 1,
            props: vec![ItemProp {
                name: 10,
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
            location: ItemLocation::Inventory(PLAYER),
        })
        .expect("the player holds items");
    world
}

fn stepper() -> Stepper {
    Stepper::with_world(
        world(),
        StepperConfig {
            record: true,
            ..StepperConfig::new(0)
        },
    )
}

fn advance(s: &mut Stepper, ticks: u32) {
    for _ in 0..ticks {
        s.advance(DT);
    }
}

fn medpac(s: &Stepper) -> (ItemId, u32) {
    let leader = s.leader().expect("leader");
    let item = s.inventory(leader).into_iter().next().expect("the medpac");
    (item.item, item.stack)
}

#[test]
fn the_leader_lists_its_powers_and_force_points() {
    let s = stepper();
    let leader = s.leader().expect("leader");
    let powers = s.powers(leader);
    assert_eq!(powers.len(), 1);
    assert_eq!(
        (powers[0].spell, powers[0].cost, powers[0].hostile),
        (ZAP, 5, true)
    );
    assert!(powers[0].affordable);
    assert_eq!(powers[0].blocked, None, "no armour or saber rule applies");
    assert!(
        s.powers_blocked_by_armour(leader, 38).is_empty(),
        "nothing blocks without a forbid mask"
    );
    assert_eq!(s.leader_force_points(), Some((12, 12)));
}

#[test]
fn a_power_is_named_by_the_talk_table_else_by_its_label() {
    use cotoroid_core::dialogue::TalkTable;
    use cotoroid_formats::tlk::{Tlk, TlkRecord};
    // Without a talk table the row's label stands in.
    let bare = stepper();
    assert_eq!(bare.power_name(ZAP).as_deref(), Some("Zap"));
    assert_eq!(bare.power_name(99), None);
    assert_eq!(bare.power_name(-1), None);
    // With one, the `name` column (50 for Zap) is the name.
    let mut w = world();
    let mut tlk = Tlk::new(0);
    for i in 0..60 {
        tlk.push(TlkRecord::with_text(&format!("text {i}")).unwrap());
    }
    w.attach_talk_table(Arc::new(TalkTable::parse(tlk.to_bytes().unwrap()).unwrap()));
    let s = Stepper::with_world(w, StepperConfig::new(0));
    assert_eq!(s.power_name(ZAP).as_deref(), Some("text 50"));
}

#[test]
fn a_locked_door_lists_security_and_bash_with_the_cores_reasons() {
    let s = stepper();
    let index = s.index_of(DOOR).expect("door index");
    let actions = s.object_actions(index);
    assert_eq!(
        actions.iter().map(|a| a.action).collect::<Vec<_>>(),
        vec![ObjectAction::Security, ObjectAction::Bash]
    );
    assert!(actions[0].unavailable.is_none(), "Security is offered");
    assert!(
        actions[1].unavailable.is_some(),
        "the door has no hit points"
    );
    // An entity that is not locked offers nothing.
    let creature = s.index_of(EntityId::new(1, 0)).expect("creature index");
    assert!(s.object_actions(creature).is_empty());
}

#[test]
fn the_security_button_queues_the_command_and_the_core_opens_the_lock() {
    let mut s = stepper();
    let index = s.index_of(DOOR).expect("door index");
    let id = s
        .lock_action(ObjectAction::Security, index)
        .expect("queued");
    assert!(matches!(
        s.pending_commands().last().map(|c| &c.body),
        Some(CoreCommand::Security { target, .. }) if *target == DOOR
    ));
    advance(&mut s, 600);
    assert!(matches!(
        s.result(id),
        Some((_, CommandOutcome::Accepted { action: Some(_) }))
    ));
    let door = s
        .affordances()
        .into_iter()
        .find(|a| a.target == DOOR)
        .expect("door");
    assert_eq!(door.locked, Some(false), "the skill check opened it");
    assert!(s.object_actions(index).is_empty());
    // A second Security is refused by the core: the reason is readable.
    let id = s
        .lock_action(ObjectAction::Security, index)
        .expect("queued");
    advance(&mut s, 2);
    let Some((_, CommandOutcome::Rejected(reason))) = s.result(id) else {
        panic!("{:?}", s.result(id))
    };
    assert_eq!(reject_name(reason), "cannot_unlock:not_locked");
}

#[test]
fn the_mine_of_a_lock_goes_out_as_its_own_command() {
    let mut s = stepper();
    let index = s.index_of(DOOR).expect("door index");
    let mine = ObjectAction::AttachMine {
        item: ItemId(7),
        opens: true,
    };
    let id = s.lock_action(mine, index).expect("queued");
    assert!(matches!(
        s.pending_commands().last().map(|c| &c.body),
        Some(CoreCommand::AttachMine { item: ItemId(7), target, .. }) if *target == DOOR
    ));
    advance(&mut s, 2);
    // This world is KotOR I's, which has no such action.
    let Some((_, CommandOutcome::Rejected(reason))) = s.result(id) else {
        panic!("{:?}", s.result(id))
    };
    assert_eq!(reject_name(reason), "unsupported_command");
}

#[test]
fn using_an_item_and_casting_a_power_go_through_the_leader() {
    // The creature is an enemy: a hostile power goes only at one.
    let mut s = Stepper::with_world(
        build_world(true),
        StepperConfig {
            record: true,
            ..StepperConfig::new(0)
        },
    );
    let (item, stack) = medpac(&s);
    assert_eq!(stack, 3);
    assert!(s.inventory(s.leader().unwrap())[0].usable, "the Use button");
    assert!(
        !s.item_needs_target(item),
        "a healing item is used on the leader"
    );
    let id = s.use_item(item, None).expect("queued");
    // The toast of a paused use waits for the outcome word.
    assert_eq!(s.outcome_word(id), "pending", "not stepped yet");
    advance(&mut s, 150);
    assert_eq!(s.outcome_word(id), "accepted");
    assert!(matches!(
        s.result(id),
        Some((_, CommandOutcome::Accepted { action: Some(_) }))
    ));
    assert_eq!(medpac(&s).1, 2, "a unit of the stack went");
    // A power at the creature; the core pays when it takes effect.
    let creature = s.index_of(EntityId::new(1, 0)).expect("creature index");
    let id = s.cast_power(ZAP, Some(creature)).expect("queued");
    advance(&mut s, 400);
    assert!(matches!(
        s.result(id),
        Some((_, CommandOutcome::Accepted { action: Some(_) }))
    ));
    assert_eq!(s.leader_force_points(), Some((7, 12)));
    // The core refuses a power the leader does not know.
    let id = s.cast_power(MEDPAC, Some(creature)).expect("queued");
    advance(&mut s, 2);
    let Some((_, CommandOutcome::Rejected(reason))) = s.result(id) else {
        panic!("{:?}", s.result(id))
    };
    assert_eq!(reject_name(reason), "cannot_cast:not_known");
    // A skill command (protocol v28): the core's refusal reads back.
    let id = s.use_skill(99, None).expect("queued");
    advance(&mut s, 2);
    let Some((_, CommandOutcome::Rejected(reason))) = s.result(id) else {
        panic!("{:?}", s.result(id))
    };
    assert_eq!(reject_name(reason), "cannot_use_skill:not_a_skill");
    assert_eq!(s.outcome_word(id), "rejected");
    assert_eq!(s.outcome_word(CommandId(9_999)), "pending");
    let hash = s.determinism_hash().unwrap().expect("recorded");
    let log = s.command_log().to_vec();
    assert_eq!(
        replay_command_log(build_world(true), &log, s.tick().0).unwrap(),
        hash
    );
}

#[test]
fn a_hostile_power_at_a_creature_that_is_not_an_enemy_reads_back_not_hostile() {
    let mut s = stepper();
    let creature = s.index_of(EntityId::new(1, 0)).expect("creature index");
    let id = s.cast_power(ZAP, Some(creature)).expect("queued");
    advance(&mut s, 2);
    let Some((_, CommandOutcome::Rejected(reason))) = s.result(id) else {
        panic!("{:?}", s.result(id))
    };
    assert_eq!(reject_name(reason), "cannot_attack:not_hostile");
    assert_eq!(s.leader_force_points(), Some((12, 12)));
}

#[test]
fn scheduled_actions_match_the_core_reference() {
    let mut s = stepper();
    let (item, _) = medpac(&s);
    let door = s.index_of(DOOR).expect("door index");
    let creature = s.index_of(EntityId::new(1, 0)).expect("creature index");
    let player = s.index_of(PLAYER).expect("player index");
    s.schedule_use_item(3, player, item, player)
        .expect("scheduled");
    s.schedule_lock_action(200, ObjectAction::Security, door, false)
        .expect("scheduled");
    s.schedule_cast(500, player, ZAP, creature)
        .expect("scheduled");
    advance(&mut s, 1_000);
    let reference = cotoroid_core::run_scheduled(
        world(),
        &[
            ScheduledCommand {
                tick: 3,
                id: CommandId(1),
                command: CoreCommand::UseItem {
                    actor: PLAYER,
                    item,
                    target: PLAYER,
                    queue: QueueMode::Replace,
                },
            },
            ScheduledCommand {
                tick: 200,
                id: CommandId(2),
                command: CoreCommand::Security {
                    actor: PLAYER,
                    target: DOOR,
                    queue: QueueMode::Replace,
                },
            },
            ScheduledCommand {
                tick: 500,
                id: CommandId(3),
                command: CoreCommand::CastPower {
                    actor: PLAYER,
                    power: ZAP,
                    target: EntityId::new(1, 0),
                    queue: QueueMode::Replace,
                },
            },
        ],
        s.tick().0,
    )
    .expect("reference");
    assert!(
        reference
            .events
            .iter()
            .any(|e| matches!(e, CoreEvent::ItemUsed { .. }))
    );
    assert!(
        reference
            .events
            .iter()
            .any(|e| matches!(e, CoreEvent::UnlockAttempted { .. }))
    );
    assert_eq!(
        s.determinism_hash().unwrap().as_deref(),
        Some(&*reference.hash)
    );
}

/// The world with the Flurry (11) and Rapid Shot (30) feats granted to the
/// player (the synthetic tables' mode chains, as in the core's mode tests).
fn mode_world() -> World {
    let mut w = build_world(true);
    w.grant_test_feats(PLAYER, &[11, 30]);
    w
}

fn mode_stepper() -> Stepper {
    Stepper::with_world(
        mode_world(),
        StepperConfig {
            record: true,
            ..StepperConfig::new(0)
        },
    )
}

#[test]
fn the_attack_mode_menu_lists_the_modes_the_leader_has_for_its_weapon() {
    use cotoroid_godot::stepper::ModeOption;
    use cotoroid_protocol::AttackMode;
    // No feats: nothing to offer.
    assert!(stepper().attack_modes().is_empty());
    let s = mode_stepper();
    // The leader has Flurry (melee) and Rapid Shot (ranged); unarmed, only
    // the melee one fits the weapon in hand.
    assert_eq!(
        s.attack_modes(),
        vec![
            ModeOption {
                mode: AttackMode::Flurry,
                rank: 1,
                fits: true,
                feat: 11
            },
            ModeOption {
                mode: AttackMode::RapidShot,
                rank: 1,
                fits: false,
                feat: 30
            },
        ]
    );
    // Pictures come from the rule tables; none for a mode not held, a power
    // that does not exist, or empty hands.
    assert_eq!(s.mode_icon_resref(AttackMode::PowerBlast), None);
    assert_eq!(s.power_icon_resref(-1), None);
    assert_eq!(s.power_icon_resref(9_999), None);
    assert_eq!(s.leader_weapon_icon_resref(), None);
    // The menu is offered over a hostile creature, not a door or the leader.
    let creature = s.index_of(EntityId::new(1, 0)).expect("creature index");
    let door = s.index_of(DOOR).expect("door index");
    let player = s.index_of(PLAYER).expect("player index");
    assert!(s.is_attackable(creature));
    assert!(!s.is_attackable(door));
    assert!(!s.is_attackable(player));
    assert!(!s.is_attackable(9_999));
}

#[test]
fn a_mode_button_queues_mode_attack_and_the_core_decides() {
    use cotoroid_protocol::AttackMode;
    let mut s = mode_stepper();
    let creature = s.index_of(EntityId::new(1, 0)).expect("creature index");
    let id = s.mode_attack(AttackMode::Flurry, creature).expect("queued");
    assert!(matches!(
        s.pending_commands().last().map(|c| &c.body),
        Some(CoreCommand::ModeAttack { actor, target, mode: AttackMode::Flurry, queue: QueueMode::Replace })
            if *actor == PLAYER && *target == EntityId::new(1, 0)
    ));
    advance(&mut s, 2);
    assert_eq!(s.outcome_word(id), "accepted");
    // A mode of the other kind is refused by the core, not by the menu.
    let id = s
        .mode_attack(AttackMode::RapidShot, creature)
        .expect("queued");
    advance(&mut s, 2);
    let Some((_, CommandOutcome::Rejected(reason))) = s.result(id) else {
        panic!("{:?}", s.result(id))
    };
    assert_eq!(reject_name(reason), "cannot_attack:mode_unavailable");
    assert!(s.mode_attack(AttackMode::Flurry, 9_999).is_err());
}

#[test]
fn scheduled_mode_attack_and_use_skill_match_the_core_reference() {
    use cotoroid_protocol::AttackMode;
    let mut s = mode_stepper();
    let creature = s.index_of(EntityId::new(1, 0)).expect("creature index");
    let player = s.index_of(PLAYER).expect("player index");
    s.schedule_mode_attack(3, player, creature, AttackMode::Flurry)
        .expect("scheduled");
    s.schedule_use_skill(400, player, 1, creature, None)
        .expect("scheduled");
    assert!(
        s.schedule_use_skill(5, player, 1, 9_999, None).is_err(),
        "an unknown target"
    );
    advance(&mut s, 700);
    let reference = cotoroid_core::run_scheduled(
        mode_world(),
        &[
            ScheduledCommand {
                tick: 3,
                id: CommandId(1),
                command: CoreCommand::ModeAttack {
                    actor: PLAYER,
                    target: EntityId::new(1, 0),
                    mode: AttackMode::Flurry,
                    queue: QueueMode::Replace,
                },
            },
            ScheduledCommand {
                tick: 400,
                id: CommandId(2),
                command: CoreCommand::UseSkill {
                    actor: PLAYER,
                    skill: 1,
                    target: EntityId::new(1, 0),
                    item: None,
                    queue: QueueMode::Replace,
                },
            },
        ],
        s.tick().0,
    )
    .expect("reference");
    assert_eq!(
        s.determinism_hash().unwrap().as_deref(),
        Some(&*reference.hash)
    );
}

#[test]
fn the_left_hand_shows_an_item_the_other_end_of_a_double_weapon_or_nothing() {
    use cotoroid_godot::stepper::OffHandState;
    // Unarmed: an empty left hand.
    assert_eq!(stepper().leader_off_hand(), OffHandState::Empty);
    // The core's own off-hand rule (a test installs one) shows as the other
    // end of the double weapon when the left slot holds no item.
    let mut w = world();
    let profile = w.weapon_profile(PLAYER);
    w.set_test_off_hand(
        PLAYER,
        cotoroid_core::combat::OffHand {
            profile,
            light: true,
        },
    );
    let s = Stepper::with_world(w, StepperConfig::new(0));
    assert_eq!(s.leader_off_hand(), OffHandState::DoubleWeapon);
}
