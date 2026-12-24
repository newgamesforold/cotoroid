// SPDX-License-Identifier: GPL-3.0-or-later

//! What the scene draws on the head and in the hands besides the models the
//! snapshot already names: the head-slot item (a mask, hung at
//! the head model's `gogglehook`) and whether an entity is in combat (a
//! lightsaber blade is lit while its wielder is).
//!
//! Presentation only. The model comes from the core's own rule for held items,
//! [`cotoroid_core::World::equipped_weapon_model`]: the base item's
//! `itemclass` plus `_NNN` of its model variation. A head item whose base item
//! has no `itemclass` (the droid sensors) has no model, so the scene draws
//! nothing for it. Nothing here reaches the core, the protocol or a save.

use cotoroid_core::items::slots;

use super::Stepper;

impl Stepper {
    /// The model resref of the item in the head slot of entity `index`
    /// (`itemclass` + `_NNN`), or `None` when it wears none, the base item has
    /// no model, or only creatures and the player can wear one.
    #[must_use]
    pub fn entity_head_gear_model(&self, index: usize) -> Option<String> {
        let id = self.entity_id(index)?;
        self.world.equipped_weapon_model(id, slots::HEAD)
    }

    /// The body model resref entity `index` shows now: its
    /// appearance row's `model<letter>` for the worn body armour
    /// ([`cotoroid_core::World::body_appearance`]), or `None` when the rule
    /// does not apply (not a creature, not a split body): the scene keeps the
    /// descriptor's model.
    #[must_use]
    pub fn entity_body_model(&self, index: usize) -> Option<String> {
        Some(self.world.body_appearance(self.entity_id(index)?)?.model)
    }

    /// The body texture resref entity `index` shows now (`tex<letter>` plus the
    /// two-digit variation), or `None` when the rule names none: the model keeps
    /// the textures it names itself. The scene falls back to the same name with
    /// variation `01` when the variation is not in its cache.
    #[must_use]
    pub fn entity_body_texture(&self, index: usize) -> Option<String> {
        self.world.body_appearance(self.entity_id(index)?)?.texture
    }

    /// Whether entity `index` shows a body that brings its own head (a
    /// disguise, or the Handmaiden's own clothes,
    /// [`cotoroid_core::World::body_hides_head`]): the scene draws no separate
    /// head on it.
    #[must_use]
    pub fn entity_head_hidden(&self, index: usize) -> bool {
        self.entity_id(index)
            .is_some_and(|id| self.world.body_hides_head(id))
    }

    /// (Inventory preview) The body party member `actor` would show with
    /// `item` in the body slot (`None`: nothing), by
    /// [`cotoroid_core::World::body_appearance_with`]. `None` when the rule
    /// does not apply.
    #[must_use]
    pub fn member_body_preview(
        &self,
        actor: cotoroid_protocol::EntityId,
        item: Option<cotoroid_protocol::ItemId>,
    ) -> Option<cotoroid_core::items::BodyAppearance> {
        self.world.body_appearance_with(actor, item)
    }

    /// (Inventory preview) Whether the body of [`Self::member_body_preview`]
    /// brings its own head.
    #[must_use]
    pub fn member_preview_hides_head(
        &self,
        actor: cotoroid_protocol::EntityId,
        item: Option<cotoroid_protocol::ItemId>,
    ) -> bool {
        self.world.body_hides_head_with(actor, item)
    }

    /// (Inventory preview) The head gear model party member `actor` would show with
    /// `item` in the head slot (`None`: nothing), by
    /// [`cotoroid_core::World::head_gear_model_with`].
    #[must_use]
    pub fn member_head_gear_preview(
        &self,
        actor: cotoroid_protocol::EntityId,
        item: Option<cotoroid_protocol::ItemId>,
    ) -> Option<String> {
        self.world.head_gear_model_with(actor, item)
    }

    /// (Inventory preview) The model of the item `item` as party member `actor` would hold it
    /// ([`cotoroid_core::World::held_model_with`]).
    #[must_use]
    pub fn member_held_preview(
        &self,
        actor: cotoroid_protocol::EntityId,
        item: cotoroid_protocol::ItemId,
    ) -> Option<String> {
        self.world.held_model_with(actor, item)
    }

    /// (Inventory icons) The icon resref of `item` (lowercase), from the core.
    #[must_use]
    pub fn item_icon_resref(&self, item: cotoroid_protocol::ItemId) -> Option<String> {
        self.world.item_icon_resref(item)
    }

    /// (Item creation) The icon resref of an item made from `template`.
    #[must_use]
    pub fn template_icon_resref(&self, template: &str) -> Option<String> {
        self.world.template_icon_resref(template)
    }

