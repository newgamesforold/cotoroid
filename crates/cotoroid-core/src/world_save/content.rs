// SPDX-License-Identifier: GPL-3.0-or-later

//! The content a saved world refers to and the restore reads again
//! (ADR-0031 decisions 1 and 3).
//!
//! A world holds six handles to content shared by its clones that a save
//! does not copy: the script engine (`nwscript.nss` and the loaded
//! programs), the conversations, the item templates, the rules tables, the
//! talk table and the module source. The save records what each world of
//! the save (the current one and every kept module) held, by name and
//! digest ([`ContentManifest`]), and the restore reads the same resources
//! from the profile, checks every digest and puts the handles back
//! ([`reattach`]).
//!
//! The **content fingerprint** is the SHA-256 of the manifest's canonical
//! text ([`ContentManifest::fingerprint`]): the profile name, and per world
//! its module, resolved audio metadata, the registry fingerprint, every program and conversation with
//! its digest (and the voice-over lengths the conversation's timing reads),
//! the talk table's digest, the effective rules tables' digest and each item
//! template's name and digest. An exact restore refuses a save whose content no
//! longer reads the same with the first resource that differs; bringing it
//! forward (amendment 26, [`super::forward`]) takes the profile's version
//! instead, unless saved state points into it.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::sync::Arc;

use cotoroid_formats::gff::{FileType, Gff, Struct};
use cotoroid_formats::uti::Uti;
use cotoroid_ncs::vm::Program;
use cotoroid_protocol::{EntityId, EntityKind};
use cotoroid_resources::{ResRef, ResourceKey, ResourceManager, ResourceType};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::forward::{RestoreMode, UnsafeItem};
use super::phases::RestorePhases;
use super::{RestoreContext, RestoreError, SaveError};
use crate::dialogue::DialogueLibrary;
use crate::dialogue::library::{LoadedDialogue, VoiceField, load_dialogue, voice_ms};
use crate::items::ItemStatic;
use crate::module::RebuildSpec;
use crate::party::spawn::Kit;
use crate::script::ScriptEngine;
use crate::script::animation::{ModelAnimations, model_animations_of};
use crate::spawn::Prepared;
use crate::world::World;
use cotoroid_save::native::{container::sha256_hex, csb};

/// How much of a SHA-256 the manifest keeps for each named resource, in hex
/// characters (ADR-0067). A save names thousands, each compared only with the
/// resource of the same name, so 64 bits tell a changed one; whole digests
/// were a seventh of a late save and do not compress.
pub const SHORT_DIGEST: usize = 16;

/// The start of a lowercase hex digest that the manifest keeps.
pub(crate) fn short(digest: &str) -> String {
    digest.get(..SHORT_DIGEST).unwrap_or(digest).to_owned()
}

/// A resource by name and digest (the start of a lowercase hex SHA-256,
/// [`SHORT_DIGEST`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NamedDigest {
    /// The resref (lowercase).
    pub name: String,
    /// The digest.
    pub digest: String,
}

/// (v15, ADR-0033) A stunt model reference for an animated cutscene.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StuntSourceRef {
    /// Participant tag (lowercase/trimmed).
    pub participant: Option<String>,
    /// Stunt model resref (lowercase).
    pub stunt_model: String,
    /// Digest of the stunt model's resolved animation metadata.
    pub digest: Option<String>,
}

/// A conversation by name and digest, with the voice-over lengths its
/// timing reads (per entry: milliseconds and the field that named it,
/// `s` for `Sound`, `v` for `VO_ResRef`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DialogueRef {
    /// The resref (lowercase).
    pub name: String,
    /// The DLG's digest.
    pub digest: String,
    /// Per entry, its voice-over.
    pub audio: Vec<Option<(u64, char)>>,
    /// The digest of the animations of the conversation's camera model (the
    /// lengths silent nodes last, ADR-0029 amendment 1), when it has one.
    pub camera: Option<String>,
    /// (v15, ADR-0033) Stunt model animation sources.
    pub stunts: Vec<StuntSourceRef>,
}

/// The script content of one world.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScriptContentRef {
    /// The registry fingerprint (`nwscript.nss`, ADR-0009 decision 4).
    pub registry: String,
    /// Every loaded program.
    pub programs: Vec<NamedDigest>,
    /// Every loaded conversation.
    pub dialogues: Vec<DialogueRef>,
    /// The area's static cameras by `CameraID` (world data the library
    /// holds).
    pub cameras: Vec<(i32, EntityId)>,
}

/// The content handles of one world of a save.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorldContent {
    /// Where the world is: empty for the current world, else the names of
    /// the kept modules leading to it.
    pub path: Vec<String>,
    /// Its module (lowercase), if it has one.
    pub module: Option<String>,
    /// Digest of the resolved area audio mappings and sound-object metadata
    /// in the serialized module view.
    pub audio: Option<String>,
    /// Its scripts, when scripts are on.
    pub scripts: Option<ScriptContentRef>,
    /// Digest of the effective rules tables, when attached.
    pub rules: Option<String>,
    /// Digest of the effective combat animation mappings, rebuilt on restore.
    pub combat_animations: String,
    /// The digest of its talk table, if one is attached.
    pub talk: Option<String>,
    /// The item templates scripts can create items from, by name and digest.
    pub item_templates: Vec<NamedDigest>,
    /// The templates `CreateObject` makes objects from, by `kind:resref`, with
    /// a digest of the template, the script state a new object starts with
    /// and the data the load resolved for it (ADR-0012 amendment 5).
    pub spawn_templates: Vec<NamedDigest>,
    /// (ADR-0053) A digest of the encounters' content, once any encounter of
    /// this world has done something; absent otherwise.
    pub encounters: Option<String>,
    /// The digest of `plot.2da` as the load read it, when scripts are on.
    pub plot: Option<String>,
    /// The spawn kits, by template, with a digest of the creature built and of
    /// the hook programs it runs (ADR-0027 amendment 1).
    pub kits: Vec<NamedDigest>,
}

/// The content handles of every world of a save, the current world first,
/// then the kept modules depth first in name order.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContentManifest {
    /// The worlds.
    pub worlds: Vec<WorldContent>,
}

fn voice_char(field: VoiceField) -> char {
    match field {
        VoiceField::Sound => 's',
        VoiceField::VoResRef => 'v',
    }
}

fn dialogue_ref(d: &LoadedDialogue) -> Result<DialogueRef, SaveError> {
    let mut stunts = Vec::new();
    for stunt in &d.dlg.stunts {
        let model = stunt
            .stunt_model
            .as_ref()
            .map(|s| s.as_str().trim().to_ascii_lowercase())
            .unwrap_or_default();
        let digest = d.stunt_digests.get(&model).cloned();
        stunts.push(StuntSourceRef {
            participant: stunt.participant.clone(),
            stunt_model: model,
            digest,
        });
    }
    Ok(DialogueRef {
        name: d.name.clone(),
        digest: short(&d.digest),
        audio: d
            .audio
            .iter()
            .map(|a| a.as_ref().map(|a| (a.ms, voice_char(a.field))))
            .collect(),
        camera: d
            .camera_animations
            .as_deref()
            .map(animations_digest)
            .transpose()?,
        stunts,
    })
}

fn animations_digest(a: &ModelAnimations) -> Result<String, SaveError> {
    csb::to_vec(a)
        .map(|bytes| sha256_hex(&bytes))
        .map_err(|e| SaveError::Encode(e.to_string()))
}

fn encode_digest<T: Serialize>(value: &T) -> Result<String, SaveError> {
    csb::to_vec(value)
        .map(|bytes| sha256_hex(&bytes))
        .map_err(|e| SaveError::Encode(e.to_string()))
}

/// The digest of the effective combat animation mappings: the reaction
/// entries and (ADR-0031 amendment 8) the `name` column of
/// `animations.2da` by row, which `CutsceneAttack` resolves its animation
/// through.
fn combat_animations_digest(world: &World) -> Result<String, SaveError> {
    let catalog = &world.combat.animation_catalog;
    encode_digest(&(catalog.entries(), catalog.row_names()))
}

/// The canonical bytes of a template's fields (any file type; only the
/// fields matter).
fn struct_bytes(fields: &Struct) -> Result<Vec<u8>, SaveError> {
    Gff {
        file_type: FileType(*b"UTC "),
        root: fields.clone(),
    }
    .to_bytes()
    .map_err(|e| SaveError::Encode(e.to_string()))
}

/// The manifest name of a `CreateObject` template: `kind:resref`.
fn spawn_name(kind: EntityKind, resref: &str) -> String {
    let kind = match kind {
        EntityKind::Placeable => "placeable",
        _ => "creature",
    };
    format!("{kind}:{resref}")
}

/// The kind and resref of a [`spawn_name`].
fn parse_spawn_name(name: &str) -> Option<(EntityKind, String)> {
    let (kind, resref) = name.split_once(':')?;
    let kind = match kind {
        "creature" => EntityKind::Creature,
        "placeable" => EntityKind::Placeable,
        _ => return None,
    };
    Some((kind, resref.to_owned()))
}

/// The digest of what the content says about the encounters of a world that
/// has used them (ADR-0053); `None` while none has done anything.
fn encounter_digest(world: &World) -> Result<Option<String>, SaveError> {
    if world.objects.encounters.is_empty() {
        return Ok(None);
    }
    let data = &world.objects.encounter_static;
    let prepared = data
        .catalog
        .entries
        .values()
        .map(prepared_digest)
        .collect::<Result<Vec<_>, _>>()?;
    encode_digest(&(&data.defs, &data.difficulty, prepared)).map(Some)
}

/// Digest of what the load derived for a prepared template.
fn prepared_digest(p: &Prepared) -> Result<String, SaveError> {
    encode_digest(&(
        struct_bytes(&p.template)?,
        p.kind,
        &p.resref,
        &p.tag,
        &p.model,
        &p.head,
        &p.interactable,
        &p.link,
        &p.sheet,
        p.perception,
        &p.talents,
        &p.name,
        &p.animations,
    ))
}

