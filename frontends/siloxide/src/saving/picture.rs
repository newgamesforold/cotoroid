// SPDX-License-Identifier: GPL-3.0-or-later
//! The small picture of the world that a save carries.

use siloxide::app::encode_png;
use siloxide::gpu::{Gpu, Image};
use siloxide::prelude::*;

/// The most that it has across and down.
const LARGEST: [u32; 2] = [320, 180];

/// A PNG file with its width and height.
pub type Picture = (Vec<u8>, u32, u32);

/// What the world looks like now, without what is drawn over it. Nothing if it has not been drawn yet.
pub fn shot(tree: &mut Tree) -> Option<Image> {
    let root = tree.root();
    let screen = tree.find_anywhere(root, crate::area::SCREEN)?;
    let view = tree.get::<Screen3d>(screen)?.view()?;
    let shown = tree.renderer().ok()?.view_textures(view)?.output;
    let image = tree.resource::<Gpu>()?.read_texture(shown);
    image
        .inspect_err(|error| log::warn!("there is no picture of the world: {error}"))
        .ok()
}

/// The same as small as a save needs it.
pub fn take(tree: &mut Tree) -> Option<Picture> {
    let small = shrink(&shot(tree)?)?;
    let bytes = encode_png(&small)
        .inspect_err(|error| log::warn!("the save has no picture: {error}"))
        .ok()?;
    Some((bytes, small.width, small.height))
}

/// The size that something of `size` has as a small picture: as large as fits, in the same shape, and never larger than it
/// was. Nothing for an empty one.
fn small_size(size: [u32; 2]) -> Option<[u32; 2]> {
    let [width, height] = size.map(u64::from);
    let [most_across, most_down] = LARGEST.map(u64::from);
    if width == 0 || height == 0 {
        return None;
    }
    if width <= most_across && height <= most_down {
        return Some(size);
    }
    // Compared without dividing, so that nothing is rounded.
    let [across, down] = if width * most_down >= height * most_across {
        [most_across, (height * most_across / width).max(1)]
    } else {
        [(width * most_down / height).max(1), most_down]
    };
    Some([u32::try_from(across).ok()?, u32::try_from(down).ok()?])
}

/// The picture at that size, without transparency. Every pixel is the mean of those that it stands for.
fn shrink(image: &Image) -> Option<Image> {
    let [width, height] = small_size([image.width, image.height])?;
    let span = |at: u32, small: u32, large: u32| {
        let from = u64::from(at) * u64::from(large) / u64::from(small);
        let to = (u64::from(at) + 1) * u64::from(large) / u64::from(small);
        from as usize..(to as usize).max(from as usize + 1)
    };
    let mut rgba = Vec::with_capacity(width as usize * height as usize * 4);
    for y in 0..height {
        for x in 0..width {
            let mut sum = [0_usize; 3];
            let mut count = 0;
            for row in span(y, height, image.height) {
                let start = row * image.width as usize;
                let across = span(x, width, image.width);
                let pixels = &image.rgba[(start + across.start) * 4..(start + across.end) * 4];
                for pixel in pixels.as_chunks::<4>().0 {
                    count += 1;
                    for (sum, part) in sum.iter_mut().zip(pixel) {
                        *sum += usize::from(*part);
                    }
                }
            }
            rgba.extend(sum.map(|sum| (sum / count) as u8));
            rgba.push(255);
        }
    }
    Some(Image {
        width,
        height,
        rgba,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_small_picture_has_the_shape_of_the_large_one() {
        assert_eq!(small_size([1920, 1080]), Some([320, 180]));
        assert_eq!(small_size([2560, 1080]), Some([320, 135]));
        assert_eq!(small_size([1000, 1000]), Some([180, 180]));
        assert_eq!(small_size([100, 50]), Some([100, 50]));
        assert_eq!(small_size([0, 50]), None);
    }

    #[test]
    fn a_pixel_is_the_mean_of_those_it_stands_for() {
        let (width, height) = (640, 2);
        let rgba = (0..width * height).flat_map(|at| {
            let value = if at % 2 == 0 { 100 } else { 200 };
            [value, 0, value, 90]
        });
        let image = Image {
            width,
            height,
            rgba: rgba.collect(),
        };
        let small = shrink(&image).expect("it is not empty");
        assert_eq!([small.width, small.height], [320, 1]);
        assert_eq!(small.pixel(7, 0), [150, 0, 150, 255]);
    }
}
