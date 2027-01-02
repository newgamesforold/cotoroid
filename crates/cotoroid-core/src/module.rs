// SPDX-License-Identifier: GPL-3.0-or-later

//! Loading a module into a [`World`] (ADR-0010, `specs/module-loading.md`).
//!
//! The chain is: `module.ifo` names the entry area and point; the area's
//! `.are` (name, tag), `.lyt` (rooms in layout order), `.git` (placed
//! objects) and every room's `.wok` are read through the
//! [`ResourceManager`] (ADR-0007 precedence; the caller makes the module
//! current first). The walkmesh is built by [`AreaWalkmesh::build`] with the
//! content's `surfacemat.2da`.
//!
//! # Entities and handles
//!
//! Handles are dense, generation 0, in this order: the player first (handle
//! 0, at the IFO entry point), then every GIT object in the fixed kind order
//! of [`GitKind::ALL`] (creatures, doors, placeables, waypoints, triggers,
//! sounds, encounters, stores, cameras), each kind in GIT list order.
//!
//! # Models
//!
//! An entity's model comes from content: creature template
//! `Appearance_Type` -> `appearance.2da` (`modela` when `modeltype` is `B`,
//! else `race`, falling back to the other column); door template
//! `GenericType` -> `genericdoors.2da` `modelname`; placeable template
//! `Appearance` -> `placeables.2da` `modelname`. A model is kept only when an
//! MDL of that name exists in the stack; otherwise the entity has
//! `model: None` and is counted. A creature whose body is
//! a split ("B") model also gets `head`: the `heads.2da` `head` model named by
//! `normalhead` (else `backuphead`) of its appearance row
//! (`specs/module-loading.md`, "Creature head models"); the frontend attaches
//! it at the body's `headhook` node. Waypoints, triggers, sounds, encounters,
//! stores and cameras have no model by kind.
//!
//! Nothing here names a module, area, tag or resref of the game.

mod party_kits;
pub(crate) use party_kits::KitCache;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use crate::combat::dice::{StreamDomain, stream_key};
use crate::combat::streams::placed_identity;
use cotoroid_formats::are::Are;
use cotoroid_formats::blueprint::{Blueprint, BlueprintKind};
use cotoroid_formats::gff::Gff;
use cotoroid_formats::gffview::ViewError;
use cotoroid_formats::git::{Git, GitKind, GitObject, GitOrientation};
use cotoroid_formats::ifo::Ifo;
use cotoroid_formats::lyt::Lyt;
use cotoroid_formats::surfacemat::SurfaceTable;
use cotoroid_formats::twoda::TwoDa;
use cotoroid_formats::walkmesh::Walkmesh;
use cotoroid_protocol::{
    AreaAudioView, AreaCameraStyleView, AreaGrassView, AreaLightingView, AudioTrackView,
    EntityDescriptor, EntityId, EntityKind, Facing, ModuleView, PolygonView, Position, RoomView,
    SoundObjectAudioView,
};
use cotoroid_resources::{ResRef, ResourceKey, ResourceManager, ResourceType};
use sha2::{Digest, Sha256};

use crate::angle::{bearing_to_facing, facing_from_direction_f32};
use crate::blocking::{BlockerKind, BlockingIndex, BlockingReport, Footprint};
use crate::control::ControlState;
use crate::creature::{
    ClassTable, CreatureSheet, PlayerSpec, PlayerSpecError, PortraitTable, SheetReport,
};
use crate::faction::{FactionReport, ReputeTable};
use crate::gait::{GaitSpeeds, gait_speeds_of_cells};
use crate::geometry::quantise_mm;
use crate::items::load::UtiSource;
use crate::items::text::LocText;
use crate::items::{BaseItemTable, ItemLoader, ItemReport};
use crate::perception::{
    PerceptionReport, RangeTable, SightIndex, SightTable, door_triangles, placed_faces,
};
use crate::script::{
    EngineError, EntitySeed, Inputs, ScriptConfig, ScriptContent, ScriptLoadReport, ScriptMode,
    install,
};
use crate::transition::Arrival;
use crate::walkmesh::{AreaWalkmesh, RoomWalkmesh, WalkmeshStats};
use crate::world::{GeometryBlocker, PLAYER_SPEED_MM_PER_TICK, World, from_mm3, to_mm3};

mod encounters;
mod spawn_catalog;

pub use spawn_catalog::ObjectsLoadReport;

/// Twice the run step ([`PLAYER_SPEED_MM_PER_TICK`]): polygons narrower than
/// this are counted in [`LoadReport::thin_polygons`].
pub const THIN_POLYGON_WIDTH_MM: i64 = 2 * PLAYER_SPEED_MM_PER_TICK;

/// The width of a closed ground polygon in whole millimetres (rounded down).
/// The width is the smallest, over its edges of non-zero length, of the largest
/// distance of a vertex from that edge's line (exact for a convex polygon,
/// an upper bound of the narrowest crossing otherwise). A polygon with fewer
/// than three points, or only zero-length edges, has width 0. Integer maths
/// in `i128` (squared distances).
#[must_use]
pub fn polygon_width_mm(points: &[Position]) -> i64 {
    if points.len() < 3 {
        return 0;
    }
    let mut best: Option<i128> = None;
    for i in 0..points.len() {
        let a = points[i];
        let b = points[(i + 1) % points.len()];
        let (ex, ey) = (
            i128::from(b.x_mm) - i128::from(a.x_mm),
            i128::from(b.y_mm) - i128::from(a.y_mm),
        );
        let len2 = ex * ex + ey * ey;
        if len2 == 0 {
            continue;
        }
        let far = points
            .iter()
            .map(|p| {
                let cross = ex * (i128::from(p.y_mm) - i128::from(a.y_mm))
                    - ey * (i128::from(p.x_mm) - i128::from(a.x_mm));
                cross.abs()
            })
            .max()
            .unwrap_or(0);
        // floor(far / |e|) = floor(sqrt(far^2 / |e|^2)). Coordinates are within
        // 1e9 mm, so `far` is below 2^63 and its square fits.
        let width = (far.saturating_mul(far) / len2).isqrt();
        best = Some(best.map_or(width, |b| b.min(width)));
    }
    best.map_or(0, |w| i64::try_from(w).unwrap_or(i64::MAX))
}

/// Whether a closed ground polygon is narrower than `width_mm`
/// ([`polygon_width_mm`]; for whole millimetres, `floor(w) < t` exactly when
/// `w < t`).
#[must_use]
pub fn polygon_width_below(points: &[Position], width_mm: i64) -> bool {
    polygon_width_mm(points) < width_mm
}

/// How to load a module.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LoadOptions {
    /// Script settings; [`ScriptMode::Off`] loads no script at all.
    pub scripts: ScriptConfig,
}

/// Why a module could not be loaded.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum ModuleError {
    /// A name is not a valid resref.
    #[error("`{0}` is not a valid resource name")]
    BadName(String),
    /// The resource stack failed while reading.
    #[error("{key}: resource stack error: {message}")]
    Resource {
        /// The key being read.
        key: String,
        /// The provider's error.
        message: String,
    },
    /// A required resource is not in the stack.
    #[error("{key}: required resource not found")]
    Missing {
        /// The missing key.
        key: String,
    },
    /// A resource did not parse.
    #[error("{key}: {message}")]
    Parse {
        /// The key.
        key: String,
        /// The parser's error.
        message: String,
    },
    /// A GFF view reported a missing or mistyped required field.
    #[error("{key}: {error}")]
    View {
        /// The key.
        key: String,
        /// The view error.
        error: ViewError,
    },
    /// The IFO names no area.
    #[error("module.ifo names no area")]
    NoArea,
    /// The script engine could not be built (ADR-0009, ADR-0012).
    #[error("scripts: {0}")]
    Scripts(#[from] EngineError),
    /// The player spec cannot be built against the profile's `classes.2da`
    /// (ADR-0019).
    #[error("player: {0}")]
    Player(#[from] PlayerSpecError),
    /// The arrival waypoint of a module transition is not in the module
    /// (ADR-0023).
    #[error("arrival waypoint `{0}` is not in the module")]
    NoWaypoint(String),
}

/// One resource the loader read, with its provenance.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadRecord {
    /// `name.ext`.
    pub key: String,
    /// The winning provider id, or `None` when no provider holds the key.
    pub provider: Option<String>,
    /// The winning provider's layer number (ADR-0007; 1 is highest).
    pub layer: Option<u8>,
    /// Size in bytes.
    pub size: Option<u64>,
    /// SHA-256 of the bytes (lowercase hex).
    pub sha256: Option<String>,
    /// Providers that also hold the key, in precedence order.
    pub shadowed: Vec<String>,
}

/// What the loader found (counts only, plus the read trace).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LoadReport {
    /// Module name (lowercase).
    pub module: String,
    /// The loaded area (lowercase).
    pub area: String,
    /// Areas listed by the IFO.
    pub areas_in_module: usize,
    /// Rooms in the layout.
    pub rooms: usize,
    /// Placeholder (`****`) rooms.
    pub rooms_placeholder: usize,
    /// Rooms with no WOK in the stack.
    pub rooms_without_walkmesh: usize,
    /// Rooms whose WOK has no faces.
    pub rooms_empty_walkmesh: usize,
    /// GIT objects per kind, in [`GitKind::ALL`] order.
    pub git_counts: Vec<(&'static str, usize)>,
    /// Entities created (player included).
    pub entities: usize,
    /// Entities whose model was resolved.
    pub with_model: usize,
    /// Entities of kinds that have no model (waypoints, triggers, sounds,
    /// encounters, stores, cameras, and the player for now).
    pub no_model_by_kind: usize,
    /// Entities that should have a model but none was resolved, per kind.
    pub unresolved_model: Vec<(&'static str, usize)>,
    /// Creature head lookups (counts per outcome).
    pub heads: HeadStats,
    /// GIT objects whose template is not in the stack.
    pub templates_missing: usize,
    /// GIT objects whose template does not parse or lacks a required field.
    pub templates_unreadable: usize,
    /// GIT objects whose template field holds a name that is not a valid
    /// resref (longer than 16 bytes, `specs/resources.md` rule N3: never
    /// truncated, except where the game cuts it,
    /// [`cotoroid_resources::GameTraits::long_template_names_are_cut`]), in GIT order. Each is handled as an object whose template
    /// is missing (not counted in [`Self::templates_missing`]); the module
    /// still loads.
    pub template_names_invalid: Vec<String>,
    /// GIT objects whose orientation could not be turned into a facing.
    pub facing_defaulted: usize,
    /// Placed creatures whose GIT height was not the floor under them and
    /// that were stood on it.
    pub creatures_grounded: usize,
    /// The largest height change of [`Self::creatures_grounded`], in mm.
    pub creatures_grounded_max_mm: i64,
    /// Walkmesh build counts.
    pub walkmesh: WalkmeshStats,
    /// The (snapped) entry point.
    pub entry: Position,
    /// The walkable face under the entry point.
    pub entry_face: Option<u32>,
    /// Trigger and encounter polygons whose width (see
    /// [`polygon_width_mm`]) is above 0 and below [`THIN_POLYGON_WIDTH_MM`], twice the
    /// run step: a steered or walking actor could cross them between two
    /// end-of-tick containment tests (ADR-0015 section 6).
    pub thin_polygons: usize,
    /// The widths of those polygons in millimetres ([`polygon_width_mm`]),
    /// smallest first.
    pub thin_polygon_widths_mm: Vec<i64>,
    /// Trigger and encounter polygons of width 0 (fewer than three points,
    /// or all on one line): no point is strictly inside them, so they are
    /// not counted as thin.
    pub degenerate_polygons: usize,
    /// Every resource read, in first-read order.
    pub reads: Vec<ReadRecord>,
    /// Free-form observations (no content).
    pub notes: Vec<String>,
    /// Script loading (ADR-0012).
    pub scripts: ScriptLoadReport,
    /// Creature sheets (ADR-0019).
    pub sheets: SheetReport,
    /// Items, inventories and equipment (ADR-0025).
    pub items: ItemReport,
    /// Rules tables the rules handle loaded (ADR-0022 decision 1).
    pub rules_tables_loaded: usize,
    /// Rules tables missing or malformed (left empty).
    pub rules_tables_failed: usize,
    /// Factions: `repute.2da` (ADR-0024).
    pub factions: FactionReport,
    /// Perception ranges and the line-of-sight index (ADR-0024).
    pub perception: PerceptionReport,
    /// Gait speeds from `creaturespeed.2da` (ADR-0015 amendment 6).
    pub gait: crate::gait::GaitReport,
    /// Door and placeable footprints for blocking (ADR-0015 amendment 4).
    pub blocking: BlockingReport,
    /// Locks, hit points and traps of doors, placeables and triggers
    /// (ADR-0030).
    pub use_actions: crate::use_actions::UseLoadReport,
    /// Spawn kits built for the party table templates the scripts name
    /// (ADR-0027 amendment 1).
    pub party_kits: usize,
    /// Templates a script names whose kit could not be built.
    pub party_kits_failed: Vec<String>,
    /// `AddAvailableNPCByTemplate` call sites whose template is not a
    /// constant (no kit).
    pub party_kit_sites_computed: usize,
    /// Exit scripts of `ShowPartySelectionGUI` sites loaded into the engine.
    pub party_exit_scripts: usize,
    /// Templates prepared for `CreateObject` and the plot table (ADR-0012
    /// amendment 5).
    pub objects: ObjectsLoadReport,
}

/// A loaded module: the world and the report.
#[derive(Debug, Clone)]
pub struct LoadedModule {
    /// The world at tick 0.
    pub world: World,
    /// What was found.
    pub report: LoadReport,
}

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .fold(String::with_capacity(64), |mut s, b| {
            let _ = write!(s, "{b:02x}");
            s
        })
}

/// Reads resources through the manager and records each distinct key once.
struct Reader<'a> {
    manager: &'a ResourceManager,
    reads: Vec<ReadRecord>,
    seen: BTreeMap<String, Option<Vec<u8>>>,
    tables: BTreeMap<String, Option<TwoDa>>,
    /// Every key asked for (read, looked up or taken from a cache) while
    /// a capture runs ([`Reader::capture`]): what a party kit depends on.
    touched: Option<BTreeSet<ResourceKey>>,
    /// The names the stack holds resources of a type under, listed when first
    /// asked for.
    names: BTreeMap<ResourceType, BTreeSet<String>>,
}

impl<'a> Reader<'a> {
    fn new(manager: &'a ResourceManager) -> Self {
        Self {
            manager,
            reads: Vec::new(),
            seen: BTreeMap::new(),
            tables: BTreeMap::new(),
            touched: None,
            names: BTreeMap::new(),
        }
    }

    /// The names the stack holds a resource of `ty` under (a listing;
    /// nothing is read).
    fn names(&mut self, ty: ResourceType) -> &BTreeSet<String> {
        self.names.entry(ty).or_insert_with(|| {
            let held = self.manager.names_of(ty).unwrap_or_default();
            held.iter().map(ToString::to_string).collect()
        })
    }

    fn key(name: &str, ty: ResourceType) -> Result<ResourceKey, ModuleError> {
        let resref = ResRef::new(name).map_err(|_| ModuleError::BadName(name.to_owned()))?;
        Ok(ResourceKey::new(resref, ty))
    }

    fn read(&mut self, name: &str, ty: ResourceType) -> Result<Option<Vec<u8>>, ModuleError> {
        let key = Self::key(name, ty)?;
        self.touch(key);
        let label = key.to_string();
        if let Some(cached) = self.seen.get(&label) {
            return Ok(cached.clone());
        }
        let resolved = self
            .manager
            .resolve(&key)
            .map_err(|e| ModuleError::Resource {
                key: label.clone(),
                message: e.to_string(),
            })?;
        let record = match &resolved {
            Some(r) => ReadRecord {
                key: label.clone(),
                provider: Some(r.provider.to_string()),
                layer: Some(r.kind.layer_number()),
                size: Some(r.bytes.len() as u64),
                sha256: Some(sha256_hex(&r.bytes)),
                shadowed: r.shadowed.iter().map(ToString::to_string).collect(),
            },
            None => ReadRecord {
                key: label.clone(),
                provider: None,
                layer: None,
                size: None,
                sha256: None,
                shadowed: Vec::new(),
            },
        };
        self.reads.push(record);
        let bytes = resolved.map(|r| r.bytes);
        self.seen.insert(label, bytes.clone());
        Ok(bytes)
    }

    fn require(&mut self, name: &str, ty: ResourceType) -> Result<Vec<u8>, ModuleError> {
        self.read(name, ty)?.ok_or_else(|| ModuleError::Missing {
            key: format!("{name}.{}", ty),
        })
    }

    fn gff(&mut self, name: &str, ty: ResourceType) -> Result<Gff, ModuleError> {
        let bytes = self.require(name, ty)?;
        Gff::parse(&bytes).map_err(|e| ModuleError::Parse {
            key: format!("{name}.{ty}"),
            message: e.to_string(),
        })
    }

