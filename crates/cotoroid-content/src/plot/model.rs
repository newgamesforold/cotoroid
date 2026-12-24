// SPDX-License-Identifier: GPL-3.0-or-later

//! The plot-route graph: nodes, edges and the facts the analysis needs.
//!
//! Node ids are strings built from resource names, tags and indices
//! (`specs/plot-graph.md` section 2); inside the graph they are dense
//! [`NodeId`]s handed out in creation order. The builder creates nodes in a
//! fixed order (modules by name, objects in GIT order, ...), so the numbering,
//! and everything derived from it, is the same on every run.

use std::collections::{BTreeMap, BTreeSet};

use crate::script_effects::Coverage;

/// (KotOR II) The label of a global read resolved for one link through the
/// parameters a conversation hands its condition: `link ` then the name of
/// the line the link leads to.
pub const LINK_READ_PREFIX: &str = "link ";
/// (KotOR II) The label of a global a line's action script writes through
/// the parameters the conversation hands it.
pub const PARAM_WRITE_LABEL: &str = "action param";

/// A dense node number.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NodeId(pub u32);

impl NodeId {
    /// The index into per-node tables.
    #[must_use]
    pub fn index(self) -> usize {
        self.0 as usize
    }
}

/// What a node stands for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum NodeKind {
    /// A module (`module:<name>`).
    Module,
    /// An area of a module (`area:<module>/<area>`).
    Area,
    /// A placed object that has scripts, a conversation or a transition
    /// (`obj:<module>/<kind>#<index>`).
    Object,
    /// A module transition of a door or trigger
    /// (`transition:<module>/<kind>#<index>`).
    Transition,
    /// A compiled script (`script:<resref>` or `script:<resref>@<module>`).
    Script,
    /// An object blueprint a script can create
    /// (`template:<resref>.<ext>` or with `@<module>`).
    Template,
    /// A conversation (`dlg:<resref>` or `dlg:<resref>@<module>`).
    Dialogue,
    /// An entry or reply of a conversation (`<dlg id>#e<i>`, `#r<i>`).
    DialogueNode,
    /// A journal category (`journal:<tag>`).
    JournalCategory,
    /// A journal entry (`journal:<tag>#<id>`).
    JournalEntry,
    /// A global variable (`global:<lowercase name>`).
    Global,
    /// A constant value written to or compared with a global
    /// (`global:<name>=<value>`).
    GlobalValue,
    /// A local variable of a named object (`local:<tag>#<index>`).
    Local,
    /// An item a script tests (`item:<lowercase tag>`).
    Item,
}

impl NodeKind {
    /// Every kind, in report order.
    pub const ALL: [NodeKind; 14] = [
        Self::Module,
        Self::Area,
        Self::Object,
        Self::Transition,
        Self::Script,
        Self::Template,
        Self::Dialogue,
        Self::DialogueNode,
        Self::JournalCategory,
        Self::JournalEntry,
        Self::Global,
        Self::GlobalValue,
        Self::Local,
        Self::Item,
    ];

    /// Short lowercase name.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Module => "module",
            Self::Area => "area",
            Self::Object => "object",
            Self::Transition => "transition",
            Self::Script => "script",
            Self::Template => "template",
            Self::Dialogue => "dialogue",
            Self::DialogueNode => "dialogue-node",
            Self::JournalCategory => "journal-category",
            Self::JournalEntry => "journal-entry",
            Self::Global => "global",
            Self::GlobalValue => "global-value",
            Self::Local => "local",
            Self::Item => "item",
        }
    }
}

/// What an edge means.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum EdgeKind {
    /// Structural containment: module to area, area to object.
    Contains,
    /// A door or trigger object to its transition node.
    Transition,
    /// A transition node to the module it leads to.
    Leads,
    /// A script calls `StartNewModule` with this module.
    StartsModule,
    /// The source runs the script (an event slot, a node action or
    /// condition, `ExecuteScript`). The label names the role.
    RunsScript,
    /// The source starts the conversation (an object's `Conversation`, a
    /// script's `ActionStartConversation`).
    StartsDialogue,
    /// A script creates an object from the template.
    Creates,
    /// Conversation flow: the conversation to a starting entry, an entry to a
    /// reply, a reply to an entry. The label carries the condition script.
    Next,
    /// The source sets the journal entry (a conversation node's quest
    /// reference, `AddJournalQuestEntry`).
    SetsJournal,
    /// The source removes the journal category (`RemoveJournalQuestEntry`).
    RemovesJournal,
    /// The source reads the journal state (`GetJournalEntry`).
    ReadsJournal,
    /// The script writes the global (or a constant value of it).
    WritesGlobal,
    /// The script reads the global (the label may carry a comparison).
    ReadsGlobal,
    /// A global value node belongs to the global.
    ValueOf,
    /// The script writes a local of a named object.
    WritesLocal,
    /// The script reads a local of a named object.
    ReadsLocal,
    /// The script tests an item: held by a creature (label `held`) or worn
    /// in a slot (label `slot N`).
    ReadsItem,
    /// The object (a creature or a placeable) carries the item in its pack or
    /// wears it, by its template or its placed copy.
    Holds,
    /// The script unlocks or opens the object (`SetLocked` with a constant
    /// `FALSE`, `ActionUnlockObject`, `ActionOpenDoor` on a tagged object):
    /// reaching the script reaches what lies behind the object.
    Opens,
}

impl EdgeKind {
    /// Every kind, in report order.
    pub const ALL: [EdgeKind; 19] = [
        Self::Contains,
        Self::Transition,
        Self::Leads,
        Self::StartsModule,
        Self::RunsScript,
        Self::StartsDialogue,
        Self::Creates,
        Self::Next,
        Self::SetsJournal,
        Self::RemovesJournal,
        Self::ReadsJournal,
        Self::WritesGlobal,
        Self::ReadsGlobal,
        Self::ValueOf,
        Self::WritesLocal,
        Self::ReadsLocal,
        Self::ReadsItem,
        Self::Holds,
        Self::Opens,
    ];

    /// Short lowercase name.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Contains => "contains",
            Self::Transition => "transition",
            Self::Leads => "leads-to",
            Self::StartsModule => "starts-module",
            Self::RunsScript => "runs-script",
            Self::StartsDialogue => "starts-dialogue",
            Self::Creates => "creates",
            Self::Next => "next",
            Self::SetsJournal => "sets-journal",
            Self::RemovesJournal => "removes-journal",
            Self::ReadsJournal => "reads-journal",
            Self::WritesGlobal => "writes-global",
            Self::ReadsGlobal => "reads-global",
            Self::ValueOf => "value-of",
            Self::WritesLocal => "writes-local",
            Self::ReadsLocal => "reads-local",
            Self::ReadsItem => "reads-item",
            Self::Holds => "holds",
            Self::Opens => "opens",
        }
    }

    /// True for the kinds that carry the player (or the plot) from the source
    /// to the target: following them is how reachability propagates. Reads,
    /// writes of variables and removals are data flow, not control flow.
    #[must_use]
    pub fn propagates(self) -> bool {
        matches!(
            self,
            Self::Contains
                | Self::Transition
                | Self::Leads
                | Self::StartsModule
                | Self::RunsScript
                | Self::StartsDialogue
                | Self::Creates
                | Self::Next
                | Self::SetsJournal
                | Self::Opens
        )
    }
}

/// One edge. The label is an annotation (the event slot, the condition
/// script, the compared value); it takes part in the identity, so two edges
/// between the same nodes with different labels are both kept.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Edge {
    /// Source.
    pub from: NodeId,
    /// Kind.
    pub kind: EdgeKind,
    /// Target.
    pub to: NodeId,
    /// Annotation (may be empty).
    pub label: String,
}

/// Facts about one module.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ModuleInfo {
    /// The module node.
    pub node: Option<NodeId>,
    /// The module has an IFO and was built (as opposed to a name only
    /// mentioned by a transition).
    pub present: bool,
    /// Lowercase tags of the waypoints placed in the module.
    pub waypoints: BTreeSet<String>,
    /// Areas listed in the IFO.
    pub areas: Vec<String>,
}

