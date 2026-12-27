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

/// The other game, if it is installed as well.
pub fn other_game(tree: &mut Tree) -> Option<Other> {
    let found = with(tree, |setup| setup.game_switch());
    let text = |key: &str| found.get(key)?.as_str().map(str::to_owned);
    found.get("available")?.as_bool()?.then_some(())?;
    Some(Other {
        game: text("other")?,
        title: text("other_title")?,
    })
}
