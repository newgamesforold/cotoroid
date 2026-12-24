// SPDX-License-Identifier: GPL-3.0-or-later

//! Static effects of compiled scripts: which engine routines of interest a
//! script calls and, where the instruction stream makes them constant, with
//! which arguments.
//!
//! The analysis is a small abstract interpreter over the decoded NCS. It
//! tracks a model of the stack (one value per 4-byte cell) through each
//! subroutine with the existing flow analysis (`Ncs::basic_blocks`,
//! `Ncs::subroutines`):
//!
//! * the stack depth is exact in every subroutine (a first pass computes the
//!   net effect of each callee), so a `CPTOPSP` copy of a local variable finds
//!   the cell that was written to it;
//! * values flow along forward edges and are intersected where paths join;
//!   a loop header starts from "unknown";
//! * the block that a `STORE_STATE` stores (`DelayCommand`, `AssignCommand`,
//!   `ActionDoCommand`) starts from the stack at the `STORE_STATE`;
//! * an argument that is a parameter of the subroutine is resolved across the
//!   call sites of that subroutine (a constant *set* when callers differ).
//!
//! Routines are found **by name** through the [`ActionRegistry`] of the
//! profile (ADR-0009): no routine id appears in this file. Arguments that are
//! not constants are recorded with a reason and counted; nothing is guessed.
//!
//! Everything is deterministic: `Vec`, `BTreeMap`, `BTreeSet` only.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use cotoroid_formats::ncs::{BasicBlock, Instruction, Ncs, Opcode, Operands};
use cotoroid_ncs::{ActionRegistry, ConstValue, DefaultValue, NssType};

/// How many cells below a `JSR` are kept for resolving parameters.
const CALL_WINDOW: usize = 24;
/// Longest chain of call sites followed when resolving a parameter.
const MAX_RESOLVE_DEPTH: usize = 8;
/// Most alternatives a constant set may hold.
const MAX_ALTERNATIVES: usize = 32;
/// Most blocks a subroutine analysis visits before giving up.
const MAX_BLOCKS: usize = 200_000;

// ---------------------------------------------------------------------------
// Values
// ---------------------------------------------------------------------------

/// A constant argument value.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Const {
    /// An `int` (`CONSTI`).
    Int(i32),
    /// A `float`, as its IEEE bit pattern.
    Float(u32),
    /// A `string` (lossy UTF-8 of the raw bytes).
    Str(String),
    /// An `object`: `0` is the caller, `1` and `-1` and `0x7F000000` are
    /// "invalid" (see `specs/ncs-vm.md`), other numbers are literal ids.
    Object(i32),
    /// The object found by tag (`GetObjectByTag` and kin with a constant
    /// tag).
    ObjectTag(String),
    /// The module object (`GetModule`).
    Module,
    /// (KotOR II) The integer a conversation hands the script as its
    /// parameter `n` (`GetScriptParameter(n)` with a constant `n`).
    ScriptParam(i32),
    /// (KotOR II) The string a conversation hands the script
    /// (`GetScriptStringParameter`).
    ScriptStringParam,
}

impl Const {
    /// The string, if this is one.
    #[must_use]
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::Str(s) => Some(s),
            _ => None,
        }
    }

    /// The float, if this is one.
    #[must_use]
    pub fn as_float(&self) -> Option<f32> {
        match self {
            Self::Float(b) => Some(f32::from_bits(*b)),
            _ => None,
        }
    }

    /// The integer, if this is one.
    #[must_use]
    pub fn as_int(&self) -> Option<i32> {
        match self {
            Self::Int(v) => Some(*v),
            _ => None,
        }
    }

    /// A short rendering for evidence lines and JSON.
    #[must_use]
    pub fn describe(&self) -> String {
        match self {
            Self::Int(v) => v.to_string(),
            Self::Float(b) => format!("{}", f32::from_bits(*b)),
            Self::Str(s) => format!("\"{s}\""),
            Self::Object(0) => "self".to_owned(),
            Self::Object(v) => format!("object({v})"),
            Self::ObjectTag(t) => format!("tag(\"{t}\")"),
            Self::Module => "module".to_owned(),
            Self::ScriptParam(n) => format!("param({n})"),
            Self::ScriptStringParam => "param(string)".to_owned(),
        }
    }
}

/// Why an argument is not a constant.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DynReason {
    /// The value came from outside the analysed window: a loop, a join of
    /// different values, an unmodelled instruction.
    Unresolved,
    /// The result of arithmetic on non-constants.
    Computed,
    /// The result of an engine call (for example `GetTag(oPC)`).
    EngineCall,
    /// A global variable of the script (`CPTOPBP`).
    GlobalVariable,
    /// A parameter of a subroutine that no call site binds to a constant.
    Parameter,
}

impl DynReason {
    /// Short name for reports.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Unresolved => "unresolved",
            Self::Computed => "computed",
            Self::EngineCall => "engine-call",
            Self::GlobalVariable => "script-global",
            Self::Parameter => "parameter",
        }
    }
}

/// The recovered value of one argument.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ArgValue {
    /// Exactly one constant on every path.
    Const(Const),
    /// A small set of constants (a subroutine called with different
    /// constants, or a join of constant assignments). At least two entries,
    /// sorted.
    OneOf(Vec<Const>),
    /// Some paths give the listed constants, others are not constant.
    Partial(Vec<Const>, DynReason),
    /// Not a constant.
    Dynamic(DynReason),
}

impl ArgValue {
    /// True for [`ArgValue::Const`].
    #[must_use]
    pub fn is_single(&self) -> bool {
        matches!(self, Self::Const(_))
    }

    /// True when every possible value is known (single or set).
    #[must_use]
    pub fn is_fully_known(&self) -> bool {
        matches!(self, Self::Const(_) | Self::OneOf(_))
    }

    /// The known constants (empty for [`ArgValue::Dynamic`]).
    #[must_use]
    pub fn constants(&self) -> &[Const] {
        match self {
            Self::Const(c) => std::slice::from_ref(c),
            Self::OneOf(v) | Self::Partial(v, _) => v,
            Self::Dynamic(_) => &[],
        }
    }

    /// The reason this value is not fully known.
    #[must_use]
    pub fn dynamic_reason(&self) -> Option<DynReason> {
        match self {
            Self::Partial(_, r) | Self::Dynamic(r) => Some(*r),
            _ => None,
        }
    }

    /// A short rendering for evidence lines and JSON.
    #[must_use]
    pub fn describe(&self) -> String {
        match self {
            Self::Const(c) => c.describe(),
            Self::OneOf(v) => format!(
                "one of [{}]",
                v.iter().map(Const::describe).collect::<Vec<_>>().join(", ")
            ),
            Self::Partial(v, r) => format!(
                "partly [{}] + {}",
                v.iter().map(Const::describe).collect::<Vec<_>>().join(", "),
                r.name()
            ),
            Self::Dynamic(r) => format!("dynamic ({})", r.name()),
        }
    }
}

// ---------------------------------------------------------------------------
// Routines of interest
// ---------------------------------------------------------------------------

/// What a routine of interest does to the plot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum EffectKind {
    /// Reads a global variable (`GetGlobalNumber`, ...).
    GlobalRead,
    /// Writes a global variable (`SetGlobalNumber`, ...).
    GlobalWrite,
    /// `AddJournalQuestEntry`.
    JournalAdd,
    /// `RemoveJournalQuestEntry`.
    JournalRemove,
    /// `GetJournalEntry`.
    JournalGet,
    /// `StartNewModule`.
    StartModule,
    /// `ExecuteScript`.
    ExecuteScript,
    /// `CreateObject`.
    CreateObject,
    /// `GivePlotXP`.
    GivePlotXp,
    /// `GetLocalNumber`, `GetLocalBoolean`.
    LocalRead,
    /// `SetLocalNumber`, `SetLocalBoolean`.
    LocalWrite,
    /// `ActionStartConversation`, `BeginConversation`.
    StartDialogue,
    /// `GetItemPossessedBy`: the script asks whether a creature holds the
    /// item with a tag.
    ItemHeld,
    /// `GetItemInSlot`: the script reads what a creature wears in a slot.
    ItemInSlot,
    /// `OpenStore`: the script opens a store for the party (a conversation
    /// reply that runs it ends at a shop window).
    OpenStore,
    /// `ChangeToStandardFaction`: the script changes who a creature stands
    /// with (a conversation reply that runs it can turn creatures hostile).
    ChangeFaction,
    /// `ShowGalaxyMap`: the script opens the galaxy map (an object that runs it
    /// is a console).
    OpensGalaxyMap,
    /// `ShowUpgradeScreen`: the script opens the upgrade screen (an object that
    /// runs it is a workbench).
    OpensUpgradeScreen,
    /// `ActionAttack`: the script orders a creature to attack (a conversation
    /// reply that runs it ends in a fight).
    Attack,
    /// `EffectHeal`: the script makes a healing effect (a conversation reply
    /// that runs it heals someone, usually the party).
    Heal,
    /// `SetLocked` with a constant `FALSE`, `ActionUnlockObject` or
    /// `ActionOpenDoor`: the script unlocks or opens something (a computer
    /// reply that runs it opens a way on).
    Unlock,
    /// `EffectDamage`: the script makes a damage effect (with
    /// [`EffectKind::ShapeSearch`], an object that runs it may burst).
    Damage,
    /// `GetFirstObjectInShape`: the script looks for objects in a shape; the
    /// size argument is kept (a burst's reach).
    ShapeSearch,
    /// `DestroyObject`: the script destroys an object (with the caller as
    /// a constant first argument, itself).
    Destroy,
    /// `GetHasSkill` or `GetSkillRank`: the script checks a skill (a
    /// conversation line behind it is offered to a speaker who has it).
    SkillRead,
    /// `ModifyInfluence` (KotOR II): the script changes what a companion
    /// thinks of the player; the amount is kept for its sign.
    Influence,
    /// `AdjustAlignment`: the script moves the alignment; the side is kept.
    Alignment,
}

