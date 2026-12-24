// SPDX-License-Identifier: GPL-3.0-or-later

//! Finding the templates scripts can create objects from (ADR-0012
//! amendment 5, `specs/scheduler.md` section 15).
//!
//! The programs of a world are immutable after the load, and so is
//! everything a created object needs (its template, model, hook scripts and
//! conversation). `CreateObject(nObjectType, sTemplate, lLocation, ...)`
//! therefore works on a closed set, found the way `ExecuteScript` targets
//! and `CreateItemOnObject` templates are:
//!
//! * a call site whose type and template are string and integer constants
//!   (`ConstS`, `ConstI` just before the `ACTION`: arguments are pushed last
//!   first, so the first argument is the last instruction before the call)
//!   names one template of that object type;
//! * a program with a `CreateObject` site whose arguments are not both
//!   constants (a template chosen by an `if`, a type passed in a variable)
//!   has every other string constant of the program probed: a name the
//!   stack holds as a creature or placeable template is taken too, and so
//!   is the constant with one digit appended when the constant itself is
//!   not a template and does not end in a digit (a name built as
//!   `"prefix" + IntToString(n)`), and so are the names joined from its
//!   constants around an underscore: a constant ending in `_` and/or one
//!   starting with `_` around any other (`"prefix_" + name + "_suffix"`),
//!   and so is every template that ends in a constant starting with `_`
//!   that has a letter (`GetTag(oObject) + "_suffix"`: the front of the name
//!   is known only at run time);
//! * the hook scripts and the conversation of every template found are
//!   loaded in turn, and the scripts they name are scanned again, to a
//!   fixpoint.
//!
//! A template no program holds a constant for cannot be found without running
//! the script: its `CreateObject` is refused and counted at run time.
//!
//! Nothing here names a module, tag or resref of the game.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use cotoroid_formats::blueprint::Blueprint;
use cotoroid_formats::ncs::{Opcode, Operands};
use cotoroid_formats::scripthooks::script_fields;
use cotoroid_ncs::ActionRegistry;
use cotoroid_ncs::vm::Program;
use cotoroid_protocol::EntityKind;

use super::install::{ScriptContent, fired_hook, hook_owner};

/// The object kinds `CreateObject` can make from a template.
pub(crate) fn createable(kind: EntityKind) -> bool {
    matches!(kind, EntityKind::Creature | EntityKind::Placeable)
}

/// The `OBJECT_TYPE_*` numbers of the profile's `nwscript.nss`, by the kind
/// they name.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ObjectTypes {
    pub(crate) creature: i32,
    pub(crate) item: i32,
    pub(crate) placeable: i32,
    pub(crate) waypoint: i32,
    pub(crate) store: i32,
}

impl ObjectTypes {
    /// Reads the constants by name; the K1 values stand in for a registry
    /// that lacks one (the synthetic declaration files declare them).
    pub(crate) fn from_registry(registry: &ActionRegistry) -> Self {
        let read = |name: &str, fallback: i32| match registry.resolve_const(name) {
            Some(cotoroid_ncs::ConstValue::Int(v)) => *v,
            _ => fallback,
        };
        Self {
            creature: read("OBJECT_TYPE_CREATURE", 1),
            item: read("OBJECT_TYPE_ITEM", 2),
            placeable: read("OBJECT_TYPE_PLACEABLE", 64),
            waypoint: read("OBJECT_TYPE_WAYPOINT", 32),
            store: read("OBJECT_TYPE_STORE", 128),
        }
    }

    /// The entity kind of an `OBJECT_TYPE_*` value, when `CreateObject` can
    /// make one from a template (or a tag, for a waypoint).
    pub(crate) fn kind(&self, value: i32) -> Option<EntityKind> {
        if value == self.creature {
            Some(EntityKind::Creature)
        } else if value == self.placeable {
            Some(EntityKind::Placeable)
        } else if value == self.waypoint {
            Some(EntityKind::Waypoint)
        } else {
            None
        }
    }
}