    /// A 2DA cell by row and column name, trimmed and lowercased; `None` for
    /// missing tables, rows, columns and the empty markers `****` / `null`.
    fn cell(&mut self, table: &str, row: i64, column: &str) -> Result<Option<String>, ModuleError> {
        if let Ok(key) = Self::key(table, ResourceType::TwoDa) {
            self.touch(key);
        }
        if !self.tables.contains_key(table) {
            let parsed = self
                .read(table, ResourceType::TwoDa)?
                .and_then(|b| TwoDa::parse(&b).ok());
            self.tables.insert(table.to_owned(), parsed);
        }
        let Some(Some(t)) = self.tables.get(table) else {
            return Ok(None);
        };
        let Ok(row) = usize::try_from(row) else {
            return Ok(None);
        };
        Ok(t.cell_by_name(row, column)
            .map(|v| v.trim().to_ascii_lowercase())
            .filter(|v| !v.is_empty() && v != "****" && v != "null"))
    }

    /// The gait speeds of an `appearance.2da` row through the column chain
    /// `moverate` -> `creaturespeed.2da` `walkrate`/`runrate`, in millimetres
    /// per tick (`crate::gait`). `None` when a table, row or cell is missing,
    /// the `moverate` names no row, or a rate is not positive: the caller
    /// keeps the fallback constants.
    fn gait_speeds(&mut self, appearance: i64) -> Result<Option<GaitSpeeds>, ModuleError> {
        let Some(moverate) = self.cell("appearance", appearance, "moverate")? else {
            return Ok(None);
        };
        let speed_row = match moverate.parse::<usize>() {
            Ok(i) => i64::try_from(i).ok(),
            Err(_) => self.find_row("creaturespeed", &["2daname", "label"], &moverate)?,
        };
        let Some(row) = speed_row else {
            return Ok(None);
        };
        let (Some(walk), Some(run)) = (
            self.cell("creaturespeed", row, "walkrate")?,
            self.cell("creaturespeed", row, "runrate")?,
        ) else {
            return Ok(None);
        };
        Ok(gait_speeds_of_cells(&walk, &run))
    }

    /// The first row of `table` whose cell in one of `columns` (tried in
    /// order) equals `value` (already lowercase).
    fn find_row(
        &mut self,
        table: &str,
        columns: &[&str],
        value: &str,
    ) -> Result<Option<i64>, ModuleError> {
        self.cell(table, 0, columns.first().copied().unwrap_or_default())?;
        let rows = match self.tables.get(table) {
            Some(Some(t)) => t.row_count(),
            _ => return Ok(None),
        };
        for column in columns {
            for row in 0..rows {
                let row = i64::try_from(row).unwrap_or(i64::MAX);
                if self.cell(table, row, column)?.as_deref() == Some(value) {
                    return Ok(Some(row));
                }
            }
        }
        Ok(None)
    }

    /// The `camerastyle.2da` row an ARE's `CameraStyle` names (ADR-0039
    /// amendment 3). `None` when the ARE names none, the table is missing, the
    /// row is out of range or a cell is not a finite non-negative number; the
    /// caller notes the last three.
    fn camera_style(&mut self, row: i64) -> Result<Option<AreaCameraStyleView>, ModuleError> {
        let mut cell = |column: &str, scale: f64| -> Result<Option<i32>, ModuleError> {
            Ok(self
                .cell("camerastyle", row, column)?
                .and_then(|v| v.parse::<f64>().ok())
                .filter(|v| v.is_finite() && *v >= 0.0)
                // A saturating float-to-int cast.
                .map(|v| (v * scale).round() as i32))
        };
        let (Some(distance_mm), Some(height_mm), Some(pitch_millideg), Some(view_angle_millideg)) = (
            cell("distance", 1000.0)?,
            cell("height", 1000.0)?,
            cell("pitch", 1000.0)?,
            cell("viewangle", 1000.0)?,
        ) else {
            return Ok(None);
        };
        Ok(Some(AreaCameraStyleView {
            row: i32::try_from(row).unwrap_or(i32::MAX),
            distance_mm,
            height_mm,
            pitch_millideg,
            view_angle_millideg,
        }))
    }

    /// The complete audio track map from a table's `resource` column.
    fn audio_tracks(&mut self, table: &str) -> Result<Vec<AudioTrackView>, ModuleError> {
        if !self.tables.contains_key(table) {
            let parsed = self
                .read(table, ResourceType::TwoDa)?
                .and_then(|b| TwoDa::parse(&b).ok());
            self.tables.insert(table.to_owned(), parsed);
        }
        let Some(Some(t)) = self.tables.get(table) else {
            return Ok(Vec::new());
        };
        Ok((0..t.row_count())
            .filter_map(|row| {
                let id = i32::try_from(row).ok()?;
                let resource = t
                    .cell_by_name(row, "resource")
                    .map(str::trim)
                    .filter(|s| {
                        !s.is_empty()
                            && !s.eq_ignore_ascii_case("****")
                            && !s.eq_ignore_ascii_case("null")
                    })
                    .map(str::to_ascii_lowercase);
                Some(AudioTrackView { id, resource })
            })
            .collect())
    }

    /// Whether an MDL of this name exists (a lookup; nothing is read).
    fn model_exists(&mut self, name: &str) -> bool {
        Self::key(name, ResourceType::Mdl).is_ok_and(|k| self.exists(k))
    }

    /// Whether `key` is in the stack (a lookup; nothing is read).
    fn exists(&mut self, key: ResourceKey) -> bool {
        self.touch(key);
        self.manager.winner(&key).ok().flatten().is_some()
    }

    /// Whether the stack holds a script (`<name>.ncs`), not recorded as a
    /// read: the restore's test of a template's hook (`make_spawn_template`).
    pub(crate) fn holds_script(&self, name: &str) -> bool {
        Self::key(name, ResourceType::Ncs)
            .is_ok_and(|k| self.manager.winner(&k).ok().flatten().is_some())
    }

    fn touch(&mut self, key: ResourceKey) {
        if let Some(touched) = self.touched.as_mut() {
            touched.insert(key);
        }
    }

    /// Starts recording the keys asked for; [`Reader::captured`] ends it.
    fn capture(&mut self) {
        self.touched = Some(BTreeSet::new());
    }

    /// The keys asked for since [`Reader::capture`], and ends the capture.
    fn captured(&mut self) -> BTreeSet<ResourceKey> {
        self.touched.take().unwrap_or_default()
    }
}

/// Item templates as the item loader reads them (ADR-0025).
struct UtiReads<'r, 'a>(&'r mut Reader<'a>);

impl UtiSource<ModuleError> for UtiReads<'_, '_> {
    fn read_uti(&mut self, name: &str) -> Result<Option<Vec<u8>>, ModuleError> {
        self.0.read(name, ResourceType::Uti)
    }

    fn uti_exists(&mut self, name: &str) -> bool {
        Reader::key(name, ResourceType::Uti).is_ok_and(|k| self.0.exists(k))
    }

    fn uti_numbered(&mut self, prefix: &str) -> Vec<String> {
        crate::items::numbered_names(self.0.names(ResourceType::Uti), prefix)
    }

    fn used(&mut self, name: &str) {
        if let Ok(key) = Reader::key(name, ResourceType::Uti) {
            self.0.touch(key);
        }
    }
}

/// The resource stack as script loading reads it (scripts, conversations,
/// voice-over headers; every read is recorded in the load trace).
struct Content<'r, 'a> {
    reader: &'r mut Reader<'a>,
    /// The conversations a restore has read before, taken in place of
    /// reading them again.
    known: Option<&'r mut crate::world_save::Conversations>,
}

impl ScriptContent for Content<'_, '_> {
    fn read_ncs(&mut self, name: &str) -> Option<Vec<u8>> {
        self.reader.read(name, ResourceType::Ncs).ok().flatten()
    }

    fn read_dlg(&mut self, name: &str) -> Option<Vec<u8>> {
        self.reader.read(name, ResourceType::Dlg).ok().flatten()
    }

    fn known_dialogue(
        &mut self,
        name: &str,
    ) -> Option<std::sync::Arc<crate::dialogue::library::LoadedDialogue>> {
        let known = self.known.as_deref_mut()?.read(self.reader.manager, name)?;
        for key in &known.keys {
            self.reader.touch(*key);
        }
        Some(known.dialogue.clone())
    }

    fn dlg_exists(&mut self, name: &str) -> bool {
        Reader::key(name, ResourceType::Dlg).is_ok_and(|k| self.reader.exists(k))
    }

    fn wav_ms(&mut self, name: &str) -> Option<u64> {
        // The read trace names the WAV, there or not, and another type only
        // when that file is there: a line nobody recorded leaves the trace it
        // always did (playtest recordings pin it).
        crate::dialogue::library::voice_ms(&mut |ty| {
            let there = ty == ResourceType::Wav || self.reader.exists(Reader::key(name, ty).ok()?);
            there.then(|| self.reader.read(name, ty).ok().flatten())?
        })
    }

    fn read_2da(&mut self, name: &str) -> Option<Vec<u8>> {
        self.reader.read(name, ResourceType::TwoDa).ok().flatten()
    }

    fn read_mdl(&mut self, name: &str) -> Option<Vec<u8>> {
        self.reader.read(name, ResourceType::Mdl).ok().flatten()
    }

    fn read_blueprint(&mut self, kind: EntityKind, name: &str) -> Option<Blueprint> {
        let (bk, ty) = blueprint_of(kind)?;
        let bytes = self.reader.read(name, ty).ok().flatten()?;
        Gff::parse(&bytes)
            .ok()
            .and_then(|g| Blueprint::from_gff(&g, bk).ok())
    }

    fn blueprint_exists(&mut self, kind: EntityKind, name: &str) -> bool {
        blueprint_of(kind)
            .and_then(|(_, ty)| Reader::key(name, ty).ok())
            .is_some_and(|k| self.reader.exists(k))
    }

    fn blueprints_ending(&mut self, kind: EntityKind, suffix: &str) -> Vec<String> {
        let Some((_, ty)) = blueprint_of(kind) else {
            return Vec::new();
        };
        let names = self.reader.names(ty);
        let ending = names.iter().filter(|n| n.ends_with(suffix));
        ending.cloned().collect()
    }
}

/// The template kind and resource type of an entity kind `CreateObject`
/// makes from a template (ADR-0012 amendment 5).
fn blueprint_of(kind: EntityKind) -> Option<(BlueprintKind, ResourceType)> {
    match kind {
        EntityKind::Creature => Some((BlueprintKind::Utc, ResourceType::Utc)),
        EntityKind::Placeable => Some((BlueprintKind::Utp, ResourceType::Utp)),
        _ => None,
    }
}

fn entity_kind(kind: GitKind) -> EntityKind {
    match kind {
        GitKind::Creature => EntityKind::Creature,
        GitKind::Door => EntityKind::Door,
        GitKind::Placeable => EntityKind::Placeable,
        GitKind::Waypoint => EntityKind::Waypoint,
        GitKind::Trigger => EntityKind::Trigger,
        GitKind::Sound => EntityKind::Sound,
        GitKind::Encounter => EntityKind::Encounter,
        GitKind::Store => EntityKind::Store,
        GitKind::Camera => EntityKind::Camera,
    }
}

fn blueprint_kind(kind: GitKind) -> Option<(BlueprintKind, ResourceType)> {
    Some(match kind {
        GitKind::Creature => (BlueprintKind::Utc, ResourceType::Utc),
        GitKind::Door => (BlueprintKind::Utd, ResourceType::Utd),
        GitKind::Placeable => (BlueprintKind::Utp, ResourceType::Utp),
        GitKind::Waypoint => (BlueprintKind::Utw, ResourceType::Utw),
        GitKind::Trigger => (BlueprintKind::Utt, ResourceType::Utt),
        GitKind::Sound => (BlueprintKind::Uts, ResourceType::Uts),
        GitKind::Encounter => (BlueprintKind::Ute, ResourceType::Ute),
        GitKind::Store => (BlueprintKind::Utm, ResourceType::Utm),
        GitKind::Camera => return None,
    })
}

fn has_model_by_kind(kind: GitKind) -> bool {
    matches!(kind, GitKind::Creature | GitKind::Door | GitKind::Placeable)
}

/// The area's ambient, sun and fog settings (ADR-0039): colours as stored,
/// fog distances in whole millimetres.
fn area_lighting_view(
    are: &Are,
    grass_materials: Vec<u32>,
    camera_style: Option<AreaCameraStyleView>,
    game: cotoroid_resources::GameId,
) -> AreaLightingView {
    let mm = |m: Option<f32>| {
        m.filter(|v| v.is_finite())
            // A saturating float-to-int cast; out-of-range distances clamp.
            .map_or(0, |v| (f64::from(v) * 1000.0).round() as i32)
    };
    AreaLightingView {
        dynamic_ambient: are.dynamic_ambient,
        sun_ambient: are.sun_ambient,
        sun_diffuse: are.sun_diffuse,
        fog_on: are.sun_fog_on.unwrap_or(false),
        fog_near_mm: mm(are.sun_fog_near),
        fog_far_mm: mm(are.sun_fog_far),
        fog_color: are.sun_fog_color,
        default_envmap: are.default_envmap.clone().filter(|n| !n.is_empty()),
        wind_power: i32::try_from(are.wind_power).unwrap_or(0),
        grass: are.grass.as_ref().map(|g| AreaGrassView {
            emissive: if game.traits().grass_has_own_colour {
                g.emissive
            } else {
                0
            },
            ..grass_view(g, grass_materials)
        }),
        camera_style,
    }
}

/// The ARE's grass as a fixed-point view; `materials` are the `surfacemat.2da`
/// rows with the grass flag.
fn grass_view(g: &cotoroid_formats::are::AreGrass, materials: Vec<u32>) -> AreaGrassView {
    let milli = |v: f32| (f64::from(v) * 1000.0).round() as i32;
    AreaGrassView {
        tex_name: g.tex_name.clone(),
        density_milli: milli(g.density),
        quad_size_mm: milli(g.quad_size),
        ambient: g.ambient,
        diffuse: g.diffuse,
        emissive: g.emissive,
        probability_milli: g.probabilities.map(milli),
        materials,
    }
}

fn area_audio_view(reader: &mut Reader<'_>, git: &Git) -> Result<AreaAudioView, ModuleError> {
    let properties = git.area_properties.as_ref();
    let track = |field: &str| {
        properties
            .and_then(|p| p.get_integer(field))
            .and_then(|v| i32::try_from(v).ok())
            .filter(|v| *v >= 0)
    };
    Ok(AreaAudioView {
        music_day: track("MusicDay"),
        music_night: track("MusicNight"),
        music_battle: track("MusicBattle"),
        ambient_day: track("AmbientSndDay"),
        ambient_night: track("AmbientSndNight"),
        music_delay: properties
            .and_then(|p| p.get_integer("MusicDelay"))
            .and_then(|v| i32::try_from(v).ok()),
        ambient_day_volume: properties
            .and_then(|p| p.get_integer("AmbientSndDayVol"))
            .and_then(|v| i32::try_from(v).ok()),
        ambient_night_volume: properties
            .and_then(|p| p.get_integer("AmbientSndNitVol"))
            .and_then(|v| i32::try_from(v).ok()),
        music_tracks: reader.audio_tracks("ambientmusic")?,
        ambient_tracks: reader.audio_tracks("ambientsound")?,
    })
}

fn merged_value<'a>(
    template: Option<&'a cotoroid_formats::gff::Struct>,
    instance: &'a cotoroid_formats::gff::Struct,
    label: &str,
) -> Option<&'a cotoroid_formats::gff::Value> {
    instance
        .get(label)
        .or_else(|| template.and_then(|t| t.get(label)))
}

fn value_i128(value: Option<&cotoroid_formats::gff::Value>, default: i128) -> i128 {
    value
        .and_then(cotoroid_formats::gff::Value::as_integer)
        .unwrap_or(default)
}

fn value_float(value: Option<&cotoroid_formats::gff::Value>, default: f64) -> f64 {
    match value {
        Some(cotoroid_formats::gff::Value::Float(v)) => f64::from(*v),
        Some(cotoroid_formats::gff::Value::Double(v)) => *v,
        Some(v) => v.as_integer().map_or(default, |n| n as f64),
        None => default,
    }
}

fn metres_to_mm(metres: f64, default: u32) -> u32 {
    if !metres.is_finite() || metres < 0.0 {
        return default;
    }
    (metres * 1000.0).round().clamp(0.0, f64::from(u32::MAX)) as u32
}

fn signed_metres_to_mm(metres: f64) -> i32 {
    if !metres.is_finite() {
        return 0;
    }
    (metres * 1000.0)
        .round()
        .clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32
}

fn sound_level(value: i128, default: u8) -> u8 {
    u8::try_from(value.clamp(0, 127)).unwrap_or(default)
}

