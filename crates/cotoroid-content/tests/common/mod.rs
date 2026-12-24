// SPDX-License-Identifier: GPL-3.0-or-later

//! Shared helpers for the plot-graph tests: a synthetic `nwscript.nss`, a
//! small NCS assembler with labels, GFF builders and an in-memory install
//! with one resource stack per module. Everything here is invented; nothing
//! comes from game content.

#![allow(dead_code, unreachable_pub, clippy::unwrap_used)]

use std::collections::BTreeMap;
use std::sync::Arc;

use cotoroid_content::ContentError;
use cotoroid_content::plot::ModuleSwitch;
use cotoroid_formats::dlg::{Dlg, DlgLink, DlgNode};
use cotoroid_formats::gff::{FileType, Gff, ResRef as GffResRef, Struct, Value};
use cotoroid_formats::jrl::{Jrl, JrlCategory, JrlEntry};
use cotoroid_formats::ncs::{Instruction, Ncs, Opcode, Operands};
use cotoroid_ncs::ActionRegistry;
use cotoroid_resources::{
    MemoryProvider, ModuleProviders, ProviderKind, ResRef, ResourceManager, SharedProvider,
};

/// A synthetic declaration file. The routine names are the documented API
/// names the analysis looks for; the declarations are minimal and invented,
/// and routine ids are the declaration order of this file.
pub const NSS: &str = "\
// SPDX-License-Identifier: GPL-3.0-or-later
// Synthetic registry for the plot-graph tests. Not game content.
int FALSE = 0;
int TRUE = 1;
int OBJECT_TYPE_CREATURE = 1;
void SetGlobalNumber(string sName, int nValue);
int GetGlobalNumber(string sName);
void SetGlobalBoolean(string sName, int nValue);
int GetGlobalBoolean(string sName);
void AddJournalQuestEntry(string sTag, int nState, int bOverride = FALSE);
void RemoveJournalQuestEntry(string sTag);
int GetJournalEntry(string sTag);
void StartNewModule(string sModule, string sWaypoint = \"\");
void ExecuteScript(string sScript, object oTarget, int nVar = -1);
object GetObjectByTag(string sTag, int nNth = 0);
int GetLocalNumber(object oObject, int nIndex);
void SetLocalNumber(object oObject, int nIndex, int nValue);
void ActionStartConversation(object oObject, string sDialog = \"\");
void DelayCommand(float fSeconds, action aWork);
object GetFirstPC();
string GetTag(object oObject);
int Random(int nMax);
object CreateObject(int nType, string sTemplate, location lWhere, int bAnimate = FALSE);
location GetLocation(object oObject);
object GetModule();
void NoOp();
int GetIsObjectValid(object oObject);
void GivePlotXP(string sPlot, int nPercent);
object GetItemInSlot(int nInventorySlot, object oCreature);
object GetItemPossessedBy(object oCreature, string sItemTag);
void ActionAttack(object oAttackee, int bPassive = FALSE);
void OpenStore(object oStore, object oPC, int nBonusMarkUp = 0, int nBonusMarkDown = 0);
void ChangeToStandardFaction(object oCreatureToChange, int nStandardFaction);
void ShowGalaxyMap(int nPlanet);
void ShowPartySelectionGUI(string sExitScript = \"\", int nForceNPC1 = -1, int nForceNPC2 = -1);
effect EffectHeal(int nDamageToHeal);
void ShowUpgradeScreen(int nItem);
int STANDARD_FACTION_HOSTILE_1 = 1;
int STANDARD_FACTION_FRIENDLY_1 = 4;
int STANDARD_FACTION_NEUTRAL = 5;
void SetLocked(object oTarget, int bLocked);
void ActionUnlockObject(object oTarget);
void ActionOpenDoor(object oDoor);
effect EffectDamage(int nDamageAmount, int nDamageType = 8, int nDamagePower = 0);
object GetFirstObjectInShape(int nShape, float fSize, location lTarget, int bLineOfSight, int nObjectFilter, vector vOrigin);
void DestroyObject(object oDestroy, float fDelay = 0.0, int bNoFade = FALSE, float fDelayUntilFade = 0.0);
int GetScriptParameter(int nIndex);
void SetLocalBoolean(object oObject, int nIndex, int nValue);
int GetLocalBoolean(object oObject, int nIndex);
string GetScriptStringParameter();
int GetHasSkill(int nSkill, object oCreature);
void ModifyInfluence(int nNPC, int nModifier);
int ALIGNMENT_LIGHT_SIDE = 2;
int ALIGNMENT_DARK_SIDE = 3;
void AdjustAlignment(object oSubject, int nAlignment, int nShift, int bDontModifyNPCs = FALSE);
";

/// The synthetic registry.
pub fn registry() -> ActionRegistry {
    ActionRegistry::from_nss_bytes(NSS.as_bytes()).unwrap()
}

/// A routine id by name.
pub fn rid(reg: &ActionRegistry, name: &str) -> u16 {
    reg.routine_by_name(name).unwrap().id
}

// ---------------------------------------------------------------------------
// Assembler
// ---------------------------------------------------------------------------

/// One assembler item.
#[derive(Debug, Clone)]
pub enum A {
    /// An instruction.
    Op(Opcode, Operands),
    /// A label for the next instruction.
    Label(&'static str),
    /// A jump (`JMP`, `JSR`, `JZ`, `JNZ`) to a label.
    Jump(Opcode, &'static str),
}

/// Assemble with labels; jump distances are filled in.
pub fn asm(items: &[A]) -> Ncs {
    let mut labels: BTreeMap<&str, u32> = BTreeMap::new();
    let mut offset = 13u32;
    let mut sizes = Vec::new();
    for it in items {
        match it {
            A::Label(l) => {
                labels.insert(l, offset);
            }
            A::Op(op, operands) => {
                let ins = Instruction {
                    offset,
                    opcode: *op,
                    operands: operands.clone(),
                };
                sizes.push(ins.encoded_len());
                offset += u32::try_from(ins.encoded_len()).unwrap();
            }
            A::Jump(op, _) => {
                let ins = Instruction {
                    offset,
                    opcode: *op,
                    operands: Operands::Jump(0),
                };
                sizes.push(ins.encoded_len());
                offset += u32::try_from(ins.encoded_len()).unwrap();
            }
        }
    }
    let mut ops = Vec::new();
    let mut at = 13u32;
    let mut k = 0usize;
    for it in items {
        match it {
            A::Label(_) => {}
            A::Op(op, operands) => {
                ops.push((*op, operands.clone()));
                at += u32::try_from(sizes[k]).unwrap();
                k += 1;
            }
            A::Jump(op, l) => {
                let target = labels[l];
                let d = i64::from(target) - i64::from(at);
                ops.push((*op, Operands::Jump(i32::try_from(d).unwrap())));
                at += u32::try_from(sizes[k]).unwrap();
                k += 1;
            }
        }
    }
    Ncs::assemble(ops).unwrap()
}

/// `CONSTI`.
pub fn ci(v: i32) -> A {
    A::Op(Opcode::ConstI, Operands::Int(v))
}

/// `CONSTF`.
pub fn cf(v: f32) -> A {
    A::Op(Opcode::ConstF, Operands::Float(v.to_bits()))
}

/// `CONSTS`.
pub fn cs(s: &str) -> A {
    A::Op(Opcode::ConstS, Operands::Str(s.as_bytes().to_vec()))
}

/// `CONSTO`.
pub fn co(v: i32) -> A {
    A::Op(Opcode::ConstO, Operands::Object(v))
}

/// An instruction without operands.
pub fn op(o: Opcode) -> A {
    A::Op(o, Operands::None)
}

/// `CPTOPSP offset(bytes) 4`.
pub fn cptop(off: i32) -> A {
    A::Op(
        Opcode::CpTopSp,
        Operands::Stack {
            offset: off,
            size: 4,
        },
    )
}

/// `CPDOWNSP offset(bytes) 4`.
pub fn cpdown(off: i32) -> A {
    A::Op(
        Opcode::CpDownSp,
        Operands::Stack {
            offset: off,
            size: 4,
        },
    )
}

/// `MOVSP offset(bytes)`.
pub fn movsp(off: i32) -> A {
    A::Op(Opcode::MovSp, Operands::Offset(off))
}

/// `ACTION name argc`.
pub fn act(reg: &ActionRegistry, name: &str, argc: u8) -> A {
    A::Op(
        Opcode::Action,
        Operands::Action {
            routine: rid(reg, name),
            arg_count: argc,
        },
    )
}

/// A whole script: `JSR main; RETN; main: <body>; RETN`.
pub fn script(body: &[A]) -> Ncs {
    let mut items = vec![
        A::Jump(Opcode::Jsr, "main"),
        op(Opcode::Retn),
        A::Label("main"),
    ];
    items.extend_from_slice(body);
    items.push(op(Opcode::Retn));
    asm(&items)
}

/// `SetGlobalNumber(name, value)`.
pub fn set_global(reg: &ActionRegistry, name: &str, v: i32) -> Vec<A> {
    vec![ci(v), cs(name), act(reg, "SetGlobalNumber", 2)]
}

/// `GetGlobalNumber(name)` with the result dropped.
pub fn get_global(reg: &ActionRegistry, name: &str) -> Vec<A> {
    vec![cs(name), act(reg, "GetGlobalNumber", 1), movsp(-4)]
}

/// `AddJournalQuestEntry(tag, entry)`.
pub fn add_journal(reg: &ActionRegistry, tag: &str, entry: i32) -> Vec<A> {
    vec![ci(entry), cs(tag), act(reg, "AddJournalQuestEntry", 2)]
}

/// `StartNewModule(module, waypoint)`.
pub fn start_module(reg: &ActionRegistry, module: &str, wp: &str) -> Vec<A> {
    vec![cs(wp), cs(module), act(reg, "StartNewModule", 2)]
}

/// `ExecuteScript(name, OBJECT_SELF)`.
pub fn exec_script(reg: &ActionRegistry, name: &str) -> Vec<A> {
    vec![co(0), cs(name), act(reg, "ExecuteScript", 2)]
}

/// `ActionStartConversation(OBJECT_SELF, name)`.
pub fn start_dialogue(reg: &ActionRegistry, name: &str) -> Vec<A> {
    vec![cs(name), co(0), act(reg, "ActionStartConversation", 2)]
}

/// The encoded bytes of a script.
pub fn bytes(n: &Ncs) -> Vec<u8> {
    n.to_bytes().unwrap()
}

// ---------------------------------------------------------------------------
// GFF builders
// ---------------------------------------------------------------------------

fn resref(s: &str) -> Value {
    Value::ResRef(GffResRef::new(s))
}

fn st(fields: Vec<(&str, Value)>) -> Struct {
    let mut s = Struct::new(0);
    for (l, v) in fields {
        s.push(l, v);
    }
    s
}

fn gff(tag: &str, fields: Vec<(&str, Value)>) -> Vec<u8> {
    let mut g = Gff::new(FileType::from_tag(tag).unwrap());
    let mut s = st(fields);
    s.id = u32::MAX;
    g.root = s;
    g.to_bytes().unwrap()
}

/// `module.ifo` with the given areas and module scripts.
pub fn ifo(areas: &[&str], scripts: &[(&str, &str)]) -> Vec<u8> {
    let list = Value::List(
        areas
            .iter()
            .map(|a| st(vec![("Area_Name", resref(a))]))
            .collect(),
    );
    let mut fields = vec![
        (
            "Mod_Entry_Area",
            resref(areas.first().copied().unwrap_or("")),
        ),
        ("Mod_Entry_X", Value::Float(0.0)),
        ("Mod_Entry_Y", Value::Float(0.0)),
        ("Mod_Entry_Z", Value::Float(0.0)),
        ("Mod_Entry_Dir_X", Value::Float(1.0)),
        ("Mod_Entry_Dir_Y", Value::Float(0.0)),
        ("Mod_Area_list", list),
    ];
    for (l, s) in scripts {
        fields.push((l, resref(s)));
    }
    gff("IFO ", fields)
}

/// An area file with scripts.
pub fn are(scripts: &[(&str, &str)]) -> Vec<u8> {
    let mut fields = vec![
        ("Tag", Value::ExoString("AREA".into())),
        (
            "Name",
            Value::LocString(cotoroid_formats::gff::LocString {
                strref: Some(0),
                substrings: Vec::new(),
            }),
        ),
    ];
    for (l, s) in scripts {
        fields.push((l, resref(s)));
    }
    gff("ARE ", fields)
}

/// One placed object of a GIT.
#[derive(Debug, Clone, Default)]
pub struct Obj {
    /// `Creature List`, `Door List`, `WaypointList`, `TriggerList`, ...
    pub list: &'static str,
    /// `TemplateResRef`.
    pub template: &'static str,
    /// `Tag` (may be empty).
    pub tag: &'static str,
    /// `LinkedToModule`.
    pub link_module: &'static str,
    /// `LinkedTo`.
    pub link_to: &'static str,
}

/// A GIT with these objects.
pub fn git(objects: &[Obj]) -> Vec<u8> {
    let mut lists: BTreeMap<&'static str, Vec<Struct>> = BTreeMap::new();
    for o in objects {
        let door = matches!(o.list, "Door List" | "Placeable List");
        let mut fields = vec![("TemplateResRef", resref(o.template))];
        if !o.tag.is_empty() {
            fields.push(("Tag", Value::ExoString(o.tag.into())));
        }
        if door {
            fields.push(("Bearing", Value::Float(0.0)));
            fields.push(("X", Value::Float(0.0)));
            fields.push(("Y", Value::Float(0.0)));
            fields.push(("Z", Value::Float(0.0)));
        } else {
            fields.push(("XPosition", Value::Float(0.0)));
            fields.push(("YPosition", Value::Float(0.0)));
            fields.push(("ZPosition", Value::Float(0.0)));
            if matches!(o.list, "Creature List" | "WaypointList" | "TriggerList") {
                fields.push(("XOrientation", Value::Float(1.0)));
                fields.push(("YOrientation", Value::Float(0.0)));
            }
        }
        if !o.link_module.is_empty() {
            fields.push(("LinkedToModule", resref(o.link_module)));
            fields.push(("LinkedTo", Value::ExoString(o.link_to.into())));
            fields.push(("LinkedToFlags", Value::Byte(2)));
        }
        lists.entry(o.list).or_default().push(st(fields));
    }
    let order = [
        "Creature List",
        "Door List",
        "Placeable List",
        "WaypointList",
        "TriggerList",
        "SoundList",
        "Encounter List",
        "StoreList",
    ];
    let mut fields = Vec::new();
    for l in order {
        if let Some(v) = lists.remove(l) {
            fields.push((l, Value::List(v)));
        }
    }
    gff("GIT ", fields)
}

/// A blueprint (any kind) with a tag, scripts and a conversation. The
/// plot builder reads blueprints as raw GFF, so this is enough.
pub fn blueprint(
    file_type: &str,
    tag: &str,
    scripts: &[(&str, &str)],
    conversation: &str,
) -> Vec<u8> {
    let mut fields = vec![("Tag", Value::ExoString(tag.into()))];
    for (l, s) in scripts {
        fields.push((l, resref(s)));
    }
    if !conversation.is_empty() {
        fields.push(("Conversation", resref(conversation)));
    }
    gff(file_type, fields)
}

/// An item template with a tag and a price, a plot item or not.
pub fn priced_item(tag: &str, cost: u32, plot: bool) -> Vec<u8> {
    gff(
        "UTI ",
        vec![
            ("Tag", Value::ExoString(tag.into())),
            ("Cost", Value::Dword(cost)),
            ("Plot", Value::Byte(u8::from(plot))),
        ],
    )
}

/// A link to node `index`, optionally conditional.
pub fn link(index: u32, cond: &str) -> DlgLink {
    DlgLink {
        index: Some(index),
        active: (!cond.is_empty()).then(|| GffResRef::new(cond)),
        ..DlgLink::default()
    }
}

/// A creature or placeable blueprint that carries items: `pack` in its
/// `ItemList`, `worn` in its `Equip_ItemList`, each a template resref.
pub fn carrier(file_type: &str, tag: &str, pack: &[&str], worn: &[&str]) -> Vec<u8> {
    let list = |label: &str, items: &[&str]| {
        Value::List(items.iter().map(|i| st(vec![(label, resref(i))])).collect())
    };
    gff(
        file_type,
        vec![
            ("Tag", Value::ExoString(tag.into())),
            ("ItemList", list("InventoryRes", pack)),
            ("Equip_ItemList", list("EquippedRes", worn)),
        ],
    )
}

/// A conversation node.
pub fn node(action: &str, quest: Option<(&str, u32)>, links: Vec<DlgLink>, entry: bool) -> DlgNode {
    let mut n = DlgNode {
        script: (!action.is_empty()).then(|| GffResRef::new(action)),
        quest: quest.map(|(t, _)| t.to_owned()),
        quest_entry: quest.map(|(_, e)| e),
        ..DlgNode::default()
    };
    if entry {
        n.reply_links = Some(links);
    } else {
        n.entry_links = Some(links);
    }
    n
}

/// A conversation file from entries, replies and starting links.
pub fn dlg(entries: Vec<DlgNode>, replies: Vec<DlgNode>, starting: Vec<DlgLink>) -> Vec<u8> {
    let d = Dlg {
        entries,
        replies,
        starting,
        ..Dlg::default()
    };
    d.to_bytes().unwrap()
}

/// A journal: `(tag, [(entry id, end)])`.
pub fn jrl(cats: &[(&str, &[(u32, bool)])]) -> Vec<u8> {
    let categories = cats
        .iter()
        .map(|(tag, entries)| JrlCategory {
            tag: Some((*tag).to_owned()),
            entries: entries
                .iter()
                .map(|(id, end)| JrlEntry {
                    id: Some(*id),
                    end: Some(u16::from(*end)),
                    ..JrlEntry::default()
                })
                .collect(),
            ..JrlCategory::default()
        })
        .collect();
    Jrl {
        categories,
        ..Jrl::default()
    }
    .to_bytes()
    .unwrap()
}

// ---------------------------------------------------------------------------
// The install
// ---------------------------------------------------------------------------

/// An in-memory install: shared layers plus one capsule per module.
pub struct Install {
    mgr: ResourceManager,
    modules: BTreeMap<ResRef, ModuleProviders>,
}

/// Resources of the shared layers: `(layer, name.ext, bytes)`.
pub type Shared<'a> = &'a [(ProviderKind, &'a str, Vec<u8>)];

impl Install {
    /// An install with the synthetic registry and journal in the chitin
    /// layer and the given further shared resources.
    pub fn new(journal: Vec<u8>, shared: Shared<'_>) -> Self {
        let mut layers: BTreeMap<ProviderKind, Vec<SharedProvider>> = BTreeMap::new();
        let mut by_kind: BTreeMap<ProviderKind, MemoryProvider> = BTreeMap::new();
        let mut put = |kind: ProviderKind, name: &str, bytes: Vec<u8>| {
            let p = by_kind
                .entry(kind)
                .or_insert_with(|| MemoryProvider::new(format!("{kind}"), kind));
            p.push(cotoroid_resources::ResourceKey::parse(name).unwrap(), bytes);
        };
        put(
            ProviderKind::Chitin,
            "nwscript.nss",
            NSS.as_bytes().to_vec(),
        );
        put(ProviderKind::Chitin, "global.jrl", journal);
        for (k, n, b) in shared {
            put(*k, n, b.clone());
        }
        for (k, p) in by_kind {
            let p: SharedProvider = Arc::new(p);
            layers.insert(k, vec![p]);
        }
        Self {
            mgr: ResourceManager::from_layers(layers).unwrap(),
            modules: BTreeMap::new(),
        }
    }

    /// Add a module whose capsule holds `entries`.
    pub fn module(&mut self, name: &str, entries: Vec<(&str, Vec<u8>)>) -> &mut Self {
        let mut p = MemoryProvider::new(format!("module:{name}.mod"), ProviderKind::ModuleCapsule);
        for (n, b) in entries {
            p.push(cotoroid_resources::ResourceKey::parse(n).unwrap(), b);
        }
        let p: SharedProvider = Arc::new(p);
        self.modules.insert(
            ResRef::new(name).unwrap(),
            ModuleProviders {
                capsules: vec![p],
                lips: Vec::new(),
            },
        );
        self
    }
}

impl ModuleSwitch for Install {
    fn manager(&self) -> &ResourceManager {
        &self.mgr
    }

    fn module_names(&self) -> Result<Vec<ResRef>, ContentError> {
        Ok(self.modules.keys().copied().collect())
    }

    fn enter(&mut self, module: Option<&ResRef>) -> Result<(), ContentError> {
        match module {
            None => self.mgr.set_module(None)?,
            Some(m) => {
                let p = self
                    .modules
                    .get(m)
                    .cloned()
                    .ok_or_else(|| ContentError::UnknownModule(m.to_string()))?;
                self.mgr.set_module(Some(p))?;
            }
        }
        Ok(())
    }
}