/// Digest of a spawn kit: the creature built and the hook programs it runs
/// (by digest, from the kit or from the engine that has them already).
fn kit_digest(kit: &Kit, engine: Option<&ScriptEngine>) -> Result<String, SaveError> {
    let c = &kit.carry;
    let mut hooks: Vec<(String, Option<String>)> = c
        .obj
        .iter()
        .flat_map(|o| o.hooks.values())
        .map(|script| {
            let digest = kit
                .programs
                .get(script)
                .map(|p| p.script().digest.to_hex())
                .or_else(|| {
                    engine
                        .and_then(|e| e.program(script))
                        .map(|p| p.script().digest.to_hex())
                });
            (script.clone(), digest)
        })
        .collect();
    hooks.sort();
    hooks.dedup();
    encode_digest(&(
        &c.entity,
        &c.obj,
        c.perceiver,
        &c.animations,
        &c.descriptor,
        &c.items,
        &c.known,
        &c.name,
        hooks,
    ))
    .map(|d| short(&d))
}

fn rules_digest(rules: &cotoroid_rules::RulesTables) -> Result<String, SaveError> {
    csb::to_vec(rules)
        .map(|bytes| sha256_hex(&bytes))
        .map_err(|e| SaveError::Encode(e.to_string()))
}

fn template_digest(uti: &Uti) -> Result<String, SaveError> {
    // Include both the retained GFF and the typed fields that simulation reads.
    // A caller may construct or modify the typed view independently of its GFF.
    let gff = Gff {
        file_type: cotoroid_formats::gff::FileType(*b"UTI "),
        root: uti.fields.clone(),
    }
    .to_bytes()
    .map_err(|e| SaveError::Encode(e.to_string()))?;
    let bytes = csb::to_vec(&(
        gff,
        &uti.resref,
        &uti.tag,
        uti.base_item,
        uti.stack_size,
        uti.charges,
        uti.plot,
        uti.identified,
        uti.stolen,
        uti.property_count,
    ))
    .map_err(|e| SaveError::Encode(e.to_string()))?;
    Ok(short(&sha256_hex(&bytes)))
}

fn spawn_refs(world: &World) -> Result<Vec<NamedDigest>, SaveError> {
    let Some(state) = world.script.as_deref() else {
        return Ok(Vec::new());
    };
    state
        .spawn_templates
        .iter()
        .map(|((kind, name), t)| {
            let prepared = world
                .objects
                .catalog
                .entries
                .get(&(*kind, name.clone()))
                .map(prepared_digest)
                .transpose()?;
            Ok(NamedDigest {
                name: spawn_name(*kind, name),
                digest: short(&encode_digest(&(
                    struct_bytes(&t.blueprint.fields)?,
                    &t.object,
                    prepared,
                ))?),
            })
        })
        .collect()
}

fn kit_refs(world: &World) -> Result<Vec<NamedDigest>, SaveError> {
    let engine = world.script.as_deref().map(|s| s.engine.as_ref());
    world
        .party
        .kits
        .iter()
        .map(|(name, kit)| {
            Ok(NamedDigest {
                name: name.clone(),
                digest: kit_digest(kit, engine)?,
            })
        })
        .collect()
}

fn world_content(world: &World, path: Vec<String>) -> Result<WorldContent, SaveError> {
    let scripts = world
        .script
        .as_deref()
        .map(|s| {
            Ok::<_, SaveError>(ScriptContentRef {
                registry: s.engine.fingerprint().to_hex(),
                programs: s
                    .engine
                    .programs()
                    .iter()
                    .map(|(name, p)| NamedDigest {
                        name: name.clone(),
                        digest: short(&p.script().digest.to_hex()),
                    })
                    .collect(),
                dialogues: s
                    .dialogues
                    .dialogues()
                    .values()
                    .map(|d| dialogue_ref(d))
                    .collect::<Result<_, _>>()?,
                cameras: s
                    .dialogues
                    .cameras()
                    .iter()
                    .map(|(k, v)| (*k, *v))
                    .collect(),
            })
        })
        .transpose()?;
    Ok(WorldContent {
        path,
        module: world.module_view().map(|v| v.module.clone()),
        audio: world
            .module_view()
            .map(|view| {
                let sounds: Vec<_> = view
                    .entities
                    .iter()
                    .filter_map(|entity| {
                        entity.sound_audio.as_ref().map(|metadata| {
                            let mut metadata = metadata.clone();
                            // Playback seeds derive from the session seed and
                            // entity identity, so they are world state rather
                            // than content identity.
                            metadata.seed = 0;
                            (entity.id, metadata)
                        })
                    })
                    .collect();
                encode_digest(&(view.audio.clone(), sounds))
            })
            .transpose()?,
        plot: world
            .script
            .is_some()
            .then(|| encode_digest(&world.objects.plot.rows()))
            .transpose()?,
        spawn_templates: spawn_refs(world)?,
        encounters: encounter_digest(world)?,
        kits: kit_refs(world)?,
        scripts,
        rules: world.rules.as_deref().map(rules_digest).transpose()?,
        combat_animations: combat_animations_digest(world)?,
        talk: world.talk.as_deref().map(|t| t.digest().to_owned()),
        item_templates: world
            .items
            .stat
            .templates
            .iter()
            .map(|(name, uti)| {
                Ok(NamedDigest {
                    name: name.clone(),
                    digest: template_digest(uti)?,
                })
            })
            .collect::<Result<_, SaveError>>()?,
    })
}

impl ContentManifest {
    /// The manifest of `world` and its kept modules.
    /// # Errors
    /// When content cannot be encoded for its digest.
    pub fn of(world: &World) -> Result<Self, SaveError> {
        let mut worlds = Vec::new();
        fn walk(
            world: &World,
            path: Vec<String>,
            out: &mut Vec<WorldContent>,
        ) -> Result<(), SaveError> {
            out.push(world_content(world, path.clone())?);
            for (name, kept) in &world.transit.kept {
                let mut p = path.clone();
                p.push(name.clone());
                walk(kept, p, out)?;
            }
            Ok(())
        }
        walk(world, Vec::new(), &mut worlds)?;
        Ok(Self { worlds })
    }

    /// (ADR-0031 amendment 34) The manifest of `world` with only its own
    /// entry read from it: the kept modules' entries are `saved`'s (a restore
    /// that left their content for later checks them when it builds it).
    ///
    /// # Errors
    ///
    /// When content cannot be encoded for its digest.
    pub fn of_current(world: &World, saved: &Self) -> Result<Self, SaveError> {
        let mut worlds = vec![world_content(world, Vec::new())?];
        worlds.extend(saved.worlds.iter().skip(1).cloned());
        Ok(Self { worlds })
    }

    /// The canonical text the fingerprint hashes (one fact per line).
    #[must_use]
    pub fn canonical_text(&self, profile: &str) -> String {
        let mut s = String::from("cotoroid-content-1\n");
        let _ = writeln!(s, "profile {profile}");
        for w in &self.worlds {
            let _ = writeln!(s, "world /{}", w.path.join("/"));
            let _ = writeln!(s, "module {}", w.module.as_deref().unwrap_or("-"));
            let _ = writeln!(s, "audio {}", w.audio.as_deref().unwrap_or("-"));
            match &w.scripts {
                Some(sc) => {
                    let _ = writeln!(s, "registry {}", sc.registry);
                    for p in &sc.programs {
                        let _ = writeln!(s, "program {} {}", p.name, p.digest);
                    }
                    for d in &sc.dialogues {
                        let audio: Vec<String> = d
                            .audio
                            .iter()
                            .map(|a| a.map_or_else(|| "-".to_owned(), |(ms, f)| format!("{ms}{f}")))
                            .collect();
                        let stunts: Vec<String> = d
                            .stunts
                            .iter()
                            .map(|st| {
                                format!(
                                    "{}:{}:{}",
                                    st.participant.as_deref().unwrap_or("-"),
                                    st.stunt_model,
                                    st.digest.as_deref().unwrap_or("-")
                                )
                            })
                            .collect();
                        let stunt_str = if stunts.is_empty() {
                            "-".to_string()
                        } else {
                            stunts.join(",")
                        };
                        let _ = writeln!(
                            s,
                            "dialogue {} {} {} camera {} stunts {}",
                            d.name,
                            d.digest,
                            audio.join(","),
                            d.camera.as_deref().unwrap_or("-"),
                            stunt_str,
                        );
                    }
                }
                None => s.push_str("registry -\n"),
            }
            let _ = writeln!(s, "talk {}", w.talk.as_deref().unwrap_or("-"));
            let _ = writeln!(s, "rules {}", w.rules.as_deref().unwrap_or("-"));
            let _ = writeln!(s, "combat_animations {}", w.combat_animations);
            for t in &w.item_templates {
                let _ = writeln!(s, "template {} {}", t.name, t.digest);
            }
            for t in &w.spawn_templates {
                let _ = writeln!(s, "spawn {} {}", t.name, t.digest);
            }
            if let Some(e) = &w.encounters {
                let _ = writeln!(s, "encounters {e}");
            }
            let _ = writeln!(s, "plot {}", w.plot.as_deref().unwrap_or("-"));
            for k in &w.kits {
                let _ = writeln!(s, "kit {} {}", k.name, k.digest);
            }
        }
        s
    }

    /// The content fingerprint (lowercase hex SHA-256 of
    /// [`Self::canonical_text`]).
    #[must_use]
    pub fn fingerprint(&self, profile: &str) -> String {
        Sha256::digest(self.canonical_text(profile).as_bytes())
            .iter()
            .fold(String::with_capacity(64), |mut s, b| {
                let _ = write!(s, "{b:02x}");
                s
            })
    }

    /// The modules of the save's worlds, the current world's first, without
    /// repeats.
    #[must_use]
    pub fn modules(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for m in self.worlds.iter().filter_map(|w| w.module.clone()) {
            if !out.contains(&m) {
                out.push(m);
            }
        }
        out
    }
}

