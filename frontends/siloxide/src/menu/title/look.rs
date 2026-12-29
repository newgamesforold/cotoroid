// SPDX-License-Identifier: GPL-3.0-or-later
//! What the title looks like: the logo and under it the bars of the menu, in a column right of the middle, where the
//! original has them. Everything follows the height of the window.

use siloxide::canvas::Sides;
use siloxide::prelude::*;
use siloxide::ui::{Cue, FocusEntered, FocusExited, MouseEntered, Piece, State, Style, StyleBox};

use super::{Item, Page, Title, What, cards, choose, items};
use crate::menu::games::Game;
use crate::menu::{creation, first_run, mods, noise, patch_page, settings_page};
use crate::ui::saves;
use crate::ui::theme::{ERROR, GOOD, SIZE, box_style};

/// How high a bar is, how far they are apart, and how much room the small line under one takes.
const BAR: f32 = 3.1 * SIZE;
const GAP: f32 = 0.75 * SIZE;
const BELOW: f32 = 1.6 * SIZE;
/// If there is too little room the bars get smaller, but not smaller than this.
const LEAST_SCALE: f32 = 0.72;
/// How far the bar that has the focus moves to the right, and how fast.
const NUDGE: f32 = 0.5 * SIZE;
const SLIDE: f32 = 0.12;
/// Where the lowest pixel of a logo is that is written in letters, as a share of its height.
const FOOT: f32 = 0.72;
const CUT: f32 = 0.45 * SIZE;

/// The title and what is open over it.
pub fn screen() -> Element<Plain> {
    plain()
        .name("title")
        .fill()
        .mouse(MouseFilter::Stop)
        .child(follow(seen, |tree, _| menu(tree)).fill())
        .child(
            follow(cards::seen, |tree, _| cards::screen(tree))
                .fill()
                .mouse(MouseFilter::Ignore),
        )
        .child(
            follow(
                |tree| tree.resource::<Title>().map(|title| title.page),
                |tree, page| over(tree, page.unwrap_or_default()),
            )
            .fill()
            .mouse(MouseFilter::Ignore),
        )
}

/// What the menu depends on.
#[derive(Debug, PartialEq)]
struct Seen {
    size: Vec2,
    items: Vec<Item>,
    message: String,
    /// Whether that is nothing but good news.
    is_good: bool,
    profile: String,
    /// Whether a page is over it, which it would otherwise shine through.
    is_behind: bool,
}

fn seen(tree: &Tree) -> Option<Seen> {
    let title = tree.resource::<Title>()?;
    let problem = (!title.problem.is_empty()).then(|| {
        format!(
            "{} Run 'cotoroid-cli doctor' to see what is missing.",
            title.problem
        )
    });
    let notice = (!title.notice.is_empty()).then(|| title.notice.clone());
    let profile = title.profile.as_ref();
    let warning = profile.and_then(|profile| mods::warning(tree, &profile.profile));
    let is_good = title.is_good && problem.is_none() && warning.is_none();
    let lines: Vec<String> = notice.into_iter().chain(problem).chain(warning).collect();
    Some(Seen {
        size: tree.ui_size(),
        items: items(tree),
        is_behind: title.page != Page::Menu,
        message: lines.join("\n"),
        is_good,
        profile: title.profile.as_ref().map_or_else(
            || "no profile".to_owned(),
            |profile| profile.profile.clone(),
        ),
    })
}

fn over(tree: &mut Tree, page: Page) -> Child {
    let content: Child = match page {
        Page::Menu => return plain().untouchable().into(),
        Page::Load => saves::load(tree).into(),
        Page::Settings => settings_page::screen(tree).into(),
        Page::Movies => crate::story::shelf::screen(tree).into(),
        // It has a room of its own that covers all.
        Page::Creation => return creation::screen(tree).into(),
        Page::FirstRun => return first_run::screen(tree).into(),
        Page::Patches => patch_page::screen(tree).into(),
        Page::Mods => mods::screen().into(),
    };
    plain()
        .mouse(MouseFilter::Stop)
        .hold_focus()
        .draw(|_, _, painter| {
            let everything = painter.rect();
            painter
                .canvas
                .fill_rect(everything, Color::BLACK.with_alpha(150));
        })
        .child(content)
        .into()
}

