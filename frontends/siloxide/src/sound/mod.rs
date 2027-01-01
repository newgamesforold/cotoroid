// SPDX-License-Identifier: GPL-3.0-or-later
//! What is heard: the music and the background of an area, voices, and the sounds of things. The core says when; this
//! finds the file and plays it. Its rules are those of `frontends/godot/scripts/audio_frontend.gd`.

mod combat;
pub(crate) mod desk;
pub mod interface;
mod rooms;
mod steps;
mod voices;

use std::collections::BTreeMap;

use cotoroid_frontend::audio_runtime::ScheduledAudio;
use cotoroid_frontend::dialogue_music::ambient_track;
use cotoroid_frontend::object_sounds::{self, ObjectSounds};
use cotoroid_protocol::{
    AmbientCue, AudioTrackView, ConversationId, CoreEvent, DialogueEndReason, DialogueKind,
    DialogueNodeId, DialoguePhase, EntityId, EntityKind, InteractEffect, MusicCue,
    PresentationChange, SoundCue, SoundSwitch,
};
use cotoroid_resources::ResourceType;
use siloxide::InterfaceSounds;
use siloxide::audio::Voice;
use siloxide::prelude::*;

use crate::area::View;
use crate::menu::loading::Veiled;
use crate::play::{Play, from_core};
use crate::ui::shown;
use combat::Fights;
use desk::{Desk, HERE, Kind, Way};
use interface::Clicks;
use rooms::Echo;
use steps::Steps;
use voices::Cries;

pub use desk::{Hush, Volumes};

const TICKS: f64 = 60.0;
/// How far a mouth is above the ground, in metres.
const MOUTH: f32 = 1.7;
/// The loudest that the core's volumes get.
const LOUDEST: f32 = 127.0;

/// A line that is being said.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    /// Which line of a conversation it is. `None` for a remark in passing.
    pub node: Option<DialogueNodeId>,
    /// The name of its file, which its lips have too.
    pub name: String,
    /// How much of it has been heard, and how long it is, in seconds.
    pub position: f64,
    pub length: f64,
}

/// A resource of the tree with what is being said, for lips and for the words on the screen. It is brought up to date once a frame.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Spoken {
    /// Of a conversation. A line can go on under later ones that have no voice of their own.
    pub line: Option<Line>,
    /// Of someone who says something in passing, and who that is.
    pub bark: Option<(EntityId, Line)>,
    /// They wait, such as while a page is open.
    pub is_held: bool,
}

/// A voice, and what it says.
#[derive(Debug)]
struct Speech {
    voice: Voice,
    line: Line,
}

impl Speech {
    /// How far it is, or nothing once it is over.
    fn now(&self) -> Option<Line> {
        (!self.voice.is_finished()).then(|| Line {
            position: self.voice.audible_position(),
            ..self.line.clone()
        })
    }
}

/// The sounds of a visual effect that lasts.
#[derive(Debug)]
struct Lasting {
    /// The core's number of it, if the core says when it ends.
    kept: Option<u64>,
    holder: Option<EntityId>,
    /// The tick after which it is over in any case.
    ends: Option<u64>,
    voice: Option<Voice>,
    /// What is heard when it is over.
    after: String,
    place: Vec3,
}

/// A sound that a sound object plays.
#[derive(Debug)]
struct Playing {
    voice: Voice,
    volume: f32,
    /// Where it is, as seen from the object. `None` if it is heard everywhere.
    at: Option<Vec3>,
}

/// The behaviour that plays everything. Nodes that come later in the tree see the same events.
#[derive(Debug)]
pub struct Sounds {
    desk: Desk,
    steps: Steps,
    fights: Fights,
    cries: Cries,
    echo: Echo,
    clicks: Clicks,
    /// Which game and which of its modules this is.
    serial: Option<(u64, u64)>,
    /// What happened in a new module before it was there to be heard.
    arrival: Vec<CoreEvent>,

