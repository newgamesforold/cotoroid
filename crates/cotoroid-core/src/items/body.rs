// SPDX-License-Identifier: GPL-3.0-or-later

//! The body a humanoid shows (`specs/module-loading.md`,
//! "Armour bodies"): the model and the texture the body-slot item selects.
//!
//! The rule is the one the reference engines use for a creature whose
//! `appearance.2da` `modeltype` is `B` (a split body, with a separate head):
//!
//! * the letter is the `bodyvar` column of the worn body item's base item
//!   (`baseitems.2da`), `a` when nothing is worn or the column holds none;
//! * the model is the appearance row's `model<letter>`, falling back to
//!   `modela` when that cell is blank;
//! * the texture is the row's `tex<letter>` followed by the two-digit
//!   texture variation: the item's `TextureVar` (at least 1), or 1 when
//!   nothing is worn. A blank `tex<letter>` cell names no texture: the model
//!   keeps the textures its own file names;
//! * a wearer on the dark side shows the row's `tex<letter>evil` instead,
//!   where the cell is filled. From which alignment
//!   is the game's ([`GameTraits::dark_body_up_to`]); which bodies have one is
//!   the table's: the bare body in KotOR I, a few outfits too in KotOR II. Its
//!   number is always `01`, whatever the armour's variation);
//! * a `model<letter>` cell of `&` and a number points at another row, which
//!   is read instead (KotOR II's Handmaiden: one row for her own clothes, a
//!   full model with its head, and one for everything else, a split body).
//!   The original changes the creature's stored
//!   row with her armour; here the query follows the pointer and nothing is
//!   stored.
//!
//! A creature of any other `modeltype` is a full model (`race`) that wears no
//! armour. Its row's `racetex` names the texture of the whole body, which is how
//! one model serves aliens, droids and beasts of several colours; a blank cell
//! leaves the model its own textures.
//!
//! [`GameTraits::dark_body_up_to`]: cotoroid_resources::GameTraits::dark_body_up_to
//!
//! References (meaning only; no code is taken): KotOR.js
//! `SWCreatureAppearance.getBodyModelInfo` (`src/engine/rules/`) and
//! `ModuleCreature.loadBody`; reone `Creature::getBodyModelName` and
//! `getBodyTextureName` (`src/libs/game/object/creature.cpp`), `Item::loadUTI`.
//!
//! Presentation only: a pure read. The query reads the rules tables of the
//! world (content, digested in a save) and the item store; it changes no
//! state and nothing it returns is hashed or saved. The World cannot see the
//! resource stack, so it cannot tell whether the model or texture it names
//! exists; the frontend falls back (to the descriptor model, and for a
//! texture to the same name with variation `01`, then to the model's own).

use cotoroid_protocol::{EntityId, EntityKind};
use cotoroid_resources::GameId;
use cotoroid_rules::{AppearanceId, BaseItemId};

use super::slots;
use crate::world::World;

/// The body model and texture a creature shows now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BodyAppearance {
    /// The body model resref (lowercase).
    pub model: String,
    /// The body texture resref (lowercase), or `None` when the appearance row
    /// names none for the chosen letter (the model keeps its own textures).
    pub texture: Option<String>,
}

/// A 2DA cell kept as a resref: trimmed, lowercase, `None` when blank or `****`.
fn resref(cell: Option<&Option<String>>) -> Option<String> {
    let v = cell?.as_deref()?.trim();
    (!v.is_empty() && v != "****" && !v.eq_ignore_ascii_case("null"))
        .then(|| v.to_ascii_lowercase())
}

/// The body letter a `bodyvar` cell names: one letter. KotOR I has `a` to `j`,
/// KotOR II `a` to `n`; a letter without columns shows `modela`.
fn letter(cell: Option<&Option<String>>) -> Option<char> {
    let v = resref(cell)?;
    let mut chars = v.chars();
    let c = chars.next()?;
    (chars.next().is_none() && c.is_ascii_lowercase()).then_some(c)
}

impl World {
    /// The `appearance.2da` row `entity` is disguised as now: the
    /// parameter of the newest `EffectDisguise` on it (a worn item's Disguise
    /// property, or a script's effect), `None` when it has none. A row below
    /// zero is no disguise. Pure; the effect list is saved state.
    #[must_use]
    pub fn disguise_of(&self, entity: EntityId) -> Option<i32> {
        self.effects_of(entity)
            .iter()
            .rev()
            .find_map(|e| match e.kind {
                crate::effects::EffectKind::Disguise { appearance } if appearance >= 0 => {
                    Some(appearance)
                }
                _ => None,
            })
    }

