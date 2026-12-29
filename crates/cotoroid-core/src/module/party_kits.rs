// SPDX-License-Identifier: GPL-3.0-or-later

//! Building the spawn kits at module load (ADR-0027 amendment 1;
//! `party/spawn.rs` says what a kit is and how it is used).
//!
//! The templates are the ones the loaded scripts name by a string constant
//! at an `AddAvailableNPCByTemplate` call site. The arguments of an engine
//! action are pushed last-to-first, so the template (the second parameter)
//! is the constant two instructions before the `ACTION` and the first
//! parameter's constant sits right before it. The exit scripts of
//! `ShowPartySelectionGUI` (its first parameter, a constant right before the
//! `ACTION`) are loaded into the engine here too: no object names them as a
//! hook, so nothing else would.
//!
//! A kit is built as the loader builds a GIT creature with no instance
//! fields: the same readers, in a scratch world (so the handles and item
//! ids of the real world are untouched). A template that does not load is
//! counted in [`LoadReport::party_kits_failed`], never faked.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use cotoroid_formats::blueprint::{Blueprint, BlueprintKind};
use cotoroid_formats::gff::{Gff, Struct};
use cotoroid_formats::git::GitKind;
use cotoroid_formats::ncs::{Opcode, Operands};
use cotoroid_ncs::vm::Program;
use cotoroid_protocol::{EntityDescriptor, EntityKind, Facing, Position};
use cotoroid_resources::{ProviderId, ResourceKey, ResourceManager, ResourceType};

use super::{Content, HeadOutcome, LoadReport, ModuleError, Reader, UtiReads, resolve_model};
use crate::ai::{CreatureName, KnownTalents};
use crate::creature::{CreatureSheet, SheetReport};
use crate::dialogue::library::DialogueLibrary;
use crate::items::ItemLoader;
use crate::party::spawn::Kit;
use crate::perception::RangeTable;
use crate::script::{
    EntitySeed, close_over_execute, fired_hook, hook_owner, seed_hooks, seed_state,
};
use crate::world::{PLAYER_SPEED_MM_PER_TICK, World};
use crate::world_save::Conversations;

/// What the scan of the loaded programs found.
#[derive(Debug, Default)]
struct Named {
    /// Creature templates at `AddAvailableNPCByTemplate` sites.
    templates: BTreeSet<String>,
    /// The NPC id and template of the sites where both are constants (the
    /// first site in program-name order wins an id).
    slots: BTreeMap<i32, String>,
    /// Exit scripts at `ShowPartySelectionGUI` sites.
    exit_scripts: BTreeSet<String>,
    /// A loaded script calls `ShowGalaxyMap`: the engine's selection script
    /// is loaded too (ADR-0040).
    galaxy_map: bool,
    /// Sites whose template is not a constant.
    computed: usize,
}

fn resref_text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).trim().to_ascii_lowercase()
}

