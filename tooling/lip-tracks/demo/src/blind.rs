// SPDX-License-Identifier: GPL-3.0-or-later
// Which of two mouths looks better, without telling which is which. Two faces say a line together; the viewer picks one,
// or neither. Of the poses every pair of the four ways is asked equally often,
// in an order and on sides that chance decides.
// Carth and Atton have as many questions each.
// Two tests: `Test::Poses` compares poses and tracks, `Test::Lead` looks for the best lead (`lead.rs`).
// The answers go to blind.tsv or blind-lead.tsv in the work folder, and the totals are shown at the end.
// LIPBLIND_AUTO=1 answers by itself, to try the program; nothing is written then.
use std::collections::BTreeMap;
use std::io::Write;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use cotoroid_formats::lip::AdmittedLip;
use cotoroid_frontend::lip_style::{LipStyle, follow, shut_in_pauses};
use cotoroid_siloxide::area::actors::bone;
use cotoroid_siloxide::area::models::{Asked, Models};
use cotoroid_siloxide::people::lips;
use cotoroid_siloxide::{fx, ui};
use siloxide::asset::Transform;
use siloxide::audio::Voice;
use siloxide::prelude::*;
use siloxide::render::Light;
use siloxide::world::Rig;

use crate::lead::{Belief, GAME, Search};
use crate::{LAYER, Line, Setup, stand};

/// Someone who speaks, and the lines.
pub struct Speaker {
    pub setup: &'static Setup,
    pub lines: Vec<Line>,
}

/// What is compared.
#[derive(Clone, Copy, PartialEq)]
pub enum Test {
    Poses,
    Lead,
}

/// One of the two mouths of a question: one of `POSES`, or a lead in milliseconds.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Way {
    Pose(usize),
    Lead(i32),
}

impl Way {
    fn name(self) -> String {
        match self {
            Self::Pose(way) => POSES[way].to_owned(),
            Self::Lead(lead) => format!("{lead} ms early"),
        }
    }

    /// How much later than its track a mouth moves, in seconds. Below zero it is earlier.
    fn delay(self) -> f32 {
        match self {
            Self::Pose(_) => 0.0,
            Self::Lead(lead) => (GAME - lead) as f32 / 1000.0,
        }
    }
}

/// The ways of the poses: a name for the results, the poses, and the track.
const POSES: [&str; 4] = [
    "game track, poses of today",
    "game track, keyed poses",
    "game track, keyed poses, shut in pauses",
    "our track, keyed poses",
];
const PAIRS: [(usize, usize); 6] = [(0, 1), (0, 2), (0, 3), (1, 2), (1, 3), (2, 3)];
/// How often each pair is asked of each speaker.
const ROUNDS: usize = 4;

fn way(line: &Line, way: Way) -> (Arc<AdmittedLip>, LipStyle) {
    // Nothing but the lead may differ, so all have the game's track and the keyed poses.
    let Way::Pose(way) = way else {
        return (Arc::clone(&line.lip), LipStyle::Enhanced);
    };
    match way {
        0 => (Arc::clone(&line.lip), LipStyle::Original),
        1 => (Arc::clone(&line.lip), LipStyle::Enhanced),
        2 => {
            let (times, shapes) = shut_in_pauses(&line.lip.times, &line.lip.shapes, &line.silences);
            (
                Arc::new(AdmittedLip {
                    length: line.lip.length,
                    times,
                    shapes,
                }),
                LipStyle::Enhanced,
            )
        }
        _ => (Arc::clone(&line.calm), LipStyle::Enhanced),
    }
}

/// Where in its track a mouth is, and how strongly it shows: it fades once the track is over.
fn moment(at: f32, delay: f32, length: f32) -> (f32, f32) {
    let at = at - delay;
    (
        at.clamp(0.0, length),
        (1.0 - (at - length).max(0.0) / 0.5).clamp(0.0, 1.0),
    )
}

/// Numbers that nobody can foresee (xorshift).
pub struct Chance(u64);

impl Chance {
    pub fn new(seed: u64) -> Self {
        Self(seed | 1)
    }

    pub fn below(&mut self, count: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as usize % count
    }