/// Where everything is.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Layout {
    /// The column of the bars: from where to where across, and from where down.
    left: f32,
    width: f32,
    top: f32,
    /// How large a bar is, compared to the usual.
    scale: f32,
    /// The side of the square that the logo is in, and from where down.
    logo: f32,
    logo_top: f32,
}

/// Where the menu begins from the left, and how wide it is.
pub fn column(size: Vec2) -> [f32; 2] {
    let layout = lay_out(size, 1, 0, FOOT);
    [layout.left, layout.width]
}

/// Lay out so many bars, some of them with a line under them, in a window of this size under a logo that ends after a
/// share of its height.
fn lay_out(size: Vec2, bars: usize, lines: usize, foot: f32) -> Layout {
    let width = (size.y * 0.62).clamp(300.0, (size.x * 0.45).max(300.0));
    let middle = (size.x * 0.5 + size.y * 0.24).min(size.x - width * 0.5 - size.x * 0.03);
    let height = |scale: f32| bars as f32 * (BAR + GAP) * scale + lines as f32 * BELOW;
    let logo_top = size.y * 0.05;
    let below_logo = |logo: f32| logo_top + logo * foot + 0.6 * SIZE;
    // Room for what has to be said, and the line at the foot of the window.
    let end = size.y * 0.93 - 0.85 * SIZE * 2.4;

    let mut logo = (size.y * 0.48).min(width * 0.8);
    let too_much = below_logo(logo) + height(1.0) - end;
    let mut scale = 1.0;
    // First the bars give way, and then the logo.
    if too_much > 0.0 {
        let all = bars as f32 * (BAR + GAP);
        scale = (1.0 - too_much / all).clamp(LEAST_SCALE, 1.0);
        let largest = (end - height(scale) - below_logo(0.0)) / foot;
        logo = logo.min(largest).max(size.y * 0.1);
    }
    Layout {
        left: middle - width * 0.5,
        width,
        top: below_logo(logo),
        scale,
        logo,
        logo_top,
    }
}

fn menu(tree: &mut Tree) -> Element<Plain> {
    let all = plain().mouse(MouseFilter::Ignore);
    let (Some(title), Some(seen)) = (tree.resource::<Title>(), seen(tree)) else {
        return all;
    };
    let (size, game, chosen) = (seen.size, title.game, title.chosen);
    let lines = seen.items.iter().filter(|item| !item.below.is_empty());
    let foot = title.logo.map_or(FOOT, |logo| logo.foot);
    let layout = lay_out(size, seen.items.len(), lines.count(), foot);
    let middle = layout.left + layout.width * 0.5;
    let logo: Child = match title.logo {
        Some(logo) => picture(logo.texture, logo.size)
            .fit(PictureFit::Contain)
            .at(
                middle - layout.logo * 0.5,
                layout.logo_top,
                layout.logo,
                layout.logo,
            )
            .into(),
        None => label(game.title)
            .uppercase()
            .wrap(Wrap::WordSmart)
            .text_align(Align::Center)
            .with(|label| label.align_y = Align::End)
            .style("TitleLogo")
            .look(Style::new().text(game.accent))
            .at(
                layout.left,
                layout.logo_top,
                layout.width,
                layout.logo * 0.7,
            )
            .into(),
    };

    let version = format!(
        "Cotoroid {}  |  {}",
        env!("CARGO_PKG_VERSION"),
        seen.profile
    );
    let foot = row()
        .at(
            size.x * 0.025,
            size.y - size.y * 0.045,
            size.x * 0.95,
            size.y * 0.04,
        )
        .child(label(&version).style("Faint").expand_x())
        .child(hints());
    if seen.is_behind {
        return all.child(foot);
    }

    let mut top = layout.top;
    let mut rows = plain().fill().mouse(MouseFilter::Ignore).name("menu");
    for item in &seen.items {
        let bar = BAR * layout.scale;
        let height = bar + if item.below.is_empty() { 0.0 } else { BELOW };
        rows = rows.child(line(item, game, layout.width, bar).at(
            layout.left,
            top,
            layout.width,
            height,
        ));
        top += height + GAP * layout.scale;
    }
    // The first and the last line are next to each other, and what was chosen last has the focus.
    let rows = rows.then(move |tree, rows| tree.defer(move |tree| join(tree, rows, chosen)));

    let message_top = (size.y * 0.8).max(top + 0.5 * SIZE);
    let color = if seen.is_good { GOOD } else { ERROR };
    let message = label(&seen.message)
        .wrap(Wrap::WordSmart)
        .text_align(Align::Center)
        .style("SmallError")
        .look(Style::new().text(color))
        .name("message")
        .at(layout.left, message_top, layout.width, 2.0 * SIZE);
    all.child(logo).child(rows).child(message).child(foot)
}

