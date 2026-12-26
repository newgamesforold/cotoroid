// SPDX-License-Identifier: GPL-3.0-or-later
//! Films, over everything else: those that scripts ask for, those before the title, and those the player wants to see again.
//! The rules are those of `frontends/godot/scripts/movie_screen.gd`. The engine plays them; this reads their format.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::time::Instant;

use cotoroid_formats::bik::BikDecoder;
use cotoroid_frontend::movie_player::{FrameTiming, find_movie};
use cotoroid_resources::ProfileId;
use siloxide::audio::Bus;
use siloxide::movie::{
    MovieDecoder, MovieElement, MovieEnded, MovieFrame, MovieInfo, MovieScaling, Plane, movie,
};
use siloxide::prelude::*;

use super::seen::Seen;
use super::{Part, Telling, black};
use crate::play::Play;

/// Films fill as much of this as they can.
const SHAPE: f32 = 16.0 / 9.0;

/// Where films come from, and how they are shown. A resource of the tree.
#[derive(Debug, Clone, Default)]
pub struct FilmChoices {
    /// The configuration file and the content whose films are played while there is no game, such as in the title. A game knows
    /// its own.
    pub config_file: Option<PathBuf>,
    pub profile: String,
    /// How they are enlarged: the setting `graphics/movie_upscaling`.
    pub scaling: Upscaling,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Upscaling {
    Off,
    Smooth,
    #[default]
    Sharp,
}

impl Upscaling {
    #[must_use]
    pub fn from_setting(value: &str) -> Self {
        match value {
            "off" => Self::Off,
            "smooth" => Self::Smooth,
            _ => Self::Sharp,
        }
    }
}

/// The films that wait although no script asked for them.
#[derive(Debug, Default)]
struct Asked(VecDeque<(String, bool)>);

/// Show films one after the other, such as before the title. Those that cannot be read are left out. While any of them is
/// there, [`is_showing`] is true.
pub fn show(tree: &mut Tree, names: &[&str], can_skip: bool) {
    if let Some(Asked(waiting)) = tree.resource_mut::<Asked>() {
        waiting.extend(names.iter().map(|name| ((*name).to_owned(), can_skip)));
    }
}

/// Whether a film is shown or waits.
#[must_use]
pub fn is_showing(tree: &Tree) -> bool {
    let is_asked = tree
        .resource::<Asked>()
        .is_some_and(|asked| !asked.0.is_empty());
    is_asked || super::tells(tree, Part::Film)
}

/// The film that is shown.
#[derive(Debug)]
struct Shown {
    node: NodeId,
    name: String,
    /// A script asked for it, and the world waits.
    is_of_game: bool,
}

#[derive(Debug)]
struct Films {
    shown: Option<Shown>,
    /// The one that just ended.
    ended: bool,
    bus: Option<Bus>,
}

/// Add films under `root`. They need no game.
pub fn spawn(tree: &mut Tree, root: NodeId) {
    if tree.resource::<FilmChoices>().is_none() {
        tree.insert_resource(FilmChoices::default());
    }
    tree.insert_resource(Asked::default());
    let bus = tree.resource::<Audio>().map(|audio| audio.add_bus("films"));
    let node = tree.add(
        root,
        plain().name("films").fill().mouse(MouseFilter::Ignore),
    );
    tree.attach(
        node,
        Films {
            shown: None,
            ended: false,
            bus,
        },
    );
}

impl Behavior for Films {
    fn process(&mut self, tree: &mut Tree, node: NodeId, _: f32) {
        if std::mem::take(&mut self.ended)
            && let Some(shown) = self.shown.take()
        {
            tree.close_popup(shown.node);
            tree.free_later(shown.node);
            if shown.is_of_game
                && let Some(play) = tree.resource_mut::<Play>()
            {
                play.stepper.movie_done();
            }
            remember(tree, &shown.name);
        }
        let was_showing = super::tells(tree, Part::Film);
        // The next one follows at once, so that the world is not seen between two.
        while self.shown.is_none() {
            let Some((name, can_skip, is_of_game)) = next(tree) else {
                break;
            };
            match self.begin(tree, node, &name, can_skip) {
                Ok(film) => {
                    self.shown = Some(Shown {
                        node: film,
                        name,
                        is_of_game,
                    });
                }
                Err(error) => {
                    // The world must not wait for what never comes.
                    log::warn!("the film {name} cannot be shown: {error}");
                    if is_of_game && let Some(play) = tree.resource_mut::<Play>() {
                        play.stepper.movie_done();
                    }
                }
            }
        }
        let is_showing = self.shown.is_some();
        if is_showing != was_showing {
            hush(tree, is_showing);
            if let Some(play) = tree.resource_mut::<Play>() {
                play.controller.release_all();
            }
        }
        Telling::set(tree, Part::Film, is_showing);
    }

