// SPDX-License-Identifier: GPL-3.0-or-later

//! Local path configuration (`config/local.paths.toml`) and its resolver.
//!
//! Precedence, lowest to highest: built-in defaults, the config file,
//! environment variables, explicit CLI flags.
//!
//! | Environment variable | Overrides                                   |
//! |----------------------|---------------------------------------------|
//! | `KOTOR_LAB_ROOT`     | `lab_root`                                  |
//! | `KOTOR_GAME_ROOT`    | the active profile's install root           |
//! | `KOTOR_K1CP_ROOT`    | `k1cp_release`                              |
//! | `COTOROID_K2`        | `[k2] enabled` (`1`/`true`/`0`/`false`)     |
//!
//! [`resolve`] is a pure function of its inputs: the parsed file, an injected
//! environment map, an injected home directory and the CLI overrides. A leading
//! `~` is expanded here (shells and Rust do not do it for us) using the injected
//! home directory; every non-absolute path is resolved against `lab_root`.
//!
//! There is no built-in `lab_root` (ADR-0061 amendment 9): a checkout is not
//! a lab. A source build and an installed copy alike get it from the config
//! file the first-run setup writes in the user's data folder, and a developer
//! who keeps installs, caches and saves elsewhere names a lab in
//! `config/local.paths.toml`, `KOTOR_LAB_ROOT` or `--lab-root`. Anything else
//! is [`ConfigError::NoLabRoot`].

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::game::GameId;
use crate::overlay::ModSet;
use crate::profile::{ContentProfile, ProfileId};

/// Environment variable overriding `lab_root`.
pub const ENV_LAB_ROOT: &str = "KOTOR_LAB_ROOT";
/// Environment variable overriding the active profile's install root.
pub const ENV_GAME_ROOT: &str = "KOTOR_GAME_ROOT";
/// Environment variable overriding `k1cp_release`.
pub const ENV_K1CP_ROOT: &str = "KOTOR_K1CP_ROOT";
/// Environment variable turning KotOR II on or off (`1`/`true`/`0`/`false`),
/// overriding `[k2] enabled`.
pub const ENV_K2: &str = "COTOROID_K2";

/// Repo-relative location of the owner's (git-ignored) config file.
pub const CONFIG_FILE_RELATIVE: &str = "config/local.paths.toml";

const DEFAULT_PRIVATE_ROOT: &str = "private";
const DEFAULT_VANILLA_SOURCE: &str = "private/source/kotor1-vanilla";
const DEFAULT_VANILLA_REFERENCE: &str = "private/installs/vanilla-reference";
const DEFAULT_K1CP_RELEASE: &str = "private/source/k1cp/1.10.0";
const DEFAULT_K1CP_REFERENCE: &str = "private/installs/k1cp-reference";
const DEFAULT_SAVES_ROOT: &str = "private/saves";
/// Where Cotoroid's own saves go by default (ADR-0031 decision 6). Never
/// `inbox`, `own` or `community`.
const DEFAULT_COTOROID_SAVES: &str = "private/saves/cotoroid/k1";
const DEFAULT_PLAYTEST_LOGS: &str = "private/logs/playtest";
/// The mod list (ADR-0054): written by Cotoroid as the owner edits it, so it sits
/// beside `local.paths.toml` in the main checkout and is git-ignored (`config/local.*`).
/// Relative to `lab_root` like every path, so worktrees share the owner's list.
/// With a known main checkout it is that checkout's `config/local.mods.toml`
/// instead, whatever the checkout's folder is called.
const DEFAULT_MOD_LIST: &str = "cotoroid/config/local.mods.toml";
/// The mod list inside the main checkout.
const CHECKOUT_MOD_LIST: &str = "config/local.mods.toml";
const DEFAULT_CACHE_ROOT: &str = "private/caches";
const DEFAULT_MANIFEST_ROOT: &str = "private/manifests";
const DEFAULT_TOOLS_ROOT: &str = "tools";
const DEFAULT_PROFILE: &str = "k1-patched";
// KotOR II defaults (ADR-0064): its own folders beside KotOR I's. The saves
// folder sits inside KotOR I's, which the save listing does not descend into.
const DEFAULT_K2_VANILLA_SOURCE: &str = "private/source/kotor2-vanilla";
const DEFAULT_K2_VANILLA_REFERENCE: &str = "private/installs/k2-vanilla-reference";
const DEFAULT_K2_PATCHED_REFERENCE: &str = "private/installs/k2-patched-reference";
const DEFAULT_K2_COTOROID_SAVES: &str = "private/saves/cotoroid/k2";
const DEFAULT_K2_PLAYTEST_LOGS: &str = "private/logs/playtest/k2";
const DEFAULT_K2_MOD_LIST: &str = "cotoroid/config/local.k2.mods.toml";
const CHECKOUT_K2_MOD_LIST: &str = "config/local.k2.mods.toml";
const DEFAULT_LANGUAGE: &str = "en";

/// The `local.paths.toml` schema. Every key is optional; absent keys take the
/// built-in default. Unknown keys are rejected so typos surface.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LocalPaths {
    /// Lab root; accepts a leading `~` or an absolute path.
    pub lab_root: Option<String>,
    /// Private content root (relative to `lab_root` unless absolute).
    pub private_root: Option<String>,
    /// Pristine copy of the game install.
    pub vanilla_source: Option<String>,
    /// Unpatched working copy.
    pub vanilla_reference: Option<String>,
    /// Extracted K1CP release.
    pub k1cp_release: Option<String>,
    /// Install with K1CP applied; the default content profile.
    pub k1cp_reference: Option<String>,
    /// Saves root.
    pub saves_root: Option<String>,
    /// Cotoroid's own KotOR I saves (ADR-0031; default `private/saves/cotoroid/k1`).
    pub cotoroid_saves: Option<String>,
    /// Playtest bot logs and recordings (default `private/logs/playtest`).
    pub playtest_logs: Option<String>,
    /// Folder of downloaded mod archives (read-only to Cotoroid; no default).
    pub mods_root: Option<String>,
    /// The mod list file (default `private/config/mods.toml`).
    pub mod_list: Option<String>,
    /// Converted-asset cache.
    pub cache_root: Option<String>,
    /// Hash manifests and install records.
    pub manifest_root: Option<String>,
    /// Third-party reference clones.
    pub tools_root: Option<String>,
    /// `k1-vanilla`, `k1-patched`, `k1-modded` or a `k2-*` profile.
    pub content_profile: Option<String>,
    /// Retired key, read and ignored so an older file still loads (the
    /// gameplay-mode setting was removed, ADR-0017 amendment).
    #[serde(rename = "gameplay_mode", skip_serializing)]
    pub retired_gameplay_mode: Option<String>,
    /// Language code.
    pub language: Option<String>,
    /// Hotfix applied on top of the K1CP release, e.g. `1.10.1`.
    pub k1cp_hotfix: Option<String>,
    /// K1CP release version; defaults to the release directory's name.
    pub k1cp_version: Option<String>,
    /// Game edition (`steam`, `gog`, ...); absent means "infer or unknown".
    pub edition: Option<String>,
    /// Module a new game starts in (the menu's New Game); absent means the
    /// adapter's provisional default.
    pub new_game_module: Option<String>,
    /// KotOR II's own paths and settings (the `[k2]` table, ADR-0064). The
    /// top-level keys are KotOR I's.
    pub k2: Option<K2LocalPaths>,
}

/// The `[k2]` table of `local.paths.toml`: KotOR II's own paths (ADR-0064).
/// Every key is optional, with defaults beside KotOR I's folders.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct K2LocalPaths {
    /// Turns KotOR II on (default `false`; ADR-0064 feature flag). Env
    /// `COTOROID_K2` overrides it.
    pub enabled: Option<bool>,
    /// Pristine copy of the KotOR II install (default
    /// `private/source/kotor2-vanilla`).
    pub vanilla_source: Option<String>,
    /// Unpatched working copy, the `k2-vanilla` profile's root (default
    /// `private/installs/k2-vanilla-reference`).
    pub vanilla_reference: Option<String>,
    /// KotOR II with TSLRCM and K2CP applied, the `k2-patched` profile's root
    /// (default `private/installs/k2-patched-reference`).
    pub patched_reference: Option<String>,
    /// Cotoroid's own KotOR II saves (default `private/saves/cotoroid/k2`).
    pub cotoroid_saves: Option<String>,
    /// Playtest logs (default `private/logs/playtest/k2`).
    pub playtest_logs: Option<String>,
    /// Folder of downloaded KotOR II mods (no default).
    pub mods_root: Option<String>,
    /// KotOR II's mod list (default `config/local.k2.mods.toml` beside
    /// KotOR I's).
    pub mod_list: Option<String>,
    /// Game edition (`steam`, `gog`, ...).
    pub edition: Option<String>,
    /// Module a new game starts in; absent means the game's default.
    pub new_game_module: Option<String>,
}

/// One game's resolved paths and settings (ADR-0064).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct GamePaths {
    /// Pristine game copy.
    pub vanilla_source: PathBuf,
    /// Unpatched working copy, the vanilla profile's root.
    pub vanilla_reference: PathBuf,
    /// The patched working copy, the `k1-patched` profile's root for KotOR I and
    /// the `k2-patched` profile's for KotOR II.
    pub patched_reference: PathBuf,
    /// The install the game's mods are applied over, the modded profile's
    /// root (ADR-0064 amendment 6): `vanilla_reference` for KotOR I. For
    /// KotOR II it is `patched_reference` when one is configured, because
    /// TSLRCM is an installer and cannot be a mod in the list, else
    /// `vanilla_reference`.
    pub mods_base: PathBuf,
    /// Cotoroid's own saves of this game.
    pub cotoroid_saves: PathBuf,
    /// Playtest bot logs and recordings.
    pub playtest_logs: PathBuf,
    /// Folder of mod archives, when configured.
    pub mods_root: Option<PathBuf>,
    /// The mod list file.
    pub mod_list: PathBuf,
    /// Configured edition, if any.
    pub edition: Option<String>,
    /// Configured New Game module, if any (lowercased).
    pub new_game_module: Option<String>,
}

impl LocalPaths {
    /// Parses config-file text.
    ///
    /// # Errors
    ///
    /// [`ConfigError::Parse`] for malformed TOML or unknown keys.
    pub fn parse(text: &str) -> Result<Self, ConfigError> {
        toml::from_str(text).map_err(|source| ConfigError::Parse { source })
    }
}

/// Explicit command-line overrides (the highest-precedence layer).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CliOverrides {
    /// `--lab-root`.
    pub lab_root: Option<String>,
    /// `--game-root`: the active profile's install root.
    pub game_root: Option<String>,
    /// `--k1cp-root`: `k1cp_release`.
    pub k1cp_root: Option<String>,
    /// `--profile`: a profile name (`k1-patched`, `k2-vanilla`, ...); it picks
    /// the game too (ADR-0064).
    pub content_profile: Option<String>,
}