/// What the restore read from the profile (counts only).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReloadReport {
    /// Worlds restored (the current one and the kept modules).
    pub worlds: usize,
    /// Programs read and checked.
    pub programs: usize,
    /// Of those, found with another module of the save current (a program
    /// a party member carried across a transition, ADR-0027 decision 4).
    pub programs_from_other_modules: usize,
    /// Conversations read and checked.
    pub dialogues: usize,
    /// Item templates read.
    pub item_templates: usize,
    /// Of those, found with another module of the save current (the
    /// template of an item carried out of that module, `items/carry.rs`).
    pub item_templates_from_other_modules: usize,
    /// Worlds whose rules tables were read.
    pub rules: usize,
    /// `CreateObject` templates built again.
    pub spawn_templates: usize,
    /// Spawn kits built again.
    pub kits: usize,
    /// (ADR-0031 amendment 29) Worlds whose geometry was built again.
    pub geometry: usize,
    /// Of those, the areas brought forward with geometry that differs from
    /// the save's (another walkmesh, door or placeable model in the
    /// profile).
    pub geometry_changed: Vec<String>,
    /// (ADR-0031 amendment 32) Worlds whose item table was built again.
    pub item_tables: usize,
    /// Of those, the modules brought forward with an item table that differs
    /// from the save's (another `baseitems.2da` or property table).
    pub item_table_changed: Vec<String>,
    /// (ADR-0031 amendment 33) Worlds whose audio track lists were read
    /// again.
    pub audio_tracks: usize,
    /// Of those, the areas brought forward with other track lists.
    pub audio_tracks_changed: Vec<String>,
    /// Party kits built while restoring (each world asks for its kits).
    pub kit_builds: usize,
    /// Party kits taken from a world restored before, which would have built
    /// them from the same files (`module::KitCache`).
    pub kit_builds_shared: usize,
}

fn content_error(what: &'static str, name: &str, detail: impl Into<String>) -> RestoreError {
    RestoreError::Content {
        what,
        name: name.to_owned(),
        detail: detail.into(),
    }
}

fn read(manager: &ResourceManager, name: &str, ty: ResourceType) -> Option<Vec<u8>> {
    let resref = ResRef::new(name).ok()?;
    manager
        .resolve(&ResourceKey::new(resref, ty))
        .ok()
        .flatten()
        .map(|r| r.bytes)
}

/// Content a restore built for one world, kept for the later worlds of the
/// same save that would build it from the same files (save load times).
///
/// An entry holds the bytes it was built from (a conversation's DLG, which
/// the search across modules may have found elsewhere; empty when there are
/// none) and every other key the build asked for, with the provider that won
/// it. A later world takes the entry when the bytes are equal and each key
/// is won by the same provider with its module current: the same file of
/// the install, so the same bytes, so the same build.
#[derive(Debug)]
struct SharedBuilds<T> {
    entries: BTreeMap<String, Vec<SharedBuild<T>>>,
}

#[derive(Debug)]
struct SharedBuild<T> {
    source: Vec<u8>,
    keys: Vec<(ResourceKey, Option<cotoroid_resources::ProviderId>)>,
    value: T,
}

impl<T> Default for SharedBuilds<T> {
    fn default() -> Self {
        Self {
            entries: BTreeMap::new(),
        }
    }
}

impl<T: Clone> SharedBuilds<T> {
    fn find(&self, manager: &ResourceManager, name: &str, source: &[u8]) -> Option<T> {
        self.entries.get(name)?.iter().find_map(|e| {
            (e.source == source
                && e.keys
                    .iter()
                    .all(|(k, p)| manager.winner(k).ok().flatten().as_ref() == p.as_ref()))
            .then(|| e.value.clone())
        })
    }

    fn remember(
        &mut self,
        manager: &ResourceManager,
        name: &str,
        source: Vec<u8>,
        keys: BTreeSet<ResourceKey>,
        value: T,
    ) {
        let keys = keys
            .into_iter()
            .map(|k| (k, manager.winner(&k).ok().flatten()))
            .collect();
        self.entries
            .entry(name.to_owned())
            .or_default()
            .push(SharedBuild {
                source,
                keys,
                value,
            });
    }
}

/// A saved conversation as the module load reads it from `bytes` (its
/// voice-over lengths, camera and stunt animations), and every key it read.
fn saved_dialogue(
    manager: &ResourceManager,
    name: &str,
    bytes: &[u8],
) -> Option<(LoadedDialogue, BTreeSet<ResourceKey>)> {
    let touched = std::cell::RefCell::new(BTreeSet::new());
    let rd = |n: &str, ty: ResourceType| {
        if let Ok(r) = ResRef::new(n) {
            touched.borrow_mut().insert(ResourceKey::new(r, ty));
        }
        read(manager, n, ty)
    };
    let mut dialogue = load_dialogue(
        name,
        bytes,
        &mut |w| voice_ms(&mut |ty| rd(w, ty)),
        &mut |t| rd(t, ResourceType::TwoDa),
    )?;
    // The camera model's animations time the silent nodes (24e).
    dialogue.camera_animations = dialogue
        .camera_model()
        .and_then(|model| model_animations_of(&model, &mut |n| rd(n, ResourceType::Mdl)));
    for stunt in &dialogue.dlg.stunts {
        let model = stunt
            .stunt_model
            .as_ref()
            .map(|s| s.as_str().trim().to_ascii_lowercase())
            .unwrap_or_default();
        if !model.is_empty() {
            crate::dialogue::library::note_stunt_area_space(
                &mut dialogue.stunt_area_space,
                &model,
                &mut |n| rd(n, ResourceType::Mdl),
            );
            if let std::collections::btree_map::Entry::Vacant(e) =
                dialogue.stunt_animations.entry(model.clone())
                && let Some(anims) = model_animations_of(e.key(), &mut |n| rd(n, ResourceType::Mdl))
            {
                e.insert(anims);
            }
            if let std::collections::btree_map::Entry::Vacant(e) =
                dialogue.stunt_digests.entry(model)
                && let Some(digest) =
                    crate::script::animation::stunt_chain_digest(e.key(), &mut |n| {
                        rd(n, ResourceType::Mdl)
                    })
            {
                e.insert(digest);
            }
        }
    }
    Some((dialogue, touched.into_inner()))
}

/// A conversation read again.
#[derive(Debug)]
pub(crate) struct KnownDialogue {
    pub(crate) dialogue: Arc<LoadedDialogue>,
    /// What a manifest says of it (`None` when that cannot be encoded).
    now: Option<DialogueRef>,
    /// Every key its build asked for.
    pub(crate) keys: BTreeSet<ResourceKey>,
}

/// The conversations one restore has read, each parsed once for the files it
/// is made of and looked up once in each module. The worlds of a save name
/// many of the same conversations, and one that is not as saved anywhere is
/// looked for in every module, for every world.
#[derive(Debug, Default)]
pub(crate) struct Conversations {
    builds: SharedBuilds<Arc<KnownDialogue>>,
    /// What each module reads under each name (`None`: nothing that parses).
    read: BTreeMap<(String, Option<String>), Option<Arc<KnownDialogue>>>,
}

impl Conversations {
    /// `bytes` parsed with the module the manager has selected giving the
    /// voice-over lengths and models.
    fn parse(
        &mut self,
        manager: &ResourceManager,
        name: &str,
        bytes: &[u8],
    ) -> Option<Arc<KnownDialogue>> {
        if let Some(known) = self.builds.find(manager, name, bytes) {
            return Some(known);
        }
        let (dialogue, keys) = saved_dialogue(manager, name, bytes)?;
        let now = dialogue_ref(&dialogue).ok();
        let known = Arc::new(KnownDialogue {
            dialogue: Arc::new(dialogue),
            now,
            keys: keys.clone(),
        });
        self.builds
            .remember(manager, name, bytes.to_vec(), keys, known.clone());
        Some(known)
    }

    /// The conversation as the module the manager has selected reads it.
    pub(crate) fn read(
        &mut self,
        manager: &ResourceManager,
        name: &str,
    ) -> Option<Arc<KnownDialogue>> {
        let module = manager
            .current_module()
            .map(|m| m.to_string_lossy().to_ascii_lowercase());
        let key = (name.to_owned(), module);
        if let Some(known) = self.read.get(&key) {
            return known.clone();
        }
        let known = read(manager, name, ResourceType::Dlg)
            .and_then(|bytes| self.parse(manager, name, &bytes));
        self.read.insert(key, known.clone());
        known
    }

    /// The first of the world's `module` and then `modules` that reads
    /// conversation `d` as it was saved. The world's module is selected
    /// again after. A module asked before is not selected for it.
    fn as_saved(
        &mut self,
        manager: &mut ResourceManager,
        module: Option<&str>,
        modules: &[String],
        d: &DialogueRef,
    ) -> Result<Option<Arc<KnownDialogue>>, RestoreError> {
        let same = |known: &Arc<KnownDialogue>| known.now.as_ref() == Some(d);
        if let Some(own) = self.read(manager, &d.name).filter(same) {
            return Ok(Some(own));
        }
        let mut found = None;
        for other in modules.iter().filter(|m| Some(m.as_str()) != module) {
            let key = (d.name.clone(), Some(other.clone()));
            found = match self.read.get(&key) {
                Some(known) => known.clone(),
                None => {
                    select(manager, Some(other))?;
                    self.read(manager, &d.name)
                }
            }
            .filter(same);
            if found.is_some() {
                break;
            }
        }
        select(manager, module)?;
        Ok(found)
    }
}

/// [`TableSource`](cotoroid_rules::TableSource) over the manager that
/// records every table asked for.
struct RecordedTables<'m> {
    manager: &'m ResourceManager,
    touched: std::cell::RefCell<BTreeSet<ResourceKey>>,
}

impl cotoroid_rules::TableSource for RecordedTables<'_> {
    fn fetch(
        &self,
        name: &str,
    ) -> Result<Option<cotoroid_rules::FetchedTable>, cotoroid_rules::RulesError> {
        if let Ok(r) = ResRef::new(&name.to_ascii_lowercase()) {
            self.touched
                .borrow_mut()
                .insert(ResourceKey::new(r, ResourceType::TwoDa));
        }
        self.manager.fetch(name)
    }
}

