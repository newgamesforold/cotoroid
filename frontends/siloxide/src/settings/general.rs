// SPDX-License-Identifier: GPL-3.0-or-later
//! The rules, the controls, saving and comfort.

use siloxide::prelude::*;
use siloxide::settings::{Setting, SettingValue, SettingsList, SettingsTree};

use super::hundred;

/// Add these settings to the list.
pub fn add(list: SettingsList) -> SettingsList {
    let list = list.section("gameplay", "Game");
    let list = rules(list);
    let list = list
        .section("cutscenes", "Cutscenes")
        .add(
            Setting::switch("cutscenes.skip_all", "Allow skipping every cutscene", false).help(
                "Off: Esc twice skips only the conversations the game marks skippable. On: it skips any of them. Every line's \
                 scripts still run, but a scene built around its timing may look odd.",
            ),
        )
        .section("saves", "Saves")
        .add(Setting::switch("saves.autosave", "Autosave", true).help(
            "On: the game saves by itself when you enter an area, when the story asks for it and when the galaxy map opens, \
             once nothing is happening. It keeps three autosaves and replaces the oldest; your own saves are never touched.",
        ));
    let list = content(list);
    let list = minigames(list);
    let list = shown(list);
    let list = comfort(list);
    controls(list)
}

fn rules(list: SettingsList) -> SettingsList {
    let smart = [("smart", "Smart"), ("classic", "Classic")];
    let classic = [smart[1], smart[0]];
    list.add(
        Setting::choice(
            "gameplay.difficulty",
            "Difficulty",
            &[
                ("easy", "Easy"),
                ("normal", "Normal"),
                ("difficult", "Difficult"),
            ],
            "normal",
        )
        .help("Changes the damage your party takes. Easy halves it; Difficult adds half again."),
    )
    .add(
        Setting::choice("gameplay.party_tactics", "Party tactics", &smart, "smart").help(
            "Smart: your companions pick the attack that should do the most against their target, and stop using moves that \
             would only miss. This makes the game somewhat easier. Classic: they fight exactly as in the original game.",
        ),
    )
    .add(
        Setting::choice("gameplay.enemy_tactics", "Enemy tactics", &classic, "classic").help(
            "Classic: hostile creatures fight exactly as in the original game. Smart: they choose attack modes and powers the \
             way your companions do, and stop catching their own allies in area powers. Their grenades are kept. Warning: this \
             makes the game considerably harder.",
        ),
    )
    .add(
        Setting::switch(
            "gameplay.companion_healing_items",
            "Companions use healing items",
            true,
        )
        .help("Off keeps medpacs and repair kits for you."),
    )
    .add(
        Setting::switch(
            "gameplay.companion_buff_items",
            "Companions use buff items",
            true,
        )
        .help("Off keeps shields and stims for you."),
    )
}

/// What is played with. The page of the mods sets these too.
fn content(list: SettingsList) -> SettingsList {
    list.section("content", "Content")
        .add(
            Setting::switch("content.use_mods", "Play with mods", false).help(
                "On: a new game or a load uses the mod set you applied on the Mods page (when its assets are built). Off: the \
                 configured content. Mods change only at the main menu.",
            ),
        )
        // Not something to look for among the settings, but to be remembered.
        .section(super::HIDDEN, "")
        .add(Setting::switch(
            "hidden.mods_howto_open",
            "Mods page: how mods work panel",
            true,
        ))
}

fn minigames(list: SettingsList) -> SettingsList {
    list.section("minigames", "Minigames")
        .add(
            Setting::switch("minigames.stand_in", "Minigames: stand in (win)", false).help(
                "On: entering a swoop race or turret game wins it at once, through the game's own scripts, so the story goes \
                 on. Off: you play it.",
            ),
        )
        .add(
            Setting::choice(
                "minigames.aim_sensitivity",
                "Turret aim sensitivity",
                &[
                    ("0.05", "Low"),
                    ("0.1", "Normal"),
                    ("0.2", "High"),
                    ("0.35", "Highest"),
                ],
                "0.1",
            )
            .help("Degrees the turret turns for each pixel the mouse moves."),
        )
}

