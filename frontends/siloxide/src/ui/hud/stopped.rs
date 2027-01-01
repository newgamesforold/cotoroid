// SPDX-License-Identifier: GPL-3.0-or-later
//! What is there while the game stands still in a fight: the display that closes in from above and below, what happened in the last
//! round at the top left, and what the target is doing at the top right. How the chance to hit comes about takes the place of
//! that while one asks for it, also when the game runs.

use cotoroid_frontend::stepper::active_effects::EffectGroup;
use cotoroid_protocol::{ActionKind, ActionTargetView, CharacterStatusView};
use siloxide::canvas::{Outline, Turn};
use siloxide::prelude::*;

use super::fight::Fight;
use super::place::{Room, beside};
use super::recent::Recent;
use super::{name_at, portrait, target};
use crate::play::Play;
use crate::ui::backdrop::{self, lens};
use crate::ui::bay::{Frame, Put, Side, Spot, around};
use crate::ui::kit::{self, Ink, u};
use crate::ui::theme::{BROAD, COLORS, LINE};

/// How far the panels are from the edge of the picture.
const OVER: f32 = 1.0;
/// How many effects that stay are named.
const NAMED: usize = 3;
/// How high the heading of a panel is with what is above it, and each line below it.
const HEAD: f32 = 2.6;
const ROW: f32 = 1.1 * LINE + 0.1;
/// Ticks of the core in a second.
const TICKS: u64 = 60;

/// The display itself, which nothing on it can be pressed through.
pub fn display() -> Element<Plain> {
    plain().fill().untouchable().draw(|tree, _, painter| {
        painter.redraw_in(0.0);
        let share = tree.resource::<Fight>().map_or(0.0, |fight| fight.closed);
        if share > 0.0 {
            let edges = Room::now(tree).view();
            backdrop::close_in(tree, painter, edges, share);
        }
    })
}

/// Where one of the two panels is, and how much further down than usual it goes.
fn corner(room: Room, side: Side, lower: f32) -> Spot {
    let half = room.target() / 2.0 + u(0.6);
    Spot::straight(move |frame| {
        let middle = frame.middle().x;
        let [left, right] = match side {
            Side::Left => [room.margin, middle - half],
            Side::Right => [middle + half, room.window.x - room.margin],
        };
        let outer = if side == Side::Left { left } else { right };
        Rect {
            min: Vec2::new(left, u(1.1)),
            max: Vec2::new(right, edge(room.window, outer) + lower),
        }
    })
}

/// The lower edge of the panels at a place from the left. They keep away from the picture.
fn edge(window: Vec2, x: f32) -> f32 {
    lens::at(Room::of(window).view()[0], window, x) - u(OVER)
}

fn outline(place: Rect, window: Vec2) -> Outline {
    let Rect { min, max } = place;
    let [_, radius] = lens::circle(Room::of(window).view()[0], window);
    // While it slides in, all of it is as much higher.
    let off = max.y - edge(window, min.x).max(edge(window, max.x));
    let foot = |x| Vec2::new(x, edge(window, x) + off);
    Outline::new(Vec2::new(place.center().x, min.y))
        .corner(Vec2::new(max.x, min.y), BROAD)
        .line_to(foot(max.x))
        .arc_to(foot(min.x), radius * window.y, Turn::Counterclockwise)
        .corner(min, BROAD)
}

/// How much room there is below a heading, where the panel is lowest.
fn free(room: &Room, side: Side) -> f32 {
    let place = corner(*room, side, 0.0).place(room.window);
    let inner = edge(room.window, place.min.x).min(edge(room.window, place.max.x));
    inner - place.min.y - u(HEAD)
}

/// How many lines there is room for below a heading.
fn lines(room: &Room, side: Side) -> usize {
    (free(room, side) / u(ROW)).max(1.0) as usize
}

/// How much further down the panel has to go for what the chance to hit is made of.
fn lower(room: &Room, about: &About) -> f32 {
    let About::Why { terms, .. } = about else {
        return 0.0;
    };
    let is_new = |term: &(String, String, bool)| term.2;
    let second = terms.iter().skip(1).position(is_new).map(|at| at + 1);
    let first = second.unwrap_or(terms.len());
    let rows = first.max(terms.len() - first);
    let words = if room.is_tight { 2 } else { 1 };
    let need = u((rows + words) as f32 * ROW + 0.6);
    (need - free(room, Side::Right)).max(0.0)
}

