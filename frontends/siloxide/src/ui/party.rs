// SPDX-License-Identifier: GPL-3.0-or-later
//! The party (`party_panel.gd`): who comes along when the core asks for it, and how each of them is to fight.

use std::collections::BTreeSet;

use cotoroid_protocol::{EntityId, PartySelectionView, PartyStance, PartyTactics};
use siloxide::prelude::*;

use super::figure::{figure, look_of};
use super::kit::{fit, lay, letters, u};
use super::theme::{COLORS, draw_box};
use super::{Page, Screens, close_button, hud, icons, open, section_title, with_play, workspace};
use crate::play::Play;
use crate::ui::kit::Ink;

/// How someone can be told to fight, with what that means.
const STANCES: [(PartyStance, &str, &str); 4] = [
    (PartyStance::Balanced, "Balanced", "Balanced: the default."),
    (
        PartyStance::Aggressive,
        "Aggressive",
        "Aggressive: spends Force freely, heals only below 25%, never retreats.",
    ),
    (
        PartyStance::Support,
        "Support",
        "Support: heals at 70%, buffs others first, favours holds.",
    ),
    (
        PartyStance::Conserve,
        "Conserve",
        "Conserve: keeps packs and stims for emergencies, spends Force only on holds.",
    ),
];
const NOT_SMART: &str = "Stances need Party tactics set to Smart (Settings).";

/// Who is chosen so far.
#[derive(Debug, Default)]
pub struct Picks {
    /// Which of the core's questions this is the answer to.
    serial: u64,
    chosen: BTreeSet<i32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Companion {
    npc: i32,
    name: String,
    portrait: Option<String>,
    is_forced: bool,
    is_selectable: bool,
    is_chosen: bool,
    /// Their body, if they stand in the area.
    entity: Option<EntityId>,
    stance: PartyStance,
}

fn companions(tree: &Tree) -> Option<(Vec<Companion>, PartySelectionView)> {
    let (play, screens) = (tree.resource::<Play>()?, tree.resource::<Screens>()?);
    let view = play.stepper.party_screen_view()?;
    let companions = view.slots.iter().map(|slot| {
        let face = slot
            .template
            .as_deref()
            .and_then(|template| play.audio.template_face(template));
        let name = play.stepper.companion_first_name(slot.npc);
        Companion {
            npc: slot.npc,
            name: name.unwrap_or_else(|| format!("Companion {}", slot.npc + 1)),
            portrait: face.and_then(|face| face.portrait),
            is_forced: slot.forced,
            is_selectable: slot.selectable,
            is_chosen: slot.forced || screens.picks.chosen.contains(&slot.npc),
            entity: slot.entity,
            stance: slot.stance,
        }
    });
    Some((companions.collect(), view))
}

fn is_smart(tree: &Tree) -> bool {
    tree.resource::<Play>()
        .is_some_and(|play| play.stepper.party_tactics() == PartyTactics::Smart)
}

/// Whose stance it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Whose {
    Member(EntityId),
    /// A place at the table of the party, there or not.
    Slot(i32),
}

/// The buttons for how someone fights.
fn stances(whose: Whose, now: PartyStance, is_smart: bool) -> Element<Flow> {
    let buttons = STANCES.map(|(stance, name, about)| {
        button(name)
            .style("SmallButton")
            .toggle()
            .on_if(stance == now)
            .disabled(!is_smart)
            .tooltip(about)
            .on_press(move |tree, _| {
                with_play(tree, |play| match whose {
                    Whose::Member(id) => _ = play.stepper.set_party_stance(id, stance),
                    Whose::Slot(npc) => _ = play.stepper.set_slot_stance(npc, stance),
                });
            })
    });
    flow().gap(u(0.25), u(0.25)).expand_x().children(buttons)
}

/// Take over whom the core proposes when it asks anew.
fn begin(tree: &mut Tree) {
    let asked = tree.resource::<Play>().map(|play| {
        (
            play.stepper.party_screen_serial(),
            play.stepper.party_screen_view(),
        )
    });
    if let (Some((serial, Some(view))), Some(screens)) = (asked, tree.resource_mut::<Screens>())
        && screens.picks.serial != serial
    {
        let chosen = view.slots.iter().filter(|slot| slot.chosen && !slot.forced);
        screens.picks = Picks {
            serial,
            chosen: chosen.map(|slot| slot.npc).collect(),
        };
    }
}

