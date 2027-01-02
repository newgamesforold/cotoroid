// SPDX-License-Identifier: GPL-3.0-or-later
//! Shots and blows: the bolts on their way, what is seen where they land, and the damage over someone's head.

use std::collections::BTreeMap;
use std::rc::Rc;

use cotoroid_protocol::{
    ActionId, AttackEndReason, CoreEvent, DamageCause, EntityId, ReactionKind, WeaponSource,
};
use siloxide::asset::{Aabb, Ray, Transform};
use siloxide::prelude::*;

use super::bolts::{self, Flight, MISSED, Outcome, SPEED, USUAL, Volley};
use super::bursts::Sparks;
use super::content::{self, EmitterLook};
use super::kit::{Paint, Shape, Values};
use super::marks::Mark;
use super::numbers::{Kind, Numbers, ShowNumbers};
use super::palette::shown;
use super::scene::{Scene, TICKS, along, put};
use super::typed::{self, Element};
use crate::area::orbit::{DOOR, ROOM};

/// A bolt that nobody freed is gone after so many ticks.
const FORGOTTEN: f64 = 180.0;
/// How long one that a blade turned away flies on, in ticks, and how fast, in metres per second.
const TURNED: f64 = 16.0;
const TURNED_SPEED: f32 = 22.0;
/// So many bolts bring a light.
const LAMPS: usize = 4;
const MOST: usize = 160;
/// How `baseitems.2da` calls the ways to hold a blaster.
const RANGED_HOLDS: [u8; 4] = [5, 6, 7, 9];

/// Who shoots or strikes at whom, and with what.
#[derive(Debug, Clone)]
struct Attack {
    /// Attacks of scenes have none.
    action: Option<ActionId>,
    attacker: EntityId,
    target: EntityId,
    ranged: bool,
    round: u32,
    /// The models of its bolt and of the flash at the muzzle.
    bolt: Rc<str>,
    flash: Rc<str>,
}

#[derive(Debug, Clone)]
enum Due {
    Impact {
        attack: Attack,
        outcome: Outcome,
        returns: bool,
        /// When the shot leaves the barrel, or the blow lands. An attack that ends before has no impact.
        leaves: f64,
    },
    Number {
        target: EntityId,
        text: String,
        kind: Kind,
    },
    Damage {
        target: EntityId,
        element: Option<Element>,
    },
}

#[derive(Debug, Clone, Copy)]
enum Course {
    /// To its target, wherever that goes. It comes from the muzzle, or from a blade that sent it back.
    Aimed {
        blade: Option<Vec3>,
    },
    Free {
        from: Vec3,
        way: Vec3,
    },
}

/// What a bolt hits instead of its target.
#[derive(Debug, Clone, Copy)]
struct Wall {
    at: Vec3,
    normal: Vec3,
}

#[derive(Debug, Clone)]
struct Bolt {
    attack: Attack,
    flight: Flight,
    course: Course,
    shown: Option<Shown>,
}

/// A bolt that is in the picture.
#[derive(Debug, Clone, Copy)]
struct Shown {
    node: NodeId,
    from: Vec3,
    /// Where its target was last.
    to: Vec3,
    length: f32,
    color: Vec3,
    lit: bool,
    wall: Option<Wall>,
}

/// How many of each thing were shown, for tests and for whoever looks for what is missing.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Tally {
    pub bolts: usize,
    pub hits: usize,
    pub criticals: usize,
    pub misses: usize,
    pub parries: usize,
    pub walls: usize,
    pub numbers: usize,
    pub typed: usize,
}

#[derive(Debug, Default)]
pub struct Fights {
    due: Vec<(f64, Due)>,
    bolts: Vec<Bolt>,
    /// Hits that are still to do their damage, by whom they hit and when, and whether they are critical.
    criticals: Vec<(EntityId, u64, bool)>,
    numbers: Numbers,
    looks: BTreeMap<Rc<str>, EmitterLook>,
    pub tally: Tally,
}

