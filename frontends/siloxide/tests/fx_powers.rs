// SPDX-License-Identifier: GPL-3.0-or-later
//! Every power, from the moment that someone begins to use it to the moment when what it did is over.

use crate::fx_stage::{Stage, power};
use cotoroid_protocol::{
    ActionId, CastFailure, CoreEvent, EffectDuration, EffectEnd, EffectKind, SaveKind, SaveResult,
    Tick,
};
use cotoroid_siloxide::area::cast::Cast;
use siloxide::asset::EmitterShape;
use siloxide::prelude::*;
use siloxide::world::Particles3d;

type Checked = Result<(), BoxError>;

/// How long a power gathers here, in ticks.
const GATHERS: u64 = 30;

struct Use {
    name: &'static str,
    /// The one who holds a lightsaber uses it, and not the player.
    caster: usize,
    target: usize,
    action: u64,
}

fn begin(stage: &mut Stage, own: &Use) {
    let (caster, target) = (stage.id(own.caster), stage.id(own.target));
    let (spell, action) = (power(own.name), ActionId(own.action));
    stage.show(|now| CoreEvent::CastStarted {
        tick: now,
        action,
        caster,
        spell,
        target: Some(target),
        location: None,
        cost: 10,
        impact_tick: Tick(now.0 + GATHERS),
        end_tick: Tick(now.0 + 150),
        fake: false,
    });
}

fn land(stage: &mut Stage, own: &Use) {
    let (caster, target) = (stage.id(own.caster), stage.id(own.target));
    let (spell, action) = (power(own.name), ActionId(own.action));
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
}

/// Something of the power stays on its target.
fn last(stage: &mut Stage, own: &Use, kind: EffectKind) {
    let (caster, target) = (stage.id(own.caster), stage.id(own.target));
    let (spell, effect) = (power(own.name), own.action);
    stage.show(|now| CoreEvent::EffectApplied {
        tick: now,
        target,
        effect,
        kind,
        values: Vec::new(),
        creator: Some(caster),
        spell,
        duration: EffectDuration::Temporary,
        expires: Some(Tick(now.0 + 6000)),
    });
}

fn end(stage: &mut Stage, own: &Use, kind: EffectKind) {
    let target = stage.id(own.target);
    let effect = own.action;
    stage.show(|now| CoreEvent::EffectRemoved {
        tick: now,
        target,
        effect,
        kind,
        reason: EffectEnd::Expired,
    });
}