    music: Option<Voice>,
    track: Option<String>,
    has_music: bool,
    /// The seconds between two times the music is played, and how many of them are left.
    delay: f64,
    rest: Option<f64>,
    battle: Option<Voice>,
    battle_track: Option<String>,
    is_battle: bool,
    /// The music that a conversation brought.
    talk_music: Option<(ConversationId, Voice)>,
    ambient: Option<Voice>,
    ambient_track: Option<String>,

    /// The line that is spoken.
    line: Option<Speech>,
    bark: Option<(EntityId, Speech)>,
    /// What the sound objects play, and what scripts have set for them.
    objects: BTreeMap<EntityId, Vec<Playing>>,
    volumes: BTreeMap<EntityId, f32>,
    pitches: BTreeMap<EntityId, f32>,
    lasting: Vec<Lasting>,
    of_objects: BTreeMap<EntityId, ObjectSounds>,
}

/// Add the sound of the game under `parent`, after the area. Needs the resource [`Audio`].
pub fn spawn(tree: &mut Tree, parent: NodeId) -> Result<NodeId, BoxError> {
    let audio = tree
        .resource::<Audio>()
        .ok_or("there is nothing to play sounds on")?
        .clone();
    let node = tree.spawn(parent, "sounds");
    let desk = Desk::new(audio);
    let volumes = tree.resource::<Volumes>().copied().unwrap_or_default();
    desk.set_volumes(&volumes);
    tree.insert_resource(volumes);
    tree.insert_resource(Hush::default());
    tree.insert_resource(Spoken::default());
    let sounds = Sounds {
        echo: Echo::new(&desk),
        desk,
        steps: Steps::default(),
        fights: Fights::default(),
        cries: Cries::new(tree, node),
        clicks: Clicks::default(),
        serial: None,
        arrival: Vec::new(),
        music: None,
        track: None,
        has_music: false,
        delay: 0.0,
        rest: None,
        battle: None,
        battle_track: None,
        is_battle: false,
        talk_music: None,
        ambient: None,
        ambient_track: None,
        line: None,
        bark: None,
        objects: BTreeMap::new(),
        volumes: BTreeMap::new(),
        pitches: BTreeMap::new(),
        lasting: Vec::new(),
        of_objects: BTreeMap::new(),
    };
    tree.attach(node, sounds);
    Ok(node)
}

impl Behavior for Sounds {
    fn process(&mut self, tree: &mut Tree, _: NodeId, delta: f32) {
        let is_ready = tree.resource::<View>().is_some_and(|view| view.ready);
        let over = shown(tree);
        if let Some(volumes) = tree.resource::<Volumes>() {
            self.desk.set_volumes(volumes);
        }
        // Under the loading screen, all that is of the world waits, as it does during a film.
        let is_hushed = tree.resource::<Hush>().is_some_and(|hush| hush.0)
            || tree.resource::<Veiled>().is_some_and(|veiled| veiled.0);
        tree.with_resource::<Play, _>(|play, tree| {
            if is_ready {
                self.play(tree, play, delta, is_hushed);
            } else {
                self.silence();
                self.keep_arrival(&play.events);
            }
        });
        self.clicks.update(tree, &self.desk, over);
        let is_held = tree
            .resource::<Play>()
            .is_some_and(|play| play.stepper.clock_is_held());
        let spoken = Spoken {
            line: self.line.as_ref().and_then(Speech::now),
            bark: self
                .bark
                .as_ref()
                .and_then(|(who, speech)| Some((*who, speech.now()?))),
            is_held: is_held || is_hushed,
        };
        if tree.resource::<Spoken>() != Some(&spoken) {
            tree.insert_resource(spoken);
        }
    }

    fn exit(&mut self, tree: &mut Tree, _: NodeId) {
        self.silence();
        self.desk.close();
        tree.remove_resource::<Spoken>();
        tree.remove_resource::<InterfaceSounds>();
    }
}

fn stop(voice: &mut Option<Voice>) {
    if let Some(voice) = voice.take() {
        voice.stop();
    }
}

