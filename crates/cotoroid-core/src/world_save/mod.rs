// SPDX-License-Identifier: GPL-3.0-or-later

//! Cotoroid saves (ADR-0031): the world written to a Cotoroid save file and
//! restored from one.
//!
//! * **What is saved.** The whole [`World`], by its serde derive: every
//!   field of the world and of every part of it is saved unless it carries
//!   `#[serde(skip)]`, so state another part adds is saved by deriving serde
//!   on it, and a field whose type does not derive it does not compile. The
//!   kept modules of earlier transitions are worlds inside the world and are
//!   saved the same way.
//! * **What is not.** Six content handles, which the restore takes from the
//!   profile again ([`content`]): the script engine (the `nwscript.nss`
//!   registry, the bound handlers and the loaded programs, by name and
//!   digest), the conversations (by name and digest), the item templates (by
//!   name and digest), the rules tables (by digest), the talk table (by digest) and the module
//!   source. The per-step buffers (`World::out`, `ScriptState::frames`, the
//!   members in flight) are empty between steps. The counters marked
//!   `#[serde(skip)]` before this ADR (party and presentation counters) are
//!   not saved and restart at zero.
//! * **The invariant** (`tests`): a world saved at tick N and restored gives,
//!   for the same commands, the same events and snapshot at every tick after
//!   N as the world that was never saved. The restore checks itself: the
//!   restored world's snapshot hash is the header's, and the restored world
//!   encodes to the very payload it was read from.
//! * **Other content** (amendment 26, [`forward`]): a save whose content
//!   differs is refused by the exact restore and can be brought forward onto
//!   the profile's content ([`restore_world_with`] in
//!   [`RestoreMode::BringForward`]), unless saved state points into what
//!   changed.
//!
//! The file layout and the payload encoding are `cotoroid_save::native`.

pub mod content;
pub mod debug;
pub mod dice_serde;
pub mod forward;
pub mod import;
mod manifest_serde;
pub mod migrate;
pub mod phases;
pub mod rng_serde;
pub mod run;
mod validate;

#[cfg(test)]
mod tests;

use std::sync::Arc;

use cotoroid_protocol::PROTOCOL_VERSION;
use cotoroid_resources::ResourceManager;
pub use cotoroid_save::native::RunOrigin;
use cotoroid_save::native::{NativeHeader, NativeSave, SavedCharacter, SavedClass, csb};
use serde::{Deserialize, Serialize};

use crate::dialogue::TalkTable;
use crate::replay::determinism_hash;
use crate::script::ScriptEngine;
use crate::script::shared_tables;
use crate::transition::ModuleSource;
use crate::world::World;

pub(crate) use content::Conversations;
pub use content::{ContentManifest, WorldContent};
pub use forward::{BroughtForward, Change, ContentChange, RestoreMode, UnsafeItem};
pub use migrate::{MIGRATION_FLOOR, Migrated, Migrations, SAVE_SCHEMA_VERSION};
pub use phases::{NoPhases, RestorePhases};
pub use run::{DriverState, PromptRecord};

/// The engine a deserialised script state holds until the restore rebuilds
/// it ([`ScriptEngine::detached`]).
pub(crate) fn detached_engine() -> Arc<ScriptEngine> {
    Arc::new(ScriptEngine::detached())
}

/// The payload of a Cotoroid save (CSB-encoded), as written.
#[derive(Debug, Serialize)]
struct BodyRef<'a> {
    #[serde(serialize_with = "manifest_serde::serialize_ref")]
    content: &'a ContentManifest,
    /// (ADR-0031 amendment 33) Every distinct animation table of the save's
    /// worlds, once; written ahead of the world, whose maps index into it.
    #[serde(serialize_with = "shared_tables::write_pool")]
    animations: &'a [Arc<crate::script::animation::ModelAnimations>],
    world: &'a World,
    driver: Option<&'a DriverState>,
    /// (ADR-0059) The debug section.
    debug: &'a debug::DebugSection,
}

/// The payload of a Cotoroid save, as read.
#[derive(Debug, Deserialize)]
struct Body {
    #[serde(deserialize_with = "manifest_serde::deserialize")]
    content: ContentManifest,
    /// Installs the animation pool for the world read next.
    #[serde(deserialize_with = "shared_tables::read_pool")]
    #[expect(dead_code, reason = "read for its effect: it installs the pool")]
    animations: (),
    world: World,
    driver: Option<DriverState>,
    /// (ADR-0059) The debug section.
    debug: debug::DebugSection,
}

/// Encodes a save body: the animation pool of `world` and the worlds kept
/// in it, then the world indexing into it.
fn encode_body(
    content: &ContentManifest,
    world: &World,
    driver: Option<&DriverState>,
    debug: &debug::DebugSection,
) -> Result<Vec<u8>, csb::CsbError> {
    let animations = shared_tables::collect(world);
    shared_tables::with_write_pool(&animations, || {
        csb::to_vec(&BodyRef {
            content,
            animations: &animations,
            world,
            driver,
            debug,
        })
    })
}

/// A save file's bytes with its debug section left out (ADR-0059): what
/// two saves of one state share, whatever their run histories and capture
/// levels. Tests compare saves with it. Bytes that do not parse are
/// returned as they are.
#[doc(hidden)]
#[must_use]
pub fn without_debug(save: &[u8]) -> Vec<u8> {
    let Ok(parsed) = NativeSave::parse(save) else {
        return save.to_vec();
    };
    let Ok(mut tree) = csb::to_value(&parsed.payload) else {
        return save.to_vec();
    };
    tree.remove_field("debug");
    let Ok(payload) = csb::from_value(&tree) else {
        return save.to_vec();
    };
    let mut header = parsed.header.clone();
    header.payload_bytes = 0;
    header.payload_sha256 = String::new();
    NativeSave::new(header, payload)
        .to_bytes()
        .unwrap_or_else(|_| save.to_vec())
}

/// Decodes a save body (the animation pool is this thread's while it does).
fn decode_body(payload: &[u8]) -> Result<Body, csb::CsbError> {
    shared_tables::with_read_pool(|| csb::from_slice(payload))
}

/// What a save records besides the world.
#[derive(Debug, Clone, Default)]
pub struct SaveInfo {
    /// The content profile the world runs on (`k1-patched`, `k2-patched`,
    /// …, a tool's name for synthetic content).
    pub profile: String,
    /// How the run began (ADR-0031 amendment 48).
    pub origin: RunOrigin,
    /// A headless driver's state (the CLI's reply plan), if any.
    pub driver: Option<DriverState>,
    /// The applied mod-set fingerprint, for a modded profile (ADR-0054
    /// decision 10); written to the header only when present.
    pub mod_set: Option<String>,
}

