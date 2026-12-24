// SPDX-License-Identifier: GPL-3.0-or-later
//! Finding KotOR I candidates (`specs/installer.md` section 3.1).
//!
//! Order: Steam (every library, then the uninstall key), GOG, retail, common folders. The stored
//! install is the caller's first step and the folder picker the last
//! ([`FoundBy::Picked`]). Candidates are de-duplicated by case-insensitive
//! path, keeping the first source, and each must pass the install check.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use cotoroid_resources::GameId;

use crate::check::{check_install_for, content_root};
use crate::ids::{self, GameIds};
use crate::registry::{Hive, Registry};
use crate::vdf;

/// How an install was found. Serialised with a lowercase `kind` tag.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum FoundBy {
    /// A Steam app manifest in this library.
    Steam {
        /// The Steam library folder holding `steamapps`.
        library: PathBuf,
    },
    /// A GOG registry product key.
    Gog {
        /// The product subkey name.
        key: String,
    },
    /// The retail installer's registry key.
    Retail,
    /// A well-known folder name.
    CommonFolder,
    /// Chosen by the player.
    Picked,
}

impl FoundBy {
    /// The tag as serialised.
    #[must_use]
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Steam { .. } => "steam",
            Self::Gog { .. } => "gog",
            Self::Retail => "retail",
            Self::CommonFolder => "common_folder",
            Self::Picked => "picked",
        }
    }
}

/// A folder that passed the install check, and how it was found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Candidate {
    /// The game root.
    pub path: PathBuf,
    /// The first source that named it.
    pub found_by: FoundBy,
}

/// Normal form used to compare paths: on Windows lowercase with `\`
/// separators and no trailing `\`; on Unix preserves case and `/` separators
/// with trailing `/` trimmed (keeping `/` for root).
#[must_use]
pub fn normalize_path(path: &Path) -> String {
    #[cfg(windows)]
    {
        let s = path.to_string_lossy().replace('/', "\\").to_lowercase();
        s.trim_end_matches('\\').to_string()
    }
    #[cfg(not(windows))]
    {
        let s = path.to_string_lossy();
        let trimmed = s.trim_end_matches('/');
        if trimmed.is_empty() && s.starts_with('/') {
            "/".to_string()
        } else {
            trimmed.to_string()
        }
    }
}

#[cfg(unix)]
fn dir_identity(path: &Path) -> Option<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    fs::metadata(path).ok().map(|m| (m.dev(), m.ino()))
}

/// Finds KotOR I installs. `env` carries `ProgramFiles(x86)` / `ProgramFiles` on
/// Windows and `HOME` / `XDG_DATA_HOME` / `XDG_CONFIG_HOME` on Unix; `drives`
/// are fixed-drive roots such as `C:\` (see [`fixed_drives`]).
#[must_use]
pub fn discover(
    reg: &dyn Registry,
    env: &BTreeMap<String, String>,
    drives: &[PathBuf],
) -> Vec<Candidate> {
    discover_game(GameId::K1, reg, env, drives)
}

/// Finds installs of `game`; see [`discover`].
#[must_use]
pub fn discover_game(
    game: GameId,
    reg: &dyn Registry,
    env: &BTreeMap<String, String>,
    drives: &[PathBuf],
) -> Vec<Candidate> {
    let g = ids::ids(game);
    let mut raw: Vec<Candidate> = Vec::new();
    steam(g, reg, &mut raw);
    steam_uninstall(g, reg, &mut raw);
    if cfg!(not(windows)) {
        steam_unix_in(g, env, &mut raw);
    }
    gog(g, reg, &mut raw);
    if cfg!(not(windows)) {
        heroic_gog_in(g, env, &mut raw);
    }
    retail(g, reg, &mut raw);
    common_folders(g, env, drives, &mut raw);
    if cfg!(not(windows)) {
        unix_common_folders_in(g, env, &mut raw);
    }

    let mut seen = BTreeSet::new();
    #[cfg(unix)]
    let mut seen_ids = BTreeSet::new();
    raw.into_iter()
        .map(|c| Candidate {
            path: content_root(game, &c.path),
            ..c
        })
        .filter(|c| seen.insert(normalize_path(&c.path)))
        .filter(|c| check_install_for(game, &c.path).is_ok())
        .filter(|_c| {
            #[cfg(unix)]
            {
                dir_identity(&_c.path).is_none_or(|id| seen_ids.insert(id))
            }
            #[cfg(not(unix))]
            {
                true
            }
        })
        .collect()
}

