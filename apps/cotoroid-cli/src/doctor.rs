// SPDX-License-Identifier: GPL-3.0-or-later

//! `doctor`: a strictly read-only health report on the toolchain, the
//! configuration and the owner's content.
//!
//! It lists directories and reads file metadata (names, kinds, sizes,
//! modification times). It never opens a content file, so it can never print
//! game content. The report is built from injected inputs (configuration,
//! environment, toolchain probe results, "now") so tests run against a fake lab.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Component, Path};
use std::process::{Command, Stdio};
use std::time::SystemTime;

use cotoroid_resources::{
    GameId, ListedEntry, ResolvedConfig, ValueSource, check_game_root_layout_for, find_entry_ci,
    infer_edition, list_dir,
};
use cotoroid_setup::identify::{
    Identity, IdentityManifest, PatchState, PatchStatus, identify_game,
};
use serde::Serialize;

use crate::walk::{tally_top_level, walk_files};

/// Reference clones the plan expects under `tools_root`.
pub const EXPECTED_REFERENCE_REPOS: &[&str] =
    &["xoreos", "xoreos-tools", "reone", "KotOR.js", "PyKotor"];

/// Top-level game directories whose file counts are reported (when present).
pub const COUNTED_DIRS: &[&str] = &[
    "data",
    "modules",
    "override",
    "streamwaves",
    "texturepacks",
    "lips",
    "rims",
    "streammusic",
    "streamsounds",
];

/// Outcome of one check.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    /// Fine.
    Ok,
    /// Worth attention; never affects the exit code.
    Warn,
    /// A required thing is missing; `--strict` exits non-zero.
    Fail,
}

/// One line of the check summary.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Check {
    /// Short identifier, e.g. `game_root:k1cp_reference`.
    pub name: String,
    /// Outcome.
    pub status: Status,
    /// Human-readable detail.
    pub detail: String,
}

/// Versions of the developer tools (`None` = not installed / not runnable).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Toolchain {
    /// `rustc --version`.
    pub rustc: Option<String>,
    /// `cargo --version`.
    pub cargo: Option<String>,
    /// `uv --version`.
    pub uv: Option<String>,
    /// `cargo deny --version`.
    pub cargo_deny: Option<String>,
    /// `cargo nextest --version` (first line).
    pub cargo_nextest: Option<String>,
    /// `cargo fuzz --version`.
    pub cargo_fuzz: Option<String>,
    /// The libarchive tar the mod manager extracts archives with (`--version`).
    pub tar: Option<String>,
}

fn first_line_of(program: &str, args: &[&str]) -> Option<String> {
    let out = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .next()
        .map(|l| l.trim().to_owned())
        .filter(|l| !l.is_empty())
}

/// Runs the `--version` probes (the only subprocesses `doctor` starts, apart
/// from read-only `git rev-parse` in the reference clones).
#[must_use]
pub fn probe_toolchain() -> Toolchain {
    Toolchain {
        rustc: first_line_of("rustc", &["--version"]),
        cargo: first_line_of("cargo", &["--version"]),
        uv: first_line_of("uv", &["--version"]),
        cargo_deny: first_line_of("cargo", &["deny", "--version"]),
        cargo_nextest: first_line_of("cargo", &["nextest", "--version"]),
        cargo_fuzz: first_line_of("cargo", &["fuzz", "--version"]),
        tar: cotoroid_mods::archive::find_tar().ok().map(|t| t.version),
    }
}

/// Inputs to [`run`]; everything environmental is injected.
#[derive(Debug)]
pub struct DoctorInputs<'a> {
    /// Resolved configuration.
    pub config: &'a ResolvedConfig,
    /// The config file that was used, if any.
    pub config_file: Option<&'a Path>,
    /// Process environment (for the OneDrive check).
    pub env: &'a BTreeMap<String, String>,
    /// Home directory (for the OneDrive check).
    pub home: Option<&'a Path>,
    /// Probe results.
    pub toolchain: Toolchain,
    /// Current time (for manifest ages).
    pub now: SystemTime,
}

/// A resolved path and whether it exists.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PathInfo {
    /// Config key.
    pub key: String,
    /// Absolute path.
    pub path: String,
    /// Whether it exists.
    pub exists: bool,
    /// Which layer supplied it.
    pub source: String,
}

