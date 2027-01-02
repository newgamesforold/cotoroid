// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used, clippy::print_stdout)]

//! T1 (licensed data, local only): which Force powers the level-up can offer
//! a Jedi from the shipped tables of both games (`specs/creature.md`
//! section 11). Prints counts only.
//!
//! The test does nothing for a game whose patched install the checkout's own
//! `config/local.paths.toml` does not name (it prints a `SKIPPED:` line).

use std::path::Path;

use cotoroid_resources::{ContentProfile, ProfileId, ResourceManager, StackOptions, find_path_ci};
use cotoroid_rules::{ClassId, PickState, RulesTables, SpellId};

/// The three base Jedi classes, the same rows in both games.
const BASE_JEDI: [ClassId; 3] = [ClassId(3), ClassId(4), ClassId(5)];

fn tables(id: ProfileId) -> Option<RulesTables> {
    let root = cotoroid_resources::developer_install(Path::new(env!("CARGO_MANIFEST_DIR")), id)
        .filter(|root| find_path_ci(root, "chitin.key").is_some_and(|p| p.is_file()));
    let Some(install_root) = root else {
        eprintln!("SKIPPED: a config/local.paths.toml naming the {id:?} install is needed");
        return None;
    };
    let profile = ContentProfile {
        id,
        install_root,
        language: "en".into(),
        k1cp_version: None,
        k1cp_hotfix: None,
        mod_set: None,
    };
    let (manager, _) = ResourceManager::open_profile(&profile, StackOptions::default()).unwrap();
    let mut rules = RulesTables::load(&manager).unwrap();
    rules.set_game_traits(manager.game().traits());
    Some(rules)
}

/// Every Force power of the table, and those of them that `class` could pick
/// at the highest level if it knew all the others.
fn reachable(rules: &RulesTables, class: ClassId) -> (Vec<SpellId>, Vec<SpellId>) {
    let powers: Vec<SpellId> = rules
        .spells
        .iter()
        .filter(|s| rules.is_force_power_user_type(s.user_type))
        .map(|s| s.id)
        .collect();
    let can = |spell: &SpellId| {
        let others: Vec<i32> = powers
            .iter()
            .filter(|p| *p != spell)
            .map(|p| i32::try_from(p.0).unwrap())
            .collect();
        let state = PickState {
            character_level: 50,
            feats: &[],
            ranks: &[],
            powers: &others,
            player: true,
        };
        rules.power_learnable(class, *spell, &state)
    };
    let open = powers.iter().copied().filter(can).collect();
    (powers, open)
}

#[test]
fn every_power_of_kotor_one_is_open_to_every_jedi_class() {
    let Some(rules) = tables(ProfileId::K1Patched) else {
        return;
    };
    for class in BASE_JEDI {
        let (powers, open) = reachable(&rules, class);
        println!("class {}: {} of {}", class.0, open.len(), powers.len());
        assert!(!powers.is_empty());
        assert_eq!(open, powers, "class {}", class.0);
    }
}

#[test]
fn the_milestone_powers_of_kotor_two_are_not_open_to_the_base_jedi_classes() {
    let Some(rules) = tables(ProfileId::K2Patched) else {
        return;
    };
    let grants = cotoroid_resources::GameId::K2.traits().class_power_grants;
    for class in BASE_JEDI {
        let (powers, open) = reachable(&rules, class);
        println!("class {}: {} of {}", class.0, open.len(), powers.len());
        assert!(!open.is_empty() && open.len() < powers.len());
        for grant in grants {
            let spell = SpellId(u32::try_from(grant.spell).unwrap());
            assert!(powers.contains(&spell), "{spell:?} is a power");
            assert!(!open.contains(&spell), "{spell:?} for class {}", class.0);
        }
    }
}