fn scan(world: &World) -> Named {
    let mut named = Named::default();
    let Some(state) = world.script.as_deref() else {
        return named;
    };
    let registry = state.engine.registry();
    let add = registry
        .routine_by_name("AddAvailableNPCByTemplate")
        .map(|r| r.id);
    let add_pup = registry
        .routine_by_name("AddAvailablePUPByTemplate")
        .map(|r| r.id);
    let show = registry
        .routine_by_name("ShowPartySelectionGUI")
        .map(|r| r.id);
    let galaxy = registry.routine_by_name("ShowGalaxyMap").map(|r| r.id);
    let pazaak = registry.routine_by_name("PlayPazaak").map(|r| r.id);
    for program in state.engine.programs().values() {
        let ins = program.instructions();
        for (i, x) in ins.iter().enumerate() {
            let Operands::Action { routine, .. } = &x.operands else {
                continue;
            };
            if x.opcode != Opcode::Action {
                continue;
            }
            let constant = |back: usize| {
                i.checked_sub(back)
                    .and_then(|p| ins.get(p))
                    .and_then(|p| match (&p.opcode, &p.operands) {
                        (Opcode::ConstS, Operands::Str(s)) => Some(resref_text(s)),
                        _ => None,
                    })
                    .filter(|s| !s.is_empty())
            };
            if Some(*routine) == add_pup {
                // A puppet's template: the same constants, no NPC slot hint.
                match constant(2) {
                    Some(t) => {
                        named.templates.insert(t);
                    }
                    None => named.computed += 1,
                }
            } else if Some(*routine) == add {
                match constant(2) {
                    Some(t) => {
                        let npc = i.checked_sub(1).and_then(|p| ins.get(p)).and_then(|p| {
                            match (&p.opcode, &p.operands) {
                                (Opcode::ConstI, Operands::Int(n)) => Some(*n),
                                _ => None,
                            }
                        });
                        if let Some(n) = npc {
                            named.slots.entry(n).or_insert_with(|| t.clone());
                        }
                        named.templates.insert(t);
                    }
                    None => named.computed += 1,
                }
            } else if Some(*routine) == show
                && let Some(s) = constant(1)
            {
                named.exit_scripts.insert(s);
            } else if Some(*routine) == galaxy {
                named.galaxy_map = true;
            } else if Some(*routine) == pazaak
                && let Some(s) = constant(2)
            {
                // The end script is the second parameter, behind the deck row.
                named.exit_scripts.insert(s);
            }
        }
    }
    named
}

/// Builds the kits and loads the exit scripts of `world` (module docs).
/// Called after the scripts are installed and before the item templates are
/// closed, so the items of a kit's creature are part of the module's item
/// data.
pub(super) fn build(
    world: &mut World,
    reader: &mut Reader<'_>,
    item_loader: &mut ItemLoader,
    ranges: &RangeTable,
    report: &mut LoadReport,
) -> Result<(), ModuleError> {
    let mut named = scan(world);
    // The galaxy map's selection script is named by the engine, not by an
    // object or a constant at the call: it is loaded where a loaded script can
    // open the map (ADR-0040), closed over `ExecuteScript` like the rest.
    if named.galaxy_map {
        named
            .exit_scripts
            .insert(crate::galaxy::SELECTION_SCRIPT.to_owned());
    }
    // The map screen's two scripts (the open script that shows the return button,
    // the button's own script) are named by the engine, and the open script
    // is global content, not a script of any module: both are always loaded
    // (ADR-0048 amendment 1). A profile without them loads nothing;
    // a module whose engine has no `SetReturnStrref` (scripts off) reads none.
    let has_return = world.script.as_deref().is_some_and(|s| {
        s.engine
            .registry()
            .routine_by_name("SetReturnStrref")
            .is_some()
    });
    // The engine's map scripts are not exit scripts of a party screen: they are
    // loaded but not counted in `party_exit_scripts`.
    let mut map_scripts = 0;
    if has_return {
        for name in [crate::transit::OPEN_SCRIPT, crate::transit::TRANSIT_SCRIPT] {
            if named.exit_scripts.insert(name.to_owned()) {
                map_scripts += 1;
            }
        }
    }
    // So is the script that follows the notice of an alignment shift
    // (amendment 45).
    if let Some(story) = world.game.traits().alignment_story
        && world.script.is_some()
        && named.exit_scripts.insert(story.notice_script.to_owned())
    {
        map_scripts += 1;
    }
    report.party_kit_sites_computed = named.computed;
    world.party.slot_hints = named.slots.clone();
    if named.templates.is_empty() && named.exit_scripts.is_empty() {
        return Ok(());
    }
    let execute = world
        .script
        .as_deref()
        .and_then(|s| s.engine.registry().routine_by_name("ExecuteScript"))
        .map(|r| r.id);

    // The exit scripts, closed over `ExecuteScript` like every loaded
    // script.
    let mut extra: BTreeMap<String, Arc<Program>> = BTreeMap::new();
    for name in &named.exit_scripts {
        load_program(world, reader, name, &mut extra, false);
    }
    if let Some(routine) = execute {
        let mut read = |n: &str| reader.read(n, ResourceType::Ncs).ok().flatten();
        close_over_execute(&mut extra, routine, &mut read);
    }
    if let Some(state) = world.script.as_deref_mut() {
        let engine = Arc::make_mut(&mut state.engine);
        for (name, program) in &extra {
            engine.add_program(name, program.clone());
        }
    }
    report.party_exit_scripts = named.exit_scripts.len() - map_scripts;

    for template in &named.templates {
        match build_kit(
            world,
            reader,
            item_loader,
            ranges,
            template,
            execute,
            &mut Vec::new(),
            None,
        )? {
            Some(kit) => {
                world.party.kits.insert(template.clone(), Arc::new(kit));
                world.party.stats.kits_built += 1;
            }
            None => {
                world.party.stats.kits_failed += 1;
                report.party_kits_failed.push(template.clone());
            }
        }
    }
    report.party_kits = world.party.kits.len();
    Ok(())
}