/// Makes `module` current when the manager has modules and another one is
/// current. A manager without module layers (synthetic content) is used
/// as it is.
fn select(manager: &mut ResourceManager, module: Option<&str>) -> Result<(), RestoreError> {
    let Some(module) = module else {
        return Ok(());
    };
    let current = manager.current_module();
    if current.is_some_and(|c| c.to_string_lossy().eq_ignore_ascii_case(module)) {
        return Ok(());
    }
    let name = ResRef::new(module).map_err(|_| content_error("module", module, "not a name"))?;
    match manager.set_module_by_name(Some(&name)) {
        Ok(_) => Ok(()),
        // Synthetic managers contain layers directly, without a profile source.
        Err(cotoroid_resources::ResourceError::Unavailable(_)) if current.is_none() => Ok(()),
        Err(e) => Err(content_error("module", module, e.to_string())),
    }
}

/// The item template `name` as the current module reads it, with its
/// digest, or `None` when it is missing or does not parse.
fn item_template(
    manager: &ResourceManager,
    name: &str,
) -> Result<Option<(Uti, String)>, RestoreError> {
    let Some(uti) = read(manager, name, ResourceType::Uti)
        .and_then(|b| Gff::parse(&b).ok())
        .and_then(|g| Uti::from_gff(&g).ok())
    else {
        return Ok(None);
    };
    let digest =
        template_digest(&uti).map_err(|e| content_error("item template", name, e.to_string()))?;
    Ok(Some((uti, digest)))
}

/// [`item_template`], shared by the worlds of a restore whose module gives the
/// same file ([`SharedBuilds`]).
fn shared_item_template(
    shared: &mut SharedBuilds<Option<(Uti, String)>>,
    manager: &ResourceManager,
    name: &str,
) -> Result<Option<(Uti, String)>, RestoreError> {
    if let Some(known) = shared.find(manager, name, &[]) {
        return Ok(known);
    }
    let found = item_template(manager, name)?;
    if let Ok(r) = ResRef::new(name) {
        let keys = BTreeSet::from([ResourceKey::new(r, ResourceType::Uti)]);
        shared.remember(manager, name, Vec::new(), keys, found.clone());
    }
    Ok(found)
}

fn program(manager: &ResourceManager, p: &NamedDigest) -> Option<Program> {
    let bytes = read(manager, &p.name, ResourceType::Ncs)?;
    let program = Program::from_bytes(&p.name, &bytes).ok()?;
    (short(&program.script().digest.to_hex()) == p.digest).then_some(program)
}

fn world_at<'w>(root: &'w mut World, path: &[String]) -> Option<&'w mut World> {
    let mut w = root;
    for key in path {
        w = Arc::make_mut(w.transit.kept.get_mut(key)?);
    }
    Some(w)
}

/// The first entry of `saved` that `now` lacks or has with another digest,
/// or the first of `now` that `saved` lacks.
fn first_difference<'a>(saved: &'a [NamedDigest], now: &'a [NamedDigest]) -> Option<&'a str> {
    for s in saved {
        match now.iter().find(|n| n.name == s.name) {
            Some(n) if n.digest == s.digest => {}
            _ => return Some(&s.name),
        }
    }
    now.iter()
        .find(|n| !saved.iter().any(|s| s.name == n.name))
        .map(|n| n.name.as_str())
}

/// Runs `attempt` for each of `others` in turn on the templates still
/// `unresolved`, until none is left; returns those that no module gave.
fn resolve_in_other_modules(
    others: &[String],
    mut unresolved: Vec<String>,
    mut attempt: impl FnMut(&str, &[String]) -> Result<Vec<String>, RestoreError>,
) -> Result<Vec<String>, RestoreError> {
    for module in others {
        if unresolved.is_empty() {
            break;
        }
        unresolved = attempt(module, &unresolved)?;
    }
    Ok(unresolved)
}

/// Runs `attempt` for each of `others` in turn on the kits still open: those
/// no module has built (`unresolved`) and those built only as another
/// creature than the saved one (`not_saved`). `attempt` returns the kits it
/// could not build and those it built as another creature. Returns the kits
/// that no module built at all (ADR-0031 amendment 26).
fn resolve_until_saved(
    others: &[String],
    unresolved: Vec<String>,
    not_saved: Vec<String>,
    mut attempt: impl FnMut(&str, &[String]) -> Result<(Vec<String>, Vec<String>), RestoreError>,
) -> Result<Vec<String>, RestoreError> {
    let mut never_built: BTreeSet<String> = unresolved.iter().cloned().collect();
    let mut open: Vec<String> = unresolved;
    for name in not_saved {
        if !open.contains(&name) {
            open.push(name);
        }
    }
    for module in others {
        if open.is_empty() {
            break;
        }
        let (left, other) = attempt(module, &open)?;
        for name in &open {
            if !left.contains(name) {
                never_built.remove(name);
            }
        }
        open.retain(|n| left.contains(n) || other.contains(n));
    }
    open.retain(|n| never_built.contains(n));
    Ok(open)
}