/// True when a save made on profile `saved` may be loaded on `current`.
///
/// The fixed profiles must match exactly (a `k1-patched` save is refused on
/// `k1-vanilla`). `k1-modded` is vanilla plus a mod set, so a save made on it, or
/// loaded on it, is only a difference of mod set: it loads with a warning
/// ([`save_difference`]) and the content check of the restore still
/// refuses one whose scripts, conversations or tables differ (ADR-0054
/// decision 10). The same holds for `k2-modded` within KotOR II. A save is
/// never loaded on another game's profile (ADR-0064); an unknown profile
/// name (a tool's) matches only itself.
#[must_use]
pub fn profiles_compatible(saved: &str, current: &str) -> bool {
    use cotoroid_resources::ProfileId;
    if saved == current {
        return true;
    }
    match (ProfileId::parse(saved), ProfileId::parse(current)) {
        (Some(s), Some(c)) => s.game() == c.game() && (s.is_modded() || c.is_modded()),
        _ => false,
    }
}

/// The warning for a save made on another profile or mod set than the run's
/// (ADR-0054 decision 10); `None` when they are the same. Never a refusal
/// by itself.
#[must_use]
pub fn save_difference(
    header: &NativeHeader,
    profile: &str,
    mod_set: Option<&str>,
) -> Option<String> {
    let short = |fp: Option<&str>| {
        fp.map_or_else(
            || "no mod set".to_owned(),
            |f| format!("mod set {}", f.get(..16).unwrap_or(f)),
        )
    };
    if header.profile != profile {
        return Some(format!(
            "the save was made on the `{}` profile ({}); this run uses `{profile}` ({})",
            header.profile,
            short(header.mod_set.as_deref()),
            short(mod_set)
        ));
    }
    if header.mod_set.as_deref() != mod_set {
        return Some(format!(
            "the save was made with {}; this run uses {}",
            short(header.mod_set.as_deref()),
            short(mod_set)
        ));
    }
    None
}

/// Why a world could not be saved.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum SaveError {
    /// Called in the middle of a step (a script is running or events are
    /// pending): a save is made between ticks.
    #[error("a world is saved between ticks, not during one ({0})")]
    MidStep(&'static str),
    /// A real minigame session is open, or its module is armed to open one: a
    /// run is not saved (ADR-0049 decision 8).
    #[error("a minigame is in progress and is not saved; save from before it began")]
    MinigameInProgress,
    /// (ADR-0031 amendment 34) Kept modules still wait for the content the
    /// restore left for later: the caller puts it in, then saves.
    #[error(
        "the modules visited earlier are still being read in after the load; save again in a moment"
    )]
    KeptContentPending,
    /// A part of the world could not be encoded.
    #[error("the world could not be encoded: {0}")]
    Encode(String),
    /// The snapshot could not be hashed.
    #[error("the snapshot could not be hashed: {0}")]
    Hash(String),
    /// The file could not be written.
    #[error("{0}")]
    File(String),
}

/// Why a save could not be restored. Every variant has a stable
/// [`code`](RestoreError::code); messages name resources and counts, never
/// content.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum RestoreError {
    /// The file is not a readable Cotoroid save.
    #[error("{0}")]
    File(String),
    /// A save schema version this build does not migrate (ADR-0055,
    /// ADR-0068): older than [`MIGRATION_FLOOR`], or newer than the build.
    #[error(
        "the save has save schema version {found}; this build writes version {supported} and migrates saves from version {floor} on",
        floor = MIGRATION_FLOOR
    )]
    Schema {
        /// The save's.
        found: u32,
        /// This build's.
        supported: u32,
    },
    /// The save is of the other game than the run's content (ADR-0064).
    #[error("the save is of {saved}; this run is of {current}")]
    Game {
        /// The save's game (`k1` or `k2`).
        saved: &'static str,
        /// The run's.
        current: &'static str,
    },
    /// Made on another content profile.
    #[error("the save was made on the `{saved}` profile; this run uses `{current}`")]
    Profile {
        /// The save's.
        saved: String,
        /// The run's.
        current: String,
    },
    /// The payload does not decode into this build's world.
    #[error("the payload does not decode into this build's world: {0}")]
    Decode(String),
    /// The profile's content differs from the content the save was made
    /// with (ADR-0031 decision 3): a script, conversation, item template or
    /// table changed, is missing, or the talk table differs.
    #[error("the content differs from the save's ({what} `{name}`): {detail}")]
    Content {
        /// What kind of resource.
        what: &'static str,
        /// Its name.
        name: String,
        /// How it differs.
        detail: String,
    },
    /// The payload decodes, but describes a world no run can produce (a
    /// walkmesh index out of range, a tick no run reaches): refused before
    /// anything is rebuilt or run. The message names the part, never content.
    #[error("the payload describes an impossible world: {0}")]
    Invalid(String),
    /// The restored world does not reproduce the save (its snapshot hash or
    /// its encoding differs): a bug, never expected.
    #[error("the restored world does not reproduce the save: {0}")]
    Mismatch(String),
    /// (ADR-0031 amendment 26) Bringing the save forward is unsafe: saved
    /// state points into content that changed. Every such item is listed.
    #[error(
        "the save cannot be brought forward onto this content: {}",
        forward::unsafe_text(.0)
    )]
    Unsafe(Vec<UnsafeItem>),
    /// (ADR-0055) A migration step refused the save, or a step is missing.
    #[error("the save could not be migrated from save schema {from}: {why}")]
    Migration {
        /// The schema version of the step that refused.
        from: u32,
        /// Why, in words (names fields, never content).
        why: String,
    },
    /// (ADR-0031 amendment 34) The caller stopped a build of kept modules
    /// before it was done ([`RestorePhases::stop`]).
    #[error("the build was stopped before it was done")]
    Stopped,
}

impl RestoreError {
    /// A short stable code.
    #[must_use]
    pub fn code(&self) -> String {
        match self {
            Self::File(_) => "file".into(),
            Self::Schema { found, .. } => format!("schema:{found}"),
            Self::Game { .. } => "game".into(),
            Self::Profile { .. } => "profile".into(),
            Self::Decode(_) => "decode".into(),
            Self::Invalid(_) => "invalid".into(),
            Self::Content { what, .. } => format!("content:{what}"),
            Self::Mismatch(_) => "mismatch".into(),
            Self::Unsafe(_) => "unsafe".into(),
            Self::Migration { from, .. } => format!("migration:{from}"),
            Self::Stopped => "stopped".into(),
        }
    }

