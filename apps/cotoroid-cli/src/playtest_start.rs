// SPDX-License-Identifier: GPL-3.0-or-later

//! Where a `playtest` run's world comes from: a new game at the start module,
//! a Cotoroid save (`--from-cotoroid-save NAME`) or an original save
//! (`--from-save ID`).
//!
//! One function ([`build_world`]) builds the world for a run and for its
//! replay, from the [`ScenarioConfig`] alone, so the two cannot disagree. A
//! save start records the save's name and its hash in the scenario; the
//! replay restores the same save, compares the hash and refuses on a
//! difference or on a save this build refuses (no silent failures).
//!
//! * A **Cotoroid save** carries the dice key of the run that saved it, so
//!   every seed would play alike; the run's seed is given to the world's dice
//!   with [`World::reseed_dice`] right after the restore, and recorded in the
//!   scenario (`reseed`).
//! * An **original save** starts a world from the run's seed, as `saves load`
//!   does, and needs no reseed.

use std::collections::BTreeMap;
use std::sync::Arc;

use clap::Args;
use cotoroid_core::{
    LoadOptions, ManagerModuleSource, PlayerSpec, World, load_module_with_player,
    world_save::{RestoreContext, RestoreMode, restore_world_with},
};
use cotoroid_playtest::{ScenarioConfig, StartKind, content_fingerprints};
use cotoroid_resources::{ProfileId, ResRef, ResourceManager, StackOptions};
use cotoroid_save::native::NativeSave;
use cotoroid_save::{OriginalSave, SaveImage};

use crate::context::Loaded;

/// Where a run starts, from the command line.
#[derive(Debug, Args, Default, Clone)]
pub struct StartArgs {
    /// Start from a Cotoroid save, by bare name (it is read from the
    /// configured Cotoroid saves folder). The save names the start module;
    /// give the run a `--destination`. The seed of each run re-seeds the
    /// world's dice. The save holds the player, so `--pc-*` is refused.
    #[arg(
        long = "from-cotoroid-save",
        value_name = "NAME",
        conflicts_with = "from_save"
    )]
    pub from_cotoroid_save: Option<String>,
    /// Start from an original save (its folder or its index id), the way
    /// `module run --from-save` does: a real player's party under Cotoroid's
    /// rules. The seed is the world's seed. `--pc-*` is refused.
    #[arg(long = "from-save", value_name = "SAVE-DIR|SAVE-ID")]
    pub from_save: Option<String>,
    /// With `--from-cotoroid-save`: a save made with other content is
    /// brought forward onto this content instead of refused, unless saved
    /// state points into what changed (ADR-0031 amendment 26). Every item
    /// that differs is printed.
    #[arg(long = "bring-forward", requires = "from_cotoroid_save")]
    pub bring_forward: bool,
}

impl StartArgs {
    /// The start kind and name asked for, if any.
    #[must_use]
    pub fn request(&self) -> Option<(StartKind, &str)> {
        match (&self.from_cotoroid_save, &self.from_save) {
            (Some(n), _) => Some((StartKind::CotoroidSave, n)),
            (None, Some(n)) => Some((StartKind::OriginalSave, n)),
            (None, None) => None,
        }
    }
}

/// What a save start resolves to before any run: the module it starts in and
/// the hash of the save as it is now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedStart {
    pub module: String,
    pub sha256: String,
}

/// A world built for a run, with the content fingerprints of tick 0.
#[derive(Debug)]
pub struct Built {
    pub world: World,
    pub fingerprints: BTreeMap<String, String>,
}

fn open_manager(
    loaded: &Loaded,
    profile_id: ProfileId,
) -> Result<(ResourceManager, cotoroid_resources::ContentProfile), String> {
    let profile = loaded.config.profile(profile_id);
    let (manager, _) = ResourceManager::open_profile(&profile, StackOptions::default())
        .map_err(|e| format!("cannot open profile {}: {e}", profile.id))?;
    Ok((manager, profile))
}

fn cotoroid_save_path(loaded: &Loaded, name: &str) -> Result<std::path::PathBuf, String> {
    crate::cotoroid_saves::destination(&loaded.config, name).map_err(|e| format!("{e:#}"))
}

fn read_cotoroid_save(loaded: &Loaded, name: &str) -> Result<NativeSave, String> {
    let path = cotoroid_save_path(loaded, name)?;
    NativeSave::read(&path).map_err(|e| format!("{}: {} ({})", path.display(), e, e.code()))
}