/// One of the panels, which slides in from above with the display.
fn framed(
    room: Room,
    side: Side,
    lower: f32,
    content: Element<Column>,
) -> Element<crate::ui::bay::Around> {
    let spot = corner(room, side, lower);
    let content = margin(0.0)
        .with(|margin| margin.0.top = u(0.8))
        .child(content);
    let panel = panel()
        .style("HudSheet")
        .shape(outline)
        .untouchable()
        .child(beside(u(1.4), content));
    around().put(&spot, panel)
}

/// Whether there is room for the two.
fn fits(room: &Room) -> bool {
    corner(*room, Side::Left, 0.0).place(room.window).size().x > u(14.0)
}

/// Lets a panel come from above together with the display.
#[derive(Debug)]
struct Sliding {
    /// It is there at once when the player asks for it.
    side: Side,
}

impl Behavior for Sliding {
    fn process(&mut self, tree: &mut Tree, node: NodeId, _: f32) {
        let share = tree.resource::<Fight>().map_or(0.0, |fight| {
            if self.side == Side::Right && asks(fight) {
                1.0
            } else {
                backdrop::ease(fight.closed)
            }
        });
        let by = Vec2::Y * (share - 1.0) * tree.ui_size().y * lens::AWAY;
        tree.shift(node, by, Color::WHITE);
    }
}

/// What happened in the last round.
pub fn last_round() -> Element<Follow> {
    follow(
        |tree| {
            let fight = tree.resource::<Fight>()?;
            let room = Room::now(tree);
            let recent = tree.resource::<Recent>()?;
            let lines = recent.lines(lines(&room, Side::Left));
            (fight.closed > 0.0 && fits(&room) && !lines.is_empty()).then_some((room, lines))
        },
        |_, shown| {
            let Some((room, lines)) = shown else {
                return Child::from(plain().untouchable());
            };
            let all = lines.iter().map(|line| {
                let bold = numbers(line).into_iter();
                let runs = bold.map(|(text, is_number)| {
                    let run = Run::new(text);
                    if is_number { run.bold() } else { run }
                });
                rich_text("").runs(runs).untouchable()
            });
            let all = column()
                .gap(u(0.1))
                .child(label("Last round").style("Subheading").name("last round"))
                .children(all);
            framed(*room, Side::Left, 0.0, all).into()
        },
    )
    .untouchable()
    .behavior(Sliding { side: Side::Left })
}

/// A line cut into its numbers and what is between them.
fn numbers(line: &str) -> Vec<(&str, bool)> {
    let mut parts = Vec::new();
    let mut start = 0;
    let mut was = None;
    for (at, letter) in line.char_indices() {
        let is_number = letter.is_ascii_digit();
        if was.is_some_and(|was| was != is_number) {
            parts.push((&line[start..at], !is_number));
            start = at;
        }
        was = Some(is_number);
    }
    parts.push((&line[start..], was.unwrap_or_default()));
    parts
}

fn asks(fight: &Fight) -> bool {
    (fight.shows_terms || fight.is_asked) && fight.odds.preview.is_some()
}

/// What the panel at the top right is about.
#[derive(Debug, Clone, PartialEq)]
enum About {
    /// Whose face it is about, what the target is doing, the effects on it, and how an attack on it is worked out.
    Doing {
        face: Option<(String, Option<String>)>,
        does: String,
        effects: String,
        sum: Option<[String; 3]>,
        enemies: usize,
    },
    Why {
        percent: u32,
        terms: Vec<(String, String, bool)>,
        needed: String,
    },
}

/// What the target is doing, or why the chance to hit it is what it is.
pub fn about_target() -> Element<Follow> {
    follow(
        |tree| {
            let (fight, play) = (tree.resource::<Fight>()?, tree.resource::<Play>()?);
            let room = Room::now(tree);
            let target = fight.target.as_ref().filter(|target| target.is_enemy)?;
            if let Some(preview) = fight.odds.preview.as_ref().filter(|_| asks(fight)) {
                let why = About::Why {
                    percent: preview.view.hit_percent,
                    terms: target::terms(preview),
                    needed: target::needed(preview) + &target::critical(preview),
                };
                return Some((room, why));
            }
            let is_there = fight.closed > 0.0 && fits(&room);
            is_there.then(|| (room, doing(fight, play, target.index)))
        },
        |tree, shown| {
            let Some((room, about)) = shown else {
                return Child::from(plain().untouchable());
            };
            let content = match about {
                About::Why { .. } => why(about),
                About::Doing { .. } => does(tree, about),
            };
            framed(*room, Side::Right, lower(room, about), content).into()
        },
    )
    .untouchable()
    .behavior(Sliding { side: Side::Right })
}

