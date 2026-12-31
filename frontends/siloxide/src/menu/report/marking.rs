// SPDX-License-Identifier: GPL-3.0-or-later
//! Marking the picture of a report: with the mouse a ring round what is wrong or a line drawn by hand, and with a gamepad a
//! ring round the place of a cross. The numbers are those of `frontends/godot/scripts/report_markup.gd`.
//!
//! Marks are kept in pixels of the picture, so that [`bake`] draws them into a copy at its full size.

use std::f32::consts::TAU;

use siloxide::asset::{ImageData, ImageFormat, ImageShape};
use siloxide::canvas::TextureId;
use siloxide::gpu::{Gpu, Image};
use siloxide::input::{MouseButton, PadAxis, PadButton, PadId};
use siloxide::pictures::upload_picture;
use siloxide::prelude::*;

use super::{Report, with};
use crate::ui::kit::ring;
use crate::ui::theme::{COLORS, SIZE, THICK};

const RED: Color = Color::rgb(255, 41, 31);
/// How wide a line is, for a picture that is 1 high.
const LINE: f32 = 0.006;
/// How far the ring of a gamepad or of a click reaches, likewise.
const REACH: f32 = 0.12;
/// How far the cross goes in a second, likewise.
const SPEED: f32 = 0.72;
/// How far the mouse has to go for a ring of its own, likewise.
const DRAGGED: f32 = 0.01;
/// The parts that a ring is drawn in.
const PARTS: usize = 64;
/// A stick that is moved less than this is at rest.
const REST: f32 = 0.2;
/// The size of the picture on the page, at most, and how much of the window the rest of the page needs beside it and above
/// and below it.
const LARGEST: Vec2 = Vec2::new(56.0 * SIZE, 31.5 * SIZE);
const BESIDE: f32 = 7.0 * SIZE;
const AROUND: f32 = 17.0 * SIZE;

/// Something that was drawn.
#[derive(Debug, Clone, PartialEq)]
pub enum Mark {
    /// What the ring is round: it touches the sides of this.
    Ring(Rect),
    Line(Vec<Vec2>),
}

impl Mark {
    fn around(at: Vec2, reach: f32) -> Self {
        Self::Ring(Rect {
            min: at - reach,
            max: at + reach,
        })
    }

    fn points(&self) -> Vec<Vec2> {
        match self {
            Self::Line(points) => points.clone(),
            Self::Ring(around) => {
                let (middle, half) = ((around.min + around.max) / 2.0, around.size() / 2.0);
                (0..=PARTS)
                    .map(|part| {
                        let turn = TAU * part as f32 / PARTS as f32;
                        middle + Vec2::from_angle(turn) * half
                    })
                    .collect()
            }
        }
    }
}

/// The mark that is made by going along `way`, in a picture of this height.
fn drawn(way: &[Vec2], pen: bool, height: f32) -> Option<Mark> {
    let (first, last) = (*way.first()?, *way.last()?);
    if pen {
        return (way.len() > 1).then(|| Mark::Line(way.to_vec()));
    }
    if first.distance(last) < height * DRAGGED {
        return Some(Mark::around(last, height * REACH));
    }
    Some(Mark::Ring(Rect {
        min: first.min(last),
        max: first.max(last),
    }))
}

/// The picture on the graphics card, to be shown.
pub fn upload(tree: &Tree, image: &Image) -> Result<TextureId, BoxError> {
    let gpu = tree.resource::<Gpu>().ok_or("there is no graphics card")?;
    let image = ImageData::new(
        image.width,
        image.height,
        ImageShape::Flat,
        ImageFormat::Rgba8,
        1,
        image.rgba.clone(),
    )?;
    Ok(upload_picture(gpu, &image)?)
}

/// Where a picture of this size is in a widget: as large as fits, in the middle.
fn place(picture: Vec2, widget: Vec2) -> Rect {
    let shown = picture * (widget / picture).min_element();
    let min = (widget - shown) / 2.0;
    Rect {
        min,
        max: min + shown,
    }
}

/// How large a picture of this size is shown in a window: as large as the window lets it be, up to [`LARGEST`].
fn fitting(picture: Vec2, window: Vec2) -> Vec2 {
    let most = Vec2::new(window.x - BESIDE, window.y - AROUND).min(LARGEST);
    place(picture, most.max(Vec2::splat(10.0 * SIZE))).size()
}

/// The way of the mouse while it is held, and where the cross of a gamepad is.
#[derive(Debug)]
struct Drawing {
    size: Vec2,
    way: Vec<Vec2>,
    is_drawing: bool,
    cross: Vec2,
    uses_pad: bool,
}

