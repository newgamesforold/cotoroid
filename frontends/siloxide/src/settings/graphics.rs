// SPDX-License-Identifier: GPL-3.0-or-later
//! What the picture looks like, and what it may cost. The names and the four presets are those of
//! `frontends/godot/scripts/settings_graphics.gd`.

use siloxide::app::WindowMode;
use siloxide::gpu::PresentMode;
use siloxide::prelude::*;
use siloxide::render::{Quality, Upscaler};
use siloxide::settings::{Setting, SettingValue, SettingsList};

use super::{choice, hundred, is_on, number};

/// What a preset sets. Everything else is the player's own.
const PRESETS: [(&str, [&str; 7], bool); 4] = [
    (
        "Low",
        ["low", "off", "75", "bilinear", "2048", "hard", "1"],
        false,
    ),
    (
        "Medium",
        ["fast", "fxaa", "100", "bilinear", "2048", "low", "2"],
        true,
    ),
    (
        "High",
        ["full", "msaa2", "100", "bilinear", "4096", "low", "auto"],
        true,
    ),
    (
        "Ultra",
        ["ultra", "msaa4", "100", "fsr2", "8192", "medium", "auto"],
        true,
    ),
];
const IN_PRESETS: [&str; 7] = [
    "graphics.effects",
    "graphics.aa",
    "graphics.render_scale",
    "graphics.upscaler",
    "graphics.shadow_atlas",
    "graphics.shadow_filter",
    "graphics.surfaces",
];
const PROBES: &str = "graphics.probes";

/// How much the enlarged picture is sharpened.
const SHARPNESS: f32 = 0.8;
/// The original's own brightness, of 100.
const BRIGHTNESS: f32 = 57.0;

/// Add these settings to the list.
pub fn add(list: SettingsList) -> SettingsList {
    let list = list.section("graphics", "Graphics");
    let list = picture(looks(list));
    PRESETS
        .iter()
        .fold(window(list), |list, (title, keys, probes)| {
            let keys = IN_PRESETS.iter().zip(keys);
            let mut values: Vec<_> = keys
                .map(|(name, key)| (*name, SettingValue::from(*key)))
                .collect();
            values.push((PROBES, (*probes).into()));
            list.preset("graphics", title, &values)
        })
}

/// What is there to be seen. Whoever draws it asks for these.
fn looks(list: SettingsList) -> SettingsList {
    list.add(
        Setting::choice(
            "graphics.lighting_mode",
            "Lighting",
            &[("modern", "Modern"), ("classic", "Classic")],
            "modern",
        )
        .help(
            "Modern: tonemapping, glow, real-time lights. Classic: the original's flat lightmapped look, for comparing.",
        ),
    )
    .add(
        Setting::choice(
            "graphics.effects",
            "Effects level",
            &[
                ("off", "Off"),
                ("low", "Low"),
                ("fast", "Fast"),
                ("full", "Full"),
                ("ultra", "Ultra"),
            ],
            "full",
        )
        .help(
            "Off: lightmaps and ambient only. Low: a few lights, no shadows. Fast: more lights, soft shadows at the feet. \
             Full: characters cast real shadows, shadows from two lights, ambient occlusion. Ultra: more shadows, bounce \
             light, light shafts, reflections.",
        ),
    )
    .add(
        Setting::choice(
            "graphics.surfaces",
            "Surface effects",
            &[
                ("auto", "Auto"),
                ("0", "Off"),
                ("1", "1"),
                ("2", "2"),
                ("3", "3"),
                ("4", "4"),
            ],
            "auto",
        )
        .help(
            "At most this level of shiny and wet surfaces: 1 basic, 2 environment maps and bump, 3 refracted water, 4 \
             screen-space reflections. Auto follows the effects level.",
        ),
    )
    .add(
        Setting::switch(PROBES, "Ambient probes on creatures", true).help(
            "Creatures take the light of the room around them. Off: one flat ambient colour.",
        ),
    )
    .add(
        Setting::switch("graphics.emitter_sprites", "Emitter sprites", true)
            .help("Smoke, sparks, glows and the like drawn as sprites."),
    )
    .add(
        Setting::switch("graphics.dangly", "Swaying hair and cloth", true)
            .help("Dangly meshes: hair, robes, lekku, plants."),
    )
    .add(
        Setting::switch("graphics.modern_fx", "Modern effects", true).help(
            "Smoke, fire, sparks, blaster bolts, fog, water and the rest drawn with today's techniques, as far as the \
             effects level allows. Off: the original sprites and materials, for comparing.",
        ),
    )
    .add(
        Setting::choice(
            "graphics.movie_upscaling",
            "Movie upscaling",
            &[("sharp", "Sharp"), ("smooth", "Smooth"), ("off", "Off")],
            "sharp",
        )
        .help(
            "How the movies are scaled up to the screen. Sharp: smooth scaling with a light sharpen. Smooth: smooth scaling \
             only. Off: the plain bilinear stretch. Not part of a preset.",
        ),
    )
}

