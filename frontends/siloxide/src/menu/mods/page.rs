// SPDX-License-Identifier: GPL-3.0-or-later
//! The page of the mods: the folder in the strip at the top, the list and what is known of one mod beside each other, and
//! applying in the strip at the foot.

use siloxide::prelude::*;
use siloxide::settings::SettingsTree;
use siloxide::ui::Style;

use super::{
    Check, Doing, Mods, USE, act, ask_for_folder, detail, leave, list, open_folder,
    suggested_folder, use_suggested,
};
use crate::settings;
use crate::ui::backdrop;
use crate::ui::bay::{Around, Frame, Put, Spot, around};
use crate::ui::kit::u;
use crate::ui::page::between_strips;
use crate::ui::theme::{COLORS, SIZE};

/// Whether the notes on how mods work are open.
const NOTES: &str = "hidden.mods_howto_open";

const HOW_TO: [&str; 6] = [
    "Put each mod's downloaded archive (.zip, .7z or .rar), whole and not unpacked, in your mods folder. A folder that \
     holds an already unpacked mod works too.",
    "Mods install in list order, top first. When two mods change the same thing, the lower one wins. The list starts in \
     file-name order, so number prefixes (001, 002...) set it; drag a row to change it.",
    "Installers are not run. Cotoroid reads what they would do and applies it to its own copy; your game files are never \
     changed.",
    "Some mods ask you to choose (pick one, or pick any). A mod that needs a choice stays off until you choose.",
    "After any change press Apply. The first Apply of big texture packs can take minutes; later ones reuse the work.",
    "Turn on Play with mods to use them for New Game and Load. Saves remember which mods they were made with.",
];

/// How wide what is known of a mod is, and the same where there is little room.
const DETAIL: [f32; 2] = [27.0, 23.0];

/// The list, or what is known of one mod, between the two strips.
fn place(is_detail: bool) -> Spot {
    Spot::straight(move |frame| {
        let detail = u(DETAIL[usize::from(frame.is_tight())]);
        let (from, to) = (frame.left + frame.margin(), frame.right - frame.margin());
        let split = to - detail;
        let (from, to) = if is_detail {
            (split, to)
        } else {
            (from, split - u(0.6))
        };
        Rect {
            min: Vec2::new(from, frame.top()),
            max: Vec2::new(to, frame.foot()),
        }
    })
    .broad(if is_detail {
        [false, true, true, false]
    } else {
        [true, false, false, true]
    })
}

/// Both of them, for what says where the mods are to be kept.
fn whole() -> Spot {
    Spot::straight(|frame: &Frame| {
        let half = (u(26.0)).min((frame.right - frame.left) / 2.0 - frame.margin());
        let middle = frame.middle().x;
        Rect {
            min: Vec2::new(middle - half, frame.top()),
            max: Vec2::new(middle + half, frame.foot()),
        }
    })
    .broad([true; 4])
}

/// The page over the title.
pub fn screen() -> Element<Plain> {
    let body = follow(changes, |tree, _| panes(tree));
    let foot = follow(
        |tree| (changes(tree), settings::is_on(tree, USE)),
        |tree, _| foot(tree),
    )
    .expand_x()
    .name("apply mods");
    let head = follow(changes, |tree, _| folder(tree)).expand_x();
    let page = between_strips(
        row().align_y(Align::Center).child(head),
        row().align_y(Align::Center).child(foot),
        backdrop::plainly(),
        around().put(
            &Spot::straight(|frame| Rect {
                min: Vec2::ZERO,
                max: frame.window,
            }),
            body,
        ),
    );
    plain().fill().mouse(MouseFilter::Stop).child(page)
}

/// Everything that is seen depends on this.
fn changes(tree: &Tree) -> u64 {
    tree.resource::<Mods>().map_or(0, |mods| mods.changes)
}

pub fn small(text: &str, color: Color) -> Element<Label> {
    label(text)
        .style("Faint")
        .look(Style::new().text(color))
        .wrap(Wrap::WordSmart)
}

