// SPDX-License-Identifier: GPL-3.0-or-later

//! Cotoroid Fixes (ADR-0063): content bugs fixed in content.
//!
//! The fixes are a recipe built into Cotoroid (`content/cotoroid-fixes/`).
//! They apply when a module is opened ([`crate::ResourceManager::set_module_by_name`]),
//! through a provider in front of the module's capsules
//! (`cotoroid-fixes:<module>`, layer 2), and only where their guard holds; a
//! fix whose guard fails (another mod changed the target, or it is not in the
//! module) leaves the content as it is and is noted in the module's
//! diagnostics. Two kinds:
//!
//! * a **script wrap** puts one of our own pre-hook scripts in place of a
//!   module script: the module's `script` resolves to the compiled pre-hook
//!   and the original is served under `original`, which the pre-hook runs
//!   with `ExecuteScript` after its one corrective act. The guard is the
//!   SHA-256 of the original. A script the module's capsules do not hold is
//!   taken from the stack below (a global script such as a shared OnUsed
//!   hook): the wrap then shadows it for that module only. Scripts are looked
//!   up by name whenever they run,
//!   so a wrap reaches games already under way (an original or Cotoroid save
//!   stores an object's hooks by name);
//! * a **field fix** sets a root field of a GFF resource of the module (the
//!   guard: the value it must hold now). It reaches only what is read from
//!   the template: a save that already holds the object keeps the old value.
//!
//! The pre-hooks (`scripts/<resref>.nss`) are compiled with `cotoroid-nsc`
//! against the stack's `nwscript.nss` the first time one is asked for, and
//! are also served by name by a provider at the end of layer 1
//! (`cotoroid-fixes`, layer 1).
//!
//! Everything is deterministic: the recipe is fixed at build time, a patch
//! depends only on the bytes it patches. Nothing here names a module or tag in
//! code: they are in the recipe, which is content.

use std::collections::BTreeMap;
use std::sync::{Arc, OnceLock};

use cotoroid_formats::gff::{Gff, ResRef as GffResRef, Value};
use serde::Deserialize;
use sha2::{Digest, Sha256};

use crate::error::{Diagnostic, DiagnosticCode, ResourceError};
use crate::game::GameId;
use crate::manager::SharedProvider;
use crate::memory::MemoryProvider;
use crate::provider::{ProviderId, ProviderKind, ResourceKey, ResourceProvider, Result};
use crate::resref::ResRef;
use crate::restype::ResourceType;

/// KotOR I's recipe, as shipped (ADR-0064: one package per game).
const RECIPE: &str = include_str!("../../../content/cotoroid-fixes/k1/fixes.toml");

/// KotOR II's recipe, as shipped (empty so far).
const K2_RECIPE: &str = include_str!("../../../content/cotoroid-fixes/k2/fixes.toml");

/// KotOR II's pre-hook sources, by resref (none so far).
const K2_SCRIPTS: &[(&str, &str)] = &[];

/// KotOR I's pre-hook sources, by resref. Every `[[script]]` of the recipe
/// must be here and nothing else (checked by a test).
const SCRIPTS: &[(&str, &str)] = &[
    (
        "cotfix_001",
        include_str!("../../../content/cotoroid-fixes/k1/scripts/cotfix_001.nss"),
    ),
    (
        "cotfix_002",
        include_str!("../../../content/cotoroid-fixes/k1/scripts/cotfix_002.nss"),
    ),
    (
        "cotfix_003",
        include_str!("../../../content/cotoroid-fixes/k1/scripts/cotfix_003.nss"),
    ),
    (
        "cotfix_003u",
        include_str!("../../../content/cotoroid-fixes/k1/scripts/cotfix_003u.nss"),
    ),
    (
        "cotfix_004",
        include_str!("../../../content/cotoroid-fixes/k1/scripts/cotfix_004.nss"),
    ),
    (
        "cotfix_005",
        include_str!("../../../content/cotoroid-fixes/k1/scripts/cotfix_005.nss"),
    ),
    (
        "cotfix_006",
        include_str!("../../../content/cotoroid-fixes/k1/scripts/cotfix_006.nss"),
    ),
    (
        "cotfix_007",
        include_str!("../../../content/cotoroid-fixes/k1/scripts/cotfix_007.nss"),
    ),
];

/// Provider id of the script provider.
pub const SCRIPTS_PROVIDER: &str = "cotoroid-fixes";

