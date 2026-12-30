// SPDX-License-Identifier: GPL-3.0-or-later
//! Surfaces that shine, move, glow or are water.

use crate::common;
use crate::look_support::{add_panel, add_picture, add_texture, cast, edit, mesh, show_all};
use cotoroid_assets::dds::{Dds, StoredFormat};
use serde_json::{Value, json};
use siloxide::prelude::*;
use siloxide::testing::Robot;

type Checked = Result<(), BoxError>;

/// The hall, with a row of panels at its far wall and a pool in its floor.
fn content() -> Result<common::Content, BoxError> {
    let content = common::Content::hall()?;
    // A ball that mirrors a blue sky over brown ground.
    add_picture(&content, "ball", 64, |_, y| {
        if y < 32 {
            [60, 120, 255, 255]
        } else {
            [120, 70, 20, 255]
        }
    })?;
    // Bricks: what stands out is bright.
    add_picture(&content, "bricks", 64, |x, y| {
        let gap = y % 16 < 2 || (x + y / 16 * 8) % 32 < 2;
        let height = if gap { 90 } else { 200 };
        [height, height, height, 255]
    })?;
    // How much it mirrors is what its picture's alpha leaves over.
    add_picture(&content, "chrome", 16, |_, _| [40, 40, 40, 60])?;
    let surface = |surface: Value| json!({ "extras": { "kotor": { "surface": surface } } });
    edit(&content, "syn_r0", |document| {
        let none = json!({});
        let chrome = add_texture(document, "../textures/chrome.dds");
        let panel = |index: u8| [0.6 + f32::from(index) * 0.9, 1.0, -1.7];
        let mut add = |name: &str, index: u8, material: Value, own: &Value| {
            add_panel(
                document,
                "far wall",
                (name, panel(index), 0.14),
                material,
                own,
            );
        };
        let mut mirror = surface(json!({
            "envmap": "ball", "envmap_uris": ["../textures/ball.dds"], "envmap_kind": "2d",
        }));
        mirror["pbrMetallicRoughness"] = json!({ "baseColorTexture": { "index": chrome } });
        add("mirror", 0, mirror, &none);
        let relief = surface(json!({
            "bumpmap_uri": "../textures/bricks.dds", "bump_scale": 1.0, "bump_is_height": true,
        }));
        add("bricks", 1, relief, &none);
        let cycle = surface(json!({ "cycle": { "numx": 2, "numy": 2, "fps": 4.0 } }));
        add("changing", 2, cycle, &none);
        let moves = json!({ "uv_animation": { "direction": [0.02, 0.0], "jitter": 0.0 } });
        add("moving", 3, json!({}), &moves);
        let glows = json!({ "self_illum": [0.2, 1.0, 0.2] });
        add("glowing", 4, json!({}), &glows);
        let field = json!({
            "alphaMode": "BLEND",
            "extras": { "kotor": { "blending": "additive", "surface": { "procedure": "water" } } },
        });
        add("field", 5, field, &none);
        let water = surface(json!({ "water_alpha": 0.5 }));
        let pool = ("pool", [2.6, 0.25, 0.8], 0.4);
        add_panel(document, "floor", pool, water, &none);
    })?;
    Ok(content)
}

/// The mean colour around places in the world, as the camera sees them. From 0 to 255.
fn colors<const N: usize>(robot: &mut Robot, at: [Vec3; N]) -> Result<[Vec3; N], BoxError> {
    let picture = robot.picture()?;
    let size = Vec2::new(picture.width as f32, picture.height as f32);
    let tree = robot.tree();
    let camera = tree.iter::<Camera3d>().next().ok_or("there is no camera")?;
    let (node, mut camera) = (camera.0, camera.1.0);
    camera.transform = tree.global_transform(node);
    let look = |place: Vec3| {
        let middle = camera.project(place, size)?;
        let around = (-3..=3).flat_map(|y| (-3..=3).map(move |x| Vec2::new(x as f32, y as f32)));
        let pixels = around.map(|step| {
            let at = (middle + step).clamp(Vec2::ZERO, size - 1.0);
            let [r, g, b, _] = picture.pixel(at.x as u32, at.y as u32);
            Vec3::new(f32::from(r), f32::from(g), f32::from(b))
        });
        Some(pixels.sum::<Vec3>() / 49.0)
    };
    let seen = at.map(|place| look(place).unwrap_or(Vec3::NAN));
    Ok(seen)
}

/// The middle of a panel: its mesh is that of the hall's far wall.
fn middle(robot: &mut Robot, name: &str) -> Result<Vec3, BoxError> {
    let room = cast(robot).rooms[0].model.clone();
    let part = mesh(robot, &room.ok_or("there is no room")?, name);
    let tree = robot.tree();
    Ok(tree
        .global_transform(part)
        .transform_point3(Vec3::new(3.0, 1.5, -2.0)))
}

