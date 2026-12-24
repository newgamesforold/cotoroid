// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! The game difficulty scales the damage an
//! active-party creature takes, after mitigation and before temporary hit
//! points, and changes nothing else. Synthetic module and tables; no game
//! content.

use crate::combat_common;
use crate::dialogue_common;
use crate::scripts_common;

use cotoroid_core::world_save::without_debug;
use cotoroid_core::world_save::{RestoreContext, SaveInfo, restore_world, save_world};
use cotoroid_core::{EffectKind, World};
use cotoroid_protocol::{
    CommandOutcome, CoreCommand, CoreEvent, Difficulty, EffectDuration, EntityId, QueueMode,
};
use cotoroid_save::native::NativeSave;

use combat_common::{attack, cmd, creature, hp, idle, load, module, outcome, player};
use scripts_common::TestModule;

// The type bits are arbitrary here: nothing in the damage path reads them
// but the mitigation stage.
const BLUDGEONING: i32 = 1;
const ION: i32 = 2048;

/// The synthetic `difficultyopt.2da`: Easy 0.5, Normal 1.0, Difficult 1.5,
/// Default 1.0.
fn difficultyopt() -> Vec<u8> {
    cotoroid_rules::testing::table(
        &["name", "desc", "multiplier"],
        &[
            &["1", "2", "0.5"],
            &["3", "4", "1.0"],
            &["5", "6", "1.5"],
            &["7", "8", "1.0"],
        ],
    )
    .to_binary()
    .expect("2da")
}

fn with_table() -> TestModule {
    let mut m = module();
    m.file("difficultyopt.2da", difficultyopt());
    m
}

fn set(world: &mut World, difficulty: Difficulty) {
    let (events, _) = world.step(&[cmd(900, CoreCommand::SetDifficulty { difficulty })]);
    assert!(matches!(
        outcome(&events, 900),
        Some(CommandOutcome::Accepted { .. })
    ));
}

fn hit(world: &mut World, id: EntityId, amount: i32, damage_type: i32) {
    world.test_apply_effect(
        id,
        EffectKind::Damage {
            amount,
            damage_type,
            power: 0,
        },
        EffectDuration::Instant,
        0,
        None,
    );
}

/// Gives `id` 400 hit points, full.
fn big(world: &mut World, id: EntityId) {
    let mut sheet = world.sheet(id).expect("sheet").clone();
    sheet.max_hit_points = 400;
    sheet.hit_points = 400;
    assert_eq!(world.restore_sheets([(id, sheet)]), 0);
}

/// The hit points lost to each of the four hits.
fn losses(world: &mut World, id: EntityId) -> Vec<i32> {
    big(world, id);
    let mut out = Vec::new();
    for (amount, kind) in [(40, ION), (40, BLUDGEONING), (5, ION), (5, BLUDGEONING)] {
        let before = hp(world, id);
        hit(world, id, amount, kind);
        out.push(before - hp(world, id));
    }
    out
}

#[test]
fn a_party_member_loses_the_scaled_damage() {
    for (difficulty, expected) in [
        (Difficulty::Normal, vec![40, 40, 5, 5]),
        (Difficulty::Easy, vec![20, 20, 2, 2]),
        (Difficulty::Difficult, vec![60, 60, 7, 7]),
    ] {
        let mut world = load(&with_table(), 0);
        set(&mut world, difficulty);
        assert_eq!(world.difficulty(), difficulty);
        assert_eq!(losses(&mut world, player()), expected, "{difficulty:?}");
    }
}

#[test]
fn a_nonparty_creature_takes_damage_unchanged_at_every_setting() {
    for difficulty in [Difficulty::Easy, Difficulty::Normal, Difficulty::Difficult] {
        let mut world = load(&with_table(), 0);
        set(&mut world, difficulty);
        assert_eq!(
            losses(&mut world, creature()),
            vec![40, 40, 5, 5],
            "{difficulty:?}"
        );
    }
}

#[test]
fn damage_one_floors_to_zero_on_easy_provisional() {
    let mut world = load(&with_table(), 0);
    set(&mut world, Difficulty::Easy);
    let before = hp(&world, player());
    hit(&mut world, player(), 1, BLUDGEONING);
    assert_eq!(before - hp(&world, player()), 0);
}

#[test]
fn the_multiplier_applies_to_the_mitigated_amount() {
    // Resistance 6 per hit: 40 -> 34 -> Easy 17, Difficult 51.
    for (difficulty, lost) in [
        (Difficulty::Normal, 34),
        (Difficulty::Easy, 17),
        (Difficulty::Difficult, 51),
    ] {
        let mut world = load(&with_table(), 0);
        big(&mut world, player());
        world.test_apply_effect(
            player(),
            EffectKind::DamageResistance {
                damage_type: BLUDGEONING,
                amount: 6,
                limit: 0,
                absorbed: 0,
            },
            EffectDuration::Permanent,
            0,
            None,
        );
        set(&mut world, difficulty);
        let before = hp(&world, player());
        hit(&mut world, player(), 40, BLUDGEONING);
        assert_eq!(before - hp(&world, player()), lost, "{difficulty:?}");
    }
}