fn steam(g: &GameIds, reg: &dyn Registry, out: &mut Vec<Candidate>) {
    let steam_root = reg
        .string(
            Hive::CurrentUser,
            ids::STEAM_USER_KEY,
            ids::STEAM_USER_VALUE,
        )
        .or_else(|| {
            reg.string(
                Hive::LocalMachine,
                ids::STEAM_MACHINE_KEY,
                ids::STEAM_MACHINE_VALUE,
            )
        })
        .filter(|s| !s.trim().is_empty());
    let Some(steam_root) = steam_root else {
        return;
    };
    // Steam stores its own folder lowercased with `/`; rebuilding it from its
    // components gives native separators. The library list comes first so
    // its spelling (Steam's own folder is library "0") is the one kept.
    let steam_root: PathBuf = Path::new(&steam_root).components().collect();
    scan_steam_root(g, &steam_root, out);
}

fn scan_steam_root(g: &GameIds, steam_root: &Path, out: &mut Vec<Candidate>) {
    let mut libraries = Vec::new();
    let steamapps = crate::fsutil::child_ci(steam_root, "steamapps")
        .unwrap_or_else(|| steam_root.join("steamapps"));
    if let Some(vdf_path) = crate::fsutil::child_ci(&steamapps, "libraryfolders.vdf")
        && let Some(parsed) = read_vdf(&vdf_path)
    {
        libraries.extend(library_paths(&parsed));
    }
    libraries.push(steam_root.to_path_buf());
    let mut seen = BTreeSet::new();
    let manifest = format!("appmanifest_{}.acf", g.steam_app_id);
    for library in libraries {
        if !seen.insert(normalize_path(&library)) {
            continue;
        }
        let lib_steamapps = crate::fsutil::child_ci(&library, "steamapps")
            .unwrap_or_else(|| library.join("steamapps"));
        let Some(acf_path) = crate::fsutil::child_ci(&lib_steamapps, &manifest) else {
            continue;
        };
        let Some(acf) = read_vdf(&acf_path) else {
            continue;
        };
        let Some(dir) = acf
            .get("AppState")
            .and_then(|s| s.get_str("installdir"))
            .filter(|d| !d.trim().is_empty())
        else {
            continue;
        };
        let common = crate::fsutil::child_ci(&lib_steamapps, "common")
            .unwrap_or_else(|| lib_steamapps.join("common"));
        let game_dir = crate::fsutil::child_ci(&common, dir).unwrap_or_else(|| common.join(dir));
        out.push(Candidate {
            path: game_dir,
            found_by: FoundBy::Steam { library },
        });
    }
}

fn abs_env_path(env: &BTreeMap<String, String>, key: &str) -> Option<PathBuf> {
    env.get(key)
        .filter(|v| !v.is_empty() && Path::new(v).is_absolute())
        .map(PathBuf::from)
}

fn home_dir(env: &BTreeMap<String, String>) -> Option<PathBuf> {
    env.get("HOME").filter(|v| !v.is_empty()).map(PathBuf::from)
}

fn steam_unix_in(g: &GameIds, env: &BTreeMap<String, String>, out: &mut Vec<Candidate>) {
    let home = home_dir(env);
    let data_home = abs_env_path(env, "XDG_DATA_HOME")
        .or_else(|| home.as_ref().map(|h| h.join(".local").join("share")));
    let mut roots = Vec::new();
    if let Some(data) = data_home {
        roots.push(data.join("Steam"));
        roots.push(data.join("steam"));
    }
    if let Some(h) = &home {
        roots.push(h.join(".steam").join("steam"));
        roots.push(h.join(".steam").join("root"));
        roots.push(
            h.join(".var")
                .join("app")
                .join("com.valvesoftware.Steam")
                .join(".local")
                .join("share")
                .join("Steam"),
        );
    }
    let mut seen_canon = BTreeSet::new();
    #[cfg(unix)]
    let mut seen_ids = BTreeSet::new();
    for root in roots {
        if !root.is_dir() {
            continue;
        }
        let key = fs::canonicalize(&root).unwrap_or_else(|_| root.clone());
        if !seen_canon.insert(key) {
            continue;
        }
        #[cfg(unix)]
        if let Some(id) = dir_identity(&root)
            && !seen_ids.insert(id)
        {
            continue;
        }
        scan_steam_root(g, &root, out);
    }
}