/// Which keys do what now.
fn hints() -> Element<Follow> {
    follow(
        |tree| {
            let title = tree.resource::<Title>();
            let name = title.and_then(|title| {
                let is_chosen = |item: &Item| item.what == title.chosen && item.is_enabled;
                items(tree)
                    .into_iter()
                    .find(is_chosen)
                    .map(|item| item.text)
            });
            let is_open = title.is_some_and(|title| title.page != Page::Menu);
            let has_pad = tree
                .resource::<Input>()
                .is_some_and(|input| input.last_used().is_pad());
            (name, is_open, has_pad)
        },
        |_, (name, is_open, has_pad)| {
            let (moves, takes, leaves) = if *has_pad {
                ("D-pad", "A", "B")
            } else {
                ("Up / Down", "Enter", "Esc")
            };
            let mut hints = vec![format!("{moves}  Move")];
            if *is_open {
                hints.push(format!("{takes}  Select"));
                hints.push(format!("{leaves}  Back"));
            } else if let Some(name) = name {
                hints.push(format!("{takes}  {name}"));
            }
            label(&hints.join("    ")).style("Faint")
        },
    )
}

/// A bar with its text, and the small line under it.
fn line(item: &Item, game: &Game, width: f32, height: f32) -> Element<Plain> {
    let what = item.what;
    let bar = button(&item.text.to_uppercase())
        .style("TitleItem")
        .look(look(game))
        .name(item.text)
        .label(item.text)
        .disabled(!item.is_enabled)
        .at(0.0, 0.0, width - NUDGE, height)
        .on_press(move |tree, _| choose(tree, what))
        // The mouse and the keys share one place in the menu.
        .on(|tree, node, _: &MouseEntered| tree.grab_focus(node))
        .on(move |tree, node, _: &FocusEntered| {
            if let Some(title) = tree.resource_mut::<Title>() {
                title.chosen = what;
            }
            slide(tree, node, true);
        })
        .on(|tree, node, _: &FocusExited| slide(tree, node, false));
    let faint = game.text.with_alpha(if item.is_enabled { 178 } else { 89 });
    let below = label(&item.below)
        .style("Faint")
        .look(Style::new().text(faint))
        .ellipsis()
        .text_align(Align::Center)
        .at(0.0, height + 0.2 * SIZE, width - NUDGE, BELOW);
    plain().mouse(MouseFilter::Ignore).child(bar).child(below)
}