    /// True when the save was refused only because the profile's content
    /// differs from the save's: a restore in [`RestoreMode::BringForward`]
    /// may take it (ADR-0031 amendment 26).
    #[must_use]
    pub const fn content_differs(&self) -> bool {
        matches!(self, Self::Content { .. })
    }
}

/// What a restore needs from the run: the profile's resources and the
/// handles a caller attaches after any load.
#[derive(Debug)]
pub struct RestoreContext<'a> {
    /// The profile's resource manager. The restore makes each saved world's
    /// module current while it reads that world's content, and leaves the
    /// current world's module current.
    pub manager: &'a mut ResourceManager,
    /// The profile's name (compared with the header's).
    pub profile: &'a str,
    /// The talk table, when the run has one (required when the save had one,
    /// and it must be the same table).
    pub talk: Option<Arc<TalkTable>>,
    /// Where the restored world enters other modules (ADR-0023).
    pub module_source: Option<Arc<dyn ModuleSource>>,
}

/// A restored world.
#[derive(Debug)]
pub struct Restored {
    /// The world, at the saved tick.
    pub world: World,
    /// The save's header. For a save brought forward, the header the run
    /// continues from: its `origin`, `content_fingerprint` and
    /// `snapshot_hash` are the brought-forward world's (amendment 26), so a
    /// later save or a replay never claims the saved run's identity.
    pub header: NativeHeader,
    /// The driver state the save carried.
    pub driver: Option<DriverState>,
    /// What the restore read from the profile.
    pub content: content::ReloadReport,
    /// (ADR-0059) What the restore read from the debug section.
    pub debug: debug::DebugReadReport,
    /// (ADR-0031 amendment 26) What was brought forward; `None` for an
    /// exact restore.
    pub brought_forward: Option<BroughtForward>,
    /// (ADR-0055) What was migrated; `None` for a save of this build's
    /// schema version. A migrated world is a new run: the header's schema,
    /// `origin`, `content_fingerprint` and `snapshot_hash` are the migrated
    /// world's.
    pub migrated: Option<Migrated>,
    /// (ADR-0031 amendment 34) The kept modules whose content
    /// [`restore_world_deferring`] left for later; `None` when every world
    /// has its content.
    pub deferred: Option<DeferredKept>,
}

/// The kept modules a restore left without their content (ADR-0031
/// amendment 34), and what [`attach_deferred`] needs to give it to them.
#[derive(Debug, Clone)]
pub struct DeferredKept {
    manifest: ContentManifest,
    kept: std::collections::BTreeMap<String, Arc<World>>,
}

impl DeferredKept {
    /// The kept modules (by name) as the restore left them: the worlds
    /// [`World::install_deferred_kept`] replaces.
    #[must_use]
    pub fn originals(&self) -> &std::collections::BTreeMap<String, Arc<World>> {
        &self.kept
    }

    /// Whether kept module `module` is one of them.
    #[must_use]
    pub fn has(&self, module: &str) -> bool {
        self.kept.contains_key(module)
    }
}

/// Why this build would refuse a save of schema version `schema` before
/// reading it, or `None` when it restores it (its own version, or one it
/// migrates).
#[must_use]
pub fn schema_refusal(schema: u32) -> Option<RestoreError> {
    Migrations::BUILD.plan(schema).err()
}

/// The determinism hash of a world's snapshot alone (no events): the
/// per-tick hash the invariant compares.
///
/// # Errors
///
/// When the snapshot does not encode (not expected).
pub fn snapshot_hash(world: &World) -> Result<String, crate::CoreError> {
    determinism_hash(&[], &world.snapshot())
}

fn mid_step(world: &World) -> Option<&'static str> {
    if !world.out.is_empty() {
        return Some("events pending");
    }
    if world
        .script
        .as_deref()
        .is_some_and(|s| !s.frames.is_empty())
    {
        return Some("a script is running");
    }
    if world.party.arriving.is_some() {
        return Some("party members in flight");
    }
    None
}

/// The main character for the header (ADR-0067): the one set aside while a
/// companion plays in their place, else the module's player character.
fn saved_character(world: &World) -> Option<SavedCharacter> {
    let aside = world.party.left_player.as_ref();
    let sheet = match aside.and_then(|c| c.entity.sheet.as_ref()) {
        Some(sheet) => sheet,
        None => world.sheet(world.module_view()?.player)?,
    };
    Some(SavedCharacter {
        name: sheet.name.as_ref().map(|n| n.full()).unwrap_or_default(),
        classes: sheet
            .classes
            .iter()
            .map(|c| SavedClass {
                class: c.class,
                level: c.level,
            })
            .collect(),
    })
}

/// The world as a Cotoroid save (not yet written): the header and the
/// encoded payload.
///
/// # Errors
///
/// [`SaveError`].
pub fn save_world(world: &World, info: &SaveInfo) -> Result<NativeSave, SaveError> {
    // (ADR-0031 amendment 34) A kept module without its content would save
    // a manifest that does not name it: the caller puts it in first.
    if world.has_deferred_content() {
        return Err(SaveError::KeptContentPending);
    }
    let mut worlds = vec![world];
    let mut stack: Vec<&World> = vec![world];
    while let Some(w) = stack.pop() {
        for kept in w.transit.kept.values() {
            worlds.push(kept);
            stack.push(kept);
        }
    }
    if world.minigame_play_pending() {
        return Err(SaveError::MinigameInProgress);
    }
    for w in &worlds {
        if let Some(why) = mid_step(w) {
            return Err(SaveError::MidStep(why));
        }
    }
    let content = ContentManifest::of(world)?;
    let section = debug::capture(world);
    let payload = encode_body(&content, world, info.driver.as_ref(), &section)
        .map_err(|e| SaveError::Encode(e.to_string()))?;
    let snapshot = snapshot_hash(world).map_err(|e| SaveError::Hash(e.to_string()))?;
    let view = world.module_view();
    let header = NativeHeader {
        format_version: 0,
        payload_encoding: String::new(),
        payload_compression: String::new(),
        schema_version: SAVE_SCHEMA_VERSION,
        protocol_version: PROTOCOL_VERSION,
        writer: format!("cotoroid-core {}", env!("CARGO_PKG_VERSION")),
        game: world.game,
        profile: info.profile.clone(),
        mod_set: info.mod_set.clone(),
        content_fingerprint: content.fingerprint(&info.profile),
        module: view.map(|v| v.module.clone()).unwrap_or_default(),
        area: view.map(|v| v.area.clone()).unwrap_or_default(),
        tick: world.tick().0,
        origin: info.origin.clone(),
        kept_modules: world.transit.kept.keys().cloned().collect(),
        snapshot_hash: snapshot,
        payload_bytes: 0,
        payload_sha256: String::new(),
        character: saved_character(world),
        parent: None,
        saved_at: None,
        play_seconds: None,
        thumbnail: None,
    };
    Ok(NativeSave::new(header, payload))
}