fn stop_all(sounds: Option<Vec<Playing>>) {
    for sound in sounds.into_iter().flatten() {
        sound.voice.stop();
    }
}

fn resource(tracks: &[AudioTrackView], id: Option<i32>) -> Option<String> {
    tracks
        .iter()
        .find(|track| Some(track.id) == id)?
        .resource
        .clone()
        .filter(|name| !name.is_empty())
}

fn music_track(play: &Play, id: Option<i32>) -> Option<String> {
    resource(&play.module()?.audio.music_tracks, id)
}

fn background_track(play: &Play, id: Option<i32>) -> Option<String> {
    resource(&play.module()?.audio.ambient_tracks, id)
}

/// The sound objects that are on: by themselves, unless a script has changed that.
fn playing(play: &Play) -> Vec<EntityId> {
    let changed = &play.stepper.snapshot().presentation.sounds;
    let objects = play
        .module()
        .map(|module| module.entities.as_slice())
        .unwrap_or_default()
        .iter();
    let objects = objects.filter(|object| {
        let changed = changed
            .iter()
            .find(|sound| sound.entity == object.id)
            .map(|sound| sound.playing);
        object
            .sound_audio
            .as_ref()
            .is_some_and(|audio| changed.unwrap_or(audio.active))
    });
    objects.map(|object| object.id).collect()
}

/// The sounds that the kind of a door or of something placed has.
fn sounds_of(play: &Play, entity: EntityId) -> ObjectSounds {
    let described = play
        .module()
        .and_then(|module| module.entities.iter().find(|one| one.id == entity));
    let template = described.and_then(|one| match one.kind {
        EntityKind::Door => Some((true, one.template.as_deref()?)),
        EntityKind::Placeable => Some((false, one.template.as_deref()?)),
        _ => None,
    });
    let sounds =
        template.map(|(is_door, name)| object_sounds::resolve(&play.audio.manager, is_door, name));
    sounds.unwrap_or_default()
}

/// Where an entity is, if it is still there.
fn place_of(play: &Play, entity: EntityId) -> Option<Vec3> {
    let index = play
        .stepper
        .index_of(entity)
        .filter(|index| play.stepper.entity_alive(*index))?;
    Some(play.position(index))
}

/// The core's speed of a sound as a factor.
fn rate(milli: u16) -> f32 {
    (f32::from(milli) / 1000.0).clamp(0.5, 2.0)
}

/// The core's volume as a factor.
fn loudness(volume: i32) -> f32 {
    (volume as f32 / LOUDEST).clamp(0.0, 1.0)
}

impl Sounds {
    /// Play what this frame brings.
    fn play(&mut self, tree: &mut Tree, play: &mut Play, delta: f32, is_hushed: bool) {
        let serial = (play.game, play.stepper.module_serial());
        if self.serial != Some(serial) {
            self.begin(play);
            self.clicks.begin(tree, &mut self.desk, play);
            self.serial = Some(serial);
            let arrival = std::mem::take(&mut self.arrival);
            self.hear_all(tree, play, &arrival);
        }
        let events = std::mem::take(&mut play.events);
        self.hear_all(tree, play, &events);
        play.events = events;
        for cue in std::mem::take(&mut play.sounds) {
            self.play_object(play, &cue);
        }

        // Voices and sounds wait while the world does. Music goes on.
        let is_held = play.stepper.clock_is_held();
        self.desk.hold(is_held, is_hushed);
        self.keep_music(play, if is_hushed { 0.0 } else { f64::from(delta) });
        self.keep_lasting(play);
        self.steps.update(tree, &mut self.desk, play, delta);
        self.fights.update(tree, &mut self.desk, play);
        self.cries.update(tree, play, delta);
        self.echo.update(play, delta);
        self.keep_objects(play);
        if let Some((who, speech)) = &self.bark
            && let Some(place) = place_of(play, *who)
        {
            speech.voice.set_position(place + Vec3::Y * MOUTH);
        }
    }

