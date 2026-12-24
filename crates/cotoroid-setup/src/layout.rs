// SPDX-License-Identifier: GPL-3.0-or-later
//! Where a released Cotoroid keeps its files (`specs/installer.md` section 5).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use cotoroid_resources::GameId;

/// The shipped folder layout. Every root is injectable.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShippedLayout {
    /// `%LOCALAPPDATA%\Cotoroid` on Windows; `${XDG_DATA_HOME:-$HOME/.local/share}/cotoroid` on Unix.
    pub data_root: PathBuf,
    /// `<data_root>\config` on Windows; `${XDG_CONFIG_HOME:-$HOME/.config}/cotoroid` on Unix.
    pub config_dir: PathBuf,
    /// `<data_root>\caches` on Windows; `${XDG_CACHE_HOME:-$HOME/.cache}/cotoroid` on Unix.
    pub cache_root: PathBuf,
    /// KotOR I's mods, `<data_root>/mods/k1`; KotOR II's are beside it in
    /// `mods/k2` ([`ShippedLayout::for_game`]).
    pub mods_root: PathBuf,
    /// `<data_root>/logs`.
    pub logs_dir: PathBuf,
    /// KotOR I's saves, `%USERPROFILE%\Saved Games\Cotoroid\k1` on Windows,
    /// `<data_root>/saves/k1` on Unix; KotOR II's are beside it in `k2`
    /// ([`ShippedLayout::for_game`]).
    pub saves_dir: PathBuf,
}

fn env_ci<'a>(env: &'a BTreeMap<String, String>, name: &str) -> Option<&'a str> {
    env.iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.as_str())
        .filter(|v| !v.is_empty())
}

fn xdg_dir(
    env: &BTreeMap<String, String>,
    key: &str,
    home: Option<&Path>,
    fallback_rel: &str,
) -> Option<PathBuf> {
    if let Some(val) = env.get(key).filter(|v| !v.is_empty())
        && Path::new(val).is_absolute()
    {
        return Some(PathBuf::from(val));
    }
    home.map(|h| h.join(fallback_rel))
}

impl ShippedLayout {
    /// From the Windows environment (`LOCALAPPDATA`, `USERPROFILE`). `None` when
    /// either is missing or empty.
    #[must_use]
    pub fn from_env_windows(env: &BTreeMap<String, String>) -> Option<Self> {
        let local = PathBuf::from(env_ci(env, "LOCALAPPDATA")?);
        let profile = PathBuf::from(env_ci(env, "USERPROFILE")?);
        Some(Self::build(
            local.join("Cotoroid"),
            profile.join("Saved Games").join("Cotoroid"),
        ))
    }

    /// From the Unix XDG environment (`XDG_CONFIG_HOME`, `XDG_CACHE_HOME`,
    /// `XDG_DATA_HOME`, `HOME`). Non-absolute `XDG_*` values are ignored per
    /// the XDG Base Directory specification.
    #[must_use]
    pub fn from_env_unix(env: &BTreeMap<String, String>) -> Option<Self> {
        let home = env.get("HOME").filter(|v| !v.is_empty()).map(PathBuf::from);
        let config_dir =
            xdg_dir(env, "XDG_CONFIG_HOME", home.as_deref(), ".config")?.join("cotoroid");
        let cache_root =
            xdg_dir(env, "XDG_CACHE_HOME", home.as_deref(), ".cache")?.join("cotoroid");
        let data_root =
            xdg_dir(env, "XDG_DATA_HOME", home.as_deref(), ".local/share")?.join("cotoroid");
        Some(Self {
            config_dir,
            cache_root,
            mods_root: data_root.join("mods").join(GameId::K1.as_str()),
            logs_dir: data_root.join("logs"),
            saves_dir: data_root.join("saves").join(GameId::K1.as_str()),
            data_root,
        })
    }

    /// From the process environment for the active platform.
    #[must_use]
    pub fn from_env(env: &BTreeMap<String, String>) -> Option<Self> {
        #[cfg(windows)]
        {
            Self::from_env_windows(env)
        }
        #[cfg(not(windows))]
        {
            Self::from_env_unix(env)
        }
    }