/// Use some powers one after the other, look at each, and see that nothing of them stays.
fn use_all(names: &[&'static str], on_self: bool, kind: Option<EffectKind>) -> Checked {
    let mut stage = Stage::new()?;
    let [player, other] = stage.pair();
    for (action, name) in (100..).zip(names) {
        let own = Use {
            name,
            caster: other,
            target: if on_self { other } else { player },
            action,
        };
        let shown = name.to_lowercase();
        begin(&mut stage, &own);
        stage.robot.pass(0.42)?;
        assert!(stage.effects().count()[0] > 0, "{name} does not gather");
        stage.picture(&format!("{shown}_0"))?;
        stage.robot.wait(0.08)?;
        land(&mut stage, &own);
        if let Some(kind) = kind {
            last(&mut stage, &own, kind);
        }
        stage.robot.wait(0.13)?;
        stage.picture(&format!("{shown}_1"))?;
        stage.robot.pass(0.45)?;
        stage.picture(&format!("{shown}_2"))?;
        if let Some(kind) = kind {
            stage.robot.pass(1.2)?;
            stage.picture(&format!("{shown}_3"))?;
            assert_eq!(stage.effects().powers.count()[1], 1, "{name} does not last");
            end(&mut stage, &own, kind);
        }
        stage.robot.wait(0.1)?;
        assert_eq!(stage.effects().powers.count()[1], 0, "{name} does not end");
        // Nobody looks at the rest, so it can go in larger steps.
        stage.robot.game().delta = 0.1;
        stage.robot.pass(if kind.is_some() { 2.0 } else { 3.4 })?;
        stage.robot.game().delta = 1.0 / 30.0;
        let [pieces, _] = stage.effects().count();
        assert_eq!(pieces, 0, "{name} leaves something");
    }
    Ok(())
}

#[test]
fn some_powers_throw_people_about() -> Checked {
    use_all(&["FORCE_PUSH", "FORCE_WAVE"], false, None)?;
    use_all(&["FORCE_WHIRLWIND"], false, Some(EffectKind::WhirlWind))
}

#[test]
fn some_powers_stop_people() -> Checked {
    use_all(&["STUN", "STASIS", "MASS_STASIS"], false, None)
}

#[test]
fn some_powers_harm_machines() -> Checked {
    use_all(
        &["DROID_STUN", "DROID_DISABLE", "DROID_DESTROY"],
        false,
        None,
    )
}

#[test]
fn some_powers_choke() -> Checked {
    let choke = Some(EffectKind::Choke);
    use_all(&["WOUND", "CHOKE", "KILL"], false, choke)
}

#[test]
fn some_powers_make_ill() -> Checked {
    use_all(&["SLOW"], false, Some(EffectKind::Slow))?;
    use_all(&["AFFLICTION", "PLAGUE"], false, Some(EffectKind::Poison))
}

#[test]
fn some_powers_draw_life_out() -> Checked {
    use_all(&["DRAIN_LIFE", "DEATH_FIELD"], false, None)
}

#[test]
fn some_powers_go_into_the_head() -> Checked {
    let names = ["FEAR", "HORROR", "INSANITY", "AFFECT_MIND", "DOMINATE"];
    use_all(&names, false, None)
}

#[test]
fn some_powers_heal() -> Checked {
    use_all(&["HEAL", "CURE"], true, None)
}

#[test]
fn some_powers_protect() -> Checked {
    let names = [
        "RESIST_COLD_HEAT_ENERGY",
        "RESIST_POISON_DISEASE_SONIC",
        "RESIST_FORCE",
        "FORCE_IMMUNITY",
        "FORCE_SHIELD",
        "FORCE_ARMOR",
    ];
    use_all(&names, true, Some(EffectKind::ForceShield))
}

#[test]
fn some_powers_quicken_body_and_mind() -> Checked {
    use_all(
        &["SPEED_BURST", "SPEED_MASTERY"],
        true,
        Some(EffectKind::Haste),
    )?;
    let minds = ["FORCE_MIND", "KNIGHT_MIND", "MIND_MASTERY"];
    use_all(&minds, true, Some(EffectKind::AttackIncrease))
}

#[test]
fn some_powers_take_powers_away() -> Checked {
    use_all(&["SUPRESS_FORCE", "FORCE_BREACH"], false, None)
}

#[test]
fn some_powers_are_lightning() -> Checked {
    use_all(&["SHOCK", "LIGHTNING", "FORCE_STORM"], false, None)
}

#[test]
fn a_thrown_blade_comes_back() -> Checked {
    use_all(&["LIGHT_SABER_THROW"], false, None)
}

#[test]
fn a_power_that_is_broken_off_does_nothing() -> Checked {
    let mut stage = Stage::new()?;
    let [player, other] = stage.pair();
    let own = Use {
        name: "FORCE_WAVE",
        caster: other,
        target: player,
        action: 5,
    };
    begin(&mut stage, &own);
    stage.robot.wait(0.2)?;
    assert_eq!(stage.effects().powers.count(), [1, 0]);
    let caster = stage.id(other);
    stage.show(|now| CoreEvent::CastFailed {
        tick: now,
        action: ActionId(5),
        caster,
        spell: power("FORCE_WAVE"),
        reason: CastFailure::TargetGone,
    });
    stage.robot.wait(0.2)?;
    assert_eq!(stage.effects().powers.count(), [0, 0]);
    stage.robot.pass(1.0)?;
    assert_eq!(stage.effects().count()[0], 0);
    Ok(())
}

#[test]
fn someone_who_withstands_it_is_not_held() -> Checked {
    let mut stage = Stage::new()?;
    let [player, other] = stage.pair();
    let own = Use {
        name: "STASIS",
        caster: other,
        target: player,
        action: 5,
    };
    begin(&mut stage, &own);
    stage.robot.pass(0.5)?;
    land(&mut stage, &own);
    let creature = stage.id(player);
    stage.show(|now| CoreEvent::SavingThrowRolled {
        tick: now,
        creature,
        save: SaveKind::Will,
        dc: 15,
        save_type: 0,
        roll: Some(18),
        bonus: 0,
        modifiers: Vec::new(),
        result: SaveResult::Succeeded,
    });
    stage.robot.wait(0.25)?;
    stage.picture("withstood")?;
    last(&mut stage, &own, EffectKind::Paralyze);
    stage.robot.wait(0.1)?;
    assert_eq!(stage.effects().powers.count(), [1, 0]);
    Ok(())
}

/// How many emitters there are of the drops that the poisoned condition lets fall.
fn poison_drops(tree: &mut Tree) -> usize {
    let is_it = |own: &&Particles3d| {
        matches!(
            own.particles.emitter.shape,
            EmitterShape::Box { extents } if extents == Vec3::new(0.2, 0.3, 0.15)
        )
    };
    let all = tree.iter::<Particles3d>().map(|(_, own)| own);
    all.filter(is_it).count()
}

#[test]
fn whoever_is_afflicted_looks_poisoned_as_well() -> Checked {
    let mut stage = Stage::new()?;
    let [player, other] = stage.pair();
    let worn = |stage: &mut Stage, name: &'static str, action| {
        let own = Use {
            name,
            caster: other,
            target: player,
            action,
        };
        begin(stage, &own);
        stage.robot.pass(0.5)?;
        land(stage, &own);
        last(stage, &own, EffectKind::AbilityDecrease);
        // What was only seen on the way is over by then.
        stage.robot.pass(2.5)?;
        stage.picture(&format!("{}_lasting", name.to_lowercase()))?;
        let skins = stage.effects().skins();
        let drops = poison_drops(stage.robot.tree());
        end(stage, &own, EffectKind::AbilityDecrease);
        stage.robot.pass(1.5)?;
        assert_eq!(stage.effects().skins(), 0, "{name} stays");
        Ok::<_, BoxError>((skins, drops))
    };
    let plague = worn(&mut stage, "PLAGUE", 200)?;
    let affliction = worn(&mut stage, "AFFLICTION", 201)?;
    assert_eq!((plague.0, affliction.0), (1, 2));
    // The drops are those of the condition: a box of them round the chest.
    assert_eq!((plague.1, affliction.1), (0, 1));
    Ok(())
}

#[test]
fn a_thrown_blade_is_not_in_the_hand_at_the_same_time() -> Checked {
    let mut stage = Stage::new()?;
    let [player, other] = stage.pair();
    let cast = stage.robot.tree().resource::<Cast>().ok_or("no cast")?;
    let weapon = cast.members[other].hands[0].as_ref();
    let weapon = weapon.map(|hand| hand.node).ok_or("nothing is held")?;
    let own = Use {
        name: "LIGHT_SABER_THROW",
        caster: other,
        target: player,
        action: 9,
    };
    begin(&mut stage, &own);
    stage.robot.pass(0.42)?;
    for _ in 0..4 {
        stage.robot.pass(0.03)?;
        assert!(!stage.robot.tree().visible(weapon), "two blades");
    }
    land(&mut stage, &own);
    stage.robot.wait(3.0)?;
    assert!(stage.robot.tree().visible(weapon), "the hand stays empty");
    Ok(())
}
