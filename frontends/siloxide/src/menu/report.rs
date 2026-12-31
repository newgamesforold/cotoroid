// SPDX-License-Identifier: GPL-3.0-or-later
//! "Report a problem" in the menu of the game: a form that leads to the project's page for issues, with the files that the
//! player wants to add. The rules and texts are those of `frontends/godot/scripts/report_page.gd`.
//!
//! What is written stays while the menu is open, so that nothing is lost on the way to the picture and back.

mod marking;
mod writing;

use cotoroid_frontend::issue_report::{KINDS, TITLE_MAX, WHAT_MAX, Words};
use siloxide::app::{PendingPicture, System};
use siloxide::canvas::TextureId;
use siloxide::gpu::Image;
use siloxide::prelude::*;
use siloxide::ui::{TextChanged, option_button, text_edit};

use crate::ui::theme::SIZE;
use crate::ui::{self, Page, modal};
use marking::Mark;
use writing::Made;

pub use writing::LogFile;

const WIDTH: f32 = 40.0 * SIZE;
/// How high the field is that says what happened.
const WHAT_HEIGHT: f32 = 7.0 * SIZE;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Step {
    #[default]
    Form,
    Mark,
    Done,
}

/// A report that is being written. A resource of the tree from the first one on.
#[derive(Debug, Default)]
struct Report {
    step: Step,
    words: Words,
    with_save: bool,
    with_shot: bool,
    /// What was seen before the menu was opened.
    shot: Option<Shot>,
    marks: Vec<Mark>,
    /// Draw lines instead of rings.
    pen: bool,
    made: Option<Made>,
    /// The page for issues was opened with it.
    sent: bool,
}

#[derive(Debug)]
struct Shot {
    image: Image,
    texture: Option<TextureId>,
}

fn with<R: Default>(tree: &mut Tree, act: impl FnOnce(&mut Report) -> R) -> R {
    tree.resource_mut::<Report>().map(act).unwrap_or_default()
}

fn get<R: Default>(tree: &Tree, read: impl FnOnce(&Report) -> R) -> R {
    tree.resource::<Report>().map(read).unwrap_or_default()
}

/// What the window showed when the menu was about to cover it. A resource of the tree while the menu is open.
#[derive(Debug)]
struct Before {
    picture: PendingPicture,
    image: Option<Image>,
}

/// Keep what the window shows at the end of this frame, for a report that may follow. Whatever is to cover it must wait for
/// the next frame.
pub fn look(tree: &mut Tree) {
    let picture = tree.resource_mut::<Window>().map(Window::take_picture);
    if let Some(picture) = picture {
        tree.insert_resource(Before {
            picture,
            image: None,
        });
    }
}

/// The menu is closed, so nobody will ask any more what was before it.
pub fn look_away(tree: &mut Tree) {
    tree.remove_resource::<Before>();
}

/// What the window showed before the menu, or only the world if that is not known.
fn before(tree: &mut Tree) -> Option<Image> {
    if let Some(before) = tree.resource_mut::<Before>() {
        match before.picture.poll() {
            Some(Ok(image)) => before.image = Some(image),
            Some(Err(error)) => log::warn!("there is no picture of the window: {error}"),
            None => {}
        }
        if before.image.is_some() {
            return before.image.clone();
        }
    }
    crate::saving::shot(tree)
}

/// Begin a new report about this moment.
pub fn open(tree: &mut Tree) {
    let image = before(tree);
    let shot = image.map(|image| {
        let texture = marking::upload(tree, &image)
            .inspect_err(|error| log::warn!("the picture cannot be shown: {error}"));
        Shot {
            image,
            texture: texture.ok(),
        }
    });
    tree.insert_resource(Report {
        shot,
        words: Words {
            kind: KINDS[0].to_owned(),
            ..Words::default()
        },
        ..Report::default()
    });
    ui::open(tree, Some(Page::Report));
}

/// Leave the page that is shown: the picture for the form, and the rest for the menu.
pub fn step_back(tree: &mut Tree) {
    match get(tree, |report| report.step) {
        Step::Mark => leave_picture(tree),
        Step::Form | Step::Done => ui::open(tree, Some(Page::Pause)),
    }
}

fn go(tree: &mut Tree, step: Step) {
    with(tree, |report| report.step = step);
    ui::clear_message(tree);
}

/// Who has marked something wants it to be seen.
fn leave_picture(tree: &mut Tree) {
    with(tree, |report| {
        report.with_shot |= !report.marks.is_empty();
    });
    go(tree, Step::Form);
}

pub fn screen() -> Element<Center> {
    let pages = follow(
        |tree| get(tree, |report| report.step),
        |tree, step| {
            let page = match step {
                Step::Form => form(tree),
                Step::Mark => picture(tree),
                Step::Done => done(tree),
            };
            page.expand_x()
        },
    );
    let title = label("Report a problem")
        .style("Heading")
        .align_x(Align::Center);
    let content = column()
        .gap(0.7 * SIZE)
        .child(title)
        .child(pages.expand_x())
        .child(ui::message_line());
    modal("Frame", WIDTH, content).name("report")
}