/// A way out of a module: a door or trigger transition, or a
/// `StartNewModule` call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransitionFact {
    /// The node that leads out: the transition node or the script.
    pub source: NodeId,
    /// The module it is in (for a script: the module being built when it was
    /// found).
    pub module: String,
    /// Lowercase target module.
    pub target: String,
    /// Lowercase entry waypoint tag (`LinkedTo`, or the `StartNewModule`
    /// waypoint argument); empty when none.
    pub entry: String,
    /// `LinkedToFlags` for a door or trigger.
    pub flags: Option<i64>,
    /// `door`, `trigger` or `script`.
    pub via: &'static str,
}

/// Where a journal entry is set, for the analysis.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JournalEntryInfo {
    /// The entry node.
    pub node: NodeId,
    /// The entry id.
    pub id: u32,
    /// The entry completes the quest.
    pub end: bool,
}

/// A category of the journal with its entries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JournalCategoryInfo {
    /// The category node.
    pub node: NodeId,
    /// The tag as stored.
    pub tag: String,
    /// Entries in file order.
    pub entries: Vec<JournalEntryInfo>,
}

/// A dynamic journal write: the script calls `AddJournalQuestEntry` and the
/// tag or the entry is not a constant.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DynamicJournalWrite {
    /// The script node.
    pub script: NodeId,
    /// The category tag when it is constant (lowercase).
    pub tag: Option<String>,
    /// The entry ids when they are all known (a call with a dynamic tag and a
    /// constant entry can only set entries with that id); `None` when the
    /// entry is not constant either.
    pub entries: Option<Vec<u32>>,
}

/// The plot-route graph of one profile.
#[derive(Debug, Clone, Default)]
pub struct PlotGraph {
    /// The profile id.
    pub profile: String,
    /// `nwscript.nss` fingerprint (hex), when a registry was used.
    pub fingerprint: String,
    names: Vec<String>,
    kinds: Vec<NodeKind>,
    attrs: Vec<BTreeMap<String, String>>,
    index: BTreeMap<String, NodeId>,
    /// All edges, sorted and unique.
    pub edges: BTreeSet<Edge>,
    /// Modules by lowercase name.
    pub modules: BTreeMap<String, ModuleInfo>,
    /// Journal categories in file order.
    pub journal: Vec<JournalCategoryInfo>,
    /// Door, trigger and `StartNewModule` transitions.
    pub transitions: Vec<TransitionFact>,
    /// Journal writes with a non-constant tag or entry.
    pub dynamic_journal: Vec<DynamicJournalWrite>,
    /// Names declared by the global-variable table of the content
    /// (`globalcat.2da`), lowercase; empty when the table is missing.
    pub declared_globals: BTreeSet<String>,
    /// (route-v164) The upgrade parts of the content, by row of `upgrade.2da`.
    pub upgrade_parts: BTreeMap<u16, UpgradePart>,
    /// (route-v166) The content has recipes (`itemcreate.2da`): items can be
    /// broken down and made at a workbench.
    pub crafts: bool,
    /// Modules whose name some script mentions as a string constant.
    pub module_mentions: BTreeSet<String>,
    /// Constant-argument coverage over every script analysed.
    pub coverage: Coverage,
    /// Plain tallies.
    pub counters: BTreeMap<&'static str, u64>,
    /// Observations about the build itself.
    pub notes: Vec<String>,
}

/// (route-v164) One part that goes into an upgrade slot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpgradePart {
    /// The tag of the part's item, lowercase.
    pub tag: String,
    /// The part's item template, lowercase.
    pub template: String,
    /// The slot type it fits (`upgradetype`).
    pub upgrade_type: u8,
    /// What the part is worth: within a slot type the stronger part costs more.
    /// A plot part without a price is [`PLOT_PART_COST`].
    pub cost: u32,
}

/// (route-v169) The worth of a plot part that has no price: KotOR II's personal
/// crystal, which grows with its owner, is worth 0 credits and beats the others.
pub const PLOT_PART_COST: u32 = 1_000_000;

impl PlotGraph {
    /// (route-v164) What the upgrade part of this row is worth; 0 if unknown.
    #[must_use]
    pub fn upgrade_cost(&self, row: u16) -> u32 {
        self.upgrade_parts.get(&row).map_or(0, |p| p.cost)
    }

    /// An empty graph.
    #[must_use]
    pub fn new(profile: impl Into<String>) -> Self {
        Self {
            profile: profile.into(),
            ..Self::default()
        }
    }

    /// The node with this id string, created with `kind` if new.
    pub fn node(&mut self, kind: NodeKind, name: &str) -> NodeId {
        if let Some(&id) = self.index.get(name) {
            return id;
        }
        let id = NodeId(u32::try_from(self.names.len()).unwrap_or(u32::MAX));
        self.names.push(name.to_owned());
        self.kinds.push(kind);
        self.attrs.push(BTreeMap::new());
        self.index.insert(name.to_owned(), id);
        id
    }

    /// The node with this id string.
    #[must_use]
    pub fn find(&self, name: &str) -> Option<NodeId> {
        self.index.get(name).copied()
    }

    /// Set a node attribute (a name, tag or number; never text of the game).
    pub fn set_attr(&mut self, id: NodeId, key: &str, value: impl Into<String>) {
        if let Some(a) = self.attrs.get_mut(id.index()) {
            a.insert(key.to_owned(), value.into());
        }
    }

    /// Add an edge (a repeat is ignored).
    pub fn edge(&mut self, from: NodeId, kind: EdgeKind, to: NodeId, label: &str) {
        self.edges.insert(Edge {
            from,
            kind,
            to,
            label: label.to_owned(),
        });
    }

    /// Add to a counter.
    pub fn count(&mut self, name: &'static str, n: u64) {
        *self.counters.entry(name).or_default() += n;
    }

    /// Number of nodes.
    #[must_use]
    pub fn node_count(&self) -> usize {
        self.names.len()
    }

    /// The id string of a node.
    #[must_use]
    pub fn name(&self, id: NodeId) -> &str {
        self.names.get(id.index()).map_or("", String::as_str)
    }

    /// The kind of a node.
    #[must_use]
    pub fn kind(&self, id: NodeId) -> NodeKind {
        self.kinds
            .get(id.index())
            .copied()
            .unwrap_or(NodeKind::Object)
    }

    /// The attributes of a node.
    #[must_use]
    pub fn attrs(&self, id: NodeId) -> &BTreeMap<String, String> {
        static EMPTY: BTreeMap<String, String> = BTreeMap::new();
        self.attrs.get(id.index()).unwrap_or(&EMPTY)
    }

    /// One attribute of a node.
    #[must_use]
    pub fn attr(&self, id: NodeId, key: &str) -> Option<&str> {
        self.attrs(id).get(key).map(String::as_str)
    }

    /// The items that scripts of `module` read from an equipment slot, as
    /// `(lowercase tag, slot number)` pairs in order: `GetTag(GetItemInSlot(slot))`
    /// compared with a literal. The slot is what the script looks at; whether
    /// wearing the item is wanted is for the reader to decide.
    #[must_use]
    pub fn worn_item_tests(&self, module: &str) -> Vec<(String, u8)> {
        let list = |s: &str| -> Vec<String> { s.split(',').map(str::to_owned).collect() };
        let mut out = Vec::new();
        for id in self.node_ids() {
            if self.kind(id) != NodeKind::Item {
                continue;
            }
            let (Some(tag), Some(slots), Some(modules)) = (
                self.attr(id, "tag"),
                self.attr(id, "slots"),
                self.attr(id, "modules"),
            ) else {
                continue;
            };
            if !list(modules).iter().any(|m| m == module) {
                continue;
            }
            for slot in list(slots).iter().filter_map(|s| s.parse::<u8>().ok()) {
                out.push((tag.to_owned(), slot));
            }
        }
        out.sort();
        out
    }

