// SPDX-License-Identifier: GPL-3.0-or-later
//! The page for loading, at the title and in a game: the runs, the saves of one, and what can be done with each.

use siloxide::prelude::*;
use siloxide::ui::{FocusEntered, MouseEntered};

use super::super::{Page, Screens, icons, modal};
use crate::menu::{self, loading, title};
use crate::play::Play;
use crate::saved::{self, Run, Saved, runs};
use crate::saving::{self, Change};
use crate::ui::bay::Frame;
use crate::ui::goods::found;
use crate::ui::kit::{fitted, ring};
use crate::ui::theme::{COLORS, SIZE, THIN};

/// How wide the page is at most, and how high its list.
const WIDTH: f32 = 82.0 * SIZE;
const LIST_HEIGHT: f32 = 30.0 * SIZE;
/// How much is above and below the list, with the hints at the foot, and beside the page.
const AROUND: f32 = 17.0 * SIZE;
const BESIDE: f32 = 4.0 * SIZE;
/// How high a row of it is.
const ROW: f32 = 3.4 * SIZE;

/// How high the list is where the window has not room for all of it, so that the buttons below it are still seen.
#[must_use]
pub fn list_height(tree: &Tree) -> f32 {
    (tree.ui_size().y - AROUND).clamp(ROW * 2.0, LIST_HEIGHT)
}

/// How wide the page is, or as wide as the window lets it be.
#[must_use]
pub fn width(tree: &Tree) -> f32 {
    WIDTH.min(tree.ui_size().x - BESIDE)
}

/// Widen what the page holds to the width that the window lets it have, and again when that changes.
pub(super) fn as_wide_as_the_page() -> Element<Plain> {
    fitted(plain().untouchable(), |tree| {
        // Inside the frame of the box.
        Vec2::new(width(tree) - 2.6 * SIZE, 0.0)
    })
}

/// Whether there is little room, so that what is beside the list is smaller.
pub(super) fn is_tight(tree: &Tree) -> bool {
    Frame::of(tree.ui_size()).is_tight()
}

/// The picture of the chosen save and what is beside it: how large the picture is.
pub(super) fn picture_size(tree: &Tree) -> Vec2 {
    // Never so wide that the rows of the list are cut short.
    let wide = if is_tight(tree) { 16.0 } else { 32.0 } * SIZE;
    let wide = wide.min(width(tree) * 0.38);
    Vec2::new(wide, wide * 9.0 / 16.0)
}

/// What the page shows. A resource, so that it is where it was when a save has been renamed.
#[derive(Debug, Default)]
struct Browser {
    saves: Vec<Saved>,
    /// The run whose saves are shown, or none while the runs are.
    run: Option<String>,
    /// Whether the runs come before it.
    has_runs: bool,
    search: String,
    /// The places of the saves of that run that fit to the search.
    listed: Vec<usize>,
    /// The save that the player has pointed at last.
    looked_at: Option<String>,
    /// What was done last.
    news: String,
}

impl Browser {
    /// The saves that are shown now.
    fn shown(&self) -> Vec<&Saved> {
        let listed = self.listed.iter();
        listed.filter_map(|place| self.saves.get(*place)).collect()
    }

    /// Work out which those are.
    fn sift(&mut self) {
        let is_of_run = |save: &Saved| self.run.as_ref().is_none_or(|run| *run == save.run);
        let saves = self.saves.iter().enumerate();
        let saves = saves.filter(|(_, save)| is_of_run(save));
        let found = found(&self.search, saves, |search, (_, save)| save.rate(search));
        self.listed = found.into_iter().map(|(place, _)| place).collect();
    }

    /// Look at the saves again. A run without any is left.
    fn settle(&mut self, saves: Vec<Saved>) {
        let runs = runs(&saves);
        self.has_runs = runs.len() > 1;
        if !self.has_runs {
            self.run = Some(
                runs.first()
                    .map(|run| run.folder.clone())
                    .unwrap_or_default(),
            );
        } else if !runs
            .iter()
            .any(|run| Some(&run.folder) == self.run.as_ref())
        {
            self.run = None;
        }
        self.saves = saves;
        self.sift();
    }
}