impl Fights {
    /// The nodes are gone already.
    pub fn forget(&mut self) {
        self.due.clear();
        self.bolts.clear();
        self.criticals.clear();
        self.numbers.forget();
    }

    // ---- what the core says ----

    /// Take in what happened. All events of a frame are needed at once: an attack and how its target reacts are two.
    pub fn see(&mut self, scene: &mut Scene<'_>, events: &[CoreEvent]) {
        for event in events {
            match event {
                CoreEvent::AttackResolved { .. } => self.see_attack(scene, event, events),
                CoreEvent::CutsceneAttack {
                    tick,
                    attacker,
                    target,
                    result,
                    hit_tick,
                    shots,
                    roll_shot,
                    shot_hands,
                    ..
                } => {
                    let outcome = match result {
                        2 => Outcome::Critical,
                        1 | 3 => Outcome::Hit,
                        _ => Outcome::Miss,
                    };
                    // The event does not say with what. The attacker's own weapon is asked for.
                    let attack = Attack::new(scene, [*attacker, *target], -1, 1, false);
                    let ticks: Vec<u64> = shots.iter().map(|tick| tick.0).collect();
                    let volley = Volley {
                        start: tick.0 as f64,
                        hit: hit_tick.0 as f64,
                        outcome,
                        shots: &ticks,
                        roll: roll_shot.map(|shot| shot as usize),
                        hands: shot_hands,
                    };
                    self.begin(scene, attack, &volley, false);
                }
                // Whoever has killed the target still fires the rest of the burst.
                CoreEvent::AttackEnded {
                    tick,
                    action,
                    reason,
                    ..
                } if *reason != AttackEndReason::TargetDead => self.cut(*action, tick.0 as f64),
                CoreEvent::Damaged {
                    tick,
                    target,
                    cause,
                    damage_type,
                    applied,
                    ..
                } if *applied > 0 => {
                    let at = tick.0 as f64;
                    let hit =
                        |(who, when, _): &(EntityId, u64, bool)| (who, when) == (target, &tick.0);
                    let hit = self.criticals.iter().position(hit);
                    let critical = hit.is_some_and(|hit| self.criticals.swap_remove(hit).2);
                    let names = scene
                        .play
                        .stepper
                        .damage_type_names(i64::from(*damage_type));
                    let element = Element::first(&names);
                    let kind = match critical {
                        true => Kind::Critical,
                        false => Kind::Damage(element.map(Element::tint)),
                    };
                    let (target, text) = (*target, applied.to_string());
                    self.due.push((at, Due::Number { target, text, kind }));
                    // What works on someone without being of an element shows only that it did, and poison and the like has
                    // a look of its own.
                    let is_only_universal = names
                        .iter()
                        .all(|name| name.eq_ignore_ascii_case("universal"));
                    if element.is_some()
                        || matches!(cause, DamageCause::Effect | DamageCause::Cutscene)
                            && !is_only_universal
                    {
                        self.due.push((at, Due::Damage { target, element }));
                    }
                }
                CoreEvent::FeedbackText {
                    tick,
                    target,
                    strref,
                    duration_ticks,
                    ..
                } => {
                    if let Some(text) = scene.play.stepper.talk_text(*strref) {
                        let kind = Kind::Words(*duration_ticks as f32 / TICKS as f32);
                        let target = *target;
                        self.due
                            .push((tick.0 as f64, Due::Number { target, text, kind }));
                    }
                }
                _ => {}
            }
        }
    }