impl EffectKind {
    /// Short name for reports.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::GlobalRead => "global-read",
            Self::GlobalWrite => "global-write",
            Self::JournalAdd => "journal-add",
            Self::JournalRemove => "journal-remove",
            Self::JournalGet => "journal-get",
            Self::StartModule => "start-module",
            Self::ExecuteScript => "execute-script",
            Self::CreateObject => "create-object",
            Self::GivePlotXp => "give-plot-xp",
            Self::LocalRead => "local-read",
            Self::LocalWrite => "local-write",
            Self::StartDialogue => "start-dialogue",
            Self::ItemHeld => "item-held",
            Self::ItemInSlot => "item-in-slot",
            Self::Attack => "attack",
            Self::OpenStore => "open-store",
            Self::ChangeFaction => "change-faction",
            Self::OpensGalaxyMap => "opens-galaxy-map",
            Self::OpensUpgradeScreen => "opens-upgrade-screen",
            Self::Heal => "heal",
            Self::Unlock => "unlock",
            Self::Damage => "damage",
            Self::ShapeSearch => "shape-search",
            Self::Destroy => "destroy",
            Self::SkillRead => "skill-read",
            Self::Influence => "influence",
            Self::Alignment => "alignment",
        }
    }

    /// How many of the leading arguments decide what the call refers to (the
    /// rest are values written or annotations).
    #[must_use]
    pub fn key_args(self) -> usize {
        match self {
            Self::JournalAdd | Self::LocalRead | Self::LocalWrite => 2,
            _ => 1,
        }
    }
}

/// `(routine name, kind, argument slots that matter)`. Names are the
/// documented NWScript API; ids come from the registry at run time.
const EFFECT_ROUTINES: &[(&str, EffectKind, &[usize])] = &[
    ("GetGlobalNumber", EffectKind::GlobalRead, &[0]),
    ("GetGlobalBoolean", EffectKind::GlobalRead, &[0]),
    ("GetGlobalString", EffectKind::GlobalRead, &[0]),
    ("SetGlobalNumber", EffectKind::GlobalWrite, &[0, 1]),
    ("SetGlobalBoolean", EffectKind::GlobalWrite, &[0, 1]),
    ("SetGlobalString", EffectKind::GlobalWrite, &[0, 1]),
    ("AddJournalQuestEntry", EffectKind::JournalAdd, &[0, 1]),
    ("RemoveJournalQuestEntry", EffectKind::JournalRemove, &[0]),
    ("GetJournalEntry", EffectKind::JournalGet, &[0]),
    ("StartNewModule", EffectKind::StartModule, &[0, 1]),
    ("ExecuteScript", EffectKind::ExecuteScript, &[0]),
    ("GetHasSkill", EffectKind::SkillRead, &[0]),
    ("GetSkillRank", EffectKind::SkillRead, &[0]),
    ("ModifyInfluence", EffectKind::Influence, &[0, 1]),
    ("AdjustAlignment", EffectKind::Alignment, &[1]),
    ("CreateObject", EffectKind::CreateObject, &[1]),
    ("AddAvailableNPCByTemplate", EffectKind::CreateObject, &[1]),
    ("GivePlotXP", EffectKind::GivePlotXp, &[0]),
    ("GetLocalNumber", EffectKind::LocalRead, &[0, 1]),
    ("GetLocalBoolean", EffectKind::LocalRead, &[0, 1]),
    ("SetLocalNumber", EffectKind::LocalWrite, &[0, 1, 2]),
    ("SetLocalBoolean", EffectKind::LocalWrite, &[0, 1, 2]),
    ("ActionStartConversation", EffectKind::StartDialogue, &[1]),
    ("BeginConversation", EffectKind::StartDialogue, &[0]),
    ("GetItemPossessedBy", EffectKind::ItemHeld, &[1]),
    ("GetItemInSlot", EffectKind::ItemInSlot, &[0]),
    ("ActionAttack", EffectKind::Attack, &[0]),
    ("OpenStore", EffectKind::OpenStore, &[0]),
    (
        "ChangeToStandardFaction",
        EffectKind::ChangeFaction,
        &[0, 1],
    ),
    ("ShowGalaxyMap", EffectKind::OpensGalaxyMap, &[0]),
    ("ShowUpgradeScreen", EffectKind::OpensUpgradeScreen, &[]),
    ("EffectHeal", EffectKind::Heal, &[0]),
    ("SetLocked", EffectKind::Unlock, &[0, 1]),
    ("ActionUnlockObject", EffectKind::Unlock, &[0]),
    ("ActionOpenDoor", EffectKind::Unlock, &[0]),
    ("EffectDamage", EffectKind::Damage, &[0]),
    ("GetFirstObjectInShape", EffectKind::ShapeSearch, &[1]),
    ("DestroyObject", EffectKind::Destroy, &[0]),
    // The screen runs its first argument, the exit script, when it closes.
    ("ShowPartySelectionGUI", EffectKind::ExecuteScript, &[0]),
];

/// Routines that return an object found by a constant tag.
const OBJECT_BY_TAG: &[&str] = &[
    "GetObjectByTag",
    "GetWaypointByTag",
    "GetNearestObjectByTag",
];
/// The routine that returns the module object.
const MODULE_OBJECT: &str = "GetModule";
/// The routine that returns a conversation's integer parameter (KotOR II).
const SCRIPT_PARAMETER: &str = "GetScriptParameter";
/// The routine that returns a conversation's string parameter (KotOR II).
const SCRIPT_STRING_PARAMETER: &str = "GetScriptStringParameter";

#[derive(Debug, Clone)]
struct EffectSpec {
    kind: EffectKind,
    name: &'static str,
    slots: &'static [usize],
}

/// The routines of interest of one registry, found by name.
#[derive(Debug, Clone, Default)]
pub struct EffectTable {
    effects: BTreeMap<u16, EffectSpec>,
    by_tag: BTreeSet<u16>,
    get_tag: Option<u16>,
    module_object: Option<u16>,
    script_parameter: Option<u16>,
    script_string_parameter: Option<u16>,
    /// Names of routines of interest that the registry does not declare.
    pub missing: Vec<&'static str>,
}

impl EffectTable {
    /// Look the routines of interest up by name in `registry`.
    #[must_use]
    pub fn from_registry(registry: &ActionRegistry) -> Self {
        let mut t = Self::default();
        for (name, kind, slots) in EFFECT_ROUTINES {
            match registry.routine_by_name(name) {
                Some(r) => {
                    t.effects.insert(
                        r.id,
                        EffectSpec {
                            kind: *kind,
                            name,
                            slots,
                        },
                    );
                }
                None => t.missing.push(name),
            }
        }
        for name in OBJECT_BY_TAG {
            if let Some(r) = registry.routine_by_name(name) {
                t.by_tag.insert(r.id);
            }
        }
        t.get_tag = registry.routine_by_name("GetTag").map(|r| r.id);
        t.module_object = registry.routine_by_name(MODULE_OBJECT).map(|r| r.id);
        t.script_parameter = registry.routine_by_name(SCRIPT_PARAMETER).map(|r| r.id);
        t.script_string_parameter = registry
            .routine_by_name(SCRIPT_STRING_PARAMETER)
            .map(|r| r.id);
        t
    }

    /// The argument slots (parameter indexes) recorded for routine `id`, in
    /// the order of [`Effect::args`].
    #[must_use]
    pub fn slots(&self, id: u16) -> Option<&'static [usize]> {
        self.effects.get(&id).map(|s| s.slots)
    }

    /// Number of routines of interest found.
    #[must_use]
    pub fn found(&self) -> usize {
        self.effects.len()
    }

    /// The kind of routine `id`, if it is one of interest.
    #[must_use]
    pub fn kind_of(&self, id: u16) -> Option<EffectKind> {
        self.effects.get(&id).map(|s| s.kind)
    }
}

