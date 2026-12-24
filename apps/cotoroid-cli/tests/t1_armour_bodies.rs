// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used, clippy::print_stdout)]

//! T1 (licensed data, local only): the body model and texture a humanoid
//! shows from its body-slot armour (`specs/module-loading.md`
//! "Armour bodies"). Loads every shipped module of the `k1-patched`
//! install (scripts off) and prints counts only: creatures that wear body
//! armour, how many change body model or texture against a naked body of the
//! same appearance row, the distinct body textures the rule names and how
//! many the stack lacks.
//!
//! The test does nothing unless the checkout's own `config/local.paths.toml`
//! names the `k1-patched` install (it prints a `SKIPPED:` line).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use cotoroid_core::items::slots;
use cotoroid_core::script::{ScriptConfig, ScriptMode};
use cotoroid_core::{LoadOptions, PlayerSpec, load_module_with_player};
use cotoroid_formats::twoda::TwoDa;
use cotoroid_protocol::EntityKind;
use cotoroid_resources::{
    ContentProfile, ProfileId, ResRef, ResourceKey, ResourceManager, ResourceType, StackOptions,
    find_path_ci,
};

fn install() -> Option<PathBuf> {
    let root = cotoroid_resources::developer_install(
        Path::new(env!("CARGO_MANIFEST_DIR")),
        ProfileId::K1Patched,
    )?;
    find_path_ci(&root, "chitin.key")
        .is_some_and(|p| p.is_file())
        .then_some(root)
}

fn texture_held(manager: &ResourceManager, name: &str) -> bool {
    ResRef::new(name).ok().is_some_and(|r| {
        [ResourceType::Tpc, ResourceType::Tga]
            .into_iter()
            .any(|ty| {
                manager
                    .lookup(&ResourceKey::new(r, ty))
                    .ok()
                    .flatten()
                    .is_some()
            })
    })
}

