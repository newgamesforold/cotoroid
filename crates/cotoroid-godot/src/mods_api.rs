// SPDX-License-Identifier: GPL-3.0-or-later

//! `CotoroidMods`: the Mods page's view of the mod manager (ADR-0054 phase
//! M4). Glue only. Every call forwards to [`crate::mods_ctl::ModsCtl`], which
//! calls `cotoroid-mods` and `cotoroid-assets` and returns JSON values; this
//! file turns those into dictionaries.
//!
//! No instance needs a world. Configuration is found as `CotoroidWorld` finds
//! it: `config_file`, else `config/local.paths.toml` upward from the project.
//!
//! ```gdscript
//! var mods := CotoroidMods.new()
//! var m: Dictionary = mods.status()    # {need_folder, folder, mods:[...], stale, ...}
//! m = mods.set_folder("D:/mods")       # a failed call returns {"error": "..."}
//! mods.start_apply(true)               # then poll() each frame:
//! var p: Dictionary = mods.poll()      # {state, kind, step, detail, done, total, fraction, ...}
//! ```
//!
//! Every call that changes the list, and every start, is refused while a job
//! runs (the page disables its controls then).
#![allow(missing_debug_implementations)] // the type gdext generates for `#[godot_api]` has no Debug

use std::path::{Path, PathBuf};

use godot::classes::{IRefCounted, ProjectSettings, RefCounted};
use godot::prelude::*;
use serde_json::Value;

use crate::mods_ctl::ModsCtl;

/// The mod manager for the Mods page.
#[derive(GodotClass)]
#[class(base=RefCounted)]
pub struct CotoroidMods {
    /// Config file; empty = search `config/local.paths.toml` upward from the
    /// project directory.
    #[export]
    config_file: GString,
    ctl: Option<(String, ModsCtl)>,
    last_error: GString,
    base: Base<RefCounted>,
}

#[godot_api]
impl IRefCounted for CotoroidMods {
    fn init(base: Base<RefCounted>) -> Self {
        Self {
            config_file: GString::new(),
            ctl: None,
            last_error: GString::new(),
            base,
        }
    }
}

/// A JSON value as a Variant (objects become dictionaries).
fn to_variant(v: &Value) -> Variant {
    match v {
        Value::Null => Variant::nil(),
        Value::Bool(b) => b.to_variant(),
        Value::Number(n) => n.as_i64().map_or_else(
            || n.as_f64().unwrap_or(0.0).to_variant(),
            |i| i.to_variant(),
        ),
        Value::String(s) => GString::from(s.as_str()).to_variant(),
        Value::Array(items) => {
            let mut out = VarArray::new();
            for item in items {
                out.push(&to_variant(item));
            }
            out.to_variant()
        }
        Value::Object(_) => to_dictionary(v).to_variant(),
    }
}

fn to_dictionary(v: &Value) -> VarDictionary {
    let mut out = VarDictionary::new();
    if let Value::Object(map) = v {
        for (key, item) in map {
            out.set(&GString::from(key.as_str()).to_variant(), &to_variant(item));
        }
    }
    out
}

impl CotoroidMods {
    fn ctl(&mut self) -> &ModsCtl {
        let explicit = self.config_file.to_string();
        let stale = self.ctl.as_ref().is_none_or(|(c, _)| *c != explicit);
        if stale {
            self.ctl = None;
        }
        &self
            .ctl
            .get_or_insert_with(|| {
                let project = ProjectSettings::singleton()
                    .globalize_path("res://")
                    .to_string();
                let file: Option<PathBuf> =
                    (!explicit.is_empty()).then(|| PathBuf::from(&explicit));
                let ctl = ModsCtl::new(file.as_deref(), Path::new(&project));
                (explicit, ctl)
            })
            .1
    }

    fn reply(&mut self, result: Result<Value, String>) -> VarDictionary {
        match result {
            Ok(v) => {
                self.last_error = GString::new();
                to_dictionary(&v)
            }
            Err(e) => {
                self.last_error = GString::from(e.as_str());
                let mut out = VarDictionary::new();
                out.set("error", &GString::from(e.as_str()).to_variant());
                out
            }
        }
    }

    fn started(&mut self, result: Result<(), String>) -> bool {
        match result {
            Ok(()) => {
                self.last_error = GString::new();
                true
            }
            Err(e) => {
                self.last_error = GString::from(e.as_str());
                false
            }
        }
    }
}

#[godot_api]
impl CotoroidMods {
    /// The configured asset cache root (empty when the configuration cannot be read; `status()`
    /// reports why). Where the profile folders and `fx-smoke/` are.
    #[func]
    fn cache_root(&mut self) -> GString {
        match self.ctl().cache_root() {
            Ok(p) => GString::from(p.to_string_lossy().as_ref()),
            Err(e) => {
                self.last_error = GString::from(e.as_str());
                GString::new()
            }
        }
    }

