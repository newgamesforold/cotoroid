// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! ADR-0056, phase 1: the party tactics setting and the tactician's choice of
//! a companion's attack mode by expected value.
//!
//! The companion `SYN_M` joins the party at load; its perception hook (the
//! shape of the content's party AI, reduced to one line) uses its Flurry
//! talent, or a plain `ActionAttack`, on the hostile `SYN_H` it sees (factions
//! 2 and 1 of the synthetic `repute.2da`, hostile to each other). Its
//! attack bonus and the hostile's defence are pinned through effects, so the
//! odds are known: attack +12 against defence 29 hits on 17 or more plainly
//! and only on a natural 20 with Flurry's -4 (Flurry is worse); against
//! defence 10 both hit on 2 or more (Flurry's extra attack is worth more).
//! Synthetic content only; no feat row of the game is named (the Flurry feat
//! is the one the core recognises, read from the world).

use crate::combat_common;
use crate::perception_common;
use crate::scripts_common;

use cotoroid_core::ai::tactics::{
    choose_attack_mode, decides_for, defence_cost_milli, expected_attack, usable_modes,
};
use cotoroid_core::script::{ScriptConfig, ScriptMode};
use cotoroid_core::world_save::without_debug;
use cotoroid_core::world_save::{RestoreContext, SaveInfo, restore_world, save_world};
use cotoroid_core::{EffectKind, World};
use cotoroid_formats::gff::Value;
use cotoroid_protocol::{
    AttackMode, CommandOutcome, CoreCommand, CoreEvent, EffectDuration, EntityId, PartyTactics,
    QueueMode,
};
use cotoroid_save::native::NativeSave;

use combat_common::{add_rules_tables, cmd, combat_model, outcome};
use perception_common::{add_creature, by_tag, obj, set_creature};
use scripts_common::{E, St, TestModule, call, d};

/// What the companion's perception hook does with the enemy it sees.
#[derive(Clone, Copy)]
enum Hook {
    /// `ActionUseTalentOnObject(TalentFeat(<flurry>), enemy)`.
    Flurry(i32),
    /// `ActionAttack(enemy)`.
    Plain,
}

/// The Flurry feat the core recognises (its first rank), read from a world
/// of the synthetic module.
fn flurry_feat() -> i32 {
    let world = load(&module(Hook::Plain), 0);
    world.mode_feats(AttackMode::Flurry)[0]
}

fn module(hook: Hook) -> TestModule {
    let mut m = perception_common::module();
    add_rules_tables(&mut m);
    m.file("syn_mc.mdl", combat_model());
    add_creature(&mut m, "syn_m", "SYN_M", (1.5, 1.5, 0.0), 2, Some(3));
    add_creature(&mut m, "syn_h", "SYN_H", (1.5, 3.5, 0.0), 1, Some(3));
    for t in ["syn_m", "syn_h"] {
        for label in ["MaxHitPoints", "CurrentHitPoints", "HitPoints"] {
            set_creature(&mut m, t, label, Value::Short(500));
        }
    }
    let perceived = || call("GetLastPerceived", vec![]);
    let act = match hook {
        Hook::Flurry(feat) => d(
            "ActionUseTalentOnObject",
            vec![call("TalentFeat", vec![E::I(feat)]), perceived()],
        ),
        Hook::Plain => d("ActionAttack", vec![perceived(), E::I(0)]),
    };
    m.script(
        "syn_pt_notice",
        vec![St::If(
            call("GetLastPerceptionSeen", vec![]),
            vec![St::If(
                call("GetIsEnemy", vec![perceived(), E::SelfObj]),
                vec![act],
                vec![],
            )],
            vec![],
        )],
    );
    m.hook("syn_m.utc", "ScriptOnNotice", "syn_pt_notice");
    m.script(
        "syn_pt_join",
        vec![d("AddPartyMember", vec![E::I(2), obj("SYN_M")])],
    );
    m.on_module_load("syn_pt_join");
    m
}

fn load(m: &TestModule, seed: u64) -> World {
    let mut world = m
        .load_seeded(
            ScriptConfig {
                mode: ScriptMode::Strict,
                ..ScriptConfig::default()
            },
            seed,
        )
        .world;
    perception_common::engage_hostiles(&mut world);
    world
}

