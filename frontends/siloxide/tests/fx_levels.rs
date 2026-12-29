// SPDX-License-Identifier: GPL-3.0-or-later
//! How much is shown, by the player's setting, and that nothing holds the game up when it is first needed.

use crate::fx_stage::{Stage, effect, power};
use cotoroid_core::EffectKind as Core;
use cotoroid_protocol::{
    ActionId, CoreEvent, EffectDuration, EffectKind, Position, PresentationChange, Tick,
};
use cotoroid_siloxide::area::tiers::{Level, Tiers};
use siloxide::prelude::*;
use siloxide::world::{Decal3d, Mesh3d, Particles3d, Trail3d};
use std::collections::BTreeSet;

type Checked = Result<(), BoxError>;

fn throw(stage: &mut Stage, name: &str) {
    stage.present(PresentationChange::VisualEffectAtLocation {
        effect: effect(name),
        position: Position {
            x_mm: 3900,
            y_mm: 2700,
            z_mm: 0,
        },
        permanent: false,
        ticks: 0,
        spell: None,
        creator: None,
    });
}

fn push(stage: &mut Stage) {
    let [player, other] = stage.pair();
    let (caster, target) = (stage.id(other), stage.id(player));
    stage.show(|now| CoreEvent::CastStarted {
        tick: now,
        action: ActionId(100),
        caster,
        spell: power("FORCE_PUSH"),
        target: Some(target),
        location: None,
        cost: 10,
        impact_tick: Tick(now.0 + 30),
        end_tick: Tick(now.0 + 150),
        fake: false,
    });
}

fn particles(stage: &mut Stage) -> usize {
    stage.robot.tree().iter::<Particles3d>().count()
}

#[test]
fn without_modern_effects_only_models_of_the_content_are_shown() -> Checked {
    let mut stage = Stage::at(Level::Off)?;
    push(&mut stage);
    let [player, _] = stage.pair();
    let entity = stage.id(player);
    stage.present(PresentationChange::VisualEffectOnObject {
        effect: effect("VFX_IMP_THING"),
        entity,
        permanent: false,
        ticks: 60,
        kept: None,
        spell: None,
        creator: None,
    });
    stage.robot.wait(0.4)?;
    let effects = stage.effects();
    assert_eq!(effects.powers.count(), [0, 0]);
    assert_eq!(effects.visuals.count()[0], 1);
    // The setting counts from the next power on.
    stage.robot.tree().insert_resource(Tiers::default());
    stage.robot.wait(0.1)?;
    push(&mut stage);
    stage.robot.wait(0.4)?;
    assert_eq!(stage.effects().powers.count()[0], 1);
    Ok(())
}

#[test]
fn a_slow_computer_shows_no_particles_and_no_streaks() -> Checked {
    let mut stage = Stage::at(Level::Low)?;
    // The blade that someone holds has none. The ribbons of powers stay.
    assert_eq!(stage.robot.tree().iter::<Trail3d>().count(), 0);
    let before = particles(&mut stage);
    throw(&mut stage, "VFX_FNF_GRENADE_THERMAL");
    push(&mut stage);
    stage.robot.wait(0.3)?;
    stage.picture("level_low")?;
    assert!(stage.effects().count()[0] > 0);
    assert_eq!(particles(&mut stage), before);
    Ok(())
}

#[test]
fn all_shaders_are_ready_before_the_first_explosion() -> Checked {
    let mut stage = Stage::new()?;
    // The engine makes those for rarer cases in the background once the area is there. None may be missing after that.
    stage.robot.wait_until_loaded()?;
    throw(&mut stage, "VFX_FNF_GRENADE_THERMAL");
    throw(&mut stage, "VFX_FNF_GRENADE_CRYOBAN");
    push(&mut stage);
    let mut late = 0;
    for _ in 0..12 {
        stage.robot.wait(1.0 / 30.0)?;
        late += stage.robot.tree().renderer()?.statistics().late_pipelines;
    }
    assert!(particles(&mut stage) > 0);
    assert_eq!(late, 0, "shaders had to be waited for");
    Ok(())
}