fn read_original_save(loaded: &Loaded, id: &str) -> Result<SaveImage, String> {
    let dir =
        crate::saves_load::resolve_save(id, &loaded.config, None).map_err(|e| format!("{e:#}"))?;
    let save = OriginalSave::open(&dir)
        .map_err(|e| format!("the save `{id}` cannot be opened ({}): {e}", e.code()))?;
    SaveImage::read(&save)
        .map_err(|e| format!("the save `{id}` cannot be read ({}): {e}", e.code()))
}

/// The module and the hash of the save a start names.
///
/// # Errors
/// A message naming the save: not found, not readable, or a save with no
/// module.
pub fn resolve_start(
    loaded: &Loaded,
    kind: StartKind,
    name: &str,
) -> Result<ResolvedStart, String> {
    let (module, sha256) = match kind {
        StartKind::NewGame => return Err("a new game has no save to resolve".to_string()),
        StartKind::CotoroidSave => {
            let save = read_cotoroid_save(loaded, name)?;
            (save.header.module.clone(), save.file_sha256.clone())
        }
        StartKind::OriginalSave => {
            let image = read_original_save(loaded, name)?;
            (image.info.last_module.clone(), image.content_hash.clone())
        }
    };
    let module = module.trim().to_ascii_lowercase();
    if module.is_empty() {
        return Err(format!("the save `{name}` names no module"));
    }
    Ok(ResolvedStart { module, sha256 })
}

/// Sets the host option for minigame modules from a scenario's word (empty is
/// `off`).
fn apply_minigame_word(world: &mut World, word: &str) -> Result<(), String> {
    crate::playtest_cmd::apply_minigame_word(world, word)
}

/// Attaches the profile's talk table to a world that has none, as the game
/// does on every start: line timing reads text lengths from it, and KotOR
/// II's scripts the module's name (`GetModuleName`). A save the bot made
/// before route-v69 was saved without one.
fn attach_talk(
    world: &mut World,
    profile: &cotoroid_resources::ContentProfile,
) -> Result<(), String> {
    if world.talk_table().is_none()
        && let Some(talk) =
            crate::cotoroid_saves::read_talk(profile).map_err(|e| format!("{e:#}"))?
    {
        world.attach_talk_table(talk);
    }
    Ok(())
}

fn changed(name: &str, recorded: &str, now: &str) -> String {
    format!(
        "the save `{name}` has changed since the run was made (sha256 {recorded}, now {now}); the run cannot be reproduced from it"
    )
}

/// Builds the world a scenario starts from, for a run and for its replay.
///
/// # Errors
/// A message: the profile or a module cannot be opened; a save is not found,
/// is refused by this build (with its code) or differs from the hash the
/// scenario holds.
pub fn build_world(
    loaded: &Loaded,
    scenario: &ScenarioConfig,
    player: &PlayerSpec,
    seed: u64,
) -> Result<Built, String> {
    let profile_id = ProfileId::parse(&scenario.profile)
        .ok_or_else(|| format!("unknown profile in the scenario `{}`", scenario.profile))?;
    match scenario.start_kind {
        StartKind::NewGame => new_game(loaded, profile_id, scenario, player, seed),
        StartKind::CotoroidSave => cotoroid_save(loaded, profile_id, scenario),
        StartKind::OriginalSave => original_save(loaded, profile_id, scenario, seed),
    }
}

fn new_game(
    loaded: &Loaded,
    profile_id: ProfileId,
    scenario: &ScenarioConfig,
    player: &PlayerSpec,
    seed: u64,
) -> Result<Built, String> {
    let (mut manager, profile) = open_manager(loaded, profile_id)?;
    let start_resref = ResRef::new(&scenario.start_module)
        .map_err(|e| format!("invalid start module name `{}`: {e}", scenario.start_module))?;
    manager
        .set_module_by_name(Some(&start_resref))
        .map_err(|e| format!("cannot mount module {}: {e}", scenario.start_module))?;
    let options = LoadOptions::default();
    let mut module =
        load_module_with_player(&manager, &scenario.start_module, seed, &options, player)
            .map_err(|e| format!("failed to load module {}: {e}", scenario.start_module))?;
    module
        .world
        .attach_module_source(Arc::new(ManagerModuleSource::new(manager, options)));
    attach_talk(&mut module.world, &profile)?;
    apply_minigame_word(&mut module.world, &scenario.minigame)?;
    let fingerprints =
        content_fingerprints(&module.world, profile.id.as_str(), &module.report.reads)
            .map_err(|e| e.to_string())?;
    Ok(Built {
        world: module.world,
        fingerprints,
    })
}