    /// Node ids in numbering order.
    pub fn node_ids(&self) -> impl Iterator<Item = NodeId> {
        (0..self.names.len()).map(|i| NodeId(u32::try_from(i).unwrap_or(u32::MAX)))
    }

    /// Nodes per kind.
    #[must_use]
    pub fn nodes_by_kind(&self) -> BTreeMap<NodeKind, usize> {
        let mut m = BTreeMap::new();
        for k in &self.kinds {
            *m.entry(*k).or_default() += 1;
        }
        m
    }

    /// Edges per kind.
    #[must_use]
    pub fn edges_by_kind(&self) -> BTreeMap<EdgeKind, usize> {
        let mut m = BTreeMap::new();
        for e in &self.edges {
            *m.entry(e.kind).or_default() += 1;
        }
        m
    }
}

/// What choosing a conversation reply sets going, read from the content: the
/// action scripts of the reply and of the entries it leads to, followed
/// through `ExecuteScript`, and the journal entries those nodes set. The
/// replies that come after those entries are the next question, not part of
/// this one.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ReplyEffects {
    /// A script orders an attack (`ActionAttack`): the reply ends in a fight.
    pub attacks: bool,
    /// A node or script sets a journal entry.
    pub journal: bool,
    /// A script creates an object.
    pub creates: bool,
    /// A script starts a module.
    pub starts_module: bool,
    /// A script starts another conversation.
    pub starts_dialogue: bool,
    /// A script opens a store (`OpenStore`): the reply ends at a shop window.
    pub opens_store: bool,
    /// A script changes the faction of a creature
    /// (`ChangeToStandardFaction`): creatures may turn hostile.
    pub changes_faction: bool,
    /// A script opens the galaxy map (`ShowGalaxyMap`).
    pub opens_galaxy_map: bool,
    /// A script opens the upgrade screen (`ShowUpgradeScreen`).
    pub opens_upgrade_screen: bool,
    /// A script makes a healing effect (`EffectHeal`): the reply heals
    /// someone, in practice the party (a healer's conversation).
    pub heals: bool,
    /// A script unlocks or opens a door or placeable (`SetLocked` to
    /// `FALSE`, `ActionUnlockObject`, `ActionOpenDoor`).
    pub unlocks: bool,
    /// A script writes a global. Counted apart: most conversations write
    /// bookkeeping globals, so this does not make a reply stand out.
    pub writes_global: bool,
    /// A script raises a companion's influence (`ModifyInfluence` with an
    /// amount above 0; KotOR II).
    pub influence_up: bool,
    /// A script lowers a companion's influence.
    pub influence_down: bool,
    /// A script moves the alignment to the dark side (`AdjustAlignment`).
    pub align_dark: bool,
    /// A script moves the alignment to the light side.
    pub align_light: bool,
}

impl ReplyEffects {
    /// How much the world changes if this reply is chosen, as an ordering
    /// for a reader that has nothing else to tell replies apart: `2` for a
    /// reply that starts a fight (creatures die, drop items, give
    /// experience), `1` for one that moves the plot (journal, new objects,
    /// another module or conversation), `0` for the rest.
    #[must_use]
    pub fn state_change(&self) -> u8 {
        if self.attacks {
            2
        } else if self.journal || self.creates || self.starts_module || self.starts_dialogue {
            1
        } else {
            0
        }
    }
}

impl PlotGraph {
    /// The edges that leave `from`, in order.
    fn edges_from(&self, from: NodeId) -> impl Iterator<Item = &Edge> {
        let first = Edge {
            from,
            kind: EdgeKind::Contains,
            to: NodeId(0),
            label: String::new(),
        };
        self.edges
            .range(first..)
            .take_while(move |e| e.from == from)
    }

    /// What choosing the conversation reply `reply` sets going (see
    /// [`ReplyEffects`]).
    #[must_use]
    pub fn reply_effects(&self, reply: NodeId) -> ReplyEffects {
        let mut fx = ReplyEffects::default();
        let mut entries = vec![reply];
        for e in self.edges_from(reply) {
            if e.kind == EdgeKind::Next {
                entries.push(e.to);
            }
        }
        // The lines that follow with no choice between them (one next node
        // each): a script on a silent line after the reply runs whatever the
        // player picks. Only a faction change is read from them, so that the
        // other effects keep their reach.
        let mut later = Vec::new();
        let mut cur = reply;
        for _ in 0..4 {
            let nexts: Vec<NodeId> = self
                .edges_from(cur)
                .filter(|e| e.kind == EdgeKind::Next)
                .map(|e| e.to)
                .collect();
            let [only] = nexts[..] else { break };
            later.push(only);
            cur = only;
        }
        let mut seen_scripts = BTreeSet::new();
        let mut far = ReplyEffects::default();
        for node in later {
            for e in self.edges_from(node) {
                if e.kind == EdgeKind::RunsScript && e.label.starts_with("action") {
                    self.script_effects(e.to, 0, &mut BTreeSet::new(), &mut far);
                }
            }
        }
        fx.changes_faction = far.changes_faction;
        for node in entries {
            for e in self.edges_from(node) {
                match e.kind {
                    EdgeKind::SetsJournal => fx.journal = true,
                    EdgeKind::StartsModule => fx.starts_module = true,
                    EdgeKind::RunsScript if e.label.starts_with("action") => {
                        self.script_effects(e.to, 0, &mut seen_scripts, &mut fx);
                    }
                    _ => {}
                }
            }
        }
        fx
    }

    fn script_effects(
        &self,
        script: NodeId,
        depth: u8,
        seen: &mut BTreeSet<NodeId>,
        fx: &mut ReplyEffects,
    ) {
        if depth > 4 || !seen.insert(script) {
            return;
        }
        if self.attr(script, "attacks") == Some("true") {
            fx.attacks = true;
        }
        if self.attr(script, "opens_store") == Some("true") {
            fx.opens_store = true;
        }
        if self.attr(script, "changes_faction") == Some("true") {
            fx.changes_faction = true;
        }
        if self.attr(script, "opens_galaxy_map") == Some("true") {
            fx.opens_galaxy_map = true;
        }
        if self.attr(script, "opens_upgrade_screen") == Some("true") {
            fx.opens_upgrade_screen = true;
        }
        if self.attr(script, "heals") == Some("true") {
            fx.heals = true;
        }
        if self.attr(script, "influence_up") == Some("true") {
            fx.influence_up = true;
        }
        if self.attr(script, "influence_down") == Some("true") {
            fx.influence_down = true;
        }
        if self.attr(script, "align_dark") == Some("true") {
            fx.align_dark = true;
        }
        if self.attr(script, "align_light") == Some("true") {
            fx.align_light = true;
        }
        if self.attr(script, "unlocks") == Some("true") {
            fx.unlocks = true;
        }
        for e in self.edges_from(script) {
            match e.kind {
                EdgeKind::SetsJournal => fx.journal = true,
                EdgeKind::Creates => fx.creates = true,
                EdgeKind::StartsModule => fx.starts_module = true,
                EdgeKind::StartsDialogue => fx.starts_dialogue = true,
                EdgeKind::WritesGlobal => fx.writes_global = true,
                EdgeKind::RunsScript if e.label == "execute" => {
                    self.script_effects(e.to, depth + 1, seen, fx);
                }
                _ => {}
            }
        }
    }
}

impl PlotGraph {
    /// The objects of `module` that carry the item with this tag (a creature
    /// or a placeable whose template or placed copy lists it), in node order.
    /// Only items some script tests have holders recorded.
    #[must_use]
    pub fn holders_of(&self, tag: &str, module: &str) -> Vec<NodeId> {
        let Some(item) = self.find(&format!("item:{}", tag.to_ascii_lowercase())) else {
            return Vec::new();
        };
        let prefix = format!("obj:{module}/");
        let mut out: Vec<NodeId> = self
            .edges
            .iter()
            .filter(|e| e.kind == EdgeKind::Holds && e.to == item)
            .filter(|e| self.name(e.from).starts_with(&prefix))
            .map(|e| e.from)
            .collect();
        out.sort();
        out.dedup();
        out
    }
}

