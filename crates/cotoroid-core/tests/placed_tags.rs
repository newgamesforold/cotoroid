// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! Which tag a placed object goes by when its placement and its template each
//! give one (`specs/module-loading.md`): a trigger its
//! template's in both games, a door its template's in KotOR I and its
//! placement's in KotOR II. Synthetic module only.

use crate::combat_common::module;

use cotoroid_core::synthetic::SYNTHETIC_MODULE;
use cotoroid_core::{LoadOptions, PlayerSpec, load_module_with_player};
use cotoroid_formats::gff::Value;
use cotoroid_protocol::EntityKind;
use cotoroid_resources::GameId;

/// The tags of the module's first object of `kind`, entered in `game`.
fn tag_of(game: GameId, kind: EntityKind) -> Option<String> {
    let mut m = module();
    m.set("syn_d.utd", "Tag", Value::ExoString("other_door".into()));
    m.set("syn_t.utt", "Tag", Value::ExoString("other_trig".into()));
    let mut manager = m.manager();
    manager.set_game_for_test(game);
    let loaded = load_module_with_player(
        &manager,
        SYNTHETIC_MODULE,
        3,
        &LoadOptions::default(),
        &PlayerSpec::default(),
    )
    .unwrap();
    loaded
        .world
        .module_view()
        .unwrap()
        .entities
        .iter()
        .find(|e| e.kind == kind)
        .and_then(|e| e.tag.clone())
}

#[test]
fn a_trigger_goes_by_its_templates_tag_in_both_games() {
    for game in [GameId::K1, GameId::K2] {
        assert_eq!(
            tag_of(game, EntityKind::Trigger).as_deref(),
            Some("other_trig"),
            "{game:?}"
        );
    }
}

#[test]
fn a_door_goes_by_its_templates_tag_in_kotor_1_and_its_placements_in_kotor_2() {
    assert_eq!(
        tag_of(GameId::K1, EntityKind::Door).as_deref(),
        Some("other_door")
    );
    assert_eq!(
        tag_of(GameId::K2, EntityKind::Door).as_deref(),
        Some("SYN_DOOR")
    );
}
