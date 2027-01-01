// SPDX-License-Identifier: GPL-3.0-or-later
//! What the clips of converted models change besides bones: emitters, lamps, and how surfaces glow and fade.
//!
//! The converter keeps these beside each clip (ADR-0004). Here they become tracks of the clip itself, which the engine then
//! plays with everything else: see [`TrackValues::Property`].

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use glam::Vec4;
use serde::Deserialize;
use siloxide::asset::{Amount, Clip, Moment, Track, TrackValues};
use siloxide::prelude::*;

use super::emitters::{Controllers, Kind, LEAST_ALPHA, Peaks};
use super::light;
use super::materials::notes;
use super::models::Lamp;
use super::signals;

/// The clip that a model shows when nothing else plays.
const DEFAULT: &str = "default";
/// The part of it that is not about bones, which goes on beside clips that say nothing about such things.
pub const REST: &str = "default beside others";
/// What a clip tells when the bursts of its model go off is this and their number.
pub const BURST: &str = "burst ";

/// How a value goes, as the converter wrote it down.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
struct WrittenTrack {
    name: String,
    controller: String,
    columns: usize,
    times: Vec<f32>,
    values: Vec<f32>,
}

/// What the converter says about a clip.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct ClipNotes {
    transition: Option<f32>,
    /// In seconds. The file itself only knows when its last bone moves.
    length: f32,
    events: Vec<(f32, String)>,
    emitter_tracks: Vec<WrittenTrack>,
    light_tracks: Vec<WrittenTrack>,
    mesh_tracks: Vec<WrittenTrack>,
}

/// One value over time: even between its keys, and still before and after them.
#[derive(Debug, Clone, PartialEq)]
struct Keys {
    columns: usize,
    times: Vec<f32>,
    values: Vec<f32>,
}

impl Keys {
    fn new(track: &WrittenTrack) -> Option<Self> {
        let is_whole = (1..=4).contains(&track.columns)
            && !track.times.is_empty()
            && track.values.len() == track.times.len() * track.columns;
        is_whole.then(|| Self {
            columns: track.columns,
            times: track.times.clone(),
            values: track.values.clone(),
        })
    }

    fn at(&self, time: f32, column: usize) -> f32 {
        let column = column.min(self.columns - 1);
        let value = |key: usize| self.values[key * self.columns + column];
        let after = self.times.partition_point(|key| *key <= time);
        if after == 0 {
            return value(0);
        }
        if after == self.times.len() {
            return value(after - 1);
        }
        let (from, to) = (self.times[after - 1], self.times[after]);
        let part = if to > from {
            (time - from) / (to - from)
        } else {
            1.0
        };
        value(after - 1) + (value(after) - value(after - 1)) * part
    }

    fn peak(&self) -> f32 {
        let first = self.values.iter().step_by(self.columns);
        first.copied().fold(f32::NEG_INFINITY, f32::max)
    }
}

/// The controllers of one node that a clip changes.
type Changes = BTreeMap<String, Keys>;
/// The same for each node, with its name in small letters.
type ByNode = BTreeMap<String, Changes>;

fn by_node(tracks: &[WrittenTrack]) -> ByNode {
    let mut nodes = ByNode::new();
    for track in tracks {
        if let Some(keys) = Keys::new(track) {
            let node = nodes.entry(track.name.to_ascii_lowercase()).or_default();
            node.insert(track.controller.to_ascii_lowercase(), keys);
        }
    }
    nodes
}

/// What all clips of a model change.
#[derive(Debug, Clone, Default)]
pub struct Changed {
    clips: Vec<ChangedClip>,
    /// How long it takes to blend into each clip, in seconds.
    pub transitions: BTreeMap<String, f32>,
}

#[derive(Debug, Clone, Default)]
struct ChangedClip {
    length: f32,
    events: Vec<(f32, String)>,
    emitters: ByNode,
    lamps: ByNode,
    meshes: ByNode,
}