#[test]
fn temporary_hit_points_absorb_the_adjusted_amount() {
    // 10 temporary points, then a hit of 40 on Easy: 20 is dealt; the
    // temporary points absorb 10 of it and the real ones lose the other 10.
    let mut world = load(&with_table(), 0);
    big(&mut world, player());
    world.test_apply_effect(
        player(),
        EffectKind::TemporaryHitPoints {
            amount: 10,
            remaining: 10,
        },
        EffectDuration::Temporary,
        600,
        None,
    );
    set(&mut world, Difficulty::Easy);
    assert_eq!(
        world.derived(player()).expect("sheet").temporary_hit_points,
        10
    );
    let before = hp(&world, player());
    hit(&mut world, player(), 40, BLUDGEONING);
    // The sheet's hit points include the temporary ones: the loss is the
    // adjusted amount, and the temporary points are spent first.
    assert_eq!(before - hp(&world, player()), 20);
    assert_eq!(
        world.derived(player()).expect("sheet").temporary_hit_points,
        0
    );
}

#[test]
fn a_direct_hit_point_change_is_not_adjusted() {
    let mut world = load(&with_table(), 0);
    set(&mut world, Difficulty::Easy);
    world.test_set_points(player(), 33, 0, 0);
    assert_eq!(hp(&world, player()), 33);
}

#[test]
fn a_missing_table_leaves_every_setting_neutral() {
    for difficulty in [Difficulty::Easy, Difficulty::Normal, Difficulty::Difficult] {
        let mut world = load(&module(), 0);
        set(&mut world, difficulty);
        assert_eq!(
            losses(&mut world, player()),
            vec![40, 40, 5, 5],
            "{difficulty:?}"
        );
    }
}

#[test]
fn the_default_difficulty_is_normal() {
    assert_eq!(Difficulty::default(), Difficulty::Normal);
    let world = load(&with_table(), 0);
    assert_eq!(world.difficulty(), Difficulty::Normal);
    assert_eq!(world.snapshot().difficulty, Difficulty::Normal);
}

#[test]
fn the_snapshot_reports_the_setting_and_the_wire_form_omits_normal() {
    let mut world = load(&with_table(), 0);
    let wire = serde_json::to_string(&world.snapshot()).unwrap();
    assert!(!wire.contains("difficulty"), "Normal is left out");
    set(&mut world, Difficulty::Difficult);
    let snapshot = world.snapshot();
    assert_eq!(snapshot.difficulty, Difficulty::Difficult);
    let wire = serde_json::to_string(&snapshot).unwrap();
    assert!(wire.contains("difficulty"));
    let back: cotoroid_protocol::WorldSnapshot = serde_json::from_str(&wire).unwrap();
    assert_eq!(back.difficulty, Difficulty::Difficult);
}

#[test]
fn the_command_is_accepted_in_combat_and_paused() {
    let mut world = load(&with_table(), 0);
    let (events, _) = world.step(&[cmd(1, attack(creature(), QueueMode::Replace))]);
    assert!(outcome(&events, 1).is_some());
    idle(&mut world, 5);
    assert!(world.in_combat(player()) || world.in_combat(creature()));
    set(&mut world, Difficulty::Easy);
    assert_eq!(world.difficulty(), Difficulty::Easy);
    // Between ticks, as a paused game takes commands.
    let (events, _) = world.apply(&[cmd(
        901,
        CoreCommand::SetDifficulty {
            difficulty: Difficulty::Difficult,
        },
    )]);
    assert!(matches!(
        outcome(&events, 901),
        Some(CommandOutcome::Accepted { .. })
    ));
    assert_eq!(world.difficulty(), Difficulty::Difficult);
}

#[test]
fn the_command_is_accepted_in_a_conversation() {
    use dialogue_common::{load as load_dlg, module_with, run, two_step};
    let mut world = load_dlg(&module_with(&two_step())).world;
    let (_, snap) = run(&mut world, 3);
    assert!(snap.dialogue.is_some(), "a conversation is in progress");
    let (events, snap) = world.step(&[dialogue_common::cmd(
        7,
        CoreCommand::SetDifficulty {
            difficulty: Difficulty::Easy,
        },
    )]);
    assert!(matches!(
        dialogue_common::outcome(&events, 7),
        Some(CommandOutcome::Accepted { .. })
    ));
    assert_eq!(snap.difficulty, Difficulty::Easy);
    assert!(snap.dialogue.is_some(), "the conversation goes on");
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, CoreEvent::DialogueEnded { .. }))
    );
}

// ---- saves ------------------------------------------------------------------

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
fn easy_survives_a_save_and_restore_and_a_normal_save_omits_the_field() {
    let m = with_table();
    let mut world = load(&m, 0);
    idle(&mut world, 2);
    let normal = bytes_of(&world);
    assert!(!contains(&normal, b"difficulty"), "Normal saves no field");

    set(&mut world, Difficulty::Easy);
    let easy = bytes_of(&world);
    assert!(contains(&easy, b"difficulty"));
    let back = restored(&m, &easy);
    assert_eq!(back.difficulty(), Difficulty::Easy);
    assert_eq!(back.snapshot().difficulty, Difficulty::Easy);
    assert_eq!(
        without_debug(&bytes_of(&back)),
        without_debug(&easy),
        "byte for byte"
    );

    // Back to Normal: the field is gone again.
    let mut again = back;
    set(&mut again, Difficulty::Normal);
    assert!(!contains(&bytes_of(&again), b"difficulty"));
}

#[test]
fn a_restored_easy_world_scales_damage_like_the_one_never_saved() {
    let m = with_table();
    let mut world = load(&m, 0);
    big(&mut world, player());
    set(&mut world, Difficulty::Easy);
    let mut back = restored(&m, &bytes_of(&world));
    assert_eq!(losses(&mut back, player()), vec![20, 20, 2, 2]);
    assert_eq!(losses(&mut world, player()), vec![20, 20, 2, 2]);
}