/// The header fields a frontend fills in when it writes a save (ADR-0031
/// amendment 48): the date, the play time and the thumbnail. The simulation
/// never reads them back.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HostStamp {
    /// Seconds since 1970-01-01 UTC when the save is written.
    pub unix_seconds: Option<u64>,
    /// The run's play time, in whole seconds.
    pub play_seconds: Option<u64>,
    /// A PNG thumbnail and its width and height.
    pub thumbnail: Option<(Vec<u8>, u32, u32)>,
}

impl HostStamp {
    /// Puts the stamp on `save`.
    ///
    /// # Errors
    ///
    /// A thumbnail the container refuses (not a PNG, too large).
    pub fn apply(self, save: &mut NativeSave) -> Result<(), SaveError> {
        save.header.saved_at = self.unix_seconds.map(cotoroid_save::native::rfc3339_utc);
        save.header.play_seconds = self.play_seconds;
        save.set_thumbnail(self.thumbnail)
            .map_err(|e| SaveError::File(format!("{}: {e}", e.code())))
    }
}

/// Writes the world to `path` as a Cotoroid save. Returns the header and
/// the file's size.
///
/// # Errors
///
/// [`SaveError`].
pub fn save_world_to(
    world: &World,
    info: &SaveInfo,
    path: &std::path::Path,
) -> Result<(NativeHeader, u64), SaveError> {
    let mut save = save_world(world, info)?;
    let bytes = save
        .write(path)
        .map_err(|e| SaveError::File(format!("{}: {e}", e.code())))?;
    Ok((save.header, bytes))
}

/// Restores a world from a parsed Cotoroid save (see the module docs).
///
/// # Errors
///
/// [`RestoreError`]: a protocol or profile mismatch, a payload that does not
/// decode, content that differs from the save's, or (never expected) a
/// restored world that does not reproduce the save.
pub fn restore_world(save: &NativeSave, ctx: RestoreContext<'_>) -> Result<Restored, RestoreError> {
    restore_world_with(save, ctx, RestoreMode::Exact)
}

/// Restores a world from a parsed Cotoroid save in `mode` (ADR-0031
/// amendment 26).
///
/// [`RestoreMode::Exact`] is [`restore_world`]. In
/// [`RestoreMode::BringForward`] a save whose content reads the same is
/// restored exactly as there, with every check; one whose content differs
/// takes the profile's version of what differs
/// ([`content::reattach`]), unless saved state points into it
/// ([`forward::unsafe_state`]). The restored world then holds the profile's
/// content, is a new run ([`BroughtForward::origin`]) and does not
/// reproduce the save's snapshot hash or payload, which are not checked.
///
/// # Errors
///
/// As [`restore_world`]; bringing forward, [`RestoreError::Unsafe`] with
/// every item that saved state points into, in place of
/// [`RestoreError::Content`].
pub fn restore_world_with(
    save: &NativeSave,
    ctx: RestoreContext<'_>,
    mode: RestoreMode,
) -> Result<Restored, RestoreError> {
    restore_world_migrating(save, ctx, mode, &Migrations::BUILD)
}

/// How `save` fits the content of `ctx`, for a caller that asks before a
/// load (ADR-0031 amendment 37): `Ok(None)` when it restores exactly,
/// `Ok(Some(report))` when it restores only brought forward. Both restores
/// are trials and dropped.
///
/// The exact restore is tried first. Bringing forward rescans every world
/// (amendment 36) and reports what the rescan adds, so a save the exact
/// load accepts could otherwise be reported as differing. A migration whose
/// content digests changed brings forward in either mode; its report stands.
///
/// # Errors
///
/// As [`restore_world_with`] in [`RestoreMode::BringForward`], when the exact
/// restore fails too.
pub fn fit_check(
    save: &NativeSave,
    ctx: RestoreContext<'_>,
) -> Result<Option<BroughtForward>, RestoreError> {
    fit_check_observed(save, ctx, &mut NoPhases, &mut NoPhases).map(|r| r.brought_forward)
}

/// [`fit_check`], telling `exact` where the exact trial is and `forward`
/// where the one brought forward is, if it comes to that. A trial either of
/// them stops ([`RestorePhases::stop`]) ends the check. Returns the trial
/// that fitted: one with a [`Restored::brought_forward`] report is what
/// [`restore_world_with`] in [`RestoreMode::BringForward`] gives, so a caller
/// may load it in place of restoring the save again (amendment 42).
///
/// # Errors
///
/// As [`fit_check`], and [`RestoreError::Stopped`].
pub fn fit_check_observed(
    save: &NativeSave,
    ctx: RestoreContext<'_>,
    exact: &mut dyn RestorePhases,
    forward: &mut dyn RestorePhases,
) -> Result<Restored, RestoreError> {
    let RestoreContext {
        manager,
        profile,
        talk,
        module_source,
    } = ctx;
    let trial = restore_world_observed(
        save,
        RestoreContext {
            manager: &mut *manager,
            profile,
            talk: talk.clone(),
            module_source: module_source.clone(),
        },
        RestoreMode::Exact,
        exact,
    );
    match trial {
        Ok(r) => return Ok(r),
        Err(RestoreError::Stopped) => return Err(RestoreError::Stopped),
        Err(_) => {}
    }
    restore_world_observed(
        save,
        RestoreContext {
            manager,
            profile,
            talk,
            module_source,
        },
        RestoreMode::BringForward,
        forward,
    )
}

/// [`restore_world_with`], telling `phases` where it is (for a caller that
/// times a restore; see [`phases`]). What it does and returns is the same.
///
/// # Errors
///
/// As [`restore_world_with`].
pub fn restore_world_observed(
    save: &NativeSave,
    ctx: RestoreContext<'_>,
    mode: RestoreMode,
    phases: &mut dyn RestorePhases,
) -> Result<Restored, RestoreError> {
    restore_inner(save, ctx, mode, &Migrations::BUILD, phases, false)
}