impl Drawing {
    fn pixel(&self, tree: &Tree, node: NodeId, at: Vec2) -> Vec2 {
        let widget = tree.rect(node).map_or(self.size, |rect| rect.size());
        let place = place(self.size, widget);
        ((at - place.min) / place.size() * self.size).clamp(Vec2::ZERO, self.size - 1.0)
    }
}

/// The picture with its marks, to draw on.
pub fn picture(texture: TextureId, size: Vec2) -> Element<Plain> {
    plain()
        .name("marking")
        .align_x(Align::Center)
        .focus(FocusMode::All)
        .mouse(MouseFilter::Stop)
        .draw(move |tree, node, painter| draw(tree, node, painter, texture, size))
        .behavior(Drawing {
            size,
            way: Vec::new(),
            is_drawing: false,
            cross: size / 2.0,
            uses_pad: false,
        })
        .on(|tree, node, input: &GuiInput| react(tree, node, input))
}

fn react(tree: &mut Tree, node: NodeId, input: &GuiInput) {
    let Some(drawing) = tree.behavior::<Drawing>(node) else {
        return;
    };
    let height = drawing.size.y;
    let at = drawing.pixel(tree, node, input.at);
    let cross = drawing.cross;
    match &input.event {
        InputEvent::MouseButton {
            button: MouseButton::Left,
            pressed,
            ..
        } => {
            input.accept();
            let Some(drawing) = tree.behavior_mut::<Drawing>(node) else {
                return;
            };
            let was_drawing = std::mem::replace(&mut drawing.is_drawing, *pressed);
            if *pressed {
                drawing.way = vec![at];
            } else if was_drawing {
                drawing.way.push(at);
                let way = std::mem::take(&mut drawing.way);
                with(tree, |report| {
                    report.marks.extend(drawn(&way, report.pen, height));
                });
            }
        }
        InputEvent::MouseMotion { .. } => {
            if let Some(drawing) = tree.behavior_mut::<Drawing>(node)
                && drawing.is_drawing
            {
                drawing.way.push(at);
                input.accept();
            }
        }
        InputEvent::PadButton {
            button: PadButton::South,
            pressed,
            ..
        } => {
            input.accept();
            if *pressed {
                let mark = Mark::around(cross, height * REACH);
                with(tree, |report| report.marks.push(mark));
            }
        }
        // The stick moves the cross, and not the focus.
        InputEvent::PadAxis {
            axis: PadAxis::LeftX | PadAxis::LeftY,
            ..
        } => input.accept(),
        _ => {}
    }
    tree.redraw(node);
}

impl Behavior for Drawing {
    fn process(&mut self, tree: &mut Tree, node: NodeId, seconds: f32) {
        // Undoing changes the marks from outside.
        tree.redraw(node);
        let wanted = fitting(self.size, tree.ui_size());
        let has = tree
            .get::<siloxide::ui::Control>(node)
            .map(|control| control.min_size);
        // To change a control costs a new layout, even if it is as it was.
        if has != Some(wanted)
            && let Some(control) = tree.control(node)
        {
            control.min_size = wanted;
        }
        let Some(input) = tree.resource::<Input>() else {
            return;
        };
        self.uses_pad = input.last_used().is_pad();
        let pads: Vec<PadId> = input.pads().map(|(pad, _)| pad).collect();
        let way = pads.iter().map(|pad| {
            Vec2::new(
                input.pad_axis(*pad, PadAxis::LeftX),
                input.pad_axis(*pad, PadAxis::LeftY),
            )
        });
        let way: Vec2 = way.filter(|way| way.length() > REST).sum();
        if tree.focused() == Some(node) {
            let step = way * self.size.y * SPEED * seconds;
            self.cross = (self.cross + step).clamp(Vec2::ZERO, self.size - 1.0);
        }
    }
}

fn draw(tree: &Tree, node: NodeId, painter: &mut Painter<'_>, texture: TextureId, size: Vec2) {
    let place = place(size, painter.size());
    let width = (place.size().y * LINE).max(2.0);
    painter.canvas.image(texture, place);
    if tree.focused() == Some(node) {
        ring(painter.canvas, place, THICK, COLORS.highlight);
    }
    let (Some(report), Some(drawing)) = (tree.resource::<Report>(), tree.behavior::<Drawing>(node))
    else {
        return;
    };
    let now = (drawing.is_drawing && drawing.way.len() > 1)
        .then(|| drawn(&drawing.way, report.pen, size.y))
        .flatten();
    for mark in report.marks.iter().chain(&now) {
        let points: Vec<_> = mark
            .points()
            .into_iter()
            .map(|point| place.min + point / size * place.size())
            .collect();
        painter.canvas.polyline(&points, width, RED);
    }
    if drawing.uses_pad && tree.focused() == Some(node) {
        let at = place.min + drawing.cross / size * place.size();
        for arm in [Vec2::X, Vec2::Y] {
            let arm = arm * width * 4.0;
            painter.canvas.line(at - arm, at + arm, width, RED);
        }
    }
}