/// Resolved configuration summary.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ConfigInfo {
    /// Config file used (`None` = built-in defaults).
    pub file: Option<String>,
    /// Active content profile.
    pub content_profile: String,
    /// Language.
    pub language: String,
    /// Every resolved path.
    pub paths: Vec<PathInfo>,
}

/// Inspection of one game root.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct GameRootInfo {
    /// Config key (`vanilla_source`, ...).
    pub key: String,
    /// Absolute path.
    pub path: String,
    /// Whether the directory exists.
    pub exists: bool,
    /// Whether the required layout is present.
    pub layout_ok: bool,
    /// Required entries that are missing.
    pub layout_missing: Vec<String>,
    /// File counts of well-known directories (`None` = directory absent).
    pub dir_file_counts: BTreeMap<String, Option<u64>>,
    /// Files in the root's `saves` directory (reported separately).
    pub saves_files: Option<u64>,
    /// Total files, including everything above.
    pub total_files: u64,
    /// Total size in bytes.
    pub total_bytes: u64,
    /// Symbolic links that were skipped.
    pub skipped_symlinks: u64,
    /// Edition inferred from a marker file, e.g. `steam`.
    pub inferred_edition: Option<String>,
    /// Why the root could not be fully inspected, if so.
    pub error: Option<String>,
    /// Whether the game executable (`swkotor2.exe`) is present; KotOR II roots only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exe_present: Option<bool>,
    /// TSLRCM and K2CP found in the KotOR II patched root (`k2.patched_reference`
    /// only; empty elsewhere and when the identity manifest is not found).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub patches: Vec<PatchStatus>,
}

/// K1CP release and hotfix status.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct K1cpInfo {
    /// Release directory.
    pub release_dir: String,
    /// Whether it exists.
    pub present: bool,
    /// Files under the release directory.
    pub files: Option<u64>,
    /// Total bytes under the release directory.
    pub bytes: Option<u64>,
    /// Whether the installer log (`installlog.txt`) is present at its top.
    pub installlog_present: bool,
    /// Release version.
    pub version: Option<String>,
    /// Recorded hotfix.
    pub hotfix: Option<String>,
}

/// OneDrive redirection check.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct OneDriveInfo {
    /// `OneDrive*` environment variables that are set (name=path).
    pub env: Vec<String>,
    /// `lab_root` lies inside a OneDrive folder.
    pub lab_root_inside: bool,
    /// `<home>/Documents` lies inside a OneDrive folder.
    pub documents_inside: bool,
}

/// One reference clone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RepoInfo {
    /// Directory name.
    pub name: String,
    /// Whether the directory exists.
    pub present: bool,
    /// HEAD commit (full SHA) if it is a readable git repository.
    pub head: Option<String>,
}

/// A manifest file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ManifestFileInfo {
    /// File name.
    pub name: String,
    /// Size in bytes.
    pub bytes: u64,
    /// Age in seconds since last modification.
    pub age_secs: Option<u64>,
}

/// Manifest directory summary.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ManifestsInfo {
    /// Directory.
    pub dir: String,
    /// Whether it exists.
    pub present: bool,
    /// Number of `*.sha256` manifests.
    pub sha256_count: usize,
    /// All files in the directory.
    pub files: Vec<ManifestFileInfo>,
}

/// A saves subdirectory.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SavesDirInfo {
    /// Directory name.
    pub name: String,
    /// Files below it.
    pub files: u64,
}

/// The complete report.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DoctorReport {
    /// Developer tools.
    pub toolchain: Toolchain,
    /// Configuration.
    pub config: ConfigInfo,
    /// Game roots (vanilla source, vanilla reference, K1CP reference).
    pub game_roots: Vec<GameRootInfo>,
    /// KotOR II roots (ADR-0064): present only when one exists or KotOR II is active.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub k2_roots: Vec<GameRootInfo>,
    /// K1CP release.
    pub k1cp: K1cpInfo,
    /// OneDrive check.
    pub onedrive: OneDriveInfo,
    /// Reference clones under `tools_root`.
    pub tools: Vec<RepoInfo>,
    /// Manifests.
    pub manifests: ManifestsInfo,
    /// `saves_root` subdirectories (`None` if the root is missing).
    pub saves: Option<Vec<SavesDirInfo>>,
    /// Check summary.
    pub checks: Vec<Check>,
}