#[test]
fn surfaces_shine_glow_and_change() -> Checked {
    let content = content()?;
    let mut robot = content.robot()?;
    show_all(&mut robot);
    robot.wait(0.3)?;
    let mirror = middle(&mut robot, "mirror")?;
    let changing = middle(&mut robot, "changing")?;
    let glowing = middle(&mut robot, "glowing")?;
    let up = Vec3::Y * 0.1;
    let [above, below] = colors(&mut robot, [mirror + up, mirror - up])?;
    assert!(
        above.distance(below) > 0.05,
        "the upper half of the mirror shows the sky, and the lower one the ground: {above} {below}"
    );
    let [before, glowing] = colors(&mut robot, [changing, glowing])?;
    let plain = glowing.x + glowing.z;
    assert!(glowing.y > plain * 0.6, "it glows green: {glowing}");
    let mut most: f32 = 0.0;
    for _ in 0..4 {
        robot.wait(0.13)?;
        let [now] = colors(&mut robot, [changing])?;
        most = most.max(now.distance(before));
    }
    assert!(most > 8.0, "it shows another picture after a while: {most}");
    Ok(())
}

/// A picture of 16 by 16 pixels in the blocks that DXT1 has in the game's files, all red or all see-through.
fn dxt1(is_hole: bool) -> Result<Vec<u8>, BoxError> {
    // The first colour is not above the second, so the fourth index is a see-through black. The second colour is red.
    let index = if is_hole { 0xFF } else { 0x55 };
    let block = [0x00, 0x00, 0x00, 0xF8, index, index, index, index];
    let levels = [16_usize, 4, 1, 1, 1].map(|blocks| block.repeat(blocks));
    let picture = Dds {
        format: StoredFormat::Bc1,
        srgb: true,
        width: 16,
        height: 16,
        faces: vec![levels.to_vec()],
    };
    Ok(picture.write()?)
}

#[test]
fn dxt1_keeps_what_is_see_through() -> Checked {
    let mut seen = Vec::new();
    for as_blocks in [true, false] {
        let content = common::Content::hall()?;
        for (name, is_hole) in [("hole", true), ("red", false)] {
            let color = if is_hole { [0; 4] } else { [255, 0, 0, 255] };
            add_picture(&content, name, 16, |_, _| color)?;
            if as_blocks {
                let file = format!("cache/textures/{name}.dds");
                std::fs::write(content.saves().with_file_name(file), dxt1(is_hole)?)?;
            }
        }
        edit(&content, "syn_r0", |document| {
            let kinds = [("hole", "BLEND"), ("hole", "MASK"), ("red", "BLEND")];
            for (index, (picture, mode)) in kinds.into_iter().enumerate() {
                let texture = add_texture(document, &format!("../textures/{picture}.dds"));
                // No light falls on them.
                let glows = json!({ "self_illum": [1.0, 1.0, 1.0] });
                let material = json!({
                    "alphaMode": mode,
                    "pbrMetallicRoughness": { "baseColorTexture": { "index": texture } },
                });
                let place = [0.6 + index as f32 * 0.9, 1.0, -1.7];
                let name = format!("{picture} {mode}");
                add_panel(document, "far wall", (&name, place, 0.14), material, &glows);
            }
        })?;
        let mut robot = content.robot()?;
        show_all(&mut robot);
        robot.wait(0.3)?;
        let places = [
            middle(&mut robot, "hole BLEND")?,
            middle(&mut robot, "hole MASK")?,
            middle(&mut robot, "red BLEND")?,
        ];
        let found = colors(&mut robot, places)?;
        println!("{}: {found:?}", robot.game().gpu().adapter().name);
        seen.push(found);
    }
    let red = seen[0][2];
    assert!(red.x > 2.0 * (red.y + red.z), "it is red: {seen:?}");
    for (blocks, plain) in seen[0].iter().zip(seen[1]) {
        assert!(
            blocks.distance(plain) < 3.0,
            "the blocks look like the same picture without any: {seen:?}"
        );
    }
    let [blend, mask, _] = seen[0];
    assert!(
        blend.min_element() > 5.0 && mask.min_element() > 5.0,
        "one sees the wall and not black: {seen:?}"
    );
    Ok(())
}

/// Not a check, but a way to look: `COTOROID_PICTURE=file.png cargo test --test integration look_surfaces::picture -- --ignored`.
#[test]
#[ignore = "it writes a file for someone to look at"]
fn picture() -> Checked {
    let path = std::env::var("COTOROID_PICTURE")?;
    let mut content = content()?;
    content.size = Vec2::new(960.0, 540.0);
    let mut robot = content.robot()?;
    show_all(&mut robot);
    robot.wait(1.5)?;
    robot.save_picture(path)?;
    Ok(())
}