/// Builds the kits of `templates` again on a world restored from a Cotoroid
/// save (ADR-0031): the templates the saved world had, not a new scan. The
/// exit scripts and the programs the world gained are in the restored engine
/// already.
///
/// Returns the templates that do not read or parse in the module the reader
/// has current. A kit that came along from an earlier module of the run
/// (`party/carry.rs`) is such a template: the caller builds it again with
/// that module's resources; a template found nowhere is an
/// error for the caller to give.
///
/// # Errors
///
/// [`ModuleError`] when a resource a template needs cannot be read.
pub(super) fn rebuild(
    world: &mut World,
    reader: &mut Reader<'_>,
    item_loader: &mut ItemLoader,
    ranges: &RangeTable,
    templates: &[String],
    cache: &mut KitCache,
) -> Result<Vec<String>, ModuleError> {
    let execute = world
        .script
        .as_deref()
        .and_then(|s| s.engine.registry().routine_by_name("ExecuteScript"))
        .map(|r| r.id);
    let mut unresolved = Vec::new();
    for template in templates {
        let kit = match cache.find(world, reader.manager, template, execute) {
            Some(kit) => {
                cache.hits += 1;
                kit
            }
            None => {
                cache.builds += 1;
                reader.capture();
                let mut probes = Vec::new();
                let built = build_kit(
                    world,
                    reader,
                    item_loader,
                    ranges,
                    template,
                    execute,
                    &mut probes,
                    Some(&mut cache.conversations),
                );
                let mut keys = reader.captured();
                let built = built?.map(Arc::new);
                // What the build took from outside its own reads: the item
                // loader's base item table and the range table.
                for (name, ty) in [
                    ("baseitems", ResourceType::TwoDa),
                    ("ranges", ResourceType::TwoDa),
                ] {
                    if let Ok(key) = Reader::key(name, ty) {
                        keys.insert(key);
                    }
                }
                cache.remember(
                    reader.manager,
                    template,
                    execute,
                    keys,
                    probes,
                    built.clone(),
                );
                built
            }
        };
        match kit {
            Some(kit) => {
                world.party.kits.insert(template.clone(), kit);
            }
            None => unresolved.push(template.clone()),
        }
    }
    Ok(unresolved)
}

/// Party kits built during one save restore, shared by the worlds of the
/// save that would build the same kit.
///
/// A kit is what its template and the resources the build asked for give
/// (each key read, looked up or taken from a reader's cache, and the base
/// item and range tables it was handed), plus whether the engine held each
/// hook script the build did not read. Another world takes a kit built
/// before when every one of those keys is won by the same provider in its
/// module (the same file, so the same bytes) and its engine holds the same
/// hook scripts; otherwise the kit is built again. A provider is a file of
/// the install, which a restore does not change.
#[derive(Debug, Default)]
pub(crate) struct KitCache {
    kits: BTreeMap<String, Vec<CachedKit>>,
    /// The conversations the restore has read, a kit's own among them.
    pub(crate) conversations: Conversations,
    /// Kits taken from the cache.
    pub(crate) hits: usize,
    /// Kits built.
    pub(crate) builds: usize,
}

