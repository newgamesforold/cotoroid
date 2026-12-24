// SPDX-License-Identifier: GPL-3.0-or-later

//! The camera models of a module's conversations, for `assets build
//! --module` (ADR-0029 amendment 1).
//!
//! A conversation names the model whose animated `camerahook` plays its
//! cutscene cameras (the DLG's `CameraModel`). No GIT object or template names
//! it, so the module's asset targets (`module_targets`) do not hold it; the
//! conversations the module can start are known only after its scripts are
//! loaded (ADR-0018 decision 2), so the module is loaded with scripts and the
//! library's camera models are the targets. The converter already writes a
//! model's animations as glTF clips (ADR-0004), so nothing else is needed.

use std::collections::BTreeSet;

use anyhow::Context;
use cotoroid_core::{LoadOptions, PlayerSpec, load_module_with_player};
use cotoroid_resources::ResourceManager;

/// The camera models (lowercase resrefs, sorted) of the conversations
/// `module` can start. Empty when scripts do not load.
///
/// # Errors
///
/// The module does not load.
pub fn camera_models(manager: &ResourceManager, module: &str) -> anyhow::Result<BTreeSet<String>> {
    let loaded = load_module_with_player(
        manager,
        module,
        0,
        &LoadOptions::default(),
        &PlayerSpec::default(),
    )
    .with_context(|| format!("cannot load module `{module}` for its conversations' cameras"))?;
    Ok(loaded
        .world
        .dialogue_library()
        .map(|library| {
            library
                .dialogues()
                .values()
                .filter_map(|d| d.camera_model())
                .collect()
        })
        .unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_module_without_conversations_has_no_camera_models() {
        let manager = cotoroid_core::synthetic::manager().unwrap();
        let module = cotoroid_core::synthetic::SYNTHETIC_MODULE;
        assert!(camera_models(&manager, module).unwrap().is_empty());
    }
}
