// SPDX-License-Identifier: GPL-3.0-or-later

//! Engine-free module loading for the frontend: configuration, resource
//! stack, core load and the asset cache index (ADR-0004, ADR-0010).
//!
//! [`open_profile_module`] reads `config/local.paths.toml` through
//! `cotoroid-resources` (searched upward from a start directory, as the CLI
//! does, unless a file is given), opens the profile's resource stack, makes
//! the module current and loads it into the core. [`open_dir_module`] loads a
//! module whose resources are loose files in one directory (synthetic test
//! content). Both then read the asset cache: `LATEST`, then
//! `<fingerprint>/index.json`, whose `models.<resref>.file` gives each GLB.
//! Missing content or a missing cache is an error value, never a panic.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::combat_fx::CombatFx;
use crate::dark_looks::DarkLooks;
use crate::gait_speeds::GaitSpeeds;
use crate::game_files;
use crate::held_item_clips::HeldItemClips;
use cotoroid_core::{
    LoadOptions, LoadedModule, ManagerModuleSource, PlayerSpec, TalkTable, World,
    load_module_with_player, load_module_with_scripts,
};
use cotoroid_resources::{
    CliOverrides, ContentProfile, DirectoryProvider, ProviderKind, ResRef, ResourceManager,
    SharedProvider, StackOptions, find_config_file, home_from_env, installed_config_file,
    load_config_file, main_checkout, process_env, resolve_in,
};

/// See [`AudioResources::template_face`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TemplateFace {
    /// The name's talk-table reference, if it has one.
    pub name_strref: Option<u32>,
    /// The name's first embedded text, if it has one.
    pub name_text: Option<String>,
    /// The portrait's texture resref (`portraits.2da` `baseresref`).
    pub portrait: Option<String>,
    /// The template's alignment (`GoodEvil`), if it has one.
    pub good_evil: Option<i32>,
}

/// Resource stack retained for lazy frontend audio resolution after loading.
#[derive(Debug)]
pub struct AudioResources {
    pub manager: ResourceManager,
    pub loose: bool,
    /// The tables of the dark-side faces and portraits, read at first use.
    pub dark_looks: std::sync::OnceLock<DarkLooks>,
}

impl AudioResources {
    /// The profile's dark-side faces and portraits.
    pub fn dark_looks(&self) -> &DarkLooks {
        self.dark_looks.get_or_init(|| {
            let table = |name: &str| {
                let bytes = self
                    .read(name, cotoroid_resources::ResourceType::TwoDa)
                    .ok()??;
                cotoroid_formats::twoda::TwoDa::parse(&bytes).ok()
            };
            DarkLooks::from_tables(
                table("appearance").as_ref(),
                table("heads").as_ref(),
                table("portraits").as_ref(),
            )
        })
    }

    /// Resolve one audio resref using the normal resource precedence, as the
    /// first of the [`cotoroid_resources::ResourceType::AUDIO`] types it has.
    pub fn resolve(&self, resref: &str) -> Result<Option<(String, Vec<u8>)>, SessionError> {
        let name = ResRef::new(resref).map_err(|e| err("audio resref", e))?;
        let mut found = None;
        for restype in cotoroid_resources::ResourceType::AUDIO {
            if let Some(resource) = self
                .manager
                .resolve(&cotoroid_resources::ResourceKey::new(name, restype))
                .map_err(|e| err("resolving audio", e))?
            {
                found = Some((resource.provider.to_string(), resource.bytes));
                break;
            }
        }
        Ok(found)
    }

    /// Resolve a resource of `restype` using the normal resource precedence
    /// (the menu reads `.gui` and `.2da` files this way).
    pub fn read(
        &self,
        resref: &str,
        restype: cotoroid_resources::ResourceType,
    ) -> Result<Option<Vec<u8>>, SessionError> {
        let name = ResRef::new(resref).map_err(|e| err("resource resref", e))?;
        Ok(self
            .manager
            .resolve(&cotoroid_resources::ResourceKey::new(name, restype))
            .map_err(|e| err("resolving resource", e))?
            .map(|r| r.bytes))
    }

    /// The cached PNG of the GUI texture `resref` (an item icon), converted on
    /// first use into `<cache_dir>/icons` ([`cotoroid_assets::convert::convert_icon`]).
    /// `None` when the stack has no such texture.
    pub fn icon_file(&self, cache_dir: &Path, resref: &str) -> Option<PathBuf> {
        cotoroid_assets::convert::convert_icon(&self.manager, cache_dir, resref)
            .ok()
            .flatten()
    }

    /// The cached PNG of the flipbook texture `resref` and how to play it
    /// ([`cotoroid_assets::convert::convert_flipbook`]). `None` when the stack
    /// has no such texture, it is not a flipbook or it cannot be read.
    pub fn flipbook_file(
        &self,
        cache_dir: &Path,
        resref: &str,
    ) -> Option<(PathBuf, cotoroid_assets::texture::Flipbook)> {
        cotoroid_assets::convert::convert_flipbook(&self.manager, cache_dir, resref)
            .ok()
            .flatten()
    }

    /// What a screen shows for a creature template it lists by resref: its
    /// `FirstName` and the portrait its `PortraitId` names in `portraits.2da`.
    /// `None` when the stack has no such template or it cannot be read.
    #[must_use]
    pub fn template_face(&self, resref: &str) -> Option<TemplateFace> {
        let bytes = self
            .read(resref, cotoroid_resources::ResourceType::Utc)
            .ok()??;
        let gff = cotoroid_formats::gff::Gff::parse(&bytes).ok()?;
        let name = gff.root.get_locstring("FirstName");
        let portrait = gff
            .root
            .get("PortraitId")
            .and_then(cotoroid_formats::gff::Value::as_integer)
            .and_then(|row| usize::try_from(row).ok())
            .and_then(|row| {
                let table = self
                    .read("portraits", cotoroid_resources::ResourceType::TwoDa)
                    .ok()??;
                let table = cotoroid_formats::twoda::TwoDa::parse(&table).ok()?;
                table.cell_by_name(row, "baseresref").map(str::to_owned)
            });
        Some(TemplateFace {
            name_strref: name.and_then(|n| n.strref),
            name_text: name
                .and_then(|n| n.substrings.first())
                .map(|s| s.text.trim().to_owned())
                .filter(|t| !t.is_empty()),
            portrait,
            good_evil: gff
                .root
                .get_integer("GoodEvil")
                .and_then(|v| i32::try_from(v).ok()),
        })
    }