/// (ADR-0031 amendment 34) An exact restore that gives the current world its
/// content and leaves the kept modules' for after the load: the load waits
/// for one world, not for every module of the run. Every check of
/// [`restore_world`] runs on the current world; the kept modules are checked
/// when [`attach_deferred`] builds their content, which the caller does away
/// from the load and hands to the world ([`World::install_deferred_kept`], or
/// at a module change into one through
/// [`DeferredContent`](crate::DeferredContent)). A save whose kept modules
/// already have their content, or one restored another way (migrated, brought
/// forward), restores in full as [`restore_world`] does and returns no
/// [`Restored::deferred`].
///
/// # Errors
///
/// As [`restore_world`].
pub fn restore_world_deferring(
    save: &NativeSave,
    ctx: RestoreContext<'_>,
    phases: &mut dyn RestorePhases,
) -> Result<Restored, RestoreError> {
    restore_inner(
        save,
        ctx,
        RestoreMode::Exact,
        &Migrations::BUILD,
        phases,
        true,
    )
}

/// (ADR-0031 amendment 34) Builds the content of the kept modules
/// [`restore_world_deferring`] left for later, on copies of them, and checks
/// it against the save as an exact restore does. Returns the kept modules by
/// name with their content, for [`World::install_deferred_kept`]. Nothing of
/// the running world is read or changed: it can run while the world steps.
///
/// # Errors
///
/// [`RestoreError`]: a kept module's content does not read as the save's.
pub fn attach_deferred(
    deferred: &DeferredKept,
    ctx: RestoreContext<'_>,
    phases: &mut dyn RestorePhases,
) -> Result<std::collections::BTreeMap<String, Arc<World>>, RestoreError> {
    content::attach_kept(&deferred.manifest, deferred.kept.clone(), ctx, phases)
}

/// [`restore_world_with`] with another set of migration steps (ADR-0055):
/// the tests' way to migrate across a protocol bump this build has not had.
///
/// A save of protocol `migrations.current` restores exactly as
/// [`restore_world_with`] says. An older one the steps reach is migrated
/// ([`Migrations::payload`], then the steps' world hooks), its header is
/// checked against the migrated payload, and its content is reattached in
/// `mode` (in [`RestoreMode::BringForward`] when a step changed how content
/// digests are computed). A migrated world does not reproduce the save's
/// snapshot hash or payload bytes, which are not compared; the returned
/// header is the migrated run's ([`Restored::migrated`]).
///
/// # Errors
///
/// As [`restore_world_with`], and [`RestoreError::Migration`].
#[doc(hidden)]
pub fn restore_world_migrating(
    save: &NativeSave,
    ctx: RestoreContext<'_>,
    mode: RestoreMode,
    migrations: &Migrations<'_>,
) -> Result<Restored, RestoreError> {
    restore_inner(save, ctx, mode, migrations, &mut NoPhases, false)
}

/// Measurement only (`saves cotoroid bench-load --per-world`): decodes the
/// save and reattaches the content of world `index` (0 is the current world,
/// then the kept modules in the manifest's order) alone, with nothing shared
/// from the save's other worlds, timing it through `phases`. Returns how many
/// worlds the save has. Nothing else of a restore runs and nothing is
/// returned: it is the cost a restore would pay for that world if it built
/// the world only when the world is entered.
///
/// # Errors
///
/// As [`restore_world`], for the decode and that world's content.
#[doc(hidden)]
pub fn probe_reattach_world(
    save: &NativeSave,
    ctx: RestoreContext<'_>,
    index: usize,
    phases: &mut dyn RestorePhases,
) -> Result<usize, RestoreError> {
    let body: Body = decode_body(&save.payload).map_err(|e| RestoreError::Decode(e.to_string()))?;
    let Body {
        content, mut world, ..
    } = body;
    let worlds = content.worlds.len();
    if index < worlds {
        content::reattach_one(&mut world, &content, ctx, index, phases)?;
    }
    Ok(worlds)
}