    fn see_attack(&mut self, scene: &mut Scene<'_>, event: &CoreEvent, events: &[CoreEvent]) {
        let CoreEvent::AttackResolved {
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
            shot_hands,
            bolt_returns,
            ..
        } = event
        else {
            return;
        };
        let (mut is_parried, mut looks_ranged) = (*bolt_returns, false);
        for event in events {
            if let CoreEvent::CombatRoundVisual {
                action: of,
                round: during,
                attacker_wield,
                attack_clip,
                reaction,
                ..
            } = event
                && (of, during) == (action, round)
            {
                looks_ranged = RANGED_HOLDS.contains(attacker_wield) || is_shot(attack_clip);
                is_parried |= reaction
                    .as_ref()
                    .is_some_and(|reaction| reaction.kind == ReactionKind::Parry);
            }
        }
        let outcome = match (hit, critical) {
            (true, true) => Outcome::Critical,
            (true, false) => Outcome::Hit,
            _ if is_parried => Outcome::Parry,
            _ => Outcome::Miss,
        };
        let item = match weapon {
            WeaponSource::Item { base_item } => i64::from(*base_item),
            _ => -1,
        };
        let mut attack = Attack::new(scene, [*attacker, *target], item, *round, looks_ranged);
        attack.action = Some(*action);
        let ticks: Vec<u64> = shots.iter().map(|tick| tick.0).collect();
        let volley = Volley {
            start: tick.0 as f64,
            hit: hit_tick.0 as f64,
            outcome,
            shots: &ticks,
            roll: roll_shot.map(|shot| shot as usize),
            hands: shot_hands,
        };
        self.begin(scene, attack, &volley, *bolt_returns);
    }

    /// An attack is over, as when the attacker dies. What has not left the barrel never will, and a blow that has not landed
    /// does not. Bolts on their way fly on.
    fn cut(&mut self, action: ActionId, at: f64) {
        self.bolts.retain(|bolt| {
            bolt.shown.is_some() || bolt.attack.action != Some(action) || bolt.flight.launch <= at
        });
        self.due.retain(|(_, due)| {
            !matches!(due, Due::Impact { attack, leaves, .. } if attack.action == Some(action) && *leaves > at)
        });
    }

    fn begin(&mut self, scene: &mut Scene<'_>, attack: Attack, volley: &Volley<'_>, returns: bool) {
        let outcome = volley.outcome;
        if matches!(outcome, Outcome::Hit | Outcome::Critical) {
            // Some never do any damage.
            if self.criticals.len() > 64 {
                self.criticals.clear();
            }
            self.criticals.push((
                attack.target,
                volley.hit as u64,
                outcome == Outcome::Critical,
            ));
        }
        let mut leaves = volley.hit;
        if attack.ranged
            && volley.hit > volley.start
            && let (Some(from), Some(to)) =
                (scene.index(attack.attacker), scene.index(attack.target))
        {
            let metres = scene.feet(from).distance(scene.feet(to));
            let flights = bolts::plan(volley, f64::from(metres), &mut scene.dice);
            let roll = volley.roll.and_then(|roll| volley.shots.get(roll));
            leaves = match (roll, flights.first()) {
                (Some(shot), _) => *shot as f64,
                (None, Some(flight)) if volley.shots.is_empty() => flight.launch,
                _ => leaves,
            };
            self.bolts.extend(flights.into_iter().map(|flight| Bolt {
                attack: attack.clone(),
                flight,
                course: Course::Aimed { blade: None },
                shown: None,
            }));
        }
        let due = Due::Impact {
            attack,
            outcome,
            returns,
            leaves,
        };
        self.due.push((volley.hit, due));
    }

    // ---- frame by frame ----

    pub fn advance(&mut self, scene: &mut Scene<'_>) {
        let now = scene.now;
        let (due, later) = std::mem::take(&mut self.due)
            .into_iter()
            .partition(|(at, _)| *at <= now);
        self.due = later;
        for (at, due) in due {
            match due {
                Due::Impact {
                    attack,
                    outcome,
                    returns,
                    ..
                } => self.land(scene, at, attack, outcome, returns),
                Due::Number { target, text, kind } => {
                    let shows = scene.tree.resource::<ShowNumbers>();
                    let is_wanted =
                        shows.is_none_or(|shows| shows.0) || matches!(kind, Kind::Words(_));
                    if is_wanted && let Some(target) = scene.index(target) {
                        self.numbers.show(scene, target, &text, kind);
                        self.tally.numbers += 1;
                    }
                }
                Due::Damage { target, element } => {
                    if let Some(target) = scene.index(target) {
                        let point = impact_point(scene, target, false);
                        typed::show(scene, element, point);
                        self.tally.typed += 1;
                    }
                }
            }
        }
        let mut bolts = std::mem::take(&mut self.bolts);
        bolts.retain_mut(|bolt| self.fly(scene, bolt));
        self.bolts = bolts;
    }

