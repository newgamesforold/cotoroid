// SPDX-License-Identifier: GPL-3.0-or-later
//! The Force forms and the ways to fight with a lightsaber that the leader knows, to choose one (`form_picker.gd`).

use cotoroid_protocol::EntityId;
use siloxide::prelude::*;

use super::fight::with_fight;
use crate::play::Play;
use crate::ui::theme::SIZE;
use crate::ui::{Page, kit, modal, open as open_page, section_title, with_play};

const SABER: &str = "needs a lightsaber";

/// Show them, if there is anyone who could have one.
pub fn open(tree: &mut Tree) {
    let is_there = tree.resource::<Play>().is_some_and(|play| {
        let leader = play.stepper.leader_id();
        leader.is_some_and(|leader| play.stepper.forms_of(leader).is_some())
    });
    if is_there {
        open_page(tree, Some(Page::Forms));
    }
}

/// The line of the sheet about the form that is held.
#[must_use]
pub fn sheet_line(forms: &cotoroid_protocol::FormsView) -> String {
    let held = forms
        .known
        .iter()
        .find(|form| Some(form.id) == forms.current);
    let Some(held) = held else {
        return "Force form: none".to_owned();
    };
    let name = match held.name.as_str() {
        "" => format!("Form {}", held.id),
        name => name.to_owned(),
    };
    let waits = if forms.active {
        ""
    } else {
        " (needs a lightsaber)"
    };
    format!("Force form: {name}{waits}")
}

/// A form as it stands in the list.
#[derive(Debug, Clone, PartialEq)]
struct Row {
    form: i32,
    name: String,
    icon: Option<String>,
    note: String,
    is_current: bool,
}

fn rows(tree: &Tree) -> Option<(EntityId, Vec<Row>)> {
    let play = tree.resource::<Play>()?;
    let leader = play.stepper.leader_id()?;
    let forms = play.stepper.forms_of(leader)?;
    let rows = forms.known.iter().map(|form| {
        let is_current = forms.current == Some(form.id);
        let waits = form.lightsaber && !form.usable;
        Row {
            form: form.id,
            name: if form.name.is_empty() {
                format!("Form {}", form.id)
            } else {
                form.name.clone()
            },
            icon: Some(form.icon.clone()),
            note: match (is_current, waits) {
                (true, true) => format!("Current, {SABER}"),
                (true, false) => "Current".to_owned(),
                (false, true) => SABER.to_owned(),
                (false, false) => String::new(),
            },
            is_current,
        }
    });
    Some((leader, rows.collect()))
}

pub fn screen() -> Element<Center> {
    let list = follow(rows, |tree, shown| {
        let mut list = column().gap(SIZE * 0.25).expand_x();
        let (leader, rows) = shown
            .as_ref()
            .map_or((None, &[][..]), |(leader, rows)| (Some(*leader), &rows[..]));
        if rows.is_empty() {
            return list.child(label("No forms known").style("Faint"));
        }
        for row in rows {
            let line = kit::Line {
                below: String::new(),
                name: row.name.clone(),
                icon: row.icon.clone(),
                side: row.note.clone(),
                is_on: row.is_current,
                is_disabled: false,
            };
            let form = row.form;
            list = list.child(line.element(tree, SIZE * 2.6).expand_x().on_press(
                move |tree, _| {
                    let Some(leader) = leader else { return };
                    with_play(tree, |play| _ = play.stepper.set_form(leader, form));
                    open_page(tree, None);
                    with_fight(tree, |fight, _, _| fight.wake());
                },
            ));
        }
        list
    });
    let content = column()
        .gap(SIZE * 0.6)
        .child(section_title("Force form"))
        .child(list)
        .child(
            button("Close")
                .style("Choice")
                .align_x(Align::End)
                .on_press(|tree, _| open_page(tree, None)),
        );
    modal("Frame", 34.0 * SIZE, content).name("forms")
}