    /// Keep what a change of module brought with it for the new one. What was before the change is of the old one.
    fn keep_arrival(&mut self, events: &[CoreEvent]) {
        let changed = |event: &CoreEvent| matches!(event, CoreEvent::ModuleChanged { .. });
        if let Some(at) = events.iter().rposition(changed) {
            self.arrival = events[at + 1..].to_vec();
        }
    }

    fn hear_all(&mut self, tree: &mut Tree, play: &mut Play, events: &[CoreEvent]) {
        for event in events {
            self.hear(play, event);
        }
        self.cries.hear(&mut self.desk, play, events);
        self.fights.hear(play, events);
        interface::tell(tree, &self.desk, events);
    }

    /// Let the sounds of sound objects go as those do, and stay as loud as the room lets them be.
    fn keep_objects(&mut self, play: &Play) {
        let scale = self.echo.scale();
        self.objects.retain(|entity, sounds| {
            let is_there = place_of(play, *entity).is_some();
            sounds.retain(|sound| {
                if !is_there {
                    sound.voice.stop();
                } else if sound.at.is_none() {
                    sound.voice.set_volume(sound.volume * scale);
                }
                !sound.voice.is_finished()
            });
            !sounds.is_empty()
        });
    }

    /// End everything that belongs to the module.
    fn silence(&mut self) {
        if self.serial.take().is_none() {
            return;
        }
        for voice in [&mut self.music, &mut self.battle, &mut self.ambient] {
            stop(voice);
        }
        self.stop_line();
        self.stop_bark();
        self.steps.end();
        self.fights.end();
        self.cries.end();
        self.echo.end();
        if let Some((_, voice)) = self.talk_music.take() {
            voice.stop();
        }
        for sounds in std::mem::take(&mut self.objects).into_values() {
            stop_all(Some(sounds));
        }
        for lasting in self.lasting.drain(..) {
            lasting.voice.iter().for_each(Voice::stop);
        }
        self.desk.forget();
        self.of_objects.clear();
        self.volumes.clear();
        self.pitches.clear();
    }

    /// Begin with what a module says and what scripts have made of that.
    fn begin(&mut self, play: &mut Play) {
        self.silence();
        let Some(module) = play.module() else { return };
        let (name, area) = (module.module.clone(), module.audio.clone());
        if let Err(error) = play.audio.set_module(&name) {
            log::error!("the sounds of {name}: {error}");
        }
        let state = &play.stepper.snapshot().presentation;
        let (music, ambient) = (state.music, state.ambient);
        let volumes = state
            .sounds
            .iter()
            .filter_map(|sound| Some((sound.entity, loudness(sound.volume?))));
        self.volumes = volumes.collect();
        let line = play
            .stepper
            .dialogue()
            .filter(|talk| matches!(talk.phase, DialoguePhase::Speaking { .. }));
        let line = line.and_then(|talk| Some((talk.voice_resref.clone()?, talk.node)));

        // There is no clock for the time of day: it is always day.
        let music_track = |id: Option<i32>| resource(&area.music_tracks, id);
        self.track = music_track(music.day_track).or_else(|| music_track(area.music_day));
        self.battle_track =
            music_track(music.battle_track).or_else(|| music_track(area.music_battle));
        let ambient_track = |id: Option<i32>| resource(&area.ambient_tracks, id);
        self.ambient_track =
            ambient_track(ambient.day_track).or_else(|| ambient_track(area.ambient_day));
        self.desk
            .music
            .set_volume(f32::from(music.volume_permille.unwrap_or(1000)) / 1000.0);
        self.desk.ambient.set_volume(loudness(
            ambient
                .day_volume
                .or(area.ambient_day_volume)
                .unwrap_or(127),
        ));
        self.delay = f64::from(music.delay.or(area.music_delay).unwrap_or(0).max(0)) / 1000.0;
        self.has_music = music.background != SoundSwitch::Stopped;
        self.is_battle = false;
        self.start_music(play);
        if ambient.switch != SoundSwitch::Stopped {
            self.start_ambient(play);
        }
        if let Some((line, node)) = line {
            self.speak(play, &line, node);
        }
        self.steps.begin(play);
        self.cries.begin(play);
        self.echo.begin(play);
        for entity in playing(play) {
            self.start_object(play, entity);
        }
    }