impl PlotGraph {
    /// The placed objects of `module` whose conversation can open a store: a
    /// script run by a node of the conversation (or reached from such a
    /// script by `ExecuteScript`) calls `OpenStore`. In node order.
    #[must_use]
    pub fn store_openers(&self, module: &str) -> Vec<NodeId> {
        self.conversation_openers(module, false, |fx| fx.opens_store)
    }

    /// The placed objects of `module` whose conversation can heal: a script
    /// run by a node of the conversation (or reached from such a script by
    /// `ExecuteScript`) calls `EffectHeal` (a healer). In node order.
    #[must_use]
    pub fn healers(&self, module: &str) -> Vec<NodeId> {
        self.conversation_openers(module, false, |fx| fx.heals)
    }

    /// The placed objects of `module` whose conversation can end in a fight
    /// (route-v46): a script run by a node of the conversation, or by its
    /// end, orders an attack (`ActionAttack`) or changes a creature's faction
    /// (`ChangeToStandardFaction`). Many thugs qualify; a reader weighs the
    /// speaker's strength. In node order.
    #[must_use]
    pub fn fight_openers(&self, module: &str) -> Vec<NodeId> {
        self.conversation_openers(module, true, |fx| fx.attacks || fx.changes_faction)
    }

    /// The modules that hold a healer (see [`PlotGraph::healers`]), in order.
    #[must_use]
    pub fn healer_modules(&self) -> Vec<String> {
        let mut out: Vec<String> = self
            .node_ids()
            .filter(|id| self.kind(*id) == NodeKind::Module)
            .filter_map(|id| self.name(id).strip_prefix("module:").map(str::to_owned))
            .filter(|m| !self.healers(m).is_empty())
            .collect();
        out.sort();
        out
    }

    /// The placed objects of `module` whose conversation runs an action
    /// script (and, with `at_end`, an end-of-conversation script) with an
    /// effect `wanted` accepts, in node order.
    fn conversation_openers(
        &self,
        module: &str,
        at_end: bool,
        wanted: fn(&ReplyEffects) -> bool,
    ) -> Vec<NodeId> {
        let prefix = format!("obj:{module}/");
        let mut out = Vec::new();
        for id in self.node_ids() {
            if self.kind(id) != NodeKind::Object || !self.name(id).starts_with(&prefix) {
                continue;
            }
            let mut seen = BTreeSet::new();
            let mut stack: Vec<NodeId> = self
                .edges_from(id)
                .filter(|e| e.kind == EdgeKind::StartsDialogue)
                .map(|e| e.to)
                .collect();
            let mut opens = false;
            while let Some(n) = stack.pop() {
                if !seen.insert(n) || seen.len() > 20_000 {
                    continue;
                }
                for e in self.edges_from(n) {
                    match e.kind {
                        EdgeKind::Next => stack.push(e.to),
                        EdgeKind::RunsScript
                            if e.label.starts_with("action")
                                || (at_end && (e.label == "end" || e.label == "abort")) =>
                        {
                            let mut fx = ReplyEffects::default();
                            self.script_effects(e.to, 0, &mut BTreeSet::new(), &mut fx);
                            opens |= wanted(&fx);
                        }
                        _ => {}
                    }
                }
                if opens {
                    break;
                }
            }
            if opens {
                out.push(id);
            }
        }
        out
    }
}

impl PlotGraph {
    /// The placed objects of `module` that open the galaxy map when used: an
    /// event script of the object (or one it runs by `ExecuteScript`) calls
    /// `ShowGalaxyMap`. Triggers do not count: nothing is used there. In node
    /// order.
    #[must_use]
    pub fn galaxy_map_consoles(&self, module: &str) -> Vec<NodeId> {
        let prefix = format!("obj:{module}/placeable");
        self.node_ids()
            .filter(|id| self.kind(*id) == NodeKind::Object && self.name(*id).starts_with(&prefix))
            .filter(|id| {
                self.edges_from(*id).any(|e| {
                    e.kind == EdgeKind::RunsScript && {
                        let mut fx = ReplyEffects::default();
                        self.script_effects(e.to, 0, &mut BTreeSet::new(), &mut fx);
                        fx.opens_galaxy_map
                    }
                })
            })
            .collect()
    }
}

impl PlotGraph {
    /// The objects of `module` that open a door of it when used or talked to
    /// (route-v51): by door, the placed objects from which an event script, a
    /// conversation and its nodes' scripts, followed up to [`OPENER_DEPTH`]
    /// edges, reach a script with an [`EdgeKind::Opens`] edge to the door. A
    /// door is left out of its own list. In node order. (route-v64) A trigger
    /// is an opener too (walked into), and a creature a script creates is
    /// followed into its own event scripts (its death opens the door).
    #[must_use]
    pub fn door_openers(&self, module: &str) -> BTreeMap<NodeId, BTreeSet<NodeId>> {
        let prefix = format!("obj:{module}/");
        let mut out: BTreeMap<NodeId, BTreeSet<NodeId>> = BTreeMap::new();
        for id in self.node_ids() {
            if self.kind(id) != NodeKind::Object || !self.name(id).starts_with(&prefix) {
                continue;
            }
            let mut seen: BTreeSet<NodeId> = BTreeSet::new();
            let mut frontier = vec![id];
            for _ in 0..OPENER_DEPTH {
                let mut next = Vec::new();
                for n in frontier {
                    for e in self.edges_from(n) {
                        match e.kind {
                            EdgeKind::Opens if e.to != id => {
                                out.entry(e.to).or_default().insert(id);
                            }
                            EdgeKind::RunsScript
                            | EdgeKind::StartsDialogue
                            | EdgeKind::Next
                            | EdgeKind::Creates
                                if seen.insert(e.to) =>
                            {
                                next.push(e.to);
                            }
                            _ => {}
                        }
                    }
                }
                if next.is_empty() {
                    break;
                }
                frontier = next;
            }
        }
        out
    }
}

impl PlotGraph {
    /// The placed objects of `modules` whose use or talk writes a global that
    /// a condition of `opener`'s conversations reads (route-v55): what must
    /// be done elsewhere before the opener offers the line that opens its
    /// door (a recording assembled at other consoles). Both sides are
    /// followed as in [`Self::door_openers`], up to [`OPENER_DEPTH`] edges;
    /// triggers and `opener` itself are left out. In node order.
    #[must_use]
    pub fn gate_writers(&self, opener: NodeId, modules: &[&str]) -> BTreeSet<NodeId> {
        let read = self.reached_globals(opener, true);
        if read.is_empty() {
            return BTreeSet::new();
        }
        let prefixes: Vec<String> = modules.iter().map(|m| format!("obj:{m}/")).collect();
        self.node_ids()
            .filter(|id| {
                *id != opener
                    && self.kind(*id) == NodeKind::Object
                    && self.attr(*id, "kind") != Some("trigger")
                    && prefixes
                        .iter()
                        .any(|p| self.name(*id).starts_with(p.as_str()))
            })
            .filter(|id| {
                self.reached_globals(*id, false)
                    .iter()
                    .any(|g| read.contains(g))
            })
            .collect()
    }