impl DoctorReport {
    /// Whether any check failed.
    #[must_use]
    pub fn has_failures(&self) -> bool {
        self.checks.iter().any(|c| c.status == Status::Fail)
    }

    /// Whether any check warned.
    #[must_use]
    pub fn has_warnings(&self) -> bool {
        self.checks.iter().any(|c| c.status == Status::Warn)
    }
}

fn path_string(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// Whether `path` is `base` or lies inside it (component-wise; case-insensitive,
/// because Windows paths are).
fn is_inside(path: &Path, base: &Path) -> bool {
    fn parts(p: &Path) -> Vec<String> {
        p.components()
            .filter_map(|c| match c {
                Component::CurDir => None,
                other => Some(other.as_os_str().to_string_lossy().to_lowercase()),
            })
            .collect()
    }
    let base = parts(base);
    !base.is_empty() && parts(path).starts_with(&base)
}

fn inspect_game_root(key: &str, path: &Path) -> GameRootInfo {
    inspect_game_root_for(GameId::K1, key, path)
}

/// The shipped identity manifest; `None` when it cannot be found or read.
fn shipped_identities() -> Option<IdentityManifest> {
    crate::setup_cmd::find_manifest(None).and_then(|p| IdentityManifest::load(&p).ok())
}

/// KotOR II's identity (edition, TSLRCM, K2CP) by the shipped identity manifest.
fn k2_identity(root: &Path) -> Option<Identity> {
    Some(identify_game(GameId::K2, root, &shipped_identities()?))
}

/// The edition hint of a game root. KotOR I's is the Steam marker
/// (`32370_install.vdf`). KotOR II's Steam install has no such file, so its
/// hint is the install identity (`config/install-identities.toml`, the entries
/// with `game = "k2"`: hashes of `chitin.key`, `steam_api.dll`, `swkotor2.exe`),
/// the same identification `cotoroid-cli setup` uses; the marker file is the
/// fallback.
#[must_use]
pub fn edition_hint(
    game: GameId,
    path: &Path,
    listing: &[ListedEntry],
    manifest: Option<&IdentityManifest>,
) -> Option<String> {
    if game == GameId::K2
        && let Some(edition) = manifest.and_then(|m| identify_game(game, path, m).edition)
    {
        return Some(edition);
    }
    infer_edition(listing).map(|e| e.edition.to_owned())
}

fn inspect_game_root_for(game: GameId, key: &str, path: &Path) -> GameRootInfo {
    let mut info = GameRootInfo {
        key: key.to_owned(),
        path: path_string(path),
        exists: path.is_dir(),
        layout_ok: false,
        layout_missing: Vec::new(),
        dir_file_counts: BTreeMap::new(),
        saves_files: None,
        total_files: 0,
        total_bytes: 0,
        skipped_symlinks: 0,
        inferred_edition: None,
        error: None,
        exe_present: None,
        patches: Vec::new(),
    };
    if !info.exists {
        info.layout_missing = check_game_root_layout_for(game, &[]).missing;
        return info;
    }
    let listing = match list_dir(path) {
        Ok(l) => l,
        Err(e) => {
            info.error = Some(format!("cannot list directory: {e}"));
            return info;
        }
    };
    let layout = check_game_root_layout_for(game, &listing);
    if game == GameId::K2 {
        info.exe_present = Some(find_entry_ci(&listing, "swkotor2.exe", false).is_some());
    }
    info.layout_ok = layout.is_valid();
    info.layout_missing = layout.missing;
    let manifest = (game == GameId::K2).then(shipped_identities).flatten();
    info.inferred_edition = edition_hint(game, path, &listing, manifest.as_ref());

    let walk = match walk_files(path) {
        Ok(w) => w,
        Err(e) => {
            info.error = Some(format!("cannot walk directory: {e}"));
            return info;
        }
    };
    let tally = tally_top_level(&walk.files);
    for name in COUNTED_DIRS {
        let count =
            find_entry_ci(&listing, name, true).map(|_| tally.get(*name).map_or(0, |t| t.files));
        info.dir_file_counts.insert((*name).to_owned(), count);
    }
    info.saves_files =
        find_entry_ci(&listing, "saves", true).map(|_| tally.get("saves").map_or(0, |t| t.files));
    info.total_files = walk.files.len() as u64;
    info.total_bytes = walk.total_bytes();
    info.skipped_symlinks = walk.skipped_symlinks;
    info
}

fn inspect_k1cp(config: &ResolvedConfig) -> K1cpInfo {
    let present = config.k1cp_release.is_dir();
    let (files, bytes, installlog_present) = if present {
        let walk = walk_files(&config.k1cp_release).ok();
        let installlog = list_dir(&config.k1cp_release)
            .ok()
            .is_some_and(|l| find_entry_ci(&l, "installlog.txt", false).is_some());
        (
            walk.as_ref().map(|w| w.files.len() as u64),
            walk.as_ref().map(crate::walk::Walk::total_bytes),
            installlog,
        )
    } else {
        (None, None, false)
    };
    K1cpInfo {
        release_dir: path_string(&config.k1cp_release),
        present,
        files,
        bytes,
        installlog_present,
        version: config.k1cp_version.clone(),
        hotfix: config.k1cp_hotfix.clone(),
    }
}

fn inspect_onedrive(
    config: &ResolvedConfig,
    env: &BTreeMap<String, String>,
    home: Option<&Path>,
) -> OneDriveInfo {
    let names = ["OneDrive", "OneDriveConsumer", "OneDriveCommercial"];
    let set: Vec<(&str, &String)> = names
        .iter()
        .filter_map(|n| env.get(*n).filter(|v| !v.is_empty()).map(|v| (*n, v)))
        .collect();
    let inside = |p: &Path| set.iter().any(|(_, base)| is_inside(p, Path::new(base)));
    OneDriveInfo {
        env: set.iter().map(|(n, v)| format!("{n}={v}")).collect(),
        lab_root_inside: inside(&config.lab_root),
        documents_inside: home.is_some_and(|h| inside(&h.join("Documents"))),
    }
}

fn git_head(repo: &Path) -> Option<String> {
    let out = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(["rev-parse", "HEAD"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let sha = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    (sha.len() >= 40 && sha.bytes().all(|b| b.is_ascii_hexdigit())).then_some(sha)
}

fn inspect_tools(tools_root: &Path) -> Vec<RepoInfo> {
    let mut names: Vec<String> = list_dir(tools_root)
        .map(|l| l.into_iter().filter(|e| e.is_dir).map(|e| e.name).collect())
        .unwrap_or_default();
    for expected in EXPECTED_REFERENCE_REPOS {
        if !names.iter().any(|n| n.eq_ignore_ascii_case(expected)) {
            names.push((*expected).to_owned());
        }
    }
    names.sort_by_key(|n| n.to_lowercase());
    names
        .into_iter()
        .map(|name| {
            let dir = tools_root.join(&name);
            let present = dir.is_dir();
            let head = if present { git_head(&dir) } else { None };
            RepoInfo {
                name,
                present,
                head,
            }
        })
        .collect()
}

fn inspect_manifests(dir: &Path, now: SystemTime) -> ManifestsInfo {
    let mut files = Vec::new();
    if let Ok(read_dir) = std::fs::read_dir(dir) {
        for entry in read_dir.flatten() {
            let Ok(meta) = entry.metadata() else { continue };
            if !meta.is_file() {
                continue;
            }
            let age_secs = meta
                .modified()
                .ok()
                .and_then(|m| now.duration_since(m).ok())
                .map(|d| d.as_secs());
            files.push(ManifestFileInfo {
                name: entry.file_name().to_string_lossy().into_owned(),
                bytes: meta.len(),
                age_secs,
            });
        }
    }
    files.sort_by(|a, b| a.name.cmp(&b.name));
    let sha256_count = files
        .iter()
        .filter(|f| {
            Path::new(&f.name)
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("sha256"))
        })
        .count();
    ManifestsInfo {
        dir: path_string(dir),
        present: dir.is_dir(),
        sha256_count,
        files,
    }
}

fn inspect_saves(saves_root: &Path) -> Option<Vec<SavesDirInfo>> {
    let listing = list_dir(saves_root).ok()?;
    let mut out = Vec::new();
    for entry in listing.into_iter().filter(|e| e.is_dir) {
        let files = walk_files(&saves_root.join(&entry.name)).map_or(0, |w| w.files.len() as u64);
        out.push(SavesDirInfo {
            name: entry.name,
            files,
        });
    }
    Some(out)
}

fn check(name: &str, status: Status, detail: impl Into<String>) -> Check {
    Check {
        name: name.to_owned(),
        status,
        detail: detail.into(),
    }
}

fn tool_check(name: &str, version: Option<&String>, missing_status: Status) -> Check {
    match version {
        Some(v) => check(name, Status::Ok, v.clone()),
        None => check(name, missing_status, "not found"),
    }
}

/// Builds the report. Read-only.
#[must_use]
pub fn run(inputs: &DoctorInputs<'_>) -> DoctorReport {
    let cfg = inputs.config;
    let path_entries: [(&str, &Path); 10] = [
        ("lab_root", &cfg.lab_root),
        ("private_root", &cfg.private_root),
        ("vanilla_source", &cfg.vanilla_source),
        ("vanilla_reference", &cfg.vanilla_reference),
        ("k1cp_release", &cfg.k1cp_release),
        ("k1cp_reference", &cfg.k1cp_reference),
        ("saves_root", &cfg.saves_root),
        ("cache_root", &cfg.cache_root),
        ("manifest_root", &cfg.manifest_root),
        ("tools_root", &cfg.tools_root),
    ];
    let config = ConfigInfo {
        file: inputs.config_file.map(path_string),
        content_profile: cfg.content_profile.to_string(),
        language: cfg.language.clone(),
        paths: path_entries
            .iter()
            .map(|(key, path)| PathInfo {
                key: (*key).to_owned(),
                path: path_string(path),
                exists: path.exists(),
                source: cfg
                    .source_of(key)
                    .map_or_else(|| ValueSource::Default.to_string(), ToString::to_string),
            })
            .collect(),
    };

    let game_roots = vec![
        inspect_game_root("vanilla_source", &cfg.vanilla_source),
        inspect_game_root("vanilla_reference", &cfg.vanilla_reference),
        inspect_game_root("k1cp_reference", &cfg.k1cp_reference),
    ];
    // KotOR II is behind a feature flag: nothing of it is inspected while off.
    let k2_roots = if cfg.k2_enabled
        && (cfg.game == GameId::K2
            || cfg.k2.vanilla_source.is_dir()
            || cfg.k2.vanilla_reference.is_dir()
            || cfg.k2.patched_reference.is_dir())
    {
        vec![
            inspect_game_root_for(GameId::K2, "k2.vanilla_source", &cfg.k2.vanilla_source),
            inspect_game_root_for(
                GameId::K2,
                "k2.vanilla_reference",
                &cfg.k2.vanilla_reference,
            ),
            {
                let mut patched = inspect_game_root_for(
                    GameId::K2,
                    "k2.patched_reference",
                    &cfg.k2.patched_reference,
                );
                if patched.exists && patched.error.is_none() {
                    patched.patches = k2_identity(&cfg.k2.patched_reference)
                        .map(|i| i.patches)
                        .unwrap_or_default();
                }
                patched
            },
        ]
    } else {
        Vec::new()
    };
    let k1cp = inspect_k1cp(cfg);
    let onedrive = inspect_onedrive(cfg, inputs.env, inputs.home);
    let tools = inspect_tools(&cfg.tools_root);
    let manifests = inspect_manifests(&cfg.manifest_root, inputs.now);
    let saves = inspect_saves(&cfg.saves_root);

    let mut checks = Vec::new();
    let tc = &inputs.toolchain;
    checks.push(tool_check("rustc", tc.rustc.as_ref(), Status::Fail));
    checks.push(tool_check("cargo", tc.cargo.as_ref(), Status::Fail));
    checks.push(tool_check("uv", tc.uv.as_ref(), Status::Warn));
    checks.push(tool_check(
        "cargo-deny",
        tc.cargo_deny.as_ref(),
        Status::Warn,
    ));
    checks.push(tool_check(
        "cargo-nextest",
        tc.cargo_nextest.as_ref(),
        Status::Warn,
    ));
    checks.push(tool_check(
        "cargo-fuzz",
        tc.cargo_fuzz.as_ref(),
        Status::Warn,
    ));
    checks.push(match &tc.tar {
        Some(v) => check("tar (mods)", Status::Ok, v.clone()),
        None => check(
            "tar (mods)",
            Status::Warn,
            if cfg!(windows) {
                "libarchive tar.exe not found (.zip still works; .7z/.rar need tar.exe)"
            } else {
                "bsdtar not found (.zip still works; install bsdtar / libarchive-tools for .7z/.rar)"
            },
        ),
    });

    checks.push(match inputs.config_file {
        Some(p) => check("config", Status::Ok, format!("using {}", p.display())),
        None => check(
            "config",
            Status::Warn,
            "no config/local.paths.toml found; using built-in defaults",
        ),
    });

    for root in &game_roots {
        let name = format!("game_root:{}", root.key);
        checks.push(if !root.exists {
            check(&name, Status::Fail, format!("missing: {}", root.path))
        } else if let Some(err) = &root.error {
            check(&name, Status::Fail, err.clone())
        } else if !root.layout_ok {
            check(
                &name,
                Status::Fail,
                format!(
                    "layout incomplete, missing: {}",
                    root.layout_missing.join(", ")
                ),
            )
        } else {
            check(
                &name,
                Status::Ok,
                format!(
                    "{} files, {}",
                    root.total_files,
                    human_bytes(root.total_bytes)
                ),
            )
        });
    }

    for root in &k2_roots {
        let name = format!("game_root:{}", root.key);
        checks.push(if !root.exists {
            // KotOR II is optional: an absent root is a note, never a failure.
            check(&name, Status::Warn, format!("not present: {}", root.path))
        } else if let Some(err) = &root.error {
            check(&name, Status::Fail, err.clone())
        } else if !root.layout_ok {
            check(
                &name,
                Status::Fail,
                format!(
                    "layout incomplete, missing: {}",
                    root.layout_missing.join(", ")
                ),
            )
        } else if root.exe_present == Some(false) {
            check(&name, Status::Warn, "swkotor2.exe not found")
        } else {
            check(
                &name,
                Status::Ok,
                format!(
                    "{} files, {}",
                    root.total_files,
                    human_bytes(root.total_bytes)
                ),
            )
        });
    }

    checks.push(if k1cp.present {
        check(
            "k1cp_release",
            Status::Ok,
            format!(
                "{} files{}",
                k1cp.files.unwrap_or(0),
                if k1cp.installlog_present {
                    ", installer log present"
                } else {
                    ", installer log not found"
                }
            ),
        )
    } else {
        check(
            "k1cp_release",
            Status::Fail,
            format!("missing: {}", k1cp.release_dir),
        )
    });
    checks.push(match &k1cp.hotfix {
        Some(h) => check("k1cp_hotfix", Status::Ok, format!("recorded: {h}")),
        None => check(
            "k1cp_hotfix",
            Status::Warn,
            "no k1cp_hotfix recorded in the config",
        ),
    });

    checks.push(if onedrive.lab_root_inside || onedrive.documents_inside {
        check(
            "onedrive",
            Status::Warn,
            "Documents/lab root is inside OneDrive: exclude private/, tools/ and target/ from sync (PLAN §2)",
        )
    } else {
        check("onedrive", Status::Ok, "lab root is not inside OneDrive")
    });

    let missing_repos: Vec<&str> = tools
        .iter()
        .filter(|t| !t.present)
        .map(|t| t.name.as_str())
        .collect();
    checks.push(if missing_repos.is_empty() {
        check(
            "tools",
            Status::Ok,
            format!(
                "{} reference repos present",
                tools.iter().filter(|t| t.present).count()
            ),
        )
    } else {
        check(
            "tools",
            Status::Warn,
            format!("missing reference repos: {}", missing_repos.join(", ")),
        )
    });

    // The check covers the active game's manifests only: a KotOR II run does not
    // vouch for KotOR I's manifests being fresh, nor the reverse.
    let game_manifests: Vec<&ManifestFileInfo> = manifests
        .files
        .iter()
        .filter(|f| crate::manifest::manifest_file_belongs_to(cfg.game, &f.name))
        .collect();
    let game_sha256_count = game_manifests
        .iter()
        .filter(|f| {
            Path::new(&f.name)
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("sha256"))
        })
        .count();
    checks.push(if game_sha256_count > 0 {
        let newest = game_manifests
            .iter()
            .filter_map(|f| f.age_secs)
            .min()
            .map_or_else(String::new, |a| format!(", newest {}", human_age(a)));
        check(
            "manifests",
            Status::Ok,
            format!("{game_sha256_count} manifest(s){newest}"),
        )
    } else {
        check(
            "manifests",
            Status::Warn,
            if cfg.game == GameId::K2 {
                "no KotOR II *.sha256 manifests; run `cotoroid-cli --game k2 manifest --write`"
            } else {
                "no *.sha256 manifests; run `cotoroid-cli manifest --write`"
            },
        )
    });

    checks.push(match &saves {
        Some(dirs) => check(
            "saves",
            Status::Ok,
            format!("{} subdirectories", dirs.len()),
        ),
        None => check(
            "saves",
            Status::Warn,
            format!("saves root missing: {}", cfg.saves_root.display()),
        ),
    });

    DoctorReport {
        toolchain: inputs.toolchain.clone(),
        config,
        game_roots,
        k2_roots,
        k1cp,
        onedrive,
        tools,
        manifests,
        saves,
        checks,
    }
}

/// Formats a byte count (binary units).
#[must_use]
pub fn human_bytes(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KiB", "MiB", "GiB", "TiB"];
    #[allow(clippy::cast_precision_loss)]
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit + 1 < UNITS.len() {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

/// Formats an age in seconds.
#[must_use]
pub fn human_age(secs: u64) -> String {
    match secs {
        0..=59 => format!("{secs}s ago"),
        60..=3599 => format!("{}m ago", secs / 60),
        3600..=86_399 => format!("{}h ago", secs / 3600),
        _ => format!("{}d ago", secs / 86_400),
    }
}

fn opt_count(count: Option<u64>) -> String {
    count.map_or_else(|| "-".to_owned(), |n| n.to_string())
}

/// Renders the report as text.
#[must_use]
pub fn render_text(report: &DoctorReport) -> String {
    let mut out = String::new();
    let w = &mut out;
    let tc = &report.toolchain;
    let show = |v: &Option<String>| v.clone().unwrap_or_else(|| "NOT FOUND".to_owned());

    let _ = writeln!(w, "== Toolchain ==");
    let _ = writeln!(w, "rustc          {}", show(&tc.rustc));
    let _ = writeln!(w, "cargo          {}", show(&tc.cargo));
    let _ = writeln!(w, "uv             {}", show(&tc.uv));
    let _ = writeln!(w, "cargo-deny     {}", show(&tc.cargo_deny));
    let _ = writeln!(w, "cargo-nextest  {}", show(&tc.cargo_nextest));
    let _ = writeln!(w, "cargo-fuzz     {}", show(&tc.cargo_fuzz));
    let _ = writeln!(w, "tar (mods)     {}", show(&tc.tar));

    let _ = writeln!(w, "\n== Configuration ==");
    let _ = writeln!(
        w,
        "config file    {}",
        report
            .config
            .file
            .as_deref()
            .unwrap_or("(none; built-in defaults)")
    );
    let _ = writeln!(
        w,
        "profile        {}   language {}",
        report.config.content_profile, report.config.language
    );
    for p in &report.config.paths {
        let _ = writeln!(
            w,
            "{:<18} {}  [{}]  ({})",
            p.key,
            p.path,
            if p.exists { "exists" } else { "MISSING" },
            p.source
        );
    }

    let _ = writeln!(w, "\n== Game roots ==");
    for root in &report.game_roots {
        render_root(w, root);
    }
    if !report.k2_roots.is_empty() {
        let _ = writeln!(
            w,
            "
== KotOR II =="
        );
        for root in &report.k2_roots {
            render_root(w, root);
        }
    }

    let _ = writeln!(w, "\n== K1CP ==");
    let k = &report.k1cp;
    let _ = writeln!(
        w,
        "release dir {}: {}   files {}   installer log {}",
        k.release_dir,
        if k.present { "present" } else { "MISSING" },
        opt_count(k.files),
        if k.installlog_present {
            "present"
        } else {
            "not found"
        }
    );
    let _ = writeln!(
        w,
        "version {}   hotfix {}",
        k.version.as_deref().unwrap_or("unknown"),
        k.hotfix.as_deref().unwrap_or("not recorded")
    );

    let _ = writeln!(w, "\n== OneDrive ==");
    let o = &report.onedrive;
    let _ = writeln!(
        w,
        "env: {}   lab root inside: {}   Documents inside: {}",
        if o.env.is_empty() {
            "(none)".to_owned()
        } else {
            o.env.join(", ")
        },
        o.lab_root_inside,
        o.documents_inside
    );

    let _ = writeln!(w, "\n== Reference repos ==");
    for t in &report.tools {
        let _ = writeln!(
            w,
            "{:<14} {}",
            t.name,
            if !t.present {
                "MISSING".to_owned()
            } else {
                t.head
                    .clone()
                    .unwrap_or_else(|| "present (HEAD unreadable)".to_owned())
            }
        );
    }

    let _ = writeln!(w, "\n== Manifests ==");
    let m = &report.manifests;
    let _ = writeln!(
        w,
        "{} ({}): {} *.sha256",
        m.dir,
        if m.present { "exists" } else { "MISSING" },
        m.sha256_count
    );
    for f in &m.files {
        let _ = writeln!(
            w,
            "  {:<32} {:>12}  {}",
            f.name,
            human_bytes(f.bytes),
            f.age_secs
                .map_or_else(|| "age unknown".to_owned(), human_age)
        );
    }

    let _ = writeln!(w, "\n== Saves ==");
    match &report.saves {
        Some(dirs) if dirs.is_empty() => {
            let _ = writeln!(w, "(no subdirectories)");
        }
        Some(dirs) => {
            for d in dirs {
                let _ = writeln!(w, "{:<40} {} files", d.name, d.files);
            }
        }
        None => {
            let _ = writeln!(w, "saves root missing");
        }
    }

    let _ = writeln!(w, "\n== Checks ==");
    for c in &report.checks {
        let tag = match c.status {
            Status::Ok => "ok  ",
            Status::Warn => "WARN",
            Status::Fail => "FAIL",
        };
        let _ = writeln!(w, "[{tag}] {:<28} {}", c.name, c.detail);
    }
    let failures = report
        .checks
        .iter()
        .filter(|c| c.status == Status::Fail)
        .count();
    let warnings = report
        .checks
        .iter()
        .filter(|c| c.status == Status::Warn)
        .count();
    let _ = writeln!(w, "\n{failures} failed, {warnings} warning(s)");
    out
}

fn render_root(w: &mut String, root: &GameRootInfo) {
    {
        let _ = writeln!(
            w,
            "{}: {}",
            root.key,
            if !root.exists {
                "MISSING".to_owned()
            } else if root.layout_ok {
                "layout OK".to_owned()
            } else {
                format!(
                    "layout INCOMPLETE (missing: {})",
                    root.layout_missing.join(", ")
                )
            }
        );
        if root.exists {
            let counts: Vec<String> = root
                .dir_file_counts
                .iter()
                .map(|(k, v)| format!("{k}={}", opt_count(*v)))
                .collect();
            let _ = writeln!(w, "  files: {}", counts.join(" "));
            let _ = writeln!(
                w,
                "  total: {} files, {}   saves/: {}   symlinks skipped: {}   edition hint: {}",
                root.total_files,
                human_bytes(root.total_bytes),
                opt_count(root.saves_files),
                root.skipped_symlinks,
                root.inferred_edition.as_deref().unwrap_or("none")
            );
            for p in &root.patches {
                let _ = writeln!(
                    w,
                    "  {}: {}",
                    p.name,
                    match &p.state {
                        PatchState::Found { version } => format!("found {version}"),
                        PatchState::FoundUnknownVersion => "found, unknown version".to_owned(),
                        PatchState::NotFound => "NOT FOUND".to_owned(),
                    }
                );
            }
            if let Some(err) = &root.error {
                let _ = writeln!(w, "  error: {err}");
            }
        }
    }
}

/// Renders the report as pretty JSON.
///
/// # Errors
///
/// Serialisation failure (not expected).
pub fn render_json(report: &DoctorReport) -> Result<String, serde_json::Error> {
    serde_json::to_string_pretty(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inside_check_is_component_wise_and_case_insensitive() {
        assert!(is_inside(
            Path::new("C:/Users/A/OneDrive/Documents/x"),
            Path::new("c:/users/a/onedrive")
        ));
        assert!(!is_inside(
            Path::new("C:/Users/A/OneDriveBackup/x"),
            Path::new("C:/Users/A/OneDrive")
        ));
        assert!(!is_inside(Path::new("C:/a"), Path::new("")));
    }

    #[test]
    fn human_formatting() {
        assert_eq!(human_bytes(512), "512 B");
        assert_eq!(human_bytes(1536), "1.5 KiB");
        assert_eq!(human_age(30), "30s ago");
        assert_eq!(human_age(7200), "2h ago");
        assert_eq!(human_age(3 * 86_400), "3d ago");
    }
}
