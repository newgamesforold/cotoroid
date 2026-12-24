// SPDX-License-Identifier: GPL-3.0-or-later

//! Building the plot-route graph of a profile (`specs/plot-graph.md`).
//!
//! The builder walks every module of the install, each with its own resource
//! stack (ADR-0007 layer 2), and adds the nodes and edges that module's
//! content implies: the module, area and object scripts, the conversations
//! the objects start, the transitions of doors and triggers, and, for each
//! script it meets, the effects found by [`crate::script_effects`]. The
//! global layers contribute the conversations that no module starts.
//!
//! **Context.** A name in a script or a conversation is resolved in the stack
//! of the module the script runs in, so one conversation or script can lead to
//! different scripts in different modules (a module capsule may carry its own
//! copy of a script). The builder therefore resolves every reference in the
//! module being built and gives a resource a module-qualified id
//! (`script:<resref>@<module>`) only when the copy that wins is one of that
//! module's own capsules; everything else is shared.
//!
//! Nothing here depends on a module, tag or resref of the game.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::Arc;

use cotoroid_formats::dlg::{Dlg, DlgPlace, ScriptParams, ScriptRole};
use cotoroid_formats::gff::{Gff, Struct, Value};
use cotoroid_formats::git::{Git, GitKind, GitObject};
use cotoroid_formats::ifo::Ifo;
use cotoroid_formats::jrl::Jrl;
use cotoroid_formats::ncs::{Ncs, Operands};
use cotoroid_formats::twoda::TwoDa;
use cotoroid_ncs::ActionRegistry;
use cotoroid_resources::{
    Located, ProviderKind, ResRef, ResourceKey, ResourceManager, ResourceType,
};

use super::model::{
    DynamicJournalWrite, EdgeKind, JournalCategoryInfo, JournalEntryInfo, LINK_READ_PREFIX, NodeId,
    NodeKind, PARAM_WRITE_LABEL, PLOT_PART_COST, PlotGraph, TransitionFact, UpgradePart,
};
use crate::profile::ContentError;
use crate::script_effects::{
    ArgValue, Cmp, Const, Effect, EffectKind, EffectTable, ScriptEffects, analyze,
};

/// The resref of the one journal of KotOR I.
const JOURNAL: &str = "global";
/// The module information resource of a module (always this name).
const MODULE_IFO: &str = "module";
/// The global-variable table.
const GLOBAL_TABLE: &str = "globalcat";
/// The upgrade parts of weapons and armour.
const UPGRADE_TABLE: &str = "upgrade";
/// The recipes of the workbench (KotOR II).
const RECIPE_TABLE: &str = "itemcreate";
/// The declaration file the action registry is built from.
pub const NWSCRIPT: &str = "nwscript";

/// The stacks of an install, switched one module at a time.
///
/// [`ResourceManager`] implements it for a real profile; tests implement it
/// over in-memory providers.
pub trait ModuleSwitch {
    /// The manager whose current module is the one last entered.
    fn manager(&self) -> &ResourceManager;
    /// The modules of the install, sorted.
    ///
    /// # Errors
    ///
    /// A [`ContentError`] if the install cannot be listed.
    fn module_names(&self) -> Result<Vec<ResRef>, ContentError>;
    /// Make `module` current (`None`: no module).
    ///
    /// # Errors
    ///
    /// A [`ContentError`] if the module cannot be opened.
    fn enter(&mut self, module: Option<&ResRef>) -> Result<(), ContentError>;
}

impl ModuleSwitch for ResourceManager {
    fn manager(&self) -> &ResourceManager {
        self
    }

    fn module_names(&self) -> Result<Vec<ResRef>, ContentError> {
        Ok(ResourceManager::module_names(self)?)
    }

    fn enter(&mut self, module: Option<&ResRef>) -> Result<(), ContentError> {
        self.set_module_by_name(module)?;
        Ok(())
    }
}

/// Lowercase an ASCII name.
fn lower(s: &str) -> String {
    s.to_ascii_lowercase()
}

fn key_of(name: &str, restype: ResourceType) -> Option<ResourceKey> {
    ResRef::new(name).ok().map(|r| ResourceKey::new(r, restype))
}

fn is_module_layer(kind: ProviderKind) -> bool {
    matches!(kind, ProviderKind::ModuleCapsule | ProviderKind::ModuleLips)
}

/// True for the labels that hold a script resref: `On...`, `Script...` and
/// the module's `Mod_On...`.
fn is_script_label(label: &str) -> bool {
    label.starts_with("On") || label.starts_with("Script") || label.starts_with("Mod_On")
}

/// The non-empty resref-typed script fields of a struct, lowercase.
fn script_slots(s: &Struct) -> Vec<(String, String)> {
    s.fields
        .iter()
        .filter(|f| is_script_label(&f.label))
        .filter_map(|f| match &f.value {
            Value::ResRef(r) if !r.is_empty() => Some((f.label.clone(), lower(r.as_str()))),
            _ => None,
        })
        .collect()
}

/// A resref-like field (`ResRef` or string typed), lowercase, non-empty.
fn resref_field(s: &Struct, label: &str) -> Option<String> {
    match s.get(label)? {
        Value::ResRef(r) if !r.is_empty() => Some(lower(r.as_str())),
        Value::ExoString(t) if !t.is_empty() => Some(lower(t)),
        _ => None,
    }
}

fn string_field(s: &Struct, label: &str) -> Option<String> {
    match s.get(label)? {
        Value::ExoString(t) if !t.is_empty() => Some(t.clone()),
        Value::ResRef(r) if !r.is_empty() => Some(r.as_str().to_owned()),
        _ => None,
    }
}

fn blueprint_type(kind: GitKind) -> Option<ResourceType> {
    Some(match kind {
        GitKind::Creature => ResourceType::Utc,
        GitKind::Door => ResourceType::Utd,
        GitKind::Placeable => ResourceType::Utp,
        GitKind::Waypoint => ResourceType::Utw,
        GitKind::Trigger => ResourceType::Utt,
        GitKind::Sound => ResourceType::Uts,
        GitKind::Encounter => ResourceType::Ute,
        GitKind::Store => ResourceType::Utm,
        GitKind::Camera => return None,
    })
}

/// Blueprint types a created object can have, in lookup order.
const CREATABLE: [ResourceType; 8] = [
    ResourceType::Utc,
    ResourceType::Utp,
    ResourceType::Utd,
    ResourceType::Utw,
    ResourceType::Utt,
    ResourceType::Uts,
    ResourceType::Ute,
    ResourceType::Utm,
];

/// The module being built; `""` means the stack with no module.
struct Cx<'m> {
    mgr: &'m ResourceManager,
    module: &'m str,
}

enum Task {
    Script {
        node: NodeId,
        key: ResourceKey,
        located: Located,
    },
    Dialogue {
        id: String,
    },
    Template {
        node: NodeId,
        key: ResourceKey,
    },
}

/// (KotOR II) How many parameter-indexed locals of its owner a link condition
/// reads at once to count as a lock's check (see `mark_checked_locals`).
const CHECKED_LOCALS_MIN: usize = 3;

/// A built conversation: what the contexts that start it still have to
/// resolve.
#[derive(Debug, Clone)]
struct DlgBuilt {
    /// `(source node, role label, script resref)`.
    scripts: Vec<(NodeId, String, String)>,
    /// (KotOR II) The parameters each script is handed.
    params: Vec<ParamUse>,
}

/// (KotOR II) A script a conversation hands parameters to.
#[derive(Debug, Clone)]
struct ParamUse {
    /// The node: the line a link leaves (the root for an opening link), or
    /// the line whose action script it is.
    node: NodeId,
    /// For a link's condition, the line it leads to; `None` for an action.
    target: Option<NodeId>,
    /// The script.
    script: String,
    /// The integer values.
    ints: [i32; 5],
    /// The string, lowercased, if any.
    text: Option<String>,
}

impl ParamUse {
    fn new(node: NodeId, target: Option<NodeId>, script: &str, p: &ScriptParams) -> Self {
        Self {
            node,
            target,
            script: lower(script),
            ints: p.values(),
            text: p.text.as_deref().filter(|t| !t.is_empty()).map(lower),
        }
    }
}

/// (KotOR II) Attributes of a script node: the globals it reads or writes
/// through a conversation's parameters, `name|cmp|value` joined by `;`,
/// where `name` is `$s` for the string parameter, `value` is `$pN` for
/// integer parameter `N` and `cmp` is `*` for a read compared with
/// nothing (see `resolve_param_globals`).
const PARAM_GLOBAL_READS: &str = "param_global_reads";
const PARAM_GLOBAL_WRITES: &str = "param_global_writes";

/// (KotOR II) Attribute of a script node: the modules it starts only when a
/// conversation hands it certain parameters, `module|waypoint|n=v,v&n=v`
/// joined by `;` (see `resolve_param_modules`).
const PARAM_MODULES: &str = "param_modules";

