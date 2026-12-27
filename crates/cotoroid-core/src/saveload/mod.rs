// SPDX-License-Identifier: GPL-3.0-or-later

//! Worlds started from original saves (ADR-0021, `specs/saves.md` section
//! 12).
//!
//! A save start is a content start with the save laid over it. The world is
//! built through the same module load as a content start
//! ([`crate::module`]), so scripts, the scheduler, dialogue and interaction
//! behave as they do there; the save only changes what goes into that load
//! and what the world holds before tick 1:
//!
//! | Save part | Replaces |
//! |---|---|
//! | the `LASTMODULE` archive's `git` | the content GIT (every object, its position, facing, hit points, open and lock state, hooks and `SWVarTable` locals) |
//! | its `Module.ifo` `Mod_PlayerList[0]` | the player spec: the player's sheet, position, facing and appearance |
//! | its `Module.ifo` `SWVarTable` | the module's locals |
//! | its `git` root `SWVarTable` | the area's locals |
//! | the `ActionList` of its creatures, doors and placeables, the `EventQueue` of its `Module.ifo` | the empty action queues; delayed commands join the scheduler (`queues.rs`) |
//! | `GLOBALVARS.res` | the catalogue's default globals |
//! | `PARTYTABLE.res` `JNL_Entries` | the empty journal |
//! | `PARTYTABLE.res` `PT_GOLD`, `PT_XP_POOL` | nothing (stored in [`PartyRecord`]) |
//! | `PARTYTABLE.res` `GlxyMap` (`GlxyMapPlntMsk`, `GlxyMapSelPnt`, `GlxyMapNumPnts`) | the galaxy map state: the available planets, the selected one (ADR-0040); selectability is not saved by the original and starts clear |
//! | `pifo.ifo` | the player, when the save has no `LASTMODULE` archive |
//! | the `AVAILNPCn` creatures | the party's members, beside the player at the entry point when the save has no `LASTMODULE` archive |
//!
//! The content's IFO and ARE stay (hooks, area name and tag, entry area);
//! everything else the save carries is counted in [`SaveLoadReport`].
//!
//! [`SaveImage`] (in `cotoroid-save`) does every read of the folder; this
//! module only reads the image and the profile's resource stack.

mod apply;
mod objects;
mod queues;
mod report;
mod vitality;

use cotoroid_formats::gff::{FileType, Gff, Struct, Value};
use cotoroid_formats::git::GitKind;
use cotoroid_formats::ifo::Ifo;
use cotoroid_resources::{ResRef, ResourceKey, ResourceManager, ResourceType};
use cotoroid_save::{Part, PartyTable, PlayerSummary, SaveImage};

pub(crate) use objects::inline_template;
mod k2;
pub use k2::check_save_game;
pub use queues::SavedQueuesReport;
pub use report::{
    GlobalsReport, HitPointReport, JournalReport, K2Report, LocalsReport, ModuleStateSource,
    ObjectReport, OverlayStatus, PartyRecord, PartyReport, PlayerNameSource, PlayerReport,
    RunStart, SaveLoadReport,
};
pub use vitality::{VitalityCheck, VitalityRole};

use crate::ai::CreatureName;
use crate::creature::{CreatureSheet, PlayerName, SheetOrigin, SheetReport};
use crate::module::{LoadOptions, LoadedModule, ModuleError, load_module_overlaid};
use crate::party::Standing;
use crate::world::World;

/// What the module load takes from a save (ADR-0021 decision 2).
#[derive(Debug, Clone)]
pub(crate) struct Overlay {
    /// The saved GIT (made readable), replacing the content GIT.
    pub(crate) git: Option<Gff>,
    /// The companions who enter with the player when there is no saved GIT:
    /// they follow the content GIT's own creatures.
    pub(crate) entering: Vec<Struct>,
    /// The saved area, replacing the IFO's entry area.
    pub(crate) area: Option<String>,
    /// The place of each saved object in the content GIT.
    pub(crate) indices: objects::ContentIndices,
    /// The saved player, replacing the player spec.
    pub(crate) player: SavedPlayer,
    /// The scripts its objects' queues and delayed commands go on in.
    pub(crate) scripts: Vec<String>,
}

/// The player as the save describes it.
#[derive(Debug, Clone)]
pub(crate) struct SavedPlayer {
    /// `XPosition`, `YPosition`, `ZPosition` (metres), when all are present
    /// and finite and the struct is the saved module's.
    pub(crate) position: Option<[f32; 3]>,
    /// `XOrientation`, `YOrientation`, likewise.
    pub(crate) direction: Option<[f32; 2]>,
    /// The sheet ([`SheetOrigin::Save`]).
    pub(crate) sheet: CreatureSheet,
    /// `Appearance_Type`.
    pub(crate) appearance: Option<i32>,
}

