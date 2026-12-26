// SPDX-License-Identifier: GPL-3.0-or-later
//! What the title takes from each game's content, by name. The names are those of
//! `frontends/godot/scripts/game_assets.gd`; what is not there is left out.

use siloxide::prelude::*;

/// What the title of a game is made of.
#[derive(Debug)]
pub struct Game {
    pub title: &'static str,
    pub music: &'static str,
    pub logo: &'static str,
    /// The films before the title.
    pub films: &'static [&'static str],
    /// The scenes behind the menu. How the story went in the last save decides between them.
    pub scenes: &'static [&'static str],
    /// Parts of them that are not shown.
    pub hidden: &'static [&'static str],
    /// Whether there are views of its places for behind the menu.
    pub has_places: bool,
    pub accent: Color,
    pub text: Color,
}

static FIRST: Game = Game {
    title: "Knights of the Old Republic",
    music: "mus_theme_cult",
    logo: "logo_sw_02",
    films: &["legal", "biologo", "leclogo"],
    scenes: &["mainmenu"],
    has_places: true,
    hidden: &[],
    accent: Color::rgb(102, 219, 255),
    text: Color::rgb(128, 163, 194),
};

static SECOND: Game = Game {
    title: "Knights of the Old Republic II",
    music: "mus_sion",
    logo: "kotor2logo",
    films: &["legal", "obsidianent", "leclogo"],
    scenes: &[
        "mainmenu01",
        "mainmenu02",
        "mainmenu03",
        "mainmenu04",
        "mainmenu05",
    ],
    has_places: false,
    hidden: &["plane01"],
    accent: Color::rgb(41, 204, 158),
    text: Color::rgb(107, 199, 173),
};

/// The game that a profile such as `k1-vanilla` belongs to. Without a profile it is the first.
#[must_use]
pub fn of_profile(profile: &str) -> &'static Game {
    if profile.starts_with("k2") {
        &SECOND
    } else {
        &FIRST
    }
}

impl Game {
    /// The scene for what the last save says about the story.
    #[must_use]
    pub fn scene(&self, story: Option<i32>) -> &'static str {
        let chosen = story.and_then(|value| usize::try_from(value).ok());
        chosen
            .and_then(|place| self.scenes.get(place))
            .unwrap_or(&self.scenes[0])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_story_decides_the_scene() {
        let second = of_profile("k2-patched");
        assert_eq!(second.scene(Some(2)), "mainmenu03");
        assert_eq!(second.scene(Some(9)), "mainmenu01");
        assert_eq!(second.scene(Some(-1)), "mainmenu01");
        assert_eq!(of_profile("").scene(None), "mainmenu");
    }
}