    /// The portrait of a creature with no template to ask (the player): the
    /// first `portraits.2da` row that lists its `appearance`.
    #[must_use]
    pub fn portrait_of_appearance(&self, appearance: i32, player: bool) -> Option<String> {
        let table = self
            .read("portraits", cotoroid_resources::ResourceType::TwoDa)
            .ok()??;
        let table = cotoroid_formats::twoda::TwoDa::parse(&table).ok()?;
        portrait_row_of(&table, appearance, player)
    }

    /// What a creature template wears on its body: its `Appearance_Type` and,
    /// from its `Equip_ItemList` entry for the body slot, the item's base item
    /// and texture variation. `None` when the stack has no such template or it
    /// cannot be read.
    #[must_use]
    pub fn template_body(&self, resref: &str) -> Option<(i32, Option<(i32, u8)>)> {
        use cotoroid_formats::gff::Gff;
        use cotoroid_resources::ResourceType;
        let bytes = self.read(resref, ResourceType::Utc).ok()??;
        let gff = Gff::parse(&bytes).ok()?;
        let appearance = i32::try_from(gff.root.get_integer("Appearance_Type")?).ok()?;
        let body_flag = 1u32 << cotoroid_core::items::slots::BODY;
        let armour = gff
            .root
            .get_list("Equip_ItemList")
            .and_then(|list| list.iter().find(|e| e.id == body_flag))
            .and_then(|entry| entry.get_resref("EquippedRes"))
            .and_then(|item| self.read(item.as_str(), ResourceType::Uti).ok()?)
            .and_then(|b| Gff::parse(&b).ok())
            .and_then(|g| {
                let base = i32::try_from(g.root.get_integer("BaseItem")?).ok()?;
                let variation = g
                    .root
                    .get_integer("TextureVar")
                    .and_then(|v| u8::try_from(v).ok())
                    .unwrap_or(1);
                Some((base, variation))
            });
        Some((appearance, armour))
    }

    /// Resolve one lip resref using the normal resource precedence.
    pub fn resolve_lip(&mut self, resref: &str) -> Result<Option<(String, Vec<u8>)>, SessionError> {
        let name = ResRef::new(resref).map_err(|e| err("lip resref", e))?;
        let resource = self
            .manager
            .resolve(&cotoroid_resources::ResourceKey::new(
                name,
                cotoroid_resources::ResourceType::Lip,
            ))
            .map_err(|e| err("resolving lip", e))?;
        Ok(resource.map(|r| (r.provider.to_string(), r.bytes)))
    }

    /// Update the module layer after a core module transition.
    pub fn set_module(&mut self, module: &str) -> Result<(), SessionError> {
        if self.loose {
            return Ok(());
        }
        let name = ResRef::new(module).map_err(|e| err("module name", e))?;
        self.manager
            .set_module_by_name(Some(&name))
            .map_err(|e| err("setting audio module", e))?;
        Ok(())
    }
}

/// The `baseresref` of the first row whose three appearance columns hold
/// `appearance`. A player takes only rows offered to the player (`forpc`).
fn portrait_row_of(
    table: &cotoroid_formats::twoda::TwoDa,
    appearance: i32,
    player: bool,
) -> Option<String> {
    let number = |row: usize, column: &str| {
        table
            .cell_by_name(row, column)
            .and_then(|v| v.trim().parse::<i32>().ok())
    };
    (0..table.row_count())
        .filter(|row| !player || number(*row, "forpc").is_some_and(|v| v != 0))
        .filter(|row| {
            ["appearancenumber", "appearance_s", "appearance_l"]
                .iter()
                .any(|column| number(*row, column) == Some(appearance))
        })
        .find_map(|row| {
            table
                .cell_by_name(row, "baseresref")
                .map(str::trim)
                .filter(|v| !v.is_empty() && *v != "****")
                .map(str::to_ascii_lowercase)
        })
}

/// A loaded module, ready for a [`crate::stepper::Stepper`].
#[derive(Debug)]
pub struct ModuleSession {
    /// Profile and run origin retained by subsequent quicksaves.
    pub save_info: cotoroid_core::world_save::SaveInfo,
    /// (ADR-0067) The run and the save a loaded game came from; empty for a
    /// new game.
    pub origin: crate::session_save::SaveOrigin,
    /// The world at tick 0.
    pub world: World,
    /// The asset cache directory (the fingerprint directory).
    pub cache_dir: PathBuf,
    /// Absolute GLB path per model resref, from the cache index.
    pub models: BTreeMap<String, PathBuf>,
    /// Run-header notes about the default player (`SheetReport::header_notes`):
    /// printed after the player-spec line, as `cotoroid-cli module run` does.
    pub notes: Vec<String>,
    /// Frontend resource stack used to resolve audio only when a cue arrives.
    pub audio: AudioResources,
    /// Cache for lazy audio conversion.
    pub audio_cache: cotoroid_assets::audio::AudioCache,
    /// The natural walk and run speeds per appearance row, read once from the
    /// profile (empty when the tables are not in the stack).
    pub gait_speeds: GaitSpeeds,
    /// The animations that hide the held items, read once from the profile
    /// (empty when the table is not in the stack).
    pub held_item_clips: HeldItemClips,
    /// The projectile and sound content of combat, read once from the profile
    /// (empty when the tables are not in the stack).
    pub combat_fx: CombatFx,
    /// The rows of `credits.2da` for the ending screen (empty when the table
    /// is not in the stack).
    pub credits: crate::credits::CreditRows,
    /// (ADR-0031 amendment 26) What the frontend tells the player about the
    /// content a restored save runs on: what was brought forward, or that
    /// it runs on the save's own content (mods off for this game). Empty for
    /// an exact restore and for a new game.
    pub content_note: String,
    /// (ADR-0031 amendment 34) The kept modules an exact load left for
    /// later, and what building them needs (`kept_loader.rs`).
    pub kept: Option<DeferredSession>,
}

/// What a [`crate::kept_loader::KeptLoader`] needs to build the kept
/// modules a load left for later.
#[derive(Debug)]
pub struct DeferredSession {
    /// The kept modules and the saved manifest.
    pub deferred: cotoroid_core::world_save::DeferredKept,
    /// A stack over the profile's providers, for the build thread alone.
    pub manager: ResourceManager,
    /// The profile's name.
    pub profile: String,
    /// The run's talk table.
    pub talk: Option<Arc<cotoroid_core::dialogue::TalkTable>>,
    /// The save as the load named it (a listed file name or a bare name):
    /// what the frontend checks again when the build fails, to offer
    /// bringing it forward.
    pub file: String,
}

/// Why a module could not be opened. The text is meant for the user.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct SessionError(pub String);

