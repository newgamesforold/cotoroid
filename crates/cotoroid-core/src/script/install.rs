// SPDX-License-Identifier: GPL-3.0-or-later

//! Building a world's script state at module load (ADR-0012 sections 2
//! and 4).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use cotoroid_formats::gff::Struct;
use cotoroid_formats::scripthooks::{HookOwner, flag, script_fields, sw_var_table};
use cotoroid_formats::twoda::TwoDa;
use cotoroid_ncs::vm::Program;
use cotoroid_protocol::{EntityId, EntityKind, ScriptHook, ScriptObject};

use super::animation::{AnimationLoadReport, ModelAnimations};
use super::engine::{EngineError, ScriptEngine};
use super::execute::close_over_execute;
use super::spawn_scan::{ObjectTypes, SpawnScan};
use super::state::{EventData, Globals, Interner, Job, Locals, ObjState, ScriptState};
use super::{HEARTBEAT_TICKS, ScriptConfig, ScriptMode, ScriptStats};
use crate::dialogue::library::{self as dialogue_library, DialogueContent};
use crate::dialogue::{DialogueLoadReport, DialogueState, DialogueStats};
use crate::geometry::{Point2, polygon_contains};
use crate::world::World;

/// Which hook a content label fires, if the core fires it.
#[must_use]
pub fn fired_hook(owner: HookOwner, label: &str) -> Option<ScriptHook> {
    Some(match (owner, label) {
        (HookOwner::Module, "Mod_OnModLoad") => ScriptHook::ModuleLoad,
        (HookOwner::Module, "Mod_OnClientEntr") => ScriptHook::ClientEnter,
        (HookOwner::Module, "Mod_OnHeartbeat")
        | (
            HookOwner::Area | HookOwner::Door | HookOwner::Placeable | HookOwner::Encounter,
            "OnHeartbeat",
        )
        | (HookOwner::Creature | HookOwner::Trigger, "ScriptHeartbeat") => ScriptHook::Heartbeat,
        (HookOwner::Module, "Mod_OnUsrDefined")
        | (
            HookOwner::Area | HookOwner::Door | HookOwner::Placeable | HookOwner::Encounter,
            "OnUserDefined",
        )
        | (HookOwner::Creature | HookOwner::Trigger, "ScriptUserDefine") => ScriptHook::UserDefined,
        (HookOwner::Creature, "ScriptSpawn") => ScriptHook::Spawn,
        (HookOwner::Area, "OnEnter")
        | (HookOwner::Trigger, "ScriptOnEnter")
        | (HookOwner::Encounter, "OnEntered") => ScriptHook::Enter,
        (HookOwner::Area | HookOwner::Encounter, "OnExit")
        | (HookOwner::Trigger, "ScriptOnExit") => ScriptHook::Exit,
        (HookOwner::Creature, "ScriptDialogue") => ScriptHook::Dialogue,
        (HookOwner::Creature, "ScriptEndDialogu") | (HookOwner::Placeable, "OnEndDialogue") => {
            ScriptHook::EndDialogue
        }
        // Interaction (ADR-0020).
        (HookOwner::Door | HookOwner::Placeable, "OnOpen") => ScriptHook::Open,
        (HookOwner::Door | HookOwner::Placeable, "OnClosed") => ScriptHook::Closed,
        (HookOwner::Door | HookOwner::Placeable, "OnFailToOpen") => ScriptHook::FailToOpen,
        (HookOwner::Placeable, "OnUsed") => ScriptHook::Used,
        // Combat (ADR-0022).
        (HookOwner::Creature, "ScriptAttacked") => ScriptHook::Attacked,
        (HookOwner::Creature, "ScriptDamaged") => ScriptHook::Damaged,
        (HookOwner::Creature, "ScriptDeath") => ScriptHook::Death,
        (HookOwner::Creature, "ScriptEndRound") => ScriptHook::EndRound,
        // Perception (ADR-0024).
        (HookOwner::Creature, "ScriptOnNotice") => ScriptHook::Perception,
        // Items (ADR-0025 amendment 1).
        (HookOwner::Module, "Mod_OnAcquirItem") => ScriptHook::AcquireItem,
        (HookOwner::Module, "Mod_OnUnAqreItem") => ScriptHook::UnacquireItem,
        // Survival (69a, ADR-0027 amendment 8).
        (HookOwner::Module, "Mod_OnPlrDeath") => ScriptHook::PlayerDeath,
        (HookOwner::Door | HookOwner::Placeable, "OnInvDisturbed") => {
            ScriptHook::InventoryDisturbed
        }
        // Force powers (ADR-0028).
        (HookOwner::Creature, "ScriptSpellAt") => ScriptHook::SpellCastAt,
        // Player actions (ADR-0030): the module's item-activation hook, a
        // lock opened, and the hits and the destruction of a bashed door or
        // placeable.
        (HookOwner::Module, "Mod_OnActvtItem") => ScriptHook::ActivateItem,
        (HookOwner::Door | HookOwner::Placeable, "OnUnlock") => ScriptHook::Unlock,
        // Traps (ADR-0030 amendment 3).
        (HookOwner::Door | HookOwner::Placeable | HookOwner::Trigger, "OnTrapTriggered") => {
            ScriptHook::TrapTriggered
        }
        (HookOwner::Door | HookOwner::Placeable | HookOwner::Trigger, "OnDisarm") => {
            ScriptHook::Disarm
        }
        (HookOwner::Door | HookOwner::Placeable, "OnMeleeAttacked") => ScriptHook::Attacked,
        (HookOwner::Door | HookOwner::Placeable, "OnDamaged") => ScriptHook::Damaged,
        (HookOwner::Door | HookOwner::Placeable, "OnDeath") => ScriptHook::Death,
        // A power cast at a door or placeable (ADR-0024 amendment 14).
        (HookOwner::Door | HookOwner::Placeable, "OnSpellCastAt") => ScriptHook::SpellCastAt,
        _ => return None,
    })
}