fn heroic_gog_in(g: &GameIds, env: &BTreeMap<String, String>, out: &mut Vec<Candidate>) {
    let home = home_dir(env);
    let config_home =
        abs_env_path(env, "XDG_CONFIG_HOME").or_else(|| home.as_ref().map(|h| h.join(".config")));
    let mut files = Vec::new();
    if let Some(cfg) = config_home {
        files.push(cfg.join("heroic").join("gog_store").join("installed.json"));
    }
    if let Some(h) = &home {
        files.push(
            h.join(".var")
                .join("app")
                .join("com.heroicgameslauncher.hgl")
                .join("config")
                .join("heroic")
                .join("gog_store")
                .join("installed.json"),
        );
    }
    for file in files {
        let Ok(bytes) = fs::read(&file) else {
            continue;
        };
        if bytes.len() > 4 * 1024 * 1024 {
            continue;
        }
        let Ok(json) = serde_json::from_slice::<serde_json::Value>(&bytes) else {
            continue;
        };
        let Some(installed) = json.get("installed").and_then(|v| v.as_array()) else {
            continue;
        };
        for entry in installed {
            if entry.get("appName").and_then(|v| v.as_str()) == Some(g.gog_product_id)
                && let Some(path) = entry
                    .get("install_path")
                    .and_then(|v| v.as_str())
                    .filter(|p| !p.trim().is_empty())
            {
                out.push(Candidate {
                    path: PathBuf::from(path),
                    found_by: FoundBy::Gog {
                        key: g.gog_product_id.into(),
                    },
                });
            }
        }
    }
}

fn unix_common_folders_in(g: &GameIds, env: &BTreeMap<String, String>, out: &mut Vec<Candidate>) {
    let Some(home) = home_dir(env) else {
        return;
    };
    for rel in g.unix_common_folder_names {
        let mut path = home.clone();
        for part in rel.split('/') {
            path.push(part);
        }
        out.push(Candidate {
            path,
            found_by: FoundBy::CommonFolder,
        });
    }
}

/// The Steam uninstall key: finds a game in a library the
/// manifests did not name. The library is the folder three levels up when the
/// path has the `steamappsmmon<name>` shape.
fn steam_uninstall(g: &GameIds, reg: &dyn Registry, out: &mut Vec<Candidate>) {
    for key in g.steam_uninstall_keys {
        let Some(path) = reg
            .string(Hive::LocalMachine, key, ids::STEAM_UNINSTALL_VALUE)
            .filter(|p| !p.trim().is_empty())
        else {
            continue;
        };
        let path = PathBuf::from(path.trim().trim_end_matches(['\\', '/']));
        let library = path
            .parent()
            .filter(|p| {
                p.file_name()
                    .is_some_and(|n| n.eq_ignore_ascii_case("common"))
            })
            .and_then(Path::parent)
            .filter(|p| {
                p.file_name()
                    .is_some_and(|n| n.eq_ignore_ascii_case("steamapps"))
            })
            .and_then(Path::parent)
            .map_or_else(|| path.clone(), Path::to_path_buf);
        out.push(Candidate {
            path,
            found_by: FoundBy::Steam { library },
        });
    }
}

/// Library paths from a parsed `libraryfolders.vdf`: the current layout
/// (`"0" { "path" ... }`) and the old one (`"1" "D:\\Lib"`).
fn library_paths(parsed: &vdf::Value) -> Vec<PathBuf> {
    let Some(root) = parsed.get("libraryfolders") else {
        return Vec::new();
    };
    root.entries()
        .iter()
        .filter(|(k, _)| !k.is_empty() && k.chars().all(|c| c.is_ascii_digit()))
        .filter_map(|(_, v)| match v {
            vdf::Value::Str(s) => Some(s.as_str()),
            vdf::Value::Object(_) => v.get_str("path"),
        })
        .filter(|p| !p.trim().is_empty())
        .map(PathBuf::from)
        .collect()
}

