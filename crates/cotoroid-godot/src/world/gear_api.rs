// SPDX-License-Identifier: GPL-3.0-or-later

//! The head gear and combat part of the `CotoroidWorld` node: a
//! second `#[godot_api]` block, as `party_api.rs`, so these stay out of the
//! main one. The scene (`scripts/gear.gd`) hangs the head-slot item on the head
//! model's `gogglehook` and lights a lightsaber blade while its wielder is in
//! combat or has it drawn. Presentation only; the model names come from [`crate::stepper::gear`].

use godot::prelude::*;

use super::CotoroidWorld;

#[godot_api(secondary)]
impl CotoroidWorld {
    /// The model resref of the item in the head slot of entity `i` (a mask:
    /// the base item's `itemclass` plus `_NNN`), or an empty string when it
    /// wears none or the item has no model.
    #[func]
    fn entity_head_gear_model(&self, i: i64) -> GString {
        Self::index(i)
            .and_then(|i| self.stepper.as_ref()?.entity_head_gear_model(i))
            .map_or_else(GString::new, |m| GString::from(m.as_str()))
    }

    /// The body model resref entity `i` shows now: the model its
    /// appearance row names for the body armour it wears. An empty string means
    /// no change: keep the descriptor's model.
    #[func]
    fn entity_body_model(&self, i: i64) -> GString {
        Self::index(i)
            .and_then(|i| self.stepper.as_ref()?.entity_body_model(i))
            .map_or_else(GString::new, |m| GString::from(m.as_str()))
    }

    /// The body texture resref entity `i` shows now (the row's `tex<letter>` and
    /// the armour's two-digit variation). An empty string means no change: the
    /// model's own texture. When the named texture is not in the cache, the same
    /// name with the last two digits replaced by `01` is the fallback.
    #[func]
    fn entity_body_texture(&self, i: i64) -> GString {
        Self::index(i)
            .and_then(|i| self.stepper.as_ref()?.entity_body_texture(i))
            .map_or_else(GString::new, |t| GString::from(t.as_str()))
    }

    /// The texture resref the head of entity `i` shows at its alignment
    /// (`heads.2da` `headtexe` to `headtexvvve`, `dark_looks.rs`). An empty
    /// string means the head model's own texture.
    #[func]
    fn entity_head_texture(&self, i: i64) -> GString {
        let found = Self::index(i).and_then(|index| {
            let stepper = self.stepper.as_ref()?;
            let stage = stepper.dark_stage(index);
            if stage == 0 {
                return None;
            }
            let head = self.head_model(i)?;
            self.audio_resources.as_ref()?.dark_looks().head_texture(
                stepper.sheet_appearance(index)?,
                head,
                stage,
            )
        });
        found.map_or_else(GString::new, GString::from)
    }

    /// Whether entity `i` is disguised as a full model that brings its own head
    /// (an `EffectDisguise`, e.g. the Disguise property of an armour): the
    /// scene draws no separate head and drops the one it has.
    #[func]
    fn entity_head_hidden(&self, i: i64) -> bool {
        Self::index(i)
            .and_then(|i| Some(self.stepper.as_ref()?.entity_head_hidden(i)))
            .unwrap_or(false)
    }

    /// Keeps the party's weapons out while out of combat (`stepper::drawn_weapons`):
    /// the ready pose and lit lightsabers. The HUD sends the action bar's pin.
    #[func]
    fn set_weapons_drawn(&mut self, drawn: bool) {
        if let Some(s) = self.stepper.as_mut() {
            s.set_weapons_drawn(drawn);
        }
    }

    /// Whether entity `i` has its weapon ready: in combat, or a party member
    /// whose weapon the player has drawn. Lights the lightsaber blades.
    #[func]
    fn entity_weapon_ready(&self, i: i64) -> bool {
        Self::index(i)
            .and_then(|i| Some(self.stepper.as_ref()?.entity_weapon_ready(i)))
            .unwrap_or(false)
    }

    /// Whether entity `i` is in combat (`GetIsInCombat`), from the snapshot.
    #[func]
    fn entity_in_combat(&self, i: i64) -> bool {
        Self::index(i)
            .and_then(|i| Some(self.stepper.as_ref()?.entity_in_combat(i)))
            .unwrap_or(false)
    }

    /// A script's `SetLightsaberPowered` override for entity `i`: -1 none, 0 forced off, 1 forced on.
    #[func]
    fn entity_saber_override(&self, i: i64) -> i64 {
        Self::index(i)
            .and_then(|i| Some(self.stepper.as_ref()?.entity_saber_override(i)))
            .unwrap_or(-1)
    }

    /// Whether the head gear of entity `i` is hidden: it takes part in a
    /// conversation whose file sets the head-gear option (`UnequipHItem`),
    /// as `entity_weapons_hidden` follows the held-item option.
    #[func]
    fn entity_head_gear_hidden(&self, i: i64) -> bool {
        Self::index(i)
            .and_then(|i| Some(self.stepper.as_ref()?.entity_head_gear_hidden(i)))
            .unwrap_or(false)
    }
}