fn change(tree: &mut Tree, act: impl FnOnce(&mut Browser)) {
    if let Some(browser) = tree.resource_mut::<Browser>() {
        let before = (browser.run.clone(), browser.search.clone());
        act(browser);
        if (&browser.run, &browser.search) != (&before.0, &before.1) {
            browser.sift();
        }
    }
}

/// Open the page in a game: with the saves of its run, if it has any.
pub fn open(tree: &mut Tree, page: Page) {
    tree.remove_resource::<Browser>();
    super::open(tree, Some(page));
}

/// Leave the saves of a run for the runs, or the page.
pub fn step_back(tree: &mut Tree) {
    let is_in_run = |browser: &Browser| browser.has_runs && browser.run.is_some();
    if tree.resource::<Browser>().is_some_and(is_in_run) {
        change(tree, |browser| {
            browser.run = None;
            browser.search.clear();
            browser.news.clear();
        });
    } else {
        tree.remove_resource::<Browser>();
        menu::back(tree);
    }
}

pub fn page(tree: &mut Tree) -> Element<Center> {
    let saves = saving::list(tree).unwrap_or_else(|error| {
        super::complain(tree, error);
        Vec::new()
    });
    let mut browser = tree
        .remove_resource::<Browser>()
        .unwrap_or_else(|| Browser {
            run: saving::present_run(tree),
            ..Browser::default()
        });
    browser.settle(saves);
    tree.insert_resource(browser);

    let content = follow(
        |tree| {
            tree.resource::<Browser>()
                .map(|browser| browser.run.clone())
        },
        |tree, run| match run {
            Some(Some(run)) => saves_of(tree, run),
            _ => all_runs(),
        },
    );
    let news = follow(
        |tree| {
            tree.resource::<Browser>()
                .map(|browser| browser.news.clone())
        },
        |_, news| -> Child {
            match news.as_deref() {
                None | Some("") => plain().into(),
                Some(news) => label(news).style("Good").into(),
            }
        },
    );
    let content = column()
        .gap(8.0)
        .child(as_wide_as_the_page())
        .child(label("Load").style("Heading"))
        .child(content)
        .child(news)
        .child(super::message())
        .behavior(Keys);
    modal("Frame", 0.0, content).name("load page")
}

fn note(text: &str) -> Element<Label> {
    label(text).wrap(Wrap::WordSmart).style("Faint").expand_x()
}

fn all_runs() -> Element<Column> {
    let mut before: Vec<Run> = Vec::new();
    // Looked at again after one was renamed or deleted.
    let rows = follow(
        |tree| {
            tree.resource::<Browser>()
                .map(|browser| runs(&browser.saves))
                .unwrap_or_default()
        },
        move |_, runs| {
            let focused = first_change(&before, runs);
            before.clone_from(runs);
            let rows = runs.iter().enumerate();
            let rows = rows.map(|(place, run)| run_row(run, place == focused));
            column().gap(4.0).expand_x().children(rows)
        },
    );
    column()
        .gap(8.0)
        .child(note(
            "Your runs, newest first. Choose one to see its saves.",
        ))
        .child(fitted(scroll_down().child(rows.expand_x()), |tree| {
            Vec2::new(0.0, list_height(tree))
        }))
        .child(row_end().child(back_button(step_back)))
}

/// The place of the run that was renamed, or that came to where one was deleted. The first in a new list.
fn first_change(before: &[Run], now: &[Run]) -> usize {
    let same = before.iter().zip(now);
    let same = same.take_while(|(old, new)| old.folder == new.folder);
    same.count().min(now.len().saturating_sub(1))
}

fn run_row(run: &Run, is_focused: bool) -> Element<Row> {
    let words = two_lines(run.title(), None, &run.details(), "Faint");
    let folder = run.folder.clone();
    let button = button_box(words)
        .style("Line")
        .name(&format!("run {}", run.folder))
        .label(run.title())
        .expand_x()
        .min_height(ROW)
        .on_press(move |tree, _| {
            change(tree, |browser| {
                browser.run = Some(folder.clone());
                browser.news.clear();
            });
        })
        .then(move |tree, node| {
            if is_focused {
                tree.defer(move |tree| tree.grab_focus(node));
            }
        });
    let line = row().gap(6.0).expand_x().child(button);
    if run.folder.is_empty() {
        line
    } else {
        deeds(line, Thing::Run(run.clone()))
    }
}