/// The values of one node at a time: what a clip says, or else what its controllers are by themselves.
struct Now<'a> {
    changes: &'a Changes,
    own: &'a Controllers,
}

impl Now<'_> {
    fn number(&self, name: &str, column: usize, otherwise: f32, time: f32) -> f32 {
        match self.changes.get(name) {
            Some(keys) => keys.at(time, column),
            None => self
                .own
                .get(name)
                .and_then(|values| values.get(column).copied())
                .unwrap_or(otherwise),
        }
    }

    fn color(&self, name: &str, time: f32) -> Vec3 {
        Vec3::from_array(std::array::from_fn(|column| {
            self.number(name, column, 1.0, time)
        }))
    }

    /// All moments at which one of the values has a key.
    fn times(&self) -> Vec<f32> {
        let mut times: Vec<f32> = self
            .changes
            .values()
            .flat_map(|keys| keys.times.iter().copied())
            .collect();
        times.sort_by(f32::total_cmp);
        times.dedup();
        times
    }
}

fn track(target: &str, property: &str, times: Vec<f32>, values: Vec<Amount>, step: bool) -> Track {
    Track {
        target: target.to_owned(),
        times,
        values: TrackValues::Property(property.to_owned(), values),
        step,
    }
}

/// Something that is on or off. It is asked in the middle between two keys, because a rate that begins to rise from nothing is
/// on at once.
fn switch(target: &str, property: &str, times: &[f32], is_on: impl Fn(f32) -> bool) -> Track {
    let mut keys: Vec<(f32, bool)> = Vec::with_capacity(times.len() + 1);
    if let Some(first) = times.first().filter(|first| **first > 0.0) {
        keys.push((0.0, is_on(*first)));
    }
    for (place, time) in times.iter().enumerate() {
        let next = times.get(place + 1).unwrap_or(time);
        keys.push((*time, is_on(f32::midpoint(*time, *next))));
    }
    let (times, values): (Vec<f32>, Vec<Amount>) = keys
        .into_iter()
        .map(|(time, on)| (time, Amount::One(f32::from(u8::from(on)))))
        .unzip();
    track(target, property, times, values, true)
}

/// How a clip changes one emitter.
fn emitter_tracks(target: &str, kind: &Kind, now: &Now<'_>) -> Vec<Track> {
    let times = now.times();
    let along = |property: &str, value: &dyn Fn(f32) -> Amount| {
        let values = times.iter().map(|time| value(*time)).collect();
        track(target, property, times.clone(), values, false)
    };
    let alpha = |name: &str, time: f32| now.number(name, 0, 1.0, time).clamp(0.0, 1.0);
    if let Kind::Still(_) = kind {
        let is_on = |time: f32| {
            now.number("birthrate", 0, 1.0, time) > 0.0
                && alpha("alphastart", time) >= LEAST_ALPHA
                && now.number("sizestart", 0, 0.0, time) > 0.0
        };
        let size = |time: f32| {
            let width = now.number("sizestart", 0, 0.0, time);
            let height = now.number("sizestart_y", 0, 0.0, time);
            Amount::Two(Vec2::new(width, if height > 0.0 { height } else { width }))
        };
        let tint = |time: f32| {
            let alpha = alpha("alphastart", time);
            Amount::Four(now.color("colorstart", time).extend(alpha))
        };
        return vec![
            switch(target, "visible", &times, is_on),
            along("tint", &tint),
            along("sprite_size", &size),
        ];
    }
    let strongest = |now: &Now<'_>, time: f32| {
        let all = ["alphastart", "alphamid", "alphaend"];
        all.map(|name| now.number(name, 0, 1.0, time).clamp(0.0, 1.0))
            .into_iter()
            .fold(0.0, f32::max)
    };
    let is_on = |time: f32| {
        now.number("birthrate", 0, 1.0, time) > 0.0 && strongest(now, time) >= LEAST_ALPHA
    };
    let sizes = ["sizestart", "sizemid", "sizeend"];
    let largest = |now: &Now<'_>, time: f32| {
        let all = sizes.map(|name| now.number(name, 0, 0.0, time));
        all.into_iter().fold(0.0, f32::max)
    };
    match kind {
        Kind::Particles { .. } => {
            // The particles have their own colours already, so this only says how much of them.
            let nothing = Changes::new();
            let still = Now {
                changes: &nothing,
                own: now.own,
            };
            let (color, strength) = (still.color("colorstart", 0.0), strongest(&still, 0.0));
            let share = |now: f32, still: f32| if still > 0.0 { now / still } else { 1.0 };
            let tint = |time: f32| {
                let now_color = now.color("colorstart", time);
                Amount::Four(Vec4::new(
                    share(now_color.x, color.x),
                    share(now_color.y, color.y),
                    share(now_color.z, color.z),
                    share(strongest(now, time), strength).clamp(0.0, 1.0),
                ))
            };
            let mut tracks = vec![
                switch(target, "emitting", &times, is_on),
                along("color", &tint),
            ];
            // They grow and shrink over their life already, so this only says how large all of them are.
            let size = largest(&still, 0.0);
            if sizes.iter().any(|name| now.changes.contains_key(*name)) {
                let size = |time: f32| Amount::One(share(largest(now, time), size));
                tracks.push(along("size", &size));
            }
            tracks
        }
        Kind::Chunks { bursts: false, .. } => vec![switch(target, "emitting", &times, is_on)],
        Kind::Bolt(_) => vec![switch(target, "visible", &times, is_on)],
        _ => Vec::new(),
    }
}