fn effect(world: &mut World, id: EntityId, kind: EffectKind) {
    world.test_apply_effect(id, kind, EffectDuration::Permanent, 0, None);
}

/// Pins `m`'s attack bonus against `h` to `attack` and `h`'s defence to
/// `defence`, through effects.
fn pin(world: &mut World, m: EntityId, h: EntityId, attack: i32, defence: i32) {
    let p = world.attack_preview(m, h, None).expect("preview");
    let delta = attack - p.attack_bonus;
    if delta > 0 {
        effect(
            world,
            m,
            EffectKind::AttackIncrease {
                amount: delta,
                modifier_type: 0,
            },
        );
    } else if delta < 0 {
        effect(
            world,
            m,
            EffectKind::AttackDecrease {
                amount: -delta,
                modifier_type: 0,
            },
        );
    }
    let delta = defence - p.defence;
    if delta > 0 {
        effect(
            world,
            h,
            EffectKind::DefenceIncrease {
                amount: delta,
                modify_type: 0,
                damage_type: 0,
            },
        );
    } else if delta < 0 {
        effect(
            world,
            h,
            EffectKind::DefenceDecrease {
                amount: -delta,
                modify_type: 0,
                damage_type: 0,
            },
        );
    }
    let p = world.attack_preview(m, h, None).expect("preview");
    assert_eq!((p.attack_bonus, p.defence), (attack, defence), "pinned");
}

/// A world of `hook` whose companion knows Flurry, with attack +12 against
/// `defence`; the companion and the hostile.
fn setup(hook: Hook, defence: i32, seed: u64) -> (World, EntityId, EntityId) {
    let flurry = flurry_feat();
    let mut world = load(&module(hook), seed);
    let (m, h) = (by_tag(&world, "SYN_M"), by_tag(&world, "SYN_H"));
    world.grant_test_feats(m, &[flurry]);
    pin(&mut world, m, h, 12, defence);
    (world, m, h)
}

fn set(world: &mut World, tactics: PartyTactics) {
    let (events, _) = world.step(&[cmd(900, CoreCommand::SetPartyTactics { tactics })]);
    assert!(matches!(
        outcome(&events, 900),
        Some(CommandOutcome::Accepted { .. })
    ));
    assert_eq!(world.party_tactics(), tactics);
}

/// Steps `n` ticks; no script may abort or call an unimplemented routine.
fn run(world: &mut World, n: u64) -> Vec<CoreEvent> {
    let events = perception_common::run(world, n);
    let stats = world.script_stats().expect("scripts are on");
    assert!(stats.aborted.is_empty(), "aborted: {:?}", stats.aborted);
    assert_eq!(stats.fallback_calls, 0, "{:?}", stats.fallback_by_routine);
    events
}

/// The mode of each round `attacker` fought, in order (its first attack).
fn round_modes(events: &[CoreEvent], attacker: EntityId) -> Vec<Option<AttackMode>> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::AttackResolved {
                attacker: a,
                attack: 0,
                mode,
                ..
            } if *a == attacker => Some(*mode),
            _ => None,
        })
        .collect()
}

/// The mode of the companion's first round in a fight of `hook` against
/// `defence` under `tactics`.
fn first_round(hook: Hook, defence: i32, tactics: PartyTactics) -> (Option<AttackMode>, World) {
    let (mut world, m, _) = setup(hook, defence, 0);
    set(&mut world, tactics);
    let events = run(&mut world, 600);
    let modes = round_modes(&events, m);
    assert!(!modes.is_empty(), "the companion fought");
    (modes[0], world)
}

// ---- the setting --------------------------------------------------------------