/// What the scan of the loaded programs found (names and counts only).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SpawnLoadReport {
    /// `CreateObject` call sites in the loaded programs.
    pub sites: usize,
    /// Of those, with a constant type and a constant template.
    pub sites_constant: usize,
    /// Of those, creating an item (a floor item: its template is read by
    /// the item loader, ADR-0025 amendment 16).
    pub sites_item: usize,
    /// Of those, creating a store (not built).
    pub sites_store: usize,
    /// Of those, creating a waypoint (made from a tag, no template).
    pub sites_waypoint: usize,
    /// Sites whose type or template is not a constant.
    pub sites_computed: usize,
    /// Distinct creature and placeable templates found (constant sites and
    /// probes).
    pub templates: usize,
    /// Of those, found by probing the constants of a program with a
    /// computed site.
    pub probe_hits: usize,
    /// Of those, found as a probed constant with one digit appended (a
    /// template name the script builds from a prefix and a number).
    pub prefix_hits: usize,
    /// Of those, found as another constant of the program between a
    /// constant that ends in `_` and/or one that starts with `_` (a template
    /// name the script builds as `"prefix_" + name + "_suffix"`).
    pub affix_hits: usize,
    /// Of those, found only by their ending: a constant that starts with
    /// `_` after a name known at run time (`GetTag(oObject) + "_suffix"`).
    pub suffix_hits: usize,
    /// Constants looked up as templates.
    pub probed: usize,
    /// Templates named by a constant site that the stack does not hold.
    pub missing: Vec<String>,
    /// Hook scripts of the templates that were newly loaded.
    pub scripts_loaded: usize,
    /// Hook scripts of the templates that the stack does not hold.
    pub scripts_missing: Vec<String>,
    /// Hook scripts that did not decode.
    pub scripts_unreadable: Vec<String>,
}

/// One template found: its kind, its resref and its parsed blueprint.
#[derive(Debug, Clone)]
pub(crate) struct Spawnable {
    pub(crate) kind: EntityKind,
    pub(crate) name: String,
    pub(crate) blueprint: Blueprint,
}

/// The scan's state across rounds.
#[derive(Default)]
pub(crate) struct SpawnScan {
    scanned: BTreeSet<String>,
    /// Templates found, by `(kind, name)`.
    pub(crate) found: BTreeMap<(EntityKind, String), Blueprint>,
    absent: BTreeSet<(EntityKind, String)>,
    probed: BTreeSet<String>,
    /// Conversations the templates name (lowercase).
    pub(crate) conversations: BTreeSet<String>,
    pub(crate) report: SpawnLoadReport,
    /// The creature templates encounters name (ADR-0053). Their scripts and
    /// conversations load like those of any template, but they are not
    /// `CreateObject` templates unless a script names them.
    encounter_roots: BTreeSet<(EntityKind, String)>,
    /// Templates a script names, found by a constant site or a probe.
    script_named: BTreeSet<(EntityKind, String)>,
}

fn is_resref_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'-'
}

fn template_key(raw: &[u8]) -> String {
    String::from_utf8_lossy(raw).trim().to_ascii_lowercase()
}

/// A `CreateObject` site of a program.
enum Site {
    /// Type and template are constants.
    Constant(i32, String),
    /// Anything else.
    Computed,
}

fn sites(program: &Program, routine: u16) -> Vec<Site> {
    let ins = program.instructions();
    let mut out = Vec::new();
    for (i, x) in ins.iter().enumerate() {
        let Operands::Action { routine: r, .. } = &x.operands else {
            continue;
        };
        if x.opcode != Opcode::Action || *r != routine {
            continue;
        }
        let at = |back: usize| i.checked_sub(back).and_then(|p| ins.get(p));
        let site = match (at(2), at(1)) {
            (Some(t), Some(k)) => match (&t.opcode, &t.operands, &k.opcode, &k.operands) {
                (Opcode::ConstS, Operands::Str(s), Opcode::ConstI, Operands::Int(v)) => {
                    Site::Constant(*v, template_key(s))
                }
                _ => Site::Computed,
            },
            _ => Site::Computed,
        };
        out.push(site);
    }
    out
}

/// The string constants of a program (lowercase, trimmed).
fn string_constants(program: &Program) -> BTreeSet<String> {
    program
        .instructions()
        .iter()
        .filter_map(|x| match (&x.opcode, &x.operands) {
            (Opcode::ConstS, Operands::Str(s)) => Some(template_key(s)),
            _ => None,
        })
        .collect()
}