/// Prefix of the id of a module's fix provider.
pub const MODULE_PROVIDER_PREFIX: &str = "cotoroid-fixes:";

/// A script wrap of the recipe.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScriptWrap {
    /// Register id (`FIX-001`).
    pub id: String,
    /// One line on what it fixes.
    pub title: String,
    /// The module whose capsules hold the script.
    pub module: String,
    /// The module script that is wrapped (resref, no extension).
    pub script: String,
    /// The pre-hook that takes its place (a `[[script]]`).
    pub with: String,
    /// The resref the original is served under (what the pre-hook runs).
    pub original: String,
    /// SHA-256 (lowercase hex) of the original scripts the wrap is written for.
    pub expect_sha256: Vec<String>,
}

/// A field fix of the recipe.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FieldFix {
    /// Register id.
    pub id: String,
    /// One line on what it fixes.
    pub title: String,
    /// The module whose capsules hold the resource.
    pub module: String,
    /// The resource, `resref.ext` (a GFF type).
    pub resource: String,
    /// A field of the root struct.
    pub field: String,
    /// The value the field must hold for the fix to apply.
    pub expect: String,
    /// The value it gets.
    pub set: String,
}

/// One pre-hook script of the recipe.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScriptFix {
    /// Its resref (`cotfix_001`).
    pub resref: String,
    /// The fix that uses it.
    pub fix: String,
}

/// The whole recipe.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FixSet {
    /// Script wraps, in recipe order.
    #[serde(default)]
    pub wrap: Vec<ScriptWrap>,
    /// Field fixes, in recipe order.
    #[serde(default)]
    pub fix: Vec<FieldFix>,
    /// Pre-hook scripts.
    #[serde(default)]
    pub script: Vec<ScriptFix>,
}

/// What became of one fix when its module was opened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FixOutcome {
    /// Applied.
    Applied,
    /// Left alone: the target is not in the module's capsules.
    Missing,
    /// Left alone: the target is not what the fix was written for (what it
    /// holds: the field's value, or the script's SHA-256).
    Guard(String),
    /// Left alone: the target could not be read or written, or the pre-hook
    /// did not compile.
    Unreadable(String),
}

/// One fix's outcome in a module.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FixReport {
    /// Register id.
    pub id: String,
    /// The target (`resref.ext`).
    pub target: String,
    /// What became of it.
    pub outcome: FixOutcome,
}

impl FixSet {
    /// The recipe built into Cotoroid for `game` (ADR-0064).
    ///
    /// # Panics
    ///
    /// Never for the shipped recipes (a test parses them); a malformed recipe
    /// is a build defect.
    #[must_use]
    pub fn builtin(game: GameId) -> Arc<Self> {
        static K1: OnceLock<Arc<FixSet>> = OnceLock::new();
        static K2: OnceLock<Arc<FixSet>> = OnceLock::new();
        let (cell, text) = match game {
            GameId::K1 => (&K1, RECIPE),
            GameId::K2 => (&K2, K2_RECIPE),
        };
        Arc::clone(cell.get_or_init(|| {
            Arc::new(Self::parse(text).expect("content/cotoroid-fixes/<game>/fixes.toml parses"))
        }))
    }

    /// Parses a recipe.
    ///
    /// # Errors
    ///
    /// [`ResourceError::Fixes`] for malformed TOML.
    pub fn parse(text: &str) -> std::result::Result<Self, ResourceError> {
        toml::from_str(text).map_err(|e| ResourceError::Fixes(format!("cotoroid fixes: {e}")))
    }

    /// Whether any fix targets this module.
    #[must_use]
    pub fn touches(&self, module: &str) -> bool {
        self.wrap
            .iter()
            .any(|w| w.module.eq_ignore_ascii_case(module))
            || self
                .fix
                .iter()
                .any(|f| f.module.eq_ignore_ascii_case(module))
    }

