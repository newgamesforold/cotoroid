// SPDX-License-Identifier: GPL-3.0-or-later
//! What people and beasts shout and say by themselves: when they fight, when they are hurt, and when the player calls them. The rules
//! are those of `frontends/godot/scripts/creature_voice.gd`.

use std::collections::{BTreeMap, BTreeSet};

use cotoroid_frontend::voice_sets::{self, CHANNEL_RADII, PriorityGroup, VoiceSet};
use cotoroid_protocol::{
    ActionId, CoreEvent, EffectKind, EntityId, EntityKind, LeaderCause, SkillEffect, UnlockMethod,
};
use siloxide::asset::Transform;
use siloxide::audio::{Attenuation, HeardFrom, Voice};
use siloxide::prelude::*;
use siloxide::world::Screen3d;

use super::desk::{Chance, Desk, HERE, Kind, Way};
use crate::area::cast::Cast;
use crate::play::Play;

const BATTLE_CRY: &[&str] = &[
    "battle_cry_1",
    "battle_cry_2",
    "battle_cry_3",
    "battle_cry_4",
    "battle_cry_5",
    "battle_cry_6",
];
const SELECT: &[&str] = &["select_1", "select_2", "select_3"];
const ATTACK: &[&str] = &["attack_grunt_1", "attack_grunt_2", "attack_grunt_3"];
const PAIN: &[&str] = &["pain_grunt_1", "pain_grunt_2"];
const LOW_HEALTH: &[&str] = &["low_health"];
/// Someone who falls below one part in so many of their health says so.
const LOW: i32 = 4;
/// How many of a kind speak at once if no table says.
const MANY: u32 = 3;
/// How far the mouth is above the ground.
const MOUTH: f32 = 1.7;

/// Why someone speaks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Why {
    BattleCry,
    Attack,
    Critical,
    Pain,
    LowHealth,
    Select,
    Unlock,
    Stealth,
    Mine,
    Poisoned,
    Dead,
}

impl Why {
    /// How long it takes until the same one says something of this kind again, in seconds.
    fn pause(self) -> f64 {
        match self {
            Self::BattleCry | Self::LowHealth => 10.0,
            Self::Attack | Self::Critical | Self::Pain => 1.5,
            Self::Select => 0.6,
            Self::Unlock | Self::Mine => 1.0,
            Self::Stealth => 3.0,
            Self::Poisoned => 4.0,
            Self::Dead => 0.0,
        }
    }

    /// Whether it is left out when many others speak.
    fn can_wait(self) -> bool {
        !matches!(self, Self::Select | Self::Unlock | Self::Mine | Self::Dead)
    }
}

/// Someone's voice.
#[derive(Debug)]
struct Own {
    lines: VoiceSet,
    size: Option<i32>,
}

/// What is being said.
#[derive(Debug)]
struct Said {
    voice: Voice,
    channel: &'static str,
    /// Who says it. `None` for what is said into the player's ear.
    from: Option<EntityId>,
}

#[derive(Debug)]
pub struct Cries {
    /// Where the leader's ears are. A cry is as loud as it is there, though it comes from the side where the camera sees it.
    ear: NodeId,
    chance: Chance,
    groups: BTreeMap<String, PriorityGroup>,
    voices: BTreeMap<EntityId, Own>,
    said: Vec<Said>,
    /// When someone last said something of a kind.
    last: BTreeMap<(EntityId, Why), f64>,
    /// Who has begun to fight.
    fighting: BTreeMap<EntityId, ActionId>,
    /// Seconds since the module began.
    now: f64,
}

/// Whether a blow has taken someone below the health at which they say so.
fn is_low_now(left: i32, lost: i32, most: i32) -> bool {
    most > 0 && left * LOW < most && (left + lost) * LOW >= most
}

impl Cries {
    /// For everyone in the area. What this needs in the scene is put under `parent`.
    pub fn new(tree: &mut Tree, parent: NodeId) -> Self {
        Self {
            ear: tree.spawn_3d(parent, "ear", Transform::default()),
            chance: Chance::new(0x0C070),
            groups: BTreeMap::new(),
            voices: BTreeMap::new(),
            said: Vec::new(),
            last: BTreeMap::new(),
            fighting: BTreeMap::new(),
            now: 0.0,
        }
    }

    /// Begin with another module.
    pub fn begin(&mut self, play: &Play) {
        self.end();
        self.groups = voice_sets::resolve_priority_groups(&play.audio.manager);
    }

    pub fn end(&mut self) {
        self.said.drain(..).for_each(|said| said.voice.stop());
        self.voices.clear();
        self.last.clear();
        self.fighting.clear();
        self.now = 0.0;
    }