fn err(context: &str, e: impl std::fmt::Display) -> SessionError {
    SessionError(format!("{context}: {e}"))
}

/// A JSON value that is either the wanted type or ignored (the old reader skipped
/// entries of the wrong type instead of failing the whole index).
#[derive(Debug)]
enum Lenient<T> {
    Value(T),
    Other,
}

impl<'de, T: serde::Deserialize<'de>> serde::Deserialize<'de> for Lenient<T> {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(serde::Deserialize)]
        #[serde(untagged)]
        enum Either<T> {
            Value(T),
            Other(serde::de::IgnoredAny),
        }
        Ok(match Either::<T>::deserialize(d)? {
            Either::Value(v) => Self::Value(v),
            Either::Other(_) => Self::Other,
        })
    }
}

impl<T> Lenient<T> {
    fn into_option(self) -> Option<T> {
        match self {
            Self::Value(v) => Some(v),
            Self::Other => None,
        }
    }
}

#[derive(Debug, Default, serde::Deserialize)]
struct RawModel {
    #[serde(default)]
    file: Option<Lenient<String>>,
}

#[derive(Debug, Default, serde::Deserialize)]
struct RawStunt {
    #[serde(default)]
    file: Option<Lenient<String>>,
    #[serde(default)]
    body: Option<Lenient<String>>,
    #[serde(default)]
    stunt: Option<Lenient<String>>,
}

#[derive(Debug, Default, serde::Deserialize)]
struct RawTexture {
    #[serde(default)]
    files: Option<Lenient<Vec<Lenient<String>>>>,
    #[serde(default)]
    alpha_test: Option<Lenient<f64>>,
}

#[derive(Debug, Default, serde::Deserialize)]
struct RawIndex {
    #[serde(default)]
    models: Option<BTreeMap<String, RawModel>>,
    #[serde(default)]
    stunts: Option<BTreeMap<String, RawStunt>>,
    #[serde(default)]
    textures: Option<BTreeMap<String, RawTexture>>,
}

/// One stunt entry of the cache index.
#[derive(Debug, PartialEq, Eq)]
struct StuntRow {
    file: String,
    body: Option<String>,
    stunt: Option<String>,
}

/// The fields of an asset cache `index.json` the adapter reads, typed (the file is
/// 14-16 MB; parsing it into a generic value on every texture lookup was the cost).
/// Paths are relative to the fingerprint directory.
#[derive(Debug, Default, PartialEq)]
pub struct CacheIndex {
    /// Model resref to GLB file.
    models: BTreeMap<String, String>,
    /// Stunt key to its row.
    stunts: BTreeMap<String, StuntRow>,
    /// Texture resref to (first file, alpha-test threshold).
    textures: BTreeMap<String, (Option<String>, Option<f64>)>,
}

impl CacheIndex {
    /// Parses `index.json` bytes.
    ///
    /// # Errors
    ///
    /// Malformed JSON or a table that is not an object.
    pub fn parse(bytes: &[u8]) -> Result<Self, serde_json::Error> {
        let raw: RawIndex = serde_json::from_slice(bytes)?;
        let models = raw
            .models
            .unwrap_or_default()
            .into_iter()
            .filter_map(|(k, m)| Some((k, m.file?.into_option()?)))
            .collect();
        let stunts = raw
            .stunts
            .unwrap_or_default()
            .into_iter()
            .filter_map(|(k, s)| {
                let file = s.file?.into_option()?;
                Some((
                    k,
                    StuntRow {
                        file,
                        body: s.body.and_then(Lenient::into_option),
                        stunt: s.stunt.and_then(Lenient::into_option),
                    },
                ))
            })
            .collect();
        let textures = raw
            .textures
            .unwrap_or_default()
            .into_iter()
            .map(|(k, t)| {
                let first = t
                    .files
                    .and_then(Lenient::into_option)
                    .and_then(|f| f.into_iter().next())
                    .and_then(Lenient::into_option);
                (k, (first, t.alpha_test.and_then(Lenient::into_option)))
            })
            .collect();
        Ok(Self {
            models,
            stunts,
            textures,
        })
    }
}

type IndexMemo = BTreeMap<PathBuf, (u64, Option<std::time::SystemTime>, Arc<CacheIndex>)>;

/// The parsed index at `index_path`, memoised process-wide by (path, length,
/// modified time): a changed file is read again. Errors are not memoised.
fn cached_index(index_path: &Path) -> Result<Arc<CacheIndex>, SessionError> {
    static MEMO: std::sync::Mutex<IndexMemo> = std::sync::Mutex::new(BTreeMap::new());
    let meta = std::fs::metadata(index_path)
        .map_err(|e| err(&format!("cannot read {}", index_path.display()), e))?;
    let stamp = (meta.len(), meta.modified().ok());
    if let Ok(memo) = MEMO.lock()
        && let Some((len, mtime, idx)) = memo.get(index_path)
        && (*len, *mtime) == stamp
    {
        return Ok(Arc::clone(idx));
    }
    let bytes = std::fs::read(index_path)
        .map_err(|e| err(&format!("cannot read {}", index_path.display()), e))?;
    let parsed = Arc::new(
        CacheIndex::parse(&bytes)
            .map_err(|e| err(&format!("malformed {}", index_path.display()), e))?,
    );
    if let Ok(mut memo) = MEMO.lock() {
        memo.insert(
            index_path.to_path_buf(),
            (stamp.0, stamp.1, Arc::clone(&parsed)),
        );
    }
    Ok(parsed)
}

/// Reads the model table of an asset cache. `cache` is either a profile's
/// `assets` directory holding `LATEST`, or a fingerprint directory holding
/// `index.json` directly. Returns the fingerprint directory and the models.
/// The parsed index is memoised per file (path, length, modified time).
///
/// # Errors
///
/// No `LATEST`/`index.json`, unreadable or malformed JSON.
pub fn read_cache_index(
    cache: &Path,
) -> Result<(PathBuf, BTreeMap<String, PathBuf>), SessionError> {
    let dir = if cache.join("index.json").is_file() {
        cache.to_path_buf()
    } else {
        let latest = cache.join("LATEST");
        let fingerprint = std::fs::read_to_string(&latest).map_err(|e| {
            err(
                &format!(
                    "no asset cache at {} (run `cotoroid-cli assets build --module <name>` first)",
                    cache.display()
                ),
                e,
            )
        })?;
        cache.join(fingerprint.trim())
    };
    let index = cached_index(&dir.join("index.json"))?;
    let mut models = BTreeMap::new();
    for (name, file) in &index.models {
        models.insert(name.clone(), dir.join(file));
    }
    for (key, row) in &index.stunts {
        let path = dir.join(&row.file);
        if let (Some(body), Some(stunt)) = (&row.body, &row.stunt) {
            models.insert(format!("stunt:{body}:{stunt}"), path.clone());
        }
        models.insert(format!("stunt:{key}"), path);
    }
    Ok((dir, models))
}