fn doing(fight: &Fight, play: &Play, index: usize) -> About {
    let stepper = &play.stepper;
    let status = stepper.entity_id(index);
    let status = status.and_then(|id| stepper.character_status(id));
    let on = status.as_ref().and_then(aimed_at);
    let on = on
        .and_then(|id| stepper.index_of(id))
        .filter(|on| *on != index);
    let name = on.map(|on| name_at(stepper, on).unwrap_or_else(|| "Unnamed".to_owned()));
    let effects = fight.effects.get(&index);
    let sum = fight.odds.preview.as_ref().map(|preview| {
        [
            format!("{:+}", target::sum(preview, "attack")),
            target::sum(preview, "defence").to_string(),
            target::needed(preview),
        ]
    });
    About::Doing {
        face: on
            .zip(name.clone())
            .map(|(on, name)| (name, portrait(play, on))),
        does: words(status.as_ref(), name.as_deref()),
        effects: effects.map_or_else(String::new, |groups| effects_line(groups)),
        sum,
        enemies: stepper.hp_bars().iter().filter(|bar| bar.in_combat).count(),
    }
}

fn aimed_at(status: &CharacterStatusView) -> Option<cotoroid_protocol::EntityId> {
    match status.current_action.as_ref()?.target? {
        ActionTargetView::Entity(id) => Some(id),
        ActionTargetView::Position(_) => None,
    }
}

/// What someone does, in words.
fn words(status: Option<&CharacterStatusView>, on: Option<&str>) -> String {
    let action = status.and_then(|status| status.current_action.as_ref());
    let Some(action) = action else {
        return "Waiting".to_owned();
    };
    let (alone, with) = match action.kind {
        ActionKind::Attack => ("Attacking", "Attacking"),
        ActionKind::Cast => ("Using a Force power", "Using a Force power on"),
        ActionKind::Item => ("Using an item", "Using an item on"),
        ActionKind::MoveTo | ActionKind::JumpTo => ("Moving", "Moving to"),
        ActionKind::MoveAway => ("Moving away", "Moving away from"),
        ActionKind::StartConversation | ActionKind::PauseConversation => ("Talking", "Talking to"),
        ActionKind::Interact => ("Using something", "Using"),
        ActionKind::DoCommand | ActionKind::Wait | ActionKind::Animate => {
            ("Waiting", "Waiting for")
        }
    };
    match on {
        Some(on) => format!("{with} {on}"),
        None => alone.to_owned(),
    }
}

/// First what will pass, with the time that it has left, and then what stays.
fn effects_line(groups: &[EffectGroup]) -> String {
    let (stay, pass): (Vec<_>, Vec<_>) = groups.iter().partition(|group| group.permanent);
    let mut parts: Vec<String> = pass
        .iter()
        .map(|group| format!("{} {} s", group.name, group.ticks_left.div_ceil(TICKS)))
        .collect();
    let mut names: Vec<&str> = Vec::new();
    for group in &stay {
        if !names.contains(&&*group.name) {
            names.push(&group.name);
        }
    }
    if !names.is_empty() {
        let more = names.len().saturating_sub(NAMED);
        let mut line = format!("Always: {}", names[..names.len() - more].join(", "));
        if more > 0 {
            line += &format!(", and {more} more");
        }
        parts.push(line);
    }
    if parts.is_empty() {
        "No effects on it".to_owned()
    } else {
        parts.join(". ")
    }
}