/// Builds again what the module load derives from content and the save does
/// not hold (the `CreateObject` templates and catalog, `plot.2da`, the
/// descriptors of created objects and the spawn kits), checks it against the
/// save's manifest, and checks the derived flags the save holds twice.
///
/// Bringing forward ([`RestoreMode::BringForward`]), what was built is
/// taken as it is (the manifest comparison of the caller names what
/// differs); a spawn kit the profile cannot build is unsafe, since a party
/// member is built from it. `elsewhere` holds the install's modules that are
/// no world of the save, searched for kits after `others` (amendment 47); an
/// exact restore has them in `others`.
#[allow(clippy::too_many_arguments)]
fn rebuild_derived(
    world: &mut World,
    entry: &WorldContent,
    found_spawn: &[(EntityKind, String)],
    manager: &mut ResourceManager,
    others: &[String],
    elsewhere: &[String],
    report: &mut ReloadReport,
    forward: Option<&mut Vec<UnsafeItem>>,
    phases: &mut dyn RestorePhases,
    kit_cache: &mut crate::module::KitCache,
) -> Result<(), RestoreError> {
    phases.mark("load content (spawn, catalog, plot)");
    let mut spec = RebuildSpec::default();
    for t in &entry.spawn_templates {
        spec.spawn_templates.push(
            parse_spawn_name(&t.name)
                .ok_or_else(|| content_error("spawn template", &t.name, "not a template name"))?,
        );
    }
    // Bringing forward: the templates the current scan finds as well
    // (ADR-0031 amendment 36).
    for key in found_spawn {
        if !spec.spawn_templates.contains(key) {
            spec.spawn_templates.push(key.clone());
        }
    }
    spec.kits = entry.kits.iter().map(|k| k.name.clone()).collect();
    spec.lenient = forward.is_some();
    let unresolved = crate::module::rebuild_load_content(world, manager, &spec, phases, kit_cache)
        .map_err(|e| content_error("spawn data", "templates and kits", e.to_string()))?;
    // The geometry a save leaves out (ADR-0031 amendment 29), checked
    // against the digest the module load recorded.
    phases.mark("geometry");
    let changed = crate::module::rebuild_geometry(world, manager, spec.lenient)
        .map_err(|e| content_error("geometry", "area walkmesh", e.to_string()))?;
    if changed && !spec.lenient {
        let area = world
            .module_view()
            .map(|v| v.area.clone())
            .unwrap_or_default();
        return Err(content_error(
            "geometry",
            &area,
            "the area walkmesh or a door or placeable walkmesh differs from the save's",
        ));
    }
    report.geometry += usize::from(world.module.is_some());
    if changed {
        report.geometry_changed.push(
            world
                .module_view()
                .map(|v| v.area.clone())
                .unwrap_or_default(),
        );
    }
    // The item table a save leaves out (ADR-0031 amendment 32), checked
    // against the digest the module load recorded.
    phases.mark("item table");
    let changed = crate::module::rebuild_item_table(world, manager, spec.lenient)
        .map_err(|e| content_error("item table", "baseitems", e.to_string()))?;
    let area = world
        .module_view()
        .map(|v| v.area.clone())
        .unwrap_or_default();
    if changed && !spec.lenient {
        return Err(content_error(
            "item table",
            &area,
            "the item table (`baseitems.2da` or a property table) differs from the save's",
        ));
    }
    report.item_tables += 1;
    if changed {
        report.item_table_changed.push(area.clone());
    }
    // The audio track lists a save leaves out (ADR-0031 amendment 33).
    phases.mark("audio tracks");
    let changed = crate::module::rebuild_audio_tracks(world, manager, spec.lenient)
        .map_err(|e| content_error("audio tracks", "ambientmusic", e.to_string()))?;
    if changed && !spec.lenient {
        return Err(content_error(
            "audio tracks",
            &area,
            "`ambientmusic.2da` or `ambientsound.2da` differs from the save's",
        ));
    }
    report.audio_tracks += usize::from(world.module.is_some());
    if changed {
        report.audio_tracks_changed.push(area);
    }
    // A kit carried from an earlier module of the run (a companion who came
    // along) is built from that module's resources, which the current
    // module may not hold, or hold another creature under the same name (the
    // Unknown World summit's own `p_bastilla001`): look in the other modules
    // of the save, in the manifest's order, until one builds the kit that was
    // saved. A kit no module builds as saved keeps the last one built, and
    // the digest check below names it.
    phases.mark("spawn kits");
    let saved: BTreeMap<&str, &str> = entry
        .kits
        .iter()
        .map(|k| (k.name.as_str(), k.digest.as_str()))
        .collect();
    let differs = |world: &World, name: &str| -> bool {
        let engine = world.script.as_deref().map(|s| s.engine.as_ref());
        match (world.party.kits.get(name), saved.get(name)) {
            (Some(kit), Some(want)) => kit_digest(kit, engine).map_or(true, |got| got != *want),
            _ => false,
        }
    };
    let not_saved: Vec<String> = spec
        .kits
        .iter()
        .filter(|k| !unresolved.contains(*k) && differs(world, k))
        .cloned()
        .collect();
    // Bringing forward, a kit the profile changed is built as another
    // creature in every module, so the search would build every changed kit
    // once per module of the save, for every world (most of an hour for a
    // save near the end of the game). A module whose creature template reads
    // the same bytes as one already tried builds the same kit: only modules
    // with a template not yet seen are built from.
    let mut tried: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    if spec.lenient {
        for kit in &spec.kits {
            if let Some(bytes) = read(manager, kit, ResourceType::Utc) {
                tried
                    .entry(kit.clone())
                    .or_default()
                    .insert(crate::dialogue::library::sha256_hex(&bytes));
            }
        }
    }
    let lenient = spec.lenient;
    // The module that built a kit first, for a kit no module builds as saved.
    let mut first_built: BTreeMap<String, String> = BTreeMap::new();
    let from_others = unresolved.clone();
    // Whether a module of `elsewhere` without any of the templates was asked:
    // the others like it read the same shared layers.
    let mut shared = false;
    let search: Vec<String> = others.iter().chain(elsewhere).cloned().collect();
    let unresolved = resolve_until_saved(
        &search,
        unresolved,
        not_saved.clone(),
        |module, templates| {
            if elsewhere.iter().any(|m| m == module) {
                let mut holds_one = false;
                for t in templates {
                    if let Ok(resref) = ResRef::new(t) {
                        let key = ResourceKey::new(resref, ResourceType::Utc);
                        holds_one = holds_one || holds(manager, module, &key)?;
                    }
                }
                if !holds_one && std::mem::replace(&mut shared, true) {
                    return Ok((templates.to_vec(), Vec::new()));
                }
            }
            select(manager, Some(module))?;
            let (now, mut left): (Vec<String>, Vec<String>) = if lenient {
                templates.iter().cloned().partition(|t| {
                    read(manager, t, ResourceType::Utc).is_some_and(|bytes| {
                        tried
                            .entry(t.clone())
                            .or_default()
                            .insert(crate::dialogue::library::sha256_hex(&bytes))
                    })
                })
            } else {
                (templates.to_vec(), Vec::new())
            };
            left.extend(
                crate::module::rebuild_spawn_kits(world, manager, &now, kit_cache).map_err(
                    |e| content_error("spawn data", "templates and kits", e.to_string()),
                )?,
            );
            for t in now.iter().filter(|t| !left.contains(*t)) {
                first_built
                    .entry(t.clone())
                    .or_insert_with(|| module.to_owned());
            }
            let other = now
                .iter()
                .filter(|t| !left.contains(*t) && differs(world, t))
                .cloned()
                .collect();
            Ok((left, other))
        },
    )?;
    select(manager, entry.module.as_deref())?;
    if lenient {
        // A kit no module builds as saved is taken as the world's own module
        // builds it, not as the last module the search tried.
        let own: Vec<String> = not_saved
            .into_iter()
            .filter(|k| differs(world, k))
            .collect();
        crate::module::rebuild_spawn_kits(world, manager, &own, kit_cache)
            .map_err(|e| content_error("spawn data", "templates and kits", e.to_string()))?;
        // One the world's own module has not is taken from the first module
        // that builds it: the save's come before the install's others.
        for kit in &from_others {
            if let Some(module) = first_built.get(kit).filter(|_| differs(world, kit)) {
                select(manager, Some(module))?;
                crate::module::rebuild_spawn_kits(
                    world,
                    manager,
                    std::slice::from_ref(kit),
                    kit_cache,
                )
                .map_err(|e| content_error("spawn data", "templates and kits", e.to_string()))?;
            }
        }
        select(manager, entry.module.as_deref())?;
    }
    if let Some(unsafe_items) = forward {
        for template in &unresolved {
            unsafe_items.push(UnsafeItem {
                kind: "spawn kit".into(),
                name: template.clone(),
                why: "a party member is built from it and the current content cannot build it"
                    .into(),
            });
        }
        let spawn =
            spawn_refs(world).map_err(|e| content_error("spawn data", "", e.to_string()))?;
        let kits = kit_refs(world).map_err(|e| content_error("spawn kit", "", e.to_string()))?;
        report.spawn_templates += spawn.len();
        report.kits += kits.len();
        return check_screens(world);
    }
    if let Some(template) = unresolved.first() {
        return Err(content_error(
            "spawn data",
            "templates and kits",
            format!("{template}.utc (spawn kit): required resource not found"),
        ));
    }
    phases.mark("derived digests");
    let combat = combat_animations_digest(world)
        .map_err(|e| content_error("combat animations", "catalog", e.to_string()))?;
    if combat != entry.combat_animations {
        return Err(content_error(
            "combat animations",
            "catalog",
            "another animations.2da / combatanimations.2da mapping",
        ));
    }
    let spawn = spawn_refs(world).map_err(|e| content_error("spawn data", "", e.to_string()))?;
    if let Some(name) = first_difference(&entry.spawn_templates, &spawn) {
        return Err(content_error(
            "spawn template",
            name,
            "another template, or other data resolved for it",
        ));
    }
    let encounters =
        encounter_digest(world).map_err(|e| content_error("encounter data", "", e.to_string()))?;
    if entry.encounters != encounters {
        return Err(content_error(
            "encounter data",
            "encounters",
            "another template, or other data resolved for it",
        ));
    }
    let kits = kit_refs(world).map_err(|e| content_error("spawn kit", "", e.to_string()))?;
    if let Some(name) = first_difference(&entry.kits, &kits) {
        return Err(content_error(
            "spawn kit",
            name,
            "another creature template, or other data resolved for it",
        ));
    }
    if world.script.is_some() {
        let plot = encode_digest(&world.objects.plot.rows())
            .map_err(|e| content_error("plot table", "plot", e.to_string()))?;
        if entry.plot.as_deref() != Some(plot.as_str()) {
            return Err(content_error("plot table", "plot", "another plot.2da"));
        }
    }
    report.spawn_templates += spawn.len();
    report.kits += kits.len();
    check_screens(world)
}

/// The derived flags the save holds twice agree.
fn check_screens(world: &World) -> Result<(), RestoreError> {
    // The party selection screen is open in the party table and in the
    // control state, which locks the context: the two agree, or the save is
    // not one this build wrote.
    // The two modal screens share the control state's flag: the open one
    // is exactly the one the control state says (ADR-0040).
    let galaxy_open = world.galaxy_map_open();
    let upgrade_open = world.upgrade_screen_open();
    let swoop_open = world.swoop_screen_open();
    let pazaak_open = world.pazaak_open();
    if usize::from(world.party_screen_open())
        + usize::from(galaxy_open)
        + usize::from(pazaak_open)
        + usize::from(upgrade_open)
        + usize::from(swoop_open)
        > 1
    {
        return Err(RestoreError::Mismatch(
            "two modal screens are open at once".into(),
        ));
    }
    if (world.party_screen_open() || galaxy_open || pazaak_open || upgrade_open || swoop_open)
        != world.control.screen_open()
    {
        return Err(RestoreError::Mismatch(
            "a modal screen is open in one of the world state and the control state only".into(),
        ));
    }
    Ok(())
}

/// Puts the content handles back into a deserialised world and its kept
/// modules, reading every resource the manifest names from the profile and
/// checking its digest.
///
/// Bringing forward ([`RestoreMode::BringForward`], ADR-0031 amendment 26),
/// a resource that is missing or differs is taken from the profile (the
/// saved version first, wherever the save's modules hold it; then the
/// version the world's module reads; a resource the profile no longer has
/// is left out), the programs and conversations of a world whose scripts
/// changed are closed over what their new versions name, and what cannot be
/// taken is returned as unsafe instead of refused.
///
/// # Errors
///
/// [`RestoreError::Content`] for the first resource that is missing or
/// differs (exact mode); [`RestoreError::Mismatch`] when the manifest does
/// not fit the world.
pub(crate) fn reattach(
    root: &mut World,
    manifest: &ContentManifest,
    ctx: RestoreContext<'_>,
    mode: RestoreMode,
    phases: &mut dyn RestorePhases,
    set: WorldSet,
) -> Result<(ReloadReport, Vec<UnsafeItem>), RestoreError> {
    let RestoreContext {
        manager,
        profile,
        talk,
        module_source,
    } = ctx;
    // The restore switches between the modules of the save many times (each
    // world, and the search for what a world carried from another module):
    // each module's capsules are opened once.
    let remembered = manager.remember_modules(true);
    let result = reattach_worlds(
        root,
        manifest,
        RestoreContext {
            manager: &mut *manager,
            profile,
            talk,
            module_source,
        },
        mode,
        phases,
        set,
    );
    manager.remember_modules(remembered);
    result
}

/// Which worlds of a save [`reattach`] gives their content.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WorldSet {
    /// Every world.
    All,
    /// The current world (the first of the manifest) alone.
    Current,
    /// The kept modules (every world but the first).
    Kept,
    /// The world at this index of the manifest alone.
    Only(usize),
}

impl WorldSet {
    fn has(self, index: usize) -> bool {
        match self {
            Self::All => true,
            Self::Current => index == 0,
            Self::Kept => index > 0,
            Self::Only(i) => i == index,
        }
    }
}