/// The hook owner of an entity kind.
#[must_use]
pub fn hook_owner(kind: EntityKind) -> HookOwner {
    match kind {
        EntityKind::Creature | EntityKind::Player | EntityKind::Generic => HookOwner::Creature,
        EntityKind::Door => HookOwner::Door,
        EntityKind::Placeable => HookOwner::Placeable,
        EntityKind::Trigger => HookOwner::Trigger,
        EntityKind::Encounter => HookOwner::Encounter,
        EntityKind::Store => HookOwner::Store,
        EntityKind::Sound => HookOwner::Sound,
        _ => HookOwner::Waypoint,
    }
}

/// The script fields of the player's creature (ADR-0027 amendment 9). The
/// player has no template to read them from at a new game; every `PC.utc` of
/// the original saves examined (63 of 63) holds exactly this set, the party
/// routines the companions run with the content's generic damage, block,
/// spell and user hooks. A name the content does not have is left out.
pub(crate) const PLAYER_HOOKS: [(&str, &str); 10] = [
    ("ScriptAttacked", "k_hen_attacked01"),
    ("ScriptDamaged", "k_def_damage01"),
    ("ScriptDialogue", "k_hen_dialogue01"),
    ("ScriptEndRound", "k_hen_combend01"),
    ("ScriptHeartbeat", "k_hen_heartbt01"),
    ("ScriptOnBlocked", "k_def_blocked01"),
    ("ScriptOnNotice", "k_hen_percept01"),
    ("ScriptSpawn", "k_hen_spawn01"),
    ("ScriptSpellAt", "k_def_spellat01"),
    ("ScriptUserDefine", "k_def_userdef01"),
];

/// One hook field found at load.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HookRecord {
    /// Owner kind (`module`, `area`, `creature`, ...).
    pub owner: &'static str,
    /// The entity, for entity hooks.
    pub entity: Option<EntityId>,
    /// The field label.
    pub label: &'static str,
    /// The script resref.
    pub script: String,
    /// The core fires this hook.
    pub fired: bool,
    /// The script is in the stack and decoded.
    pub loaded: bool,
    /// The field came from the GIT instance (overriding the template).
    pub from_instance: bool,
}

/// What script loading found (counts and resref names only).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScriptLoadReport {
    /// Scripts run in this world.
    pub enabled: bool,
    /// Why not, when disabled.
    pub disabled_reason: Option<String>,
    /// Fingerprint of the profile's `nwscript.nss` (hex).
    pub fingerprint: Option<String>,
    /// Routines in the registry.
    pub routines: usize,
    /// Routines with a core handler.
    pub implemented: usize,
    /// Of those, handled by the core itself.
    pub implemented_core: usize,
    /// Of those, handled by the world-free handlers of `cotoroid-ncs`
    /// (routines the core also handles are counted under `implemented_core`).
    pub implemented_world_free: usize,
    /// World-free handlers of `cotoroid-ncs` whose routine this
    /// `nwscript.nss` does not declare.
    pub world_free_extra: usize,
    /// Routines served by a world-free handler that take a
    /// `location` or an `event` argument (should be empty; see `engine.rs`).
    pub location_event_hazards: Vec<String>,
    /// What reading the entity models' animation timing found.
    pub animations: AnimationLoadReport,
    /// Every hook field found, in object order then label order.
    pub hooks: Vec<HookRecord>,
    /// Distinct scripts named by hooks.
    pub scripts_named: usize,
    /// Of those, decoded and loaded.
    pub scripts_loaded: usize,
    /// Named but not in the stack.
    pub scripts_missing: Vec<String>,
    /// In the stack but not decodable.
    pub scripts_unreadable: Vec<String>,
    /// Hook labels stored with a wrong type.
    pub mistyped_hooks: usize,
    /// `globalcat.2da` rows by type (`number`, `boolean`, `string`, other).
    pub globals: BTreeMap<String, usize>,
    /// Objects whose GIT entry or template carries an `SWVarTable`.
    pub var_tables: usize,
    /// Jobs queued for tick 1 and the first heartbeat round.
    pub queued_at_load: usize,
    /// Trigger/encounter polygons and who starts inside them.
    pub polygons: usize,
    /// Occupants already inside a polygon at load (no `OnEnter` for them).
    pub inside_at_load: usize,
    /// The conversations loaded with the module (ADR-0018).
    pub dialogues: DialogueLoadReport,
    /// What closing the loaded scripts over `ExecuteScript` found (ADR-0012
    /// amendment 4).
    pub execute: super::execute::ExecuteLoadReport,
    /// What the scan for `CreateObject` templates found (ADR-0012
    /// amendment 5).
    pub spawn: super::spawn_scan::SpawnLoadReport,
}

