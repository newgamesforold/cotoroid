// SPDX-License-Identifier: GPL-3.0-or-later
//! The installed games: which there are, what is known of them, and which is played. All of it is
//! `cotoroid_frontend::setup_ctl`'s; this keeps it as a resource of the tree.

pub mod model;
pub mod words;
pub mod work;

use std::path::PathBuf;

use cotoroid_frontend::setup_ctl::{SetupCtl, SetupOptions};
use siloxide::prelude::*;

/// The controller of the setup. A resource of the tree, made when it is first needed.
#[derive(Debug)]
struct Setup(SetupCtl);

/// Do something with the setup.
pub fn with<R>(tree: &mut Tree, act: impl FnOnce(&mut SetupCtl) -> R) -> R {
    let options = super::options(tree);
    let mut setup = tree.remove_resource::<Setup>().unwrap_or_else(|| {
        let mut setup = SetupCtl::new(SetupOptions {
            layout_root: options.setup_root,
            force_first_run: options.first_run,
            project_dir: PathBuf::from("."),
            identities: None,
            patch_archives: cfg!(target_os = "linux") || options.patch_archives,
        });
        setup.use_config_file(options.config);
        Setup(setup)
    });
    let result = act(&mut setup.0);
    tree.insert_resource(setup);
    result
}

/// Which game a profile is of, as the setup calls it: `k1` or `k2`.
#[must_use]
pub fn game_of(profile: &str) -> &'static str {
    cotoroid_resources::ProfileId::parse(profile).map_or("", |profile| profile.game().as_str())
}

/// The other game that can be played too.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Other {
    /// What the setup calls it.
    pub game: String,
    pub title: String,
}

/// The other game, if it is installed as well: the one that is not being shown.
pub fn other_game(tree: &mut Tree) -> Option<Other> {
    let shown = game_of(&super::options(tree).profile);
    let found = with(tree, |setup| setup.game_switch());
    not_shown(|key| found.get(key)?.as_str(), shown)
        .filter(|_| found.get("available").and_then(|one| one.as_bool()) == Some(true))
}

/// Which of the two games that the setup names is not the one shown. The setup goes by the configuration file, and a
/// profile that was asked for may be of the other game.
fn not_shown<'a>(text: impl Fn(&str) -> Option<&'a str>, shown: &str) -> Option<Other> {
    let (game, title) = if text("other") == Some(shown) {
        ("current", "current_title")
    } else {
        ("other", "other_title")
    };
    Some(Other {
        game: text(game)?.to_owned(),
        title: text(title)?.to_owned(),
    })
}

#[cfg(test)]
mod other_game_tests {
    use super::*;

    #[test]
    fn switching_names_the_game_that_is_not_shown() {
        // The configuration file says KotOR I.
        let text = |key: &str| match key {
            "current" => Some("k1"),
            "current_title" => Some("KotOR"),
            "other" => Some("k2"),
            "other_title" => Some("KotOR II"),
            _ => None,
        };
        let named = |shown| not_shown(text, shown).map(|other| other.title);
        assert_eq!(named("k1").as_deref(), Some("KotOR II"));
        assert_eq!(named("k2").as_deref(), Some("KotOR"));
        // Nothing was asked for.
        assert_eq!(named("").as_deref(), Some("KotOR II"));
    }
}