impl SpawnScan {
    /// One round: scans the programs not scanned yet for `CreateObject`
    /// sites, reads the templates they name and loads their hook scripts
    /// into `programs`. Returns whether anything was added (a program or a
    /// conversation), so the caller loops until nothing is.
    pub(crate) fn round(
        &mut self,
        routine: u16,
        types: &ObjectTypes,
        programs: &mut BTreeMap<String, Arc<Program>>,
        content: &mut dyn ScriptContent,
    ) -> bool {
        let todo: Vec<(String, Arc<Program>)> = programs
            .iter()
            .filter(|(n, _)| !self.scanned.contains(*n))
            .map(|(n, p)| (n.clone(), p.clone()))
            .collect();
        let mut wanted: BTreeSet<(EntityKind, String)> = BTreeSet::new();
        let mut probe_from: Vec<Arc<Program>> = Vec::new();
        for (name, program) in &todo {
            self.scanned.insert(name.clone());
            let mut computed = false;
            for site in sites(program, routine) {
                self.report.sites += 1;
                match site {
                    Site::Constant(ty, template) if !template.is_empty() => {
                        self.report.sites_constant += 1;
                        if ty == types.item {
                            self.report.sites_item += 1;
                        } else if ty == types.store {
                            self.report.sites_store += 1;
                        } else if ty == types.waypoint {
                            self.report.sites_waypoint += 1;
                        } else if let Some(kind) = types.kind(ty)
                            && createable(kind)
                        {
                            self.script_named.insert((kind, template.clone()));
                            wanted.insert((kind, template));
                        } else {
                            // A type the call cannot make: nothing to load.
                            self.report.sites_computed += 1;
                        }
                    }
                    _ => {
                        self.report.sites_computed += 1;
                        computed = true;
                    }
                }
            }
            if computed {
                probe_from.push(program.clone());
            }
        }
        let mut added = false;
        for key in wanted {
            let known = self.found.contains_key(&key) || self.absent.contains(&key);
            if !known && !self.take(&key.0, &key.1, content) {
                self.report.missing.push(key.1.clone());
            }
        }
        for program in probe_from {
            for constant in string_constants(&program) {
                if constant.is_empty()
                    || constant.len() > 16
                    || !constant.bytes().all(is_resref_byte)
                    || !self.probed.insert(constant.clone())
                {
                    continue;
                }
                self.report.probed += 1;
                if self.probe(&constant, content) {
                    continue;
                }
                // A prefix the script appends a number to (`"name" +
                // IntToString(n)`): the names with one digit after it.
                if constant.len() < 16 && !constant.ends_with(|c: char| c.is_ascii_digit()) {
                    for digit in '0'..='9' {
                        let name = format!("{constant}{digit}");
                        if self.probed.insert(name.clone()) && self.probe(&name, content) {
                            self.report.prefix_hits += 1;
                        }
                    }
                }
            }
            self.probe_affixes(&program, content);
        }
        // Hook scripts and conversations of the templates found so far.
        let keys: Vec<(EntityKind, String)> = self.found.keys().cloned().collect();
        for key in keys {
            let Some(bp) = self.found.get(&key) else {
                continue;
            };
            let owner = hook_owner(key.0);
            let scripts: Vec<String> = script_fields(&bp.fields, owner)
                .fields
                .into_iter()
                .filter(|f| fired_hook(owner, f.label).is_some())
                .map(|f| f.resref.trim().to_ascii_lowercase())
                .collect();
            let conversation = bp
                .fields
                .get_resref("Conversation")
                .map(|r| r.as_str().trim().to_ascii_lowercase())
                .filter(|r| !r.is_empty());
            if let Some(c) = conversation
                && self.conversations.insert(c)
            {
                added = true;
            }
            for script in scripts {
                if programs.contains_key(&script)
                    || self.report.scripts_missing.contains(&script)
                    || self.report.scripts_unreadable.contains(&script)
                {
                    continue;
                }
                match content.read_ncs(&script) {
                    None => self.report.scripts_missing.push(script),
                    Some(bytes) => match Program::from_bytes(&script, &bytes) {
                        Ok(p) => {
                            programs.insert(script, Arc::new(p));
                            self.report.scripts_loaded += 1;
                            added = true;
                        }
                        Err(_) => self.report.scripts_unreadable.push(script),
                    },
                }
            }
        }
        added
    }