#[derive(Debug)]
struct CachedKit {
    execute: Option<u16>,
    keys: Vec<(ResourceKey, Option<ProviderId>)>,
    probes: Vec<(String, bool)>,
    kit: Option<Arc<Kit>>,
}

impl KitCache {
    fn find(
        &self,
        world: &World,
        manager: &ResourceManager,
        template: &str,
        execute: Option<u16>,
    ) -> Option<Option<Arc<Kit>>> {
        let engine = world.script.as_deref().map(|s| s.engine.as_ref());
        self.kits.get(template)?.iter().find_map(|c| {
            let same = c.execute == execute
                && c.probes.iter().all(|(script, had)| {
                    engine.is_some_and(|e| e.program(script).is_some()) == *had
                })
                && c.keys.iter().all(|(key, provider)| {
                    manager.winner(key).ok().flatten().as_ref() == provider.as_ref()
                });
            same.then(|| c.kit.clone())
        })
    }

    fn remember(
        &mut self,
        manager: &ResourceManager,
        template: &str,
        execute: Option<u16>,
        keys: BTreeSet<ResourceKey>,
        probes: Vec<(String, bool)>,
        kit: Option<Arc<Kit>>,
    ) {
        let keys = keys
            .into_iter()
            .map(|k| (k, manager.winner(&k).ok().flatten()))
            .collect();
        self.kits
            .entry(template.to_owned())
            .or_default()
            .push(CachedKit {
                execute,
                keys,
                probes,
                kit,
            });
    }
}

/// Reads and decodes script `name` into `into` unless `into` has it
/// already or, when `own` is false, the engine has it. A kit's hook
/// programs are read with `own` true: a kit that is carried to
/// another module, or built again on restore with another engine, must not
/// depend on which programs the engine of the moment happens to hold.
fn load_program(
    world: &World,
    reader: &mut Reader<'_>,
    name: &str,
    into: &mut BTreeMap<String, Arc<Program>>,
    own: bool,
) {
    if into.contains_key(name)
        || (!own
            && world
                .script
                .as_deref()
                .is_some_and(|s| s.engine.program(name).is_some()))
    {
        return;
    }
    if let Some(bytes) = reader.read(name, ResourceType::Ncs).ok().flatten()
        && let Ok(p) = Program::from_bytes(name, &bytes)
    {
        into.insert(name.to_owned(), Arc::new(p));
    }
}

