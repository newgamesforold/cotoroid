// SPDX-License-Identifier: GPL-3.0-or-later
//! The feats and the Force powers of a class as a board on which one sees what leads to what, with those that one has and
//! those that can be had later.

use std::collections::BTreeMap;

use cotoroid_core::alignment::PowerSide;
use cotoroid_frontend::growth::Growth;
use cotoroid_frontend::stepper::{Stepper, row_display};
use siloxide::prelude::*;

use super::draft::{needs, picks, power_picks};
use super::help::Topic;
use super::pages::{Form, sheet};
use super::{change, explain};
use crate::play::Play;
use crate::ui::kit::u;
use crate::ui::lineage::{self, Group, Node, Standing};
use crate::ui::theme::COLORS;

/// The number that says how many are chosen.
fn chosen(taken: usize, most: usize) -> Option<(String, String, bool)> {
    Some((
        format!("{taken} / {most}"),
        "Chosen".to_owned(),
        taken < most,
    ))
}

fn stepper(tree: &Tree) -> Option<&Stepper> {
    tree.resource::<Play>().map(|play| &play.stepper)
}

pub fn feats(form: Form<'_>) -> Element<Column> {
    let (class, choices) = (form.class, form.choices);
    let [regular, bonus] = class.feat_picks;
    let about = match (regular, bonus) {
        (_, 0) => "Each line leads from the left to the right.".to_owned(),
        (0, _) => "Bonus picks of the class: only some feats can be chosen with them.".to_owned(),
        _ => format!(
            "Each line leads from the left to the right. {regular} of the picks is for any feat, {bonus} for those of the class."
        ),
    };
    let sheet_of = |list| {
        sheet(
            "Feats",
            &about,
            chosen(choices.feats.len(), picks(class)),
            true,
            list,
        )
    };
    let Some(stepper) = stepper(form.tree) else {
        return sheet_of(column());
    };
    let own = stepper.character_sheet(form.options.actor);
    let mut held: Vec<i32> = own
        .iter()
        .flat_map(|own| &own.feats)
        .map(|feat| feat.row)
        .collect();
    held.extend(class.granted_feats.iter().map(|feat| feat.row));
    let offered: BTreeMap<i32, _> = class
        .feats
        .iter()
        .map(|feat| (feat.feat.row, feat))
        .collect();
    let known: Vec<i32> = held.iter().chain(offered.keys()).copied().collect();
    let growth = stepper.feat_growth(class.class.row, &known);
    let nodes = growth.into_iter().map(|growth| {
        let row = growth.row;
        let offer = offered.get(&row);
        let can = offer.is_some_and(|feat| feat.regular || feat.bonus);
        let (standing, note) = if held.contains(&row) {
            (Standing::Held, String::new())
        } else if choices.feats.contains(&row) {
            (Standing::Chosen, String::new())
        } else if can {
            let only_bonus = offer.is_some_and(|feat| !feat.regular);
            let note = if only_bonus { "takes a bonus pick" } else { "" };
            (Standing::Open, note.to_owned())
        } else {
            let why = offer.and_then(|feat| needs(class, feat));
            let has = |need: i32| held.contains(&need);
            let why = why.unwrap_or_else(|| {
                lineage::missing(&growth, form.options.new_level, has, |row| {
                    stepper.feat_name(row)
                })
            });
            (Standing::Later, why)
        };
        Node {
            name: crate::menu::creation::parts::list_name(&offer.map_or_else(
                || stepper.feat_name(row).unwrap_or_default(),
                |feat| row_display(&feat.feat),
            )),
            icon: stepper.feat_icon_resref(row),
            growth,
            standing,
            note,
        }
    });
    let group = Group {
        title: String::new(),
        tint: COLORS.line,
        nodes: nodes.collect(),
    };
    let of = class.clone();
    let act = move |tree: &mut Tree, row: i32| {
        change(tree, |choices| choices.switch_feat(&of, row));
    };
    let look = |tree: &mut Tree, row: i32| explain(tree, Topic::Feat(row));
    let columns = lineage::columns_in(form.width);
    let space = lineage::Room {
        width: form.width,
        height: form.height,
        columns,
    };
    let board = lineage::group(form.tree, &group, space, act, look);
    sheet_of(column().child(board))
}