    /// The appearance row `entity` shows: its disguise, else the row of
    /// its sheet. `None` for an entity without a sheet.
    #[must_use]
    pub fn effective_appearance(&self, entity: EntityId) -> Option<i32> {
        self.disguise_of(entity)
            .or_else(|| self.sheet(entity).map(|s| s.appearance))
    }

    /// Whether `entity`'s body brings its own head with `armour` in its body
    /// slot, so its head model must not be drawn: a disguise
    /// ([`World::disguise_hides_head`]), or a row that points at others and
    /// comes to a full model (the Handmaiden's own clothes). Pure.
    #[must_use]
    pub fn body_hides_head_with(
        &self,
        entity: EntityId,
        armour: Option<crate::items::ItemId>,
    ) -> bool {
        if self.disguise_of(entity).is_none()
            && let (Some(sheet), Some(rules)) = (self.sheet(entity), self.rules.as_ref())
            && points_elsewhere(rules, sheet.appearance)
        {
            let base_item = armour
                .and_then(|id| self.items.store.get(id))
                .map(|i| i.base_item);
            let letter = body_letter(rules, base_item);
            let row = pointed_row(rules, sheet.appearance, letter, sheet.good_evil);
            return split_body_base(rules, row).is_none();
        }
        self.disguise_hides_head(entity)
    }

    /// [`World::body_hides_head_with`] for what `entity` wears now.
    #[must_use]
    pub fn body_hides_head(&self, entity: EntityId) -> bool {
        self.body_hides_head_with(entity, self.items.store.equipped(entity, slots::BODY))
    }

    /// Whether the body of a disguise, or of the appearance a script
    /// gave (`ChangeObjectAppearance`), brings its own head, so the
    /// wearer's head model must not be drawn: the disguise row is not a split
    /// body (`modeltype` other than `B`: a full model). `false` without a
    /// disguise, without rules, and for a split-body disguise (the wearer's
    /// head stays; the heads table is not read here).
    #[must_use]
    pub fn disguise_hides_head(&self, entity: EntityId) -> bool {
        let changed = || {
            self.sheet(entity)
                .filter(|s| s.appearance_changed)
                .map(|s| s.appearance)
        };
        let row = self.disguise_of(entity).or_else(changed);
        let (Some(row), Some(rules)) = (row, self.rules.as_ref()) else {
            return false;
        };
        split_body_base(rules, row).is_none()
    }

    /// The switch of a creature whose appearance row points at another row
    /// for its body (KotOR II): the stored row becomes the row that shows the
    /// body of what it wears now (the pointers followed, then the game's row
    /// for its side of the alignment), so `GetAppearanceType` and a save hold
    /// that row (ADR-0031 amendment 50). The look does not change: the
    /// query follows the same pointers from the stored row. A row that points
    /// nowhere, a disguise (its own row shows, the stored one waits) and a
    /// world without rules are left alone. Returns whether the row changed.
    pub(crate) fn follow_appearance_pointer(&mut self, entity: EntityId) -> bool {
        if self.disguise_of(entity).is_some() {
            return false;
        }
        let Some(rules) = self.rules.as_ref() else {
            return false;
        };
        let Some(sheet) = self.sheet(entity) else {
            return false;
        };
        if !points_elsewhere(rules, sheet.appearance) {
            return false;
        }
        let base_item = self
            .items
            .store
            .equipped(entity, slots::BODY)
            .and_then(|id| self.items.store.get(id))
            .map(|i| i.base_item);
        let row = pointed_row(
            rules,
            sheet.appearance,
            body_letter(rules, base_item),
            sheet.good_evil,
        );
        if row == sheet.appearance {
            return false;
        }
        if let Some(s) = self.sheet_mut(entity) {
            s.appearance = row;
        }
        true
    }

    /// [`World::follow_appearance_pointer`] for every creature: the rebuild
    /// a module load does.
    pub(crate) fn follow_appearance_pointers(&mut self) {
        let ids: Vec<EntityId> = self.entities.keys().copied().collect();
        for id in ids {
            self.follow_appearance_pointer(id);
        }
    }