fn folder(tree: &Tree) -> Element<Row> {
    let all = row().gap(0.6 * SIZE);
    let Some(mods) = tree.resource::<Mods>() else {
        return all;
    };
    let model = mods.model.clone().unwrap_or_default();
    let folder = model.folder.as_deref();
    let shown = folder.unwrap_or("not chosen");
    let is_looking = matches!(mods.doing, Some(Doing::Looking | Doing::Choosing));
    let (state, color) = if mods.needs_folder() {
        ("", COLORS.text_2)
    } else if is_looking {
        ("Looking at the folder", COLORS.better)
    } else if model.stale {
        ("Apply needed", COLORS.worse)
    } else if model.applied.is_some() {
        ("Applied", COLORS.better)
    } else {
        ("Nothing to apply", COLORS.better)
    };
    let is_locked = mods.is_locked();
    let does = |text: &str, is_off: bool, act: fn(&mut Tree)| {
        button(text)
            .style("Choice")
            .align_y(Align::Center)
            .disabled(is_off)
            .on_press(move |tree, _| act(tree))
    };
    let again = if mods.doing == Some(Doing::Looking) {
        "Looking..."
    } else {
        "Refresh"
    };
    let middle = |label: Element<Label>| label.align_y(Align::Center);
    all.align_y(Align::Center)
        .child(middle(label("Mods").style("Value")))
        .child(middle(label("Folder").style("Caption")))
        .child(middle(label(shown).ellipsis().expand_x()).name("mods folder"))
        .child(middle(label(state).look(Style::new().text(color))).name("mods state"))
        .child(does("Open folder", folder.is_none(), open_folder))
        .child(does(
            "Change folder",
            !mods.can_choose_folder(),
            ask_for_folder,
        ))
        .child(
            does(again, is_locked || mods.needs_folder(), |tree| {
                act(tree, Mods::look);
            })
            .name("refresh"),
        )
}

fn notes(is_open: bool) -> Element<Column> {
    let sign = if is_open { "▼" } else { "▶" };
    let head = button(&format!("{sign}  How mods work"))
        .style("Line")
        .name("how mods work")
        .text_align(Align::Start)
        .tooltip("Show or hide these notes")
        .on_press(move |tree, _| tree.set_setting(NOTES, !is_open));
    let lines = HOW_TO
        .iter()
        .filter(|_| is_open)
        .map(|line| small(&format!("- {line}"), COLORS.text));
    column().gap(u(0.3)).child(head).children(lines)
}

/// Where the mods are to be kept, for those who have not chosen yet.
fn choose_folder(mods: &Mods) -> Element<Column> {
    let is_off = !mods.can_choose_folder();
    let folder = mods.model.as_ref().and_then(suggested_folder);
    let offer = folder.map(|folder| {
        let is_there = folder.is_dir();
        let note = if is_there {
            ""
        } else {
            "  (it does not exist yet; it is created only when you confirm)"
        };
        let text = format!("Suggested: {}{note}", folder.display());
        let take = if is_there {
            "Use this folder"
        } else {
            "Create it and use it"
        };
        column()
            .gap(0.6 * SIZE)
            .child(small(&text, COLORS.text).name("suggested folder"))
            .child(
                button(take)
                    .style("Primary")
                    .disabled(is_off)
                    .on_press(|tree, _| use_suggested(tree)),
            )
    });
    column().child(
        column()
            .gap(0.6 * SIZE)
            .child(label("Choose your mods folder").style("Heading"))
            .child(
                label(
                    "Mods are kept in one folder that you choose. Put each mod there as the archive you downloaded (.zip, \
                     .7z or .rar), or as a folder. Cotoroid only reads that folder and never changes it; the order and \
                     options you set here are kept in Cotoroid's own list.",
                )
                .wrap(Wrap::WordSmart),
            )
            .children(offer)
            .child(
                button("Choose another folder...")
                    .style("Choice")
                    .disabled(is_off)
                    .on_press(|tree, _| ask_for_folder(tree)),
            ),
    )
}

fn panes(tree: &Tree) -> Element<Around> {
    let all = around();
    let Some(mods) = tree.resource::<Mods>() else {
        return all;
    };
    if mods.needs_folder() {
        let spot = whole();
        return all.put(&spot, spot.panel("Sheet", u(0.7), choose_folder(mods)));
    }
    let (at_list, at_detail) = (place(false), place(true));
    // The notes are scrolled with the list, so that they never take its whole room.
    let notes = follow(
        |tree| settings::is_on(tree, NOTES) || has_none(tree),
        |_, is_open| notes(*is_open),
    );
    let content = column()
        .gap(u(0.5))
        .child(list::list(mods, notes).expand())
        .child(follow(changes, |tree, _| bar(tree)));
    all.put(&at_list, at_list.panel("Sheet", u(0.7), content))
        .put(
            &at_detail,
            at_detail.panel("Sheet", u(0.7), detail::pane(mods)),
        )
}

/// Whether the folder is empty. Whoever has no mods yet is told how they work, and for the others the list comes first.
fn has_none(tree: &Tree) -> bool {
    let model = tree.resource::<Mods>().and_then(|mods| mods.model.as_ref());
    model.is_some_and(|model| model.mods.is_empty())
}