fn cotoroid_save(
    loaded: &Loaded,
    profile_id: ProfileId,
    scenario: &ScenarioConfig,
) -> Result<Built, String> {
    let name = &scenario.start_name;
    let save = read_cotoroid_save(loaded, name)?;
    if save.file_sha256 != scenario.start_sha256 {
        return Err(changed(name, &scenario.start_sha256, &save.file_sha256));
    }
    let (mut manager, profile) = open_manager(loaded, profile_id)?;
    if !save.header.module.is_empty() {
        let module = ResRef::new(&save.header.module)
            .map_err(|e| format!("`{}` is not a module name: {e}", save.header.module))?;
        manager
            .set_module_by_name(Some(&module))
            .map_err(|e| format!("cannot open module `{}`: {e}", save.header.module))?;
    }
    let talk = crate::cotoroid_saves::read_talk(&profile).map_err(|e| format!("{e:#}"))?;
    let profile_text = profile.id.to_string();
    let mode = if scenario.bring_forward {
        RestoreMode::BringForward
    } else {
        RestoreMode::Exact
    };
    let restored = restore_world_with(
        &save,
        RestoreContext {
            manager: &mut manager,
            profile: &profile_text,
            talk,
            module_source: None,
        },
        mode,
    )
    .map_err(|e| {
        format!(
            "the save `{name}` is refused by this build: {}",
            crate::cotoroid_saves::restore_refusal(&e)
        )
    })?;
    crate::cotoroid_saves::print_brought_forward(&restored);
    let mut world = restored.world;
    // (ADR-0059) The run's history names the save.
    world.debug_name_restore(name);
    world.attach_module_source(Arc::new(ManagerModuleSource::new(
        manager,
        LoadOptions::default(),
    )));
    attach_talk(&mut world, &profile)?;
    if let Some(seed) = scenario.reseed {
        world.reseed_dice(seed);
    }
    apply_minigame_word(&mut world, &scenario.minigame)?;
    let fingerprints =
        content_fingerprints(&world, profile.id.as_str(), &[]).map_err(|e| e.to_string())?;
    Ok(Built {
        world,
        fingerprints,
    })
}

fn original_save(
    loaded: &Loaded,
    profile_id: ProfileId,
    scenario: &ScenarioConfig,
    seed: u64,
) -> Result<Built, String> {
    let name = &scenario.start_name;
    let dir = crate::saves_load::resolve_save(name, &loaded.config, None)
        .map_err(|e| format!("{e:#}"))?;
    let (mut manager, profile) = open_manager(loaded, profile_id)?;
    let options = LoadOptions::default();
    let mut started =
        crate::saves_load::try_start(&mut manager, &dir, seed, &options).map_err(|r| {
            format!(
                "the save `{name}` cannot start a world ({}): {}",
                r.code, r.message
            )
        })?;
    if started.report.content_hash != scenario.start_sha256 {
        return Err(changed(
            name,
            &scenario.start_sha256,
            &started.report.content_hash,
        ));
    }
    started
        .loaded
        .world
        .attach_module_source(Arc::new(ManagerModuleSource::new(manager, options)));
    attach_talk(&mut started.loaded.world, &profile)?;
    apply_minigame_word(&mut started.loaded.world, &scenario.minigame)?;
    let fingerprints = content_fingerprints(
        &started.loaded.world,
        profile.id.as_str(),
        &started.loaded.report.reads,
    )
    .map_err(|e| e.to_string())?;
    Ok(Built {
        world: started.loaded.world,
        fingerprints,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_request_prefers_neither_and_names_the_kind() {
        assert_eq!(StartArgs::default().request(), None);
        let a = StartArgs {
            from_cotoroid_save: Some("x".into()),
            from_save: None,
            bring_forward: false,
        };
        assert_eq!(a.request(), Some((StartKind::CotoroidSave, "x")));
        let b = StartArgs {
            from_cotoroid_save: None,
            from_save: Some("0123abcd".into()),
            bring_forward: false,
        };
        assert_eq!(b.request(), Some((StartKind::OriginalSave, "0123abcd")));
    }

    #[test]
    fn a_changed_save_is_named_with_both_hashes() {
        let m = changed("seam-x", "aa", "bb");
        assert!(
            m.contains("seam-x") && m.contains("aa") && m.contains("bb"),
            "{m}"
        );
        assert!(m.contains("changed"), "{m}");
    }
}
