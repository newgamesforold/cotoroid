// SPDX-License-Identifier: GPL-3.0-or-later

//! Engine-free save entry points shared by the Godot node and smoke tests.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use cotoroid_core::dialogue::text::own_text;
use cotoroid_core::world_save::{
    BroughtForward, NoPhases, RestoreContext, RestoreError, RestoreMode, RestorePhases, Restored,
    SaveInfo, UnsafeItem, profiles_compatible, restore_world_observed, save_difference,
    schema_refusal,
};
use cotoroid_core::{LoadOptions, ManagerModuleSource, TalkTable, load_from_save};
use cotoroid_resources::{
    CliOverrides, ContentProfile, ResRef, ResolvedConfig, ResourceError, ResourceManager,
    StackOptions, find_config_file, home_from_env, installed_config_file, load_config_file,
    main_checkout, process_env, resolve_in,
};
pub use cotoroid_save::native::container::read_header;
use cotoroid_save::native::{EXTENSION, NativeHeader, NativeSave, runs};
use cotoroid_save::{OriginalSave, SaveImage};

use crate::session::{ModuleSession, SessionError, profile_cache_index, profile_talk_table};

fn error(e: impl std::fmt::Display) -> SessionError {
    SessionError(e.to_string())
}

/// The readable names of the areas saves were made in, read from the profile
/// when a list is shown: a save records only the module and area resrefs, and
/// its header is untrusted input.
#[derive(Debug)]
pub struct AreaNames {
    profile: String,
    manager: ResourceManager,
    talk: Option<TalkTable>,
    known: BTreeMap<(String, String), Option<String>>,
    /// The name of each row of `classes.2da` (empty: none).
    classes: Vec<String>,
}

impl AreaNames {
    /// Opens the active profile's resources and talk table.
    ///
    /// # Errors
    ///
    /// The profile's resource stack cannot be opened. A missing or malformed
    /// talk table only leaves the names embedded in the areas.
    pub fn open(config: &ResolvedConfig) -> Result<Self, SessionError> {
        let content = config.active_profile();
        let (manager, _) =
            ResourceManager::open_profile(&content, StackOptions::default()).map_err(error)?;
        let talk = content
            .talk_table_bytes()
            .ok()
            .flatten()
            .and_then(|bytes| TalkTable::parse(bytes).ok())
            .map(|t| t.hiding_notes(content.game().traits().braces_hold_notes));
        let classes = class_names(&manager, talk.as_ref());
        Ok(Self {
            profile: content.id.to_string(),
            manager,
            talk,
            known: BTreeMap::new(),
            classes,
        })
    }

    /// The profile these names come from.
    #[must_use]
    pub fn profile(&self) -> &str {
        &self.profile
    }

    /// The name of `area` in `module`; `None` when the profile does not have
    /// it or it has no name.
    pub fn name(&mut self, module: &str, area: &str) -> Option<String> {
        let key = (module.to_owned(), area.to_owned());
        if let Some(known) = self.known.get(&key) {
            return known.clone();
        }
        let found = self.read(module, area);
        self.known.insert(key, found.clone());
        found
    }

    /// The classes of a saved character in words, in the order taken
    /// (`Scout / Jedi Guardian`); one without a name is left out.
    #[must_use]
    pub fn class_text(&self, classes: &[cotoroid_save::native::SavedClass]) -> String {
        let names: Vec<&str> = classes
            .iter()
            .filter_map(|c| self.classes.get(usize::try_from(c.class).ok()?))
            .map(String::as_str)
            .filter(|n| !n.is_empty())
            .collect();
        names.join(" / ")
    }

    fn read(&mut self, module: &str, area: &str) -> Option<String> {
        let module = ResRef::new(module).ok()?;
        let area = ResRef::new(area).ok()?;
        self.manager.set_module_by_name(Some(&module)).ok()?;
        let bytes = self
            .manager
            .resolve(&cotoroid_resources::ResourceKey::new(
                area,
                cotoroid_resources::ResourceType::Are,
            ))
            .ok()??
            .bytes;
        area_name_from(&bytes, self.talk.as_ref())
    }
}

/// The `name` of each row of `classes.2da`, from the talk table.
fn class_names(manager: &ResourceManager, talk: Option<&TalkTable>) -> Vec<String> {
    let table = ResRef::new("classes").ok().and_then(|name| {
        let key =
            cotoroid_resources::ResourceKey::new(name, cotoroid_resources::ResourceType::TwoDa);
        let bytes = manager.resolve(&key).ok()??.bytes;
        cotoroid_formats::twoda::TwoDa::parse(&bytes).ok()
    });
    let Some(table) = table else {
        return Vec::new();
    };
    (0..table.row_count())
        .map(|row| {
            table
                .cell_by_name(row, "name")
                .and_then(|cell| cell.trim().parse::<u32>().ok())
                .and_then(|strref| talk?.text(strref))
                .map(|text| text.trim().to_owned())
                .unwrap_or_default()
        })
        .collect()
}

/// The `Name` of an `.are` file: its talk-table text, else its embedded text.
fn area_name_from(bytes: &[u8], talk: Option<&TalkTable>) -> Option<String> {
    let gff = cotoroid_formats::gff::Gff::parse(bytes).ok()?;
    let name = gff.root.get_locstring("Name")?;
    name.strref
        .and_then(|strref| talk?.text(strref))
        .or_else(|| Some(own_text(talk, &name.substrings.first()?.text)))
        .map(|text| text.trim().to_owned())
        .filter(|text| !text.is_empty())
}

/// Resolve the same content configuration as a module start.
///
/// # Errors
/// Missing or malformed configuration.
pub fn configuration(
    file: Option<&Path>,
    search: &Path,
    profile: &str,
) -> Result<ResolvedConfig, SessionError> {
    let env = process_env();
    let path = file
        .map(Path::to_path_buf)
        .or_else(|| find_config_file(search))
        .or_else(|| installed_config_file(&env));
    let file = path
        .as_deref()
        .map(load_config_file)
        .transpose()
        .map_err(error)?
        .flatten();
    resolve_in(
        file.as_ref(),
        &env,
        home_from_env(&env).as_deref(),
        &CliOverrides {
            content_profile: (!profile.is_empty()).then(|| profile.to_owned()),
            ..CliOverrides::default()
        },
        main_checkout(search).as_deref(),
    )
    .map_err(error)
}

/// Resolve an original-save folder or unique index id/hash prefix (ADR-0021).
///
/// # Errors
/// An invalid, absent or ambiguous id, or unreadable index.
pub fn original_save_path(cfg: &ResolvedConfig, id: &str) -> Result<PathBuf, SessionError> {
    if Path::new(id).is_dir() {
        return Ok(PathBuf::from(id));
    }
    let id = id.trim().to_ascii_lowercase();
    if id.len() < 8 || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(error("a save id needs at least 8 hexadecimal digits"));
    }
    let bytes = std::fs::read(cfg.saves_root.join("index/saves.json")).map_err(error)?;
    let index: serde_json::Value = serde_json::from_slice(&bytes).map_err(error)?;
    if index.get("schema").and_then(serde_json::Value::as_u64) != Some(1) {
        return Err(error("unsupported original-save index schema"));
    }
    let entries = index
        .get("saves")
        .and_then(serde_json::Value::as_array)
        .ok_or_else(|| error("the save index has no entries"))?;
    let hits: Vec<_> = entries
        .iter()
        .filter(|e| {
            e.get("id").and_then(serde_json::Value::as_str) == Some(id.as_str())
                || e.get("content_hash")
                    .and_then(serde_json::Value::as_str)
                    .is_some_and(|h| h.starts_with(&id))
        })
        .collect();
    if hits.len() != 1 {
        return Err(error(format!(
            "save id matches {} entries; expected one",
            hits.len()
        )));
    }
    let path = hits[0]
        .get("path")
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| error("the indexed save has no path"))?;
    Ok(cfg.lab_root.join(path))
}

/// How a native save is loaded (ADR-0031 amendment 26).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LoadMode {
    /// On the run's content, every digest the same (the default).
    #[default]
    Exact,
    /// On the run's content, what differs brought forward.
    BringForward,
    /// On the content the save was made with (its profile and mod set), for
    /// this game only.
    OwnContent,
}

impl LoadMode {
    /// `exact` (or empty), `forward` or `own`.
    #[must_use]
    pub fn parse(word: &str) -> Option<Self> {
        match word {
            "" | "exact" => Some(Self::Exact),
            "forward" => Some(Self::BringForward),
            "own" => Some(Self::OwnContent),
            _ => None,
        }
    }
}

/// How a save fits the run's content, from a trial restore.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SaveFit {
    /// It restores exactly.
    Exact,
    /// Its content differs and it can be brought forward.
    Forward(BroughtForward),
    /// Its content differs and saved state points into what changed.
    Unsafe(Vec<UnsafeItem>),
    /// It is refused for another reason (protocol, profile, a damaged file).
    Refused(String),
}

/// What the load screen needs to know before it loads a save: how it fits,
/// what content it was made with, and whether it can be loaded on that
/// content instead.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveCheck {
    /// How it fits the run's content.
    pub fit: SaveFit,
    /// The content it was made with, in words (`k1-patched`, `k1-modded, mod set
    /// 0123456789abcdef`).
    pub saved_with: String,
    /// The content the run uses, in the same words.
    pub current: String,
    /// `Ok(words)` when the save's own content can be opened for it
    /// ([`LoadMode::OwnContent`]), else why not.
    pub own: Result<String, String>,
}

/// A profile and mod set in words.
#[must_use]
pub fn content_words(profile: &str, mod_set: Option<&str>) -> String {
    match mod_set {
        Some(fp) => format!("{profile}, mod set {}", fp.get(..16).unwrap_or(fp)),
        None => profile.to_owned(),
    }
}

/// How `save` fits `profile`'s content, from trial restores that are then
/// dropped ([`cotoroid_core::world_save::fit_check`]): a save the exact load
/// accepts fits exactly, and only one it refuses is offered the choice
/// (ADR-0031 amendment 37).
pub fn fit_of(
    save: &NativeSave,
    manager: &mut ResourceManager,
    profile: &str,
    talk: Option<Arc<TalkTable>>,
) -> SaveFit {
    fit_of_observed(save, manager, profile, talk, &mut NoPhases, &mut NoPhases).0
}

/// [`fit_of`], telling `exact` and `forward` where the two trials are. A
/// save that can be brought forward comes with the trial that did it.
fn fit_of_observed(
    save: &NativeSave,
    manager: &mut ResourceManager,
    profile: &str,
    talk: Option<Arc<TalkTable>>,
    exact: &mut dyn RestorePhases,
    forward: &mut dyn RestorePhases,
) -> (SaveFit, Option<Box<Restored>>) {
    match cotoroid_core::world_save::fit_check_observed(
        save,
        RestoreContext {
            manager,
            profile,
            talk,
            module_source: None,
        },
        exact,
        forward,
    ) {
        Ok(r) => match r.brought_forward.clone() {
            Some(report) => (SaveFit::Forward(report), Some(Box::new(r))),
            None => (SaveFit::Exact, None),
        },
        Err(e) => (misfit(e), None),
    }
}

/// What a save is that could be brought forward by neither trial. A module it
/// was in that the content does not have is content that changed (a mod that
/// is off), so that the save's own content is offered.
fn misfit(error: RestoreError) -> SaveFit {
    match error {
        RestoreError::Unsafe(items) => SaveFit::Unsafe(items),
        RestoreError::Content {
            what: "module",
            name,
            detail,
        } => SaveFit::Unsafe(vec![missing_module(name, detail)]),
        e => SaveFit::Refused(format!("{} ({})", e, e.code())),
    }
}