    fn shuffle<T>(&mut self, all: &mut [T]) {
        for at in (1..all.len()).rev() {
            all.swap(at, self.below(at + 1));
        }
    }
}

#[derive(Clone, Copy)]
struct Trial {
    speaker: usize,
    line: usize,
    sides: [Way; 2],
}

/// `lines`: how many each speaker has.
fn trials(lines: &[usize], chance: &mut Chance) -> Vec<Trial> {
    let mut found = Vec::new();
    for (speaker, lines) in lines.iter().enumerate() {
        for (index, (a, b)) in PAIRS.into_iter().enumerate() {
            for round in 0..ROUNDS {
                // Each way is as often on the left as on the right.
                let sides = if round % 2 == 0 { [a, b] } else { [b, a] };
                found.push(Trial {
                    speaker,
                    line: (index * ROUNDS + round) % lines,
                    sides: sides.map(Way::Pose),
                });
            }
        }
    }
    chance.shuffle(&mut found);
    found
}

/// For each way: how often it was preferred, how often the other one was, and how often neither.
fn totals(answers: &[(Trial, Option<usize>)]) -> [[usize; 3]; 4] {
    let mut all = [[0; 3]; 4];
    for (trial, picked) in answers {
        for side in 0..2 {
            let column = picked.map_or(2, |picked| usize::from(picked != side));
            if let Way::Pose(way) = trial.sides[side] {
                all[way][column] += 1;
            }
        }
    }
    all
}

struct Blind {
    /// Only for the lead: it makes the trials one by one.
    search: Option<Search>,
    speakers: Vec<Speaker>,
    trials: Vec<Trial>,
    answers: Vec<(Trial, Option<usize>)>,
    file: PathBuf,
    /// Of each speaker: where the two stand.
    holders: Vec<[NodeId; 2]>,
    /// Of each speaker: the head and the body of each of the two. Empty until all are there.
    faces: Vec<[Vec<NodeId>; 2]>,
    voice: Option<Voice>,
    at: f32,
    wait: f32,
    is_heard: bool,
    is_done: bool,
    is_auto: bool,
    chance: Chance,
}

impl Blind {
    fn build(&mut self, tree: &mut Tree, models: &mut Models) -> bool {
        let mut get = |name: &str| match models.ask(tree, name) {
            Asked::Here(model) => Some(model),
            Asked::Wait => None,
            Asked::Never => panic!("no model {name}"),
        };
        // All are asked for at once, and nobody appears before all are there.
        let parts: Vec<_> = self
            .speakers
            .iter()
            .map(|speaker| (get(speaker.setup.body), get(speaker.setup.head)))
            .collect();
        let Some(parts) = parts
            .into_iter()
            .map(|(body, head)| body.zip(head))
            .collect::<Option<Vec<_>>>()
        else {
            return false;
        };
        for ((body, head), holders) in parts.into_iter().zip(&self.holders) {
            self.faces.push(holders.map(|holder| {
                let own = body.spawn(tree, holder, Transform::default());
                stand(tree, own);
                let hook = bone(tree, own, &body, "headhook").expect("a neck");
                let top = head.spawn(tree, hook, Transform::default());
                stand(tree, top);
                vec![top, own]
            }));
        }
        true
    }

    fn line(&self, trial: Trial) -> &Line {
        &self.speakers[trial.speaker].lines[trial.line]
    }

    fn write(&self, tree: &mut Tree, name: &str, text: &str) {
        let node = tree.find_anywhere(tree.root(), name);
        if let Some(label) = node.and_then(|node| tree.get_mut::<Label>(node)) {
            text.clone_into(&mut label.text);
        }
    }