/// The standard factions a `ChangeToStandardFaction` to which turns nobody
/// hostile (names of the profile's `nwscript.nss`).
const SAFE_FACTIONS: &[&str] = &[
    "STANDARD_FACTION_FRIENDLY_1",
    "STANDARD_FACTION_FRIENDLY_2",
    "STANDARD_FACTION_NEUTRAL",
    "STANDARD_FACTION_SURRENDER_1",
    "STANDARD_FACTION_SURRENDER_2",
];

struct Builder<'r> {
    g: PlotGraph,
    registry: &'r ActionRegistry,
    table: EffectTable,
    jrl_exact: BTreeMap<String, usize>,
    jrl_lower: BTreeMap<String, usize>,
    cache: BTreeMap<(String, String), Option<Arc<ScriptEffects>>>,
    done_scripts: BTreeSet<(NodeId, String)>,
    done_templates: BTreeSet<(NodeId, String)>,
    dlgs: BTreeMap<String, DlgBuilt>,
    dlg_attached: BTreeSet<(String, String)>,
    dlg_started: BTreeSet<String>,
    module_set: BTreeSet<String>,
    queue: VecDeque<Task>,
    /// Objects whose templates or placed copies carry items, by item tag,
    /// kept until the scripts have said which tags matter.
    holds: Vec<PendingHold>,
    /// The tag of an item template (`None`: not found), by resref and module.
    item_tags: BTreeMap<(String, String), Option<String>>,
    /// `(script, module, lowercase tag)`: what an unlocking script opens,
    /// joined in [`Builder::finish`].
    opens: Vec<(NodeId, String, String)>,
    /// Doors without a script, conversation or link, by lowercase tag: they
    /// become nodes only if a script opens them ([`Builder::join_opens`]).
    plain_doors: BTreeMap<String, Vec<PlainDoor>>,
}

/// A placed door that has nothing of its own to follow.
struct PlainDoor {
    area: NodeId,
    module: String,
    index: usize,
    tag: String,
    template: Option<String>,
}

/// An object that carries items.
struct PendingHold {
    area: NodeId,
    module: String,
    kind: &'static str,
    index: usize,
    tag: String,
    template: Option<String>,
    items: BTreeSet<String>,
}

/// Build the plot-route graph of an install.
///
/// `registry` is the action registry of the profile (the winner of
/// `nwscript.nss`); the routines of interest are found in it by name.
///
/// # Errors
///
/// A [`ContentError`] if the stacks cannot be listed or entered with no
/// module. A module that cannot be opened or read is a note, not an error.
pub fn build_graph(
    src: &mut dyn ModuleSwitch,
    registry: &ActionRegistry,
    profile: &str,
) -> Result<PlotGraph, ContentError> {
    let mut b = Builder {
        g: PlotGraph::new(profile),
        registry,
        table: EffectTable::from_registry(registry),
        jrl_exact: BTreeMap::new(),
        jrl_lower: BTreeMap::new(),
        cache: BTreeMap::new(),
        done_scripts: BTreeSet::new(),
        done_templates: BTreeSet::new(),
        dlgs: BTreeMap::new(),
        dlg_attached: BTreeSet::new(),
        dlg_started: BTreeSet::new(),
        module_set: BTreeSet::new(),
        queue: VecDeque::new(),
        holds: Vec::new(),
        item_tags: BTreeMap::new(),
        opens: Vec::new(),
        plain_doors: BTreeMap::new(),
    };
    b.g.fingerprint = registry.fingerprint().to_hex();
    for name in &b.table.missing {
        b.g.notes
            .push(format!("the registry declares no routine `{name}`"));
    }

    let modules = src.module_names()?;
    b.module_set = modules.iter().map(ToString::to_string).collect();
    src.enter(None)?;
    b.load_global_tables(src.manager());

    for m in &modules {
        let name = m.to_string();
        if let Err(e) = src.enter(Some(m)) {
            b.g.notes
                .push(format!("module {name}: cannot be opened ({e})"));
            b.g.count("modules.unopenable", 1);
            continue;
        }
        let cx = Cx {
            mgr: src.manager(),
            module: &name,
        };
        b.build_module(&cx);
        b.drain(&cx);
    }

    // Conversations of the global layers that no module started.
    src.enter(None)?;
    let cx = Cx {
        mgr: src.manager(),
        module: "",
    };
    b.global_dialogues(&cx);
    b.drain(&cx);

    b.finish();
    Ok(b.g)
}