/// The absolute path of the cached PNG of texture `resref` (lower-cased), from
/// the `textures` table of the cache index in fingerprint directory `dir`
/// (`index.json`, entry `files[0]`). `None` when the index, the entry or the
/// file is missing. In a folder of live assets, the path that stands for the
/// texture ([`crate::game_files`]).
#[must_use]
pub fn texture_file(dir: &Path, resref: &str) -> Option<PathBuf> {
    if let Some(live) = game_files::live_with(dir) {
        return live.texture_file(resref);
    }
    let index = cached_index(&dir.join("index.json")).ok()?;
    let (file, _) = index.textures.get(&resref.to_ascii_lowercase())?;
    let path = dir.join(file.as_ref()?);
    path.is_file().then_some(path)
}

/// The `alpha_test` threshold the asset cache recorded for texture `resref` (the TPC
/// header's, 0..1): where the original cuts a texture's pixels below it instead of
/// blending them. `None` when the index has no such texture or no threshold.
pub fn texture_alpha_test(dir: &Path, resref: &str) -> Option<f64> {
    if let Some(live) = game_files::live_with(dir) {
        return live.texture_alpha_test(resref);
    }
    let index = cached_index(&dir.join("index.json")).ok()?;
    index.textures.get(&resref.to_ascii_lowercase())?.1
}

/// Loads `module` with the default load options for `player` (ADR-0019): the
/// one place the adapter loads a core world, so the CLI's `module run` and the
/// frontend build the same world from the same spec.
///
/// # Errors
///
/// The core refuses the module or the spec (an unknown class label, too many
/// classes), as text.
pub fn load_with_player(
    manager: &ResourceManager,
    module: &str,
    seed: u64,
    player: &PlayerSpec,
) -> Result<LoadedModule, SessionError> {
    load_module_with_player(manager, module, seed, &LoadOptions::default(), player)
        .map_err(|e| err(&format!("loading `{module}`"), e))
}

/// [`load_with_player`] that also loads the content scripts named in `extra`
/// (`cotoroid-cli module run --load-script`; test-only, so a run can reach a
/// script the chain of events would reach later).
///
/// # Errors
///
/// As [`load_with_player`].
pub fn load_with_scripts(
    manager: &ResourceManager,
    module: &str,
    seed: u64,
    player: &PlayerSpec,
    extra: &[String],
) -> Result<LoadedModule, SessionError> {
    load_module_with_scripts(
        manager,
        module,
        seed,
        &LoadOptions::default(),
        player,
        extra,
    )
    .map_err(|e| err(&format!("loading `{module}`"), e))
}

/// The player spec the frontend's text options describe (the `--pc-*`
/// options of `cotoroid-cli module run`, parsed by the same
/// [`PlayerSpec::from_text_args`]). An empty or blank text is an option not
/// given; blank class entries are ignored.
///
/// # Errors
///
/// A malformed option, with the reason, as text.
pub fn player_spec_from_options(
    classes: &[String],
    gender: &str,
    appearance: &str,
    abilities: &str,
) -> Result<PlayerSpec, SessionError> {
    fn given(t: &str) -> Option<&str> {
        (!t.trim().is_empty()).then_some(t)
    }
    let classes: Vec<&str> = classes
        .iter()
        .map(String::as_str)
        .filter(|t| !t.trim().is_empty())
        .collect();
    PlayerSpec::from_text_args(&classes, given(gender), given(appearance), given(abilities))
        .map_err(|e| {
            let mut text = e.to_string();
            let mut cause = std::error::Error::source(&e);
            while let Some(c) = cause {
                text.push_str(": ");
                text.push_str(&c.to_string());
                cause = std::error::Error::source(c);
            }
            SessionError(text)
        })
}

/// Attaches `<dir>/dialog.tlk` to `world` when the file exists (the CLI does
/// the same with the install root, so the hashes stay equal: line timing
/// without voice-over reads talk-table text lengths). Called right after the
/// load and before the first step. A missing file attaches nothing.
///
/// # Errors
///
/// The file exists but cannot be read or is not a talk table.
fn attach_talk_table_from(world: &mut World, dir: &Path) -> Result<(), SessionError> {
    let Some(path) = cotoroid_resources::find_path_ci(dir, "dialog.tlk").filter(|p| p.is_file())
    else {
        return Ok(());
    };
    let bytes =
        std::fs::read(&path).map_err(|e| err(&format!("cannot read {}", path.display()), e))?;
    let table =
        TalkTable::parse(bytes).map_err(|e| err(&format!("malformed {}", path.display()), e))?;
    world.attach_talk_table(Arc::new(table));
    Ok(())
}

/// Attaches the profile's `dialog.tlk` to `world`, read through the
/// profile's one talk-table accessor, which sees the `k1-modded` overlay
/// (ADR-0054 decision 8). A profile without one attaches nothing.
///
/// # Errors
///
/// The table cannot be read or is not a talk table.
fn attach_profile_talk_table(
    world: &mut World,
    content: &ContentProfile,
) -> Result<(), SessionError> {
    if let Some(table) = profile_talk_table(content)? {
        world.attach_talk_table(table);
    }
    Ok(())
}

/// The profile's talk table (overlay-aware), `None` when it has none.
///
/// # Errors
///
/// The table cannot be read or is not a talk table.
pub fn profile_talk_table(
    content: &ContentProfile,
) -> Result<Option<Arc<TalkTable>>, SessionError> {
    let Some(bytes) = content
        .talk_table_bytes()
        .map_err(|e| err(&format!("cannot read the {} talk table", content.id), e))?
    else {
        return Ok(None);
    };
    let table = TalkTable::parse(bytes)
        .map_err(|e| err(&format!("malformed {} talk table", content.id), e))?;
    Ok(Some(Arc::new(table)))
}

/// The asset cache of a profile: `<cache_root>/<profile>/assets/LATEST` for
/// k1-vanilla and k1-patched, and for `k1-modded` the directory of the applied mod set
/// (ADR-0004 section 25), so a stale set's cache is never shown.
///
/// # Errors
///
/// As [`read_cache_index`]; a `k1-modded` profile with no applied set.
pub fn profile_cache_index(
    cache_root: &Path,
    content: &ContentProfile,
) -> Result<(PathBuf, BTreeMap<String, PathBuf>), SessionError> {
    let quality = StackOptions::default().texture_quality;
    match cotoroid_assets::cache::mod_set_cache_dir(cache_root, content, quality)
        .map_err(|e| err("the modded asset cache", e))?
    {
        Some(dir) => read_cache_index(&dir),
        None => read_cache_index(&cache_root.join(content.id.to_string()).join("assets")),
    }
}