#[test]
fn survey_of_armour_bodies_in_the_shipped_modules() {
    let Some(root) = install() else {
        eprintln!("SKIPPED: a config/local.paths.toml naming the install is needed");
        return;
    };
    let profile = ContentProfile {
        id: ProfileId::K1Patched,
        install_root: root.clone(),
        language: "en".into(),
        k1cp_version: None,
        k1cp_hotfix: None,
        mod_set: None,
    };
    let (mut manager, _) =
        ResourceManager::open_profile(&profile, StackOptions::default()).unwrap();
    let appearance = TwoDa::parse(
        &manager
            .resolve(&ResourceKey::new(
                ResRef::new("appearance").unwrap(),
                ResourceType::TwoDa,
            ))
            .unwrap()
            .unwrap()
            .bytes,
    )
    .unwrap();
    let baseitems = TwoDa::parse(
        &manager
            .resolve(&ResourceKey::new(
                ResRef::new("baseitems").unwrap(),
                ResourceType::TwoDa,
            ))
            .unwrap()
            .unwrap()
            .bytes,
    )
    .unwrap();
    let modules_dir = find_path_ci(&root, "modules").unwrap_or_else(|| root.join("modules"));
    let mut names: BTreeSet<String> = std::fs::read_dir(modules_dir)
        .unwrap()
        .filter_map(Result::ok)
        .filter_map(|e| {
            let p = e.path();
            let ext = p.extension()?.to_str()?.to_ascii_lowercase();
            let stem = p.file_stem()?.to_str()?.to_ascii_lowercase();
            ((ext == "rim" || ext == "mod") && !stem.ends_with("_s") && !stem.ends_with("_dlg"))
                .then_some(stem)
        })
        .collect();
    names.retain(|n| ResRef::new(n).is_ok());
    let options = LoadOptions {
        scripts: ScriptConfig {
            mode: ScriptMode::Off,
            ..Default::default()
        },
    };

    let (mut modules, mut failed, mut creatures, mut split) = (0_usize, 0_usize, 0_usize, 0_usize);
    let (mut armoured, mut model_changed, mut texture_changed, mut fallback_held) =
        (0_usize, 0_usize, 0_usize, 0_usize);
    let (mut letters_agree, mut letters_differ, mut letters_template_lacks) =
        (0_usize, 0_usize, 0_usize);
    let mut templates: BTreeSet<String> = BTreeSet::new();
    let mut armoured_templates: BTreeSet<String> = BTreeSet::new();
    let mut changed_templates: BTreeSet<String> = BTreeSet::new();
    let mut named_armoured: BTreeSet<String> = BTreeSet::new();
    let mut named_naked: BTreeSet<String> = BTreeSet::new();
    let mut missing: BTreeSet<String> = BTreeSet::new();

    for name in &names {
        let r = ResRef::new(name).unwrap();
        if manager.set_module_by_name(Some(&r)).is_err() {
            failed += 1;
            continue;
        }
        let Ok(loaded) =
            load_module_with_player(&manager, name, 0, &options, &PlayerSpec::default())
        else {
            failed += 1;
            continue;
        };
        modules += 1;
        let world = loaded.world;
        let view = world.module_view().unwrap().clone();
        for d in view
            .entities
            .iter()
            .filter(|d| d.kind == EntityKind::Creature)
        {
            creatures += 1;
            let Some(body) = world.body_appearance(d.id) else {
                continue;
            };
            split += 1;
            if let Some(t) = &d.template {
                templates.insert(t.clone());
            }
            let worn = world.item_in_slot(d.id, slots::BODY).is_some();
            if let Some(t) = &body.texture {
                if worn {
                    named_armoured.insert(t.clone());
                } else {
                    named_naked.insert(t.clone());
                }
                if !texture_held(&manager, t) {
                    missing.insert(t.clone());
                    let fallback = format!("{}01", &t[..t.len() - 2]);
                    if texture_held(&manager, &fallback) {
                        fallback_held += 1;
                    }
                }
            }
            if !worn {
                continue;
            }
            armoured += 1;
            if let Some(t) = &d.template {
                armoured_templates.insert(t.clone());
            }
            // The naked body of the same row: the descriptor's model and
            // `texa` with variation 01.
            let row = usize::try_from(world.sheet(d.id).unwrap().appearance).unwrap();
            let naked_texture = appearance
                .cell_by_name(row, "texa")
                .map(str::trim)
                .filter(|v| !v.is_empty() && *v != "****")
                .map(|v| format!("{}01", v.to_ascii_lowercase()));
            // The letter the base item's `bodyvar` gives against the one the
            // item template's `BodyVariation` gives (`a` + value - 1, xoreos).
            if let Some(item) = world
                .item_in_slot(d.id, slots::BODY)
                .and_then(|i| world.item(i))
            {
                let by_column = baseitems
                    .cell_by_name(usize::try_from(item.base_item).unwrap(), "bodyvar")
                    .map(|v| v.trim().to_ascii_lowercase());
                let by_template = item.template.as_deref().and_then(|t| {
                    let bytes = manager
                        .resolve(&ResourceKey::new(ResRef::new(t).ok()?, ResourceType::Uti))
                        .ok()??
                        .bytes;
                    let uti = cotoroid_formats::uti::Uti::from_gff(
                        &cotoroid_formats::gff::Gff::parse(&bytes).ok()?,
                    )
                    .ok()?;
                    let v = uti.fields.get_integer("BodyVariation")?;
                    char::from_u32(u32::from(b'a') + u32::try_from(v - 1).ok()?)
                });
                match (by_column.as_deref(), by_template) {
                    (Some(c), Some(t)) if c.starts_with(t) => letters_agree += 1,
                    (_, Some(_)) => letters_differ += 1,
                    (_, None) => letters_template_lacks += 1,
                }
            }
            let model_differs = d.model.as_deref() != Some(body.model.as_str());
            let texture_differs = body.texture != naked_texture;
            model_changed += usize::from(model_differs);
            texture_changed += usize::from(texture_differs);
            if (model_differs || texture_differs)
                && let Some(t) = &d.template
            {
                changed_templates.insert(t.clone());
            }
        }
    }
    println!(
        "modules loaded {modules}, failed {failed}, of {}",
        names.len()
    );
    println!("creature instances {creatures}; rule applies (split body) {split}");
    println!(
        "templates (rule applies) {}; wearing body armour {}; changing model or texture {}",
        templates.len(),
        armoured_templates.len(),
        changed_templates.len()
    );
    println!(
        "instances wearing body armour {armoured}; model differs {model_changed}; texture differs {texture_changed}"
    );
    println!(
        "body letter, base item `bodyvar` against template `BodyVariation`: agree {letters_agree}, differ {letters_differ}, template names none {letters_template_lacks}"
    );
    println!(
        "distinct body textures named: {} (worn {}, naked {}); missing from the stack {} (instances whose 01 fallback is held {fallback_held})",
        named_armoured.union(&named_naked).count(),
        named_armoured.len(),
        named_naked.len(),
        missing.len()
    );
}
