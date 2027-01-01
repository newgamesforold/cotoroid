// SPDX-License-Identifier: GPL-3.0-or-later
//! What scripts ask for: beams between two people, models, and shields that soak up harm.

use crate::fx_stage::{Stage, effect, power};
use cotoroid_protocol::{
    CoreEvent, DamageCause, EffectDuration, EffectEnd, EffectKind, PresentationChange,
};
use cotoroid_siloxide::area::cast::Cast;
use siloxide::prelude::*;
use siloxide::testing::Robot;
use siloxide::world::Rig;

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
    // Once: without a clip that is two seconds, from when its file has been read.
    let models = |robot: &mut Robot| robot.tree().iter::<Rig>().count();
    let before = models(&mut stage.robot);
    stage.present(show(0, false));
    stage
        .robot
        .wait_until("the model is there", |robot| models(robot) > before)?;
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

/// Every effect of someone is taken off again.
const REMOVE: &str = "effect e = GetFirstEffect(OBJECT_SELF); while (GetIsEffectValid(e)) { \
    RemoveEffect(OBJECT_SELF, e); e = GetFirstEffect(OBJECT_SELF); }";

fn apply(stage: &mut Stage, by: usize, effect_of: &str) -> Checked {
    stage.script(
        by,
        &format!("ApplyEffectToObject(DURATION_TYPE_PERMANENT, {effect_of}, OBJECT_SELF);"),
    )
}

fn visual(name: &str) -> String {
    format!("EffectVisualEffect({})", effect(name))
}

#[test]
fn a_lasting_beam_with_the_name_of_a_power_stays_as_long_as_its_effect() -> Checked {
    let mut stage = Stage::new()?;
    let [player, other] = stage.pair();
    let beam = effect("VFX_BEAM_LIGHTNING_DARK_L");
    stage.script(
        other,
        &format!(
            "ApplyEffectToObject(DURATION_TYPE_PERMANENT, EffectBeam({beam}, OBJECT_SELF, 0), GetFirstPC());"
        ),
    )?;
    stage.robot.wait(3.0)?;
    assert_eq!(stage.effects().visuals.count()[2], 1);
    stage.show_anew();
    stage.robot.wait(3.0)?;
    assert_eq!(stage.effects().visuals.count()[2], 1, "gone after a load");
    assert_eq!(stage.effects().powers.count(), [0, 0], "drawn twice");
    stage.script(player, REMOVE)?;
    stage.robot.wait(0.2)?;
    assert_eq!(stage.effects().visuals.count()[2], 0);
    Ok(())
}

#[test]
fn a_lasting_hold_of_a_script_wears_the_shell_of_its_row() -> Checked {
    let mut stage = Stage::new()?;
    let [_, other] = stage.pair();
    apply(&mut stage, other, &visual("VFX_DUR_HOLD"))?;
    stage.robot.wait(3.0)?;
    assert_eq!(stage.effects().shells(), 1);
    stage.script(other, REMOVE)?;
    stage.robot.wait(0.2)?;
    assert_eq!(stage.effects().shells(), 0);
    Ok(())
}

#[test]
fn a_look_of_a_power_that_a_script_asked_for_is_there_again_after_a_load() -> Checked {
    let mut stage = Stage::new()?;
    let [_, other] = stage.pair();
    // Twice: there is one look, for as long as either lasts.
    apply(&mut stage, other, &visual("VFX_DUR_KNIGHTS_SPEED"))?;
    apply(&mut stage, other, &visual("VFX_DUR_KNIGHTS_SPEED"))?;
    stage.robot.wait(3.0)?;
    assert_eq!(stage.effects().powers.count(), [1, 1]);
    stage.show_anew();
    stage.robot.wait(3.0)?;
    assert_eq!(stage.effects().powers.count(), [1, 1]);
    assert_eq!(stage.effects().visuals.count(), [0, 0, 0], "drawn twice");
    stage.script(other, REMOVE)?;
    stage.robot.wait(0.2)?;
    assert_eq!(stage.effects().powers.count()[1], 0);
    Ok(())
}

#[test]
fn the_same_look_put_on_again_and_again_is_drawn_once() -> Checked {
    let mut stage = Stage::new()?;
    let [_, other] = stage.pair();
    for _ in 0..3 {
        apply(&mut stage, other, &visual("VFX_IMP_THING"))?;
    }
    assert_eq!(stage.effects().visuals.count()[0], 1);
    // The one that is drawn goes: the next one takes it over.
    stage.script(
        other,
        "RemoveEffect(OBJECT_SELF, GetFirstEffect(OBJECT_SELF));",
    )?;
    stage.robot.wait(0.5)?;
    assert_eq!(stage.effects().visuals.count()[0], 1);
    stage.show_anew();
    stage.robot.wait(1.0)?;
    assert_eq!(stage.effects().visuals.count()[0], 1, "after a load");
    stage.script(other, REMOVE)?;
    stage.robot.wait(0.5)?;
    assert_eq!(stage.effects().visuals.count()[0], 0);
    Ok(())
}

#[test]
fn a_cure_looks_like_the_power_only_where_the_power_is_its_cause() -> Checked {
    let mut stage = Stage::new()?;
    let [_, other] = stage.pair();
    let entity = stage.id(other);
    let cure = |spell| PresentationChange::VisualEffectOnObject {
        effect: effect("VFX_IMP_CURE"),
        entity,
        permanent: false,
        ticks: 0,
        kept: None,
        spell,
        creator: None,
    };
    stage.present(cure(None));
    stage.robot.wait(0.1)?;
    assert_eq!(stage.effects().powers.count()[0], 0);
    stage.present(cure(Some(power("CURE"))));
    stage.robot.wait(0.1)?;
    assert_eq!(stage.effects().powers.count()[0], 1);
    Ok(())
}

#[test]
fn a_beam_reaches_something_that_has_no_model() -> Checked {
    let mut stage = Stage::new()?;
    let [player, _] = stage.pair();
    let cast = stage.robot.tree().resource::<Cast>().ok_or("no cast")?;
    let bare = (cast.members.iter())
        .position(|member| member.id.is_some() && member.body.is_none())
        .ok_or("everything has a model")?;
    let (source, target) = (stage.id(bare), stage.id(player));
    stage.present(PresentationChange::Beam {
        effect: effect("VFX_BEAM_COLD_RAY"),
        source,
        target,
        body_part: 0,
        miss: false,
        permanent: false,
        ticks: 60,
        kept: None,
        spell: None,
        creator: None,
    });
    stage.robot.wait(0.5)?;
    // Besides the piece that counts it, there is the one that draws it.
    assert!(stage.effects().count()[0] > 1, "nothing is seen");
    assert_eq!(stage.effects().visuals.count()[1], 1);
    Ok(())
}