/// Whether base profile `id` has a finished asset cache under `cache_root`.
/// The index is written when a build ends, so a build that was never started,
/// was cancelled or crashed has none. Only looks at the files. Live assets
/// need none ([`crate::game_files`]).
pub fn has_base_cache(cache_root: &Path, id: cotoroid_resources::ProfileId) -> bool {
    if game_files::are_live() {
        return true;
    }
    let assets = cache_root.join(id.to_string()).join("assets");
    std::fs::read_to_string(assets.join("LATEST"))
        .is_ok_and(|f| assets.join(f.trim()).join("index.json").is_file())
}

/// Applies the Force and skill options of the player (`--pc-power`,
/// `--pc-force-points`, `--pc-skill` of `cotoroid-cli module run`) to a
/// spec, as the CLI does, so the same options give the same run header and
/// the same hash.
///
/// # Errors
///
/// A value that is not a number (or `ROW:RANKS`), with the option named.
pub fn with_force_and_skills(
    spec: PlayerSpec,
    powers: &[String],
    points: &str,
    skills: &[String],
) -> Result<PlayerSpec, SessionError> {
    let bad = |what: &str, text: &str| SessionError(format!("bad {what} `{text}`"));
    let mut rows = Vec::new();
    for p in powers.iter().filter(|p| !p.trim().is_empty()) {
        rows.push(p.trim().parse::<i32>().map_err(|_| bad("--pc-power", p))?);
    }
    let points = match points.trim() {
        "" => 0,
        t => t.parse::<i32>().map_err(|_| bad("--pc-force-points", t))?,
    };
    let mut spec = spec.with_force(rows, points);
    for s in skills.iter().filter(|s| !s.trim().is_empty()) {
        let parsed = s.split_once(':').and_then(|(r, n)| {
            Some((r.trim().parse::<i32>().ok()?, n.trim().parse::<i32>().ok()?))
        });
        spec.skills
            .push(parsed.ok_or_else(|| bad("--pc-skill", s))?);
    }
    Ok(spec)
}

/// Resolves the configuration: `config_file`, else the first
/// `config/local.paths.toml` found upward from `search_from`, with the
/// environment and `profile` (empty = the configured one) applied.
///
/// # Errors
///
/// An unreadable or invalid configuration file, as text.
pub fn resolve_config(
    config_file: Option<&Path>,
    search_from: &Path,
    profile: &str,
) -> Result<cotoroid_resources::ResolvedConfig, SessionError> {
    let env = process_env();
    let file_path = match config_file {
        Some(p) => Some(p.to_path_buf()),
        None => find_config_file(search_from).or_else(|| installed_config_file(&env)),
    };
    let file = match &file_path {
        Some(p) => load_config_file(p).map_err(|e| err(&format!("config {}", p.display()), e))?,
        None => None,
    };
    let cli = CliOverrides {
        content_profile: (!profile.is_empty()).then(|| profile.to_owned()),
        ..CliOverrides::default()
    };
    resolve_in(
        file.as_ref(),
        &env,
        home_from_env(&env).as_deref(),
        &cli,
        main_checkout(search_from).as_deref(),
    )
    .map_err(|e| err("configuration", e))
}

/// A content profile opened without a module (the main menu, before any
/// module is loaded): its resource stack with no module layer, and its asset
/// cache index.
#[derive(Debug)]
pub struct ProfileSession {
    /// The profile id (`k1-vanilla`, `k1-patched` or `k1-modded`).
    pub profile: String,
    /// The asset cache directory (the fingerprint directory).
    pub cache_dir: PathBuf,
    /// Absolute GLB path per model resref, from the cache index.
    pub models: BTreeMap<String, PathBuf>,
    /// Resource stack for lazy GUI and audio reads.
    pub audio: AudioResources,
    /// Cache for lazy audio conversion.
    pub audio_cache: cotoroid_assets::audio::AudioCache,
}

/// Opens content `profile` (empty = the configured one) without loading a
/// module: configuration as [`open_profile_module`], the resource stack with
/// no module layer, and the profile's asset cache index.
///
/// # Errors
///
/// Configuration, resource stack or cache errors, as text.
pub fn open_profile_only(
    config_file: Option<&Path>,
    search_from: &Path,
    profile: &str,
) -> Result<ProfileSession, SessionError> {
    let config = resolve_config(config_file, search_from, profile)?;
    let content = config.active_profile();
    let (manager, _) = ResourceManager::open_profile(&content, StackOptions::default())
        .map_err(|e| err(&format!("cannot open the {} profile", content.id), e))?;
    let (cache_dir, models) = game_files::open(&config, &content, &manager)?;
    Ok(ProfileSession {
        profile: content.id.to_string(),
        cache_dir,
        models,
        audio: AudioResources {
            manager,
            loose: false,
            dark_looks: std::sync::OnceLock::new(),
        },
        audio_cache: cotoroid_assets::audio::AudioCache::new(
            config.cache_root,
            content.id.to_string(),
        ),
    })
}