/// The module's content as script loading reads it.
pub(crate) trait ScriptContent {
    /// A script's bytes.
    fn read_ncs(&mut self, name: &str) -> Option<Vec<u8>>;
    /// A conversation's bytes.
    fn read_dlg(&mut self, name: &str) -> Option<Vec<u8>>;
    /// The conversation as read before, when the content remembers it; the
    /// default remembers none.
    fn known_dialogue(&mut self, _name: &str) -> Option<Arc<dialogue_library::LoadedDialogue>> {
        None
    }
    /// Whether the stack holds a conversation of this name (not recorded as
    /// a read).
    fn dlg_exists(&mut self, name: &str) -> bool;
    /// A WAV's length in milliseconds, from its header.
    fn wav_ms(&mut self, name: &str) -> Option<u64>;
    /// A 2DA's bytes; the default has none.
    fn read_2da(&mut self, _name: &str) -> Option<Vec<u8>> {
        None
    }
    /// The parsed template (`UTC`, `UTP`, ...) of this kind and name, or
    /// `None` when the stack lacks it or it does not parse (ADR-0012
    /// amendment 5).
    fn read_blueprint(
        &mut self,
        kind: EntityKind,
        name: &str,
    ) -> Option<cotoroid_formats::blueprint::Blueprint>;
    /// Whether the stack holds a template of this kind and name (not
    /// recorded as a read).
    fn blueprint_exists(&mut self, kind: EntityKind, name: &str) -> bool;
    /// The templates of this kind the stack holds whose names end in
    /// `suffix`, sorted (a listing; nothing is read).
    fn blueprints_ending(&mut self, _kind: EntityKind, _suffix: &str) -> Vec<String> {
        Vec::new()
    }
    /// A model's bytes (`<name>.mdl`); the default has none.
    fn read_mdl(&mut self, _name: &str) -> Option<Vec<u8>> {
        None
    }
}

struct Adapter<'a>(&'a mut dyn ScriptContent);

impl DialogueContent for Adapter<'_> {
    fn read_dlg(&mut self, name: &str) -> Option<Vec<u8>> {
        self.0.read_dlg(name)
    }
    fn known_dialogue(&mut self, name: &str) -> Option<Arc<dialogue_library::LoadedDialogue>> {
        self.0.known_dialogue(name)
    }
    fn dlg_exists(&mut self, name: &str) -> bool {
        self.0.dlg_exists(name)
    }
    fn read_ncs(&mut self, name: &str) -> Option<Vec<u8>> {
        self.0.read_ncs(name)
    }
    fn wav_ms(&mut self, name: &str) -> Option<u64> {
        self.0.wav_ms(name)
    }
    fn read_2da(&mut self, name: &str) -> Option<Vec<u8>> {
        self.0.read_2da(name)
    }
    fn model_animations(&mut self, name: &str) -> Option<Arc<ModelAnimations>> {
        super::animation::model_animations_of(name, &mut |m| self.0.read_mdl(m))
    }
    fn read_mdl(&mut self, name: &str) -> Option<Vec<u8>> {
        self.0.read_mdl(name)
    }
}

/// The library of `named` closed over the programs in `programs` (a spawn
/// kit's conversations).
pub(crate) fn build_dialogues(
    named: &BTreeSet<String>,
    programs: &mut BTreeMap<String, Arc<cotoroid_ncs::vm::Program>>,
    content: &mut dyn ScriptContent,
) -> (dialogue_library::DialogueLibrary, DialogueLoadReport) {
    dialogue_library::build(named, programs, BTreeMap::new(), &mut Adapter(content))
}

