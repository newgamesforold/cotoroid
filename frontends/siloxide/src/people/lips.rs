// SPDX-License-Identifier: GPL-3.0-or-later
//! Lips that follow what is said, as `frontends/godot/scripts/mouth_sync.gd` has them.
//!
//! A LIP file has a row of times with a shape for each. The converter bakes the shapes from the clip `talk`, one clip for
//! each. The lips have a clock of their own: they begin with the voice, and do not mind if it ends sooner. That is the
//! original's way; what the setting for enhanced lips changes is in `cotoroid_frontend::lip_style`.

use std::path::PathBuf;
use std::sync::Arc;
use std::thread::JoinHandle;

use cotoroid_formats::lip::{AdmittedLip, Lip};
use cotoroid_frontend::lip_style::{self, LipStyle, SHAPES, Span};
use cotoroid_frontend::stepper::Stepper;
use cotoroid_protocol::{
    ConversationId, CoreEvent, DialogueEndReason, DialogueKind, DialogueNodeId, DialoguePhase,
    EntityId, PresentationChange,
};
use siloxide::asset::{AnimationPlayer, Clip, Track, TrackValues, Transform};
use siloxide::prelude::*;
use siloxide::world::Rig;

use crate::area::cast::{Cast, Part};
use crate::play::Play;
use crate::settings;
use crate::sound::Spoken;

/// The layer that moves the mouth, over everything else a head does.
pub const LAYER: &str = "mouth";
const TALK: &str = "talk";
/// How the converter calls the shapes.
const BAKED: &str = "__cotoroid_lip_pose_";
/// The light of what glows. The mouth of a droid is a lamp.
const GLOW: &str = "illum";
/// How long the mouth takes to rest once all is said, in seconds.
const REST: f32 = 0.5;
/// How many frames the lips wait for a voice that does not come.
const PATIENCE: u32 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    /// Until the voice of this line is heard, for so many frames.
    Waits(DialogueNodeId, u32),
    Speaks,
    /// Everything is said, and the mouth comes to rest.
    Rests,
    /// It was cut short. The mouth stays as it is for as long as a blend into `talk` takes, and is then let go at once.
    LetGo,
}

/// The rate at which a voice is decoded for its pauses, in samples a second.
const RATE: u32 = 12_000;

/// The lips of one speaker.
#[derive(Debug)]
struct Mouth {
    who: EntityId,
    style: LipStyle,
    /// The name of its voice, which is told apart by it from what else is heard.
    voice: Option<String>,
    /// Where the pauses of that voice are looked for.
    pauses: Option<JoinHandle<Vec<Span>>>,
    /// The row of shapes has changed since the players were given it.
    is_new: bool,
    /// `None` for a remark in passing.
    conversation: Option<ConversationId>,
    lip: Arc<AdmittedLip>,
    state: State,
    at: f32,
    /// How much the head and the body have of it, and how much of the time until they are let go is left.
    parts: [Hold; 2],
}

#[derive(Debug, Clone, Copy)]
struct Hold {
    strength: f32,
    left: f32,
}

/// Everyone's lips.
#[derive(Debug, Default)]
pub struct Lips {
    mouths: Vec<Mouth>,
    /// The present conversation, if it is one of a single line that nobody waits for.
    remark: Option<ConversationId>,
}

/// Read the first LIP file of some that there is.
fn read(play: &mut Play, names: &[String]) -> Option<Arc<AdmittedLip>> {
    names.iter().find_map(|name| {
        let name = name.trim().to_ascii_lowercase();
        if name.is_empty() {
            return None;
        }
        let lip = match play.audio.resolve_lip(&name) {
            Ok(found) => Lip::parse_optional(&found?.1).map_err(|error| error.to_string()),
            Err(error) => Err(error.to_string()),
        };
        let lip = lip.and_then(|lip| {
            lip.map(|lip| lip.admit().map_err(|reason| reason.to_string()))
                .transpose()
        });
        match lip {
            Ok(lip) => lip.map(Arc::new),
            Err(error) => {
                log::warn!("the lips of {name}: {error}");
                None
            }
        }
    })
}

/// The pauses of the voice in a file. This decodes all of it, so it belongs on a thread of its own.
fn pauses(file: PathBuf) -> Vec<Span> {
    let sound = std::fs::read(&file)
        .map_err(BoxError::from)
        .and_then(|bytes| Ok(Sound::from_bytes(bytes)?));
    match sound {
        Ok(sound) => pauses_of(&sound),
        Err(error) => {
            log::warn!("the pauses of {}: {error}", file.display());
            Vec::new()
        }
    }
}