impl Builder<'_> {
    // ------------------------------------------------------------------
    // Global tables
    // ------------------------------------------------------------------

    fn load_global_tables(&mut self, mgr: &ResourceManager) {
        // The journal.
        let jrl = key_of(JOURNAL, ResourceType::Jrl)
            .and_then(|k| mgr.resolve(&k).ok().flatten())
            .and_then(|r| Jrl::parse(&r.bytes).ok());
        match jrl {
            Some(j) => {
                for c in &j.categories {
                    let Some(tag) = c.tag.as_deref().filter(|t| !t.is_empty()) else {
                        continue;
                    };
                    if self.jrl_exact.contains_key(tag) {
                        continue;
                    }
                    let cat = self
                        .g
                        .node(NodeKind::JournalCategory, &format!("journal:{tag}"));
                    let mut entries = Vec::new();
                    for e in &c.entries {
                        let Some(id) = e.id else { continue };
                        let n = self
                            .g
                            .node(NodeKind::JournalEntry, &format!("journal:{tag}#{id}"));
                        self.g
                            .set_attr(n, "end", if e.is_end() { "1" } else { "0" });
                        self.g.set_attr(n, "id", id.to_string());
                        self.g.set_attr(n, "category", tag);
                        entries.push(JournalEntryInfo {
                            node: n,
                            id,
                            end: e.is_end(),
                        });
                    }
                    let ix = self.g.journal.len();
                    self.g.journal.push(JournalCategoryInfo {
                        node: cat,
                        tag: tag.to_owned(),
                        entries,
                    });
                    self.jrl_exact.insert(tag.to_owned(), ix);
                    self.jrl_lower.entry(lower(tag)).or_insert(ix);
                }
            }
            None => self
                .g
                .notes
                .push("the journal is missing or unreadable".to_owned()),
        }
        // The declared globals.
        let table = key_of(GLOBAL_TABLE, ResourceType::TwoDa)
            .and_then(|k| mgr.resolve(&k).ok().flatten())
            .and_then(|r| TwoDa::parse(&r.bytes).ok());
        match table {
            Some(t) => {
                for row in 0..t.row_count() {
                    if let Some(n) = t.cell(row, 0).filter(|n| !n.is_empty()) {
                        self.g.declared_globals.insert(lower(n));
                    }
                }
            }
            None => self
                .g
                .notes
                .push("the global-variable table is missing".to_owned()),
        }
        self.upgrade_parts(mgr);
        self.g.crafts = key_of(RECIPE_TABLE, ResourceType::TwoDa)
            .is_some_and(|k| mgr.resolve(&k).ok().flatten().is_some());
    }

    /// (route-v164) The upgrade parts: the tag, slot type and worth of each row
    /// whose item exists.
    fn upgrade_parts(&mut self, mgr: &ResourceManager) {
        let read =
            |resref: &str, kind| key_of(resref, kind).and_then(|k| mgr.resolve(&k).ok().flatten());
        let Some(table) =
            read(UPGRADE_TABLE, ResourceType::TwoDa).and_then(|r| TwoDa::parse(&r.bytes).ok())
        else {
            return;
        };
        for row in 0..table.row_count() {
            let part = u16::try_from(row).ok().and_then(|n| {
                let upgrade_type = table.cell_by_name(row, "upgradetype")?.parse().ok()?;
                let template = lower(table.cell_by_name(row, "template")?);
                let item = read(&template, ResourceType::Uti)?;
                let item = Gff::parse(&item.bytes).ok()?.root;
                let part = UpgradePart {
                    tag: lower(&string_field(&item, "Tag")?),
                    upgrade_type,
                    cost: match item.get("Cost")? {
                        Value::Dword(0) if item.get("Plot") == Some(&Value::Byte(1)) => {
                            PLOT_PART_COST
                        }
                        Value::Dword(c) => *c,
                        _ => return None,
                    },
                    template,
                };
                Some((n, part))
            });
            self.g.upgrade_parts.extend(part);
        }
    }

    /// The journal category index for a tag: exact, then ignoring case.
    fn category(&mut self, tag: &str) -> Option<usize> {
        if let Some(&i) = self.jrl_exact.get(tag) {
            return Some(i);
        }
        let i = self.jrl_lower.get(&lower(tag)).copied();
        if i.is_some() {
            self.g.count("journal.matched_ignoring_case", 1);
        }
        i
    }

    fn entry_node(&self, cat: usize, id: u32) -> Option<NodeId> {
        self.g
            .journal
            .get(cat)?
            .entries
            .iter()
            .find(|e| e.id == id)
            .map(|e| e.node)
    }

    // ------------------------------------------------------------------
    // Modules
    // ------------------------------------------------------------------

    fn module_node(&mut self, name: &str) -> NodeId {
        let n = self.g.node(NodeKind::Module, &format!("module:{name}"));
        self.g.modules.entry(name.to_owned()).or_default().node = Some(n);
        n
    }

    fn build_module(&mut self, cx: &Cx<'_>) {
        let m = cx.module;
        let ifo = key_of(MODULE_IFO, ResourceType::Ifo)
            .and_then(|k| cx.mgr.resolve(&k).ok().flatten())
            .and_then(|r| Gff::parse(&r.bytes).ok())
            .and_then(|g| Ifo::from_gff(&g).ok());
        let Some(ifo) = ifo else {
            self.g.notes.push(format!("module {m}: no readable IFO"));
            self.g.count("modules.without_ifo", 1);
            return;
        };
        let mnode = self.module_node(m);
        {
            let info = self.g.modules.entry(m.to_owned()).or_default();
            info.present = true;
            info.areas = ifo.areas.clone();
        }
        self.g.count("modules.built", 1);
        for (label, script) in script_slots(&ifo.fields) {
            if let Some(s) = self.ensure_script(cx, &script) {
                self.g.edge(mnode, EdgeKind::RunsScript, s, &label);
            }
        }
        for area in ifo.areas.iter().filter(|a| !a.is_empty()) {
            self.build_area(cx, mnode, area);
        }
        // Conversations this module's capsules hold (started or not).
        let keys = self.module_dialogue_keys(cx);
        for k in keys {
            let _ = self.ensure_dialogue(cx, &k.resref.to_string(), false);
        }
    }

    fn module_dialogue_keys(&self, cx: &Cx<'_>) -> Vec<ResourceKey> {
        let mut set = BTreeSet::new();
        for p in cx.mgr.providers().filter(|p| is_module_layer(p.kind())) {
            if let Ok(keys) = p.keys() {
                for k in keys {
                    if k.restype == ResourceType::Dlg {
                        set.insert(k);
                    }
                }
            }
        }
        set.into_iter().collect()
    }

    fn build_area(&mut self, cx: &Cx<'_>, mnode: NodeId, area: &str) {
        let m = cx.module;
        let anode = self.g.node(NodeKind::Area, &format!("area:{m}/{area}"));
        self.g.edge(mnode, EdgeKind::Contains, anode, "");
        if let Some(root) = key_of(area, ResourceType::Are)
            .and_then(|k| cx.mgr.resolve(&k).ok().flatten())
            .and_then(|r| Gff::parse(&r.bytes).ok())
        {
            for (label, script) in script_slots(&root.root) {
                if let Some(s) = self.ensure_script(cx, &script) {
                    self.g.edge(anode, EdgeKind::RunsScript, s, &label);
                }
            }
        } else {
            self.g.count("areas.without_are", 1);
        }
        let git = key_of(area, ResourceType::Git)
            .and_then(|k| cx.mgr.resolve(&k).ok().flatten())
            .and_then(|r| Gff::parse(&r.bytes).ok())
            .and_then(|g| Git::from_gff(&g).ok());
        let Some(git) = git else {
            self.g.count("areas.without_git", 1);
            return;
        };
        for o in &git.objects {
            self.build_object(cx, anode, o);
        }
    }

    fn blueprint(cx: &Cx<'_>, o: &GitObject) -> Option<Gff> {
        let ty = blueprint_type(o.kind)?;
        let t = o.template.as_deref()?;
        let bytes = cx.mgr.resolve(&key_of(t, ty)?).ok().flatten()?.bytes;
        Gff::parse(&bytes).ok()
    }

    fn build_object(&mut self, cx: &Cx<'_>, anode: NodeId, o: &GitObject) {
        let m = cx.module;
        let bp = Self::blueprint(cx, o);
        if o.template.is_some() && bp.is_none() {
            self.g.count("objects.template_unresolved", 1);
        }
        let root = bp.as_ref().map(|g| &g.root);
        let tag = o
            .tag
            .clone()
            .filter(|t| !t.is_empty())
            .or_else(|| root.and_then(|r| string_field(r, "Tag")))
            .unwrap_or_default();
        if o.kind == GitKind::Waypoint && !tag.is_empty() {
            self.g
                .modules
                .entry(m.to_owned())
                .or_default()
                .waypoints
                .insert(lower(&tag));
        }
        let mut slots = script_slots(&o.fields);
        if let Some(r) = root {
            for s in script_slots(r) {
                if !slots.contains(&s) {
                    slots.push(s);
                }
            }
        }
        let conversation = resref_field(&o.fields, "Conversation")
            .or_else(|| root.and_then(|r| resref_field(r, "Conversation")));
        let link = if matches!(o.kind, GitKind::Door | GitKind::Trigger) {
            let module_link = resref_field(&o.fields, "LinkedToModule")
                .map(|t| (t, &o.fields))
                .or_else(|| root.and_then(|r| resref_field(r, "LinkedToModule").map(|t| (t, r))));
            module_link.map(|(target, from)| {
                let entry = string_field(&o.fields, "LinkedTo")
                    .or_else(|| string_field(from, "LinkedTo"))
                    .map(|e| lower(&e))
                    .unwrap_or_default();
                let flags = o
                    .fields
                    .get_integer("LinkedToFlags")
                    .or_else(|| from.get_integer("LinkedToFlags"))
                    .and_then(|v| i64::try_from(v).ok());
                (target, entry, flags)
            })
        } else {
            None
        };
        let kind = o.kind.name();
        if matches!(o.kind, GitKind::Creature | GitKind::Placeable) {
            let mut items = BTreeSet::new();
            for holder in std::iter::once(&o.fields).chain(root) {
                for (list, field) in [
                    ("ItemList", "InventoryRes"),
                    ("Equip_ItemList", "EquippedRes"),
                ] {
                    for entry in holder.get_list(list).unwrap_or_default() {
                        if let Some(res) = resref_field(entry, field)
                            && let Some(tag) = self.item_tag(cx, &res)
                        {
                            items.insert(tag);
                        }
                    }
                }
            }
            if !items.is_empty() {
                self.holds.push(PendingHold {
                    area: anode,
                    module: m.to_owned(),
                    kind,
                    index: o.index,
                    tag: tag.clone(),
                    template: o.template.clone(),
                    items,
                });
            }
        }
        if slots.is_empty() && conversation.is_none() && link.is_none() {
            if o.kind == GitKind::Door && !tag.is_empty() {
                self.plain_doors
                    .entry(lower(&tag))
                    .or_default()
                    .push(PlainDoor {
                        area: anode,
                        module: m.to_owned(),
                        index: o.index,
                        tag,
                        template: o.template.clone(),
                    });
            }
            return;
        }
        let onode = self
            .g
            .node(NodeKind::Object, &format!("obj:{m}/{kind}#{}", o.index));
        self.g.set_attr(onode, "kind", kind);
        self.g.set_attr(onode, "tag", tag);
        if let Some(t) = &o.template {
            self.g.set_attr(onode, "template", t.clone());
        }
        self.g.edge(anode, EdgeKind::Contains, onode, "");
        for (label, script) in slots {
            if let Some(s) = self.ensure_script(cx, &script) {
                self.g.edge(onode, EdgeKind::RunsScript, s, &label);
            }
        }
        if let Some(c) = conversation
            && let Some(d) = self.ensure_dialogue(cx, &c, true)
        {
            self.g
                .edge(onode, EdgeKind::StartsDialogue, d, "conversation");
        }
        if let Some((target, entry, flags)) = link {
            let tnode = self.g.node(
                NodeKind::Transition,
                &format!("transition:{m}/{kind}#{}", o.index),
            );
            let dest = self.module_node(&target);
            self.g.edge(onode, EdgeKind::Transition, tnode, "");
            self.g.edge(tnode, EdgeKind::Leads, dest, &entry);
            if let Some(f) = flags {
                self.g.set_attr(tnode, "flags", f.to_string());
            }
            self.g.transitions.push(TransitionFact {
                source: tnode,
                module: m.to_owned(),
                target,
                entry,
                flags,
                via: if o.kind == GitKind::Door {
                    "door"
                } else {
                    "trigger"
                },
            });
        }
    }

    // ------------------------------------------------------------------
    // Resolution helpers (ensure_*): create the node, queue the work
    // ------------------------------------------------------------------

    /// The lowercase tag of the item template `resref`, as the module being
    /// built sees it.
    fn item_tag(&mut self, cx: &Cx<'_>, resref: &str) -> Option<String> {
        let key = (cx.module.to_owned(), resref.to_owned());
        if let Some(t) = self.item_tags.get(&key) {
            return t.clone();
        }
        let tag = key_of(resref, ResourceType::Uti)
            .and_then(|k| cx.mgr.resolve(&k).ok().flatten())
            .and_then(|r| Gff::parse(&r.bytes).ok())
            .and_then(|g| string_field(&g.root, "Tag"))
            .map(|t| lower(&t));
        self.item_tags.insert(key, tag.clone());
        tag
    }

    fn ensure_script(&mut self, cx: &Cx<'_>, resref: &str) -> Option<NodeId> {
        let Some(key) = key_of(resref, ResourceType::Ncs) else {
            self.g.count("scripts.bad_resref", 1);
            return None;
        };
        let name = key.resref.to_string();
        match cx.mgr.lookup(&key).ok().flatten() {
            Some(loc) => {
                let id = if is_module_layer(loc.kind) {
                    format!("script:{name}@{}", cx.module)
                } else {
                    format!("script:{name}")
                };
                let fresh = self.g.find(&id).is_none();
                let node = self.g.node(NodeKind::Script, &id);
                if fresh {
                    self.g.set_attr(node, "resref", name.clone());
                    self.g
                        .set_attr(node, "layer", loc.kind.layer_number().to_string());
                }
                if self.done_scripts.insert((node, cx.module.to_owned())) {
                    self.queue.push_back(Task::Script {
                        node,
                        key,
                        located: loc,
                    });
                }
                Some(node)
            }
            None => {
                let node = self.g.node(NodeKind::Script, &format!("script:{name}!"));
                self.g.set_attr(node, "resref", name);
                self.g.set_attr(node, "missing", "true");
                self.g.count("scripts.unresolved_refs", 1);
                Some(node)
            }
        }
    }

    fn ensure_dialogue(&mut self, cx: &Cx<'_>, resref: &str, started: bool) -> Option<NodeId> {
        let key = key_of(resref, ResourceType::Dlg)?;
        let name = key.resref.to_string();
        let Some(loc) = cx.mgr.lookup(&key).ok().flatten() else {
            let node = self.g.node(NodeKind::Dialogue, &format!("dlg:{name}!"));
            self.g.set_attr(node, "missing", "true");
            self.g.count("dialogues.unresolved_refs", 1);
            return Some(node);
        };
        let id = if is_module_layer(loc.kind) {
            format!("dlg:{name}@{}", cx.module)
        } else {
            format!("dlg:{name}")
        };
        if !self.dlgs.contains_key(&id) {
            let bytes = cx.mgr.resolve(&key).ok().flatten().map(|r| r.bytes);
            match bytes.and_then(|b| Dlg::parse(&b).ok()) {
                Some(dlg) => self.build_dialogue(&id, &name, &dlg),
                None => {
                    let node = self.g.node(NodeKind::Dialogue, &id);
                    self.g.set_attr(node, "unreadable", "true");
                    self.g.count("dialogues.unreadable", 1);
                    self.dlgs.insert(
                        id.clone(),
                        DlgBuilt {
                            scripts: Vec::new(),
                            params: Vec::new(),
                        },
                    );
                }
            }
        }
        if started {
            self.dlg_started.insert(id.clone());
        }
        if self.dlg_attached.insert((id.clone(), cx.module.to_owned())) {
            self.queue.push_back(Task::Dialogue { id: id.clone() });
        }
        self.g.find(&id)
    }

    fn ensure_template(&mut self, cx: &Cx<'_>, resref: &str) -> Option<NodeId> {
        let name = lower(resref);
        for ty in CREATABLE {
            let key = key_of(&name, ty)?;
            let Some(loc) = cx.mgr.lookup(&key).ok().flatten() else {
                continue;
            };
            let ext = ty.extension().unwrap_or("");
            let id = if is_module_layer(loc.kind) {
                format!("template:{name}.{ext}@{}", cx.module)
            } else {
                format!("template:{name}.{ext}")
            };
            let node = self.g.node(NodeKind::Template, &id);
            if self.done_templates.insert((node, cx.module.to_owned())) {
                self.queue.push_back(Task::Template { node, key });
            }
            return Some(node);
        }
        self.g.count("templates.unresolved_refs", 1);
        None
    }

    // ------------------------------------------------------------------
    // Conversations
    // ------------------------------------------------------------------

    fn build_dialogue(&mut self, id: &str, name: &str, dlg: &Dlg) {
        let root = self.g.node(NodeKind::Dialogue, id);
        self.g.set_attr(root, "resref", name);
        let mut scripts: Vec<(NodeId, String, String)> = Vec::new();
        let mut params: Vec<ParamUse> = Vec::new();
        let mut entry_nodes = Vec::with_capacity(dlg.entries.len());
        let mut reply_nodes = Vec::with_capacity(dlg.replies.len());
        for i in 0..dlg.entries.len() {
            entry_nodes.push(self.g.node(NodeKind::DialogueNode, &format!("{id}#e{i}")));
        }
        for i in 0..dlg.replies.len() {
            reply_nodes.push(self.g.node(NodeKind::DialogueNode, &format!("{id}#r{i}")));
        }
        // Journal references.
        for q in dlg.quest_refs() {
            let node = match q.site.place {
                DlgPlace::Entry => entry_nodes.get(q.site.index),
                _ => reply_nodes.get(q.site.index),
            };
            let Some(&node) = node else { continue };
            self.g.set_attr(node, "quest", q.tag);
            if let Some(e) = q.entry {
                self.g.set_attr(node, "quest_entry", e.to_string());
            }
            let Some(entry) = q.entry else {
                self.g.count("dialogues.quest_without_entry", 1);
                continue;
            };
            match self.category(q.tag) {
                Some(cat) => match self.entry_node(cat, entry) {
                    Some(en) => self.g.edge(node, EdgeKind::SetsJournal, en, "dialogue"),
                    None => self.g.count("journal.undeclared_entry", 1),
                },
                None => self.g.count("journal.undeclared_category", 1),
            }
        }
        // Flow.
        for (i, l) in dlg.starting.iter().enumerate() {
            let Some(t) = l.index.and_then(|t| entry_nodes.get(t as usize)) else {
                continue;
            };
            let cond = l.active.as_ref().filter(|r| !r.is_empty());
            let label = match cond {
                Some(c) => format!("start if {}", lower(c.as_str())),
                None => "start".to_owned(),
            };
            self.g.edge(root, EdgeKind::Next, *t, &label);
            if let Some(c) = cond {
                scripts.push((root, format!("condition start[{i}]"), lower(c.as_str())));
                params.push(ParamUse::new(root, Some(*t), c.as_str(), &l.params));
            }
            if let Some(c) = l.active2.as_ref().filter(|r| !r.is_empty()) {
                params.push(ParamUse::new(root, Some(*t), c.as_str(), &l.params2));
            }
        }
        for (place, nodes, targets) in [
            (DlgPlace::Entry, &entry_nodes, &reply_nodes),
            (DlgPlace::Reply, &reply_nodes, &entry_nodes),
        ] {
            for (i, &from) in nodes.iter().enumerate() {
                for (j, l) in dlg.onward_links(place, i).iter().enumerate() {
                    let Some(t) = l.index.and_then(|t| targets.get(t as usize)) else {
                        continue;
                    };
                    let cond = l.active.as_ref().filter(|r| !r.is_empty());
                    let label = match cond {
                        Some(c) => format!("if {}", lower(c.as_str())),
                        None => String::new(),
                    };
                    self.g.edge(from, EdgeKind::Next, *t, &label);
                    if let Some(c) = cond {
                        scripts.push((from, format!("condition link[{j}]"), lower(c.as_str())));
                        params.push(ParamUse::new(from, Some(*t), c.as_str(), &l.params));
                    }
                    if let Some(c) = l.active2.as_ref().filter(|r| !r.is_empty()) {
                        params.push(ParamUse::new(from, Some(*t), c.as_str(), &l.params2));
                    }
                }
            }
        }
        // Scripts of the header and of the nodes.
        for s in dlg.script_refs() {
            let role = match s.role {
                ScriptRole::EndConversation => Some("end"),
                ScriptRole::EndAbort => Some("abort"),
                ScriptRole::NodeAction => Some("action"),
                _ => None,
            };
            let Some(role) = role else { continue };
            let from = match s.site.place {
                DlgPlace::Header => root,
                DlgPlace::Entry => match entry_nodes.get(s.site.index) {
                    Some(&n) => n,
                    None => continue,
                },
                DlgPlace::Reply => match reply_nodes.get(s.site.index) {
                    Some(&n) => n,
                    None => continue,
                },
                _ => continue,
            };
            scripts.push((from, role.to_owned(), lower(s.resref.as_str())));
        }
        self.g.count("dialogues.built", 1);
        self.g.count(
            "dialogues.nodes",
            (dlg.entries.len() + dlg.replies.len()) as u64,
        );
        for (place, nodes) in [
            (DlgPlace::Entry, &entry_nodes),
            (DlgPlace::Reply, &reply_nodes),
        ] {
            for (i, &node) in nodes.iter().enumerate() {
                let Some(n) = dlg.nodes(place).get(i) else {
                    continue;
                };
                for (sc, ps) in [
                    (&n.script, &n.script_params),
                    (&n.script2, &n.script2_params),
                ] {
                    if let Some(sc) = sc.as_ref().filter(|r| !r.is_empty()) {
                        params.push(ParamUse::new(node, None, sc.as_str(), ps));
                    }
                }
            }
        }
        self.dlgs
            .insert(id.to_owned(), DlgBuilt { scripts, params });
    }

    /// (KotOR II) Marks `sets_checked_local` on the steps of a code lock in a
    /// conversation: a link condition reads at least [`CHECKED_LOCALS_MIN`]
    /// locals of the conversation's owner, indexed by parameters; each node
    /// whose action script sets one of them (a right word) is marked, and so
    /// is the node that link leaves from (the last word).
    fn mark_checked_locals(&mut self) {
        let dlgs: Vec<(String, DlgBuilt)> = self
            .dlgs
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        for (id, built) in dlgs {
            let module = id.split_once('@').map(|(_, m)| m.to_owned());
            let locals = |g: &PlotGraph, script: &str, key: &str, vals: &[i32; 5]| {
                let mut out = BTreeSet::new();
                let names = [
                    module.as_ref().map(|m| format!("script:{script}@{m}")),
                    Some(format!("script:{script}")),
                ];
                for name in names.into_iter().flatten() {
                    let Some(n) = g.find(&name) else { continue };
                    for k in g.attr(n, key).unwrap_or("").split(',') {
                        if let Ok(k) = k.parse::<usize>()
                            && (1..=5).contains(&k)
                        {
                            out.insert(vals[k - 1]);
                        }
                    }
                }
                out
            };
            // A check of one local is mostly a flag (said already, seen
            // already); a lock checks several at once.
            let checks: Vec<(NodeId, BTreeSet<i32>)> = built
                .params
                .iter()
                .filter(|p| p.target.is_some())
                .map(|p| {
                    (
                        p.node,
                        locals(&self.g, &p.script, "self_param_reads", &p.ints),
                    )
                })
                .filter(|(_, set)| set.len() >= CHECKED_LOCALS_MIN)
                .collect();
            if checks.is_empty() {
                continue;
            }
            let read: BTreeSet<i32> = checks
                .iter()
                .flat_map(|(_, set)| set.iter().copied())
                .collect();
            let mut marked = BTreeSet::new();
            // The node whose own onward link is the check (the last word).
            marked.extend(checks.iter().map(|(from, _)| *from));
            for p in &built.params {
                if p.target.is_none()
                    && !locals(&self.g, &p.script, "self_param_writes", &p.ints).is_disjoint(&read)
                {
                    marked.insert(p.node);
                }
            }
            for node in marked {
                self.g.set_attr(node, "sets_checked_local", "true");
                self.g.count("dialogues.nodes_setting_checked_locals", 1);
            }
        }
    }

    /// (KotOR II) Resolves the globals scripts read or write through a
    /// conversation's parameters, for each use: a condition's read becomes a
    /// `ReadsGlobal` edge from the line the link leaves, labelled
    /// [`LINK_READ_PREFIX`] and the line it leads to; an action's write a
    /// `WritesGlobal` edge from its line labelled [`PARAM_WRITE_LABEL`].
    fn resolve_param_globals(&mut self) {
        let uses: Vec<(Option<String>, ParamUse)> = self
            .dlgs
            .iter()
            .flat_map(|(id, b)| {
                let module = id.split_once('@').map(|(_, m)| m.to_owned());
                b.params.iter().map(move |p| (module.clone(), p.clone()))
            })
            .collect();
        for (module, p) in uses {
            let names = [
                module.as_ref().map(|m| format!("script:{}@{m}", p.script)),
                Some(format!("script:{}", p.script)),
            ];
            let Some(script) = names.into_iter().flatten().find_map(|n| self.g.find(&n)) else {
                continue;
            };
            let key = if p.target.is_some() {
                PARAM_GLOBAL_READS
            } else {
                PARAM_GLOBAL_WRITES
            };
            let entries: Vec<String> = self
                .g
                .attr(script, key)
                .unwrap_or("")
                .split(';')
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect();
            for entry in entries {
                let mut parts = entry.splitn(3, '|');
                let (Some(name), Some(cmp), Some(value)) =
                    (parts.next(), parts.next(), parts.next())
                else {
                    continue;
                };
                let name = if name == "$s" {
                    match &p.text {
                        Some(t) => t.clone(),
                        None => continue,
                    }
                } else {
                    name.to_owned()
                };
                let value: Option<i32> = match value.strip_prefix("$p") {
                    Some(n) => n
                        .parse::<usize>()
                        .ok()
                        .filter(|n| (1..=5).contains(n))
                        .map(|n| p.ints[n - 1]),
                    None => value.parse().ok(),
                };
                match p.target {
                    Some(target) => {
                        let label = format!("{LINK_READ_PREFIX}{}", self.g.name(target));
                        let to = match (cmp, value) {
                            ("==", Some(v)) => self.global_value(&name, v),
                            _ => self.global_node(&name),
                        };
                        self.g.edge(p.node, EdgeKind::ReadsGlobal, to, &label);
                        self.g.count("dialogues.param_global_reads", 1);
                    }
                    None => {
                        let to = match value {
                            Some(v) => self.global_value(&name, v),
                            None => self.global_node(&name),
                        };
                        self.g
                            .edge(p.node, EdgeKind::WritesGlobal, to, PARAM_WRITE_LABEL);
                        self.g.count("dialogues.param_global_writes", 1);
                    }
                }
            }
        }
    }

    /// (KotOR II) Resolves the modules scripts start by a conversation's
    /// parameters: a `StartsModule` edge from each line that hands its action
    /// script the values that lead there. One script takes the party to every
    /// stop of a transit terminal; each stop has its own line.
    fn resolve_param_modules(&mut self) {
        let uses: Vec<(Option<String>, ParamUse)> = self
            .dlgs
            .iter()
            .flat_map(|(id, b)| {
                let module = id.split_once('@').map(|(_, m)| m.to_owned());
                b.params
                    .iter()
                    .filter(|p| p.target.is_none())
                    .map(move |p| (module.clone(), p.clone()))
            })
            .collect();
        for (module, p) in uses {
            let names = [
                module.as_ref().map(|m| format!("script:{}@{m}", p.script)),
                Some(format!("script:{}", p.script)),
            ];
            let Some(script) = names.into_iter().flatten().find_map(|n| self.g.find(&n)) else {
                continue;
            };
            let entries = self.g.attr(script, PARAM_MODULES).unwrap_or("").to_owned();
            for entry in entries.split(';') {
                let mut parts = entry.splitn(3, '|');
                let (Some(target), Some(waypoint), Some(when)) =
                    (parts.next(), parts.next(), parts.next())
                else {
                    continue;
                };
                let runs = when.split('&').all(|c| {
                    c.split_once('=').is_some_and(|(n, vs)| {
                        let given = n
                            .parse::<usize>()
                            .ok()
                            .and_then(|n| n.checked_sub(1))
                            .and_then(|n| p.ints.get(n).copied());
                        vs.split(',').any(|v| v.parse().ok() == given)
                    })
                });
                if runs {
                    let dest = self.module_node(target);
                    self.g.edge(p.node, EdgeKind::StartsModule, dest, waypoint);
                    self.g.count("dialogues.param_modules", 1);
                }
            }
        }
    }

    /// Records on `script` (key `key`) one global it reads or writes through
    /// a conversation's parameters (see [`PARAM_GLOBAL_READS`]), or one module
    /// it starts by them ([`PARAM_MODULES`]).
    fn note_param_global(&mut self, script: NodeId, key: &str, entry: String) {
        let mut all: BTreeSet<String> = self
            .g
            .attr(script, key)
            .unwrap_or("")
            .split(';')
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect();
        if all.insert(entry) {
            let joined: Vec<String> = all.into_iter().collect();
            self.g.set_attr(script, key, joined.join(";"));
        }
    }

    /// Conversations of the global layers that no module started: their
    /// scripts are resolved in the stack with no module.
    fn global_dialogues(&mut self, cx: &Cx<'_>) {
        let mut set = BTreeSet::new();
        for p in cx.mgr.providers().filter(|p| !is_module_layer(p.kind())) {
            if let Ok(keys) = p.keys() {
                for k in keys {
                    if k.restype == ResourceType::Dlg {
                        set.insert(k);
                    }
                }
            }
        }
        for k in set {
            let id = format!("dlg:{}", k.resref);
            if self.dlg_started.contains(&id) {
                continue;
            }
            if self.dlg_attached.iter().any(|(d, _)| *d == id) {
                continue;
            }
            let _ = self.ensure_dialogue(cx, &k.resref.to_string(), false);
            self.g.count("dialogues.not_started_by_content", 1);
        }
    }

    // ------------------------------------------------------------------
    // The work queue
    // ------------------------------------------------------------------

    fn drain(&mut self, cx: &Cx<'_>) {
        while let Some(task) = self.queue.pop_front() {
            match task {
                Task::Script { node, key, located } => self.run_script(cx, node, &key, &located),
                Task::Dialogue { id } => self.attach_dialogue(cx, &id),
                Task::Template { node, key } => self.run_template(cx, node, &key),
            }
        }
    }

    fn attach_dialogue(&mut self, cx: &Cx<'_>, id: &str) {
        let Some(built) = self.dlgs.get(id).cloned() else {
            return;
        };
        for (from, role, script) in built.scripts {
            if let Some(s) = self.ensure_script(cx, &script) {
                self.g.edge(from, EdgeKind::RunsScript, s, &role);
            }
        }
    }

    fn run_template(&mut self, cx: &Cx<'_>, node: NodeId, key: &ResourceKey) {
        let gff = cx
            .mgr
            .resolve(key)
            .ok()
            .flatten()
            .and_then(|r| Gff::parse(&r.bytes).ok());
        let Some(gff) = gff else {
            self.g.count("templates.unreadable", 1);
            return;
        };
        for (label, script) in script_slots(&gff.root) {
            if let Some(s) = self.ensure_script(cx, &script) {
                self.g.edge(node, EdgeKind::RunsScript, s, &label);
            }
        }
        if let Some(c) = resref_field(&gff.root, "Conversation")
            && let Some(d) = self.ensure_dialogue(cx, &c, true)
        {
            self.g
                .edge(node, EdgeKind::StartsDialogue, d, "conversation");
        }
    }

    /// Record which module names a script mentions as string constants (a
    /// module that is named nowhere is started by the engine itself).
    fn note_module_names(&mut self, ncs: &Ncs) {
        for ins in &ncs.instructions {
            if let Operands::Str(bytes) = &ins.operands {
                let s = lower(&String::from_utf8_lossy(bytes));
                if self.module_set.contains(&s) {
                    self.g.module_mentions.insert(s);
                }
            }
        }
    }

    fn run_script(&mut self, cx: &Cx<'_>, node: NodeId, key: &ResourceKey, loc: &Located) {
        let cache_key = (loc.provider.to_string(), key.resref.to_string());
        let effects = match self.cache.get(&cache_key) {
            Some(e) => e.clone(),
            None => {
                let e = cx
                    .mgr
                    .resolve(key)
                    .ok()
                    .flatten()
                    .and_then(|r| Ncs::parse(&r.bytes).ok())
                    .map(|ncs| {
                        self.note_module_names(&ncs);
                        let mut fx = analyze(&ncs, self.registry, &self.table);
                        crate::alignment_probe::resolve_sides(&mut fx, &ncs, self.registry);
                        Arc::new(fx)
                    });
                match &e {
                    Some(fx) => self.g.coverage.add(fx),
                    None => self.g.count("scripts.undecodable", 1),
                }
                self.cache.insert(cache_key, e.clone());
                e
            }
        };
        let Some(fx) = effects else {
            self.g.set_attr(node, "undecodable", "true");
            return;
        };
        for e in &fx.effects {
            self.apply_effect(cx, node, e);
        }
    }

    // ------------------------------------------------------------------
    // Effects
    // ------------------------------------------------------------------

    /// A script tests an item: `held` (a creature holds it) or `slot N` (it
    /// is read in that slot). The item node lists the slots and the modules
    /// whose scripts test it.
    fn note_item(
        &mut self,
        cx: &Cx<'_>,
        script: NodeId,
        tag: &str,
        label: &str,
        slot: Option<i32>,
    ) {
        let tag = lower(tag);
        let n = self.g.node(NodeKind::Item, &format!("item:{tag}"));
        self.g.set_attr(n, "tag", tag);
        self.g.edge(script, EdgeKind::ReadsItem, n, label);
        let add = |g: &mut PlotGraph, key: &str, v: String| {
            let mut set: BTreeSet<String> = g
                .attr(n, key)
                .map(|s| s.split(',').map(str::to_owned).collect())
                .unwrap_or_default();
            set.insert(v);
            let joined = set.into_iter().collect::<Vec<_>>().join(",");
            g.set_attr(n, key, joined);
        };
        if !cx.module.is_empty() {
            add(&mut self.g, "modules", cx.module.to_owned());
        }
        if let Some(s) = slot {
            add(&mut self.g, "slots", s.to_string());
        }
    }

    fn global_node(&mut self, name: &str) -> NodeId {
        let n = self
            .g
            .node(NodeKind::Global, &format!("global:{}", lower(name)));
        self.g.set_attr(n, "name", lower(name));
        n
    }

    fn global_value(&mut self, name: &str, value: i32) -> NodeId {
        let g = self.global_node(name);
        let v = self.g.node(
            NodeKind::GlobalValue,
            &format!("global:{}={value}", lower(name)),
        );
        self.g.edge(v, EdgeKind::ValueOf, g, "");
        v
    }

    /// The entry ids a journal call can set when they are all known.
    fn known_entries(arg: &ArgValue) -> Option<Vec<u32>> {
        if !arg.is_fully_known() {
            return None;
        }
        Some(
            arg.constants()
                .iter()
                .filter_map(|c| c.as_int().and_then(|v| u32::try_from(v).ok()))
                .collect(),
        )
    }

    fn strings(arg: &ArgValue) -> Vec<String> {
        arg.constants()
            .iter()
            .filter_map(|c| c.as_str().map(str::to_owned))
            .collect()
    }

    #[allow(clippy::too_many_lines)]
    fn apply_effect(&mut self, cx: &Cx<'_>, script: NodeId, e: &Effect) {
        let dynamic = !e.args.iter().all(ArgValue::is_fully_known);
        if dynamic {
            self.g.count(dyn_counter(e.kind), 1);
        }
        match e.kind {
            EffectKind::GlobalRead => {
                let Some(arg) = e.args.first() else { return };
                // (KotOR II) Through a conversation's parameters: the name
                // its string, or a value its integer.
                let mut names: Vec<String> = Self::strings(arg).iter().map(|n| lower(n)).collect();
                if arg.constants().contains(&Const::ScriptStringParam) {
                    names.push("$s".to_owned());
                }
                for name in &names {
                    let by_name = name == "$s";
                    for (cmp, n) in &e.param_compares {
                        let entry = format!("{name}|{}|$p{n}", cmp.symbol());
                        self.note_param_global(script, PARAM_GLOBAL_READS, entry);
                    }
                    if by_name {
                        for (cmp, v) in &e.compares {
                            let entry = format!("{name}|{}|{v}", cmp.symbol());
                            self.note_param_global(script, PARAM_GLOBAL_READS, entry);
                        }
                        if e.compares.is_empty() && e.param_compares.is_empty() {
                            self.note_param_global(script, PARAM_GLOBAL_READS, "$s|*|".to_owned());
                        }
                    }
                }
                for name in Self::strings(arg) {
                    let g = self.global_node(&name);
                    if e.compares.is_empty() {
                        self.g.edge(script, EdgeKind::ReadsGlobal, g, "");
                    }
                    for (cmp, v) in &e.compares {
                        let label = format!("{}{v}", cmp.symbol());
                        if *cmp == Cmp::Eq {
                            let vn = self.global_value(&name, *v);
                            self.g.edge(script, EdgeKind::ReadsGlobal, vn, &label);
                        } else {
                            self.g.edge(script, EdgeKind::ReadsGlobal, g, &label);
                        }
                    }
                }
            }
            EffectKind::GlobalWrite => {
                let (Some(name), Some(value)) = (e.args.first(), e.args.get(1)) else {
                    return;
                };
                // (KotOR II) Through a conversation's parameters.
                let by_param: Vec<String> = value
                    .constants()
                    .iter()
                    .filter_map(|c| match c {
                        Const::ScriptParam(n) => Some(format!("$p{n}")),
                        _ => None,
                    })
                    .collect();
                let mut names: Vec<String> = Self::strings(name).iter().map(|n| lower(n)).collect();
                let by_name = name.constants().contains(&Const::ScriptStringParam);
                if by_name {
                    names.push("$s".to_owned());
                }
                for n in &names {
                    let mut values = by_param.clone();
                    if n == "$s" {
                        values.extend(
                            value
                                .constants()
                                .iter()
                                .filter_map(Const::as_int)
                                .map(|v| v.to_string()),
                        );
                    }
                    for v in values {
                        self.note_param_global(script, PARAM_GLOBAL_WRITES, format!("{n}|=|{v}"));
                    }
                }
                for n in Self::strings(name) {
                    let ints: Vec<i32> =
                        value.constants().iter().filter_map(Const::as_int).collect();
                    if ints.is_empty() {
                        let g = self.global_node(&n);
                        let label = if value.constants().is_empty() {
                            "dynamic"
                        } else {
                            "other"
                        };
                        self.g.edge(script, EdgeKind::WritesGlobal, g, label);
                    }
                    for v in ints {
                        let vn = self.global_value(&n, v);
                        self.g
                            .edge(script, EdgeKind::WritesGlobal, vn, &format!("={v}"));
                    }
                    if !value.is_fully_known() && !value.constants().is_empty() {
                        let g = self.global_node(&n);
                        self.g.edge(script, EdgeKind::WritesGlobal, g, "dynamic");
                    }
                }
            }
            EffectKind::JournalAdd => {
                let (Some(tag), Some(entry)) = (e.args.first(), e.args.get(1)) else {
                    return;
                };
                let tags = Self::strings(tag);
                if !tag.is_fully_known() || tags.is_empty() {
                    self.g.dynamic_journal.push(DynamicJournalWrite {
                        script,
                        tag: None,
                        entries: Self::known_entries(entry),
                    });
                }
                for t in tags {
                    let Some(cat) = self.category(&t) else {
                        self.g.count("journal.undeclared_category", 1);
                        continue;
                    };
                    for c in entry.constants() {
                        if let Some(id) = c.as_int().and_then(|v| u32::try_from(v).ok()) {
                            match self.entry_node(cat, id) {
                                Some(en) => {
                                    self.g.edge(script, EdgeKind::SetsJournal, en, "script");
                                }
                                None => self.g.count("journal.undeclared_entry", 1),
                            }
                        }
                    }
                    if !entry.is_fully_known() {
                        let cnode = self.g.journal.get(cat).map(|c| c.node);
                        if let Some(cnode) = cnode {
                            self.g
                                .edge(script, EdgeKind::SetsJournal, cnode, "dynamic-entry");
                            self.g.dynamic_journal.push(DynamicJournalWrite {
                                script,
                                tag: Some(lower(&t)),
                                entries: Self::known_entries(entry),
                            });
                        }
                    }
                }
            }
            EffectKind::JournalRemove | EffectKind::JournalGet => {
                let Some(tag) = e.args.first() else { return };
                let edge = if e.kind == EffectKind::JournalRemove {
                    EdgeKind::RemovesJournal
                } else {
                    EdgeKind::ReadsJournal
                };
                for t in Self::strings(tag) {
                    if let Some(cat) = self.category(&t)
                        && let Some(c) = self.g.journal.get(cat).map(|c| c.node)
                    {
                        self.g.edge(script, edge, c, "");
                    }
                }
            }
            EffectKind::StartModule => {
                let Some(target) = e.args.first() else { return };
                let waypoint = e
                    .args
                    .get(1)
                    .map(Self::strings)
                    .and_then(|v| v.into_iter().next())
                    .map(|w| lower(&w))
                    .unwrap_or_default();
                for t in Self::strings(target).into_iter().filter(|t| !t.is_empty()) {
                    let t = lower(&t);
                    let dest = self.module_node(&t);
                    if e.param_is.is_empty() {
                        self.g.edge(script, EdgeKind::StartsModule, dest, &waypoint);
                    } else {
                        // (KotOR II) Which module hangs on the line that runs
                        // the script: each use gets its own edge.
                        let when: Vec<String> = e
                            .param_is
                            .iter()
                            .map(|(n, vs)| {
                                let vs: Vec<String> = vs.iter().map(i32::to_string).collect();
                                format!("{n}={}", vs.join(","))
                            })
                            .collect();
                        let entry = format!("{t}|{waypoint}|{}", when.join("&"));
                        self.note_param_global(script, PARAM_MODULES, entry);
                    }
                    self.g.transitions.push(TransitionFact {
                        source: script,
                        module: cx.module.to_owned(),
                        target: t,
                        entry: waypoint.clone(),
                        flags: None,
                        via: "script",
                    });
                }
            }
            EffectKind::ExecuteScript => {
                let Some(arg) = e.args.first() else { return };
                for s in Self::strings(arg).into_iter().filter(|s| !s.is_empty()) {
                    if let Some(n) = self.ensure_script(cx, &s) {
                        self.g.edge(script, EdgeKind::RunsScript, n, "execute");
                    }
                }
            }
            EffectKind::CreateObject => {
                let Some(arg) = e.args.first() else { return };
                for s in Self::strings(arg).into_iter().filter(|s| !s.is_empty()) {
                    if let Some(n) = self.ensure_template(cx, &s) {
                        self.g.edge(script, EdgeKind::Creates, n, "");
                    }
                }
            }
            EffectKind::StartDialogue => {
                let Some(arg) = e.args.first() else { return };
                for s in Self::strings(arg) {
                    if s.is_empty() {
                        self.g.count("dialogues.start_own_conversation", 1);
                    } else if let Some(n) = self.ensure_dialogue(cx, &s, true) {
                        self.g.edge(script, EdgeKind::StartsDialogue, n, "script");
                    }
                }
            }
            EffectKind::GivePlotXp => {
                self.g.count("plot_xp.sites", 1);
            }
            EffectKind::OpenStore => {
                self.g.set_attr(script, "opens_store", "true");
            }
            EffectKind::ChangeFaction => {
                // Only a change that may make creatures hostile counts: one to a
                // known friendly, neutral or surrender faction (a droid turned
                // off, a fight ended) does not.
                let safe: Vec<i32> = SAFE_FACTIONS
                    .iter()
                    .filter_map(|n| match self.registry.resolve_const(n) {
                        Some(cotoroid_ncs::nss::ConstValue::Int(v)) => Some(*v),
                        _ => None,
                    })
                    .collect();
                let harmless = e.args.get(1).is_some_and(|a| {
                    a.is_fully_known()
                        && !a.constants().is_empty()
                        && a.constants()
                            .iter()
                            .all(|c| c.as_int().is_some_and(|v| safe.contains(&v)))
                });
                if !harmless {
                    self.g.set_attr(script, "changes_faction", "true");
                }
            }
            EffectKind::Influence => {
                // Which way it goes is known when every amount it may pass has
                // the same sign.
                let signs: Vec<i32> = e.args.get(1).map_or_else(Vec::new, |a| {
                    a.constants()
                        .iter()
                        .filter_map(|c| c.as_int())
                        .map(i32::signum)
                        .collect()
                });
                if !signs.is_empty() && signs.iter().all(|s| *s > 0) {
                    self.g.set_attr(script, "influence_up", "true");
                } else if !signs.is_empty() && signs.iter().all(|s| *s < 0) {
                    self.g.set_attr(script, "influence_down", "true");
                }
            }
            EffectKind::Alignment => {
                // The side is known when every value it may pass names one.
                for (name, attr) in [
                    ("ALIGNMENT_DARK_SIDE", "align_dark"),
                    ("ALIGNMENT_LIGHT_SIDE", "align_light"),
                ] {
                    let Some(cotoroid_ncs::nss::ConstValue::Int(side)) =
                        self.registry.resolve_const(name)
                    else {
                        continue;
                    };
                    let only = e.args.first().is_some_and(|a| {
                        a.is_fully_known()
                            && !a.constants().is_empty()
                            && a.constants().iter().all(|c| c.as_int() == Some(*side))
                    });
                    if only {
                        self.g.set_attr(script, attr, "true");
                    }
                }
            }
            EffectKind::OpensGalaxyMap => {
                self.g.set_attr(script, "opens_galaxy_map", "true");
            }
            EffectKind::OpensUpgradeScreen => {
                self.g.set_attr(script, "opens_upgrade_screen", "true");
            }
            EffectKind::Heal => {
                self.g.set_attr(script, "heals", "true");
            }
            EffectKind::Unlock => {
                // `SetLocked(o, TRUE)` locks: only a constant FALSE unlocks.
                let unlocks = e.routine != "SetLocked"
                    || e.args
                        .get(1)
                        .is_some_and(|a| a.constants().iter().any(|c| c.as_int() == Some(0)));
                if unlocks {
                    self.g.set_attr(script, "unlocks", "true");
                    // The tagged objects it opens are joined to it once every
                    // object node exists.
                    if let Some(obj) = e.args.first() {
                        for c in obj.constants() {
                            if let Const::ObjectTag(t) = c {
                                self.opens.push((script, cx.module.to_owned(), lower(t)));
                            }
                        }
                    }
                }
            }
            EffectKind::Damage => {
                self.g.set_attr(script, "damages", "true");
            }
            EffectKind::Destroy => {
                // Only `DestroyObject(OBJECT_SELF)`: the caller is constant 0.
                if e.args.first().is_some_and(|a| {
                    a.constants()
                        .contains(&crate::script_effects::Const::Object(0))
                }) {
                    self.g.set_attr(script, "destroys_self", "true");
                }
            }
            EffectKind::SkillRead => {
                // (route-v65) The skills it checks, by row of skills.2da.
                let mut all: BTreeSet<i32> = self
                    .g
                    .attr(script, "reads_skills")
                    .map(|v| v.split(',').filter_map(|x| x.parse().ok()).collect())
                    .unwrap_or_default();
                if let Some(a) = e.args.first() {
                    all.extend(a.constants().iter().filter_map(Const::as_int));
                }
                if !all.is_empty() {
                    let joined: Vec<String> = all.iter().map(i32::to_string).collect();
                    self.g.set_attr(script, "reads_skills", joined.join(","));
                }
            }
            EffectKind::ShapeSearch => {
                // The reach of the search, in millimetres: the largest
                // constant size seen (a burst's radius).
                let mm = e
                    .args
                    .first()
                    .map(|a| {
                        a.constants()
                            .iter()
                            .filter_map(|c| c.as_float())
                            .filter(|f| f.is_finite() && *f > 0.0)
                            .map(|f| (f * 1000.0).round() as u32)
                            .max()
                            .unwrap_or(0)
                    })
                    .unwrap_or(0);
                let before: u32 = self
                    .g
                    .attr(script, "shape_mm")
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(0);
                if mm > before {
                    self.g.set_attr(script, "shape_mm", mm.to_string());
                }
            }
            EffectKind::Attack => {
                // The target is usually found at run time; what matters to a
                // reader is that running the script starts a fight.
                self.g.set_attr(script, "attacks", "true");
            }
            EffectKind::ItemHeld => {
                let Some(tags) = e.args.first() else { return };
                for tag in Self::strings(tags) {
                    self.note_item(cx, script, &tag, "held", None);
                }
            }
            EffectKind::ItemInSlot => {
                let Some(slots) = e.args.first() else { return };
                let slots: Vec<i32> = slots.constants().iter().filter_map(Const::as_int).collect();
                if slots.is_empty() {
                    self.g.count("items.slot_not_constant", 1);
                }
                // The tags the item read is compared with (`GetTag` of it)
                // are literals of the script.
                for tag in &e.tags {
                    for slot in &slots {
                        self.note_item(cx, script, tag, &format!("slot {slot}"), Some(*slot));
                    }
                }
            }
            EffectKind::LocalRead | EffectKind::LocalWrite => {
                let (Some(obj), Some(idx)) = (e.args.first(), e.args.get(1)) else {
                    return;
                };
                let edge = if e.kind == EffectKind::LocalWrite {
                    EdgeKind::WritesLocal
                } else {
                    EdgeKind::ReadsLocal
                };
                let indexes: Vec<i32> = idx.constants().iter().filter_map(Const::as_int).collect();
                // (KotOR II) A local of the caller whose index is a parameter
                // the conversation hands the script: which parameter, on the
                // script node (a write only when it sets a non-zero value).
                let on_self = obj.constants().contains(&Const::Object(0));
                let params: Vec<i32> = idx
                    .constants()
                    .iter()
                    .filter_map(|c| match c {
                        Const::ScriptParam(n) => Some(*n),
                        _ => None,
                    })
                    .collect();
                let sets_true = e.kind == EffectKind::LocalRead
                    || e.args.get(2).is_some_and(|v| {
                        v.is_fully_known()
                            && !v.constants().is_empty()
                            && v.constants()
                                .iter()
                                .all(|c| matches!(c, Const::Int(n) if *n != 0))
                    });
                if on_self && sets_true && !params.is_empty() {
                    let key = if e.kind == EffectKind::LocalWrite {
                        "self_param_writes"
                    } else {
                        "self_param_reads"
                    };
                    let mut all: BTreeSet<i32> = self
                        .g
                        .attr(script, key)
                        .map(|v| v.split(',').filter_map(|x| x.parse().ok()).collect())
                        .unwrap_or_default();
                    all.extend(params);
                    let joined: Vec<String> = all.iter().map(i32::to_string).collect();
                    self.g.set_attr(script, key, joined.join(","));
                }
                for c in obj.constants() {
                    let owner = match c {
                        Const::ObjectTag(t) => lower(t),
                        Const::Module => "$module".to_owned(),
                        _ => {
                            self.g.count("locals.on_self_or_other", 1);
                            continue;
                        }
                    };
                    for i in &indexes {
                        let n = self.g.node(NodeKind::Local, &format!("local:{owner}#{i}"));
                        self.g.edge(script, edge, n, "");
                    }
                }
            }
        }
    }

    // ------------------------------------------------------------------
    // Finish
    // ------------------------------------------------------------------

    /// An `opens` edge from each unlocking script to the object nodes of its
    /// module with the tag (a script of no module: of every module).
    fn join_opens(&mut self) {
        let opens = std::mem::take(&mut self.opens);
        if opens.is_empty() {
            return;
        }
        // (route-v69) A door with nothing of its own is a node once a script
        // opens it.
        let plain = std::mem::take(&mut self.plain_doors);
        for (_, module, tag) in &opens {
            for d in plain.get(tag).into_iter().flatten() {
                if !module.is_empty() && d.module != *module {
                    continue;
                }
                let onode = self.g.node(
                    NodeKind::Object,
                    &format!("obj:{}/door#{}", d.module, d.index),
                );
                self.g.set_attr(onode, "kind", "door");
                self.g.set_attr(onode, "tag", d.tag.clone());
                if let Some(t) = &d.template {
                    self.g.set_attr(onode, "template", t.clone());
                }
                self.g.edge(d.area, EdgeKind::Contains, onode, "");
            }
        }
        let mut by_tag: BTreeMap<String, Vec<(String, NodeId)>> = BTreeMap::new();
        for id in self.g.node_ids().collect::<Vec<_>>() {
            let name = self.g.name(id);
            let Some(rest) = name.strip_prefix("obj:") else {
                continue;
            };
            let Some((module, _)) = rest.split_once('/') else {
                continue;
            };
            if let Some(tag) = self.g.attr(id, "tag") {
                by_tag
                    .entry(lower(tag))
                    .or_default()
                    .push((module.to_owned(), id));
            }
        }
        let mut joined = 0;
        for (script, module, tag) in opens {
            let Some(objects) = by_tag.get(&tag) else {
                continue;
            };
            // A tag names an object of the module the script runs in.
            let targets = objects
                .iter()
                .filter(|(m, _)| module.is_empty() || *m == module)
                .map(|(_, id)| *id);
            for t in targets {
                self.g.edge(script, EdgeKind::Opens, t, "");
                joined += 1;
            }
        }
        self.g.count("opens.joined", joined);
    }

    fn finish(&mut self) {
        // Objects that carry an item some script tests become nodes with a
        // `holds` edge to it; the rest of the carriers are not the plot's
        // business.
        for h in std::mem::take(&mut self.holds) {
            for tag in &h.items {
                let Some(item) = self.g.find(&format!("item:{tag}")) else {
                    continue;
                };
                let onode = self.g.node(
                    NodeKind::Object,
                    &format!("obj:{}/{}#{}", h.module, h.kind, h.index),
                );
                self.g.set_attr(onode, "kind", h.kind);
                self.g.set_attr(onode, "tag", h.tag.clone());
                if let Some(t) = &h.template {
                    self.g.set_attr(onode, "template", t.clone());
                }
                self.g.edge(h.area, EdgeKind::Contains, onode, "");
                self.g.edge(onode, EdgeKind::Holds, item, "");
            }
        }
        self.join_opens();
        self.mark_checked_locals();
        self.resolve_param_globals();
        self.resolve_param_modules();
        let names: Vec<String> = self.g.modules.keys().cloned().collect();
        for m in names {
            if let Some(info) = self.g.modules.get(&m)
                && let Some(n) = info.node
            {
                let present = if info.present { "true" } else { "false" };
                self.g.set_attr(n, "present", present);
            }
        }
        let n = self.g.node_count() as u64;
        self.g.count("nodes", n);
    }
}