fn restore_inner(
    save: &NativeSave,
    ctx: RestoreContext<'_>,
    mode: RestoreMode,
    migrations: &Migrations<'_>,
    phases: &mut dyn RestorePhases,
    defer_kept: bool,
) -> Result<Restored, RestoreError> {
    let header = &save.header;
    phases.mark("migrate");
    let (payload, steps) = migrations.payload(header.schema_version, &save.payload)?;
    let migrated = (!steps.is_empty()).then(|| Migrated {
        from: header.schema_version,
        to: migrations.current,
        steps: steps.iter().map(|s| s.what).collect(),
        content_digests: steps.iter().any(|s| s.content_digests),
    });
    if !profiles_compatible(&header.profile, ctx.profile) {
        return Err(RestoreError::Profile {
            saved: header.profile.clone(),
            current: ctx.profile.to_owned(),
        });
    }
    // A known profile belongs to one game: the header's must be it, and the
    // run's content must be of it (a tool's profile has no game of its own).
    if let Some(p) = cotoroid_resources::ProfileId::parse(&header.profile)
        && p.game() != header.game
    {
        return Err(RestoreError::Mismatch(
            "the header's game is not its profile's".into(),
        ));
    }
    let run_game = ctx.manager.game();
    if cotoroid_resources::ProfileId::parse(ctx.profile).is_some() && header.game != run_game {
        return Err(RestoreError::Game {
            saved: header.game.as_str(),
            current: run_game.as_str(),
        });
    }
    phases.mark("decode");
    let body: Body = decode_body(&payload).map_err(|e| RestoreError::Decode(e.to_string()))?;
    let Body {
        content,
        mut world,
        driver,
        debug: section,
        ..
    } = body;
    phases.mark("validate");
    migrate::fix_worlds(&mut world, &steps)?;
    validate::check(&world)?;
    let view = world.module_view();
    if header.tick != world.tick().0
        || header.module != view.map(|v| v.module.as_str()).unwrap_or_default()
        || header.area != view.map(|v| v.area.as_str()).unwrap_or_default()
        || header.kept_modules != world.transit.kept.keys().cloned().collect::<Vec<_>>()
    {
        return Err(RestoreError::Mismatch(
            "the header's tick, module, area or kept modules differ from the payload".into(),
        ));
    }
    // A migrated save's header fingerprint was computed by the old build's
    // rules; its manifest is compared with the profile's content below.
    if migrated.is_none() && content.fingerprint(&header.profile) != header.content_fingerprint {
        return Err(RestoreError::Mismatch(
            "the header's content fingerprint is not the payload's".into(),
        ));
    }
    let mode = if migrated.as_ref().is_some_and(|m| m.content_digests) {
        RestoreMode::BringForward
    } else {
        mode
    };
    let run_profile = ctx.profile.to_owned();
    // (ADR-0031 amendment 34) An exact restore may leave the kept modules'
    // content for after the load ([`restore_world_deferring`]).
    let set = if defer_kept
        && mode == RestoreMode::Exact
        && migrated.is_none()
        && content.worlds.len() > 1
    {
        content::WorldSet::Current
    } else {
        content::WorldSet::All
    };
    let (report, mut unsafe_items) =
        content::reattach(&mut world, &content, ctx, mode, phases, set)?;
    phases.mark("debug section");
    // (ADR-0059) The debug section never fails a restore.
    let debug_report = debug::restore(&mut world, &section);
    phases.mark("manifest");
    let now = if set == content::WorldSet::Current {
        // The kept modules are checked when their content is built.
        ContentManifest::of_current(&world, &content)
    } else {
        ContentManifest::of(&world)
    }
    .map_err(|e| RestoreError::Mismatch(e.to_string()))?;
    phases.mark("checks");
    if mode == RestoreMode::BringForward {
        let mut changed = forward::changes(&content, &now);
        // (ADR-0031 amendment 29) Geometry is not in the manifest: an area
        // whose rebuilt geometry differs is a change too.
        changed.extend(report.geometry_changed.iter().map(|area| ContentChange {
            kind: "geometry".into(),
            name: area.clone(),
            change: Change::Changed,
        }));
        // (ADR-0031 amendment 33) Nor are the audio track lists.
        changed.extend(
            report
                .audio_tracks_changed
                .iter()
                .map(|area| ContentChange {
                    kind: "audio tracks".into(),
                    name: area.clone(),
                    change: Change::Changed,
                }),
        );
        // (ADR-0031 amendment 32) Nor is the item table.
        changed.extend(report.item_table_changed.iter().map(|area| ContentChange {
            kind: "item table".into(),
            name: area.clone(),
            change: Change::Changed,
        }));
        if unsafe_items.is_empty() {
            unsafe_items = forward::unsafe_state(&world, &content, &changed);
        }
        if !unsafe_items.is_empty() {
            return Err(RestoreError::Unsafe(unsafe_items));
        }
        if !changed.is_empty() {
            let to = now.fingerprint(&run_profile);
            let hash = snapshot_hash(&world).map_err(|e| RestoreError::Mismatch(e.to_string()))?;
            let mut continued = header.clone();
            if let Some(m) = &migrated {
                continued.schema_version = m.to;
                continued.protocol_version = PROTOCOL_VERSION;
            }
            continued.origin = header.origin.continued();
            let origin = continued.origin.clone();
            continued.content_fingerprint.clone_from(&to);
            continued.snapshot_hash = hash;
            world.objects.load_from_save = world.tick().0 == 0;
            let nameless = world.carried_without_template().into_iter().collect();
            world.debug_note_restore(
                header,
                migrated.as_ref().map(|m| m.from),
                changed
                    .iter()
                    .map(|c| format!("{}:{}", c.kind, c.name))
                    .collect(),
            );
            return Ok(Restored {
                world,
                header: continued,
                driver,
                content: report,
                debug: debug_report,
                brought_forward: Some(BroughtForward {
                    changed,
                    from_fingerprint: header.content_fingerprint.clone(),
                    to_fingerprint: to,
                    origin,
                    nameless,
                }),
                migrated,
                deferred: None,
            });
        }
        // Nothing differs: the exact restore's checks, every one.
    }
    if let Some(m) = migrated {
        // (ADR-0055 decision 4) The content read again is the content the
        // migrated manifest names; the old snapshot hash and payload bytes
        // belong to the old build and are not compared.
        if now.fingerprint(&header.profile) != content.fingerprint(&header.profile) {
            return Err(RestoreError::Content {
                what: "fingerprint",
                name: header.profile.clone(),
                detail: "the content read again does not give the migrated save's fingerprint"
                    .into(),
            });
        }
        let hash = snapshot_hash(&world).map_err(|e| RestoreError::Mismatch(e.to_string()))?;
        let mut continued = header.clone();
        continued.schema_version = m.to;
        continued.protocol_version = PROTOCOL_VERSION;
        continued.origin = header.origin.continued();
        continued.content_fingerprint = now.fingerprint(&header.profile);
        continued.snapshot_hash = hash;
        world.objects.load_from_save = world.tick().0 == 0;
        world.debug_note_restore(header, Some(m.from), Vec::new());
        return Ok(Restored {
            world,
            header: continued,
            driver,
            content: report,
            debug: debug_report,
            brought_forward: None,
            migrated: Some(m),
            deferred: None,
        });
    }
    // The profile's content gives the same fingerprint.
    if now.fingerprint(&header.profile) != header.content_fingerprint {
        return Err(RestoreError::Content {
            what: "fingerprint",
            name: header.profile.clone(),
            detail: "the content read again does not give the save's fingerprint".into(),
        });
    }
    // The restored world reproduces the save. The snapshot hash covers the
    // protocol's snapshot, so it is compared only for a save of this
    // protocol; a save of another protocol at this schema (ADR-0068
    // amendment 1) is held to the re-encode check below, and its header
    // takes this protocol's number and hash.
    phases.mark("snapshot hash");
    let hash = snapshot_hash(&world).map_err(|e| RestoreError::Mismatch(e.to_string()))?;
    let same_protocol = header.protocol_version == PROTOCOL_VERSION;
    if same_protocol && hash != header.snapshot_hash {
        return Err(RestoreError::Mismatch(format!(
            "snapshot hash {hash} where the save has {}",
            header.snapshot_hash
        )));
    }
    phases.mark("re-encode check");
    let again = encode_body(&content, &world, driver.as_ref(), &section)
        .map_err(|e| RestoreError::Mismatch(e.to_string()))?;
    if again != save.payload {
        return Err(RestoreError::Mismatch(
            "the restored world encodes to other bytes than the payload".into(),
        ));
    }
    phases.mark("finish");
    // A save made before its first tick still has its
    // module-load scripts to run: they see `GetLoadFromSaveGame` TRUE.
    world.objects.load_from_save = world.tick().0 == 0;
    let deferred = (set == content::WorldSet::Current).then(|| DeferredKept {
        manifest: content.clone(),
        kept: world.transit.kept.clone(),
    });
    if let Some(d) = &deferred {
        // Until the caller hands the world what builds them: refused.
        world.set_deferred_content(Some(Arc::new(crate::transition::NotBuilt(
            d.kept.keys().cloned().collect(),
        ))));
    }
    world.debug_note_restore(header, None, Vec::new());
    let mut restored = header.clone();
    if !same_protocol {
        restored.protocol_version = PROTOCOL_VERSION;
        restored.snapshot_hash = hash;
    }
    Ok(Restored {
        world,
        header: restored,
        driver,
        content: report,
        debug: debug_report,
        brought_forward: None,
        migrated: None,
        deferred,
    })
}