    /// The page's model, rescanning the folder (writes nothing):
    /// `{need_folder, folder, folder_source, mods: [{position, name, kind,
    /// enabled, missing, size, badges: [{badge, detail}], needs_choice,
    /// options: [{id, label, description, exclusive_group, default_on,
    /// chosen}], readmes}], ignored, changes, fingerprint, applied,
    /// cache_built, stale, problem}`. `{error}` when the configuration or the
    /// mod list cannot be read.
    #[func]
    fn status(&mut self) -> VarDictionary {
        let r = self.ctl().status();
        self.reply(r)
    }

    /// Chooses the mods folder (stored in the mod list); returns the model.
    #[func]
    fn set_folder(&mut self, path: GString) -> VarDictionary {
        let r = self.ctl().set_folder(Path::new(&path.to_string()));
        self.reply(r)
    }

    /// Moves mod `name` directly before (or, with `after`, after) `other`;
    /// returns the model.
    #[func]
    fn move_mod(&mut self, name: GString, other: GString, after: bool) -> VarDictionary {
        let r = self
            .ctl()
            .move_mod(&name.to_string(), &other.to_string(), after);
        self.reply(r)
    }

    /// Enables or disables a mod; returns the model.
    #[func]
    fn set_enabled(&mut self, name: GString, on: bool) -> VarDictionary {
        let r = self.ctl().set_enabled(&name.to_string(), on);
        self.reply(r)
    }

    /// Sets the chosen option ids of a mod; returns the model.
    #[func]
    fn set_options(&mut self, name: GString, ids: PackedStringArray) -> VarDictionary {
        let ids: Vec<String> = ids.as_slice().iter().map(ToString::to_string).collect();
        let r = self.ctl().set_options(&name.to_string(), &ids);
        self.reply(r)
    }

    /// Acknowledges the New and Updated badges (writes the list); returns the
    /// model.
    #[func]
    fn acknowledge(&mut self) -> VarDictionary {
        let r = self.ctl().acknowledge();
        self.reply(r)
    }

    /// A readme as `{text, truncated}`; `readme` is one of the mod's `readmes`.
    #[func]
    fn read_readme(&mut self, name: GString, readme: GString) -> VarDictionary {
        let r = self.ctl().readme(&name.to_string(), &readme.to_string());
        self.reply(r)
    }

    /// `{applied, cache_built, ready}`: whether the `k1-modded` profile can be
    /// played now.
    #[func]
    fn modded_ready(&mut self) -> VarDictionary {
        let r = self.ctl().modded_ready();
        self.reply(r)
    }

    /// Chooses the mods folder on a worker thread (the first scan extracts
    /// archives); the model is `poll()["result"]`.
    #[func]
    fn start_set_folder(&mut self, path: GString) -> bool {
        let r = self.ctl().start_set_folder(Path::new(&path.to_string()));
        self.started(r)
    }

    /// Starts a rescan on a worker thread; the model is `poll()["result"]`.
    #[func]
    fn start_refresh(&mut self) -> bool {
        let r = self.ctl().start_refresh();
        self.started(r)
    }

    /// Starts a check of the enabled mods against each other (a plan) on a
    /// worker thread; `poll()["result"]` has `{mods, conflicts,
    /// conflict_count, fingerprint, refused}`.
    #[func]
    fn start_plan(&mut self) -> bool {
        let r = self.ctl().start_plan();
        self.started(r)
    }

    /// Starts an apply on a worker thread: resolve strictly, then build the
    /// assets of the `k1-modded` profile (skipped with `build_assets` false, which
    /// the smokes use).
    #[func]
    fn start_apply(&mut self, build_assets: bool) -> bool {
        let r = self.ctl().start_apply(build_assets);
        self.started(r)
    }

    /// Test hook for smokes: each running archive extraction waits `ms` at every
    /// checkpoint, so a scan can be observed while it runs (0 removes it).
    #[func]
    fn set_test_scan_delay(&mut self, ms: i64) {
        self.ctl().set_test_delay_ms(u64::try_from(ms).unwrap_or(0));
    }

    /// Test hook for smokes: while held, a running archive extraction waits at
    /// its next checkpoint, so a scan stays observable however busy the machine
    /// is; `cancel()` releases it.
    #[func]
    fn set_test_scan_hold(&mut self, hold: bool) {
        self.ctl().set_test_hold(hold);
    }

    /// Asks the running job to stop (a rescan or the resolving step of an apply
    /// at the next mod, killing a running extraction and removing its partial
    /// files; the asset build between assets).
    #[func]
    fn cancel(&mut self) {
        self.ctl().cancel();
    }

    /// `{state: idle|running|done|failed|cancelled, kind, step, detail, done,
    /// total, index, fraction (0..1, -1 when nothing can be counted yet),
    /// indeterminate, elapsed_ms, message, notes, result}`; see
    /// `ModsCtl::poll`.
    #[func]
    fn poll(&mut self) -> VarDictionary {
        let v = self.ctl().poll();
        to_dictionary(&v)
    }

    /// The last error text of a failed call ("" when none).
    #[func]
    fn last_error(&self) -> GString {
        self.last_error.clone()
    }
}