fn read_vdf(path: &Path) -> Option<vdf::Value> {
    let bytes = fs::read(path).ok()?;
    if bytes.len() > 4 * 1024 * 1024 {
        return None;
    }
    vdf::parse(&String::from_utf8_lossy(&bytes)).ok()
}

fn gog(g: &GameIds, reg: &dyn Registry, out: &mut Vec<Candidate>) {
    for root in [ids::GOG_ROOT_KEY, ids::GOG_ROOT_KEY_NATIVE] {
        // The known product first, then whatever else the key lists.
        let mut subs = reg.subkeys(Hive::LocalMachine, root);
        subs.sort_by_key(|s| s != g.gog_product_id);
        for sub in subs {
            let key = format!("{root}\\{sub}");
            if let Some(path) = reg
                .string(Hive::LocalMachine, &key, ids::GOG_PATH_VALUE)
                .filter(|p| !p.trim().is_empty())
            {
                out.push(Candidate {
                    path: PathBuf::from(path),
                    found_by: FoundBy::Gog { key: sub },
                });
            }
        }
    }
}

fn retail(g: &GameIds, reg: &dyn Registry, out: &mut Vec<Candidate>) {
    for key in g.retail_keys {
        if let Some(path) = reg
            .string(Hive::LocalMachine, key, ids::RETAIL_PATH_VALUE)
            .filter(|p| !p.trim().is_empty())
        {
            out.push(Candidate {
                path: PathBuf::from(path),
                found_by: FoundBy::Retail,
            });
        }
    }
}

fn common_folders(
    g: &GameIds,
    env: &BTreeMap<String, String>,
    drives: &[PathBuf],
    out: &mut Vec<Candidate>,
) {
    let mut bases: Vec<PathBuf> = Vec::new();
    for name in ids::PROGRAM_FILES_ENV {
        if let Some(v) = env.get(*name).filter(|v| !v.is_empty()) {
            bases.push(PathBuf::from(v));
        }
    }
    for drive in drives {
        for pf in ids::PROGRAM_FILES_DIRS {
            bases.push(drive.join(pf));
        }
    }
    for base in bases {
        for name in g.common_folder_names {
            let mut path = base.clone();
            for part in name.split('\\') {
                path.push(part);
            }
            out.push(Candidate {
                path,
                found_by: FoundBy::CommonFolder,
            });
        }
    }
}