    /// Whether the bolt goes on.
    fn fly(&mut self, scene: &mut Scene<'_>, bolt: &mut Bolt) -> bool {
        let flight = bolt.flight;
        if scene.now < flight.launch {
            return true;
        }
        let is_over = scene.now >= flight.end || scene.now >= flight.launch + FORGOTTEN;
        if bolt.shown.is_none() && !is_over {
            bolt.shown = self.launch(scene, bolt);
        }
        let Some(shown) = &mut bolt.shown else {
            return false;
        };
        // One that meets a wall ends sooner than was planned.
        if is_over || scene.now >= bolt.flight.end {
            if let Some(wall) = shown.wall {
                strike_wall(scene, wall, shown.color);
                self.tally.walls += 1;
            }
            scene.tree.free(shown.node);
            return false;
        }
        let since = scene.now - flight.launch;
        let (head, way) = match bolt.course {
            Course::Aimed { .. } => {
                if let Some(target) = scene.index(bolt.attack.target) {
                    shown.to = end_point(scene, target, flight.outcome);
                }
                let way = shown.to + beside(flight) - shown.from;
                let share = since / (flight.arrive - flight.launch).max(1e-3);
                (shown.from + way * share as f32, way)
            }
            Course::Free { from, way } => (from + way * TURNED_SPEED * (since / TICKS) as f32, way),
        };
        let way = way.normalize_or(Vec3::NEG_Z);
        // Its tip is where it has got to.
        let place = along(head - way * shown.length * 0.5, way);
        put(scene.tree, shown.node, place);
        true
    }

    fn launch(&mut self, scene: &mut Scene<'_>, bolt: &mut Bolt) -> Option<Shown> {
        if self.bolts.len() + scene.begun() > MOST {
            return None;
        }
        let look = self.look(scene, &bolt.attack.bolt);
        let color = look.color.unwrap_or_else(|| shown(1.0, 0.18, 0.1));
        let (from, to, mut wall) = match bolt.course {
            Course::Free { from, way } => (from, from + way, None),
            Course::Aimed { blade } => {
                let attacker = scene.index(bolt.attack.attacker)?;
                let target = scene.index(bolt.attack.target)?;
                let to = end_point(scene, target, bolt.flight.outcome);
                let hand = (bolt.attack.round, bolt.flight.left);
                let from = blade.unwrap_or_else(|| muzzle_point(scene, attacker, hand, to));
                if blade.is_none() {
                    let flash = self.look(scene, &bolt.attack.flash);
                    flash_muzzle(scene, from, (to - from).normalize_or_zero(), color, &flash);
                }
                (from, to, None)
            }
        };
        if bolt.flight.outcome == Outcome::Miss
            && let Some((metres, met)) = find_wall(scene, from, to + beside(bolt.flight))
        {
            let way = to + beside(bolt.flight) - from;
            let flight = &mut bolt.flight;
            let when = (flight.arrive - flight.launch) * f64::from(metres / way.length().max(1e-3));
            flight.end = flight.end.min(flight.launch + when);
            wall = Some(met);
        }
        let lit = self.bolts_lit() < LAMPS;
        let (node, length) = bolt_mesh(scene, color, &look, lit)?;
        self.tally.bolts += 1;
        Some(Shown {
            node,
            from,
            to,
            length,
            color,
            lit,
            wall,
        })
    }

    fn bolts_lit(&self) -> usize {
        let lit = |bolt: &&Bolt| bolt.shown.is_some_and(|shown| shown.lit);
        self.bolts.iter().filter(lit).count()
    }