/// How finely the world is drawn: the [`Quality`] of its picture.
fn picture(list: SettingsList) -> SettingsList {
    let change = |tree: &mut Tree, _: &SettingValue| redraw(tree);
    list.add(
        Setting::choice(
            "graphics.aa",
            "Anti-aliasing",
            &[
                ("off", "Off"),
                ("fxaa", "FXAA"),
                ("msaa2", "MSAA 2x"),
                ("msaa4", "MSAA 4x"),
                ("taa", "TAA"),
            ],
            "msaa2",
        )
        .help(
            "MSAA smooths edges and costs the most; FXAA is cheap and softens the picture; TAA is smooth but can smear fast \
             motion. FSR 2 (below) does its own and ignores this.",
        )
        .on_change(change),
    )
    .add(
        Setting::choice(
            "graphics.render_scale",
            "Render scale",
            &[
                ("50", "50%"),
                ("60", "60%"),
                ("70", "70%"),
                ("75", "75%"),
                ("80", "80%"),
                ("90", "90%"),
                ("100", "100%"),
            ],
            "100",
        )
        .help(
            "The 3D picture is drawn at this share of the window and scaled up; menus and text stay sharp. The biggest \
             single speed-up on a slow graphics card.",
        )
        .on_change(change),
    )
    .add(
        Setting::choice(
            "graphics.upscaler",
            "Upscaler (below 100%)",
            &[
                ("bilinear", "Bilinear"),
                ("fsr1", "FSR 1"),
                ("fsr2", "FSR 2"),
            ],
            "bilinear",
        )
        .help(
            "Bilinear is the plain stretch. FSR 1 sharpens the stretched picture in one pass, a small cost. FSR 2 rebuilds \
             detail over several frames, needs a recent graphics card and replaces the anti-aliasing.",
        )
        .on_change(change),
    )
    .add(
        Setting::choice(
            "graphics.shadow_atlas",
            "Shadow map size",
            &[("2048", "2048"), ("4096", "4096"), ("8192", "8192")],
            "4096",
        )
        .help(
            "The memory for all lights' shadows. Larger is sharper and uses more video memory.",
        )
        .on_change(change),
    )
    .add(
        Setting::choice(
            "graphics.shadow_filter",
            "Shadow softness",
            &[
                ("hard", "Hard"),
                ("very_low", "Very low"),
                ("low", "Low"),
                ("medium", "Medium"),
                ("high", "High"),
                ("ultra", "Ultra"),
            ],
            "low",
        )
        .help("The edge filter of shadows: Hard is cheapest; higher is softer and costs more.")
        .on_change(change),
    )
    .add(
        hundred("graphics.brightness", "Brightness", BRIGHTNESS).help(
            "The picture's overall brightness, 0 to 100, as the original's display setting. 57 is the original's default and \
             leaves the picture as it is; lower is darker, higher is brighter. Not part of a preset.",
        ),
    )
}

/// The window, and how large and how often things are drawn into it.
fn window(list: SettingsList) -> SettingsList {
    list.add(
        Setting::choice(
            "graphics.window_mode",
            "Window",
            &[
                ("borderless", "Full screen (borderless)"),
                ("windowed", "Windowed"),
                ("fullscreen", "Exclusive fullscreen"),
            ],
            "borderless",
        )
        .help(
            "Full screen (borderless) fills the desktop with a window without changing the screen's mode; Exclusive \
             fullscreen takes the screen. Alt+Enter switches between the window and full screen.",
        )
        .on_change(|tree, value| {
            let mode = match value.choice() {
                "borderless" => WindowMode::Borderless,
                "fullscreen" => WindowMode::Exclusive,
                _ => WindowMode::Windowed,
            };
            if let Some(window) = tree.resource_mut::<Window>() {
                window.set_mode(mode);
            }
        }),
    )
    .add(
        Setting::switch("graphics.vsync", "VSync", true)
            .help("Waits for the screen's refresh: no tearing, a little more delay.")
            .on_change(|tree, value| {
                let mode = if value.is_on() {
                    PresentMode::VSync
                } else {
                    PresentMode::Immediate
                };
                if let Some(window) = tree.resource_mut::<Window>() {
                    window.set_vsync(mode);
                }
            }),
    )
    .add(
        Setting::choice(
            "graphics.frame_cap",
            "Frame cap",
            &[
                ("0", "Off"),
                ("30", "30"),
                ("60", "60"),
                ("120", "120"),
                ("144", "144"),
            ],
            "0",
        )
        .help(
            "Stops the game drawing faster than this (saves power and heat). Off: as fast as it can, or the screen's refresh \
             with VSync.",
        )
        .on_change(|tree, value| {
            let limit = value.choice().parse().ok().filter(|limit| *limit > 0.0);
            if let Some(window) = tree.resource_mut::<Window>() {
                window.set_frame_limit(limit);
            }
        }),
    )
    .add(
        Setting::choice(
            "graphics.ui_scale",
            "Interface scale",
            &[
                ("75", "75%"),
                ("85", "85%"),
                ("100", "100%"),
                ("115", "115%"),
                ("130", "130%"),
                ("150", "150%"),
            ],
            "100",
        )
        .help(
            "The size of every menu, panel and line of text, on top of the size that follows the window. Shows at once.",
        )
        .on_change(|tree, value| {
            let percent: f32 = value.choice().parse().unwrap_or(100.0);
            tree.set_ui_scale(percent / 100.0);
        }),
    )
    .add(
        Setting::switch("graphics.show_fps", "Show FPS", false)
            .help("A small frame counter in the top-right corner."),
    )
}