/// Fixed local drives as roots such as `C:\`. Empty off Windows.
#[must_use]
pub fn fixed_drives() -> Vec<PathBuf> {
    #[cfg(windows)]
    {
        crate::sys::fixed_drives()
    }
    #[cfg(not(windows))]
    {
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::registry::FakeRegistry;
    use crate::testutil::{Spec, make_install};

    fn esc(p: &Path) -> String {
        p.to_string_lossy().replace('\\', "\\\\")
    }

    fn write(path: &Path, text: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    #[test]
    fn steam_manifest_in_the_second_library() {
        let t = tempfile::tempdir().unwrap();
        let steam = t.path().join("Steam");
        let lib2 = t.path().join("Lib2");
        write(
            &steam.join("steamapps").join("libraryfolders.vdf"),
            &format!(
                "\"libraryfolders\"\n{{\n \"0\" {{ \"path\" \"{}\" }}\n \"1\" {{ \"path\" \"{}\" }}\n}}",
                esc(&steam),
                esc(&lib2)
            ),
        );
        write(
            &lib2.join("steamapps").join("appmanifest_32370.acf"),
            "\"AppState\" { \"appid\" \"32370\" \"installdir\" \"swkotor\" }",
        );
        let game = lib2.join("steamapps").join("common").join("swkotor");
        make_install(&game, &Spec::default());

        let mut reg = FakeRegistry::new();
        reg.set(
            Hive::CurrentUser,
            ids::STEAM_USER_KEY,
            ids::STEAM_USER_VALUE,
            &steam.to_string_lossy().replace('\\', "/"),
        );
        let found = discover(&reg, &BTreeMap::new(), &[]);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].path, game);
        assert_eq!(found[0].found_by, FoundBy::Steam { library: lib2 });
    }

    #[test]
    fn steam_falls_back_to_the_machine_key_and_old_vdf_layout() {
        let t = tempfile::tempdir().unwrap();
        let steam = t.path().join("Steam");
        let lib2 = t.path().join("Old");
        write(
            &steam.join("steamapps").join("libraryfolders.vdf"),
            &format!(
                "\"LibraryFolders\" {{ \"TimeNextStatsReport\" \"1\" \"1\" \"{}\" }}",
                esc(&lib2)
            ),
        );
        write(
            &steam.join("steamapps").join("appmanifest_32370.acf"),
            "\"AppState\" { \"installdir\" \"KOTOR\" }",
        );
        make_install(
            &steam.join("steamapps").join("common").join("KOTOR"),
            &Spec::default(),
        );
        let mut reg = FakeRegistry::new();
        reg.set(
            Hive::LocalMachine,
            ids::STEAM_MACHINE_KEY,
            ids::STEAM_MACHINE_VALUE,
            &steam.to_string_lossy(),
        );
        let found = discover(&reg, &BTreeMap::new(), &[]);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].found_by.kind(), "steam");
    }

    #[test]
    fn gog_subkeys_are_enumerated_and_non_games_dropped() {
        let t = tempfile::tempdir().unwrap();
        let game = t.path().join("gog");
        make_install(&game, &Spec::default());
        let mut reg = FakeRegistry::new();
        let root = ids::GOG_ROOT_KEY;
        reg.set(
            Hive::LocalMachine,
            &format!("{root}\\111"),
            "path",
            &t.path().join("other").to_string_lossy(),
        );
        reg.set(
            Hive::LocalMachine,
            &format!("{root}\\222"),
            "path",
            &game.to_string_lossy(),
        );
        let found = discover(&reg, &BTreeMap::new(), &[]);
        assert_eq!(
            found,
            vec![Candidate {
                path: game,
                found_by: FoundBy::Gog { key: "222".into() }
            }]
        );
    }

    #[test]
    fn steam_uninstall_key_finds_a_game_the_manifests_miss() {
        let t = tempfile::tempdir().unwrap();
        let game = t
            .path()
            .join("SteamLib")
            .join("steamapps")
            .join("common")
            .join("swkotor");
        make_install(&game, &Spec::default());
        let mut reg = FakeRegistry::new();
        reg.set(
            Hive::LocalMachine,
            ids::STEAM_UNINSTALL_KEY,
            ids::STEAM_UNINSTALL_VALUE,
            &format!("{}\\", game.to_string_lossy()),
        );
        let found = discover(&reg, &BTreeMap::new(), &[]);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].path, game);
        assert_eq!(
            found[0].found_by,
            FoundBy::Steam {
                library: t.path().join("SteamLib")
            }
        );
    }

    #[test]
    fn the_known_gog_product_id_is_tried_first() {
        let t = tempfile::tempdir().unwrap();
        let (a, b) = (t.path().join("a"), t.path().join("b"));
        make_install(&a, &Spec::default());
        make_install(&b, &Spec::default());
        let mut reg = FakeRegistry::new();
        let root = ids::GOG_ROOT_KEY;
        reg.set(
            Hive::LocalMachine,
            &format!("{root}\\111"),
            "path",
            &a.to_string_lossy(),
        );
        reg.set(
            Hive::LocalMachine,
            &format!("{root}\\{}", ids::GOG_PRODUCT_ID),
            "path",
            &b.to_string_lossy(),
        );
        let found = discover(&reg, &BTreeMap::new(), &[]);
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].path, b);
        assert_eq!(
            found[0].found_by,
            FoundBy::Gog {
                key: ids::GOG_PRODUCT_ID.into()
            }
        );
    }

    #[test]
    fn retail_key_and_dedup_keeps_the_first_source() {
        let t = tempfile::tempdir().unwrap();
        let game = t.path().join("retail");
        make_install(&game, &Spec::default());
        let mut reg = FakeRegistry::new();
        reg.set(
            Hive::LocalMachine,
            ids::RETAIL_KEYS[1],
            "Path",
            &game.to_string_lossy(),
        );
        // The same folder through GOG with a trailing separator (and different case on Windows).
        let duplicate = if cfg!(windows) {
            format!("{}\\", game.to_string_lossy().to_uppercase())
        } else {
            format!("{}/", game.to_string_lossy())
        };
        reg.set(
            Hive::LocalMachine,
            &format!("{}\\9", ids::GOG_ROOT_KEY),
            "path",
            &duplicate,
        );
        let found = discover(&reg, &BTreeMap::new(), &[]);
        assert_eq!(found.len(), 1);
        // GOG is searched before retail, so it keeps the install.
        assert_eq!(found[0].found_by.kind(), "gog");

        let mut reg = FakeRegistry::new();
        reg.set(
            Hive::LocalMachine,
            ids::RETAIL_KEYS[0],
            "Path",
            &game.to_string_lossy(),
        );
        let found = discover(&reg, &BTreeMap::new(), &[]);
        assert_eq!(found[0].found_by, FoundBy::Retail);
    }

    #[test]
    fn normalize_path_trims_separators_and_respects_platform_case() {
        assert_eq!(
            normalize_path(Path::new("/")),
            if cfg!(windows) { "" } else { "/" }
        );
        let n = normalize_path(Path::new("/home/User/KotOR/"));
        if cfg!(windows) {
            assert_eq!(n, r"\home\user\kotor");
        } else {
            assert_eq!(n, "/home/User/KotOR");
        }
    }

    #[test]
    fn unix_steam_and_flatpak_discovery() {
        let t = tempfile::tempdir().unwrap();
        let home = t.path().join("home");
        let steam = home.join(".local").join("share").join("Steam");
        let lib2 = t.path().join("extra_lib");
        write(
            &steam.join("steamapps").join("libraryfolders.vdf"),
            &format!(
                "\"libraryfolders\" {{ \"0\" {{ \"path\" \"{}\" }} \"1\" {{ \"path\" \"{}\" }} }}",
                esc(&steam),
                esc(&lib2)
            ),
        );
        write(
            &lib2.join("steamapps").join("appmanifest_32370.acf"),
            "\"AppState\" { \"appid\" \"32370\" \"installdir\" \"swkotor\" }",
        );
        let game = lib2.join("steamapps").join("common").join("swkotor");
        make_install(&game, &Spec::default());

        let flatpak_steam = home.join(".var/app/com.valvesoftware.Steam/.local/share/Steam");
        let flatpak_game = flatpak_steam.join("steamapps/common/swkotor");
        write(
            &flatpak_steam.join("steamapps/appmanifest_32370.acf"),
            "\"AppState\" { \"appid\" \"32370\" \"installdir\" \"swkotor\" }",
        );
        make_install(&flatpak_game, &Spec::default());

        let env = BTreeMap::from([("HOME".into(), home.to_string_lossy().into_owned())]);
        let mut out = Vec::new();
        steam_unix_in(ids::ids(GameId::K1), &env, &mut out);
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].path, game);
        assert_eq!(out[1].path, flatpak_game);
    }

    #[test]
    fn unix_heroic_gog_and_common_folders() {
        let t = tempfile::tempdir().unwrap();
        let home = t.path().join("home");
        let gog_game = t.path().join("heroic_kotor");
        make_install(&gog_game, &Spec::default());
        write(
            &home.join(".config/heroic/gog_store/installed.json"),
            &serde_json::json!({
                "installed": [
                    {"appName": "999999", "install_path": t.path().join("other")},
                    {"appName": ids::GOG_PRODUCT_ID, "install_path": gog_game},
                ]
            })
            .to_string(),
        );
        let common_game = home.join("Games/Heroic/Star Wars - KotOR");
        make_install(&common_game, &Spec::default());

        let env = BTreeMap::from([("HOME".into(), home.to_string_lossy().into_owned())]);
        let mut gog_out = Vec::new();
        heroic_gog_in(ids::ids(GameId::K1), &env, &mut gog_out);
        assert_eq!(
            gog_out,
            vec![Candidate {
                path: gog_game.clone(),
                found_by: FoundBy::Gog {
                    key: ids::GOG_PRODUCT_ID.into(),
                },
            }]
        );

        let mut common_out = Vec::new();
        unix_common_folders_in(ids::ids(GameId::K1), &env, &mut common_out);
        assert!(common_out.iter().any(|c| c.path == common_game));

        if cfg!(not(windows)) {
            let discovered = discover(&FakeRegistry::new(), &env, &[]);
            assert_eq!(discovered.len(), 2);
            assert_eq!(discovered[0].path, gog_game);
            assert_eq!(discovered[1].path, common_game);
        }
    }

    #[test]
    fn common_folders_on_a_drive_and_through_the_environment() {
        let t = tempfile::tempdir().unwrap();
        let drive = t.path().join("D");
        let game = drive
            .join("Program Files (x86)")
            .join("LucasArts")
            .join("SWKotOR");
        make_install(&game, &Spec::default());
        let found = discover(&FakeRegistry::new(), &BTreeMap::new(), &[drive]);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].found_by, FoundBy::CommonFolder);

        let pf = t.path().join("PF");
        make_install(
            &pf.join("GOG Games").join("Star Wars - KotOR"),
            &Spec::default(),
        );
        let mut env = BTreeMap::new();
        env.insert(
            "ProgramFiles".to_string(),
            pf.to_string_lossy().into_owned(),
        );
        assert_eq!(discover(&FakeRegistry::new(), &env, &[]).len(), 1);
    }

    #[test]
    fn a_candidate_that_fails_the_check_is_dropped() {
        let t = tempfile::tempdir().unwrap();
        let game = t.path().join("broken");
        make_install(&game, &Spec::default());
        fs::remove_file(game.join("chitin.key")).unwrap();
        let mut reg = FakeRegistry::new();
        reg.set(
            Hive::LocalMachine,
            ids::RETAIL_KEYS[0],
            "Path",
            &game.to_string_lossy(),
        );
        assert!(discover(&reg, &BTreeMap::new(), &[]).is_empty());
    }

    #[test]
    fn found_by_serialises_with_a_lowercase_tag() {
        let s = toml::to_string(&Candidate {
            path: PathBuf::from("x"),
            found_by: FoundBy::CommonFolder,
        })
        .unwrap();
        assert!(s.contains("kind = \"common_folder\""), "{s}");
        let back: Candidate = toml::from_str(&s).unwrap();
        assert_eq!(back.found_by, FoundBy::CommonFolder);
    }

    #[cfg(unix)]
    #[test]
    fn discover_deduplicates_symlink_aliases_to_the_same_directory() {
        let t = tempfile::tempdir().unwrap();
        let home = t.path().join("home");
        let steam_real = home.join(".local/share/Steam");
        let steam_alias = home.join(".steam/root");
        let game = steam_real.join("steamapps/common/swkotor");
        make_install(&game, &Spec::default());
        write(
            &steam_real.join("steamapps/libraryfolders.vdf"),
            &format!(
                "\"libraryfolders\" {{ \"0\" {{ \"path\" \"{}\" }} }}",
                esc(&steam_real)
            ),
        );
        write(
            &steam_real.join("steamapps/appmanifest_32370.acf"),
            "\"AppState\" { \"installdir\" \"swkotor\" }",
        );
        fs::create_dir_all(steam_alias.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(&steam_real, &steam_alias).unwrap();

        let env = BTreeMap::from([("HOME".into(), home.to_string_lossy().into_owned())]);
        let found = discover(&FakeRegistry::new(), &env, &[]);
        assert_eq!(found.len(), 1);
    }
}