    /// Everything under one folder, for tests: data in `<root>\Local\Cotoroid`,
    /// saves in `<root>\Saved Games\Cotoroid\k1` and `\k2`.
    #[must_use]
    pub fn under(root: &Path) -> Self {
        Self::build(
            root.join("Local").join("Cotoroid"),
            root.join("Saved Games").join("Cotoroid"),
        )
    }

    fn build(data_root: PathBuf, saves_parent: PathBuf) -> Self {
        Self {
            config_dir: data_root.join("config"),
            cache_root: data_root.join("caches"),
            mods_root: data_root.join("mods").join(GameId::K1.as_str()),
            logs_dir: data_root.join("logs"),
            data_root,
            saves_dir: saves_parent.join(GameId::K1.as_str()),
        }
    }

    /// The layout `game` uses. KotOR I's is this layout. KotOR II's gets its
    /// own `k2` folder for mods (`<data_root>/mods/k2`) and saves
    /// (`Saved Games\Cotoroid\k2` on Windows). Caches are
    /// `<cache_root>/k2`, which the resolver derives itself, so `cache_root`
    /// stays the shared root.
    #[must_use]
    pub fn for_game(&self, game: GameId) -> Self {
        match game {
            GameId::K1 => self.clone(),
            GameId::K2 => Self {
                mods_root: self.mods_parent().join(GameId::K2.as_str()),
                saves_dir: self.saves_parent().join(GameId::K2.as_str()),
                ..self.clone()
            },
        }
    }

    /// The folder that holds one mods folder per game, `<data_root>/mods`.
    /// It used to be KotOR I's mods folder itself.
    #[must_use]
    pub fn mods_parent(&self) -> PathBuf {
        self.data_root.join("mods")
    }

    /// The folder that holds one saves folder per game, `Saved Games\Cotoroid`
    /// on Windows. It used to be KotOR I's saves folder itself.
    #[must_use]
    pub fn saves_parent(&self) -> PathBuf {
        self.saves_dir
            .parent()
            .map_or_else(|| self.saves_dir.clone(), Path::to_path_buf)
    }

    /// The stored-install file of `game`: `install.toml` for KotOR I,
    /// `install.k2.toml` for KotOR II.
    #[must_use]
    pub fn install_file_for(&self, game: GameId) -> PathBuf {
        match game {
            GameId::K1 => self.install_file(),
            GameId::K2 => self.config_dir.join("install.k2.toml"),
        }
    }

    /// The mod list of `game`: `mods.toml`, or `mods.k2.toml` for KotOR II.
    #[must_use]
    pub fn mod_list_file_for(&self, game: GameId) -> PathBuf {
        match game {
            GameId::K1 => self.mod_list_file(),
            GameId::K2 => self.config_dir.join("mods.k2.toml"),
        }
    }

    /// Playtest logs of `game`: `logs/playtest`, or `logs/playtest/k2`.
    #[must_use]
    pub fn playtest_logs_for(&self, game: GameId) -> PathBuf {
        match game {
            GameId::K1 => self.playtest_logs(),
            GameId::K2 => self.playtest_logs().join(GameId::K2.as_str()),
        }
    }

    /// `config\paths.toml`, the file the runtime reads.
    #[must_use]
    pub fn paths_file(&self) -> PathBuf {
        self.config_dir.join("paths.toml")
    }

    /// `config\install.toml`, the stored install.
    #[must_use]
    pub fn install_file(&self) -> PathBuf {
        self.config_dir.join("install.toml")
    }

    /// `config\mods.toml`, the mod list.
    #[must_use]
    pub fn mod_list_file(&self) -> PathBuf {
        self.config_dir.join("mods.toml")
    }

    /// The saves index folder; never inside the game folder.
    #[must_use]
    pub fn saves_index(&self) -> PathBuf {
        self.data_root.join("saves-index")
    }

    /// Hash manifests and install records.
    #[must_use]
    pub fn manifest_root(&self) -> PathBuf {
        self.data_root.join("manifests")
    }