/// Which layer supplied a resolved value.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "layer", content = "name", rename_all = "lowercase")]
pub enum ValueSource {
    /// Built-in default.
    Default,
    /// The config file.
    File,
    /// An environment variable (its name).
    Env(String),
    /// A command-line flag.
    Cli,
    /// Derived from another value.
    Derived,
}

impl std::fmt::Display for ValueSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Default => f.write_str("default"),
            Self::File => f.write_str("config file"),
            Self::Env(name) => write!(f, "env {name}"),
            Self::Cli => f.write_str("cli flag"),
            Self::Derived => f.write_str("derived"),
        }
    }
}

/// Why configuration could not be loaded or resolved.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum ConfigError {
    /// The config file is not valid TOML for the schema.
    #[error("invalid config file: {source}")]
    Parse {
        /// The parser's error.
        source: toml::de::Error,
    },
    /// The config file exists but could not be read.
    #[error("cannot read config file {}: {source}", path.display())]
    Io {
        /// The file.
        path: PathBuf,
        /// The I/O error.
        source: io::Error,
    },
    /// `content_profile` is not a known profile.
    #[error(
        "unknown content profile `{0}` (expected `k1-vanilla`, `k1-patched`, `k1-modded`, `k2-vanilla`, `k2-patched` or `k2-modded`)"
    )]
    UnknownProfile(String),
    /// A KotOR II profile was asked for while KotOR II is off (ADR-0064).
    /// Never falls back to KotOR I.
    #[error(
        "KotOR II is not enabled: turn it on in Settings, Game files (or set `enabled = true` under `[k2]` in the configuration file, or COTOROID_K2=1)"
    )]
    GameDisabled,
    /// `COTOROID_K2` holds a value that is neither on nor off.
    #[error("{0}=`{1}` is not a switch value (expected 1/true/yes/on or 0/false/no/off)")]
    BadSwitch(&'static str, String),
    /// A path starts with `~` but no home directory is known.
    #[error("path `{0}` uses `~` but neither USERPROFILE nor HOME is set")]
    NoHomeDirectory(String),
    /// No layer names a `lab_root` (there is no built-in default).
    #[error(
        "no game is set up: start Cotoroid once to run its setup, or set `lab_root` in config/local.paths.toml, KOTOR_LAB_ROOT or --lab-root"
    )]
    NoLabRoot,
    /// `lab_root` did not resolve to an absolute path.
    #[error("lab_root must be absolute (or start with `~`), got `{}`", .0.display())]
    RelativeLabRoot(PathBuf),
}

/// Fully resolved configuration: absolute paths plus where each value came from.
///
/// Two games (ADR-0064): `vanilla_source`, `vanilla_reference` and the
/// `k1cp_*` fields are always KotOR I's. `cotoroid_saves`, `playtest_logs`,
/// `mods_root`, `mod_list`, `edition` and `new_game_module` are the **active
/// game's** (the game of `content_profile`), so tools that use them follow
/// the profile. [`ResolvedConfig::game_paths`] gives either game's.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ResolvedConfig {
    /// Lab root.
    pub lab_root: PathBuf,
    /// Private content root.
    pub private_root: PathBuf,
    /// Pristine KotOR I copy.
    pub vanilla_source: PathBuf,
    /// Unpatched KotOR I working copy.
    pub vanilla_reference: PathBuf,
    /// Extracted K1CP release.
    pub k1cp_release: PathBuf,
    /// Install with K1CP applied.
    pub k1cp_reference: PathBuf,
    /// Saves root.
    pub saves_root: PathBuf,
    /// Cotoroid's own saves (ADR-0031), the active game's.
    pub cotoroid_saves: PathBuf,
    /// Playtest bot logs and recordings root, the active game's.
    pub playtest_logs: PathBuf,
    /// Folder of mod archives, when configured, the active game's.
    pub mods_root: Option<PathBuf>,
    /// The mod list file (`mods.toml`), the active game's.
    pub mod_list: PathBuf,
    /// Asset cache root.
    pub cache_root: PathBuf,
    /// Manifest root.
    pub manifest_root: PathBuf,
    /// Reference clones root.
    pub tools_root: PathBuf,
    /// Active content profile.
    pub content_profile: ProfileId,
    /// Language code.
    pub language: String,
    /// K1CP release version.
    pub k1cp_version: Option<String>,
    /// K1CP hotfix applied on top of the release.
    pub k1cp_hotfix: Option<String>,
    /// Configured edition, if any (never inferred here), the active game's.
    pub edition: Option<String>,
    /// Configured module a new game starts in, if any (lowercased), the
    /// active game's.
    pub new_game_module: Option<String>,
    /// The active game: the game of `content_profile`.
    pub game: GameId,
    /// Whether KotOR II is turned on (`[k2] enabled` or `COTOROID_K2`;
    /// default off). A host option, not a player setting.
    pub k2_enabled: bool,
    /// KotOR I's paths.
    pub k1: GamePaths,
    /// KotOR II's paths.
    pub k2: GamePaths,
    /// Config key -> layer that supplied it (`k2.<key>` for the `[k2]`
    /// table).
    pub sources: BTreeMap<String, ValueSource>,
}

impl ResolvedConfig {
    /// Install root of the given profile. `k1-modded` reads over the vanilla
    /// reference (ADR-0054 decision 6), `k2-modded` over the patched one when
    /// it is configured ([`GamePaths::mods_base`]).
    #[must_use]
    pub fn install_root(&self, id: ProfileId) -> &Path {
        match id {
            ProfileId::K1Vanilla | ProfileId::K1Modded => &self.vanilla_reference,
            ProfileId::K1Patched => &self.k1cp_reference,
            ProfileId::K2Vanilla => &self.k2.vanilla_reference,
            ProfileId::K2Patched => &self.k2.patched_reference,
            ProfileId::K2Modded => &self.k2.mods_base,
        }
    }

    /// Whether `game` is turned on: KotOR I always, KotOR II when
    /// `k2_enabled`.
    #[must_use]
    pub const fn game_enabled(&self, game: GameId) -> bool {
        match game {
            GameId::K1 => true,
            GameId::K2 => self.k2_enabled,
        }
    }

    /// One game's paths.
    #[must_use]
    pub const fn game_paths(&self, game: GameId) -> &GamePaths {
        match game {
            GameId::K1 => &self.k1,
            GameId::K2 => &self.k2,
        }
    }

    /// The folder under which a game's mod sets are cached (its `mods/`
    /// child; ADR-0054 decision 11). KotOR I keeps `cache_root` itself, as
    /// before KotOR II; KotOR II uses `cache_root/k2` (ADR-0064).
    #[must_use]
    pub fn mods_cache_root(&self, game: GameId) -> PathBuf {
        match game {
            GameId::K1 => self.cache_root.clone(),
            GameId::K2 => self.cache_root.join(GameId::K2.as_str()),
        }
    }

    /// The content profile `id`, built from this configuration. For
    /// a modded profile it carries the applied mod set under `cache_root`, which is
    /// read when the profile is first opened (ADR-0054 decision 11).
    #[must_use]
    pub fn profile(&self, id: ProfileId) -> ContentProfile {
        let is_k1cp = id == ProfileId::K1Patched;
        let install_root = self.install_root(id).to_path_buf();
        ContentProfile {
            id,
            mod_set: id
                .is_modded()
                .then(|| ModSet::applied(&self.mods_cache_root(id.game()), &install_root)),
            install_root,
            language: self.language.clone(),
            k1cp_version: self.k1cp_version.clone().filter(|_| is_k1cp),
            k1cp_hotfix: self.k1cp_hotfix.clone().filter(|_| is_k1cp),
        }
    }

    /// The content a save was made with (ADR-0031 amendment 26): profile
    /// `profile` and, for a modded profile, the mod set `mod_set` (full SHA-256),
    /// whichever set is applied now. `None` when the profile is not a known
    /// one, or a modded save names no mod set. Whether that set's index is
    /// still present is checked when the profile is opened.
    ///
    /// # Errors
    ///
    /// [`ConfigError::GameDisabled`] when the save's game is off (a KotOR II
    /// save while KotOR II is not enabled): refused, never hidden.
    pub fn profile_of_save(
        &self,
        profile: &str,
        mod_set: Option<&str>,
    ) -> Result<Option<ContentProfile>, ConfigError> {
        let Some(id) = ProfileId::parse(profile) else {
            return Ok(None);
        };
        ensure_game_enabled(id.game(), self.k2_enabled)?;
        let mut content = self.profile(id);
        if id.is_modded() {
            let Some(mod_set) = mod_set else {
                return Ok(None);
            };
            content.mod_set = Some(ModSet::pinned(
                &self.mods_cache_root(id.game()),
                &content.install_root,
                mod_set,
            ));
        }
        Ok(Some(content))
    }

    /// The active content profile.
    #[must_use]
    pub fn active_profile(&self) -> ContentProfile {
        self.profile(self.content_profile)
    }

    /// The source layer of a config key, if recorded.
    #[must_use]
    pub fn source_of(&self, key: &str) -> Option<&ValueSource> {
        self.sources.get(key)
    }
}

/// A value together with the layer that supplied it.
struct Layered {
    value: String,
    source: ValueSource,
}

fn non_empty(value: Option<&str>) -> Option<&str> {
    value.map(str::trim).filter(|v| !v.is_empty())
}

/// Parses a flag value: `1`/`true`/`yes`/`on` and `0`/`false`/`no`/`off`
/// (case-insensitive); anything else is `None`.
fn parse_flag(value: &str) -> Option<bool> {
    match value.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" => Some(true),
        "0" | "false" | "no" | "off" => Some(false),
        _ => None,
    }
}

/// Whether KotOR II is turned on: `COTOROID_K2` over `[k2] enabled`, default
/// off (ADR-0064; the Settings screen writes the key). The second value is
/// the layer that decided.
///
/// # Errors
///
/// [`ConfigError::BadSwitch`] when `COTOROID_K2` is neither on nor off.
pub fn k2_enabled(
    file: Option<&LocalPaths>,
    env: &BTreeMap<String, String>,
) -> Result<(bool, ValueSource), ConfigError> {
    if let Some(value) = env.get(ENV_K2) {
        let on = parse_flag(value).ok_or_else(|| ConfigError::BadSwitch(ENV_K2, value.clone()))?;
        return Ok((on, ValueSource::Env(ENV_K2.to_owned())));
    }
    Ok(
        match file.and_then(|f| f.k2.as_ref()).and_then(|k| k.enabled) {
            Some(on) => (on, ValueSource::File),
            None => (false, ValueSource::Default),
        },
    )
}