    pub fn update(&mut self, tree: &mut Tree, play: &Play, delta: f32) {
        self.now += f64::from(delta);
        self.listen(tree, play);
        self.said.retain(|said| {
            if let Some(index) = said.from.and_then(|whose| play.stepper.index_of(whose)) {
                said.voice
                    .set_position(play.position(index) + Vec3::Y * MOUTH);
            }
            !said.voice.is_finished()
        });
    }

    /// Hear cries as far away as they are from the leader.
    fn listen(&self, tree: &mut Tree, play: &Play) {
        if let Some(index) = play.focus()
            && let Some(ear) = tree.get_mut::<Spatial>(self.ear)
        {
            // As high as the mouths, so that only the way between the two counts.
            ear.local.translation = play.position(index) + Vec3::Y * MOUTH;
        }
        let screen = tree.resource::<Cast>().map(|cast| cast.screen);
        if let Some(screen) = screen.and_then(|screen| tree.get_mut::<Screen3d>(screen)) {
            screen.hears_as_far_as = Some(self.ear);
        }
    }

    /// Let everyone say what they have to about what has happened.
    pub fn hear(&mut self, desk: &mut Desk, play: &mut Play, events: &[CoreEvent]) {
        // Whoever dies does not cry out in pain as well.
        let dying: BTreeSet<EntityId> = events
            .iter()
            .filter_map(|event| match event {
                CoreEvent::Died { entity, .. } => Some(*entity),
                _ => None,
            })
            .collect();
        for event in events {
            let (who, why, slots): (EntityId, Why, &[&str]) = match event {
                CoreEvent::AttackResolved {
                    attacker,
                    action,
                    critical,
                    ..
                } => {
                    let begins = self.fighting.insert(*attacker, *action) != Some(*action);
                    if *critical {
                        (*attacker, Why::Critical, &["critical_hit"])
                    } else if begins && self.has(play, *attacker, BATTLE_CRY) {
                        (*attacker, Why::BattleCry, BATTLE_CRY)
                    } else {
                        (*attacker, Why::Attack, ATTACK)
                    }
                }
                CoreEvent::AttackEnded { actor, .. } => {
                    self.fighting.remove(actor);
                    continue;
                }
                CoreEvent::Damaged {
                    target,
                    applied,
                    hit_points,
                    ..
                } if *applied > 0 && !dying.contains(target) => {
                    let most = play
                        .stepper
                        .character_status(*target)
                        .map_or(0, |status| status.max_hp);
                    if is_low_now(*hit_points, *applied, most)
                        && self.has(play, *target, LOW_HEALTH)
                    {
                        (*target, Why::LowHealth, LOW_HEALTH)
                    } else {
                        (*target, Why::Pain, PAIN)
                    }
                }
                CoreEvent::Died { entity, .. } => (*entity, Why::Dead, &["dead"]),
                CoreEvent::LeaderChanged {
                    to,
                    cause: LeaderCause::Command,
                    ..
                } => (*to, Why::Select, SELECT),
                CoreEvent::UnlockAttempted {
                    actor,
                    method: UnlockMethod::Security,
                    success,
                    ..
                } => {
                    let slots: &[&str] = if *success {
                        &["unlock_success"]
                    } else {
                        &["unlock_failed"]
                    };
                    (*actor, Why::Unlock, slots)
                }
                CoreEvent::StealthChanged {
                    entity,
                    active: true,
                    ..
                } => (*entity, Why::Stealth, &["begin_stealth"]),
                CoreEvent::SkillUsed { actor, effect, .. } => match effect {
                    SkillEffect::MineLaid { .. } | SkillEffect::MineAttached => {
                        (*actor, Why::Mine, &["lay_mine"])
                    }
                    SkillEffect::TrapDisarmed | SkillEffect::TrapRecovered => {
                        (*actor, Why::Mine, &["disarm_mine"])
                    }
                    _ => continue,
                },
                CoreEvent::EffectApplied {
                    target,
                    kind: EffectKind::Poison,
                    ..
                } => (*target, Why::Poisoned, &["poisoned"]),
                _ => continue,
            };
            self.say(desk, play, who, why, slots);
        }
    }

    fn voice(&mut self, play: &Play, who: EntityId) -> &Own {
        self.voices
            .entry(who)
            .or_insert_with(|| voice_of(play, who))
    }

    fn has(&mut self, play: &Play, who: EntityId, slots: &[&str]) -> bool {
        let lines = &self.voice(play, who).lines.lines;
        slots.iter().any(|slot| lines.contains_key(*slot))
    }

