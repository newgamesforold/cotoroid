// SPDX-License-Identifier: GPL-3.0-or-later
//! What the pages of the setup are made of: a heading with what the step is about, the step itself, which is scrolled if it
//! needs more room, and its buttons at the foot. Beside it is the list of all steps.

use siloxide::prelude::*;

use super::Step;
use crate::ui::kit::u;
use crate::ui::theme::{COLORS, THIN};

/// The widest that the lines of a page get.
const WIDTH: f32 = 54.0;

/// A page of the setup.
pub struct Sheet {
    heading: String,
    about: String,
    body: Element<Column>,
    foot: Option<Element<Row>>,
}

impl Sheet {
    pub fn new(heading: &str, about: &str) -> Self {
        Self {
            heading: heading.to_owned(),
            about: about.to_owned(),
            body: column().gap(u(0.6)).expand_x(),
            foot: None,
        }
    }

    #[must_use]
    pub fn child(mut self, child: impl Into<Child>) -> Self {
        self.body = self.body.child(child);
        self
    }

    #[must_use]
    pub fn children<C: Into<Child>>(mut self, children: impl IntoIterator<Item = C>) -> Self {
        self.body = self.body.children(children);
        self
    }

    /// The buttons at the foot, which stay where they are when the page is scrolled.
    #[must_use]
    pub fn foot(mut self, foot: Element<Row>) -> Self {
        self.foot = Some(foot);
        self
    }

    pub fn element(self) -> Element<Column> {
        let mut page = column()
            .gap(u(0.7))
            .child(
                label(&self.heading)
                    .style("Heading")
                    .wrap(Wrap::WordSmart)
                    .name("step"),
            )
            .child(
                label(&self.about)
                    .style("Second")
                    .wrap(Wrap::WordSmart)
                    .max_width(u(WIDTH)),
            )
            .child(separator(Axis::X));
        let mut beside_bar = margin(0.0).expand_x();
        beside_bar = beside_bar.with(|margin| margin.0.right = u(0.8));
        page = page.child(
            scroll_down()
                .name("setup page")
                .expand()
                .child(beside_bar.child(self.body)),
        );
        if let Some(foot) = self.foot {
            page = page.child(separator(Axis::X)).child(foot);
        }
        page
    }
}

/// How far a step of the list is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Standing {
    Done,
    Now,
    Coming,
}

/// The name of a step in the list.
fn title(step: Step) -> &'static str {
    match step {
        Step::Welcome => "Start",
        Step::Find => "Find game",
        Step::Second => "KotOR II",
        Step::Patches => "Patches",
        Step::Files => "Mods",
        Step::Saves => "Saves",
        Step::Space => "Prepare",
        Step::Graphics => "Graphics",
        Step::Done | Step::Added => "Done",
    }
}

/// All steps, with a mark for those that are done and the present one lit.
pub fn steps(all: &[Step], now: Step) -> Element<Column> {
    let at = all.iter().position(|step| *step == now).unwrap_or_default();
    let count = label(&format!("Step {} of {}", at + 1, all.len()))
        .style("Caption")
        .name("step count");
    let entries = all.iter().enumerate().map(|(place, step)| {
        let standing = match place.cmp(&at) {
            std::cmp::Ordering::Less => Standing::Done,
            std::cmp::Ordering::Equal => Standing::Now,
            std::cmp::Ordering::Greater => Standing::Coming,
        };
        entry(title(*step), standing)
    });
    column()
        .gap(u(0.3))
        .child(count)
        .children(entries.collect::<Vec<_>>())
}

fn entry(title: &str, standing: Standing) -> Element<Panel> {
    let (style, color) = match standing {
        Standing::Now => ("Chosen", COLORS.highlight),
        Standing::Done => ("Entry", COLORS.text),
        Standing::Coming => ("Entry", COLORS.label),
    };
    // A tick for what is done.
    let mark = plain()
        .min_size(u(1.1), u(1.1))
        .untouchable()
        .draw(move |_, _, painter| {
            if standing != Standing::Done {
                return;
            }
            let room = painter.rect();
            let at = |x: f32, y: f32| room.min + room.size() * Vec2::new(x, y);
            let tick = [at(0.15, 0.55), at(0.4, 0.8), at(0.9, 0.25)];
            painter.canvas.polyline(&tick, THIN * 1.4, COLORS.text);
        });
    let words = label(title)
        .style("Strong")
        .look(siloxide::ui::Style::new().text(color))
        .ellipsis()
        .expand_x();
    panel()
        .style(style)
        .untouchable()
        .child(row().gap(u(0.5)).child(mark).child(words))
}