#[test]
fn the_core_default_is_classic_and_the_snapshot_omits_it_adr0056() {
    let (mut world, _, _) = setup(Hook::Plain, 10, 0);
    assert_eq!(world.party_tactics(), PartyTactics::Classic);
    let wire = serde_json::to_string(&world.snapshot()).unwrap();
    assert!(!wire.contains("party_tactics"), "Classic is left out");
    set(&mut world, PartyTactics::Smart);
    let snapshot = world.snapshot();
    assert_eq!(snapshot.party_tactics, PartyTactics::Smart);
    let wire = serde_json::to_string(&snapshot).unwrap();
    assert!(wire.contains("party_tactics"));
    let back: cotoroid_protocol::WorldSnapshot = serde_json::from_str(&wire).unwrap();
    assert_eq!(back.party_tactics, PartyTactics::Smart);
}

#[test]
fn the_command_is_accepted_in_combat_and_paused_adr0056() {
    let (mut world, m, _) = setup(Hook::Plain, 10, 0);
    run(&mut world, 120);
    assert!(world.in_combat(m), "the companion is fighting");
    set(&mut world, PartyTactics::Smart);
    let (events, _) = world.apply(&[cmd(
        901,
        CoreCommand::SetPartyTactics {
            tactics: PartyTactics::Classic,
        },
    )]);
    assert!(matches!(
        outcome(&events, 901),
        Some(CommandOutcome::Accepted { .. })
    ));
    assert_eq!(world.party_tactics(), PartyTactics::Classic);
}

// ---- the choice ---------------------------------------------------------------

#[test]
fn the_expected_round_follows_the_odds_adr0056() {
    let (world, m, h) = setup(Hook::Plain, 29, 0);
    let flurry = world.validate_mode(m, AttackMode::Flurry).expect("flurry");
    assert_eq!(usable_modes(&world, m), vec![flurry]);
    let plain = expected_attack(&world, m, h, None);
    let fl = expected_attack(&world, m, h, Some(flurry));
    assert_eq!(plain.attacks, 1);
    assert_eq!(fl.attacks, 2);
    // +12 against 29: 17 to 20 hit plainly (4 faces), only 20 with -4.
    assert_eq!(plain.hit_weight, 4 * 100);
    assert_eq!(fl.hit_weight, 100);
    assert!(plain.damage_milli > fl.damage_milli, "{plain:?} {fl:?}");
    // Against defence 10 both hit on 2 or more: Flurry's second attack wins.
    let (world, m, h) = setup(Hook::Plain, 10, 0);
    let plain = expected_attack(&world, m, h, None);
    let fl = expected_attack(&world, m, h, Some(flurry));
    assert_eq!((plain.hit_weight, fl.hit_weight), (1900, 1900));
    assert!(fl.damage_milli > plain.damage_milli + plain.damage_milli / 2);
    // Flurry lowers the companion's defence: the hostile is expected to deal
    // more back; no penalty, no cost.
    assert!(defence_cost_milli(&world, m, h, flurry.values(world.combat_traits()).defence) > 0);
    assert_eq!(defence_cost_milli(&world, m, h, 0), 0);
}

#[test]
fn the_choice_is_plain_against_high_defence_and_flurry_against_low_adr0056() {
    let (world, m, h) = setup(Hook::Plain, 29, 0);
    assert_eq!(choose_attack_mode(&world, m, h), None);
    let (world, m, h) = setup(Hook::Plain, 10, 0);
    assert_eq!(
        choose_attack_mode(&world, m, h).map(|u| u.mode),
        Some(AttackMode::Flurry)
    );
}

#[test]
fn a_companion_does_not_flurry_against_high_defence_with_smart_tactics_adr0056() {
    let flurry = flurry_feat();
    let (mode, world) = first_round(Hook::Flurry(flurry), 29, PartyTactics::Smart);
    assert_eq!(mode, None, "a plain attack replaced the script's Flurry");
    let m = by_tag(&world, "SYN_M");
    assert_eq!(
        world.last_combat_feat(m),
        None,
        "a plain attack uses no feat"
    );
    assert!(world.ai_stats().tactics_changed >= 1);
}