/// How a clip changes a lamp.
fn lamp_tracks(target: &str, lamp: &Lamp, light_mapped: bool, changes: &Changes) -> Vec<Track> {
    let own = Controllers::from([
        ("color".to_owned(), lamp.color.to_vec()),
        ("radius".to_owned(), vec![lamp.radius]),
        ("multiplier".to_owned(), vec![lamp.multiplier]),
    ]);
    let now = Now { changes, own: &own };
    let times = now.times();
    let along = |property: &str, value: &dyn Fn(f32) -> Amount| {
        let values = times.iter().map(|time| value(*time)).collect();
        track(target, property, times.clone(), values, false)
    };
    let mut tracks = Vec::new();
    if changes.contains_key("color") {
        let color = |time| Amount::Three(light::linear(now.color("color", time)));
        tracks.push(along("color", &color));
    }
    if changes.contains_key("radius") {
        tracks.push(along("range", &|time| {
            Amount::One(now.number("radius", 0, 0.0, time).max(0.0))
        }));
    }
    if changes.contains_key("multiplier") || changes.contains_key("radius") {
        tracks.push(along("energy", &|time| {
            let then = Lamp {
                radius: now.number("radius", 0, 0.0, time),
                multiplier: now.number("multiplier", 0, 1.0, time),
                ..lamp.clone()
            };
            Amount::One(light::energy(&then, light_mapped))
        }));
    }
    tracks
}

/// How a clip changes a surface. What glows adds the colour of its light to its own.
fn mesh_tracks(target: &str, changes: &Changes) -> Vec<Track> {
    let mut tracks = Vec::new();
    if let Some(keys) = changes.get("alpha") {
        let values = keys
            .times
            .iter()
            .map(|time| Amount::One(keys.at(*time, 0).clamp(0.0, 1.0)));
        tracks.push(track(
            target,
            "opacity",
            keys.times.clone(),
            values.collect(),
            false,
        ));
    }
    if let Some(keys) = changes.get("selfillumcolor") {
        let light = signals::of_mesh(target);
        let values = keys.times.iter().map(|time| {
            let color = Vec3::from_array(std::array::from_fn(|column| keys.at(*time, column)));
            Amount::Three(color * light)
        });
        tracks.push(track(
            target,
            "illum",
            keys.times.clone(),
            values.collect(),
            false,
        ));
    }
    tracks
}