    /// Applies this module's fixes to what its capsules hold (`capsules`,
    /// highest first). `scripts` compiles the pre-hooks. Returns the provider
    /// to put in front of the capsules (`None` when nothing applied) and one
    /// report per fix of the module.
    #[must_use]
    pub fn patch_module(
        &self,
        module: &str,
        capsules: &[SharedProvider],
        scripts: Option<&ScriptProvider>,
    ) -> (Option<SharedProvider>, Vec<FixReport>) {
        let mut patched: BTreeMap<ResourceKey, Vec<u8>> = BTreeMap::new();
        let mut reports = Vec::new();
        for wrap in self
            .wrap
            .iter()
            .filter(|w| w.module.eq_ignore_ascii_case(module))
        {
            let outcome = apply_wrap(wrap, capsules, scripts, &mut patched);
            reports.push(FixReport {
                id: wrap.id.clone(),
                target: format!("{}.ncs", wrap.script),
                outcome,
            });
        }
        for fix in self
            .fix
            .iter()
            .filter(|f| f.module.eq_ignore_ascii_case(module))
        {
            let outcome = match ResourceKey::parse(&fix.resource) {
                Err(e) => FixOutcome::Unreadable(e.to_string()),
                Ok(key) => {
                    let current = match patched.get(&key) {
                        Some(bytes) => Some(bytes.clone()),
                        None => read_first(capsules, &key),
                    };
                    match current {
                        None => FixOutcome::Missing,
                        Some(bytes) => match patch_field(&bytes, fix) {
                            Ok(new) => {
                                patched.insert(key, new);
                                FixOutcome::Applied
                            }
                            Err(outcome) => outcome,
                        },
                    }
                }
            };
            reports.push(FixReport {
                id: fix.id.clone(),
                target: fix.resource.clone(),
                outcome,
            });
        }
        if patched.is_empty() {
            return (None, reports);
        }
        let mut provider = MemoryProvider::new(
            format!("{MODULE_PROVIDER_PREFIX}{}", module.to_ascii_lowercase()),
            ProviderKind::ModuleCapsule,
        );
        for (key, bytes) in patched {
            provider.push(key, bytes);
        }
        (Some(Arc::new(provider)), reports)
    }
}

fn ncs_key(resref: &str) -> std::result::Result<ResourceKey, String> {
    ResRef::new(resref)
        .map(|r| ResourceKey::new(r, ResourceType::Ncs))
        .map_err(|e| e.to_string())
}

fn apply_wrap(
    wrap: &ScriptWrap,
    capsules: &[SharedProvider],
    scripts: Option<&ScriptProvider>,
    patched: &mut BTreeMap<ResourceKey, Vec<u8>>,
) -> FixOutcome {
    let keys = ncs_key(&wrap.script).and_then(|s| Ok((s, ncs_key(&wrap.original)?)));
    let (script_key, original_key) = match keys {
        Ok(k) => k,
        Err(e) => return FixOutcome::Unreadable(e),
    };
    // A global script (not in the module's capsules) is wrapped for this
    // module only: its winner below the module layer is the original.
    let Some(original) = read_first(capsules, &script_key)
        .or_else(|| scripts.and_then(|s| s.read_below(&script_key)))
    else {
        return FixOutcome::Missing;
    };
    let sha = hex(&Sha256::digest(&original));
    if !wrap
        .expect_sha256
        .iter()
        .any(|e| e.eq_ignore_ascii_case(&sha))
    {
        return FixOutcome::Guard(sha);
    }
    let Some(scripts) = scripts else {
        return FixOutcome::Unreadable("no pre-hook scripts in this stack".into());
    };
    let hook = match ncs_key(&wrap.with).map(|k| scripts.read(&k)) {
        Ok(Ok(Some(bytes))) => bytes,
        Ok(Ok(None)) => {
            return FixOutcome::Unreadable(
                scripts
                    .compile_error(&wrap.with)
                    .unwrap_or_else(|| format!("{} is not a pre-hook script", wrap.with)),
            );
        }
        Ok(Err(e)) => return FixOutcome::Unreadable(e.to_string()),
        Err(e) => return FixOutcome::Unreadable(e),
    };
    patched.insert(script_key, hook);
    patched.insert(original_key, original);
    FixOutcome::Applied
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes.iter().fold(String::new(), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    })
}

/// The notes a module's fixes leave: one per fix that did not apply.
#[must_use]
pub fn outcome_notes(module: &str, reports: &[FixReport]) -> Vec<Diagnostic> {
    reports
        .iter()
        .filter_map(|r| {
            let why = match &r.outcome {
                FixOutcome::Applied => return None,
                FixOutcome::Missing => format!("{} is not in the module", r.target),
                FixOutcome::Guard(found) => {
                    format!("{} is not the one it was written for (`{found}`)", r.target)
                }
                FixOutcome::Unreadable(e) => format!("{}: {e}", r.target),
            };
            Some(Diagnostic::new(
                DiagnosticCode::FixSkipped,
                format!("module `{module}`: {} not applied: {why}", r.id),
            ))
        })
        .collect()
}

