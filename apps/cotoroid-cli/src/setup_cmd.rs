// SPDX-License-Identifier: GPL-3.0-or-later

//! `setup scan|check|identify|override|choose|status|saves|import-saves|make-identities`:
//! the first-run flow of `specs/installer.md`, headless.
//!
//! `scan`, `check`, `identify`, `override` and `status` only read. `choose`,
//! `import-saves` and `make-identities` write: the first two only under the layout
//! root (`--layout-root`, default the real `%LOCALAPPDATA%\Cotoroid` and
//! `Saved Games`), the last one only its `--out` file. Nothing is written into
//! the game folder.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use crate::context::{self, ConfigArgs};
use anyhow::{Context, bail};
use clap::{Args, Subcommand};
use cotoroid_resources::{GameId, ProfileId, ensure_game_enabled};
use cotoroid_setup::check::{InstallCheck, check_install_for, game_of_folder, resolve_picked_for};
use cotoroid_setup::discover::{Candidate, FoundBy, discover_game, fixed_drives, normalize_path};
use cotoroid_setup::identify::{
    EditionEntry, IdentityManifest, K1cpArchive, K1cpEntry, PatchEntry, PatchState, identify_game,
    make_identity_entry,
};
use cotoroid_setup::k1cp::find_changes_ini;
use cotoroid_setup::layout::ShippedLayout;
use cotoroid_setup::original_saves::{
    ImportReport, Imported, ListedSave, NotImported, SaveListing, import_file, import_for,
    list_saves_for, resolve_paths,
};
use cotoroid_setup::override_scan::{FileInfo, OverrideReport, scan_override};
use cotoroid_setup::registry::Registry;
use cotoroid_setup::stored::{Refresh, StoredInstall, read_install_for, refresh_with, write_all};
use serde::Serialize;
use sha2::{Digest, Sha256};

/// Arguments of `setup`.
#[derive(Debug, Args)]
pub struct SetupArgs {
    /// Root of the shipped folder layout (data in `<dir>/Local/Cotoroid`, saves
    /// in `<dir>/Saved Games/Cotoroid`). Default: `%LOCALAPPDATA%` and
    /// `%USERPROFILE%`.
    #[arg(long, global = true, value_name = "DIR")]
    layout_root: Option<PathBuf>,
    /// Print JSON instead of text.
    #[arg(long, global = true)]
    json: bool,
    /// The identity manifest (default: `config/install-identities.toml` next to
    /// the executable, else found upward from the working directory).
    #[arg(long, global = true, value_name = "FILE")]
    manifest: Option<PathBuf>,
    #[command(subcommand)]
    kind: SetupKind,
}

fn parse_game(text: &str) -> anyhow::Result<GameId> {
    GameId::parse(text).with_context(|| format!("`{text}` is not a game (expected k1 or k2)"))
}

/// The game `--game` or `--profile` names, if either does; both naming
/// different games is an error.
fn named_game(config: &ConfigArgs) -> anyhow::Result<Option<GameId>> {
    let by_game = config.game.as_deref().map(parse_game).transpose()?;
    let by_profile = match config.profile.as_deref() {
        Some(name) => Some(
            ProfileId::parse(name)
                .with_context(|| format!("`{name}` is not a content profile"))?
                .game(),
        ),
        None => None,
    };
    match (by_game, by_profile) {
        (Some(g), Some(p)) if g != p => bail!(
            "--game {g} and --profile {} name different games",
            config.profile.as_deref().unwrap_or_default()
        ),
        (g, p) => Ok(g.or(p)),
    }
}

/// Refuses KotOR II for a command that only KotOR I has (K1CP is KotOR I's
/// community patch; KotOR II's patches are TSLRCM and K2CP).
fn k1_only(game: GameId, what: &str) -> anyhow::Result<()> {
    if game == GameId::K1 {
        Ok(())
    } else {
        bail!(
            "{what} is for KotOR I only: K1CP is KotOR I's community patch and KotOR II's patches are TSLRCM and K2CP (--game k2 is not supported here)"
        )
    }
}

/// Refuses KotOR I for a command that only KotOR II has (TSLRCM and K2CP).
fn k2_only(game: GameId, what: &str) -> anyhow::Result<()> {
    if game == GameId::K2 {
        Ok(())
    } else {
        bail!("{what} is for KotOR II only (use --game k2)")
    }
}