    fn begin(&mut self, tree: &mut Tree) {
        if let Some(voice) = self.voice.take() {
            voice.stop();
        }
        (self.at, self.wait) = (0.0, 0.0);
        if self.trials.len() == self.answers.len()
            && let Some((speaker, leads)) = self
                .search
                .as_ref()
                .and_then(|search| search.next(&mut self.chance))
        {
            // The lines of each speaker in turn.
            let line = self
                .trials
                .iter()
                .filter(|trial| trial.speaker == speaker)
                .count()
                % self.speakers[speaker].lines.len();
            self.trials.push(Trial {
                speaker,
                line,
                sides: leads.map(Way::Lead),
            });
        }
        let Some(trial) = self.trials.get(self.answers.len()).copied() else {
            self.finish(tree);
            return;
        };
        for (speaker, holders) in self.holders.iter().enumerate() {
            for holder in holders {
                tree.set_visible(*holder, speaker == trial.speaker);
            }
        }
        let line = self.line(trial);
        for (face, side) in self.faces[trial.speaker].iter().zip(trial.sides) {
            let (lip, style) = way(line, side);
            for part in face {
                if let Some(rig) = tree.get_mut::<Rig>(*part) {
                    rig.player.remove_layer(LAYER);
                    lips::start(&mut rig.player, &lip, style);
                }
            }
        }
        let audio = tree.resource::<Audio>().expect("sound").clone();
        self.voice = Some(audio.play(&line.sound));
        self.write(
            tree,
            "question",
            &format!(
                "{} of {}: which mouth fits the voice better?",
                self.answers.len() + 1,
                self.search.as_ref().map_or_else(
                    || self.trials.len().to_string(),
                    |search| format!("at most {}", search.most())
                )
            ),
        );
    }

    fn answer(&mut self, tree: &mut Tree, picked: Option<usize>) {
        let Some(trial) = self.trials.get(self.answers.len()).copied() else {
            return;
        };
        // An answer before the line was heard once is a slip.
        if !self.is_heard && !self.is_auto {
            return;
        }
        self.answers.push((trial, picked));
        if let (Some(search), [Way::Lead(left), Way::Lead(right)]) = (&mut self.search, trial.sides)
        {
            search.answer([left, right], picked);
        }
        self.is_heard = false;
        if !self.is_auto {
            let picked = picked.map_or("neither".to_owned(), |side| trial.sides[side].name());
            let row = format!(
                "{}\t{}\t{}\t{}\t{picked}\n",
                self.speakers[trial.speaker].setup.title,
                self.line(trial).name,
                trial.sides[0].name(),
                trial.sides[1].name()
            );
            let file = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&self.file);
            if let Err(error) = file.and_then(|mut file| file.write_all(row.as_bytes())) {
                eprintln!("{}: {error}", self.file.display());
            }
        }
        self.begin(tree);
    }

    fn found(&self, search: &Search) -> String {
        let say = |belief: &Belief| {
            format!(
                "{} ms early (likely {} to {})",
                belief.at(0.5),
                belief.at(0.1),
                belief.at(0.9)
            )
        };
        let mut text = if search.is_settled() {
            format!("\nBest: {}", say(&search.belief))
        } else {
            format!("\nNo clear best lead: {}", say(&search.belief))
        };
        for (index, speaker) in self.speakers.iter().enumerate() {
            let mut own = Belief::new();
            for (trial, picked) in self
                .answers
                .iter()
                .filter(|(trial, _)| trial.speaker == index)
            {
                if let [Way::Lead(left), Way::Lead(right)] = trial.sides {
                    own.learn([left, right], *picked);
                }
            }
            text += &format!("\n{} alone: {}", speaker.setup.title, say(&own));
        }
        let [won, lost, neither] = search.checks;
        if won + lost + neither > 0 {
            text += &format!(
                "\nAgainst the {GAME} ms of the games: better {won}, worse {lost}, no difference {neither}"
            );
        }
        text
    }

    fn finish(&mut self, tree: &mut Tree) {
        self.is_done = true;
        let mut text = String::from("Done, thank you.");
        if let Some(search) = &self.search {
            text += &self.found(search);
        } else {
            for (name, [won, lost, neither]) in POSES.iter().zip(totals(&self.answers)) {
                text += &format!("\n{name}: better {won}, worse {lost}, no difference {neither}");
            }
        }
        println!("{text}");
        self.write(tree, "question", &text);
        if self.is_auto {
            tree.exit();
        }
    }
}

