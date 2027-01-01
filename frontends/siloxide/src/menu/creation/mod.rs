// SPDX-License-Identifier: GPL-3.0-or-later
//! Making a character: first a class, each with someone who shows it, and then as much of the rest as the player likes.
//! What can be chosen and what comes of it says the core. The rules, texts and sizes are those of
//! `frontends/godot/scripts/character_creation.gd`.

mod build;
mod classes;
mod code;
mod editor;
pub(crate) mod parts;
mod sections;
mod stage;
mod view;

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use cotoroid_core::TalkTable;
use cotoroid_frontend::creation::{CreationData, Draft};
use cotoroid_frontend::session::resolve_config;
use siloxide::ModelView;
use siloxide::app::System;
use siloxide::canvas::TextureId;
use siloxide::input::PadButton;
use siloxide::prelude::*;

use super::title::{self, Title};
use super::{new_game, options};
use crate::area::models::Models;
use crate::ui::backdrop::{self, Bay};
use crate::ui::bay::{EDGE, Side, Spot};
use crate::ui::icons;
use crate::ui::kit::{key_hint, u};
use build::{Build, Section};

/// How long the whole takes to come, in seconds.
const FADE: f32 = 0.22;
/// How far the figure turns with each press of a key, in radians.
const TURN: f32 = 0.12;

/// Which of the two steps is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    Classes,
    Editor,
}

/// The character that is being made, and where the player is with it. A resource, only there meanwhile.
#[derive(Debug)]
pub struct Creation {
    build: Build,
    step: Step,
    section: Section,
    /// The place of the class that is pointed at.
    pointed: usize,
    note: String,
    /// Counts what makes the parts of the screen look different.
    changes: u64,
    /// Counts the letters of the name that were typed, which leave the fields as they are.
    typed: u64,
    /// The window that a code is pasted into.
    code_window: Option<NodeId>,
    /// The ability, skill or feat that is explained, by its row.
    looked_at: BTreeMap<Section, i32>,
    /// The light that the player has chosen for the present section.
    is_neutral: Option<bool>,
    pictures: RefCell<BTreeMap<String, Option<(TextureId, Vec2)>>>,
    stage: stage::Stage,
}

impl Creation {
    fn changed(&mut self) {
        let notes = self.build.take_notes();
        if !notes.is_empty() {
            self.note = notes.join(" ");
        }
        self.changes += 1;
    }

    /// The class that is pointed at.
    fn pointed(&self) -> Option<&view::Class> {
        self.build.view().classes.get(self.pointed)
    }

    /// The draft as it would be with another class.
    fn as_class(&self, row: i32) -> Draft {
        Draft {
            class: (row != self.build.default_class()).then_some(row),
            ..self.build.draft()
        }
    }

    fn point_at_own_class(&mut self) {
        let row = self.build.class();
        let classes = &self.build.view().classes;
        let at = classes.iter().position(|class| class.row == row);
        self.pointed = at.unwrap_or_default();
    }

    /// Whether the light on the figure is even, as when a face is looked at.
    fn is_neutral(&self) -> bool {
        self.is_neutral.unwrap_or_else(|| self.shows_head())
    }

    fn shows_head(&self) -> bool {
        self.step == Step::Editor && matches!(self.section, Section::Appearance | Section::Name)
    }

    /// The class of whoever stands there: on the way to one that which is pointed at.
    fn shown_class(&self) -> i32 {
        let pointed = self.pointed().filter(|_| self.step == Step::Classes);
        pointed.map_or_else(|| self.build.class(), |class| class.row)
    }
}

/// Read what making a character needs. There is none without the game's tables, and then the game begins with the usual
/// one.
fn read(tree: &Tree) -> Option<CreationData> {
    let profile = tree.resource::<Title>()?.profile.as_ref()?;
    CreationData::load(&profile.audio.manager, talk(tree))
        .inspect_err(|error| log::warn!("no character can be made: {error}"))
        .ok()
}