/// Reads a Cotoroid save file and restores its world.
///
/// # Errors
///
/// [`RestoreError`].
pub fn restore_world_from(
    path: &std::path::Path,
    ctx: RestoreContext<'_>,
) -> Result<Restored, RestoreError> {
    restore_world_from_with(path, ctx, RestoreMode::Exact)
}

/// Reads a Cotoroid save file and restores its world in `mode`
/// ([`restore_world_with`]).
///
/// # Errors
///
/// [`RestoreError`].
pub fn restore_world_from_with(
    path: &std::path::Path,
    ctx: RestoreContext<'_>,
    mode: RestoreMode,
) -> Result<Restored, RestoreError> {
    let save =
        NativeSave::read(path).map_err(|e| RestoreError::File(format!("{}: {e}", e.code())))?;
    restore_world_with(&save, ctx, mode)
}

/// What a save holds, in counts (`saves cotoroid inspect`): the payload is
/// decoded, nothing is read from the profile and nothing runs.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SaveSummary {
    /// Values in the payload.
    pub values: u64,
    /// (ADR-0059) The debug section's entries: name, version, bytes.
    pub debug: Vec<(String, u32, usize)>,
    /// The saved tick.
    pub tick: u64,
    /// Entities of the current world.
    pub entities: usize,
    /// Worlds (the current one and the kept modules).
    pub worlds: usize,
    /// Programs, conversations and item templates the restore reads again.
    pub programs: usize,
    /// Conversations.
    pub dialogues: usize,
    /// Item templates.
    pub item_templates: usize,
    /// Jobs queued in the scheduler (all worlds).
    pub queued_jobs: usize,
    /// Of those, script continuations (`DelayCommand`, `AssignCommand`).
    pub continuations: usize,
    /// Actions in the action queues (all worlds).
    pub queued_actions: usize,
    /// Items of the current world.
    pub items: usize,
    /// Party members of the current world (the player included).
    pub party: usize,
    /// Effects on creatures of the current world.
    pub effects: usize,
    /// Whether a conversation is running.
    pub conversation: bool,
    /// Whether the save carries a driver state.
    pub driver: bool,
}

/// The hash of a save's state: the world and the driver, not the list of content the save would
/// read again. Two runs that came to the same state have the same one, even when one of them
/// was restored on the way and rebuilt a spawn kit with a program the other never read.
///
/// # Errors
///
/// The world does not encode.
pub fn state_hash(world: &World, driver: Option<&DriverState>) -> Result<String, RestoreError> {
    use sha2::{Digest, Sha256};
    let bytes = csb::to_vec(&(world, driver)).map_err(|e| RestoreError::Mismatch(e.to_string()))?;
    Ok(Sha256::digest(&bytes)
        .iter()
        .fold(String::with_capacity(64), |mut s, b| {
            use std::fmt::Write as _;
            let _ = write!(s, "{b:02x}");
            s
        }))
}

/// A save's action queues as they stand and its `actions.recent` entry
/// (ADR-0059 amendment 1), decoded without the profile; nothing runs.
///
/// # Errors
///
/// [`RestoreError::Decode`] when the payload does not decode into this
/// build's world.
pub fn save_actions(save: &NativeSave) -> Result<SaveActions, RestoreError> {
    let (payload, _) = Migrations::BUILD.payload(save.header.schema_version, &save.payload)?;
    let body: Body = decode_body(&payload).map_err(|e| RestoreError::Decode(e.to_string()))?;
    Ok(SaveActions {
        queues: body.world.action_queues(),
        recent: body.debug.get("actions.recent").unwrap_or_default(),
        entered: body.debug.get("transit.recent").unwrap_or_default(),
    })
}

/// What [`save_actions`] reads.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SaveActions {
    /// Each non-empty queue, as it stands.
    pub queues: Vec<crate::debug_actions::QueueView>,
    /// The recent events, oldest first; empty when the save has none.
    pub recent: std::collections::VecDeque<crate::debug_actions::ActionRecord>,
    /// The last modules entered, oldest first; empty when the save has none.
    pub entered: Vec<crate::transition::Entered>,
}

/// The content a save pins, decoded without the profile; nothing runs.
///
/// # Errors
///
/// [`RestoreError::Decode`] when the payload does not decode into this
/// build's world.
pub fn save_content(save: &NativeSave) -> Result<ContentManifest, RestoreError> {
    let (payload, _) = Migrations::BUILD.payload(save.header.schema_version, &save.payload)?;
    let body: Body = decode_body(&payload).map_err(|e| RestoreError::Decode(e.to_string()))?;
    Ok(body.content)
}

/// One item a save holds, as [`save_items`] lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveItemLine {
    /// The module the item is in: empty for the live module, else a kept one.
    pub module: String,
    /// The item's handle in its world.
    pub id: u32,
    /// Template resref, or empty for an item read from an original save.
    pub template: String,
    /// Units in the stack.
    pub stack: u32,
    /// Holder entity index.
    pub holder: u32,
    /// The slot when worn.
    pub slot: Option<u8>,
    /// Whether the holder is the player.
    pub player: bool,
    /// The holder's script tag (empty when it has none).
    pub holder_tag: String,
    /// The `upgrade.2da` rows installed, with each upgrade's template.
    pub upgrades: Vec<(u16, String)>,
}

/// The script globals of the live module a save holds that differ from their
/// defaults (numbers not zero, booleans set), by name (`saves cotoroid
/// inspect --globals`). Empty when the save has no script state.
///
/// # Errors
///
/// The save's payload cannot be migrated or decoded.
pub fn save_globals(save: &NativeSave) -> Result<Vec<(String, String)>, RestoreError> {
    let (payload, _) = Migrations::BUILD.payload(save.header.schema_version, &save.payload)?;
    let body: Body = decode_body(&payload).map_err(|e| RestoreError::Decode(e.to_string()))?;
    let mut out = Vec::new();
    if let Some(script) = body.world.script.as_deref() {
        let g = &script.globals;
        for (name, v) in &g.numbers {
            if *v != 0 {
                out.push((name.clone(), v.to_string()));
            }
        }
        for (name, v) in &g.booleans {
            if *v {
                out.push((name.clone(), "true".to_string()));
            }
        }
        out.sort();
    }
    Ok(out)
}

