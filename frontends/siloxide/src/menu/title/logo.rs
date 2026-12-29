// SPDX-License-Identifier: GPL-3.0-or-later
//! The game's own logo over the menu.

use std::path::Path;

use cotoroid_frontend::session::{texture_alpha_test, texture_file};
use siloxide::asset::{ImageData, ImageFormat};
use siloxide::canvas::TextureId;
use siloxide::gpu::Gpu;
use siloxide::pictures::upload_picture;
use siloxide::prelude::*;

use crate::files;

/// A pixel fainter than this is empty, in a picture that does not say from where on it is.
const FAINTEST: f32 = 0.25;
/// Over how much more or less than that pixels go from empty to full, so that the edge is smooth.
const BAND: f32 = 0.08;

/// A picture, and how much of it there is something to see in.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Logo {
    pub texture: TextureId,
    pub size: Vec2,
    /// Where its lowest pixel is, as a share of its height.
    pub foot: f32,
}

impl Logo {
    /// The logo of that name, if the content has been converted with it.
    pub fn read(tree: &Tree, cache: &Path, name: &str) -> Option<Self> {
        let file = texture_file(cache, name)?;
        let cut = texture_alpha_test(cache, name).map(|cut| cut as f32);
        let read = || -> Result<Self, BoxError> {
            let gpu = tree.resource::<Gpu>().ok_or("there is no graphics card")?;
            let mut image = ImageData::decode(&files::read(&file)?)?;
            let foot = foot(&image, cut.unwrap_or(FAINTEST));
            if let Some(cut) = cut.filter(|cut| *cut > 0.0) {
                image = without_faint(&image, cut)?;
            }
            Ok(Self {
                texture: upload_picture(gpu, &image)?,
                size: Vec2::new(image.width() as f32, image.height() as f32),
                foot,
            })
        };
        read()
            .inspect_err(|error| log::warn!("the title has no logo: {error}"))
            .ok()
    }
}

/// The original draws a pixel either fully or not at all. So the soft shadow that is in the file is not seen.
fn without_faint(image: &ImageData, cut: f32) -> Result<ImageData, BoxError> {
    if image.format() != ImageFormat::Rgba8 {
        return Ok(image.clone());
    }
    let mut bytes = image.bytes().to_vec();
    for pixel in bytes.as_chunks_mut::<4>().0 {
        let alpha = f32::from(pixel[3]) / 255.0;
        let share = ((alpha - cut + BAND) / (2.0 * BAND)).clamp(0.0, 1.0);
        pixel[3] = (share * 255.0) as u8;
    }
    let (width, height) = (image.width(), image.height());
    let (shape, format, mips) = (image.shape(), image.format(), image.mips());
    Ok(ImageData::new(width, height, shape, format, mips, bytes)?)
}

/// The lowest row that has a pixel which is less transparent than `cut`, as a share of the height.
fn foot(image: &ImageData, cut: f32) -> f32 {
    let (width, height) = (image.width(), image.height());
    let is_seen =
        |y: &u32| (0..width).any(|x| image.pixel(0, 0, x, *y).is_some_and(|pixel| pixel[3] > cut));
    (0..height)
        .rev()
        .find(is_seen)
        .map_or(1.0, |y| (y + 1) as f32 / height as f32)
}

#[cfg(test)]
mod tests {
    use siloxide::asset::ImageShape;

    use super::*;

    #[test]
    fn faint_pixels_count_for_nothing() -> Result<(), BoxError> {
        // One pixel to a row: full, faint, empty and empty.
        let bytes = [255, 60, 0, 0].map(|alpha| [9, 9, 9, alpha]).concat();
        let image = ImageData::new(1, 4, ImageShape::Flat, ImageFormat::Rgba8, 1, bytes)?;
        assert_eq!(foot(&image, 0.5), 0.25);
        assert_eq!(foot(&image, 0.1), 0.5);
        let cut = without_faint(&image, 0.5)?;
        let alphas: Vec<_> = cut.bytes().chunks(4).map(|pixel| pixel[3]).collect();
        assert_eq!(alphas, [255, 0, 0, 0]);
        Ok(())
    }
}