/// What the parts of a model are, for the tracks that change them. All names are as in the model.
#[derive(Debug, Clone, Copy)]
pub struct Parts<'a> {
    pub emitters: &'a [(String, Controllers, Kind)],
    pub lamps: &'a [(String, Lamp)],
    pub meshes: &'a [String],
    pub light_mapped: bool,
}

impl Changed {
    #[must_use]
    pub fn read(clips: &[Arc<Clip>]) -> Self {
        let mut changed = Self::default();
        for clip in clips {
            let notes: ClipNotes = notes(clip.extras.as_deref());
            if let Some(seconds) = notes.transition.filter(|seconds| seconds.is_finite()) {
                changed.transitions.insert(clip.name.clone(), seconds);
            }
            changed.clips.push(ChangedClip {
                length: notes.length,
                events: notes.events,
                emitters: by_node(&notes.emitter_tracks),
                lamps: by_node(&notes.light_tracks),
                meshes: by_node(&notes.mesh_tracks),
            });
        }
        changed
    }

    /// Whether any clip changes the glow of a mesh, and how well it is seen.
    #[must_use]
    pub fn of_mesh(&self, mesh: &str) -> (bool, bool) {
        let name = mesh.to_ascii_lowercase();
        let has = |what: &str| {
            let mut clips = self.clips.iter().filter_map(|clip| clip.meshes.get(&name));
            clips.any(|changes| changes.contains_key(what))
        };
        (has("selfillumcolor"), has("alpha"))
    }

    /// The highest value of each controller of an emitter that any clip changes.
    #[must_use]
    pub fn peaks(&self, emitter: &str) -> Peaks {
        let mut peaks = Peaks::new();
        let name = emitter.to_ascii_lowercase();
        let all = self
            .clips
            .iter()
            .filter_map(|clip| clip.emitters.get(&name));
        for (controller, keys) in all.flatten() {
            let peak = peaks.entry(controller.clone()).or_insert(f32::NEG_INFINITY);
            *peak = peak.max(keys.peak());
        }
        peaks
    }

    /// Put everything into the clips it was read from. Returns the names of those that change something, for
    /// [`Rest`].
    #[must_use]
    pub fn write(&self, clips: &mut Vec<Arc<Clip>>, parts: Parts<'_>) -> Rest {
        let mut rest = Rest::default();
        for (clip, changed) in clips.iter_mut().zip(&self.clips) {
            let tracks = changed.tracks(parts);
            let moments = changed.moments();
            if tracks.is_empty() && moments.is_empty() && changed.length <= clip.duration {
                continue;
            }
            if !tracks.is_empty() {
                rest.others.insert(clip.name.clone());
            }
            let clip = Arc::make_mut(clip);
            clip.duration = clip.duration.max(changed.length);
            clip.tracks.extend(tracks);
            clip.moments.extend(moments);
        }
        // A room plays all its loops at once, and `default` for whatever none of them is about.
        let taken: BTreeSet<&str> = clips
            .iter()
            .filter(|clip| is_loop(&clip.name))
            .flat_map(|clip| properties(clip))
            .map(|track| track.target.as_str())
            .collect();
        let default = clips
            .iter()
            .find(|clip| clip.name.eq_ignore_ascii_case(DEFAULT));
        let beside = default.map(|clip| Clip {
            name: REST.to_owned(),
            duration: clip.duration,
            tracks: properties(clip)
                .filter(|track| !taken.contains(track.target.as_str()))
                .cloned()
                .collect(),
            ..Clip::default()
        });
        if let Some(beside) = beside.filter(|clip| !clip.tracks.is_empty() && clip.duration > 0.0) {
            rest.is_there = true;
            clips.push(Arc::new(beside));
        }
        rest
    }
}