    /// Probes the names a program with a computed site can build from its
    /// own constants with a joining underscore: a constant that ends in `_`
    /// (a prefix) and/or one that starts with `_` (a suffix) around any
    /// other constant of the program (`"prefix_" + name`, `name +
    /// "_suffix"`, `"prefix_" + name + "_suffix"`). Only names of at most 16
    /// characters, the resref limit, are tried.
    fn probe_affixes(&mut self, program: &Program, content: &mut dyn ScriptContent) {
        let constants: Vec<String> = string_constants(program)
            .into_iter()
            .filter(|c| !c.is_empty() && c.len() < 16 && c.bytes().all(is_resref_byte))
            .collect();
        let prefixes: Vec<&str> = constants
            .iter()
            .filter(|c| c.len() > 1 && c.ends_with('_'))
            .map(String::as_str)
            .collect();
        let suffixes: Vec<&str> = constants
            .iter()
            .filter(|c| c.len() > 1 && c.starts_with('_'))
            .map(String::as_str)
            .collect();
        if prefixes.is_empty() && suffixes.is_empty() {
            return;
        }
        let mut names: BTreeSet<String> = BTreeSet::new();
        for middle in &constants {
            for p in &prefixes {
                names.insert(format!("{p}{middle}"));
                for s in &suffixes {
                    names.insert(format!("{p}{middle}{s}"));
                }
            }
            for s in &suffixes {
                names.insert(format!("{middle}{s}"));
            }
        }
        for name in names {
            if name.len() > 16 || !self.probed.insert(name.clone()) {
                continue;
            }
            if self.probe(&name, content) {
                self.report.affix_hits += 1;
            }
        }
        for suffix in suffixes {
            if !suffix.bytes().any(|b| b.is_ascii_alphabetic()) {
                continue;
            }
            for kind in [EntityKind::Creature, EntityKind::Placeable] {
                for name in content.blueprints_ending(kind, suffix) {
                    if self.probed.insert(name.clone()) && self.probe(&name, content) {
                        self.report.suffix_hits += 1;
                    }
                }
            }
        }
    }

    /// Probes one name as a creature and a placeable template; `true` when
    /// either is (or already was) a template.
    fn probe(&mut self, name: &str, content: &mut dyn ScriptContent) -> bool {
        let mut any = false;
        for kind in [EntityKind::Creature, EntityKind::Placeable] {
            let key = (kind, name.to_owned());
            if self.encounter_roots.contains(&key) {
                self.script_named.insert(key.clone());
            }
            if self.found.contains_key(&key) {
                any = true;
                continue;
            }
            if self.absent.contains(&key) {
                continue;
            }
            if content.blueprint_exists(kind, name) && self.take(&kind, name, content) {
                self.report.probe_hits += 1;
                any = true;
            }
        }
        any
    }

    /// Reads one template; `false` when the stack lacks it.
    fn take(&mut self, kind: &EntityKind, name: &str, content: &mut dyn ScriptContent) -> bool {
        let key = (*kind, name.to_owned());
        match content.read_blueprint(*kind, name) {
            Some(bp) => {
                self.found.insert(key, bp);
                self.report.templates += 1;
                true
            }
            None => {
                self.absent.insert(key);
                false
            }
        }
    }

    /// Adds the creature templates encounters name: read here so that the
    /// next rounds load their hook scripts and conversations (ADR-0053). One
    /// the stack lacks is recorded by the encounters' own build.
    pub(crate) fn add_encounter_roots(
        &mut self,
        names: impl IntoIterator<Item = String>,
        content: &mut dyn ScriptContent,
    ) {
        for name in names {
            let key = (EntityKind::Creature, name);
            self.encounter_roots.insert(key.clone());
            if !self.found.contains_key(&key)
                && let Some(bp) = content.read_blueprint(key.0, &key.1)
            {
                self.found.insert(key, bp);
            }
        }
    }