/// The pauses between the words of a voice.
#[must_use]
pub fn pauses_of(sound: &Sound) -> Vec<Span> {
    let (audio, mut out) = Audio::offline(RATE);
    let _voice = audio.play(sound);
    let frames = out.render((sound.duration() * f64::from(RATE)) as usize);
    lip_style::pauses(
        frames.iter().map(|frame| f32::midpoint(frame[0], frame[1])),
        RATE,
    )
}

/// The tracks of the baked pose of a shape, read from `talk` where the artist keyed it.
fn keyed(tracks: &mut [Track], talk: &Clip, time: f32) {
    for track in tracks {
        let is_turn = matches!(track.values, TrackValues::Rotation(_));
        let own = talk.tracks.iter().find(|own| {
            own.target == track.target
                && match own.values {
                    TrackValues::Rotation(_) => is_turn,
                    TrackValues::Translation(_) => {
                        matches!(track.values, TrackValues::Translation(_))
                    }
                    _ => false,
                }
        });
        let Some(own) = own else { continue };
        let mut place = Transform::default();
        own.apply(time, None, &mut place);
        track.times = vec![0.0];
        track.values = if is_turn {
            TrackValues::Rotation(vec![place.rotation])
        } else {
            TrackValues::Translation(vec![place.translation])
        };
    }
}

/// One shape of the mouth as a clip, made ready at its first use. `None` if this model has no mouth.
fn shape(player: &mut AnimationPlayer, shape: usize, style: LipStyle) -> Option<String> {
    let name = match style {
        LipStyle::Original => format!("mouth {shape}"),
        LipStyle::Enhanced => format!("keyed mouth {shape}"),
    };
    if player.clip(&name).is_some() {
        return Some(name);
    }
    let baked = player.clip(&format!("{BAKED}{shape:02}"));
    let mut tracks = baked.map_or(Vec::new(), |clip| clip.tracks.clone());
    if let Some(talk) = player.clip(TALK) {
        let time = style.pose_time(shape, talk.duration);
        if style == LipStyle::Enhanced {
            keyed(&mut tracks, talk, time);
        }
        tracks.extend(talk.tracks.iter().filter_map(|track| {
            let is_glow = matches!(&track.values, TrackValues::Property(name, _) if name == GLOW);
            let now = is_glow.then(|| track.amount(time, None))??;
            Some(Track::property(&track.target, GLOW, [(0.0, now)]))
        }));
    }
    if tracks.is_empty() {
        return None;
    }
    player.insert(Arc::new(Clip {
        name: name.clone(),
        tracks,
        ..Clip::default()
    }));
    Some(name)
}

/// Let a player go through a whole row of shapes. It is told in every frame where in it the mouth is.
pub fn start(player: &mut AnimationPlayer, lip: &AdmittedLip, style: LipStyle) -> bool {
    let shapes: Option<Vec<_>> = (0..SHAPES).map(|own| shape(player, own, style)).collect();
    let Some(shapes) = shapes else { return false };
    let row = lip.times.iter().zip(&lip.shapes);
    let row: Vec<_> = row
        .map(|(time, shape)| (*time, shapes[usize::from(*shape).min(SHAPES - 1)].as_str()))
        .collect();
    let mut layer = player.layer(LAYER);
    layer.set_release(None);
    player.play_shapes(LAYER, &row, 0.0).is_ok()
}

impl Mouth {
    /// Move on by some seconds. Returns whether there is still something to do. `blends` are the times that a blend into
    /// `talk` takes for the head and for the body, and `heard` is how much of its voice was heard, while that is.
    fn advance(
        &mut self,
        delta: f32,
        spoken: Option<DialogueNodeId>,
        heard: Option<f32>,
        blends: [f32; 2],
    ) -> bool {
        let next = match heard {
            Some(heard) if self.style == LipStyle::Enhanced => {
                lip_style::follow(self.at, delta, heard)
            }
            _ => self.at + delta,
        };
        match self.state {
            State::Waits(node, frames) => {
                if spoken != Some(node) && frames < PATIENCE {
                    self.state = State::Waits(node, frames + u32::from(delta > 0.0));
                    return true;
                }
                self.state = State::Speaks;
            }
            State::Speaks => {
                self.at = next.min(self.lip.length);
                if self.at >= self.lip.length {
                    self.state = State::Rests;
                }
            }
            State::Rests => {
                for part in &mut self.parts {
                    part.strength = (part.strength - delta / REST).max(0.0);
                }
            }
            State::LetGo => {
                self.at = next.min(self.lip.length);
                for (part, blend) in self.parts.iter_mut().zip(blends) {
                    let step = if blend > 0.0 { delta / blend } else { 1.0 };
                    part.left = (part.left - step).max(0.0);
                    part.strength = if part.left > 0.0 { 1.0 } else { 0.0 };
                }
                if self.at >= self.lip.length {
                    // It was nearly at its end, and comes to rest from here.
                    self.state = State::Rests;
                    for part in &mut self.parts {
                        part.strength = part.left;
                    }
                }
            }
        }
        self.parts.iter().any(|part| part.strength > 0.0)
    }