impl Behavior for Blind {
    fn input(&mut self, tree: &mut Tree, _: NodeId, event: &InputEvent) -> bool {
        if event.is_press(Key::Digit1) {
            self.answer(tree, Some(0));
        } else if event.is_press(Key::Digit2) {
            self.answer(tree, Some(1));
        } else if event.is_press(Key::Digit3) {
            self.answer(tree, None);
        } else if event.is_press(Key::KeyR) {
            if self.voice.is_some() {
                self.begin(tree);
            }
        } else if event.is_press(Key::Escape) {
            tree.exit();
        } else {
            return false;
        }
        true
    }

    fn process(&mut self, tree: &mut Tree, _: NodeId, delta: f32) {
        let is_ready = !self.faces.is_empty();
        let built = tree.with_resource::<Models, _>(|models, tree| {
            models.begin_frame(is_ready);
            is_ready || self.build(tree, models)
        });
        if built != Some(true) {
            return;
        }
        let Some(voice) = &self.voice else {
            self.wait += delta;
            if !self.is_done && self.wait > 1.0 {
                self.begin(tree);
            }
            return;
        };
        let is_over = voice.is_finished();
        // Every way is on the clock of the voice, so only what is tested differs.
        self.at = if is_over {
            self.at + delta
        } else {
            follow(self.at, delta, voice.audible_position() as f32)
        };
        let Some(trial) = self.trials.get(self.answers.len()).copied() else {
            return;
        };
        let length = self.line(trial).lip.length;
        let moments = trial
            .sides
            .map(|side| moment(self.at, side.delay(), length));
        for (face, (at, strength)) in self.faces[trial.speaker].iter().zip(moments) {
            for part in face {
                if let Some(rig) = tree.get_mut::<Rig>(*part)
                    && rig.player.layers().any(|layer| layer == LAYER)
                {
                    let mut layer = rig.player.layer(LAYER);
                    layer.pause();
                    layer.seek(at);
                    layer.set_strength(strength, 0.0);
                }
            }
        }
        if is_over {
            self.is_heard = true;
        }
        if self.is_auto && self.at > 0.7 {
            let picked = [Some(0), Some(1), None][self.chance.below(3)];
            self.answer(tree, picked);
        } else if is_over && moments.iter().all(|(_, strength)| *strength <= 0.0) {
            // The line again, until there is an answer.
            self.wait += delta;
            if self.wait > 1.0 {
                self.begin(tree);
            }
        }
    }
}

