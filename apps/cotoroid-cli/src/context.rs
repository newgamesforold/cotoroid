// SPDX-License-Identifier: GPL-3.0-or-later

//! Loads the resolved configuration for CLI commands. All inputs (working
//! directory, environment) are passed in so tests never touch the real ones.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, bail};
use cotoroid_resources::{
    CliOverrides, ConfigError, GameId, LocalPaths, ProfileId, ResolvedConfig, find_config_file,
    home_from_env, installed_config_file, load_config_file, main_checkout, resolve_in,
};

/// Configuration-related command-line flags (all optional).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ConfigArgs {
    /// `--config <file>`: use this file instead of searching for one.
    pub config: Option<PathBuf>,
    /// `--lab-root`.
    pub lab_root: Option<String>,
    /// `--game-root`.
    pub game_root: Option<String>,
    /// `--k1cp-root`.
    pub k1cp_root: Option<String>,
    /// `--profile`.
    pub profile: Option<String>,
    /// `--game`: `k1` or `k2` (ADR-0064). Picks the game's default profile when
    /// `--profile` is absent; a contradiction with `--profile` is an error.
    pub game: Option<String>,
}

/// A loaded configuration and where it came from.
#[derive(Debug, Clone)]
pub struct Loaded {
    /// The resolved configuration.
    pub config: ResolvedConfig,
    /// The config file that was read, if any.
    pub config_file: Option<PathBuf>,
    /// The home directory used for `~` expansion.
    pub home: Option<PathBuf>,
}

/// The config file a command reads and its parsed contents (`None` for
/// both when there is no file).
fn read_config_file(
    args: &ConfigArgs,
    cwd: &Path,
    env: &BTreeMap<String, String>,
) -> anyhow::Result<(Option<PathBuf>, Option<LocalPaths>)> {
    let config_file = match &args.config {
        Some(explicit) => {
            if !explicit.is_file() {
                bail!("config file {} does not exist", explicit.display());
            }
            Some(explicit.clone())
        }
        // `--lab-root` names a lab, like KOTOR_LAB_ROOT: the installed config is not read then.
        None => find_config_file(cwd).or_else(|| {
            args.lab_root
                .is_none()
                .then(|| installed_config_file(env))
                .flatten()
        }),
    };
    let file = match &config_file {
        Some(path) => {
            load_config_file(path).with_context(|| format!("while loading {}", path.display()))?
        }
        None => None,
    };
    Ok((config_file, file))
}

/// Whether KotOR II is turned on for this command's configuration (the `[k2]
/// enabled` key or `COTOROID_K2`; default off). For commands that do not
/// resolve the whole configuration, such as `setup`.
///
/// # Errors
///
/// An unreadable or malformed config file, or a missing `--config` file.
pub fn k2_enabled(
    args: &ConfigArgs,
    cwd: &Path,
    env: &BTreeMap<String, String>,
) -> anyhow::Result<bool> {
    let (_, file) = read_config_file(args, cwd, env)?;
    Ok(cotoroid_resources::k2_enabled(file.as_ref(), env)?.0)
}

/// Resolves the configuration for a command.
///
/// Without `--config`, `config/local.paths.toml` is searched for in `cwd` and
/// its ancestors; no file means defaults. With `--config`, the file must exist.
///
/// # Errors
///
/// An unreadable or malformed config file, a missing `--config` file, or any
/// resolution error (see [`cotoroid_resources::ConfigError`]).
pub fn load(
    args: &ConfigArgs,
    cwd: &Path,
    env: &BTreeMap<String, String>,
) -> anyhow::Result<Loaded> {
    let (config_file, file) = read_config_file(args, cwd, env)?;
    let home = home_from_env(env);
    let game = match args.game.as_deref() {
        Some(name) => Some(
            GameId::parse(name)
                .with_context(|| format!("unknown game `{name}` (expected `k1` or `k2`)"))?,
        ),
        None => None,
    };
    if let (Some(game), Some(profile)) = (game, args.profile.as_deref())
        && let Some(id) = ProfileId::parse(profile)
        && id.game() != game
    {
        bail!(
            "--game {game} contradicts --profile {profile} (a {} profile)",
            id.game()
        );
    }
    let checkout = main_checkout(cwd);
    let resolve = |profile: Option<String>| {
        let cli = CliOverrides {
            lab_root: args.lab_root.clone(),
            game_root: args.game_root.clone(),
            k1cp_root: args.k1cp_root.clone(),
            content_profile: profile,
        };
        resolve_in(
            file.as_ref(),
            env,
            home.as_deref(),
            &cli,
            checkout.as_deref(),
        )
        .context("cannot resolve configuration")
    };
    let mut config = resolve(args.profile.clone())?;
    // `--game` alone: keep the configured profile when it is that game's, else
    // take the game's default (`k1-patched` or `k2-patched`).
    if let Some(game) = game
        && args.profile.is_none()
        && config.game != game
    {
        let default = ProfileId::default_of(game);
        config = resolve(Some(default.as_str().to_owned()))?;
    }
    Ok(Loaded {
        config,
        config_file,
        home,
    })
}