fn note(text: &str) -> Element<Label> {
    label(text).style("Faint").wrap(Wrap::WordSmart).expand_x()
}

fn choice(text: &str) -> Element<Button> {
    button(text).style("Choice").expand_x()
}

fn focused<W: siloxide::ui::Widget>(element: Element<W>) -> Element<W> {
    element.then(|tree, node| tree.defer(move |tree| tree.grab_focus(node)))
}

fn form(tree: &mut Tree) -> Element<Column> {
    let (words, with_save, with_shot, has_shot, marks) = tree
        .resource::<Report>()
        .map(|report| {
            (
                report.words.clone(),
                report.with_save,
                report.with_shot,
                report.shot.is_some(),
                report.marks.len(),
            )
        })
        .unwrap_or_default();
    let title = focused(line_edit())
        .name("title")
        .text(&words.title)
        .placeholder("In a few words")
        .max_length(TITLE_MAX)
        .expand_x()
        .on(|tree, _, text: &TextChanged| {
            with(tree, |report| {
                text.0.as_ref().clone_into(&mut report.words.title)
            });
        });
    let kind = KINDS.iter().position(|kind| *kind == words.kind);
    let kinds = option_button(KINDS)
        .name("kind")
        .selected(kind.unwrap_or_default())
        .expand_x()
        .on_select(|tree, _, kind| {
            with(tree, |report| {
                KINDS[kind].clone_into(&mut report.words.kind)
            });
        });
    let what = text_edit()
        .name("what")
        .text(&words.what)
        .placeholder("What happened, and what you expected to happen")
        .with(|edit| edit.set_max_length(Some(WHAT_MAX)))
        .min_height(WHAT_HEIGHT)
        .expand_x()
        .on(|tree, _, text: &TextChanged| {
            with(tree, |report| {
                text.0.as_ref().clone_into(&mut report.words.what)
            });
        });
    let save = check_box("Attach a save of this moment")
        .on_if(with_save)
        .on_press(|tree, _| with(tree, |report| report.with_save = !report.with_save));
    let shot = check_box("Attach a screenshot")
        .on_if(with_shot)
        .disabled(!has_shot)
        .expand_x()
        .on_press(|tree, _| with(tree, |report| report.with_shot = !report.with_shot));
    let mark = match marks {
        0 => "Mark up screenshot".to_owned(),
        marks => format!("Mark up screenshot ({marks})"),
    };
    let mark = button(&mark)
        .style("Choice")
        .name("mark")
        .disabled(!has_shot)
        .on_press(|tree, _| go(tree, Step::Mark));
    // Without files there is nothing to export.
    let export = follow(
        |tree| get(tree, |report| report.with_save || report.with_shot),
        |_, has_files| {
            choice("Export files only")
                .name("export")
                .disabled(!has_files)
                .on_press(|tree, _| make(tree, false))
        },
    );
    let send = button("Open the issue page")
        .style("Primary")
        .expand_x()
        .on_press(|tree, _| make(tree, true));
    let fields = column()
        .gap(0.5 * SIZE)
        .expand_x()
        .child(note(
            "Opens an issue on the project's GitHub page in your browser, filled in with what you write here and details of \
             your game and computer. You need a GitHub account to send it.",
        ))
        .child(title)
        .child(kinds)
        .child(what)
        .child(label("Files to attach (optional)").style("Subheading"))
        .child(save)
        .child(note(
            "The developers can load the game where you are. It holds your character, party and progress.",
        ))
        .child(row().gap(0.5 * SIZE).child(shot).child(mark));
    // In a small window the fields scroll, and the buttons stay in sight.
    column()
        .gap(0.5 * SIZE)
        .child(scroll_down().fit().expand_x().child(fields))
        .child(
            row()
                .gap(0.5 * SIZE)
                .child(send)
                .child(export.expand_x())
                .child(choice("Back").on_press(|tree, _| step_back(tree))),
        )
}

