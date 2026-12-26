// SPDX-License-Identifier: GPL-3.0-or-later
//! Grass on the floors that the area says it grows on.

mod common;
mod look_support;

use cotoroid_formats::twoda::TwoDa;
use look_support::{add_file, add_picture, cast, show_all};
use siloxide::prelude::*;

type Checked = Result<(), BoxError>;

fn content() -> Result<common::Content, BoxError> {
    let content = common::Content::hall()?;
    // Four times the same few blades.
    add_picture(&content, "syn_grass", 64, |x, y| {
        let (x, y) = (x % 32, y % 32);
        let blade = (x + (31 - y) / 6) % 8;
        let there = if blade < 1 + y / 10 && y > 2 { 255 } else { 0 };
        [70, 150, 50, there]
    })?;
    // It grows on the floors of the hall, on which one can walk.
    let mut floors = TwoDa::new(["label", "walk", "grass"].map(str::to_owned).into());
    for floor in 0..31 {
        let own = if floor == 1 { "1" } else { "0" };
        floors.push_row(["m", own, own].map(|cell| Some(cell.to_owned())).into());
    }
    add_file(&content, "surfacemat.2da", &floors.to_binary()?)?;
    Ok(content)
}

#[test]
fn grass_grows_where_the_area_wants_it() -> Checked {
    let mut content = content()?;
    let path = std::env::var("COTOROID_PICTURE").ok();
    if path.is_some() {
        content.size = Vec2::new(960.0, 540.0);
    }
    let mut robot = content.robot()?;
    if path.is_some() {
        show_all(&mut robot);
    }
    let stage = cast(&mut robot).stage;
    robot.wait_until("the grass", |robot| {
        let tree = robot.tree();
        let grass = tree.find(stage, "grass");
        grass.is_some_and(|grass| !tree.children(grass).is_empty())
    })?;
    if let Some(path) = path {
        robot.wait(0.5)?;
        robot.save_picture(path)?;
    }
    let tree = robot.tree();
    let grass = tree.find(stage, "grass").ok_or("there is no grass")?;
    for square in tree.children(grass).to_vec() {
        let shown = tree.get::<Mesh3d>(square).ok_or("it is empty")?;
        assert!(shown.instance.copies.is_some());
    }
    Ok(())
}