    /// Shut the mouth in the pauses of its voice, once they are found.
    fn shut_in_pauses(&mut self) {
        let Some(search) = self.pauses.take_if(|search| search.is_finished()) else {
            return;
        };
        let pauses = search.join().unwrap_or_default();
        if pauses.is_empty() {
            return;
        }
        let (times, shapes) = lip_style::shut_in_pauses(&self.lip.times, &self.lip.shapes, &pauses);
        self.lip = Arc::new(AdmittedLip {
            length: self.lip.length,
            times,
            shapes,
        });
        self.is_new = true;
    }

    fn let_go(&mut self) {
        if !matches!(self.state, State::Rests | State::LetGo) {
            self.state = State::LetGo;
        }
    }

    /// Give the head and the body the present shape.
    fn show(&self, tree: &mut Tree, parts: &[Option<Part>; 2]) {
        for (part, hold) in parts.iter().zip(&self.parts) {
            let Some(rig) = part
                .as_ref()
                .and_then(|part| tree.get_mut::<Rig>(part.node))
            else {
                continue;
            };
            if self.is_new {
                rig.player.remove_layer(LAYER);
            }
            let is_there = rig.player.layers().any(|layer| layer == LAYER);
            if hold.strength <= 0.0 {
                rig.player.remove_layer(LAYER);
                continue;
            }
            // Also for a head that came later than the words.
            if !is_there && !start(&mut rig.player, &self.lip, self.style) {
                continue;
            }
            let mut layer = rig.player.layer(LAYER);
            layer.pause();
            layer.seek(self.at);
            layer.set_strength(hold.strength, 0.0);
        }
    }
}

/// The head and the body of someone, who both can have a mouth.
fn parts(tree: &Tree, who: EntityId) -> [Option<Part>; 2] {
    let member = tree.resource::<Cast>().and_then(|cast| cast.find(who));
    member.map_or([None, None], |member| {
        [member.head.clone(), member.body.clone()]
    })
}

impl Lips {
    /// Everyone's mouth goes back to what it does otherwise, at once.
    pub fn end(&mut self, tree: &mut Tree) {
        for mouth in std::mem::take(&mut self.mouths) {
            close(tree, mouth.who);
        }
        self.remark = None;
    }

    /// Go on with a line that was being said when the game was saved.
    pub fn begin(&mut self, tree: &mut Tree, play: &mut Play) {
        self.end(tree);
        let Some(talk) = play
            .stepper
            .dialogue()
            .filter(|talk| matches!(talk.phase, DialoguePhase::Speaking { .. }))
            .cloned()
        else {
            return;
        };
        let is_remark = talk.kind == DialogueKind::Bark;
        self.remark = is_remark.then_some(talk.conversation);
        let waits = talk.voice_resref.as_ref().map(|_| talk.node);
        let line = (Some(talk.conversation), waits.filter(|_| !is_remark));
        self.speak(
            tree,
            play,
            talk.speaker,
            &talk.lip_resrefs,
            line,
            talk.voice_resref,
        );
    }

    /// Begin a line. It waits for the voice of a node if one is given.
    fn speak(
        &mut self,
        tree: &mut Tree,
        play: &mut Play,
        who: Option<EntityId>,
        names: &[String],
        (conversation, waits): (Option<ConversationId>, Option<DialogueNodeId>),
        voice: Option<String>,
    ) {
        let Some(who) = who.filter(|who| is_there(&play.stepper, *who)) else {
            return;
        };
        let Some(lip) = read(play, names) else { return };
        if self.mouths.iter().any(|mouth| mouth.who == who) {
            self.mouths.retain(|mouth| mouth.who != who);
            close(tree, who);
        }
        let style = LipStyle::from_key(&settings::choice(tree, "dialogue.lip_sync"));
        let voice = voice.map(|name| name.trim().to_ascii_lowercase());
        let search = voice.as_ref().filter(|_| style == LipStyle::Enhanced);
        let pauses = search.and_then(|name| {
            let (provider, bytes) = play.audio.resolve(name).ok()??;
            let file = play.audio_cache.prepare(name, &provider, &bytes).ok()?.path;
            Some(std::thread::spawn(move || pauses(file)))
        });
        self.mouths.push(Mouth {
            who,
            style,
            voice,
            pauses,
            is_new: false,
            conversation,
            lip,
            state: waits.map_or(State::Speaks, |node| State::Waits(node, 0)),
            at: 0.0,
            parts: [Hold {
                strength: 1.0,
                left: 1.0,
            }; 2],
        });
    }