/// The configured lab root, or `None` when none is configured (a fresh clone,
/// CI): for commands that work without a game, such as `leak-check`.
///
/// # Errors
///
/// As [`load`], except that a missing `lab_root` is not an error. A
/// configuration that is there but broken still is.
pub fn optional_lab_root(
    args: &ConfigArgs,
    cwd: &Path,
    env: &BTreeMap<String, String>,
) -> anyhow::Result<Option<PathBuf>> {
    match load(args, cwd, env) {
        Ok(loaded) => Ok(Some(loaded.config.lab_root)),
        Err(e)
            if matches!(
                e.downcast_ref::<ConfigError>(),
                Some(ConfigError::NoLabRoot)
            ) =>
        {
            Ok(None)
        }
        Err(e) => Err(e),
    }
}

/// Refuses a KotOR II configuration for tooling that is KotOR I-only (K1CP
/// diffs, K1CP probes, the Endar Spire scenario; ADR-0064).
///
/// # Errors
///
/// The active game is KotOR II.
pub fn require_k1(config: &ResolvedConfig, what: &str) -> anyhow::Result<()> {
    if config.game != GameId::K1 {
        bail!(
            "{what} is KotOR I tooling (K1CP, KotOR I modules); the active profile `{}` is a {} profile",
            config.content_profile,
            config.game.title()
        );
    }
    Ok(())
}

/// [`load`] with the process working directory and environment.
///
/// # Errors
///
/// As [`load`], or if the working directory cannot be determined.
pub fn load_from_cwd(args: &ConfigArgs) -> anyhow::Result<Loaded> {
    let cwd = std::env::current_dir().context("cannot determine current directory")?;
    load(args, &cwd, &cotoroid_resources::process_env())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(pairs: &[(&str, &Path)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), v.to_string_lossy().into_owned()))
            .collect()
    }

    #[test]
    fn config_file_is_found_in_ancestors_and_env_beats_it() {
        let dir = tempfile::tempdir().expect("tempdir");
        let lab_in_file = dir.path().join("lab file");
        let lab_in_env = dir.path().join("lab env");
        std::fs::create_dir_all(dir.path().join("config")).expect("mkdir");
        std::fs::create_dir_all(dir.path().join("repo/sub")).expect("mkdir");
        std::fs::write(
            dir.path().join("config/local.paths.toml"),
            format!("lab_root = {:?}\n", lab_in_file.to_string_lossy()),
        )
        .expect("write");

        let cwd = dir.path().join("repo/sub");
        let loaded = load(&ConfigArgs::default(), &cwd, &BTreeMap::new()).expect("load");
        assert_eq!(loaded.config.lab_root, lab_in_file);
        assert!(loaded.config_file.is_some());

        let vars = env(&[("KOTOR_LAB_ROOT", &lab_in_env)]);
        let loaded = load(&ConfigArgs::default(), &cwd, &vars).expect("load");
        assert_eq!(loaded.config.lab_root, lab_in_env);
    }

    #[test]
    fn explicit_missing_config_is_an_error_but_no_config_is_defaults() {
        let dir = tempfile::tempdir().expect("tempdir");
        let args = ConfigArgs {
            config: Some(dir.path().join("missing.toml")),
            ..ConfigArgs::default()
        };
        assert!(load(&args, dir.path(), &BTreeMap::new()).is_err());

        // Outside a checkout, with no config file, only the lab root must be named.
        let home = env(&[("USERPROFILE", dir.path())]);
        assert!(load(&ConfigArgs::default(), dir.path(), &home).is_err());
        let vars = env(&[("KOTOR_LAB_ROOT", dir.path())]);
        let loaded = load(&ConfigArgs::default(), dir.path(), &vars).expect("defaults");
        assert!(loaded.config_file.is_none());
        assert!(loaded.config.lab_root.starts_with(dir.path()));
    }

    #[test]
    fn cli_flags_win() {
        let dir = tempfile::tempdir().expect("tempdir");
        let lab_env = dir.path().join("env");
        let lab_cli = dir.path().join("cli");
        let args = ConfigArgs {
            lab_root: Some(lab_cli.to_string_lossy().into_owned()),
            ..ConfigArgs::default()
        };
        let vars = env(&[("KOTOR_LAB_ROOT", &lab_env)]);
        let loaded = load(&args, dir.path(), &vars).expect("load");
        assert_eq!(loaded.config.lab_root, lab_cli);
    }
}