#[godot_api(secondary)]
impl CotoroidWorld {
    /// (Inventory preview) The body party member `actor` (the packed handle
    /// `party_members` gives) would show with the item `item` in its body
    /// slot; `item` -1 means no armour. Nothing is equipped or changed. Keys:
    /// `ok` (false when the actor is unknown or the rule does not apply: keep
    /// the member's current model), `model` (body model resref) and `texture`
    /// (texture resref, empty when the model keeps its own; fall back to the
    /// same name with the last two digits `01` as `entity_body_texture` does),
    /// `headless` (the model brings its own head).
    /// Compare with `entity_body_model`/`entity_body_texture`, which give the
    /// worn armour's body.
    #[func]
    fn member_body_preview(&self, actor: i64, item: i64) -> VarDictionary {
        let mut d = VarDictionary::new();
        let shown = self.stepper.as_ref().and_then(|s| {
            let item = if item < 0 {
                None
            } else {
                Some(cotoroid_protocol::ItemId(u32::try_from(item).ok()?))
            };
            let actor = super::player_screens_api::unpack(actor)?;
            let body = s.member_body_preview(actor, item)?;
            Some((body, s.member_preview_hides_head(actor, item)))
        });
        d.set("ok", shown.is_some());
        let (model, texture, headless) = shown.map_or_else(Default::default, |(b, headless)| {
            (b.model, b.texture.unwrap_or_default(), headless)
        });
        d.set("headless", headless);
        d.set("model", &GString::from(model.as_str()).to_variant());
        d.set("texture", &GString::from(texture.as_str()).to_variant());
        d
    }

    /// (Inventory preview) The head gear model resref (`itemclass` + `_NNN`, as
    /// `entity_head_gear_model` gives for a worn one) that party member `actor` would show
    /// with the item `item` in the head slot. Empty when the item gives none or `actor` is
    /// unknown. Nothing is equipped.
    #[func]
    fn member_head_gear_preview(&self, actor: i64, item: i64) -> GString {
        let model = self.stepper.as_ref().and_then(|s| {
            let item = cotoroid_protocol::ItemId(u32::try_from(item).ok()?);
            s.member_head_gear_preview(super::player_screens_api::unpack(actor)?, Some(item))
        });
        model.map_or_else(GString::new, |m| GString::from(m.as_str()))
    }

    /// (Inventory preview) The model resref (as `entity_right_weapon_model` gives for a
    /// wielded one) that party member `actor` would hold with the item `item`. Empty when
    /// the item gives none or `actor` is unknown. Nothing is equipped.
    #[func]
    fn member_held_preview(&self, actor: i64, item: i64) -> GString {
        let model = self.stepper.as_ref().and_then(|s| {
            let item = cotoroid_protocol::ItemId(u32::try_from(item).ok()?);
            s.member_held_preview(super::player_screens_api::unpack(actor)?, item)
        });
        model.map_or_else(GString::new, |m| GString::from(m.as_str()))
    }

    /// (Inventory icons) The absolute path of the PNG of item `item`'s
    /// inventory icon (`i` + itemclass + `_` + three-digit model variation),
    /// converted from the game's GUI texture into the asset cache on first use
    /// (`<cache>/icons`). Empty when the item is unknown, the base item has no
    /// icon class, no content profile is open (`open_profile` or a loaded
    /// module) or the stack has no such texture. Load with
    /// `Image.load_from_file`.
    #[func]
    fn item_icon(&self, item: i64) -> GString {
        let resref = u32::try_from(item).ok().and_then(|i| {
            self.stepper
                .as_ref()?
                .item_icon_resref(cotoroid_protocol::ItemId(i))
        });
        self.icon_file_path(resref.as_deref())
    }

    /// (Item creation) The PNG of the icon an item made from `template` has,
    /// found and converted as `item_icon` does it. Empty when there is none.
    #[func]
    fn template_icon(&self, template: GString) -> GString {
        let resref = self
            .stepper
            .as_ref()
            .and_then(|s| s.template_icon_resref(&template.to_string()));
        self.icon_file_path(resref.as_deref())
    }

    /// (Character creation, level-up) The absolute path of the PNG of any GUI
    /// texture `resref`, such as a portrait (`portraits.2da` `baseresref`) or a
    /// feat or skill `icon`, converted into the asset cache on first use
    /// (`<cache>/icons`) exactly as `item_icon` does it. The name is case
    /// insensitive. Empty when the name is blank or not a resref, no content
    /// profile is open or the stack has no such texture. Load with
    /// `Image.load_from_file`.
    #[func]
    pub(crate) fn gui_icon(&self, resref: GString) -> GString {
        self.icon_file_path(gui_resref(&resref.to_string()).as_deref())
    }

