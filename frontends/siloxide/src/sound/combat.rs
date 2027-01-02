// SPDX-License-Identifier: GPL-3.0-or-later
//! Blades, shots and what they hit. The core says ahead when each blow falls; tables of the game say what it sounds like. The rules
//! are those of `frontends/godot/scripts/combat_sound.gd` and of the cues in `combat_fx.gd`.

use cotoroid_frontend::combat_fx::FxInfo;
use cotoroid_protocol::{
    ActionId, AttackEndReason, CoreEvent, EntityId, ReactionKind, Tick, WeaponSource,
};
use siloxide::prelude::*;

use super::desk::{Desk, Kind, Way};
use crate::area::cast::Cast;
use crate::play::Play;

const TICKS: f32 = 60.0;
/// How long before it hits a blade is heard in the air, in ticks.
const SWING: f64 = 12.0;
/// How fast a bolt flies in metres a second, and how long it can take, in ticks.
const BOLT_SPEED: f32 = 42.0;
const FLIGHT: std::ops::RangeInclusive<f32> = 2.0..=60.0;
/// The kinds of fighting that are done from afar.
const FROM_AFAR: [u8; 4] = [5, 6, 7, 9];
const NEAR: f32 = 10.0;
const FAR: f32 = 40.0;
const CHEST: f32 = 1.0;

/// What is heard of a blow.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cue {
    Shot = 1,
    Swing = 2,
    Hit = 3,
    Critical = 4,
    Parry = 5,
    Miss = 6,
}

/// One blow, so that it sounds the same whenever it is seen again.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Blow {
    pub action: u64,
    pub round: u32,
    pub hit: u64,
}

impl Blow {
    /// A number that is spread well over blows and cues.
    fn number(self, cue: Cue) -> i64 {
        let times = |value: u64, by: i64| (value as i64).wrapping_mul(by);
        let mixed = times(self.action, 73_856_093)
            ^ times(self.round.into(), 19_349_663)
            ^ times(self.hit, 83_492_791)
            ^ times(cue as u64, 2_654_435_761);
        (mixed ^ (mixed >> 15)) & 0x7fff_ffff
    }
}

/// The name of the sound of a cue, or nothing if the tables have none for it.
#[must_use]
pub fn sound_of(cue: Cue, from_afar: bool, fx: &FxInfo, blow: Blow) -> &str {
    let lists: &[&Vec<String>] = match (cue, from_afar) {
        (Cue::Shot, _) => &[&fx.shot_sounds],
        (Cue::Swing, _) => &[
            &fx.swing_sounds,
            &fx.swing_short_sounds,
            &fx.swing_long_sounds,
        ],
        (Cue::Hit, true) => &[&fx.impact_sounds, &fx.hit_sounds],
        (Cue::Hit, false) => &[&fx.hit_sounds],
        (Cue::Critical, true) => &[&fx.impact_sounds],
        (Cue::Critical, false) => &[&fx.critical_sounds, &fx.hit_sounds],
        // A blade that meets a bolt.
        (Cue::Parry, true) => &[&fx.defender_parry_sounds, &fx.defender_clash_sounds],
        (Cue::Parry, false) => &[&fx.parry_sounds, &fx.clash_sounds],
        (Cue::Miss, _) => &[&fx.miss_sounds],
    };
    let list = lists.iter().find(|list| !list.is_empty());
    list.map_or("", |list| &list[blow.number(cue) as usize % list.len()])
}

/// Something that is going to be heard.
#[derive(Debug)]
struct Awaited {
    /// The tick, which can be between two.
    at: f64,
    /// When the blow or the shot that makes it can no longer be stopped.
    leaves: f64,
    /// Attacks of scenes have none.
    action: Option<ActionId>,
    whose: EntityId,
    cue: Cue,
    name: String,
}

/// The sounds of fights.
#[derive(Debug, Default)]
pub struct Fights {
    awaited: Vec<Awaited>,
    now: f64,
}

/// What an attack and one of a scene have in common.
struct Attack<'a> {
    action: Option<ActionId>,
    start: Tick,
    hit: Tick,
    attacker: EntityId,
    target: EntityId,
    shots: &'a [Tick],
    /// The shot that the dice were rolled for.
    roll: Option<usize>,
    from_afar: bool,
    result: Cue,
    fx: FxInfo,
    blow: Blow,
}

impl Fights {
    pub fn end(&mut self) {
        self.awaited.clear();
        self.now = 0.0;
    }

