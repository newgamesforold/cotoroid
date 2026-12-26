// SPDX-License-Identifier: GPL-3.0-or-later
//! Machines and things that blow up: their clips say when, and the emitters of their models where and how large. Fire and smoke
//! are shown like those of a grenade.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use serde::Deserialize;
use siloxide::prelude::*;
use siloxide::world::Rig;

use super::content::{Extras, Notes};
use super::explosions::Blast;
use super::palette::shown;
use super::scene::Scene;
use crate::area::cast::Part;

/// A frame explains a step of a clip by so much more than its own length.
const TOLERANCE: f32 = 1.5;
const SLACK: f32 = 0.05;
/// A smaller sprite is no cloud, and a bright one up to here can be a spark.
const CLOUD: f32 = 0.5;
const LIFE: f32 = 2.4;
/// Two explosions of a body so near in time and place are one.
const MERGES: f32 = 0.4;
const MERGES_WITHIN: f32 = 1.8;
const MOST: usize = 2;

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct ClipExtras {
    kotor: ClipNotes,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct ClipNotes {
    events: Vec<(f32, String)>,
}

/// What an emitter that explodes stands for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Pieces,
    Sparks,
    Fire,
    Smoke,
    /// Too small to be any of these.
    Small,
}

impl Kind {
    fn of(notes: &Notes) -> Self {
        let emitter = &notes.emitter;
        if !emitter.chunk.trim().is_empty() {
            return Self::Pieces;
        }
        let adds = emitter.blend == "lighten";
        let (size, speed) = (size(notes), notes.first("velocity"));
        let start = notes.numbers("colorstart");
        let bright = match start[..] {
            [r, g, b, ..] => r.max(g).max(b),
            _ => 1.0,
        };
        if emitter.render == "motion_blur" || adds && size <= CLOUD && speed >= 1.0 {
            Self::Sparks
        } else if size < CLOUD {
            Self::Small
        } else if adds || speed <= 0.0 && notes.first("birthrate") <= 5.0 && bright >= 0.4 {
            Self::Fire
        } else {
            Self::Smoke
        }
    }
}

fn size(notes: &Notes) -> f32 {
    let sizes = ["sizestart", "sizemid", "sizeend"].map(|name| notes.first(name));
    sizes.into_iter().fold(0.0, f32::max)
}

/// All that a model says about it.
#[derive(Debug, PartialEq)]
struct Charge {
    /// The bones of the emitters, and what they are.
    emitters: Vec<(usize, Kind)>,
    /// When each clip sets them off, one after the other.
    clips: BTreeMap<String, Vec<f32>>,
    blast: Blast,
}

impl Charge {
    fn new(
        nodes: impl IntoIterator<Item = Notes>,
        clips: impl IntoIterator<Item = (String, f32, ClipExtras)>,
    ) -> Option<Self> {
        let clips = clips.into_iter().filter_map(|(name, length, extras)| {
            let events = extras.kotor.events.into_iter();
            let events = events.filter(|(_, name)| name.eq_ignore_ascii_case("detonate"));
            // Some come after the last key of the clip.
            let times: Vec<f32> = events.map(|(at, _)| at.min(length)).collect();
            (!times.is_empty()).then_some((name, times))
        });
        let clips: BTreeMap<_, _> = clips.collect();
        if clips.is_empty() {
            return None;
        }
        let (mut emitters, mut smokes) = (Vec::new(), Vec::new());
        let (mut hot, mut peak) = (false, 0.0_f32);
        for (bone, notes) in nodes.into_iter().enumerate() {
            if notes.kind != "emitter" || notes.emitter.update != "explosion" {
                continue;
            }
            let kind = Kind::of(&notes);
            hot |= matches!(kind, Kind::Sparks | Kind::Fire);
            if matches!(kind, Kind::Fire | Kind::Smoke) {
                peak = peak.max(size(&notes));
            }
            if kind == Kind::Smoke
                && let [r, g, b, ..] = notes.numbers("colorstart")[..]
            {
                smokes.push(Vec3::new(r, g, b));
            }
            emitters.push((bone, kind));
        }
        if emitters.is_empty() {
            return None;
        }
        let smoke = if smokes.is_empty() {
            Vec3::new(0.22, 0.21, 0.2)
        } else {
            smokes.iter().sum::<Vec3>() / smokes.len() as f32
        };
        let own = Vec3::new(0.13, 0.12, 0.11).lerp(smoke * 0.5, if hot { 0.4 } else { 0.8 });
        let blast = Blast {
            radius: (0.2 + 0.2 * peak).clamp(0.5, 2.0),
            life: LIFE,
            smoke: shown(own.x, own.y, own.z),
            hot,
            scatters: false,
            leaves_mark: false,
            ..Blast::default()
        };
        Some(Self {
            emitters,
            clips,
            blast,
        })
    }