// ---------------------------------------------------------------------------
// Results
// ---------------------------------------------------------------------------

/// A comparison applied to the result of a global read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Cmp {
    /// `==`.
    Eq,
    /// `!=`.
    Ne,
    /// `>=`.
    Ge,
    /// `>`.
    Gt,
    /// `<`.
    Lt,
    /// `<=`.
    Le,
}

impl Cmp {
    /// The operator as written.
    #[must_use]
    pub fn symbol(self) -> &'static str {
        match self {
            Self::Eq => "==",
            Self::Ne => "!=",
            Self::Ge => ">=",
            Self::Gt => ">",
            Self::Lt => "<",
            Self::Le => "<=",
        }
    }

    /// The same comparison with its operands swapped.
    fn flipped(self) -> Self {
        match self {
            Self::Eq | Self::Ne => self,
            Self::Ge => Self::Le,
            Self::Gt => Self::Lt,
            Self::Lt => Self::Gt,
            Self::Le => Self::Ge,
        }
    }
}

/// (KotOR II) Parameter `n` of a conversation's script -> the values it may
/// have.
pub type ParamIs = BTreeMap<i32, BTreeSet<i32>>;

/// One call of a routine of interest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Effect {
    /// Offset of the `ACTION` instruction.
    pub offset: u32,
    /// What it does.
    pub kind: EffectKind,
    /// The routine's name.
    pub routine: &'static str,
    /// The recovered values of the arguments that matter, in slot order
    /// (see [`EffectKind`] and the table in this module).
    pub args: Vec<ArgValue>,
    /// For a global read: comparisons of the result with a constant that
    /// follow directly.
    pub compares: Vec<(Cmp, i32)>,
    /// (KotOR II) For a global read: comparisons of the result with a
    /// conversation's integer parameter `n` (`GetScriptParameter(n)`) that
    /// follow directly, as `(comparison, n)`.
    pub param_compares: Vec<(Cmp, i32)>,
    /// For an item read ([`EffectKind::ItemInSlot`]): the strings the tag of
    /// the item read is compared with (`GetTag(GetItemInSlot(..)) == "tag"`),
    /// lowercased and sorted.
    pub tags: Vec<String>,
    /// (KotOR II) What the conversation's integer parameters must be for the
    /// call to run: parameter `n` is one of the values, for every entry.
    /// Empty when the call does not hang on a parameter (or the analysis
    /// cannot tell).
    pub param_is: ParamIs,
}

impl Effect {
    /// True if every argument that matters is exactly one constant.
    #[must_use]
    pub fn fully_constant(&self) -> bool {
        self.args.iter().all(ArgValue::is_single)
    }

    /// True if every argument that matters is a constant or a constant set.
    #[must_use]
    pub fn fully_known(&self) -> bool {
        self.args.iter().all(ArgValue::is_fully_known)
    }

    /// Classification used by the coverage report.
    #[must_use]
    pub fn status(&self) -> ArgStatus {
        if self.fully_constant() {
            ArgStatus::Constant
        } else if self.fully_known() {
            ArgStatus::ConstantSet
        } else if self.args.iter().any(|a| !a.constants().is_empty()) {
            ArgStatus::Partial
        } else {
            ArgStatus::Dynamic
        }
    }

    /// The same classification over the arguments that decide *what* the
    /// call refers to (the variable name, the journal tag and entry, the
    /// module, the script or dialogue, the object and index of a local),
    /// leaving out values that are only written or passed along.
    #[must_use]
    pub fn key_status(&self) -> ArgStatus {
        let keys = &self.args[..self.kind.key_args().min(self.args.len())];
        if keys.iter().all(ArgValue::is_single) {
            ArgStatus::Constant
        } else if keys.iter().all(ArgValue::is_fully_known) {
            ArgStatus::ConstantSet
        } else if keys.iter().any(|a| !a.constants().is_empty()) {
            ArgStatus::Partial
        } else {
            ArgStatus::Dynamic
        }
    }
}

/// How well the arguments of a call site are known.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ArgStatus {
    /// Every relevant argument is one constant.
    Constant,
    /// Every relevant argument is known, at least one is a set.
    ConstantSet,
    /// Some alternatives are known, others are not.
    Partial,
    /// At least one argument has no constant value.
    Dynamic,
}

impl ArgStatus {
    /// Short name for reports.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Constant => "constant",
            Self::ConstantSet => "constant-set",
            Self::Partial => "partial",
            Self::Dynamic => "dynamic",
        }
    }
}

/// What the analysis saw in one script.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScriptStats {
    /// Instructions decoded.
    pub instructions: u64,
    /// `ACTION` instructions (all routines).
    pub action_calls: u64,
    /// Subroutines found.
    pub subroutines: u64,
    /// Subroutines whose stack depth could not be followed to the end (an
    /// unknown routine id, a recursion, an inconsistent depth).
    pub opaque_subroutines: u64,
    /// The same, by reason.
    pub opaque_reasons: BTreeMap<&'static str, u64>,
    /// Joins reached with two different stack depths (a never-taken jump the
    /// compiler emits for `||`); the first arrival is used.
    pub depth_conflicts: u64,
}

/// The routines of interest a script calls.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScriptEffects {
    /// In instruction order.
    pub effects: Vec<Effect>,
    /// Counts.
    pub stats: ScriptStats,
}

/// Call-site coverage of the constant-argument recovery, over many scripts.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Coverage {
    /// Per kind: sites by status of all relevant arguments.
    pub by_kind: BTreeMap<EffectKind, BTreeMap<ArgStatus, u64>>,
    /// Per kind: sites by status of the key arguments only (what the call
    /// refers to; see [`Effect::key_status`]).
    pub key_by_kind: BTreeMap<EffectKind, BTreeMap<ArgStatus, u64>>,
    /// Arguments (of all non-single sites) by the reason they are not known.
    pub reasons: BTreeMap<DynReason, u64>,
    /// Scripts folded in.
    pub scripts: u64,
    /// `ACTION` calls of any routine in those scripts.
    pub action_calls: u64,
    /// Subroutines with an unknown stack depth.
    pub opaque_subroutines: u64,
    /// The same, by reason.
    pub opaque_reasons: BTreeMap<&'static str, u64>,
    /// Joins with conflicting stack depths, first arrival used.
    pub depth_conflicts: u64,
}

impl Coverage {
    /// Fold one script in.
    pub fn add(&mut self, e: &ScriptEffects) {
        self.scripts += 1;
        self.action_calls += e.stats.action_calls;
        self.opaque_subroutines += e.stats.opaque_subroutines;
        self.depth_conflicts += e.stats.depth_conflicts;
        for (r, n) in &e.stats.opaque_reasons {
            *self.opaque_reasons.entry(r).or_default() += n;
        }
        for x in &e.effects {
            *self
                .by_kind
                .entry(x.kind)
                .or_default()
                .entry(x.status())
                .or_default() += 1;
            *self
                .key_by_kind
                .entry(x.kind)
                .or_default()
                .entry(x.key_status())
                .or_default() += 1;
            for a in &x.args {
                if let Some(r) = a.dynamic_reason() {
                    *self.reasons.entry(r).or_default() += 1;
                }
            }
        }
    }

    /// Fold another coverage in.
    pub fn merge(&mut self, o: &Self) {
        self.scripts += o.scripts;
        self.action_calls += o.action_calls;
        self.opaque_subroutines += o.opaque_subroutines;
        self.depth_conflicts += o.depth_conflicts;
        for (r, n) in &o.opaque_reasons {
            *self.opaque_reasons.entry(r).or_default() += n;
        }
        for (k, m) in &o.by_kind {
            let mine = self.by_kind.entry(*k).or_default();
            for (s, n) in m {
                *mine.entry(*s).or_default() += n;
            }
        }
        for (k, m) in &o.key_by_kind {
            let mine = self.key_by_kind.entry(*k).or_default();
            for (s, n) in m {
                *mine.entry(*s).or_default() += n;
            }
        }
        for (r, n) in &o.reasons {
            *self.reasons.entry(*r).or_default() += n;
        }
    }

    /// Sites of a status over all kinds.
    #[must_use]
    pub fn total(&self, status: ArgStatus) -> u64 {
        self.by_kind
            .values()
            .map(|m| m.get(&status).copied().unwrap_or(0))
            .sum()
    }

    /// Sites whose key arguments have a status, over all kinds.
    #[must_use]
    pub fn key_total(&self, status: ArgStatus) -> u64 {
        self.key_by_kind
            .values()
            .map(|m| m.get(&status).copied().unwrap_or(0))
            .sum()
    }