fn does(tree: &Tree, about: &About) -> Element<Column> {
    let About::Doing {
        face,
        does,
        effects,
        sum,
        enemies,
    } = about
    else {
        return column();
    };
    let count = match enemies {
        0 => String::new(),
        1 => "1 enemy".to_owned(),
        _ => format!("{enemies} enemies"),
    };
    let head = row()
        .child(label("What it is doing").style("Subheading").expand_x())
        .child(label(&count).style("Faint").align_y(Align::Center));
    let mut line = row().gap(u(0.6));
    if let Some((name, own)) = face {
        let face = kit::face(tree, name, own.as_deref(), u(2.0), None, false);
        line = line.child(face.align_y(Align::Center));
    }
    let line = line.child(
        label(does)
            .style("Item")
            .name("does")
            .align_y(Align::Center),
    );
    let is_tight = Frame::of(tree.ui_size()).is_tight();
    let effects = label(effects).style("Caption");
    let effects = if is_tight {
        effects.ellipsis()
    } else {
        effects.wrap(Wrap::WordSmart).max_lines(2)
    };
    let mut all = column().gap(u(0.15)).child(head).child(line).child(effects);
    // Where there is little height, only the question why tells the sum.
    let sum = sum.as_ref().filter(|_| !is_tight);
    if let Some([attack, defence, needed]) = sum {
        let runs = [
            Run::new(attack).bold(),
            Run::new(" to hit, against its defence of "),
            Run::new(defence).bold(),
            Run::new(&format!(". {needed}")),
        ];
        let words = rich_text("").runs(runs).style("HudSmall").untouchable();
        all = all.child(words.expand_x());
    }
    all
}

fn why(about: &About) -> Element<Column> {
    let About::Why {
        percent,
        terms,
        needed,
    } = about
    else {
        return column();
    };
    // The attack is on the left, and what is against it on the right.
    let mut halves: Vec<Element<Column>> = Vec::new();
    for (what, value, is_sum) in terms {
        if *is_sum && halves.len() < 2 {
            halves.push(column().gap(0.0).expand_x());
        }
        let style = if *is_sum { "HudName" } else { "HudSmall" };
        let line = row()
            .gap(u(0.4))
            .child(label(what).style(style).ellipsis().expand_x())
            .child(label(value).style(style));
        if let Some(half) = halves.pop() {
            halves.push(half.child(line));
        }
    }
    column()
        .gap(u(0.2))
        .child(
            label(&format!("Why {percent}%"))
                .style("Subheading")
                .name("why"),
        )
        .child(row().gap(u(1.6)).children(halves))
        .child(
            label(needed)
                .style("HudSmall")
                .ink(COLORS.text)
                .wrap(Wrap::Word)
                .max_lines(2),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_panel_grows_with_the_sum_and_only_then() {
        let room = Room::of(Vec2::new(1920.0, 1080.0));
        let why = |parts: usize| {
            let sum = |name: &str| (name.to_owned(), "+1".to_owned(), true);
            let part = ("Part".to_owned(), "+1".to_owned(), false);
            let mut terms = vec![sum("Your attack")];
            terms.extend(vec![part.clone(); 2]);
            terms.push(sum("Their defence"));
            terms.extend(vec![part; parts]);
            About::Why {
                percent: 50,
                terms,
                needed: String::new(),
            }
        };
        assert_eq!(lower(&room, &why(1)), 0.0);
        let more = lower(&room, &why(9)) - lower(&room, &why(8));
        assert!((more - u(ROW)).abs() < 0.01);
    }

    #[test]
    fn numbers_stand_out() {
        assert_eq!(
            numbers("Ann hits for 14 and 9"),
            [
                ("Ann hits for ", false),
                ("14", true),
                (" and ", false),
                ("9", true)
            ]
        );
        assert_eq!(numbers("Ann misses"), [("Ann misses", false)]);
    }

    #[test]
    fn what_passes_is_told_before_what_stays() {
        let group = |name: &str, left| EffectGroup {
            key: name.to_owned(),
            spell_id: -1,
            name: name.to_owned(),
            glyph: "",
            icon: String::new(),
            effect_icon: None,
            good: true,
            permanent: left == 0,
            ticks_left: left,
            ticks_total: left,
            shield_left: -1,
            shield_max: -1,
            shield_rows: Vec::new(),
            lines: Vec::new(),
        };
        let all = [group("Strong", 0), group("Afraid", 90), group("Strong", 0)];
        assert_eq!(effects_line(&all), "Afraid 2 s. Always: Strong");
        let many = ["A", "B", "C", "D", "E"].map(|name| group(name, 0));
        assert_eq!(effects_line(&many), "Always: A, B, C, and 2 more");
        assert_eq!(effects_line(&[]), "No effects on it");
    }
}