/// The `Conversation` field of an object: the GIT instance's, else the
/// template's (lowercase).
fn conversation_of(seed: &EntitySeed) -> Option<String> {
    let read = |s: &Struct| {
        s.get_resref("Conversation")
            .map(|r| r.as_str().trim().to_ascii_lowercase())
            .filter(|r| !r.is_empty())
    };
    seed.instance
        .as_ref()
        .and_then(read)
        .or_else(|| seed.template.as_ref().and_then(read))
}

/// The script-relevant inputs of one entity.
#[derive(Debug, Clone)]
pub(crate) struct EntitySeed {
    pub(crate) id: EntityId,
    pub(crate) kind: EntityKind,
    pub(crate) tag: String,
    pub(crate) template: Option<Struct>,
    pub(crate) instance: Option<Struct>,
    /// The entity's model resref (lowercase), when content resolved one.
    pub(crate) model: Option<String>,
}

/// Inputs of [`install`].
pub(crate) struct Inputs<'a> {
    pub(crate) nss: Option<Vec<u8>>,
    pub(crate) ifo: &'a Struct,
    pub(crate) module_tag: String,
    pub(crate) are: &'a Struct,
    pub(crate) area_tag: String,
    pub(crate) entities: Vec<EntitySeed>,
    pub(crate) globalcat: Option<Vec<u8>>,
    /// Animation timing per entity (from the models' MDLs).
    pub(crate) animations: BTreeMap<EntityId, Arc<ModelAnimations>>,
    /// What reading it found.
    pub(crate) animation_report: AnimationLoadReport,
    /// Scripts to load as if a hook named them (tools and tests; lowercase).
    pub(crate) extra_scripts: Vec<String>,
    /// The player was placed by a fresh load, at the module's entry point
    /// or at an arrival waypoint (not from a save): it enters the polygons
    /// it stands in on the first trigger phase, except the ones that link
    /// to another module (ADR-0012 amendments 6 and 8).
    pub(crate) player_enters_triggers: bool,
}

/// The spawn template of a blueprint: the parsed template and the script
/// state a new object starts with (tag, flags, locals, conversation, and the
/// hooks whose scripts `engine` has loaded and `own` says the template's
/// module holds). The install and the restore of a Cotoroid save (ADR-0031)
/// both call this, so a restored template is the installed one.
///
/// At the install the engine holds the module's own programs only, and `own`
/// is always true. A party that enters the module later merges in the
/// programs it carries ([`ScriptEngine::merge_programs`]), so the restore's
/// engine may hold a hook script the module does not: `own` then checks the
/// module's resources, and the template is bound as the install bound it (a
/// template may name a script that only another module of the same planet
/// holds).
pub(crate) fn make_spawn_template(
    kind: EntityKind,
    blueprint: cotoroid_formats::blueprint::Blueprint,
    engine: &ScriptEngine,
    own: &mut dyn FnMut(&str) -> bool,
) -> super::state::SpawnTemplate {
    let seed = EntitySeed {
        id: EntityId::new(u32::MAX, 0),
        kind,
        tag: blueprint.tag.clone().unwrap_or_default(),
        template: Some(blueprint.fields.clone()),
        instance: None,
        model: None,
    };
    let (mut object, _) = seed_state(&seed);
    let owner = hook_owner(kind);
    for field in script_fields(&blueprint.fields, owner).fields {
        let script = field.resref.trim().to_ascii_lowercase();
        if let Some(hook) = fired_hook(owner, field.label)
            && engine.program(&script).is_some()
            && own(&script)
        {
            object.hooks.entry(hook).or_insert(script);
        }
    }
    super::state::SpawnTemplate { blueprint, object }
}