    /// The globals an object's event scripts, conversations and their nodes'
    /// scripts read in conditions (`conditions`) or write in actions,
    /// followed up to [`OPENER_DEPTH`] edges.
    fn reached_globals(&self, object: NodeId, conditions: bool) -> BTreeSet<NodeId> {
        let mut out = BTreeSet::new();
        let mut scripts_seen = BTreeSet::new();
        let mut seen: BTreeSet<NodeId> = BTreeSet::new();
        let mut frontier = vec![object];
        for _ in 0..OPENER_DEPTH {
            let mut next = Vec::new();
            for n in frontier {
                for e in self.edges_from(n) {
                    let is_condition = e.label.starts_with("condition");
                    match e.kind {
                        EdgeKind::RunsScript if is_condition => {
                            if conditions {
                                self.script_globals(
                                    e.to,
                                    EdgeKind::ReadsGlobal,
                                    0,
                                    &mut scripts_seen,
                                    &mut out,
                                );
                            }
                        }
                        EdgeKind::RunsScript | EdgeKind::StartsDialogue | EdgeKind::Next
                            if seen.insert(e.to) =>
                        {
                            if e.kind == EdgeKind::RunsScript && !conditions {
                                self.script_globals(
                                    e.to,
                                    EdgeKind::WritesGlobal,
                                    0,
                                    &mut scripts_seen,
                                    &mut out,
                                );
                            }
                            next.push(e.to);
                        }
                        _ => {}
                    }
                }
            }
            if next.is_empty() {
                break;
            }
            frontier = next;
        }
        out
    }
}

impl PlotGraph {
    /// The triggers of `module` that are not transitions and whose enter
    /// script (followed as in [`Self::door_openers`]) writes a global some
    /// conversation or script condition reads, sets a journal entry or
    /// creates an object (route-v64): the plot's own tripwires, which a
    /// player crosses by walking the module. In node order.
    #[must_use]
    pub fn plot_triggers(&self, module: &str) -> Vec<NodeId> {
        let prefix = format!("obj:{module}/");
        let read = self.read_globals();
        self.node_ids()
            .filter(|id| {
                self.kind(*id) == NodeKind::Object
                    && self.attr(*id, "kind") == Some("trigger")
                    && self.name(*id).starts_with(&prefix)
                    && !self.edges_from(*id).any(|e| e.kind == EdgeKind::Transition)
            })
            .filter(|id| {
                let mut fx = ReplyEffects::default();
                let mut writes = false;
                for e in self.edges_from(*id) {
                    if e.kind == EdgeKind::RunsScript && e.label.contains("OnEnter") {
                        self.script_effects(e.to, 0, &mut BTreeSet::new(), &mut fx);
                        let mut out = BTreeSet::new();
                        self.script_globals(
                            e.to,
                            EdgeKind::WritesGlobal,
                            0,
                            &mut BTreeSet::new(),
                            &mut out,
                        );
                        writes |= out.iter().any(|g| read.contains(g));
                    }
                }
                writes || fx.journal || fx.creates
            })
            .collect()
    }

    /// The triggers of `module` that are not transitions and whose scripts,
    /// or a conversation these start, start a module (route-v68): a way out
    /// as a door or a transition is, such as a ship that is boarded through a
    /// scene. In node order.
    #[must_use]
    pub fn exit_triggers(&self, module: &str) -> Vec<NodeId> {
        let prefix = format!("obj:{module}/");
        self.node_ids()
            .filter(|id| {
                self.kind(*id) == NodeKind::Object
                    && self.attr(*id, "kind") == Some("trigger")
                    && self.name(*id).starts_with(&prefix)
                    && !self.edges_from(*id).any(|e| e.kind == EdgeKind::Transition)
            })
            .filter(|id| {
                let mut seen = BTreeSet::from([*id]);
                let mut open = vec![*id];
                while let Some(n) = open.pop() {
                    for e in self.edges_from(n) {
                        match e.kind {
                            EdgeKind::StartsModule => return true,
                            EdgeKind::RunsScript if e.label.starts_with("condition") => {}
                            EdgeKind::RunsScript | EdgeKind::StartsDialogue | EdgeKind::Next
                                if seen.insert(e.to) =>
                            {
                                open.push(e.to);
                            }
                            _ => {}
                        }
                    }
                }
                false
            })
            .collect()
    }

    /// Every global some script reads (the global, not its values).
    fn read_globals(&self) -> BTreeSet<NodeId> {
        let mut out = BTreeSet::new();
        for e in &self.edges {
            if e.kind == EdgeKind::ReadsGlobal {
                let global = self
                    .edges_from(e.to)
                    .find(|v| v.kind == EdgeKind::ValueOf)
                    .map_or(e.to, |v| v.to);
                out.insert(global);
            }
        }
        out
    }
}

/// How many edges [`PlotGraph::door_openers`] follows from an object: a
/// conversation tree of a console is a few levels deep.
pub const OPENER_DEPTH: usize = 24;

impl PlotGraph {
    /// The placed placeables of `module` that open the upgrade screen when used
    /// (route-v45): an event script of the object (or one it runs by
    /// `ExecuteScript`) calls `ShowUpgradeScreen`. (route-v126) Or a script of
    /// its conversation does: KotOR II's workbenches ask first what is wanted.
    /// In node order.
    #[must_use]
    pub fn workbenches(&self, module: &str) -> Vec<NodeId> {
        let prefix = format!("obj:{module}/placeable");
        let asks = self.conversation_openers(module, false, |fx| fx.opens_upgrade_screen);
        self.node_ids()
            .filter(|id| self.kind(*id) == NodeKind::Object && self.name(*id).starts_with(&prefix))
            .filter(|id| {
                asks.contains(id)
                    || self.edges_from(*id).any(|e| {
                        e.kind == EdgeKind::RunsScript && {
                            let mut fx = ReplyEffects::default();
                            self.script_effects(e.to, 0, &mut BTreeSet::new(), &mut fx);
                            fx.opens_upgrade_screen
                        }
                    })
            })
            .collect()
    }
}

impl PlotGraph {
    /// The modules where a conversation can open a store (see
    /// [`PlotGraph::store_openers`]), in order.
    #[must_use]
    pub fn store_modules(&self) -> Vec<String> {
        let mut out: Vec<String> = self
            .node_ids()
            .filter(|id| self.kind(*id) == NodeKind::Module)
            .filter_map(|id| self.name(id).strip_prefix("module:").map(str::to_owned))
            .filter(|m| !self.store_openers(m).is_empty())
            .collect();
        out.sort();
        out
    }
}

impl PlotGraph {
    /// The fewest conversation steps (lines and replies) from the reply
    /// `reply` to a line or reply that sets a journal entry `wanted` accepts
    /// (it is given the entry's node name, `journal:<tag>#<id>`, or
    /// `journal:<tag>` for an entry a script computes), on the node itself or
    /// through its action scripts, looking no further than `max` steps; the
    /// reply itself is step 0. Conditions on the links are not read: this is
    /// how near a quest state a reply may lead.
    #[must_use]
    pub fn reply_journal_depth(
        &self,
        reply: NodeId,
        max: u8,
        wanted: &dyn Fn(&str) -> bool,
    ) -> Option<u8> {
        let mut seen = BTreeSet::from([reply]);
        let mut frontier = vec![reply];
        for depth in 0..=max {
            let mut next = Vec::new();
            for &node in &frontier {
                for e in self.edges_from(node) {
                    let hit = match e.kind {
                        EdgeKind::SetsJournal => wanted(self.name(e.to)),
                        EdgeKind::RunsScript if e.label.starts_with("action") => {
                            self.script_sets_journal(e.to, 0, &mut BTreeSet::new(), wanted)
                        }
                        EdgeKind::Next => {
                            if seen.insert(e.to) {
                                next.push(e.to);
                            }
                            false
                        }
                        _ => false,
                    };
                    if hit {
                        return Some(depth);
                    }
                }
            }
            frontier = next;
        }
        None
    }

    /// The fewest conversation steps from the reply `reply` to a line or reply
    /// whose action scripts heal (see [`ReplyEffects::heals`]), looking no
    /// further than `max` steps; the reply itself is step 0. Conditions on
    /// the links are not read.
    #[must_use]
    pub fn reply_heal_depth(&self, reply: NodeId, max: u8) -> Option<u8> {
        self.reply_effect_depth(reply, max, |fx| fx.heals)
    }

