// SPDX-License-Identifier: GPL-3.0-or-later
//! What a report says and which files belong to it. How it is put together is `cotoroid_frontend::issue_report`'s to say; what
//! the game knows of itself and of the computer comes from here.

use std::path::{Path, PathBuf};

use cotoroid_core::world_save::migrate::SAVE_SCHEMA_VERSION;
use cotoroid_frontend::issue_report::{self as reports, Words};
use cotoroid_frontend::play_clock::unix_seconds_now;
use cotoroid_frontend::session::SessionError;
use cotoroid_resources::{ProfileId, ResolvedConfig};
use siloxide::app::{Folders, encode_png};
use siloxide::gpu::{Gpu, Image};
use siloxide::prelude::*;

use crate::play::Play;
use crate::saving;

/// The file that this run of the program writes its log to. A resource of the tree, if there is one.
#[derive(Debug)]
pub struct LogFile(pub PathBuf);

/// A report that was made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Made {
    pub id: String,
    /// The page for issues, filled in.
    pub url: String,
    /// What happened did not fit into the address whole.
    pub is_cut: bool,
    /// Everything as one text.
    pub body: String,
    pub details: String,
    /// One of the files that were written, next to the others.
    pub files: Option<PathBuf>,
}

fn failed(error: impl std::fmt::Display) -> SessionError {
    SessionError(error.to_string())
}

/// Make a report. Files are only written if there are any besides the text.
pub fn make(
    tree: &mut Tree,
    words: &Words,
    with_save: bool,
    picture: Option<&Image>,
) -> Result<Made, SessionError> {
    let nobody = || failed("no game is being played");
    let id = reports::stamp(unix_seconds_now().unwrap_or_default());
    let mut lines = tree.resource::<Play>().map(of_game).ok_or_else(nobody)?;
    lines.extend(of_computer(tree));
    let details = reports::details(&id, &lines);
    let body = reports::issue_body(words, &details);
    let has_files = with_save || picture.is_some();
    let link = reports::issue_link(words, &details, has_files);
    let mut made = Made {
        id,
        url: link.url,
        is_cut: link.cut,
        body,
        details,
        files: None,
    };
    if !has_files {
        return Ok(made);
    }
    let picture = picture.map(encode_png).transpose().map_err(failed)?;
    let play = tree.resource_mut::<Play>().ok_or_else(nobody)?;
    let config = saving::configuration(play)?;
    let save = with_save.then(|| saving::for_report(play)).transpose();
    let save = save.map_err(|error| failed(format!("the save could not be made: {error}")))?;
    let folder = folder(&config, &play.save_info.profile);
    let log = log(tree, &config);
    let body = &made.body;
    let text = if log.is_empty() {
        format!("{body}\n")
    } else {
        format!("{body}\n\n--- Log, last lines ---\n{log}\n")
    };
    let written = reports::write(
        &folder,
        &made.id,
        &text,
        save.as_deref(),
        picture.as_deref(),
    );
    made.files = Some(written.map_err(failed)?.zip);
    log::info!("report {} was written", made.id);
    Ok(made)
}

/// Where reports go: next to the other logs of the game.
fn folder(config: &ResolvedConfig, profile: &str) -> PathBuf {
    let game = ProfileId::parse(profile).map_or("k1", |profile| profile.game().as_str());
    config.private_root.join("logs").join("reports").join(game)
}

fn line(name: &str, value: impl std::fmt::Display) -> (String, String) {
    (name.to_owned(), value.to_string())
}

fn of_game(play: &Play) -> Vec<(String, String)> {
    let info = &play.save_info;
    let game = ProfileId::parse(&info.profile).map_or("", |profile| profile.game().title());
    let version = env!("CARGO_PKG_VERSION");
    vec![
        line("Build", format!("{version} (Siloxide frontend)")),
        line("Core", format!("cotoroid-core {version}")),
        line("Game", game),
        line("Profile", &info.profile),
        line("Mod set", info.mod_set.as_deref().unwrap_or_default()),
        line(
            "Module",
            play.stepper.world.module_name().unwrap_or_default(),
        ),
        line("Tick", play.stepper.tick().0),
        line("Save schema", SAVE_SCHEMA_VERSION),
        line("Protocol", cotoroid_protocol::PROTOCOL_VERSION),
    ]
}

fn of_computer(tree: &Tree) -> Vec<(String, String)> {
    let mut lines = vec![line("OS", system()), line("CPU", processor())];
    if let Some(gpu) = tree.resource::<Gpu>() {
        let adapter = gpu.adapter();
        let [major, minor] = adapter.vulkan;
        lines.push(line("GPU", &adapter.name));
        lines.push(line("Driver", &adapter.driver));
        lines.push(line("Graphics API", format!("Vulkan {major}.{minor}")));
    }
    if let Some(window) = tree.resource::<Window>() {
        let size = window.size();
        lines.push(line("Window", format!("{}x{}", size.x, size.y)));
    }
    lines
}

/// The value of the first line of a file that begins with `name`.
fn value_in(path: &str, name: &str, separator: char) -> Option<String> {
    let text = std::fs::read_to_string(path).ok()?;
    let mut lines = text.lines().filter_map(|line| line.split_once(separator));
    let (_, value) = lines.find(|(found, _)| found.trim() == name)?;
    Some(value.trim().trim_matches('"').to_owned())
}

/// The name of the system, with its version where that can be read.
fn system() -> String {
    value_in("/etc/os-release", "PRETTY_NAME", '=')
        .unwrap_or_else(|| std::env::consts::OS.to_owned())
}

fn processor() -> String {
    value_in("/proc/cpuinfo", "model name", ':')
        .or_else(|| std::env::var("PROCESSOR_IDENTIFIER").ok())
        .unwrap_or_else(|| std::env::consts::ARCH.to_owned())
}

/// The last lines of the log, without anything that tells who the player is.
fn log(tree: &Tree, config: &ResolvedConfig) -> String {
    let Some(LogFile(path)) = tree.resource::<LogFile>() else {
        return String::new();
    };
    let Ok(bytes) = std::fs::read(path) else {
        return String::new();
    };
    let text = |path: &Path| path.to_string_lossy().into_owned();
    let names = ["USERPROFILE", "HOME", "USERNAME", "USER"];
    let folders = tree.resource::<Folders>();
    let private: Vec<String> = names
        .iter()
        .filter_map(|name| std::env::var(name).ok())
        .chain(folders.map(|folders| text(&folders.data)))
        .chain([text(&config.lab_root)])
        .collect();
    reports::scrub(
        &reports::log_tail(&String::from_utf8_lossy(&bytes)),
        &private,
    )
}