/// Someone uses a power: the player on the other one, or on themselves. It takes effect, and something of it may stay.
fn use_power(stage: &mut Stage, name: &str, on_self: bool, lasts: Option<EffectKind>) -> Checked {
    let [player, other] = stage.pair();
    let caster = stage.id(player);
    let target = stage.id(if on_self { player } else { other });
    let (spell, action) = (power(name), ActionId(100));
    stage.show(|now| CoreEvent::CastStarted {
        tick: now,
        action,
        caster,
        spell,
        target: Some(target),
        location: None,
        cost: 10,
        impact_tick: Tick(now.0 + 12),
        end_tick: Tick(now.0 + 120),
        fake: false,
    });
    stage.robot.wait(0.2)?;
    stage.show(|now| CoreEvent::CastCompleted {
        tick: now,
        action,
        caster,
        spell,
        target: Some(target),
        location: None,
        spent: 10,
        force_points: 10,
        impact_ran: true,
    });
    if let Some(kind) = lasts {
        stage.show(|now| CoreEvent::EffectApplied {
            tick: now,
            target,
            effect: 100,
            kind,
            values: Vec::new(),
            creator: Some(caster),
            spell,
            duration: EffectDuration::Temporary,
            expires: Some(Tick(now.0 + 6000)),
        });
    }
    Ok(())
}

/// Kinds of particles: how many, how long in hundredths of a second, and how widely they spread.
type Kinds = BTreeSet<(u32, u32, u32)>;
/// A power, whether it is used on the caster, what of it lasts, and the particles that only all there is has.
type Added = (
    &'static str,
    bool,
    Option<EffectKind>,
    &'static [(u32, u32, u32)],
);

/// The kinds of particles that are there: how many, how long, and how widely they spread.
fn kinds(stage: &mut Stage) -> Kinds {
    let tree = stage.robot.tree();
    let all = tree.iter::<Particles3d>().map(|(_, own)| {
        let emitter = &own.particles.emitter;
        let lifetime = (emitter.lifetime * 100.0).round() as u32;
        (emitter.amount, lifetime, emitter.spread.round() as u32)
    });
    all.collect()
}

/// Every kind of particles that shows in the first half second after a power takes effect.
fn seen(
    level: Level,
    name: &str,
    on_self: bool,
    lasts: Option<EffectKind>,
    picture: &str,
) -> Result<Kinds, BoxError> {
    let mut stage = Stage::at(level)?;
    use_power(&mut stage, name, on_self, lasts)?;
    let mut all = BTreeSet::new();
    for frame in 0..15 {
        stage.robot.wait(1.0 / 30.0)?;
        all.extend(kinds(&mut stage));
        if frame == 6 {
            stage.picture(picture)?;
        }
    }
    Ok(all)
}

#[test]
fn ultra_throws_up_more_round_some_powers() -> Checked {
    let powers: [Added; 5] = [
        // Motes round someone who is shielded.
        (
            "FORCE_SHIELD",
            true,
            Some(EffectKind::ForceShield),
            &[(10, 160, 15)],
        ),
        // Dust kicked up at the feet of one who is choked.
        ("CHOKE", false, None, &[(10, 60, 120)]),
        // Splinters round the caster of a wave.
        ("FORCE_WAVE", false, None, &[(10, 100, 120)]),
        // A burst of dust under the whirlwind.
        ("FORCE_WHIRLWIND", false, None, &[(40, 120, 40)]),
        // A trail at the feet of one who is pushed, and splinters.
        ("FORCE_PUSH", false, None, &[(3, 60, 120), (6, 100, 80)]),
    ];
    for (name, on_self, lasts, added) in powers {
        let low = name.to_lowercase();
        let full = seen(Level::Full, name, on_self, lasts, &format!("{low}_full"))?;
        let ultra = seen(Level::Ultra, name, on_self, lasts, &format!("{low}_ultra"))?;
        for kind in added {
            assert!(ultra.contains(kind), "{name}: {kind:?} of {ultra:?}");
            assert!(!full.contains(kind), "{name}: {kind:?} at full");
        }
    }
    Ok(())
}