#[test]
fn a_companion_flurries_against_low_defence_with_smart_tactics_adr0056() {
    let flurry = flurry_feat();
    let (mode, world) = first_round(Hook::Flurry(flurry), 10, PartyTactics::Smart);
    assert_eq!(mode, Some(AttackMode::Flurry));
    let m = by_tag(&world, "SYN_M");
    assert_eq!(world.last_combat_feat(m), Some(flurry));
    assert!(world.ai_stats().tactics_kept >= 1);
    assert_eq!(world.ai_stats().tactics_changed, 0);
    // A plain script attack becomes a Flurry round when that is worth more.
    let (mode, world) = first_round(Hook::Plain, 10, PartyTactics::Smart);
    assert_eq!(mode, Some(AttackMode::Flurry));
    assert!(world.ai_stats().tactics_changed >= 1);
}

#[test]
fn classic_tactics_keep_the_scripts_choice_adr0056() {
    let flurry = flurry_feat();
    for defence in [10, 29] {
        let (mode, world) = first_round(Hook::Flurry(flurry), defence, PartyTactics::Classic);
        assert_eq!(mode, Some(AttackMode::Flurry), "defence {defence}");
        let m = by_tag(&world, "SYN_M");
        assert_eq!(world.last_combat_feat(m), Some(flurry));
        let stats = world.ai_stats();
        assert_eq!((stats.tactics_kept, stats.tactics_changed), (0, 0));
    }
    let (mode, _) = first_round(Hook::Plain, 10, PartyTactics::Classic);
    assert_eq!(mode, None);
}

#[test]
fn classic_is_the_fight_of_a_world_never_given_the_setting_adr0056() {
    let flurry = flurry_feat();
    let (mut never, _, _) = setup(Hook::Flurry(flurry), 29, 4);
    // The same step with a `Wait` in place of the setting command.
    let wait = never.step(&[cmd(900, CoreCommand::Wait)]).0;
    let mut a = vec![wait];
    a.push(run(&mut never, 600));
    let (mut classic, _, _) = setup(Hook::Flurry(flurry), 29, 4);
    let set_events = classic
        .step(&[cmd(
            900,
            CoreCommand::SetPartyTactics {
                tactics: PartyTactics::Classic,
            },
        )])
        .0;
    let mut b = vec![set_events];
    b.push(run(&mut classic, 600));
    // The command results aside, the two fights are the same.
    let strip = |v: Vec<Vec<CoreEvent>>| -> Vec<CoreEvent> {
        v.into_iter()
            .flatten()
            .filter(|e| !matches!(e, CoreEvent::CommandResult { .. }))
            .collect()
    };
    assert_eq!(strip(a), strip(b));
    assert_eq!(never.snapshot(), classic.snapshot());
}

#[test]
fn the_leader_is_never_decided_for_adr0056() {
    let flurry = flurry_feat();
    let (mut world, m, h) = setup(Hook::Flurry(flurry), 29, 0);
    set(&mut world, PartyTactics::Smart);
    assert!(decides_for(&world, m, h), "a companion is decided for");
    let (events, _) = world.step(&[cmd(1, CoreCommand::SetLeader { actor: m })]);
    assert!(matches!(
        outcome(&events, 1),
        Some(CommandOutcome::Accepted { .. })
    ));
    assert!(!decides_for(&world, m, h), "the leader is not");
    let events = run(&mut world, 600);
    let modes = round_modes(&events, m);
    // (Decision 15) The creature the player controls fights in the mode the
    // player chose: its content's Flurry is a plain attack.
    assert_eq!(modes.first(), Some(&None), "{modes:?}");
    assert!(
        world
            .ai_stats()
            .talent_uses
            .get("feat:leader_plain_attack")
            .is_some_and(|n| *n > 0)
    );
    assert_eq!(world.ai_stats().tactics_changed, 0);
    assert_eq!(world.ai_stats().tactics_kept, 0);
}

