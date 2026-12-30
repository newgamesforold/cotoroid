// SPDX-License-Identifier: GPL-3.0-or-later
//! Where models and textures come from: an asset cache (ADR-0004), or the
//! game's own files as they are needed (ADR-0072).
//!
//! A frontend chooses once, with [`use_live_assets`], before it opens a
//! profile. After that everything here names assets by a path either way, and
//! [`read`] has their bytes. Without that call all of them are files of the
//! cache, as the Godot frontend needs them.

use std::collections::BTreeMap;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use cotoroid_assets::AssetError;
use cotoroid_assets::convert::Progress;
use cotoroid_assets::live::{self, LiveAssets};
use cotoroid_resources::{
    ContentProfile, ProfileId, ResolvedConfig, ResourceManager, StackOptions,
};

use crate::session::{SessionError, profile_cache_index};

/// So many contents stay known. The menu, the game and one that is just being
/// left can each have their own; more only come from mods applied meanwhile.
const KEPT: usize = 8;

static IS_LIVE: AtomicBool = AtomicBool::new(false);

/// What was opened, the latest last.
static OPEN: Mutex<Vec<Arc<LiveAssets>>> = Mutex::new(Vec::new());

/// Make models and textures from the game's own files from here on (`true`),
/// or read them from the asset cache (`false`, as in the beginning).
pub fn use_live_assets(yes: bool) {
    IS_LIVE.store(yes, Ordering::SeqCst);
}

/// Whether models and textures are made from the game's own files.
#[must_use]
pub fn are_live() -> bool {
    IS_LIVE.load(Ordering::SeqCst)
}

/// The folder and the models of a profile's assets: of its asset cache, or
/// those that can be made from `manager`.
///
/// # Errors
///
/// As [`profile_cache_index`], or the content cannot be listed.
pub fn open(
    config: &ResolvedConfig,
    content: &ContentProfile,
    manager: &ResourceManager,
) -> Result<(PathBuf, BTreeMap<String, PathBuf>), SessionError> {
    if !are_live() {
        return profile_cache_index(&config.cache_root, content);
    }
    let assets = live_assets(config, content, manager)
        .map_err(|e| SessionError(format!("the models of the {} profile: {e}", content.id)))?;
    Ok((assets.folder().to_owned(), assets.models().clone()))
}

fn live_assets(
    config: &ResolvedConfig,
    content: &ContentProfile,
    manager: &ResourceManager,
) -> Result<Arc<LiveAssets>, AssetError> {
    let quality = StackOptions::default().texture_quality;
    let manifests = Some(config.manifest_root.as_path());
    let print = cotoroid_assets::cache::fingerprint(content, quality, manifests)?;
    let folder = live::folder(&config.cache_root, &print);
    let known = |open: &mut Vec<Arc<LiveAssets>>| {
        let at = open.iter().position(|own| own.folder() == folder)?;
        let own = open.remove(at);
        open.push(Arc::clone(&own));
        Some(own)
    };
    if let Some(own) = known(&mut lock()) {
        return Ok(own);
    }
    // Without the module of a game, as an asset cache is.
    let mut stack = manager.share_layers();
    stack
        .set_module_by_name(None)
        .map_err(|e| AssetError::Resource(e.to_string()))?;
    let own = LiveAssets::open(stack, &config.cache_root, &print)?;
    let mut open = lock();
    // Someone else may have been quicker.
    if let Some(own) = known(&mut open) {
        return Ok(own);
    }
    let own = Arc::new(own);
    open.push(Arc::clone(&own));
    let too_many = open.len().saturating_sub(KEPT);
    open.drain(..too_many);
    Ok(own)
}

/// Prepare the live assets of profile `id`: its large textures are encoded,
/// and what other content of the profile needed is removed. Returns what to
/// tell the player, and the line on what encoded the textures if any was.
///
/// # Errors
///
/// The profile cannot be opened; [`AssetError::Cancelled`] after a cancel.
pub fn prepare(
    config: &ResolvedConfig,
    id: ProfileId,
    progress: &Progress,
) -> Result<(String, Option<String>), AssetError> {
    let content = config.profile(id);
    let (manager, _) = ResourceManager::open_profile(&content, StackOptions::default())
        .map_err(|e| AssetError::Resource(e.to_string()))?;
    let assets = live_assets(config, &content, &manager)?;
    let done = assets.prepare(progress)?;
    live::remove_superseded(&config.cache_root, id.as_str(), assets.folder());
    let mut notes = vec![format!(
        "{} models, {} large textures ({} converted now); {} failed.",
        assets.models().len(),
        done.large,
        done.encoded,
        done.failed
    )];
    // Caches of the Godot frontend stay. Only the shared store is tidied.
    notes.extend(crate::mods_ctl::release_superseded(
        &config.cache_root,
        &[],
        "",
        progress,
    ));
    Ok((notes.join(" "), done.encoder_report()))
}