/// Every item a save holds, live module first, then each kept module: for
/// tracing where items and their upgrades went (`saves cotoroid inspect --items`).
///
/// # Errors
///
/// [`RestoreError::Decode`] when the payload does not decode into this build's world.
pub fn save_items(save: &NativeSave) -> Result<Vec<SaveItemLine>, RestoreError> {
    let (payload, _) = Migrations::BUILD.payload(save.header.schema_version, &save.payload)?;
    let body: Body = decode_body(&payload).map_err(|e| RestoreError::Decode(e.to_string()))?;
    let mut out = Vec::new();
    let mut stack: Vec<(String, &World)> = vec![(String::new(), &body.world)];
    while let Some((module, world)) = stack.pop() {
        let player = world.player();
        for (id, it) in world.items().iter() {
            let (holder, slot) = match it.location {
                crate::items::ItemLocation::Inventory(o) => (o, None),
                crate::items::ItemLocation::Equipped { owner, slot } => (owner, Some(slot)),
            };
            out.push(SaveItemLine {
                module: module.clone(),
                id: id.0,
                template: it.template.clone().unwrap_or_default(),
                stack: it.stack_size,
                holder: holder.index,
                slot,
                player: Some(holder) == player,
                holder_tag: world
                    .script
                    .as_deref()
                    .and_then(|s| s.objects.get(&holder))
                    .map(|o| o.tag.clone())
                    .unwrap_or_default(),
                upgrades: it
                    .upgrades
                    .iter()
                    .map(|u| (u.row, u.item.template.clone().unwrap_or_default()))
                    .collect(),
            });
        }
        stack.extend(
            world
                .transit
                .kept
                .iter()
                .map(|(k, b)| (k.clone(), b.as_ref())),
        );
    }
    Ok(out)
}

/// Decodes a save's payload and counts what it holds.
///
/// # Errors
///
/// [`RestoreError::Decode`] when the payload does not decode into this
/// build's world.
pub fn inspect_save(save: &NativeSave) -> Result<SaveSummary, RestoreError> {
    let values = csb::validate(&save.payload).map_err(|e| RestoreError::Decode(e.to_string()))?;
    let (payload, _) = Migrations::BUILD.payload(save.header.schema_version, &save.payload)?;
    let body: Body = decode_body(&payload).map_err(|e| RestoreError::Decode(e.to_string()))?;
    let w = &body.world;
    let mut s = SaveSummary {
        values,
        tick: w.tick().0,
        entities: w.entities.len(),
        worlds: body.content.worlds.len(),
        items: w.items().len(),
        party: w.control().party().len(),
        conversation: w.snapshot().dialogue.is_some(),
        driver: body.driver.is_some(),
        debug: body
            .debug
            .entries
            .iter()
            .map(|(n, e)| (n.clone(), e.version, e.bytes.0.len()))
            .collect(),
        ..SaveSummary::default()
    };
    for c in &body.content.worlds {
        if let Some(sc) = &c.scripts {
            s.programs += sc.programs.len();
            s.dialogues += sc.dialogues.len();
        }
        s.item_templates += c.item_templates.len();
    }
    s.effects = w.entities.keys().map(|id| w.effects_of(*id).len()).sum();
    let mut stack: Vec<&World> = vec![w];
    while let Some(world) = stack.pop() {
        if let Some(state) = world.script.as_deref() {
            s.queued_jobs += state.queue.len();
            s.continuations += state
                .queue
                .values()
                .filter(|j| matches!(j, crate::script::Job::Continuation { .. }))
                .count();
            s.queued_actions += state
                .objects
                .values()
                .map(|o| o.actions.len())
                .sum::<usize>();
        }
        stack.extend(world.transit.kept.values().map(|b| b.as_ref()));
    }
    Ok(s)
}

/// A save made around a payload, for fuzzing and tests only: the header is
/// taken from the decoded payload (tick, module, area, kept modules,
/// fingerprint and snapshot hash), so the checks that compare a header with
/// its payload do not stop a mutated payload before the world is rebuilt.
/// The payload is validated first, as [`restore_world`] does, so a world
/// that fails the semantic checks is refused here too. The production load
/// path never calls this: [`restore_world`] checks everything it always did.
///
/// # Errors
///
/// [`RestoreError`] when the payload does not decode or is refused.
#[doc(hidden)]
pub fn forge_save_for_tests(payload: &[u8], profile: &str) -> Result<NativeSave, RestoreError> {
    let body: Body = decode_body(payload).map_err(|e| RestoreError::Decode(e.to_string()))?;
    validate::check(&body.world)?;
    let world = &body.world;
    let view = world.module_view();
    let header = NativeHeader {
        format_version: 0,
        payload_encoding: String::new(),
        payload_compression: String::new(),
        schema_version: SAVE_SCHEMA_VERSION,
        protocol_version: PROTOCOL_VERSION,
        writer: "forged".into(),
        game: world.game,
        profile: profile.to_owned(),
        content_fingerprint: body.content.fingerprint(profile),
        module: view.map(|v| v.module.clone()).unwrap_or_default(),
        area: view.map(|v| v.area.clone()).unwrap_or_default(),
        tick: world.tick().0,
        origin: RunOrigin::tool("forged"),
        kept_modules: world.transit.kept.keys().cloned().collect(),
        snapshot_hash: snapshot_hash(world).map_err(|e| RestoreError::Mismatch(e.to_string()))?,
        payload_bytes: 0,
        payload_sha256: String::new(),
        mod_set: None,
        character: None,
        parent: None,
        saved_at: None,
        play_seconds: None,
        thumbnail: None,
    };
    Ok(NativeSave::new(header, payload.to_vec()))
}

/// Decodes a save's payload and runs the semantic checks of the restore on
/// it, and nothing else (no profile is read, nothing is rebuilt). For tools
/// that sweep a folder of saves; [`restore_world`] runs the same checks.
///
/// # Errors
///
/// [`RestoreError::Decode`] or [`RestoreError::Invalid`].
#[doc(hidden)]
pub fn check_payload(save: &NativeSave) -> Result<(), RestoreError> {
    let (payload, steps) = Migrations::BUILD.payload(save.header.schema_version, &save.payload)?;
    let mut body: Body = decode_body(&payload).map_err(|e| RestoreError::Decode(e.to_string()))?;
    migrate::fix_worlds(&mut body.world, &steps)?;
    validate::check(&body.world)
}