#[test]
fn a_companion_with_an_order_from_the_player_is_not_decided_for_adr0056() {
    let flurry = flurry_feat();
    let (mut world, m, h) = setup(Hook::Flurry(flurry), 29, 0);
    set(&mut world, PartyTactics::Smart);
    let player = world.control().leader().expect("leader");
    // The player takes the companion, orders an attack, and switches back.
    let mut events = world.step(&[cmd(1, CoreCommand::SetLeader { actor: m })]).0;
    events.extend(
        world
            .step(&[cmd(
                2,
                CoreCommand::Attack {
                    actor: m,
                    target: h,
                    queue: QueueMode::Replace,
                },
            )])
            .0,
    );
    for id in [1, 2] {
        assert!(
            matches!(outcome(&events, id), Some(CommandOutcome::Accepted { .. })),
            "{id}: {:?}",
            outcome(&events, id)
        );
    }
    let (events, _) = world.step(&[cmd(3, CoreCommand::SetLeader { actor: player })]);
    assert!(matches!(
        outcome(&events, 3),
        Some(CommandOutcome::Accepted { .. })
    ));
    let ordered = world
        .scripts()
        .and_then(|s| s.objects.get(&m))
        .is_some_and(|o| o.actions.iter().any(|q| q.user));
    assert!(ordered, "the order stays on the companion's queue");
    assert!(!decides_for(&world, m, h));
    // Its script's talent, queued behind the order, keeps the script's mode.
    run(&mut world, 120);
    assert_eq!(world.ai_stats().tactics_changed, 0);
    assert_eq!(world.ai_stats().tactics_kept, 0);
    assert_eq!(world.last_combat_feat(m), Some(flurry));
}

#[test]
fn the_same_seed_gives_the_same_smart_fight_adr0056() {
    let flurry = flurry_feat();
    let fight = |seed: u64| {
        let (mut world, _, _) = setup(Hook::Flurry(flurry), 10, seed);
        set(&mut world, PartyTactics::Smart);
        let events = run(&mut world, 900);
        (events, world.ai_stats().clone(), world.snapshot())
    };
    let (e1, s1, n1) = fight(7);
    let (e2, s2, n2) = fight(7);
    assert_eq!(e1, e2);
    assert_eq!(s1, s2);
    assert_eq!(n1, n2);
}

// ---- saves --------------------------------------------------------------------

fn info() -> SaveInfo {
    SaveInfo {
        profile: "synthetic".into(),
        origin: cotoroid_core::world_save::RunOrigin::tool("start content"),
        driver: None,
        mod_set: None,
    }
}

fn bytes_of(world: &World) -> Vec<u8> {
    save_world(world, &info())
        .expect("saves")
        .to_bytes()
        .expect("writes")
}

fn restored(m: &TestModule, bytes: &[u8]) -> World {
    let save = NativeSave::parse(bytes).expect("parses");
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
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    // ADR-0060: the file stores a zstd frame; search the payload.
    let payload = NativeSave::parse(haystack).map_or_else(|_| haystack.to_vec(), |s| s.payload);
    let haystack = &payload[..];
    haystack.windows(needle.len()).any(|w| w == needle)
}

#[test]
fn smart_survives_a_save_and_restore_and_a_classic_save_omits_the_field_adr0056() {
    let m = module(Hook::Plain);
    let mut world = load(&m, 0);
    run(&mut world, 2);
    let classic = bytes_of(&world);
    assert!(
        !contains(&classic, b"party_tactics"),
        "Classic saves no field"
    );

    set(&mut world, PartyTactics::Smart);
    let smart = bytes_of(&world);
    assert!(contains(&smart, b"party_tactics"));
    let back = restored(&m, &smart);
    assert_eq!(back.party_tactics(), PartyTactics::Smart);
    assert_eq!(back.snapshot().party_tactics, PartyTactics::Smart);
    assert_eq!(
        without_debug(&bytes_of(&back)),
        without_debug(&smart),
        "byte for byte"
    );

    let mut again = back;
    set(&mut again, PartyTactics::Classic);
    assert!(!contains(&bytes_of(&again), b"party_tactics"));
}

// ---- KotOR II's party and targeting bonuses (ADR-0022 amendment 39) -----

/// The attack bonus of `who` against `foe` in `game`.
fn bonus_in(
    world: &mut World,
    game: cotoroid_resources::GameId,
    who: EntityId,
    foe: EntityId,
) -> i32 {
    world.set_game_for_test(game);
    world.attack_preview(who, foe, None).unwrap().attack_bonus
}