    /// `ChangeObjectAppearance`: a creature takes another row
    /// of `appearance.2da` and shows its body. The head of a split body stays
    /// the creature's own (provisional). Anything else, and a row the table
    /// lacks, is left alone (counted).
    pub(crate) fn change_appearance(&mut self, entity: EntityId, row: i32) {
        let known = u32::try_from(row).ok().is_some_and(|r| {
            self.rules
                .as_deref()
                .is_some_and(|t| t.appearances.get(AppearanceId(r)).is_some())
        });
        match self.sheet_mut(entity).filter(|_| known) {
            Some(s) => {
                s.appearance = row;
                s.appearance_changed = true;
            }
            None => self.presentation.stats.bump("change_appearance_refused"),
        }
    }

    /// The model the module's descriptor of `entity` names (`""` for a
    /// descriptor without one), `None` for an entity the module did not place.
    fn descriptor_model(&self, entity: EntityId) -> Option<&str> {
        let view = self.module_view()?;
        let d = view.entities.iter().find(|d| d.id == entity)?;
        Some(d.model.as_deref().unwrap_or_default())
    }

    /// The body model and texture `entity` should show now: its
    /// appearance row and the item in its body slot. `None` for anything that
    /// is not a creature or the player, for a world without rules tables, and
    /// when the rule does not apply (a full model whose row names no `racetex`,
    /// a row that is not in `appearance.2da`, or a body the descriptor
    /// built from another model than `modela`); the frontend then keeps the
    /// descriptor's model and the model's own texture.
    ///
    /// Pure and cheap: it changes no state. See the module docs for the rule.
    #[must_use]
    pub fn body_appearance(&self, entity: EntityId) -> Option<BodyAppearance> {
        let worn = self.items.store.equipped(entity, slots::BODY);
        self.body_appearance_with(entity, worn)
    }

    /// (Inventory preview) The body `entity` would show if `armour` (an item,
    /// or `None` for nothing) were in its body slot: the same rule as
    /// [`World::body_appearance`], which calls this with the item worn now.
    /// Pure: nothing is equipped, changed or hashed; the item need not be
    /// owned by `entity`.
    #[must_use]
    pub fn body_appearance_with(
        &self,
        entity: EntityId,
        armour: Option<crate::items::ItemId>,
    ) -> Option<BodyAppearance> {
        let e = self.entities.get(&entity)?;
        if !matches!(e.kind, EntityKind::Creature | EntityKind::Player) {
            return None;
        }
        let rules = self.rules.as_ref()?;
        let sheet = self.sheet(entity)?;
        // A disguise replaces the whole body, the worn armour
        // included: the row it names is shown as that row's own model.
        if let Some(row) = self.disguise_of(entity) {
            return disguise_body(rules, row, sheet.good_evil);
        }
        if points_elsewhere(rules, sheet.appearance) {
            let item = armour.and_then(|id| self.items.store.get(id));
            return body_appearance_for(
                rules,
                sheet.appearance,
                item.map(|i| (i.base_item, i.texture_variation)),
                sheet.good_evil,
            );
        }
        // The row a script gave it, whatever body its
        // template made: a full model has no armour to show.
        if sheet.appearance_changed && split_body_base(rules, sheet.appearance).is_none() {
            return disguise_body(rules, sheet.appearance, sheet.good_evil);
        }
        let Some(base) = split_body_base(rules, sheet.appearance) else {
            // A full model wears no armour, but its row may name the colours.
            return disguise_body(rules, sheet.appearance, sheet.good_evil).filter(|b| {
                b.texture.is_some() && self.descriptor_model(entity).is_none_or(|m| m == b.model)
            });
        };
        // The descriptor's body must be this row's split body: a creature that
        // fell back to its `race` model (or has no model) is a different body.
        if !sheet.appearance_changed
            && self
                .descriptor_model(entity)
                .is_some_and(|m| m != base.as_str())
        {
            return None;
        }

        let item = armour.and_then(|id| self.items.store.get(id));
        body_appearance_for(
            rules,
            sheet.appearance,
            item.map(|i| (i.base_item, i.texture_variation)),
            sheet.good_evil,
        )
    }
}