    /// Play a sound of the world once.
    fn once(&mut self, play: &mut Play, name: &str, way: Way) -> Option<Voice> {
        self.desk.play(play, Kind::Effects, name, way)
    }

    fn speak(&mut self, play: &mut Play, name: &str, node: DialogueNodeId) {
        self.stop_line();
        self.line = self.speech(play, name, Some(node), HERE);
    }

    fn speech(
        &mut self,
        play: &mut Play,
        name: &str,
        node: Option<DialogueNodeId>,
        way: Way,
    ) -> Option<Speech> {
        let voice = self.desk.play(play, Kind::Voices, name, way)?;
        let length = self
            .desk
            .file(play, name)
            .map_or(0.0, |sound| sound.duration());
        let line = Line {
            node,
            name: name.to_owned(),
            position: 0.0,
            length,
        };
        Some(Speech { voice, line })
    }

    fn stop_line(&mut self) {
        if let Some(speech) = self.line.take() {
            speech.voice.stop();
        }
    }

    fn stop_bark(&mut self) {
        if let Some((_, speech)) = self.bark.take() {
            speech.voice.stop();
        }
    }

    /// Someone says something in passing. The words are in the talk table, and the voice with them.
    fn bark(&mut self, play: &mut Play, who: EntityId, words: i32) {
        self.stop_bark();
        let words = u32::try_from(words).ok();
        let talk = play.stepper.world.talk_table();
        let name = words.and_then(|words| talk?.sound_resref(words));
        let place = place_of(play, who);
        if let (Some(name), Some(place)) = (name, place) {
            let way = Way::at(place + Vec3::Y * MOUTH, 3.0, 40.0);
            self.bark = self
                .speech(play, &name, None, way)
                .map(|speech| (who, speech));
        }
    }

    fn start_music(&mut self, play: &mut Play) {
        self.rest = None;
        stop(&mut self.music);
        // A conversation's own music is on. The area's begins again after it.
        if !self.has_music || self.is_battle || self.talk_music.is_some() {
            return;
        }
        self.music = self
            .track
            .clone()
            .and_then(|track| self.desk.play(play, Kind::Music, &track, HERE));
    }

    fn start_battle(&mut self, play: &mut Play) {
        stop(&mut self.battle);
        self.battle = self
            .battle_track
            .clone()
            .and_then(|track| self.desk.play(play, Kind::Music, &track, HERE.repeating()));
    }

    fn start_ambient(&mut self, play: &mut Play) {
        stop(&mut self.ambient);
        self.ambient = self.ambient_track.clone().and_then(|track| {
            self.desk
                .play(play, Kind::Ambient, &track, HERE.repeating())
        });
    }

    /// Change between the music of the area and that of a fight, and play the area's again after its pause.
    fn keep_music(&mut self, play: &mut Play, delta: f64) {
        let is_battle = play
            .stepper
            .snapshot()
            .presentation
            .music
            .battle_music_active;
        if is_battle != self.is_battle {
            self.is_battle = is_battle;
            stop(&mut self.battle);
            stop(&mut self.music);
            if is_battle {
                self.start_battle(play)
            } else {
                self.start_music(play)
            }
        }
        if self.music.as_ref().is_some_and(Voice::is_finished) {
            self.music = None;
            self.rest = Some(self.delay);
        }
        if let Some(rest) = &mut self.rest {
            *rest -= delta;
            if *rest <= 0.0 {
                self.start_music(play);
            }
        }
    }