    /// Playtest logs.
    #[must_use]
    pub fn playtest_logs(&self) -> PathBuf {
        self.logs_dir.join("playtest")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn from_env_and_under() {
        let mut win_env = BTreeMap::new();
        assert!(ShippedLayout::from_env_windows(&win_env).is_none());
        win_env.insert("LocalAppData".into(), r"C:\Users\p\AppData\Local".into()); // pointer-scan: allow
        assert!(ShippedLayout::from_env_windows(&win_env).is_none());
        win_env.insert("USERPROFILE".into(), r"C:\Users\p".into()); // pointer-scan: allow
        let l = ShippedLayout::from_env_windows(&win_env).unwrap();
        assert!(l.data_root.ends_with("Cotoroid"));
        assert!(
            l.saves_dir
                .ends_with(Path::new("Saved Games").join("Cotoroid").join("k1"))
        );
        assert_eq!(l.paths_file(), l.config_dir.join("paths.toml"));
        assert_eq!(l.install_file(), l.config_dir.join("install.toml"));

        let mut unix_env = BTreeMap::new();
        assert!(ShippedLayout::from_env_unix(&unix_env).is_none());
        unix_env.insert("HOME".into(), "/home/p".into());
        let ul = ShippedLayout::from_env_unix(&unix_env).unwrap();
        assert_eq!(ul.config_dir, PathBuf::from("/home/p/.config/cotoroid"));
        assert_eq!(ul.cache_root, PathBuf::from("/home/p/.cache/cotoroid"));
        assert_eq!(ul.data_root, PathBuf::from("/home/p/.local/share/cotoroid"));
        assert_eq!(
            ul.saves_dir,
            PathBuf::from("/home/p/.local/share/cotoroid/saves/k1")
        );
        assert_eq!(
            ul.mods_root,
            PathBuf::from("/home/p/.local/share/cotoroid/mods/k1")
        );
        assert_eq!(
            ul.logs_dir,
            PathBuf::from("/home/p/.local/share/cotoroid/logs")
        );
        assert_eq!(
            ul.paths_file(),
            PathBuf::from("/home/p/.config/cotoroid/paths.toml")
        );

        // Explicit absolute XDG dirs override HOME; relative ones are ignored.
        // `/tmp/cfg` is not absolute on Windows, so this half is Unix-only.
        #[cfg(unix)]
        {
            unix_env.insert("XDG_CONFIG_HOME".into(), "/tmp/cfg".into());
            unix_env.insert("XDG_CACHE_HOME".into(), "relative/cache".into());
            unix_env.insert("XDG_DATA_HOME".into(), "/tmp/data".into());
            let ul2 = ShippedLayout::from_env_unix(&unix_env).unwrap();
            assert_eq!(ul2.config_dir, PathBuf::from("/tmp/cfg/cotoroid"));
            assert_eq!(ul2.cache_root, PathBuf::from("/home/p/.cache/cotoroid"));
            assert_eq!(ul2.data_root, PathBuf::from("/tmp/data/cotoroid"));
        }

        let u = ShippedLayout::under(Path::new("t"));
        assert!(u.cache_root.starts_with("t"));
        assert!(u.mods_root.starts_with(&u.data_root));
    }
}

#[cfg(test)]
mod k2_tests {
    use super::*;

    #[test]
    fn k2_gets_its_own_subfolders_and_k1_is_unchanged() {
        let l = ShippedLayout::under(Path::new("t"));
        assert_eq!(l.for_game(GameId::K1), l);
        let k2 = l.for_game(GameId::K2);
        assert_eq!(l.mods_root, l.data_root.join("mods").join("k1"));
        assert_eq!(k2.mods_root, l.data_root.join("mods").join("k2"));
        assert_eq!(l.saves_dir, l.saves_parent().join("k1"));
        assert_eq!(k2.saves_dir, l.saves_parent().join("k2"));
        assert_eq!(k2.cache_root, l.cache_root);
        assert_eq!(l.install_file_for(GameId::K1), l.install_file());
        assert_eq!(
            l.install_file_for(GameId::K2),
            l.config_dir.join("install.k2.toml")
        );
        assert_eq!(l.mod_list_file_for(GameId::K1), l.mod_list_file());
        assert_eq!(
            l.playtest_logs_for(GameId::K2),
            l.playtest_logs().join("k2")
        );
    }
}