    /// How many entries past `reply` a script that unlocks or opens a door or
    /// placeable runs (`0`: on the reply or the entry it leads to), following
    /// the conversation up to `max` entries deep; `None` when none does.
    #[must_use]
    pub fn reply_unlock_depth(&self, reply: NodeId, max: u8) -> Option<u8> {
        self.reply_effect_depth(reply, max, |fx| fx.unlocks)
    }

    /// How many entries past `reply` a script raises a companion's influence
    /// (and none lowers it there), as [`Self::reply_unlock_depth`] counts.
    #[must_use]
    pub fn reply_influence_depth(&self, reply: NodeId, max: u8) -> Option<u8> {
        self.reply_effect_depth(reply, max, |fx| fx.influence_up && !fx.influence_down)
    }

    /// The globals that choosing `reply` writes: the action scripts of the
    /// reply and of the entries it leads to (as [`Self::reply_effects`] reads
    /// them), followed through `ExecuteScript`; a written value is taken back
    /// to its global.
    #[must_use]
    pub fn reply_written_globals(&self, reply: NodeId) -> BTreeSet<NodeId> {
        let mut nodes = vec![reply];
        nodes.extend(
            self.edges_from(reply)
                .filter(|e| e.kind == EdgeKind::Next)
                .map(|e| e.to),
        );
        let mut out = BTreeSet::new();
        let mut seen = BTreeSet::new();
        for node in nodes {
            for e in self.edges_from(node) {
                if e.kind == EdgeKind::RunsScript && e.label.starts_with("action") {
                    self.script_globals(e.to, EdgeKind::WritesGlobal, 0, &mut seen, &mut out);
                }
            }
        }
        out
    }

    /// The globals read by conversation conditions (the conditions on which
    /// an opening line is chosen and those of the links between lines), over
    /// every conversation: a write to one of them may open a new line or a
    /// new reply at an object already talked to.
    #[must_use]
    pub fn condition_globals(&self) -> BTreeSet<NodeId> {
        let mut out = BTreeSet::new();
        let mut seen = BTreeSet::new();
        for node in self
            .node_ids()
            .filter(|n| matches!(self.kind(*n), NodeKind::Dialogue | NodeKind::DialogueNode))
        {
            for e in self.edges_from(node) {
                if e.kind == EdgeKind::RunsScript && e.label.starts_with("condition") {
                    self.script_globals(e.to, EdgeKind::ReadsGlobal, 0, &mut seen, &mut out);
                }
            }
        }
        out
    }

    /// The triggers of `module` that hurt (route-v56): a hook script of the
    /// trigger, or one it runs (up to three steps on), makes damage (a steam
    /// vent, a burning floor). In node order. Derived from the content only.
    #[must_use]
    pub fn hazard_triggers(&self, module: &str) -> BTreeSet<NodeId> {
        let prefix = format!("obj:{module}/");
        self.node_ids()
            .filter(|n| {
                self.kind(*n) == NodeKind::Object
                    && self.attr(*n, "kind") == Some("trigger")
                    && self.name(*n).starts_with(&prefix)
            })
            .filter(|n| {
                let mut seen = BTreeSet::new();
                let mut frontier = vec![*n];
                for _ in 0..4 {
                    let mut next = Vec::new();
                    for x in frontier {
                        for e in self.edges_from(x) {
                            if e.kind == EdgeKind::RunsScript
                                && !e.label.starts_with("condition")
                                && seen.insert(e.to)
                            {
                                if self.attr(e.to, "damages") == Some("true") {
                                    return true;
                                }
                                next.push(e.to);
                            }
                        }
                    }
                    frontier = next;
                }
                false
            })
            .collect()
    }

    /// The largest reach taken for a burst: a script that searches farther
    /// is scanning (for allies to heal, say), not exploding.
    pub const BURST_MAX_MM: u32 = 10_000;

    /// Creature templates (lowercase) that burst, with the reach in
    /// millimetres: a placed creature whose heartbeat, notice, death or
    /// user-defined script (or a script it runs, a few steps deep) makes a
    /// damage effect, searches a shape around it and destroys itself, all
    /// in one script (a floating mine that
    /// explodes when an enemy comes near or when it dies). The reach is the
    /// largest constant shape size those scripts search, at most
    /// [`Self::BURST_MAX_MM`]. Derived from the
    /// content only: no template is named here.
    #[must_use]
    pub fn bursting_templates(&self) -> BTreeMap<String, u32> {
        const HOOKS: &[&str] = &[
            "ScriptHeartbeat",
            "ScriptOnNotice",
            "ScriptDeath",
            "ScriptUserDefine",
        ];
        let mut verdict: BTreeMap<NodeId, Option<u32>> = BTreeMap::new();
        let mut out: BTreeMap<String, u32> = BTreeMap::new();
        for node in self.node_ids().filter(|n| {
            self.kind(*n) == NodeKind::Object && self.attr(*n, "kind") == Some("creature")
        }) {
            let Some(template) = self.attr(node, "template") else {
                continue;
            };
            let mut reach = 0u32;
            for e in self.edges_from(node) {
                if e.kind == EdgeKind::RunsScript && HOOKS.contains(&e.label.as_str()) {
                    let mut seen = BTreeSet::new();
                    if let Some(r) = self.script_bursts(e.to, 0, &mut seen, &mut verdict) {
                        reach = reach.max(r);
                    }
                }
            }
            if reach > 0 {
                let slot = out.entry(template.to_ascii_lowercase()).or_insert(0);
                *slot = (*slot).max(reach);
            }
        }
        out
    }

    /// The reach of a burst `script` makes, or one it runs (up to three
    /// steps on): the largest shape it searches when it also makes damage.
    fn script_bursts(
        &self,
        script: NodeId,
        depth: u8,
        seen: &mut BTreeSet<NodeId>,
        verdict: &mut BTreeMap<NodeId, Option<u32>>,
    ) -> Option<u32> {
        if let Some(v) = verdict.get(&script) {
            return *v;
        }
        if depth > 3 || !seen.insert(script) {
            return None;
        }
        let own = (self.attr(script, "damages") == Some("true")
            && self.attr(script, "destroys_self") == Some("true"))
        .then(|| {
            self.attr(script, "shape_mm")
                .and_then(|v| v.parse::<u32>().ok())
        })
        .flatten()
        .filter(|mm| *mm > 0 && *mm <= Self::BURST_MAX_MM);
        let mut best = own;
        let next: Vec<NodeId> = self
            .edges_from(script)
            .filter(|e| e.kind == EdgeKind::RunsScript && e.label == "execute")
            .map(|e| e.to)
            .collect();
        for n in next {
            if let Some(r) = self.script_bursts(n, depth + 1, seen, verdict) {
                best = Some(best.map_or(r, |b| b.max(r)));
            }
        }
        verdict.insert(script, best);
        best
    }

    /// The globals `script` (and what it runs) reads or writes, by `kind`.
    fn script_globals(
        &self,
        script: NodeId,
        kind: EdgeKind,
        depth: u8,
        seen: &mut BTreeSet<(NodeId, EdgeKind)>,
        out: &mut BTreeSet<NodeId>,
    ) {
        if depth > 4 || !seen.insert((script, kind)) {
            return;
        }
        for e in self.edges_from(script) {
            if e.kind == kind {
                let global = self
                    .edges_from(e.to)
                    .find(|v| v.kind == EdgeKind::ValueOf)
                    .map_or(e.to, |v| v.to);
                out.insert(global);
            } else if e.kind == EdgeKind::RunsScript && e.label == "execute" {
                self.script_globals(e.to, kind, depth + 1, seen, out);
            }
        }
    }