pub fn powers(form: Form<'_>) -> Element<Column> {
    let (class, choices) = (form.class, form.choices);
    let count = chosen(choices.powers.len(), power_picks(class));
    let sheet_of = |list| {
        let about =
            "Each line leads from the left to the right. Powers of the other side cost more Force.";
        sheet("Force powers", about, count, true, list)
    };
    let Some(stepper) = stepper(form.tree) else {
        return sheet_of(column());
    };
    let actor = form.options.actor;
    let own = stepper.character_sheet(actor);
    let held: Vec<i32> = own
        .iter()
        .flat_map(|own| &own.powers)
        .map(|power| power.spell.row)
        .collect();
    let offered: Vec<i32> = class.powers.iter().map(|power| power.row).collect();
    let known: Vec<i32> = held.iter().chain(&offered).copied().collect();
    let growth = stepper.power_growth(actor, class.class.row, &known);
    let node = |growth: Growth| {
        let row = growth.row;
        let (standing, note) = if held.contains(&row) {
            (Standing::Held, String::new())
        } else if choices.powers.contains(&row) {
            (Standing::Chosen, String::new())
        } else if offered.contains(&row) {
            (Standing::Open, String::new())
        } else {
            let has = |need: i32| held.contains(&need);
            let why = lineage::missing(&growth, form.options.new_level, has, |row| {
                stepper.power_name(row)
            });
            (Standing::Later, why)
        };
        Node {
            name: stepper.power_name(row).unwrap_or_default(),
            icon: stepper.power_icon_resref(row),
            growth,
            standing,
            note,
        }
    };
    let (mut dark, mut neither, mut light) = (Vec::new(), Vec::new(), Vec::new());
    for one in growth {
        match one.side {
            PowerSide::Dark => dark.push(node(one)),
            PowerSide::Light => light.push(node(one)),
            PowerSide::Neutral => neither.push(node(one)),
        }
    }
    let groups = [
        ("Dark side", COLORS.dark_side, dark),
        ("Universal", COLORS.text_2, neither),
        ("Light side", COLORS.light_side, light),
    ];
    let groups = groups.into_iter().filter(|(_, _, nodes)| !nodes.is_empty());
    let groups = groups.map(|(title, tint, nodes)| Group {
        title: title.to_owned(),
        tint,
        nodes,
    });
    let groups: Vec<Group> = groups.collect();
    // The sides stand beside each other, as on the scale of the alignment, where there is room for it.
    let (pad, gap) = (u(0.6), u(0.5));
    let count = groups.len().max(1) as f32;
    let each = (form.width - gap * (count - 1.0)) / count - 2.0 * pad;
    let is_beside = each >= u(3.0 * lineage::LEAST + 2.2);
    let (width, columns) = if is_beside {
        (each, 1)
    } else {
        let width = form.width - 2.0 * pad;
        (width, lineage::columns_in(width))
    };
    let space = lineage::Room {
        width,
        height: if is_beside {
            form.height - 2.0 * pad
        } else {
            0.0
        },
        columns,
    };
    let boards = groups.iter().map(|group| {
        let of = class.clone();
        let act = move |tree: &mut Tree, row: i32| {
            change(tree, |choices| choices.switch_power(&of, row));
        };
        let look = |tree: &mut Tree, row: i32| explain(tree, Topic::Power(row));
        let board = lineage::group(form.tree, group, space, act, look);
        let tint = group.tint;
        let board = margin(pad).child(board).draw(move |_, _, painter| {
            let room = painter.rect();
            painter.canvas.fill_rect(room, tint.with_alpha(22));
        });
        if is_beside { board.expand_y() } else { board }
    });
    let boards: Vec<_> = boards.collect();
    let list: Child = if is_beside {
        row().gap(gap).children(boards).into()
    } else {
        column().gap(gap).children(boards).into()
    };
    sheet_of(column().child(list))
}
