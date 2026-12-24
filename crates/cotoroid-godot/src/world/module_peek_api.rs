// SPDX-License-Identifier: GPL-3.0-or-later

//! Read-only looks at another module, for the scene to parse its models ahead: when the leader nears a door or
//! trigger that leads to another module, `scripts/module.gd` asks which models
//! that module will need and parses them on Godot's worker threads, so the
//! module change itself has less to do.
//!
//! Nothing here changes the world, an event, a hash, a save or the protocol.
//! The core alone decides when a module change happens; the frontend only
//! guesses which one may come.
//!
//! * [`CotoroidWorld::entity_link_module`]: the module a door or trigger of the
//!   loaded module leads to (the core's own [`cotoroid_core::transition::Link`]).
//! * [`CotoroidWorld::kept_module_models`]: the models of a module the world
//!   left and keeps (going back), read from that kept world.
//! * [`ModulePeek`]: the models of a module not visited yet, read on a Rust
//!   thread from a fresh resource stack and a throwaway world loaded with
//!   scripts off. That world is never stepped and is dropped on the thread;
//!   only model names come back.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use cotoroid_core::script::{ScriptConfig, ScriptMode};
use cotoroid_core::{LoadOptions, load_module_with};
use cotoroid_resources::{ResRef, ResourceManager, StackOptions};
use godot::classes::{IRefCounted, ProjectSettings, RefCounted};
use godot::prelude::*;

use super::CotoroidWorld;
use crate::join_on_drop::JoinOnDrop;
use crate::session::resolve_config;
use crate::stepper::world_models;

fn to_dictionary(uses: &BTreeMap<String, u32>) -> VarDictionary {
    let mut d = VarDictionary::new();
    for (model, n) in uses {
        d.set(model.as_str(), i64::from(*n));
    }
    d
}

/// Loads `module` from content `profile` into a throwaway world (scripts off,
/// never stepped) and lists its models. Runs on a [`ModulePeek`] thread.
fn peek_models(
    config_file: Option<&Path>,
    project: &Path,
    profile: &str,
    module: &str,
) -> Result<BTreeMap<String, u32>, String> {
    let config = resolve_config(config_file, project, profile).map_err(|e| e.0)?;
    let content = config.active_profile();
    let (mut manager, _) = ResourceManager::open_profile(&content, StackOptions::default())
        .map_err(|e| format!("cannot open the {} profile: {e}", content.id))?;
    let name = ResRef::new(module).map_err(|e| format!("module name `{module}`: {e}"))?;
    manager
        .set_module_by_name(Some(&name))
        .map_err(|e| format!("module `{module}`: {e}"))?;
    let options = LoadOptions {
        scripts: ScriptConfig {
            mode: ScriptMode::Off,
            ..ScriptConfig::default()
        },
    };
    let loaded =
        load_module_with(&manager, module, 0, &options).map_err(|e| format!("`{module}`: {e}"))?;
    Ok(world_models(&loaded.world))
}

#[godot_api(secondary)]
impl CotoroidWorld {
    /// The module a door or trigger (entity `i`) leads to: its
    /// `LinkedToModule` when the link leaves the module (the core's
    /// [`cotoroid_core::transition::Link::leaves`]); empty for anything else.
    /// Read-only; a guess for prefetching, not a promise that the door works.
    #[func]
    fn entity_link_module(&self, i: i64) -> GString {
        let Some(stepper) = self.stepper.as_ref() else {
            return GString::new();
        };
        Self::index(i)
            .and_then(|i| stepper.entity_id(i))
            .and_then(|id| stepper.world.link_of(id))
            .filter(|link| link.leaves())
            .and_then(|link| link.module.as_deref())
            .map_or_else(GString::new, GString::from)
    }

    /// The models of `module` when the world left it and keeps it (the world
    /// it returns to), as {resref: copies} (see [`world_models`]); empty when
    /// the module is not kept. Read-only.
    #[func]
    fn kept_module_models(&self, module: GString) -> VarDictionary {
        let name = module.to_string().to_ascii_lowercase();
        self.stepper
            .as_ref()
            .and_then(|s| s.world.kept_module(&name))
            .map_or_else(VarDictionary::new, |w| to_dictionary(&world_models(w)))
    }

    /// The content profile the loaded world came from (`k1-patched`, `k1-vanilla`;
    /// `synthetic` for loose files, empty before a load), for [`ModulePeek`].
    #[func]
    fn loaded_profile(&self) -> GString {
        GString::from(self.save_info.profile.as_str())
    }

    /// The configuration file the world was opened with (empty: searched
    /// upward from the project), for [`ModulePeek`].
    #[func]
    fn loaded_config_file(&self) -> GString {
        self.config_file.clone()
    }
}

type PeekResult = Result<BTreeMap<String, u32>, String>;