#[test]
fn in_kotor_two_the_players_charisma_helps_the_other_members_attacks() {
    use cotoroid_resources::GameId::{K1, K2};
    for (charisma, gain) in [(18, 4), (10, 0), (6, -2)] {
        let (mut w, m, h) = setup(Hook::Plain, 20, 0);
        run(&mut w, 2); // the companion joins
        let pc = combat_common::player();
        w.test_edit_sheet(pc, |s| s.abilities.charisma = charisma);
        let member = bonus_in(&mut w, K2, m, h) - bonus_in(&mut w, K1, m, h);
        assert_eq!(member, gain, "charisma {charisma}");
        // Neither the player nor a creature outside the party has it.
        assert_eq!(bonus_in(&mut w, K2, pc, h), bonus_in(&mut w, K1, pc, h));
        assert_eq!(bonus_in(&mut w, K2, h, m), bonus_in(&mut w, K1, h, m));
    }
}

#[test]
fn in_kotor_two_dual_strike_counts_while_another_member_attacks_the_same_enemy() {
    use cotoroid_resources::GameId::{K1, K2};
    for (feats, gain) in [
        (&[190][..], 2),
        (&[190, 191][..], 4),
        (&[190, 191, 192][..], 6),
    ] {
        let (mut w, m, h) = setup(Hook::Plain, 20, 0);
        run(&mut w, 2); // the companion joins
        let alone = bonus_in(&mut w, K2, m, h);
        w.grant_test_feats(m, feats);
        assert_eq!(bonus_in(&mut w, K2, m, h), alone, "no one else attacks it");
        w.queue_reciprocal_attack_for_test(combat_common::player(), h);
        assert_eq!(bonus_in(&mut w, K2, m, h), alone + gain);
        assert_eq!(bonus_in(&mut w, K1, m, h), alone, "not in KotOR I");
    }
}

/// KotOR II: the third and sixth tier of two power lines change attack rolls
/// while a member of the party only knows them.
#[test]
fn in_kotor_two_knowing_inspire_followers_or_crush_opposition_changes_attack_rolls() {
    use cotoroid_resources::GameId::{K1, K2};
    for (powers, good_evil, ours, theirs) in [
        (&[167, 168, 169][..], 60, 1, 0),
        (&[169, 172][..], 90, 2, 0),
        (&[169, 172][..], 59, 0, 0),
        (&[146][..], 40, 0, -1),
        (&[146, 149][..], 10, 0, -2),
        (&[146, 149][..], 41, 0, 0),
    ] {
        let (mut w, m, h) = setup(Hook::Plain, 20, 0);
        run(&mut w, 2); // the companion joins
        let pc = combat_common::player();
        let rolls = |w: &mut World, game| {
            [(pc, h), (m, h), (h, pc), (h, m)].map(|(a, b)| bonus_in(w, game, a, b))
        };
        w.test_edit_sheet(pc, |s| s.good_evil = good_evil);
        let (before, first) = (rolls(&mut w, K2), rolls(&mut w, K1));
        for power in powers {
            assert!(w.learn_power(pc, *power));
        }
        let gain = [ours, ours, theirs, theirs];
        let want: Vec<i32> = before.iter().zip(gain).map(|(b, g)| b + g).collect();
        assert_eq!(rolls(&mut w, K2)[..], want, "{powers:?} at {good_evil}");
        assert_eq!(rolls(&mut w, K1), first, "not in KotOR I");
    }
}

#[test]
fn in_kotor_two_the_highest_targeting_tier_helps_ranged_attacks_only() {
    use cotoroid_resources::GameId::{K1, K2};
    let (mut w, m, h) = setup(Hook::Plain, 20, 0);
    let melee = bonus_in(&mut w, K2, m, h);
    let tiers: Vec<i32> = (126..=133).collect();
    for tier in [1, 3, 4, 6, 8] {
        let (mut w, m, h) = setup(Hook::Plain, 20, 0);
        let (mut plain, ..) = setup(Hook::Plain, 20, 0);
        w.grant_test_feats(m, &tiers[..tier]);
        assert_eq!(bonus_in(&mut w, K2, m, h), melee, "a melee attack");
        let blaster = cotoroid_core::combat::WeaponProfile {
            source: cotoroid_protocol::WeaponSource::Test,
            ranged: true,
            range_mm: 15_000,
            ..cotoroid_core::combat::WeaponProfile::unarmed(1)
        };
        w.set_test_weapon(m, blaster);
        plain.set_test_weapon(m, blaster);
        let gain = bonus_in(&mut w, K2, m, h) - bonus_in(&mut plain, K2, m, h);
        assert_eq!(usize::try_from(gain).unwrap(), tier);
        assert_eq!(
            bonus_in(&mut w, K1, m, h),
            bonus_in(&mut plain, K1, m, h),
            "not in KotOR I"
        );
    }
}