    fn hear(&mut self, play: &mut Play, event: &CoreEvent) {
        match event {
            // A bark is heard beside the conversation that goes on.
            CoreEvent::DialogueStarted {
                conversation,
                dialogue,
                kind,
                ..
            } if *kind != DialogueKind::Bark => {
                self.stop_line();
                self.start_talk_music(play, *conversation, dialogue);
            }
            // A line without a voice does not end the one before: some go on under several.
            CoreEvent::DialogueNodeEntered {
                node,
                voice_resref: Some(voice),
                ..
            } if !voice.is_empty() => {
                self.speak(play, voice, *node);
            }
            CoreEvent::DialogueNodeSkipped { .. } => self.stop_line(),
            CoreEvent::DialogueEnded {
                conversation,
                reason,
                ..
            } => {
                self.end_talk_music(play, *conversation);
                let is_cut = matches!(
                    reason,
                    DialogueEndReason::PlayerAbort
                        | DialogueEndReason::OwnerGone
                        | DialogueEndReason::ContentChanged
                );
                if is_cut {
                    self.stop_line();
                }
            }
            CoreEvent::Presentation { change, .. } => self.present(play, change),
            CoreEvent::EffectRemoved { effect, .. } => {
                if let Some(place) = self
                    .lasting
                    .iter()
                    .position(|lasting| lasting.kept == Some(*effect))
                {
                    let lasting = self.lasting.remove(place);
                    self.end(play, &lasting);
                }
            }
            CoreEvent::OpenStateChanged { entity, open, .. } => {
                self.of_object(play, *entity, |sounds| {
                    if *open {
                        &sounds.opened
                    } else {
                        &sounds.closed
                    }
                });
            }
            CoreEvent::InteractionCompleted { target, effect, .. } => match effect {
                InteractEffect::Locked => self.of_object(play, *target, |sounds| &sounds.locked),
                InteractEffect::Used => self.of_object(play, *target, |sounds| &sounds.used),
                _ => {}
            },
            _ => {}
        }
    }

    fn present(&mut self, play: &mut Play, change: &PresentationChange) {
        match change {
            PresentationChange::Music { cue } => self.change_music(play, cue),
            PresentationChange::Ambient { cue } => match cue {
                AmbientCue::Play => self.start_ambient(play),
                AmbientCue::Stop => stop(&mut self.ambient),
                AmbientCue::DayTrack(track) => {
                    self.ambient_track = background_track(play, Some(*track));
                    if self.ambient_track.is_some() {
                        self.start_ambient(play);
                    }
                }
                AmbientCue::DayVolume(volume) => self.desk.ambient.set_volume(loudness(*volume)),
                // There is no night.
                _ => {}
            },
            PresentationChange::NamedSound { name, caller } => {
                if let Some(place) = place_of(play, *caller) {
                    // Where the engine of the other frontend has its defaults.
                    self.once(play, name, Way::at(place, 10.0, 0.0));
                }
            }
            PresentationChange::Bark { entity, strref } => self.bark(play, *entity, *strref),
            PresentationChange::Sound { entity, cue } => self.change_object(play, *entity, cue),
            PresentationChange::VisualEffectAtLocation {
                effect,
                position,
                permanent,
                ticks,
                ..
            } => {
                let ticks = (*ticks > 0 && !permanent).then_some(*ticks);
                self.start_effect(play, *effect, from_core(*position), ticks, None, None);
            }
            PresentationChange::VisualEffectOnObject {
                effect,
                entity,
                permanent,
                ticks,
                kept,
                ..
            } => {
                if let Some(place) = place_of(play, *entity) {
                    let ticks = (*ticks > 0 && !permanent).then_some(*ticks);
                    self.start_effect(play, *effect, place + Vec3::Y, ticks, *kept, Some(*entity));
                }
            }
            _ => {}
        }
    }