#[cfg(test)]
mod k2_tests {
    use super::*;
    use crate::registry::FakeRegistry;
    use crate::testutil::{Spec, make_k2_install};

    #[test]
    fn k2_steam_manifest_208580_is_found_and_k1_discovery_ignores_it() {
        let t = tempfile::tempdir().unwrap();
        let steam = t.path().join("Steam");
        let acf = steam.join("steamapps").join("appmanifest_208580.acf");
        fs::create_dir_all(acf.parent().unwrap()).unwrap();
        fs::write(
            &acf,
            "\"AppState\" { \"appid\" \"208580\" \"installdir\" \"Knights of the Old Republic II\" }",
        )
        .unwrap();
        let game = steam
            .join("steamapps")
            .join("common")
            .join("Knights of the Old Republic II");
        make_k2_install(&game, &Spec::default());
        let mut reg = FakeRegistry::new();
        reg.set(
            Hive::CurrentUser,
            ids::STEAM_USER_KEY,
            ids::STEAM_USER_VALUE,
            &steam.to_string_lossy().replace('\\', "/"),
        );
        let found = discover_game(GameId::K2, &reg, &BTreeMap::new(), &[]);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].path, game);
        assert_eq!(found[0].found_by, FoundBy::Steam { library: steam });
        assert!(discover(&reg, &BTreeMap::new(), &[]).is_empty());
    }

    #[test]
    fn steams_native_linux_build_is_found_in_its_steamassets_folder() {
        let t = tempfile::tempdir().unwrap();
        let steam = t.path().join("Steam");
        let acf = steam.join("steamapps").join("appmanifest_208580.acf");
        fs::create_dir_all(acf.parent().unwrap()).unwrap();
        fs::write(
            &acf,
            "\"AppState\" { \"appid\" \"208580\" \"installdir\" \"Knights of the Old Republic II\" }",
        )
        .unwrap();
        let assets = steam
            .join("steamapps")
            .join("common")
            .join("Knights of the Old Republic II")
            .join("steamassets");
        make_k2_install(&assets, &Spec::default());
        fs::remove_file(assets.join("swkotor2.exe")).unwrap();
        let mut found = Vec::new();
        scan_steam_root(ids::ids(GameId::K2), &steam, &mut found);
        assert_eq!(content_root(GameId::K2, &found[0].path), assets);
        let mut reg = FakeRegistry::new();
        reg.set(
            Hive::CurrentUser,
            ids::STEAM_USER_KEY,
            ids::STEAM_USER_VALUE,
            &steam.to_string_lossy().replace('\\', "/"),
        );
        let found = discover_game(GameId::K2, &reg, &BTreeMap::new(), &[]);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].path, assets);
        assert_eq!(found[0].found_by, FoundBy::Steam { library: steam });
    }

    #[test]
    fn k2_gog_product_id_is_looked_at_first() {
        let t = tempfile::tempdir().unwrap();
        let game = t.path().join("kotor2");
        make_k2_install(&game, &Spec::default());
        let mut reg = FakeRegistry::new();
        reg.set(
            Hive::LocalMachine,
            &format!("{}\\1421404581", ids::GOG_ROOT_KEY),
            ids::GOG_PATH_VALUE,
            &game.to_string_lossy(),
        );
        let found = discover_game(GameId::K2, &reg, &BTreeMap::new(), &[]);
        assert_eq!(found.len(), 1);
        assert_eq!(
            found[0].found_by,
            FoundBy::Gog {
                key: "1421404581".into()
            }
        );
    }

    #[test]
    fn k2_retail_key_and_common_folder() {
        let t = tempfile::tempdir().unwrap();
        let retail = t.path().join("retail");
        make_k2_install(&retail, &Spec::default());
        let mut reg = FakeRegistry::new();
        reg.set(
            Hive::LocalMachine,
            ids::ids(GameId::K2).retail_keys[0],
            ids::RETAIL_PATH_VALUE,
            &retail.to_string_lossy(),
        );
        let found = discover_game(GameId::K2, &reg, &BTreeMap::new(), &[]);
        assert_eq!(found[0].found_by, FoundBy::Retail);

        let drive = t.path().join("D");
        let common = drive
            .join("Program Files")
            .join("LucasArts")
            .join("SWKotOR2");
        make_k2_install(&common, &Spec::default());
        let found = discover_game(GameId::K2, &FakeRegistry::new(), &BTreeMap::new(), &[drive]);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].found_by, FoundBy::CommonFolder);
    }
}