/// Opens `module` from content `profile` (`k1-vanilla`, `k1-patched` or `k1-modded`; empty = the
/// configured one), using `config_file` or the first `config/local.paths.toml`
/// found upward from `search_from`. `extra_scripts` are content scripts to
/// load besides the module's own (test-only; usually empty).
///
/// # Errors
///
/// Configuration, resource stack, load or cache errors, as text.
pub fn open_profile_module(
    config_file: Option<&Path>,
    search_from: &Path,
    profile: &str,
    module: &str,
    seed: u64,
    player: &PlayerSpec,
    extra_scripts: &[String],
) -> Result<ModuleSession, SessionError> {
    let config = resolve_config(config_file, search_from, profile)?;
    let content = config.active_profile();
    let (mut manager, _) = ResourceManager::open_profile(&content, StackOptions::default())
        .map_err(|e| err(&format!("cannot open the {} profile", content.id), e))?;
    let name = ResRef::new(module).map_err(|e| err(&format!("module name `{module}`"), e))?;
    manager
        .set_module_by_name(Some(&name))
        .map_err(|e| err(&format!("module `{module}`"), e))?;
    let mut loaded = load_with_scripts(&manager, module, seed, player, extra_scripts)?;
    attach_profile_talk_table(&mut loaded.world, &content)?;
    let gait_speeds = GaitSpeeds::from_manager(&manager);
    let held_item_clips = HeldItemClips::from_manager(&manager);
    let combat_fx = CombatFx::from_manager(&manager);
    let credits = crate::credits::CreditRows::from_manager(&manager);
    // The world can enter other modules through the same profile (ADR-0023),
    // as `cotoroid-cli module run` does, so a transition is the same run.
    // The audio stack shares the profile's providers (read-only, `Arc`): one open per load.
    let mut audio_manager = manager.share_layers();
    loaded
        .world
        .attach_module_source(Arc::new(ManagerModuleSource::new(
            manager,
            LoadOptions::default(),
        )));
    audio_manager
        .set_module_by_name(Some(&name))
        .map_err(|e| err("setting audio module", e))?;
    let (cache_dir, models) = game_files::open(&config, &content, &audio_manager)?;
    let notes = loaded.report.sheets.header_notes();
    Ok(ModuleSession {
        save_info: cotoroid_core::world_save::SaveInfo {
            profile: content.id.to_string(),
            origin: cotoroid_core::world_save::RunOrigin::content(Some(&player.header())),
            driver: None,
            mod_set: content.mod_set_fingerprint(),
        },
        origin: crate::session_save::SaveOrigin::default(),
        world: loaded.world,
        cache_dir,
        models,
        notes,
        audio: AudioResources {
            manager: audio_manager,
            loose: false,
            dark_looks: std::sync::OnceLock::new(),
        },
        audio_cache: cotoroid_assets::audio::AudioCache::new(
            config.cache_root,
            content.id.to_string(),
        ),
        gait_speeds,
        held_item_clips,
        combat_fx,
        credits,
        content_note: String::new(),
        kept: None,
    })
}