fn picture(tree: &mut Tree) -> Element<Column> {
    let shot = tree
        .resource::<Report>()
        .and_then(|report| report.shot.as_ref());
    let shot = shot.and_then(|shot| {
        let size = Vec2::new(shot.image.width as f32, shot.image.height as f32);
        Some((shot.texture?, size))
    });
    let shown: Child = match shot {
        Some((texture, size)) => focused(marking::picture(texture, size)).into(),
        None => note("The picture cannot be shown.").into(),
    };
    let pen = check_box("Pen")
        .on_if(get(tree, |report| report.pen))
        .on_press(|tree, _| with(tree, |report| report.pen = !report.pen));
    let undo = button("Undo").style("Choice").on_press(|tree, _| {
        with(tree, |report| _ = report.marks.pop());
    });
    let clear = button("Clear")
        .style("Choice")
        .on_press(|tree, _| with(tree, |report| report.marks.clear()));
    let done = button("Done")
        .style("Primary")
        .min_width(10.0 * SIZE)
        .on_press(|tree, _| leave_picture(tree));
    let count = follow(
        |tree| get(tree, |report| report.marks.len()),
        |_, marks| {
            let words = match marks {
                0 => "No marks yet".to_owned(),
                1 => "1 mark".to_owned(),
                marks => format!("{marks} marks"),
            };
            label(&words).style("Faint").align_y(Align::Center)
        },
    );
    // What is done to the marks at the left, and the way on at the right.
    let undo = undo.min_width(7.0 * SIZE);
    let clear = clear.min_width(7.0 * SIZE);
    let tools = row()
        .gap(0.5 * SIZE)
        .child(pen.align_y(Align::Center))
        .child(undo)
        .child(clear)
        .child(count)
        .child(spacer())
        .child(done);
    column()
        .gap(0.6 * SIZE)
        .child(label("Mark up the screenshot").style("Subheading"))
        .child(note(
            "Drag to ring what is wrong, or turn on Pen to draw. With a controller, move the cross and press the accept \
             button to ring it.",
        ))
        .child(shown)
        .child(tools)
}

/// Make the report of what was written: with `send`, open the page for issues; without, only write the files.
fn make(tree: &mut Tree, send: bool) {
    let Some(report) = tree.remove_resource::<Report>() else {
        return;
    };
    let shot = report.shot.as_ref().filter(|_| report.with_shot);
    let picture = shot.map(|shot| marking::bake(&shot.image, &report.marks));
    let made = writing::make(tree, &report.words, report.with_save, picture.as_ref());
    tree.insert_resource(report);
    let made = match made {
        Ok(made) => made,
        Err(error) => {
            ui::complain(tree, format!("The report could not be made: {error}"));
            return;
        }
    };
    if send {
        visit(tree, &made.url);
        if made.is_cut {
            copy(tree, &made.body);
        }
    } else {
        copy(tree, &made.details);
    }
    if made.files.is_some() {
        show_files(tree, &made);
    }
    with(tree, |report| {
        report.made = Some(made);
        report.sent = send;
        report.step = Step::Done;
    });
}

fn done(tree: &mut Tree) -> Element<Column> {
    let made = tree
        .resource::<Report>()
        .and_then(|report| Some((report.made.clone()?, report.sent)));
    let Some((made, sent)) = made else {
        return column();
    };
    let mut words = match (sent, &made.files) {
        (false, _) => {
            "The files are in the folder that opened. To add them to an issue you already sent, drag them into a comment on it. \
             The report's details are on the clipboard: paste them in the same comment."
        }
        (true, Some(_)) => {
            "The issue page opened in your browser. Drag the files from the folder that opened into the issue's box, then press \
             Submit."
        }
        (true, None) => "The issue page opened in your browser. Check it, then press Submit.",
    }
    .to_owned();
    if sent && made.is_cut {
        words += " Your description was too long for the link: the whole text is on the clipboard, paste it in.";
    }
    let page = column()
        .gap(0.5 * SIZE)
        .child(note(&words))
        .child(note(&format!("Report {}.", made.id)));
    let files = made.files.is_some().then(|| {
        let made = made.clone();
        choice("Show the files").on_press(move |tree, _| show_files(tree, &made))
    });
    let page = page.children(files);
    let page = if sent {
        let (url, body) = (made.url, made.body);
        page.child(choice("Open the issue page again").on_press(move |tree, _| visit(tree, &url)))
            .child(choice("Copy the issue text").on_press(move |tree, _| copy(tree, &body)))
    } else {
        let details = made.details;
        page.child(choice("Copy the details").on_press(move |tree, _| copy(tree, &details)))
    };
    page.child(
        focused(button("Done").style("Primary").expand_x()).on_press(|tree, _| step_back(tree)),
    )
}

/// Ask something of the system, and say so if it cannot be done.
fn ask(tree: &mut Tree, act: impl FnOnce(&mut System) -> std::io::Result<()>) {
    let asked = tree.resource_mut::<System>().map(act);
    if let Some(Err(error)) = asked {
        ui::complain(tree, error);
    }
}

fn visit(tree: &mut Tree, address: &str) {
    ask(tree, |system| system.open_address(address));
}

fn copy(tree: &mut Tree, text: &str) {
    ask(tree, |system| system.clipboard().set_text(text));
}

fn show_files(tree: &mut Tree, made: &Made) {
    if let Some(file) = &made.files {
        ask(tree, |system| system.show_file(file));
    }
}