/// The page on which the core has one choose who comes along.
pub fn screen(tree: &mut Tree) -> Element<Plain> {
    begin(tree);
    let count = follow(
        |tree| {
            let (companions, view) = companions(tree)?;
            let count = companions.iter().filter(|one| one.is_chosen).count();
            Some((count, view.max_picks as usize))
        },
        |_, counts| {
            let (count, most) = counts.unwrap_or_default();
            let words = label(&format!("{count} / {most}"))
                .style("Name")
                .name("count");
            row()
                .gap(u(0.5))
                .child(label("Chosen").style("Subheading").align_y(Align::Center))
                .child(if count > most {
                    words.ink(super::theme::COLORS.worse)
                } else {
                    words
                })
        },
    );
    let right = follow(
        |tree| companions(tree).map(|(companions, view)| (companions, view.max_picks)),
        |tree, shown| {
            let (companions, _) = shown.clone().unwrap_or_default();
            if companions.is_empty() {
                return Child::from(label("The party table is empty").style("Faint"));
            }
            let cards: Vec<_> = companions.iter().map(|one| companion(tree, one)).collect();
            flow().gap(u(0.7), u(0.7)).expand_x().children(cards).into()
        },
    );
    let content = row()
        .gap(u(1.0))
        .expand()
        .child(
            panel()
                .style("Card")
                .min_size(u(17.0), 0.0)
                .expand_y()
                .child(follow(yours_shown, yours).expand()),
        )
        .child(
            column()
                .gap(u(0.5))
                .expand()
                .child(section_title("Companions"))
                .child(
                    scroll_down()
                        .name("companions")
                        .expand()
                        .child(right.expand_x()),
                ),
        );
    let beside = row().expand_x().child(spacer()).child(count);
    workspace("Party selection", beside, content).name("party selection")
}

/// Who fights how, in the list at the left.
#[derive(Debug, Clone, PartialEq)]
struct Fighter {
    name: String,
    whose: Whose,
    stance: PartyStance,
    sheet: Option<EntityId>,
}

#[derive(Debug, Clone, PartialEq, Default)]
struct Yours {
    chosen: Vec<String>,
    fighters: Vec<Fighter>,
    is_forced: bool,
    is_smart: bool,
}

fn yours_shown(tree: &Tree) -> Yours {
    let (Some((companions, view)), Some(play)) = (companions(tree), tree.resource::<Play>()) else {
        return Yours::default();
    };
    let members = play.stepper.party_members();
    let is_here = |id: EntityId| members.iter().any(|member| member.actor == id);
    let player = play.stepper.combat_status().into_iter();
    let player = player.filter(|row| row.player).filter_map(|row| {
        let id = play.stepper.entity_id(row.entity?)?;
        let leads = if row.leader { " (leader)" } else { "" };
        Some(Fighter {
            name: format!("{}{leads}", hud::name_of(play, id)),
            whose: Whose::Member(id),
            stance: play.stepper.party_stance(id),
            sheet: Some(id),
        })
    });
    let chosen = companions.iter().filter(|one| one.is_chosen);
    let others = chosen.clone().map(|one| Fighter {
        name: one.name.clone(),
        whose: Whose::Slot(one.npc),
        stance: one.stance,
        sheet: one.entity.filter(|id| is_here(*id)),
    });
    Yours {
        fighters: player.chain(others).collect(),
        chosen: chosen.map(|one| one.name.clone()).collect(),
        is_forced: !view.forced.is_empty(),
        is_smart: is_smart(tree),
    }
}

fn yours(_: &mut Tree, shown: &Yours) -> Element<Column> {
    let mut all = column()
        .gap(u(0.5))
        .expand()
        .child(label("Your party").style("Name"))
        .child(section_title("Chosen companions"));
    if shown.chosen.is_empty() {
        all = all.child(label("Nobody chosen yet").style("Faint"));
    }
    all = all.children(shown.chosen.iter().map(|name| label(name).style("Gold")));
    let mut fighters = column().gap(u(0.4)).expand_x();
    if !shown.is_smart {
        fighters = fighters.child(note(NOT_SMART).ink(COLORS.worse));
    }
    for fighter in &shown.fighters {
        fighters = fighters.child(label(&fighter.name)).child(stances(
            fighter.whose,
            fighter.stance,
            shown.is_smart,
        ));
    }
    all = all
        .child(section_title("Stances"))
        .child(scroll_down().expand().child(fighters));
    if shown.is_forced {
        all = all.child(note("Required companions stay in the party."));
    }
    all = all.child(
        button("Confirm")
            .style("Primary")
            .expand_x()
            .on_press(|tree, _| confirm(tree)),
    );
    // The core does not take no for an answer while someone has to come.
    if !shown.is_forced {
        all = all.child(
            button("Cancel")
                .style("Choice")
                .expand_x()
                .on_press(|tree, _| {
                    with_play(tree, |play| _ = play.stepper.cancel_party_selection());
                }),
        );
    }
    all
}