/// A world started from a save.
#[derive(Debug, Clone)]
pub struct SaveLoaded {
    /// The world at tick 0 and the module load report.
    pub loaded: LoadedModule,
    /// What the save changed and what it carries that is not applied.
    pub report: SaveLoadReport,
    /// The run-header start record.
    pub start: RunStart,
}

/// Why a save cannot start a world.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum SaveLoadError {
    /// `LASTMODULE` is not a valid module name.
    #[error("`{0}` is not a valid module name")]
    BadModuleName(String),
    /// The saved area is not an area of the content module.
    #[error("the saved area `{area}` is not an area of module `{module}`")]
    AreaNotInModule {
        /// The module.
        module: String,
        /// The saved area.
        area: String,
    },
    /// Neither the saved module nor `pifo.ifo` has a player.
    #[error(
        "the save carries no player (no Mod_PlayerList member in its module state or pifo.ifo)"
    )]
    NoPlayer,
    /// The save is of another game than the profile's.
    #[error(
        "the save is a {save} save (its party table carries {save}'s fields) but the profile is {profile}'s: open it with a {save} profile"
    )]
    GameMismatch {
        /// The game the save is of.
        save: &'static str,
        /// The game of the profile.
        profile: &'static str,
    },
    /// The content module did not load.
    #[error("module `{module}` cannot be loaded: {source}")]
    Module {
        /// The module.
        module: String,
        /// The loader's error.
        #[source]
        source: ModuleError,
    },
}

impl SaveLoadError {
    /// A stable short code for reports.
    #[must_use]
    pub fn code(&self) -> String {
        match self {
            Self::BadModuleName(_) => "bad-module-name".into(),
            Self::AreaNotInModule { .. } => "area-not-in-module".into(),
            Self::NoPlayer => "no-player".into(),
            Self::GameMismatch { .. } => "game-mismatch".into(),
            Self::Module { source, .. } => format!("module-load:{}", module_error_code(source)),
        }
    }
}

fn module_error_code(e: &ModuleError) -> &'static str {
    match e {
        ModuleError::BadName(_) => "bad-name",
        ModuleError::Resource { .. } => "resource",
        ModuleError::Missing { .. } => "missing",
        ModuleError::Parse { .. } => "parse",
        ModuleError::View { .. } => "view",
        ModuleError::NoArea => "no-area",
        ModuleError::Scripts(_) => "scripts",
        ModuleError::Player(_) => "player",
        ModuleError::NoWaypoint(_) => "no-waypoint",
    }
}

fn float(s: &Struct, label: &str) -> Option<f32> {
    match s.get(label)? {
        Value::Float(v) if v.is_finite() => Some(*v),
        _ => None,
    }
}

fn summary_pairs(s: &PlayerSummary) -> Vec<(i32, i16)> {
    s.classes.iter().map(|c| (c.class, c.level)).collect()
}

/// The name of the player: `FirstName` and `LastName` of its creature, which
/// hold the text the player typed. KotOR II's party table has the name again
/// (`PT_PCNAME`), used when the creature has none. A companion in the main
/// character's place is named as any creature is, from the talk table.
fn saved_name(
    p: &Struct,
    k2_table: Option<&PartyTable>,
    r: &mut PlayerReport,
) -> Option<PlayerName> {
    let name = CreatureName::from_utc(None, Some(p));
    let stand_in =
        k2_table.is_some() && p.get_integer(cotoroid_save::labels::PLAYER_CREATED) == Some(0);
    if stand_in || name.first.strref.is_some() {
        r.name = PlayerNameSource::Companion;
        return None;
    }
    let typed = |text: Option<String>| text.unwrap_or_default().trim().to_owned();
    let own = PlayerName {
        first: typed(name.first.text),
        last: typed(name.last.text),
    };
    if !own.full().is_empty() {
        r.name = PlayerNameSource::Creature;
        return Some(own);
    }
    let own = PlayerName {
        first: typed(k2_table.and_then(|t| t.player_name.clone())),
        last: String::new(),
    };
    if own.first.is_empty() {
        return None;
    }
    r.name = PlayerNameSource::PartyTable;
    Some(own)
}

