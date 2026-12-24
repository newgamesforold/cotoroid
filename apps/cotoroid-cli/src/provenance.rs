// SPDX-License-Identifier: GPL-3.0-or-later

//! `resources provenance`: which layer wins, in aggregate (counts only).
//!
//! Two universes are summarised for a profile:
//!
//! * **global**: every distinct `(resref, type)` key held by any layer of the
//!   stack with no module loaded, and the layer of its winner;
//! * **module keys**: for each selected module, every key held by that
//!   module's live capsule layer (`.mod`, or `_s.rim` + `.rim`) and `lips/X_loc.mod`,
//!   with the module current, and the layer of its winner. Summed over
//!   modules. A module key that resolves to `1:override` is a module resource
//!   that Override replaces; one that resolves to `2:module` is served by its
//!   own capsule.
//!
//! Plus the layer Override keys would fall back to when Override is ignored.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use anyhow::Context;
use cotoroid_resources::{
    ContentProfile, ProviderKind, ResRef, ResourceKey, ResourceManager, StackOptions,
};

/// Modules to aggregate over.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Modules {
    /// None.
    None,
    /// One module.
    One(String),
    /// Every module of the install.
    All,
}

/// Counts of winners by layer.
pub type ByLayer = BTreeMap<ProviderKind, usize>;

/// The summary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Summary {
    /// Profile id.
    pub profile: String,
    /// Distinct keys in the global universe.
    pub global_keys: usize,
    /// Winner layer of each global key.
    pub global_winners: ByLayer,
    /// For each key in the Override layer, the layer of the next candidate
    /// (what Override replaces); keys held only by Override are not counted.
    pub override_replaces: ByLayer,
    /// Override keys held by nothing else.
    pub override_only: usize,
    /// Modules aggregated.
    pub modules: usize,
    /// Of those, modules whose live capsule is a `.mod`.
    pub modules_with_mod: usize,
    /// Sum over modules of the number of module keys.
    pub module_keys: usize,
    /// Winner layer of each module key.
    pub module_winners: ByLayer,
}

impl Summary {
    /// Text table.
    #[must_use]
    pub fn render(&self) -> String {
        let mut out = String::new();
        let _ = writeln!(out, "profile: {}", self.profile);
        let _ = writeln!(
            out,
            "modules aggregated: {} ({} with a .mod capsule)",
            self.modules, self.modules_with_mod
        );
        let _ = writeln!(
            out,
            "\n{:<18} {:>14} {:>14} {:>18}",
            "winning layer", "global keys", "module keys", "override replaces"
        );
        for kind in ProviderKind::ALL {
            let g = self.global_winners.get(&kind).copied().unwrap_or(0);
            let m = self.module_winners.get(&kind).copied().unwrap_or(0);
            let o = self.override_replaces.get(&kind).copied().unwrap_or(0);
            if g + m + o > 0 {
                let _ = writeln!(out, "{:<18} {g:>14} {m:>14} {o:>18}", kind.to_string());
            }
        }
        let _ = writeln!(
            out,
            "{:<18} {:>14} {:>14} {:>18}",
            "total", self.global_keys, self.module_keys, ""
        );
        let _ = writeln!(
            out,
            "override-only keys (nothing underneath): {}",
            self.override_only
        );
        out
    }
}