    /// Hear of what is going to happen.
    pub fn hear(&mut self, play: &Play, events: &[CoreEvent]) {
        for event in events {
            match event {
                CoreEvent::AttackResolved {
                    tick,
                    action,
                    attacker,
                    target,
                    round,
                    hit,
                    critical,
                    weapon,
                    hit_tick,
                    shots,
                    roll_shot,
                    bolt_returns,
                    ..
                } => {
                    let base = match weapon {
                        WeaponSource::Item { base_item } => i64::from(*base_item),
                        _ => -1,
                    };
                    let fx = effects(play, base, *attacker, *target);
                    let look = events.iter().find_map(|event| match event {
                        CoreEvent::CombatRoundVisual {
                            action: whose,
                            round: which,
                            attacker_wield,
                            attack_clip,
                            reaction,
                            ..
                        } if whose == action && which == round => {
                            let parries = reaction
                                .as_ref()
                                .is_some_and(|own| own.kind == ReactionKind::Parry);
                            let from_afar =
                                FROM_AFAR.contains(attacker_wield) || is_shooting(attack_clip);
                            Some((from_afar, parries))
                        }
                        _ => None,
                    });
                    let (looks_afar, parries) = look.unwrap_or_default();
                    let result = match (hit, critical) {
                        (true, true) => Cue::Critical,
                        (true, false) => Cue::Hit,
                        (false, _) if parries || *bolt_returns => Cue::Parry,
                        (false, _) => Cue::Miss,
                    };
                    self.expect(
                        play,
                        &Attack {
                            action: Some(*action),
                            start: *tick,
                            hit: *hit_tick,
                            attacker: *attacker,
                            target: *target,
                            shots,
                            roll: roll_shot.map(|shot| shot as usize),
                            from_afar: fx.ranged || looks_afar,
                            result,
                            fx,
                            blow: Blow {
                                action: action.0,
                                round: *round,
                                hit: hit_tick.0,
                            },
                        },
                    );
                }
                CoreEvent::CutsceneAttack {
                    tick,
                    attacker,
                    target,
                    result,
                    hit_tick,
                    shots,
                    ..
                } => {
                    let fx = effects(play, -1, *attacker, *target);
                    // What a blade does in a scene is heard from the scene itself.
                    if !fx.ranged {
                        continue;
                    }
                    let result = match result {
                        2 => Cue::Critical,
                        1 | 3 => Cue::Hit,
                        _ => Cue::Miss,
                    };
                    let blow = Blow {
                        action: 0,
                        round: 1,
                        hit: hit_tick.0,
                    };
                    let attack = Attack {
                        action: None,
                        start: *tick,
                        hit: *hit_tick,
                        attacker: *attacker,
                        target: *target,
                        shots,
                        roll: None,
                        from_afar: true,
                        result,
                        fx,
                        blow,
                    };
                    self.expect(play, &attack);
                }
                // As in the picture: what has not left the barrel is not heard, unless the target's death ended the attack.
                CoreEvent::AttackEnded {
                    tick,
                    action,
                    reason,
                    ..
                } if *reason != AttackEndReason::TargetDead => self.cut(*action, tick.0 as f64),
                _ => {}
            }
        }
    }

    fn cut(&mut self, action: ActionId, at: f64) {
        self.awaited
            .retain(|own| own.action != Some(action) || own.leaves <= at);
    }

    fn expect(&mut self, play: &Play, attack: &Attack<'_>) {
        let (start, hit) = (attack.start.0 as f64, attack.hit.0 as f64);
        let mut add = |at: f64, leaves: f64, whose: EntityId, cue: Cue| {
            let name = sound_of(cue, attack.from_afar, &attack.fx, attack.blow);
            if !name.is_empty() {
                self.awaited.push(Awaited {
                    at,
                    leaves,
                    action: attack.action,
                    whose,
                    cue,
                    name: name.to_owned(),
                });
            }
        };
        let mut leaves = hit;
        if !attack.from_afar {
            let swing = (hit - SWING).max(start);
            add(swing, swing, attack.attacker, Cue::Swing);
        } else if hit > start {
            for shot in attack.shots {
                let shot = (shot.0 as f64).max(start);
                add(shot, shot, attack.attacker, Cue::Shot);
            }
            if let Some(shot) = attack.roll.and_then(|roll| attack.shots.get(roll)) {
                leaves = shot.0 as f64;
            }
            let place = |who| Some(play.position(play.stepper.index_of(who)?));
            if attack.shots.is_empty()
                && let (Some(from), Some(to)) = (place(attack.attacker), place(attack.target))
            {
                let flight = from.distance(to) / BOLT_SPEED * TICKS;
                let flight = flight.clamp(*FLIGHT.start(), *FLIGHT.end());
                leaves = (hit - f64::from(flight)).max(start);
                add(leaves, leaves, attack.attacker, Cue::Shot);
            }
        }
        add(hit, leaves, attack.target, attack.result);
    }