/// Whether the assets of a profile whose content can be named without reading
/// the install, that of a mod set, are prepared.
pub(crate) fn is_mod_set_prepared(cache_root: &Path, content: &ContentProfile) -> bool {
    let quality = StackOptions::default().texture_quality;
    cotoroid_assets::cache::fingerprint(content, quality, None)
        .is_ok_and(|print| live::is_prepared(&live::folder(cache_root, &print)))
}

/// The bytes of a model or a texture.
///
/// # Errors
///
/// There is no such file or asset, or it cannot be read.
pub fn read(path: &Path) -> io::Result<Vec<u8>> {
    let path = &plain(path);
    match live_with(path) {
        Some(assets) => assets.read(path),
        None => std::fs::read(path),
    }
}

/// The path that stands for the clips of a staged scene for a body or a head,
/// among live assets. `None` in an asset cache, whose index has them.
/// Reading it is [`io::ErrorKind::NotFound`] for a head that needs none of its
/// own.
#[must_use]
pub fn stunt_file(folder: &Path, body: &str, stunt: &str) -> Option<PathBuf> {
    live_with(folder)?.stunt_file(body, stunt)
}

/// The live assets that `path` belongs to.
pub(crate) fn live_with(path: &Path) -> Option<Arc<LiveAssets>> {
    let open = lock();
    let found = open.iter().find(|own| path.starts_with(own.folder()));
    found.cloned()
}

fn lock() -> std::sync::MutexGuard<'static, Vec<Arc<LiveAssets>>> {
    OPEN.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A model names its textures as `../textures/<name>`. This is the path
/// without the way back.
fn plain(path: &Path) -> PathBuf {
    let mut plain = PathBuf::new();
    for part in path.components() {
        if part == Component::ParentDir {
            plain.pop();
        } else {
            plain.push(part);
        }
    }
    plain
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_texture_has_one_path_whoever_names_it() {
        let by_model = Path::new("cache/models").join("../textures/wall.dds");
        assert_eq!(plain(&by_model), Path::new("cache/textures/wall.dds"));
        let by_scene = Path::new("cache/stunts/v1").join("../../textures/wall.dds");
        assert_eq!(plain(&by_scene), Path::new("cache/textures/wall.dds"));
    }

    #[test]
    fn without_live_assets_a_path_is_a_file() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("models")).unwrap();
        std::fs::write(dir.path().join("wall.dds"), b"wall").unwrap();
        assert_eq!(
            read(&dir.path().join("models/../wall.dds")).unwrap(),
            b"wall"
        );
        assert!(read(&dir.path().join("models/door.glb")).is_err());
        assert_eq!(stunt_file(dir.path(), "body", "scene"), None);
    }

    /// Lips read a head by themselves, and no file is there for one (ADR-0071).
    /// Local only: skips without a `config/local.paths.toml` naming an install.
    #[test]
    fn the_mouth_of_a_head_is_found_without_an_asset_cache() {
        for (id, name) in [
            (ProfileId::K1Patched, "p_carthh"),
            (ProfileId::K2Patched, "p_attonh"),
        ] {
            let here = Path::new(env!("CARGO_MANIFEST_DIR"));
            let Some(install_root) = cotoroid_resources::developer_install(here, id) else {
                eprintln!("SKIPPED: {id}: no install in config/local.paths.toml");
                continue;
            };
            if cotoroid_resources::find_path_ci(&install_root, "chitin.key").is_none() {
                eprintln!("SKIPPED: {id}: no game there");
                continue;
            }
            let content = ContentProfile {
                id,
                install_root,
                language: "en".into(),
                k1cp_version: None,
                k1cp_hotfix: None,
                mod_set: None,
            };
            let stack = StackOptions::default();
            let quality = stack.texture_quality;
            let (manager, _) = ResourceManager::open_profile(&content, stack).expect("opens");
            let print =
                cotoroid_assets::cache::fingerprint(&content, quality, None).expect("known");
            let cache = tempfile::tempdir().expect("a folder");
            let own = LiveAssets::open(manager, cache.path(), &print).expect("live assets");
            let file = own.models()[name].clone();
            lock().push(Arc::new(own));
            assert!(!file.exists());
            assert!(crate::speech::head(&file).is_some(), "{id}: {name}");
        }
    }
}