    fn look(&mut self, scene: &Scene<'_>, model: &Rc<str>) -> EmitterLook {
        if let Some(look) = self.looks.get(model) {
            return *look;
        }
        let file = scene.play.models.get(model.as_ref());
        let look = file
            .and_then(|file| content::look(file))
            .unwrap_or_default();
        self.looks.insert(Rc::clone(model), look);
        look
    }

    /// Show where a blow or a shot lands.
    fn land(
        &mut self,
        scene: &mut Scene<'_>,
        at: f64,
        attack: Attack,
        outcome: Outcome,
        returns: bool,
    ) {
        let Some(target) = scene.index(attack.target) else {
            return;
        };
        let point = impact_point(scene, target, attack.ranged);
        let attacker = scene.index(attack.attacker);
        let back = attacker.map_or(Vec3::ZERO, |attacker| {
            let way = scene.feet(attacker) - scene.feet(target);
            way.with_y(0.0).normalize_or_zero()
        });
        match outcome {
            Outcome::Hit => {
                let look = (shown(1.0, 0.8, 0.35), 0.8, 18.0);
                scene.burst(point, back, look, Some((Sparks::HIT, None)));
                self.tally.hits += 1;
            }
            Outcome::Critical => {
                let look = (shown(1.0, 0.35, 0.12), 1.4, 30.0);
                scene.burst(point, back, look, Some((Sparks::CRITICAL, None)));
                scene.burst(point, back, (shown(1.0, 0.95, 0.8), 0.9, 18.0), None);
                self.tally.criticals += 1;
            }
            Outcome::Parry => {
                let blade = deflect_point(scene, target);
                // The sparks go the way that the bolt glances off, or back from blade to blade.
                let away = if attack.ranged {
                    glance(scene, back)
                } else {
                    (back + Vec3::Y * 0.4).normalize_or(Vec3::Y)
                };
                let look = (shown(0.6, 0.95, 1.0), 0.9, 18.0);
                scene.burst(blade, back, look, Some((Sparks::DEFLECT, Some(away))));
                self.tally.parries += 1;
                if attack.ranged {
                    self.turn_away(
                        scene,
                        at,
                        attack,
                        (blade, away),
                        attacker.filter(|_| returns),
                    );
                }
            }
            Outcome::Miss => {
                let side = Vec3::new(back.z, 0.0, -back.x) * 0.35;
                let look = (shown(0.7, 0.85, 1.0), 0.4, 14.0);
                scene.burst(point + side, back, look, Some((Sparks::MISS, None)));
                let shows = scene.tree.resource::<ShowNumbers>();
                if shows.is_none_or(|shows| shows.0) {
                    self.numbers.show(scene, target, "Miss", Kind::Miss);
                }
                self.tally.misses += 1;
            }
        }
    }

    /// A blade meets a bolt. It goes off to a side, or back to who shot it.
    fn turn_away(
        &mut self,
        scene: &mut Scene<'_>,
        at: f64,
        attack: Attack,
        (blade, away): (Vec3, Vec3),
        shooter: Option<usize>,
    ) {
        let (attack, course, ticks) = if let Some(shooter) = shooter {
            let metres = blade.distance(impact_point(scene, shooter, true));
            let ticks = (f64::from(metres) / SPEED * TICKS).max(1.0);
            let back = Attack {
                attacker: attack.target,
                target: attack.attacker,
                ..attack
            };
            (back, Course::Aimed { blade: Some(blade) }, ticks)
        } else {
            let free = Course::Free {
                from: blade,
                way: away,
            };
            (attack, free, TURNED)
        };
        self.bolts.push(Bolt {
            attack,
            flight: Flight {
                launch: at,
                arrive: at + ticks,
                end: at + ticks,
                outcome: Outcome::Hit,
                beside: [0.0; 2],
                left: None,
                second: true,
            },
            course,
            shown: None,
        });
    }

    #[must_use]
    pub fn bolts_flying(&self) -> usize {
        self.bolts
            .iter()
            .filter(|bolt| bolt.shown.is_some())
            .count()
    }
}