    fn read(part: &Part) -> Option<Self> {
        let model = &part.model.model.model;
        let nodes = model.nodes.iter().map(|node| {
            let extras = node.extras.as_deref();
            let extras: Option<Extras> = extras.and_then(|text| serde_json::from_str(text).ok());
            extras.unwrap_or_default().kotor
        });
        let clips = model.clips.iter().map(|clip| {
            let extras = clip.extras.as_deref();
            let extras: Option<ClipExtras> =
                extras.and_then(|text| serde_json::from_str(text).ok());
            (clip.name.clone(), clip.duration, extras.unwrap_or_default())
        });
        Self::new(nodes, clips)
    }
}

/// Which of some moments of a clip have come since the last frame.
fn due(times: &[f32], before: Option<f32>, now: f32, (length, step): (f32, f32)) -> Vec<usize> {
    let slack = step * TOLERANCE + SLACK;
    let is_due = |at: f32| match before {
        // It has just begun.
        None => now <= slack && at <= now,
        Some(before) if now >= before => now - before <= slack && at > before && at <= now,
        // It began again.
        Some(before) => length - before + now <= slack && (at > before || at <= now),
    };
    let times = times.iter().enumerate();
    times
        .filter_map(|(n, at)| is_due(*at).then_some(n))
        .collect()
}

struct Watch {
    body: NodeId,
    charge: Option<Rc<Charge>>,
    clip: String,
    position: f32,
    /// When and where it blew up last.
    blasts: Rc<RefCell<Vec<(f64, Vec3)>>>,
}

/// The bodies that can blow up.
#[derive(Default)]
pub struct Detonations {
    watched: BTreeMap<usize, Watch>,
    count: usize,
}

impl std::fmt::Debug for Detonations {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Detonations")
            .field("count", &self.count)
            .finish_non_exhaustive()
    }
}

impl Detonations {
    pub fn forget(&mut self) {
        *self = Self::default();
    }

    /// How many explosions there were in this area.
    #[must_use]
    pub fn count(&self) -> usize {
        self.count
    }

    pub fn advance(&mut self, scene: &mut Scene<'_>) {
        let bodies = scene.cast.members.iter().enumerate();
        let bodies: Vec<_> = bodies
            .filter_map(|(index, member)| Some((index, member.body.as_ref()?)))
            .collect();
        let there: BTreeSet<usize> = bodies.iter().map(|(index, _)| *index).collect();
        self.watched.retain(|index, _| there.contains(index));
        for (index, body) in bodies {
            self.watch(scene, index, body);
        }
    }