/// Where the buttons that leave a page are: under its list.
fn row_end() -> Element<siloxide::prelude::Row> {
    siloxide::prelude::row().gap(8.0).expand_x()
}

pub(super) fn back_button(act: impl Fn(&mut Tree) + 'static) -> Element<Button> {
    button("Back")
        .style("Choice")
        .min_width(10.0 * SIZE)
        .on_press(move |tree, _| act(tree))
}

fn saves_of(tree: &mut Tree, run: &str) -> Element<Column> {
    let has_runs = tree
        .resource::<Browser>()
        .is_some_and(|browser| browser.has_runs);
    let mut words =
        "Newest first. A save this build cannot load is dimmed, with the reason.".to_owned();
    if has_runs {
        let run = Run {
            folder: run.to_owned(),
            saves: Vec::new(),
        };
        words = format!("{}. {words}", run.heading());
    }
    let count = |tree: &Tree| {
        tree.resource::<Browser>()
            .map_or(0, |browser| browser.shown().len())
    };
    let list = long_list(
        ROW,
        count,
        |tree, place| {
            let shown = tree.resource::<Browser>()?.shown();
            shown.get(place).map(|save| (*save).clone())
        },
        |_, _, save| match save {
            Some(save) => save_row(entry(save), save),
            None => row(),
        },
    )
    .gap(0.0, 4.0)
    .expand_x();
    let nothing = follow(
        move |tree| {
            let has_any = tree
                .resource::<Browser>()
                .is_some_and(|browser| !browser.saves.is_empty());
            (count(tree) == 0).then_some(has_any)
        },
        |_, nothing| -> Child {
            let words = match nothing {
                None => return plain().into(),
                Some(true) => "No saves match.",
                Some(false) => "No saves in the folder.",
            };
            label(words).style("Faint").into()
        },
    );
    let search = line_edit()
        .name("search")
        .label("Search the saves")
        .placeholder("Type to search by name, area or date")
        .expand_x()
        .on(|tree, node, _: &TextChanged| {
            let text = tree
                .get::<LineEdit>(node)
                .map(|edit| edit.text().to_owned())
                .unwrap_or_default();
            change(tree, |browser| browser.search = text);
        })
        .then(|tree, node| {
            // A gamepad's player would get the keyboard on the screen at once.
            let has_pad = tree
                .resource::<Input>()
                .is_some_and(|input| input.last_used().is_pad());
            if !has_pad {
                tree.defer(move |tree| tree.grab_focus(node));
            }
        });
    let mut last = row_end();
    if has_runs {
        last = last.child(
            button("All runs")
                .style("Choice")
                .min_width(10.0 * SIZE)
                .on_press(|tree, _| step_back(tree)),
        );
    }
    last = last.child(back_button(|tree| {
        change(tree, |browser| browser.has_runs = false);
        step_back(tree);
    }));
    let list = scroll_down()
        .expand()
        .child(column().expand_x().child(nothing).child(list));
    let both = row()
        .gap(2.0 * SIZE)
        .child(column().gap(8.0).expand().child(list).child(last))
        .child(details());
    let both = fitted(both, |tree| Vec2::new(0.0, list_height(tree)));
    column()
        .gap(8.0)
        .child(note(&words))
        .child(search)
        .child(both)
}

/// The save that the player has pointed at last, or else the first.
fn looked_at(browser: &Browser) -> Option<&Saved> {
    let shown = browser.shown();
    let is_it = |save: &&&Saved| Some(&save.file) == browser.looked_at.as_ref();
    shown.iter().find(is_it).or(shown.first()).copied()
}

/// Whether choosing a save does not load it yet, because a game is being played that would be lost.
fn needs_two_steps(tree: &Tree) -> bool {
    tree.resource::<Play>()
        .is_some_and(|play| !play.stepper.player_dead() && !play.stepper.game_ended())
}