    /// Whether entity `index` is in combat as the scene should show it: the
    /// flag the core puts in every snapshot (`GetIsInCombat`), or the ready
    /// stance a scripted attack of a cutscene holds (see
    /// `scripted_ready`; presentation only, the core's flag is untouched).
    /// False for an unknown entity.
    #[must_use]
    pub fn entity_in_combat(&self, index: usize) -> bool {
        self.entity_view(index)
            .is_some_and(|v| v.in_combat || self.scripted_ready_now(v.id))
    }

    /// A script's `SetLightsaberPowered` override for entity `index`, from the snapshot's
    /// presentation view: -1 none, 0 forced off, 1 forced on (also -1 for an unknown entity).
    #[must_use]
    pub fn entity_saber_override(&self, index: usize) -> i64 {
        let Some(v) = self.entity_view(index) else {
            return -1;
        };
        self.current
            .presentation
            .lightsabers
            .iter()
            .find(|l| l.entity == v.id && l.overridden)
            .map_or(-1, |l| i64::from(l.powered))
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::Arc;

    use cotoroid_core::items::{Item, ItemLocation};
    use cotoroid_core::synthetic::{self, SYNTHETIC_MODULE};
    use cotoroid_core::{World, load_module};
    use cotoroid_formats::twoda::TwoDa;
    use cotoroid_protocol::EntityId;
    use cotoroid_resources::{
        MemoryProvider, ProviderKind, ResourceKey, ResourceManager, SharedProvider,
    };

    use super::super::StepperConfig;
    use super::*;

    const MASK: i32 = 0;
    const SABER: i32 = 1;
    const SENSOR: i32 = 2;

    fn baseitems() -> Vec<u8> {
        let cols = ["label", "equipableslots", "itemclass"];
        let mut t = TwoDa::new(cols.iter().map(|c| (*c).to_owned()).collect());
        for (label, slots, class) in [
            ("syn_mask", "0x1", "I_Mask"),
            ("syn_saber", "0x10", "w_lghtsbr"),
            ("syn_sensor", "0x1", ""),
        ] {
            t.push_row(vec![
                Some(label.into()),
                Some(slots.into()),
                (!class.is_empty()).then(|| class.into()),
            ]);
        }
        t.to_binary().unwrap()
    }

    fn world() -> World {
        let mut p = MemoryProvider::new("synthetic", ProviderKind::Override);
        for (name, bytes) in synthetic::module_files() {
            p.push(ResourceKey::parse(&name).unwrap(), bytes);
        }
        p.push(ResourceKey::parse("baseitems.2da").unwrap(), baseitems());
        let mut layers: BTreeMap<ProviderKind, Vec<SharedProvider>> = BTreeMap::new();
        layers.insert(ProviderKind::Override, vec![Arc::new(p)]);
        let manager = ResourceManager::from_layers(layers).unwrap();
        load_module(&manager, SYNTHETIC_MODULE, 0).unwrap().world
    }

    fn item(base_item: i32, variation: u8, owner: EntityId, slot: u8) -> Item {
        Item {
            template: None,
            tag: format!("syn_item_{base_item}"),
            base_item,
            stack_size: 1,
            charges: 0,
            plot: false,
            identified: true,
            stolen: false,
            droppable: true,
            non_equippable: false,
            properties: 0,
            props: Vec::new(),
            model_variation: variation,
            texture_variation: 0,
            value: 0,
            text: None,
            upgrades: Vec::new(),
            arrived: 0,
            location: ItemLocation::Equipped { owner, slot },
        }
    }

    #[test]
    fn an_equipped_mask_names_its_model_and_nothing_else_does() {
        let mut w = world();
        let player = w.player().expect("player");
        let creature = w
            .snapshot()
            .entities
            .iter()
            .find(|e| e.id != player && e.kind == cotoroid_protocol::EntityKind::Creature)
            .map(|e| e.id)
            .expect("creature");
        w.add_item(item(MASK, 2, player, slots::HEAD)).unwrap();
        w.add_item(item(SABER, 1, player, slots::RIGHT_WEAPON))
            .unwrap();
        w.add_item(item(SENSOR, 1, creature, slots::HEAD)).unwrap();
        let s = Stepper::with_world(w, StepperConfig::new(0));
        let p = s.player_index().unwrap();
        let c = s.index_of(creature).unwrap();
        // The mask: the base item's class, lower case, and its variation.
        assert_eq!(s.entity_head_gear_model(p).as_deref(), Some("i_mask_002"));
        // The saber is a held weapon, not head gear.
        assert_eq!(s.entity_right_weapon_model(p), Some("w_lghtsbr_001"));
        // A head item without an item class draws nothing.
        assert_eq!(s.entity_head_gear_model(c), None);
        // Doors and the like, and indices past the table, have none.
        let door = (0..s.entity_count())
            .find(|i| s.entity_view(*i).unwrap().kind == cotoroid_protocol::EntityKind::Door)
            .unwrap();
        assert_eq!(s.entity_head_gear_model(door), None);
        assert_eq!(s.entity_head_gear_model(999), None);
    }

    #[test]
    fn no_mask_means_no_model_and_unequipping_clears_it() {
        // Without one.
        let s = Stepper::with_world(world(), StepperConfig::new(0));
        assert_eq!(s.entity_head_gear_model(s.player_index().unwrap()), None);
        // With one, until the leader takes it off.
        let mut w = world();
        let player = w.player().expect("player");
        let id = w.add_item(item(MASK, 1, player, slots::HEAD)).unwrap();
        let mut s = Stepper::with_world(w, StepperConfig::new(0));
        let p = s.player_index().unwrap();
        assert_eq!(s.entity_head_gear_model(p).as_deref(), Some("i_mask_001"));
        s.unequip(id).expect("queued");
        for _ in 0..3 {
            s.advance(1.0 / 60.0);
        }
        assert_eq!(s.entity_head_gear_model(p), None);
    }

    /// A world with the synthetic rules tables, a split-body appearance row 0
    /// (the creature's and the player's) and a body-type `bodyvar` on the plate.
    fn armoured_world() -> World {
        let mut p = MemoryProvider::new("synthetic", ProviderKind::Override);
        for (name, bytes) in synthetic::module_files() {
            p.push(ResourceKey::parse(&name).unwrap(), bytes);
        }
        let mut source = cotoroid_rules::testing::synthetic_source();
        for name in [
            "classes",
            "exptable",
            "xptable",
            "feat",
            "skills",
            "racialtypes",
            "creaturesize",
            "featgain",
            "classpowergain",
            "acbonus",
            "spells",
            "t_atk_a",
            "t_atk_b",
            "t_st_a",
            "t_st_b",
            "t_st_c",
        ] {
            let table = source.remove(name).unwrap();
            p.push(
                ResourceKey::parse(&format!("{name}.2da")).unwrap(),
                table.to_binary().unwrap(),
            );
        }
        let mut items = source.remove("baseitems").unwrap();
        items.columns.push("bodyvar".into());
        for (row, v) in items.rows.iter_mut().zip(["", "", "b", "", ""]) {
            row.cells.push((!v.is_empty()).then(|| v.to_owned()));
        }
        p.push(
            ResourceKey::parse("baseitems.2da").unwrap(),
            items.to_binary().unwrap(),
        );
        let columns = [
            "label",
            "modeltype",
            "race",
            "modela",
            "modelb",
            "texa",
            "texb",
        ];
        let mut t = TwoDa::new(columns.iter().map(|c| (*c).to_owned()).collect());
        t.push_row(
            ["syn", "B", "syn_mc", "syn_mc", "syn_mb", "Syn_Ta", "syn_tb"]
                .iter()
                .map(|c| Some((*c).to_owned()))
                .collect(),
        );
        // Row 1: a full model (a disguise target).
        t.push_row(
            ["full", "F", "syn_full", "****", "****", "****", "****"]
                .iter()
                .map(|c| (*c != "****").then(|| (*c).to_owned()))
                .collect(),
        );
        p.push(
            ResourceKey::parse("appearance.2da").unwrap(),
            t.to_binary().unwrap(),
        );
        let (mdl, mdx) = cotoroid_formats::mdl::synthetic::SyntheticModel::new("syn_mc").build();
        p.push(ResourceKey::parse("syn_mc.mdl").unwrap(), mdl);
        p.push(ResourceKey::parse("syn_mc.mdx").unwrap(), mdx);
        let mut layers: BTreeMap<ProviderKind, Vec<SharedProvider>> = BTreeMap::new();
        layers.insert(ProviderKind::Override, vec![Arc::new(p)]);
        let manager = ResourceManager::from_layers(layers).unwrap();
        let spec = cotoroid_core::PlayerSpec {
            appearance: Some(0),
            ..Default::default()
        };
        cotoroid_core::load_module_with_player(
            &manager,
            SYNTHETIC_MODULE,
            0,
            &cotoroid_core::LoadOptions::default(),
            &spec,
        )
        .unwrap()
        .world
    }

    #[test]
    fn the_body_funcs_follow_the_worn_armour_and_unequipping_restores() {
        let mut w = armoured_world();
        let player = w.player().expect("player");
        let id = w
            .add_item({
                let mut armour = item(2, 1, player, slots::BODY);
                armour.texture_variation = 4;
                armour
            })
            .unwrap();
        let mut s = Stepper::with_world(w, StepperConfig::new(0));
        let p = s.player_index().unwrap();
        // Armour: the letter's model and texture, with the two-digit variation.
        assert_eq!(s.entity_body_model(p).as_deref(), Some("syn_mb"));
        assert_eq!(s.entity_body_texture(p).as_deref(), Some("syn_tb04"));
        // The other creature wears none: the default body.
        let c = (0..s.entity_count())
            .find(|i| {
                *i != p
                    && s.entity_view(*i).unwrap().kind == cotoroid_protocol::EntityKind::Creature
            })
            .unwrap();
        assert_eq!(s.entity_body_model(c).as_deref(), Some("syn_mc"));
        assert_eq!(s.entity_body_texture(c).as_deref(), Some("syn_ta01"));
        s.unequip(id).expect("queued");
        for _ in 0..3 {
            s.advance(1.0 / 60.0);
        }
        assert_eq!(s.entity_body_model(p).as_deref(), Some("syn_mc"));
        assert_eq!(s.entity_body_texture(p).as_deref(), Some("syn_ta01"));
        // Doors and indices past the table: no change.
        let door = (0..s.entity_count())
            .find(|i| s.entity_view(*i).unwrap().kind == cotoroid_protocol::EntityKind::Door)
            .unwrap();
        assert_eq!(
            (s.entity_body_model(door), s.entity_body_texture(door)),
            (None, None)
        );
        assert_eq!(
            (s.entity_body_model(999), s.entity_body_texture(999)),
            (None, None)
        );
    }

    #[test]
    fn a_disguise_shows_the_disguise_model_over_the_armour_and_hides_the_head_pt8_8() {
        let mut w = armoured_world();
        let player = w.player().expect("player");
        w.add_item(item(2, 1, player, slots::BODY)).unwrap();
        let effect = w.test_apply_effect(
            player,
            cotoroid_core::EffectKind::Disguise { appearance: 1 },
            cotoroid_protocol::EffectDuration::Permanent,
            0,
            None,
        );
        let s = Stepper::with_world(w, StepperConfig::new(0));
        let p = s.player_index().unwrap();
        assert_eq!(s.entity_body_model(p).as_deref(), Some("syn_full"));
        assert_eq!(s.entity_body_texture(p), None);
        assert!(s.entity_head_hidden(p));
        // The other creature is not disguised.
        let c = (0..s.entity_count())
            .find(|i| {
                *i != p
                    && s.entity_view(*i).unwrap().kind == cotoroid_protocol::EntityKind::Creature
            })
            .unwrap();
        assert!(!s.entity_head_hidden(c));
        assert!(!s.entity_head_hidden(999));
        // Back to the armour's body once the disguise ends.
        let mut w = armoured_world();
        let player = w.player().expect("player");
        w.add_item(item(2, 1, player, slots::BODY)).unwrap();
        let id = w
            .test_apply_effect(
                player,
                cotoroid_core::EffectKind::Disguise { appearance: 1 },
                cotoroid_protocol::EffectDuration::Permanent,
                0,
                None,
            )
            .unwrap();
        assert!(effect.is_some());
        assert_eq!(w.test_remove_effect(player, id), 1);
        let s = Stepper::with_world(w, StepperConfig::new(0));
        let p = s.player_index().unwrap();
        assert_eq!(s.entity_body_model(p).as_deref(), Some("syn_mb"));
        assert!(!s.entity_head_hidden(p));
    }

    #[test]
    fn the_synthetic_world_without_rules_changes_no_body() {
        let s = Stepper::with_world(world(), StepperConfig::new(0));
        let p = s.player_index().unwrap();
        assert_eq!(
            (s.entity_body_model(p), s.entity_body_texture(p)),
            (None, None)
        );
    }

    #[test]
    fn in_combat_is_the_snapshots_flag() {
        let mut s = Stepper::with_world(world(), StepperConfig::new(0));
        let p = s.player_index().unwrap();
        assert!(!s.entity_in_combat(p));
        s.current.entities[p].in_combat = true;
        assert!(s.entity_in_combat(p));
        assert!(!s.entity_in_combat(999));
    }

    #[test]
    fn saber_override_is_read_from_the_presentation_view() {
        use cotoroid_protocol::LightsaberView;
        let mut s = Stepper::with_world(world(), StepperConfig::new(0));
        let p = s.player_index().unwrap();
        let id = s.entity_view(p).unwrap().id;
        assert_eq!(s.entity_saber_override(p), -1);
        let mut view = LightsaberView {
            entity: id,
            overridden: true,
            powered: true,
        };
        s.current.presentation.lightsabers = vec![view];
        assert_eq!(s.entity_saber_override(p), 1);
        view.powered = false;
        s.current.presentation.lightsabers = vec![view];
        assert_eq!(s.entity_saber_override(p), 0);
        view.overridden = false;
        s.current.presentation.lightsabers = vec![view];
        assert_eq!(s.entity_saber_override(p), -1);
        assert_eq!(s.entity_saber_override(999), -1);
    }
}