/// Move the line of a bar to the right, or back.
fn slide(tree: &mut Tree, bar: NodeId, is_out: bool) {
    let Some(line) = tree.parent(bar) else {
        return;
    };
    tree.tween(
        line,
        Tween::new()
            .then(SLIDE, Ease::Linear, move |tree, line, share| {
                let share = if is_out { share } else { 1.0 - share };
                tree.shift(line, Vec2::new(NUDGE * share, 0.0), Color::WHITE);
            })
            .decorative(),
    );
}

fn look(game: &Game) -> Style {
    let accent = game.accent;
    let bar = |fill: Color, line: Color, thick: f32| {
        let mut style = box_style(CUT, fill, line);
        style = style.with_border(thick, line);
        style
    };
    let none = Sides::all(0.0);
    let calm = |share: f32| {
        let faded = |alpha: f32| (alpha * share * 255.0) as u8;
        let fill = accent.shaded(0.22).with_alpha(faded(0.5));
        StyleBox::flat(bar(fill, accent.with_alpha(faded(0.38)), 1.0), none)
    };
    let lit = bar(accent.with_alpha(87), accent.with_alpha(242), 1.5)
        .with_glow(accent.with_alpha(77), 0.5 * SIZE);
    Style::new()
        .text(game.text)
        .color(Piece::Text, State::Focus, game.accent)
        .color(Piece::Text, State::Hover, game.accent)
        .color(Piece::Text, State::Pressed, game.accent)
        .color(Piece::Text, State::Disabled, game.text.with_alpha(82))
        .body(State::Normal, calm(1.0))
        .body(State::Hover, calm(1.0))
        .body(State::Pressed, calm(1.0))
        .body(State::Disabled, calm(0.45))
        .body(State::Focus, StyleBox::flat(lit, none))
        .sound(Cue::Hover, "")
        .sound(Cue::Focus, noise::HOVER)
        .sound(Cue::Press, noise::PRESS)
}

/// Let the focus go round, and give it to the line that was chosen last or else to the first that can be.
fn join(tree: &mut Tree, rows: NodeId, chosen: What) {
    let lines: Vec<NodeId> = tree.children(rows).to_vec();
    let bars = lines.iter().filter_map(|line| tree.children(*line).first());
    let bars: Vec<NodeId> = bars.copied().collect();
    let can_be: Vec<(What, NodeId)> = items(tree)
        .into_iter()
        .map(|item| item.what)
        .zip(bars)
        .filter(|(_, bar)| {
            tree.get::<Control>(*bar)
                .is_some_and(|control| !control.disabled)
        })
        .collect();
    let (Some((_, first)), Some((_, last))) = (can_be.first(), can_be.last()) else {
        return;
    };
    let (first, last) = (*first, *last);
    if let Some(control) = tree.control(first) {
        control.neighbors[0] = Some(last);
    }
    if let Some(control) = tree.control(last) {
        control.neighbors[1] = Some(first);
    }
    let bar = can_be
        .iter()
        .find(|(what, _)| *what == chosen)
        .map_or(first, |(_, bar)| *bar);
    tree.grab_focus(bar);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everything_stays_in_the_window() {
        for size in [
            Vec2::new(1440.0, 810.0),
            Vec2::new(1080.0, 810.0),
            Vec2::new(2880.0, 810.0),
            Vec2::new(1080.0, 607.0),
        ] {
            for bars in 5..=8 {
                let layout = lay_out(size, bars, 3, 0.72);
                let height = bars as f32 * (BAR + GAP) * layout.scale + 3.0 * BELOW;
                assert!(layout.left > 0.0 && layout.left + layout.width < size.x);
                assert!(layout.scale >= LEAST_SCALE);
                assert!(
                    layout.top + height <= size.y * 0.93,
                    "{size} {bars}: {layout:?}"
                );
            }
        }
    }

    #[test]
    fn a_large_window_leaves_everything_at_its_size() {
        let layout = lay_out(Vec2::new(1440.0, 810.0), 5, 0, 0.72);
        assert_eq!(layout.scale, 1.0);
        assert_eq!(layout.logo, 388.8);
    }
}