    fn change_music(&mut self, play: &mut Play, cue: &MusicCue) {
        match cue {
            MusicCue::BackgroundPlay => {
                self.has_music = true;
                self.start_music(play);
            }
            MusicCue::BackgroundStop => {
                self.has_music = false;
                self.rest = None;
                stop(&mut self.music);
            }
            MusicCue::BackgroundDay(track) => {
                self.track = music_track(play, Some(*track));
                self.start_music(play);
            }
            MusicCue::BackgroundDelay(delay) => self.delay = f64::from(*delay.max(&0)) / 1000.0,
            MusicCue::BattleTrack(track) => {
                self.battle_track = music_track(play, Some(*track));
                if self.is_battle {
                    self.start_battle(play);
                }
            }
            MusicCue::Volume(volume) => self
                .desk
                .music
                .set_volume((f32::from(*volume) / 1000.0).min(1.0)),
            // Whether there is music for a fight is read from the snapshot. There is no night.
            _ => {}
        }
    }

    /// Some conversations bring their own music. The area's waits meanwhile.
    fn start_talk_music(&mut self, play: &mut Play, conversation: ConversationId, dialogue: &str) {
        let file = play.audio.read(dialogue, ResourceType::Dlg).ok().flatten();
        let Some(track) = file.and_then(|file| ambient_track(&file)) else {
            return;
        };
        let Some(voice) = self.desk.play(play, Kind::Music, &track, HERE.repeating()) else {
            return;
        };
        if let Some((_, before)) = self.talk_music.replace((conversation, voice)) {
            before.stop();
        }
        if let Some(music) = &self.music {
            music.pause();
        }
    }

    fn end_talk_music(&mut self, play: &mut Play, conversation: ConversationId) {
        let Some((_, voice)) = self.talk_music.take_if(|(whose, _)| *whose == conversation) else {
            return;
        };
        voice.stop();
        match &self.music {
            Some(music) => music.resume(),
            None => self.start_music(play),
        }
    }

    /// Play what a sound object begins with.
    fn start_object(&mut self, play: &mut Play, entity: EntityId) {
        if let Some(cue) = play.start_sound(entity) {
            self.play_object(play, &cue);
        }
    }

    fn play_object(&mut self, play: &mut Play, cue: &ScheduledAudio) {
        let Some(name) = cue.settings.resources.get(cue.cue.resource_index).cloned() else {
            return;
        };
        let Some(place) = place_of(play, cue.entity) else {
            return;
        };
        let mut way = Way {
            volume: self
                .volumes
                .get(&cue.entity)
                .copied()
                .unwrap_or_else(|| loudness(cue.cue.volume.into())),
            pitch: self
                .pitches
                .get(&cue.entity)
                .copied()
                .unwrap_or(f32::from(cue.cue.pitch_milli) / 1000.0),
            repeats: cue.settings.resources.len() == 1 && cue.settings.continuous,
            ..HERE
        };
        let mut at = None;
        if cue.positional {
            let (x, y) = cue.cue.position_offset_mm.unwrap_or_default();
            let offset = Vec3::new(x as f32, cue.elevation_mm as f32, -y as f32) / 1000.0;
            let metres = |millimetres: u32| millimetres as f32 / 1000.0;
            at = Some(offset);
            way.place = Some(desk::at(
                place + offset,
                metres(cue.min_distance_mm),
                metres(cue.max_distance_mm),
            ));
        }
        let (volume, pitch) = (way.volume, way.pitch);
        if at.is_none() {
            way.volume *= self.echo.scale();
        }
        match self.once(play, &name, way) {
            Some(voice) => {
                let seconds = self
                    .desk
                    .file(play, &name)
                    .map_or(0.0, |sound| sound.duration());
                let ticks = (seconds / f64::from(pitch.max(0.001)) * TICKS).ceil() as u64;
                play.sound_started(cue.entity, ticks, cue.cue.resource_index);
                self.objects
                    .entry(cue.entity)
                    .or_default()
                    .push(Playing { voice, volume, at });
            }
            None => play.sound_failed(cue.entity, cue.cue.tick, cue.cue.resource_index),
        }
    }

