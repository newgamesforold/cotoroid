// SPDX-License-Identifier: GPL-3.0-or-later

//! End to end (ADR-0054 phase M3): a tiny mod set applied by the mod
//! manager is opened as the `k1-modded` profile's `ResourceManager`. Synthetic
//! only: a hand-built base install and hand-built mods in a temporary
//! directory.

#![allow(clippy::unwrap_used)]

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use cotoroid_formats::resref::ResRef16;
use cotoroid_formats::rim::Rim;
use cotoroid_formats::tlk::{Tlk, TlkRecord};
use cotoroid_mods::ModManager;
use cotoroid_mods::vfs::res_type_of;
use cotoroid_resources::{
    ArchiveOpener, ContentProfile, FormatsArchiveOpener, ModSet, ProfileId, ProviderId,
    ProviderKind, ResRef, ResourceError, ResourceKey, ResourceManager, SharedProvider,
    StackOptions,
};

/// The real ERF and RIM readers; the synthetic base has no BIFs.
#[derive(Debug)]
struct NoChitin;

impl ArchiveOpener for NoChitin {
    fn open_erf(
        &self,
        id: ProviderId,
        kind: ProviderKind,
        path: &Path,
    ) -> Result<SharedProvider, ResourceError> {
        FormatsArchiveOpener.open_erf(id, kind, path)
    }

    fn open_rim(
        &self,
        id: ProviderId,
        kind: ProviderKind,
        path: &Path,
    ) -> Result<SharedProvider, ResourceError> {
        FormatsArchiveOpener.open_rim(id, kind, path)
    }

    fn open_chitin(
        &self,
        _key_path: &Path,
        _game_root: &Path,
    ) -> Result<Vec<SharedProvider>, ResourceError> {
        Ok(Vec::new())
    }
}

fn tlk(texts: &[&str]) -> Vec<u8> {
    let mut t = Tlk::new(0);
    for s in texts {
        t.push(TlkRecord::with_text(s).unwrap());
    }
    t.to_bytes().unwrap()
}

fn tlk_texts(bytes: &[u8]) -> Vec<String> {
    Tlk::parse(bytes)
        .unwrap()
        .entries
        .iter()
        .map(|e| String::from_utf8(e.text.clone()).unwrap())
        .collect()
}

fn rim(items: &[(&str, &str, &[u8])]) -> Vec<u8> {
    let mut e = Rim::default();
    for (r, ext, d) in items {
        e.push(
            ResRef16::new(r).unwrap(),
            res_type_of(ext).unwrap(),
            d.to_vec(),
        );
    }
    e.to_bytes().unwrap()
}

fn write(path: &Path, bytes: impl AsRef<[u8]>) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, bytes).unwrap();
}

struct Fx {
    dir: tempfile::TempDir,
}

impl Fx {
    fn new() -> Self {
        let fx = Self {
            dir: tempfile::tempdir().unwrap(),
        };
        let b = fx.base();
        write(&b.join("chitin.key"), b"");
        write(&b.join("Override/base_a.tga"), b"base a");
        write(&b.join("Override/leaf.tpc"), b"base leaf");
        write(&b.join("dialog.tlk"), tlk(&["zero", "one"]));
        write(
            &b.join("Modules/m01.rim"),
            rim(&[("m01", "are", b"are"), ("talk", "dlg", b"rim dlg")]),
        );
        write(
            &b.join("Modules/m01_s.rim"),
            rim(&[("guard", "utc", b"utc")]),
        );
        fx
    }

    fn base(&self) -> PathBuf {
        self.dir.path().join("base")
    }

    fn cache(&self) -> PathBuf {
        self.dir.path().join("cache")
    }

    fn mods(&self) -> PathBuf {
        self.dir.path().join("mods")
    }

    fn manager(&self) -> ModManager {
        ModManager::new(
            Some(&self.mods()),
            &self.cache(),
            &self.dir.path().join("config/mods.toml"),
        )
    }

    fn profile(&self) -> ContentProfile {
        ContentProfile {
            id: ProfileId::K1Modded,
            install_root: self.base(),
            language: "en".into(),
            k1cp_version: None,
            k1cp_hotfix: None,
            mod_set: Some(ModSet::applied(&self.cache(), &self.base())),
        }
    }