/// Whether a clip goes on in a room all the time.
#[must_use]
pub fn is_loop(clip: &str) -> bool {
    clip.to_ascii_lowercase().starts_with("animloop")
}

fn properties(clip: &Clip) -> impl Iterator<Item = &Track> {
    let is_property = |track: &&Track| matches!(track.values, TrackValues::Property(..));
    clip.tracks.iter().filter(is_property)
}

impl ChangedClip {
    fn tracks(&self, parts: Parts<'_>) -> Vec<Track> {
        let mut tracks = Vec::new();
        for (name, own, kind) in parts.emitters {
            if let Some(changes) = self.emitters.get(&name.to_ascii_lowercase()) {
                tracks.extend(emitter_tracks(name, kind, &Now { changes, own }));
            }
        }
        for (name, lamp) in parts.lamps {
            if let Some(changes) = self.lamps.get(&name.to_ascii_lowercase()) {
                tracks.extend(lamp_tracks(name, lamp, parts.light_mapped, changes));
            }
        }
        for name in parts.meshes {
            if let Some(changes) = self.meshes.get(&name.to_ascii_lowercase()) {
                tracks.extend(mesh_tracks(name, changes));
            }
        }
        tracks
    }

    /// Every event of the clip by its name, and which of the model's bursts go off when.
    fn moments(&self) -> Vec<Moment> {
        let mut bursts = 0;
        let mut moments = Vec::new();
        for (time, name) in &self.events {
            moments.push(Moment::new(*time, name.clone()));
            if name.eq_ignore_ascii_case("detonate") {
                moments.push(Moment::new(*time, format!("{BURST}{bursts}")));
                bursts += 1;
            }
        }
        moments
    }
}

/// When a model's [`REST`] is to be played.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Rest {
    is_there: bool,
    /// The clips that change something themselves.
    others: BTreeSet<String>,
}

impl Rest {
    /// Whether it is to be played beside a clip.
    #[must_use]
    pub fn goes_with(&self, clip: Option<&str>) -> bool {
        self.is_there && clip.is_none_or(|clip| !self.others.contains(clip))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::area::emitters::{EmitterNotes, Source, Traits};

    fn clip(name: &str, extras: serde_json::Value) -> Arc<Clip> {
        Arc::new(Clip {
            name: name.to_owned(),
            duration: 2.0,
            extras: Some(serde_json::json!({ "kotor": extras }).to_string()),
            ..Clip::default()
        })
    }

    fn values<'a>(clip: &'a Clip, wanted: &str) -> (&'a [f32], &'a [Amount]) {
        let found = clip.tracks.iter().find_map(|track| match &track.values {
            TrackValues::Property(name, values) if name == wanted => {
                Some((track.times.as_slice(), values.as_slice()))
            }
            _ => None,
        });
        found.unwrap_or_else(|| panic!("nothing changes {wanted}"))
    }