/// Refuses `game` when it is off: KotOR II while it is not turned on
/// (ADR-0064). KotOR I is always on.
///
/// # Errors
///
/// [`ConfigError::GameDisabled`].
pub fn ensure_game_enabled(game: GameId, k2_on: bool) -> Result<(), ConfigError> {
    if game == GameId::K2 && !k2_on {
        Err(ConfigError::GameDisabled)
    } else {
        Ok(())
    }
}

/// Picks the highest-precedence non-empty layer.
fn layer(
    default: &str,
    file: Option<&str>,
    env: Option<(&str, &str)>,
    cli: Option<&str>,
) -> Layered {
    let mut picked = Layered {
        value: default.to_owned(),
        source: ValueSource::Default,
    };
    if let Some(v) = non_empty(file) {
        picked = Layered {
            value: v.to_owned(),
            source: ValueSource::File,
        };
    }
    if let Some((name, v)) = env.and_then(|(n, v)| non_empty(Some(v)).map(|v| (n, v))) {
        picked = Layered {
            value: v.to_owned(),
            source: ValueSource::Env(name.to_owned()),
        };
    }
    if let Some(v) = non_empty(cli) {
        picked = Layered {
            value: v.to_owned(),
            source: ValueSource::Cli,
        };
    }
    picked
}

/// Expands a leading `~` using `home`; otherwise returns the value unchanged.
fn expand_tilde(value: &str, home: Option<&Path>) -> Result<PathBuf, ConfigError> {
    let is_home_ref = value == "~" || value.starts_with("~/") || value.starts_with("~\\");
    if !is_home_ref {
        return Ok(PathBuf::from(value));
    }
    let home = home.ok_or_else(|| ConfigError::NoHomeDirectory(value.to_owned()))?;
    let rest = value[1..].trim_start_matches(['/', '\\']);
    Ok(if rest.is_empty() {
        home.to_path_buf()
    } else {
        home.join(rest)
    })
}

/// Rebuilds a path from its components, which normalises separators on
/// Windows (`a/b\c` -> `a\b\c`) and drops `.` components.
fn normalize(path: &Path) -> PathBuf {
    path.components().collect()
}

fn resolve_path(value: &str, home: Option<&Path>, lab_root: &Path) -> Result<PathBuf, ConfigError> {
    let expanded = expand_tilde(value, home)?;
    let absolute = if expanded.is_absolute() {
        expanded
    } else {
        lab_root.join(expanded)
    };
    Ok(normalize(&absolute))
}

/// Resolves the configuration outside any checkout: [`resolve_in`] with no
/// main checkout, so the built-in defaults apply. Pure: all inputs are injected.
///
/// # Errors
///
/// As [`resolve_in`].
pub fn resolve(
    file: Option<&LocalPaths>,
    env: &BTreeMap<String, String>,
    home: Option<&Path>,
    cli: &CliOverrides,
) -> Result<ResolvedConfig, ConfigError> {
    resolve_in(file, env, home, cli, None)
}

/// Resolves the configuration. Pure: all inputs are injected.
///
/// `file` is the parsed config file (`None` if there is none; defaults then
/// apply). `env` is the process environment as a map. `home` is the user's home
/// directory (see [`home_from_env`]). `checkout` is the main checkout the
/// command runs in (see [`main_checkout`]), if any: the default mod list is
/// its `config/local.mods.toml`. A checkout never supplies `lab_root`
/// (ADR-0061 amendment 9).
///
/// # Errors
///
/// A [`ConfigError`] for an unknown profile, a `~` with no home directory, a relative `lab_root`, or no `lab_root` at all.
pub fn resolve_in(
    file: Option<&LocalPaths>,
    env: &BTreeMap<String, String>,
    home: Option<&Path>,
    cli: &CliOverrides,
    checkout: Option<&Path>,
) -> Result<ResolvedConfig, ConfigError> {
    let empty = LocalPaths::default();
    let file = file.unwrap_or(&empty);
    let env_value = |name: &'static str| env.get(name).map(|v| (name, v.as_str()));
    let mut sources: BTreeMap<String, ValueSource> = BTreeMap::new();

    // lab_root first: every other path is relative to it. There is no
    // built-in default and a checkout never supplies one.
    let checkout = checkout
        .map(normalize)
        .filter(|c| c.is_absolute() && c.parent().is_some());
    let lab = layer(
        "",
        file.lab_root.as_deref(),
        env_value(ENV_LAB_ROOT),
        cli.lab_root.as_deref(),
    );
    if lab.value.trim().is_empty() {
        return Err(ConfigError::NoLabRoot);
    }
    let lab_root = normalize(&expand_tilde(&lab.value, home)?);
    if !lab_root.is_absolute() {
        return Err(ConfigError::RelativeLabRoot(lab_root));
    }
    sources.insert("lab_root".to_owned(), lab.source);
    let checkout_mod_list = checkout
        .as_deref()
        .map(|c| c.join(CHECKOUT_MOD_LIST).to_string_lossy().into_owned());

    // The profile decides which install root KOTOR_GAME_ROOT / --game-root hit.
    let profile = layer(
        DEFAULT_PROFILE,
        file.content_profile.as_deref(),
        None,
        cli.content_profile.as_deref(),
    );
    let content_profile = ProfileId::parse(&profile.value)
        .ok_or_else(|| ConfigError::UnknownProfile(profile.value.clone()))?;
    sources.insert("content_profile".to_owned(), profile.source);
    let game = content_profile.game();
    let (k2_on, k2_on_source) = k2_enabled(Some(file), env)?;
    sources.insert("k2.enabled".to_owned(), k2_on_source);
    ensure_game_enabled(game, k2_on)?;

    let language = layer(DEFAULT_LANGUAGE, file.language.as_deref(), None, None);
    sources.insert("language".to_owned(), language.source);

    let mut path = |key: &str,
                    default: &str,
                    file_value: Option<&str>,
                    env: Option<(&str, &str)>,
                    cli_value: Option<&str>|
     -> Result<PathBuf, ConfigError> {
        let picked = layer(default, file_value, env, cli_value);
        sources.insert(key.to_owned(), picked.source);
        resolve_path(&picked.value, home, &lab_root)
    };

    // KOTOR_GAME_ROOT and --game-root reach the active profile's root only.
    let is_k1cp = content_profile == ProfileId::K1Patched;
    let game_env = env_value(ENV_GAME_ROOT);
    let game_cli = cli.game_root.as_deref();
    let for_root = |hit: bool| {
        if hit {
            (game_env, game_cli)
        } else {
            (None, None)
        }
    };
    let (vanilla_env, vanilla_cli) = for_root(!is_k1cp && game == GameId::K1);
    let (k1cp_ref_env, k1cp_ref_cli) = for_root(is_k1cp);
    // `k2-modded` reads over the patched install when one is configured.
    let k2_patched_configured = file
        .k2
        .as_ref()
        .is_some_and(|t| non_empty(t.patched_reference.as_deref()).is_some());
    let k2_on_patched = content_profile == ProfileId::K2Patched
        || (content_profile == ProfileId::K2Modded && k2_patched_configured);
    let (k2_vanilla_env, k2_vanilla_cli) = for_root(game == GameId::K2 && !k2_on_patched);
    let (k2_patched_env, k2_patched_cli) = for_root(k2_on_patched);

    let private_root = path(
        "private_root",
        DEFAULT_PRIVATE_ROOT,
        file.private_root.as_deref(),
        None,
        None,
    )?;
    let vanilla_source = path(
        "vanilla_source",
        DEFAULT_VANILLA_SOURCE,
        file.vanilla_source.as_deref(),
        None,
        None,
    )?;
    let vanilla_reference = path(
        "vanilla_reference",
        DEFAULT_VANILLA_REFERENCE,
        file.vanilla_reference.as_deref(),
        vanilla_env,
        vanilla_cli,
    )?;
    let k1cp_release = path(
        "k1cp_release",
        DEFAULT_K1CP_RELEASE,
        file.k1cp_release.as_deref(),
        env_value(ENV_K1CP_ROOT),
        cli.k1cp_root.as_deref(),
    )?;
    let k1cp_reference = path(
        "k1cp_reference",
        DEFAULT_K1CP_REFERENCE,
        file.k1cp_reference.as_deref(),
        k1cp_ref_env,
        k1cp_ref_cli,
    )?;
    let saves_root = path(
        "saves_root",
        DEFAULT_SAVES_ROOT,
        file.saves_root.as_deref(),
        None,
        None,
    )?;
    let cotoroid_saves = path(
        "cotoroid_saves",
        DEFAULT_COTOROID_SAVES,
        file.cotoroid_saves.as_deref(),
        None,
        None,
    )?;
    let playtest_logs = path(
        "playtest_logs",
        DEFAULT_PLAYTEST_LOGS,
        file.playtest_logs.as_deref(),
        None,
        None,
    )?;
    let mod_list = path(
        "mod_list",
        checkout_mod_list.as_deref().unwrap_or(DEFAULT_MOD_LIST),
        file.mod_list.as_deref(),
        None,
        None,
    )?;
    let cache_root = path(
        "cache_root",
        DEFAULT_CACHE_ROOT,
        file.cache_root.as_deref(),
        None,
        None,
    )?;
    let manifest_root = path(
        "manifest_root",
        DEFAULT_MANIFEST_ROOT,
        file.manifest_root.as_deref(),
        None,
        None,
    )?;
    let tools_root = path(
        "tools_root",
        DEFAULT_TOOLS_ROOT,
        file.tools_root.as_deref(),
        None,
        None,
    )?;

    // The [k2] table (ADR-0064).
    let k2_file = file.k2.clone().unwrap_or_default();
    let checkout_k2_mod_list = checkout
        .as_deref()
        .map(|c| c.join(CHECKOUT_K2_MOD_LIST).to_string_lossy().into_owned());
    let k2_vanilla_source = path(
        "k2.vanilla_source",
        DEFAULT_K2_VANILLA_SOURCE,
        k2_file.vanilla_source.as_deref(),
        None,
        None,
    )?;
    let k2_vanilla_reference = path(
        "k2.vanilla_reference",
        DEFAULT_K2_VANILLA_REFERENCE,
        k2_file.vanilla_reference.as_deref(),
        k2_vanilla_env,
        k2_vanilla_cli,
    )?;
    let k2_patched_reference = path(
        "k2.patched_reference",
        DEFAULT_K2_PATCHED_REFERENCE,
        k2_file.patched_reference.as_deref(),
        k2_patched_env,
        k2_patched_cli,
    )?;
    let k2_cotoroid_saves = path(
        "k2.cotoroid_saves",
        DEFAULT_K2_COTOROID_SAVES,
        k2_file.cotoroid_saves.as_deref(),
        None,
        None,
    )?;
    let k2_playtest_logs = path(
        "k2.playtest_logs",
        DEFAULT_K2_PLAYTEST_LOGS,
        k2_file.playtest_logs.as_deref(),
        None,
        None,
    )?;
    let k2_mod_list = path(
        "k2.mod_list",
        checkout_k2_mod_list
            .as_deref()
            .unwrap_or(DEFAULT_K2_MOD_LIST),
        k2_file.mod_list.as_deref(),
        None,
        None,
    )?;

    let mut optional_path =
        |key: &str, value: Option<&str>| -> Result<Option<PathBuf>, ConfigError> {
            match non_empty(value) {
                Some(value) => {
                    sources.insert(key.to_owned(), ValueSource::File);
                    Ok(Some(resolve_path(value, home, &lab_root)?))
                }
                None => Ok(None),
            }
        };
    let mods_root = optional_path("mods_root", file.mods_root.as_deref())?;
    let k2_mods_root = optional_path("k2.mods_root", k2_file.mods_root.as_deref())?;

    let k1cp_hotfix = non_empty(file.k1cp_hotfix.as_deref()).map(str::to_owned);
    if k1cp_hotfix.is_some() {
        sources.insert("k1cp_hotfix".to_owned(), ValueSource::File);
    }
    let mut setting = |key: &str, value: Option<&str>, lower: bool| {
        let v = non_empty(value).map(|v| {
            if lower {
                v.to_ascii_lowercase()
            } else {
                v.to_owned()
            }
        });
        if v.is_some() {
            sources.insert(key.to_owned(), ValueSource::File);
        }
        v
    };
    let edition = setting("edition", file.edition.as_deref(), false);
    let new_game_module = setting("new_game_module", file.new_game_module.as_deref(), true);
    let k2_edition = setting("k2.edition", k2_file.edition.as_deref(), false);
    let k2_new_game_module = setting(
        "k2.new_game_module",
        k2_file.new_game_module.as_deref(),
        true,
    );
    let k1cp_version = if let Some(v) = non_empty(file.k1cp_version.as_deref()) {
        sources.insert("k1cp_version".to_owned(), ValueSource::File);
        Some(v.to_owned())
    } else {
        let derived = k1cp_release
            .file_name()
            .map(|n| n.to_string_lossy().into_owned());
        if derived.is_some() {
            sources.insert("k1cp_version".to_owned(), ValueSource::Derived);
        }
        derived
    };

    let k2_mods_base = if sources.get("k2.patched_reference") == Some(&ValueSource::Default) {
        k2_vanilla_reference.clone()
    } else {
        k2_patched_reference.clone()
    };
    let k1 = GamePaths {
        mods_base: vanilla_reference.clone(),
        vanilla_source: vanilla_source.clone(),
        vanilla_reference: vanilla_reference.clone(),
        patched_reference: k1cp_reference.clone(),
        cotoroid_saves,
        playtest_logs,
        mods_root,
        mod_list,
        edition,
        new_game_module,
    };
    let k2 = GamePaths {
        mods_base: k2_mods_base,
        vanilla_source: k2_vanilla_source,
        vanilla_reference: k2_vanilla_reference,
        patched_reference: k2_patched_reference,
        cotoroid_saves: k2_cotoroid_saves,
        playtest_logs: k2_playtest_logs,
        mods_root: k2_mods_root,
        mod_list: k2_mod_list,
        edition: k2_edition,
        new_game_module: k2_new_game_module,
    };
    let active = match game {
        GameId::K1 => k1.clone(),
        GameId::K2 => k2.clone(),
    };
    Ok(ResolvedConfig {
        lab_root,
        private_root,
        vanilla_source,
        vanilla_reference,
        k1cp_release,
        k1cp_reference,
        saves_root,
        cotoroid_saves: active.cotoroid_saves,
        playtest_logs: active.playtest_logs,
        mods_root: active.mods_root,
        mod_list: active.mod_list,
        cache_root,
        manifest_root,
        tools_root,
        content_profile,
        language: language.value,
        k1cp_version,
        k1cp_hotfix,
        edition: active.edition,
        new_game_module: active.new_game_module,
        game,
        k2_enabled: k2_on,
        k1,
        k2,
        sources,
    })
}

