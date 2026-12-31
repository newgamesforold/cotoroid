// SPDX-License-Identifier: GPL-3.0-or-later
//! What the setup says to the player. The texts and when each is said are those of `frontends/godot/scripts/first_run.gd`.

use super::model::{
    Candidate, ImportReport, InstalledPatch, OriginalSave, Override, Patch, Patched, Patches,
};
use crate::ui::theme::COLORS;
use siloxide::canvas::Color;

/// Something to say, and in which colour.
pub type Line = (String, Color);

/// How many saves that could not be brought over are named.
const FAILURES: usize = 8;

fn plural<'a>(count: usize, one: &'a str, many: &'a str) -> &'a str {
    if count == 1 { one } else { many }
}

/// How much that is: "1.5 GB", "320 MB".
#[must_use]
pub fn bytes(count: u64) -> String {
    let of = |unit: u32| count as f64 / f64::from(1_u32 << unit);
    if count >= 1 << 30 {
        format!("{:.1} GB", of(30))
    } else if count >= 1 << 20 {
        format!("{:.0} MB", of(20))
    } else {
        format!("{:.0} KB", of(10).round().max(1.0))
    }
}

/// How long somebody has played: "12 h 05 min", "40 min".
#[must_use]
pub fn played(seconds: u64) -> String {
    let minutes = seconds / 60;
    if minutes < 60 {
        format!("{minutes} min")
    } else {
        format!("{} h {:02} min", minutes / 60, minutes % 60)
    }
}

fn k1cp(patch: &Patched) -> String {
    match patch.state.as_str() {
        "found" => {
            let version = patch.version.as_deref().unwrap_or_default();
            let hotfix = patch.hotfix.as_ref();
            let hotfix = hotfix.map_or_else(String::new, |hotfix| format!(" + hotfix {hotfix}"));
            format!("K1CP {version}{hotfix}")
        }
        "unknown_version" => "K1CP (unknown version)".to_owned(),
        _ => "no K1CP".to_owned(),
    }
}

/// The patch of an installed game, and where it is from.
#[must_use]
pub fn installed_patch(patch: &InstalledPatch) -> String {
    let from = match patch.via.as_deref() {
        Some("game_folder") => " (in the game folder)",
        Some("mod_manager") => " (through Cotoroid's mod list)",
        _ => "",
    };
    let found = k1cp(&Patched {
        state: "found".to_owned(),
        version: patch.version.clone(),
        hotfix: patch.hotfix.clone(),
    });
    match patch.state.as_str() {
        "found" => found + from,
        "older" => {
            let latest = patch.latest.as_deref().unwrap_or("the newest");
            format!("{found}{from}, older than {latest}")
        }
        "applied" => {
            let version = patch.version.as_deref().unwrap_or_default();
            format!("{}{from}", format!("K1CP {version}").trim())
        }
        "unknown_version" => format!("K1CP, unknown version{from}"),
        _ => "Not applied".to_owned(),
    }
}

/// A folder with a game in a line: edition, language, patches and how it was found.
#[must_use]
pub fn candidate(candidate: &Candidate, is_second: bool) -> String {
    let mut parts = Vec::new();
    if let Some(identity) = &candidate.identity {
        let edition = identity.edition.as_deref();
        parts.push(edition.unwrap_or("Unknown edition").to_owned());
        parts.extend(identity.language.clone());
        if is_second {
            parts.extend(candidate.patches.clone());
        } else {
            parts.push(k1cp(&identity.k1cp));
        }
    } else {
        let why = candidate.check.error.as_deref();
        parts.push(why.unwrap_or("Not a usable install").to_owned());
    }
    parts.push(candidate.found_by_text.clone());
    parts.join(" | ")
}

/// How many of the missing patches the player installs, rather than Cotoroid.
#[must_use]
pub fn by_hand(patches: &Patches) -> usize {
    let missing = patches.all().filter(|patch| !patch.is_in());
    missing.filter(|patch| !patch.by_download).count()
}

