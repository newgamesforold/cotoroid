// SPDX-License-Identifier: GPL-3.0-or-later
//! The map of the area: what has been explored, the notes on it and where the party is.

use cotoroid_frontend::area_map::AreaMap;
use cotoroid_resources::ResourceType;
use siloxide::prelude::*;

use super::theme::{CYAN, DEEP, GOLD, LINE};
use super::{close_button, icons, open, section_title, with_play, workspace};
use crate::play::Play;

/// The map as it is known when the page is opened. The world stands still while one looks at it.
struct Shown {
    name: String,
    picture: Option<siloxide::canvas::TextureId>,
    /// How wide the map is for its height.
    ratio: f32,
    /// Columns and rows, and which cells have been explored.
    grid: (i32, i32),
    explored: Vec<u8>,
    notes: Vec<(String, Vec2)>,
    /// Where each of the party is, where they look, and whether they lead.
    party: Vec<(Vec2, Vec2, bool)>,
}

fn read(tree: &Tree) -> Option<Shown> {
    let play = tree.resource::<Play>()?;
    let area = &play.module()?.area;
    let are = play.audio.read(area, ResourceType::Are).ok()??;
    let git = play.audio.read(area, ResourceType::Git).ok().flatten();
    let map = AreaMap::read(
        &are,
        git.as_deref(),
        play.audio.manager.game().traits().map_domain,
    )?;
    let stepper = &play.stepper;
    let explored = map.explored(stepper.explored_ground(), &stepper.revealed_map());
    let is_explored = |x: f32, y: f32| {
        let cell = map
            .cell(x, y)
            .and_then(|(column, row)| usize::try_from(row * map.columns() + column).ok());
        cell.and_then(|cell| explored.get(cell))
            .is_some_and(|cell| *cell != 0)
    };
    let pins = stepper.map_pin_overrides();
    let notes = map.notes.iter().filter_map(|note| {
        let (x, y) = note.position;
        let is_on = pins.get(&note.tag).copied().unwrap_or(note.enabled);
        if !is_on || !is_explored(x, y) {
            return None;
        }
        let text = note.strref.and_then(|text| stepper.talk_text(text));
        let text = text.or_else(|| note.text.as_deref().map(|text| stepper.own_text(text)))?;
        Some((text, Vec2::from(map.to_map(x, y))))
    });
    let party = stepper
        .map_party()
        .into_iter()
        .map(|(_, leads, x, y, facing)| {
            let at = Vec2::from(map.to_map(x, y));
            let ahead = Vec2::from(map.to_map(x + facing.cos(), y + facing.sin())) - at;
            (at, ahead, leads)
        });
    let own = map
        .name
        .substrings
        .first()
        .map(|part| stepper.own_text(&part.text));
    let name = map
        .name
        .strref
        .and_then(|text| stepper.talk_text(text))
        .or(own);
    Some(Shown {
        name: name.unwrap_or_default(),
        picture: icons::find(tree, Some(&format!("lbl_map{area}"))).map(|(picture, _)| picture),
        ratio: map.domain.0 as f32 / map.domain.1.max(1) as f32,
        grid: (map.columns(), map.rows()),
        notes: notes.collect(),
        party: party.collect(),
        explored,
    })
}

pub fn screen(tree: &mut Tree) -> Element<Panel> {
    let play = tree.resource::<Play>();
    let is_off = play.is_some_and(|play| play.stepper.map_disabled());
    let back = play
        .map(|play| play.stepper.return_button())
        .unwrap_or_default();
    let shown = if is_off { None } else { read(tree) };
    let mut beside = row().gap(12.0).expand_x().child(spacer());
    if back.shown && !back.label.is_empty() {
        let label = back.label.clone();
        let ask = move |tree: &mut Tree, _| {
            if back.enabled {
                let sure = dialog(&back.label)
                    .text(&back.query)
                    .confirm("Go")
                    .cancel("Stay");
                sure.on_confirm(|tree, _| {
                    open(tree, None);
                    with_play(tree, |play| _ = play.stepper.rapid_transit());
                })
                .open(tree);
            } else {
                dialog(&back.label)
                    .text(&back.refusal_text)
                    .confirm("Close")
                    .open(tree);
            }
        };
        beside = beside.child(button(&label).style("Choice").on_press(ask));
    }
    let beside = beside.child(close_button());
    let Some(shown) = shown else {
        return workspace(
            "Map",
            beside,
            label("There is no map of this place.").style("Faint"),
        )
        .name("map");
    };
    let title = if shown.name.is_empty() {
        "Map".to_owned()
    } else {
        shown.name.clone()
    };
    let notes = shown
        .notes
        .iter()
        .map(|(text, _)| label(text).wrap(Wrap::WordSmart).expand_x())
        .collect::<Vec<_>>();
    let notes = column()
        .gap(6.0)
        .min_width(260.0)
        .expand_y()
        .child(section_title("Notes"))
        .children(notes);
    let ratio = shown.ratio;
    let picture = plain()
        .expand()
        .draw(move |_, _, painter| draw(painter, &shown));
    let content = row()
        .gap(16.0)
        .expand()
        .child(aspect(ratio).expand().child(picture))
        .child(notes);
    workspace(&title, beside, content).name("map")
}

fn draw(painter: &mut Painter<'_>, map: &Shown) {
    let size = painter.size();
    let everything = painter.rect();
    let canvas = &mut *painter.canvas;
    match map.picture {
        Some(picture) => canvas.image(picture, everything),
        // Not every area has one, but where one has been is known all the same.
        None => canvas.fill_rect(everything, LINE.with_alpha(110)),
    }
    let (columns, rows) = map.grid;
    let cell = size / Vec2::new(columns.max(1) as f32, rows.max(1) as f32);
    for (place, _) in map
        .explored
        .iter()
        .enumerate()
        .filter(|(_, is_explored)| **is_explored == 0)
    {
        let place = place as i32;
        let at = Vec2::new(
            (place % columns.max(1)) as f32,
            (place / columns.max(1)) as f32,
        ) * cell;
        // A little larger, so that no line is left between two.
        canvas.fill_rect(
            Rect {
                min: at,
                max: at + cell + Vec2::splat(0.5),
            },
            DEEP.with_alpha(255),
        );
    }
    for (_, at) in &map.notes {
        canvas.fill_circle(*at * size, 5.0, GOLD);
    }
    for (at, ahead, leads) in &map.party {
        let (at, ahead) = (*at * size, (*ahead * size).normalize_or(Vec2::Y));
        let (color, long) = if *leads {
            (Color::WHITE, 12.0)
        } else {
            (CYAN, 9.0)
        };
        let side = ahead.perp() * long * 0.6;
        canvas.fill_polygon(
            &[
                at + ahead * long,
                at - ahead * long * 0.7 + side,
                at - ahead * long * 0.7 - side,
            ],
            color,
        );
    }
}