/// How far the manager is, with a button to stop it.
fn bar(tree: &Tree) -> Element<Column> {
    let all = column().gap(0.2 * SIZE);
    let Some(mods) = tree.resource::<Mods>().filter(|mods| mods.shows_bar()) else {
        return all;
    };
    let is_cancelling = mods.is_cancelling;
    let is_check = mods.doing == Some(Doing::Checking);
    let words = follow(
        |tree| {
            let job = tree.resource::<Mods>().map(|mods| &mods.job);
            job.map(|job| (job.step.clone(), job.detail()))
        },
        move |_, texts| {
            let (step, detail) = texts.clone().unwrap_or_default();
            let step = match step.as_str() {
                _ if is_cancelling => "Cancelling...",
                "" => "Working",
                step => step,
            };
            // A check goes through the same steps, but changes nothing.
            let step = match step.strip_prefix("Applying ") {
                Some(name) if is_check => &format!("Checking {name}"),
                _ => step,
            };
            row()
                .gap(0.8 * SIZE)
                .child(
                    small(step, COLORS.label)
                        .ellipsis()
                        .expand_x()
                        .name("mods step"),
                )
                .child(label(&detail).style("Faint"))
        },
    );
    let cancel = button("Cancel")
        .style("Choice")
        .disabled(is_cancelling)
        .on_press(|tree, _| act(tree, Mods::cancel));
    all.child(
        row()
            .gap(0.8 * SIZE)
            .child(words.expand_x().align_y(Align::Center))
            .child(cancel),
    )
    .child(
        progress(0.0)
            .style("LoadBar")
            .expand_x()
            .min_size(4.0 * SIZE, 0.3 * SIZE)
            .behavior(Bar),
    )
}

/// Fills the bar. As long as nothing can be counted, it only moves.
#[derive(Debug)]
struct Bar;

impl Behavior for Bar {
    fn process(&mut self, tree: &mut Tree, node: NodeId, _: f32) {
        let share = tree.resource::<Mods>().map(|mods| {
            let known = mods.job.fraction as f32;
            if mods.job.state.is_empty() || known < 0.0 {
                (mods.seconds * 0.6).fract()
            } else {
                known
            }
        });
        if let (Some(share), Some(bar)) = (share, tree.get_mut::<siloxide::ui::Progress>(node)) {
            bar.range.value = f64::from(share);
        }
    }
}

fn foot(tree: &Tree) -> Element<Column> {
    let Some(mods) = tree.resource::<Mods>() else {
        return column();
    };
    let is_applying = mods.doing == Some(Doing::Applying);
    let is_used = settings::is_on(tree, USE);
    let is_ready = mods
        .manager
        .modded_ready()
        .is_ok_and(|ready| ready["ready"] == true);
    let (mut text, color) = match (is_used, is_ready) {
        (true, false) => (
            "Play with mods is on, but no applied set has its assets built: the game uses the configured content until you \
             apply."
                .to_owned(),
            COLORS.worse,
        ),
        (true, true) => ("New games and loads use the applied set.".to_owned(), COLORS.text_2),
        (false, _) => (String::new(), COLORS.text_2),
    };
    if mods.check == Check::Running && !mods.needs_folder() {
        text = format!("Checking the mods against each other. {text}");
    }
    let model = mods.model.as_ref();
    let has_work = model.is_some_and(|model| {
        !model.need_folder && (model.enabled() > 0 || model.applied.is_some())
    });
    let use_them = check_box("Play with mods")
        .on_if(is_used)
        .disabled(is_applying)
        .align_y(Align::Center)
        .on_press(move |tree, _| {
            tree.set_setting(USE, !is_used);
            act(tree, |mods| mods.say("Saved.", COLORS.better));
        });
    let note = mods.note.as_ref();
    let note = note.map(|line| small(&line.0, line.1).max_lines(2).name("note"));
    let mut words = column()
        .gap(0.0)
        .expand_x()
        .align_y(Align::Center)
        .children(note);
    if !text.is_empty() {
        words = words.child(small(&text, color).max_lines(2));
    }
    column().expand_x().child(
        row()
            .gap(u(0.8))
            .align_y(Align::Center)
            .child(
                button("Back")
                    .style("Choice")
                    .on_press(|tree, _| leave(tree)),
            )
            .child(use_them)
            .child(words)
            .child(
                button("Apply")
                    .style("Primary")
                    .name("apply")
                    .min_width(u(10.0))
                    .disabled(mods.doing.is_some() || !has_work)
                    .on_press(|tree, _| act(tree, Mods::apply)),
            ),
    )
}