/// A save as a row to press.
pub fn line(save: &Saved) -> Element<ButtonBox> {
    let mark = save.is_autosave().then_some("Auto");
    let (text, style) = if save.can_load() {
        (save.details(), "Faint")
    } else {
        (save.refusal.clone(), "SmallError")
    };
    button_box(two_lines(&save.name, mark, &text, style))
        .style("Line")
        .label(&save.name)
        .expand_x()
        .min_height(ROW)
}

fn entry(save: &Saved) -> Element<ButtonBox> {
    let (first, second, file) = (save.file.clone(), save.file.clone(), save.file.clone());
    let own = save.file.clone();
    let look_at = |tree: &mut Tree, file: &str| {
        change(tree, |browser| browser.looked_at = Some(file.to_owned()));
    };
    line(save)
        .behavior(Marked {
            file: own.clone(),
            was: false,
        })
        .draw(move |tree, _, painter| {
            if is_looked_at(tree, &own) {
                let room = painter.rect();
                ring(painter.canvas, room, THIN * 1.5, COLORS.highlight);
            }
        })
        .name(&save.file)
        .tooltip(&save.refusal)
        .disabled(!save.can_load())
        .on(move |tree, _, _: &FocusEntered| look_at(tree, &first))
        .on(move |tree, _, _: &MouseEntered| {
            // A save that waits for "Load" stays chosen while the mouse goes there.
            if !needs_two_steps(tree) {
                look_at(tree, &second);
            }
        })
        .on_press(move |tree, _| {
            if needs_two_steps(tree) {
                look_at(tree, &file);
            } else {
                loading::load(tree, &file);
            }
        })
}

fn is_looked_at(tree: &Tree, file: &str) -> bool {
    tree.resource::<Browser>()
        .and_then(looked_at)
        .is_some_and(|save| save.file == file)
}

/// Draws a row again when it becomes the chosen one, or stops being that.
#[derive(Debug)]
struct Marked {
    file: String,
    was: bool,
}

impl Behavior for Marked {
    fn process(&mut self, tree: &mut Tree, node: NodeId, _: f32) {
        let is_it = is_looked_at(tree, &self.file);
        if is_it != self.was {
            self.was = is_it;
            tree.redraw(node);
        }
    }
}

fn two_lines(name: &str, mark: Option<&str>, below: &str, style: &str) -> Element<Column> {
    let mut first = row().gap(8.0).child(label(name).ellipsis().expand_x());
    if let Some(mark) = mark {
        first = first.child(label(mark).style("SmallGold"));
    }
    column()
        .gap(0.0)
        .expand_x()
        .align_y(Align::Center)
        .child(first)
        .child(label(below).ellipsis().style(style).expand_x())
}

/// The picture of a save, large, or a place for it.
pub(super) fn shot(
    tree: &mut Tree,
    file: Option<&str>,
    size: impl Fn(&Tree) -> Vec2 + 'static,
) -> Child {
    let shown = file
        .and_then(|file| saving::picture(tree, file))
        .and_then(|bytes| icons::show(tree, &bytes).ok());
    match shown {
        Some((texture, source)) => {
            let picture = picture(texture, source).fit(PictureFit::Contain);
            fitted(picture.name("picture"), size).into()
        }
        None => {
            let none = center().child(label("No picture").style("Faint"));
            fitted(panel().style("Well").child(none), size).into()
        }
    }
}

/// Where, when, how long and who: a line for each, or two lines where there is little room.
pub(super) fn facts(save: &Saved, is_short: bool) -> Element<Column> {
    let character = match (save.class.as_str(), save.level) {
        (class, 1..) if !class.is_empty() => format!("{class}, level {}", save.level),
        (_, 1..) => format!("Level {}", save.level),
        (class, _) => class.to_owned(),
    };
    let character = [save.who.as_str(), &character]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(", ");
    let time = saved::when(save.modified);
    let played = save.played.map(saved::played).unwrap_or_default();
    let all = column().gap(2.0).expand_x();
    if is_short {
        let line = |text: String| label(&text).style("Faint").ellipsis().expand_x();
        let mut time = time;
        if !played.is_empty() {
            time = format!("{time}, {played}");
        }
        return all
            .child(line(save.place().to_owned()))
            .child(line(time))
            .child(line(character));
    }
    let facts = [
        ("Place", save.place().to_owned()),
        ("Saved", time),
        ("Played", played),
        ("Character", character),
        ("Run", save.run.clone()),
    ];
    let rows = facts
        .into_iter()
        .filter(|(_, value)| !value.is_empty())
        .map(|(name, value)| {
            siloxide::prelude::row()
                .gap(SIZE)
                .expand_x()
                .child(label(name).style("Caption").min_width(6.0 * SIZE))
                .child(
                    label(&value)
                        .style("Ordinary")
                        .wrap(Wrap::WordSmart)
                        .max_lines(2)
                        .expand_x(),
                )
        });
    all.children(rows)
}