/// The user's home directory from an environment map: `USERPROFILE`, else
/// `HOME`. Empty values are ignored.
#[must_use]
pub fn home_from_env(env: &BTreeMap<String, String>) -> Option<PathBuf> {
    ["USERPROFILE", "HOME"]
        .iter()
        .filter_map(|key| env.get(*key))
        .find(|v| !v.is_empty())
        .map(PathBuf::from)
}

/// The thin adapter over the real process environment. Variables whose name or
/// value is not valid Unicode are skipped.
#[must_use]
pub fn process_env() -> BTreeMap<String, String> {
    std::env::vars_os()
        .filter_map(|(k, v)| Some((k.into_string().ok()?, v.into_string().ok()?)))
        .collect()
}

/// Reads and parses a config file. A missing file is not an error: it yields
/// `Ok(None)` and the defaults apply.
///
/// # Errors
///
/// [`ConfigError::Io`] if the file exists but cannot be read,
/// [`ConfigError::Parse`] if it is malformed.
pub fn load_config_file(path: &Path) -> Result<Option<LocalPaths>, ConfigError> {
    match std::fs::read_to_string(path) {
        Ok(text) => LocalPaths::parse(&text).map(Some),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(source) => Err(ConfigError::Io {
            path: path.to_path_buf(),
            source,
        }),
    }
}

/// The install of `profile` that a developer's checkout names, for tests that
/// read real game content: `config/local.paths.toml` found from `start` (see
/// [`find_config_file`]) with the process environment, or `None` when the
/// checkout has no such file, it does not resolve, or the folder it names does
/// not exist. Never the per-user configuration of an installed copy, so a test
/// run cannot read or write a player's caches and saves (ADR-0061 amendment 9).
#[must_use]
pub fn developer_install(start: &Path, profile: ProfileId) -> Option<PathBuf> {
    let file = find_config_file(start)?;
    let paths = load_config_file(&file).ok()??;
    let env = process_env();
    let cli = CliOverrides {
        content_profile: Some(profile.to_string()),
        ..CliOverrides::default()
    };
    let cfg = resolve_in(
        Some(&paths),
        &env,
        home_from_env(&env).as_deref(),
        &cli,
        main_checkout(start).as_deref(),
    )
    .ok()?;
    let root = cfg.install_root(profile).to_path_buf();
    root.is_dir().then_some(root)
}

/// Looks for `config/local.paths.toml` in `start` and each ancestor, then in
/// the main checkout of the worktree `start` is in (see [`main_checkout`]), so
/// every worktree reads the owner's one file. A relative `start` counts from
/// the working folder, whose own ancestors are searched too.
#[must_use]
pub fn find_config_file(start: &Path) -> Option<PathBuf> {
    let in_checkout = |dir: &Path| dir.join("config").join("local.paths.toml");
    let start = &absolute(start);
    start
        .ancestors()
        .map(in_checkout)
        .find(|candidate| candidate.is_file())
        .or_else(|| {
            main_checkout(start)
                .map(|c| in_checkout(&c))
                .filter(|candidate| candidate.is_file())
        })
}

/// The main checkout of the Git repository that `start` is in: the nearest
/// ancestor holding a `.git` folder, or, for a linked worktree (a `.git` file
/// naming `<main>/.git/worktrees/<name>`), the folder that holds that
/// repository's `.git`. `None` outside a repository, or for a layout this does
/// not recognise (a submodule, a bare repository). Reads only the `.git` file
/// and the worktree's `commondir` file; never runs `git`. A relative `start`
/// counts from the working folder.
#[must_use]
pub fn main_checkout(start: &Path) -> Option<PathBuf> {
    let start = &absolute(start);
    let dir = start.ancestors().find(|d| d.join(".git").exists())?;
    let dot_git = dir.join(".git");
    if dot_git.is_dir() {
        return Some(normalize_dots(dir));
    }
    let text = std::fs::read_to_string(&dot_git).ok()?;
    let gitdir = text
        .lines()
        .find_map(|l| l.strip_prefix("gitdir:"))
        .map(str::trim)
        .filter(|g| !g.is_empty())?;
    let gitdir = dir.join(gitdir);
    let commondir = std::fs::read_to_string(gitdir.join("commondir")).ok()?;
    let common = normalize_dots(&gitdir.join(commondir.trim()));
    if common.file_name()? != ".git" {
        return None;
    }
    common.parent().map(Path::to_path_buf)
}

/// `path` from the root on, because [`Path::ancestors`] of a relative path such
/// as `.` ends at the working folder. As it is when there is no working folder.
fn absolute(path: &Path) -> PathBuf {
    std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf())
}

/// [`normalize`], also folding `..` into the component before it, without
/// touching the file system (no `\\?\` verbatim prefixes, no symlink resolution).
fn normalize_dots(path: &Path) -> PathBuf {
    use std::path::Component;
    let mut out = PathBuf::new();
    for c in path.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    out.push(c);
                }
            }
            _ => out.push(c),
        }
    }
    out
}

/// The installed configuration on Windows, relative to `%LOCALAPPDATA%`.
pub const INSTALLED_CONFIG_RELATIVE: &str = "Cotoroid/config/paths.toml";

/// The installed configuration on Unix, relative to `$XDG_CONFIG_HOME` (or
/// `$HOME/.config`).
pub const INSTALLED_CONFIG_RELATIVE_UNIX: &str = "cotoroid/paths.toml";

fn env_ci<'a>(env: &'a BTreeMap<String, String>, name: &str) -> Option<&'a str> {
    env.iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.as_str())
        .filter(|v| !v.is_empty())
}

/// Windows installed configuration (`%LOCALAPPDATA%\Cotoroid\config\paths.toml`),
/// returning `Some` only when the file exists.
#[must_use]
pub fn installed_config_file_windows(env: &BTreeMap<String, String>) -> Option<PathBuf> {
    let base = env_ci(env, "LOCALAPPDATA")?;
    let path = INSTALLED_CONFIG_RELATIVE
        .split('/')
        .fold(PathBuf::from(base), |p, part| p.join(part));
    path.is_file().then_some(path)
}