#[allow(clippy::too_many_arguments)]
fn build_kit(
    world: &World,
    reader: &mut Reader<'_>,
    item_loader: &mut ItemLoader,
    ranges: &RangeTable,
    template: &str,
    execute: Option<u16>,
    engine_probes: &mut Vec<(String, bool)>,
    known: Option<&mut Conversations>,
) -> Result<Option<Kit>, ModuleError> {
    let Some(bytes) = reader.read(template, ResourceType::Utc)? else {
        return Ok(None);
    };
    let Some(blueprint) = Gff::parse(&bytes)
        .ok()
        .and_then(|g| Blueprint::from_gff(&g, BlueprintKind::Utc).ok())
    else {
        return Ok(None);
    };
    let resolved = resolve_model(reader, GitKind::Creature, &blueprint)?;
    let model = resolved.body;
    let head = match resolved.head {
        HeadOutcome::Resolved { model, .. } => Some(model),
        _ => None,
    };

    // The creature, as the loader builds a GIT creature that has no instance
    // fields, in a scratch world.
    let instance = Struct::new(0);
    let fields = &blueprint.fields;
    let mut scratch = World::new(0);
    let id = scratch.spawn(
        EntityKind::Creature,
        Position::new(0, 0, 0),
        Facing::default(),
        PLAYER_SPEED_MM_PER_TICK,
        None,
    );
    scratch.set_interactable(
        id,
        crate::interact::read_interactable(EntityKind::Creature, Some(fields), &instance),
    );
    let mut sheets = SheetReport::default();
    let sheet = CreatureSheet::from_utc(Some(fields), Some(&instance), &mut sheets);
    let template_row = fields
        .get_integer("PerceptionRange")
        .and_then(|v| i64::try_from(v).ok());
    let appearance_row = reader
        .cell("appearance", i64::from(sheet.appearance), "perceptiondist")?
        .and_then(|c| c.parse::<i64>().ok());
    let (sight, hearing, _) = ranges.for_creature(template_row, appearance_row);
    scratch.set_perceiver(id, sight, hearing);
    if let Some(speeds) = reader.gait_speeds(i64::from(sheet.appearance))? {
        scratch.set_gait_speeds(id, speeds);
    }
    scratch.set_sheet(id, sheet);
    item_loader.load_object(
        &mut scratch,
        id,
        EntityKind::Creature,
        Some(fields),
        &instance,
        &mut UtiReads(reader),
    )?;

    let tag = blueprint.tag.clone().unwrap_or_default();
    let seed = EntitySeed {
        id,
        kind: EntityKind::Creature,
        tag: tag.clone(),
        template: Some(fields.clone()),
        instance: None,
        model: model.clone(),
    };
    let (mut obj, _) = seed_state(&seed);

    // The hook scripts, loaded when the engine lacks them, and closed over
    // `ExecuteScript`.
    let (hook_fields, _) = seed_hooks(&seed);
    let mut programs: BTreeMap<String, Arc<Program>> = BTreeMap::new();
    for (_, script, _) in &hook_fields {
        load_program(world, reader, script, &mut programs, true);
    }
    if let Some(routine) = execute {
        let mut read = |n: &str| reader.read(n, ResourceType::Ncs).ok().flatten();
        close_over_execute(&mut programs, routine, &mut read);
    }
    let owner = hook_owner(EntityKind::Creature);
    for (label, script, _) in &hook_fields {
        let in_engine = world
            .script
            .as_deref()
            .is_some_and(|s| s.engine.program(script).is_some());
        if !programs.contains_key(script) {
            engine_probes.push((script.clone(), in_engine));
        }
        let loaded = programs.contains_key(script) || in_engine;
        if let (Some(hook), true) = (fired_hook(owner, label), loaded) {
            obj.hooks.entry(hook).or_insert_with(|| script.clone());
        }
    }

    // Its own conversation, with the scripts and conversations that reaches
    // a module may name none of them.
    let mut dialogues = DialogueLibrary::default();
    if let Some(conversation) = obj.conversation.clone() {
        let named = BTreeSet::from([conversation]);
        let (library, _) = crate::script::build_dialogues(
            &named,
            &mut programs,
            &mut Content {
                reader: &mut *reader,
                known,
            },
        );
        dialogues = library;
        if let Some(routine) = execute {
            let mut read = |n: &str| reader.read(n, ResourceType::Ncs).ok().flatten();
            close_over_execute(&mut programs, routine, &mut read);
        }
    }

    let (animations, _) = crate::script::animation::load_for_entities(
        std::iter::once((id, model.as_deref())),
        &mut |name| reader.read(name, ResourceType::Mdl).ok().flatten(),
    );

    let items = scratch.items_of(id);
    let Some(entity) = scratch.entities.remove(&id) else {
        return Ok(None);
    };
    let mut carry = crate::party::spawn::new_carry(entity);
    carry.obj = Some(obj);
    carry.perceiver = Some((sight, hearing));
    carry.animations = animations.get(&id).cloned();
    carry.items = items.into_iter().map(|(_, it)| (None, it)).collect();
    carry.known = Some(KnownTalents::from_utc(Some(fields), Some(&instance)));
    carry.name = Some(CreatureName::from_utc(Some(fields), Some(&instance)));
    carry.descriptor = Some(EntityDescriptor {
        id,
        kind: EntityKind::Creature,
        tag: Some(tag).filter(|t| !t.is_empty()),
        template: Some(template.to_owned()),
        model,
        head,
        git_index: None,
        sound_audio: None,
    });
    Ok(Some(Kit {
        carry,
        programs,
        dialogues,
    }))
}