fn missing_module(name: String, why: String) -> UnsafeItem {
    UnsafeItem {
        kind: "module".to_owned(),
        name,
        why,
    }
}

/// The content a save was made with, when it can be opened for it: its
/// profile is a content profile, a `k1-modded` save's mod set still has its
/// resolved index under `<cache_root>/mods/resolved/`, and the asset cache
/// of that content exists. Refused when it is the run's content already.
///
/// # Errors
///
/// Why the save's own content cannot be opened, in words.
pub fn own_content(
    cfg: &ResolvedConfig,
    header: &NativeHeader,
    current: &ContentProfile,
) -> Result<ContentProfile, SessionError> {
    if header.profile == current.id.as_str()
        && header.mod_set.as_deref() == current.mod_set_fingerprint().as_deref()
    {
        return Err(error("the save's own content is the content in use"));
    }
    let content = cfg
        .profile_of_save(&header.profile, header.mod_set.as_deref())
        .map_err(error)?
        .ok_or_else(|| {
            error(format!(
                "the save was made on `{}`, which is not a content profile this build can open",
                content_words(&header.profile, header.mod_set.as_deref())
            ))
        })?;
    if let Some(set) = &content.mod_set {
        set.overlay().map_err(|e| {
            error(format!(
                "the save's mod set is no longer resolved (apply it again on the Mods page): {e}"
            ))
        })?;
    }
    if !crate::game_files::are_live() {
        profile_cache_index(&cfg.cache_root, &content).map_err(|e| {
            error(format!(
                "the save's content has no asset cache (build it first): {e}"
            ))
        })?;
    }
    Ok(content)
}

/// Whether the header of the save at `path` names another profile or mod
/// set than the active profile's: the load screen then checks the save
/// before loading it ([`check_saved`]). Read from the header alone; a save
/// whose header matches is loaded exactly first, and checked only if that
/// fails.
///
/// # Errors
///
/// The header cannot be read.
pub fn made_with_other_content(cfg: &ResolvedConfig, path: &str) -> Result<bool, SessionError> {
    let path = destination(cfg, path)?;
    let (header, _) = read_header(&path).map_err(error)?;
    let content = cfg.active_profile();
    Ok(header.profile != content.id.as_str()
        || header.mod_set.as_deref() != content.mod_set_fingerprint().as_deref())
}

/// How the save at `path` (a bare name or a path) fits the active
/// profile's content, and whether it can be loaded on its own content
/// (ADR-0031 amendment 26). Nothing is installed: the trial world is
/// dropped.
///
/// # Errors
///
/// The file cannot be read, or the active profile cannot be opened.
pub fn check_saved(cfg: &ResolvedConfig, path: &str) -> Result<SaveCheck, SessionError> {
    check_saved_observed(cfg, path, &mut |_| (Box::new(NoPhases), Box::new(NoPhases)))
        .map(|(check, _)| check)
}

/// A save the check brought forward, kept for the load that follows when the
/// player chooses it (ADR-0031 amendment 42): restoring a late save again
/// takes as long as the check did. It stands for the bytes and the content
/// it was read from, and for nothing else.
#[derive(Debug)]
pub struct CheckedForward {
    file_sha256: String,
    content: ContentProfile,
    manager: ResourceManager,
    talk: Option<Arc<TalkTable>>,
    restored: Box<Restored>,
}

impl CheckedForward {
    /// Whether loading `save` on `content` in `mode` would restore this.
    fn serves(&self, save: &NativeSave, content: &ContentProfile, mode: LoadMode) -> bool {
        mode == LoadMode::BringForward
            && self.file_sha256 == save.file_sha256
            && self.content == *content
    }
}

/// What follows the two trials of a check: the exact one, then the one
/// brought forward.
pub type CheckPhases = (Box<dyn RestorePhases>, Box<dyn RestorePhases>);

/// [`check_saved`], telling the [`RestorePhases`] `observe` gives (once the
/// save's header is read) where the trials are. A save that can be brought
/// forward comes with what the check restored.
///
/// # Errors
///
/// As [`check_saved`].
pub fn check_saved_observed(
    cfg: &ResolvedConfig,
    path: &str,
    observe: &mut dyn FnMut(&NativeHeader) -> CheckPhases,
) -> Result<(SaveCheck, Option<CheckedForward>), SessionError> {
    let path = destination(cfg, path)?;
    let save = NativeSave::read(&path).map_err(error)?;
    let (mut exact, mut forward) = observe(&save.header);
    let content = cfg.active_profile();
    let (mut manager, _) =
        ResourceManager::open_profile(&content, StackOptions::default()).map_err(error)?;
    let mut missing = None;
    if !save.header.module.is_empty() {
        let module = ResRef::new(&save.header.module).map_err(error)?;
        match manager.set_module_by_name(Some(&module)) {
            Ok(_) => {}
            Err(e @ ResourceError::ModuleNotFound(_)) => {
                missing = Some(missing_module(save.header.module.clone(), e.to_string()));
            }
            Err(e) => return Err(error(e)),
        }
    }
    let talk = profile_talk_table(&content)?;
    let profile = content.id.to_string();
    let current_set = content.mod_set_fingerprint();
    let (fit, restored) = match missing {
        // No trial can build it.
        Some(item) => (SaveFit::Unsafe(vec![item]), None),
        None => fit_of_observed(
            &save,
            &mut manager,
            &profile,
            talk.clone(),
            exact.as_mut(),
            forward.as_mut(),
        ),
    };
    let own = own_content(cfg, &save.header, &content)
        .map(|c| content_words(c.id.as_str(), c.mod_set_fingerprint().as_deref()))
        .map_err(|e| e.0);
    let check = SaveCheck {
        fit,
        saved_with: content_words(&save.header.profile, save.header.mod_set.as_deref()),
        current: content_words(&profile, current_set.as_deref()),
        own,
    };
    let checked = restored.map(|restored| CheckedForward {
        file_sha256: save.file_sha256,
        content,
        manager,
        talk,
        restored,
    });
    Ok((check, checked))
}

/// Start from either a native save file or an original indexed save.
///
/// # Errors
/// Configuration, resource, save validation or asset cache errors.
pub fn open_saved(
    cfg: &ResolvedConfig,
    path: &str,
    original: bool,
    seed: u64,
) -> Result<ModuleSession, SessionError> {
    open_saved_with(cfg, path, original, seed, LoadMode::Exact)
}

/// [`open_saved`] in `mode` (ADR-0031 amendment 26): a native save is
/// restored exactly, brought forward onto the active profile's content, or
/// restored on its own content for this game. An original save ignores the
/// mode.
///
/// # Errors
/// Configuration, resource, save validation or asset cache errors.
pub fn open_saved_with(
    cfg: &ResolvedConfig,
    path: &str,
    original: bool,
    seed: u64,
    mode: LoadMode,
) -> Result<ModuleSession, SessionError> {
    open_saved_observed(cfg, path, original, seed, mode, None, &mut |_, _| {
        Box::new(NoPhases)
    })
}

/// How many worlds a load of the save with this header builds before the game
/// starts, and how many kept modules the save has: an exact load of a save of
/// this build leaves the kept modules for later (ADR-0031 amendment 34).
#[must_use]
pub fn worlds_to_build(header: Option<&NativeHeader>, mode: LoadMode) -> (usize, usize) {
    let Some(header) = header else {
        return (1, 0);
    };
    let kept = header.kept_modules.len();
    let later = mode != LoadMode::BringForward
        && header.schema_version == cotoroid_core::world_save::SAVE_SCHEMA_VERSION;
    (if later { 1 } else { kept + 1 }, kept)
}

/// Gives what follows a load, from the save's header and whether a check
/// already restored it.
pub type ObserveLoad<'a> = dyn FnMut(Option<&NativeHeader>, bool) -> Box<dyn RestorePhases> + 'a;

/// [`open_saved_with`], telling a [`RestorePhases`] where the restore is:
/// `observe` gives it once the save's header is read, so that it knows how
/// much there is to do, and whether `checked` (what a check of the save
/// restored) serves this load, which then restores nothing. What is opened
/// and returned is the same.
///
/// # Errors
/// As [`open_saved_with`].
pub fn open_saved_observed(
    cfg: &ResolvedConfig,
    path: &str,
    original: bool,
    seed: u64,
    mode: LoadMode,
    checked: Option<CheckedForward>,
    observe: &mut ObserveLoad<'_>,
) -> Result<ModuleSession, SessionError> {
    let mut origin = SaveOrigin::default();
    let native = if original {
        None
    } else {
        let path = destination(cfg, path)?;
        let save = cotoroid_save::native::NativeSave::read(&path).map_err(error)?;
        origin.run = run_of(cfg, &path);
        origin.parent = Some(save.header.payload_sha256.clone());
        origin.play_seconds = save.header.play_seconds.unwrap_or(0);
        Some(save)
    };
    let active = cfg.active_profile();
    let content = match (&native, mode) {
        (Some(save), LoadMode::OwnContent) => own_content(cfg, &save.header, &active)?,
        _ => active,
    };
    let checked = checked.filter(|c| {
        native
            .as_ref()
            .is_some_and(|save| c.serves(save, &content, mode))
    });
    let mut phases = observe(native.as_ref().map(|s| &s.header), checked.is_some());
    let (mut manager, talk, restored) = match checked {
        Some(c) => (c.manager, c.talk, Some(c.restored)),
        None => {
            let (manager, _) =
                ResourceManager::open_profile(&content, StackOptions::default()).map_err(error)?;
            (manager, profile_talk_table(&content)?, None)
        }
    };
    let mut content_note = String::new();
    // (ADR-0031 amendment 34) The kept modules an exact load leaves for later.
    let mut deferred_kept = None;

    let (mut world, save_info, notes) = if let Some(save) = native {
        let mut restored = if let Some(restored) = restored {
            phases.mark("finish");
            *restored
        } else {
            let module = ResRef::new(&save.header.module).map_err(error)?;
            manager.set_module_by_name(Some(&module)).map_err(error)?;
            let ctx = RestoreContext {
                manager: &mut manager,
                profile: &content.id.to_string(),
                talk: talk.clone(),
                module_source: None,
            };
            // An exact load builds the current module now and the kept ones
            // after it (`kept_loader.rs`); bringing forward needs every one at
            // once.
            if mode == LoadMode::BringForward {
                restore_world_observed(&save, ctx, RestoreMode::BringForward, phases.as_mut())
            } else {
                cotoroid_core::world_save::restore_world_deferring(&save, ctx, phases.as_mut())
            }
            .map_err(error)?
        };
        deferred_kept = restored.deferred.take();
        // Later saves of this run record the run's own profile and mod set
        // (for a save on its own content, the save's).
        let mod_set = content.mod_set_fingerprint();
        let profile = content.id.to_string();
        let mut notes = vec![format!(
            "native save restored: tick {} hash={}",
            restored.header.tick, restored.header.snapshot_hash
        )];
        if let Some(m) = &restored.migrated {
            // ADR-0055: never silent either.
            notes.push(format!("migrated: {}: {}", m.summary(), m.steps.join("; ")));
        }
        if let Some(report) = &restored.brought_forward {
            // Never silent: the log names every item, the player sees the count.
            notes.push(format!(
                "brought forward: {} item(s) differ ({}); content {} -> {}",
                report.changed.len(),
                report.summary(),
                report.from_fingerprint.get(..16).unwrap_or_default(),
                report.to_fingerprint.get(..16).unwrap_or_default()
            ));
            for c in &report.changed {
                notes.push(format!(
                    "brought forward: {} {} `{}`",
                    c.change.as_str(),
                    c.kind,
                    c.name
                ));
            }
            for name in &report.nameless {
                notes.push(format!(
                    "brought forward: carried item template `{name}` was not found: the item has no name or description"
                ));
            }
            content_note = format!(
                "Brought forward onto your current content: {}.",
                report.summary()
            );
        } else if mode == LoadMode::OwnContent {
            content_note = format!(
                "Mods are off for this game: it runs on the content it was saved with ({}).",
                content_words(&profile, mod_set.as_deref())
            );
            notes.push(format!("own content: {content_note}"));
        } else if let Some(warning) =
            save_difference(&restored.header, &profile, mod_set.as_deref())
        {
            // ADR-0054 decision 10: another profile or mod set whose content
            // reads the same is a warning, never a refusal by itself.
            notes.push(format!("warning: {warning}"));
        }
        if restored.migrated.is_some() {
            let line = "This save was made by an older version of Cotoroid.".to_owned();
            content_note = if content_note.is_empty() {
                line
            } else {
                format!("{content_note} {line}")
            };
        }
        let info = SaveInfo {
            profile,
            origin: restored.header.origin,
            driver: restored.driver,
            mod_set,
        };
        let mut world = restored.world;
        // (ADR-0059) The run's history names the save (its bare name).
        world.debug_name_restore(path);
        (world, info, notes)
    } else {
        let path = original_save_path(cfg, path)?;
        let save = OriginalSave::open(&path).map_err(error)?;
        let image = SaveImage::read(&save).map_err(error)?;
        let module = ResRef::new(&image.info.last_module).map_err(error)?;
        manager.set_module_by_name(Some(&module)).map_err(error)?;
        let loaded =
            load_from_save(&manager, &image, seed, &LoadOptions::default()).map_err(error)?;
        let line = loaded.start.header_line();
        let notes = vec![
            line.clone(),
            format!(
                "save start: not applied {} in {} categories",
                loaded.report.not_applied_total(),
                loaded.report.not_applied.len()
            ),
        ];
        (
            loaded.loaded.world,
            SaveInfo {
                profile: content.id.to_string(),
                origin: loaded.start.origin(),
                driver: None,
                mod_set: content.mod_set_fingerprint(),
            },
            notes,
        )
    };
    let talk_for_kept = talk.clone();
    if let Some(talk) = talk {
        world.attach_talk_table(talk);
    }
    let gait_speeds = crate::gait_speeds::GaitSpeeds::from_manager(&manager);
    let held_item_clips = crate::held_item_clips::HeldItemClips::from_manager(&manager);
    let combat_fx = crate::combat_fx::CombatFx::from_manager(&manager);
    let credits = crate::credits::CreditRows::from_manager(&manager);
    // The audio stack shares the profile's providers (read-only, `Arc`) instead of
    // opening the install a second time; it gets its own module below.
    let mut audio_manager = manager.share_layers();
    let kept = deferred_kept.map(|d| crate::session::DeferredSession {
        deferred: d,
        manager: manager.share_layers(),
        profile: content.id.to_string(),
        talk: talk_for_kept.clone(),
        file: path.to_owned(),
    });
    world.attach_module_source(Arc::new(ManagerModuleSource::new(
        manager,
        LoadOptions::default(),
    )));
    let module = ResRef::new(world.module_name().unwrap_or_default()).map_err(error)?;
    audio_manager
        .set_module_by_name(Some(&module))
        .map_err(error)?;
    let (cache_dir, models) = crate::game_files::open(cfg, &content, &audio_manager)?;
    Ok(ModuleSession {
        world,
        cache_dir,
        models,
        notes,
        save_info,
        origin,
        audio: crate::session::AudioResources {
            manager: audio_manager,
            loose: false,
            dark_looks: std::sync::OnceLock::new(),
        },
        audio_cache: cotoroid_assets::audio::AudioCache::new(
            cfg.cache_root.clone(),
            content.id.to_string(),
        ),
        gait_speeds,
        held_item_clips,
        combat_fx,
        credits,
        content_note,
        kept,
    })
}

