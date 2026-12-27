// SPDX-License-Identifier: GPL-3.0-or-later
//! What scripts ask for: beams between two people, models, and shields that soak up harm.

mod common;
mod fx_stage;

use cotoroid_protocol::{
    CoreEvent, DamageCause, EffectDuration, EffectEnd, EffectKind, PresentationChange,
};
use fx_stage::{Stage, effect};
use siloxide::prelude::*;

type Checked = Result<(), BoxError>;

fn beam(stage: &mut Stage, name: &str, ticks: u64) {
    let [player, other] = stage.pair();
    let (source, target) = (stage.id(other), stage.id(player));
    stage.present(PresentationChange::Beam {
        effect: effect(name),
        source,
        target,
        body_part: 0,
        miss: false,
        permanent: false,
        ticks,
        kept: None,
        spell: None,
        creator: None,
    });
}

#[test]
fn a_flamethrower_and_a_cold_ray_reach_from_one_to_the_other() -> Checked {
    let mut stage = Stage::new()?;
    for name in ["VFX_BEAM_FLAME_SPRAY", "VFX_BEAM_COLD_RAY"] {
        beam(&mut stage, name, 60);
        stage.robot.wait(0.5)?;
        stage.picture(&name.to_lowercase())?;
        assert_eq!(stage.effects().visuals.count()[1], 1, "{name}");
        stage.robot.wait(3.0)?;
        assert_eq!(stage.effects().visuals.count()[1], 0, "{name} stays");
        assert_eq!(stage.effects().count()[0], 0, "{name} leaves something");
    }
    Ok(())
}

#[test]
fn a_model_of_the_content_is_shown_for_as_long_as_it_should() -> Checked {
    let mut stage = Stage::new()?;
    let [player, _] = stage.pair();
    let entity = stage.id(player);
    let show = |ticks, kept| PresentationChange::VisualEffectOnObject {
        effect: effect("VFX_IMP_THING"),
        entity,
        permanent: kept,
        ticks,
        kept: kept.then_some(70),
        spell: None,
        creator: None,
    };
    let shown = |stage: &mut Stage| stage.effects().visuals.count()[0];
    // Once: without a clip that is two seconds.
    stage.present(show(0, false));
    stage.robot.wait(1.5)?;
    assert_eq!(shown(&mut stage), 1);
    stage.robot.wait(1.0)?;
    assert_eq!(shown(&mut stage), 0);
    // For half a second.
    stage.present(show(30, false));
    stage.robot.wait(0.3)?;
    assert_eq!(shown(&mut stage), 1);
    stage.robot.wait(0.5)?;
    assert_eq!(shown(&mut stage), 0);
    // Until the effect that it belongs to is over.
    stage.present(show(0, true));
    stage.robot.wait(3.0)?;
    stage.picture("thing")?;
    assert_eq!(shown(&mut stage), 1);
    stage.show(|now| CoreEvent::EffectRemoved {
        tick: now,
        target: entity,
        effect: 70,
        kind: EffectKind::Haste,
        reason: EffectEnd::Expired,
    });
    stage.robot.wait(0.2)?;
    assert_eq!(shown(&mut stage), 0);
    Ok(())
}

#[test]
fn a_shield_lights_up_where_it_soaks_harm_up_and_goes_when_it_ends() -> Checked {
    let mut stage = Stage::new()?;
    let [player, other] = stage.pair();
    let (target, source) = (stage.id(player), stage.id(other));
    stage.show(|now| CoreEvent::EffectApplied {
        tick: now,
        target,
        effect: 77,
        kind: EffectKind::ForceShield,
        values: vec![0, 1 << 12, 20],
        creator: Some(target),
        spell: -1,
        duration: EffectDuration::Permanent,
        expires: None,
    });
    // Its look is asked for by itself.
    stage.present(PresentationChange::VisualEffectOnObject {
        effect: effect("VFX_IMP_THING"),
        entity: target,
        permanent: true,
        ticks: 0,
        kept: Some(77),
        spell: None,
        creator: None,
    });
    stage.robot.wait(0.6)?;
    assert!(stage.effects().shields.covers(player));
    stage.picture("shield_0")?;
    stage.show(|now| CoreEvent::Damaged {
        tick: now,
        target,
        source: Some(source),
        cause: DamageCause::Effect,
        amount: 0,
        damage_type: 1 << 12,
        applied: 0,
        prevented: None,
        hit_points: 10,
    });
    stage.robot.wait(0.1)?;
    stage.picture("shield_1")?;
    stage.show(|now| CoreEvent::EffectRemoved {
        tick: now,
        target,
        effect: 77,
        kind: EffectKind::ForceShield,
        reason: EffectEnd::Expired,
    });
    stage.robot.wait(1.5)?;
    assert!(!stage.effects().shields.covers(player));
    assert_eq!(stage.effects().shields.count(), 0);
    Ok(())
}