fn reattach_worlds(
    root: &mut World,
    manifest: &ContentManifest,
    ctx: RestoreContext<'_>,
    mode: RestoreMode,
    phases: &mut dyn RestorePhases,
    set: WorldSet,
) -> Result<(ReloadReport, Vec<UnsafeItem>), RestoreError> {
    let RestoreContext {
        manager,
        talk,
        module_source,
        ..
    } = ctx;
    let forward = mode == RestoreMode::BringForward;
    let mut unsafe_items: Vec<UnsafeItem> = Vec::new();
    let modules = manifest.modules();
    // A module the run left for good (`modulesave.2da` does not keep it) is no world of the save, but what the party carried out
    // of it still is. An exact restore looks in the install's other modules
    // last: the digest decides, and without a find the save is refused
    // (ADR-0031 amendment 39). Bringing forward looks for the saved version in
    // the same places before it takes another (amendment 47).
    let elsewhere = install_modules(manager, &modules);
    let wide: Vec<String> = modules.iter().chain(&elsewhere).cloned().collect();
    let mut report = ReloadReport::default();
    // Worlds share most of their programs: each (name, digest) is read and parsed once. A
    // program's digest says it is the saved script, whichever module it was found in.
    let mut read_programs: BTreeMap<(&str, &str), Arc<Program>> = BTreeMap::new();
    // The saved versions no module holds (bringing forward, every
    // script the profile changed): each is looked for once, not once a world.
    let mut nowhere: BTreeSet<(&str, &str)> = BTreeSet::new();
    // Party kits are built once and shared by the worlds that would build
    // them the same way.
    let mut kit_cache = crate::module::KitCache::default();
    let mut shared_rules: SharedBuilds<(Arc<cotoroid_rules::RulesTables>, String)> =
        SharedBuilds::default();
    let mut shared_templates: SharedBuilds<Option<(Uti, String)>> = SharedBuilds::default();
    // Bringing forward: the saved item templates looked for in the install's
    // other modules, found or not, once a restore.
    let mut abroad: BTreeMap<(String, String), Option<Uti>> = BTreeMap::new();
    for (index, entry) in manifest.worlds.iter().enumerate() {
        if !set.has(index) {
            continue;
        }
        if phases.stop() {
            return Err(RestoreError::Stopped);
        }
        let world = world_at(root, &entry.path).ok_or_else(|| {
            RestoreError::Mismatch(format!("no kept module at /{}", entry.path.join("/")))
        })?;
        phases.world(entry.module.as_deref());
        phases.mark("select module");
        select(manager, entry.module.as_deref())?;
        report.worlds += 1;
        // Bringing forward: the world is closed over what the new versions of
        // its programs and conversations name, and the `CreateObject`
        // templates are found again (ADR-0031 amendment 36).
        let mut found_spawn: Vec<(EntityKind, String)> = Vec::new();
        if let Some(sc) = &entry.scripts {
            let state = world.script.as_deref_mut().ok_or_else(|| {
                RestoreError::Mismatch("the manifest has scripts the world has not".into())
            })?;
            let Some(nss) = read(manager, "nwscript", ResourceType::Nss) else {
                if forward {
                    unsafe_items.push(UnsafeItem {
                        kind: "nwscript".into(),
                        name: "nwscript".into(),
                        why: "the current content has no engine-action table (nwscript.nss)".into(),
                    });
                    continue;
                }
                return Err(content_error("nwscript", "nwscript", "not in the profile"));
            };
            phases.mark("programs");
            let mut programs = BTreeMap::new();
            for (done, p) in sc.programs.iter().enumerate() {
                phases.part(done, sc.programs.len());
                if let Some(known) = read_programs.get(&(p.name.as_str(), p.digest.as_str())) {
                    programs.insert(p.name.clone(), known.clone());
                    report.programs += 1;
                    continue;
                }
                let key = (p.name.as_str(), p.digest.as_str());
                let found = match program(manager, p) {
                    Some(found) => Some(found),
                    None if nowhere.contains(&key) => None,
                    None => {
                        // A program carried from another module of the save.
                        phases.mark("programs: other modules");
                        let script = (p.name.as_str(), ResourceType::Ncs);
                        let module = entry.module.as_deref();
                        let found =
                            find_key_in_modules(manager, module, &wide, script, |m| program(m, p))?;
                        if found.is_some() {
                            report.programs_from_other_modules += 1;
                        } else {
                            nowhere.insert(key);
                        }
                        phases.mark("programs");
                        found
                    }
                };
                let found = match found {
                    Some(found) => found,
                    None if forward => {
                        // The version the profile has now, if any; a program
                        // the profile no longer has is left out.
                        let name = p.name.as_str();
                        let mut get = |m: &ResourceManager| {
                            read(m, name, ResourceType::Ncs)
                                .and_then(|b| Program::from_bytes(name, &b).ok())
                        };
                        let module = entry.module.as_deref();
                        let key = (name, ResourceType::Ncs);
                        let mut found =
                            find_key_in_modules(manager, module, &modules, key, &mut get)?;
                        if found.is_none() {
                            found =
                                find_key_in_modules(manager, module, &elsewhere, key, &mut get)?;
                        }
                        let Some(found) = found else {
                            continue;
                        };
                        programs.insert(p.name.clone(), Arc::new(found));
                        report.programs += 1;
                        continue;
                    }
                    None => {
                        return Err(content_error(
                            "program",
                            &p.name,
                            "missing, or not the saved script",
                        ));
                    }
                };
                let found = Arc::new(found);
                read_programs.insert((p.name.as_str(), p.digest.as_str()), found.clone());
                programs.insert(p.name.clone(), found);
                report.programs += 1;
            }
            phases.mark("script engine");
            let engine = match ScriptEngine::new(&nss, programs.clone()) {
                Ok(engine) => engine,
                Err(e) if forward => {
                    unsafe_items.push(UnsafeItem {
                        kind: "nwscript".into(),
                        name: "nwscript".into(),
                        why: format!("the current engine-action table does not load: {e}"),
                    });
                    continue;
                }
                Err(e) => return Err(content_error("nwscript", "nwscript", e.to_string())),
            };
            // Bringing forward, another registry is found by the manifest
            // comparison and refused there with everything else unsafe.
            if !forward && engine.fingerprint().to_hex() != sc.registry {
                return Err(content_error(
                    "nwscript",
                    "nwscript",
                    "another nwscript.nss (registry fingerprint)",
                ));
            }
            state.engine = Arc::new(engine);
            phases.mark("conversations");
            let mut loaded = Vec::with_capacity(sc.dialogues.len());
            for d in &sc.dialogues {
                if forward {
                    let module = entry.module.as_deref();
                    if let Some(known) = forward_dialogue(
                        manager,
                        &mut kit_cache.conversations,
                        module,
                        &modules,
                        &elsewhere,
                        d,
                    )? {
                        loaded.push(known.dialogue.as_ref().clone());
                        report.dialogues += 1;
                    }
                    continue;
                }
                // A conversation a party member carried from another module of
                // the save is not in this world's own. Two modules
                // may each have one of this name (KotOR II's `mand`): the
                // digest decides, and the first of the name is only taken to
                // say what differs.
                let module = entry.module.as_deref();
                let key = (d.name.as_str(), ResourceType::Dlg);
                let mut found = find_key_in_modules(manager, module, &wide, key, |m| {
                    read(m, &d.name, ResourceType::Dlg).filter(|bytes| {
                        short(&crate::dialogue::library::sha256_hex(bytes)) == d.digest
                    })
                })?;
                if found.is_none() {
                    found = find_key_in_modules(manager, module, &wide, key, |m| {
                        read(m, &d.name, ResourceType::Dlg)
                    })?;
                }
                let bytes = found
                    .ok_or_else(|| content_error("dialogue", &d.name, "not in the profile"))?;
                let known = kit_cache
                    .conversations
                    .parse(manager, &d.name, &bytes)
                    .ok_or_else(|| content_error("dialogue", &d.name, "does not parse"))?;
                let now = known
                    .now
                    .as_ref()
                    .ok_or_else(|| content_error("dialogue", &d.name, "cannot be encoded"))?;
                // Its voices and camera may be in the module it was carried
                // out of only (KotOR II's `carth`): it is read there as well,
                // and that module may be one the run left for good.
                let there = if now == d {
                    None
                } else {
                    kit_cache
                        .conversations
                        .as_saved(manager, module, &wide, d)?
                };
                if let Some(there) = there {
                    loaded.push(there.dialogue.as_ref().clone());
                    report.dialogues += 1;
                    continue;
                }
                if now != d {
                    let detail = if now.stunts != d.stunts {
                        let missing = d.stunts.iter().find(|s| !now.stunts.contains(s));
                        if let Some(s) = missing {
                            format!("changed or missing stunt source `{}`", s.stunt_model)
                        } else {
                            format!("changed stunt sources in `{}`", d.name)
                        }
                    } else {
                        "another conversation, other voice-over lengths or another camera model"
                            .to_string()
                    };
                    return Err(content_error("dialogue", &d.name, detail));
                }
                let dialogue = known.dialogue.as_ref().clone();
                loaded.push(dialogue);
                report.dialogues += 1;
            }
            if forward {
                phases.mark("conversations: new names");
                let mut by_name: BTreeMap<String, LoadedDialogue> =
                    loaded.into_iter().map(|d| (d.name.clone(), d)).collect();
                let before = programs.len();
                found_spawn = crate::module::close_brought_forward(
                    manager,
                    &nss,
                    &mut programs,
                    &mut by_name,
                    &mut kit_cache.conversations,
                );
                if programs.len() != before {
                    // Same table: it loaded above.
                    let engine = ScriptEngine::new(&nss, programs)
                        .map_err(|e| content_error("nwscript", "nwscript", e.to_string()))?;
                    state.engine = Arc::new(engine);
                }
                loaded = by_name.into_values().collect();
            }
            state.dialogues = Arc::new(DialogueLibrary::new(
                loaded,
                sc.cameras.iter().copied().collect(),
            ));
        } else if world.script.is_some() {
            return Err(RestoreError::Mismatch(
                "the world has scripts the manifest has not".into(),
            ));
        }
        phases.mark("rules tables");
        world.rules = if let Some(digest) = &entry.rules {
            report.rules += 1;
            let (rules, now) = match shared_rules.find(manager, "", &[]) {
                Some(known) => known,
                None => {
                    let source = RecordedTables {
                        manager,
                        touched: std::cell::RefCell::new(BTreeSet::new()),
                    };
                    let mut rules = cotoroid_rules::RulesTables::load_report(&source).tables;
                    rules.set_game_traits(manager.game().traits());
                    let now = rules_digest(&rules)
                        .map_err(|e| content_error("rules", "tables", e.to_string()))?;
                    let built = (Arc::new(rules), now);
                    shared_rules.remember(
                        manager,
                        "",
                        Vec::new(),
                        source.touched.into_inner(),
                        built.clone(),
                    );
                    built
                }
            };
            if !forward && now != *digest {
                return Err(content_error("rules", "tables", "another rules table set"));
            }
            Some(rules)
        } else {
            None
        };
        world.talk = match (&entry.talk, &talk) {
            (None, _) => None,
            (Some(digest), Some(t)) if t.digest() == digest => Some(t.clone()),
            // Bringing forward: the profile's table, or none.
            (Some(_), t) if forward => t.clone(),
            (Some(_), Some(_)) => {
                return Err(content_error(
                    "talk table",
                    "dialog.tlk",
                    "another talk table",
                ));
            }
            (Some(_), None) => {
                return Err(content_error(
                    "talk table",
                    "dialog.tlk",
                    "the save had one and the run has none",
                ));
            }
        };
        let others: Vec<String> = if forward { &modules } else { &wide }
            .iter()
            .filter(|m| Some(*m) != entry.module.as_ref())
            .cloned()
            .collect();
        phases.mark("item templates");
        let mut templates = BTreeMap::new();
        // Names read but with another digest, for the error.
        let mut differing = BTreeSet::new();
        let digests: BTreeMap<&str, &str> = entry
            .item_templates
            .iter()
            .map(|t| (t.name.as_str(), t.digest.as_str()))
            .collect();
        let mut take = |manager: &ResourceManager, names: &[String]| {
            let mut left = Vec::new();
            for name in names {
                match shared_item_template(&mut shared_templates, manager, name)? {
                    Some((uti, d)) if digests.get(name.as_str()) == Some(&d.as_str()) => {
                        templates.insert(name.clone(), uti);
                    }
                    Some(_) => {
                        differing.insert(name.clone());
                        left.push(name.clone());
                    }
                    None => left.push(name.clone()),
                }
            }
            Ok::<_, RestoreError>(left)
        };
        let names: Vec<String> = entry
            .item_templates
            .iter()
            .map(|t| t.name.clone())
            .collect();
        let unresolved = take(manager, &names)?;
        // The template of an item carried out of another module of the run
        // came from that module's resources (`items/carry.rs`), which the
        // current module may lack or hold another file under the same name:
        // look in the other modules of the save, in the manifest's order. The
        // digest decides.
        let carried = unresolved.len();
        let unresolved = resolve_in_other_modules(&others, unresolved, |module, names| {
            select(manager, Some(module))?;
            take(manager, names)
        })?;
        select(manager, entry.module.as_deref())?;
        if forward {
            // The saved version first, in the install's other modules too: an
            // item carried out of a module the run left for good came from
            // none of the save's (ADR-0031 amendment 45). Then the version
            // the profile has now, if any; a template the profile no longer
            // has is left out (making an item from it is refused as for any
            // template the load did not find), and one a carried item needs
            // is reported ([`World::carried_without_template`]).
            for name in &unresolved {
                let key = (name.as_str(), ResourceType::Uti);
                let module = entry.module.as_deref();
                let digest = digests.get(name.as_str()).copied().unwrap_or_default();
                let saved = (name.clone(), digest.to_owned());
                let mut found = match abroad.get(&saved) {
                    Some(known) => known.clone(),
                    None => {
                        let found = find_key_in_modules(manager, module, &elsewhere, key, |m| {
                            item_template(m, name)
                                .ok()
                                .flatten()
                                .filter(|(_, d)| d == digest)
                                .map(|(uti, _)| uti)
                        })?;
                        abroad.insert(saved, found.clone());
                        found
                    }
                };
                for set in [&modules, &elsewhere] {
                    if found.is_none() {
                        found = find_key_in_modules(manager, module, set, key, |m| {
                            item_template(m, name).ok().flatten().map(|(uti, _)| uti)
                        })?;
                    }
                }
                if let Some(uti) = found {
                    templates.insert(name.clone(), uti);
                }
            }
        } else if let Some(name) = unresolved.first() {
            let detail = if differing.contains(name) {
                "another item template"
            } else {
                "missing or unreadable"
            };
            return Err(content_error("item template", name, detail));
        }
        report.item_templates += templates.len();
        report.item_templates_from_other_modules += carried;
        world.items.stat = Arc::new(ItemStatic {
            table: world.items.stat.table.clone(),
            table_digest: world.items.stat.table_digest.clone(),
            templates,
        });
        world.transit.source = module_source.clone();
        rebuild_derived(
            world,
            entry,
            &found_spawn,
            manager,
            &others,
            if forward { &elsewhere } else { &[] },
            &mut report,
            forward.then_some(&mut unsafe_items),
            phases,
            &mut kit_cache,
        )?;
    }
    report.kit_builds = kit_cache.builds;
    report.kit_builds_shared = kit_cache.hits;
    phases.mark("select current module");
    select(
        manager,
        manifest.worlds.first().and_then(|w| w.module.as_deref()),
    )?;
    Ok((report, unsafe_items))
}

