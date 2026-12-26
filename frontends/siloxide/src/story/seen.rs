// SPDX-License-Identifier: GPL-3.0-or-later
//! Which films the player has seen, in a file of its own beside the saves. The title offers them again, and plays those from
//! before the title only as often as the player wants. The rules are those of `frontends/godot/scripts/movies_seen.gd`.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use siloxide::prelude::*;

use crate::saving;

/// Its name.
pub const FILE: &str = "movies.json";

/// The films of one game.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct Films {
    /// Those from before the title have been shown at least once.
    startup_seen: bool,
    /// In lower case, in order, each once.
    seen: Vec<String>,
}

/// What has been seen, by game. A resource of the tree.
#[derive(Debug, Clone, Default)]
pub struct Seen {
    /// Where it is kept, or nowhere.
    file: Option<PathBuf>,
    games: BTreeMap<String, Films>,
    /// Those from before the title have been offered since the program started.
    pub startup_ran: bool,
}

/// When the films from before the title are shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Startup {
    /// Until they have been seen once.
    #[default]
    First,
    Every,
    Never,
}

impl Startup {
    /// What the setting `display/startup_movies` stands for.
    #[must_use]
    pub fn from_setting(value: &str) -> Self {
        match value {
            "every" => Self::Every,
            "never" => Self::Never,
            _ => Self::First,
        }
    }
}

/// Read what has been seen, unless that has been done. It is beside the saves, because it is about the player and not about
/// a game.
pub fn open(tree: &mut Tree) {
    if tree.resource::<Seen>().is_none() {
        let seen = saving::place(tree).map_or_else(
            |_| Seen::default(),
            |config| Seen::open(&config.cotoroid_saves.join(FILE)),
        );
        tree.insert_resource(seen);
    }
}

impl Seen {
    /// What the file says. One that is missing or broken means that nothing has been seen.
    #[must_use]
    pub fn open(file: &Path) -> Self {
        let games = match fs::read(file) {
            Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|error| {
                log::warn!("{} cannot be read: {error}", file.display());
                BTreeMap::new()
            }),
            Err(_) => BTreeMap::new(),
        };
        let mut seen = Self {
            file: Some(file.to_owned()),
            games,
            startup_ran: false,
        };
        for films in seen.games.values_mut() {
            let names = std::mem::take(&mut films.seen);
            for name in names {
                insert(films, &name);
            }
        }
        seen
    }

    /// The films of a game that have been seen, in order.
    #[must_use]
    pub fn list(&self, game: &str) -> &[String] {
        self.games.get(game).map_or(&[], |films| &films.seen)
    }

    /// A film was shown to its end, or the player had enough of it.
    pub fn add(&mut self, game: &str, name: &str) {
        if insert(self.games.entry(game.to_owned()).or_default(), name) {
            self.save();
        }
    }

    /// The films from before the title have been shown.
    pub fn add_startup(&mut self, game: &str) {
        self.startup_ran = true;
        let films = self.games.entry(game.to_owned()).or_default();
        if !films.startup_seen {
            films.startup_seen = true;
            self.save();
        }
    }

    /// Whether the films from before the title are to be shown now.
    #[must_use]
    pub fn wants_startup(&self, game: &str, when: Startup) -> bool {
        let was_seen = self.games.get(game).is_some_and(|films| films.startup_seen);
        !self.startup_ran
            && match when {
                Startup::Every => true,
                Startup::Never => false,
                Startup::First => !was_seen,
            }
    }

    fn save(&self) {
        let Some(file) = &self.file else { return };
        let written = serde_json::to_vec_pretty(&self.games)
            .map_err(|error| error.to_string())
            .and_then(|bytes| {
                if let Some(folder) = file.parent() {
                    fs::create_dir_all(folder).map_err(|error| error.to_string())?;
                }
                fs::write(file, bytes).map_err(|error| error.to_string())
            });
        if let Err(error) = written {
            log::warn!("{} cannot be written: {error}", file.display());
        }
    }
}

/// Add a film where it belongs. Returns whether it is new.
fn insert(films: &mut Films, name: &str) -> bool {
    let name = name.trim().to_ascii_lowercase();
    if name.is_empty() {
        return false;
    }
    match films.seen.binary_search(&name) {
        Ok(_) => false,
        Err(place) => {
            films.seen.insert(place, name);
            true
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn films_are_remembered_for_each_game() -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let file = folder.path().join("deep/movies.json");
        let mut seen = Seen::open(&file);
        for name in ["Zeta", " alpha ", "zeta", ""] {
            seen.add("k1", name);
        }
        seen.add("k2", "beta");
        seen.add_startup("k1");
        let mut again = Seen::open(&file);
        assert_eq!(again.list("k1"), ["alpha", "zeta"]);
        assert_eq!(again.list("k2"), ["beta"]);
        assert!(!again.wants_startup("k1", Startup::First));
        assert!(again.wants_startup("k2", Startup::First));
        assert!(again.wants_startup("k1", Startup::Every));
        assert!(!again.wants_startup("k2", Startup::Never));
        again.startup_ran = true;
        assert!(!again.wants_startup("k1", Startup::Every), "once a run");
        fs::write(&file, "{")?;
        assert!(Seen::open(&file).list("k1").is_empty());
        Ok(())
    }
}