    /// Sites whose key arguments are all single constants, over all sites.
    #[must_use]
    pub fn key_constant_fraction(&self) -> Option<f64> {
        let n = self.sites();
        (n > 0).then(|| self.key_total(ArgStatus::Constant) as f64 / n as f64)
    }

    /// Sites whose key arguments are constants or constant sets.
    #[must_use]
    pub fn key_known_fraction(&self) -> Option<f64> {
        let n = self.sites();
        (n > 0).then(|| {
            (self.key_total(ArgStatus::Constant) + self.key_total(ArgStatus::ConstantSet)) as f64
                / n as f64
        })
    }

    /// All sites of routines of interest.
    #[must_use]
    pub fn sites(&self) -> u64 {
        self.by_kind.values().flat_map(|m| m.values()).sum()
    }

    /// Sites whose relevant arguments are all single constants, over all
    /// sites; `None` without sites.
    #[must_use]
    pub fn constant_fraction(&self) -> Option<f64> {
        let n = self.sites();
        (n > 0).then(|| self.total(ArgStatus::Constant) as f64 / n as f64)
    }

    /// Sites whose arguments are fully known (constants or constant sets).
    #[must_use]
    pub fn known_fraction(&self) -> Option<f64> {
        let n = self.sites();
        (n > 0).then(|| {
            (self.total(ArgStatus::Constant) + self.total(ArgStatus::ConstantSet)) as f64 / n as f64
        })
    }
}

// ---------------------------------------------------------------------------
// The abstract machine
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Val {
    Unknown(DynReason),
    Int(i32),
    Float(u32),
    Str(Arc<str>),
    Object(i32),
    ObjectTag(Arc<str>),
    Module,
    /// A conversation's integer parameter `n`.
    ScriptParam(i32),
    /// A conversation's string parameter.
    ScriptStringParam,
    /// Whether a conversation's integer parameter `.0` equals `.1`.
    ParamEquals(i32, i32),
    /// The cell at this position (negative) relative to the entry of the
    /// subroutine being analysed: a parameter.
    Below(i64),
    /// The result of the global read recorded as site `n`.
    GlobalRead(usize),
    /// The item the `GetItemInSlot` site `n` returned.
    ItemRead(usize),
    /// The tag of that item (`GetTag` of it).
    ItemTag(usize),
    /// The global variable of the script at this offset from the base
    /// pointer (`-1` is the topmost), a cell the `_global` code initialised.
    ScriptGlobal(i64),
    /// The value after a join of paths that gave different values: the
    /// constants that some path gives (sorted, distinct, at most
    /// [`MAX_ALTERNATIVES`]) and the reason some other path is not constant.
    Alt(Vec<Val>, Option<DynReason>),
}

impl Val {
    fn to_const(&self) -> Option<Const> {
        match self {
            Self::Int(v) => Some(Const::Int(*v)),
            Self::Float(b) => Some(Const::Float(*b)),
            Self::Str(s) => Some(Const::Str(s.to_string())),
            Self::Object(v) => Some(Const::Object(*v)),
            Self::ObjectTag(t) => Some(Const::ObjectTag(t.to_string())),
            Self::Module => Some(Const::Module),
            Self::ScriptParam(n) => Some(Const::ScriptParam(*n)),
            Self::ScriptStringParam => Some(Const::ScriptStringParam),
            Self::Unknown(_)
            | Self::Below(_)
            | Self::GlobalRead(_)
            | Self::ItemRead(_)
            | Self::ItemTag(_)
            | Self::ParamEquals(..)
            | Self::ScriptGlobal(_)
            | Self::Alt(..) => None,
        }
    }
}

/// The stack model at one program point.
#[derive(Debug, Clone, PartialEq, Eq)]
struct State {
    /// Stack pointer in cells, relative to the subroutine entry; `None` when
    /// lost.
    sp: Option<i64>,
    /// Known cells (position -> value). Positions below `floor` that are
    /// absent still hold their parameter value.
    map: BTreeMap<i64, Val>,
    /// `Some(0)` while parameters (positions below 0) can be named.
    floor: Option<i64>,
    /// What the branches taken so far say about the conversation's
    /// parameters.
    param_is: ParamIs,
    /// The last instruction was a branch on `ParamEquals(.0, .1)`; the
    /// address is where it goes when the two are equal (`None`: on to the
    /// next instruction) and where it goes otherwise.
    branch: Option<ParamBranch>,
}

/// A branch on a conversation's parameter.
#[derive(Debug, Clone, PartialEq, Eq)]
struct ParamBranch {
    param: i32,
    value: i32,
    /// The branch's target.
    target: u32,
    /// Whether the target is where an equal parameter leads (`JNZ`).
    jumps_when_equal: bool,
}

impl State {
    fn get(&self, pos: i64) -> Val {
        if let Some(v) = self.map.get(&pos) {
            return v.clone();
        }
        match self.floor {
            Some(f) if pos < f => Val::Below(pos),
            _ => Val::Unknown(DynReason::Unresolved),
        }
    }

    fn put(&mut self, pos: i64, v: Val) {
        self.map.insert(pos, v);
    }

    /// This state as it enters the block at `entry` from the branch it ended
    /// with.
    fn entering(&self, entry: u32) -> Self {
        let mut out = self.clone();
        if let Some(b) = out.branch.take()
            && (entry == b.target) == b.jumps_when_equal
        {
            out.param_is.insert(b.param, BTreeSet::from([b.value]));
        }
        out
    }

    /// What both say about the parameters: for each both name, either's
    /// values.
    fn meet_params(&self, other: &Self) -> ParamIs {
        self.param_is
            .iter()
            .filter_map(|(n, a)| {
                let b = other.param_is.get(n)?;
                Some((*n, a.union(b).copied().collect()))
            })
            .collect()
    }

    fn truncate(&mut self, sp: i64) {
        let _ = self.map.split_off(&sp);
    }

    /// Intersection of two states that meet at a join.
    fn meet(&self, other: &Self) -> Self {
        if self.sp != other.sp {
            return Self {
                sp: None,
                map: BTreeMap::new(),
                floor: None,
                param_is: self.meet_params(other),
                branch: None,
            };
        }
        let floor = match (self.floor, other.floor) {
            (Some(a), Some(b)) if a == b => Some(a),
            _ => None,
        };
        let keys: BTreeSet<i64> = self.map.keys().chain(other.map.keys()).copied().collect();
        let mut map = BTreeMap::new();
        for k in keys {
            let a = self.get(k);
            let b = other.get(k);
            map.insert(k, join_vals(&a, &b));
        }
        // Parameters modified on one path only: positions absent from both
        // maps are untouched on both paths and stay parameters when the
        // floors agree.
        Self {
            sp: self.sp,
            map,
            floor,
            param_is: self.meet_params(other),
            branch: None,
        }
    }
}

/// The join of two values met at a control-flow merge.
fn join_vals(a: &Val, b: &Val) -> Val {
    if a == b {
        return a.clone();
    }
    let mut consts: Vec<Val> = Vec::new();
    let mut dynamic: Option<DynReason> = None;
    for v in [a, b] {
        match v {
            Val::Int(_)
            | Val::Float(_)
            | Val::Str(_)
            | Val::Object(_)
            | Val::ObjectTag(_)
            | Val::Module
            | Val::ScriptParam(_)
            | Val::ScriptStringParam => consts.push(v.clone()),
            Val::Alt(cs, d) => {
                consts.extend(cs.iter().cloned());
                if let Some(d) = d {
                    dynamic.get_or_insert(*d);
                }
            }
            Val::Unknown(r) => {
                dynamic.get_or_insert(*r);
            }
            Val::Below(_) => {
                dynamic.get_or_insert(DynReason::Parameter);
            }
            Val::ScriptGlobal(_) => {
                dynamic.get_or_insert(DynReason::GlobalVariable);
            }
            Val::GlobalRead(_) | Val::ItemRead(_) | Val::ItemTag(_) | Val::ParamEquals(..) => {
                dynamic.get_or_insert(DynReason::EngineCall);
            }
        }
    }
    consts.sort();
    consts.dedup();
    if consts.len() > MAX_ALTERNATIVES {
        return Val::Unknown(DynReason::Unresolved);
    }
    if consts.is_empty() {
        return Val::Unknown(dynamic.unwrap_or(DynReason::Unresolved));
    }
    Val::Alt(consts, dynamic)
}

#[derive(Debug, Clone, Default)]
struct Shape {
    delta: Option<i64>,
    writes: BTreeSet<i64>,
    why: Option<&'static str>,
    /// Entry stack pointer of each block reached (relative to the entry).
    block_sp: BTreeMap<usize, i64>,
    /// Joins reached with a different depth than the first arrival (the
    /// compiler emits a never-taken jump for `||`); the first arrival wins.
    conflicts: u32,
}