    fn reply_effect_depth(
        &self,
        reply: NodeId,
        max: u8,
        wanted: impl Fn(&ReplyEffects) -> bool,
    ) -> Option<u8> {
        let mut seen = BTreeSet::from([reply]);
        let mut frontier = vec![reply];
        for depth in 0..=max {
            let mut next = Vec::new();
            for &node in &frontier {
                for e in self.edges_from(node) {
                    match e.kind {
                        EdgeKind::RunsScript if e.label.starts_with("action") => {
                            let mut fx = ReplyEffects::default();
                            self.script_effects(e.to, 0, &mut BTreeSet::new(), &mut fx);
                            if wanted(&fx) {
                                return Some(depth);
                            }
                        }
                        EdgeKind::Next if seen.insert(e.to) => next.push(e.to),
                        _ => {}
                    }
                }
            }
            frontier = next;
        }
        None
    }

    /// Whether a script, or one it runs with `ExecuteScript`, sets a journal
    /// entry `wanted` accepts.
    fn script_sets_journal(
        &self,
        script: NodeId,
        depth: u8,
        seen: &mut BTreeSet<NodeId>,
        wanted: &dyn Fn(&str) -> bool,
    ) -> bool {
        if depth > 4 || !seen.insert(script) {
            return false;
        }
        self.edges_from(script).any(|e| match e.kind {
            EdgeKind::SetsJournal => wanted(self.name(e.to)),
            EdgeKind::RunsScript if e.label == "execute" => {
                self.script_sets_journal(e.to, depth + 1, seen, wanted)
            }
            _ => false,
        })
    }

    /// Whether the conversation link from `from` (an entry) to `to` (a
    /// reply) carries a condition script: the reply is offered only when the
    /// game checked something (an item held, a skill, a plot state) and found
    /// it so. Content-generic; nothing is read from the script itself.
    #[must_use]
    pub fn link_is_conditional(&self, from: NodeId, to: NodeId) -> bool {
        self.edges_from(from)
            .any(|e| e.kind == EdgeKind::Next && e.to == to && e.label.starts_with("if "))
    }

    /// The globals the condition of the link from `from` to `to` reads
    /// (route-v55): empty for a link with no condition. The link's label names
    /// its condition script; the node's condition edges to that script give
    /// the globals it (and what it runs by `ExecuteScript`) reads.
    #[must_use]
    pub fn link_condition_globals(&self, from: NodeId, to: NodeId) -> BTreeSet<NodeId> {
        let mut out = BTreeSet::new();
        let Some(script) = self
            .edges_from(from)
            .find(|e| e.kind == EdgeKind::Next && e.to == to)
            .and_then(|e| {
                e.label
                    .strip_prefix("if ")
                    .or_else(|| e.label.strip_prefix("start if "))
            })
        else {
            return out;
        };
        let prefix = format!("script:{}@", script.to_ascii_lowercase());
        let bare = format!("script:{}", script.to_ascii_lowercase());
        let mut seen = BTreeSet::new();
        for e in self.edges_from(from) {
            let name = self.name(e.to);
            if e.kind == EdgeKind::RunsScript
                && e.label.starts_with("condition")
                && (name.starts_with(&prefix) || name == bare)
            {
                self.script_globals(e.to, EdgeKind::ReadsGlobal, 0, &mut seen, &mut out);
            }
        }
        self.with_param_reads(from, to, out)
    }

    /// (KotOR II, route-v65) `globals` with the reads the link from `from`
    /// to `to` makes through the parameters the conversation hands its
    /// condition: a resolved read stands in for the script's own read of the
    /// same global, which names no value or no global at all.
    fn with_param_reads(
        &self,
        from: NodeId,
        to: NodeId,
        mut globals: BTreeSet<NodeId>,
    ) -> BTreeSet<NodeId> {
        let label = format!("{LINK_READ_PREFIX}{}", self.name(to));
        let resolved: BTreeSet<NodeId> = self
            .edges_from(from)
            .filter(|e| e.kind == EdgeKind::ReadsGlobal && e.label == label)
            .map(|e| e.to)
            .collect();
        for &r in &resolved {
            let global = self.global_of(r);
            globals.retain(|g| *g != global);
        }
        globals.extend(resolved);
        globals
    }

    /// (route-v160) The skill (row of `skills.2da`) the conversation of a
    /// placed object checks most often, the lowest row on a tie; `None` when
    /// it has no conversation or checks none.
    #[must_use]
    pub fn conversation_skill(&self, object: NodeId) -> Option<i32> {
        let mut stack: Vec<NodeId> = self
            .edges_from(object)
            .filter(|e| e.kind == EdgeKind::StartsDialogue)
            .map(|e| e.to)
            .collect();
        let mut seen = BTreeSet::new();
        let mut checks: BTreeMap<i32, usize> = BTreeMap::new();
        while let Some(n) = stack.pop() {
            if !seen.insert(n) {
                continue;
            }
            for to in self.next_nodes(n) {
                for skill in self.link_condition_skills(n, to) {
                    *checks.entry(skill).or_default() += 1;
                }
                stack.push(to);
            }
        }
        checks
            .into_iter()
            .max_by_key(|(skill, times)| (*times, std::cmp::Reverse(*skill)))
            .map(|(skill, _)| skill)
    }

    /// (route-v65) The skills (rows of `skills.2da`) the condition of the
    /// link from `from` to `to` checks: the line is offered to a speaker
    /// with them.
    #[must_use]
    pub fn link_condition_skills(&self, from: NodeId, to: NodeId) -> BTreeSet<i32> {
        let mut out = BTreeSet::new();
        let Some(script) = self
            .edges_from(from)
            .find(|e| e.kind == EdgeKind::Next && e.to == to)
            .and_then(|e| {
                e.label
                    .strip_prefix("if ")
                    .or_else(|| e.label.strip_prefix("start if "))
            })
        else {
            return out;
        };
        let prefix = format!("script:{}@", script.to_ascii_lowercase());
        let bare = format!("script:{}", script.to_ascii_lowercase());
        let mut frontier: Vec<NodeId> = self
            .edges_from(from)
            .filter(|e| {
                let name = self.name(e.to);
                e.kind == EdgeKind::RunsScript
                    && e.label.starts_with("condition")
                    && (name.starts_with(&prefix) || name == bare)
            })
            .map(|e| e.to)
            .collect();
        let mut seen = BTreeSet::new();
        while let Some(s) = frontier.pop() {
            if !seen.insert(s) {
                continue;
            }
            for v in self.attr(s, "reads_skills").unwrap_or("").split(',') {
                if let Ok(v) = v.parse() {
                    out.insert(v);
                }
            }
            frontier.extend(
                self.edges_from(s)
                    .filter(|e| e.kind == EdgeKind::RunsScript && e.label == "execute")
                    .map(|e| e.to),
            );
        }
        out
    }

    /// The global a value node belongs to (itself for a global node).
    #[must_use]
    pub fn global_of(&self, n: NodeId) -> NodeId {
        self.edges_from(n)
            .find(|e| e.kind == EdgeKind::ValueOf)
            .map_or(n, |e| e.to)
    }

    /// The nodes a conversation node links on to (`Next` edges), in edge
    /// order (route-v61).
    #[must_use]
    pub fn next_nodes(&self, from: NodeId) -> Vec<NodeId> {
        self.edges_from(from)
            .filter(|e| e.kind == EdgeKind::Next)
            .map(|e| e.to)
            .collect()
    }

    /// (KotOR II) Whether this conversation node is a step of a code lock: its
    /// action script sets a local a lock check of the same conversation
    /// reads, or its own onward link is that check (see the graph builder).
    #[must_use]
    pub fn node_sets_checked_local(&self, node: NodeId) -> bool {
        self.attr(node, "sets_checked_local") == Some("true")
    }

    /// (KotOR II) How many links on from `reply` the nearest step of a code
    /// lock lies (0: the reply is one), within `max`.
    #[must_use]
    pub fn reply_lock_depth(&self, reply: NodeId, max: u8) -> Option<u8> {
        let mut seen = BTreeSet::from([reply]);
        let mut frontier = vec![reply];
        for depth in 0..=max {
            if frontier.iter().any(|n| self.node_sets_checked_local(*n)) {
                return Some(depth);
            }
            let mut next = Vec::new();
            for &node in &frontier {
                for e in self.edges_from(node) {
                    if e.kind == EdgeKind::Next && seen.insert(e.to) {
                        next.push(e.to);
                    }
                }
            }
            frontier = next;
        }
        None
    }