#[derive(Debug, Subcommand)]
enum SetupKind {
    /// Find installs in the registry, Steam libraries and common folders (read only).
    Scan,
    /// Check a folder as a KotOR I (or KotOR II with `--game k2`) install (read only; exit 1 when it fails).
    Check {
        /// The game folder, or a folder inside it.
        dir: PathBuf,
    },
    /// Edition, language and patches of a folder (read only). The game is the one `--game` or
    /// `--profile` names, else the one whose executable the folder holds.
    Identify {
        /// The game folder.
        dir: PathBuf,
    },
    /// Count the files in `override` by what happens to them (read only).
    Override {
        /// The game folder.
        dir: PathBuf,
        /// List the file names.
        #[arg(long)]
        list: bool,
    },
    /// Store a folder as the install and write `install.toml` and `paths.toml`.
    Choose {
        /// The game folder, or a folder inside it.
        dir: PathBuf,
    },
    /// Show the stored install and whether it still passes the check.
    Status,
    /// List the original KotOR saves of the install (read only).
    Saves {
        /// The game folder (default: the stored install).
        #[arg(long, value_name = "DIR")]
        root: Option<PathBuf>,
    },
    /// Convert original saves into Cotoroid saves in the saves folder (never overwrites; the originals are only read).
    ImportSaves {
        /// The game folder (default: the stored install).
        #[arg(long, value_name = "DIR")]
        root: Option<PathBuf>,
        /// Import every readable save.
        #[arg(long)]
        all: bool,
        /// Show what would happen; write nothing.
        #[arg(long)]
        dry_run: bool,
        /// Save folders to import, by folder name or path.
        folders: Vec<String>,
    },
    /// Add entries to an identity manifest file (sorted, deterministic).
    MakeIdentities(Box<MakeIdentitiesArgs>),
}

#[derive(Debug, Args)]
struct MakeIdentitiesArgs {
    /// The manifest file to create or merge into.
    #[arg(long, value_name = "TOML")]
    out: PathBuf,
    /// Edition name (needs `--root` and `--files`).
    #[arg(long)]
    edition: Option<String>,
    /// Language code of the edition, e.g. `en`.
    #[arg(long)]
    language: Option<String>,
    /// The edition's game folder.
    #[arg(long, value_name = "DIR")]
    root: Option<PathBuf>,
    /// Marker files of the edition, relative to the game folder.
    #[arg(long, value_delimiter = ',')]
    files: Vec<String>,
    /// K1CP release version.
    #[arg(long)]
    k1cp_version: Option<String>,
    /// K1CP hotfix version.
    #[arg(long)]
    k1cp_hotfix: Option<String>,
    /// A game folder with that K1CP release applied (with `--k1cp-files`); not `--k1cp-root`, the global K1CP release flag.
    #[arg(long, value_name = "DIR")]
    k1cp_game_root: Option<PathBuf>,
    /// Marker files of the applied release, relative to the game folder.
    #[arg(long, value_delimiter = ',')]
    k1cp_files: Vec<String>,
    /// An extracted K1CP download: its `tslpatchdata/changes.ini` is hashed
    /// into a `[[k1cp_archive]]` entry (needs `--k1cp-version`).
    #[arg(long, value_name = "DIR")]
    k1cp_release_tree: Option<PathBuf>,
    /// A community patch (`tslrcm` or `k2cp`; with `--game k2`): needs
    /// `--patch-version`, `--patch-game-root` and `--patch-files`.
    #[arg(long, value_name = "NAME")]
    patch: Option<String>,
    /// The patch's release version, e.g. `1.8.6`.
    #[arg(long)]
    patch_version: Option<String>,
    /// A game folder with that patch applied.
    #[arg(long, value_name = "DIR")]
    patch_game_root: Option<PathBuf>,
    /// Marker files of the applied patch, relative to the game folder.
    #[arg(long, value_delimiter = ',')]
    patch_files: Vec<String>,
}

fn out<T: Serialize>(json: bool, value: &T, text: impl FnOnce() -> String) -> anyhow::Result<()> {
    if json {
        println!("{}", serde_json::to_string_pretty(value)?);
    } else {
        println!("{}", text());
    }
    Ok(())
}

fn env_map() -> BTreeMap<String, String> {
    std::env::vars().collect()
}