/// Resolve a native save destination, refusing the protected original-save trees.
/// Existing ancestors are canonicalized to prevent symlink/junction escapes.
///
/// # Errors
/// Empty paths, inaccessible ancestors or a protected destination.
pub fn destination(cfg: &ResolvedConfig, name: &str) -> Result<PathBuf, SessionError> {
    if name.trim().is_empty() {
        return Err(error("a save path is required"));
    }
    if cfg!(windows) && cotoroid_resources::is_msys_drive_path(name) {
        return Err(error(format!(
            "{name} is a Git Bash path; pass a bare save name (it goes to {}) or a Windows path",
            cfg.cotoroid_saves.display()
        )));
    }
    // A bare name, or a listed `run/file` (ADR-0067), is in the saves folder.
    let mut path = match runs::split(name) {
        Some((Some(run), file)) => cfg.cotoroid_saves.join(run).join(file),
        Some((None, file)) => cfg.cotoroid_saves.join(file),
        None => PathBuf::from(name),
    };
    if path.extension().is_none() {
        path.set_extension("cotsav");
    }
    let absolute = if path.is_absolute() {
        path
    } else {
        std::env::current_dir().map_err(error)?.join(path)
    };
    let canonical = canonical_destination(&absolute)?;
    for protected in ["inbox", "own", "community"] {
        let root = canonical_destination(&cfg.saves_root.join(protected))?;
        let lower = |p: &Path| p.to_string_lossy().to_ascii_lowercase();
        let target = PathBuf::from(lower(&canonical));
        if target.starts_with(PathBuf::from(lower(&root))) {
            return Err(error(
                "a native save cannot overwrite a protected original-save tree",
            ));
        }
    }
    Ok(canonical)
}

/// Longest name the save menu accepts for a new save.
pub const MAX_SAVE_NAME: usize = 64;

/// The name of the copy a save brought forward onto `profile`'s content is
/// written under (ADR-0031 amendment 26): the listed `file` without its
/// extension and with `profile` after it (`kc-seam k1-modded`), so the next load
/// of the copy (a reload after death) is exact instead of bringing it forward
/// again. A name that already ends with the profile keeps it once: the copy
/// of a copy replaces it. Characters a save name cannot hold become `_`, and
/// the stem is shortened to fit [`MAX_SAVE_NAME`].
#[must_use]
pub fn forward_copy_name(file: &str, profile: &str) -> String {
    let file = runs::split(file).map_or(file.trim(), |(_, file)| file);
    let stem = file.strip_suffix(".cotsav").unwrap_or(file);
    let suffix = format!(" {profile}");
    let stem = stem.strip_suffix(suffix.as_str()).unwrap_or(stem);
    let keep = MAX_SAVE_NAME.saturating_sub(suffix.chars().count());
    let stem: String = stem
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, ' ' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .take(keep)
        .collect();
    let stem = stem.trim();
    let stem = if stem.is_empty() { "save" } else { stem };
    format!("{stem}{suffix}")
}

/// How many rotating autosave files there are (`autosave 1` .. `autosave 3`).
pub const AUTOSAVE_SLOTS: u32 = 3;

/// Whether `name` is one of the rotating autosave names (`autosave 1..=3`).
#[must_use]
pub fn is_autosave_name(name: &str) -> bool {
    name.trim()
        .strip_prefix("autosave ")
        .and_then(|n| n.parse::<u32>().ok())
        .is_some_and(|n| {
            (1..=AUTOSAVE_SLOTS).contains(&n) && name.trim() == format!("autosave {n}")
        })
}

/// The name the next autosave goes to: the first of `autosave 1..=3` whose
/// `.cotsav` is missing from `dir`, otherwise the one last written longest
/// ago (ties: the lowest number). Other files are never considered.
#[must_use]
pub fn autosave_name(dir: &Path) -> String {
    let mut oldest: Option<(std::time::SystemTime, u32)> = None;
    for n in 1..=AUTOSAVE_SLOTS {
        let path = dir.join(format!("autosave {n}.{EXTENSION}"));
        let Ok(meta) = std::fs::metadata(&path) else {
            return format!("autosave {n}");
        };
        let modified = meta.modified().unwrap_or(std::time::UNIX_EPOCH);
        if oldest.is_none_or(|(t, _)| modified < t) {
            oldest = Some((modified, n));
        }
    }
    format!("autosave {}", oldest.map_or(1, |(_, n)| n))
}

/// Validates the name a person typed in the save menu: a **bare name**
/// ("named, not placed": the tooling puts the file in `cotoroid_saves`).
/// ASCII letters, digits, spaces, `-` and `_`, at most [`MAX_SAVE_NAME`]
/// characters, not a Windows device name. No path separator, drive, dot or
/// extension: `.cotsav` is added on write.
///
/// Returns the name, trimmed.
///
/// # Errors
/// What is wrong with the name, in words for the menu.
pub fn save_name(name: &str) -> Result<String, SessionError> {
    let name = name.trim();
    if name.is_empty() {
        return Err(error("give the save a name"));
    }
    if name.chars().count() > MAX_SAVE_NAME {
        return Err(error(format!(
            "a save name is at most {MAX_SAVE_NAME} characters"
        )));
    }
    if let Some(bad) = name
        .chars()
        .find(|c| !(c.is_ascii_alphanumeric() || matches!(c, ' ' | '-' | '_')))
    {
        return Err(error(format!(
            "`{bad}` cannot be in a save name: use letters, digits, spaces, - and _ (no folders; the game chooses where saves go)"
        )));
    }
    if runs::is_device_name(name) {
        return Err(error(format!("`{name}` is a reserved device name")));
    }
    Ok(name.to_owned())
}

/// Validates the listed name of a save: `file`, or `run/file` for one in a
/// run (ADR-0067). Never a path: at most that one folder, no drive, no `..`.
///
/// # Errors
/// The name is empty or names a path.
pub fn saved_file(file: &str) -> Result<String, SessionError> {
    runs::split(file)
        .map(|(run, file)| runs::join(run.unwrap_or(""), file))
        .ok_or_else(|| error("a save is chosen from the list by its file name"))
}

/// Whether a save of that bare name exists in `run` (`None`: a game that has
/// no run yet, whose first save makes a new folder).
///
/// # Errors
/// An invalid name or a protected destination.
pub fn save_exists(
    cfg: &ResolvedConfig,
    run: Option<&str>,
    name: &str,
) -> Result<bool, SessionError> {
    let name = save_name(name)?;
    let Some(run) = run else { return Ok(false) };
    Ok(destination(cfg, &runs::join(run, &format!("{name}.{EXTENSION}")))?.is_file())
}

/// The folder of the run a game saves into. One that is gone is an error, so
/// that a folder renamed or moved outside the game is never made again and
/// the run split in two (ADR-0067 decision 4).
///
/// # Errors
/// The folder is not there.
pub fn run_folder(cfg: &ResolvedConfig, run: &str) -> Result<PathBuf, SessionError> {
    let dir = cfg.cotoroid_saves.join(run);
    if std::fs::symlink_metadata(&dir).is_ok_and(|m| m.is_dir()) {
        return Ok(dir);
    }
    Err(error(format!(
        "the folder of this run, `{run}`, is no longer in the saves folder. If it was renamed or moved, put it back as `{run}` and save again"
    )))
}

/// One row of the load menu: what the header says, without restoring.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveListing {
    /// The file name without the extension.
    pub name: String,
    /// The listed name, to pass back to load: `file`, or `run/file`.
    pub file: String,
    /// The run's folder (empty: in none).
    pub run: String,
    /// Seconds since the Unix epoch: the header's `saved_at`, else the file's last write (0: unknown).
    pub modified: u64,
    /// The file's size in bytes.
    pub size: u64,
    /// The header, when the file has a readable one.
    pub header: Option<NativeHeader>,
    /// Why this build would not load the save (empty: it would try).
    /// Content that changed since the save was made shows only when it is
    /// loaded: that needs the profile's resources, not the header.
    pub refusal: String,
    /// The file is not a readable Cotoroid save (the reason is `refusal`).
    pub unreadable: bool,
}