/// The picture of the save that the player points at, what is known of it, and the button that loads it.
fn details() -> Element<Follow> {
    follow(
        |tree| {
            let browser = tree.resource::<Browser>()?;
            Some((looked_at(browser).cloned(), is_tight(tree)))
        },
        |tree, seen| {
            // The width of the picture, also with no save to show.
            let as_wide = fitted(plain().untouchable(), |tree| {
                Vec2::new(picture_size(tree).x, 0.0)
            });
            let all = column().gap(SIZE * 0.6).child(as_wide);
            let Some((Some(save), is_short)) = seen else {
                return all;
            };
            let mut about = column()
                .gap(SIZE * 0.6)
                .expand_x()
                .child(shot(tree, Some(&save.file), picture_size))
                .child(
                    label(&save.name)
                        .style("Item")
                        .name("about")
                        .ellipsis()
                        .expand_x(),
                )
                .child(facts(save, *is_short));
            if !save.can_load() {
                let why = format!("✗ {}", save.refusal);
                about = about.child(note(&why).style("SmallError"));
            }
            let file = save.file.clone();
            // In a small window not all of it has room, and the button below has to be seen.
            all.child(scroll_down().expand().child(about)).child(
                button("Load")
                    .style("Primary")
                    .name("load")
                    .expand_x()
                    .disabled(!save.can_load())
                    .tooltip(&save.refusal)
                    .on_press(move |tree, _| loading::load(tree, &file)),
            )
        },
    )
}

/// What can be renamed or deleted.
#[derive(Debug, Clone)]
enum Thing {
    Save(Saved),
    Run(Run),
}

impl Thing {
    fn name(&self) -> &str {
        match self {
            Self::Save(save) => &save.name,
            Self::Run(run) => &run.folder,
        }
    }

    fn kind(&self) -> &str {
        match self {
            Self::Save(_) => "save",
            Self::Run(_) => "run",
        }
    }

    /// Which of the pages for it is about it, before its name.
    fn article(&self) -> &str {
        match self {
            Self::Save(_) => "",
            Self::Run(_) => "run ",
        }
    }

    fn change(&self, tree: &mut Tree, change: &Change) -> Result<(), String> {
        let result = match self {
            Self::Save(save) => saving::change_save(tree, &save.file, change),
            Self::Run(run) => saving::change_run(tree, &run.folder, change),
        };
        result.map_err(|error| error.to_string())
    }
}

/// Add the buttons to rename and delete to a line of the list.
fn deeds(line: Element<Row>, thing: Thing) -> Element<Row> {
    let other = thing.clone();
    let deed = |text: &str| button(text).style("SmallButton").expand_x();
    // One above the other, so that the line has the width for its words.
    let both = column()
        .gap(2.0)
        .align_y(Align::Center)
        .child(deed("Rename").on_press(move |tree, _| ask_for_name(tree, thing.clone(), None, "")))
        .child(deed("Delete").on_press(move |tree, _| ask_to_delete(tree, other.clone())));
    line.child(both)
}

/// The row of a save, with its buttons for the mouse beside it.
pub(super) fn save_row(line: Element<ButtonBox>, save: &Saved) -> Element<Row> {
    let row = row().gap(6.0).expand_x().child(line);
    deeds(row, Thing::Save(save.clone()))
}