    /// Whether a conversation ends with this reply: no entry follows it.
    #[must_use]
    pub fn reply_ends_talk(&self, reply: NodeId) -> bool {
        !self.edges_from(reply).any(|e| e.kind == EdgeKind::Next)
    }
}

/// What [`PlotGraph::condition_chain`] found (route-v62).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ConditionChain {
    /// Placed objects (no triggers) of the modules asked for whose use or
    /// talk sets going a script that writes a global of the chain.
    pub sites: BTreeSet<NodeId>,
    /// The globals of the chain: the seeds and the globals that guard the
    /// writers of a global already in it.
    pub globals: BTreeSet<NodeId>,
}

/// How many levels [`PlotGraph::condition_chain`] follows back from its seeds.
pub const CHAIN_LEVELS: usize = 3;

/// A script or conversation that more objects or scripts than this start is a
/// shared one (a creature's default event script, a party member's talk):
/// [`PlotGraph::condition_chain`] does not follow it back to them all.
pub const CHAIN_FAN_IN: usize = 4;

impl PlotGraph {
    /// Back-chains from globals a withheld conversation line checks
    /// (route-v62): the scripts that write one of `seeds` are followed back,
    /// through the conversation lines that run them, the conversations those
    /// lines belong to and the scripts or objects that start them, to the
    /// placed objects of `modules` where it all begins. What guards a step on
    /// the way (a link's condition, a conversation's opening conditions, a
    /// global a script on the way reads) is a global the chain wants written
    /// too, and its writers are followed back the same way, up to
    /// [`CHAIN_LEVELS`] levels. A shared script or conversation (see
    /// [`CHAIN_FAN_IN`]) is not followed back. Content-generic: nothing is
    /// read but edges.
    #[must_use]
    pub fn condition_chain(&self, seeds: &BTreeSet<NodeId>, modules: &[&str]) -> ConditionChain {
        let mut back: BTreeMap<NodeId, Vec<&Edge>> = BTreeMap::new();
        for e in &self.edges {
            back.entry(e.to).or_default().push(e);
        }
        let prefixes: Vec<String> = modules.iter().map(|m| format!("obj:{m}/")).collect();
        let mut chain = ConditionChain {
            sites: BTreeSet::new(),
            globals: seeds.clone(),
        };
        let mut wanted = seeds.clone();
        for _ in 0..CHAIN_LEVELS {
            if wanted.is_empty() {
                break;
            }
            // The scripts that write a wanted global or one of its values.
            let mut writers: BTreeSet<NodeId> = BTreeSet::new();
            for g in &wanted {
                let mut targets = vec![*g];
                targets.extend(
                    back.get(g)
                        .into_iter()
                        .flatten()
                        .filter(|e| e.kind == EdgeKind::ValueOf)
                        .map(|e| e.from),
                );
                for t in targets {
                    writers.extend(
                        back.get(&t)
                            .into_iter()
                            .flatten()
                            .filter(|e| e.kind == EdgeKind::WritesGlobal)
                            .map(|e| e.from),
                    );
                }
                // (route-v65) One value wanted (a read resolved through a
                // conversation's parameters): a write of no known value may
                // give it too.
                let global = self.global_of(*g);
                if global != *g {
                    writers.extend(
                        back.get(&global)
                            .into_iter()
                            .flatten()
                            .filter(|e| e.kind == EdgeKind::WritesGlobal)
                            .map(|e| e.from),
                    );
                }
            }
            let mut guards = BTreeSet::new();
            let mut scripts_seen = BTreeSet::new();
            let mut seen: BTreeSet<NodeId> = writers.clone();
            let mut frontier: Vec<NodeId> = writers.into_iter().collect();
            for _ in 0..OPENER_DEPTH {
                let mut next = Vec::new();
                for n in frontier {
                    if self.kind(n) == NodeKind::Script {
                        // A global the script itself reads guards what it does.
                        self.script_globals(
                            n,
                            EdgeKind::ReadsGlobal,
                            0,
                            &mut scripts_seen,
                            &mut guards,
                        );
                    }
                    let shared = matches!(self.kind(n), NodeKind::Script | NodeKind::Dialogue)
                        && back
                            .get(&n)
                            .into_iter()
                            .flatten()
                            .filter(|e| {
                                (e.kind == EdgeKind::RunsScript
                                    && !e.label.starts_with("condition"))
                                    || e.kind == EdgeKind::StartsDialogue
                            })
                            .count()
                            > CHAIN_FAN_IN;
                    if shared {
                        continue;
                    }
                    for e in back.get(&n).into_iter().flatten() {
                        let from = e.from;
                        let step = match e.kind {
                            EdgeKind::RunsScript => !e.label.starts_with("condition"),
                            EdgeKind::StartsDialogue => true,
                            EdgeKind::Next => {
                                if e.label.starts_with("if ") || e.label.starts_with("start if ") {
                                    guards.extend(self.link_condition_globals(from, n));
                                } else if e.label == "start" {
                                    // Which opening condition belongs to which
                                    // opening line is not kept: all count.
                                    for c in self.edges_from(from) {
                                        if c.kind == EdgeKind::RunsScript
                                            && c.label.starts_with("condition start")
                                        {
                                            self.script_globals(
                                                c.to,
                                                EdgeKind::ReadsGlobal,
                                                0,
                                                &mut scripts_seen,
                                                &mut guards,
                                            );
                                        }
                                    }
                                }
                                true
                            }
                            _ => false,
                        };
                        if !step || !seen.insert(from) {
                            continue;
                        }
                        if self.kind(from) == NodeKind::Object {
                            if self.attr(from, "kind") != Some("trigger")
                                && prefixes
                                    .iter()
                                    .any(|p| self.name(from).starts_with(p.as_str()))
                            {
                                chain.sites.insert(from);
                            }
                            continue;
                        }
                        next.push(from);
                    }
                }
                if next.is_empty() {
                    break;
                }
                frontier = next;
            }
            wanted = guards
                .into_iter()
                .filter(|g| chain.globals.insert(*g))
                .collect();
        }
        chain
    }

    /// How many conversation steps past `reply` (0: the reply or the line it
    /// leads to) an action script writes one of `globals`, within `max`
    /// (route-v62); `None` when none does.
    #[must_use]
    pub fn reply_global_write_depth(
        &self,
        reply: NodeId,
        max: u8,
        globals: &BTreeSet<NodeId>,
    ) -> Option<u8> {
        if globals.is_empty() {
            return None;
        }
        // A script's own write is known by its global only.
        let wanted: BTreeSet<NodeId> = globals.iter().map(|g| self.global_of(*g)).collect();
        let mut seen = BTreeSet::from([reply]);
        let mut frontier = vec![reply];
        for depth in 0..=max {
            let mut next = Vec::new();
            for &node in &frontier {
                for e in self.edges_from(node) {
                    match e.kind {
                        EdgeKind::RunsScript if e.label.starts_with("action") => {
                            let mut out = BTreeSet::new();
                            self.script_globals(
                                e.to,
                                EdgeKind::WritesGlobal,
                                0,
                                &mut BTreeSet::new(),
                                &mut out,
                            );
                            if out.iter().any(|g| wanted.contains(g)) {
                                return Some(depth);
                            }
                        }
                        // (route-v65) A write through the conversation's
                        // parameters names its value.
                        EdgeKind::WritesGlobal
                            if e.label == PARAM_WRITE_LABEL
                                && (globals.contains(&e.to)
                                    || globals.contains(&self.global_of(e.to))) =>
                        {
                            return Some(depth);
                        }
                        EdgeKind::Next if seen.insert(e.to) => next.push(e.to),
                        _ => {}
                    }
                }
            }
            frontier = next;
        }
        None
    }
}