#[cfg(test)]
mod game_tests {
    use super::*;

    /// KotOR II is on here (`COTOROID_K2=1`); `load_k2` sets the flag itself.
    fn load_with(game: Option<&str>, profile: Option<&str>) -> anyhow::Result<Loaded> {
        load_k2(game, profile, Some("1"))
    }

    fn load_k2(
        game: Option<&str>,
        profile: Option<&str>,
        k2_env: Option<&str>,
    ) -> anyhow::Result<Loaded> {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut vars: BTreeMap<String, String> = [(
            "KOTOR_LAB_ROOT".to_owned(),
            dir.path().to_string_lossy().into_owned(),
        )]
        .into();
        if let Some(v) = k2_env {
            vars.insert("COTOROID_K2".to_owned(), v.to_owned());
        }
        let args = ConfigArgs {
            game: game.map(str::to_owned),
            profile: profile.map(str::to_owned),
            ..ConfigArgs::default()
        };
        load(&args, dir.path(), &vars)
    }

    #[test]
    fn game_k2_selects_k2_patched() {
        let l = load_with(Some("k2"), None).expect("load");
        assert_eq!(l.config.content_profile, ProfileId::K2Patched);
        assert_eq!(l.config.game, GameId::K2);
        let l = load_with(Some("tsl"), None).expect("load");
        assert_eq!(l.config.game, GameId::K2);
    }

    #[test]
    fn kotor2_is_refused_while_it_is_off_and_never_falls_back_to_k1() {
        for (game, profile) in [(Some("k2"), None), (None, Some("k2-patched"))] {
            let e = load_k2(game, profile, None).expect_err("off by default");
            assert!(
                format!("{e:#}").contains("KotOR II is not enabled"),
                "{e:#}"
            );
            let e = load_k2(game, profile, Some("0")).expect_err("explicitly off");
            assert!(format!("{e:#}").contains("COTOROID_K2=1"), "{e:#}");
        }
        // KotOR I is unaffected.
        assert!(load_k2(Some("k1"), None, None).is_ok());
        assert!(load_k2(None, None, None).is_ok());
        // A config file with `[k2] enabled = true` turns it on.
        let dir = tempfile::tempdir().expect("tempdir");
        let file = dir.path().join("paths.toml");
        std::fs::write(&file, "[k2]\nenabled = true\n").expect("write");
        let args = ConfigArgs {
            config: Some(file),
            game: Some("k2".to_owned()),
            ..ConfigArgs::default()
        };
        let vars: BTreeMap<String, String> = [(
            "KOTOR_LAB_ROOT".to_owned(),
            dir.path().to_string_lossy().into_owned(),
        )]
        .into();
        assert!(k2_enabled(&args, dir.path(), &vars).expect("flag"));
        let l = load(&args, dir.path(), &vars).expect("load");
        assert_eq!(l.config.content_profile, ProfileId::K2Patched);
        let off = ConfigArgs {
            config: args.config.clone(),
            ..ConfigArgs::default()
        };
        let vars_off: BTreeMap<String, String> = [("COTOROID_K2".to_owned(), "0".to_owned())]
            .into_iter()
            .chain(vars)
            .collect();
        assert!(!k2_enabled(&off, dir.path(), &vars_off).expect("flag"));
    }

    #[test]
    fn game_k1_selects_k1cp_and_default_is_unchanged() {
        let l = load_with(Some("k1"), None).expect("load");
        assert_eq!(l.config.content_profile, ProfileId::K1Patched);
        let l = load_with(None, None).expect("load");
        assert_eq!(l.config.content_profile, ProfileId::K1Patched);
    }

    #[test]
    fn profile_alone_implies_its_game() {
        let l = load_with(None, Some("k2-modded")).expect("load");
        assert_eq!(l.config.game, GameId::K2);
        let l = load_with(Some("k2"), Some("k2-modded")).expect("load");
        assert_eq!(l.config.content_profile, ProfileId::K2Modded);
    }

    #[test]
    fn game_contradicting_profile_is_an_error() {
        let e = load_with(Some("k1"), Some("k2-vanilla")).expect_err("must fail");
        assert!(e.to_string().contains("contradicts"), "{e}");
        assert!(load_with(Some("k2"), Some("k1-vanilla")).is_err());
        assert!(load_with(Some("k3"), None).is_err());
    }

    #[test]
    fn k2_mods_cache_is_under_k2() {
        let l = load_with(Some("k2"), None).expect("load");
        assert_eq!(
            l.config.mods_cache_root(l.config.game),
            l.config.cache_root.join("k2")
        );
        let l = load_with(Some("k1"), None).expect("load");
        assert_eq!(l.config.mods_cache_root(l.config.game), l.config.cache_root);
    }
}