/// The body of `appearance.2da` row `row` as it stands, without armour (a
/// disguise, or a creature that is a full model): a split body shows its
/// `modela` with the row's default texture; any other row shows its full model
/// (`race`, else `modela`) with the row's `racetex`, or with the textures the
/// model names itself where that cell is blank. `None` for a row the table
/// lacks or that names no model.
fn disguise_body(
    rules: &cotoroid_rules::RulesTables,
    row: i32,
    good_evil: i32,
) -> Option<BodyAppearance> {
    if split_body_base(rules, row).is_some() {
        return body_appearance_for(rules, row, None, good_evil);
    }
    let r = rules
        .appearances
        .get(AppearanceId(u32::try_from(row).ok()?))?;
    let model = resref(r.extra.get("race")).or_else(|| resref(r.extra.get("modela")))?;
    Some(BodyAppearance {
        model,
        texture: resref(r.extra.get("racetex")),
    })
}

/// The `modela` model of an `appearance.2da` row whose `modeltype` is `B` (a
/// split body): `None` for a row that is not in the table, is another model
/// type, or names no `modela`.
fn split_body_base(rules: &cotoroid_rules::RulesTables, appearance: i32) -> Option<String> {
    let row = rules
        .appearances
        .get(AppearanceId(u32::try_from(appearance).ok()?))?;
    if !row.model_type()?.eq_ignore_ascii_case("b") {
        return None;
    }
    resref(row.extra.get("modela"))
}

/// The row a cell of `&` and a number points at.
fn pointer(cell: Option<&Option<String>>) -> Option<i32> {
    cell?.as_deref()?.trim().strip_prefix('&')?.parse().ok()
}

fn appearance_row(
    rules: &cotoroid_rules::RulesTables,
    row: i32,
) -> Option<&cotoroid_rules::AppearanceRow> {
    rules
        .appearances
        .get(AppearanceId(u32::try_from(row).ok()?))
}

/// Whether a body model of row `row` is another row's.
fn points_elsewhere(rules: &cotoroid_rules::RulesTables, row: i32) -> bool {
    appearance_row(rules, row)
        .is_some_and(|r| ('a'..='n').any(|l| pointer(r.extra.get(&format!("model{l}"))).is_some()))
}

/// The row that shows the body of letter `letter` for a creature of row `row`:
/// the pointers followed (at most four, a ring of them ends there), and then
/// the game's row for that side of the alignment, if it has one
/// ([`cotoroid_resources::GameTraits::dark_appearance_rows`]).
fn pointed_row(rules: &cotoroid_rules::RulesTables, row: i32, letter: char, good_evil: i32) -> i32 {
    let column = format!("model{letter}");
    let mut at = row;
    for _ in 0..4 {
        match appearance_row(rules, at).and_then(|r| pointer(r.extra.get(&column))) {
            Some(next) => at = next,
            None => break,
        }
    }
    let traits = rules.game_traits().unwrap_or(GameId::K1.traits());
    let dark = good_evil <= traits.dark_body_up_to;
    traits
        .dark_appearance_rows
        .iter()
        .find_map(|(usual, evil)| {
            let (from, to) = if dark { (usual, evil) } else { (evil, usual) };
            (*from == at).then_some(*to)
        })
        .filter(|to| appearance_row(rules, *to).is_some())
        .unwrap_or(at)
}

/// The body letter of a worn body item's base item, `a` when nothing is worn
/// or it has none.
fn body_letter(rules: &cotoroid_rules::RulesTables, base_item: Option<i32>) -> char {
    base_item
        .and_then(|b| rules.base_items.get(BaseItemId(u32::try_from(b).ok()?)))
        .and_then(|row| letter(row.extra.get("bodyvar")))
        .unwrap_or('a')
}