/// How many meshes more are there a moment after something.
fn more_meshes(
    level: Level,
    (picture, moment): (&str, f32),
    act: impl FnOnce(&mut Stage) -> Checked,
) -> Result<usize, BoxError> {
    let mut stage = Stage::at(level)?;
    let count = |stage: &mut Stage| stage.robot.tree().iter::<Mesh3d>().count();
    let before = count(&mut stage);
    act(&mut stage)?;
    stage.robot.wait(moment)?;
    let after = count(&mut stage);
    stage.picture(picture)?;
    Ok(after - before)
}

#[test]
fn ultra_bends_the_air_round_blasts_waves_and_a_kill() -> Checked {
    let blast = |stage: &mut Stage| {
        throw(stage, "VFX_FNF_GRENADE_THERMAL");
        Ok(())
    };
    let wave = |stage: &mut Stage| use_power(stage, "FORCE_WAVE", false, None);
    let kill = |stage: &mut Stage| use_power(stage, "KILL", false, None);
    let full = more_meshes(Level::Full, ("blast_full", 0.14), blast)?;
    let ultra = more_meshes(Level::Ultra, ("blast_ultra", 0.14), blast)?;
    assert_eq!(ultra, full + 1, "a shockwave");
    let full = more_meshes(Level::Full, ("wave_full", 0.14), wave)?;
    let ultra = more_meshes(Level::Ultra, ("wave_ultra", 0.14), wave)?;
    assert_eq!(ultra, full + 2, "a second wall of air and a pulse");
    let full = more_meshes(Level::Full, ("kill_full", 0.05), kill)?;
    let ultra = more_meshes(Level::Ultra, ("kill_ultra", 0.05), kill)?;
    assert_eq!(ultra, full + 1, "a pulse");
    Ok(())
}

#[test]
fn ultra_lets_frost_creep_over_the_floor() -> Checked {
    let strength = |level, picture| -> Result<f32, BoxError> {
        let mut stage = Stage::at(level)?;
        use_power(&mut stage, "MASS_STASIS", false, None)?;
        stage.robot.wait(0.14)?;
        stage.picture(picture)?;
        let tree = stage.robot.tree();
        let marks = tree
            .iter::<Decal3d>()
            .filter(|(_, own)| own.0.material.is_none());
        Ok(marks.map(|(_, own)| own.0.color.w).fold(0.0, f32::max))
    };
    let full = strength(Level::Full, "frost_full")?;
    let ultra = strength(Level::Ultra, "frost_ultra")?;
    assert!(ultra > 0.0 && ultra < full * 0.8, "{ultra} against {full}");
    Ok(())
}

#[test]
fn ultra_floats_half_as_many_motes_again_round_a_condition() -> Checked {
    let motes = |level, picture| -> Result<Kinds, BoxError> {
        let mut stage = Stage::at(level)?;
        let [_, other] = stage.pair();
        let id = stage.id(other);
        stage.play_mut().stepper.world.test_apply_effect(
            id,
            Core::Poison { poison_type: 0 },
            EffectDuration::Temporary,
            90,
            None,
        );
        stage.robot.wait(0.8)?;
        stage.picture(picture)?;
        Ok(kinds(&mut stage))
    };
    let full = motes(Level::Full, "poison_full")?;
    let ultra = motes(Level::Ultra, "poison_ultra")?;
    assert!(full.iter().any(|kind| kind.0 == 8), "{full:?}");
    assert!(ultra.iter().any(|kind| kind.0 == 12), "{ultra:?}");
    Ok(())
}