fn read_first(providers: &[SharedProvider], key: &ResourceKey) -> Option<Vec<u8>> {
    providers.iter().find_map(|p| p.read(key).ok().flatten())
}

/// The text of a scalar field, for the guard.
fn field_text(value: &Value) -> Option<String> {
    match value {
        Value::ResRef(r) => Some(r.as_str().to_ascii_lowercase()),
        Value::ExoString(s) => Some(s.clone()),
        other => other.as_integer().map(|i| i.to_string()),
    }
}

/// `value` with the same type, holding `text`.
fn with_text(value: &Value, text: &str) -> Option<Value> {
    Some(match value {
        Value::ResRef(_) => Value::ResRef(GffResRef::new(text)),
        Value::ExoString(_) => Value::ExoString(text.to_owned()),
        Value::Byte(_) => Value::Byte(text.parse().ok()?),
        Value::Char(_) => Value::Char(text.parse().ok()?),
        Value::Word(_) => Value::Word(text.parse().ok()?),
        Value::Short(_) => Value::Short(text.parse().ok()?),
        Value::Dword(_) => Value::Dword(text.parse().ok()?),
        Value::Int(_) => Value::Int(text.parse().ok()?),
        _ => return None,
    })
}

fn patch_field(bytes: &[u8], fix: &FieldFix) -> std::result::Result<Vec<u8>, FixOutcome> {
    let mut gff = Gff::parse(bytes).map_err(|e| FixOutcome::Unreadable(e.to_string()))?;
    let Some(field) = gff.root.fields.iter_mut().find(|f| f.label == fix.field) else {
        return Err(FixOutcome::Guard("(no such field)".into()));
    };
    let current = field_text(&field.value)
        .ok_or_else(|| FixOutcome::Unreadable(format!("{} is not a scalar field", fix.field)))?;
    let expected = match &field.value {
        Value::ResRef(_) => fix.expect.to_ascii_lowercase(),
        _ => fix.expect.clone(),
    };
    if current != expected {
        return Err(FixOutcome::Guard(current));
    }
    field.value = with_text(&field.value, &fix.set).ok_or_else(|| {
        FixOutcome::Unreadable(format!("`{}` does not fit {}", fix.set, fix.field))
    })?;
    gff.to_bytes()
        .map_err(|e| FixOutcome::Unreadable(e.to_string()))
}

/// Serves the pre-hook scripts, compiled the first time one is asked for.
#[derive(Debug)]
pub struct ScriptProvider {
    id: ProviderId,
    /// Resref -> source.
    sources: BTreeMap<ResourceKey, (&'static str, &'static str)>,
    /// Where `nwscript.nss` and includes come from: the stack below.
    below: Vec<SharedProvider>,
    /// Compiled scripts, once (a compile error is kept and reported as one).
    compiled: OnceLock<BTreeMap<ResourceKey, std::result::Result<Vec<u8>, String>>>,
    /// The package folder the sources come from (`k1` or `k2`).
    package: &'static str,
}

impl ScriptProvider {
    /// `game`'s built-in scripts over the providers `below` (highest
    /// first).
    #[must_use]
    pub fn builtin(game: GameId, below: Vec<SharedProvider>) -> Self {
        let scripts = match game {
            GameId::K1 => SCRIPTS,
            GameId::K2 => K2_SCRIPTS,
        };
        Self {
            package: game.as_str(),
            ..Self::new(scripts, below)
        }
    }

    /// Scripts from `(resref, source)` pairs (tests).
    ///
    /// # Panics
    ///
    /// When a resref is not a valid resref (a build defect).
    #[must_use]
    pub fn new(scripts: &[(&'static str, &'static str)], below: Vec<SharedProvider>) -> Self {
        let sources = scripts
            .iter()
            .map(|(name, src)| {
                let resref = ResRef::new(name).expect("a fix script resref is valid");
                (ResourceKey::new(resref, ResourceType::Ncs), (*name, *src))
            })
            .collect();
        Self {
            id: ProviderId::new(SCRIPTS_PROVIDER),
            sources,
            below,
            compiled: OnceLock::new(),
            package: GameId::K1.as_str(),
        }
    }

