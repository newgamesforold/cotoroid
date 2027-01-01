// SPDX-License-Identifier: GPL-3.0-or-later
//! The clips that the content plays on the models of a race or a turret game, many at once: start lights, gears, and each digit of a
//! clock. The rules are those of the lanes in `frontends/godot/scripts/minigame_view.gd`.

use std::collections::BTreeSet;

use siloxide::asset::{AnimationPlayer, LoopMode, Play};

/// A clip shorter than a tick is a pose. The content plays it again as often as it is to be held.
const POSE: f32 = 1.0 / 60.0;
/// What a model does while nothing is asked of it.
const READY: [&str; 2] = ["ready", "ready_01"];

const AT_ONCE: Play = Play {
    fade: 0.0,
    speed: 1.0,
    in_step: false,
    ..Play::DEFAULT
};

/// Each clip runs on a layer of its own, unless it moves something that another one moves: then it takes that one's place.
#[derive(Debug, Default)]
pub struct Clips {
    lanes: Vec<Lane>,
    /// Counts the layers, so that each has its own name.
    made: u32,
    /// The batch of events in which a clip was played last.
    batch: u64,
}

#[derive(Debug)]
struct Lane {
    layer: String,
    clip: String,
    batch: u64,
}

fn find(player: &AnimationPlayer, name: &str) -> Option<String> {
    let mut clips = player.known().map(|(clip, _)| &clip.name);
    clips.find(|clip| clip.eq_ignore_ascii_case(name)).cloned()
}

/// What a clip moves.
fn moves(player: &AnimationPlayer, clip: &str) -> BTreeSet<String> {
    let clip = player.clip(clip);
    clip.iter()
        .flat_map(|clip| clip.tracks.iter().map(|track| track.target.clone()))
        .collect()
}

/// Let a model do what it does while nothing is asked of it.
pub fn make_ready(player: &mut AnimationPlayer) {
    if let Some(clip) = READY.iter().find_map(|name| find(player, name)) {
        // The names come from the model itself.
        _ = player.set_looping(&clip, LoopMode::Loop);
        _ = player.play_with(&clip, AT_ONCE);
    }
}

impl Clips {
    /// Play a clip that some event of a batch asks for. `false` if the model has none of that name.
    pub fn play(
        &mut self,
        player: &mut AnimationPlayer,
        name: &str,
        repeats: bool,
        batch: u64,
    ) -> bool {
        let Some(clip) = find(player, name) else {
            return false;
        };
        let own = moves(player, &clip);
        let mut layer = None;
        self.lanes.retain(|lane| {
            if lane.clip != clip && moves(player, &lane.clip).is_disjoint(&own) {
                return true;
            }
            if layer.is_none() {
                layer = Some(lane.layer.clone());
            } else {
                player.remove_layer(&lane.layer);
            }
            false
        });
        let layer = layer.unwrap_or_else(|| {
            self.made += 1;
            format!("minigame {}", self.made)
        });
        let looping = if repeats {
            LoopMode::Loop
        } else {
            LoopMode::Once
        };
        // The clip is known.
        _ = player.set_looping(&clip, looping);
        let mut channel = player.layer(&layer);
        channel.set_release(None);
        _ = channel.play_with(&clip, AT_ONCE);
        self.batch = batch;
        self.lanes.push(Lane { layer, clip, batch });
        true
    }

    /// Stop a clip. The model stays as the clip has it at its beginning.
    pub fn stop(&mut self, player: &mut AnimationPlayer, name: &str) {
        for lane in &self.lanes {
            if lane.clip.eq_ignore_ascii_case(name) {
                let mut layer = player.layer(&lane.layer);
                layer.seek(0.0);
                layer.pause();
            }
        }
        if player
            .current()
            .is_some_and(|clip| clip.name.eq_ignore_ascii_case(name))
        {
            player.stop();
        }
    }