fn note(text: &str) -> Element<Label> {
    label(text).style("Faint").wrap(Wrap::WordSmart).expand_x()
}

/// What a card shows around the picture of someone.
#[derive(Debug, Clone, Default)]
struct Frame {
    name: String,
    /// The word below the name.
    word: &'static str,
    word_color: Option<Color>,
    is_chosen: bool,
    is_forced: bool,
    is_faint: bool,
    /// Small letters at the end of the line with the name.
    beside: String,
    is_new: bool,
    /// Health and Force, with what there can be of each.
    bars: Vec<(&'static str, i32, i32, Color)>,
    /// What a click does, told while the mouse is on it.
    offer: &'static str,
}

/// A card with a picture of someone, or with their body if it can be seen.
fn card(
    tree: &Tree,
    frame: Frame,
    size: Vec2,
    entity: Option<EntityId>,
    portrait: Option<&str>,
) -> Element<ButtonBox> {
    let pad = u(0.7);
    let below = if frame.bars.is_empty() {
        u(3.2)
    } else {
        u(5.4)
    };
    let well = Rect::new(pad, pad, size.x - pad * 2.0, size.y - pad * 2.0 - below);
    let inner = well.size();
    let picture: Option<Child> = match entity {
        Some(id) => Some(
            figure(move |tree| look_of(tree.resource::<Play>()?, id, None))
                .at(well.min.x, well.min.y, inner.x, inner.y)
                .into(),
        ),
        None => {
            // Faces are square; this is as large as they fit.
            let side = inner.min_element() - 2.0;
            let at = well.center() - Vec2::splat(side / 2.0);
            icons::icon(tree, portrait, side).map(|face| face.at(at.x, at.y, side, side).into())
        }
    };
    let is_empty = picture.is_none();
    let mut content = plain().min_size(size.x, size.y).untouchable();
    if let Some(picture) = picture {
        content = content.child(picture);
    }
    let above = frame.clone();
    let content = content.child(plain().fill().untouchable().draw(move |_, _, painter| {
        badges(painter, &above, well);
    }));
    let name = frame.name.clone();
    let faint = Color::WHITE.with_alpha(if frame.is_faint { 128 } else { 255 });
    button_box(content)
        .style("Bare")
        .name(&name)
        .label(&name)
        .tint(faint)
        .draw(move |_, _, painter| back(painter, &frame, well, is_empty))
}

fn back(painter: &mut Painter<'_>, frame: &Frame, well: Rect, is_empty: bool) {
    let is_hot = painter.is_hovered() || painter.is_focused();
    let room = painter.rect();
    let (fill, line) = match (frame.is_chosen, is_hot) {
        (true, _) => (COLORS.chosen, COLORS.highlight),
        (false, true) => (COLORS.over, COLORS.label),
        _ => (COLORS.cell, COLORS.line),
    };
    draw_box(painter.canvas, room, u(0.9), fill, line);
    painter.canvas.fill_rect(well, COLORS.cell);
    if is_empty {
        let side = well.size().min_element() * 0.76;
        let place = Rect::from_center(well.center(), Vec2::splat(side));
        super::glyphs::draw(painter.canvas, "head", place, COLORS.label.with_alpha(179));
    }
    painter
        .canvas
        .stroke_rect(well, 1.0, COLORS.line.with_alpha(204));
    let line_of = |top: f32, high: f32| Rect {
        min: Vec2::new(well.min.x, top),
        max: Vec2::new(well.max.x, top + high),
    };
    let mut small = letters(painter, "Caption");
    let mut style = letters(painter, "Name");
    style.size = u(1.15);
    style.color = if frame.is_chosen {
        COLORS.highlight
    } else {
        COLORS.text
    };
    let top = well.max.y + u(0.35);
    if frame.bars.is_empty() {
        let name = fit(painter, &frame.name, style, well.size().x);
        painter.text_in(line_of(top, u(1.4)), &name, style, Align::Center);
        small.color = frame.word_color.unwrap_or(COLORS.label);
        let word = frame.word;
        painter.text_in(line_of(top + u(1.6), u(1.0)), word, small, Align::Center);
        return;
    }
    small.size = u(0.8);
    small.color = if frame.is_new {
        COLORS.highlight
    } else {
        COLORS.label
    };
    let wide = lay(painter, &frame.beside, small).size().x;
    painter.text_in(line_of(top, u(1.4)), &frame.beside, small, Align::End);
    let name = fit(painter, &frame.name, style, well.size().x - wide - u(0.5));
    painter.text_in(line_of(top, u(1.4)), &name, style, Align::Start);
    small.size = u(0.72);
    small.color = COLORS.label;
    let word = frame.word;
    painter.text_in(line_of(top + u(1.35), u(0.8)), word, small, Align::Start);
    for (place, (name, now, most, color)) in frame.bars.iter().enumerate() {
        let line = line_of(top + u(2.3 + 1.2 * place as f32), u(1.0));
        small.color = COLORS.text_2;
        painter.text_in(line, name, small, Align::Start);
        small.color = COLORS.text;
        painter.text_in(line, &format!("{now}/{most}"), small, Align::End);
        let mut bar = Rect {
            min: line.min + Vec2::new(u(1.6), u(0.25)),
            max: line.max - Vec2::new(u(4.2), u(0.25)),
        };
        painter.canvas.fill_rect(bar, COLORS.cell);
        painter
            .canvas
            .stroke_rect(bar, 1.0, COLORS.line.with_alpha(179));
        bar.max.x = bar.min.x + bar.size().x * super::kit::share(*now, *most);
        painter.canvas.fill_rect(bar, *color);
    }
}

/// What lies on the picture: a tick for who is chosen, a lock for who has to come, and what a click does.
fn badges(painter: &mut Painter<'_>, frame: &Frame, well: Rect) {
    let side = u(1.3);
    let at = |corner: Vec2| Rect {
        min: corner,
        max: corner + Vec2::splat(side),
    };
    if frame.is_chosen {
        let room = at(Vec2::new(well.max.x - side - u(0.25), well.min.y + u(0.25)));
        painter.canvas.fill_rect(room, COLORS.highlight);
        let point = |x: f32, y: f32| room.min + Vec2::new(x, y) * side;
        let points = [point(0.22, 0.52), point(0.43, 0.72), point(0.78, 0.28)];
        painter.canvas.line(points[0], points[1], 2.0, COLORS.cell);
        painter.canvas.line(points[1], points[2], 2.0, COLORS.cell);
    }
    if frame.is_forced {
        let room = at(well.min + Vec2::splat(u(0.25)));
        painter.canvas.fill_rect(room, COLORS.cell);
        painter.canvas.stroke_rect(room, 1.0, COLORS.highlight);
        let part = |x: f32, y: f32, width: f32, height: f32| Rect {
            min: room.min + Vec2::new(x, y) * side,
            max: room.min + Vec2::new(x + width, y + height) * side,
        };
        painter
            .canvas
            .fill_rect(part(0.27, 0.46, 0.46, 0.34), COLORS.highlight);
        painter
            .canvas
            .stroke_rect(part(0.36, 0.26, 0.28, 0.24), 1.5, COLORS.highlight);
    }
    if !frame.offer.is_empty() && painter.is_hovered() {
        let band = Rect {
            min: Vec2::new(well.min.x, well.max.y - u(2.0)),
            max: well.max,
        };
        painter.canvas.fill_rect(band, COLORS.cell.with_alpha(217));
        let mut style = letters(painter, "Strong");
        style.color = COLORS.label;
        painter.text_in(band, frame.offer, style, Align::Center);
    }
}

fn companion(tree: &Tree, one: &Companion) -> Element<ButtonBox> {
    let (word, color) = if one.is_forced {
        ("Required", COLORS.highlight)
    } else if !one.is_selectable {
        ("Unavailable", COLORS.text_2)
    } else if one.is_chosen {
        ("Chosen", COLORS.highlight)
    } else {
        ("Available", COLORS.label)
    };
    let frame = Frame {
        name: one.name.clone(),
        word,
        word_color: Some(color),
        is_chosen: one.is_chosen,
        is_forced: one.is_forced,
        is_faint: !one.is_selectable && !one.is_forced,
        ..Frame::default()
    };
    let npc = one.npc;
    let size = Vec2::new(u(12.0), u(21.0));
    card(tree, frame, size, one.entity, one.portrait.as_deref())
        .toggle()
        .on_if(one.is_chosen)
        .disabled(!one.is_selectable || one.is_forced)
        .on_press(move |tree, _| {
            if let Some(screens) = tree.resource_mut::<Screens>()
                && !screens.picks.chosen.remove(&npc)
            {
                screens.picks.chosen.insert(npc);
            }
        })
}

fn confirm(tree: &mut Tree) {
    let Some((companions, _)) = companions(tree) else {
        return;
    };
    let chosen = companions
        .iter()
        .filter(|one| one.is_chosen)
        .map(|one| one.npc)
        .collect();
    with_play(tree, |play| _ = play.stepper.choose_party(chosen));
}

/// One of those who are in the party now.
#[derive(Debug, Clone, PartialEq)]
struct Member {
    id: EntityId,
    name: String,
    portrait: Option<String>,
    level: u32,
    is_leader: bool,
    is_alive: bool,
    is_new: bool,
    health: [i32; 2],
    force: [i32; 2],
    stance: PartyStance,
}

fn members(tree: &Tree) -> Vec<Member> {
    let Some(play) = tree.resource::<Play>() else {
        return Vec::new();
    };
    let stepper = &play.stepper;
    let member = |row: &cotoroid_frontend::stepper::CombatRow| {
        let index = row.entity?;
        let id = stepper.entity_id(index)?;
        let sheet = stepper.character_sheet(id);
        Some(Member {
            id,
            name: hud::name_of(play, id),
            portrait: hud::portrait(play, index),
            level: sheet.as_ref().map_or(0, |sheet| sheet.level),
            is_new: sheet.is_some_and(|sheet| sheet.pending_level.is_some()),
            is_leader: row.leader,
            is_alive: row.alive,
            health: [row.hp, row.max_hp],
            force: [row.fp, row.max_fp],
            stance: stepper.party_stance(id),
        })
    };
    stepper.combat_status().iter().filter_map(member).collect()
}

/// The party as it is, for a look at each of them and at how they fight.
pub fn manage() -> Element<Plain> {
    let watch = |tree: &Tree| (members(tree), is_smart(tree));
    let content = follow(watch, |tree, (members, is_smart)| {
        let cards: Vec<_> = members
            .iter()
            .map(|member| {
                column()
                    .gap(u(0.4))
                    .max_width(u(17.0))
                    .child(member_card(tree, member))
                    .child(stances(Whose::Member(member.id), member.stance, *is_smart))
            })
            .collect();
        let mut all = column()
            .gap(u(0.5))
            .expand()
            .child(section_title("Party"))
            .child(note(
                "Your party can be changed when the game offers a party selection, such as when leaving a base.",
            ));
        if !is_smart {
            all = all.child(note(NOT_SMART).ink(COLORS.worse));
        }
        let cards = row().gap(u(0.9)).align_x(Align::Center).children(cards);
        all.child(scroll_down().expand().child(cards))
    });
    let beside = row().expand_x().child(spacer()).child(close_button());
    workspace("Party", beside, content.expand()).name("party")
}

fn member_card(tree: &Tree, member: &Member) -> Element<ButtonBox> {
    let mut bars = vec![("HP", member.health[0], member.health[1], COLORS.vitality)];
    if member.force[1] > 0 {
        bars.push(("FP", member.force[0], member.force[1], COLORS.force));
    }
    let frame = Frame {
        name: member.name.clone(),
        word: if member.is_leader { "Leader" } else { "" },
        is_faint: !member.is_alive,
        beside: if member.is_new {
            "Level up".to_owned()
        } else {
            format!("Lv {}", member.level)
        },
        is_new: member.is_new,
        bars,
        offer: "▸ View sheet",
        ..Frame::default()
    };
    let id = member.id;
    let size = Vec2::new(u(17.0), u(28.0));
    card(tree, frame, size, Some(id), member.portrait.as_deref())
        .tooltip(&format!("View {}'s character sheet", member.name))
        .on_press(move |tree, _| {
            if let Some(screens) = tree.resource_mut::<Screens>() {
                screens.member = Some(id);
            }
            open(tree, Some(Page::Character));
        })
}