#[derive(Debug, Clone)]
struct RawSite {
    offset: u32,
    id: u16,
    sub: u32,
    args: Vec<Val>,
    compares: Vec<(Cmp, i32)>,
    param_compares: Vec<(Cmp, i32)>,
    tags: Vec<String>,
    param_is: ParamIs,
}

/// The cells the globals frame of the script held at its `SAVEBP`.
#[derive(Debug, Clone)]
struct GlobalFrame {
    sub: u32,
    bp: i64,
    cells: BTreeMap<i64, Val>,
}

#[derive(Debug, Clone)]
struct CallRec {
    in_sub: u32,
    callee: u32,
    /// `cells[j]` is the value at `Below(-(j + 1))` of the callee.
    cells: Vec<Val>,
}

enum Eff {
    Delta(i64),
    Jsr(u32),
    Unknown,
}

fn param_cells(ty: NssType) -> i64 {
    match ty {
        NssType::Vector => 3,
        NssType::Action => 0,
        _ => 1,
    }
}

fn ret_cells(ty: NssType) -> i64 {
    match ty {
        NssType::Void => 0,
        NssType::Vector => 3,
        _ => 1,
    }
}

/// `(cells popped, cells pushed)` of the arithmetic, logic and comparison
/// instructions; `None` for the others.
fn op_cells(op: Opcode, operands: &Operands) -> Option<(i64, i64)> {
    use Opcode::{
        AddFF, AddFI, AddIF, AddII, AddSS, AddVV, BoolAndII, CompI, DivFF, DivFI, DivFV, DivIF,
        DivII, DivVF, EqualEffEff, EqualEvtEvt, EqualFF, EqualII, EqualLocLoc, EqualOO, EqualSS,
        EqualTT, EqualTalTal, ExcOrII, GeqFF, GeqII, GtFF, GtII, IncOrII, LeqFF, LeqII, LogAndII,
        LogOrII, LtFF, LtII, ModII, MulFF, MulFI, MulFV, MulIF, MulII, MulVF, NEqualEffEff,
        NEqualEvtEvt, NEqualFF, NEqualII, NEqualLocLoc, NEqualOO, NEqualSS, NEqualTT, NEqualTalTal,
        NegF, NegI, NotI, ShLeftII, ShRightII, SubFF, SubFI, SubIF, SubII, SubVV, UShRightII,
    };
    Some(match op {
        LogAndII | LogOrII | IncOrII | ExcOrII | BoolAndII | EqualII | EqualFF | EqualOO
        | EqualSS | EqualEffEff | EqualEvtEvt | EqualLocLoc | EqualTalTal | NEqualII | NEqualFF
        | NEqualOO | NEqualSS | NEqualEffEff | NEqualEvtEvt | NEqualLocLoc | NEqualTalTal
        | GeqII | GeqFF | GtII | GtFF | LtII | LtFF | LeqII | LeqFF | ShLeftII | ShRightII
        | UShRightII | AddII | AddFF | AddSS | AddIF | AddFI | SubII | SubFF | SubIF | SubFI
        | MulII | MulFF | MulIF | MulFI | DivII | DivFF | DivIF | DivFI | ModII => (2, 1),
        AddVV | SubVV => (6, 3),
        MulVF | MulFV | DivVF | DivFV => (4, 3),
        EqualTT | NEqualTT => {
            let Operands::Size(n) = operands else {
                return None;
            };
            let c = i64::from(*n) / 4;
            (2 * c, 1)
        }
        NegI | NegF | CompI | NotI => (1, 1),
        _ => return None,
    })
}

struct Analyzer<'a> {
    ncs: &'a Ncs,
    registry: &'a ActionRegistry,
    table: &'a EffectTable,
    blocks: Vec<BasicBlock>,
    block_at: BTreeMap<u32, usize>,
    shapes: BTreeMap<u32, Arc<Shape>>,
    in_progress: BTreeSet<u32>,
    snapshots: BTreeMap<u32, State>,
    sites: Vec<RawSite>,
    calls: Vec<CallRec>,
    opaque: BTreeMap<u32, &'static str>,
    default_cache: BTreeMap<(u16, usize), Val>,
    frame: Option<GlobalFrame>,
    global_writes: BTreeSet<i64>,
}

impl<'a> Analyzer<'a> {
    fn new(ncs: &'a Ncs, registry: &'a ActionRegistry, table: &'a EffectTable) -> Self {
        let blocks = ncs.basic_blocks();
        let block_at = blocks
            .iter()
            .enumerate()
            .map(|(i, b)| (b.start, i))
            .collect();
        Self {
            ncs,
            registry,
            table,
            blocks,
            block_at,
            shapes: BTreeMap::new(),
            in_progress: BTreeSet::new(),
            snapshots: BTreeMap::new(),
            sites: Vec::new(),
            calls: Vec::new(),
            opaque: BTreeMap::new(),
            default_cache: BTreeMap::new(),
            frame: None,
            global_writes: BTreeSet::new(),
        }
    }