/// The texts of the game that the title is about.
pub fn talk(tree: &Tree) -> Option<TalkTable> {
    let profile = tree.resource::<Title>()?.profile.as_ref()?;
    let config = options(tree).config;
    let config = resolve_config(config.as_deref(), Path::new("."), &profile.profile).ok()?;
    let content = config.active_profile();
    let bytes = content.talk_table_bytes().ok()??;
    let hide = content.game().traits().braces_hold_notes;
    Some(TalkTable::parse(bytes).ok()?.hiding_notes(hide))
}

/// Begin to make a character over the title. Returns whether that can be done with this content.
pub fn open(tree: &mut Tree) -> bool {
    let Some(data) = read(tree) else {
        return false;
    };
    // The seed of the game itself is not touched by this.
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    let seed = options(tree).creation_seed;
    let seed = seed.unwrap_or_else(|| now.map_or(0, |now| now.as_nanos() as u64));
    let build = Build::new(data, seed);
    if build.view().classes.is_empty() {
        return false;
    }
    let models = tree
        .resource::<Title>()
        .and_then(|title| title.profile.as_ref())
        .map(|profile| profile.models.clone())
        .unwrap_or_default();
    let models = Models::new(models)
        .inspect_err(|error| log::warn!("nobody can be shown: {error}"))
        .ok();
    let mut creation = Creation {
        build,
        step: Step::Classes,
        section: Section::Appearance,
        pointed: 0,
        note: String::new(),
        changes: 0,
        typed: 0,
        code_window: None,
        looked_at: BTreeMap::new(),
        is_neutral: None,
        pictures: RefCell::default(),
        stage: stage::Stage::new(models),
    };
    creation.point_at_own_class();
    tree.insert_resource(creation);
    title::open(tree, title::Page::Creation);
    true
}

/// Do something with the character, and show what came of it.
fn change(tree: &mut Tree, act: impl FnOnce(&mut Creation)) {
    if let Some(creation) = tree.resource_mut::<Creation>() {
        act(creation);
        creation.changed();
    }
}

fn get<T: Default>(tree: &Tree, what: impl FnOnce(&Creation) -> T) -> T {
    tree.resource::<Creation>().map(what).unwrap_or_default()
}

/// A picture of the content's interface, such as a face or the sign of a feat.
fn icon(tree: &Tree, name: &str) -> Option<(TextureId, Vec2)> {
    let creation = tree.resource::<Creation>()?;
    if name.is_empty() {
        return None;
    }
    if let Some(known) = creation.pictures.borrow().get(name) {
        return *known;
    }
    let profile = tree.resource::<Title>()?.profile.as_ref()?;
    let file = profile.audio.icon_file(&profile.cache_dir, name);
    let picture = file.and_then(|file| {
        icons::read(tree, &file)
            .inspect_err(|error| log::warn!("could not show the picture {name}: {error}"))
            .ok()
    });
    let mut pictures = creation.pictures.borrow_mut();
    pictures.insert(name.to_owned(), picture);
    picture
}

/// The file of a picture, for what shows pictures by their name.
fn icon_file(tree: &Tree, name: &str) -> Option<String> {
    let profile = tree.resource::<Title>()?.profile.as_ref()?;
    let file = profile.audio.icon_file(&profile.cache_dir, name)?;
    Some(file.to_string_lossy().into_owned())
}

fn go_to(tree: &mut Tree, section: Section) {
    change(tree, |creation| {
        if creation.section != section {
            creation.section = section;
            creation.is_neutral = None;
            if creation.note.starts_with("Code") || creation.note.ends_with("recommended build.") {
                creation.note.clear();
            }
        }
    });
}

fn next_section(tree: &mut Tree, by: isize) {
    let now = get(tree, |creation| Some(creation.section));
    let at = Section::ALL
        .iter()
        .position(|section| Some(*section) == now);
    let count = Section::ALL.len().cast_signed();
    let next = (at.unwrap_or_default().cast_signed() + by).rem_euclid(count);
    if let Some(section) = Section::ALL.get(next.unsigned_abs()) {
        go_to(tree, *section);
        focus_section(tree);
    }
}