/// The hook fields of an entity as `(label, script, from_instance)` in the
/// owner's label order (template first, instance fields replace them by
/// label), and how many hook fields were mistyped.
pub(crate) fn seed_hooks(seed: &EntitySeed) -> (Vec<(&'static str, String, bool)>, usize) {
    let owner = hook_owner(seed.kind);
    let mut mistyped = 0;
    let mut by_label: BTreeMap<&'static str, (String, bool)> = BTreeMap::new();
    if let Some(t) = &seed.template {
        let f = script_fields(t, owner);
        mistyped += f.mistyped.len();
        for x in f.fields {
            by_label.insert(x.label, (x.resref, false));
        }
    }
    if let Some(i) = &seed.instance {
        let f = script_fields(i, owner);
        mistyped += f.mistyped.len();
        for x in f.fields {
            by_label.insert(x.label, (x.resref, true));
        }
    }
    // Keep label order of the owner's list.
    let fields = owner
        .labels()
        .iter()
        .filter_map(|l| by_label.remove(l).map(|(r, inst)| (*l, r, inst)))
        .collect();
    (fields, mistyped)
}

/// A static placeable is plot. Applied where a placeable is
/// made (module install and spawn), outside the spawn template's state, so
/// the template a Cotoroid save fingerprints is unchanged.
pub(crate) fn static_forces_plot(
    o: &mut ObjState,
    kind: EntityKind,
    template: Option<&cotoroid_formats::gff::Struct>,
    instance: Option<&cotoroid_formats::gff::Struct>,
) {
    if kind == EntityKind::Placeable {
        let empty = cotoroid_formats::gff::Struct::new(0);
        o.plot |= crate::interact::placeable_is_static(template, instance.unwrap_or(&empty));
    }
}

/// The script state of one entity at load: its tag, flags, conversation and
/// locals (the hooks are added by the caller). The flag says whether the
/// object carried a variable table. It is the one place a placed object and
/// an object made at run time (ADR-0012 amendment 5) are alike.
pub(crate) fn seed_state(seed: &EntitySeed) -> (ObjState, bool) {
    let mut o = ObjState::new(seed.tag.clone());
    let read_flag = |label: &str| {
        seed.instance
            .as_ref()
            .and_then(|s| flag(s, label))
            .or_else(|| seed.template.as_ref().and_then(|s| flag(s, label)))
            .unwrap_or(false)
    };
    // `Static` forcing `Plot` is applied where an object is
    // made (`static_forces_plot`), not here: this state is also the spawn
    // template that a Cotoroid save fingerprints, which must not change.
    o.plot = read_flag("Plot");
    o.min_one_hp = read_flag("Min1HP");
    o.locked = read_flag("Locked");
    // An encounter placed inactive (UTE `Active` 0) starts silent; the field
    // is absent for every other kind and for an encounter that says nothing
    // (active).
    if seed.kind == EntityKind::Encounter {
        let active = seed
            .instance
            .as_ref()
            .and_then(|s| flag(s, "Active"))
            .or_else(|| seed.template.as_ref().and_then(|s| flag(s, "Active")))
            .unwrap_or(true);
        o.encounter_inactive = !active;
    }
    o.conversation = conversation_of(seed);
    let locals = seed
        .instance
        .as_ref()
        .and_then(locals_of)
        .or_else(|| seed.template.as_ref().and_then(locals_of));
    let has_locals = locals.is_some();
    if let Some(l) = locals {
        o.locals = l;
    }
    (o, has_locals)
}

fn locals_of(s: &Struct) -> Option<Locals> {
    sw_var_table(s).map(|t| Locals::from_table(&t))
}

fn globals_from(bytes: Option<&[u8]>, report: &mut ScriptLoadReport) -> Globals {
    let mut g = Globals::default();
    let Some(table) = bytes.and_then(|b| TwoDa::parse(b).ok()) else {
        return g;
    };
    for row in 0..table.row_count() {
        let name = table
            .cell_by_name(row, "name")
            .map(|n| n.trim().to_ascii_lowercase())
            .filter(|n| !n.is_empty() && n != "****");
        let ty = table
            .cell_by_name(row, "type")
            .map(|t| t.trim().to_ascii_lowercase())
            .unwrap_or_default();
        let Some(name) = name else {
            *report.globals.entry("unnamed".into()).or_insert(0) += 1;
            continue;
        };
        let key = match ty.as_str() {
            "number" => {
                g.numbers.insert(name, 0);
                "number"
            }
            "boolean" => {
                g.booleans.insert(name, false);
                "boolean"
            }
            "string" => {
                g.strings.insert(name, Default::default());
                "string"
            }
            _ => "other",
        };
        *report.globals.entry(key.into()).or_insert(0) += 1;
    }
    g
}

/// Builds the script state of `world` and queues the load events. `content`
/// reads scripts, conversations and voice-over headers from the stack.
///
/// # Errors
///
/// [`EngineError`] when `nwscript.nss` does not parse or the core's handlers
/// do not fit it.
pub(crate) fn install(
    world: &mut World,
    inputs: Inputs<'_>,
    config: ScriptConfig,
    content: &mut dyn ScriptContent,
) -> Result<ScriptLoadReport, EngineError> {
    let mut report = ScriptLoadReport::default();
    if config.mode == ScriptMode::Off {
        report.disabled_reason = Some("scripts are off".into());
        return Ok(report);
    }
    let Some(nss) = inputs.nss else {
        report.disabled_reason = Some("no nwscript.nss in the resource stack".into());
        return Ok(report);
    };

    // Hook fields: template first, then GIT-instance fields replace them by
    // label (KotOR.js; ADR-0012 section 2).
    struct Found {
        object: ScriptObject,
        owner: HookOwner,
        fields: Vec<(&'static str, String, bool)>,
    }
    let mut found = Vec::new();
    let module_fields = script_fields(inputs.ifo, HookOwner::Module);
    let area_fields = script_fields(inputs.are, HookOwner::Area);
    report.mistyped_hooks += module_fields.mistyped.len() + area_fields.mistyped.len();
    found.push(Found {
        object: ScriptObject::Module,
        owner: HookOwner::Module,
        fields: module_fields
            .fields
            .into_iter()
            .map(|f| (f.label, f.resref, false))
            .collect(),
    });
    found.push(Found {
        object: ScriptObject::Area,
        owner: HookOwner::Area,
        fields: area_fields
            .fields
            .into_iter()
            .map(|f| (f.label, f.resref, false))
            .collect(),
    });
    for seed in &inputs.entities {
        let owner = hook_owner(seed.kind);
        let (fields, mistyped) = seed_hooks(seed);
        report.mistyped_hooks += mistyped;
        found.push(Found {
            object: ScriptObject::Entity(seed.id),
            owner,
            fields,
        });
    }

    // The player's creature runs the party routines too (ADR-0027
    // amendment 9), as far as the content has them.
    if let Some(player) = world.player() {
        let mut fields = Vec::new();
        for (label, script) in PLAYER_HOOKS {
            if content.read_ncs(script).is_some() {
                fields.push((label, script.to_owned(), false));
            }
        }
        found.push(Found {
            object: ScriptObject::Entity(player),
            owner: HookOwner::Creature,
            fields,
        });
    }

    // Load every named script once, with the impact scripts the profile's
    // `spells.2da` names (ADR-0028).
    let mut names: BTreeSet<String> = found
        .iter()
        .flat_map(|f| f.fields.iter().map(|x| x.1.clone()))
        .collect();
    if let Some(rules) = world.rules.as_deref() {
        names.extend(crate::powers::impact_scripts(rules));
    }
    names.extend(inputs.extra_scripts.iter().cloned());
    report.scripts_named = names.len();
    let mut programs = BTreeMap::new();
    for name in &names {
        match content.read_ncs(name) {
            None => report.scripts_missing.push(name.clone()),
            Some(bytes) => match Program::from_bytes(name, &bytes) {
                Ok(p) => {
                    programs.insert(name.clone(), Arc::new(p));
                }
                Err(_) => report.scripts_unreadable.push(name.clone()),
            },
        }
    }
    report.scripts_loaded = programs.len();

    // The conversations the objects can start, closed over the scripts
    // they name (ADR-0018 decision 2).
    let mut named: BTreeSet<String> = inputs.entities.iter().filter_map(conversation_of).collect();
    let cameras: BTreeMap<i32, EntityId> = inputs
        .entities
        .iter()
        .filter(|s| s.kind == EntityKind::Camera)
        .filter_map(|s| {
            let id = s.instance.as_ref()?.get_integer("CameraID")?;
            Some((i32::try_from(id).ok()?, s.id))
        })
        .collect();
    // The conversations and the scripts that scripts hand off to through
    // `ExecuteScript` with a constant name (ADR-0012 amendment 4), closed
    // over each other: a conversation's scripts can hand off to a script
    // that names another conversation. Each round adds programs or ends.
    let registry = cotoroid_ncs::ActionRegistry::from_nss_bytes(&nss).ok();
    let execute_routine = registry
        .as_ref()
        .and_then(|r| r.routine_by_name("ExecuteScript").map(|x| x.id));
    // The templates `CreateObject` can make are found the same way, with
    // their hook scripts and conversations (ADR-0012 amendment 5).
    let create_routine = registry
        .as_ref()
        .and_then(|r| r.routine_by_name("CreateObject").map(|x| x.id));
    let object_types = registry.as_ref().map(ObjectTypes::from_registry);
    let mut scan = SpawnScan::default();
    // The creatures encounters can make: their scripts and conversations
    // come with them, without making them `CreateObject` templates.
    scan.add_encounter_roots(
        inputs
            .entities
            .iter()
            .filter(|s| s.kind == EntityKind::Encounter)
            .filter_map(|s| s.template.as_ref()?.get_list("CreatureList"))
            .flatten()
            .filter_map(|c| Some(c.get_resref("ResRef")?.as_str().trim().to_ascii_lowercase()))
            .filter(|n| !n.is_empty()),
        content,
    );
    let mut execute_loaded = 0;
    let (dialogues, dialogue_report) = loop {
        let before = programs.len();
        if let Some(routine) = execute_routine {
            let round = close_over_execute(&mut programs, routine, &mut |n| content.read_ncs(n));
            execute_loaded += round.loaded;
            report.execute = round;
        }
        if let (Some(routine), Some(types)) = (create_routine, object_types) {
            scan.round(routine, &types, &mut programs, content);
            named.extend(scan.conversations.iter().cloned());
        }
        let built = dialogue_library::build(
            &named,
            &mut programs,
            cameras.clone(),
            &mut Adapter(content),
        );
        if programs.len() == before || (execute_routine.is_none() && create_routine.is_none()) {
            break built;
        }
    };
    report.execute.loaded = execute_loaded;
    report.dialogues = dialogue_report;
    report.spawn = scan.report.clone();

    let engine = ScriptEngine::new(&nss, programs)?;
    report.enabled = true;
    report.fingerprint = Some(engine.fingerprint().to_hex());
    report.routines = engine.registry().routines().len();
    report.implemented = engine.implemented_count();
    report.implemented_core = engine.bound_count();
    report.implemented_world_free = engine.world_free_count();
    report.world_free_extra = engine.world_free_extra();
    report.location_event_hazards = engine.location_event_hazards().to_vec();
    report.animations = inputs.animation_report;

    let mut globals_report = ScriptLoadReport::default();
    let globals = globals_from(inputs.globalcat.as_deref(), &mut globals_report);
    report.globals = globals_report.globals;

    let mut module = ObjState::new(inputs.module_tag);
    let mut area = ObjState::new(inputs.area_tag);
    let mut objects = BTreeMap::new();
    let mut tags: BTreeMap<String, Vec<EntityId>> = BTreeMap::new();
    // The player has no template at module load: no tag; the hooks are
    // `PLAYER_HOOKS`, gathered with the others below.
    if let Some(player) = world.player() {
        objects.insert(player, ObjState::new(String::new()));
    }
    for seed in &inputs.entities {
        let (mut o, has_locals) = seed_state(seed);
        static_forces_plot(
            &mut o,
            seed.kind,
            seed.template.as_ref(),
            seed.instance.as_ref(),
        );
        report.var_tables += usize::from(has_locals);
        if !seed.tag.is_empty() {
            tags.entry(seed.tag.to_ascii_lowercase())
                .or_default()
                .push(seed.id);
        }
        objects.insert(seed.id, o);
    }
    for f in &found {
        for (label, script, from_instance) in &f.fields {
            let fired = fired_hook(f.owner, label);
            let loaded = engine.program(script).is_some();
            report.hooks.push(HookRecord {
                owner: f.owner.name(),
                entity: match f.object {
                    ScriptObject::Entity(id) => Some(id),
                    _ => None,
                },
                label,
                script: script.clone(),
                fired: fired.is_some(),
                loaded,
                from_instance: *from_instance,
            });
            if let (Some(hook), true) = (fired, loaded) {
                let target = match f.object {
                    ScriptObject::Module => Some(&mut module),
                    ScriptObject::Area => Some(&mut area),
                    ScriptObject::Entity(id) => objects.get_mut(&id),
                };
                if let Some(t) = target {
                    t.hooks.entry(hook).or_insert_with(|| script.clone());
                }
            }
        }
    }

    // The objects `CreateObject` can make: their blueprints and the script
    // state a new one starts with (ADR-0012 amendment 5). Hooks are those of
    // the template whose scripts are loaded.
    let mut spawn_templates = BTreeMap::new();
    for s in scan.spawnables() {
        spawn_templates.insert(
            (s.kind, s.name),
            make_spawn_template(s.kind, s.blueprint, &engine, &mut |_| true),
        );
    }

    // Polygons and who is inside them at load.
    let mut polygons = BTreeMap::new();
    if let Some(view) = world.module_view() {
        for p in &view.polygons {
            let c = |v: i64| i32::try_from(v).unwrap_or(0);
            polygons.insert(
                p.entity,
                p.points
                    .iter()
                    .map(|q| Point2::new(c(q.x_mm), c(q.y_mm)))
                    .collect::<Vec<_>>(),
            );
        }
    }
    let mut occupants: BTreeMap<EntityId, BTreeSet<EntityId>> = BTreeMap::new();
    for (trigger, poly) in &polygons {
        // A player placed by a fresh load (entry point or arrival waypoint)
        // is not an occupant yet, so the first trigger phase enters it; a
        // polygon that links to another module keeps it (arriving inside a
        // transition trigger must not send the player straight back).
        let leaves = world.link_of(*trigger).is_some_and(|l| l.leaves());
        let player_occupies = !inputs.player_enters_triggers || leaves;
        let inside: BTreeSet<EntityId> = world
            .entities
            .iter()
            .filter(|(_, e)| match e.kind {
                EntityKind::Player => player_occupies,
                EntityKind::Creature => true,
                _ => false,
            })
            .filter(|(_, e)| {
                let c = |v: i64| i32::try_from(v).unwrap_or(0);
                polygon_contains(poly, Point2::new(c(e.position.x_mm), c(e.position.y_mm)))
            })
            .map(|(id, _)| *id)
            .collect();
        report.inside_at_load += inside.len();
        occupants.insert(*trigger, inside);
    }
    report.polygons = polygons.len();

    let mut state = ScriptState {
        engine: Arc::new(engine),
        config,
        queue: BTreeMap::new(),
        next_seq: 0,
        module,
        area,
        objects,
        tags,
        polygons,
        occupants,
        escorted: BTreeMap::new(),
        globals,
        locations: Interner::default(),
        events: Interner::default(),
        frames: Vec::new(),
        tick_instructions: 0,
        stats: ScriptStats::default(),
        animation_counters: super::animation::AnimationCounters::default(),
        animations: inputs.animations,
        log: Vec::new(),
        to_player: std::collections::VecDeque::new(),
        dialogues: Arc::new(dialogues),
        dialogue: DialogueState::default(),
        dialogue_stats: DialogueStats::default(),
        journal: BTreeMap::new(),
        rules: super::duel::AreaRules::default(),
        spawn_templates: Arc::new(spawn_templates),
        read_trace: None,
        chain: super::state::ZeroDelayChain::default(),
    };

    // Load events at tick 1 (ADR-0012 section 4): module load, creature
    // spawns in handle order, the player entering the module, then the area.
    let player = world.player().map(ScriptObject::Entity);
    let has = |s: &ScriptState, o: ScriptObject, h: ScriptHook| {
        s.obj(o).is_some_and(|x| x.hooks.contains_key(&h))
    };
    let mut load_jobs = Vec::new();
    if has(&state, ScriptObject::Module, ScriptHook::ModuleLoad) {
        load_jobs.push(Job::Hook {
            owner: ScriptObject::Module,
            hook: ScriptHook::ModuleLoad,
            data: EventData::default(),
        });
    }
    // A transition takes this job back out: the player spawned already.
    if let Some(o) = player
        && has(&state, o, ScriptHook::Spawn)
    {
        load_jobs.push(Job::Hook {
            owner: o,
            hook: ScriptHook::Spawn,
            data: EventData::default(),
        });
    }
    for seed in &inputs.entities {
        let o = ScriptObject::Entity(seed.id);
        if seed.kind == EntityKind::Creature && has(&state, o, ScriptHook::Spawn) {
            load_jobs.push(Job::Hook {
                owner: o,
                hook: ScriptHook::Spawn,
                data: EventData::default(),
            });
        }
    }
    let entering = EventData {
        entering: player,
        ..EventData::default()
    };
    for (owner, hook) in [
        (ScriptObject::Module, ScriptHook::ClientEnter),
        (ScriptObject::Area, ScriptHook::Enter),
    ] {
        if has(&state, owner, hook) {
            load_jobs.push(Job::Hook {
                owner,
                hook,
                data: entering,
            });
        }
    }
    let mut beats = Vec::new();
    for o in [ScriptObject::Module, ScriptObject::Area]
        .into_iter()
        .chain(player)
        .chain(inputs.entities.iter().map(|s| ScriptObject::Entity(s.id)))
    {
        if has(&state, o, ScriptHook::Heartbeat) {
            beats.push(Job::Heartbeat { owner: o });
        }
    }
    report.queued_at_load = load_jobs.len() + beats.len();
    for job in load_jobs {
        state.push(1, job);
    }
    for job in beats {
        let period = match &job {
            Job::Heartbeat { owner } => world.heartbeat_period(*owner, 0),
            _ => HEARTBEAT_TICKS,
        };
        state.push(period, job);
    }
    world.set_scripts(state);
    world.alignment_story_begins();
    world.keep_player_level();
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_owner_label_maps_consistently() {
        for owner in [
            HookOwner::Module,
            HookOwner::Area,
            HookOwner::Creature,
            HookOwner::Door,
            HookOwner::Placeable,
            HookOwner::Trigger,
            HookOwner::Encounter,
            HookOwner::Store,
        ] {
            let fired: Vec<ScriptHook> = owner
                .labels()
                .iter()
                .filter_map(|l| fired_hook(owner, l))
                .collect();
            let distinct: BTreeSet<ScriptHook> = fired.iter().copied().collect();
            assert_eq!(fired.len(), distinct.len(), "{owner:?}: one label per hook");
        }
        assert_eq!(
            fired_hook(HookOwner::Trigger, "ScriptOnEnter"),
            Some(ScriptHook::Enter)
        );
        assert_eq!(fired_hook(HookOwner::Creature, "OnEnter"), None);
        assert_eq!(fired_hook(HookOwner::Store, "OnOpenStore"), None);
    }
}