    fn let_go(&mut self, conversation: ConversationId) {
        for mouth in &mut self.mouths {
            if mouth.conversation == Some(conversation) {
                mouth.let_go();
            }
        }
    }

    fn hear(&mut self, tree: &mut Tree, play: &mut Play, event: &CoreEvent) {
        match event {
            CoreEvent::DialogueStarted {
                conversation, kind, ..
            } => {
                if *kind == DialogueKind::Bark {
                    self.remark = Some(*conversation);
                }
            }
            CoreEvent::DialogueNodeEntered {
                conversation,
                node,
                speaker,
                voice_resref,
                lip_resrefs,
                ..
            } => {
                // Without a line of its own, such as at a change of the camera, the one before goes on.
                if lip_resrefs.is_empty() {
                    return;
                }
                self.let_go(*conversation);
                let has_voice = voice_resref.as_ref().is_some_and(|name| !name.is_empty());
                let waits = has_voice && self.remark != Some(*conversation);
                let line = (Some(*conversation), waits.then_some(*node));
                self.speak(
                    tree,
                    play,
                    *speaker,
                    lip_resrefs,
                    line,
                    voice_resref.clone(),
                );
            }
            CoreEvent::DialogueReplyChosen {
                conversation,
                automatic: false,
                ..
            }
            | CoreEvent::DialogueNodeSkipped { conversation, .. } => self.let_go(*conversation),
            CoreEvent::DialogueEnded {
                conversation,
                reason,
                ..
            } => {
                let is_remark = self.remark == Some(*conversation);
                if !(is_remark && *reason == DialogueEndReason::Finished) {
                    self.let_go(*conversation);
                }
                if is_remark {
                    self.remark = None;
                }
            }
            CoreEvent::Presentation {
                change: PresentationChange::Bark { entity, strref },
                ..
            } => {
                let talk = play.stepper.world.talk_table();
                let words = u32::try_from(*strref).ok();
                let name = words.and_then(|words| talk?.sound_resref(words));
                let names: Vec<String> = name.into_iter().collect();
                let voice = names.first().cloned();
                self.speak(tree, play, Some(*entity), &names, (None, None), voice);
            }
            _ => {}
        }
    }

    pub fn update(&mut self, tree: &mut Tree, play: &mut Play, delta: f32) {
        let events = std::mem::take(&mut play.events);
        for event in &events {
            self.hear(tree, play, event);
        }
        play.events = events;
        if self.mouths.is_empty() {
            return;
        }
        let spoken = tree.resource::<Spoken>().cloned();
        let spoken = spoken.as_ref();
        let node = spoken.and_then(|spoken| spoken.line.as_ref()?.node);
        let is_held = play.stepper.clock_is_held() || spoken.is_some_and(|spoken| spoken.is_held);
        let delta = if is_held { 0.0 } else { delta };
        self.mouths.retain_mut(|mouth| {
            let parts = parts(tree, mouth.who);
            let blend = |part: &Option<Part>| {
                part.as_ref()
                    .map_or(0.0, |part| part.model.blend_into(TALK))
            };
            let heard = spoken.and_then(|spoken| {
                let remark = spoken.bark.as_ref().filter(|(who, _)| *who == mouth.who);
                let lines = [spoken.line.as_ref(), remark.map(|(_, line)| line)];
                let own = lines.into_iter().flatten().find(|line| {
                    let name = line.name.trim();
                    mouth
                        .voice
                        .as_ref()
                        .is_some_and(|own| own.eq_ignore_ascii_case(name))
                });
                own.map(|line| line.position as f32)
            });
            mouth.shut_in_pauses();
            let goes_on = is_there(&play.stepper, mouth.who)
                && mouth.advance(delta, node, heard, [blend(&parts[0]), blend(&parts[1])]);
            if !goes_on {
                close(tree, mouth.who);
            } else if !matches!(mouth.state, State::Waits(..)) {
                mouth.show(tree, &parts);
                mouth.is_new = false;
            }
            goes_on
        });
    }
}

fn is_there(stepper: &Stepper, who: EntityId) -> bool {
    stepper
        .index_of(who)
        .is_some_and(|index| stepper.entity_alive(index))
}