fn pitch_variation(value: f64) -> u16 {
    if !value.is_finite() || value <= 0.0 {
        return 0;
    }
    (value * 1000.0).round().clamp(0.0, f64::from(u16::MAX)) as u16
}

fn milliseconds(value: i128, default: u32) -> u32 {
    u32::try_from(value.max(0)).unwrap_or(default)
}

fn sound_object_audio(
    template: Option<&cotoroid_formats::gff::Struct>,
    instance: &cotoroid_formats::gff::Struct,
    seed: u64,
    id: EntityId,
) -> SoundObjectAudioView {
    let resources = merged_value(template, instance, "Sounds")
        .and_then(|v| match v {
            cotoroid_formats::gff::Value::List(list) => Some(list.as_slice()),
            _ => None,
        })
        .unwrap_or_default()
        .iter()
        .filter_map(|sound| {
            let value = sound
                .get_string("Sound")
                .or_else(|| sound.get_resref("Sound").map(|r| r.as_str()))?
                .trim();
            ResRef::new(value).ok().map(|_| value.to_ascii_lowercase())
        })
        .collect();
    let value = |field| merged_value(template, instance, field);
    let seed = stable_sound_seed(seed, id);
    SoundObjectAudioView {
        resources,
        seed,
        volume: sound_level(value_i128(value("Volume"), 70), 70),
        volume_variation: sound_level(value_i128(value("VolumeVrtn"), 0), 0),
        pitch_variation_permille: pitch_variation(value_float(value("PitchVariation"), 0.0)),
        interval_ms: milliseconds(value_i128(value("Interval"), 1000), 1000),
        interval_variation_ms: milliseconds(value_i128(value("IntervalVrtn"), 0), 0),
        min_distance_mm: metres_to_mm(value_float(value("MinDistance"), 0.0), 0),
        elevation_mm: signed_metres_to_mm(value_float(value("Elevation"), 0.0)),
        max_distance_mm: metres_to_mm(value_float(value("MaxDistance"), 1.0), 1000),
        positional: value_i128(value("Positional"), 0) != 0,
        active: value_i128(value("Active"), 1) != 0,
        continuous: value_i128(value("Continuous"), 0) != 0,
        looping: value_i128(value("Looping"), 0) != 0,
        random: value_i128(value("Random"), 0) != 0,
        random_position: value_i128(value("RandomPosition"), 0) != 0,
        random_range_x_mm: metres_to_mm(value_float(value("RandomRangeX"), 0.0), 0),
        random_range_y_mm: metres_to_mm(value_float(value("RandomRangeY"), 0.0), 0),
    }
}