/// A copy of the picture with the marks in it, without transparency.
pub fn bake(image: &Image, marks: &[Mark]) -> Image {
    let mut baked = image.clone();
    for pixel in baked.rgba.as_chunks_mut::<4>().0 {
        pixel[3] = 255;
    }
    let half = ((image.height as f32 * LINE / 2.0).round() as i64).max(1);
    for mark in marks {
        let points = mark.points();
        for pair in points.windows(2) {
            let (from, to) = (pair[0], pair[1]);
            let steps = (from.distance(to) / (half as f32 * 0.5).max(1.0))
                .ceil()
                .max(1.0);
            for step in 0..=steps as u32 {
                stamp(&mut baked, from.lerp(to, step as f32 / steps), half);
            }
        }
    }
    baked
}

/// A red square round this place, as far as it is in the picture.
fn stamp(image: &mut Image, at: Vec2, half: i64) {
    let (x, y) = (at.x as i64, at.y as i64);
    let within = |from: i64, end: u32| from.clamp(0, i64::from(end)) as usize;
    let across = within(x - half, image.width)..within(x + half + 1, image.width);
    for y in within(y - half, image.height)..within(y + half + 1, image.height) {
        let start = y * image.width as usize;
        let pixels = &mut image.rgba[(start + across.start) * 4..(start + across.end) * 4];
        for pixel in pixels.as_chunks_mut::<4>().0 {
            *pixel = [RED.r, RED.g, RED.b, 255];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn is_red(image: &Image, x: u32, y: u32) -> bool {
        image.pixel(x, y) == [RED.r, RED.g, RED.b, 255]
    }

    #[test]
    fn marks_are_drawn_into_a_copy() {
        let image = Image {
            width: 200,
            height: 100,
            rgba: vec![0; 200 * 100 * 4],
        };
        let ring = Mark::around(Vec2::new(100.0, 50.0), 20.0);
        let line = Mark::Line(vec![Vec2::new(-10.0, 5.0), Vec2::new(30.0, 5.0)]);
        let baked = bake(&image, &[ring, line]);
        assert!(is_red(&baked, 120, 50) && is_red(&baked, 100, 30));
        assert_eq!(baked.pixel(100, 50), [0, 0, 0, 255]);
        assert!(is_red(&baked, 0, 5) && is_red(&baked, 30, 5) && !is_red(&baked, 40, 5));
    }

    #[test]
    fn what_a_drag_draws() {
        let way = [
            Vec2::new(30.0, 10.0),
            Vec2::new(20.0, 40.0),
            Vec2::new(10.0, 50.0),
        ];
        let ring = Mark::Ring(Rect {
            min: Vec2::new(10.0, 10.0),
            max: Vec2::new(30.0, 50.0),
        });
        assert_eq!(drawn(&way, false, 100.0), Some(ring));
        assert_eq!(drawn(&way, true, 100.0), Some(Mark::Line(way.to_vec())));
        // A click rings its place.
        let click = [Vec2::new(30.0, 40.0); 2];
        assert_eq!(
            drawn(&click, false, 100.0),
            Some(Mark::around(click[0], 12.0))
        );
    }

    #[test]
    fn the_picture_is_no_larger_than_the_window_lets_it_be() {
        let shot = Vec2::new(1920.0, 1080.0);
        let wide = fitting(shot, Vec2::new(1440.0, 810.0));
        assert!((wide.x - LARGEST.x).abs() < 0.5, "{wide}");
        let tight = fitting(shot, Vec2::new(960.0, 540.0));
        assert!(
            tight.x <= 960.0 - BESIDE && tight.y <= 540.0 - AROUND,
            "{tight}"
        );
        assert!((tight.x / tight.y - 16.0 / 9.0).abs() < 0.01);
    }

    #[test]
    fn a_picture_is_in_the_middle() {
        let place = place(Vec2::new(200.0, 100.0), Vec2::new(100.0, 100.0));
        assert_eq!(
            (place.min, place.max),
            (Vec2::new(0.0, 25.0), Vec2::new(100.0, 75.0))
        );
    }
}
