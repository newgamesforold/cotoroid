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
use crate::menu::{self, title::Title};
use crate::play::Play;
use crate::settings;

/// Films fill as much of this as they can.
const SHAPE: f32 = 16.0 / 9.0;

/// A film that is to be shown.
#[derive(Debug)]
struct Wanted {
    name: String,
    can_skip: bool,
    from: From,
}

/// Who wants a film to be shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum From {
    /// A script, and the world waits.
    Script,
    /// It comes before the title.
    Start,
    Player,
}

/// The films that wait although no script asked for them.
#[derive(Debug, Default)]
struct Asked(VecDeque<Wanted>);

/// Show films one after the other. Those that cannot be read are left out. While any of them is there, [`is_showing`] is
/// true.
pub fn show(tree: &mut Tree, names: &[&str], can_skip: bool) {
    ask(tree, names, can_skip, From::Player);
}

/// The same with those that come before the title.
pub fn show_before_title(tree: &mut Tree, names: &[&str]) {
    ask(tree, names, true, From::Start);
}

fn ask(tree: &mut Tree, names: &[&str], can_skip: bool, from: From) {
    if let Some(Asked(waiting)) = tree.resource_mut::<Asked>() {
        waiting.extend(names.iter().map(|name| Wanted {
            name: (*name).to_owned(),
            can_skip,
            from,
        }));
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
    film: NodeId,
    /// What has tried to take the keyboard since. It gets it when the film is over.
    waiting: Option<NodeId>,
    wanted: Wanted,
}

#[derive(Debug)]
struct Films {
    shown: Option<Shown>,
    /// The one that just ended.
    ended: bool,
    /// Only the film is heard.
    is_quiet: bool,
    bus: Option<Bus>,
}

/// Add films under `root`, for as long as the program runs. They need no game.
pub fn spawn(tree: &mut Tree, root: NodeId) {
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
            is_quiet: false,
            bus,
        },
    );
    // After the world, so that a film covers it in the frame in which a script asks for one, and after whatever asks for
    // keys, so that the one that ends a film does nothing else.
    tree.set_process_priority(node, 1);
}

impl Behavior for Films {
    fn process(&mut self, tree: &mut Tree, node: NodeId, _: f32) {
        // A film of a game goes with it.
        let is_lost = self.shown.as_ref().is_some_and(|shown| {
            shown.wanted.from == From::Script && tree.resource::<Play>().is_none()
        });
        if (std::mem::take(&mut self.ended) || is_lost)
            && let Some(shown) = self.shown.take()
        {
            tree.close_popup(shown.node);
            tree.free_later(shown.node);
            if let Some(waiting) = shown.waiting.filter(|node| tree.is_shown(*node)) {
                tree.grab_focus(waiting);
            }
            done(tree, &shown.wanted);
            if !is_lost {
                remember(tree, &shown.wanted);
            }
        }
        // The next one follows at once, so that the world is not seen between two.
        while self.shown.is_none() {
            let Some(wanted) = next(tree) else {
                break;
            };
            match self.begin(tree, node, &wanted) {
                Ok(node) => {
                    let film = tree.find_anywhere(node, "film").unwrap_or(node);
                    self.shown = Some(Shown {
                        node,
                        film,
                        waiting: None,
                        wanted,
                    });
                }
                Err(error) => {
                    // The world must not wait for what never comes.
                    log::warn!("the film {} cannot be shown: {error}", wanted.name);
                    done(tree, &wanted);
                }
            }
        }
        if let Some(shown) = &mut self.shown {
            shown.keep_focus(tree);
        }
        let is_showing = self.shown.is_some();
        if is_showing != self.is_quiet {
            self.is_quiet = is_showing;
            hush(tree, is_showing);
            if let Some(play) = tree.resource_mut::<Play>() {
                play.controller.release_all();
            }
        }
        Telling::set(tree, Part::Film, is_showing);
    }

    fn exit(&mut self, tree: &mut Tree, _: NodeId) {
        if self.is_quiet {
            hush(tree, false);
        }
        if let Some(bus) = &self.bus {
            bus.remove();
        }
    }
}

impl Shown {
    /// What is built behind a film, such as the title, takes the keyboard. The keys that end the film must reach it, though.
    fn keep_focus(&mut self, tree: &mut Tree) {
        let focused = tree.focused();
        if self.wanted.can_skip && focused != Some(self.film) {
            self.waiting = focused.or(self.waiting);
            tree.grab_focus(self.film);
        }
    }
}

impl Films {
    fn begin(&self, tree: &mut Tree, node: NodeId, wanted: &Wanted) -> Result<NodeId, String> {
        let film = open(tree, &wanted.name)?;
        let scaling = match settings::choice(tree, "graphics.movie_upscaling").as_str() {
            "off" => MovieScaling::Linear,
            "smooth" => MovieScaling::Smooth,
            _ => MovieScaling::Sharp,
        };
        let mut sound = PlayOptions::default();
        if let (Some(bus), Some(audio)) = (&self.bus, tree.resource::<Audio>()) {
            // The volume of voices is that of films as well, but they go on while the world waits.
            bus.set_volume(audio.bus("voices").map_or(1.0, |voices| voices.volume()));
            sound.bus = Some(bus.clone());
        }
        let mut film = movie(film).scaling(scaling).sound(sound).name("film");
        if wanted.can_skip {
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

/// The world goes on if it has waited for this film.
fn done(tree: &mut Tree, wanted: &Wanted) {
    if wanted.from == From::Script
        && let Some(play) = tree.resource_mut::<Play>()
    {
        play.stepper.movie_done();
    }
}

fn next(tree: &mut Tree) -> Option<Wanted> {
    let of_game = tree.resource::<Play>().and_then(|play| {
        let (name, can_skip) = play.stepper.movie_current()?;
        Some(Wanted {
            name: name.to_owned(),
            can_skip,
            from: From::Script,
        })
    });
    of_game.or_else(|| tree.resource_mut::<Asked>()?.0.pop_front())
}

/// The configuration file and the content whose films are shown: those of the game that is played, or of the title.
fn place(tree: &Tree) -> (Option<PathBuf>, String) {
    if let Some(play) = tree.resource::<Play>() {
        return (play.config_file.clone(), play.save_info.profile.clone());
    }
    let options = menu::options(tree);
    let of_title = tree
        .resource::<Title>()
        .and_then(|title| title.profile.as_ref());
    let profile = of_title.map_or(options.profile, |profile| profile.profile.clone());
    (options.config, profile)
}

fn open(tree: &Tree, name: &str) -> Result<Film, String> {
    let begin = Instant::now();
    let (file, profile) = place(tree);
    // The name that a tool gives to content of its own is no profile.
    let known = ProfileId::parse(&profile).map_or("", |_| profile.as_str());
    let film = Film::new(find_movie(file.as_deref(), Path::new("."), known, name)?)?;
    log::info!("read the film {name} in {:?}", begin.elapsed());
    Ok(film)
}

/// The game whose films are shown, by its short name.
#[must_use]
pub fn game(tree: &Tree) -> String {
    if let Some(play) = tree.resource::<Play>() {
        return play.audio.manager.game().as_str().to_owned();
    }
    let known = ProfileId::parse(&place(tree).1);
    known.map_or("k1", |known| known.game().as_str()).to_owned()
}

/// The film was shown, so the title may offer it.
fn remember(tree: &mut Tree, wanted: &Wanted) {
    let game = game(tree);
    if let Some(seen) = tree.resource_mut::<Seen>() {
        seen.add(&game, &wanted.name);
        if wanted.from == From::Start {
            seen.add_startup(&game);
        }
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