    /// The templates found, in `(kind, name)` order, without those only an
    /// encounter names.
    pub(crate) fn spawnables(&self) -> Vec<Spawnable> {
        self.found
            .iter()
            .filter(|(k, _)| !self.encounter_roots.contains(*k) || self.script_named.contains(*k))
            .map(|((kind, name), bp)| Spawnable {
                kind: *kind,
                name: name.clone(),
                blueprint: bp.clone(),
            })
            .collect()
    }
}

/// The names that may be the template of a waypoint some program creates: the
/// constant ones, and every constant of a program with a computed site.
pub(crate) fn waypoint_names<'p>(
    programs: impl Iterator<Item = &'p Arc<Program>>,
    routine: u16,
    types: &ObjectTypes,
) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    for program in programs {
        let mut computed = false;
        for site in sites(program, routine) {
            match site {
                Site::Constant(ty, name) if ty == types.waypoint => {
                    names.insert(name);
                }
                Site::Constant(..) => {}
                Site::Computed => computed = true,
            }
        }
        if computed {
            names.extend(string_constants(program));
        }
    }
    names.retain(|n| !n.is_empty() && n.len() <= 16 && n.bytes().all(is_resref_byte));
    names
}

#[cfg(test)]
mod tests {
    use super::*;
    use cotoroid_formats::ncs::Ncs;

    fn program(ops: Vec<(Opcode, Operands)>) -> Program {
        let bytes = Ncs::assemble(ops)
            .expect("assembles")
            .to_bytes()
            .expect("encodes");
        Program::from_bytes("t", &bytes).expect("decodes")
    }

    fn call(routine: u16) -> (Opcode, Operands) {
        (
            Opcode::Action,
            Operands::Action {
                routine,
                arg_count: 4,
            },
        )
    }

    #[test]
    fn a_site_with_a_constant_type_and_template_is_found() {
        let p = program(vec![
            (Opcode::ConstS, Operands::Str(b" T_Name ".to_vec())),
            (Opcode::ConstI, Operands::Int(1)),
            call(7),
            (Opcode::Retn, Operands::None),
        ]);
        let found = sites(&p, 7);
        assert_eq!(found.len(), 1);
        assert!(matches!(&found[0], Site::Constant(1, n) if n == "t_name"));
        // Another routine's calls are not sites.
        assert!(sites(&p, 8).is_empty());
    }

    #[test]
    fn a_site_whose_arguments_are_not_both_constants_is_computed() {
        let p = program(vec![
            (Opcode::ConstI, Operands::Int(1)),
            call(7),
            (Opcode::ConstS, Operands::Str(b"x".to_vec())),
            (Opcode::Retn, Operands::None),
        ]);
        assert!(matches!(sites(&p, 7)[0], Site::Computed));
        // A call at the very start has no instruction before it.
        let q = program(vec![call(7), (Opcode::Retn, Operands::None)]);
        assert!(matches!(sites(&q, 7)[0], Site::Computed));
        assert!(string_constants(&p).contains("x"));
    }

    #[test]
    fn the_object_types_read_the_registry_and_fall_back_to_k1() {
        let nss = b"int OBJECT_TYPE_CREATURE = 1;\nint OBJECT_TYPE_PLACEABLE = 64;\n";
        let registry = ActionRegistry::from_nss_bytes(nss).expect("parses");
        let types = ObjectTypes::from_registry(&registry);
        assert_eq!(types.kind(1), Some(EntityKind::Creature));
        assert_eq!(types.kind(64), Some(EntityKind::Placeable));
        // Not declared: the K1 value stands in.
        assert_eq!(types.kind(32), Some(EntityKind::Waypoint));
        assert_eq!(types.kind(2), None, "an item is not made from a template");
        assert_eq!(types.kind(128), None, "a store is not built");
        assert_eq!(types.kind(999), None);
        assert_eq!((types.item, types.store), (2, 128));
    }

    #[test]
    fn only_creatures_and_placeables_come_from_templates() {
        assert!(createable(EntityKind::Creature));
        assert!(createable(EntityKind::Placeable));
        assert!(!createable(EntityKind::Waypoint));
        assert!(!createable(EntityKind::Door));
    }
}
