// SPDX-License-Identifier: GPL-3.0-or-later
//! What is seen of shots and blows.

use crate::fx_stage::Stage;
use cotoroid_protocol::{ActionId, AttackEndReason, CoreEvent, DamageCause, Tick, WeaponSource};
use siloxide::prelude::*;

type Checked = Result<(), BoxError>;

struct Shot {
    hit: bool,
    critical: bool,
    returns: bool,
    ranged: bool,
}

const HIT: Shot = Shot {
    hit: true,
    critical: false,
    returns: false,
    ranged: true,
};

/// The other one attacks the player, and the damage lands in half a second.
fn attack(stage: &mut Stage, shot: &Shot) {
    let [player, other] = stage.pair();
    let (target, attacker) = (stage.id(player), stage.id(other));
    stage.show(|now| CoreEvent::CombatRoundVisual {
        tick: now,
        action: ActionId(7),
        attacker,
        target,
        round: 1,
        attacker_wield: if shot.ranged { 5 } else { 2 },
        defender_wield: 2,
        attack_clip: if shot.ranged { "b5a1" } else { "c2a1" }.to_owned(),
        attack_ticks: 90,
        hit_tick: Tick(now.0 + 30),
        reaction: None,
        skipped_reaction_reason: None,
        paired: false,
    });
    stage.show(|now| CoreEvent::AttackResolved {
        tick: now,
        action: ActionId(7),
        attacker,
        target,
        round: 1,
        roll: 15,
        bonus: 0,
        bonus_modifiers: Vec::new(),
        defence: 10,
        defence_modifiers: Vec::new(),
        hit: shot.hit,
        threat: shot.critical,
        confirm_roll: None,
        critical: shot.critical,
        damage: None,
        weapon: WeaponSource::Unarmed,
        hit_tick: Tick(now.0 + 30),
        round_end: Tick(now.0 + 90),
        shots: Vec::new(),
        roll_shot: None,
        shot_hands: Vec::new(),
        attack: 0,
        off_hand: false,
        mode: None,
        bolt_returns: shot.returns,
    });
    if shot.hit {
        stage.show(|now| CoreEvent::Damaged {
            tick: Tick(now.0 + 30),
            target,
            source: Some(attacker),
            cause: DamageCause::Attack(ActionId(7)),
            amount: 12,
            damage_type: 0,
            applied: 12,
            prevented: None,
            hit_points: 5,
        });
    }
}

#[test]
fn a_shot_flies_hits_and_is_over() -> Checked {
    let mut stage = Stage::new()?;
    attack(&mut stage, &HIT);
    let mut frames = 0;
    while stage.effects().fights.bolts_flying() == 0 {
        frames += 1;
        assert!(frames < 16, "nothing flies");
        stage.robot.wait(0.03)?;
    }
    stage.picture("bolt")?;
    // The second one flies a little later.
    stage.robot.pass(0.58 - 0.03 * frames as f32)?;
    stage.picture("hit")?;
    let tally = stage.effects().fights.tally;
    assert_eq!((tally.bolts, tally.hits, tally.numbers), (2, 1, 1));
    stage.robot.pass(1.5)?;
    assert_eq!(stage.effects().fights.bolts_flying(), 0);
    assert_eq!(stage.effects().count(), [0, 0]);
    Ok(())
}

#[test]
fn a_shot_that_misses_marks_the_wall() -> Checked {
    let mut stage = Stage::new()?;
    attack(&mut stage, &Shot { hit: false, ..HIT });
    stage.robot.pass(0.8)?;
    stage.picture("miss")?;
    let tally = stage.effects().fights.tally;
    assert_eq!((tally.misses, tally.hits), (1, 0));
    Ok(())
}

#[test]
fn a_blade_sends_a_bolt_back() -> Checked {
    let mut stage = Stage::new()?;
    let returned = Shot {
        hit: false,
        returns: true,
        ..HIT
    };
    attack(&mut stage, &returned);
    stage.robot.pass(0.53)?;
    stage.picture("returned")?;
    let tally = stage.effects().fights.tally;
    assert_eq!((tally.parries, tally.misses), (1, 0));
    stage.robot.pass(0.5)?;
    assert_eq!(stage.effects().fights.tally.bolts, 2);
    Ok(())
}

#[test]
fn a_critical_blow_has_no_bolt() -> Checked {
    let mut stage = Stage::new()?;
    let blow = Shot {
        critical: true,
        ranged: false,
        ..HIT
    };
    attack(&mut stage, &blow);
    stage.robot.pass(0.56)?;
    stage.picture("critical")?;
    let tally = stage.effects().fights.tally;
    assert_eq!((tally.bolts, tally.criticals, tally.numbers), (0, 1, 1));
    Ok(())
}

/// The attack is over, for this reason.
fn end(stage: &mut Stage, reason: AttackEndReason) {
    let [player, other] = stage.pair();
    let (target, actor) = (stage.id(player), stage.id(other));
    stage.show(|now| CoreEvent::AttackEnded {
        tick: now,
        action: ActionId(7),
        actor,
        target,
        rounds: 1,
        reason,
    });
}

#[test]
fn the_dead_do_not_shoot() -> Checked {
    for ranged in [true, false] {
        let mut stage = Stage::new()?;
        attack(
            &mut stage,
            &Shot {
                hit: false,
                ranged,
                ..HIT
            },
        );
        end(&mut stage, AttackEndReason::ActorDead);
        stage.robot.pass(1.0)?;
        let tally = stage.effects().fights.tally;
        assert_eq!((tally.bolts, tally.misses), (0, 0), "ranged: {ranged}");
    }
    Ok(())
}

#[test]
fn a_bolt_in_the_air_outlives_who_shot_it() -> Checked {
    let mut stage = Stage::new()?;
    attack(&mut stage, &HIT);
    let mut frames = 0;
    while stage.effects().fights.bolts_flying() == 0 {
        frames += 1;
        assert!(frames < 16, "nothing flies");
        stage.robot.wait(0.03)?;
    }
    end(&mut stage, AttackEndReason::ActorDead);
    stage.robot.pass(1.0)?;
    let tally = stage.effects().fights.tally;
    assert!(tally.bolts >= 1);
    assert_eq!(tally.hits, 1);
    Ok(())
}

#[test]
fn a_burst_goes_on_after_it_has_killed() -> Checked {
    let mut stage = Stage::new()?;
    attack(&mut stage, &HIT);
    end(&mut stage, AttackEndReason::TargetDead);
    stage.robot.pass(1.0)?;
    assert_eq!(stage.effects().fights.tally.bolts, 2);
    Ok(())
}