fn close(tree: &mut Tree, who: EntityId) {
    for part in parts(tree, who).into_iter().flatten() {
        if let Some(rig) = tree.get_mut::<Rig>(part.node) {
            rig.player.remove_layer(LAYER);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mouth(state: State) -> Mouth {
        Mouth {
            who: EntityId {
                index: 0,
                generation: 0,
            },
            style: LipStyle::Original,
            voice: None,
            pauses: None,
            is_new: false,
            conversation: None,
            lip: Arc::new(AdmittedLip {
                length: 1.0,
                times: vec![0.0, 1.0],
                shapes: vec![3, 0],
            }),
            state,
            at: 0.0,
            parts: [Hold {
                strength: 1.0,
                left: 1.0,
            }; 2],
        }
    }

    #[test]
    fn lips_wait_for_the_voice_but_not_for_long() {
        let node = DialogueNodeId(4);
        let mut own = mouth(State::Waits(node, 0));
        assert!(own.advance(0.1, None, None, [0.0; 2]));
        assert_eq!(own.state, State::Waits(node, 1));
        assert!(own.advance(0.1, Some(node), None, [0.0; 2]));
        assert_eq!((own.state, own.at), (State::Speaks, 0.0));

        let mut own = mouth(State::Waits(node, 0));
        for _ in 0..3 {
            own.advance(0.1, None, None, [0.0; 2]);
        }
        assert_eq!(own.state, State::Speaks, "the voice never came");
    }

    #[test]
    fn a_mouth_comes_to_rest_when_all_is_said() {
        let mut own = mouth(State::Speaks);
        assert!(own.advance(1.5, None, None, [0.0; 2]));
        assert_eq!((own.state, own.at), (State::Rests, 1.0));
        assert!(own.advance(0.25, None, None, [0.0; 2]));
        assert!((own.parts[0].strength - 0.5).abs() < 1e-6);
        assert!(!own.advance(0.25, None, None, [0.0; 2]));
    }

    #[test]
    fn a_mouth_that_is_cut_short_holds_on_for_a_blend() {
        let mut own = mouth(State::Speaks);
        own.advance(0.2, None, None, [0.25, 0.0]);
        own.let_go();
        assert!(own.advance(0.1, None, None, [0.25, 0.0]));
        assert_eq!((own.parts[0].strength, own.parts[1].strength), (1.0, 0.0));
        assert!(!own.advance(0.2, None, None, [0.25, 0.0]));
    }

    #[test]
    fn enhanced_lips_keep_time_with_the_voice_and_the_original_ones_do_not() {
        let mut own = mouth(State::Speaks);
        own.advance(0.1, None, Some(0.5), [0.0; 2]);
        assert_eq!(own.at, 0.1);
        own.style = LipStyle::Enhanced;
        own.advance(0.1, None, Some(0.5), [0.0; 2]);
        assert_eq!(own.at, 0.5);
        // Its voice is over, or it has none.
        own.advance(0.1, None, None, [0.0; 2]);
        assert!((own.at - 0.6).abs() < 1e-6);
    }

    #[test]
    fn enhanced_shapes_are_read_at_the_keys_of_the_artist() {
        let at = |x: f32| Vec3::new(x, 0.0, 0.0);
        let jaw = |times, places| Track {
            target: "jaw".to_owned(),
            times,
            values: TrackValues::Translation(places),
            step: false,
        };
        let still = |name: String, x| Clip {
            name,
            tracks: vec![jaw(vec![0.0], vec![at(x)])],
            ..Clip::default()
        };
        let mut player = AnimationPlayer::new(Arc::default(), []);
        for own in 0..SHAPES {
            player.insert(Arc::new(still(
                format!("{BAKED}{own:02}"),
                100.0 + own as f32,
            )));
        }
        let times = (0..SHAPES).map(|own| own as f32 / 30.0).collect();
        let places = (0..SHAPES).map(|own| at(own as f32)).collect();
        player.insert(Arc::new(Clip {
            name: TALK.to_owned(),
            tracks: vec![jaw(times, places)],
            duration: 0.5,
            ..Clip::default()
        }));
        for own in 0..SHAPES {
            for (style, wanted) in [
                (LipStyle::Original, 100.0 + own as f32),
                (LipStyle::Enhanced, own as f32),
            ] {
                let name = shape(&mut player, own, style).expect("a mouth");
                let clip = player.clip(&name).expect("the clip");
                let TrackValues::Translation(values) = &clip.tracks[0].values else {
                    panic!("no place");
                };
                assert!((values[0].x - wanted).abs() < 1e-3, "{style:?} {own}");
            }
        }
    }
}