    fn change_object(&mut self, play: &mut Play, entity: EntityId, cue: &SoundCue) {
        match cue {
            SoundCue::Play => {
                stop_all(self.objects.remove(&entity));
                play.set_sound_active(entity, true);
                self.start_object(play, entity);
                return;
            }
            SoundCue::Stop => {
                play.set_sound_active(entity, false);
                stop_all(self.objects.remove(&entity));
                return;
            }
            SoundCue::FadeAndStop { .. } => play.set_sound_active(entity, false),
            SoundCue::Volume(volume) => {
                self.volumes.insert(entity, loudness(*volume));
            }
            SoundCue::PlaybackRate { rate_milli } => {
                self.pitches.insert(entity, rate(*rate_milli));
            }
            _ => {}
        }
        for sound in self.objects.get_mut(&entity).into_iter().flatten() {
            let voice = &sound.voice;
            match cue {
                SoundCue::FadeAndStop { ticks } => voice.fade_out(*ticks as f64 / TICKS),
                SoundCue::Volume(volume) => {
                    sound.volume = loudness(*volume);
                    voice.set_volume(sound.volume);
                }
                SoundCue::PlaybackRate { rate_milli } => voice.set_pitch(rate(*rate_milli)),
                SoundCue::Position { position } => {
                    let offset = sound.at.unwrap_or_default();
                    voice.set_position(from_core(*position) + offset);
                }
                _ => {}
            }
        }
    }

    /// Play a sound of a door or of something placed, which its kind has in a table.
    fn of_object(
        &mut self,
        play: &mut Play,
        entity: EntityId,
        which: impl Fn(&ObjectSounds) -> &String,
    ) {
        let Some(place) = place_of(play, entity) else {
            return;
        };
        let sounds = self
            .of_objects
            .entry(entity)
            .or_insert_with(|| sounds_of(play, entity));
        let name = which(sounds).clone();
        self.once(play, &name, Way::at(place, 3.0, 40.0));
    }

    /// The sounds of a visual effect: when it begins, while it lasts and when it ends.
    fn start_effect(
        &mut self,
        play: &mut Play,
        effect: i32,
        place: Vec3,
        ticks: Option<u64>,
        kept: Option<u64>,
        holder: Option<EntityId>,
    ) {
        let sounds = play.stepper.visual_effect_sounds(effect.into());
        let way = Way::at(place, 4.0, 60.0);
        self.once(play, &sounds.impact, way.clone());
        // Nothing says when one ends that is neither kept nor timed.
        if kept.is_none() && ticks.is_none() {
            if sounds.impact.is_empty() {
                self.once(play, &sounds.duration, way);
            }
            return;
        }
        if sounds.duration.is_empty() && sounds.cessation.is_empty() {
            return;
        }
        // The core says when a kept one ends. If that does not come, it ends a second late.
        let late = if kept.is_some() { TICKS as u64 } else { 0 };
        let voice = self.once(play, &sounds.duration, way.repeating());
        self.lasting.push(Lasting {
            kept,
            holder: kept.and(holder),
            ends: ticks.map(|ticks| play.stepper.tick().0 + ticks + late),
            voice,
            after: sounds.cessation.clone(),
            place,
        });
    }

    fn end(&mut self, play: &mut Play, lasting: &Lasting) {
        lasting.voice.iter().for_each(Voice::stop);
        self.once(play, &lasting.after, Way::at(lasting.place, 4.0, 60.0));
    }

    /// Move the sounds of effects with those who have them, and end those whose time has come.
    fn keep_lasting(&mut self, play: &mut Play) {
        let now = play.stepper.tick().0;
        for mut lasting in std::mem::take(&mut self.lasting) {
            if let Some(holder) = lasting.holder {
                let Some(place) = place_of(play, holder) else {
                    lasting.voice.iter().for_each(Voice::stop);
                    continue;
                };
                lasting.place = place + Vec3::Y;
                lasting
                    .voice
                    .iter()
                    .for_each(|voice| voice.set_position(lasting.place));
            }
            if lasting.ends.is_some_and(|ends| now >= ends) {
                self.end(play, &lasting);
            } else {
                self.lasting.push(lasting);
            }
        }
    }
}
