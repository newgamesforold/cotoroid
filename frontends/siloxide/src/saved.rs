// SPDX-License-Identifier: GPL-3.0-or-later
//! The saves as the player sees them: what each is called, where and when it was made, and which of them belong to one
//! run. The rules are those of `frontends/godot/scripts/save_load.gd`.

use cotoroid_frontend::session_save::{AreaNames, SaveListing, is_autosave_name};
use jiff::Timestamp;
use jiff::tz::TimeZone;
use siloxide::ui::{Rating, Search};

/// What saves outside of any run are under.
const UNSORTED: &str = "Unsorted";
const BETWEEN: &str = "  ·  ";

/// A save in a list.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Saved {
    pub name: String,
    /// What to pass on to load it.
    pub file: String,
    /// The run it belongs to, or nothing.
    pub run: String,
    /// The area it was made in, if its name is known.
    pub place: Option<String>,
    /// The module it was made in.
    pub module: String,
    /// Seconds since 1970, or 0 if that is not known.
    pub modified: u64,
    pub played: Option<u64>,
    pub who: String,
    pub class: String,
    pub level: i32,
    /// Why this program cannot load it, or nothing.
    pub refusal: String,
    pub is_unreadable: bool,
    /// Whether it is the one that the present game last loaded or wrote.
    pub is_current: bool,
}

/// One playthrough and its saves.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Run {
    /// The name of its folder. Nothing for the saves that belong to no run.
    pub folder: String,
    pub saves: Vec<Saved>,
}

impl Saved {
    /// What a listing says, with the names from the content if it can be read.
    #[must_use]
    pub fn of(listing: SaveListing, names: Option<&mut AreaNames>) -> Self {
        let header = listing.header.as_ref();
        let character = header.and_then(|header| header.character.as_ref());
        let (mut place, mut class) = (None, String::new());
        if let (Some(names), Some(header)) = (names, header) {
            place = names.name(&header.module, &header.area);
            class = character
                .map(|character| names.class_text(&character.classes))
                .unwrap_or_default();
        }
        Self {
            place,
            played: header.and_then(|header| header.play_seconds),
            who: character
                .map(|character| character.name.clone())
                .unwrap_or_default(),
            class,
            level: character.map_or(0, |character| {
                character
                    .classes
                    .iter()
                    .map(|class| i32::from(class.level))
                    .sum()
            }),
            module: header
                .map(|header| header.module.clone())
                .unwrap_or_default(),
            name: listing.name,
            file: listing.file,
            run: listing.run,
            modified: listing.modified,
            refusal: listing.refusal,
            is_unreadable: listing.unreadable,
            is_current: false,
        }
    }

    #[must_use]
    pub fn can_load(&self) -> bool {
        self.refusal.is_empty()
    }

    #[must_use]
    pub fn is_autosave(&self) -> bool {
        is_autosave_name(&self.name)
    }

    /// Where it was made, in the player's words.
    #[must_use]
    pub fn place(&self) -> &str {
        if self.is_unreadable {
            "(unreadable)"
        } else {
            self.place.as_deref().unwrap_or("Unknown area")
        }
    }

    /// The second line in a list: the place, the time, and how long the game had gone on.
    #[must_use]
    pub fn details(&self) -> String {
        let mut text = format!("{}{BETWEEN}{}", self.place(), when(self.modified));
        if let Some(seconds) = self.played {
            text += &format!("{BETWEEN}{}", played(seconds));
        }
        text
    }

    /// Whose it is, where, and when if there is room for that. The save's own name is only said if it is in no run.
    #[must_use]
    pub fn in_short(&self, says_when: bool) -> String {
        if self.is_unreadable {
            return self.describe();
        }
        let whose = if self.run.is_empty() {
            &self.name
        } else {
            &self.run
        };
        let when = when(self.modified);
        let parts = [whose, self.place(), &when];
        parts[..if says_when { 3 } else { 2 }].join(BETWEEN)
    }

    /// Everything about it in a line.
    #[must_use]
    pub fn describe(&self) -> String {
        if self.is_unreadable {
            return format!("{}  (unreadable)", self.name);
        }
        let mut parts = vec![self.name.as_str(), &self.run, self.place()];
        let when = when(self.modified);
        parts.push(&when);
        parts.retain(|part| !part.is_empty());
        parts.join("  |  ")
    }

    /// How well it fits to a search, if every word is somewhere in its name, its place or its time.
    #[must_use]
    pub fn rate(&self, search: &Search) -> Option<Rating> {
        search.rate(&[&self.name, self.place(), &when(self.modified)])
    }
}

/// A time to the minute, where the player is.
#[must_use]
pub fn when(seconds: u64) -> String {
    let time = i64::try_from(seconds)
        .ok()
        .filter(|seconds| *seconds > 0)
        .and_then(|seconds| Timestamp::from_second(seconds).ok());
    time.map_or_else(
        || "time unknown".to_owned(),
        |time| {
            let here = time.to_zoned_datetime(TimeZone::system());
            here.strftime("%Y-%m-%d %H:%M").to_string()
        },
    )
}

/// How long a game had gone on.
#[must_use]
pub fn played(seconds: u64) -> String {
    format!("{} h {:02} min", seconds / 3600, seconds % 3600 / 60)
}