impl Attack {
    fn new(
        scene: &Scene<'_>,
        [attacker, target]: [EntityId; 2],
        item: i64,
        round: u32,
        looks_ranged: bool,
    ) -> Self {
        let slot = |id: EntityId| i64::from(id.index);
        let stepper = &scene.play.stepper;
        let info = stepper.combat_fx(item, slot(attacker), slot(target));
        Self {
            action: None,
            attacker,
            target,
            ranged: info.ranged || looks_ranged,
            round,
            bolt: info.projectile_model.to_lowercase().into(),
            flash: info.muzzle_flash_model.to_lowercase().into(),
        }
    }
}

/// Clips of shots are called `b` and the way the weapon is held.
fn is_shot(clip: &str) -> bool {
    let clip = clip.as_bytes();
    clip.first() == Some(&b'b') && clip.get(1).is_some_and(u8::is_ascii_digit)
}

fn beside(flight: Flight) -> Vec3 {
    Vec3::new(flight.beside[0], flight.beside[1], 0.0)
}

// ---- places on a body ----

/// Where a hit lands.
pub fn impact_point(scene: &mut Scene<'_>, target: usize, ranged: bool) -> Vec3 {
    let hooks: &[&str] = if ranged {
        &["impact_bolt", "impact"]
    } else {
        &["impact"]
    };
    scene
        .hook(target, hooks)
        .unwrap_or_else(|| scene.chest(target))
}

fn end_point(scene: &mut Scene<'_>, target: usize, outcome: Outcome) -> Vec3 {
    if outcome == Outcome::Parry {
        deflect_point(scene, target)
    } else {
        impact_point(scene, target, true)
    }
}

/// Where a blade meets a bolt or another blade.
fn deflect_point(scene: &mut Scene<'_>, target: usize) -> Vec3 {
    if let Some(hook) = scene.hook(target, &["deflecthook", "lightsaberhook"]) {
        return hook;
    }
    if let Some(weapon) = weapon(scene, target, 0) {
        return scene.tree.global_transform(weapon).translation.into();
    }
    scene
        .hook(target, &["rhand"])
        .unwrap_or_else(|| scene.chest(target) + Vec3::X * 0.25)
}

fn weapon(scene: &Scene<'_>, index: usize, hand: usize) -> Option<NodeId> {
    let part = scene.member(index)?.hands[hand].as_ref()?;
    Some(part.node)
}

/// Where a shot leaves its weapon. Without a word on the hand, those with two take turns.
fn muzzle_point(
    scene: &mut Scene<'_>,
    index: usize,
    (round, left): (u32, Option<bool>),
    toward: Vec3,
) -> Vec3 {
    let hand = match left {
        Some(left) => usize::from(left),
        None => usize::from(round % 2 == 0 && weapon(scene, index, 1).is_some()),
    };
    let held = scene
        .cast
        .members
        .get(index)
        .and_then(|member| member.hands[hand].clone());
    if let Some(barrel) = held
        .as_ref()
        .and_then(|held| held.bone(scene.tree, "bullethook"))
    {
        return scene.tree.global_transform(barrel).translation.into();
    }
    // Droids and turrets shoot from their body.
    let barrels: &[&str] = if left == Some(true) {
        &["lbullet", "rbullet"]
    } else {
        &["rbullet"]
    };
    if let Some(barrel) = scene.hook(index, barrels) {
        return barrel;
    }
    let grip = match held {
        Some(held) => scene.tree.global_transform(held.node).translation.into(),
        None => scene
            .hook(index, &["rhand"])
            .unwrap_or_else(|| scene.chest(index)),
    };
    let way = (toward - grip).with_y(0.0).normalize_or_zero();
    grip + way * 0.45 + Vec3::Y * 0.05
}

/// The way a bolt glances off a blade.
fn glance(scene: &mut Scene<'_>, back: Vec3) -> Vec3 {
    let side = Vec3::new(back.z, 0.0, -back.x).normalize_or(Vec3::X);
    let side = side * scene.dice.sign() * scene.dice.between(0.6, 1.0);
    let up = scene.dice.between(0.4, 0.9);
    (back * 0.5 + side + Vec3::Y * up).normalize_or(Vec3::Y)
}