    fn compiled(&self) -> &BTreeMap<ResourceKey, std::result::Result<Vec<u8>, String>> {
        self.compiled.get_or_init(|| {
            let resolver = BelowIncludes(&self.below);
            let nwscript = cotoroid_nsc::IncludeResolver::resolve(&resolver, "nwscript")
                .ok_or_else(|| "nwscript.nss is not in the stack".to_owned())
                .and_then(|b| cotoroid_ncs::nss::parse(&b).map_err(|e| e.to_string()));
            self.sources
                .iter()
                .map(|(key, (name, src))| {
                    let out = nwscript.as_ref().map_err(Clone::clone).and_then(|nw| {
                        let options = cotoroid_nsc::Options {
                            name: (*name).to_owned(),
                        };
                        cotoroid_nsc::compile(src.as_bytes(), &resolver, nw, &options)
                            .map_err(|e| e.to_string())
                    });
                    (*key, out)
                })
                .collect()
        })
    }

    /// The winner of `key` in the stack below the pre-hooks (a global script
    /// a wrap may shadow for one module).
    #[must_use]
    pub fn read_below(&self, key: &ResourceKey) -> Option<Vec<u8>> {
        read_first(&self.below, key)
    }

    /// The compile error of a script, if it failed (tooling).
    #[must_use]
    pub fn compile_error(&self, resref: &str) -> Option<String> {
        let key = ResourceKey::new(ResRef::new(resref).ok()?, ResourceType::Ncs);
        self.compiled().get(&key)?.as_ref().err().cloned()
    }
}

struct BelowIncludes<'a>(&'a [SharedProvider]);

impl cotoroid_nsc::IncludeResolver for BelowIncludes<'_> {
    fn resolve(&self, name: &str) -> Option<Vec<u8>> {
        let key = ResourceKey::new(ResRef::new(name).ok()?, ResourceType::Nss);
        read_first(self.0, &key)
    }
}

impl ResourceProvider for ScriptProvider {
    fn id(&self) -> &ProviderId {
        &self.id
    }

    fn kind(&self) -> ProviderKind {
        ProviderKind::Override
    }

    fn keys(&self) -> Result<Vec<ResourceKey>> {
        Ok(self
            .compiled()
            .iter()
            .filter(|(_, v)| v.is_ok())
            .map(|(k, _)| *k)
            .collect())
    }

    fn size(&self, key: &ResourceKey) -> Result<Option<u64>> {
        if !self.sources.contains_key(key) {
            return Ok(None);
        }
        Ok(match self.compiled().get(key) {
            Some(Ok(b)) => Some(b.len() as u64),
            _ => None,
        })
    }

    fn read(&self, key: &ResourceKey) -> Result<Option<Vec<u8>>> {
        if !self.sources.contains_key(key) {
            return Ok(None);
        }
        Ok(match self.compiled().get(key) {
            Some(Ok(b)) => Some(b.clone()),
            _ => None,
        })
    }