fn layout(args: &SetupArgs) -> anyhow::Result<ShippedLayout> {
    match &args.layout_root {
        Some(root) => Ok(ShippedLayout::under(root)),
        None => ShippedLayout::from_env(&env_map()).context(
            "data folder cannot be found (set LOCALAPPDATA/USERPROFILE on Windows or HOME/XDG_* on Linux), or pass --layout-root",
        ),
    }
}

#[cfg(windows)]
fn real_registry() -> impl Registry {
    cotoroid_setup::registry::WindowsRegistry
}

#[cfg(not(windows))]
fn real_registry() -> impl Registry {
    cotoroid_setup::registry::FakeRegistry::new()
}

const MANIFEST_RELATIVE: &str = "config/install-identities.toml";

pub(crate) fn find_manifest(explicit: Option<&Path>) -> Option<PathBuf> {
    if let Some(p) = explicit {
        return Some(p.to_path_buf());
    }
    let exe_side = std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(|d| d.join(MANIFEST_RELATIVE)));
    let upward = std::env::current_dir().ok().into_iter().flat_map(|cwd| {
        cwd.ancestors()
            .map(|d| d.join(MANIFEST_RELATIVE))
            .collect::<Vec<_>>()
    });
    exe_side.into_iter().chain(upward).find(|p| p.is_file())
}

fn load_manifest(explicit: Option<&Path>) -> anyhow::Result<IdentityManifest> {
    match find_manifest(explicit) {
        Some(path) => IdentityManifest::load(&path)
            .with_context(|| format!("reading identity manifest {}", path.display())),
        None => {
            if let Some(p) = explicit {
                bail!("identity manifest {} not found", p.display());
            }
            eprintln!("warning: no {MANIFEST_RELATIVE} found; editions and K1CP will be unknown");
            Ok(IdentityManifest::default())
        }
    }
}

#[derive(Serialize)]
struct ScanRow {
    candidate: Candidate,
    check: InstallCheck,
    identity: cotoroid_setup::identify::Identity,
}

fn check_summary(game: GameId, c: &InstallCheck) -> String {
    let folders: Vec<&str> = c.optional_folders.keys().map(String::as_str).collect();
    format!(
        "{} BIFs, {} modules, {} {}, folders: {}",
        c.bifs.len(),
        c.module_count,
        game.traits().executable,
        if c.has_executable { "yes" } else { "no" },
        if folders.is_empty() {
            "none".to_owned()
        } else {
            folders.join(" ")
        }
    )
}

fn patch_text(state: &PatchState) -> String {
    match state {
        PatchState::Found { version } => format!("found {version}"),
        PatchState::FoundUnknownVersion => "found, unknown version".to_owned(),
        PatchState::NotFound => "not found".to_owned(),
    }
}

fn identity_text(id: &cotoroid_setup::identify::Identity) -> String {
    let mut text = identity_k1cp_text(id);
    if !id.patches.is_empty() {
        // KotOR II has no K1CP; its patches are listed instead.
        if let Some((head, _)) = text.rsplit_once(
            "
k1cp:",
        ) {
            text = head.to_owned();
        }
    }
    for p in &id.patches {
        text.push_str(&format!("\n{}: {}", p.name, patch_text(&p.state)));
    }
    if id.is_k2_patched() {
        text.push_str("\nprofile: k2-patched");
    }
    if let Some(problem) = id.k2_patch_problem() {
        text.push_str(&format!("\nwarning: {problem}"));
    }
    text
}

fn identity_k1cp_text(id: &cotoroid_setup::identify::Identity) -> String {
    format!(
        "edition: {}\nlanguage id: {}\nk1cp: {}",
        id.edition.as_deref().unwrap_or("unknown"),
        id.language_id
            .map_or_else(|| "unknown".to_owned(), |l| l.to_string()),
        match &id.k1cp {
            cotoroid_setup::identify::K1cpState::Found { version, hotfix } => match hotfix {
                Some(h) => format!("found {version} (hotfix {h})"),
                None => format!("found {version}"),
            },
            cotoroid_setup::identify::K1cpState::FoundUnknownVersion => {
                "found, unknown version".to_owned()
            }
            cotoroid_setup::identify::K1cpState::NotFound => "not found".to_owned(),
        }
    )
}

fn file_list(label: &str, files: &[FileInfo], list: bool) -> String {
    let mut s = format!("{label}: {}", files.len());
    if list {
        for f in files {
            s.push_str(&format!("\n  {} ({} bytes)", f.name, f.size));
        }
    }
    s
}