    /// After a batch of events: a pose that was not asked for again is over, if anything was asked of the model at all.
    pub fn sweep(&mut self, player: &mut AnimationPlayer, batch: u64) {
        if self.batch != batch {
            return;
        }
        self.lanes.retain(|lane| {
            let is_pose = player
                .clip(&lane.clip)
                .is_some_and(|clip| clip.duration < POSE);
            let stays = lane.batch == batch || !is_pose;
            if !stays {
                player.remove_layer(&lane.layer);
            }
            stays
        });
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use siloxide::asset::{Clip, Model, ModelNode, Pose, Skeleton, Track, TrackValues};
    use siloxide::prelude::*;

    use super::*;

    /// A model of some nodes beside each other, and a clip for each `(name, node, height at its end, seconds)`.
    fn player(clips: &[(&str, &str, f32, f32)]) -> AnimationPlayer {
        let nodes = ["one", "ten"].map(|name| ModelNode {
            name: name.to_owned(),
            ..ModelNode::default()
        });
        let model = Model {
            nodes: nodes.into(),
            roots: vec![0, 1],
            ..Model::default()
        };
        let clips = clips.iter().map(|(name, node, height, seconds)| {
            Arc::new(Clip {
                name: (*name).to_owned(),
                duration: *seconds,
                tracks: vec![Track {
                    target: (*node).to_owned(),
                    times: vec![0.0, seconds.max(1e-4)],
                    values: TrackValues::Translation(vec![Vec3::Y * *height; 2]),
                    step: false,
                }],
                ..Clip::default()
            })
        });
        AnimationPlayer::new(Arc::new(Skeleton::new(&model)), clips)
    }

    fn heights(player: &AnimationPlayer) -> [f32; 2] {
        let mut pose = Pose::new(Arc::clone(player.skeleton()));
        player.apply(&mut pose);
        [0, 1].map(|bone| pose.local(bone).translation.y)
    }

    #[test]
    fn digits_take_each_others_place_and_go_when_they_are_no_longer_asked_for() {
        let mut player = player(&[
            ("One1", "one", 1.0, 0.0),
            ("one2", "one", 2.0, 0.0),
            ("ten3", "ten", 3.0, 0.0),
            ("light", "ten", 5.0, 1.0),
        ]);
        let mut clips = Clips::default();
        assert!(clips.play(&mut player, "one1", false, 1));
        assert!(clips.play(&mut player, "TEN3", false, 1));
        assert!(!clips.play(&mut player, "one4", false, 1));
        clips.sweep(&mut player, 1);
        assert_eq!(heights(&player), [1.0, 3.0]);

        // The next digit replaces the last one, and what is not asked for again goes back.
        clips.play(&mut player, "one2", false, 2);
        clips.sweep(&mut player, 2);
        assert_eq!(heights(&player), [2.0, 0.0]);
        // A batch in which nothing is asked of the model changes nothing.
        clips.sweep(&mut player, 3);
        assert_eq!(heights(&player), [2.0, 0.0]);

        // A clip with a length stays at its end by itself.
        clips.play(&mut player, "light", false, 4);
        player.advance(2.0);
        clips.play(&mut player, "one1", false, 5);
        clips.sweep(&mut player, 5);
        assert_eq!(heights(&player), [1.0, 5.0]);
        clips.stop(&mut player, "Light");
        assert_eq!(heights(&player), [1.0, 5.0]);
    }

    #[test]
    fn a_model_waits_in_its_ready_clip_under_all_others() {
        let mut player = player(&[("ready_01", "one", 4.0, 1.0), ("fire", "ten", 6.0, 0.5)]);
        make_ready(&mut player);
        let mut clips = Clips::default();
        clips.play(&mut player, "fire", true, 1);
        for _ in 0..5 {
            player.advance(0.4);
        }
        assert_eq!(heights(&player), [4.0, 6.0]);
        assert!(player.is_playing());
    }
}