    fn locations(&self, key: &ResourceKey) -> Vec<String> {
        match self.sources.get(key) {
            Some((name, _)) => vec![format!(
                "content/cotoroid-fixes/{}/scripts/{name}.nss",
                self.package
            )],
            None => Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cotoroid_formats::gff::{FileType, Struct};

    fn utp(on_used: &str) -> Vec<u8> {
        let mut gff = Gff::new(FileType::from_tag("UTP ").unwrap());
        gff.root = Struct::new(u32::MAX);
        gff.root.push("Tag", Value::ExoString("Gate".into()));
        gff.root
            .push("OnUsed", Value::ResRef(GffResRef::new(on_used)));
        gff.to_bytes().unwrap()
    }

    fn set() -> FixSet {
        FixSet::parse(
            r#"
            [[fix]]
            id = "FIX-T"
            title = "test"
            module = "syn_m01"
            resource = "syn_gate.utp"
            field = "OnUsed"
            expect = "syn_old"
            set = "syn_new"
            "#,
        )
        .unwrap()
    }

    fn capsule(bytes: Vec<u8>) -> SharedProvider {
        Arc::new(
            MemoryProvider::new("module:syn_m01.mod", ProviderKind::ModuleCapsule)
                .with("syn_gate.utp", bytes)
                .unwrap(),
        )
    }

    fn on_used(p: &SharedProvider) -> String {
        let key = ResourceKey::parse("syn_gate.utp").unwrap();
        let gff = Gff::parse(&p.read(&key).unwrap().unwrap()).unwrap();
        gff.root.get_resref("OnUsed").unwrap().as_str().to_owned()
    }

    #[test]
    fn each_game_has_its_own_recipe_adr0064() {
        let k2 = FixSet::builtin(GameId::K2);
        assert!(k2.wrap.is_empty() && k2.fix.is_empty() && k2.script.is_empty());
        assert!(K2_SCRIPTS.is_empty());
        // No KotOR I fix reaches a KotOR II module.
        assert!(!FixSet::builtin(GameId::K1).wrap.is_empty());
        let p = ScriptProvider::builtin(GameId::K2, Vec::new());
        assert!(p.sources.is_empty());
    }

    #[test]
    fn the_shipped_recipe_parses_and_names_every_script_adr0063() {
        let set = FixSet::builtin(GameId::K1);
        assert!(!set.wrap.is_empty() || !set.fix.is_empty());
        let shipped: Vec<&str> = SCRIPTS.iter().map(|(n, _)| *n).collect();
        let listed: Vec<&str> = set.script.iter().map(|s| s.resref.as_str()).collect();
        assert_eq!(shipped, listed, "SCRIPTS and the recipe's [[script]] agree");
        for s in &set.script {
            let wraps = set.wrap.iter().filter(|w| w.with == s.resref);
            assert!(
                wraps.clone().count() > 0 || set.fix.iter().any(|f| f.set == s.resref),
                "{} is used",
                s.resref
            );
            assert!(
                wraps.clone().all(|w| w.id == s.fix) || set.fix.iter().any(|f| f.id == s.fix),
                "{} names its fix",
                s.resref
            );
        }
        for f in &set.fix {
            assert!(ResourceKey::parse(&f.resource).is_ok(), "{}", f.id);
        }
        for w in &set.wrap {
            assert!(
                ncs_key(&w.script).is_ok() && ncs_key(&w.original).is_ok(),
                "{}",
                w.id
            );
            assert!(!w.expect_sha256.is_empty(), "{} has a guard", w.id);
        }
    }

    #[test]
    fn a_field_fix_applies_when_the_guard_holds_adr0063() {
        let (provider, outcomes) = set().patch_module("syn_m01", &[capsule(utp("syn_old"))], None);
        assert_eq!(outcomes[0].outcome, FixOutcome::Applied);
        let provider = provider.expect("a fixes provider");
        assert_eq!(provider.id().as_str(), "cotoroid-fixes:syn_m01");
        assert_eq!(provider.kind(), ProviderKind::ModuleCapsule);
        assert_eq!(on_used(&provider), "syn_new");
        assert!(outcome_notes("syn_m01", &outcomes).is_empty());
    }

    #[test]
    fn a_field_fix_is_left_alone_when_the_guard_fails_adr0063() {
        let (provider, outcomes) = set().patch_module("syn_m01", &[capsule(utp("other"))], None);
        assert!(provider.is_none());
        assert_eq!(outcomes[0].outcome, FixOutcome::Guard("other".into()));
        let notes = outcome_notes("syn_m01", &outcomes);
        assert_eq!(notes.len(), 1);
        assert!(notes[0].detail.contains("FIX-T not applied"));
    }

    #[test]
    fn a_fix_of_another_module_or_a_missing_resource_does_nothing_adr0063() {
        let (provider, outcomes) = set().patch_module("syn_m02", &[capsule(utp("syn_old"))], None);
        assert!(provider.is_none() && outcomes.is_empty());
        let empty: SharedProvider = Arc::new(MemoryProvider::new(
            "module:syn_m01.mod",
            ProviderKind::ModuleCapsule,
        ));
        let (provider, outcomes) = set().patch_module("SYN_M01", &[empty], None);
        assert!(provider.is_none());
        assert_eq!(outcomes[0].outcome, FixOutcome::Missing);
    }

    #[test]
    fn a_malformed_resource_is_reported_not_patched_adr0063() {
        let (provider, outcomes) = set().patch_module("syn_m01", &[capsule(vec![1, 2, 3])], None);
        assert!(provider.is_none());
        assert!(matches!(outcomes[0].outcome, FixOutcome::Unreadable(_)));
    }

    const NWSCRIPT: &str = "object OBJECT_SELF = 0;\nvoid PrintString(string sString);\n";

    #[test]
    fn a_script_compiles_against_the_stacks_nwscript_once_adr0063() {
        let below: SharedProvider = Arc::new(
            MemoryProvider::new("chitin:syn", ProviderKind::Chitin)
                .with("nwscript.nss", NWSCRIPT.as_bytes().to_vec())
                .unwrap(),
        );
        let p = ScriptProvider::new(
            &[("cotfix_t", "void main() { PrintString(\"x\"); }")],
            vec![below],
        );
        let key = ResourceKey::parse("cotfix_t.ncs").unwrap();
        assert_eq!(p.kind(), ProviderKind::Override);
        let bytes = p.read(&key).unwrap().expect("compiled");
        assert!(bytes.starts_with(b"NCS V1.0"));
        assert_eq!(p.size(&key).unwrap(), Some(bytes.len() as u64));
        assert_eq!(p.keys().unwrap(), vec![key]);
        assert!(
            p.read(&ResourceKey::parse("other.ncs").unwrap())
                .unwrap()
                .is_none()
        );
    }

    /// The routines and constants the shipped pre-hooks use, declared by
    /// hand with their public signatures (no game file).
    const SHIPPED_NWSCRIPT: &str = "\
int TRUE = 1;
int FALSE = 0;
object OBJECT_SELF = 0;
int INVENTORY_SLOT_RIGHTWEAPON = 4;
int INVENTORY_SLOT_LEFTWEAPON = 5;
int ANIMATION_PLACEABLE_ANIMLOOP01 = 210;
void AssignCommand(object oActionSubject, action aActionToAssign);
void DelayCommand(float fSeconds, action aActionToDelay);
void ExecuteScript(string sScript, object oTarget, int nScriptVar = -1);
object GetObjectByTag(string sTag, int nNth = 0);
int GetIsObjectValid(object oObject);
int GetIsDead(object oCreature);
void DestroyObject(object oDestroy, float fDelay = 0.0, int bNoFade = FALSE, float fDelayUntilFade = 0.0);
object GetEnteringObject();
int IsObjectPartyMember(object oCreature);
object GetPartyMemberByIndex(int nIndex);
int GetPartyMemberCount();
object GetFirstPC();
int GetGlobalNumber(string sIdentifier);
int GetGlobalBoolean(string sIdentifier);
void ActionPlayAnimation(int nAnimation, float fSpeed = 1.0, float fDurationSeconds = 0.0);
object GetItemInSlot(int nInventorySlot, object oCreature = OBJECT_SELF);
object GetItemPossessor(object oItem);
object GetItemPossessedBy(object oCreature, string sItemTag);
void ActionEquipItem(object oItem, int nInventorySlot, int bInstant = FALSE);
vector GetPosition(object oTarget);
float GetFacing(object oTarget);
float fabs(float fValue);
location Location(vector vPosition, float fOrientation);
void JumpToLocation(location lDestination);
int GetCommandable(object oTarget = OBJECT_SELF);
void SetCommandable(int bCommandable, object oTarget = OBJECT_SELF);
location GetLocation(object oObject);
";

    #[test]
    fn every_shipped_pre_hook_compiles_adr0063() {
        let below: SharedProvider = Arc::new(
            MemoryProvider::new("chitin:syn", ProviderKind::Chitin)
                .with("nwscript.nss", SHIPPED_NWSCRIPT.as_bytes().to_vec())
                .unwrap(),
        );
        let p = ScriptProvider::new(SCRIPTS, vec![below]);
        for (name, _) in SCRIPTS {
            let key = ncs_key(name).unwrap();
            let bytes = p.read(&key).unwrap();
            assert!(
                bytes.is_some_and(|b| b.starts_with(b"NCS V1.0")),
                "{name}: {:?}",
                p.compile_error(name)
            );
        }
    }

    #[test]
    fn a_script_without_nwscript_is_absent_and_says_why_adr0063() {
        let p = ScriptProvider::new(&[("cotfix_t", "void main() { }")], Vec::new());
        let key = ResourceKey::parse("cotfix_t.ncs").unwrap();
        assert!(p.read(&key).unwrap().is_none());
        assert!(p.compile_error("cotfix_t").unwrap().contains("nwscript"));
    }

    fn wrap_set(sha: &str) -> FixSet {
        FixSet::parse(&format!(
            r#"
            [[wrap]]
            id = "FIX-W"
            title = "test"
            module = "syn_m01"
            script = "syn_orig"
            with = "cotfix_t"
            original = "cotfix_to"
            expect_sha256 = ["{sha}"]
            "#
        ))
        .unwrap()
    }

    fn hook_provider() -> ScriptProvider {
        let below: SharedProvider = Arc::new(
            MemoryProvider::new("chitin:syn", ProviderKind::Chitin)
                .with("nwscript.nss", NWSCRIPT.as_bytes().to_vec())
                .unwrap(),
        );
        ScriptProvider::new(
            &[("cotfix_t", "void main() { PrintString(\"x\"); }")],
            vec![below],
        )
    }

    const ORIGINAL: &[u8] = b"NCS V1.0 original";

    fn script_capsule() -> SharedProvider {
        Arc::new(
            MemoryProvider::new("module:syn_m01.mod", ProviderKind::ModuleCapsule)
                .with("syn_orig.ncs", ORIGINAL.to_vec())
                .unwrap(),
        )
    }

    #[test]
    fn a_script_wrap_serves_the_hook_and_keeps_the_original_under_its_alias_adr0063() {
        let sha = hex(&Sha256::digest(ORIGINAL));
        let scripts = hook_provider();
        let (provider, reports) =
            wrap_set(&sha).patch_module("syn_m01", &[script_capsule()], Some(&scripts));
        assert_eq!(reports[0].outcome, FixOutcome::Applied);
        assert_eq!(reports[0].target, "syn_orig.ncs");
        let p = provider.expect("a fixes provider");
        let hook = scripts
            .read(&ResourceKey::parse("cotfix_t.ncs").unwrap())
            .unwrap();
        assert_eq!(
            p.read(&ResourceKey::parse("syn_orig.ncs").unwrap())
                .unwrap(),
            hook
        );
        assert_eq!(
            p.read(&ResourceKey::parse("cotfix_to.ncs").unwrap())
                .unwrap()
                .as_deref(),
            Some(ORIGINAL)
        );
    }

    #[test]
    fn a_global_script_is_wrapped_for_its_module_only_adr0063() {
        // FIX-003: the panel's OnUsed hook is a global script (chitin), not in
        // the module's capsules. The wrap takes the original from below and
        // serves both names in front of that module's capsules only.
        let sha = hex(&Sha256::digest(ORIGINAL));
        let below: SharedProvider = Arc::new(
            MemoryProvider::new("chitin:syn", ProviderKind::Chitin)
                .with("nwscript.nss", NWSCRIPT.as_bytes().to_vec())
                .unwrap()
                .with("syn_orig.ncs", ORIGINAL.to_vec())
                .unwrap(),
        );
        let scripts = ScriptProvider::new(
            &[("cotfix_t", "void main() { PrintString(\"x\"); }")],
            vec![below],
        );
        let empty: SharedProvider = Arc::new(MemoryProvider::new(
            "module:syn_m01.mod",
            ProviderKind::ModuleCapsule,
        ));
        let (provider, reports) =
            wrap_set(&sha).patch_module("syn_m01", &[Arc::clone(&empty)], Some(&scripts));
        assert_eq!(reports[0].outcome, FixOutcome::Applied);
        let p = provider.expect("a fixes provider");
        assert_eq!(
            p.read(&ResourceKey::parse("cotfix_to.ncs").unwrap())
                .unwrap()
                .as_deref(),
            Some(ORIGINAL)
        );
        assert!(
            p.read(&ResourceKey::parse("syn_orig.ncs").unwrap())
                .unwrap()
                .is_some_and(|b| b.starts_with(b"NCS V1.0") && b != ORIGINAL)
        );
        let (other, _) = wrap_set(&sha).patch_module("syn_m02", &[empty], Some(&scripts));
        assert!(other.is_none(), "another module keeps the global script");
    }

    #[test]
    fn a_script_wrap_leaves_another_script_alone_adr0063() {
        let scripts = hook_provider();
        let (provider, reports) =
            wrap_set(&"0".repeat(64)).patch_module("syn_m01", &[script_capsule()], Some(&scripts));
        assert!(provider.is_none());
        assert!(matches!(reports[0].outcome, FixOutcome::Guard(_)));
        assert_eq!(outcome_notes("syn_m01", &reports).len(), 1);
        let (provider, reports) =
            wrap_set(&"0".repeat(64)).patch_module("syn_m01", &[], Some(&scripts));
        assert!(provider.is_none());
        assert_eq!(reports[0].outcome, FixOutcome::Missing);
    }
}