/// The modules of the install that are not among `known`, lowercase and in
/// name order; none for a manager without a profile source.
fn install_modules(manager: &ResourceManager, known: &[String]) -> Vec<String> {
    manager
        .module_names()
        .unwrap_or_default()
        .iter()
        .map(|m| m.to_string_lossy().to_ascii_lowercase())
        .filter(|m| !known.iter().any(|k| k.eq_ignore_ascii_case(m)))
        .collect()
}

/// `get` with the world's module selected, else with each other module of
/// the save in the manifest's order; the world's module is selected again
/// after.
fn find_in_modules<T>(
    manager: &mut ResourceManager,
    module: Option<&str>,
    modules: &[String],
    mut get: impl FnMut(&ResourceManager) -> Option<T>,
) -> Result<Option<T>, RestoreError> {
    if let Some(found) = get(manager) {
        return Ok(Some(found));
    }
    let mut found = None;
    for other in modules.iter().filter(|m| Some(m.as_str()) != module) {
        select(manager, Some(other))?;
        found = get(manager);
        if found.is_some() {
            break;
        }
    }
    select(manager, module)?;
    Ok(found)
}

/// [`find_in_modules`] for a `get` that reads nothing but the resource `key`
/// (its name and type). A module whose own capsules do not hold it reads it
/// from the layers every module shares, so only one such module is tried;
/// the others are skipped without being selected.
fn find_key_in_modules<T>(
    manager: &mut ResourceManager,
    module: Option<&str>,
    modules: &[String],
    key: (&str, ResourceType),
    mut get: impl FnMut(&ResourceManager) -> Option<T>,
) -> Result<Option<T>, RestoreError> {
    if let Some(found) = get(manager) {
        return Ok(Some(found));
    }
    let Ok(resref) = ResRef::new(key.0) else {
        return Ok(None);
    };
    let key = ResourceKey::new(resref, key.1);
    // Whether the shared layers' resource was tried: by the world's own
    // module, if it does not hold another.
    let mut shared = match module {
        Some(m) => !holds(manager, m, &key)?,
        None => manager.current_module().is_none(),
    };
    let mut found = None;
    for other in modules.iter().filter(|m| Some(m.as_str()) != module) {
        if !holds(manager, other, &key)? {
            if shared {
                continue;
            }
            shared = true;
        }
        select(manager, Some(other))?;
        found = get(manager);
        if found.is_some() {
            break;
        }
    }
    select(manager, module)?;
    Ok(found)
}

/// Whether the capsules of `module` hold `key`.
fn holds(
    manager: &mut ResourceManager,
    module: &str,
    key: &ResourceKey,
) -> Result<bool, RestoreError> {
    let name = ResRef::new(module).map_err(|_| content_error("module", module, "not a name"))?;
    match manager.module_holds(&name, key) {
        Ok(holds) => Ok(holds),
        // Synthetic managers contain layers directly, without a profile source.
        Err(cotoroid_resources::ResourceError::Unavailable(_)) => Ok(false),
        Err(e) => Err(content_error("module", module, e.to_string())),
    }
}