/// That every patch is there. Nothing as long as there is something to do.
#[must_use]
pub fn patches_are_in(patches: &Patches) -> String {
    let titles: Vec<&str> = patches.all().map(|patch| patch.title.as_str()).collect();
    match titles.as_slice() {
        _ if patches.missing > 0 || patches.blocked => String::new(),
        [] => String::new(),
        [only] => format!("{only} is installed"),
        [others @ .., last] => format!("{} and {last} are installed", others.join(", ")),
    }
}

#[must_use]
pub fn about_patches(patches: &Patches) -> String {
    if !patches_are_in(patches).is_empty() {
        let is_ours = patches.all().any(|patch| patch.by_cotoroid);
        return if is_ours {
            "Cotoroid is made to be played with the community patches, and they are in. There is nothing left to do: choose \
             Continue."
        } else {
            "Cotoroid is made to be played with the community patches, and your game already has them. You have nothing to \
             install: choose Continue."
        }
        .to_owned();
    }
    let about = if patches.missing > by_hand(patches) {
        "Cotoroid is made to be played with the community patches."
    } else {
        "Cotoroid is made to be played with the community patches. Each one is installed with its own installer into your \
         game folder, so the original game gets it too."
    };
    if patches.missing == 0 {
        return about.to_owned();
    }
    let which = plural(patches.missing, "the missing one", "the missing ones");
    format!(
        "{about} Install {which} now, before Cotoroid prepares its game data: installing one later means preparing that \
         again."
    )
}

/// How to add the patches that Cotoroid applies itself.
#[must_use]
pub fn downloads(patches: &Patches) -> String {
    let missing = patches
        .all()
        .filter(|patch| patch.by_download && !patch.is_in());
    let missing: Vec<&Patch> = missing.collect();
    let titles: Vec<&str> = missing.iter().map(|patch| patch.title.as_str()).collect();
    let which = match titles.as_slice() {
        [only] => format!("\"Get {only}\""),
        _ => "\"Get\" beside each".to_owned(),
    };
    let mut text = format!(
        "{}: choose {which} and download it from the page that opens, then choose \"Add the download\" and pick the file. \
         If its page lists a hotfix, add that too. Cotoroid applies it to its own copy and leaves your game folder as it \
         is.",
        titles.join(" and ")
    );
    if missing.iter().any(|patch| patch.state == "waiting") {
        text += " K2CP can be added once TSLRCM is in.";
    }
    text
}

/// What there is to be said below the patches.
#[must_use]
pub fn patches_to_do(patches: &Patches) -> Vec<Line> {
    let mut lines = Vec::new();
    let (missing, by_hand) = (patches.missing, by_hand(patches));
    if missing > 0 {
        if missing > by_hand {
            lines.push((downloads(patches), COLORS.text_2));
        }
        if by_hand > 0 && patches.games.iter().any(|game| game.wine) {
            let text = "TSLRCM: choose \"Get TSLRCM\" and download its installer from the page that opens. It is a Windows \
                        program: run it with Wine or Protontricks. When it asks where to install, paste the KotOR II folder \
                        shown; \"Copy KotOR path\" copies it the way Windows programs write it. Cotoroid notices it by \
                        itself; \"I have installed it\" looks at once. A copy from the Steam Workshop is not used.";
            lines.push((text.to_owned(), COLORS.text_2));
        } else if by_hand > 0 {
            let begin = if missing > by_hand {
                "For the others, choose \"Get\" beside the patch"
            } else {
                "Choose \"Get\" beside a patch"
            };
            let text = format!(
                "{begin}, download it and run its installer on the folder shown. Cotoroid notices it by itself; \"I have \
                 installed it\" looks at once."
            );
            lines.push((text, COLORS.text_2));
        }
        let text = format!(
            "You can go on without {}. Installing {} later means preparing the game data again.",
            plural(missing, "it", "them"),
            plural(missing, "it", "one")
        );
        lines.push((text, COLORS.worse));
    }
    if patches.blocked {
        let text =
            "Run the patch's installer again on that folder to fix it, then Cotoroid goes on.";
        lines.push((text.to_owned(), COLORS.worse));
    }
    lines
}

