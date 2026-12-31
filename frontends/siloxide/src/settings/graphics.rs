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
    let list = looks(list.heading("What there is to see"));
    let list = picture(list.heading("The picture"));
    PRESETS.iter().fold(
        window(list.heading("Window and speed")),
        |list, (title, keys, probes)| {
            let keys = IN_PRESETS.iter().zip(keys);
            let mut values: Vec<_> = keys
                .map(|(name, key)| (*name, SettingValue::from(*key)))
                .collect();
            values.push((PROBES, (*probes).into()));
            list.preset("graphics", title, &values)
        },
    )
}

/// What is there to be seen. Whoever draws it asks for these.
fn looks(list: SettingsList) -> SettingsList {
    list.add(Setting::choice(
        "graphics.lighting_mode",
        "Lighting",
        &[("modern", "Modern"), ("classic", "Classic")],
        "modern",
    ))
    .add(Setting::choice(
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
    ))
    .add(Setting::choice(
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
    ))
    .add(Setting::switch(PROBES, "Ambient probes on creatures", true))
    .add(Setting::switch(
        "graphics.emitter_sprites",
        "Emitter sprites",
        true,
    ))
    .add(Setting::switch(
        "graphics.dangly",
        "Swaying hair and cloth",
        true,
    ))
    .add(Setting::choice(
        "graphics.movie_upscaling",
        "Movie upscaling",
        &[("sharp", "Sharp"), ("smooth", "Smooth"), ("off", "Off")],
        "sharp",
    ))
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
        .on_change(change),
    )
    .add(
        Setting::choice(
            "graphics.shadow_atlas",
            "Shadow map size",
            &[("2048", "2048"), ("4096", "4096"), ("8192", "8192")],
            "4096",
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
        .on_change(change),
    )
    .add(hundred("graphics.brightness", "Brightness", BRIGHTNESS))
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
        Setting::switch("graphics.vsync", "VSync", true).on_change(|tree, value| {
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
        .on_change(|tree, value| {
            let percent: f32 = value.choice().parse().unwrap_or(100.0);
            tree.set_ui_scale(percent / 100.0);
        }),
    )
    .add(Setting::switch("graphics.show_fps", "Show FPS", false))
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
        // Nothing here looks at the depth of a finished picture.
        whole_depth: false,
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