    #[test]
    fn clips_switch_and_tint_emitters() {
        let mut clips = vec![
            clip(
                "default",
                serde_json::json!({ "emitter_tracks": [
                    { "name": "smoke", "controller": "birthrate", "columns": 1, "times": [0.0], "values": [0.0] },
                ]}),
            ),
            clip(
                "on",
                serde_json::json!({
                    "transition": 0.5,
                    "events": [[0.5, "Detonate"], [1.0, "snd_step"], [1.5, "detonate"]],
                    "emitter_tracks": [
                        { "name": "smoke", "controller": "BirthRate", "columns": 1,
                          "times": [0.0, 1.0, 2.0], "values": [0.0, 0.0, 20.0] },
                        { "name": "smoke", "controller": "alphastart", "columns": 1, "times": [0.0, 2.0], "values": [1.0, 0.5] },
                        { "name": "smoke", "controller": "sizestart", "columns": 1, "times": [0.0, 2.0], "values": [1.0, 3.0] },
                        { "name": "smoke", "controller": "broken", "columns": 3, "times": [0.0], "values": [1.0] },
                    ],
                }),
            ),
            clip("walk", serde_json::json!({})),
        ];
        let changed = Changed::read(&clips);
        assert_eq!(changed.transitions.get("on"), Some(&0.5));
        let peaks = changed.peaks("Smoke");
        assert_eq!(peaks.get("birthrate"), Some(&20.0));
        let notes = EmitterNotes {
            update: Some("fountain".to_owned()),
            texture_uri: Some("smoke.dds".to_owned()),
            ..EmitterNotes::default()
        };
        let own = Controllers::from([
            ("lifeexp".to_owned(), vec![1.0]),
            ("sizestart".to_owned(), vec![1.0]),
            ("alphamid".to_owned(), vec![0.0]),
            ("alphaend".to_owned(), vec![0.0]),
        ]);
        let kind = Source {
            name: "Smoke",
            notes: &notes,
            controllers: &own,
            peaks: &peaks,
            traits: Traits::default(),
        }
        .kind()
        .expect("a clip switches it on");
        let emitters = [("Smoke".to_owned(), own, kind)];
        let parts = Parts {
            emitters: &emitters,
            lamps: &[],
            meshes: &[],
            light_mapped: false,
        };
        let rest = changed.write(&mut clips, parts);
        let on = &clips[1];
        let (times, switched) = values(on, "emitting");
        assert_eq!(times, [0.0, 1.0, 2.0]);
        assert_eq!(switched, [0.0, 1.0, 1.0].map(Amount::One));
        let (_, tint) = values(on, "color");
        assert_eq!(tint[2], Amount::Four(Vec4::new(1.0, 1.0, 1.0, 0.5)));
        let (_, sizes) = values(on, "size");
        assert_eq!(sizes, [1.0, 2.0, 3.0].map(Amount::One));
        let moments: Vec<&str> = on.moments.iter().map(|own| own.name.as_str()).collect();
        assert_eq!(
            moments,
            ["Detonate", "burst 0", "snd_step", "detonate", "burst 1"]
        );
        // `default` goes on beside a walk, but not beside a clip that has its own say.
        assert_eq!(clips.last().map(|clip| clip.name.as_str()), Some(REST));
        assert!(rest.goes_with(Some("walk")) && rest.goes_with(None));
        assert!(!rest.goes_with(Some("on")) && !rest.goes_with(Some("default")));
    }

    #[test]
    fn clips_change_lamps_and_surfaces() {
        let mut clips = vec![clip(
            "animloop01",
            serde_json::json!({
                "light_tracks": [
                    { "name": "lamp", "controller": "multiplier", "columns": 1, "times": [0.0, 1.0], "values": [1.0, 0.0] },
                ],
                "mesh_tracks": [
                    { "name": "panel", "controller": "selfillumcolor", "columns": 3,
                      "times": [0.0, 1.0], "values": [0.0, 0.0, 0.0, 1.0, 0.0, 0.0] },
                    { "name": "panel", "controller": "alpha", "columns": 1, "times": [0.0], "values": [0.4] },
                ],
            }),
        )];
        let changed = Changed::read(&clips);
        let lamp = Lamp {
            color: [1.0; 3],
            radius: 5.0,
            ..Lamp::default()
        };
        let parts = Parts {
            emitters: &[],
            lamps: &[("lamp".to_owned(), lamp)],
            meshes: &["Panel".to_owned()],
            light_mapped: false,
        };
        let rest = changed.write(&mut clips, parts);
        assert!(!rest.goes_with(None));
        let (_, energy) = values(&clips[0], "energy");
        assert_eq!(energy[1], Amount::One(0.0));
        assert!(energy[0].first() > 0.0);
        assert_eq!(values(&clips[0], "opacity").1, [Amount::One(0.4)]);
        assert_eq!(values(&clips[0], "illum").1[1], Amount::Three(Vec3::X));
    }
}