/// Unix installed configuration (`${XDG_CONFIG_HOME:-$HOME/.config}/cotoroid/paths.toml`),
/// returning `Some` only when the file exists. Per the XDG Base Directory
/// specification, a non-absolute `XDG_CONFIG_HOME` is ignored.
#[must_use]
pub fn installed_config_file_unix(env: &BTreeMap<String, String>) -> Option<PathBuf> {
    let config_home = env
        .get("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty() && Path::new(v).is_absolute())
        .map(PathBuf::from)
        .or_else(|| {
            env.get("HOME")
                .filter(|v| !v.is_empty())
                .map(|h| PathBuf::from(h).join(".config"))
        })?;
    let path = INSTALLED_CONFIG_RELATIVE_UNIX
        .split('/')
        .fold(config_home, |p, part| p.join(part));
    path.is_file().then_some(path)
}

/// The configuration a shipped setup wrote (`%LOCALAPPDATA%\Cotoroid\config\paths.toml`
/// on Windows; `${XDG_CONFIG_HOME:-$HOME/.config}/cotoroid/paths.toml` on Unix),
/// when found in `env` and the file exists. Callers try [`find_config_file`] first,
/// so a developer checkout is unchanged. A lab root named in `KOTOR_LAB_ROOT`
/// means a lab is meant, not the install: then `None`, so a lab run (the CLI
/// tests, a developer's own lab) on a machine with Cotoroid installed never
/// reads or writes the install's folders.
#[must_use]
pub fn installed_config_file(env: &BTreeMap<String, String>) -> Option<PathBuf> {
    if env
        .iter()
        .any(|(k, v)| k.eq_ignore_ascii_case(ENV_LAB_ROOT) && !v.is_empty())
    {
        return None;
    }
    #[cfg(windows)]
    {
        installed_config_file_windows(env)
    }
    #[cfg(not(windows))]
    {
        installed_config_file_unix(env)
    }
}

/// Whether `text` is a Git Bash style drive path (`/c/Users/...`). On
/// Windows such a path names `C:\c\Users\...`, never the drive, so the save
/// tools refuse it and ask for a bare name or a Windows path.
#[must_use]
pub fn is_msys_drive_path(text: &str) -> bool {
    let b = text.as_bytes();
    b.len() >= 2
        && b[0] == b'/'
        && b[1].is_ascii_alphabetic()
        && (b.len() == 2 || b[2] == b'/' || b[2] == b'\\')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn installed_config_is_found_only_when_the_file_exists() {
        let dir = tempfile::tempdir().expect("tempdir");
        let base = dir.path().to_string_lossy().into_owned();
        let win_env: BTreeMap<String, String> = [("LocalAppData".to_owned(), base.clone())].into();
        assert_eq!(installed_config_file_windows(&win_env), None);
        let win_file = dir.path().join("Cotoroid/config/paths.toml");
        std::fs::create_dir_all(win_file.parent().expect("parent")).expect("mkdir");
        std::fs::write(&win_file, "").expect("write");
        assert_eq!(
            installed_config_file_windows(&win_env),
            Some(win_file.clone())
        );
        assert_eq!(installed_config_file_windows(&BTreeMap::new()), None);

        let unix_env: BTreeMap<String, String> = [("HOME".to_owned(), base.clone())].into();
        assert_eq!(installed_config_file_unix(&unix_env), None);
        let unix_file = dir.path().join(".config/cotoroid/paths.toml");
        std::fs::create_dir_all(unix_file.parent().expect("parent")).expect("mkdir");
        std::fs::write(&unix_file, "").expect("write");
        assert_eq!(
            installed_config_file_unix(&unix_env),
            Some(unix_file.clone())
        );
        assert_eq!(installed_config_file_unix(&BTreeMap::new()), None);

        // XDG_CONFIG_HOME overrides HOME when absolute; relative XDG_CONFIG_HOME is ignored.
        let xdg_dir = tempfile::tempdir().expect("xdg tempdir");
        let xdg_file = xdg_dir.path().join("cotoroid/paths.toml");
        std::fs::create_dir_all(xdg_file.parent().expect("parent")).expect("mkdir");
        std::fs::write(&xdg_file, "").expect("write");
        let mut override_env = unix_env.clone();
        override_env.insert(
            "XDG_CONFIG_HOME".to_owned(),
            xdg_dir.path().to_string_lossy().into_owned(),
        );
        assert_eq!(installed_config_file_unix(&override_env), Some(xdg_file));
        override_env.insert("XDG_CONFIG_HOME".to_owned(), "relative/path".to_owned());
        assert_eq!(
            installed_config_file_unix(&override_env),
            Some(unix_file.clone())
        );

        let mut dispatch_env = BTreeMap::new();
        dispatch_env.insert("LOCALAPPDATA".to_owned(), base.clone());
        dispatch_env.insert("HOME".to_owned(), base);
        let expected = if cfg!(windows) { win_file } else { unix_file };
        assert_eq!(installed_config_file(&dispatch_env), Some(expected));
    }

    #[test]
    fn a_named_lab_root_wins_over_the_installed_config() {
        let dir = tempfile::tempdir().expect("tempdir");
        let rel = if cfg!(windows) {
            "Cotoroid/config/paths.toml"
        } else {
            ".config/cotoroid/paths.toml"
        };
        let file = dir.path().join(rel);
        std::fs::create_dir_all(file.parent().expect("parent")).expect("mkdir");
        std::fs::write(&file, "").expect("write");
        let base = dir.path().to_string_lossy().into_owned();
        let mut env: BTreeMap<String, String> = [
            ("LOCALAPPDATA".to_owned(), base.clone()),
            ("HOME".to_owned(), base),
        ]
        .into();
        env.insert(ENV_LAB_ROOT.to_owned(), String::new());
        assert_eq!(
            installed_config_file(&env),
            Some(file),
            "an empty lab root names nothing"
        );
        env.insert(ENV_LAB_ROOT.to_owned(), "D:/Lab".to_owned());
        assert_eq!(installed_config_file(&env), None);
    }

    #[test]
    fn git_bash_drive_paths_are_recognised() {
        for p in ["/c", "/c/Users/x.cotsav", "/D/saves", "/c\\x"] {
            assert!(is_msys_drive_path(p), "{p}");
        }
        for p in [
            "quick",
            "C:/Users/x",
            "C:\\x",
            "/cc/x",
            "/",
            "",
            "./c/x",
            "/1/x",
        ] {
            assert!(!is_msys_drive_path(p), "{p}");
        }
    }

    fn env(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect()
    }

    fn home() -> PathBuf {
        // Absolute on every platform: use the temp dir as a stand-in prefix.
        std::env::temp_dir().join("cotoroid-fake-home")
    }

    /// The lab the helper below injects when a test names none.
    fn test_lab() -> PathBuf {
        home().join("Test Lab")
    }

    /// `env(vars)` plus `KOTOR_LAB_ROOT` = `test_lab()`, for tests that fail before the lab matters.
    fn lab_env(vars: &[(&str, &str)]) -> BTreeMap<String, String> {
        let mut vars = env(vars);
        vars.entry(ENV_LAB_ROOT.to_owned())
            .or_insert_with(|| test_lab().to_string_lossy().into_owned());
        vars
    }

    /// Resolves with no checkout. A test that names no `lab_root` (file, env or
    /// CLI) gets `test_lab()` through `KOTOR_LAB_ROOT`: there is no built-in one.
    fn resolve_with(
        file: Option<&LocalPaths>,
        vars: &[(&str, &str)],
        cli: &CliOverrides,
    ) -> ResolvedConfig {
        let mut vars = env(vars);
        let named = file.is_some_and(|f| f.lab_root.is_some())
            || cli.lab_root.is_some()
            || vars.contains_key(ENV_LAB_ROOT);
        if !named {
            vars.insert(
                ENV_LAB_ROOT.to_owned(),
                test_lab().to_string_lossy().into_owned(),
            );
        }
        resolve(file, &vars, Some(&home()), cli).expect("resolve")
    }

    #[test]
    fn new_game_module_is_optional_and_lowercased() {
        let cfg = resolve_with(None, &[], &CliOverrides::default());
        assert_eq!(cfg.new_game_module, None);
        let file = LocalPaths {
            new_game_module: Some(" End_M01AA ".into()),
            ..LocalPaths::default()
        };
        let cfg = resolve_with(Some(&file), &[], &CliOverrides::default());
        assert_eq!(cfg.new_game_module.as_deref(), Some("end_m01aa"));
        assert_eq!(cfg.source_of("new_game_module"), Some(&ValueSource::File));
        let blank = LocalPaths {
            new_game_module: Some("  ".into()),
            ..LocalPaths::default()
        };
        let cfg = resolve_with(Some(&blank), &[], &CliOverrides::default());
        assert_eq!(cfg.new_game_module, None);
    }

    #[test]
    fn defaults_apply_without_a_file() {
        let cfg = resolve_with(None, &[], &CliOverrides::default());
        let lab = test_lab();
        assert_eq!(normalize(&cfg.lab_root), normalize(&lab));
        assert_eq!(
            cfg.vanilla_source,
            normalize(&lab.join("private/source/kotor1-vanilla"))
        );
        assert_eq!(
            cfg.k1cp_release,
            normalize(&lab.join("private/source/k1cp/1.10.0"))
        );
        assert_eq!(cfg.tools_root, normalize(&lab.join("tools")));
        assert_eq!(cfg.content_profile, ProfileId::K1Patched);
        assert_eq!(cfg.language, "en");
        assert_eq!(cfg.k1cp_hotfix, None);
        assert_eq!(cfg.k1cp_version.as_deref(), Some("1.10.0"));
        assert_eq!(
            cfg.source_of("lab_root"),
            Some(&ValueSource::Env(ENV_LAB_ROOT.to_owned()))
        );
    }

    #[test]
    fn file_beats_defaults_and_env_beats_file_and_cli_beats_env() {
        let lab = std::env::temp_dir().join("lab-from-file");
        let file = LocalPaths {
            lab_root: Some(lab.to_string_lossy().into_owned()),
            k1cp_release: Some("from/file".into()),
            ..LocalPaths::default()
        };
        let cfg = resolve_with(Some(&file), &[], &CliOverrides::default());
        assert_eq!(cfg.lab_root, normalize(&lab));
        assert_eq!(cfg.k1cp_release, normalize(&lab.join("from/file")));
        assert_eq!(cfg.source_of("k1cp_release"), Some(&ValueSource::File));

        let env_lab = std::env::temp_dir().join("lab-from-env");
        let cfg = resolve_with(
            Some(&file),
            &[
                (ENV_LAB_ROOT, &env_lab.to_string_lossy()),
                (ENV_K1CP_ROOT, "from/env"),
            ],
            &CliOverrides::default(),
        );
        assert_eq!(cfg.lab_root, normalize(&env_lab));
        assert_eq!(cfg.k1cp_release, normalize(&env_lab.join("from/env")));
        assert_eq!(
            cfg.source_of("k1cp_release"),
            Some(&ValueSource::Env(ENV_K1CP_ROOT.to_owned()))
        );

        let cli_lab = std::env::temp_dir().join("lab-from-cli");
        let cli = CliOverrides {
            lab_root: Some(cli_lab.to_string_lossy().into_owned()),
            k1cp_root: Some("from/cli".into()),
            ..CliOverrides::default()
        };
        let cfg = resolve_with(
            Some(&file),
            &[
                (ENV_LAB_ROOT, &env_lab.to_string_lossy()),
                (ENV_K1CP_ROOT, "from/env"),
            ],
            &cli,
        );
        assert_eq!(cfg.lab_root, normalize(&cli_lab));
        assert_eq!(cfg.k1cp_release, normalize(&cli_lab.join("from/cli")));
        assert_eq!(cfg.source_of("k1cp_release"), Some(&ValueSource::Cli));
        assert_eq!(cfg.source_of("lab_root"), Some(&ValueSource::Cli));
    }

    #[test]
    fn game_root_override_hits_only_the_active_profile() {
        let lab = std::env::temp_dir().join("lab-game-root");
        let lab_s = lab.to_string_lossy().into_owned();
        let vars = [(ENV_LAB_ROOT, lab_s.as_str()), (ENV_GAME_ROOT, "games/x")];

        let cfg = resolve_with(None, &vars, &CliOverrides::default());
        assert_eq!(cfg.k1cp_reference, normalize(&lab.join("games/x")));
        assert_eq!(
            cfg.vanilla_reference,
            normalize(&lab.join("private/installs/vanilla-reference"))
        );
        assert_eq!(cfg.active_profile().install_root, cfg.k1cp_reference);

        let vanilla = LocalPaths {
            content_profile: Some("k1-vanilla".into()),
            ..LocalPaths::default()
        };
        let cfg = resolve_with(Some(&vanilla), &vars, &CliOverrides::default());
        assert_eq!(cfg.vanilla_reference, normalize(&lab.join("games/x")));
        assert_eq!(
            cfg.k1cp_reference,
            normalize(&lab.join("private/installs/k1cp-reference"))
        );

        // The CLI flag beats the env var.
        let cli = CliOverrides {
            game_root: Some("games/cli".into()),
            ..CliOverrides::default()
        };
        let cfg = resolve_with(None, &vars, &cli);
        assert_eq!(cfg.k1cp_reference, normalize(&lab.join("games/cli")));
    }

    #[test]
    fn kotor2_has_its_own_paths_and_the_profile_picks_the_game_adr0064() {
        let lab = std::env::temp_dir().join("lab-k2");
        let lab_s = lab.to_string_lossy().into_owned();
        let vars = [
            (ENV_LAB_ROOT, lab_s.as_str()),
            (ENV_GAME_ROOT, "games/k2"),
            (ENV_K2, "1"),
        ];

        // KotOR I is the default and its folders are unchanged.
        let cfg = resolve_with(
            None,
            &[(ENV_LAB_ROOT, lab_s.as_str())],
            &CliOverrides::default(),
        );
        assert_eq!(cfg.game, GameId::K1);
        assert_eq!(
            cfg.cotoroid_saves,
            normalize(&lab.join("private/saves/cotoroid/k1"))
        );
        assert_eq!(cfg.mods_cache_root(GameId::K1), cfg.cache_root);
        assert_eq!(
            cfg.k2.vanilla_reference,
            normalize(&lab.join("private/installs/k2-vanilla-reference"))
        );
        assert_eq!(
            cfg.k2.vanilla_source,
            normalize(&lab.join("private/source/kotor2-vanilla"))
        );
        assert_eq!(
            cfg.k2.cotoroid_saves,
            normalize(&lab.join("private/saves/cotoroid/k2"))
        );

        // A KotOR II profile makes KotOR II the active game: the flat
        // per-game fields follow it, and the game root override reaches only
        // its install.
        let file = LocalPaths::parse(
            "content_profile = \"k2-vanilla\"
edition = \"gog\"
[k2]
edition = \"steam\"
new_game_module = \"001EBO\"
mods_root = \"mods2\"
",
        )
        .expect("parse");
        let cfg = resolve_with(Some(&file), &vars, &CliOverrides::default());
        assert_eq!(cfg.game, GameId::K2);
        assert_eq!(cfg.content_profile, ProfileId::K2Vanilla);
        assert_eq!(cfg.k2.vanilla_reference, normalize(&lab.join("games/k2")));
        assert_eq!(
            cfg.vanilla_reference,
            normalize(&lab.join("private/installs/vanilla-reference"))
        );
        assert_eq!(
            cfg.k1cp_reference,
            normalize(&lab.join("private/installs/k1cp-reference"))
        );
        assert_eq!(cfg.active_profile().install_root, cfg.k2.vanilla_reference);
        assert_eq!(cfg.active_profile().game(), GameId::K2);
        assert_eq!(cfg.cotoroid_saves, cfg.k2.cotoroid_saves);
        assert_eq!(cfg.edition.as_deref(), Some("steam"));
        assert_eq!(cfg.k1.edition.as_deref(), Some("gog"));
        assert_eq!(cfg.new_game_module.as_deref(), Some("001ebo"));
        assert_eq!(cfg.mods_root, Some(normalize(&lab.join("mods2"))));
        assert_eq!(cfg.k1.mods_root, None);
        assert_eq!(cfg.source_of("k2.edition"), Some(&ValueSource::File));
        assert_eq!(cfg.mods_cache_root(GameId::K2), cfg.cache_root.join("k2"));
        assert_eq!(cfg.game_paths(GameId::K1), &cfg.k1);

        // The KotOR II modded profile reads over the KotOR II install, with
        // its mod set cached apart from KotOR I's.
        let modded = cfg.profile(ProfileId::K2Modded);
        assert_eq!(modded.install_root, cfg.k2.vanilla_reference);
        assert!(modded.mod_set.is_some());

        // The CLI profile picks the game too.
        let cli = CliOverrides {
            content_profile: Some("k2-modded".into()),
            ..CliOverrides::default()
        };
        assert_eq!(resolve_with(None, &[(ENV_K2, "1")], &cli).game, GameId::K2);
    }

    fn k2_file(text: &str) -> LocalPaths {
        LocalPaths::parse(text).expect("parse")
    }

    #[test]
    fn kotor2_is_off_by_default_and_the_file_or_env_turns_it_on() {
        let cfg = resolve_with(None, &[], &CliOverrides::default());
        assert!(!cfg.k2_enabled);
        assert!(cfg.game_enabled(GameId::K1));
        assert!(!cfg.game_enabled(GameId::K2));
        assert_eq!(cfg.source_of("k2.enabled"), Some(&ValueSource::Default));

        let on = k2_file("[k2]\nenabled = true\n");
        let cfg = resolve_with(Some(&on), &[], &CliOverrides::default());
        assert!(cfg.k2_enabled && cfg.game_enabled(GameId::K2));
        assert_eq!(cfg.source_of("k2.enabled"), Some(&ValueSource::File));

        for (value, expected) in [("1", true), ("TRUE", true), ("0", false), ("false", false)] {
            let cfg = resolve_with(None, &[(ENV_K2, value)], &CliOverrides::default());
            assert_eq!(cfg.k2_enabled, expected, "{value}");
            assert_eq!(
                cfg.source_of("k2.enabled"),
                Some(&ValueSource::Env(ENV_K2.to_owned()))
            );
        }
        // The env var beats the file, both ways; junk falls through to the file.
        let cfg = resolve_with(Some(&on), &[(ENV_K2, "0")], &CliOverrides::default());
        assert!(!cfg.k2_enabled);
        let e = resolve(
            Some(&on),
            &lab_env(&[(ENV_K2, "maybe")]),
            Some(&home()),
            &CliOverrides::default(),
        )
        .expect_err("a value that is neither on nor off is refused");
        assert!(matches!(e, ConfigError::BadSwitch(ENV_K2, _)), "{e}");
        let off = k2_file("[k2]\nenabled = false\n");
        let cfg = resolve_with(Some(&off), &[(ENV_K2, "1")], &CliOverrides::default());
        assert!(cfg.k2_enabled);
    }

    #[test]
    fn a_kotor2_profile_is_refused_while_kotor2_is_off() {
        let resolve_err = |file: Option<&LocalPaths>, cli: &CliOverrides, vars: &[(&str, &str)]| {
            resolve(file, &lab_env(vars), Some(&home()), cli).expect_err("refused")
        };
        // From the file, from the CLI, and with the flag explicitly off.
        let from_file = k2_file("content_profile = \"k2-patched\"\n");
        let e = resolve_err(Some(&from_file), &CliOverrides::default(), &[]);
        assert!(matches!(e, ConfigError::GameDisabled), "{e}");
        assert!(e.to_string().contains("COTOROID_K2=1"), "{e}");
        assert!(
            e.to_string().contains("`enabled = true` under `[k2]`"),
            "{e}"
        );
        for name in ["k2-vanilla", "k2-patched", "k2-modded"] {
            let cli = CliOverrides {
                content_profile: Some(name.into()),
                ..CliOverrides::default()
            };
            let e = resolve_err(None, &cli, &[]);
            assert!(matches!(e, ConfigError::GameDisabled), "{name}: {e}");
            let e = resolve_err(None, &cli, &[(ENV_K2, "0")]);
            assert!(matches!(e, ConfigError::GameDisabled), "{name}: {e}");
            // On, it resolves.
            assert_eq!(
                resolve_with(None, &[(ENV_K2, "1")], &cli)
                    .content_profile
                    .as_str(),
                name
            );
        }
        // KotOR I profiles never need the flag.
        for name in ["k1-vanilla", "k1-patched", "k1-modded"] {
            let cli = CliOverrides {
                content_profile: Some(name.into()),
                ..CliOverrides::default()
            };
            assert_eq!(resolve_with(None, &[], &cli).game, GameId::K1);
        }
    }

    #[test]
    fn a_kotor2_save_is_refused_while_kotor2_is_off() {
        let on = resolve_with(None, &[(ENV_K2, "1")], &CliOverrides::default());
        let off = resolve_with(None, &[], &CliOverrides::default());
        for name in ["k2-vanilla", "k2-patched"] {
            assert!(on.profile_of_save(name, None).expect("on").is_some());
            let e = off.profile_of_save(name, None).expect_err("off");
            assert!(matches!(e, ConfigError::GameDisabled), "{e}");
        }
        assert!(off.profile_of_save("k2-modded", Some("ab")).is_err());
        assert!(
            off.profile_of_save("k1-patched", None)
                .expect("k1")
                .is_some()
        );
        assert!(off.profile_of_save("nonsense", None).expect("ok").is_none());
        assert!(ensure_game_enabled(GameId::K1, false).is_ok());
        assert!(ensure_game_enabled(GameId::K2, false).is_err());
        assert!(ensure_game_enabled(GameId::K2, true).is_ok());
    }

    #[test]
    fn k2_mods_go_over_the_patched_install_when_one_is_configured() {
        let lab = std::env::temp_dir().join("lab-k2-mods-base");
        let lab_s = lab.to_string_lossy().into_owned();
        let vars = [(ENV_LAB_ROOT, lab_s.as_str()), (ENV_K2, "1")];
        let root = |file: Option<&LocalPaths>, vars: &[(&str, &str)]| {
            resolve_with(file, vars, &CliOverrides::default())
                .install_root(ProfileId::K2Modded)
                .to_path_buf()
        };
        // No patched install named: the vanilla one.
        assert_eq!(
            root(None, &vars),
            normalize(&lab.join("private/installs/k2-vanilla-reference"))
        );
        let both = k2_file(
            "content_profile = \"k2-modded\"\n[k2]\nvanilla_reference = \"v2\"\npatched_reference = \"p2\"\n",
        );
        assert_eq!(root(Some(&both), &vars), normalize(&lab.join("p2")));
        // The game root override reaches the install the mods go over.
        let with_root = [
            (ENV_LAB_ROOT, lab_s.as_str()),
            (ENV_K2, "1"),
            (ENV_GAME_ROOT, "games/x"),
        ];
        assert_eq!(
            root(Some(&both), &with_root),
            normalize(&lab.join("games/x"))
        );
        let cfg = resolve_with(Some(&both), &with_root, &CliOverrides::default());
        assert_eq!(cfg.k2.vanilla_reference, normalize(&lab.join("v2")));
        // KotOR I's mods stay on the vanilla reference.
        assert_eq!(cfg.install_root(ProfileId::K1Modded), cfg.vanilla_reference);
    }

    #[test]
    fn k2_patched_has_its_own_root_and_the_game_root_override_reaches_it() {
        let lab = std::env::temp_dir().join("lab-k2-patched");
        let lab_s = lab.to_string_lossy().into_owned();
        let vars = [(ENV_LAB_ROOT, lab_s.as_str()), (ENV_K2, "1")];
        let cfg = resolve_with(None, &vars, &CliOverrides::default());
        assert_eq!(
            cfg.install_root(ProfileId::K2Patched),
            normalize(&lab.join("private/installs/k2-patched-reference"))
        );
        assert_eq!(
            cfg.k2.patched_reference,
            cfg.install_root(ProfileId::K2Patched)
        );
        assert_eq!(cfg.k1.patched_reference, cfg.k1cp_reference);
        assert_eq!(
            cfg.source_of("k2.patched_reference"),
            Some(&ValueSource::Default)
        );
        assert!(!cfg.profile(ProfileId::K2Patched).id.is_modded());
        assert!(cfg.profile(ProfileId::K2Patched).mod_set.is_none());

        // The file key moves it; KOTOR_GAME_ROOT reaches only the active
        // KotOR II profile's root.
        let file = k2_file("content_profile = \"k2-patched\"\n[k2]\npatched_reference = \"p2\"\n");
        let cfg = resolve_with(Some(&file), &vars, &CliOverrides::default());
        assert_eq!(cfg.k2.patched_reference, normalize(&lab.join("p2")));
        assert_eq!(cfg.active_profile().install_root, cfg.k2.patched_reference);
        let with_root = [
            (ENV_LAB_ROOT, lab_s.as_str()),
            (ENV_K2, "1"),
            (ENV_GAME_ROOT, "games/x"),
        ];
        let cfg = resolve_with(Some(&file), &with_root, &CliOverrides::default());
        assert_eq!(cfg.k2.patched_reference, normalize(&lab.join("games/x")));
        assert_eq!(
            cfg.k2.vanilla_reference,
            normalize(&lab.join("private/installs/k2-vanilla-reference"))
        );
        let vanilla = k2_file("content_profile = \"k2-vanilla\"\n");
        let cfg = resolve_with(Some(&vanilla), &with_root, &CliOverrides::default());
        assert_eq!(cfg.k2.vanilla_reference, normalize(&lab.join("games/x")));
        assert_eq!(
            cfg.k2.patched_reference,
            normalize(&lab.join("private/installs/k2-patched-reference"))
        );
    }

    #[test]
    fn an_unknown_k2_key_is_an_error() {
        assert!(
            LocalPaths::parse(
                "[k2]
k1cp_release = \"x\"
"
            )
            .is_err()
        );
    }

    #[test]
    fn empty_env_values_are_ignored() {
        let file = LocalPaths {
            lab_root: Some(test_lab().to_string_lossy().into_owned()),
            ..LocalPaths::default()
        };
        let cfg = resolve_with(
            Some(&file),
            &[(ENV_LAB_ROOT, ""), (ENV_GAME_ROOT, "  ")],
            &CliOverrides::default(),
        );
        assert_eq!(cfg.source_of("lab_root"), Some(&ValueSource::File));
        assert_eq!(cfg.source_of("k1cp_reference"), Some(&ValueSource::Default));
    }

    #[test]
    fn tilde_is_expanded_from_the_injected_home() {
        let file = LocalPaths {
            lab_root: Some("~/Labs/Kotor".into()),
            saves_root: Some("~".into()),
            cache_root: Some("~\\winstyle".into()),
            ..LocalPaths::default()
        };
        let cfg = resolve_with(Some(&file), &[], &CliOverrides::default());
        assert_eq!(cfg.lab_root, normalize(&home().join("Labs/Kotor")));
        assert_eq!(cfg.saves_root, normalize(&home()));
        assert_eq!(cfg.cache_root, normalize(&home().join("winstyle")));
    }

    #[test]
    fn tilde_without_a_home_is_an_error_but_absolute_paths_are_fine() {
        let file = LocalPaths {
            lab_root: Some("~/Lab".into()),
            ..LocalPaths::default()
        };
        let err = resolve(
            Some(&file),
            &BTreeMap::new(),
            None,
            &CliOverrides::default(),
        )
        .expect_err("a `~` lab_root needs a home");
        assert!(matches!(err, ConfigError::NoHomeDirectory(_)), "{err}");

        let lab = std::env::temp_dir().join("abs-lab");
        let vars = env(&[(ENV_LAB_ROOT, &lab.to_string_lossy())]);
        let cfg = resolve(None, &vars, None, &CliOverrides::default()).expect("absolute");
        assert_eq!(cfg.lab_root, normalize(&lab));
    }

    #[test]
    fn home_falls_back_from_userprofile_to_home() {
        assert_eq!(
            home_from_env(&env(&[("USERPROFILE", "u"), ("HOME", "h")])),
            Some(PathBuf::from("u"))
        );
        assert_eq!(
            home_from_env(&env(&[("USERPROFILE", ""), ("HOME", "h")])),
            Some(PathBuf::from("h"))
        );
        assert_eq!(
            home_from_env(&env(&[("HOME", "h")])),
            Some(PathBuf::from("h"))
        );
        assert_eq!(home_from_env(&env(&[])), None);
    }

    #[test]
    fn relative_lab_root_is_rejected() {
        let vars = env(&[(ENV_LAB_ROOT, "relative/lab")]);
        let err = resolve(None, &vars, Some(&home()), &CliOverrides::default())
            .expect_err("relative lab root");
        assert!(matches!(err, ConfigError::RelativeLabRoot(_)), "{err}");
    }

    #[test]
    fn spaces_and_non_ascii_paths_survive_resolution() {
        let weird_home = std::env::temp_dir().join("Üser Näme 日本 with spaces");
        let lab = weird_home.join("Documents/Ünï Lab");
        let file = LocalPaths {
            lab_root: Some(lab.to_string_lossy().into_owned()),
            vanilla_source: Some("private/Spiel Daten/käse".into()),
            ..LocalPaths::default()
        };
        let cfg = resolve(
            Some(&file),
            &BTreeMap::new(),
            Some(&weird_home),
            &CliOverrides::default(),
        )
        .expect("resolve");
        assert_eq!(cfg.lab_root, normalize(&lab));
        assert_eq!(
            cfg.vanilla_source,
            normalize(&lab.join("private/Spiel Daten/käse"))
        );
    }

    #[test]
    fn config_file_in_a_weird_directory_loads_and_missing_file_is_none() {
        let dir = tempfile::tempdir().expect("tempdir");
        let weird = dir.path().join("Çonfig dir 日本").join("config");
        std::fs::create_dir_all(&weird).expect("mkdir");
        let file = weird.join("local.paths.toml");
        std::fs::write(
            &file,
            "lab_root = \"~/Labor Ünïcode\"\nlanguage = \"de\"\nk1cp_hotfix = \"1.10.1\"\n",
        )
        .expect("write");

        let loaded = load_config_file(&file).expect("load").expect("present");
        assert_eq!(loaded.language.as_deref(), Some("de"));
        let cfg = resolve_with(Some(&loaded), &[], &CliOverrides::default());
        assert_eq!(cfg.lab_root, normalize(&home().join("Labor Ünïcode")));
        assert_eq!(cfg.language, "de");
        assert_eq!(cfg.k1cp_hotfix.as_deref(), Some("1.10.1"));
        assert_eq!(cfg.active_profile().k1cp_hotfix.as_deref(), Some("1.10.1"));

        assert!(find_config_file(&weird.join("deeper-that-does-not-exist")).is_some());
        let missing = dir.path().join("nope.toml");
        assert!(
            load_config_file(&missing)
                .expect("missing is fine")
                .is_none()
        );
    }

    #[test]
    fn k1_vanilla_profile_carries_no_k1cp_metadata() {
        let file = LocalPaths {
            content_profile: Some("k1-vanilla".into()),
            k1cp_hotfix: Some("1.10.1".into()),
            ..LocalPaths::default()
        };
        let cfg = resolve_with(Some(&file), &[], &CliOverrides::default());
        let profile = cfg.active_profile();
        assert_eq!(profile.id, ProfileId::K1Vanilla);
        assert_eq!(profile.k1cp_version, None);
        assert_eq!(profile.k1cp_hotfix, None);
        assert_eq!(
            cfg.profile(ProfileId::K1Patched).k1cp_hotfix.as_deref(),
            Some("1.10.1")
        );
    }

    #[test]
    fn a_retired_gameplay_mode_key_still_loads() {
        let parsed = LocalPaths::parse("gameplay_mode = \"classic\"\n").expect("old file parses");
        assert!(parsed.retired_gameplay_mode.is_some());
        let cfg = resolve_with(Some(&parsed), &[], &CliOverrides::default());
        assert_eq!(cfg.content_profile, ProfileId::K1Patched);
        assert_eq!(cfg.source_of("gameplay_mode"), None);
    }

    #[test]
    fn k1_modded_is_a_profile_over_the_vanilla_reference() {
        let file = LocalPaths {
            content_profile: Some("k1-modded".into()),
            ..LocalPaths::default()
        };
        let cfg = resolve_with(Some(&file), &[], &CliOverrides::default());
        assert_eq!(cfg.content_profile, ProfileId::K1Modded);
        let profile = cfg.active_profile();
        assert_eq!(profile.install_root, cfg.vanilla_reference);
        assert_eq!(profile.k1cp_version, None);
        let set = profile.mod_set.as_ref().expect("a mod set");
        assert_eq!(set.cache_root(), cfg.cache_root);
        // `--profile k1-modded` on the command line too, and the game-root
        // override hits the base it reads over.
        let cli = CliOverrides {
            content_profile: Some("k1-modded".into()),
            game_root: Some("C:/elsewhere".into()),
            ..CliOverrides::default()
        };
        let cfg = resolve_with(None, &[], &cli);
        assert_eq!(cfg.content_profile, ProfileId::K1Modded);
        assert!(cfg.vanilla_reference.ends_with("elsewhere"));
        assert_eq!(cfg.active_profile().install_root, cfg.vanilla_reference);
        // The other profiles carry no mod set.
        assert!(cfg.profile(ProfileId::K1Vanilla).mod_set.is_none());
        assert!(cfg.profile(ProfileId::K1Patched).mod_set.is_none());
    }

    #[test]
    fn unknown_profile_and_unknown_keys_are_errors() {
        let file = LocalPaths {
            content_profile: Some("k1-modded2".into()),
            ..LocalPaths::default()
        };
        let err = resolve(
            Some(&file),
            &lab_env(&[]),
            Some(&home()),
            &CliOverrides::default(),
        )
        .expect_err("unknown profile");
        assert!(matches!(err, ConfigError::UnknownProfile(_)), "{err}");

        let err = LocalPaths::parse("lab_rot = \"x\"").expect_err("typo");
        assert!(matches!(err, ConfigError::Parse { .. }), "{err}");
        assert!(LocalPaths::parse("this is not toml").is_err());
    }

    proptest::proptest! {
        #[test]
        fn resolve_and_parse_never_panic(
            lab in ".*",
            other in ".*",
            text in ".*",
        ) {
            let file = LocalPaths {
                lab_root: Some(lab),
                vanilla_source: Some(other.clone()),
                k1cp_hotfix: Some(other),
                ..LocalPaths::default()
            };
            let _ = resolve(Some(&file), &BTreeMap::new(), Some(&home()), &CliOverrides::default());
            let _ = resolve(Some(&file), &BTreeMap::new(), None, &CliOverrides::default());
            let _ = LocalPaths::parse(&text);
        }
    }

    #[test]
    fn mods_root_is_optional_and_mod_list_defaults_beside_the_config() {
        let cfg = resolve_with(None, &[], &CliOverrides::default());
        assert_eq!(cfg.mods_root, None);
        assert!(cfg.mod_list.ends_with("cotoroid/config/local.mods.toml"));
        assert!(cfg.mod_list.starts_with(&cfg.lab_root));
        let file = LocalPaths {
            mods_root: Some("mods in".into()),
            mod_list: Some("elsewhere/list.toml".into()),
            ..LocalPaths::default()
        };
        let cfg = resolve_with(Some(&file), &[], &CliOverrides::default());
        assert_eq!(cfg.mods_root, Some(cfg.lab_root.join("mods in")));
        assert_eq!(cfg.mod_list, cfg.lab_root.join("elsewhere/list.toml"));
        assert_eq!(cfg.source_of("mods_root"), Some(&ValueSource::File));
        assert_eq!(cfg.source_of("mod_list"), Some(&ValueSource::File));
        let blank = LocalPaths {
            mods_root: Some("  ".into()),
            ..LocalPaths::default()
        };
        let cfg = resolve_with(Some(&blank), &[], &CliOverrides::default());
        assert_eq!(cfg.mods_root, None);
    }

    #[test]
    fn example_config_parses_and_matches_the_documented_values() {
        let text = include_str!("../../../config/local.paths.example.toml");
        let parsed = LocalPaths::parse(text).expect("example parses");
        assert_eq!(
            parsed.k1cp_release.as_deref(),
            Some("private/source/k1cp/1.10.0")
        );
        assert_eq!(parsed.k1cp_hotfix.as_deref(), Some("1.10.1"));
        assert!(parsed.retired_gameplay_mode.is_none());
        assert_eq!(parsed.k2.as_ref().and_then(|k| k.enabled), Some(false));
        let cfg = resolve_with(Some(&parsed), &[], &CliOverrides::default());
        assert_eq!(cfg.content_profile, ProfileId::K1Patched);
        // The example names its lab: a checkout supplies none (ADR-0061 amendment 9).
        assert_eq!(cfg.lab_root, normalize(&home().join("cotoroid-lab")));
    }

    #[test]
    fn a_checkout_supplies_the_mod_list_but_never_the_lab_root() {
        let checkout = home().join("Some Folder").join("my-clone");
        let err = resolve_in(
            None,
            &BTreeMap::new(),
            Some(&home()),
            &CliOverrides::default(),
            Some(&checkout),
        )
        .expect_err("the folder above a clone is not a lab");
        assert!(matches!(err, ConfigError::NoLabRoot), "{err}");

        let lab = home().join("Lab");
        let vars = env(&[(ENV_LAB_ROOT, &lab.to_string_lossy())]);
        let cfg = resolve_in(
            None,
            &vars,
            Some(&home()),
            &CliOverrides::default(),
            Some(&checkout),
        )
        .expect("resolves");
        assert_eq!(cfg.lab_root, lab);
        assert_eq!(
            cfg.mod_list,
            checkout.join("config").join("local.mods.toml")
        );
        assert_eq!(cfg.cache_root, lab.join("private").join("caches"));
    }

    #[test]
    fn a_configured_lab_root_beats_the_checkout() {
        let checkout = home().join("Lab").join("repo");
        let other = home().join("Elsewhere");
        let file = LocalPaths {
            lab_root: Some(other.to_string_lossy().into_owned()),
            ..LocalPaths::default()
        };
        let cfg = resolve_in(
            Some(&file),
            &BTreeMap::new(),
            Some(&home()),
            &CliOverrides::default(),
            Some(&checkout),
        )
        .expect("resolves");
        assert_eq!(cfg.lab_root, other);
        assert_eq!(cfg.source_of("lab_root"), Some(&ValueSource::File));

        let env_lab = home().join("FromEnv");
        let vars = env(&[(ENV_LAB_ROOT, &env_lab.to_string_lossy())]);
        let cfg = resolve_in(
            None,
            &vars,
            Some(&home()),
            &CliOverrides::default(),
            Some(&checkout),
        )
        .expect("resolves");
        assert_eq!(cfg.lab_root, env_lab);
    }

    #[test]
    fn no_checkout_and_no_lab_root_is_an_error() {
        let err = resolve_in(
            None,
            &BTreeMap::new(),
            Some(&home()),
            &CliOverrides::default(),
            None,
        )
        .expect_err("no built-in lab root");
        assert!(matches!(err, ConfigError::NoLabRoot), "{err}");
        let blank = LocalPaths {
            lab_root: Some("  ".into()),
            ..LocalPaths::default()
        };
        let err = resolve_in(
            Some(&blank),
            &env(&[(ENV_LAB_ROOT, "")]),
            Some(&home()),
            &CliOverrides::default(),
            None,
        )
        .expect_err("blank values name nothing");
        assert!(matches!(err, ConfigError::NoLabRoot), "{err}");
    }

    #[test]
    fn no_checkout_with_a_configured_lab_root_uses_it() {
        let lab = home().join("Elsewhere");
        let cfg = resolve_in(
            None,
            &env(&[(ENV_LAB_ROOT, &lab.to_string_lossy())]),
            Some(&home()),
            &CliOverrides::default(),
            None,
        )
        .expect("resolves");
        assert_eq!(cfg.lab_root, lab);
        assert!(cfg.mod_list.starts_with(&lab));
    }

    /// A lab with a main checkout `repo` and a linked worktree
    /// `worktrees/wt`, laid out as Git writes them.
    fn fake_lab(gitdir_line: impl Fn(&Path) -> String) -> (tempfile::TempDir, PathBuf, PathBuf) {
        let dir = tempfile::tempdir().expect("tempdir");
        let repo = dir.path().join("repo");
        let admin = repo.join(".git").join("worktrees").join("wt");
        std::fs::create_dir_all(&admin).expect("mkdir");
        std::fs::write(admin.join("commondir"), "../..\n").expect("commondir");
        let wt = dir.path().join("worktrees").join("wt");
        std::fs::create_dir_all(wt.join("crates").join("x")).expect("mkdir");
        std::fs::write(wt.join(".git"), gitdir_line(&admin)).expect(".git");
        (dir, repo, wt)
    }

    #[test]
    fn the_main_checkout_is_found_from_the_checkout_and_its_worktrees() {
        let (_dir, repo, wt) =
            fake_lab(|admin| format!("gitdir: {}\n", admin.to_string_lossy().replace('\\', "/")));
        std::fs::create_dir_all(repo.join("a").join("b")).expect("mkdir");
        assert_eq!(main_checkout(&repo.join("a").join("b")), Some(repo.clone()));
        assert_eq!(
            main_checkout(&wt.join("crates").join("x")),
            Some(repo.clone())
        );
        assert_eq!(main_checkout(&wt), Some(repo));
    }

    /// Tests run in the crate's folder, two below the checkout's.
    #[test]
    fn a_relative_start_is_searched_from_above_the_working_folder_too() {
        let here = std::env::current_dir().expect("working folder");
        for start in [".", "src"] {
            let (relative, whole) = (Path::new(start), here.join(start));
            assert!(
                absolute(relative).starts_with(&here) && absolute(relative).is_absolute(),
                "{start:?}"
            );
            assert_eq!(main_checkout(relative), main_checkout(&whole), "{start:?}");
            assert_eq!(
                find_config_file(relative),
                find_config_file(&whole),
                "{start:?}"
            );
        }
    }

    #[test]
    fn a_relative_gitdir_is_followed() {
        let (_dir, repo, wt) = fake_lab(|_| "gitdir: ../../repo/.git/worktrees/wt\n".to_owned());
        assert_eq!(main_checkout(&wt), Some(repo));
    }

    #[test]
    fn unknown_layouts_have_no_main_checkout() {
        let dir = tempfile::tempdir().expect("tempdir");
        assert_eq!(main_checkout(dir.path()), None);
        // A submodule: its gitdir has no commondir file.
        let modules = dir
            .path()
            .join("super")
            .join(".git")
            .join("modules")
            .join("sub");
        std::fs::create_dir_all(&modules).expect("mkdir");
        let sub = dir.path().join("super").join("sub");
        std::fs::create_dir_all(&sub).expect("mkdir");
        std::fs::write(sub.join(".git"), "gitdir: ../.git/modules/sub\n").expect(".git");
        assert_eq!(main_checkout(&sub), None);
        // A malformed .git file.
        std::fs::write(sub.join(".git"), "nonsense").expect(".git");
        assert_eq!(main_checkout(&sub), None);
    }

    #[test]
    fn a_worktree_reads_the_main_checkouts_config_file() {
        let (_dir, repo, wt) = fake_lab(|admin| format!("gitdir: {}\n", admin.to_string_lossy()));
        assert_eq!(find_config_file(&wt), None);
        let file = repo.join("config").join("local.paths.toml");
        std::fs::create_dir_all(file.parent().expect("parent")).expect("mkdir");
        std::fs::write(&file, "").expect("write");
        assert_eq!(find_config_file(&wt.join("crates").join("x")), Some(file));
    }
}