    fn watch(&mut self, scene: &mut Scene<'_>, index: usize, body: &Part) {
        let is_known = self
            .watched
            .get(&index)
            .is_some_and(|own| own.body == body.node);
        if !is_known {
            let own = Watch {
                body: body.node,
                charge: Charge::read(body).map(Rc::new),
                clip: String::new(),
                position: 0.0,
                blasts: Rc::default(),
            };
            self.watched.insert(index, own);
        }
        let Some(own) = self.watched.get_mut(&index) else {
            return;
        };
        let Some(charge) = own.charge.clone() else {
            return;
        };
        let Some(rig) = scene.tree.get::<Rig>(body.node) else {
            return;
        };
        let Some(clip) = rig.player.current() else {
            return;
        };
        let (now, length, speed) = (rig.player.position(), clip.duration, rig.player.speed());
        let before = (own.clip == clip.name).then_some(own.position);
        if before.is_none() {
            own.clip.clone_from(&clip.name);
        }
        own.position = now;
        // What was in the middle of a clip before it was seen, such as a wreck, does not blow up again.
        if scene.seconds <= 0.0 || !is_known || !scene.is_on() {
            return;
        }
        let Some(times) = charge.clips.get(&own.clip) else {
            return;
        };
        let step = scene.seconds * speed.abs();
        for event in due(times, before, now, (length, step)) {
            let (bone, kind) = charge.emitters[event % charge.emitters.len()];
            if !matches!(kind, Kind::Fire | Kind::Smoke) {
                continue;
            }
            let Some(rig) = scene.tree.get::<Rig>(body.node) else {
                return;
            };
            let place = scene.tree.global_transform(body.node) * rig.pose.global(bone);
            // The sprites of the content are not shown as well.
            let name = body.model.model.model.nodes[bone].name.clone();
            if let Some(own) = scene.tree.bone_node(body.node, &name) {
                scene.tree.remove::<Particles3d>(own);
            }
            let at = Vec3::from(place.translation);
            let mut blasts = own.blasts.borrow_mut();
            let seconds = |then: f64| ((scene.now - then) / super::scene::TICKS) as f32;
            blasts.retain(|blast| seconds(blast.0) <= LIFE);
            let is_near = |blast: &(f64, Vec3)| {
                seconds(blast.0) <= MERGES && blast.1.distance(at) <= MERGES_WITHIN
            };
            if blasts.len() >= MOST || blasts.iter().any(is_near) {
                continue;
            }
            blasts.push((scene.now, at));
            self.count += 1;
            scene.explode(charge.blast, at - Vec3::Y * charge.blast.radius * 0.6);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn notes(text: &str) -> Notes {
        let extras: Extras = serde_json::from_str(text).expect("notes");
        extras.kotor
    }

    fn emitter(blend: &str, size: f32, speed: f32) -> Notes {
        notes(&format!(
            r#"{{"kotor":{{"type":"emitter","emitter":{{"update":"explosion","blend":"{blend}"}},
            "static_controllers":{{"sizestart":[{size}],"velocity":[{speed}],"birthrate":[20]}}}}}}"#
        ))
    }

    fn clip(length: f32, events: &str) -> (String, f32, ClipExtras) {
        let text = format!(r#"{{"kotor":{{"events":{events}}}}}"#);
        let extras = serde_json::from_str(&text).expect("events");
        ("die".to_owned(), length, extras)
    }

    #[test]
    fn the_emitters_say_what_blows_up() {
        assert_eq!(Kind::of(&emitter("lighten", 0.2, 3.0)), Kind::Sparks);
        assert_eq!(Kind::of(&emitter("lighten", 4.0, 0.0)), Kind::Fire);
        assert_eq!(Kind::of(&emitter("normal", 4.0, 1.0)), Kind::Smoke);
        assert_eq!(Kind::of(&emitter("normal", 0.1, 1.0)), Kind::Small);
        let events = r#"[[0.5,"Detonate"],[0.7,"snd_step"],[3.0,"detonate"]]"#;
        let nodes = || {
            [
                Notes::default(),
                emitter("normal", 5.0, 1.0),
                emitter("lighten", 2.0, 0.0),
            ]
        };
        let charge = Charge::new(nodes(), [clip(2.0, events)]).expect("a charge");
        assert_eq!(charge.emitters, [(1, Kind::Smoke), (2, Kind::Fire)]);
        assert_eq!(charge.clips["die"], [0.5, 2.0]);
        assert!(charge.blast.hot);
        assert!((charge.blast.radius - 1.2).abs() < 1e-5);
        assert_eq!(Charge::new(nodes(), [clip(2.0, "[]")]), None);
    }

    #[test]
    fn a_moment_of_a_clip_comes_once() {
        let times = [0.0, 0.5, 1.0];
        let step = (1.0, 0.03);
        assert_eq!(due(&times, None, 0.02, step), [0]);
        assert_eq!(due(&times, Some(0.48), 0.5, step), [1]);
        assert!(due(&times, Some(0.5), 0.52, step).is_empty());
        // It goes on from its beginning.
        assert_eq!(due(&times, Some(0.98), 0.01, step), [0, 2]);
        // Someone set it to another place.
        assert!(due(&times, Some(0.1), 0.9, step).is_empty());
        assert!(due(&times, None, 0.9, step).is_empty());
    }
}