fn stable_sound_seed(seed: u64, id: EntityId) -> u64 {
    let mut value =
        seed ^ (u64::from(id.index) << 32) ^ u64::from(id.generation) ^ 0xA076_1D64_78BD_642F;
    value = (value ^ (value >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    value = (value ^ (value >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    value ^ (value >> 31)
}

fn quantise3(v: [f32; 3]) -> Position {
    Position::new(
        i64::from(quantise_mm(v[0])),
        i64::from(quantise_mm(v[1])),
        i64::from(quantise_mm(v[2])),
    )
}

/// The facing of a GIT object, `None` when its orientation is absent or not
/// usable. Camera orientations are not interpreted (cameras are not drawn).
fn object_facing(object: &GitObject) -> Option<Facing> {
    match object.orientation {
        GitOrientation::Bearing(b) => bearing_to_facing(b),
        GitOrientation::Vector([x, y]) => facing_from_direction_f32(x, y),
        _ => None,
    }
}

/// How a creature's head lookup ended (counted in [`HeadStats`]).
#[derive(Debug, Clone, PartialEq, Eq)]
enum HeadOutcome {
    /// The creature's body is not a split ("B") model, or no body model was
    /// resolved: the model type carries no head by design.
    NotApplicable,
    /// A head model was found; `backup` says it came from `backuphead`.
    Resolved {
        /// Head model resref (lowercase).
        model: String,
        /// Taken from `backuphead` because `normalhead` named no head.
        backup: bool,
    },
    /// A split body whose `appearance.2da` row names no head at all.
    NoHeadRow,
    /// A head id whose `heads.2da` row or `head` cell is missing or empty.
    RowUnusable,
    /// A head resref that no MDL in the stack carries.
    ModelMissing,
}

/// A creature's resolved models.
#[derive(Debug, Clone, PartialEq, Eq)]
struct CreatureModels {
    body: Option<String>,
    head: HeadOutcome,
}

/// Which creature head lookups succeeded or failed (counts only).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HeadStats {
    /// Creatures with a resolved model whose type is not a split body
    /// (full models and the like): no head by design.
    pub no_head_by_type: usize,
    /// Split-body creatures with a head model.
    pub attached: usize,
    /// Of those, heads taken from `backuphead`.
    pub via_backup: usize,
    /// Split-body creatures whose appearance row names no head.
    pub no_head_row: usize,
    /// Split-body creatures whose head id has no usable `heads.2da` row.
    pub row_unusable: usize,
    /// Split-body creatures whose head model is not in the stack.
    pub model_missing: usize,
}

impl HeadStats {
    fn record(&mut self, outcome: &HeadOutcome) {
        match outcome {
            HeadOutcome::NotApplicable => self.no_head_by_type += 1,
            HeadOutcome::Resolved { backup, .. } => {
                self.attached += 1;
                self.via_backup += usize::from(*backup);
            }
            HeadOutcome::NoHeadRow => self.no_head_row += 1,
            HeadOutcome::RowUnusable => self.row_unusable += 1,
            HeadOutcome::ModelMissing => self.model_missing += 1,
        }
    }
}

/// The head of a split-body creature: `normalhead`, else (when that names
/// no head) `backuphead`, indexes `heads.2da`, whose `head` column is the
/// model (xoreos `kotorbase/creature.cpp` `getPartModels`; reone and
/// KotOR.js use `normalhead` only; `specs/module-loading.md`).
fn resolve_head(reader: &mut Reader<'_>, row: i64) -> Result<HeadOutcome, ModuleError> {
    let mut chosen = None;
    for (column, backup) in [("normalhead", false), ("backuphead", true)] {
        let id = reader
            .cell("appearance", row, column)?
            .and_then(|v| v.parse::<i64>().ok())
            .filter(|id| *id >= 0);
        if let Some(id) = id {
            chosen = Some((id, backup));
            break;
        }
    }
    let Some((id, backup)) = chosen else {
        return Ok(HeadOutcome::NoHeadRow);
    };
    let Some(model) = reader.cell("heads", id, "head")? else {
        return Ok(HeadOutcome::RowUnusable);
    };
    if !reader.model_exists(&model) {
        return Ok(HeadOutcome::ModelMissing);
    }
    Ok(HeadOutcome::Resolved { model, backup })
}

fn resolve_creature(reader: &mut Reader<'_>, row: i64) -> Result<CreatureModels, ModuleError> {
    let body = reader.cell("appearance", row, "modela")?;
    let full = reader.cell("appearance", row, "race")?;
    let split = reader
        .cell("appearance", row, "modeltype")?
        .is_some_and(|t| t == "b");
    let order = if split {
        [body.clone(), full]
    } else {
        [full, body.clone()]
    };
    let model = order.into_iter().flatten().find(|m| reader.model_exists(m));
    // The head hangs on the `headhook` of the split body (`modela`); a
    // creature that fell back to its `race` model is a different body.
    let head = if split && model.is_some() && model == body {
        resolve_head(reader, row)?
    } else {
        HeadOutcome::NotApplicable
    };
    Ok(CreatureModels { body: model, head })
}

/// The model of an object, resolved from its template and the 2DAs.
fn resolve_model(
    reader: &mut Reader<'_>,
    kind: GitKind,
    template: &Blueprint,
) -> Result<CreatureModels, ModuleError> {
    let none = CreatureModels {
        body: None,
        head: HeadOutcome::NotApplicable,
    };
    let Some(row) = template.appearance else {
        return Ok(none);
    };
    let candidates: Vec<String> = match kind {
        GitKind::Door => reader
            .cell("genericdoors", row, "modelname")?
            .into_iter()
            .collect(),
        GitKind::Placeable => reader
            .cell("placeables", row, "modelname")?
            .into_iter()
            .collect(),
        GitKind::Creature => return resolve_creature(reader, row),
        _ => Vec::new(),
    };
    Ok(CreatureModels {
        body: candidates.into_iter().find(|m| reader.model_exists(m)),
        ..none
    })
}

/// Loads `module` from `manager` into a new world seeded with `seed`.
///
/// The caller makes the module current first
/// ([`ResourceManager::set_module_by_name`]) so its capsules are in the stack;
/// a manager without a module layer (synthetic content in a directory) works
/// too.
///
/// # Errors
///
/// [`ModuleError`] when a required resource (IFO, ARE, LYT, GIT,
/// `surfacemat.2da`) is missing or malformed, or a WOK does not parse.
/// Missing templates, models and room walkmeshes are counted instead.
pub fn load_module(
    manager: &ResourceManager,
    module: &str,
    seed: u64,
) -> Result<LoadedModule, ModuleError> {
    load_module_with(manager, module, seed, &LoadOptions::default())
}

/// [`load_module`] with explicit options. With scripts enabled (the
/// default, [`ScriptMode::Fallback`]) and an `nwscript.nss` in the stack,
/// the world runs the module's own scripts (ADR-0012); without one, scripts
/// are off and [`ScriptLoadReport::disabled_reason`] says why.
///
/// # Errors
///
/// As [`load_module`], plus [`ModuleError::Scripts`] when the profile's
/// `nwscript.nss` does not parse or the core's handlers do not fit it.
pub fn load_module_with(
    manager: &ResourceManager,
    module: &str,
    seed: u64,
    options: &LoadOptions,
) -> Result<LoadedModule, ModuleError> {
    load_module_with_player(manager, module, seed, options, &PlayerSpec::default())
}

/// [`load_module_with`] for a player described by `player` (ADR-0019): the
/// run parameter that goes in the replay header. The default spec is the
/// `scout` row of `classes.2da` (found by label) at level 1, female, with the
/// appearance character creation offers.
///
/// # Errors
///
/// As [`load_module_with`], plus [`ModuleError::Player`] when the spec names
/// a class the profile does not have.
pub fn load_module_with_player(
    manager: &ResourceManager,
    module: &str,
    seed: u64,
    options: &LoadOptions,
    player_spec: &PlayerSpec,
) -> Result<LoadedModule, ModuleError> {
    load_module_overlaid(manager, module, seed, options, player_spec, None)
}

/// [`load_module_with_player`] with an original save laid over the content
/// (ADR-0021, [`crate::saveload`]): the saved GIT replaces the content GIT,
/// the saved player replaces the player spec. `None` is a content start.
pub(crate) fn load_module_overlaid(
    manager: &ResourceManager,
    module: &str,
    seed: u64,
    options: &LoadOptions,
    player_spec: &PlayerSpec,
    overlay: Option<&crate::saveload::Overlay>,
) -> Result<LoadedModule, ModuleError> {
    load_module_inner(
        manager,
        module,
        seed,
        options,
        player_spec,
        Extras {
            overlay,
            ..Extras::default()
        },
    )
}

/// [`load_module_with_player`] that also loads the scripts named in `extra`
/// (and the scripts they hand off to through `ExecuteScript`, and the
/// templates they create objects from) as if a hook named them. **For tools
/// and tests**: a content run that wants to reach a script no hook of the
/// loaded module names, before the chain of events that would load it.
///
/// # Errors
///
/// As [`load_module_with_player`].
pub fn load_module_with_scripts(
    manager: &ResourceManager,
    module: &str,
    seed: u64,
    options: &LoadOptions,
    player_spec: &PlayerSpec,
    extra: &[String],
) -> Result<LoadedModule, ModuleError> {
    load_module_inner(
        manager,
        module,
        seed,
        options,
        player_spec,
        Extras {
            scripts: extra,
            ..Extras::default()
        },
    )
}

/// [`load_module_with_player`] for a player arriving from another module
/// (ADR-0023): the carried sheet instead of a spec, placed at the arrival
/// waypoint (or the entry point when the waypoint is empty).
///
/// # Errors
///
/// As [`load_module`], plus [`ModuleError::NoWaypoint`] when the waypoint is
/// not in the module's GIT.
pub(crate) fn load_module_arriving(
    manager: &ResourceManager,
    module: &str,
    seed: u64,
    options: &LoadOptions,
    arrival: &Arrival,
) -> Result<LoadedModule, ModuleError> {
    load_module_inner(
        manager,
        module,
        seed,
        options,
        &PlayerSpec::default(),
        Extras {
            arrival: Some(arrival),
            ..Extras::default()
        },
    )
}

/// The tag of an object placed in an area: its instance's, or its template's
/// when the instance has none. A trigger keeps its template's tag whatever the
/// instance says, and so does a door of KotOR I
/// ([`GameTraits::placement_names_doors`](cotoroid_resources::GameTraits)):
/// original saves hold those.
pub(crate) fn placed_tag(
    game: cotoroid_resources::GameId,
    kind: GitKind,
    instance: Option<&str>,
    template: Option<&str>,
) -> Option<String> {
    let template_first = match kind {
        GitKind::Trigger => true,
        GitKind::Door => !game.traits().placement_names_doors,
        _ => false,
    };
    if template_first && let Some(t) = template.filter(|t| !t.trim().is_empty()) {
        return Some(t.to_owned());
    }
    instance.or(template).map(str::to_owned)
}

/// The placement of the object a module transition arrives at: waypoints
/// first, then any other object, by lowercase tag, in GIT order.
fn resolve_arrival_waypoint(
    reader: &mut Reader<'_>,
    git: &Git,
    wanted: &str,
) -> Result<(Position, Facing), ModuleError> {
    for waypoints_only in [true, false] {
        for object in &git.objects {
            if (object.kind == GitKind::Waypoint) != waypoints_only {
                continue;
            }
            let mut template = None;
            if (object.tag.is_none() || matches!(object.kind, GitKind::Trigger | GitKind::Door))
                && let (Some((kind, ty)), Some(name)) =
                    (blueprint_kind(object.kind), &object.template)
            {
                template = reader
                    .read(name, ty)?
                    .and_then(|b| Gff::parse(&b).ok())
                    .and_then(|g| Blueprint::from_gff(&g, kind).ok())
                    .and_then(|t| t.tag);
            }
            let tag = placed_tag(
                reader.manager.game(),
                object.kind,
                object.tag.as_deref(),
                template.as_deref(),
            );
            if tag.is_some_and(|t| t.eq_ignore_ascii_case(wanted)) {
                return Ok((
                    quantise3(object.position),
                    object_facing(object).unwrap_or_default(),
                ));
            }
        }
    }
    Err(ModuleError::NoWaypoint(wanted.to_owned()))
}

/// What a load can start from besides the content: a save laid over it
/// (ADR-0021), a carried player (ADR-0023), scripts a tool asks for.
#[derive(Clone, Copy, Default)]
struct Extras<'a> {
    overlay: Option<&'a crate::saveload::Overlay>,
    arrival: Option<&'a Arrival>,
    scripts: &'a [String],
}

/// The bytes of a resref: what KotOR II keeps of a longer template name.
const RESREF_BYTES: usize = 16;

/// The area a fresh entry loads: the entry area the IFO names, or, when that
/// is empty or has no ARE in the stack, the first area of the IFO's area list
/// that has one. When no listed area has one either, the
/// named entry area is returned and the load reports it missing.
fn first_area(
    reader: &mut Reader<'_>,
    ifo: &Ifo,
    notes: &mut Vec<String>,
) -> Result<String, ModuleError> {
    let entry = &ifo.entry_area;
    if entry.is_empty() {
        return ifo
            .areas
            .iter()
            .find(|a| !a.is_empty())
            .cloned()
            .ok_or(ModuleError::NoArea);
    }
    if reader.read(entry, ResourceType::Are)?.is_some() {
        return Ok(entry.clone());
    }
    for area in ifo.areas.iter().filter(|a| !a.is_empty() && *a != entry) {
        if reader.read(area, ResourceType::Are)?.is_some() {
            notes.push(format!(
                "the entry area {entry} has no ARE: the listed area {area} is loaded"
            ));
            return Ok(area.clone());
        }
    }
    Ok(entry.clone())
}

/// Where a fresh entry into the current module stands, and how many creatures
/// its area places: what a save start needs before the load to let the party
/// enter with the player.
pub(crate) struct EntryPoint {
    pub(crate) position: [f32; 3],
    pub(crate) direction: [f32; 2],
    pub(crate) creatures: usize,
}

/// The [`EntryPoint`] of the module `manager` has current; `None` when the
/// load would fail as well.
pub(crate) fn entry_point(manager: &ResourceManager) -> Option<EntryPoint> {
    let mut reader = Reader::new(manager);
    let ifo = Ifo::from_gff(&reader.gff("module", ResourceType::Ifo).ok()?).ok()?;
    let area = first_area(&mut reader, &ifo, &mut Vec::new()).ok()?;
    let git = reader.gff(&area, ResourceType::Git).ok()?;
    Some(EntryPoint {
        position: ifo.entry_position,
        direction: ifo.entry_direction,
        creatures: git
            .root
            .get_list(GitKind::Creature.list_label())
            .map_or(0, <[_]>::len),
    })
}

fn load_module_inner(
    manager: &ResourceManager,
    module: &str,
    seed: u64,
    options: &LoadOptions,
    player_spec: &PlayerSpec,
    extras: Extras<'_>,
) -> Result<LoadedModule, ModuleError> {
    let Extras {
        overlay,
        arrival,
        scripts: extra_scripts,
    } = extras;
    let mut reader = Reader::new(manager);
    let mut report = LoadReport {
        module: module.to_ascii_lowercase(),
        ..LoadReport::default()
    };

    let ifo = reader.gff("module", ResourceType::Ifo)?;
    let ifo = Ifo::from_gff(&ifo).map_err(|error| ModuleError::View {
        key: "module.ifo".into(),
        error,
    })?;
    let display_name = display_name_of(&ifo);
    report.areas_in_module = ifo.areas.len();
    let saved_area = overlay.and_then(|o| o.area.clone());
    let area = if let Some(saved) = saved_area {
        saved
    } else {
        first_area(&mut reader, &ifo, &mut report.notes)?
    };
    if !ifo.areas.contains(&area) {
        report
            .notes
            .push("the entry area is not in the IFO area list".into());
    }
    report.area.clone_from(&area);

    let are_gff = reader.gff(&area, ResourceType::Are)?;
    let are = Are::from_gff(&are_gff).map_err(|error| ModuleError::View {
        key: format!("{area}.are"),
        error,
    })?;
    let lyt_bytes = reader.require(&area, ResourceType::Lyt)?;
    let (lyt, _notes) = Lyt::parse(&lyt_bytes).map_err(|e| ModuleError::Parse {
        key: format!("{area}.lyt"),
        message: e.to_string(),
    })?;
    let saved_git = overlay.and_then(|o| o.git.as_ref());
    let git_gff = match saved_git {
        Some(saved) => {
            report.notes.push("the GIT came from the save".into());
            saved.clone()
        }
        None => {
            let mut content = reader.gff(&area, ResourceType::Git)?;
            // The party of a save with no state for this module enters it
            // with the player (ADR-0021 amendment of 2026-12-27).
            let entering = overlay.map_or(&[][..], |o| &o.entering);
            if !entering.is_empty()
                && let Some(list) = crate::party::creature_list(&mut content)
            {
                list.extend_from_slice(entering);
            }
            content
        }
    };
    let git = Git::from_gff(&git_gff).map_err(|error| ModuleError::View {
        key: format!("{area}.git"),
        error,
    })?;
    let audio = area_audio_view(&mut reader, &git)?;
    let camera_style = match are.camera_style {
        Some(row) => {
            let style = reader.camera_style(row)?;
            if style.is_none() {
                report.notes.push(format!(
                    "ARE CameraStyle {row} names no usable camerastyle.2da row; the default framing stays"
                ));
            }
            style
        }
        None => None,
    };
    let surface_bytes = reader.require("surfacemat", ResourceType::TwoDa)?;
    let surface = TwoDa::parse(&surface_bytes)
        .map(|t| SurfaceTable::from_twoda(&t))
        .map_err(|e| ModuleError::Parse {
            key: "surfacemat.2da".into(),
            message: e.to_string(),
        })?;
    let grass_materials = surface.grass_materials();

    // Rooms and their walkmeshes.
    report.rooms = lyt.rooms.len();
    let rooms: Vec<RoomView> = lyt
        .rooms
        .iter()
        .map(|room| RoomView {
            model: room.key(),
            position: quantise3(room.position),
        })
        .collect();
    let walkmesh = area_walkmesh(&mut reader, &lyt, &surface, &mut report)?;
    report.walkmesh = walkmesh.stats().clone();

    // The player at the entry point.
    let mut world = World::new(seed);
    let saved_player = overlay.map(|o| &o.player);
    // A player arriving from another module stands at the waypoint the
    // transition names (ADR-0023); an empty name is the entry point.
    let arrival_point = match arrival.filter(|a| !a.waypoint.is_empty()) {
        Some(a) => Some(resolve_arrival_waypoint(&mut reader, &git, &a.waypoint)?),
        None => None,
    };
    let raw_entry = arrival_point.map_or_else(
        || {
            quantise3(
                saved_player
                    .and_then(|p| p.position)
                    .unwrap_or(ifo.entry_position),
            )
        },
        |(point, _)| point,
    );
    // An arrival point that is not on the walkmesh is replaced by the nearest
    // point that is, within the game's search (ADR-0012 amendment 42).
    let reach = if arrival_point.is_some() {
        reader.manager.game().traits().arrival_search_mm.0
    } else {
        0
    };
    let entry = World::nearest_usable(raw_entry, reach, |p| walkmesh.snap(to_mm3(p)).map(from_mm3))
        .unwrap_or(raw_entry);
    report.entry_face = walkmesh.locate_walkable(to_mm3(raw_entry));
    report.entry = entry;
    let direction = saved_player
        .and_then(|p| p.direction)
        .unwrap_or(ifo.entry_direction);
    let entry_facing = arrival_point.map_or_else(
        || facing_from_direction_f32(direction[0], direction[1]).unwrap_or_default(),
        |(_, facing)| facing,
    );
    let player = world.spawn(
        EntityKind::Player,
        entry,
        entry_facing,
        PLAYER_SPEED_MM_PER_TICK,
        None,
    );
    // The player's sheet comes from the run parameter and the profile's
    // class table (ADR-0019); an appearance row also gives it a model.
    let class_table = reader
        .read("classes", ResourceType::TwoDa)?
        .and_then(|b| TwoDa::parse(&b).ok())
        .map(|t| ClassTable::from_twoda_for(&t, reader.manager.game().traits()));
    report.sheets.class_table_unavailable = class_table.is_none();
    // The item layer reads `baseitems.2da` once (ADR-0025 decision 4).
    let mut item_loader = ItemLoader::new(base_item_table(&mut reader)?);
    item_loader.preload_colour_templates(&mut UtiReads(&mut reader))?;
    item_loader.preload_recipe_templates(&mut UtiReads(&mut reader))?;
    let swoop_upgrades = swoop_upgrade_table_of(reader.manager);
    item_loader.preload_swoop_templates(swoop_upgrades.as_deref(), &mut UtiReads(&mut reader))?;
    let portrait_table = reader
        .read("portraits", ResourceType::TwoDa)?
        .and_then(|b| TwoDa::parse(&b).ok())
        .map(|t| PortraitTable::from_twoda(&t));
    // A player built from its spec now (not carried across a module change
    // nor restored) takes its level-1 picks below (ADR-0044).
    let fresh_player = arrival.is_none() && saved_player.is_none();
    let built = match (arrival, saved_player) {
        (Some(a), _) => a.player.clone(),
        (None, Some(p)) => crate::creature::BuiltPlayer {
            sheet: p.sheet.clone(),
            appearance: p.appearance,
        },
        (None, None) => player_spec.build_full(
            class_table.as_ref(),
            portrait_table.as_ref(),
            &mut report.sheets,
        )?,
    };
    world.set_sheet(player, built.sheet);
    // The player's own gait speeds from its appearance row (ADR-0015
    // amendment 6); without a row the fallback constants stay.
    let player_gait = match built.appearance {
        Some(row) => reader.gait_speeds(i64::from(row))?,
        None => None,
    };
    if let Some(speeds) = player_gait {
        world.set_gait_speeds(player, speeds);
    }
    report.gait.record(player_gait);
    // Factions and perception ranges (ADR-0024).
    let repute = reader
        .read("repute", ResourceType::TwoDa)?
        .and_then(|b| TwoDa::parse(&b).ok());
    world.set_faction_table(repute.as_ref().map_or_else(ReputeTable::default, |t| {
        ReputeTable::from_twoda(t, &mut report.factions)
    }));
    let ranges = reader
        .read("ranges", ResourceType::TwoDa)?
        .and_then(|b| TwoDa::parse(&b).ok())
        .map(|t| RangeTable::from_twoda(&t));
    report.perception.ranges_read = ranges.is_some();
    report.perception.range_rows = ranges.as_ref().map_or(0, RangeTable::len);
    let ranges = ranges.unwrap_or_default();
    world.set_party_ranges(&ranges);
    {
        let (sight, hearing, source) = ranges.for_player();
        world.set_perceiver(player, sight, hearing);
        report.perception.perceivers += 1;
        *report
            .perception
            .by_source
            .entry(source.name())
            .or_default() += 1;
    }
    // Combat animation reaction catalog (ADR-0036).
    let combat_anim_catalog = load_combat_animation_catalog(&mut reader)?;
    world.set_combat_animation_catalog(combat_anim_catalog);
    let player_models = match built.appearance {
        Some(row) => Some(resolve_creature(&mut reader, i64::from(row))?),
        None => None,
    };
    let (player_model, player_head) = player_models.map_or((None, None), |m| {
        let head = match m.head {
            HeadOutcome::Resolved { model, .. } => Some(model),
            _ => None,
        };
        (m.body, head)
    });
    world.set_stream_identity(player, stream_key(StreamDomain::PlayerIdentity, &[]));
    let mut descriptors = vec![EntityDescriptor {
        id: player,
        kind: EntityKind::Player,
        tag: None,
        template: None,
        model: player_model.clone(),
        head: player_head,
        git_index: None,
        sound_audio: None,
    }];
    if player_model.is_some() {
        report.with_model += 1;
    } else {
        report.no_model_by_kind += 1;
    }

    // Every GIT object, in kind order then list order (`Git::objects`).
    let mut unresolved: BTreeMap<GitKind, usize> = BTreeMap::new();
    let mut polygons = Vec::new();
    let mut cameras = Vec::new();
    let mut seeds = Vec::new();
    let cut_names = reader.manager.game().traits().long_template_names_are_cut;
    for object in &git.objects {
        // KotOR II reads a template name over 16 bytes as its first 16
        // (as the original does).
        let cut = object
            .template
            .as_deref()
            .filter(|name| cut_names && name.len() > RESREF_BYTES)
            .and_then(|name| name.get(..RESREF_BYTES))
            .map(str::to_owned);
        if let (Some(cut), Some(name)) = (&cut, &object.template) {
            report
                .notes
                .push(format!("template name {name} read as {cut}"));
        }
        let wanted = cut.or_else(|| object.template.clone());
        let template = match (blueprint_kind(object.kind), &wanted) {
            (Some((bk, ty)), Some(name)) => match reader.read(name, ty) {
                // A template name no resref can hold names no resource
                // (rule N3): the object is treated as one whose template is
                // missing, and the module loads.
                Err(ModuleError::BadName(_)) => {
                    report.template_names_invalid.push(name.clone());
                    None
                }
                Err(e) => return Err(e),
                Ok(Some(bytes)) => match Gff::parse(&bytes)
                    .ok()
                    .and_then(|g| Blueprint::from_gff(&g, bk).ok())
                {
                    Some(t) => Some(t),
                    None => {
                        report.templates_unreadable += 1;
                        None
                    }
                },
                Ok(None) => {
                    report.templates_missing += 1;
                    None
                }
            },
            _ => None,
        };
        // A saved GIT object carries its whole blueprint inline (ADR-0021).
        let template = match template {
            // So does a companion who enters with the player of a save.
            None if overlay.is_some_and(|o| o.git.is_some() || !o.entering.is_empty())
                && object.template.is_none()
                && blueprint_kind(object.kind).is_some() =>
            {
                let inline = crate::saveload::inline_template(object);
                report.templates_unreadable += usize::from(inline.is_none());
                inline
            }
            other => other,
        };
        let resolved = match &template {
            Some(t) if has_model_by_kind(object.kind) => {
                resolve_model(&mut reader, object.kind, t)?
            }
            _ => CreatureModels {
                body: None,
                head: HeadOutcome::NotApplicable,
            },
        };
        let model = resolved.body;
        if object.kind == GitKind::Creature && model.is_some() {
            report.heads.record(&resolved.head);
        }
        let head = match resolved.head {
            HeadOutcome::Resolved { model, .. } => Some(model),
            _ => None,
        };
        if model.is_some() {
            report.with_model += 1;
        } else if has_model_by_kind(object.kind) {
            *unresolved.entry(object.kind).or_default() += 1;
        } else {
            report.no_model_by_kind += 1;
        }
        let facing = object_facing(object).unwrap_or_else(|| {
            // Triggers, sounds, encounters and cameras have no meaningful
            // facing (GIT triggers carry a zero direction vector).
            if !matches!(
                object.kind,
                GitKind::Trigger | GitKind::Sound | GitKind::Encounter | GitKind::Camera
            ) {
                report.facing_defaulted += 1;
            }
            Facing::default()
        });
        let position = quantise3(object.position);
        // A placed creature stands on the floor under its GIT point, as a
        // created one does (`spawn.rs`): the GIT height can sit above the
        // walkmesh (a merchant in `tat_m17aa` is stored 1.25 m up), and one
        // that never moves would keep it. Off the walkable mesh it keeps the
        // GIT height. Doors, placeables and markers keep theirs.
        let position = if object.kind == GitKind::Creature {
            let grounded = walkmesh.snap(to_mm3(position)).map_or(position, from_mm3);
            if grounded != position {
                report.creatures_grounded += 1;
                report.creatures_grounded_max_mm = report
                    .creatures_grounded_max_mm
                    .max((grounded.z_mm - position.z_mm).abs());
            }
            grounded
        } else {
            position
        };
        let kind = entity_kind(object.kind);
        let speed = if object.kind == GitKind::Creature {
            PLAYER_SPEED_MM_PER_TICK
        } else {
            0
        };
        let id = world.spawn(kind, position, facing, speed, None);
        // Door, placeable and creature fields for interaction (ADR-0020).
        world.set_interactable(
            id,
            crate::interact::read_placed_interactable(
                kind,
                template.as_ref().map(|t| &t.fields),
                &object.fields,
            ),
        );
        // A placeable's name (`LocName`) for the container panel's title.
        if object.kind == GitKind::Placeable {
            world.set_placeable_name(
                id,
                crate::ai::CreatureName::from_loc_name(
                    template.as_ref().map(|t| &t.fields),
                    Some(&object.fields),
                ),
            );
        }
        // Where a door leads, for the area-transition panel (ADR-0023
        // amendment 7).
        if matches!(object.kind, GitKind::Door | GitKind::Trigger) {
            world.set_door_destination(
                id,
                crate::transition::read_destination(
                    template.as_ref().map(|t| &t.fields),
                    Some(&object.fields),
                ),
            );
        }
        // Locks, hit points and traps (ADR-0030).
        report.use_actions.record(
            kind,
            template.as_ref().map(|t| &t.fields),
            &object.fields,
            world.interactable(id),
        );
        // The trap fields of a trapped object (ADR-0030 amendment 3).
        world.read_trap_object(
            id,
            kind,
            template.as_ref().map(|t| &t.fields),
            &object.fields,
        );
        // Door and trigger links to other modules (ADR-0023).
        if let Some(link) =
            crate::transition::read_link(kind, template.as_ref().map(|t| &t.fields), &object.fields)
        {
            world.set_link(id, link);
        }
        if object.kind == GitKind::Creature {
            let mut sheet = CreatureSheet::from_utc(
                template.as_ref().map(|t| &t.fields),
                Some(&object.fields),
                &mut report.sheets,
            );
            sheet.settle_template_vitality(world.rules());
            if !world.factions().table().contains(sheet.faction) {
                report.factions.creatures_outside_table += 1;
            }
            let template_row = object
                .fields
                .get_integer("PerceptionRange")
                .or_else(|| {
                    template
                        .as_ref()
                        .and_then(|t| t.fields.get_integer("PerceptionRange"))
                })
                .and_then(|v| i64::try_from(v).ok());
            let appearance_row = reader
                .cell("appearance", i64::from(sheet.appearance), "perceptiondist")?
                .and_then(|c| c.parse::<i64>().ok());
            let (sight, hearing, source) = ranges.for_creature(template_row, appearance_row);
            let gait = reader.gait_speeds(i64::from(sheet.appearance))?;
            if let Some(speeds) = gait {
                world.set_gait_speeds(id, speeds);
            }
            report.gait.record(gait);
            world.set_perceiver(id, sight, hearing);
            report.perception.perceivers += 1;
            *report
                .perception
                .by_source
                .entry(source.name())
                .or_default() += 1;
            // The talents and the name the creature scripts ask for (session
            // 22d, ADR-0022 amendment 1).
            let utc_template = template.as_ref().map(|t| &t.fields);
            world.set_known_talents(
                id,
                crate::ai::KnownTalents::from_utc(utc_template, Some(&object.fields)),
            );
            world.set_creature_name(
                id,
                crate::ai::CreatureName::from_utc(utc_template, Some(&object.fields)),
            );
            world.set_sheet(id, sheet);
        }
        item_loader.load_object(
            &mut world,
            id,
            kind,
            template.as_ref().map(|t| &t.fields),
            &object.fields,
            &mut UtiReads(&mut reader),
        )?;
        // A store's rates, trade flags and stock (ADR-0037).
        if object.kind == GitKind::Store {
            item_loader.load_store(
                &mut world,
                id,
                template.as_ref().map(|t| &t.fields),
                &object.fields,
                &mut UtiReads(&mut reader),
            )?;
        }
        let tag = placed_tag(
            reader.manager.game(),
            object.kind,
            object.tag.as_deref(),
            template.as_ref().and_then(|t| t.tag.as_deref()),
        );
        world.set_stream_identity(
            id,
            placed_identity(module, kind, wanted.as_deref().unwrap_or(""), object.index),
        );
        descriptors.push(EntityDescriptor {
            id,
            kind,
            tag,
            template: wanted,
            model,
            head,
            // A saved list has an order of its own: the content's index.
            git_index: overlay
                .and_then(|o| o.indices.get(&(object.kind, object.index)).copied())
                .unwrap_or_else(|| u32::try_from(object.index).ok()),
            sound_audio: (object.kind == GitKind::Sound).then(|| {
                sound_object_audio(
                    template.as_ref().map(|t| &t.fields),
                    &object.fields,
                    seed,
                    id,
                )
            }),
        });
        seeds.push(EntitySeed {
            id,
            kind,
            tag: descriptors
                .last()
                .and_then(|d| d.tag.clone())
                .unwrap_or_default(),
            template: template.as_ref().map(|t| t.fields.clone()),
            instance: Some(object.fields.clone()),
            model: descriptors.last().and_then(|d| d.model.clone()),
        });
        push_polygon(&mut polygons, id, object, position);
        if object.kind == GitKind::Camera
            && let Some(camera) = crate::dialogue::cameras::static_camera_view(id, object, position)
        {
            cameras.push(camera);
        }
    }
    report.entities = descriptors.len();
    report.git_counts = GitKind::ALL
        .iter()
        .map(|k| (k.name(), git.count(*k)))
        .collect();
    report.unresolved_model = [GitKind::Creature, GitKind::Door, GitKind::Placeable]
        .iter()
        .map(|k| (k.name(), unresolved.get(k).copied().unwrap_or(0)))
        .collect();

    let view = ModuleView {
        module: report.module.clone(),
        area,
        rooms,
        player,
        entry,
        entry_facing,
        entities: descriptors,
        walkmesh: walkmesh.view(),
        polygons,
        cameras,
        audio,
        lighting: area_lighting_view(&are, grass_materials, camera_style, reader.manager.game()),
    };
    let mut thin: Vec<i64> = view
        .polygons
        .iter()
        .map(|p| polygon_width_mm(&p.points))
        .filter(|w| *w < THIN_POLYGON_WIDTH_MM)
        .collect();
    thin.sort_unstable();
    report.degenerate_polygons = thin.iter().filter(|w| **w == 0).count();
    thin.retain(|w| *w > 0);
    report.thin_polygons = thin.len();
    report.thin_polygon_widths_mm = thin;
    // Line of sight (ADR-0024) and blocking (ADR-0015): built from the
    // walkmesh and the doors and placeables as placed here, which the module
    // keeps so a restore builds the same again (ADR-0031 amendment 29).
    let blockers: Vec<GeometryBlocker> = seeds
        .iter()
        .filter(|s| matches!(s.kind, EntityKind::Door | EntityKind::Placeable))
        .map(|s| GeometryBlocker {
            id: s.id,
            kind: s.kind,
            model: s.model.clone(),
            placement: world.placement(s.id),
        })
        .collect();
    let (sight_index, blocking_index) = blocker_indexes(
        &mut reader,
        &walkmesh,
        &view.walkmesh,
        &surface_bytes,
        &surface,
        &blockers,
        &mut report,
    )?;
    let geometry = geometry_digest(&walkmesh, &sight_index, &blocking_index);
    world.set_blocking_index(blocking_index);
    world.set_sight_index(sight_index);
    world.set_module(walkmesh, view, blockers, geometry, display_name);
    world.set_influence_base(read_influence_base(&mut reader));
    // The player leads a party of one until the party system exists
    // (ADR-0014 decision 2).
    world.set_control(ControlState::party_of_one(player));
    // The rules handle (ADR-0022 decision 1): the profile's rules tables,
    // read through the same stack; a missing or malformed table is left
    // empty and counted.
    let rules = cotoroid_rules::RulesTables::load_report(manager);
    report.rules_tables_failed = rules.statuses.iter().filter(|s| !s.is_ok()).count();
    report.rules_tables_loaded = rules.statuses.len() - report.rules_tables_failed;
    let mut rules_tables = rules.tables;
    rules_tables.set_game_traits(manager.game().traits());
    world.set_rules(std::sync::Arc::new(rules_tables));
    // The creatures of the GIT were placed before the rules were read.
    world.settle_placed_force();
    // The player built from a spec gets its granted feats and experience
    // (ADR-0026 decision 4), and a fresh one its level-1 picks (ADR-0044).
    crate::effects::progression::fill_player(&mut world, player, fresh_player);
    // The creatures grow with the player's level (KotOR II) ...
    world.settle_balances();
    // ... and start at their derived maximum less the template's wound.
    world.settle_placed_current();
    // The body of a creature whose row points at another is rebuilt on load,
    // which stores that row (KotOR II).
    world.follow_appearance_pointers();
    // A minigame the area declares (ADR-0041): read for the stand-in.
    let minigame = crate::minigame::read_minigame(&are.fields, &lyt, &mut |name, file| {
        let ty = match file {
            crate::minigame::play::assets::ModelFile::Mdl => ResourceType::Mdl,
            crate::minigame::play::assets::ModelFile::Mdx => ResourceType::Mdx,
        };
        reader.read(name, ty).ok().flatten()
    });
    let minigame_scripts: Vec<String> = minigame
        .as_ref()
        .map(|(d, _)| d.script_names())
        .unwrap_or_default();
    let (minigame_decl, minigame_assets) = match minigame {
        Some((d, a)) => (Some(d), Some(a)),
        None => (None, None),
    };
    world.set_minigame_decl(minigame_decl);
    world.set_minigame_assets(minigame_assets);
    // The area's own presentation flag (ADR-0029 decision 4).
    world.init_area_presentation(
        are.fields
            .get_integer("Unescapable")
            .is_some_and(|v| v != 0),
    );
    // Survival (69a): the area's `NoRest` byte and `regeneration.2da`.
    world.init_no_rest(are.fields.get_integer("NoRest").is_some_and(|v| v != 0));
    // The area's stealth experience (provisional). An original
    // save laid over the content brings its own state, so it is not read then.
    if overlay.is_none() {
        world.init_area_stealth_xp(&are.fields);
    }
    world.set_regen_rates(regen_rates_of(reader.manager));
    world.set_room_force_ratings(room_force_ratings(&lyt, &are));

    // The journal's texts for the player screens (ADR-0038): presentation
    // content, read straight from the stack so the load trace is unchanged.
    world.journal_defs = journal_defs_of(reader.manager);
    // The planet table of the galaxy map (ADR-0040): content, read straight
    // from the stack for the same reason.
    world.planets = planet_table_of(reader.manager);
    world.module_saves = module_save_table_of(reader.manager);
    world.pazaak_decks = pazaak_decks_of(reader.manager);
    world.dialog_pullbacks = dialog_pullbacks_of(reader.manager);
    world.game = reader.manager.game();
    world.shields = shield_table_of(reader.manager);
    world.death_spares = death_spares_of(reader.manager);
    world.minigame.swoop_upgrades = swoop_upgrades;
    world.force_adjust = force_adjust_of(reader.manager);
    // (ADR-0015 amendment 15) The immobile appearances: static, rebuilt by a
    // restore too.
    world.set_immobile_appearances(immobile_table(&mut reader)?);
    // `traps.2da` (ADR-0030 amendment 3): saved with the world, so a restore
    // reads nothing; its scripts load with the module's.
    world.traps.rows = trap_rows_of(reader.manager);
    let trap_scripts: Vec<String> = world
        .traps
        .rows
        .iter()
        .map(|r| r.script.clone())
        .filter(|n| !n.is_empty())
        .collect();

    if options.scripts.mode != ScriptMode::Off {
        let nss = reader.read("nwscript", ResourceType::Nss)?;
        let globalcat = if nss.is_some() {
            reader.read("globalcat", ResourceType::TwoDa)?
        } else {
            None
        };
        // Animation timing for the action queues (ADR-0012 amendment 1).
        // The player's model too: combat rounds read its attack timing
        // (ADR-0022 decision 2).
        let (animations, animation_report) = crate::script::animation::load_for_entities(
            std::iter::once((player, player_model.as_deref()))
                .chain(seeds.iter().map(|s| (s.id, s.model.as_deref()))),
            &mut |name| reader.read(name, ResourceType::Mdl).ok().flatten(),
        );
        let inputs = Inputs {
            nss,
            ifo: &ifo.fields,
            module_tag: ifo.tag.clone().unwrap_or_default(),
            are: &are.fields,
            area_tag: are.tag.clone(),
            entities: seeds,
            globalcat,
            animations,
            animation_report,
            extra_scripts: extra_scripts
                .iter()
                .chain(overlay.iter().flat_map(|o| o.scripts.iter()))
                .chain(minigame_scripts.iter())
                .chain(trap_scripts.iter())
                .map(|n| n.trim().to_ascii_lowercase())
                .collect(),
            // Placed by a fresh load, at the entry point or at an arrival
            // waypoint; not from a save (ADR-0012 amendments 6 and 8).
            player_enters_triggers: overlay.is_none(),
        };
        let mut content = Content {
            reader: &mut reader,
            known: None,
        };
        report.scripts = install(&mut world, inputs, options.scripts, &mut content)?;
        // KotOR II's `SetDisableTransit` switch starts as the area is authored
        // KotOR I's areas have no such field.
        world.set_transit_disabled(
            are.fields
                .get_integer("DisableTransit")
                .is_some_and(|v| v != 0),
        );
        // The templates scripts can create objects from (ADR-0012
        // amendment 5): resolved here with the same functions as the GIT
        // loop above, so a run reads nothing from the stack.
        if report.scripts.enabled {
            let catalog = spawn_catalog::build(
                &mut reader,
                &world,
                &ranges,
                &mut item_loader,
                &mut report.objects,
            )?;
            let plot = plot_table(&mut reader, &mut report.objects)?;
            world.set_object_data(catalog, plot);
            world.set_body_bags(body_bag_table(&mut reader)?);
            world.set_locked_slots(locked_slots_table(&mut reader)?);
            encounters::install(&mut world, reader.manager, &ranges, true);
        }
    } else {
        report.scripts.disabled_reason = Some("scripts are off".into());
    }
    // The party table's creature templates the scripts name, built as spawn
    // kits (ADR-0027 amendment 1), and the exit scripts of the party
    // selection screen.
    party_kits::build(
        &mut world,
        &mut reader,
        &mut item_loader,
        &ranges,
        &mut report,
    )?;
    add_waypoint_tags(&mut world, &mut reader);
    // The templates scripts create items from, and the static item data.
    item_loader.close_over_creates(&world, &mut UtiReads(&mut reader))?;
    report.items = item_loader.finish(&mut world);
    // The kits the trap table names, for a recovered trap (ADR-0030 amendment 3).
    world.add_trap_kit_templates(&mut |name| reader.read(name, ResourceType::Uti).ok().flatten());
    report.reads = reader.reads;
    Ok(LoadedModule { world, report })
}

/// Reads the tags of the waypoint templates the world's scripts can create
/// from. Run wherever programs join the engine, so that a restored world
/// knows the same tags as the one that was saved.
fn add_waypoint_tags(world: &mut World, reader: &mut Reader<'_>) {
    let tags = waypoint_tags(world, reader);
    world.add_waypoint_tags(tags);
}

/// The tags of the waypoint templates the world's scripts can create from
/// (`CreateObject`, ADR-0012 amendment 37), by lowercase template name.
fn waypoint_tags(world: &World, reader: &mut Reader<'_>) -> BTreeMap<String, String> {
    let Some(state) = world.scripts() else {
        return BTreeMap::new();
    };
    let registry = state.engine.registry();
    let Some(routine) = registry.routine_by_name("CreateObject").map(|r| r.id) else {
        return BTreeMap::new();
    };
    let types = crate::script::ObjectTypes::from_registry(registry);
    crate::script::waypoint_names(state.engine.programs().values(), routine, &types)
        .into_iter()
        .filter_map(|name| {
            let key = Reader::key(&name, ResourceType::Utw).ok()?;
            if !reader.exists(key) {
                return None;
            }
            let bytes = reader.read(&name, ResourceType::Utw).ok().flatten()?;
            let gff = Gff::parse(&bytes).ok()?;
            let tag = Blueprint::from_gff(&gff, BlueprintKind::Utw).ok()?.tag?;
            (!tag.trim().is_empty()).then(|| (name, tag.trim().to_owned()))
        })
        .collect()
}

/// The journal's texts from `global.jrl` (ADR-0038); `None` when the stack
/// has no journal or it does not parse. A lookup that is not recorded in a
/// load trace: the texts are presentation, as the talk table is.
fn journal_defs_of(
    manager: &ResourceManager,
) -> Option<std::sync::Arc<crate::player_screens::JournalDefs>> {
    let key = Reader::key("global", ResourceType::Jrl).ok()?;
    let bytes = manager.resolve(&key).ok().flatten()?.bytes;
    let jrl = cotoroid_formats::jrl::Jrl::parse(&bytes).ok()?;
    Some(std::sync::Arc::new(
        crate::player_screens::JournalDefs::from_jrl(&jrl),
    ))
}

/// The planet table (`planetary.2da`) of the galaxy map (ADR-0040); `None` when
/// the stack has none or it does not parse. Presentation content, like the
/// journal texts: a lookup that is not recorded in a load trace.
fn planet_table_of(
    manager: &ResourceManager,
) -> Option<std::sync::Arc<crate::galaxy::PlanetTable>> {
    let key = Reader::key("planetary", ResourceType::TwoDa).ok()?;
    let bytes = manager.resolve(&key).ok().flatten()?.bytes;
    let table = TwoDa::parse(&bytes).ok()?;
    Some(std::sync::Arc::new(crate::galaxy::PlanetTable::from_twoda(
        &table,
    )))
}

/// `modulesave.2da`; `None` when the stack has none or it
/// does not parse. Content read straight from the stack, like the planet table.
fn module_save_table_of(
    manager: &ResourceManager,
) -> Option<std::sync::Arc<crate::module_saves::ModuleSaveTable>> {
    let key = Reader::key("modulesave", ResourceType::TwoDa).ok()?;
    let bytes = manager.resolve(&key).ok().flatten()?.bytes;
    let table = TwoDa::parse(&bytes).ok()?;
    Some(std::sync::Arc::new(
        crate::module_saves::ModuleSaveTable::from_twoda(&table),
    ))
}

/// The rows of `traps.2da` (ADR-0030 amendment 3); empty when the stack has
/// none. Content read straight from the stack, like the planet table.
fn trap_rows_of(manager: &ResourceManager) -> Vec<crate::traps::TrapRow> {
    let Some(key) = Reader::key("traps", ResourceType::TwoDa).ok() else {
        return Vec::new();
    };
    let Some(bytes) = manager.resolve(&key).ok().flatten().map(|r| r.bytes) else {
        return Vec::new();
    };
    TwoDa::parse(&bytes)
        .map(|t| crate::traps::TrapRow::rows_of(&t))
        .unwrap_or_default()
}

/// What a restored world needs read again from the profile that the module
/// load derives from content and a Cotoroid save does not hold (ADR-0031):
/// the templates `CreateObject` makes objects from and the spawn kits.
#[derive(Debug, Clone, Default)]
pub(crate) struct RebuildSpec {
    /// The `CreateObject` templates the saved world had, by kind and
    /// lowercase resref.
    pub(crate) spawn_templates: Vec<(EntityKind, String)>,
    /// The spawn kits the saved world had, by template.
    pub(crate) kits: Vec<String>,
    /// (ADR-0031 amendment 26) A save brought forward: a `CreateObject`
    /// template the profile no longer has is left out instead of refused.
    pub(crate) lenient: bool,
}

/// (ADR-0031 amendment 26) Closes the programs and conversations of a world
/// brought forward over what their new versions name, as the module load
/// does (`script::install`): the scripts `ExecuteScript` hands off to by a
/// constant name, the scripts a conversation names and the conversations a
/// script names, read from the module the manager has selected. What the
/// world already holds is kept as it is.
///
/// The `CreateObject` templates are found again too, by the scan of the
/// module load (ADR-0031 amendment 36): the templates the current build's
/// scan finds in the world's programs, with their hook scripts and
/// conversations. Returns them; the caller adds them to the saved ones.
pub(crate) fn close_brought_forward(
    manager: &ResourceManager,
    nss: &[u8],
    programs: &mut BTreeMap<String, std::sync::Arc<cotoroid_ncs::vm::Program>>,
    dialogues: &mut BTreeMap<String, crate::dialogue::library::LoadedDialogue>,
    conversations: &mut crate::world_save::Conversations,
) -> Vec<(EntityKind, String)> {
    let mut reader = Reader::new(manager);
    let registry = cotoroid_ncs::ActionRegistry::from_nss_bytes(nss).ok();
    let execute = registry
        .as_ref()
        .and_then(|r| r.routine_by_name("ExecuteScript").map(|x| x.id));
    let create = registry
        .as_ref()
        .and_then(|r| r.routine_by_name("CreateObject").map(|x| x.id));
    let types = registry
        .as_ref()
        .map(crate::script::ObjectTypes::from_registry);
    let mut scan = crate::script::SpawnScan::default();
    loop {
        let before = (programs.len(), dialogues.len());
        if let Some(routine) = execute {
            crate::script::close_over_execute(programs, routine, &mut |n| {
                reader.read(n, ResourceType::Ncs).ok().flatten()
            });
        }
        if let (Some(routine), Some(types)) = (create, types.as_ref()) {
            scan.round(
                routine,
                types,
                programs,
                &mut Content {
                    reader: &mut reader,
                    known: None,
                },
            );
        }
        let mut named: std::collections::BTreeSet<String> = dialogues.keys().cloned().collect();
        named.extend(scan.conversations.iter().cloned());
        let (library, _) = crate::script::build_dialogues(
            &named,
            programs,
            &mut Content {
                reader: &mut reader,
                known: Some(&mut *conversations),
            },
        );
        for (name, d) in library.dialogues() {
            dialogues
                .entry(name.clone())
                .or_insert_with(|| d.as_ref().clone());
        }
        if (programs.len(), dialogues.len()) == before {
            break;
        }
    }
    scan.spawnables()
        .into_iter()
        .map(|s| (s.kind, s.name))
        .collect()
}

/// Loads the combat animation reaction catalog from `animations.2da` and `combatanimations.2da`.
fn load_combat_animation_catalog(
    reader: &mut Reader<'_>,
) -> Result<crate::combat::animation::CombatAnimationCatalog, ModuleError> {
    let animations_twoda = reader
        .read("animations", ResourceType::TwoDa)?
        .and_then(|b| TwoDa::parse(&b).ok());
    let combat_twoda = reader
        .read("combatanimations", ResourceType::TwoDa)?
        .and_then(|b| TwoDa::parse(&b).ok());
    let catalog = match (animations_twoda.as_ref(), combat_twoda.as_ref()) {
        (Some(anim), Some(comb)) => {
            crate::combat::animation::CombatAnimationCatalog::from_twodas(anim, comb)
        }
        _ => crate::combat::animation::CombatAnimationCatalog::default(),
    };
    Ok(catalog)
}

/// The signed Force rating of each layout room, by `.lyt` index: the ARE
/// `Rooms` entry of the same name (ASCII case folded), 0 when there is none or
/// it has no rating.
fn room_force_ratings(lyt: &Lyt, are: &Are) -> Vec<i32> {
    lyt.rooms
        .iter()
        .map(|room| {
            let key = room.key();
            are.rooms
                .iter()
                .find(|r| r.name.eq_ignore_ascii_case(&key))
                .and_then(|r| r.force_rating)
                .map_or(0, |v| i32::try_from(v).unwrap_or(0))
        })
        .collect()
}

/// [`room_force_ratings`] of the world's area, read again from the profile
/// (a save holds no content); empty when the area cannot be read.
fn room_force_of_area(world: &World, reader: &mut Reader<'_>) -> Vec<i32> {
    let Some(area) = world.module_view().map(|v| v.area.clone()) else {
        return Vec::new();
    };
    let Some(are) = reader
        .gff(&area, ResourceType::Are)
        .ok()
        .and_then(|g| Are::from_gff(&g).ok())
    else {
        return Vec::new();
    };
    let Some((lyt, _)) = reader
        .read(&area, ResourceType::Lyt)
        .ok()
        .flatten()
        .and_then(|b| Lyt::parse(&b).ok())
    else {
        return Vec::new();
    };
    room_force_ratings(&lyt, &are)
}

/// The declaration and assets of the minigame the world's area declares, read
/// again from the profile; `None` when the area has none or cannot be read.
fn minigame_of_area(
    world: &World,
    reader: &mut Reader<'_>,
) -> Option<(
    crate::minigame::MinigameDecl,
    crate::minigame::play::assets::PlayAssets,
)> {
    let area = world.module_view()?.area.clone();
    let are = Are::from_gff(&reader.gff(&area, ResourceType::Are).ok()?).ok()?;
    let lyt_bytes = reader.read(&area, ResourceType::Lyt).ok()??;
    let (lyt, _) = Lyt::parse(&lyt_bytes).ok()?;
    crate::minigame::read_minigame(&are.fields, &lyt, &mut |name, file| {
        let ty = match file {
            crate::minigame::play::assets::ModelFile::Mdl => ResourceType::Mdl,
            crate::minigame::play::assets::ModelFile::Mdx => ResourceType::Mdx,
        };
        reader.read(name, ty).ok().flatten()
    })
}

/// Builds again, on a world restored from a Cotoroid save, what the module
/// load derived from content: the script state's spawn templates, the
/// world's spawn catalog and `plot.2da`, the descriptors of the objects made
/// at run time, and the party's spawn kits. It calls the same functions the
/// load calls, on the templates the save names (not a new scan of the
/// programs, which now include programs added during the run), with the
/// profile's resources current for this world's module.
///
/// Returns the spawn kit templates that the current module cannot give: a
/// kit carried from an earlier module of the run is built from that module's
/// resources, so the caller builds those again with
/// [`rebuild_spawn_kits`] under each other module of the save.
///
/// # Errors
///
/// [`ModuleError`] when a named `CreateObject` template does not read or
/// parse.
/// The area walkmesh: every non-placeholder room of `lyt` with its WOK
/// (counted in `report`). The module load and a restore build it the same
/// way (ADR-0031 amendment 29).
fn area_walkmesh(
    reader: &mut Reader<'_>,
    lyt: &Lyt,
    surface: &SurfaceTable,
    report: &mut LoadReport,
) -> Result<AreaWalkmesh, ModuleError> {
    let mut woks: Vec<(u32, Walkmesh)> = Vec::new();
    for (index, room) in lyt.rooms.iter().enumerate() {
        let index = u32::try_from(index).unwrap_or(u32::MAX);
        let name = room.key();
        if room.is_placeholder() {
            report.rooms_placeholder += 1;
            continue;
        }
        let Some(bytes) = reader.read(&name, ResourceType::Wok)? else {
            report.rooms_without_walkmesh += 1;
            continue;
        };
        let wok = Walkmesh::parse(&bytes).map_err(|e| ModuleError::Parse {
            key: format!("{name}.wok"),
            message: e.to_string(),
        })?;
        if wok.faces.is_empty() {
            report.rooms_empty_walkmesh += 1;
        }
        woks.push((index, wok));
    }
    let inputs: Vec<RoomWalkmesh<'_>> = woks
        .iter()
        .map(|(room, walkmesh)| RoomWalkmesh {
            room: *room,
            walkmesh,
        })
        .collect();
    Ok(AreaWalkmesh::build(&inputs, surface))
}

/// The sight index (ADR-0024: the walkmesh faces that block sight and the
/// closed walkmesh of every door) and the blocking index (ADR-0015: door and
/// placeable footprints) of `blockers`, as placed at the module load.
fn blocker_indexes(
    reader: &mut Reader<'_>,
    floor: &AreaWalkmesh,
    walkmesh: &cotoroid_protocol::WalkmeshView,
    surface_bytes: &[u8],
    surface: &SurfaceTable,
    blockers: &[GeometryBlocker],
    report: &mut LoadReport,
) -> Result<(SightIndex, BlockingIndex), ModuleError> {
    let sight_table = TwoDa::parse(surface_bytes)
        .map(|t| SightTable::from_twoda(&t))
        .unwrap_or_default();
    let mut sight_index = SightIndex::build(walkmesh, &sight_table, &mut report.perception.sight);
    let mut blocking_index = BlockingIndex::new();
    let see_through = see_through_doors(reader)?;
    for seed in blockers.iter().filter(|s| s.kind == EntityKind::Door) {
        report.perception.sight.doors += 1;
        report.blocking.doors += 1;
        let mesh = match seed.model.as_deref() {
            Some(model) => reader
                .read(&format!("{model}0"), ResourceType::Dwk)?
                .and_then(|b| Walkmesh::parse(&b).ok()),
            None => None,
        };
        let (Some(mesh), Some((at, facing))) = (mesh, seed.placement) else {
            report.perception.sight.doors_without_mesh += 1;
            report.blocking.doors_without_mesh += 1;
            continue;
        };
        report.perception.sight.doors_with_mesh += 1;
        report.blocking.doors_with_mesh += 1;
        // The same parsed walkmesh gives the blocking footprint: the solid
        // faces of the closed door (ADR-0015 amendment 4).
        let solid = report.blocking.solid_triangles(
            BlockerKind::Door,
            surface,
            placed_faces(&mesh, at, facing),
        );
        if let Some(mut footprint) = Footprint::new(seed.id, BlockerKind::Door, &solid) {
            report.blocking.door_footprints += 1;
            footprint.set_see_through(
                seed.model
                    .as_deref()
                    .is_some_and(|m| see_through.contains(&m.to_ascii_lowercase())),
            );
            if footprint.seal(floor, to_mm3(at)[2]) > 0 {
                report.blocking.doors_sealed += 1;
            }
            blocking_index.add(footprint);
        }
        let tris = door_triangles(
            &mesh,
            &sight_table,
            at,
            facing,
            &mut report.perception.sight,
        );
        sight_index.add_door(seed.id, tris);
    }
    for seed in blockers.iter().filter(|s| s.kind == EntityKind::Placeable) {
        report.blocking.placeables += 1;
        let mesh = match seed.model.as_deref() {
            Some(model) => reader
                .read(model, ResourceType::Pwk)?
                .and_then(|b| Walkmesh::parse(&b).ok()),
            None => None,
        };
        let (Some(mesh), Some((at, facing))) = (mesh, seed.placement) else {
            report.blocking.placeables_without_mesh += 1;
            continue;
        };
        report.blocking.placeables_with_mesh += 1;
        let solid = report.blocking.solid_triangles(
            BlockerKind::Placeable,
            surface,
            placed_faces(&mesh, at, facing),
        );
        if let Some(footprint) = Footprint::new(seed.id, BlockerKind::Placeable, &solid) {
            report.blocking.placeable_footprints += 1;
            blocking_index.add(footprint);
        }
    }
    report.blocking.edges = blocking_index.edge_count();
    Ok((sight_index, blocking_index))
}

/// The models of the doors one sees through while they are shut
/// (`genericdoors.2da`, `blocksight` 0), in lower case.
fn see_through_doors(reader: &mut Reader<'_>) -> Result<BTreeSet<String>, ModuleError> {
    let table = reader
        .read("genericdoors", ResourceType::TwoDa)?
        .and_then(|b| TwoDa::parse(&b).ok());
    Ok(table.map_or_else(BTreeSet::new, |t| {
        (0..t.row_count())
            .filter(|&r| t.cell_by_name(r, "blocksight") == Some("0"))
            .filter_map(|r| t.cell_by_name(r, "modelname").map(str::to_ascii_lowercase))
            .collect()
    }))
}

/// The digest of a module's geometry (ADR-0031 amendment 29): the walkmesh,
/// the sight index and the blocking index, as CSB, SHA-256 in hex.
pub(crate) fn geometry_digest(
    walkmesh: &AreaWalkmesh,
    sight: &SightIndex,
    blocking: &BlockingIndex,
) -> String {
    cotoroid_save::native::csb::to_vec(&(walkmesh, sight, blocking))
        .map(|b| sha256_hex(&b))
        .unwrap_or_default()
}

/// The IFO's `Mod_Name`, for `GetModuleName`. KotOR II's modules name
/// themselves with a talk-table reference only, so the text is looked up when
/// a script asks ([`World::module_display_name`]).
fn display_name_of(ifo: &Ifo) -> LocText {
    ifo.name.as_ref().map(LocText::from_loc).unwrap_or_default()
}

/// Builds a restored world's geometry again from the profile (ADR-0031
/// amendment 29): the area walkmesh (and its view), the sight index and the
/// blocking index, which a save leaves out. Returns whether the rebuilt
/// geometry differs from the one the module load recorded; a difference
/// is installed only when `lenient` (bringing the save forward takes the
/// profile's geometry). A world without a recorded digest (migrated from
/// before amendment 29) takes what is built.
pub(crate) fn rebuild_geometry(
    world: &mut World,
    manager: &ResourceManager,
    lenient: bool,
) -> Result<bool, ModuleError> {
    let Some(module) = world.module.clone() else {
        return Ok(false);
    };
    let mut reader = Reader::new(manager);
    let area = module.view.area.clone();
    let lyt_bytes = reader.require(&area, ResourceType::Lyt)?;
    let (lyt, _notes) = Lyt::parse(&lyt_bytes).map_err(|e| ModuleError::Parse {
        key: format!("{area}.lyt"),
        message: e.to_string(),
    })?;
    let surface_bytes = reader.require("surfacemat", ResourceType::TwoDa)?;
    let surface = TwoDa::parse(&surface_bytes)
        .map(|t| SurfaceTable::from_twoda(&t))
        .map_err(|e| ModuleError::Parse {
            key: "surfacemat.2da".into(),
            message: e.to_string(),
        })?;
    let mut report = LoadReport::default();
    let walkmesh = area_walkmesh(&mut reader, &lyt, &surface, &mut report)?;
    let walkmesh_view = walkmesh.view();
    let (sight, blocking) = blocker_indexes(
        &mut reader,
        &walkmesh,
        &walkmesh_view,
        &surface_bytes,
        &surface,
        &module.blockers,
        &mut report,
    )?;
    let digest = geometry_digest(&walkmesh, &sight, &blocking);
    let differs = !module.geometry.is_empty() && digest != module.geometry;
    if differs && !lenient {
        return Ok(true);
    }
    let display_name = reader
        .gff("module", ResourceType::Ifo)
        .ok()
        .and_then(|g| Ifo::from_gff(&g).ok())
        .map(|ifo| display_name_of(&ifo))
        .unwrap_or_default();
    if let Some(module) = world.module.as_mut() {
        let module = std::sync::Arc::make_mut(module);
        module.walkmesh = walkmesh;
        module.display_name = display_name;
        module.influence_base = read_influence_base(&mut reader);
        module.view.walkmesh = walkmesh_view;
        module.geometry = digest;
    }
    world.set_blocking_index(blocking);
    world.set_sight_index(sight);
    Ok(differs)
}

/// Builds a restored world's item table again from the profile (ADR-0031
/// amendment 32), which a save leaves out. Returns whether it differs from
/// the one the module load recorded; a difference is installed only when
/// `lenient` (bringing the save forward takes the profile's table). A world
/// without a recorded digest takes what is built: one migrated from before
/// amendment 32 records its digest, one with no module (never built by a
/// module load) records none.
pub(crate) fn rebuild_item_table(
    world: &mut World,
    manager: &ResourceManager,
    lenient: bool,
) -> Result<bool, ModuleError> {
    let mut reader = Reader::new(manager);
    let table = base_item_table(&mut reader)?.unwrap_or_default();
    let digest = crate::items::table_digest(&table);
    let saved = &world.items.stat.table_digest;
    let differs = !saved.is_empty() && *saved != digest;
    if differs && !lenient {
        return Ok(true);
    }
    // A world no module load built (no module) records no digest, so it
    // re-encodes to the bytes it was restored from; one migrated from
    // before amendment 32 records what was built, as its load would have.
    let digest = if saved.is_empty() && world.module.is_none() {
        String::new()
    } else {
        digest
    };
    if let Some(stat) = std::sync::Arc::get_mut(&mut world.items.stat) {
        stat.table = table;
        stat.table_digest = digest;
    } else {
        world.items.stat = std::sync::Arc::new(crate::items::ItemStatic {
            table,
            table_digest: digest,
            templates: world.items.stat.templates.clone(),
        });
    }
    Ok(differs)
}

/// Reads a restored world's audio track lists again from the profile
/// (ADR-0031 amendment 33), which a save leaves out. Returns whether they
/// differ from the ones the module load recorded; a difference is installed
/// only when `lenient`. A world without a recorded digest (migrated from
/// before amendment 33) takes what is read and records its digest.
pub(crate) fn rebuild_audio_tracks(
    world: &mut World,
    manager: &ResourceManager,
    lenient: bool,
) -> Result<bool, ModuleError> {
    let Some(module) = world.module.as_ref() else {
        return Ok(false);
    };
    let mut reader = Reader::new(manager);
    let mut audio = module.view.audio.clone();
    audio.music_tracks = reader.audio_tracks("ambientmusic")?;
    audio.ambient_tracks = reader.audio_tracks("ambientsound")?;
    let digest = crate::world::audio_tracks_digest(&audio);
    let differs = !module.audio_tracks.is_empty() && module.audio_tracks != digest;
    if differs && !lenient {
        return Ok(true);
    }
    if let Some(module) = world.module.as_mut() {
        let module = std::sync::Arc::make_mut(module);
        module.view.audio = audio;
        module.audio_tracks = digest;
    }
    Ok(differs)
}

pub(crate) fn rebuild_load_content(
    world: &mut World,
    manager: &ResourceManager,
    spec: &RebuildSpec,
    phases: &mut dyn crate::world_save::RestorePhases,
    kits: &mut KitCache,
) -> Result<Vec<String>, ModuleError> {
    phases.mark("load content: tables and names");
    let mut reader = Reader::new(manager);
    // The minigame the area declares and what its real game reads (ADR-0049
    // decision 8): a save holds neither, a kept module needs both again.
    let minigame = minigame_of_area(world, &mut reader);
    world.restore_minigame(minigame);
    let combat_catalog = load_combat_animation_catalog(&mut reader)?;
    world.set_combat_animation_catalog(combat_catalog);
    world.journal_defs = journal_defs_of(manager);
    world.planets = planet_table_of(manager);
    world.module_saves = module_save_table_of(manager);
    world.set_regen_rates(regen_rates_of(manager));
    world.set_room_force_ratings(room_force_of_area(world, &mut reader));
    world.pazaak_decks = pazaak_decks_of(manager);
    world.dialog_pullbacks = dialog_pullbacks_of(manager);
    world.game = manager.game();
    world.shields = shield_table_of(manager);
    world.death_spares = death_spares_of(manager);
    world.minigame.swoop_upgrades = swoop_upgrade_table_of(manager);
    world.force_adjust = force_adjust_of(manager);
    // The names of placeables are content a save does not carry (older saves
    // hold none): read them again from the templates.
    restore_placeable_names(
        world,
        &mut Content {
            reader: &mut reader,
            known: None,
        },
    );
    // Door destination names are content a save does not carry either.
    restore_door_destinations(world, &mut reader);
    if world.script.is_none() {
        return Ok(Vec::new());
    }
    let ranges = reader
        .read("ranges", ResourceType::TwoDa)?
        .and_then(|b| TwoDa::parse(&b).ok())
        .map(|t| RangeTable::from_twoda(&t))
        .unwrap_or_default();
    // The item templates the creatures' lists name are in the world's item
    // data already (the save names them); this loader only reads them again.
    let mut item_loader = ItemLoader::new(
        reader
            .read("baseitems", ResourceType::TwoDa)?
            .and_then(|b| TwoDa::parse(&b).ok())
            .map(|t| BaseItemTable::from_twoda(&t)),
    );
    phases.mark("load content: spawn templates");
    let mut templates = BTreeMap::new();
    if let Some(state) = world.script.as_deref() {
        let mut content = Content {
            reader: &mut reader,
            known: None,
        };
        for (kind, name) in &spec.spawn_templates {
            let Some(blueprint) = content.read_blueprint(*kind, name) else {
                // A save brought forward leaves out a template the profile no
                // longer has (ADR-0031 amendment 26); `CreateObject` then
                // finds none, as for any name the load did not find.
                if spec.lenient {
                    continue;
                }
                return Err(ModuleError::Missing {
                    key: format!("{name} ({kind:?} template)"),
                });
            };
            // A hook binds only to a script of this module, as at the
            // install: the engine may also hold programs a party carried in
            let reader = &*content.reader;
            templates.insert(
                (*kind, name.clone()),
                crate::script::make_spawn_template(*kind, blueprint, &state.engine, &mut |s| {
                    reader.holds_script(s)
                }),
            );
        }
    }
    if let Some(state) = world.script.as_deref_mut() {
        state.spawn_templates = std::sync::Arc::new(templates);
    }
    phases.mark("load content: spawn catalog");
    let mut objects = ObjectsLoadReport::default();
    let catalog =
        spawn_catalog::build(&mut reader, world, &ranges, &mut item_loader, &mut objects)?;
    phases.mark("load content: plot, bags, encounters");
    let plot = plot_table(&mut reader, &mut objects)?;
    world.set_object_data(catalog, plot);
    world.set_body_bags(body_bag_table(&mut reader)?);
    world.set_locked_slots(locked_slots_table(&mut reader)?);
    world.set_immobile_appearances(immobile_table(&mut reader)?);
    encounters::install(world, manager, &ranges, false);
    phases.mark("load content: party kits");
    world.rebuild_created_descriptors();
    let unresolved = party_kits::rebuild(
        world,
        &mut reader,
        &mut item_loader,
        &ranges,
        &spec.kits,
        kits,
    )?;
    add_waypoint_tags(world, &mut reader);
    Ok(unresolved)
}

/// Builds the spawn kits of `templates` again with the profile's resources
/// current for the module the manager has selected. Returns the templates
/// that module cannot give either. Used for the kits that came from another
/// module of the run ([`rebuild_load_content`]).
///
/// # Errors
///
/// [`ModuleError`] when a resource a template needs cannot be read.
pub(crate) fn rebuild_spawn_kits(
    world: &mut World,
    manager: &ResourceManager,
    templates: &[String],
    kits: &mut KitCache,
) -> Result<Vec<String>, ModuleError> {
    if world.script.is_none() || templates.is_empty() {
        return Ok(templates.to_vec());
    }
    let mut reader = Reader::new(manager);
    let ranges = reader
        .read("ranges", ResourceType::TwoDa)?
        .and_then(|b| TwoDa::parse(&b).ok())
        .map(|t| RangeTable::from_twoda(&t))
        .unwrap_or_default();
    let mut item_loader = ItemLoader::new(
        reader
            .read("baseitems", ResourceType::TwoDa)?
            .and_then(|b| TwoDa::parse(&b).ok())
            .map(|t| BaseItemTable::from_twoda(&t)),
    );
    let unresolved = party_kits::rebuild(
        world,
        &mut reader,
        &mut item_loader,
        &ranges,
        templates,
        kits,
    )?;
    add_waypoint_tags(world, &mut reader);
    Ok(unresolved)
}

/// Gives the world the conversations of the module the manager has selected
/// that `scripts` (a companion's hooks) name and the world lacks, with the
/// scripts and conversations those reach (ADR-0027 amendment 27). The module
/// load looks only at the scripts its own objects name. Returns how many
/// conversations were added.
pub(crate) fn adopt_conversations(
    world: &mut World,
    manager: &ResourceManager,
    scripts: &std::collections::BTreeSet<String>,
) -> usize {
    let Some(state) = world.script.as_deref() else {
        return 0;
    };
    let engine = state.engine.clone();
    let execute = engine
        .registry()
        .routine_by_name("ExecuteScript")
        .map(|r| r.id);
    let mut reader = Reader::new(manager);
    let mut named = std::collections::BTreeSet::new();
    for p in
        crate::script::executed_closure(scripts, execute, &|n| engine.program(n).cloned()).values()
    {
        for name in crate::dialogue::library::constants(p) {
            if !state.dialogues.dialogues().contains_key(&name)
                && Reader::key(&name, ResourceType::Dlg).is_ok_and(|k| reader.exists(k))
            {
                named.insert(name);
            }
        }
    }
    if named.is_empty() {
        return 0;
    }
    let mut programs = BTreeMap::new();
    let (library, _) = crate::script::build_dialogues(
        &named,
        &mut programs,
        &mut Content {
            reader: &mut reader,
            known: None,
        },
    );
    if let Some(routine) = execute {
        crate::script::close_over_execute(&mut programs, routine, &mut |n| {
            reader.read(n, ResourceType::Ncs).ok().flatten()
        });
    }
    let Some(state) = world.script.as_deref_mut() else {
        return 0;
    };
    let engine = std::sync::Arc::make_mut(&mut state.engine);
    for (name, program) in programs {
        engine.add_program(&name, program);
    }
    let adopted = std::sync::Arc::make_mut(&mut state.dialogues).adopt_all(&library);
    add_waypoint_tags(world, &mut reader);
    adopted
}

/// The item table of the profile (ADR-0025 decision 4): `baseitems.2da`
/// and the tables item properties, the workbench and the saber crystals
/// read. `None` when the profile has no `baseitems.2da`. The module load
/// and a restore (ADR-0031 amendment 32) both build it here.
fn base_item_table(reader: &mut Reader<'_>) -> Result<Option<BaseItemTable>, ModuleError> {
    let mut base_items = reader
        .read("baseitems", ResourceType::TwoDa)?
        .and_then(|b| TwoDa::parse(&b).ok())
        .map(|t| BaseItemTable::from_twoda(&t));
    if let Some(table) = base_items.as_mut() {
        // The cost tables item properties read.
        let costs = crate::items::restrict::PropCosts::load(&mut |name| {
            Ok::<_, ModuleError>(
                reader
                    .read(name, ResourceType::TwoDa)?
                    .and_then(|b| TwoDa::parse(&b).ok()),
            )
        })?;
        table.set_costs(costs);
        // (68f) The names of item properties.
        let names = crate::items::propnames::PropNames::load(&mut |name| {
            Ok::<_, ModuleError>(
                reader
                    .read(name, ResourceType::TwoDa)?
                    .and_then(|b| TwoDa::parse(&b).ok()),
            )
        })?;
        table.set_names(names);
        // (81) What the immunity and on-hit rows mean.
        let meanings = crate::items::meaning::PropMeanings::load(&mut |name| {
            Ok::<_, ModuleError>(
                reader
                    .read(name, ResourceType::TwoDa)?
                    .and_then(|b| TwoDa::parse(&b).ok()),
            )
        })?;
        table.set_meanings(meanings);
        // (68d) The upgrade items of the workbench.
        let upgrades = reader
            .read("upgrade", ResourceType::TwoDa)?
            .and_then(|b| TwoDa::parse(&b).ok())
            .map(|t| crate::items::upgrades::UpgradeTable::from_twoda(&t))
            .unwrap_or_default();
        table.set_upgrades(upgrades);
        // (ADR-0065) The item creation recipes (KotOR II); none without the
        // table.
        table.set_crafting(craft_tables(reader)?);
        // The colour crystals of the lightsaber workbench
        // and the model variation of each saber they make.
        if let Some(t) = reader
            .read("upcrystals", ResourceType::TwoDa)?
            .and_then(|b| TwoDa::parse(&b).ok())
        {
            let colours = crate::items::upgrades::UpgradeTable::colours_from_twoda(&t, &mut |n| {
                let bytes = reader.read(n, ResourceType::Uti).ok().flatten()?;
                let gff = Gff::parse(&bytes).ok()?;
                cotoroid_formats::uti::Uti::from_gff(&gff)
                    .ok()?
                    .model_variation
            });
            let mut upgrades = table.upgrades().clone();
            upgrades.set_colours(colours);
            table.set_upgrades(upgrades);
        }
    }
    Ok(base_items)
}

/// The recipe tables of a game that crafts: the workbench's
/// default, the lab's, and every other 2DA whose name starts with the
/// workbench table's (what `sOverride2DA` can name; the names are listed from
/// the resource stack, so the engine names none). Empty for a game without
/// crafting.
fn craft_tables(
    reader: &mut Reader<'_>,
) -> Result<crate::items::crafting::CraftTables, ModuleError> {
    use crate::items::crafting::{CraftTables, CraftingTable};
    // The files are KotOR II's: a profile without the workbench table (every
    // KotOR I profile) has no recipes and reads nothing more, so its read
    // manifest is what it was. (The game's traits are not asked: the test
    // module stack is a KotOR I profile.)
    let Some(traits) = cotoroid_resources::GameId::K2.traits().craft else {
        return Ok(CraftTables::default());
    };
    let mut read = |name: &str| -> Result<Option<TwoDa>, ModuleError> {
        Ok(reader
            .read(name, ResourceType::TwoDa)?
            .and_then(|b| TwoDa::parse(&b).ok()))
    };
    let Some(workbench) = read(traits.workbench_table)?.map(|t| CraftingTable::from_twoda(&t))
    else {
        return Ok(CraftTables::default());
    };
    let lab = read(traits.lab_table)?
        .map(|t| CraftingTable::from_lab_twoda(&t))
        .unwrap_or_default();
    let mut names: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    for provider in reader.manager.providers() {
        if let Ok(keys) = provider.keys() {
            for k in keys {
                if k.restype == ResourceType::TwoDa {
                    let name = k.resref.to_string().to_ascii_lowercase();
                    if name.starts_with(traits.workbench_table) && name != traits.workbench_table {
                        names.insert(name);
                    }
                }
            }
        }
    }
    let mut overrides = BTreeMap::new();
    for name in names {
        if let Some(t) = reader
            .read(&name, ResourceType::TwoDa)?
            .and_then(|b| TwoDa::parse(&b).ok())
        {
            overrides.insert(name, CraftingTable::from_twoda(&t));
        }
    }
    Ok(CraftTables {
        workbench,
        lab,
        overrides,
    })
}

/// `plot.2da` (experience by plot name), empty when the profile has none.
fn plot_table(
    reader: &mut Reader<'_>,
    report: &mut ObjectsLoadReport,
) -> Result<crate::spawn::PlotTable, ModuleError> {
    let table = reader
        .read("plot", ResourceType::TwoDa)?
        .and_then(|b| TwoDa::parse(&b).ok())
        .map(|t| crate::spawn::PlotTable::from_twoda(&t));
    report.plot_table_missing = table.is_none();
    report.plot_rows = table.as_ref().map_or(0, crate::spawn::PlotTable::len);
    Ok(table.unwrap_or_default())
}

/// The immobile appearances (ADR-0015 amendment 15); empty when the profile
/// lacks either table.
fn immobile_table(reader: &mut Reader<'_>) -> Result<std::collections::BTreeSet<i64>, ModuleError> {
    let mut parse = |name: &str| -> Result<Option<TwoDa>, ModuleError> {
        Ok(reader
            .read(name, ResourceType::TwoDa)?
            .and_then(|b| TwoDa::parse(&b).ok()))
    };
    let appearance = parse("appearance")?;
    // `creaturespeed.2da` is read only when a row names a `moverate`, as the
    // gait load reads it.
    let names_a_rate = appearance.as_ref().is_some_and(|t| {
        (0..t.row_count()).any(|r| {
            t.cell_by_name(r, "moverate")
                .is_some_and(|v| !v.trim().is_empty() && v.trim() != "****")
        })
    });
    let speeds = if names_a_rate {
        parse("creaturespeed")?
    } else {
        None
    };
    Ok(crate::gait::immobile_appearances(
        appearance.as_ref(),
        speeds.as_ref(),
    ))
}

/// `appearance.2da` `equipslotslocked` (KotOR II): the slot mask of each row
/// that locks any (ADR-0025 amendment 27).
fn locked_slots_table(reader: &mut Reader<'_>) -> Result<BTreeMap<i64, u32>, ModuleError> {
    let table = reader
        .read("appearance", ResourceType::TwoDa)?
        .and_then(|b| TwoDa::parse(&b).ok());
    let mut rows = BTreeMap::new();
    if let Some(t) = table {
        for row in 0..t.row_count() {
            let mask = t
                .cell_by_name(row, "equipslotslocked")
                .and_then(|v| v.trim().parse::<u32>().ok());
            if let Some(mask) = mask.filter(|m| *m != 0) {
                rows.insert(row as i64, mask);
            }
        }
    }
    Ok(rows)
}

/// `bodybag.2da` joined to the `body_bag` column of `appearance.2da` and the
/// models of `placeables.2da` (ADR-0025 amendment 6); empty when the profile
/// has none of them.
fn body_bag_table(reader: &mut Reader<'_>) -> Result<crate::corpse::BodyBagTable, ModuleError> {
    let mut parse = |name: &str| -> Result<Option<TwoDa>, ModuleError> {
        Ok(reader
            .read(name, ResourceType::TwoDa)?
            .and_then(|b| TwoDa::parse(&b).ok()))
    };
    let appearance = parse("appearance")?;
    let bodybag = parse("bodybag")?;
    let placeables = parse("placeables")?;
    Ok(crate::corpse::BodyBagTable::from_twodas(
        appearance.as_ref(),
        bodybag.as_ref(),
        placeables.as_ref(),
    ))
}

/// Trigger and encounter geometry is relative to the object's position, in
/// shipped modules and in original saves of both games (ADR-0053 amendment
/// 2). Spawn points are not: they are world positions.
fn push_polygon(polygons: &mut Vec<PolygonView>, id: EntityId, object: &GitObject, at: Position) {
    if object.geometry.is_empty() {
        return;
    }
    let points = object
        .geometry
        .iter()
        .map(|p| {
            let q = quantise3(*p);
            Position::new(at.x_mm + q.x_mm, at.y_mm + q.y_mm, at.z_mm + q.z_mm)
        })
        .collect();
    polygons.push(PolygonView { entity: id, points });
}

/// `regeneration.2da` (69a): the rates of the survival rules; `None` when the
/// stack has none or it does not parse. Content read straight from the stack.
fn regen_rates_of(manager: &ResourceManager) -> Option<crate::survival::RegenRates> {
    let key = Reader::key("regeneration", ResourceType::TwoDa).ok()?;
    let bytes = manager.resolve(&key).ok().flatten()?.bytes;
    let table = TwoDa::parse(&bytes).ok()?;
    crate::survival::RegenRates::from_twoda(&table)
}

/// `swoopupgrade.2da`; `None` when the stack has none or it
/// does not parse (every level then reads 0). Content read straight from the
/// stack, like the force shields.
fn swoop_upgrade_table_of(
    manager: &ResourceManager,
) -> Option<std::sync::Arc<crate::minigame::SwoopUpgradeTable>> {
    let key = Reader::key("swoopupgrade", ResourceType::TwoDa).ok()?;
    let bytes = manager.resolve(&key).ok().flatten()?.bytes;
    let table = TwoDa::parse(&bytes).ok()?;
    Some(std::sync::Arc::new(
        crate::minigame::SwoopUpgradeTable::from_twoda(&table),
    ))
}

/// The force shields (`forceshields.2da`, ADR-0026 amendment 8); `None` when
/// the stack has none or it does not parse. Content read straight from the
/// stack, like the Pazaak decks.
fn shield_table_of(
    manager: &ResourceManager,
) -> Option<std::sync::Arc<crate::effects::remaining::ShieldTable>> {
    let key = Reader::key("forceshields", ResourceType::TwoDa).ok()?;
    let bytes = manager.resolve(&key).ok().flatten()?.bytes;
    let table = TwoDa::parse(&bytes).ok()?;
    Some(std::sync::Arc::new(
        crate::effects::remaining::ShieldTable::from_twoda(&table),
    ))
}

/// What death leaves on a body (`removefxondeath.2da`, ADR-0026 amendment 51);
/// `None` when the stack has none or it does not parse. Content read straight
/// from the stack, like the force shields.
fn death_spares_of(manager: &ResourceManager) -> Option<crate::effects::death::DeathSpares> {
    let key = Reader::key("removefxondeath", ResourceType::TwoDa).ok()?;
    let bytes = manager.resolve(&key).ok().flatten()?.bytes;
    let table = TwoDa::parse(&bytes).ok()?;
    Some(crate::effects::death::DeathSpares::from_twoda(&table))
}

/// `forceadjust.2da`: the cost multipliers of KotOR II's
/// cast cost; `None` when the stack has none or it does not parse. Content
/// read straight from the stack, like the force shields.
fn force_adjust_of(
    manager: &ResourceManager,
) -> Option<std::sync::Arc<crate::powers::forms::ForceAdjust>> {
    let key = Reader::key("forceadjust", ResourceType::TwoDa).ok()?;
    let bytes = manager.resolve(&key).ok().flatten()?.bytes;
    let table = TwoDa::parse(&bytes).ok()?;
    Some(std::sync::Arc::new(
        crate::powers::forms::ForceAdjust::from_twoda(&table),
    ))
}

/// The opponents' Pazaak decks (`pazaakdecks.2da`, ADR-0043); `None` when the
/// stack has none or it does not parse. Content read straight from the stack,
/// like the planet table.
fn pazaak_decks_of(
    manager: &ResourceManager,
) -> Option<std::sync::Arc<crate::pazaak::cards::DeckTable>> {
    let key = Reader::key("pazaakdecks", ResourceType::TwoDa).ok()?;
    let bytes = manager.resolve(&key).ok().flatten()?.bytes;
    let table = TwoDa::parse(&bytes).ok()?;
    Some(std::sync::Arc::new(
        crate::pazaak::cards::DeckTable::from_twoda(
            &table,
            manager.game().traits().pazaak.special_cards,
        ),
    ))
}

/// `CU_PB_Range` of `dialoganimations.2da` in millimetres by row, for the rows
/// that set one; `None` when the stack has no table, it does
/// not parse or it has no such column. Content read straight from the stack.
fn dialog_pullbacks_of(
    manager: &ResourceManager,
) -> Option<std::sync::Arc<std::collections::BTreeMap<u32, i32>>> {
    let key = Reader::key("dialoganimations", ResourceType::TwoDa).ok()?;
    let bytes = manager.resolve(&key).ok().flatten()?.bytes;
    let table = TwoDa::parse(&bytes).ok()?;
    let column = table.column_index("cu_pb_range")?;
    let rows = (0..table.row_count())
        .filter_map(|row| {
            let mm = crate::dialogue::cameras::pullback_mm(table.cell(row, column)?)?;
            Some((u32::try_from(row).ok()?, mm))
        })
        .collect();
    Some(std::sync::Arc::new(rows))
}

/// Sets the name of every placeable of `world` that has none from its
/// template's `LocName` (a restored world: the save holds no placeable
/// names, and an older one never did).
fn restore_placeable_names(world: &mut World, content: &mut Content<'_, '_>) {
    let todo: Vec<(EntityId, String)> = world
        .module_view()
        .map(|v| {
            v.entities
                .iter()
                .filter(|d| d.kind == EntityKind::Placeable)
                .filter_map(|d| Some((d.id, d.template.clone()?)))
                .collect()
        })
        .unwrap_or_default();
    for (id, template) in todo {
        if world.placeable_name(id).is_some() {
            continue;
        }
        if let Some(blueprint) = content.read_blueprint(EntityKind::Placeable, &template) {
            world.set_placeable_name(
                id,
                crate::ai::CreatureName::from_loc_name(Some(&blueprint.fields), None),
            );
        }
    }
}
/// Sets the destination name of every door of `world` placed by the area's
/// GIT (a restored world: the save holds none), matched by its index in the
/// GIT's door list; the instance's `TransitionDestin`, else its template's.
fn restore_door_destinations(world: &mut World, reader: &mut Reader<'_>) {
    let Some(view) = world.module_view() else {
        return;
    };
    let area = view.area.clone();
    // Triggers too (amendment 10): each kind has its own GIT list and index.
    let doors: BTreeMap<(bool, u32), EntityId> = view
        .entities
        .iter()
        .filter(|d| matches!(d.kind, EntityKind::Door | EntityKind::Trigger))
        .filter_map(|d| Some(((d.kind == EntityKind::Door, d.git_index?), d.id)))
        .collect();
    let Some(git) = reader
        .gff(&area, ResourceType::Git)
        .ok()
        .and_then(|g| Git::from_gff(&g).ok())
    else {
        return;
    };
    for object in git
        .objects
        .iter()
        .filter(|o| matches!(o.kind, GitKind::Door | GitKind::Trigger))
    {
        let is_door = object.kind == GitKind::Door;
        let Some(id) = u32::try_from(object.index)
            .ok()
            .and_then(|i| doors.get(&(is_door, i)).copied())
        else {
            continue;
        };
        let template_type = if is_door {
            ResourceType::Utd
        } else {
            ResourceType::Utt
        };
        let template = object
            .template
            .as_deref()
            .and_then(|name| reader.read(name, template_type).ok().flatten())
            .and_then(|bytes| Gff::parse(&bytes).ok());
        world.set_door_destination(
            id,
            crate::transition::read_destination(
                template.as_ref().map(|g| &g.root),
                Some(&object.fields),
            ),
        );
    }
}

/// The `baseinfluence` of every row of `influence.2da`, by the row's tag
/// The tag is read from the `label` column, or the
/// first column where there is none (provisional: only
/// `baseinfluence`). Empty where the game has no influence drift, the table
/// is absent, or it has no such column.
fn read_influence_base(reader: &mut Reader<'_>) -> BTreeMap<String, i32> {
    let mut out = BTreeMap::new();
    if !reader.manager.game().traits().influence_alignment_drift {
        return out;
    }
    let Some(table) = reader
        .read("influence", ResourceType::TwoDa)
        .ok()
        .flatten()
        .and_then(|b| TwoDa::parse(&b).ok())
    else {
        return out;
    };
    let Some(base) = table.column_index("baseinfluence") else {
        return out;
    };
    let tag = table.column_index("label").unwrap_or(0);
    for row in 0..table.row_count() {
        let (Some(t), Some(v)) = (table.cell(row, tag), table.cell(row, base)) else {
            continue;
        };
        if let Ok(v) = v.trim().parse::<i32>() {
            out.entry(t.trim().to_ascii_lowercase()).or_insert(v);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn poly(points: &[(i64, i64)]) -> Vec<Position> {
        points
            .iter()
            .map(|&(x, y)| Position::new(x, y, 0))
            .collect()
    }

    #[test]
    fn polygon_width_is_the_narrow_side() {
        // A 1000 x 100 mm rectangle is 100 mm wide: thin at 150.
        let r = poly(&[(0, 0), (1_000, 0), (1_000, 100), (0, 100)]);
        assert_eq!(polygon_width_mm(&r), 100);
        assert!(polygon_width_below(&r, THIN_POLYGON_WIDTH_MM));
        // A square of 1 m is not.
        let s = poly(&[(0, 0), (1_000, 0), (1_000, 1_000), (0, 1_000)]);
        assert_eq!(polygon_width_mm(&s), 1_000);
        assert!(!polygon_width_below(&s, THIN_POLYGON_WIDTH_MM));
        // A diagonal strip: width rounded down.
        let d = poly(&[(0, 0), (1_000, 1_000), (1_000, 1_100), (0, 100)]);
        assert_eq!(polygon_width_mm(&d), 70);
        // Degenerate polygons have width 0.
        assert_eq!(polygon_width_mm(&poly(&[(0, 0), (5, 5)])), 0);
        assert_eq!(polygon_width_mm(&poly(&[(0, 0), (5, 5), (10, 10)])), 0);
        assert_eq!(polygon_width_mm(&poly(&[(3, 3), (3, 3), (3, 3)])), 0);
    }

    #[test]
    fn synthetic_module_has_no_thin_or_degenerate_polygons() {
        let m = crate::synthetic::manager().expect("synthetic stack");
        let loaded = load_module(&m, crate::synthetic::SYNTHETIC_MODULE, 0).expect("loads");
        assert_eq!(loaded.report.thin_polygons, 0);
        assert_eq!(loaded.report.degenerate_polygons, 0);
        assert_eq!(
            loaded.world.control().leader(),
            Some(loaded.world.player().expect("player"))
        );
    }

    #[test]
    fn sound_audio_merges_instance_overrides_and_keeps_exo_string_clips() {
        use cotoroid_formats::gff::{Struct, Value};

        let mut template = Struct::new(0);
        let mut template_sound = Struct::new(0);
        template_sound.push("Sound", Value::ExoString("template_voice".into()));
        template.push("Sounds", Value::List(vec![template_sound]));
        template.push("Volume", Value::Byte(80));
        template.push("Interval", Value::Dword(1_500));
        template.push("RandomPosition", Value::Byte(1));
        template.push("RandomRangeX", Value::Float(2.5));
        template.push("RandomRangeY", Value::Float(1.25));
        template.push("Elevation", Value::Float(-0.5));

        let mut instance = Struct::new(0);
        let mut instance_sound = Struct::new(0);
        instance_sound.push("Sound", Value::ExoString("  Instance_Clip ".into()));
        instance.push("Sounds", Value::List(vec![instance_sound]));
        instance.push("Volume", Value::Byte(45));
        instance.push("Looping", Value::Byte(1));

        let id = EntityId::new(9, 2);
        let view = sound_object_audio(Some(&template), &instance, 77, id);
        assert_eq!(view.resources, ["instance_clip"]);
        assert_eq!(view.volume, 45);
        assert_eq!(view.interval_ms, 1_500);
        assert_eq!(view.random_range_x_mm, 2_500);
        assert_eq!(view.random_range_y_mm, 1_250);
        assert_eq!(view.elevation_mm, -500);
        assert!(view.random_position);
        assert!(view.looping);
        assert!(view.active);
        assert_eq!(view.seed, stable_sound_seed(77, id));
        assert_ne!(view.seed, stable_sound_seed(77, EntityId::new(10, 2)));
    }

    #[test]
    fn area_audio_reads_typed_git_defaults_and_optional_track_tables() {
        use cotoroid_formats::gff::{Struct, Value};

        let mut properties = Struct::new(0);
        properties.push("MusicDay", Value::Int(4));
        properties.push("MusicNight", Value::Int(5));
        properties.push("MusicBattle", Value::Int(6));
        properties.push("MusicDelay", Value::Int(12));
        properties.push("AmbientSndDay", Value::Int(7));
        properties.push("AmbientSndNight", Value::Int(8));
        properties.push("AmbientSndDayVol", Value::Int(75));
        properties.push("AmbientSndNitVol", Value::Int(55));
        let git = Git {
            objects: Vec::new(),
            area_properties: Some(properties),
            other_fields: Vec::new(),
            notes: Vec::new(),
        };
        let manager = crate::synthetic::manager().expect("synthetic stack");
        let mut reader = Reader::new(&manager);
        let audio = area_audio_view(&mut reader, &git).expect("area audio");
        assert_eq!(audio.music_day, Some(4));
        assert_eq!(audio.music_night, Some(5));
        assert_eq!(audio.music_battle, Some(6));
        assert_eq!(audio.music_delay, Some(12));
        assert_eq!(audio.ambient_day, Some(7));
        assert_eq!(audio.ambient_night, Some(8));
        assert_eq!(audio.ambient_day_volume, Some(75));
        assert_eq!(audio.ambient_night_volume, Some(55));
        assert!(audio.music_tracks.is_empty());
        assert!(audio.ambient_tracks.is_empty());
    }

    /// ADR-0039 amendment 3: an ARE's `CameraStyle` resolves to a row of
    /// `camerastyle.2da` in fixed point; a missing table, a row out of range
    /// and an unusable cell give `None`, never a failure.
    #[test]
    fn camera_style_resolves_a_row_and_refuses_what_is_unusable() {
        use std::collections::BTreeMap;
        use std::sync::Arc;

        use cotoroid_resources::{MemoryProvider, ProviderKind, SharedProvider};

        let table = b"2DA V2.0\n\nname distance pitch height viewangle\n\
0 DEFAULT 3.2 83 0.45 55\n\
1 OutDoor 6.25 80 2 55\n\
2 Broken **** 80 2 55\n\
3 Negative -1 80 2 55\n"
            .to_vec();
        let mut provider = MemoryProvider::new("camera-style-test", ProviderKind::Override);
        provider.push(
            ResourceKey::parse("camerastyle.2da").expect("resource key"),
            table,
        );
        let mut layers: BTreeMap<ProviderKind, Vec<SharedProvider>> = BTreeMap::new();
        layers.insert(ProviderKind::Override, vec![Arc::new(provider)]);
        let manager = ResourceManager::from_layers(layers).expect("resource manager");
        let mut reader = Reader::new(&manager);
        assert_eq!(
            reader.camera_style(1).expect("reads"),
            Some(AreaCameraStyleView {
                row: 1,
                distance_mm: 6_250,
                height_mm: 2_000,
                pitch_millideg: 80_000,
                view_angle_millideg: 55_000,
            })
        );
        assert_eq!(
            reader.camera_style(0).expect("reads").map(|s| s.height_mm),
            Some(450)
        );
        for row in [2, 3, 4, -1, 1_000] {
            assert_eq!(reader.camera_style(row).expect("reads"), None, "row {row}");
        }
        // Without the table at all (the synthetic stack has none).
        let synthetic = crate::synthetic::manager().expect("synthetic stack");
        let mut reader = Reader::new(&synthetic);
        assert_eq!(reader.camera_style(0).expect("reads"), None);
    }

    #[test]
    fn audio_track_maps_preserve_row_ids_and_drop_empty_resrefs() {
        use std::collections::BTreeMap;
        use std::sync::Arc;

        use cotoroid_resources::{MemoryProvider, ProviderKind, SharedProvider};

        let table = b"2DA V2.0\n\nresource\n0 DayTrack\n1 ****\n".to_vec();
        let mut provider = MemoryProvider::new("audio-map-test", ProviderKind::Override);
        provider.push(
            ResourceKey::parse("ambientmusic.2da").expect("resource key"),
            table,
        );
        let mut layers: BTreeMap<ProviderKind, Vec<SharedProvider>> = BTreeMap::new();
        layers.insert(ProviderKind::Override, vec![Arc::new(provider)]);
        let manager = ResourceManager::from_layers(layers).expect("resource manager");
        let mut reader = Reader::new(&manager);
        assert_eq!(
            reader.audio_tracks("ambientmusic").expect("track map"),
            [
                AudioTrackView {
                    id: 0,
                    resource: Some("daytrack".into()),
                },
                AudioTrackView {
                    id: 1,
                    resource: None,
                },
            ]
        );
    }
}