    /// Play what is due.
    pub fn update(&mut self, tree: &mut Tree, desk: &mut Desk, play: &mut Play) {
        if play.stepper.clock_is_held() {
            return;
        }
        let shown = play.stepper.tick().0 as f64 - 1.0 + play.stepper.alpha();
        if shown < self.now - 2.0 {
            // Another game, which does not know of this fight.
            self.awaited.clear();
            self.now = shown;
        }
        self.now = self.now.max(shown);
        let now = self.now;
        let due: Vec<Awaited> = self.awaited.extract_if(.., |own| own.at <= now).collect();
        for own in due {
            if let Some(place) = place_of(tree, play, own.whose, own.cue) {
                desk.play(play, Kind::Effects, &own.name, Way::at(place, NEAR, FAR));
            }
        }
    }
}

fn effects(play: &Play, base_item: i64, attacker: EntityId, target: EntityId) -> FxInfo {
    play.stepper
        .combat_fx(base_item, attacker.index.into(), target.index.into())
}

/// Clips of someone who shoots are called `b` and a number.
fn is_shooting(clip: &str) -> bool {
    let mut letters = clip.chars();
    letters.next() == Some('b') && letters.next().is_some_and(|next| next.is_ascii_digit())
}

/// Where a cue is heard: at the chest of whoever strikes, or where the other one is hit.
fn place_of(tree: &mut Tree, play: &Play, whose: EntityId, cue: Cue) -> Option<Vec3> {
    let index = play.stepper.index_of(whose)?;
    let chest = play.position(index) + Vec3::Y * CHEST;
    if matches!(cue, Cue::Swing | Cue::Shot) {
        return Some(chest);
    }
    let body = tree.resource::<Cast>()?.find(whose)?.body.clone();
    let hook = body.and_then(|body| body.bone(tree, "impact"));
    Some(hook.map_or(chest, |hook| tree.global_transform(hook).translation.into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| (*name).to_owned()).collect()
    }

    #[test]
    fn each_cue_has_its_own_lists() {
        let fx = FxInfo {
            impact_sounds: names(&["bolt"]),
            hit_sounds: names(&["blade"]),
            defender_clash_sounds: names(&["back"]),
            ..FxInfo::default()
        };
        let blow = Blow::default();
        assert_eq!(sound_of(Cue::Hit, true, &fx, blow), "bolt");
        assert_eq!(sound_of(Cue::Hit, false, &fx, blow), "blade");
        assert_eq!(sound_of(Cue::Critical, false, &fx, blow), "blade");
        assert_eq!(sound_of(Cue::Parry, true, &fx, blow), "back");
        assert_eq!(sound_of(Cue::Parry, false, &fx, blow), "");
        assert_eq!(sound_of(Cue::Miss, false, &fx, blow), "");
    }

    #[test]
    fn a_blow_always_sounds_the_same_and_blows_differ() {
        let fx = FxInfo {
            hit_sounds: names(&["a", "b", "c"]),
            ..FxInfo::default()
        };
        let heard = |round| {
            let blow = Blow {
                action: 5,
                round,
                hit: 900 + u64::from(round) * 180,
            };
            sound_of(Cue::Hit, false, &fx, blow).to_owned()
        };
        let all: Vec<String> = (1..12).map(heard).collect();
        assert_eq!(all, (1..12).map(heard).collect::<Vec<_>>());
        for name in ["a", "b", "c"] {
            assert!(all.iter().any(|own| own == name), "{name} in {all:?}");
        }
    }

    #[test]
    fn what_has_not_left_the_barrel_is_not_heard_once_the_attack_is_over() {
        let whose = EntityId {
            index: 1,
            generation: 0,
        };
        let sound = |action: Option<u64>, leaves: f64, cue| Awaited {
            at: 130.0,
            leaves,
            action: action.map(ActionId),
            whose,
            cue,
            name: String::new(),
        };
        let mut fights = Fights {
            awaited: vec![
                sound(Some(7), 110.0, Cue::Hit),
                sound(Some(7), 130.0, Cue::Shot),
                sound(Some(8), 130.0, Cue::Shot),
                sound(None, 130.0, Cue::Shot),
            ],
            now: 0.0,
        };
        fights.cut(ActionId(7), 120.0);
        let left: Vec<_> = fights
            .awaited
            .iter()
            .map(|own| (own.action, own.leaves))
            .collect();
        let others = [(Some(ActionId(8)), 130.0), (None, 130.0)];
        assert_eq!(left, [&[(Some(ActionId(7)), 110.0)][..], &others].concat());
    }

    #[test]
    fn a_shot_is_told_by_its_clip() {
        assert!(is_shooting("b5a1") && !is_shooting("bow") && !is_shooting("g8a1"));
    }
}