/// Lists the models of a module not loaded, on a Rust thread (see the module
/// docs). One request at a time; dropping the object waits for a running
/// request's thread, which must not outlive it (Godot unloading the extension
/// under a thread still in its code crashes the process at exit). Touches no
/// Godot object off the main thread and no world but its own.
#[derive(GodotClass)]
#[class(base=RefCounted)]
pub(crate) struct ModulePeek {
    module: String,
    pending: Option<Receiver<PeekResult>>,
    result: Option<PeekResult>,
    /// The last request's thread, joined when replaced or dropped.
    thread: Option<JoinOnDrop<()>>,
    base: Base<RefCounted>,
}

#[godot_api]
impl IRefCounted for ModulePeek {
    fn init(base: Base<RefCounted>) -> Self {
        Self {
            module: String::new(),
            pending: None,
            result: None,
            thread: None,
            base,
        }
    }
}

#[godot_api]
impl ModulePeek {
    /// Starts listing the models of `module` from content `profile` with the
    /// configuration `config_file` (empty: `config/local.paths.toml` found
    /// upward from the project). False when a request is still running, the
    /// profile is not a content profile (`synthetic`, empty) or no thread
    /// could be made.
    #[func]
    fn start(&mut self, config_file: GString, profile: GString, module: GString) -> bool {
        let profile = profile.to_string();
        if self.pending.is_some() || profile.is_empty() || profile == "synthetic" {
            return false;
        }
        let module = module.to_string().to_ascii_lowercase();
        let config = config_file.to_string();
        let config = (!config.is_empty()).then(|| PathBuf::from(config));
        let project = PathBuf::from(
            ProjectSettings::singleton()
                .globalize_path("res://")
                .to_string(),
        );
        let (tx, rx) = channel();
        let name = module.clone();
        let spawned = std::thread::Builder::new()
            .name("cotoroid-module-peek".into())
            .spawn(move || {
                let out = peek_models(config.as_deref(), &project, &profile, &name);
                // The receiver may be gone (the scene moved on): nothing to do.
                let _ = tx.send(out);
            });
        let Ok(handle) = spawned else {
            return false;
        };
        self.thread = Some(JoinOnDrop::new(handle));
        self.module = module;
        self.pending = Some(rx);
        self.result = None;
        true
    }

    /// The module of the last `start`.
    #[func]
    fn module(&self) -> GString {
        GString::from(self.module.as_str())
    }

    /// Whether the last request finished (true also when there was none).
    #[func]
    fn is_done(&mut self) -> bool {
        self.poll();
        self.pending.is_none()
    }

    /// The finished request's models as {resref: copies}; empty while it runs
    /// or when it failed (`error()`).
    #[func]
    fn models(&mut self) -> VarDictionary {
        self.poll();
        match &self.result {
            Some(Ok(uses)) => to_dictionary(uses),
            _ => VarDictionary::new(),
        }
    }

    /// Why the finished request failed (empty when it did not).
    #[func]
    fn error(&mut self) -> GString {
        self.poll();
        match &self.result {
            Some(Err(e)) => GString::from(e.as_str()),
            _ => GString::new(),
        }
    }
}

impl ModulePeek {
    fn poll(&mut self) {
        let Some(rx) = self.pending.as_ref() else {
            return;
        };
        match rx.try_recv() {
            Ok(result) => {
                self.result = Some(result);
                self.pending = None;
            }
            Err(TryRecvError::Empty) => {}
            Err(TryRecvError::Disconnected) => {
                self.result = Some(Err("the peek thread ended without an answer".into()));
                self.pending = None;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cotoroid_core::World;
    use cotoroid_core::synthetic::{SYNTHETIC_MODULE, module_files};
    use cotoroid_resources::{MemoryProvider, ProviderKind, SharedProvider};
    use std::sync::Arc;

    fn synthetic_world() -> World {
        let mut provider = MemoryProvider::new("synthetic", ProviderKind::Override);
        for (name, bytes) in module_files() {
            provider = provider.with(&name, bytes).unwrap();
        }
        let mut layers: BTreeMap<ProviderKind, Vec<SharedProvider>> = BTreeMap::new();
        layers.insert(ProviderKind::Override, vec![Arc::new(provider)]);
        let manager = ResourceManager::from_layers(layers).unwrap();
        load_module_with(&manager, SYNTHETIC_MODULE, 0, &LoadOptions::default())
            .unwrap()
            .world
    }

    #[test]
    fn world_models_lists_rooms_and_is_read_only() {
        let world = synthetic_world();
        let before = serde_json::to_string(&world.snapshot()).unwrap();
        let models = world_models(&world);
        let view = world.module_view().unwrap();
        for room in &view.rooms {
            assert!(models.contains_key(&room.model.to_ascii_lowercase()));
        }
        assert_eq!(serde_json::to_string(&world.snapshot()).unwrap(), before);
        // Same answer twice: nothing in the world moved.
        assert_eq!(world_models(&world), models);
    }

    #[test]
    fn peek_without_config_fails_with_words() {
        let dir = std::env::temp_dir().join("cotoroid-module-peek-none");
        let out = peek_models(
            Some(&dir.join("absent.toml")),
            &dir,
            "k1-patched",
            "nomodule",
        );
        assert!(out.is_err());
    }
}