    fn block_instructions(&self, b: usize) -> &'a [Instruction] {
        let blk = &self.blocks[b];
        &self.ncs.instructions[blk.first..blk.first + blk.count]
    }

    /// Net change of the stack pointer, in cells.
    fn effect_of(&self, ins: &Instruction) -> Eff {
        use Opcode::{
            Action, ConstF, ConstI, ConstO, ConstS, CpDownBp, CpDownSp, CpTopBp, CpTopSp, DecIBp,
            DecISp, Destruct, IncIBp, IncISp, Jmp, Jnz, Jsr, Jz, MovSp, Nop, RestoreBp, Retn,
            RsAddEff, RsAddEvt, RsAddF, RsAddI, RsAddLoc, RsAddO, RsAddS, RsAddTal, SaveBp,
            StoreState,
        };
        match (ins.opcode, &ins.operands) {
            (CpDownSp | CpDownBp, _)
            | (DecISp | IncISp | DecIBp | IncIBp, _)
            | (Jmp | Retn | Nop | StoreState, _) => Eff::Delta(0),
            (CpTopSp | CpTopBp, Operands::Stack { size, .. }) => Eff::Delta(i64::from(*size) / 4),
            (
                RsAddI | RsAddF | RsAddS | RsAddO | RsAddEff | RsAddEvt | RsAddLoc | RsAddTal
                | ConstI | ConstF | ConstS | ConstO | SaveBp,
                _,
            ) => Eff::Delta(1),
            (RestoreBp | Jz | Jnz, _) => Eff::Delta(-1),
            (MovSp, Operands::Offset(n)) => Eff::Delta(i64::from(*n) / 4),
            (Destruct, Operands::Destruct { size, keep, .. }) => {
                Eff::Delta(-((i64::from(*size) - i64::from(*keep)) / 4))
            }
            (Jsr, _) => match ins.jump_target().and_then(|t| u32::try_from(t).ok()) {
                Some(t) => Eff::Jsr(t),
                None => Eff::Unknown,
            },
            (Action, Operands::Action { routine, arg_count }) => {
                let Some(r) = self.registry.routine(*routine) else {
                    return Eff::Unknown;
                };
                let mut popped = 0;
                for i in 0..usize::from(*arg_count) {
                    popped += r.params.get(i).map_or(1, |p| param_cells(p.ty));
                }
                Eff::Delta(ret_cells(r.ret) - popped)
            }
            (op, operands) => match op_cells(op, operands) {
                Some((pop, push)) => Eff::Delta(push - pop),
                None => Eff::Unknown,
            },
        }
    }

    /// Net stack effect and below-entry writes of the subroutine at `entry`.
    fn shape(&mut self, entry: u32) -> Arc<Shape> {
        if let Some(s) = self.shapes.get(&entry) {
            return s.clone();
        }
        if !self.in_progress.insert(entry) {
            return Arc::new(Shape::default());
        }
        let shape = Arc::new(self.compute_shape(entry));
        self.in_progress.remove(&entry);
        if shape.delta.is_none() {
            self.opaque.insert(entry, shape.why.unwrap_or("recursion"));
        }
        self.shapes.insert(entry, shape.clone());
        shape
    }

    fn compute_shape(&mut self, entry: u32) -> Shape {
        let Some(&start) = self.block_at.get(&entry) else {
            return Shape::default();
        };
        let mut writes = BTreeSet::new();
        let mut seen: BTreeMap<usize, i64> = BTreeMap::new();
        let mut work = vec![(start, 0_i64)];
        let mut retn: Option<i64> = None;
        let mut why: Option<&'static str> = None;
        let mut conflicts = 0_u32;
        while let Some((b, sp0)) = work.pop() {
            if let Some(prev) = seen.get(&b) {
                if *prev != sp0 {
                    conflicts += 1;
                }
                continue;
            }
            if seen.len() >= MAX_BLOCKS {
                why.get_or_insert("too-large");
                break;
            }
            seen.insert(b, sp0);
            let mut sp = sp0;
            let mut ended = false;
            for ins in self.block_instructions(b) {
                match (&ins.opcode, &ins.operands) {
                    (Opcode::CpDownSp, Operands::Stack { offset, size }) => {
                        let dst = sp + i64::from(*offset) / 4;
                        for i in 0..i64::from(*size) / 4 {
                            if dst + i < 0 {
                                writes.insert(dst + i);
                            }
                        }
                    }
                    (Opcode::DecISp | Opcode::IncISp, Operands::Offset(o)) => {
                        let at = sp + i64::from(*o) / 4;
                        if at < 0 {
                            writes.insert(at);
                        }
                    }
                    _ => {}
                }
                match self.effect_of(ins) {
                    Eff::Delta(d) => sp += d,
                    Eff::Jsr(t) => {
                        let callee = self.shape(t);
                        match callee.delta {
                            Some(d) => {
                                for w in &callee.writes {
                                    if sp + w < 0 {
                                        writes.insert(sp + w);
                                    }
                                }
                                sp += d;
                            }
                            None => {
                                why.get_or_insert("callee-opaque");
                                ended = true;
                                break;
                            }
                        }
                    }
                    Eff::Unknown => {
                        why.get_or_insert("unknown-instruction");
                        ended = true;
                        break;
                    }
                }
                if ins.opcode == Opcode::Retn {
                    match retn {
                        Some(r) if r != sp => {
                            why.get_or_insert("inconsistent-return");
                        }
                        _ => retn = Some(sp),
                    }
                    ended = true;
                }
            }
            if ended {
                continue;
            }
            let succ: Vec<u32> = self.blocks[b].successors.clone();
            for s in succ.into_iter().rev() {
                if let Some(&nb) = self.block_at.get(&s) {
                    work.push((nb, sp));
                }
            }
        }
        if why.is_none() && retn.is_none() {
            why = Some("no-return");
        }
        Shape {
            delta: if why.is_none() { retn } else { None },
            writes,
            why,
            block_sp: seen,
            conflicts,
        }
    }

    fn default_arg(&mut self, routine: u16, idx: usize) -> Val {
        if let Some(v) = self.default_cache.get(&(routine, idx)) {
            return v.clone();
        }
        let v = self.compute_default(routine, idx);
        self.default_cache.insert((routine, idx), v.clone());
        v
    }

    fn compute_default(&self, routine: u16, idx: usize) -> Val {
        let unknown = Val::Unknown(DynReason::Unresolved);
        let Some(p) = self
            .registry
            .routine(routine)
            .and_then(|r| r.params.get(idx))
        else {
            return unknown;
        };
        match &p.default {
            Some(DefaultValue::Int(v)) => Val::Int(*v),
            Some(DefaultValue::Str(s)) => Val::Str(Arc::from(s.as_str())),
            Some(DefaultValue::Float(f)) => Val::Float(f.to_bits()),
            Some(DefaultValue::Ident(name)) => match name.as_str() {
                "OBJECT_SELF" => Val::Object(0),
                "OBJECT_INVALID" => Val::Object(1),
                other => match self.registry.resolve_const(other) {
                    Some(ConstValue::Int(v)) => Val::Int(*v),
                    Some(ConstValue::Str(s)) => Val::Str(Arc::from(s.as_str())),
                    Some(ConstValue::Float(f)) => Val::Float(f.to_bits()),
                    _ => unknown,
                },
            },
            _ => unknown,
        }
    }

    /// Run the value analysis of the subroutine at `entry`.
    fn run_sub(&mut self, entry: u32, init: State) {
        let Some(&start) = self.block_at.get(&entry) else {
            return;
        };
        let shape = self.shape(entry);
        let base = init.sp.unwrap_or(0);
        // Reverse post-order of the blocks reachable from `entry`.
        let mut order: Vec<usize> = Vec::new();
        let mut visited: BTreeSet<usize> = BTreeSet::new();
        let mut stack: Vec<(usize, usize)> = vec![(start, 0)];
        visited.insert(start);
        while let Some((b, i)) = stack.pop() {
            let succ = &self.blocks[b].successors;
            if let Some(&s) = succ.get(i) {
                stack.push((b, i + 1));
                if let Some(&nb) = self.block_at.get(&s)
                    && visited.insert(nb)
                {
                    stack.push((nb, 0));
                }
            } else {
                order.push(b);
            }
            if order.len() > MAX_BLOCKS {
                return;
            }
        }
        order.reverse();
        let mut preds: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for &b in &order {
            for s in &self.blocks[b].successors {
                if let Some(&nb) = self.block_at.get(s)
                    && visited.contains(&nb)
                {
                    preds.entry(nb).or_default().push(b);
                }
            }
        }
        let mut out: BTreeMap<usize, State> = BTreeMap::new();
        for &b in &order {
            let mut state = if b == start {
                init.clone()
            } else {
                let ps = preds.get(&b).map(Vec::as_slice).unwrap_or_default();
                let entry = self.block_instructions(b).first().map_or(0, |i| i.offset);
                let all: Vec<State> = ps
                    .iter()
                    .filter_map(|p| out.get(p).map(|s| s.entering(entry)))
                    .collect();
                let back_edges = all.len() < ps.len();
                // The depth the first arrival gave this block; an arrival
                // with another depth is the compiler's never-taken jump.
                let expected = shape.block_sp.get(&b).map(|r| r + base);
                let done: Vec<State> = all
                    .into_iter()
                    .filter(|s| expected.is_none() || s.sp == expected)
                    .collect();
                if back_edges || done.is_empty() {
                    // A loop header (or nothing consistent): keep the depth,
                    // forget the values.
                    State {
                        sp: expected.or_else(|| done.first().and_then(|s| s.sp)),
                        map: BTreeMap::new(),
                        floor: None,
                        param_is: ParamIs::new(),
                        branch: None,
                    }
                } else {
                    let mut it = done.into_iter();
                    let first = it.next().unwrap_or_else(|| init.clone());
                    it.fold(first, |acc, s| acc.meet(&s))
                }
            };
            for ins in self.block_instructions(b) {
                self.apply(&mut state, ins, entry);
            }
            out.insert(b, state);
        }
    }

    fn apply(&mut self, st: &mut State, ins: &Instruction, sub: u32) {
        let Some(sp) = st.sp else {
            // Depth lost: nothing is known, but sites still count.
            if let (Opcode::Action, Operands::Action { routine, arg_count }) =
                (ins.opcode, &ins.operands)
                && self.table.effects.contains_key(routine)
            {
                let spec_slots = self.table.effects[routine].slots;
                let args = spec_slots
                    .iter()
                    .map(|&s| {
                        if s < usize::from(*arg_count) {
                            Val::Unknown(DynReason::Unresolved)
                        } else {
                            self.default_arg(*routine, s)
                        }
                    })
                    .collect();
                self.sites.push(RawSite {
                    offset: ins.offset,
                    id: *routine,
                    sub,
                    args,
                    compares: Vec::new(),
                    param_compares: Vec::new(),
                    tags: Vec::new(),
                    param_is: st.param_is.clone(),
                });
            }
            return;
        };
        let unknown = |r| Val::Unknown(r);
        st.branch = None;
        if matches!(ins.opcode, Opcode::Jz | Opcode::Jnz)
            && let Val::ParamEquals(param, value) = st.get(sp - 1)
            && let Some(target) = ins.jump_target().and_then(|t| u32::try_from(t).ok())
        {
            st.branch = Some(ParamBranch {
                param,
                value,
                target,
                jumps_when_equal: ins.opcode == Opcode::Jnz,
            });
        }
        match (&ins.opcode, &ins.operands) {
            (Opcode::ConstI, Operands::Int(v)) => st.put(sp, Val::Int(*v)),
            (Opcode::ConstF, Operands::Float(b)) => st.put(sp, Val::Float(*b)),
            (Opcode::ConstS, Operands::Str(s)) => {
                st.put(sp, Val::Str(Arc::from(String::from_utf8_lossy(s).as_ref())));
            }
            (Opcode::ConstO, Operands::Object(v)) => st.put(sp, Val::Object(*v)),
            (Opcode::RsAddI, _) => st.put(sp, Val::Int(0)),
            (Opcode::RsAddF, _) => st.put(sp, Val::Float(0)),
            (Opcode::RsAddS, _) => st.put(sp, Val::Str(Arc::from(""))),
            (Opcode::RsAddO, _) => st.put(sp, Val::Object(1)),
            (Opcode::RsAddEff | Opcode::RsAddEvt | Opcode::RsAddLoc | Opcode::RsAddTal, _) => {
                st.put(sp, unknown(DynReason::Unresolved))
            }
            (Opcode::CpTopSp, Operands::Stack { offset, size }) => {
                let base = sp + i64::from(*offset) / 4;
                let vals: Vec<Val> = (0..i64::from(*size) / 4)
                    .map(|i| st.get(base + i))
                    .collect();
                for (i, v) in vals.into_iter().enumerate() {
                    st.put(sp + i as i64, v);
                }
            }
            (Opcode::CpDownSp, Operands::Stack { offset, size }) => {
                let n = i64::from(*size) / 4;
                let dst = sp + i64::from(*offset) / 4;
                let vals: Vec<Val> = (0..n).map(|i| st.get(sp - n + i)).collect();
                for (i, v) in vals.into_iter().enumerate() {
                    st.put(dst + i as i64, v);
                }
            }
            (Opcode::CpTopBp, Operands::Stack { offset, size }) => {
                for i in 0..i64::from(*size) / 4 {
                    st.put(sp + i, Val::ScriptGlobal(i64::from(*offset) / 4 + i));
                }
            }
            (Opcode::CpDownBp, Operands::Stack { offset, size }) => {
                for i in 0..i64::from(*size) / 4 {
                    self.global_writes.insert(i64::from(*offset) / 4 + i);
                }
            }
            (Opcode::IncIBp | Opcode::DecIBp, Operands::Offset(o)) => {
                self.global_writes.insert(i64::from(*o) / 4);
            }
            (Opcode::SaveBp, _) => {
                if self.frame.is_none() {
                    self.frame = Some(GlobalFrame {
                        sub,
                        bp: sp,
                        cells: st.map.clone(),
                    });
                }
                st.put(sp, unknown(DynReason::Unresolved));
            }
            (Opcode::DecISp | Opcode::IncISp, Operands::Offset(o)) => {
                let at = sp + i64::from(*o) / 4;
                let step = if ins.opcode == Opcode::IncISp { 1 } else { -1 };
                let v = match st.get(at) {
                    Val::Int(x) => Val::Int(x.wrapping_add(step)),
                    _ => unknown(DynReason::Computed),
                };
                st.put(at, v);
            }
            (Opcode::Destruct, Operands::Destruct { size, offset, keep }) => {
                let n = i64::from(*size) / 4;
                let k = i64::from(*keep) / 4;
                let from = sp - n + i64::from(*offset) / 4;
                let vals: Vec<Val> = (0..k).map(|i| st.get(from + i)).collect();
                for (i, v) in vals.into_iter().enumerate() {
                    st.put(sp - n + i as i64, v);
                }
            }
            (Opcode::StoreState, _) => {
                self.snapshots.insert(ins.offset, st.clone());
            }
            (Opcode::Jsr, _) => {
                if let Some(t) = ins.jump_target().and_then(|t| u32::try_from(t).ok()) {
                    let cells: Vec<Val> =
                        (1..=CALL_WINDOW as i64).map(|j| st.get(sp - j)).collect();
                    self.calls.push(CallRec {
                        in_sub: sub,
                        callee: t,
                        cells,
                    });
                    let shape = self.shape(t);
                    if let Some(d) = shape.delta {
                        let new_sp = sp + d;
                        for w in &shape.writes {
                            if sp + w < new_sp {
                                st.put(sp + w, unknown(DynReason::EngineCall));
                            }
                        }
                    }
                }
            }
            (Opcode::Action, Operands::Action { routine, arg_count }) => {
                self.apply_action(st, sp, ins.offset, *routine, *arg_count, sub);
            }
            (op, operands) => {
                if let Some((pop, push)) = op_cells(*op, operands) {
                    self.apply_op(st, sp, *op, pop, push);
                }
            }
        }
        // The stack pointer follows `effect_of`, the single source of truth.
        match self.effect_of(ins) {
            Eff::Delta(d) => {
                let new_sp = sp + d;
                st.sp = Some(new_sp);
                st.truncate(new_sp);
            }
            Eff::Jsr(t) => match self.shape(t).delta {
                Some(d) => {
                    st.sp = Some(sp + d);
                    st.truncate(sp + d);
                }
                None => {
                    st.sp = None;
                    st.map.clear();
                }
            },
            Eff::Unknown => {
                st.sp = None;
                st.map.clear();
            }
        }
    }

    fn apply_op(&mut self, st: &mut State, sp: i64, op: Opcode, pop: i64, push: i64) {
        let base = sp - pop;
        let result: Vec<Val> = if pop == 2 && push == 1 {
            let l = st.get(sp - 2);
            let r = st.get(sp - 1);
            vec![self.fold_binary(op, &l, &r)]
        } else if pop == 1 && push == 1 {
            let v = st.get(sp - 1);
            vec![match (op, v) {
                (Opcode::NegI, Val::Int(x)) => Val::Int(x.wrapping_neg()),
                (Opcode::NotI, Val::Int(x)) => Val::Int(i32::from(x == 0)),
                _ => Val::Unknown(DynReason::Computed),
            }]
        } else {
            (0..push)
                .map(|_| Val::Unknown(DynReason::Computed))
                .collect()
        };
        for (i, v) in result.into_iter().enumerate() {
            st.put(base + i as i64, v);
        }
    }

    fn fold_binary(&mut self, op: Opcode, l: &Val, r: &Val) -> Val {
        let computed = Val::Unknown(DynReason::Computed);
        let cmp = match op {
            Opcode::EqualII => Some(Cmp::Eq),
            Opcode::NEqualII => Some(Cmp::Ne),
            Opcode::GeqII => Some(Cmp::Ge),
            Opcode::GtII => Some(Cmp::Gt),
            Opcode::LtII => Some(Cmp::Lt),
            Opcode::LeqII => Some(Cmp::Le),
            _ => None,
        };
        if matches!(op, Opcode::EqualSS | Opcode::NEqualSS) {
            if let (Val::ItemTag(i), Val::Str(t)) | (Val::Str(t), Val::ItemTag(i)) = (l, r) {
                self.note_tag(*i, t);
            }
            return computed;
        }
        if let Some(c) = cmp {
            match (l, r) {
                (Val::GlobalRead(i), Val::Int(v)) => self.annotate(*i, c, *v),
                (Val::Int(v), Val::GlobalRead(i)) => self.annotate(*i, c.flipped(), *v),
                (Val::GlobalRead(i), Val::ScriptParam(n)) => self.annotate_param(*i, c, *n),
                (Val::ScriptParam(n), Val::GlobalRead(i)) => {
                    self.annotate_param(*i, c.flipped(), *n);
                }
                (Val::ScriptParam(n), Val::Int(v)) | (Val::Int(v), Val::ScriptParam(n))
                    if c == Cmp::Eq =>
                {
                    return Val::ParamEquals(*n, *v);
                }
                _ => {}
            }
            return computed;
        }
        match (op, l, r) {
            (Opcode::AddII, Val::Int(a), Val::Int(b)) => Val::Int(a.wrapping_add(*b)),
            (Opcode::SubII, Val::Int(a), Val::Int(b)) => Val::Int(a.wrapping_sub(*b)),
            (Opcode::MulII, Val::Int(a), Val::Int(b)) => Val::Int(a.wrapping_mul(*b)),
            (Opcode::AddSS, Val::Str(a), Val::Str(b)) => {
                Val::Str(Arc::from(format!("{a}{b}").as_str()))
            }
            _ => computed,
        }
    }

    fn note_tag(&mut self, site: usize, tag: &str) {
        let tag = tag.to_ascii_lowercase();
        if let Some(s) = self.sites.get_mut(site)
            && !s.tags.contains(&tag)
        {
            s.tags.push(tag);
            s.tags.sort();
        }
    }

    fn annotate(&mut self, site: usize, c: Cmp, v: i32) {
        if let Some(s) = self.sites.get_mut(site)
            && !s.compares.contains(&(c, v))
        {
            s.compares.push((c, v));
        }
    }

    fn annotate_param(&mut self, site: usize, c: Cmp, n: i32) {
        if let Some(s) = self.sites.get_mut(site)
            && !s.param_compares.contains(&(c, n))
        {
            s.param_compares.push((c, n));
        }
    }

    fn apply_action(
        &mut self,
        st: &mut State,
        sp: i64,
        offset: u32,
        id: u16,
        arg_count: u8,
        sub: u32,
    ) {
        let Some(routine) = self.registry.routine(id) else {
            return;
        };
        let (ret, params): (NssType, Vec<NssType>) =
            (routine.ret, routine.params.iter().map(|p| p.ty).collect());
        // Walk the arguments: parameter 0 is on top.
        let mut cursor = sp;
        let mut args: Vec<Val> = Vec::new();
        for i in 0..usize::from(arg_count) {
            let cells = params.get(i).map_or(1, |t| param_cells(*t));
            let v = if cells == 1 {
                st.get(cursor - 1)
            } else {
                Val::Unknown(DynReason::Computed)
            };
            args.push(v);
            cursor -= cells;
        }
        let mut site_ix = None;
        let mut ret_val: Option<Val> = None;
        if let Some(spec) = self.table.effects.get(&id).cloned() {
            let slot_args: Vec<Val> = spec
                .slots
                .iter()
                .map(|&s| {
                    if s < args.len() {
                        args[s].clone()
                    } else {
                        self.default_arg(id, s)
                    }
                })
                .collect();
            self.sites.push(RawSite {
                offset,
                id,
                sub,
                args: slot_args,
                compares: Vec::new(),
                param_compares: Vec::new(),
                tags: Vec::new(),
                param_is: st.param_is.clone(),
            });
            site_ix = Some(self.sites.len() - 1);
            if spec.kind == EffectKind::GlobalRead {
                ret_val = site_ix.map(Val::GlobalRead);
            } else if spec.kind == EffectKind::ItemInSlot {
                ret_val = site_ix.map(Val::ItemRead);
            }
        } else if self.table.by_tag.contains(&id) {
            ret_val = Some(match args.first() {
                Some(Val::Str(t)) => Val::ObjectTag(t.clone()),
                _ => Val::Unknown(DynReason::EngineCall),
            });
        } else if self.table.get_tag == Some(id) {
            ret_val = Some(match args.first() {
                Some(Val::ItemRead(n)) => Val::ItemTag(*n),
                _ => Val::Unknown(DynReason::EngineCall),
            });
        } else if self.table.module_object == Some(id) {
            ret_val = Some(Val::Module);
        } else if self.table.script_parameter == Some(id) {
            ret_val = Some(match args.first() {
                Some(Val::Int(n)) => Val::ScriptParam(*n),
                _ => Val::Unknown(DynReason::EngineCall),
            });
        } else if self.table.script_string_parameter == Some(id) {
            ret_val = Some(Val::ScriptStringParam);
        }
        let _ = site_ix;
        // The result replaces the arguments: it lands at the lowest popped cell.
        let n_ret = ret_cells(ret);
        for i in 0..n_ret {
            let v = match (&ret_val, i) {
                (Some(v), 0) => v.clone(),
                _ => Val::Unknown(DynReason::EngineCall),
            };
            st.put(cursor + i, v);
        }
    }

    // -----------------------------------------------------------------------
    // Resolution of parameters across call sites
    // -----------------------------------------------------------------------

    fn resolve(&self, v: &Val, sub: u32, depth: usize, seen: &mut Vec<(u32, i64)>) -> ArgValue {
        match v {
            Val::Below(k) => {
                if depth >= MAX_RESOLVE_DEPTH || seen.contains(&(sub, *k)) {
                    return ArgValue::Dynamic(DynReason::Parameter);
                }
                let callers: Vec<&CallRec> =
                    self.calls.iter().filter(|c| c.callee == sub).collect();
                if callers.is_empty() {
                    return ArgValue::Dynamic(DynReason::Parameter);
                }
                seen.push((sub, *k));
                let mut consts: BTreeSet<Const> = BTreeSet::new();
                let mut dynamic: Option<DynReason> = None;
                for c in callers {
                    let idx = usize::try_from(-*k - 1).unwrap_or(usize::MAX);
                    let cell = c
                        .cells
                        .get(idx)
                        .cloned()
                        .unwrap_or(Val::Unknown(DynReason::Parameter));
                    match self.resolve(&cell, c.in_sub, depth + 1, seen) {
                        ArgValue::Const(x) => {
                            consts.insert(x);
                        }
                        ArgValue::OneOf(xs) => consts.extend(xs),
                        ArgValue::Partial(xs, r) => {
                            consts.extend(xs);
                            dynamic.get_or_insert(r);
                        }
                        ArgValue::Dynamic(r) => {
                            dynamic.get_or_insert(r);
                        }
                    }
                }
                seen.pop();
                if consts.len() > MAX_ALTERNATIVES {
                    return ArgValue::Dynamic(DynReason::Parameter);
                }
                finish(consts, dynamic)
            }
            Val::Unknown(r) => ArgValue::Dynamic(*r),
            Val::Alt(cs, d) => {
                let consts: BTreeSet<Const> = cs.iter().filter_map(Val::to_const).collect();
                finish(consts, *d)
            }
            Val::GlobalRead(_) | Val::ItemRead(_) | Val::ItemTag(_) | Val::ParamEquals(..) => {
                ArgValue::Dynamic(DynReason::EngineCall)
            }
            Val::ScriptGlobal(j) => {
                if depth >= MAX_RESOLVE_DEPTH || self.global_writes.contains(j) {
                    return ArgValue::Dynamic(DynReason::GlobalVariable);
                }
                match &self.frame {
                    Some(f) => match f.cells.get(&(f.bp + j)) {
                        Some(cell) => self.resolve(cell, f.sub, depth + 1, seen),
                        None => ArgValue::Dynamic(DynReason::GlobalVariable),
                    },
                    None => ArgValue::Dynamic(DynReason::GlobalVariable),
                }
            }
            other => match other.to_const() {
                Some(c) => ArgValue::Const(c),
                None => ArgValue::Dynamic(DynReason::Unresolved),
            },
        }
    }
}