/// How the world is drawn, as far as the settings say. The rest is as the engine has it.
#[must_use]
pub fn quality(tree: &Tree) -> Quality {
    let scale = number(tree, "graphics.render_scale") / 100.0;
    let upscaler = match choice(tree, "graphics.upscaler").as_str() {
        "fsr1" => Upscaler::Fsr1 {
            sharpness: SHARPNESS,
        },
        "fsr2" => Upscaler::Temporal {
            sharpness: SHARPNESS,
        },
        _ => Upscaler::Bilinear,
    };
    // Its pictures are smooth already.
    let is_temporal = scale < 1.0 && matches!(upscaler, Upscaler::Temporal { .. });
    let aa = choice(tree, "graphics.aa");
    let aa = if is_temporal { "" } else { &aa };
    let shadows = number(tree, "graphics.shadow_atlas") as u32;
    Quality {
        samples: match aa {
            "msaa2" => 2,
            "msaa4" => 4,
            _ => 1,
        },
        fxaa: aa == "fxaa",
        taa: aa == "taa",
        scale,
        upscaler,
        lamp_shadows: shadows,
        sun_shadows: shadows,
        shadow_samples: match choice(tree, "graphics.shadow_filter").as_str() {
            "hard" => 0,
            "very_low" => 2,
            "low" => 4,
            "medium" => 8,
            "high" => 16,
            _ => 32,
        },
        ..Quality::default()
    }
}

/// Whether bounced light and what stands around a creature decide how bright it is.
#[must_use]
pub fn has_probes(tree: &Tree) -> bool {
    is_on(tree, PROBES)
}

/// Draw everything that is shown now as it is set.
fn redraw(tree: &mut Tree) {
    let root = tree.root();
    for node in tree.descendants(root) {
        if tree.get::<Screen3d>(node).is_none() {
            continue;
        }
        let wanted = quality(tree);
        if let Some(screen) = tree.get_mut::<Screen3d>(node) {
            let own = screen.quality;
            screen.quality = Quality {
                fog_cells: own.fog_cells,
                depth_first: own.depth_first,
                geometry: own.geometry,
                ssao: own.ssao,
                ssil: own.ssil,
                ssr: own.ssr,
                ..wanted
            };
        }
    }
}

/// The power to raise the finished picture to: below 1 is brighter. The original's middle leaves it as it is.
#[must_use]
pub fn brightness_exponent(tree: &Tree) -> f32 {
    let gamma = |brightness: f32| (2.0 - brightness * 0.01 * 1.77).max(0.23);
    gamma(number(tree, "graphics.brightness")) / gamma(BRIGHTNESS)
}

#[cfg(test)]
mod tests {
    use siloxide::settings::SettingsTree;
    use siloxide::testing::Robot;

    use super::*;

    #[test]
    fn a_preset_changes_only_what_belongs_to_it() -> Result<(), BoxError> {
        let mut robot = Robot::new(crate::config(), |tree, _| crate::settings::install(tree))?;
        let tree = robot.tree();
        tree.set_setting("graphics.vsync", false);
        assert_eq!(quality(tree).samples, 2);
        assert!(tree.use_preset("graphics", "Low"));
        let low = quality(tree);
        assert_eq!((low.samples, low.scale), (1, 0.75));
        assert_eq!((low.lamp_shadows, low.shadow_samples), (2048, 0));
        assert!(!is_on(tree, "graphics.vsync"));
        assert!(!has_probes(tree));
        tree.set_setting("graphics.upscaler", "fsr2");
        tree.set_setting("graphics.aa", "msaa4");
        assert_eq!(quality(tree).samples, 1);
        Ok(())
    }
}