fn shown(list: SettingsList) -> SettingsList {
    list.section("display", "On the screen")
        .add(
            Setting::switch("display.evolving_menu", "Evolving menu backdrop", true).help(
                "On: the main menu shows the area of your latest save behind it. Off: the original's menu scene.",
            ),
        )
        .add(
            Setting::switch("display.enemy_hp_bars", "Show enemy health bars", true).help(
                "A small bar over a hostile creature that is hurt, in combat or under the cursor.",
            ),
        )
        .add(
            Setting::switch(
                "display.status_looks",
                "Show status effects on characters",
                true,
            )
            .help(
                "A glow on a creature that is poisoned (and other lasting conditions), for as long as it lasts. Needs the \
                 modern effects on.",
            ),
        )
        .add(
            Setting::switch(
                "display.party_effects",
                "Show effects under party portraits",
                true,
            )
            .help(
                "A row of small icons under each party member's frame for the effects on them that wear off (shields, poison, \
                 stuns, buffs), with the time or shield points left. Hover an icon for details.",
            ),
        )
        .add(
            Setting::choice(
                "display.startup_movies",
                "Startup movies",
                &[
                    ("first", "First launch only"),
                    ("every", "Every launch"),
                    ("never", "Never"),
                ],
                "first",
            )
            .help(
                "The studio logos that play before the main menu. A key or a click skips each one. Movies you have seen can \
                 be replayed from the Movies item.",
            ),
        )
}

/// What the engine offers beyond the Godot frontend.
fn comfort(list: SettingsList) -> SettingsList {
    let change = |tree: &mut Tree, _: &SettingValue| {
        let is_on = |name| tree.setting(name).is_on();
        tree.set_comfort(Comfort::new(
            is_on("comfort.less_motion"),
            is_on("comfort.fewer_flashes"),
        ));
    };
    list.section("comfort", "Comfort")
        .add(
            Setting::switch("comfort.less_motion", "Less motion", false)
                .help("The camera does not shake, and the interface does not slide.")
                .on_change(change),
        )
        .add(
            Setting::switch("comfort.fewer_flashes", "Fewer flashes", false)
                .help("Bright flashes over the whole picture are softened.")
                .on_change(change),
        )
}

fn controls(list: SettingsList) -> SettingsList {
    list.section("controls", "Controls")
        .add(
            Setting::choice(
                "controls.style",
                "Control system",
                &[("mouse_look", "Mouse look"), ("cursor", "Cursor")],
                "mouse_look",
            )
            .help(
                "Mouse look: the mouse turns the camera, the cursor is hidden and the left button acts on what the centre of \
                 the screen points at (it is outlined); Caps Lock shows the cursor while you need it. Cursor: a free cursor; \
                 click on things, hold the right button to turn the camera. F11 switches between them. A gamepad always aims \
                 with the screen centre.",
            ),
        )
        .add(
            hundred("controls.mouse_sensitivity", "Mouse sensitivity", 50.0).help(
                "How fast the mouse turns the camera in Mouse look. 50 is the default; every 25 doubles or halves it.",
            ),
        )
        .add(
            hundred("controls.stick_sensitivity", "Gamepad look speed", 50.0).help(
                "How fast a gamepad's right stick turns the camera. 50 is the default; every 25 doubles or halves it.",
            ),
        )
        .add(
            Setting::switch("controls.invert_look", "Invert vertical look", false)
                .help("Moving the mouse or the right stick up tilts the camera down."),
        )
        .add(
            Setting::switch("controls.show_reticle", "Show reticle", true).help(
                "On: a small dot marks the centre of the screen in Mouse look and with a gamepad. Off: no dot; what you aim \
                 at is still outlined and named.",
            ),
        )
}