fn finish(consts: BTreeSet<Const>, dynamic: Option<DynReason>) -> ArgValue {
    let v: Vec<Const> = consts.into_iter().collect();
    match (v.len(), dynamic) {
        (0, Some(r)) => ArgValue::Dynamic(r),
        (0, None) => ArgValue::Dynamic(DynReason::Unresolved),
        (1, None) => ArgValue::Const(v.into_iter().next().unwrap_or(Const::Int(0))),
        (_, None) => ArgValue::OneOf(v),
        (_, Some(r)) => ArgValue::Partial(v, r),
    }
}

/// Analyse one decoded script.
///
/// Never panics; a script the analysis cannot follow yields dynamic
/// arguments, counted in [`ScriptStats::opaque_subroutines`].
#[must_use]
pub fn analyze(ncs: &Ncs, registry: &ActionRegistry, table: &EffectTable) -> ScriptEffects {
    let mut an = Analyzer::new(ncs, registry, table);
    let subs = ncs.subroutines();
    let resume_of: BTreeMap<u32, u32> = subs
        .iter()
        .filter(|s| s.stored_state)
        .map(|s| (s.entry, s.entry.saturating_sub(16)))
        .collect();
    // Shapes first (callee depth), so JSR effects are known.
    for s in &subs {
        if !s.stored_state || s.called {
            an.shape(s.entry);
        }
    }
    for s in &subs {
        let init = if let Some(store) = resume_of.get(&s.entry).filter(|_| s.stored_state) {
            match an.snapshots.get(store) {
                Some(snap) => State {
                    sp: snap.sp,
                    map: snap.map.clone(),
                    floor: None,
                    param_is: snap.param_is.clone(),
                    branch: None,
                },
                None => State {
                    sp: None,
                    map: BTreeMap::new(),
                    floor: None,
                    param_is: ParamIs::new(),
                    branch: None,
                },
            }
        } else {
            State {
                sp: Some(0),
                map: BTreeMap::new(),
                floor: Some(0),
                param_is: ParamIs::new(),
                branch: None,
            }
        };
        an.run_sub(s.entry, init);
    }

    let mut effects = Vec::with_capacity(an.sites.len());
    for site in &an.sites {
        let Some(spec) = table.effects.get(&site.id) else {
            continue;
        };
        let args = site
            .args
            .iter()
            .map(|v| an.resolve(v, site.sub, 0, &mut Vec::new()))
            .collect();
        effects.push(Effect {
            offset: site.offset,
            kind: spec.kind,
            routine: spec.name,
            args,
            compares: site.compares.clone(),
            param_compares: site.param_compares.clone(),
            tags: site.tags.clone(),
            param_is: site.param_is.clone(),
        });
    }
    effects.sort_by_key(|e| e.offset);
    let action_calls = ncs
        .instructions
        .iter()
        .filter(|i| i.opcode == Opcode::Action)
        .count() as u64;
    let mut opaque_reasons: BTreeMap<&'static str, u64> = BTreeMap::new();
    for (entry, why) in &an.opaque {
        if subs.iter().any(|s| s.entry == *entry) {
            *opaque_reasons.entry(*why).or_default() += 1;
        }
    }
    let opaque = opaque_reasons.values().sum();
    let depth_conflicts = an.shapes.values().map(|s| u64::from(s.conflicts)).sum();
    ScriptEffects {
        effects,
        stats: ScriptStats {
            instructions: ncs.instructions.len() as u64,
            action_calls,
            subroutines: subs.len() as u64,
            opaque_subroutines: opaque,
            opaque_reasons,
            depth_conflicts,
        },
    }
}