/// Why a build that runs `profile` at the current protocol would not load a
/// save with this header, in the core's own words (empty: no reason).
#[must_use]
pub fn header_refusal(header: &NativeHeader, profile: &str) -> String {
    // ADR-0055: a save this build migrates is not refused.
    if let Some(refusal) = schema_refusal(header.schema_version) {
        return refusal.to_string();
    }
    if !profiles_compatible(&header.profile, profile) {
        return RestoreError::Profile {
            saved: header.profile.clone(),
            current: profile.to_owned(),
        }
        .to_string();
    }
    String::new()
}

/// Lists the Cotoroid saves in `dir` and in the run folders one level under
/// it (ADR-0067), newest first (by the file's modification time, then by
/// name): all of them, the menu builds its rows as they are scrolled to. Only
/// files with the `.cotsav` extension are listed. Each row comes from the
/// header alone: a file that is not a readable save is listed as unreadable
/// with the reason, a save this build would refuse (another protocol or
/// profile) with that reason. A missing folder lists nothing. Never panics.
#[must_use]
pub fn list_saves(dir: &Path, profile: &str) -> Vec<SaveListing> {
    let mut rows = list_folder(dir, "", profile);
    for run in runs::folders(dir) {
        rows.extend(list_folder(&dir.join(&run), &run, profile));
    }
    rows.sort_by(|a, b| {
        b.modified
            .cmp(&a.modified)
            .then_with(|| a.file.cmp(&b.file))
    });
    rows
}

fn list_folder(dir: &Path, run: &str, profile: &str) -> Vec<SaveListing> {
    runs::saves_in(dir)
        .into_iter()
        .map(|file| {
            let path = dir.join(&file);
            let name = Path::new(&file)
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default();
            let modified = std::fs::metadata(&path)
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_secs());
            let (size, header, refusal) = match read_header(&path) {
                Ok((header, size)) => {
                    let refusal = header_refusal(&header, profile);
                    (size, Some(header), refusal)
                }
                Err(e) => (0, None, format!("not a readable save ({}): {e}", e.code())),
            };
            SaveListing {
                name,
                file: runs::join(run, &file),
                run: run.to_owned(),
                modified: header
                    .as_ref()
                    .and_then(|h| h.saved_at.as_deref())
                    .and_then(crate::play_clock::unix_from_rfc3339)
                    .unwrap_or(modified),
                size,
                unreadable: header.is_none(),
                header,
                refusal,
            }
        })
        .collect()
}

/// The title's record beside a game's saves: which
/// Sith Lord KotOR II's title shows, the original's `CurSithLord`. Not a save:
/// the save list reads `.cotsav` files only.
pub const TITLE_RECORD: &str = "title.toml";
/// The story global the record carries (lowercase, as the core keeps names).
pub const TITLE_SITH_LORD_GLOBAL: &str = "gbl_main_sith_lord";

/// The value a save writes to the title's record: the world's
/// `GBL_MAIN_SITH_LORD`, or `None` for a world whose game has no such global
/// (KotOR I), whose save leaves the record as it is.
#[must_use]
pub fn title_sith_lord_of(world: &cotoroid_core::World) -> Option<i8> {
    world
        .scripts()
        .and_then(|s| s.globals.numbers.get(TITLE_SITH_LORD_GLOBAL).copied())
}

/// Writes `value` as the title's Sith Lord in the record in `dir` (a game's
/// saves folder).
///
/// # Errors
/// The file cannot be written.
pub fn write_title_sith_lord(dir: &Path, value: i8) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    std::fs::write(
        dir.join(TITLE_RECORD),
        format!(
            "# SPDX-License-Identifier: GPL-3.0-or-later\n# Written by every save; read by the title.\ncur_sith_lord = {value}\n"
        ),
    )
}

/// The title's Sith Lord from the record in `dir`: `None` when there is no
/// record or it holds no readable value (the title then shows the first
/// scene, as the original does for its default 0).
#[must_use]
pub fn read_title_sith_lord(dir: &Path) -> Option<i32> {
    let text = std::fs::read_to_string(dir.join(TITLE_RECORD)).ok()?;
    text.lines().find_map(|line| {
        let (key, value) = line.split_once('=')?;
        (key.trim() == "cur_sith_lord")
            .then(|| value.trim().parse::<i32>().ok())
            .flatten()
    })
}

/// The files that travel with a save: the seam and wait records the core
/// writes beside it (`<file>.seam`, `<file>.waits`).
use runs::{SIDECAR_SUFFIXES, sidecar};

/// Checks that `file` names a save in the configured folder (one plain file
/// name with the `.cotsav` extension, whatever its case, and a regular file,
/// not a folder or a link) and returns its path.
fn existing_save(cfg: &ResolvedConfig, file: &str) -> Result<(String, PathBuf), SessionError> {
    let file = saved_file(file)?;
    let is_save = Path::new(&file)
        .extension()
        .is_some_and(|e| e.to_string_lossy().eq_ignore_ascii_case(EXTENSION))
        && Path::new(&file).file_stem().is_some_and(|s| !s.is_empty());
    if !is_save {
        return Err(error(format!("`{file}` is not a save (.{EXTENSION})")));
    }
    let path = match runs::split(&file) {
        Some((Some(run), name)) => run_folder(cfg, run)?.join(name),
        _ => cfg.cotoroid_saves.join(&file),
    };
    match std::fs::symlink_metadata(&path) {
        Ok(meta) if meta.file_type().is_file() => Ok((file, path)),
        Ok(_) => Err(error(format!("`{file}` is not a regular save file"))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            Err(error(format!("there is no save `{file}` any more")))
        }
        Err(e) => Err(error(format!("cannot look at `{file}`: {}", e.kind()))),
    }
}

/// Deletes a save the menu listed, by its `file` name, with the files that
/// travel with it. Only a regular `.cotsav` file in the configured Cotoroid
/// saves folder is deleted; a path, another extension, a folder or a link is
/// refused. Readable or not, loadable or not.
///
/// # Errors
/// Why the file was refused, or which removal failed (the save itself is
/// removed first; a sidecar that could not be removed is named).
pub fn delete_save(cfg: &ResolvedConfig, file: &str) -> Result<(), SessionError> {
    let (file, path) = existing_save(cfg, file)?;
    std::fs::remove_file(&path)
        .map_err(|e| error(format!("cannot delete `{file}`: {}", e.kind())))?;
    let mut failed = Vec::new();
    for suffix in SIDECAR_SUFFIXES {
        let side = sidecar(&path, suffix);
        match std::fs::symlink_metadata(&side) {
            Ok(_) => {
                if let Err(e) = std::fs::remove_file(&side) {
                    failed.push(format!("`{file}{suffix}` ({})", e.kind()));
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => failed.push(format!("`{file}{suffix}` ({})", e.kind())),
        }
    }
    if failed.is_empty() {
        Ok(())
    } else {
        Err(error(format!(
            "`{file}` was deleted, but its companion files could not be: {}",
            failed.join(", ")
        )))
    }
}

/// Renames a save the menu listed (`file`, from the listing) to the bare name
/// `new_name` (checked like the name of a new save; `.cotsav` is added), with
/// the files that travel with it. The modification time stays, so the list
/// does not reorder. The header holds no name, so the file's bytes are not
/// touched. A target that exists is refused, except the same file under a
/// name that differs only by case (Windows paths ignore case). Returns the
/// new file name.
///
/// # Errors
/// Why the file or name was refused, or which move failed (what had moved is
/// moved back).
pub fn rename_save(
    cfg: &ResolvedConfig,
    file: &str,
    new_name: &str,
) -> Result<String, SessionError> {
    let (file, from) = existing_save(cfg, file)?;
    let new_name = save_name(new_name)?;
    let run = runs::split(&file).and_then(|(run, _)| run).unwrap_or("");
    let new_file = runs::join(run, &format!("{new_name}.{EXTENSION}"));
    let to = cfg.cotoroid_saves.join(&new_file);
    if file == new_file {
        return Ok(new_file);
    }
    let same_file = |a: &Path, b: &Path| match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    };
    let case_only = file.eq_ignore_ascii_case(&new_file) && same_file(&from, &to);
    if !case_only {
        for suffix in ["", ".seam", ".waits"] {
            if std::fs::symlink_metadata(sidecar(&to, suffix)).is_ok() {
                return Err(error(format!(
                    "a save named `{new_name}` already exists: choose another name"
                )));
            }
        }
    }
    let mut moves = vec![(from.clone(), to.clone())];
    for suffix in SIDECAR_SUFFIXES {
        let side = sidecar(&from, suffix);
        if std::fs::symlink_metadata(&side).is_ok() {
            moves.push((side, sidecar(&to, suffix)));
        }
    }
    let mut done: Vec<&(PathBuf, PathBuf)> = Vec::new();
    for step in &moves {
        if let Err(e) = std::fs::rename(&step.0, &step.1) {
            for undo in done.into_iter().rev() {
                let _ = std::fs::rename(&undo.1, &undo.0);
            }
            return Err(error(format!("cannot rename `{file}`: {}", e.kind())));
        }
        done.push(step);
    }
    Ok(new_file)
}

/// The run `run` of the saves folder: one plain folder name, not a link.
fn existing_run(cfg: &ResolvedConfig, run: &str) -> Result<PathBuf, SessionError> {
    match runs::split(run) {
        Some((None, _)) => run_folder(cfg, run),
        _ => Err(error("a run is chosen from the list by its name")),
    }
}

/// Renames the run `run`, its folder (ADR-0067), to `new_name` (checked like
/// the name of a save). Its saves go with it unchanged. A name that is taken,
/// whatever its case, is refused. Returns the new name.
///
/// # Errors
/// Why the run or the name was refused, or that the folder could not be
/// renamed (nothing has changed then).
pub fn rename_run(cfg: &ResolvedConfig, run: &str, new_name: &str) -> Result<String, SessionError> {
    let from = existing_run(cfg, run)?;
    let new_name = save_name(new_name)?;
    if new_name == run {
        return Ok(new_name);
    }
    if !new_name.eq_ignore_ascii_case(run)
        && runs::free_name(&cfg.cotoroid_saves, &new_name) != new_name
    {
        return Err(error(format!(
            "`{new_name}` already exists: choose another name"
        )));
    }
    std::fs::rename(&from, cfg.cotoroid_saves.join(&new_name))
        .map_err(|e| error(format!("cannot rename `{run}`: {}", e.kind())))?;
    Ok(new_name)
}

/// Deletes the saves of the run `run`, with the files that travel with them,
/// and its folder. Any other file in the folder stays, and the folder with
/// it. Returns how many saves were deleted.
///
/// # Errors
/// Why the run was refused, or which file could not be deleted (those before
/// it are gone).
pub fn delete_run(cfg: &ResolvedConfig, run: &str) -> Result<usize, SessionError> {
    let dir = existing_run(cfg, run)?;
    let mut deleted = 0;
    for file in runs::saves_in(&dir) {
        delete_save(cfg, &runs::join(run, &file))?;
        deleted += 1;
    }
    drop_empty_run(cfg, run);
    Ok(deleted)
}

/// Removes the folder of `run` when nothing is left in it.
pub fn drop_empty_run(cfg: &ResolvedConfig, run: &str) {
    if let Ok(dir) = existing_run(cfg, run) {
        // Only an empty folder can be removed this way.
        let _ = std::fs::remove_dir(dir);
    }
}

/// Makes the folder for the run a first save (its `header`) starts, named
/// after the main character, and returns its name.
///
/// # Errors
/// The folder cannot be made.
pub fn new_run(cfg: &ResolvedConfig, header: &NativeHeader) -> Result<String, SessionError> {
    let name = runs::character_name(header).unwrap_or_default();
    runs::create(&cfg.cotoroid_saves, &name)
        .map_err(|e| error(format!("cannot make a folder for this run: {}", e.kind())))
}

/// Where a loaded game came from, for the saves that follow (ADR-0067).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SaveOrigin {
    /// The run its saves go to. `None`: the first save makes one.
    pub run: Option<String>,
    /// The `payload_sha256` of the save last loaded or written.
    pub parent: Option<String>,
    /// The play time the save loaded says, in seconds (0: a new game, or a
    /// save without one); the play clock starts from it.
    pub play_seconds: u64,
}