/// How a patch is: "installed (1.8.6)", "not installed".
#[must_use]
pub fn patch(patch: &Patch) -> String {
    let version = patch.version.as_ref();
    let version = version.map_or_else(String::new, |version| format!(" ({version})"));
    match patch.state.as_str() {
        "installed" if patch.by_cotoroid => format!("applied by Cotoroid{version}"),
        "installed" => format!("installed{version}"),
        "unknown_version" => "installed (a version Cotoroid does not know)".to_owned(),
        "waiting" => "not installed (install TSLRCM first)".to_owned(),
        _ => "not installed".to_owned(),
    }
}

/// How many files the game's folder brings along.
#[must_use]
pub fn files_in_use(used: u64) -> String {
    let (files, are) = if used == 1 {
        ("file", "is")
    } else {
        ("files", "are")
    };
    format!("{used} {files} from your patches and mods {are} in use in Cotoroid")
}

/// Where those files are from.
#[must_use]
pub fn files_from(patches: &Patches) -> String {
    let first = patches.games.iter().filter(|game| game.game == "k1");
    let own = first
        .flat_map(|game| &game.patches)
        .filter(|patch| patch.is_in() && !patch.by_cotoroid)
        .map(|patch| patch.title.as_str());
    let titles: Vec<&str> = own.collect();
    if titles.is_empty() {
        "From the mods you have added.".to_owned()
    } else {
        format!("From {} and any mods you have added.", titles.join(" and "))
    }
}

/// The same in a few words, for the summary.
#[must_use]
pub fn files(files: &Override) -> String {
    if files.is_empty() {
        return "None".to_owned();
    }
    let what = if files.used == 1 { "file" } else { "files" };
    let mut text = format!("{} {what} in use", files.used);
    if files.skipped() > 0 {
        text += &format!(", {} skipped", files.skipped());
    }
    text
}

/// What was found of the original game's saves.
#[must_use]
pub fn saves_found(saves: &[OriginalSave]) -> String {
    let can_be = saves.iter().filter(|save| save.can_be_imported()).count();
    let done = saves.iter().filter(|save| save.readable && save.imported);
    let bad = saves.iter().filter(|save| !save.readable).count();
    let mut parts = vec![format!("{can_be} can be imported")];
    match done.count() {
        0 => {}
        done => parts.push(format!("{done} already imported")),
    }
    if bad > 0 {
        parts.push(format!("{bad} cannot be read"));
    }
    let what = plural(saves.len(), "save", "saves");
    format!("{} {what} found: {}.", saves.len(), parts.join(", "))
}

/// The same for the summary.
#[must_use]
pub fn saves_imported(saves: &[OriginalSave]) -> String {
    let imported = saves.iter().filter(|save| save.imported).count();
    match saves.len() {
        0 => "None found".to_owned(),
        all => format!("{imported} of {all} imported"),
    }
}