/// Opens `module` from loose files in `content_dir` (one directory, used as
/// the Override layer) with the asset cache at `cache` (see
/// [`read_cache_index`]).
///
/// # Errors
///
/// Unreadable directory, load or cache errors, as text.
pub fn open_dir_module(
    content_dir: &Path,
    cache: &Path,
    module: &str,
    seed: u64,
    player: &PlayerSpec,
) -> Result<ModuleSession, SessionError> {
    let provider = DirectoryProvider::scan("content", ProviderKind::Override, content_dir, false)
        .map_err(|e| err(&format!("content directory {}", content_dir.display()), e))?;
    let mut layers: BTreeMap<ProviderKind, Vec<SharedProvider>> = BTreeMap::new();
    layers.insert(ProviderKind::Override, vec![Arc::new(provider)]);
    let manager = ResourceManager::from_layers(layers).map_err(|e| err("resource stack", e))?;
    let mut loaded = load_with_player(&manager, module, seed, player)?;
    attach_talk_table_from(&mut loaded.world, content_dir)?;
    let gait_speeds = GaitSpeeds::from_manager(&manager);
    let held_item_clips = HeldItemClips::from_manager(&manager);
    let combat_fx = CombatFx::from_manager(&manager);
    let credits = crate::credits::CreditRows::from_manager(&manager);
    let (cache_dir, models) = read_cache_index(cache)?;
    let notes = loaded.report.sheets.header_notes();
    let provider = DirectoryProvider::scan("content", ProviderKind::Override, content_dir, false)
        .map_err(|e| err(&format!("content directory {}", content_dir.display()), e))?;
    let mut audio_layers: BTreeMap<ProviderKind, Vec<SharedProvider>> = BTreeMap::new();
    audio_layers.insert(ProviderKind::Override, vec![Arc::new(provider)]);
    let audio_manager =
        ResourceManager::from_layers(audio_layers).map_err(|e| err("audio resource stack", e))?;
    Ok(ModuleSession {
        save_info: cotoroid_core::world_save::SaveInfo {
            profile: "synthetic".into(),
            origin: cotoroid_core::world_save::RunOrigin::tool("synthetic"),
            driver: None,
            mod_set: None,
        },
        origin: crate::session_save::SaveOrigin::default(),
        world: loaded.world,
        cache_dir,
        models,
        notes,
        audio: AudioResources {
            manager: audio_manager,
            loose: true,
            dark_looks: std::sync::OnceLock::new(),
        },
        audio_cache: cotoroid_assets::audio::AudioCache::new(
            cache.to_path_buf(),
            "synthetic".to_owned(),
        ),
        gait_speeds,
        held_item_clips,
        combat_fx,
        credits,
        content_note: String::new(),
        kept: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stepper::{Stepper, StepperConfig};
    use cotoroid_core::synthetic::{SYNTHETIC_MODULE, module_files};

    const DT: f64 = 1.0 / 60.0;
    const TICKS: usize = 240;

    #[test]
    fn a_portrait_is_found_by_any_of_its_appearances() {
        let mut table = cotoroid_formats::twoda::TwoDa::new(strings(&[
            "baseresref",
            "forpc",
            "appearancenumber",
            "appearance_s",
            "appearance_l",
        ]));
        for row in [
            ["PO_Other", "0", "7", "****", "****"],
            ["po_pc", "1", "7", "8", "9"],
            ["****", "1", "10", "****", "****"],
        ] {
            table.push_row(row.map(|c| Some(c.to_owned())).to_vec());
        }
        assert_eq!(
            portrait_row_of(&table, 7, false).as_deref(),
            Some("po_other")
        );
        assert_eq!(portrait_row_of(&table, 7, true).as_deref(), Some("po_pc"));
        assert_eq!(portrait_row_of(&table, 9, true).as_deref(), Some("po_pc"));
        assert_eq!(portrait_row_of(&table, 8, false).as_deref(), Some("po_pc"));
        assert_eq!(portrait_row_of(&table, 10, true), None);
        assert_eq!(portrait_row_of(&table, 99, false), None);
    }

    fn strings(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| (*s).to_owned()).collect()
    }

    /// The synthetic module as loose files plus an empty model index.
    fn write_synthetic(dir: &Path) -> (PathBuf, PathBuf) {
        let content = dir.join("content");
        let cache = dir.join("cache");
        std::fs::create_dir_all(&content).unwrap();
        std::fs::create_dir_all(&cache).unwrap();
        for (name, bytes) in module_files() {
            std::fs::write(content.join(name), bytes).unwrap();
        }
        std::fs::write(cache.join("index.json"), br#"{"models":{}}"#).unwrap();
        (content, cache)
    }

    fn hash_of(world: World) -> String {
        let mut s = Stepper::with_world(
            world,
            StepperConfig {
                record: true,
                ..StepperConfig::new(0)
            },
        );
        for _ in 0..TICKS {
            s.advance(DT);
        }
        s.determinism_hash().unwrap().unwrap()
    }

    #[test]
    fn texture_file_reads_the_index_and_is_empty_when_absent() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(texture_file(dir.path(), "logo"), None);
        std::fs::create_dir_all(dir.path().join("textures")).unwrap();
        std::fs::write(dir.path().join("textures/logo.png"), b"x").unwrap();
        std::fs::write(
            dir.path().join("index.json"),
            br#"{"textures":{"logo":{"files":["textures/logo.png"]},"gone":{"files":["textures/gone.png"]},"bad":{}}}"#,
        )
        .unwrap();
        let found = texture_file(dir.path(), "LOGO").unwrap();
        assert_eq!(found, dir.path().join("textures/logo.png"));
        assert_eq!(texture_file(dir.path(), "gone"), None);
        assert_eq!(texture_alpha_test(dir.path(), "logo"), None);
        std::fs::write(
            dir.path().join("index.json"),
            br#"{"textures":{"logo":{"files":["textures/logo.png"],"alpha_test":0.25}}}"#,
        )
        .unwrap();
        assert_eq!(texture_alpha_test(dir.path(), "Logo"), Some(0.25));
        assert_eq!(texture_alpha_test(dir.path(), "none"), None);
        assert_eq!(texture_file(dir.path(), "bad"), None);
        assert_eq!(texture_file(dir.path(), "missing"), None);
    }

    const SYNTH_INDEX: &str = r#"{"models":{"a":{"file":"models/a.glb"},"b":{"file":7},"c":{}},
        "stunts":{"k1":{"file":"stunts/k1.glb","body":"p_bastila","stunt":"ste_1"},"k2":{"file":"stunts/k2.glb"},"k3":{"body":"x"}},
        "textures":{"t1":{"files":["textures/t1.png","textures/t1b.png"],"alpha_test":0.5},"t2":{"files":[3]},"t3":{"alpha_test":"x"}}}"#;

    /// The old `Value`-based reader, kept to pin the typed one to it.
    fn old_models(json: &serde_json::Value, dir: &Path) -> BTreeMap<String, PathBuf> {
        let mut models = BTreeMap::new();
        for (name, entry) in json["models"].as_object().unwrap() {
            if let Some(file) = entry.get("file").and_then(serde_json::Value::as_str) {
                models.insert(name.clone(), dir.join(file));
            }
        }
        for (key, entry) in json["stunts"].as_object().unwrap() {
            if let Some(file) = entry.get("file").and_then(serde_json::Value::as_str) {
                let path = dir.join(file);
                if let (Some(body), Some(stunt)) = (
                    entry.get("body").and_then(serde_json::Value::as_str),
                    entry.get("stunt").and_then(serde_json::Value::as_str),
                ) {
                    models.insert(format!("stunt:{body}:{stunt}"), path.clone());
                }
                models.insert(format!("stunt:{key}"), path);
            }
        }
        models
    }

    #[test]
    fn typed_index_matches_the_value_reader() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("index.json"), SYNTH_INDEX).unwrap();
        let (found, models) = read_cache_index(dir.path()).unwrap();
        assert_eq!(found, dir.path());
        let json: serde_json::Value = serde_json::from_str(SYNTH_INDEX).unwrap();
        assert_eq!(models, old_models(&json, dir.path()));
        assert_eq!(models.len(), 4);
        assert_eq!(texture_alpha_test(dir.path(), "T1"), Some(0.5));
        assert_eq!(texture_alpha_test(dir.path(), "t3"), None);
        std::fs::create_dir_all(dir.path().join("textures")).unwrap();
        std::fs::write(dir.path().join("textures/t1.png"), b"x").unwrap();
        assert_eq!(
            texture_file(dir.path(), "t1"),
            Some(dir.path().join("textures/t1.png"))
        );
        assert_eq!(texture_file(dir.path(), "t2"), None);
    }

    #[test]
    fn index_is_memoised_and_reread_when_the_file_changes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("index.json");
        std::fs::write(&path, br#"{"models":{}}"#).unwrap();
        let a = cached_index(&path).unwrap();
        let b = cached_index(&path).unwrap();
        assert!(Arc::ptr_eq(&a, &b));
        std::fs::write(&path, br#"{"models":{"m":{"file":"m.glb"}}}"#).unwrap();
        let c = cached_index(&path).unwrap();
        assert!(!Arc::ptr_eq(&a, &c));
        assert_eq!(c.models.len(), 1);
    }

    #[test]
    fn malformed_index_is_an_error_not_a_panic() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("index.json"), b"{\"models\": [1,").unwrap();
        let e = read_cache_index(dir.path()).unwrap_err();
        assert!(e.0.contains("malformed"), "{e}");
        std::fs::write(dir.path().join("index.json"), br#"{"models":5}"#).unwrap();
        assert!(read_cache_index(dir.path()).is_err());
        assert_eq!(texture_file(dir.path(), "x"), None);
    }

    #[test]
    fn missing_cache_and_content_are_errors_not_panics() {
        let dir = std::env::temp_dir().join("cotoroid-session-test-missing");
        let e = read_cache_index(&dir.join("nope")).unwrap_err();
        assert!(e.0.contains("assets build"), "{e}");
        let e =
            open_dir_module(&dir.join("nope"), &dir, "m", 0, &PlayerSpec::default()).unwrap_err();
        assert!(e.0.contains("content directory"), "{e}");
    }

    #[test]
    fn no_options_is_the_default_spec_and_blank_options_are_not_given() {
        assert_eq!(
            player_spec_from_options(&[], "", "", "").unwrap(),
            PlayerSpec::default()
        );
        assert_eq!(
            player_spec_from_options(&strings(&["", "  "]), " ", "\t", " ").unwrap(),
            PlayerSpec::default()
        );
    }

    #[test]
    fn options_give_the_spec_the_cli_flags_give() {
        let spec = player_spec_from_options(
            &strings(&["soldier:2", "scout:1"]),
            "female",
            "1",
            "12,16,12,14,12,10",
        )
        .unwrap();
        assert_eq!(
            spec,
            PlayerSpec::from_args(
                &["soldier:2", "scout:1"],
                Some("female"),
                Some(1),
                Some("12,16,12,14,12,10"),
            )
            .unwrap()
        );
        assert_eq!(
            spec.header_line(),
            format!("run header: player spec {}", spec.header())
        );
    }

    #[test]
    fn bad_options_are_errors_with_the_reason() {
        let class = |c: &str| player_spec_from_options(&strings(&[c]), "", "", "").unwrap_err();
        assert!(
            class("a:0").0.starts_with("bad --pc-class `a:0`: "),
            "{}",
            class("a:0")
        );
        let e = player_spec_from_options(&[], "x", "", "").unwrap_err();
        assert!(e.0.starts_with("bad --pc-gender `x`: "), "{e}");
        let e = player_spec_from_options(&[], "", "x", "").unwrap_err();
        assert!(e.0.starts_with("bad --pc-appearance `x`: "), "{e}");
        let e = player_spec_from_options(&[], "", "", "1,2,3").unwrap_err();
        assert_eq!(e.0, "--pc-abilities takes six numbers, got 3");
    }

    #[test]
    fn the_same_spec_gives_the_same_world_and_hash_as_the_core_loader() {
        let dir = tempfile::tempdir().unwrap();
        let (content, cache) = write_synthetic(dir.path());
        let spec = player_spec_from_options(
            &strings(&["1:2", "0:1"]),
            "female",
            "3",
            "12,16,12,14,12,10",
        )
        .unwrap();

        let via_adapter = open_dir_module(&content, &cache, SYNTHETIC_MODULE, 7, &spec).unwrap();

        let manager = cotoroid_core::synthetic::manager().unwrap();
        let direct = load_module_with_player(
            &manager,
            SYNTHETIC_MODULE,
            7,
            &LoadOptions::default(),
            &spec,
        )
        .unwrap();

        let sheet = |w: &World| w.sheet(w.player().unwrap()).unwrap().clone();
        let adapter_sheet = sheet(&via_adapter.world);
        assert_eq!(adapter_sheet, sheet(&direct.world));
        assert_eq!(adapter_sheet.gender, 1);
        assert_eq!(adapter_sheet.appearance, 3);
        assert_eq!(adapter_sheet.abilities.to_array(), [12, 16, 12, 14, 12, 10]);
        assert_eq!(adapter_sheet.classes.len(), 2);

        assert_eq!(hash_of(via_adapter.world), hash_of(direct.world));
    }

    #[test]
    fn a_template_gives_its_name_reference_and_no_portrait_without_the_field() {
        let resources = AudioResources {
            manager: cotoroid_core::synthetic::manager().unwrap(),
            loose: false,
            dark_looks: std::sync::OnceLock::new(),
        };
        let face = resources.template_face("syn_c").unwrap();
        assert_eq!(face.name_strref, Some(3));
        assert_eq!(face.name_text, None);
        assert_eq!(face.portrait, None);
        assert_eq!(resources.template_face("no_such"), None);
        assert_eq!(resources.template_body("syn_c"), Some((0, None)));
        assert_eq!(resources.template_body("no_such"), None);
    }

    #[test]
    fn a_sound_is_found_as_wav_then_bmu_then_mp3() {
        use cotoroid_resources::{LayerStackBuilder, MemoryProvider, ProviderKind};
        // The layer above holds the types that are looked up later.
        let mut above = MemoryProvider::new("above", ProviderKind::Override);
        let mut below = MemoryProvider::new("below", ProviderKind::Stream);
        for (provider, names) in [
            (&mut above, ["only.mp3", "music.mp3", "all.mp3", "all.bmu"]),
            (
                &mut below,
                ["music.bmu", "all.wav", "other.wav", "else.ncs"],
            ),
        ] {
            for name in names {
                let key = cotoroid_resources::ResourceKey::parse(name).unwrap();
                provider.push(key, name.as_bytes());
            }
        }
        let mut stack = LayerStackBuilder::new();
        stack.add(std::sync::Arc::new(above));
        stack.add(std::sync::Arc::new(below));
        let audio = AudioResources {
            manager: stack.build().unwrap(),
            loose: false,
            dark_looks: std::sync::OnceLock::new(),
        };
        let found = |name: &str| {
            let (_, bytes) = audio.resolve(name).unwrap()?;
            Some(String::from_utf8(bytes).unwrap())
        };
        assert_eq!(found("only").as_deref(), Some("only.mp3"));
        assert_eq!(found("music").as_deref(), Some("music.bmu"));
        assert_eq!(found("all").as_deref(), Some("all.wav"));
        assert_eq!(found("OTHER").as_deref(), Some("other.wav"));
        assert_eq!(found("else"), None);
    }

    #[test]
    fn the_default_spec_gives_the_unchanged_default_run() {
        let dir = tempfile::tempdir().unwrap();
        let (content, cache) = write_synthetic(dir.path());
        let adapter = open_dir_module(
            &content,
            &cache,
            SYNTHETIC_MODULE,
            7,
            &PlayerSpec::default(),
        )
        .unwrap();
        // The synthetic content has no portraits.2da: the header notes say so.
        assert!(adapter.notes.iter().any(|n| n.contains("portraits.2da")));
        let manager = cotoroid_core::synthetic::manager().unwrap();
        let plain = cotoroid_core::load_module(&manager, SYNTHETIC_MODULE, 7).unwrap();
        assert_eq!(hash_of(adapter.world), hash_of(plain.world));
    }

    #[test]
    fn an_unresolvable_class_is_a_load_error_not_a_fallback() {
        let dir = tempfile::tempdir().unwrap();
        let (content, cache) = write_synthetic(dir.path());
        // The synthetic content has no classes.2da: a label cannot resolve.
        let spec = player_spec_from_options(&strings(&["nosuchclass"]), "", "", "").unwrap();
        let e = open_dir_module(&content, &cache, SYNTHETIC_MODULE, 0, &spec).unwrap_err();
        assert!(e.0.contains("nosuchclass"), "{e}");
        // Four distinct rows exceed the limit of two.
        let spec = player_spec_from_options(&strings(&["0", "1", "2", "9"]), "", "", "").unwrap();
        let e = open_dir_module(&content, &cache, SYNTHETIC_MODULE, 0, &spec).unwrap_err();
        assert!(e.0.contains("at most 2"), "{e}");
    }

    #[test]
    fn audio_resources_resolve_lip() {
        let dir = tempfile::tempdir().unwrap();
        let (content, cache) = write_synthetic(dir.path());
        let mut session = open_dir_module(
            &content,
            &cache,
            SYNTHETIC_MODULE,
            0,
            &PlayerSpec::default(),
        )
        .unwrap();

        // Non-existent lip resref returns None
        assert_eq!(session.audio.resolve_lip("nonexistent").unwrap(), None);

        // Invalid resref syntax (empty or >16 bytes) returns error
        assert!(session.audio.resolve_lip("").is_err());
        assert!(
            session
                .audio
                .resolve_lip("name_exceeds_sixteen_chars")
                .is_err()
        );
    }
}