/// The saved player: the sheet from the struct through ADR-0019's one sheet
/// type, the classes from the reader's summary.
fn saved_player(
    p: &Struct,
    summary: Option<&PlayerSummary>,
    from_module: bool,
    r: &mut PlayerReport,
) -> SavedPlayer {
    let mut sheet_report = SheetReport::default();
    let mut sheet = CreatureSheet::from_utc(None, Some(p), &mut sheet_report);
    sheet.origin = SheetOrigin::Save;
    if let Some(s) = summary {
        let (from_summary, skipped) = CreatureSheet::from_class_list(summary_pairs(s));
        r.class_list_differs = from_summary.classes != sheet.classes;
        r.class_entries_skipped = skipped;
        sheet.classes = from_summary.classes;
    }
    r.classes = sheet.classes.iter().map(|c| (c.class, c.level)).collect();
    r.sheet = sheet_report;
    let position = from_module
        .then(|| {
            Some([
                float(p, "XPosition")?,
                float(p, "YPosition")?,
                float(p, "ZPosition")?,
            ])
        })
        .flatten();
    let direction = from_module
        .then(|| Some([float(p, "XOrientation")?, float(p, "YOrientation")?]))
        .flatten();
    r.position_from_save = position.is_some();
    r.facing_from_save = direction.is_some();
    let appearance = p
        .get_integer("Appearance_Type")
        .and_then(|v| i32::try_from(v).ok());
    r.appearance_from_save = appearance.is_some();
    SavedPlayer {
        position,
        direction,
        sheet,
        appearance,
    }
}

/// The content module's IFO, when it reads.
fn content_ifo(manager: &ResourceManager) -> Option<Ifo> {
    let key = ResourceKey::new(ResRef::new("module").ok()?, ResourceType::Ifo);
    let bytes = manager.resolve(&key).ok()??.bytes;
    Ifo::from_gff(&Gff::parse(&bytes).ok()?).ok()
}