/// Summarises a profile.
///
/// # Errors
///
/// Opening errors; an unknown module name.
pub fn summarize(
    profile: &ContentProfile,
    options: StackOptions,
    modules: &Modules,
) -> anyhow::Result<Summary> {
    let (mut manager, _) = ResourceManager::open_profile(profile, options)
        .with_context(|| format!("cannot open the {} profile", profile.id))?;

    let mut global: BTreeSet<ResourceKey> = BTreeSet::new();
    for p in manager.providers() {
        global.extend(p.keys()?);
    }
    let mut global_winners = ByLayer::new();
    for key in &global {
        if let Some(found) = manager.lookup(key)? {
            *global_winners.entry(found.kind).or_insert(0) += 1;
        }
    }

    let mut override_replaces = ByLayer::new();
    let mut override_only = 0;
    for p in manager.layer(ProviderKind::Override) {
        for key in p.keys()? {
            let candidates = manager.trace(&key)?;
            match candidates.iter().find(|c| c.kind != ProviderKind::Override) {
                Some(next) => *override_replaces.entry(next.kind).or_insert(0) += 1,
                None => override_only += 1,
            }
        }
    }

    let names: Vec<ResRef> = match modules {
        Modules::None => Vec::new(),
        Modules::All => manager.module_names()?,
        Modules::One(name) => vec![ResRef::new(name).context("not a module name")?],
    };
    let mut module_winners = ByLayer::new();
    let mut module_keys = 0;
    let mut modules_with_mod = 0;
    for name in &names {
        manager
            .set_module_by_name(Some(name))
            .with_context(|| format!("cannot load module `{name}`"))?;
        let mut keys: BTreeSet<ResourceKey> = BTreeSet::new();
        for kind in [ProviderKind::ModuleCapsule, ProviderKind::ModuleLips] {
            for p in manager.layer(kind) {
                keys.extend(p.keys()?);
            }
        }
        if manager
            .layer(ProviderKind::ModuleCapsule)
            .first()
            .is_some_and(|p| p.id().as_str().ends_with(".mod"))
        {
            modules_with_mod += 1;
        }
        module_keys += keys.len();
        for key in &keys {
            if let Some(found) = manager.lookup(key)? {
                *module_winners.entry(found.kind).or_insert(0) += 1;
            }
        }
    }

    Ok(Summary {
        profile: profile.id.to_string(),
        global_keys: global.len(),
        global_winners,
        override_replaces,
        override_only,
        modules: names.len(),
        modules_with_mod,
        module_keys,
        module_winners,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use cotoroid_formats::erf::{Erf, ErfKind};
    use cotoroid_formats::key::KeyFile;
    use cotoroid_formats::resref::ResRef16;
    use cotoroid_formats::rim::Rim;
    use cotoroid_resources::ProfileId;

    #[test]
    fn counts_winners_by_layer() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join("Override")).unwrap();
        std::fs::create_dir_all(root.join("modules")).unwrap();
        std::fs::write(
            root.join("chitin.key"),
            KeyFile::default().to_bytes().unwrap(),
        )
        .unwrap();
        // Override replaces a module key (a.utc) and holds one key of its own.
        std::fs::write(root.join("Override/a.utc"), b"O").unwrap();
        std::fs::write(root.join("Override/own.2da"), b"O").unwrap();
        let mut md = Erf::new(ErfKind::Mod);
        md.push(ResRef16::new("a").unwrap(), 2027, b"M".to_vec());
        md.push(ResRef16::new("b").unwrap(), 2027, b"M".to_vec());
        std::fs::write(root.join("modules/m01.mod"), md.to_bytes().unwrap()).unwrap();
        let mut rim = Rim::default();
        rim.push(ResRef16::new("a").unwrap(), 2027, b"R".to_vec());
        std::fs::write(root.join("modules/m02.rim"), rim.to_bytes().unwrap()).unwrap();
        let profile = ContentProfile {
            id: ProfileId::K1Patched,
            install_root: root.to_path_buf(),
            language: "en".into(),
            k1cp_version: None,
            k1cp_hotfix: None,
            mod_set: None,
        };
        let s = summarize(&profile, StackOptions::default(), &Modules::All).unwrap();
        assert_eq!(s.modules, 2);
        assert_eq!(s.modules_with_mod, 1);
        assert_eq!(s.global_keys, 2);
        assert_eq!(s.global_winners[&ProviderKind::Override], 2);
        assert_eq!(s.override_only, 2, "no module loaded: nothing underneath");
        // m01: a (Override wins), b (module). m02: a (Override wins).
        assert_eq!(s.module_keys, 3);
        assert_eq!(s.module_winners[&ProviderKind::Override], 2);
        assert_eq!(s.module_winners[&ProviderKind::ModuleCapsule], 1);
        assert!(s.render().contains("1:override"));
    }
}