// ---- The bonuses the target and the distance give (ADR-0022 amendment 43) -

/// A plain blaster.
fn blaster() -> cotoroid_core::combat::WeaponProfile {
    cotoroid_core::combat::WeaponProfile {
        source: cotoroid_protocol::WeaponSource::Test,
        ranged: true,
        range_mm: 15_000,
        ..cotoroid_core::combat::WeaponProfile::unarmed(1)
    }
}

#[test]
fn a_melee_attack_on_a_creature_with_a_ranged_weapon_hits_more_easily() {
    use cotoroid_resources::GameId::{K1, K2};
    for (game, feats, gain) in [
        (K1, &[][..], 10),
        (K1, &[139, 140][..], 10),
        (K2, &[][..], 6),
        (K2, &[139][..], 4),
        (K2, &[139, 140][..], 2),
    ] {
        let (mut w, m, h) = setup(Hook::Plain, 20, 0);
        run(&mut w, 2);
        w.grant_test_feats(h, feats);
        let (pc, before) = (combat_common::player(), bonus_in(&mut w, game, m, h));
        let pc_before = bonus_in(&mut w, game, pc, h);
        w.set_test_weapon(h, blaster());
        assert_eq!(bonus_in(&mut w, game, m, h), before + gain, "{game:?}");
        assert_eq!(bonus_in(&mut w, game, pc, h), pc_before + gain, "anyone");
        // An enemy has it against a member too.
        let (mut w, m, h) = setup(Hook::Plain, 20, 0);
        w.grant_test_feats(m, feats);
        let before = bonus_in(&mut w, game, h, m);
        w.set_test_weapon(m, blaster());
        assert_eq!(bonus_in(&mut w, game, h, m), before + gain, "{game:?}");
    }
}

#[test]
fn a_shot_from_within_five_metres_hits_more_easily() {
    use cotoroid_resources::GameId::{K1, K2};
    for (game, feats, gain) in [
        (K1, &[][..], 10),
        (K2, &[][..], 0),
        (K2, &[139][..], 1),
        (K2, &[139, 140][..], 2),
    ] {
        let (mut w, m, h) = setup(Hook::Plain, 20, 0);
        run(&mut w, 2);
        w.grant_test_feats(m, feats);
        w.set_test_weapon(m, blaster());
        let at = w
            .snapshot()
            .entities
            .iter()
            .find(|e| e.id == h)
            .unwrap()
            .position;
        let mut from = |x: i64, z: i64| {
            let p = cotoroid_protocol::Position::new(at.x_mm + x, at.y_mm, at.z_mm + z);
            assert!(w.test_set_position(m, p));
            bonus_in(&mut w, game, m, h)
        };
        let far = from(5_001, 0);
        assert_eq!(from(5_000, 0), far + gain, "{game:?}");
        assert_eq!(from(4_000, 3_000), far + gain, "height counts");
        assert_eq!(from(4_000, 3_001), far, "height counts");
    }
}

#[test]
fn in_kotor_two_dual_strike_also_counts_what_another_member_attacked_last() {
    use cotoroid_resources::GameId::K2;
    let (mut w, m, h) = setup(Hook::Plain, 20, 0);
    run(&mut w, 2);
    w.grant_test_feats(m, &[190]);
    let alone = bonus_in(&mut w, K2, m, h);
    w.set_combatant_last_target_for_test(combat_common::player(), h);
    assert_eq!(bonus_in(&mut w, K2, m, h), alone + 2);
}