    fn say(&mut self, desk: &mut Desk, play: &mut Play, who: EntityId, why: Why, slots: &[&str]) {
        let Some(index) = play.stepper.index_of(who) else {
            return;
        };
        if why != Why::Dead && !play.stepper.entity_alive(index) {
            return;
        }
        let own = self.voice(play, who);
        let size = own.size;
        let lines: Vec<String> = slots
            .iter()
            .filter_map(|slot| own.lines.lines.get(*slot).cloned())
            .collect();
        if lines.is_empty() {
            return;
        }
        if let Some(last) = self.last.get(&(who, why))
            && self.now - last < why.pause()
        {
            return;
        }
        let party = &play.stepper.control().party;
        let leads = play.focus() == Some(index);
        let channel = voice_sets::channel_for(leads, party.contains(&who), size);
        let radii = CHANNEL_RADII.iter().find(|own| own.0 == channel);
        let radii = radii.map_or([5.0, 20.0], |own| [own.1, own.2]);
        // What the player hears for calling someone does not come from a place.
        let is_placed = why != Why::Select;
        let place = play.position(index);
        let distance = play
            .focus()
            .map_or(0.0, |ear| play.position(ear).distance(place));
        if is_placed && distance >= radii[1] {
            return;
        }
        let group = self.groups.get(channel).copied().unwrap_or(PriorityGroup {
            max_playing: MANY,
            volume: 127,
            no_interrupt: false,
            variance_permille: 0,
        });
        if why.can_wait() && !self.make_room(channel, &group) {
            return;
        }
        let Some(name) = self.chance.pick(&lines).cloned() else {
            return;
        };
        let volume = (group.volume as f32 / 127.0).clamp(0.0, 1.0);
        let octaves = (self.chance.next() * 2.0 - 1.0) * group.variance_permille as f32 / 1000.0;
        let way = Way {
            place: is_placed.then(|| siloxide::audio::Spatial {
                position: place + Vec3::Y * MOUTH,
                attenuation: Attenuation::Linear,
                unit_size: radii[0],
                max_distance: radii[1],
                heard_from: HeardFrom::Near,
                ..Default::default()
            }),
            volume,
            pitch: octaves.exp2(),
            ..HERE
        };
        if let Some(voice) = desk.play(play, Kind::Voices, &name, way) {
            self.last.insert((who, why), self.now);
            self.said.push(Said {
                voice,
                channel,
                from: is_placed.then_some(who),
            });
        }
    }

    /// Whether one more can speak on a channel. On some, the oldest one gives way.
    fn make_room(&mut self, channel: &'static str, group: &PriorityGroup) -> bool {
        let most = if group.max_playing > 0 {
            group.max_playing
        } else {
            MANY
        };
        let mut same = self.said.iter().enumerate();
        let mut same = same
            .by_ref()
            .filter(|(_, said)| said.channel == channel && !said.voice.is_finished());
        let oldest = same.next().map(|(place, _)| place);
        let Some(oldest) = oldest.filter(|_| same.count() as u32 + 1 >= most) else {
            return true;
        };
        if group.no_interrupt {
            self.said.remove(oldest).voice.stop();
        }
        group.no_interrupt
    }
}

/// The lines that someone's kind has, and how large they are.
fn voice_of(play: &Play, who: EntityId) -> Own {
    let stepper = &play.stepper;
    let (manager, talk) = (&play.audio.manager, stepper.world.talk_table());
    let index = stepper.index_of(who);
    let described = index.and_then(|index| stepper.entity_descriptor(index));
    let described =
        described.filter(|own| matches!(own.kind, EntityKind::Creature | EntityKind::Player));
    let lines = match described {
        None => VoiceSet::default(),
        Some(own) => match (own.template.as_deref(), stepper.world.sheet(who)) {
            (Some(template), _) => voice_sets::resolve(manager, talk, template),
            (None, Some(sheet)) if own.kind == EntityKind::Player => {
                voice_sets::resolve_player(manager, talk, sheet.gender)
            }
            _ => VoiceSet::default(),
        },
    };
    let row = index.and_then(|index| stepper.entity_appearance_row(index));
    Own {
        lines,
        size: row.and_then(|row| voice_sets::soundapptype(manager, row)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn low_health_is_told_once_when_it_comes() {
        assert!(is_low_now(9, 5, 40));
        // They were already below it, are still above it, or have no health that is known.
        assert!(!is_low_now(5, 4, 40));
        assert!(!is_low_now(10, 5, 40));
        assert!(!is_low_now(1, 5, 0));
    }
}