/// Give the focus to what the player will want to use first in a section.
fn focus_section(tree: &mut Tree) {
    tree.defer(|tree| {
        let first = get(tree, |creation| {
            let build = &creation.build;
            match creation.section {
                Section::Appearance => build.portrait().map(|p| format!("portrait {}", p.row)),
                Section::Abilities => Some("raise 0".to_owned()),
                Section::Skills => {
                    (build.view().skills.first()).map(|s| format!("raise {}", s.row))
                }
                Section::Feats => (build.view().chosen_feats.first()).map(|f| format!("feat {f}")),
                Section::Name => Some("first".to_owned()),
                Section::Summary => Some("play".to_owned()),
            }
        });
        let Some(first) = first else { return };
        let root = tree.root();
        if let Some(node) = tree.find_anywhere(root, &first) {
            tree.grab_focus(node);
        }
    });
}

/// Go on to the editor with the class that is pointed at.
fn customise(tree: &mut Tree) {
    change(tree, |creation| {
        if let Some(row) = creation.pointed().map(|class| class.row) {
            creation.build.set_class(row);
        }
        creation.step = Step::Editor;
    });
    focus_section(tree);
}

/// Begin the game as the class that is pointed at, without looking at anything else.
fn start(tree: &mut Tree) {
    change(tree, |creation| {
        if let Some(row) = creation.pointed().map(|class| class.row) {
            creation.build.set_class(row);
        }
    });
    play(tree);
}

/// Begin the game with the character, if it can be played.
fn play(tree: &mut Tree) {
    let Some(creation) = tree.resource_mut::<Creation>() else {
        return;
    };
    if let Some(issue) = creation.build.check().first() {
        creation.note = format!("The build cannot be played: {issue}");
        creation.changed();
        return;
    }
    let spec = creation.build.draft().spec();
    new_game(tree, Some(spec));
}

/// Leave the editor for the classes, and those for the title. What was chosen stays until then.
pub fn step_back(tree: &mut Tree) {
    let is_editor = get(tree, |creation| creation.step == Step::Editor);
    if is_editor {
        change(tree, |creation| {
            creation.step = Step::Classes;
            creation.point_at_own_class();
        });
    } else {
        close(tree);
        title::open(tree, title::Page::Menu);
    }
}

/// Let go of the character.
pub fn close(tree: &mut Tree) {
    tree.remove_resource::<Creation>();
}

fn recommend(tree: &mut Tree) {
    change(tree, |creation| {
        let section = creation.section;
        if creation.build.is_custom(section) {
            creation.build.recommend(section);
            creation.note = format!("{} set to the recommended build.", section.title());
        }
    });
}

fn randomise(tree: &mut Tree, is_all: bool) {
    change(tree, |creation| {
        creation.build.randomise(is_all);
        // What the change did by the way matters less than what chance was told.
        _ = creation.build.take_notes();
        let locked = Section::PARTS
            .iter()
            .filter(|part| creation.build.is_locked(**part));
        let locked: Vec<&str> = locked.map(|part| part.title()).collect();
        let except = if locked.is_empty() {
            String::new()
        } else {
            format!(", except {} (locked)", locked.join(", "))
        };
        let what = if is_all { "everything" } else { "the look" };
        creation.note = format!("Randomised {what}{except}.");
    });
}

fn copy_code(tree: &mut Tree) {
    let code = get(tree, |creation| code::encode(&creation.build.draft()));
    if let Some(system) = tree.resource_mut::<System>()
        && let Err(error) = system.clipboard().set_text(&code)
    {
        log::warn!("could not copy the code: {error}");
    }
    change(tree, |creation| {
        creation.note = format!("Code copied to the clipboard: {code}");
    });
}

