// SPDX-License-Identifier: GPL-3.0-or-later
//! What each setting does, in a sentence or two. The page of the settings shows it for the one that has the focus, in one
//! place, instead of under every line.

use super::{audio, combat};

const HELP: [(&str, &str); 45] = [
    (
        "cutscenes.skip_all",
        "Off: Esc twice skips only the conversations the game marks skippable. On: it skips any of them. Every line's \
                 scripts still run, but a scene built around its timing may look odd.",
    ),
    (
        "saves.autosave",
        "On: the game saves by itself when you enter an area, when the story asks for it and when the galaxy map opens, \
             once nothing is happening. It keeps three autosaves and replaces the oldest; your own saves are never touched.",
    ),
    (
        "gameplay.difficulty",
        "Changes the damage your party takes. Easy halves it; Difficult adds half again.",
    ),
    (
        "gameplay.party_tactics",
        "Smart: your companions pick the attack that should do the most against their target, and stop using moves that \
             would only miss. This makes the game somewhat easier. Classic: they fight exactly as in the original game.",
    ),
    (
        "gameplay.enemy_tactics",
        "Classic: hostile creatures fight exactly as in the original game. Smart: they choose attack modes and powers the \
             way your companions do, and stop catching their own allies in area powers. Their grenades are kept. Warning: this \
             makes the game considerably harder.",
    ),
    (
        "gameplay.companion_healing_items",
        "Off keeps medpacs and repair kits for you.",
    ),
    (
        "gameplay.companion_buff_items",
        "Off keeps shields and stims for you.",
    ),
    (
        "content.use_mods",
        "On: a new game or a load uses the mod set you applied on the Mods page (when its assets are built). Off: the \
                 configured content. Mods change only at the main menu.",
    ),
    (
        "minigames.stand_in",
        "On: entering a swoop race or turret game wins it at once, through the game's own scripts, so the story goes \
                 on. Off: you play it.",
    ),
    (
        "minigames.aim_sensitivity",
        "Degrees the turret turns for each pixel the mouse moves.",
    ),
    (
        "display.status_looks",
        "A glow on a creature that is poisoned (and other lasting conditions), for as long as it lasts. Needs the \
                 modern effects on.",
    ),
    (
        "display.party_effects",
        "A row of small icons under each party member's frame for the effects on them that wear off (shields, poison, \
                 stuns, buffs), with the time or shield points left. Hover an icon for details.",
    ),
    (
        "display.startup_movies",
        "The studio logos that play before the main menu. A key or a click skips each one. Movies you have seen can \
                 be replayed from the Movies item.",
    ),
    (
        "comfort.less_motion",
        "The camera does not shake, and the interface does not slide.",
    ),
    (
        "comfort.fewer_flashes",
        "Bright flashes over the whole picture are softened.",
    ),
    (
        "controls.style",
        "Mouse look: the mouse turns the camera, the cursor is hidden and the left button acts on what the centre of \
                 the screen points at (it is outlined); Caps Lock shows the cursor while you need it. Cursor: a free cursor; \
                 click on things, hold the right button to turn the camera. F11 switches between them. A gamepad always aims \
                 with the screen centre.",
    ),
    (
        "controls.mouse_sensitivity",
        "How fast the mouse turns the camera in Mouse look. 50 is the default; every 25 doubles or halves it.",
    ),
    (
        "controls.stick_sensitivity",
        "How fast a gamepad's right stick turns the camera. 50 is the default; every 25 doubles or halves it.",
    ),
    (
        "controls.invert_look",
        "Moving the mouse or the right stick up tilts the camera down.",
    ),
    (
        "controls.show_reticle",
        "On: a small dot marks the centre of the screen in Mouse look and with a gamepad. Off: no dot; what you aim \
                 at is still outlined and named.",
    ),
    (
        "dialogue.text_scale",
        "The size of the lines and replies in a conversation and on a computer terminal.",
    ),
    (
        "dialogue.panel_opacity",
        "How solid the panel behind conversation text is. More solid is easier to read over a bright scene.",
    ),
    (
        "dialogue.input_lock",
        "Replies ignore clicks and keys for a moment after they appear, so a press meant to skip a line cannot pick a \
                 reply by accident.",
    ),
    (
        "dialogue.lip_sync",
        "Enhanced: jaw, lips and tongue follow the words of the voice you hear. Alien speech, and speech that is not \
                 English, uses the game's own mouth shapes. Original: mouths move as in the original game. Takes effect from \
                 the next line.",
    ),
    (
        "dialogue.typewriter",
        "On: a computer terminal's text appears as if typed (any key or click shows it all). Off: at once.",
    ),
    (
        "graphics.lighting_mode",
        "Modern: tonemapping, glow, real-time lights. Classic: the original's flat lightmapped look, for comparing.",
    ),
    (
        "graphics.effects",
        "Off: lightmaps and ambient only. Low: a few lights, no shadows. Fast: more lights, soft shadows at the feet. \
             Full: characters cast real shadows, shadows from two lights, ambient occlusion. Ultra: more shadows, bounce \
             light, light shafts, reflections.",
    ),
    (
        "graphics.surfaces",
        "At most this level of shiny and wet surfaces: 1 basic, 2 environment maps and bump, 3 refracted water, 4 \
             screen-space reflections. Auto follows the effects level.",
    ),
    (
        "graphics.probes",
        "Creatures take the light of the room around them. Off: one flat ambient colour.",
    ),
    (
        "graphics.emitter_sprites",
        "Smoke, sparks, glows and the like drawn as sprites.",
    ),
    (
        "graphics.dangly",
        "Dangly meshes: hair, robes, lekku, plants.",
    ),
    (
        "graphics.movie_upscaling",
        "How the movies are scaled up to the screen. Sharp: smooth scaling with a light sharpen. Smooth: smooth scaling \
             only. Off: the plain bilinear stretch. Not part of a preset.",
    ),
    (
        "graphics.aa",
        "MSAA smooths edges and costs the most; FXAA is cheap and softens the picture; TAA is smooth but can smear fast \
             motion. FSR 2 (below) does its own and ignores this.",
    ),
    (
        "graphics.render_scale",
        "The 3D picture is drawn at this share of the window and scaled up; menus and text stay sharp. The biggest \
             single speed-up on a slow graphics card.",
    ),
    (
        "graphics.upscaler",
        "Bilinear is the plain stretch. FSR 1 sharpens the stretched picture in one pass, a small cost. FSR 2 rebuilds \
             detail over several frames, needs a recent graphics card and replaces the anti-aliasing.",
    ),
    (
        "graphics.shadow_atlas",
        "The memory for all lights' shadows. Larger is sharper and uses more video memory.",
    ),
    (
        "graphics.shadow_filter",
        "The edge filter of shadows: Hard is cheapest; higher is softer and costs more.",
    ),
    (
        "graphics.brightness",
        "The picture's overall brightness, 0 to 100, as the original's display setting. 57 is the original's default and \
             leaves the picture as it is; lower is darker, higher is brighter. Not part of a preset.",
    ),
    (
        "graphics.window_mode",
        "Full screen (borderless) fills the desktop with a window without changing the screen's mode; Exclusive \
             fullscreen takes the screen. Alt+Enter switches between the window and full screen.",
    ),
    (
        "graphics.vsync",
        "Waits for the screen's refresh: no tearing, a little more delay.",
    ),
    (
        "graphics.frame_cap",
        "Stops the game drawing faster than this (saves power and heat). Off: as fast as it can, or the screen's refresh \
             with VSync.",
    ),
    (
        "graphics.ui_scale",
        "The size of every menu, panel and line of text, on top of the size that follows the window. Shows at once.",
    ),
    (
        "graphics.show_fps",
        "A small frame counter in the top-right corner.",
    ),
    (
        "controls.layout",
        "Classic: the keys of the original game. Another layout drops the keys you have changed on the Keys page.",
    ),
    (
        "combat.item_mode",
        "Medpacs, stims and the like used in a fight. One free per round: at once, one for each character each round, and \
             nothing queued is touched. Takes an action: the item joins the queue as an order, like a grenade, and uses up a \
             round. Outside a fight an item is always used at once.",
    ),
];

/// What the setting of this name does, if anything has to be said about it.
#[must_use]
pub fn of(name: &str) -> Option<&'static str> {
    let listed = HELP.iter().copied();
    let mut all = listed.chain(audio::help()).chain(combat::help());
    let found = all.find(|(own, _)| *own == name);
    found.map(|(_, help)| help).filter(|help| !help.is_empty())
}

#[cfg(test)]
mod tests {
    use siloxide::settings::SettingsTree;

    use super::*;

    #[test]
    fn what_is_explained_is_a_setting() -> Result<(), siloxide::prelude::BoxError> {
        siloxide::testing::Robot::new(crate::config(), |tree, _| {
            crate::settings::install(tree)?;
            for (name, _) in HELP {
                assert!(
                    tree.find_setting(name).is_some(),
                    "there is no setting {name}"
                );
            }
            Ok(())
        })?;
        Ok(())
    }
}