    fn exit(&mut self, tree: &mut Tree, _: NodeId) {
        if self.shown.is_some() {
            hush(tree, false);
        }
        if let Some(bus) = &self.bus {
            bus.remove();
        }
    }
}

impl Films {
    fn begin(
        &self,
        tree: &mut Tree,
        node: NodeId,
        name: &str,
        can_skip: bool,
    ) -> Result<NodeId, String> {
        let film = open(tree, name)?;
        let choices = tree.resource::<FilmChoices>();
        let scaling = match choices.map(|choices| choices.scaling).unwrap_or_default() {
            Upscaling::Off => MovieScaling::Linear,
            Upscaling::Smooth => MovieScaling::Smooth,
            Upscaling::Sharp => MovieScaling::Sharp,
        };
        let mut sound = PlayOptions::default();
        if let (Some(bus), Some(audio)) = (&self.bus, tree.resource::<Audio>()) {
            // The volume of voices is that of films as well, but they go on while the world waits.
            bus.set_volume(audio.bus("voices").map_or(1.0, |voices| voices.volume()));
            sound.bus = Some(bus.clone());
        }
        let mut film = movie(film).scaling(scaling).sound(sound).name("film");
        if can_skip {
            film = film.skip();
        }
        let film = film.on(move |tree, _, ended: &MovieEnded| {
            if let Some(error) = &ended.error {
                log::warn!("a film broke off: {error}");
            }
            tree.tell_later(node, |films: &mut Self, _| films.ended = true);
        });
        let screen = tree.add(node, black().child(aspect(SHAPE).fill().child(film)));
        tree.open_modal(screen, false);
        Ok(screen)
    }
}

/// What is to be shown next, whether it can be skipped, and whether a script asked for it.
fn next(tree: &mut Tree) -> Option<(String, bool, bool)> {
    let of_game = tree.resource::<Play>().and_then(|play| {
        let (name, can_skip) = play.stepper.movie_current()?;
        Some((name.to_owned(), can_skip, true))
    });
    of_game.or_else(|| {
        let (name, can_skip) = tree.resource_mut::<Asked>()?.0.pop_front()?;
        Some((name, can_skip, false))
    })
}

fn open(tree: &Tree, name: &str) -> Result<Film, String> {
    let begin = Instant::now();
    let bytes = if let Some(play) = tree.resource::<Play>() {
        let profile = &play.save_info.profile;
        // The name that a tool gives to content of its own is no profile.
        let known = ProfileId::parse(profile).map_or("", |_| profile.as_str());
        find_movie(play.config_file.as_deref(), Path::new("."), known, name)?
    } else {
        let choices = tree.resource::<FilmChoices>().ok_or("no films here")?;
        let file = choices.config_file.as_deref();
        find_movie(file, Path::new("."), &choices.profile, name)?
    };
    let film = Film::new(bytes)?;
    log::info!("read the film {name} in {:?}", begin.elapsed());
    Ok(film)
}

/// The film was shown, so the title may offer it.
fn remember(tree: &mut Tree, name: &str) {
    let game = tree
        .resource::<Play>()
        .map(|play| play.audio.manager.game().as_str().to_owned());
    let game = game.or_else(|| {
        let choices = tree.resource::<FilmChoices>()?;
        let known = ProfileId::parse(&choices.profile)?;
        Some(known.game().as_str().to_owned())
    });
    if let Some(seen) = tree.resource_mut::<Seen>() {
        seen.add(game.as_deref().unwrap_or("k1"), name);
    }
}

/// Only the film is heard. Voices and sounds wait with the world anyway.
fn hush(tree: &Tree, is_showing: bool) {
    let Some(audio) = tree.resource::<Audio>() else {
        return;
    };
    for bus in ["music", "ambient"] {
        if let Some(bus) = audio.bus(bus) {
            if is_showing {
                bus.pause()
            } else {
                bus.resume()
            }
        }
    }
}

/// Reads a film of the games for the engine.
struct Film {
    decoder: BikDecoder,
    timing: FrameTiming,
    /// How the first of its sound tracks is stored: channels, and samples a second.
    sound: Option<(usize, u32)>,
}

impl Film {
    fn new(bytes: impl Into<std::sync::Arc<[u8]>>) -> Result<Self, String> {
        let decoder = BikDecoder::new(bytes).map_err(|error| error.to_string())?;
        let header = decoder.header();
        let sound = header
            .audio_tracks
            .first()
            .filter(|track| track.channels > 0 && track.sample_rate > 0)
            .map(|track| (usize::from(track.channels), track.sample_rate));
        Ok(Self {
            timing: FrameTiming::new(header.fps_num, header.fps_den),
            sound,
            decoder,
        })
    }
}

impl MovieDecoder for Film {
    fn info(&self) -> MovieInfo {
        let header = self.decoder.header();
        MovieInfo {
            sample_rate: self.sound.map_or(0, |(_, rate)| rate),
            ..MovieInfo::new(header.width, header.height)
        }
    }

    fn read(&mut self, frame: &mut MovieFrame) -> Result<bool, BoxError> {
        loop {
            let index = self.decoder.next_index() as u64;
            let (picture, tracks) = match self.decoder.next_frame() {
                Ok(Some(decoded)) => decoded,
                Ok(None) => return Ok(false),
                // The picture before stays for longer. The film goes on.
                Err(error) => {
                    log::debug!("picture {index} of a film is broken: {error}");
                    continue;
                }
            };
            frame.time = self.timing.pts(index);
            let colors = [picture.width.div_ceil(2), picture.height.div_ceil(2)];
            let plane = |[width, height]: [u32; 2], stride, bytes| Plane {
                width,
                height,
                stride,
                bytes,
            };
            frame.planes = [
                plane([picture.width, picture.height], picture.stride_y, picture.y),
                plane(colors, picture.stride_uv, picture.u),
                plane(colors, picture.stride_uv, picture.v),
            ];
            if let (Some((channels, _)), Some(track)) = (self.sound, tracks.first()) {
                let level = |sample: i16| f32::from(sample) / 32768.0;
                let samples = track.chunks_exact(channels);
                frame.sound.extend(
                    samples.map(|all| [level(all[0]), level(*all.get(1).unwrap_or(&all[0]))]),
                );
            }
            return Ok(true);
        }
    }

    fn rewind(&mut self) -> Result<bool, BoxError> {
        self.decoder.rewind()?;
        Ok(true)
    }
}