fn dyn_counter(kind: EffectKind) -> &'static str {
    match kind {
        EffectKind::GlobalRead => "dynamic.global_read",
        EffectKind::GlobalWrite => "dynamic.global_write",
        EffectKind::JournalAdd => "dynamic.journal_add",
        EffectKind::JournalRemove => "dynamic.journal_remove",
        EffectKind::JournalGet => "dynamic.journal_get",
        EffectKind::StartModule => "dynamic.start_module",
        EffectKind::ExecuteScript => "dynamic.execute_script",
        EffectKind::CreateObject => "dynamic.create_object",
        EffectKind::GivePlotXp => "dynamic.give_plot_xp",
        EffectKind::LocalRead => "dynamic.local_read",
        EffectKind::LocalWrite => "dynamic.local_write",
        EffectKind::StartDialogue => "dynamic.start_dialogue",
        EffectKind::ItemHeld => "dynamic.item_held",
        EffectKind::ItemInSlot => "dynamic.item_in_slot",
        EffectKind::Attack => "dynamic.attack",
        EffectKind::OpenStore => "dynamic.open_store",
        EffectKind::ChangeFaction => "dynamic.change_faction",
        EffectKind::OpensGalaxyMap => "dynamic.opens_galaxy_map",
        EffectKind::OpensUpgradeScreen => "dynamic.opens_upgrade_screen",
        EffectKind::Heal => "dynamic.heal",
        EffectKind::Unlock => "dynamic.unlock",
        EffectKind::Damage => "dynamic.damage",
        EffectKind::ShapeSearch => "dynamic.shape_search",
        EffectKind::Destroy => "dynamic.destroy",
        EffectKind::Influence => "dynamic.influence",
        EffectKind::Alignment => "dynamic.alignment",
        EffectKind::SkillRead => "dynamic.skill_read",
    }
}