/// Take the character of a code, or say why not.
fn use_code(tree: &mut Tree, text: &str) -> Result<(), String> {
    let draft = code::decode(text)?;
    let mut taken = Ok(());
    change(tree, |creation| {
        taken = creation
            .build
            .load(draft)
            .map_err(|issues| format!("This install refuses the build: {}", issues.join("; ")));
        if taken.is_ok() {
            creation.point_at_own_class();
            creation.note = "Code applied.".to_owned();
        }
    });
    taken
}

fn save_preset(tree: &mut Tree) {
    let (name, code) = get(tree, |creation| {
        let build = &creation.build;
        (build.full_name(), code::encode(&build.draft()))
    });
    let name = if name.is_empty() {
        format!("Preset {}", code::presets(tree).len() + 1)
    } else {
        name
    };
    let note = match code::keep(tree, &name, &code) {
        Ok(()) => format!("Code saved as the preset \"{name}\"."),
        Err(problem) => problem,
    };
    change(tree, |creation| creation.note = note);
}

fn point_at(tree: &mut Tree, class: usize) {
    change(tree, |creation| {
        if class < creation.build.view().classes.len() {
            creation.pointed = class;
        }
    });
}

/// Where the character stands: in the middle of the bay, as far up and down as the panels beside it.
fn standing() -> Spot {
    Spot::straight(|frame| {
        let middle = frame.middle().x;
        let half = ((EDGE - frame.beyond()).max(0.2) * frame.height()).min(0.32 * frame.height());
        Rect {
            min: Vec2::new(middle - half, frame.top()),
            max: Vec2::new(middle + half, frame.foot()),
        }
    })
}

/// A panel from under the strip at the top to the one at the foot, or a part of that.
fn beside(side: Side, shares: &'static [f32], at: usize) -> Spot {
    let is_left = side == Side::Left;
    let (first, last) = (at == 0, at + 1 == shares.len());
    Spot::beside(side, move |frame| {
        let [top, bottom] = frame.part(shares, at);
        let (from, to) = (frame.left + frame.margin(), frame.right - frame.margin());
        Rect {
            min: Vec2::new(if is_left { from } else { 0.0 }, top),
            max: Vec2::new(if is_left { 0.0 } else { to }, bottom),
        }
    })
    .broad([
        is_left && first,
        !is_left && first,
        !is_left && last,
        is_left && last,
    ])
}

/// The keys at the foot, each with what it does.
fn keys(hints: &[(&str, &str)]) -> Element<Row> {
    row()
        .gap(u(1.2))
        .name("keys")
        .untouchable()
        .align_y(Align::Center)
        .children(hints.iter().map(|(key, what)| key_hint(key, what)))
}

/// Everything, over the title.
pub fn screen(tree: &mut Tree) -> Element<Plain> {
    let root = plain()
        .name("creation")
        .mouse(MouseFilter::Stop)
        .hold_focus()
        .child(backdrop::with_bay(|tree| Bay {
            shift: editor::shift(tree),
            ..Bay::EMPTY
        }))
        .child(
            follow(
                |tree| {
                    let step = tree.resource::<Creation>().map(|creation| creation.step);
                    (step, tree.ui_size())
                },
                |_, (step, size)| -> Child {
                    match step {
                        Some(Step::Classes) => classes::page().into(),
                        Some(Step::Editor) => editor::page(*size).into(),
                        None => plain().into(),
                    }
                },
            )
            .fill()
            .mouse(MouseFilter::Ignore),
        );
    tree.defer(|tree| {
        let root = tree.root();
        let Some(node) = tree.find_anywhere(root, "creation") else {
            return;
        };
        tree.tween(
            node,
            Tween::new()
                .then(FADE, Ease::Linear, |tree, node, share| {
                    let tint = Color::WHITE.with_alpha((share * 255.0) as u8);
                    tree.shift(node, Vec2::ZERO, tint);
                })
                .decorative(),
        );
    });
    root.behavior(Keys)
}

/// The keys that would otherwise move the focus or do nothing.
#[derive(Debug)]
struct Keys;

/// What a key or a button of a gamepad asks for.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Wish {
    Previous,
    Next,
    Start,
    Recommend,
    Customise,
    Turn(f32),
}