/// Bringing forward: conversation `d` as the exact restore reads it (the
/// bytes from the world's module, else from the first other module of the
/// save that has them, parsed with the world's module selected) when that
/// is the saved version; else the saved version wherever another module of
/// the save, or of the install (`elsewhere`, a module left for good, amendment
/// 47), holds it; else the version first read; `None` when the profile no
/// longer has it. A save whose conversations match therefore reads every one
/// exactly as the exact restore does.
fn forward_dialogue(
    manager: &mut ResourceManager,
    conversations: &mut Conversations,
    module: Option<&str>,
    modules: &[String],
    elsewhere: &[String],
    d: &DialogueRef,
) -> Result<Option<Arc<KnownDialogue>>, RestoreError> {
    let same = |known: &Arc<KnownDialogue>| known.now.as_ref() == Some(d);
    let first = find_in_modules(manager, module, modules, |m| {
        read(m, &d.name, ResourceType::Dlg)
    })?
    .and_then(|bytes| conversations.parse(manager, &d.name, &bytes));
    if let Some(first) = first.as_ref().filter(|x| same(x)) {
        return Ok(Some(first.clone()));
    }
    if let Some(exact) = conversations.as_saved(manager, module, modules, d)? {
        return Ok(Some(exact));
    }
    let key = (d.name.as_str(), ResourceType::Dlg);
    if let Some(exact) = find_key_in_modules(manager, module, elsewhere, key, |m| {
        conversations.read(m, &d.name).filter(same)
    })? {
        return Ok(Some(exact));
    }
    if first.is_some() {
        return Ok(first);
    }
    find_key_in_modules(manager, module, elsewhere, key, |m| {
        conversations.read(m, &d.name)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    /// A spawn kit carried from an earlier module is built from
    /// that module's resources. Each other module of the save is asked in
    /// the manifest's order for what is still unresolved, and only what it
    /// gives is taken off the list.
    #[test]
    fn kits_left_over_are_looked_for_in_the_other_modules_in_order() {
        let mut asked: Vec<(String, Vec<String>)> = Vec::new();
        let got = resolve_in_other_modules(
            &names(&["m_a", "m_b", "m_c"]),
            names(&["kit_x", "kit_y"]),
            |module, templates| {
                asked.push((module.to_owned(), templates.to_vec()));
                // Only module `m_b` holds `kit_x`.
                Ok(templates
                    .iter()
                    .filter(|t| !(module == "m_b" && *t == "kit_x"))
                    .cloned()
                    .collect())
            },
        )
        .expect("resolves");
        assert_eq!(got, names(&["kit_y"]), "kit_y is nowhere");
        assert_eq!(
            asked,
            vec![
                ("m_a".to_owned(), names(&["kit_x", "kit_y"])),
                ("m_b".to_owned(), names(&["kit_x", "kit_y"])),
                ("m_c".to_owned(), names(&["kit_y"])),
            ]
        );
    }

    /// A module that builds a kit as another creature
    /// (the Unknown World summit's own Bastila) does not end the search; a
    /// later module that builds the saved one does.
    #[test]
    fn a_kit_built_as_another_creature_is_looked_for_further() {
        let mut asked: Vec<(String, Vec<String>)> = Vec::new();
        let got = resolve_until_saved(
            &names(&["m_a", "m_b", "m_c"]),
            names(&["kit_x", "kit_z"]),
            names(&["kit_y"]),
            |module, kits| {
                asked.push((module.to_owned(), kits.to_vec()));
                match module {
                    // m_a builds kit_x, but not as it was saved.
                    "m_a" => Ok((names(&["kit_y", "kit_z"]), names(&["kit_x"]))),
                    // m_b builds kit_x and kit_y as saved.
                    "m_b" => Ok((names(&["kit_z"]), Vec::new())),
                    _ => Ok((kits.to_vec(), Vec::new())),
                }
            },
        )
        .expect("resolves");
        assert_eq!(got, names(&["kit_z"]), "kit_z is nowhere");
        assert_eq!(
            asked,
            vec![
                ("m_a".to_owned(), names(&["kit_x", "kit_z", "kit_y"])),
                ("m_b".to_owned(), names(&["kit_x", "kit_z", "kit_y"])),
                ("m_c".to_owned(), names(&["kit_z"])),
            ]
        );
    }

    #[test]
    fn a_kit_no_module_builds_as_saved_is_not_reported_missing() {
        let got = resolve_until_saved(&names(&["m_a"]), Vec::new(), names(&["kit_x"]), |_, _| {
            Ok((Vec::new(), names(&["kit_x"])))
        })
        .expect("resolves");
        assert!(got.is_empty(), "built, so the digest check names it");
    }

    #[test]
    fn nothing_is_asked_when_nothing_is_left_over() {
        let got = resolve_in_other_modules(&names(&["m_a"]), Vec::new(), |_, _| {
            panic!("no module is asked");
        })
        .expect("resolves");
        assert!(got.is_empty());
    }

    #[test]
    fn the_search_stops_when_the_last_template_is_found() {
        let mut asked = 0;
        let got = resolve_in_other_modules(&names(&["m_a", "m_b"]), names(&["kit_x"]), |_, _| {
            asked += 1;
            Ok(Vec::new())
        })
        .expect("resolves");
        assert!(got.is_empty());
        assert_eq!(asked, 1, "m_b is not asked");
    }
}

/// Measurement only (`saves cotoroid bench-load --per-world`): reattaches world `index` of `manifest`
/// alone, with nothing shared from the other worlds, as a restore that
/// rebuilt a kept module only when it is entered again would. Nothing is
/// checked beyond what reattaching checks.
pub(crate) fn reattach_one(
    root: &mut World,
    manifest: &ContentManifest,
    ctx: RestoreContext<'_>,
    index: usize,
    phases: &mut dyn RestorePhases,
) -> Result<(), RestoreError> {
    let RestoreContext {
        manager,
        profile,
        talk,
        module_source,
    } = ctx;
    let remembered = manager.remember_modules(true);
    let result = reattach_worlds(
        root,
        manifest,
        RestoreContext {
            manager: &mut *manager,
            profile,
            talk,
            module_source,
        },
        RestoreMode::Exact,
        phases,
        WorldSet::Only(index),
    );
    manager.remember_modules(remembered);
    result.map(|_| ())
}

#[cfg(test)]
mod shared_builds_tests {
    use super::*;
    use cotoroid_resources::{MemoryProvider, ProviderKind, SharedProvider};

    fn provider(id: &str, kind: ProviderKind, files: &[(&str, &[u8])]) -> SharedProvider {
        let mut p = MemoryProvider::new(id, kind);
        for (name, bytes) in files {
            p.push(ResourceKey::parse(name).expect("key"), *bytes);
        }
        Arc::new(p)
    }

    fn key(name: &str) -> ResourceKey {
        ResourceKey::parse(name).expect("key")
    }

    /// A build is taken again only where every key it asked for is won by
    /// the same provider, and from the same source bytes.
    #[test]
    fn a_build_is_shared_only_where_every_key_comes_from_the_same_file() {
        let shared_layer = provider(
            "bif:templates",
            ProviderKind::Chitin,
            &[("a.utc", b"A"), ("b.utc", b"B")],
        );
        let module = |id: &str, files: &[(&str, &[u8])]| {
            let mut layers = BTreeMap::new();
            layers.insert(ProviderKind::Chitin, vec![shared_layer.clone()]);
            if !files.is_empty() {
                layers.insert(
                    ProviderKind::ModuleCapsule,
                    vec![provider(id, ProviderKind::ModuleCapsule, files)],
                );
            }
            ResourceManager::from_layers(layers).expect("stack")
        };
        let plain = module("module:m1.mod", &[("x.are", b"1")]);
        let other_plain = module("module:m2.mod", &[("y.are", b"2")]);
        let overriding = module("module:m3.mod", &[("b.utc", b"B3")]);
        let adding = module("module:m4.mod", &[("c.utc", b"C4")]);

        let mut shared: SharedBuilds<u32> = SharedBuilds::default();
        let keys = BTreeSet::from([key("a.utc"), key("b.utc"), key("c.utc")]);
        shared.remember(&plain, "kit", b"src".to_vec(), keys, 7);

        assert_eq!(shared.find(&plain, "kit", b"src"), Some(7));
        assert_eq!(
            shared.find(&other_plain, "kit", b"src"),
            Some(7),
            "another module whose capsule holds none of the keys"
        );
        assert_eq!(
            shared.find(&overriding, "kit", b"src"),
            None,
            "a module that overrides a key read"
        );
        assert_eq!(
            shared.find(&adding, "kit", b"src"),
            None,
            "a module that has a key the build found missing"
        );
        assert_eq!(
            shared.find(&plain, "kit", b"other"),
            None,
            "other source bytes"
        );
        assert_eq!(shared.find(&plain, "other", b"src"), None, "another name");
    }

    /// A conversation is parsed again only where a file it is made of is
    /// another one, and gives what the first reading gave.
    #[test]
    fn a_conversation_is_parsed_once_for_the_files_it_is_made_of() {
        use cotoroid_formats::dlg::{Dlg, DlgNode};
        let voiced = DlgNode {
            vo_resref: Some(cotoroid_formats::gff::ResRef::new("line1")),
            ..DlgNode::default()
        };
        let dlg = Dlg {
            entries: vec![voiced],
            ..Dlg::default()
        };
        let bytes = dlg.to_bytes().expect("dlg");
        let shared_layer = provider("bif:data", ProviderKind::Chitin, &[("talk.dlg", &bytes)]);
        let module = |id: &str, files: &[(&str, &[u8])]| {
            let mut layers = BTreeMap::new();
            layers.insert(ProviderKind::Chitin, vec![shared_layer.clone()]);
            layers.insert(
                ProviderKind::ModuleCapsule,
                vec![provider(id, ProviderKind::ModuleCapsule, files)],
            );
            ResourceManager::from_layers(layers).expect("stack")
        };
        let one = module("module:m1.mod", &[("x.are", b"1")]);
        let two = module("module:m2.mod", &[("y.are", b"2")]);
        let voice = module("module:m3.mod", &[("line1.wav", b"RIFF")]);

        let mut memory = Conversations::default();
        let first = memory.parse(&one, "talk", &bytes).expect("parses");
        let wav = ResourceKey::parse("line1.wav").expect("key");
        assert!(first.keys.contains(&wav), "its voice is one of its files");
        let same = memory.parse(&two, "talk", &bytes).expect("parses");
        assert!(Arc::ptr_eq(&first, &same));
        let other = memory.parse(&voice, "talk", &bytes).expect("parses");
        assert!(!Arc::ptr_eq(&first, &other));
        let (fresh, _) = saved_dialogue(&two, "talk", &bytes).expect("parses");
        assert_eq!(*same.dialogue, fresh);
        // Asked by name, a module that reads it is not asked again.
        let read = memory.read(&one, "talk").expect("reads");
        assert!(Arc::ptr_eq(&first, &read));
        assert!(memory.read(&one, "nothing").is_none());
    }
}

/// (ADR-0031 amendment 34) Gives the kept modules `kept` (the top-level
/// kept worlds of a restored save, by name) the content of `manifest`'s
/// worlds after the first, on copies, and checks the result as an exact
/// restore does: each item's digest while it is read, then the manifest of
/// the kept worlds against the saved one. Returns the copies.
pub(crate) fn attach_kept(
    manifest: &ContentManifest,
    kept: BTreeMap<String, Arc<World>>,
    ctx: RestoreContext<'_>,
    phases: &mut dyn RestorePhases,
) -> Result<BTreeMap<String, Arc<World>>, RestoreError> {
    // A stand-in root: the manifest's paths start below it, and its own
    // entry (the current world's) is not built.
    let mut root = World::new(0);
    root.transit.kept = kept;
    reattach(
        &mut root,
        manifest,
        ctx,
        RestoreMode::Exact,
        phases,
        WorldSet::Kept,
    )?;
    phases.mark("kept manifest");
    let now = ContentManifest::of(&root).map_err(|e| RestoreError::Mismatch(e.to_string()))?;
    if now.worlds.get(1..) != manifest.worlds.get(1..) {
        let name = now
            .worlds
            .iter()
            .skip(1)
            .zip(manifest.worlds.iter().skip(1))
            .find(|(a, b)| a != b)
            .map(|(a, _)| a.path.join("/"))
            .unwrap_or_default();
        return Err(content_error(
            "kept module",
            &name,
            "its content read again is not the save's",
        ));
    }
    Ok(std::mem::take(&mut root.transit.kept))
}