fn ask_to_delete(tree: &mut Tree, thing: Thing) {
    let text = match &thing {
        Thing::Save(save) => format!("Delete save '{}'? This cannot be undone.", save.name),
        Thing::Run(run) => format!(
            "Delete run '{}' and its {}? This cannot be undone.",
            run.folder,
            saved::count(run.saves.len())
        ),
    };
    dialog(&format!("Delete {}?", thing.kind()))
        .text(&text)
        .confirm("Delete")
        .cancel("Cancel")
        .unfocused()
        .on_confirm(move |tree, _| match thing.change(tree, &Change::Delete) {
            Ok(()) => tell(
                tree,
                &format!("Deleted {}'{}'.", thing.article(), thing.name()),
            ),
            Err(error) => super::complain(tree, error),
        })
        .open(tree);
}

/// Ask for another name, again if the first was refused, and `why`.
fn ask_for_name(tree: &mut Tree, thing: Thing, typed: Option<&str>, why: &str) {
    let name = typed.unwrap_or(thing.name()).to_owned();
    let field = line_edit()
        .name("new name")
        .label("New name")
        .text(&name)
        .max_length(64)
        .expand_x()
        .then(|tree, node| {
            tree.defer(move |tree| {
                tree.grab_focus(node);
                if let Some(edit) = tree.get_mut::<LineEdit>(node) {
                    edit.select_all();
                }
            });
        });
    let mut asked = dialog(&format!("Rename {}", thing.kind()))
        .child(label("Letters, digits, spaces, - and _.").style("Faint"))
        .child(field)
        .confirm("Rename")
        .cancel("Cancel");
    if !why.is_empty() {
        asked = asked.child(note(why).style("SmallError"));
    }
    let node = asked
        .on_confirm(move |tree, node| {
            let name = tree
                .find_anywhere(node, "new name")
                .and_then(|field| tree.get::<LineEdit>(field))
                .map(|edit| edit.text().trim().to_owned())
                .unwrap_or_default();
            if name == thing.name() {
                return;
            }
            match thing.change(tree, &Change::Rename(name.clone())) {
                Ok(()) => {
                    let (article, old) = (thing.article(), thing.name());
                    tell(tree, &format!("Renamed {article}'{old}' to '{name}'."));
                }
                Err(error) => ask_for_name(tree, thing.clone(), Some(&name), &error),
            }
        })
        .open(tree);
    // Enter in the field is as good as the button.
    let field = tree.find_anywhere(node, "new name");
    if let Some(field) = field {
        tree.on(field, move |tree, _, _: &TextSubmitted| {
            tree.emit(node, &siloxide::ui::Confirmed);
            tree.free_later(node);
        });
    }
}

/// How often a save or a run was renamed or deleted, for a list that is to look again.
#[derive(Debug)]
pub(super) struct Changes(pub u64);

/// Say what was done, and look which saves there are now.
fn tell(tree: &mut Tree, news: &str) {
    let saves = saving::list(tree).unwrap_or_default();
    change(tree, |browser| {
        browser.settle(saves);
        news.clone_into(&mut browser.news);
    });
    if let Some(screens) = tree.resource_mut::<Screens>() {
        screens.message.clear();
    }
    title::read_saves(tree);
    let changes = tree.resource::<Changes>().map_or(0, |changes| changes.0);
    tree.insert_resource(Changes(changes + 1));
}

/// F2 and Delete do the same to the row that has the focus.
#[derive(Debug)]
pub(super) struct Keys;

impl Behavior for Keys {
    fn unhandled_input(&mut self, tree: &mut Tree, _: NodeId, event: &InputEvent) -> bool {
        let (renames, deletes) = (event.is_press(Key::F2), event.is_press(Key::Delete));
        if !renames && !deletes {
            return false;
        }
        let Some(name) = tree.focused().map(|node| tree.name(node).to_owned()) else {
            return false;
        };
        let saves = saving::list(tree).unwrap_or_default();
        let save = saves.iter().find(|save| save.file == name);
        let of_run = |run: &Run| !run.folder.is_empty() && format!("run {}", run.folder) == name;
        let thing = save.cloned().map(Thing::Save).or_else(|| {
            let found = runs(&saves).into_iter().find(of_run);
            found.map(Thing::Run)
        });
        match thing {
            Some(thing) if renames => ask_for_name(tree, thing, None, ""),
            Some(thing) => ask_to_delete(tree, thing),
            None => return false,
        }
        true
    }
}