pub fn run(
    test: Test,
    speakers: Vec<Speaker>,
    paths: BTreeMap<String, PathBuf>,
    work: PathBuf,
) -> Result<(), BoxError> {
    let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos() as u64;
    let mut chance = Chance::new(now);
    let counts: Vec<usize> = speakers.iter().map(|speaker| speaker.lines.len()).collect();
    let (trials, search, file) = match test {
        Test::Poses => (trials(&counts, &mut chance), None, "blind.tsv"),
        Test::Lead => (Vec::new(), Some(Search::new()), "blind-lead.tsv"),
    };
    let file = work.join(file);
    let config = Config {
        title: "Lip sync: which looks better?".to_owned(),
        size: Vec2::new(1280.0, 720.0),
        ..Config::default()
    };
    siloxide::run(config, move |tree, fonts| {
        ui::look(tree, fonts)?;
        fx::prepare(tree, fonts)?;
        let models = Models::new(paths)?;
        tree.insert_resource(models);
        let root = tree.root();
        let world = tree.spawn_3d(root, "world", Transform::default());
        // Seen from the front, the left of the picture is +X.
        let holders = speakers
            .iter()
            .map(|_| {
                [0.17, -0.17].map(|x| {
                    let holder =
                        tree.spawn_3d(world, "person", Transform::at(Vec3::new(x, 0.0, 0.0)));
                    tree.set_visible(holder, false);
                    holder
                })
            })
            .collect();
        let place = Transform {
            translation: Vec3::new(0.0, 1.655, -2.3),
            rotation: Quat::from_rotation_y(std::f32::consts::PI),
            scale: Vec3::ONE,
        };
        let camera = tree.spawn_3d(world, "camera", place);
        let mut view = Camera3d::default();
        view.0.projection = siloxide::render::Projection::Perspective {
            fov_y: 10.5f32.to_radians(),
        };
        view.0.near = 0.05;
        tree.insert(camera, view);
        for (at, energy) in [
            (Vec3::new(1.2, 2.4, -2.0), 1.9),
            (Vec3::new(-1.2, 2.2, -2.0), 1.4),
            (Vec3::new(0.0, 2.4, 1.5), 1.5),
        ] {
            let lamp = tree.spawn_3d(world, "lamp", Transform::at(at));
            tree.insert(
                lamp,
                Light3d(Light::omni(
                    Vec3::ZERO,
                    8.0,
                    Vec3::new(1.0, 0.96, 0.9),
                    energy,
                )),
            );
        }
        let mut screen = Screen3d::new(camera);
        screen.quality.samples = 4;
        screen.environment.background = Vec3::new(0.02, 0.025, 0.035);
        screen.environment.ambient = Vec3::splat(0.22);
        tree.insert(root, screen);
        tree.add(root, label("1").style("Title").place(Place::TopLeft, 32.0));
        tree.add(root, label("2").style("Title").place(Place::TopRight, 32.0));
        tree.add(root, panel().child(column().child(label("The faces are loading.").name("question")).child(label(
            "1: the left one    2: the right one    3: no difference    R: again    Esc: close",
        ))).place(Place::Bottom, 12.0));
        let is_auto = std::env::var_os("LIPBLIND_AUTO").is_some();
        let blind = Blind {
            search,
            speakers,
            trials,
            answers: Vec::new(),
            file,
            holders,
            faces: Vec::new(),
            voice: None,
            at: 0.0,
            wait: 0.0,
            is_heard: false,
            is_done: false,
            is_auto,
            chance,
        };
        let node = tree.spawn(root, "blind");
        tree.attach(node, blind);
        Ok(())
    })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_pair_is_asked_equally_often_and_each_way_is_on_both_sides() {
        let lines = [5, 12];
        let all = trials(&lines, &mut Chance::new(9));
        assert_eq!(all.len(), lines.len() * PAIRS.len() * ROUNDS);
        for speaker in 0..lines.len() {
            let own: Vec<_> = all
                .iter()
                .filter(|trial| trial.speaker == speaker)
                .collect();
            for (a, b) in PAIRS {
                assert_eq!(
                    own.iter()
                        .filter(|trial| trial.sides == [a, b].map(Way::Pose))
                        .count(),
                    ROUNDS / 2
                );
                assert_eq!(
                    own.iter()
                        .filter(|trial| trial.sides == [b, a].map(Way::Pose))
                        .count(),
                    ROUNDS / 2
                );
            }
            assert!(own.iter().all(|trial| trial.line < lines[speaker]));
        }
    }

    #[test]
    fn a_later_mouth_reaches_each_key_later_and_fades_later() {
        assert_eq!(moment(0.05, 0.13, 4.0), (0.0, 1.0));
        assert_eq!(moment(1.0, 0.0, 4.0), (1.0, 1.0));
        assert!((moment(1.13, 0.13, 4.0).0 - 1.0).abs() < 1e-6);
        assert_eq!(
            (moment(4.5, 0.0, 4.0).1, moment(4.7, 0.13, 4.0).1),
            (0.0, 0.0)
        );
        assert!(moment(4.5, 0.13, 4.0).1 > 0.0);
        // A mouth earlier than the games' is ahead of the voice from the first frame.
        assert!((moment(0.0, Way::Lead(230).delay(), 4.0).0 - 0.1).abs() < 1e-6);
        assert_eq!((Way::Lead(GAME).delay(), Way::Lead(0).delay()), (0.0, 0.13));
    }

    #[test]
    fn an_answer_counts_for_the_way_on_that_side() {
        let trial = Trial {
            speaker: 0,
            line: 0,
            sides: [2, 0].map(Way::Pose),
        };
        let all = totals(&[
            (trial, Some(0)),
            (trial, Some(1)),
            (trial, Some(0)),
            (trial, None),
        ]);
        assert_eq!((all[2], all[0]), ([2, 1, 1], [1, 2, 1]));
        assert_eq!(all[1], [0, 0, 0]);
    }
}
