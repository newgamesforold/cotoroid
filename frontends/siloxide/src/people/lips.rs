// SPDX-License-Identifier: GPL-3.0-or-later
//! Lips that follow what is said, as `frontends/godot/scripts/mouth_sync.gd` has them.
//!
//! A LIP file has a row of times with a shape for each. The converter bakes the shapes from the clip `talk`, one clip for
//! each. The lips have a clock of their own: they begin with the voice, and do not mind if it ends sooner. That is the
//! original's way.
//!
//! With the setting for enhanced lips the file has no part in it: the jaw, the lips and the tongue follow the voice and its
//! words (`cotoroid_frontend::speech`). For the games' own voices they came with the program. Those of another are worked
//! out on a thread, for lines that may be spoken soon before they are
//! (`VoicesAhead`), and for the rest when one begins, for which the world waits a moment. Where that cannot be, such as
//! for alien speech, the file is played with what `cotoroid_frontend::lip_style` changes.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread::JoinHandle;

use cotoroid_formats::lip::{AdmittedLip, Lip};
use cotoroid_frontend::lip_style::{self, LipStyle, SHAPES, Span};
use cotoroid_frontend::speech::mouths::{self, Mouths};
use cotoroid_frontend::speech::{self, Head, Heard, Said, Speech};
use cotoroid_frontend::stepper::{Stepper, VoicesAhead};
use cotoroid_protocol::{
    ConversationId, CoreEvent, DialogueEndReason, DialogueKind, DialogueNodeId, DialoguePhase,
    DialogueText, EntityId, PresentationChange,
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
/// How long the mouth takes to join in once it is known how a line is said, in seconds.
const JOIN: f32 = 0.08;
/// How the clip of what a voice says is called, and how many poses it has in a second.
const SAID: &str = "said";
const POSES: f32 = 60.0;
/// How many frames the lips wait for a voice that does not come.
const PATIENCE: u32 = 2;
/// How long a line of a conversation waits, with the world, until it is known how it is said, in seconds.
const HOLD: f32 = 0.15;

/// A voice, and the models of who speaks.
type Key = (String, Vec<Option<PathBuf>>);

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

/// The rate at which a voice is decoded, in samples a second.
const RATE: u32 = 24_000;

/// The lips of one speaker.
#[derive(Debug)]
struct Mouth {
    who: EntityId,
    style: LipStyle,
    /// The name of its voice, which is told apart by it from what else is heard.
    voice: Option<String>,
    /// Where that voice is listened to, and what it is known by.
    listens: Option<JoinHandle<Heard>>,
    key: Option<Key>,
    said: Option<Said>,
    /// How much the mouth has joined in with what is said, from 0 to 1.
    joined: f32,
    /// The row of shapes has changed since the players were given it.
    is_new: bool,
    /// `None` for a remark in passing.
    conversation: Option<ConversationId>,
    /// Without a file there may still be a voice.
    lip: Option<Arc<AdmittedLip>>,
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
    /// What was found in the voices of this module.
    known: BTreeMap<Key, Heard>,
    /// The mouths of the games' voices that came with the program.
    shipped: Option<Arc<Mouths>>,
    ahead: VoicesAhead,
    /// A voice that is listened to before it is heard.
    under: Option<(Key, JoinHandle<Heard>)>,
    /// How long the world still waits for the line that has just begun, in seconds; 0 when it does not.
    hold: f32,
}

/// What is found in a voice, or where it is listened to.
enum Ear {
    Known(Heard),
    Listens(JoinHandle<Heard>),
}

/// Find out what a voice says, if there is one. It is only listened to if that is not known, on a thread.
fn hear(
    play: &mut Play,
    mouths: Option<&Arc<Mouths>>,
    key: &Key,
    text: Option<DialogueText>,
) -> Option<Ear> {
    let (name, models) = key;
    let (provider, bytes) = play.audio.resolve(name).ok()??;
    let asset = play.audio_cache.prepare(name, &provider, &bytes).ok()?;
    let known = mouths.zip(mouths::key(&asset.source_sha256));
    let known = known.filter(|(mouths, own)| mouths.knows(*own));
    if speech::are_measured(models)
        && let Some(heard) = known.and_then(|(mouths, own)| mouths.heard(own, models))
    {
        return Some(Ear::Known(heard));
    }
    let known = known.map(|(mouths, own)| (Arc::clone(mouths), own));
    let text = text.and_then(|text| play.stepper.voice_text(text));
    let models = models.clone();
    Some(Ear::Listens(std::thread::spawn(move || {
        known
            .and_then(|(mouths, own)| mouths.heard(own, &models))
            .unwrap_or_else(|| listen(&asset.path, text.as_deref(), &models))
    })))
}

fn key_of(tree: &Tree, who: EntityId, voice: &str) -> Key {
    let models = parts(tree, who).map(|part| Some(part?.model.file.clone()));
    (voice.trim().to_ascii_lowercase(), models.into())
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

/// Listens to the voice in a file. This decodes all of it, so it belongs on a thread of its own. `models` are the files of
/// the head and the body.
fn listen(file: &Path, text: Option<&str>, models: &[Option<PathBuf>]) -> Heard {
    let sound = std::fs::read(file)
        .map_err(BoxError::from)
        .and_then(|bytes| Ok(Sound::from_bytes(bytes)?));
    match sound {
        Ok(sound) => speech::listen(text, &samples_of(&sound), RATE, models),
        Err(error) => {
            log::warn!("the voice {}: {error}", file.display());
            Heard::default()
        }
    }
}

/// The pauses between the words of a voice.
#[must_use]
pub fn pauses_of(sound: &Sound) -> Vec<Span> {
    lip_style::pauses(samples_of(sound), RATE)
}

/// A sound at `RATE`, as one channel.
fn samples_of(sound: &Sound) -> Vec<f32> {
    let (audio, mut out) = Audio::offline(RATE);
    let _voice = audio.play(sound);
    let frames = out.render((sound.duration() * f64::from(RATE)) as usize);
    let middle = frames.iter().map(|frame| f32::midpoint(frame[0], frame[1]));
    middle.collect()
}

/// Let a player say a whole line. It is told in every frame where in it the mouth is.
pub fn say(player: &mut AnimationPlayer, speech: &Speech, head: &Head) -> bool {
    let Some(clip) = said(player, speech, head) else {
        return false;
    };
    player.insert(Arc::new(clip));
    let mut layer = player.layer(LAYER);
    layer.set_release(None);
    layer.play(SAID).is_ok()
}

fn said(player: &AnimationPlayer, speech: &Speech, head: &Head) -> Option<Clip> {
    let talk = player.clip(TALK)?;
    let count = (speech.length() * POSES).ceil() as usize + 1;
    let times: Vec<f32> = (0..count).map(|at| at as f32 / POSES).collect();
    let poses: Vec<_> = times.iter().map(|time| speech.pose(head, *time)).collect();
    let mut tracks = Vec::new();
    for (at, bone) in poses.first()?.iter().enumerate() {
        // Clips name a node by the way to it.
        let is_it = |target: &str| {
            target
                .rsplit('/')
                .next()
                .is_some_and(|name| name.eq_ignore_ascii_case(&bone.bone))
        };
        let target = talk
            .tracks
            .iter()
            .find(|track| is_it(&track.target))
            .map(|track| track.target.clone())?;
        let places = poses
            .iter()
            .filter_map(|pose| pose[at].place.map(Vec3::from_array))
            .collect::<Vec<_>>();
        let turns = poses
            .iter()
            .filter_map(|pose| pose[at].turn.map(Quat::from_array))
            .collect::<Vec<_>>();
        for values in [
            TrackValues::Translation(places),
            TrackValues::Rotation(turns),
        ] {
            let has_all = match &values {
                TrackValues::Translation(own) => own.len() == count,
                TrackValues::Rotation(own) => own.len() == count,
                _ => false,
            };
            if has_all {
                tracks.push(Track {
                    target: target.clone(),
                    times: times.clone(),
                    values,
                    step: false,
                });
            }
        }
    }
    Some(Clip {
        name: SAID.to_owned(),
        duration: *times.last()?,
        tracks,
        ..Clip::default()
    })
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
    /// How long the mouth moves, in seconds. It is not known while the voice is still listened to.
    fn length(&self) -> f32 {
        match (&self.said, &self.lip) {
            (Some(said), _) => said.speech.length(),
            (None, Some(lip)) => lip.length,
            (None, None) if self.listens.is_some() => f32::INFINITY,
            (None, None) => 0.0,
        }
    }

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
        let length = self.length();
        if self.said.is_some() {
            self.joined = (self.joined + delta / JOIN).min(1.0);
        }
        match self.state {
            State::Waits(node, frames) => {
                if spoken != Some(node) && frames < PATIENCE {
                    self.state = State::Waits(node, frames + u32::from(delta > 0.0));
                    return true;
                }
                self.state = State::Speaks;
            }
            State::Speaks => {
                self.at = next.min(length);
                if self.at >= length {
                    self.state = State::Rests;
                }
            }
            State::Rests => {
                for part in &mut self.parts {
                    part.strength = (part.strength - delta / REST).max(0.0);
                }
            }
            State::LetGo => {
                self.at = next.min(length);
                for (part, blend) in self.parts.iter_mut().zip(blends) {
                    let step = if blend > 0.0 { delta / blend } else { 1.0 };
                    part.left = (part.left - step).max(0.0);
                    part.strength = if part.left > 0.0 { 1.0 } else { 0.0 };
                }
                if self.at >= length {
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

    /// Learn how the line is said once the voice was listened to, or at least where to shut the mouth.
    fn learn(&mut self) -> Option<Heard> {
        let listens = self.listens.take_if(|listens| listens.is_finished())?;
        let heard = listens.join().unwrap_or_default();
        self.take(&heard);
        Some(heard)
    }

    fn take(&mut self, heard: &Heard) {
        self.is_new = true;
        if heard.said.is_some() {
            self.said.clone_from(&heard.said);
            // Known before anything was heard, it needs not join in.
            self.joined = if self.at <= 0.0 { 1.0 } else { 0.0 };
        } else if let Some(lip) = &self.lip {
            let (times, shapes) = lip_style::shut_in_pauses(&lip.times, &lip.shapes, &heard.pauses);
            self.lip = Some(Arc::new(AdmittedLip {
                length: lip.length,
                times,
                shapes,
            }));
        }
    }

    /// Give a player the whole line. `part` is 0 for the head and 1 for the body.
    fn start(&self, player: &mut AnimationPlayer, part: usize) -> bool {
        match (&self.said, &self.lip) {
            (Some(said), _) => said.heads[part]
                .as_ref()
                .is_some_and(|head| say(player, &said.speech, head)),
            // The file has to wait until it is known whether it is needed.
            (None, Some(lip)) => self.listens.is_none() && start(player, lip, self.style),
            (None, None) => false,
        }
    }

    fn let_go(&mut self) {
        if !matches!(self.state, State::Rests | State::LetGo) {
            self.state = State::LetGo;
        }
    }

    /// Give the head and the body the present shape.
    fn show(&self, tree: &mut Tree, parts: &[Option<Part>; 2]) {
        for (index, (part, hold)) in parts.iter().zip(&self.parts).enumerate() {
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
            if !is_there && !self.start(&mut rig.player, index) {
                continue;
            }
            let mut layer = rig.player.layer(LAYER);
            layer.pause();
            layer.seek(self.at);
            let joined = if self.said.is_some() {
                self.joined
            } else {
                1.0
            };
            layer.set_strength(hold.strength * joined, 0.0);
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

    /// Forget all voices: another module can have others of the same names.
    fn forget(&mut self) {
        self.known.clear();
        self.ahead = VoicesAhead::default();
        self.under = None;
        self.hold = 0.0;
    }

    /// Listen to one voice that may be heard soon, if no other is listened to.
    fn prepare(&mut self, tree: &Tree, play: &mut Play) {
        if let Some((key, listens)) = self.under.take_if(|(_, listens)| listens.is_finished()) {
            self.known.insert(key, listens.join().unwrap_or_default());
        }
        let is_busy = self.under.is_some() || self.mouths.iter().any(|own| own.listens.is_some());
        let style = LipStyle::from_key(&settings::choice(tree, "dialogue.lip_sync"));
        if is_busy || style != LipStyle::Enhanced {
            return;
        }
        let Some(line) = self.ahead.next(&play.stepper) else {
            return;
        };
        let key = key_of(tree, line.speaker, &line.voice);
        if key.1.iter().all(Option::is_none) {
            self.ahead.later(line);
            return;
        }
        if self.known.contains_key(&key)
            || (self.shipped.is_none() && play.stepper.voice_text(line.text).is_none())
        {
            return;
        }
        match hear(play, self.shipped.as_ref(), &key, Some(line.text)) {
            Some(Ear::Known(heard)) => _ = self.known.insert(key, heard),
            Some(Ear::Listens(listens)) => self.under = Some((key, listens)),
            None => {}
        }
    }

    /// Whether a line that has just begun is still not known, and that did not take too long yet.
    fn still_waits(&mut self, delta: f32) -> bool {
        let waits = |own: &Mouth| own.listens.is_some() && own.at <= 0.0;
        self.hold -= delta;
        if self.hold <= 0.0 || !self.mouths.iter().any(waits) {
            self.hold = 0.0;
        }
        self.hold > 0.0
    }

    /// Go on with a line that was being said when the game was saved.
    pub fn begin(&mut self, tree: &mut Tree, play: &mut Play) {
        self.end(tree);
        self.forget();
        self.shipped = Mouths::find(&play.cache_dir).map(Arc::new);
        play.stepper.await_voice(false);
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
            (talk.voice_resref, Some(talk.text)),
        );
    }

    /// Begin a line. It waits for the voice of a node if one is given. The last of the parameters is the voice and its words.
    fn speak(
        &mut self,
        tree: &mut Tree,
        play: &mut Play,
        who: Option<EntityId>,
        names: &[String],
        (conversation, waits): (Option<ConversationId>, Option<DialogueNodeId>),
        (voice, text): (Option<String>, Option<DialogueText>),
    ) {
        let Some(who) = who.filter(|who| is_there(&play.stepper, *who)) else {
            return;
        };
        let style = LipStyle::from_key(&settings::choice(tree, "dialogue.lip_sync"));
        let lip = read(play, names);
        if lip.is_none() && (style == LipStyle::Original || voice.is_none()) {
            return;
        }
        if self.mouths.iter().any(|mouth| mouth.who == who) {
            self.mouths.retain(|mouth| mouth.who != who);
            close(tree, who);
        }
        let voice = voice.map(|name| name.trim().to_ascii_lowercase());
        let search = voice.as_ref().filter(|_| style == LipStyle::Enhanced);
        let key = search.map(|name| key_of(tree, who, name));
        let known = key.as_ref().and_then(|key| self.known.get(key)).cloned();
        let ear = key.as_ref().and_then(|key| {
            let under = self.under.take_if(|(own, _)| own == key);
            known
                .map(Ear::Known)
                .or_else(|| Some(Ear::Listens(under?.1)))
                .or_else(|| hear(play, self.shipped.as_ref(), key, text))
        });
        let (known, listens) = match ear {
            Some(Ear::Known(heard)) => (Some(heard), None),
            Some(Ear::Listens(listens)) => (None, Some(listens)),
            None => (None, None),
        };
        let is_said = text.is_some_and(|text| play.stepper.voice_text(text).is_some());
        if waits.is_some() && listens.is_some() && is_said {
            self.hold = HOLD;
            play.stepper.await_voice(true);
        }
        let mut mouth = Mouth {
            who,
            style,
            voice,
            listens,
            key,
            said: None,
            joined: 0.0,
            is_new: false,
            conversation,
            lip,
            state: waits.map_or(State::Speaks, |node| State::Waits(node, 0)),
            at: 0.0,
            parts: [Hold {
                strength: 1.0,
                left: 1.0,
            }; 2],
        };
        if let Some(known) = known {
            mouth.take(&known);
        }
        self.mouths.push(mouth);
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
                text,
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
                    (voice_resref.clone(), Some(*text)),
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
                let text = words.map(|words| DialogueText {
                    strref: Some(words),
                    embedded: false,
                });
                self.speak(
                    tree,
                    play,
                    Some(*entity),
                    &names,
                    (None, None),
                    (voice, text),
                );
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
        self.prepare(tree, play);
        let frame = delta;
        let spoken = tree.resource::<Spoken>().cloned();
        let spoken = spoken.as_ref();
        let node = spoken.and_then(|spoken| spoken.line.as_ref()?.node);
        let is_held = play.stepper.clock_is_held() || spoken.is_some_and(|spoken| spoken.is_held);
        let delta = if is_held { 0.0 } else { delta };
        let known = &mut self.known;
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
            if let Some(heard) = mouth.learn()
                && let Some(key) = mouth.key.take()
            {
                known.insert(key, heard);
            }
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
        if self.hold > 0.0 && !self.still_waits(frame) {
            play.stepper.await_voice(false);
        }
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
            listens: None,
            key: None,
            said: None,
            joined: 0.0,
            is_new: false,
            conversation: None,
            lip: Some(Arc::new(AdmittedLip {
                length: 1.0,
                times: vec![0.0, 1.0],
                shapes: vec![3, 0],
            })),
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
    fn a_mouth_waits_for_what_is_said_and_needs_no_file() {
        let mut own = mouth(State::Speaks);
        own.lip = None;
        own.style = LipStyle::Enhanced;
        own.listens = Some(std::thread::spawn(|| {
            std::thread::sleep(std::time::Duration::from_millis(50));
            Heard::default()
        }));
        assert!(own.advance(1.0, None, None, [0.0; 2]));
        assert_eq!(own.state, State::Speaks, "nobody knows yet how long it is");
        while own.listens.is_some() {
            _ = own.learn();
        }
        // Nothing is said, and there is no file either.
        assert!(own.advance(0.1, None, None, [0.0; 2]));
        assert_eq!(own.state, State::Rests);
    }

    #[test]
    fn the_world_goes_on_after_a_moment_even_if_nobody_knows_how_a_line_is_said() {
        let mut own = mouth(State::Waits(DialogueNodeId(1), 0));
        own.listens = Some(std::thread::spawn(|| {
            std::thread::sleep(std::time::Duration::from_millis(50));
            Heard::default()
        }));
        let mut lips = Lips {
            mouths: vec![own],
            hold: HOLD,
            ..Lips::default()
        };
        assert!(lips.still_waits(0.1));
        assert!(!lips.still_waits(0.1), "that took too long");
        lips.hold = HOLD;
        while lips.mouths[0].listens.is_some() {
            _ = lips.mouths[0].learn();
        }
        assert!(!lips.still_waits(0.01), "it is known");
    }

    #[test]
    fn a_voice_that_says_nothing_leaves_the_file_with_its_pauses_shut() {
        let mut own = mouth(State::Speaks);
        own.lip = Some(Arc::new(AdmittedLip {
            length: 3.0,
            times: vec![0.0, 3.0],
            shapes: vec![3, 3],
        }));
        own.listens = Some(std::thread::spawn(|| Heard {
            said: None,
            pauses: vec![(1.0, 2.0)],
        }));
        while own.listens.is_some() {
            _ = own.learn();
        }
        let lip = own.lip.expect("the file");
        assert!(own.is_new && lip.shapes.contains(&11));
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