/// What came of bringing saves over: how many it was, and then what went wrong.
#[must_use]
pub fn after_import(state: &str, message: &str, report: &ImportReport) -> Vec<Line> {
    let mut lines = Vec::new();
    let imported = report.imported.len();
    if state == "failed" {
        let text = if message.is_empty() {
            "The import failed."
        } else {
            message
        };
        lines.push((text.to_owned(), COLORS.worse));
    } else if state == "cancelled" {
        lines.push((
            format!("Cancelled after {imported} imported."),
            COLORS.text_2,
        ));
    } else if imported > 0 {
        let what = plural(imported, "save", "saves");
        lines.push((
            format!("Imported {imported} {what} into Load Game."),
            COLORS.better,
        ));
    }
    let failed = report.failed.iter().take(FAILURES);
    lines.extend(failed.map(|save| (format!("{}: {}", save.name, save.reason), COLORS.worse)));
    if report.failed.len() > FAILURES {
        let more = report.failed.len() - FAILURES;
        lines.push((
            format!("...and {more} more could not be imported."),
            COLORS.worse,
        ));
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::super::model::{Check, Identity, NotImported, PatchedGame};
    use super::*;

    fn found(title: &str, state: &str, by_download: bool) -> Patch {
        Patch {
            title: title.to_owned(),
            state: state.to_owned(),
            by_download,
            ..Patch::default()
        }
    }

    fn patches(all: Vec<Patch>) -> Patches {
        Patches {
            missing: all.iter().filter(|patch| !patch.is_in()).count(),
            games: vec![PatchedGame {
                game: "k1".to_owned(),
                patches: all,
                ..PatchedGame::default()
            }],
            blocked: false,
        }
    }

    #[test]
    fn a_folder_is_described_in_a_line() {
        let mut game = Candidate {
            found_by_text: "Steam".to_owned(),
            check: Check {
                ok: false,
                error: Some("no chitin.key".to_owned()),
            },
            ..Candidate::default()
        };
        assert_eq!(candidate(&game, false), "no chitin.key | Steam");
        game.identity = Some(Identity {
            language: Some("English".to_owned()),
            k1cp: Patched {
                state: "found".to_owned(),
                version: Some("1.10.0".to_owned()),
                hotfix: Some("2".to_owned()),
            },
            ..Identity::default()
        });
        let text = "Unknown edition | English | K1CP 1.10.0 + hotfix 2 | Steam";
        assert_eq!(candidate(&game, false), text);
    }

    #[test]
    fn a_patch_says_where_it_is_from() {
        let mut patch = InstalledPatch {
            state: "older".to_owned(),
            version: Some("1.9".to_owned()),
            via: Some("mod_manager".to_owned()),
            latest: Some("1.10".to_owned()),
            ..InstalledPatch::default()
        };
        let text = "K1CP 1.9 (through Cotoroid's mod list), older than 1.10";
        assert_eq!(installed_patch(&patch), text);
        patch.state = "missing".to_owned();
        assert_eq!(installed_patch(&patch), "Not applied");
    }

    #[test]
    fn what_is_to_be_done_with_patches_depends_on_who_installs_them() {
        let all_in = patches(vec![
            found("K1CP", "installed", true),
            found("TSLRCM", "installed", false),
            found("K2CP", "unknown_version", false),
        ]);
        let text = "K1CP, TSLRCM and K2CP are installed";
        assert_eq!(patches_are_in(&all_in), text);
        assert!(about_patches(&all_in).contains("already has them"));
        assert!(patches_to_do(&all_in).is_empty());

        let ours = patches(vec![found("K1CP", "missing", true)]);
        assert_eq!(patches_are_in(&ours), "");
        assert_eq!(by_hand(&ours), 0);
        let lines = patches_to_do(&ours);
        assert!(lines[0].0.starts_with("K1CP: choose \"Get K1CP\""));
        assert!(lines[1].0.starts_with("You can go on without it."));

        let theirs = patches(vec![found("K1CP", "missing", false)]);
        assert!(patches_to_do(&theirs)[0].0.starts_with("Choose \"Get\""));
        assert_eq!(files_from(&theirs), "From the mods you have added.");
        let text = "From K1CP and TSLRCM and K2CP and any mods you have added.";
        assert_eq!(files_from(&all_in), text);
    }

    #[test]
    fn an_import_says_what_went_wrong() {
        let report = ImportReport {
            imported: vec![serde_json::Value::Null],
            failed: (0..10)
                .map(|at| NotImported {
                    name: format!("save {at}"),
                    reason: "no area".to_owned(),
                })
                .collect(),
        };
        let lines = after_import("done", "", &report);
        assert_eq!(lines.len(), 1 + FAILURES + 1);
        assert_eq!(lines[0].0, "Imported 1 save into Load Game.");
        assert_eq!(lines[9].0, "...and 2 more could not be imported.");
        assert_eq!(
            after_import("failed", "", &report)[0].0,
            "The import failed."
        );
    }

    #[test]
    fn sizes_and_times_are_easy_to_read() {
        assert_eq!(bytes(3 << 29), "1.5 GB");
        assert_eq!(bytes(320 << 20), "320 MB");
        assert_eq!(bytes(10), "1 KB");
        assert_eq!(played(12 * 3600 + 300), "12 h 05 min");
        assert_eq!(played(2400), "40 min");
    }
}