fn override_text(r: &OverrideReport, list: bool) -> String {
    if !r.present {
        return "no override folder".to_owned();
    }
    let mut parts = vec![
        file_list("used", &r.used, list),
        file_list("ignored by the game", &r.ignored_by_game, list),
        file_list("unsupported", &r.unsupported, list),
        file_list("in subfolders", &r.in_subfolders, list),
        file_list("names over 16 characters", &r.long_names, list),
        format!("case-only duplicates: {}", r.case_duplicates.len()),
    ];
    if list {
        for g in &r.case_duplicates {
            parts.push(format!("  {}", g.join(" / ")));
        }
    }
    parts.join("\n")
}

/// Runs `setup`.
///
/// # Errors
///
/// Any failure of the chosen command; a failing check is exit code 1, not an error.
pub fn run(args: &SetupArgs, config: &ConfigArgs) -> anyhow::Result<ExitCode> {
    let named = named_game(config)?;
    // `identify` with no game named takes the game from the folder.
    let id = match (&args.kind, named) {
        (_, Some(game)) => game,
        (SetupKind::Identify { dir }, None) => game_of_folder(dir).unwrap_or(GameId::K1),
        _ => GameId::K1,
    };
    if id == GameId::K2 {
        // KotOR II is behind a feature flag (ADR-0064): setup neither searches
        // for nor stores a KotOR II install while it is off.
        let cwd = std::env::current_dir().context("cannot determine current directory")?;
        let on = context::k2_enabled(config, &cwd, &env_map())?;
        ensure_game_enabled(id, on)?;
    }
    let json = args.json;
    match &args.kind {
        SetupKind::Scan => {
            let game = id;
            let manifest = load_manifest(args.manifest.as_deref())?;
            let found = discover_game(game, &real_registry(), &env_map(), &fixed_drives());
            let rows: Vec<ScanRow> = found
                .into_iter()
                .filter_map(|candidate| {
                    let check = check_install_for(game, &candidate.path).ok()?;
                    let identity = identify_game(game, &candidate.path, &manifest);
                    Some(ScanRow {
                        candidate,
                        check,
                        identity,
                    })
                })
                .collect();
            out(json, &rows, || {
                if rows.is_empty() {
                    return format!("no {} install found", game.title());
                }
                rows.iter()
                    .map(|r| {
                        format!(
                            "{} (found by {})\n  {}\n  {}",
                            r.candidate.path.display(),
                            r.candidate.found_by.kind(),
                            check_summary(game, &r.check),
                            identity_text(&r.identity).replace('\n', "\n  ")
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n")
            })?;
        }
        SetupKind::Check { dir } => {
            let game = id;
            let root = resolve_picked_for(game, dir).unwrap_or_else(|| dir.clone());
            return match check_install_for(game, &root) {
                Ok(c) => {
                    out(json, &c, || {
                        format!("ok: {}\n  {}", root.display(), check_summary(game, &c))
                    })?;
                    Ok(ExitCode::SUCCESS)
                }
                Err(e) => {
                    if json {
                        println!(
                            "{}",
                            serde_json::json!({ "ok": false, "root": root, "error": e.to_string() })
                        );
                    } else {
                        println!("not a {} install: {e}", game.title());
                    }
                    Ok(ExitCode::from(1))
                }
            };
        }
        SetupKind::Identify { dir } => {
            let game = id;
            let manifest = load_manifest(args.manifest.as_deref())?;
            let id = identify_game(game, dir, &manifest);
            out(json, &id, || {
                let text = identity_text(&id);
                if named.is_some() {
                    text
                } else if game_of_folder(dir).is_some() {
                    format!(
                        "game: {} (from its files)
{text}",
                        game.title()
                    )
                } else {
                    format!(
                        "game: {} (nothing there tells; name it with --game)
{text}",
                        game.title()
                    )
                }
            })?;
        }
        SetupKind::Override { dir, list } => {
            let report = scan_override(dir);
            out(json, &report, || override_text(&report, *list))?;
        }
        SetupKind::Choose { dir } => {
            let game = id;
            let layout = layout(args)?;
            let manifest = load_manifest(args.manifest.as_deref())?;
            let root = resolve_picked_for(game, dir).unwrap_or_else(|| dir.clone());
            check_install_for(game, &root)
                .with_context(|| format!("{} is not a {} install", root.display(), game.title()))?;
            let wanted = normalize_path(&root);
            let candidate = discover_game(game, &real_registry(), &env_map(), &fixed_drives())
                .into_iter()
                .find(|c| normalize_path(&c.path) == wanted)
                .unwrap_or(Candidate {
                    path: root,
                    found_by: FoundBy::Picked,
                });
            let stored = StoredInstall::from_candidate_for(game, &candidate, &manifest, false);
            if game == GameId::K2
                && let Some(problem) =
                    identify_game(game, &candidate.path, &manifest).k2_patch_problem()
            {
                bail!("{}: {problem}", candidate.path.display());
            }
            write_all(&layout, &stored)?;
            out(json, &stored, || {
                format!(
                    "stored {} (found by {}, profile {})\n  wrote {}\n  wrote {}",
                    stored.root.display(),
                    stored.found_by.kind(),
                    stored.profile.as_str_for(game),
                    layout.install_file_for(game).display(),
                    layout.paths_file().display()
                )
            })?;
        }
        SetupKind::Status => {
            let game = id;
            let layout = layout(args)?;
            let manifest = load_manifest(args.manifest.as_deref())?;
            let Some(stored) = read_install_for(&layout, game)? else {
                out(json, &serde_json::json!({ "stored": null }), || {
                    if game == GameId::K1 {
                        "no stored install; run `setup choose <dir>`".to_owned()
                    } else {
                        format!(
                            "no stored {} install; run `setup choose <dir> --game {game}`",
                            game.title()
                        )
                    }
                })?;
                return Ok(ExitCode::from(1));
            };
            let state = refresh_with(
                &stored,
                &manifest,
                &real_registry(),
                &env_map(),
                &fixed_drives(),
            );
            let value = serde_json::json!({ "stored": stored, "refresh": state });
            out(json, &value, || match &state {
                Refresh::StillValid => format!("{}: still valid", stored.root.display()),
                Refresh::Moved(c) => format!(
                    "{} is gone; found at {} (by {})",
                    stored.root.display(),
                    c.path.display(),
                    c.found_by.kind()
                ),
                Refresh::Lost => format!(
                    "{} is gone and nothing else was found",
                    stored.root.display()
                ),
            })?;
            if state != Refresh::StillValid {
                return Ok(ExitCode::from(1));
            }
        }
        SetupKind::Saves { root } => {
            let listing = saves_listing(args, root.as_deref(), id)?;
            out(json, &listing, || saves_text(&listing))?;
        }
        SetupKind::ImportSaves {
            root,
            all,
            dry_run,
            folders,
        } => {
            return import_saves(args, root.as_deref(), id, *all, *dry_run, folders);
        }
        SetupKind::MakeIdentities(m) => make_identities(id, m, json)?,
    }
    Ok(ExitCode::SUCCESS)
}

fn local_app_data() -> Option<PathBuf> {
    env_map().get("LOCALAPPDATA").map(PathBuf::from)
}

fn game_root(layout: &ShippedLayout, game: Option<&Path>, id: GameId) -> anyhow::Result<PathBuf> {
    match game {
        Some(g) => Ok(resolve_picked_for(id, g).unwrap_or_else(|| g.to_path_buf())),
        None => Ok(read_install_for(layout, id)?
            .context("no stored install; run `setup choose <dir>` or pass --game")?
            .root),
    }
}

fn saves_listing(args: &SetupArgs, game: Option<&Path>, id: GameId) -> anyhow::Result<SaveListing> {
    let layout = layout(args)?;
    let root = game_root(&layout, game, id)?;
    Ok(list_saves_for(
        id,
        &root,
        local_app_data().as_deref(),
        &layout.for_game(id).saves_dir,
    ))
}

fn saves_text(l: &SaveListing) -> String {
    let mut lines = Vec::new();
    for f in &l.folders {
        lines.push(format!(
            "{} ({}{})",
            f.path.display(),
            f.source.as_str(),
            if f.exists { "" } else { ", not there" }
        ));
    }
    for s in &l.saves {
        if s.readable {
            lines.push(format!(
                "{} | {} | {} | {} | {} s{}",
                s.folder_name,
                s.name,
                s.area,
                s.module,
                s.time_played_seconds,
                if s.imported { " | imported" } else { "" }
            ));
        } else {
            lines.push(format!("{} | unreadable: {}", s.folder_name, s.reason));
        }
    }
    if l.saves.is_empty() {
        lines.push("no original saves found".to_owned());
    }
    lines.extend(l.notes.iter().map(|n| format!("note: {n}")));
    lines.join("\n")
}

fn import_saves(
    args: &SetupArgs,
    game: Option<&Path>,
    id: GameId,
    all: bool,
    dry_run: bool,
    folders: &[String],
) -> anyhow::Result<ExitCode> {
    if !all && folders.is_empty() {
        bail!("name the save folders to import, or pass --all");
    }
    let layout = layout(args)?;
    let saves_dir = layout.for_game(id).saves_dir;
    let listing = saves_listing(args, game, id)?;
    let chosen: Vec<&ListedSave> = listing
        .saves
        .iter()
        .filter(|s| {
            all || folders
                .iter()
                .any(|f| f.eq_ignore_ascii_case(&s.folder_name) || Path::new(f) == s.path.as_path())
        })
        .collect();
    if let Some(missing) = folders.iter().find(|f| {
        !chosen
            .iter()
            .any(|s| f.eq_ignore_ascii_case(&s.folder_name) || Path::new(f.as_str()) == s.path)
    }) {
        bail!("no original save `{missing}`");
    }
    let paths: Vec<PathBuf> = chosen.iter().map(|s| s.path.clone()).collect();
    let report = if dry_run {
        let mut r = ImportReport::default();
        for s in &chosen {
            let item = NotImported {
                path: s.path.clone(),
                name: s.import_name.clone(),
                reason: String::new(),
            };
            if s.imported {
                r.skipped.push(NotImported {
                    reason: "already imported".to_owned(),
                    ..item
                });
            } else if !s.readable {
                r.failed.push(NotImported {
                    reason: s.reason.clone(),
                    ..item
                });
            } else {
                r.imported.push(Imported {
                    path: item.path,
                    file: import_file(&saves_dir, &item.name),
                    name: item.name,
                    not_applied: 0,
                });
            }
        }
        r
    } else {
        let cfg = resolve_paths(&layout.paths_file())
            .with_context(|| format!("reading {}", layout.paths_file().display()))?;
        import_for(
            id,
            &cfg,
            &paths,
            || false,
            |p| {
                eprintln!("importing {} of {}: {}", p.index, p.total, p.name);
            },
        )?
    };
    out(args.json, &report, || {
        let verb = if dry_run { "would import" } else { "imported" };
        let mut lines: Vec<String> = report
            .imported
            .iter()
            .map(|i| format!("{verb}: {} (not applied: {})", i.name, i.not_applied))
            .collect();
        lines.extend(
            report
                .skipped
                .iter()
                .map(|i| format!("skipped: {} ({})", i.name, i.reason)),
        );
        lines.extend(
            report
                .failed
                .iter()
                .map(|i| format!("failed: {}: {}", i.name, i.reason)),
        );
        lines.join("\n")
    })?;
    Ok(if report.failed.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    })
}

fn sha256_hex(path: &Path) -> anyhow::Result<String> {
    use std::fmt::Write;
    let bytes = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
    let mut s = String::new();
    for b in Sha256::digest(&bytes) {
        write!(s, "{b:02x}")?;
    }
    Ok(s)
}

fn hashed(
    root: &Path,
    files: &[String],
    what: &str,
) -> anyhow::Result<Vec<cotoroid_setup::identify::FileHash>> {
    if files.is_empty() {
        bail!("{what} needs --files / --k1cp-files / --patch-files");
    }
    let refs: Vec<&str> = files.iter().map(String::as_str).collect();
    let mut hashes = make_identity_entry(root, &refs);
    if hashes.len() != files.len() {
        let missing: Vec<&str> = refs
            .iter()
            .copied()
            .filter(|f| {
                let want = f.replace('\\', "/").to_lowercase();
                !hashes.iter().any(|h| h.path == want)
            })
            .collect();
        bail!(
            "{what}: not found under {}: {}",
            root.display(),
            missing.join(", ")
        );
    }
    hashes.sort_by(|a, b| a.path.cmp(&b.path));
    hashes.dedup_by(|a, b| a.path == b.path);
    Ok(hashes)
}

fn make_identities(id: GameId, m: &MakeIdentitiesArgs, json: bool) -> anyhow::Result<()> {
    let game = id;
    if m.k1cp_version.is_some() {
        k1_only(game, "a K1CP identity entry")?;
    }
    let mut manifest = if m.out.is_file() {
        IdentityManifest::load(&m.out)?
    } else {
        IdentityManifest::default()
    };
    let mut added = Vec::new();
    if let Some(name) = &m.edition {
        let root = m.root.as_deref().context("--edition needs --root")?;
        let entry = EditionEntry {
            game,
            name: name.clone(),
            language: m.language.clone(),
            files: hashed(root, &m.files, "edition")?,
            // Not made from arguments: an entry made again keeps its own.
            stock: manifest
                .editions
                .iter()
                .find(|e| e.game == game && e.name == *name && e.language == m.language)
                .map(|e| e.stock.clone())
                .unwrap_or_default(),
        };
        manifest
            .editions
            .retain(|e| !(e.game == game && e.name == entry.name && e.language == entry.language));
        manifest.editions.push(entry);
        added.push(format!("edition {name}"));
    }
    if let Some(version) = &m.k1cp_version {
        if let Some(root) = &m.k1cp_game_root {
            let entry = K1cpEntry {
                game,
                version: version.clone(),
                hotfix: m.k1cp_hotfix.clone(),
                files: hashed(root, &m.k1cp_files, "k1cp")?,
            };
            manifest
                .k1cp
                .retain(|e| !(e.version == entry.version && e.hotfix == entry.hotfix));
            manifest.k1cp.push(entry);
            added.push(format!("k1cp {version}"));
        }
        if let Some(tree) = &m.k1cp_release_tree {
            let ini = find_changes_ini(tree)
                .with_context(|| format!("no tslpatchdata/changes.ini under {}", tree.display()))?;
            let entry = K1cpArchive {
                version: version.clone(),
                hotfix: m.k1cp_hotfix.clone(),
                changes_ini_sha256: sha256_hex(&ini)?,
            };
            manifest
                .k1cp_archives
                .retain(|e| !(e.version == entry.version && e.hotfix == entry.hotfix));
            manifest.k1cp_archives.push(entry);
            added.push(format!("k1cp_archive {version}"));
        }
    } else if m.k1cp_game_root.is_some() || m.k1cp_release_tree.is_some() {
        bail!("--k1cp-game-root and --k1cp-release-tree need --k1cp-version");
    }
    if let Some(name) = &m.patch {
        k2_only(game, "a patch identity entry")?;
        let name = name.to_lowercase();
        let version = m
            .patch_version
            .as_ref()
            .context("--patch needs --patch-version")?;
        let root = m
            .patch_game_root
            .as_deref()
            .context("--patch needs --patch-game-root")?;
        let entry = PatchEntry {
            game,
            name: name.clone(),
            version: version.clone(),
            files: hashed(root, &m.patch_files, "patch")?,
        };
        manifest
            .patches
            .retain(|e| !(e.game == game && e.name == entry.name && e.version == entry.version));
        manifest.patches.push(entry);
        added.push(format!("patch {name} {version}"));
    } else if m.patch_version.is_some() || m.patch_game_root.is_some() || !m.patch_files.is_empty()
    {
        bail!("--patch-version, --patch-game-root and --patch-files need --patch");
    }
    if added.is_empty() {
        bail!(
            "nothing to add: give --edition, or --k1cp-version with --k1cp-game-root or --k1cp-release-tree, or --patch with --patch-version, --patch-game-root and --patch-files"
        );
    }
    manifest
        .editions
        .sort_by(|a, b| (a.game, &a.name, &a.language).cmp(&(b.game, &b.name, &b.language)));
    manifest
        .k1cp
        .sort_by(|a, b| (&a.version, &a.hotfix).cmp(&(&b.version, &b.hotfix)));
    manifest
        .k1cp_archives
        .sort_by(|a, b| (&a.version, &a.hotfix).cmp(&(&b.version, &b.hotfix)));
    manifest
        .patches
        .sort_by(|a, b| (a.game, &a.name, &a.version).cmp(&(b.game, &b.name, &b.version)));
    let text = format!(
        "# SPDX-License-Identifier: GPL-3.0-or-later\n# Install identities: marker-file hashes, no game content. Made by `setup make-identities`.\n# An entry may carry `game = \"k2\"`; without it the entry is KotOR I's.\n\n{}",
        toml::to_string(&manifest)?
    );
    if let Some(dir) = m.out.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir)?;
    }
    let mut tmp = m.out.clone().into_os_string();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, &m.out)?;
    out(
        json,
        &serde_json::json!({ "out": m.out, "added": added }),
        || format!("wrote {}: {}", m.out.display(), added.join(", ")),
    )?;
    Ok(())
}