/// The runs of saves that are in order, the newest first. What belongs to none is the last.
#[must_use]
pub fn runs(saves: &[Saved]) -> Vec<Run> {
    let mut runs: Vec<Run> = Vec::new();
    for save in saves {
        match runs.iter_mut().find(|run| run.folder == save.run) {
            Some(run) => run.saves.push(save.clone()),
            None => runs.push(Run {
                folder: save.run.clone(),
                saves: vec![save.clone()],
            }),
        }
    }
    // This keeps the order of the others.
    runs.sort_by_key(|run| run.folder.is_empty());
    runs
}

impl Run {
    #[must_use]
    pub fn title(&self) -> &str {
        if self.folder.is_empty() {
            UNSORTED
        } else {
            &self.folder
        }
    }

    /// What to call it over its saves.
    #[must_use]
    pub fn heading(&self) -> String {
        if self.folder.is_empty() {
            "Unsorted saves".to_owned()
        } else {
            format!("Run '{}'", self.folder)
        }
    }

    /// Whose run it is and how far they have come. What is not known is left out.
    #[must_use]
    pub fn details(&self) -> String {
        let mut parts = Vec::new();
        if let Some(newest) = self.saves.first() {
            if newest.who != self.title() {
                parts.push(newest.who.clone());
            }
            parts.push(match (newest.class.as_str(), newest.level) {
                (class, 1..) if !class.is_empty() => format!("{class}, level {}", newest.level),
                ("", 1..) => format!("Level {}", newest.level),
                (class, _) => class.to_owned(),
            });
            parts.push(newest.place.clone().unwrap_or_default());
            if newest.modified > 0 {
                parts.push(when(newest.modified));
            }
        }
        parts.push(count(self.saves.len()));
        parts.retain(|part| !part.is_empty());
        parts.join(BETWEEN)
    }
}

/// So many saves, in words.
#[must_use]
pub fn count(saves: usize) -> String {
    if saves == 1 {
        "1 save".to_owned()
    } else {
        format!("{saves} saves")
    }
}

/// The newest save that can be loaded, of one run or with `None` of all.
#[must_use]
pub fn newest<'a>(saves: &'a [Saved], run: Option<&str>) -> Option<&'a Saved> {
    saves
        .iter()
        .find(|save| save.can_load() && run.is_none_or(|run| save.run == run))
}

/// The save to go back to when a game is over: the one that it last loaded or wrote, even if there are newer ones. If that
/// is gone or cannot be loaded, the newest.
#[must_use]
pub fn last_used<'a>(saves: &'a [Saved], run: Option<&str>) -> Option<&'a Saved> {
    saves
        .iter()
        .find(|save| save.is_current && save.can_load() && run.is_none_or(|run| save.run == run))
        .or_else(|| newest(saves, run))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn save(name: &str, run: &str, modified: u64) -> Saved {
        Saved {
            name: name.to_owned(),
            file: format!("{run}/{name}.cotsav"),
            run: run.to_owned(),
            place: Some("Undercity".to_owned()),
            modified,
            who: "Ada".to_owned(),
            class: "Scout / Jedi Guardian".to_owned(),
            level: 9,
            ..Saved::default()
        }
    }

    #[test]
    fn runs_are_in_the_order_of_their_newest_save() {
        let saves = [
            save("d", "", 400),
            save("c", "Ada", 300),
            save("b", "Bo", 200),
            save("a", "Ada", 100),
        ];
        let runs = runs(&saves);
        let titles: Vec<_> = runs.iter().map(Run::title).collect();
        assert_eq!(titles, ["Ada", "Bo", UNSORTED]);
        assert_eq!(runs[0].saves.len(), 2);
        assert!(
            runs[0]
                .details()
                .starts_with("Scout / Jedi Guardian, level 9  ·  Undercity  ·  1970-01-01")
        );
        assert!(runs[0].details().ends_with("2 saves"));
        assert!(runs[1].details().starts_with("Ada  ·  "));
        assert!(runs[1].details().ends_with("1 save"));
    }

    #[test]
    fn a_save_is_found_by_any_of_its_words() {
        let save = save("before the duel", "Ada", 100);
        let fits = |typed: &str| save.rate(&Search::new(typed)).is_some();
        assert!(fits("DUEL under"));
        assert!(fits("1970-01-01"));
        assert!(fits(""));
        assert!(fits("dule"), "a typing error");
        assert!(!fits("duel upper"));
        assert!(!fits("1971"), "another number is no typing error");
    }

    #[test]
    fn the_newest_save_that_can_be_loaded_is_found() {
        let mut saves = [save("b", "Bo", 200), save("a", "Ada", 100)];
        saves[0].refusal = "too new".to_owned();
        assert_eq!(newest(&saves, None).map(|save| &*save.name), Some("a"));
        assert_eq!(newest(&saves, Some("Bo")), None);
        assert_eq!(played(7500), "2 h 05 min");
        assert_eq!(when(0), "time unknown");
    }

    #[test]
    fn a_save_that_was_loaded_comes_before_a_newer_one() {
        let mut saves = [
            save("c", "Bo", 300),
            save("b", "Ada", 200),
            save("a", "Ada", 100),
        ];
        let name = |saves: &[Saved]| last_used(saves, Some("Ada")).map(|save| save.name.clone());
        assert_eq!(name(&saves).as_deref(), Some("b"));
        saves[2].is_current = true;
        assert_eq!(name(&saves).as_deref(), Some("a"));
        saves[2].refusal = "too new".to_owned();
        assert_eq!(name(&saves).as_deref(), Some("b"));
    }
}