impl Wish {
    /// What must not get to the widgets.
    fn before(event: &InputEvent, step: Step) -> Option<Self> {
        let is_editor = step == Step::Editor;
        match event {
            InputEvent::Key {
                key,
                pressed: true,
                modifiers,
                repeat,
                ..
            } => match key {
                Key::Tab if is_editor && modifiers.shift => Some(Self::Previous),
                Key::Tab if is_editor => Some(Self::Next),
                Key::ArrowLeft | Key::ArrowUp if !is_editor && !repeat => Some(Self::Previous),
                Key::ArrowRight | Key::ArrowDown if !is_editor && !repeat => Some(Self::Next),
                _ => None,
            },
            InputEvent::PadButton {
                button,
                pressed: true,
                ..
            } => match button {
                PadButton::LeftShoulder if is_editor => Some(Self::Previous),
                PadButton::RightShoulder if is_editor => Some(Self::Next),
                PadButton::West if is_editor => Some(Self::Recommend),
                PadButton::North if !is_editor => Some(Self::Customise),
                PadButton::DpadLeft | PadButton::DpadUp if !is_editor => Some(Self::Previous),
                PadButton::DpadRight | PadButton::DpadDown if !is_editor => Some(Self::Next),
                PadButton::Start => Some(Self::Start),
                _ => None,
            },
            _ => None,
        }
    }

    /// What nothing else had a use for.
    fn after(event: &InputEvent, step: Step) -> Option<Self> {
        let InputEvent::Key {
            key,
            pressed: true,
            repeat,
            ..
        } = event
        else {
            return None;
        };
        match (step, key) {
            (Step::Classes, Key::Enter | Key::NumpadEnter) if !repeat => Some(Self::Start),
            (Step::Editor, Key::KeyR) if !repeat => Some(Self::Recommend),
            (Step::Editor, Key::KeyQ) => Some(Self::Turn(TURN)),
            (Step::Editor, Key::KeyE) => Some(Self::Turn(-TURN)),
            _ => None,
        }
    }

    fn grant(self, tree: &mut Tree, step: Step) {
        let by = if self == Self::Previous { -1 } else { 1 };
        match self {
            Self::Previous | Self::Next if step == Step::Editor => next_section(tree, by),
            Self::Previous | Self::Next => {
                let at = get(tree, |creation| creation.pointed);
                if let Some(next) = at.checked_add_signed(by) {
                    point_at(tree, next);
                }
            }
            Self::Start if step == Step::Classes => start(tree),
            Self::Start => play(tree),
            Self::Recommend => recommend(tree),
            Self::Customise => customise(tree),
            Self::Turn(by) => {
                let views: Vec<NodeId> = tree.iter::<ModelView>().map(|(node, _)| node).collect();
                for node in views {
                    if let Some(view) = tree.get_mut::<ModelView>(node) {
                        view.yaw += by;
                    }
                }
            }
        }
    }
}

impl Behavior for Keys {
    fn input(&mut self, tree: &mut Tree, node: NodeId, event: &InputEvent) -> bool {
        let is_covered = tree
            .focused()
            .is_some_and(|focus| !tree.ancestors(focus).any(|above| above == node));
        grant(tree, event, is_covered, Wish::before)
    }

    fn unhandled_input(&mut self, tree: &mut Tree, _: NodeId, event: &InputEvent) -> bool {
        grant(tree, event, false, Wish::after)
    }
}

fn grant(
    tree: &mut Tree,
    event: &InputEvent,
    is_covered: bool,
    read: impl Fn(&InputEvent, Step) -> Option<Wish>,
) -> bool {
    let step = tree.resource::<Creation>().map(|creation| creation.step);
    let step = step.filter(|_| !is_covered && title::is_armed(tree));
    let wish = step.and_then(|step| Some((read(event, step)?, step)));
    if let Some((wish, step)) = wish {
        wish.grant(tree, step);
    }
    wish.is_some()
}