/// Builds a world from `image` over the content of its `LASTMODULE`.
///
/// The caller makes that module current in `manager` first
/// ([`ResourceManager::set_module_by_name`]), as for a content start. The
/// world's handles follow ADR-0010: the player first, then the saved GIT's
/// objects in kind order and list order.
///
/// # Errors
///
/// [`SaveLoadError`] when the module does not load from the profile, the
/// saved area is not one of its areas, or the save has no player. A save is
/// untrusted input: nothing here panics, and every part that is missing,
/// malformed or not applied yet is counted in the report.
pub fn load_from_save(
    manager: &ResourceManager,
    image: &SaveImage,
    seed: u64,
    options: &LoadOptions,
) -> Result<SaveLoaded, SaveLoadError> {
    let module = image.info.last_module.trim().to_ascii_lowercase();
    if ResRef::new(&module).is_err() {
        return Err(SaveLoadError::BadModuleName(module));
    }
    let mut report = SaveLoadReport {
        module: module.clone(),
        content_hash: image.content_hash.clone(),
        ..SaveLoadReport::default()
    };

    // A save of another game is refused before anything is built.
    k2::check_game(image, manager.game(), &mut report)?;
    let k2_fields = k2::enabled(manager.game());

    let saved = image.module_state.as_ref();
    let module_player = saved
        .and_then(|m| m.ifo.as_ref())
        .and_then(|g| g.root.get_list("Mod_PlayerList"))
        .and_then(|l| l.first());
    report.player.players_in_list = image.module_players;
    let (player_struct, from_module, summary) = match (module_player, &image.pifo_player) {
        (Some(p), _) => {
            report.player.source = "module-ifo";
            if let (Some(a), Some(b)) = (&image.player_summary, &image.pifo_summary) {
                report.player.pifo_differs = Some(a != b);
                report.skip("pifo.player", 1);
            }
            (p, true, image.player_summary.as_ref())
        }
        (None, Some(p)) => {
            report.player.source = "pifo";
            (p, false, image.pifo_summary.as_ref())
        }
        (None, None) => return Err(SaveLoadError::NoPlayer),
    };
    let mut player = saved_player(player_struct, summary, from_module, &mut report.player);
    let k2_table = match &image.party {
        Part::Loaded(t) if k2_fields && t.is_kotor2() => Some(t),
        _ => None,
    };
    player.sheet.name = saved_name(player_struct, k2_table, &mut report.player);

    let mut prepared_party = crate::party::PreparedParty::default();
    let mut indices = objects::ContentIndices::new();
    let mut entering = Vec::new();
    // `saved_git` holds what the save says of the creatures, at the index each
    // has in the GIT the module is loaded with.
    let (git, area, saved_git) = match saved {
        Some(m) => {
            if let Some(ifo) = content_ifo(manager)
                && !ifo.areas.contains(&m.area)
                && ifo.entry_area != m.area
            {
                return Err(SaveLoadError::AreaNotInModule {
                    module,
                    area: m.area.clone(),
                });
            }
            let mut s = objects::sanitize(&m.git, &mut report.objects);
            objects::compare(manager, &m.area, &s.git, &mut report.objects);
            indices = objects::content_indices(manager, &m.area, &s.git);
            // The party's creatures join the saved GIT (ADR-0027 decision 5).
            prepared_party = crate::party::prepare_saved(
                image,
                &mut s.gff,
                Standing {
                    at: player.position,
                    direction: player.direction,
                    entering: false,
                },
                k2_fields,
                &mut report,
            );
            (Some(s.gff.clone()), Some(m.area.clone()), Some(s.gff))
        }
        None => {
            report.module_state = ModuleStateSource::Absent;
            report.notes.push(
                "no saved state for LASTMODULE: the content GIT and entry point are used".into(),
            );
            // The party enters with the player. The save says nothing of the
            // creatures the content places, so a blank stands for each.
            let party = crate::module::entry_point(manager).map(|entry| {
                let mut git = Gff::new(FileType(*b"GIT "));
                git.root.push(
                    GitKind::Creature.list_label(),
                    Value::List(vec![Struct::new(0); entry.creatures]),
                );
                prepared_party = crate::party::prepare_saved(
                    image,
                    &mut git,
                    Standing {
                        at: Some(entry.position),
                        direction: Some(entry.direction),
                        entering: true,
                    },
                    k2_fields,
                    &mut report,
                );
                entering = crate::party::creature_list(&mut git)
                    .and_then(|l| l.get(entry.creatures..))
                    .unwrap_or_default()
                    .to_vec();
                git
            });
            (None, None, party)
        }
    };
    let scripts = git.as_ref().map_or_else(Vec::new, |g| {
        queues::scripts(saved.and_then(|m| m.ifo.as_ref()), g)
    });
    let overlay = Overlay {
        git,
        entering,
        area,
        indices,
        player,
        scripts,
    };
    let loaded = load_module_overlaid(
        manager,
        &module,
        seed,
        options,
        &crate::creature::PlayerSpec::default(),
        Some(&overlay),
    )
    .map_err(|source| SaveLoadError::Module {
        module: module.clone(),
        source,
    })?;
    let LoadedModule {
        mut world,
        report: load_report,
    } = loaded;
    report.area.clone_from(&load_report.area);

    let saved_ifo = saved.and_then(|m| m.ifo.as_ref());
    let saved_git = saved_git.as_ref();
    // A companion in the player's place is named from the talk table.
    if report.player.name == PlayerNameSource::Companion
        && let Some(id) = world.player()
    {
        world.set_creature_name(id, CreatureName::from_utc(None, Some(player_struct)));
    }
    // The module-load scripts of this world run for a loaded
    // save: `GetLoadFromSaveGame` is TRUE until the end of tick 1.
    world.objects.load_from_save = true;
    apply::globals(&mut world, image, &mut report);
    apply::party(&mut world, image, Some(player_struct), &mut report);
    crate::party::apply_saved(&mut world, image, &prepared_party, &mut report);
    k2::party_table(&mut world, image, &mut report);
    k2::puppets(
        &mut world,
        image,
        &prepared_party.puppets,
        player_struct,
        &mut report,
    );
    if saved.is_none() {
        world.saved_puppets_enter();
    }
    k2::creatures(&mut world, saved_git, player_struct, &mut report);
    k2::count_info(image, &mut report);
    apply::player_items(&mut world, image, player_struct, &mut report);
    apply::locals(
        &mut world,
        saved_ifo,
        saved_git,
        Some(player_struct),
        &mut report,
    );
    apply::player_vitality(&mut world, player_struct);
    apply::hit_points(&mut world, saved_git, player_struct, &mut report);
    crate::effects::saved::apply(&mut world, saved_git, player_struct, &mut report);
    crate::party::bench_saved(&mut world, &prepared_party, &mut report);
    // The worn items give what they give: the saved copies of their
    // effects are not applied, and the items of every other creature were
    // switched on when its lists were loaded.
    if let Some(id) = world.player() {
        world.apply_equipped_properties(id);
    }
    if let Some(g) = saved_git {
        apply::restrict_mode(&mut world, g);
        apply::spawn_hooks(&mut world, g, &mut report);
        queues::apply(&mut world, saved_ifo, g, player_struct, &mut report);
        apply::count_module_state(
            saved_ifo,
            g,
            from_module.then_some(player_struct),
            &mut report,
        );
    }
    apply::count_folder(image, &mut report);
    report.vitality = vitality::measure(&world, saved_git, player_struct);

    Ok(SaveLoaded {
        loaded: LoadedModule {
            world,
            report: load_report,
        },
        report,
        start: RunStart::Save {
            content_hash: image.content_hash.clone(),
            module,
        },
    })
}

impl World {
    /// The party facts of a world started from a save (`None` for a
    /// content start or a save without a readable `PARTYTABLE.res`).
    #[must_use]
    pub fn party_record(&self) -> Option<&PartyRecord> {
        self.party_record.as_ref()
    }
}