/// (Character creation) The body model and texture an `appearance.2da` row
/// shows with `armour` (a body-slot item's base item and texture variation,
/// or `None` for nothing worn): the pure part of
/// [`World::body_appearance_with`], with no entity, sheet or item store. The
/// `bodyvar` letter of the base item picks `model<letter>` / `tex<letter>`
/// (`a` when it has none); the variation is the item's, at least 1, and 1 when
/// nothing is worn. `good_evil` is the wearer's alignment, for the dark body
/// texture. `None` when the row is not a split body (`modeltype` `B`
/// with a `modela`). It does not know the descriptor, so a creature whose
/// module model differs from `modela` is only caught by `body_appearance_with`.
#[must_use]
pub fn body_appearance_for(
    rules: &cotoroid_rules::RulesTables,
    appearance: i32,
    armour: Option<(i32, u8)>,
    good_evil: i32,
) -> Option<BodyAppearance> {
    let var_letter = body_letter(rules, armour.map(|(base_item, _)| base_item));
    let shown = pointed_row(rules, appearance, var_letter, good_evil);
    let row = appearance_row(rules, shown)?;
    // A row reached through pointers may be a full model, with its own head.
    let full = points_elsewhere(rules, appearance)
        .then(|| resref(row.extra.get("race")))
        .flatten();
    let split = split_body_base(rules, shown);
    let is_full = split.is_none();
    let base = split.or(full)?;
    let variation = armour.map_or(1, |(_, v)| v.max(1));

    let model = if is_full {
        base
    } else {
        resref(row.extra.get(&format!("model{var_letter}"))).unwrap_or(base)
    };
    let dark = good_evil
        <= rules
            .game_traits()
            .unwrap_or(GameId::K1.traits())
            .dark_body_up_to;
    let texture = dark
        .then(|| resref(row.extra.get(&format!("tex{var_letter}evil"))))
        .flatten()
        .map(|t| format!("{t}01"))
        .or_else(|| {
            resref(row.extra.get(&format!("tex{var_letter}"))).map(|t| format!("{t}{variation:02}"))
        });
    Some(BodyAppearance { model, texture })
}

impl World {
    /// (Inventory icons) The resref of the inventory icon of `item`, lowercase:
    /// `i` + the base item's `itemclass` + `_` + a three-digit variation (at
    /// least 1): the `TextureVar` for an item worn on the body (armour,
    /// robes, clothes), the model variation for anything else. That is
    /// reone's rule (`Item::loadFromBlueprint`); KotOR.js
    /// `ModuleItem.getIcon` uses the model variation throughout, which for
    /// armour is its `BodyVariation` and names no icon for Jedi robes or
    /// heavy armour. `None` for an unknown item or a base item
    /// without an `itemclass`. An item a benched companion wears (ADR-0030
    /// amendment 16) has its icon too, as the bench lists it. The World cannot
    /// see the resource stack, so it cannot tell whether the texture exists.
    /// Pure; not hashed.
    #[must_use]
    pub fn item_icon_resref(&self, item: crate::items::ItemId) -> Option<String> {
        let found = self
            .items
            .store
            .get(item)
            .or_else(|| self.benched_item(item))?;
        self.icon_of_item(found)
    }

    /// (Upgrade bench) The icon of the upgrade of `upgrade.2da` row `row`
    /// installed in `host`, by the rule of [`World::item_icon_resref`]. `None`
    /// for an unknown item or when no such upgrade is installed. Pure; not
    /// hashed.
    #[must_use]
    pub fn installed_upgrade_icon_resref(
        &self,
        host: crate::items::ItemId,
        row: u16,
    ) -> Option<String> {
        let host = self
            .items
            .store
            .get(host)
            .or_else(|| self.benched_item(host))?;
        let upgrade = host.upgrades.iter().find(|u| u.row == row)?;
        self.icon_of_item(&upgrade.item)
    }

    /// (Item creation) The icon an item made from `template` would have, by the
    /// rule of [`World::item_icon_resref`]. `None` for a template that is not
    /// loaded. Pure; not hashed.
    #[must_use]
    pub fn template_icon_resref(&self, template: &str) -> Option<String> {
        let uti = self
            .items
            .stat
            .templates
            .get(&template.to_ascii_lowercase())?;
        let nowhere = crate::items::ItemLocation::Inventory(cotoroid_protocol::EntityId::new(0, 0));
        self.icon_of_item(&crate::items::Item::from_uti(uti, nowhere))
    }

    pub(super) fn icon_of_item(&self, item: &crate::items::Item) -> Option<String> {
        let row = self.items.stat.table.get(item.base_item)?;
        let class = row.item_class.as_deref()?.trim().to_ascii_lowercase();
        if class.is_empty() || class == "****" {
            return None;
        }
        let variation = if row.allows(crate::items::slots::BODY) {
            item.texture_variation
        } else {
            item.model_variation
        };
        Some(format!("i{class}_{:03}", variation.max(1)))
    }
}