    /// The PNG path of feat `row`'s icon, as `gui_icon`; empty when it has none.
    #[func]
    fn feat_icon(&self, row: i64) -> GString {
        let row = i32::try_from(row).ok();
        let icon = self
            .stepper
            .as_ref()
            .zip(row)
            .and_then(|(s, r)| s.feat_icon_resref(r));
        self.icon_file_path(icon.as_deref())
    }

    /// The PNG path of skill `row`'s icon, as `gui_icon`; empty when it has none.
    #[func]
    fn skill_icon(&self, row: i64) -> GString {
        let row = i32::try_from(row).ok();
        let icon = self
            .stepper
            .as_ref()
            .zip(row)
            .and_then(|(s, r)| s.skill_icon_resref(r));
        self.icon_file_path(icon.as_deref())
    }

    /// The PNG path of class `row`'s icon, as `gui_icon`; empty when it has none.
    #[func]
    fn class_icon(&self, row: i64) -> GString {
        let row = i32::try_from(row).ok();
        let icon = self
            .stepper
            .as_ref()
            .zip(row)
            .and_then(|(s, r)| s.class_icon_resref(r));
        self.icon_file_path(icon.as_deref())
    }

    /// The PNG path of planet `row`'s icon (`planetary.2da` `icon`), as
    /// `gui_icon`; empty when it has none.
    #[func]
    fn planet_icon(&self, row: i64) -> GString {
        let icon = usize::try_from(row).ok().and_then(|row| {
            let bytes = self
                .audio_resources
                .as_ref()?
                .read("planetary", cotoroid_resources::ResourceType::TwoDa)
                .ok()??;
            let table = cotoroid_formats::twoda::TwoDa::parse(&bytes).ok()?;
            gui_resref(table.cell_by_name(row, "icon")?)
        });
        self.icon_file_path(icon.as_deref())
    }

    /// The icon resref (see `item_icon`) without converting anything; empty
    /// when the item has none.
    #[func]
    fn item_icon_resref(&self, item: i64) -> GString {
        u32::try_from(item)
            .ok()
            .and_then(|i| {
                self.stepper
                    .as_ref()?
                    .item_icon_resref(cotoroid_protocol::ItemId(i))
            })
            .map_or_else(GString::new, |r| GString::from(r.as_str()))
    }
}

impl CotoroidWorld {
    /// The cached PNG of the portrait `base` at dark look `stage`
    /// (`dark_looks.rs`); the usual picture when the tables name none or the
    /// stack does not hold it.
    pub(super) fn portrait_path(&self, base: Option<&str>, stage: u8) -> GString {
        let dark = base
            .zip(self.audio_resources.as_ref())
            .and_then(|(b, r)| r.dark_looks().portrait(b, stage));
        if dark.is_some() {
            let path = self.icon_file_path(dark);
            if !path.is_empty() {
                return path;
            }
        }
        self.icon_file_path(base)
    }

    /// The cached PNG of the GUI texture `resref` (converted on first use), as
    /// a Godot string; empty when there is none, no cache directory or no
    /// open profile. Shared by `item_icon` and `gui_icon`.
    pub(super) fn icon_file_path(&self, resref: Option<&str>) -> GString {
        let Some(r) = resref else {
            return GString::new();
        };
        // The combat HUD asks every frame; the answer does not change.
        if let Some(known) = self.icon_paths.borrow().get(r) {
            return known.clone();
        }
        let (Some(dir), Some(resources)) =
            (self.cache_dir.as_deref(), self.audio_resources.as_ref())
        else {
            return GString::new();
        };
        // A texture the stack lacks stays missing: remembered as empty.
        let found = resources.icon_file(dir, r).map_or_else(GString::new, |p| {
            GString::from(p.to_string_lossy().as_ref())
        });
        self.icon_paths
            .borrow_mut()
            .insert(r.to_owned(), found.clone());
        found
    }
}

/// A GUI texture name as the cache keys it: trimmed, lowercase, at most 16
/// characters of letters, digits, `_` and `-`. `None` for a blank cell
/// (`****`), an over-long name or anything that could be a path.
fn gui_resref(name: &str) -> Option<String> {
    let name = name.trim().to_ascii_lowercase();
    let ok = !name.is_empty()
        && name != "****"
        && name.len() <= 16
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
    ok.then_some(name)
}

#[cfg(test)]
mod tests {
    use super::gui_resref;

    #[test]
    fn a_gui_texture_name_is_normalised_and_paths_are_refused() {
        assert_eq!(gui_resref("  Po_PHeadF01 ").as_deref(), Some("po_pheadf01"));
        assert_eq!(gui_resref("ifx_aim-1").as_deref(), Some("ifx_aim-1"));
        for bad in [
            "",
            "   ",
            "****",
            "../x",
            "a/b",
            r"a\b",
            "a.png",
            "x".repeat(17).as_str(),
        ] {
            assert_eq!(gui_resref(bad), None, "{bad:?}");
        }
    }
}