impl SaveOrigin {
    /// Whether `listing` is the save the game last loaded or wrote, whatever
    /// it is called by now.
    #[must_use]
    pub fn is_at(&self, listing: &SaveListing) -> bool {
        self.parent.is_some()
            && self.parent.as_ref() == listing.header.as_ref().map(|h| &h.payload_sha256)
    }
}

/// The run folder `path` is in, when it is a save in one of `cfg`'s.
fn run_of(cfg: &ResolvedConfig, path: &Path) -> Option<String> {
    let dir = path.parent()?;
    let root = canonical_destination(&cfg.cotoroid_saves).ok()?;
    (dir.parent()? == root).then(|| dir.file_name().map(|n| n.to_string_lossy().into_owned()))?
}

fn canonical_destination(path: &Path) -> Result<PathBuf, SessionError> {
    let mut normalized = PathBuf::new();
    for part in path.components() {
        match part {
            std::path::Component::ParentDir => {
                normalized.pop();
            }
            std::path::Component::CurDir => {}
            _ => normalized.push(part.as_os_str()),
        }
    }
    let mut ancestor = normalized.as_path();
    let mut tail = Vec::new();
    while !ancestor.exists() {
        tail.push(
            ancestor
                .file_name()
                .ok_or_else(|| error("invalid save path"))?
                .to_owned(),
        );
        ancestor = ancestor
            .parent()
            .ok_or_else(|| error("invalid save parent"))?;
    }
    let mut resolved = ancestor.canonicalize().map_err(error)?;
    for part in tail.into_iter().rev() {
        resolved.push(part);
    }
    Ok(resolved)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cotoroid_core::world_save::{MIGRATION_FLOOR, SAVE_SCHEMA_VERSION};
    use cotoroid_save::native::{FORMAT_VERSION, PAYLOAD_ENCODING, SavedCharacter};

    #[test]
    fn the_title_record_keeps_the_last_value_written() {
        let dir = tempfile::tempdir().expect("tempdir");
        assert_eq!(read_title_sith_lord(dir.path()), None);
        write_title_sith_lord(dir.path(), 2).expect("write");
        assert_eq!(read_title_sith_lord(dir.path()), Some(2));
        write_title_sith_lord(dir.path(), -1).expect("write");
        assert_eq!(read_title_sith_lord(dir.path()), Some(-1));
        std::fs::write(dir.path().join(TITLE_RECORD), "cur_sith_lord = x\n").expect("write");
        assert_eq!(read_title_sith_lord(dir.path()), None);
        // The record is not a save: the save list leaves it out.
        write_title_sith_lord(dir.path(), 1).expect("write");
        assert!(list_saves(dir.path(), "k2-patched").is_empty());
    }

    fn config(root: &Path) -> ResolvedConfig {
        let env = [(
            "KOTOR_LAB_ROOT".to_owned(),
            root.to_string_lossy().into_owned(),
        )]
        .into_iter()
        .collect();
        cotoroid_resources::resolve(None, &env, None, &CliOverrides::default()).expect("config")
    }

    fn are_named(name: Option<cotoroid_formats::gff::LocString>) -> Vec<u8> {
        use cotoroid_formats::gff::{FileType, Gff, Struct, Value};
        let mut root = Struct::default();
        root.push("Tag", Value::ExoString("x".into()));
        if let Some(name) = name {
            root.push("Name", Value::LocString(name));
        }
        Gff {
            file_type: FileType(*b"ARE "),
            root,
        }
        .to_bytes()
        .expect("are")
    }

    fn embedded(text: &str) -> cotoroid_formats::gff::LocString {
        cotoroid_formats::gff::LocString {
            strref: None,
            substrings: vec![cotoroid_formats::gff::LocSubstring {
                id: 0,
                text: text.to_owned(),
            }],
        }
    }

    #[test]
    fn an_area_is_named_by_its_embedded_text_or_not_at_all() {
        let named = are_named(Some(embedded(" Synthetic Hall ")));
        assert_eq!(
            area_name_from(&named, None).as_deref(),
            Some("Synthetic Hall")
        );
        assert_eq!(area_name_from(&are_named(Some(embedded("  "))), None), None);
        assert_eq!(area_name_from(&are_named(None), None), None);
        assert_eq!(area_name_from(b"not a gff", None), None);
        // (ADR-0018 amendment 48) KotOR II's writers' notes are left out.
        let empty = cotoroid_formats::tlk::Tlk::new(0).to_bytes().expect("tlk");
        let talk = TalkTable::parse(empty).expect("talk table");
        let noted = are_named(Some(embedded("{old} Hall")));
        assert_eq!(
            area_name_from(&noted, Some(&talk)).as_deref(),
            Some("{old} Hall")
        );
        assert_eq!(
            area_name_from(&noted, Some(&talk.hiding_notes(true))).as_deref(),
            Some("Hall")
        );
    }

    #[test]
    fn native_paths_refuse_protected_trees_and_allow_similar_prefixes() {
        let temp = tempfile::tempdir().expect("temp");
        let cfg = config(temp.path());
        for tree in ["inbox", "own", "community"] {
            let path = cfg.saves_root.join(tree).join("nested/../slot.cotsav");
            assert!(destination(&cfg, &path.to_string_lossy()).is_err());
        }
        assert!(
            destination(
                &cfg,
                &cfg.saves_root.join("ownership/save").to_string_lossy()
            )
            .is_ok()
        );
        assert!(destination(&cfg, "").is_err());
        assert_eq!(
            destination(&cfg, "quick")
                .expect("path")
                .file_name()
                .expect("name"),
            "quick.cotsav"
        );
    }

    #[test]
    fn original_index_ids_need_one_match_and_eight_digits() {
        let temp = tempfile::tempdir().expect("temp");
        let cfg = config(temp.path());
        std::fs::create_dir_all(cfg.saves_root.join("index")).expect("index");
        std::fs::write(
            cfg.saves_root.join("index/saves.json"),
            br#"{"schema":1,"saves":[
            {"id":"12345678aabbccdd","content_hash":"12345678aabbccdd0000","path":"first"},
            {"id":"12345678eeff0011","content_hash":"12345678eeff00110000","path":"second"}] }"#,
        )
        .expect("write");
        assert!(original_save_path(&cfg, "12345678").is_err());
        assert!(original_save_path(&cfg, "1234567").is_err());
        assert!(original_save_path(&cfg, "abcdef01").is_err());
        assert_eq!(
            original_save_path(&cfg, "12345678AABB").expect("unique"),
            cfg.lab_root.join("first")
        );
    }

    // ---- the save menu's listing ----

    use cotoroid_save::native::NativeSave;

    fn header(schema: u32, profile: &str, module: &str, tick: u64) -> NativeHeader {
        NativeHeader {
            format_version: FORMAT_VERSION,
            payload_encoding: PAYLOAD_ENCODING.into(),
            payload_compression: "zstd".into(),
            schema_version: schema,
            protocol_version: cotoroid_protocol::PROTOCOL_VERSION,
            writer: "test".into(),
            game: cotoroid_resources::ProfileId::parse(profile).map_or(
                cotoroid_resources::GameId::K1,
                cotoroid_resources::ProfileId::game,
            ),
            profile: profile.into(),
            content_fingerprint: "00".into(),
            module: module.into(),
            area: format!("{module}_area"),
            tick,
            origin: cotoroid_core::world_save::RunOrigin::tool("synthetic"),
            kept_modules: Vec::new(),
            snapshot_hash: "11".into(),
            payload_bytes: 0,
            payload_sha256: String::new(),
            mod_set: None,
            character: None,
            parent: None,
            saved_at: None,
            play_seconds: None,
            thumbnail: None,
        }
    }

    /// Writes a synthetic save and sets its modification time to `age`
    /// seconds after the epoch (a bigger number is newer).
    fn write_save(dir: &Path, name: &str, h: NativeHeader, age: u64) -> PathBuf {
        let path = dir.join(format!("{name}.cotsav"));
        NativeSave::new(h, vec![7; 40]).write(&path).expect("write");
        let file = std::fs::OpenOptions::new()
            .write(true)
            .open(&path)
            .expect("open");
        file.set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(age))
            .expect("set mtime");
        path
    }

    #[test]
    fn the_listing_prefers_the_headers_date_to_the_files_time() {
        let dir = tempfile::tempdir().expect("temp");
        // Copied later than it was saved: the file says 9000, the header 5000.
        let mut dated = header(SAVE_SCHEMA_VERSION, "k1-patched", "m_a", 1);
        dated.saved_at = Some(cotoroid_save::native::rfc3339_utc(5000));
        dated.play_seconds = Some(61);
        write_save(dir.path(), "dated", dated, 9000);
        write_save(
            dir.path(),
            "undated",
            header(SAVE_SCHEMA_VERSION, "k1-patched", "m_b", 2),
            7000,
        );
        let rows = list_saves(dir.path(), "k1-patched");
        let names: Vec<&str> = rows.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, ["undated", "dated"]);
        assert_eq!(rows[1].modified, 5000);
        assert_eq!(
            rows[1].header.as_ref().and_then(|h| h.play_seconds),
            Some(61)
        );
        assert_eq!(rows[0].modified, 7000, "no date: the file's time");
    }

    #[test]
    fn a_game_knows_the_save_it_last_loaded_or_wrote_also_under_another_name() {
        let dir = tempfile::tempdir().expect("temp");
        for (name, payload, age) in [("older", 1, 1000), ("newer", 2, 2000)] {
            let h = header(SAVE_SCHEMA_VERSION, "k1-patched", "m", 1);
            let path = dir.path().join(format!("{name}.cotsav"));
            NativeSave::new(h, vec![payload; 40])
                .write(&path)
                .expect("write");
            let file = std::fs::OpenOptions::new()
                .write(true)
                .open(&path)
                .expect("open");
            file.set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(age))
                .expect("set mtime");
        }
        let at = |origin: &SaveOrigin| -> Vec<String> {
            list_saves(dir.path(), "k1-patched")
                .into_iter()
                .filter(|row| origin.is_at(row))
                .map(|row| row.name)
                .collect()
        };
        assert!(at(&SaveOrigin::default()).is_empty(), "a new game");
        let older = NativeSave::read(&dir.path().join("older.cotsav")).expect("read");
        let origin = SaveOrigin {
            parent: Some(older.header.payload_sha256),
            ..SaveOrigin::default()
        };
        assert_eq!(at(&origin), ["older"]);
        std::fs::rename(
            dir.path().join("older.cotsav"),
            dir.path().join("renamed.cotsav"),
        )
        .expect("rename");
        assert_eq!(at(&origin), ["renamed"]);
        std::fs::remove_file(dir.path().join("renamed.cotsav")).expect("remove");
        assert!(at(&origin).is_empty());
    }

    #[test]
    fn the_listing_is_newest_first_with_module_area_and_tick_from_the_header() {
        let dir = tempfile::tempdir().expect("temp");
        write_save(
            dir.path(),
            "old",
            header(SAVE_SCHEMA_VERSION, "k1-patched", "m_a", 10),
            1000,
        );
        write_save(
            dir.path(),
            "newest",
            header(SAVE_SCHEMA_VERSION, "k1-patched", "m_c", 30),
            3000,
        );
        write_save(
            dir.path(),
            "middle",
            header(SAVE_SCHEMA_VERSION, "k1-patched", "m_b", 20),
            2000,
        );
        // Same time: by name.
        write_save(
            dir.path(),
            "b-twin",
            header(SAVE_SCHEMA_VERSION, "k1-patched", "m_b", 21),
            2000,
        );
        let rows = list_saves(dir.path(), "k1-patched");
        let names: Vec<&str> = rows.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, ["newest", "b-twin", "middle", "old"]);
        let newest = &rows[0];
        assert_eq!(newest.file, "newest.cotsav");
        assert_eq!(newest.modified, 3000);
        let h = newest.header.as_ref().expect("header");
        assert_eq!(
            (h.module.as_str(), h.area.as_str(), h.tick),
            ("m_c", "m_c_area", 30)
        );
        assert!(newest.refusal.is_empty() && !newest.unreadable);
        assert!(newest.size > 0);
    }

    #[test]
    fn a_save_of_another_schema_or_profile_is_listed_with_the_cores_reason() {
        let dir = tempfile::tempdir().expect("temp");
        write_save(
            dir.path(),
            "old-schema",
            header(MIGRATION_FLOOR - 1, "k1-patched", "m", 1),
            10,
        );
        write_save(
            dir.path(),
            "k1-vanilla",
            header(SAVE_SCHEMA_VERSION, "k1-vanilla", "m", 2),
            20,
        );
        write_save(
            dir.path(),
            "fine",
            header(SAVE_SCHEMA_VERSION, "k1-patched", "m", 3),
            30,
        );
        let rows = list_saves(dir.path(), "k1-patched");
        let by = |n: &str| rows.iter().find(|r| r.name == n).expect("listed");
        assert!(by("fine").refusal.is_empty());
        let p = by("old-schema");
        assert!(!p.unreadable, "its header reads: it is refused, not broken");
        assert_eq!(
            p.refusal,
            RestoreError::Schema {
                found: MIGRATION_FLOOR - 1,
                supported: SAVE_SCHEMA_VERSION
            }
            .to_string()
        );
        assert!(p.header.is_some());
        assert!(
            by("k1-vanilla").refusal.contains("`k1-vanilla`")
                && by("k1-vanilla").refusal.contains("`k1-patched`")
        );
        // The schema version is checked before the profile, as the restore does.
        assert!(
            header_refusal(
                &header(SAVE_SCHEMA_VERSION + 1, "k1-vanilla", "m", 1),
                "k1-patched"
            )
            .contains("save schema version")
        );
    }

    #[test]
    fn malformed_files_are_listed_as_unreadable_and_never_panic() {
        let dir = tempfile::tempdir().expect("temp");
        let good = write_save(
            dir.path(),
            "good",
            header(SAVE_SCHEMA_VERSION, "k1-patched", "m", 1),
            50,
        );
        let bytes = std::fs::read(&good).expect("read");
        let put = |name: &str, data: &[u8]| {
            std::fs::write(dir.path().join(format!("{name}.cotsav")), data).expect("write");
        };
        put("empty", b"");
        put("text", b"this is not a save at all, just some words");
        put("short-prefix", &bytes[..10]);
        put("cut-in-header", &bytes[..30]);
        put("cut-in-payload", &bytes[..bytes.len() - 20]);
        let mut trailing = bytes.clone();
        trailing.extend_from_slice(b"xx");
        put("trailing", &trailing);
        let mut magic = bytes.clone();
        magic[0] ^= 0xff;
        put("bad-magic", &magic);
        let mut version = bytes.clone();
        version[16] = 9;
        put("other-format", &version);
        let mut huge = bytes.clone();
        huge[20..24].copy_from_slice(&u32::MAX.to_le_bytes());
        put("huge-header", &huge);
        let mut json = bytes.clone();
        json[24] = b'?';
        put("garbage-json", &json);
        // A folder is never a save, whatever its name, and files the listing ignores.
        std::fs::create_dir(dir.path().join("folder.cotsav")).expect("dir");
        std::fs::write(dir.path().join("note.txt"), b"x").expect("txt");
        std::fs::write(dir.path().join("half.cotsav.tmp"), b"x").expect("tmp");
        let rows = list_saves(dir.path(), "k1-patched");
        let broken = [
            "empty",
            "text",
            "short-prefix",
            "cut-in-header",
            "cut-in-payload",
            "trailing",
            "bad-magic",
            "other-format",
            "huge-header",
            "garbage-json",
        ];
        for name in broken {
            let row = rows
                .iter()
                .find(|r| r.name == name)
                .unwrap_or_else(|| panic!("{name} listed"));
            assert!(row.unreadable && row.header.is_none(), "{name}: {row:?}");
            assert!(
                row.refusal.starts_with("not a readable save ("),
                "{name}: {}",
                row.refusal
            );
        }
        let good = rows.iter().find(|r| r.name == "good").expect("good");
        assert!(!good.unreadable && good.refusal.is_empty());
        assert_eq!(
            rows.len(),
            broken.len() + 1,
            "note.txt and the .tmp file are not saves"
        );
        // The order is total: newest first, then by name.
        assert!(rows.windows(2).all(|w| {
            w[0].modified > w[1].modified
                || (w[0].modified == w[1].modified && w[0].name <= w[1].name)
        }));
    }

    #[test]
    fn every_truncation_of_a_save_reads_without_panicking() {
        let dir = tempfile::tempdir().expect("temp");
        let good = write_save(
            dir.path(),
            "good",
            header(SAVE_SCHEMA_VERSION, "k1-patched", "m", 1),
            5,
        );
        let bytes = std::fs::read(&good).expect("read");
        let cut = dir.path().join("cut.cotsav");
        for n in 0..bytes.len() {
            std::fs::write(&cut, &bytes[..n]).expect("write");
            assert!(read_header(&cut).is_err(), "{n} bytes is not a whole save");
        }
        std::fs::write(&cut, &bytes).expect("write");
        assert!(read_header(&cut).is_ok());
    }

    #[test]
    fn a_missing_folder_lists_nothing() {
        let dir = tempfile::tempdir().expect("temp");
        assert!(list_saves(&dir.path().join("nope"), "k1-patched").is_empty());
    }

    #[test]
    fn a_name_for_a_new_save_is_bare() {
        for ok in ["quick", "Before the door", "run-2_b", "  padded  ", "A1"] {
            assert_eq!(save_name(ok).expect("valid"), ok.trim());
        }
        for bad in [
            "",
            "   ",
            "a/b",
            "a\\b",
            "..",
            "../x",
            "C:save",
            "/c/save",
            "name.cotsav",
            "x.y",
            "con",
            "NUL",
            "com1",
            "LPT9",
            "tab\tname",
            "nul\0",
            "\u{fc}n\u{ef}",
            "a:b",
            "a*b",
        ] {
            assert!(save_name(bad).is_err(), "{bad:?} must be refused");
        }
        assert!(save_name(&"a".repeat(MAX_SAVE_NAME)).is_ok());
        assert!(save_name(&"a".repeat(MAX_SAVE_NAME + 1)).is_err());
        // com10 is not a device name.
        assert!(save_name("com10").is_ok());
    }

    #[test]
    fn a_listed_save_is_loaded_by_its_file_name_never_a_path() {
        assert_eq!(saved_file("Ana/b.cotsav").expect("a run's"), "Ana/b.cotsav");
        assert_eq!(
            saved_file("s33b-store2.cotsav").expect("ok"),
            "s33b-store2.cotsav"
        );
        assert_eq!(
            saved_file("odd.name.cotsav").expect("ok"),
            "odd.name.cotsav"
        );
        for bad in [
            "",
            "a/b/c.cotsav",
            "a\\b.cotsav",
            "../x.cotsav",
            "..",
            "C:x.cotsav",
            "/c/x",
        ] {
            assert!(saved_file(bad).is_err(), "{bad:?} must be refused");
        }
    }

    #[test]
    fn a_save_brought_forward_is_copied_under_its_name_and_profile() {
        assert_eq!(
            forward_copy_name("kc-seam-sf-malak.cotsav", "k1-modded"),
            "kc-seam-sf-malak k1-modded"
        );
        // The copy of a copy replaces it rather than growing the name.
        assert_eq!(
            forward_copy_name("kc-seam-sf-malak k1-modded.cotsav", "k1-modded"),
            "kc-seam-sf-malak k1-modded"
        );
        assert_eq!(
            forward_copy_name("old.name!.cotsav", "k1-patched"),
            "old_name_ k1-patched"
        );
        assert_eq!(forward_copy_name(".cotsav", "k1-modded"), "save k1-modded");
        let long = forward_copy_name(&format!("{}.cotsav", "a".repeat(100)), "k1-modded");
        assert_eq!(long.chars().count(), MAX_SAVE_NAME);
        assert!(long.ends_with(" k1-modded"));
        for name in [&long, "kc-seam-sf-malak k1-modded"] {
            assert!(save_name(name).is_ok(), "{name}");
        }
    }

    #[test]
    fn autosave_picks_a_free_slot_then_the_oldest() {
        let dir = tempfile::tempdir().expect("temp");
        let h = || header(SAVE_SCHEMA_VERSION, "k1-patched", "m", 1);
        assert_eq!(autosave_name(dir.path()), "autosave 1");
        write_save(dir.path(), "autosave 1", h(), 500);
        assert_eq!(autosave_name(dir.path()), "autosave 2");
        write_save(dir.path(), "autosave 3", h(), 100);
        assert_eq!(autosave_name(dir.path()), "autosave 2");
        // Other files are ignored.
        write_save(dir.path(), "mysave", h(), 1);
        write_save(dir.path(), "autosave 4", h(), 1);
        assert_eq!(autosave_name(dir.path()), "autosave 2");
        write_save(dir.path(), "autosave 2", h(), 300);
        assert_eq!(autosave_name(dir.path()), "autosave 3");
        write_save(dir.path(), "autosave 3", h(), 900);
        assert_eq!(autosave_name(dir.path()), "autosave 2");
        // Ties go to the lowest number.
        for n in 1..=3 {
            write_save(dir.path(), &format!("autosave {n}"), h(), 700);
        }
        assert_eq!(autosave_name(dir.path()), "autosave 1");
        for n in 1..=AUTOSAVE_SLOTS {
            save_name(&format!("autosave {n}")).expect("valid name");
        }
    }

    #[test]
    fn autosave_names_are_recognised() {
        for n in ["autosave 1", "autosave 2", "autosave 3"] {
            assert!(is_autosave_name(n), "{n}");
        }
        for n in [
            "autosave 0",
            "autosave 4",
            "autosave",
            "autosave 01",
            "autosave 1 x",
            "mysave",
            "",
        ] {
            assert!(!is_autosave_name(n), "{n}");
        }
    }
    // ---- deleting and renaming saves from the menus ----

    fn managed() -> (tempfile::TempDir, ResolvedConfig) {
        let temp = tempfile::tempdir().expect("temp");
        let cfg = config(temp.path());
        std::fs::create_dir_all(&cfg.cotoroid_saves).expect("dir");
        (temp, cfg)
    }

    fn put_save(cfg: &ResolvedConfig, name: &str, age: u64) -> PathBuf {
        write_save(
            &cfg.cotoroid_saves,
            name,
            header(SAVE_SCHEMA_VERSION, "k1-patched", "m", 1),
            age,
        )
    }

    fn put_sidecars(save: &Path) {
        for suffix in SIDECAR_SUFFIXES {
            std::fs::write(sidecar(save, suffix), suffix.as_bytes()).expect("sidecar");
        }
    }

    fn names(cfg: &ResolvedConfig) -> Vec<String> {
        let mut out: Vec<String> = std::fs::read_dir(&cfg.cotoroid_saves)
            .expect("dir")
            .map(|e| e.expect("entry").file_name().to_string_lossy().into_owned())
            .collect();
        out.sort();
        out
    }

    #[test]
    fn delete_removes_the_save_and_only_it() {
        let (_t, cfg) = managed();
        put_save(&cfg, "keep", 10);
        put_save(&cfg, "gone", 20);
        delete_save(&cfg, "gone.cotsav").expect("delete");
        assert_eq!(names(&cfg), ["keep.cotsav"]);
        let missing = delete_save(&cfg, "gone.cotsav").expect_err("already gone");
        assert!(missing.0.contains("no save"), "{missing}");
    }

    #[test]
    fn delete_removes_an_unreadable_save_and_the_sidecars() {
        let (_t, cfg) = managed();
        let path = put_save(&cfg, "slot", 10);
        put_sidecars(&path);
        std::fs::write(cfg.cotoroid_saves.join("broken.cotsav"), b"junk").expect("broken");
        let other = put_save(&cfg, "other", 5);
        put_sidecars(&other);
        delete_save(&cfg, "slot.cotsav").expect("delete");
        delete_save(&cfg, "broken.cotsav").expect("delete broken");
        assert_eq!(
            names(&cfg),
            ["other.cotsav", "other.cotsav.seam", "other.cotsav.waits"]
        );
    }

    #[test]
    fn the_list_holds_every_save_of_a_full_folder() {
        let (_t, cfg) = managed();
        for i in 0..620 {
            std::fs::write(cfg.cotoroid_saves.join(format!("s{i}.cotsav")), b"x").expect("save");
        }
        assert_eq!(list_saves(&cfg.cotoroid_saves, "k1-patched").len(), 620);
    }

    #[test]
    fn delete_refuses_paths_other_extensions_and_folders() {
        let (temp, cfg) = managed();
        put_save(&cfg, "slot", 10);
        let outside = temp.path().join("outside.cotsav");
        std::fs::write(&outside, b"x").expect("outside");
        std::fs::write(cfg.cotoroid_saves.join("note.txt"), b"x").expect("txt");
        std::fs::write(cfg.cotoroid_saves.join("slot.cotsav.seam"), b"x").expect("seam");
        std::fs::create_dir(cfg.cotoroid_saves.join("folder.cotsav")).expect("dir");
        let outside_text = outside.to_string_lossy().into_owned();
        for bad in [
            "",
            "../outside.cotsav",
            "..\\outside.cotsav",
            "sub/slot.cotsav",
            outside_text.as_str(),
            "note.txt",
            "slot.cotsav.seam",
            "slot",
            ".cotsav",
            "folder.cotsav",
            "nul\0.cotsav",
            "..",
        ] {
            assert!(delete_save(&cfg, bad).is_err(), "{bad:?} must be refused");
        }
        assert!(outside.is_file(), "a file outside the folder is safe");
        assert_eq!(
            names(&cfg),
            [
                "folder.cotsav",
                "note.txt",
                "slot.cotsav",
                "slot.cotsav.seam"
            ]
        );
        // The extension is matched whatever its case.
        std::fs::write(cfg.cotoroid_saves.join("Loud.COTSAV"), b"x").expect("loud");
        delete_save(&cfg, "Loud.COTSAV").expect("upper-case extension");
    }

    // ---- runs (ADR-0067) ----

    fn put_in_run(cfg: &ResolvedConfig, run: &str, name: &str, age: u64) {
        let dir = cfg.cotoroid_saves.join(run);
        std::fs::create_dir_all(&dir).expect("dir");
        write_save(
            &dir,
            name,
            header(SAVE_SCHEMA_VERSION, "k1-patched", "m", 1),
            age,
        );
    }

    #[test]
    fn saves_of_every_run_are_listed_with_their_run() {
        let (_t, cfg) = managed();
        put_in_run(&cfg, "Ana", "slot", 30);
        put_in_run(&cfg, "Bo", "slot", 20);
        put_save(&cfg, "slot", 10);
        // Only one folder level is a run.
        put_in_run(&cfg, "Ana/deeper", "hidden", 40);
        let rows: Vec<(String, String, String)> = list_saves(&cfg.cotoroid_saves, "k1-patched")
            .into_iter()
            .map(|r| (r.run, r.name, r.file))
            .collect();
        let row = |run: &str, file: &str| (run.to_owned(), "slot".to_owned(), file.to_owned());
        assert_eq!(
            rows,
            [
                row("Ana", "Ana/slot.cotsav"),
                row("Bo", "Bo/slot.cotsav"),
                row("", "slot.cotsav")
            ]
        );
    }

    #[test]
    fn one_name_in_two_runs_is_two_saves() {
        let (_t, cfg) = managed();
        put_in_run(&cfg, "Ana", "slot", 1);
        put_in_run(&cfg, "Bo", "slot", 1);
        assert!(save_exists(&cfg, Some("Ana"), "slot").expect("valid"));
        assert!(!save_exists(&cfg, Some("Ana"), "other").expect("valid"));
        assert!(!save_exists(&cfg, None, "slot").expect("valid"));
        assert!(save_exists(&cfg, Some("Ana"), "../slot").is_err());
        assert_eq!(
            rename_save(&cfg, "Ana/slot.cotsav", "first").expect("rename"),
            "Ana/first.cotsav"
        );
        delete_save(&cfg, "Bo/slot.cotsav").expect("delete");
        let left = list_saves(&cfg.cotoroid_saves, "k1-patched");
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].file, "Ana/first.cotsav");
        for bad in ["../slot.cotsav", "Ana/../slot.cotsav", "Ana/x/slot.cotsav"] {
            assert!(delete_save(&cfg, bad).is_err(), "{bad}");
            assert!(saved_file(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn renaming_a_run_renames_its_folder_and_refuses_a_taken_name() {
        let (_t, cfg) = managed();
        put_in_run(&cfg, "Ana", "slot", 1);
        put_in_run(&cfg, "Bo", "slot", 1);
        assert!(
            rename_run(&cfg, "Ana", "bo").is_err(),
            "taken in another case"
        );
        assert!(rename_run(&cfg, "Ana", "a/b").is_err());
        assert!(rename_run(&cfg, "../Ana", "x").is_err());
        assert!(rename_run(&cfg, "nobody", "x").is_err());
        assert_eq!(
            rename_run(&cfg, "Ana", " Light side ").expect("rename"),
            "Light side"
        );
        assert_eq!(rename_run(&cfg, "Bo", "BO").expect("case"), "BO");
        assert_eq!(runs::folders(&cfg.cotoroid_saves), ["BO", "Light side"]);
        assert!(
            destination(&cfg, "Light side/slot")
                .expect("path")
                .is_file()
        );
    }

    #[test]
    fn deleting_a_run_leaves_files_that_are_no_saves() {
        let (_t, cfg) = managed();
        put_in_run(&cfg, "Ana", "one", 1);
        put_in_run(&cfg, "Ana", "two", 1);
        put_in_run(&cfg, "Bo", "one", 1);
        std::fs::write(cfg.cotoroid_saves.join("Bo/notes.txt"), "mine").expect("notes");
        assert_eq!(delete_run(&cfg, "Ana").expect("delete"), 2);
        assert_eq!(delete_run(&cfg, "Bo").expect("delete"), 1);
        assert!(delete_run(&cfg, "").is_err(), "loose saves are no run");
        assert!(!cfg.cotoroid_saves.join("Ana").exists());
        assert!(cfg.cotoroid_saves.join("Bo/notes.txt").is_file());
    }

    #[test]
    fn a_run_whose_folder_is_gone_is_an_error_and_is_not_made_again() {
        let (_t, cfg) = managed();
        put_in_run(&cfg, "Ana", "slot", 1);
        run_folder(&cfg, "Ana").expect("there");
        std::fs::rename(
            cfg.cotoroid_saves.join("Ana"),
            cfg.cotoroid_saves.join("Moved"),
        )
        .expect("rename outside the game");
        let e = run_folder(&cfg, "Ana").expect_err("gone");
        assert!(e.0.contains("`Ana`") && e.0.contains("put it back"), "{e}");
        assert!(!cfg.cotoroid_saves.join("Ana").exists());
    }

    #[test]
    fn a_new_run_is_named_after_the_character_and_a_load_knows_its_run() {
        let (_t, cfg) = managed();
        let mut h = header(SAVE_SCHEMA_VERSION, "k1-patched", "m", 1);
        assert_eq!(new_run(&cfg, &h).expect("run"), runs::UNNAMED);
        h.character = Some(SavedCharacter {
            name: "Ana Vel".into(),
            classes: vec![cotoroid_save::native::SavedClass { class: 1, level: 2 }],
        });
        assert_eq!(new_run(&cfg, &h).expect("run"), "Ana Vel");
        assert_eq!(new_run(&cfg, &h).expect("run"), "Ana Vel 2");
        let of = |name: &str| run_of(&cfg, &destination(&cfg, name).expect("path"));
        assert_eq!(of("Ana Vel 2/slot").as_deref(), Some("Ana Vel 2"));
        assert_eq!(of("slot"), None);
        assert_eq!(
            forward_copy_name("Ana Vel/slot.cotsav", "k1-modded"),
            "slot k1-modded"
        );
    }

    #[test]
    fn rename_moves_the_save_and_keeps_its_bytes_and_time() {
        let (_t, cfg) = managed();
        let path = put_save(&cfg, "before", 1234);
        let bytes = std::fs::read(&path).expect("read");
        let new = rename_save(&cfg, "before.cotsav", "  after one ").expect("rename");
        assert_eq!(new, "after one.cotsav");
        assert_eq!(names(&cfg), ["after one.cotsav"]);
        let moved = cfg.cotoroid_saves.join("after one.cotsav");
        assert_eq!(std::fs::read(&moved).expect("read"), bytes);
        let rows = list_saves(&cfg.cotoroid_saves, "k1-patched");
        assert_eq!(
            (rows[0].name.as_str(), rows[0].modified),
            ("after one", 1234)
        );
    }

    #[test]
    fn rename_keeps_the_list_order() {
        let (_t, cfg) = managed();
        put_save(&cfg, "a", 3000);
        put_save(&cfg, "b", 2000);
        put_save(&cfg, "c", 1000);
        rename_save(&cfg, "b.cotsav", "zzz").expect("rename");
        let order: Vec<String> = list_saves(&cfg.cotoroid_saves, "k1-patched")
            .into_iter()
            .map(|r| r.name)
            .collect();
        assert_eq!(order, ["a", "zzz", "c"]);
    }

    #[test]
    fn rename_refuses_an_existing_target_and_bad_names() {
        let (_t, cfg) = managed();
        put_save(&cfg, "one", 10);
        put_save(&cfg, "two", 20);
        let taken = rename_save(&cfg, "one.cotsav", "two").expect_err("taken");
        assert!(taken.0.contains("already exists"), "{taken}");
        // The other save under a different case is still that save.
        if cfg!(windows) {
            assert!(rename_save(&cfg, "one.cotsav", "TWO").is_err());
        }
        std::fs::write(cfg.cotoroid_saves.join("lonely.cotsav.seam"), b"x").expect("orphan");
        assert!(rename_save(&cfg, "one.cotsav", "lonely").is_err());
        for bad in ["", "a/b", "..", "x.y", "con", "nul\0"] {
            assert!(
                rename_save(&cfg, "one.cotsav", bad).is_err(),
                "{bad:?} must be refused"
            );
        }
        assert!(rename_save(&cfg, "../one.cotsav", "fine").is_err());
        assert!(rename_save(&cfg, "one.txt", "fine").is_err());
        assert!(rename_save(&cfg, "nothing.cotsav", "fine").is_err());
        assert_eq!(
            names(&cfg),
            ["lonely.cotsav.seam", "one.cotsav", "two.cotsav"]
        );
        // The same name is no change, not an error.
        assert_eq!(
            rename_save(&cfg, "one.cotsav", "one").expect("same"),
            "one.cotsav"
        );
    }

    #[test]
    fn rename_allows_a_change_of_case_only() {
        let (_t, cfg) = managed();
        let path = put_save(&cfg, "slot", 777);
        put_sidecars(&path);
        assert_eq!(
            rename_save(&cfg, "slot.cotsav", "SLOT").expect("case only"),
            "SLOT.cotsav"
        );
        assert_eq!(
            names(&cfg),
            ["SLOT.cotsav", "SLOT.cotsav.seam", "SLOT.cotsav.waits"]
        );
        let rows = list_saves(&cfg.cotoroid_saves, "k1-patched");
        assert_eq!(rows[0].modified, 777);
    }

    #[test]
    fn rename_moves_the_sidecars_with_the_save() {
        let (_t, cfg) = managed();
        let path = put_save(&cfg, "old", 10);
        put_sidecars(&path);
        rename_save(&cfg, "old.cotsav", "new").expect("rename");
        assert_eq!(
            names(&cfg),
            ["new.cotsav", "new.cotsav.seam", "new.cotsav.waits"]
        );
        assert_eq!(
            std::fs::read(cfg.cotoroid_saves.join("new.cotsav.seam")).expect("seam"),
            b".seam"
        );
        // A save with only one sidecar moves just that one.
        let path = put_save(&cfg, "half", 10);
        std::fs::write(sidecar(&path, ".waits"), b"w").expect("waits");
        rename_save(&cfg, "half.cotsav", "whole").expect("rename");
        assert!(cfg.cotoroid_saves.join("whole.cotsav.waits").is_file());
        assert!(!cfg.cotoroid_saves.join("whole.cotsav.seam").exists());
    }
}

/// ADR-0031 amendment 26: what the load screen is told about a save made
/// with other content, and when its own content can be opened.
#[cfg(test)]
mod bring_forward_tests {
    use super::*;
    use cotoroid_core::World;
    use cotoroid_core::world_save::save_world;
    use cotoroid_formats::tlk::{Tlk, TlkRecord};
    use cotoroid_resources::ProfileId;

    fn talk(text: &str) -> Arc<TalkTable> {
        let mut t = Tlk::new(0);
        t.push(TlkRecord::with_text(text).expect("record"));
        Arc::new(TalkTable::parse(t.to_bytes().expect("tlk")).expect("talk table"))
    }

    fn config(root: &Path) -> ResolvedConfig {
        let env = [(
            "KOTOR_LAB_ROOT".to_owned(),
            root.to_string_lossy().into_owned(),
        )]
        .into_iter()
        .collect();
        cotoroid_resources::resolve(None, &env, None, &CliOverrides::default()).expect("config")
    }

    fn talk_save() -> NativeSave {
        let mut world = World::synthetic(1);
        world.attach_talk_table(talk("saved words"));
        save_world(
            &world,
            &SaveInfo {
                profile: "synthetic".into(),
                ..SaveInfo::default()
            },
        )
        .expect("save")
    }

    fn manager() -> ResourceManager {
        ResourceManager::from_layers(BTreeMap::new()).expect("empty stack")
    }

    #[test]
    fn the_fit_names_what_would_be_brought_forward() {
        let save = talk_save();
        assert_eq!(
            fit_of(
                &save,
                &mut manager(),
                "synthetic",
                Some(talk("saved words"))
            ),
            SaveFit::Exact
        );
        match fit_of(&save, &mut manager(), "synthetic", Some(talk("new words"))) {
            SaveFit::Forward(report) => {
                assert_eq!(report.summary(), "talk table");
                assert_eq!(report.changed.len(), 1);
            }
            other => panic!("not brought forward: {other:?}"),
        }
        match fit_of(&save, &mut manager(), "k1-vanilla", None) {
            SaveFit::Refused(why) => assert!(why.contains("(profile)"), "{why}"),
            other => panic!("not refused: {other:?}"),
        }
    }

    /// What a check restored is what the load would restore, and stands for
    /// that file, that content and that choice only.
    #[test]
    fn a_checked_save_brought_forward_serves_its_own_load_only() {
        let save = talk_save();
        let words = || Some(talk("new words"));
        let (fit, restored) = fit_of_observed(
            &save,
            &mut manager(),
            "synthetic",
            words(),
            &mut NoPhases,
            &mut NoPhases,
        );
        assert!(matches!(fit, SaveFit::Forward(_)));
        let restored = restored.expect("kept");
        let mut fresh = manager();
        let ctx = RestoreContext {
            manager: &mut fresh,
            profile: "synthetic",
            talk: words(),
            module_source: None,
        };
        let again = restore_world_observed(&save, ctx, RestoreMode::BringForward, &mut NoPhases)
            .expect("restored");
        assert_eq!(restored.header, again.header);
        let bytes = |r: &Restored| {
            let info = SaveInfo {
                profile: "synthetic".into(),
                origin: r.header.origin.clone(),
                ..SaveInfo::default()
            };
            save_world(&r.world, &info).expect("save").payload
        };
        assert_eq!(bytes(&restored), bytes(&again));

        let lab = tempfile::tempdir().expect("lab");
        let cfg = config(lab.path());
        let content = cfg.profile(ProfileId::K1Patched);
        let checked = CheckedForward {
            file_sha256: save.file_sha256.clone(),
            content: content.clone(),
            manager: manager(),
            talk: words(),
            restored,
        };
        assert!(checked.serves(&save, &content, LoadMode::BringForward));
        assert!(!checked.serves(&save, &content, LoadMode::Exact));
        assert!(!checked.serves(&save, &content, LoadMode::OwnContent));
        let other = cfg.profile(ProfileId::K1Vanilla);
        assert!(!checked.serves(&save, &other, LoadMode::BringForward));
        let mut written_over = save.clone();
        written_over.file_sha256 = "0".repeat(64);
        assert!(!checked.serves(&written_over, &content, LoadMode::BringForward));
        // A save that fits exactly keeps nothing.
        let same = Some(talk("saved words"));
        let (fit, kept) = fit_of_observed(
            &save,
            &mut manager(),
            "synthetic",
            same,
            &mut NoPhases,
            &mut NoPhases,
        );
        assert!(fit == SaveFit::Exact && kept.is_none());
    }

    /// Ends a trial before its first world.
    struct Stop;

    impl RestorePhases for Stop {
        fn stop(&self) -> bool {
            true
        }
    }

    #[test]
    fn a_cancelled_check_ends_in_either_trial() {
        let save = talk_save();
        let fit = |exact: &mut dyn RestorePhases, forward: &mut dyn RestorePhases| {
            let words = Some(talk("new words"));
            fit_of_observed(&save, &mut manager(), "synthetic", words, exact, forward).0
        };
        // Stopped in the exact trial: the one brought forward does not run.
        assert!(matches!(fit(&mut Stop, &mut NoPhases), SaveFit::Refused(_)));
        assert!(matches!(fit(&mut NoPhases, &mut Stop), SaveFit::Refused(_)));
        assert!(matches!(
            fit(&mut NoPhases, &mut NoPhases),
            SaveFit::Forward(_)
        ));
    }

    #[test]
    fn the_saves_own_content_needs_its_asset_cache_and_mod_set() {
        let lab = tempfile::tempdir().expect("lab");
        let cfg = config(lab.path());
        let mut header = talk_save().header;
        header.profile = "k1-patched".into();
        let modded = cfg.profile(ProfileId::K1Modded);
        // The run's own content is not offered again.
        let err = own_content(&cfg, &header, &cfg.profile(ProfileId::K1Patched)).expect_err("same");
        assert!(err.0.contains("content in use"), "{err}");
        // No asset cache for it yet.
        let err = own_content(&cfg, &header, &modded).expect_err("no cache");
        assert!(err.0.contains("asset cache"), "{err}");
        let assets = cfg.cache_root.join("k1-patched").join("assets");
        std::fs::create_dir_all(&assets).expect("mkdir");
        std::fs::write(assets.join("index.json"), b"{}").expect("index");
        let own = own_content(&cfg, &header, &modded).expect("available");
        assert_eq!(own.id, ProfileId::K1Patched);
        assert!(own.mod_set.is_none());
        // A modded save whose mod set is no longer resolved.
        header.profile = "k1-modded".into();
        header.mod_set = Some("ab".repeat(32));
        let err =
            own_content(&cfg, &header, &cfg.profile(ProfileId::K1Patched)).expect_err("no index");
        assert!(err.0.contains("no longer resolved"), "{err}");
        // A tool's profile is no content profile.
        header.profile = "synthetic".into();
        header.mod_set = None;
        let err = own_content(&cfg, &header, &modded).expect_err("tool profile");
        assert!(err.0.contains("not a content profile"), "{err}");
    }

    /// A module that a mod adds is missing while the mods are off: the player
    /// is asked, so that the save's own content can be chosen.
    #[test]
    fn a_missing_module_is_changed_content_and_no_refusal() {
        let content = |what| RestoreError::Content {
            what,
            name: "extra".into(),
            detail: "not there".into(),
        };
        match misfit(content("module")) {
            SaveFit::Unsafe(items) => {
                assert_eq!(items.len(), 1);
                assert_eq!((&*items[0].kind, &*items[0].name), ("module", "extra"));
            }
            other => panic!("not asked: {other:?}"),
        }
        assert!(matches!(
            misfit(content("fingerprint")),
            SaveFit::Refused(_)
        ));
    }

    #[test]
    fn load_modes_parse_from_the_frontend_words() {
        assert_eq!(LoadMode::parse(""), Some(LoadMode::Exact));
        assert_eq!(LoadMode::parse("exact"), Some(LoadMode::Exact));
        assert_eq!(LoadMode::parse("forward"), Some(LoadMode::BringForward));
        assert_eq!(LoadMode::parse("own"), Some(LoadMode::OwnContent));
        assert_eq!(LoadMode::parse("mods"), None);
        assert_eq!(
            content_words("k1-modded", Some(&"c".repeat(64))),
            format!("k1-modded, mod set {}", "c".repeat(16))
        );
    }

    /// The save and load screens read and write the active game's folder: the saves of the
    /// profile they name, KotOR II's under `k2` (ADR-0064), and a KotOR II profile is refused
    /// while KotOR II is off.
    #[test]
    fn saves_follow_the_active_games_folder_and_kotor_ii_is_refused_while_off() {
        let temp = tempfile::tempdir().expect("temp");
        let lab = temp.path().display();
        let on = temp.path().join("on.toml");
        std::fs::write(
            &on,
            format!(
                "lab_root = '{lab}'
content_profile = \"k1-patched\"

[k2]
enabled = true
"
            ),
        )
        .expect("config");
        let k1 = configuration(Some(&on), temp.path(), "").expect("k1");
        let k2 = configuration(Some(&on), temp.path(), "k2-patched").expect("k2");
        assert_eq!(k1.game, cotoroid_resources::GameId::K1);
        assert_eq!(k2.game, cotoroid_resources::GameId::K2);
        assert!(k1.cotoroid_saves.ends_with("private/saves/cotoroid/k1"));
        assert!(k2.cotoroid_saves.ends_with("private/saves/cotoroid/k2"));
        let off = temp.path().join("off.toml");
        std::fs::write(
            &off,
            format!(
                "lab_root = '{lab}'
content_profile = \"k1-patched\"
"
            ),
        )
        .expect("config");
        let refused = configuration(Some(&off), temp.path(), "k2-patched").unwrap_err();
        assert!(refused.0.contains("not enabled"), "{refused}");
    }
}