// ---- what is seen ----

/// The wall or the closed door in the way of a bolt that misses, and how far off it is.
fn find_wall(scene: &Scene<'_>, from: Vec3, to: Vec3) -> Option<(f32, Wall)> {
    let way = to - from;
    let metres = way.length();
    if metres < 0.01 {
        return None;
    }
    let ray = Ray::new(from, way / metres);
    let reach = metres + MISSED as f32;
    let met = scene.tree.cast_ray(scene.root, &ray, reach, ROOM | DOOR)?;
    let wall = Wall {
        at: met.point,
        normal: met.hit.normal,
    };
    Some((met.hit.distance, wall))
}

fn strike_wall(scene: &mut Scene<'_>, wall: Wall, color: Vec3) {
    let at = wall.at + wall.normal * 0.06;
    scene.star(
        at,
        0.45,
        color.lerp(Vec3::ONE, 0.3),
        2.6,
        8.0 / TICKS as f32,
    );
    let sparks = color.lerp(shown(1.0, 0.8, 0.4), 0.5);
    scene.sparks(Sparks::WALL, at, wall.normal, sparks);
    scene.mark(Mark::scorch(0.5, 0.0), wall.at, wall.normal);
    // A force field that the shot struck ripples where it was hit.
    scene.strike_field(wall.at);
}

fn flash_muzzle(scene: &mut Scene<'_>, at: Vec3, way: Vec3, color: Vec3, look: &EmitterLook) {
    let warm = color.lerp(shown(1.0, 0.85, 0.6), 0.35);
    scene.flash_light(at, warm, 3.0, 6.0, 0.12);
    let size = if look.width > 0.0 {
        look.width.clamp(0.25, 0.7)
    } else {
        0.45
    };
    let tint = look.color.unwrap_or(warm);
    scene.star(at, size * 2.0, tint, 3.0, 10.0 / TICKS as f32);
    scene.wisps(at, way);
}

/// A bolt along -Z, and how long it is.
fn bolt_mesh(
    scene: &mut Scene<'_>,
    color: Vec3,
    look: &EmitterLook,
    lit: bool,
) -> Option<(NodeId, f32)> {
    let [width, blur] = USUAL;
    let width = if look.width > 0.0 { look.width } else { width };
    let square = if look.length > 0.0 {
        look.length
    } else {
        bolts::square_length(width, blur, true)
    };
    let profile = look.profile.unwrap_or_default();
    let [core, edge, length] = bolts::sizes(width, square, profile);
    // The picture of the original glows beyond its bar. The mesh is a little wider to look as large.
    let core = core * 1.8;
    let halo = (edge * 2.4 / core).max(1.5);
    let node = scene.tree.spawn_3d(scene.root, "bolt", Transform::IDENTITY);
    let a = [length, core, scene.dice.below(5) as f32, halo];
    let reach = Vec3::new(core * halo, core * halo, length * 0.5);
    for paint in [Paint::Bolt, Paint::BoltGlow] {
        let mut instance = scene.kit.instance(scene.tree, Shape::Ball, paint)?;
        instance.bounds = Some(Aabb {
            min: -reach,
            max: reach,
        });
        let part = scene.tree.spawn_3d(node, "part", Transform::IDENTITY);
        let mut mesh = Mesh3d::new(instance.mesh, instance.material);
        mesh.instance = instance;
        scene.tree.insert(part, mesh);
        Values::new(color, a).put(scene.tree, part);
    }
    if lit {
        scene.lamp(node, Vec3::ZERO, color, 0.25, 2.0);
    }
    Some((node, length))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_clip_says_whether_it_is_a_shot() {
        assert!(is_shot("b5a1") && is_shot("b7r3"));
        assert!(!is_shot("c2a1") && !is_shot("bow") && !is_shot(""));
    }
}