    fn open(&self) -> ResourceManager {
        ResourceManager::open_profile_with(
            &self.profile(),
            StackOptions::default(),
            Arc::new(NoChitin),
        )
        .unwrap()
        .0
    }
}

fn text(m: &ResourceManager, name: &str) -> Option<String> {
    m.resolve(&ResourceKey::parse(name).unwrap())
        .unwrap()
        .map(|r| String::from_utf8(r.bytes).unwrap())
}

#[test]
fn an_applied_mod_set_opens_as_the_modded_profile() {
    let fx = Fx::new();
    // 001: loose Override files, one replacing a base file, one a texture
    // of another type than the base's.
    let loose = fx.mods().join("001 loose");
    write(&loose.join("Override/base_a.tga"), b"mod a");
    write(&loose.join("Override/new.2da"), b"mod 2da");
    // 002: a patcher that appends to the TLK and patches a dialogue into
    // the module (building m01.mod from the RIM pair).
    let patch = fx.mods().join("002 patch");
    write(
        &patch.join("tslpatchdata/changes.ini"),
        "[TLKList]\nStrRef0=0\n\
         [InstallList]\nf0=Modules\\m01.mod\n[f0]\nReplace0=talk.dlg\n",
    );
    write(&patch.join("tslpatchdata/append.tlk"), tlk(&["added"]));
    write(&patch.join("tslpatchdata/talk.dlg"), b"mod dlg");

    let mgr = fx.manager();
    // Before any apply, the modded profile refuses with a clear error.
    let err = ResourceManager::open_profile_with(
        &fx.profile(),
        StackOptions::default(),
        Arc::new(NoChitin),
    )
    .unwrap_err();
    assert!(err.to_string().contains("cotoroid mods apply"), "{err}");

    let applied = mgr.apply(&fx.base(), None, false).unwrap();
    assert!(applied.applied_path.ends_with("mods/resolved/APPLIED"));
    let fp = applied.resolved.fingerprint.sha256.clone();
    assert_eq!(
        fx.profile().mod_set_fingerprint().as_deref(),
        Some(fp.as_str())
    );

    let mut m = fx.open();
    assert_eq!(text(&m, "base_a.tga").as_deref(), Some("mod a"));
    assert_eq!(text(&m, "new.2da").as_deref(), Some("mod 2da"));
    assert_eq!(text(&m, "leaf.tpc").as_deref(), Some("base leaf"));
    m.set_module_by_name(Some(&ResRef::new("m01").unwrap()))
        .unwrap();
    let ids: Vec<String> = m
        .layer(ProviderKind::ModuleCapsule)
        .iter()
        .map(|p| p.id().to_string())
        .collect();
    assert_eq!(ids, ["module:m01.mod"], "the built .mod replaces the RIMs");
    assert_eq!(text(&m, "talk.dlg").as_deref(), Some("mod dlg"));
    assert_eq!(text(&m, "guard.utc").as_deref(), Some("utc"));
    let tlk_bytes = fx.profile().talk_table_bytes().unwrap().unwrap();
    assert_eq!(tlk_texts(&tlk_bytes), ["zero", "one", "added"]);

    // Editing the list without applying changes nothing (decision 11).
    mgr.disable("001 loose").unwrap();
    let m = fx.open();
    assert_eq!(text(&m, "base_a.tga").as_deref(), Some("mod a"));
    assert_eq!(
        fx.profile().mod_set_fingerprint().as_deref(),
        Some(fp.as_str())
    );

    // Applying again switches the profile to the new set.
    let again = mgr.apply(&fx.base(), None, false).unwrap();
    assert_ne!(again.resolved.fingerprint.sha256, fp);
    let m = fx.open();
    assert_eq!(text(&m, "base_a.tga").as_deref(), Some("base a"));
    assert_eq!(text(&m, "new.2da"), None);
    // The base install was never written.
    assert_eq!(
        fs::read(fx.base().join("Override/base_a.tga")).unwrap(),
        b"base a"
    );
}
