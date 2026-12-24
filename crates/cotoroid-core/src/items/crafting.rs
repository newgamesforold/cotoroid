// SPDX-License-Identifier: GPL-3.0-or-later

//! KotOR II item creation, the lab station and item breakdown (ADR-0065 and
//! its amendment 1, `specs/items.md` section 18).
//!
//! # The model in one place
//!
//! * **Pools**. Components and chemicals are numeric party pools
//!   ([`crate::stores::Commerce`], clamped to `0..=`[`POOL_MAX`]), not pack
//!   items. An item whose base item has the components or chemicals
//!   `itemtype` ([`GameTraits::craft`]) that reaches a party member becomes
//!   pool units and is destroyed, as credits are
//!   ([`World::absorb_craft_piece_item`]).
//! * **Piece value**. 0 for a plot item, else
//!   `max(1, round(value * itemmultiplier))` ([`piece_value_of`]); `value` is
//!   the unit value stores use.
//! * **Recipes**. The workbench reads `itemcreate.2da` or the table
//!   `ShowUpgradeScreen`'s `sOverride2DA` names; the lab reads
//!   `chemicalcreate.2da` and skips group 5. A recipe's template is its
//!   `overridetag`, else its `label`. A recipe is available when the best
//!   party skill rank (every active member counts) reaches its rank.
//! * **Cost and yield**. [`create_cost`] and [`breakdown_yield`];
//!   confirmation thresholds [`confirm_cost_above`] and
//!   [`confirm_yield_above`] from the crafter's hit dice.
//! * **Who crafts.** `oCharacter` of `ShowUpgradeScreen` is stored on the
//!   screen and is the "crafter" the view names and whose hit dice set
//!   the thresholds; when none was given or it is not a party member, the
//!   leader. Skills always use the best party value.
//!
//! Nothing here names an item, template, tag or module of the game, draws a
//! random number, reads a clock or iterates a hash container.
//!
//! [`GameTraits::craft`]: cotoroid_resources::GameTraits::craft

use std::collections::BTreeMap;

use cotoroid_formats::twoda::TwoDa;
use cotoroid_protocol::{
    CoreCommand, CoreEvent, CraftBreakdownView, CraftPiece, CraftRecipeView, CraftRefusal,
    CraftScreenView, CraftStation, EntityId, ItemId, ItemText, RejectReason,
};
use serde::{Deserialize, Serialize};

use super::{Item, ItemLocation};
use crate::world::World;

/// The largest a component or chemical pool is.
pub const POOL_MAX: u32 = 999_999_999;

/// The workbench's cost divisor: a creation costs
/// `piece_value / 20` components.
const WORKBENCH_DIVISOR: u32 = 20;
/// The lab's: `piece_value / 2` chemicals.
const LAB_DIVISOR: u32 = 2;
/// The skill rank at which a breakdown gives its whole base.
const FULL_YIELD_RANK: i64 = 20;
/// A creation or breakdown above `HitDice * 50` asks first.
const CONFIRM_PER_HIT_DIE: u32 = 50;
/// The cap of the breakdown threshold.
const CONFIRM_YIELD_CAP: u32 = 250;
/// The lab's `group` that is skipped (parts, not items).
const LAB_SKIPPED_GROUP: u8 = 5;

/// The piece value of something worth `value` credits whose
/// base item has the multiplier `per_mille` (1000 when the column is
/// absent): 0 for a plot item, else `max(1, round(value * multiplier))`.
#[must_use]
pub fn piece_value_of(value: u32, per_mille: i32, plot: bool) -> u32 {
    if plot {
        return 0;
    }
    let pm = u64::try_from(per_mille.max(0)).unwrap_or(0);
    let scaled = (u64::from(value) * pm + 500) / 1000;
    u32::try_from(scaled.max(1)).unwrap_or(u32::MAX)
}

/// What making an item of piece value `piece_value` costs at
/// `station`: `max(1, piece_value / 20)` components, `max(1, piece_value / 2)`
/// chemicals.
#[must_use]
pub const fn create_cost(station: CraftStation, piece_value: u32) -> u32 {
    let d = if matches!(station, CraftStation::LabStation) {
        LAB_DIVISOR
    } else {
        WORKBENCH_DIVISOR
    };
    let c = piece_value / d;
    if c == 0 { 1 } else { c }
}

/// What one unit of an item of piece value `piece_value`
/// gives when broken down at `station` by a party whose best rank in the
/// station's skill is `rank`: `max(1, trunc(base * min(1, rank / 20)))`,
/// `base` being [`create_cost`].
#[must_use]
pub fn breakdown_yield(station: CraftStation, piece_value: u32, rank: i32) -> u32 {
    let base = u64::from(create_cost(station, piece_value));
    let r = i64::from(rank).clamp(0, FULL_YIELD_RANK).unsigned_abs();
    let y = base * r / FULL_YIELD_RANK.unsigned_abs();
    u32::try_from(y.max(1)).unwrap_or(u32::MAX)
}

/// A creation costing more than this asks first:
/// `HitDice * 50`.
#[must_use]
pub fn confirm_cost_above(hit_dice: i32) -> u32 {
    u32::try_from(hit_dice.max(0))
        .unwrap_or(0)
        .saturating_mul(CONFIRM_PER_HIT_DIE)
}

/// A breakdown giving more than this asks first:
/// `min(250, HitDice * 50)`.
#[must_use]
pub fn confirm_yield_above(hit_dice: i32) -> u32 {
    confirm_cost_above(hit_dice).min(CONFIRM_YIELD_CAP)
}

/// One row of a recipe table.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CraftRecipe {
    /// `overridetag` when set, else `label`; lowercase: the item template.
    pub template: String,
    /// `skill` (workbench) or `skilllevel` (lab): the rank needed.
    pub rank: i32,
    /// `base_skill`: the skill, a row of `skills.2da`.
    pub skill: i32,
    /// `group`: the screen's category.
    pub group: u8,
}

/// The recipes of one table, by row (static data; not saved).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CraftingTable {
    /// A row without a template, rank or skill is `None` (row numbers stay
    /// the file's).
    rows: Vec<Option<CraftRecipe>>,
}

impl CraftingTable {
    /// Reads a workbench table (`itemcreate.2da` or an override table:
    /// columns `label`, `skill`, `group`, `base_skill`, `overridetag`).
    /// `level`, `align` and `dunno` are not read.
    #[must_use]
    pub fn from_twoda(table: &TwoDa) -> Self {
        Self::read(table, "skill", None)
    }

    /// Reads the lab table (`chemicalcreate.2da`: `label`, `skilllevel`,
    /// `group`, `base_skill`); rows of group 5 are left out.
    #[must_use]
    pub fn from_lab_twoda(table: &TwoDa) -> Self {
        Self::read(table, "skilllevel", Some(LAB_SKIPPED_GROUP))
    }

    fn read(table: &TwoDa, rank_column: &str, skip_group: Option<u8>) -> Self {
        let rows = (0..table.row_count())
            .map(|row| {
                let cell = |c: &str| {
                    table
                        .cell_by_name(row, c)
                        .map(str::trim)
                        .filter(|v| !v.is_empty() && *v != "****")
                };
                let template = cell("overridetag")
                    .or_else(|| cell("label"))?
                    .to_ascii_lowercase();
                let group = cell("group").and_then(|v| v.parse().ok()).unwrap_or(0);
                if skip_group == Some(group) {
                    return None;
                }
                Some(CraftRecipe {
                    template,
                    rank: cell(rank_column)?.parse().ok()?,
                    skill: cell("base_skill")?.parse().ok()?,
                    group,
                })
            })
            .collect();
        Self { rows }
    }

    /// Builds a table from rows (tests and tools).
    #[must_use]
    pub fn from_rows(rows: Vec<Option<CraftRecipe>>) -> Self {
        Self { rows }
    }

    /// No recipes.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.rows.iter().all(Option::is_none)
    }

    /// Number of rows.
    #[must_use]
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    /// A recipe by row.
    #[must_use]
    pub fn get(&self, row: u16) -> Option<&CraftRecipe> {
        self.rows.get(usize::from(row)).and_then(Option::as_ref)
    }

    /// The templates of every recipe, in row order.
    pub fn templates(&self) -> impl Iterator<Item = &str> {
        self.rows.iter().flatten().map(|r| r.template.as_str())
    }

    /// Every usable recipe with its row.
    fn iter(&self) -> impl Iterator<Item = (u16, &CraftRecipe)> {
        self.rows
            .iter()
            .enumerate()
            .filter_map(|(i, r)| Some((u16::try_from(i).ok()?, r.as_ref()?)))
    }
}

/// Every recipe table of the profile (static data; not saved, not in the
/// item-table digest).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CraftTables {
    /// The workbench's default table.
    pub workbench: CraftingTable,
    /// The lab station's table.
    pub lab: CraftingTable,
    /// The other tables whose names start with the workbench table's
    /// (`sOverride2DA`), by lowercase resref.
    pub overrides: BTreeMap<String, CraftingTable>,
}

impl CraftTables {
    /// The table a station reads: the lab's own; the workbench's default or,
    /// when `override_table` names one, that (`None` for a name the profile
    /// does not have).
    #[must_use]
    pub fn table_for(
        &self,
        station: CraftStation,
        override_table: Option<&str>,
    ) -> Option<&CraftingTable> {
        if matches!(station, CraftStation::LabStation) {
            return Some(&self.lab);
        }
        match override_table {
            None => Some(&self.workbench),
            Some(name) => self.overrides.get(&name.to_ascii_lowercase()),
        }
    }

    /// The templates of every recipe of every table (the module load reads
    /// them so a recipe can be made at run time).
    pub fn templates(&self) -> impl Iterator<Item = &str> {
        self.workbench
            .templates()
            .chain(self.lab.templates())
            .chain(self.overrides.values().flat_map(CraftingTable::templates))
    }

    /// No recipes at all.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.workbench.is_empty()
            && self.lab.is_empty()
            && self.overrides.values().all(CraftingTable::is_empty)
    }
}

/// Whether `body` is one of the two crafting commands.
#[must_use]
pub(crate) fn is_craft_command(body: &CoreCommand) -> bool {
    matches!(
        body,
        CoreCommand::CraftItem { .. } | CoreCommand::BreakDownItem { .. }
    )
}

/// A stable name of a refusal (counters, the CLI).
#[must_use]
pub const fn refusal_name(r: CraftRefusal) -> &'static str {
    match r {
        CraftRefusal::NoCrafting => "no_crafting",
        CraftRefusal::CreationDisabled => "creation_disabled",
        CraftRefusal::NoSuchRecipe => "no_such_recipe",
        CraftRefusal::WrongStation => "wrong_station",
        CraftRefusal::SkillTooLow => "skill_too_low",
        CraftRefusal::NotEnoughPieces => "not_enough_pieces",
        CraftRefusal::TemplateUnavailable => "template_unavailable",
        CraftRefusal::NoSuchItem => "no_such_item",
        CraftRefusal::NotPossessed => "not_possessed",
        CraftRefusal::WrongItemStation => "wrong_item_station",
        CraftRefusal::PlotItem => "plot_item",
        CraftRefusal::IsPiece => "is_piece",
        CraftRefusal::HasUpgrades => "has_upgrades",
        CraftRefusal::NothingToGain => "nothing_to_gain",
        _ => "other",
    }
}

const fn refuse(r: CraftRefusal) -> RejectReason {
    RejectReason::CannotCraft(r)
}

impl World {
    fn count_craft(&mut self, key: String) {
        *self.items.stats.unmodelled.entry(key).or_insert(0) += 1;
    }

    /// Whether the game crafts (KotOR II).
    #[must_use]
    pub fn game_crafts(&self) -> bool {
        self.game.traits().craft.is_some()
    }

    /// Which pool, if any, items of `base_item` become: the
    /// base item's `itemtype` is the components or the chemicals one.
    #[must_use]
    pub fn craft_piece_of_base_item(&self, base_item: i32) -> Option<CraftPiece> {
        let t = self.game.traits().craft?;
        let ty = self.items.stat.table.get(base_item)?.item_type?;
        if ty == t.components_item_type {
            Some(CraftPiece::Components)
        } else if ty == t.chemicals_item_type {
            Some(CraftPiece::Chemicals)
        } else {
            None
        }
    }

    /// The party's pool of a piece (`GetChemicals` answers through it).
    #[must_use]
    pub fn craft_piece_count(&self, piece: CraftPiece) -> u32 {
        match piece {
            CraftPiece::Components => self.commerce.components,
            CraftPiece::Chemicals => self.commerce.chemicals,
        }
    }

    /// Changes a pool by `delta`, clamped to `0..=`[`POOL_MAX`]; reports
    /// [`CoreEvent::CraftPiecesChanged`] when it moved. Returns the change
    /// that happened.
    pub(crate) fn change_craft_pool(&mut self, piece: CraftPiece, delta: i64) -> i64 {
        let before = i64::from(self.craft_piece_count(piece));
        let after = (before + delta).clamp(0, i64::from(POOL_MAX));
        let slot = match piece {
            CraftPiece::Components => &mut self.commerce.components,
            CraftPiece::Chemicals => &mut self.commerce.chemicals,
        };
        *slot = u32::try_from(after).unwrap_or(POOL_MAX);
        let pieces = *slot;
        if after != before {
            let tick = self.tick;
            self.out.push(CoreEvent::CraftPiecesChanged {
                tick,
                piece,
                pieces,
                delta: after - before,
            });
        }
        after - before
    }

    /// An item of a pool's base item reached a party
    /// member: its stack becomes pool units. Returns whether `base_item` was
    /// one (the caller then drops the item).
    pub(crate) fn absorb_craft_piece_item(&mut self, base_item: i32, units: u32) -> bool {
        let Some(piece) = self.craft_piece_of_base_item(base_item) else {
            return false;
        };
        self.change_craft_pool(piece, i64::from(units));
        self.count_craft("craft:absorbed".to_owned());
        true
    }

    /// The piece value of one unit of an item: 0 for a plot
    /// item, else `max(1, round(value * itemmultiplier))`.
    #[must_use]
    pub fn item_piece_value(&self, id: ItemId) -> u32 {
        let Some(item) = self.items.store.get(id) else {
            return 0;
        };
        piece_value_of(
            self.item_unit_value(id),
            self.base_item_per_mille(item.base_item),
            item.plot,
        )
    }

    /// The piece value of an item made from `template`; 0 when the world has
    /// no such template.
    #[must_use]
    pub fn template_piece_value(&self, template: &str) -> u32 {
        let Some(uti) = self.items.stat.templates.get(template) else {
            return 0;
        };
        piece_value_of(
            self.template_unit_value(template),
            self.base_item_per_mille(uti.base_item),
            uti.plot.unwrap_or(false),
        )
    }

    fn base_item_per_mille(&self, base_item: i32) -> i32 {
        self.items
            .stat
            .table
            .get(base_item)
            .and_then(|r| r.cost_per_mille)
            .unwrap_or(1000)
    }

    /// A member's rank in skill row `skill`, as
    /// `GetSkillRank` answers it (0 for a skill that needs training the
    /// member lacks).
    fn member_rank(&self, member: EntityId, skill: i32) -> i32 {
        if self.skill_untrained_blocked(member, skill) {
            return 0;
        }
        self.skill_value(member, skill).unwrap_or(0)
    }

    /// The best rank any active party member (and the module's
    /// player character) has in a skill.
    #[must_use]
    pub fn best_party_skill(&self, skill: i32) -> i32 {
        self.party_pack_holders()
            .iter()
            .filter(|m| self.sheet(**m).is_some())
            .map(|m| self.member_rank(*m, skill))
            .max()
            .unwrap_or(0)
    }

    /// Who the screen names as the crafter: the
    /// `oCharacter` it was opened with when that is a party member, else the
    /// leader.
    fn screen_crafter(&self) -> Option<EntityId> {
        self.upgrade_screen_mode()
            .and_then(|m| m.character)
            .filter(|c| self.is_party_creature(*c))
            .or_else(|| self.control.leader())
    }

    fn crafter_hit_dice(&self) -> i32 {
        self.screen_crafter()
            .and_then(|c| self.sheet(c))
            .map_or(0, crate::creature::CreatureSheet::hit_dice)
    }

    /// The skill a station's breakdown yield scales with.
    fn station_skill(&self, station: CraftStation) -> i32 {
        if matches!(station, CraftStation::LabStation) {
            self.script_constant("SKILL_TREAT_INJURY", 7)
        } else {
            self.script_constant("SKILL_REPAIR", 5)
        }
    }

    /// The party pack's items in member order then handle order.
    fn craft_pack_items(&self) -> Vec<ItemId> {
        self.party_pack_holders()
            .iter()
            .flat_map(|m| self.items.store.inventory(*m).iter().copied())
            .collect()
    }

    /// The open screen's recipe table.
    fn screen_table(&self) -> Option<&CraftingTable> {
        let mode = self.upgrade_screen_mode()?;
        self.items
            .stat
            .table
            .crafting()
            .table_for(mode.station, mode.override_table.as_deref())
    }

    /// Why one unit of `id` cannot be broken down at
    /// `station`, or the pieces it gives.
    fn breakdown_check(&self, id: ItemId, station: CraftStation) -> Result<u32, CraftRefusal> {
        let item = self.items.store.get(id).ok_or(CraftRefusal::NoSuchItem)?;
        let in_pack = matches!(item.location, ItemLocation::Inventory(o)
            if self.party_pack_holders().contains(&o));
        if !in_pack {
            return Err(CraftRefusal::NotPossessed);
        }
        if self.craft_piece_of_base_item(item.base_item).is_some() {
            return Err(CraftRefusal::IsPiece);
        }
        if item.plot {
            return Err(CraftRefusal::PlotItem);
        }
        let pv = self.item_piece_value(id);
        if pv == 0 {
            return Err(CraftRefusal::NothingToGain);
        }
        if matches!(station, CraftStation::LabStation) {
            let tables = self.items.stat.table.crafting();
            let listed = item.template.as_deref().is_some_and(|t| {
                let wanted = t.to_ascii_lowercase();
                tables.lab.templates().any(|l| l == wanted)
            });
            if !listed {
                return Err(CraftRefusal::WrongItemStation);
            }
        } else if !item.upgrades.is_empty() {
            // Any installed upgrade slot (UpgradeSlot0..5 >= 0).
            return Err(CraftRefusal::HasUpgrades);
        }
        let rank = self.best_party_skill(self.station_skill(station));
        Ok(breakdown_yield(station, pv, rank))
    }

    // ---- the view --------------------------------------------------------------

    /// The item creation side of the open screen (`Query::CraftScreen`);
    /// `None` while no screen is open or the game has no crafting.
    #[must_use]
    pub fn craft_screen_view(&self) -> Option<CraftScreenView> {
        let mode = self.upgrade_screen_mode()?;
        if !self.game_crafts() {
            return None;
        }
        let station = mode.station;
        let piece = station.piece();
        let pieces = self.craft_piece_count(piece);
        let crafter = self.screen_crafter();
        let hit_dice = self.crafter_hit_dice();
        let cost_above = confirm_cost_above(hit_dice);
        let yield_above = confirm_yield_above(hit_dice);
        let upgrades = self.items.stat.table.upgrades();
        let recipes = self
            .screen_table()
            .map(|table| {
                table
                    .iter()
                    .map(|(row, r)| {
                        let uti = self.items.stat.templates.get(&r.template);
                        let (base_item, text) = uti.map_or((-1, ItemText::default()), |u| {
                            let owner = crafter.unwrap_or(EntityId::new(0, 0));
                            let mut item = Item::from_uti(u, ItemLocation::Inventory(owner));
                            item.template = Some(r.template.clone());
                            (item.base_item, self.text_of_item(&item))
                        });
                        let cost = create_cost(station, self.template_piece_value(&r.template));
                        CraftRecipeView {
                            recipe: row,
                            template: r.template.clone(),
                            base_item,
                            text,
                            group: r.group,
                            skill: r.skill,
                            rank: r.rank,
                            cost,
                            skill_met: self.best_party_skill(r.skill) >= r.rank,
                            affordable: pieces >= cost,
                            template_known: uti.is_some(),
                            needs_confirm: cost > cost_above,
                            upgrade_type: upgrades
                                .row_of_template(&r.template)
                                .and_then(|row| upgrades.type_of(row)),
                        }
                    })
                    .collect()
            })
            .unwrap_or_default();
        let breakdown = self
            .craft_pack_items()
            .into_iter()
            .filter_map(|id| {
                let gives = self.breakdown_check(id, station).ok()?;
                Some(CraftBreakdownView {
                    item: self.item_view(id)?,
                    gives,
                    needs_confirm: gives > yield_above,
                })
            })
            .collect();
        Some(CraftScreenView {
            station,
            piece,
            pieces,
            confirm_cost_above: cost_above,
            confirm_yield_above: yield_above,
            crafter,
            creation_disabled: mode.creation_disabled,
            recipes,
            breakdown,
        })
    }

    // ---- commands ----------------------------------------------------------------

    /// Validates and applies one crafting command (see the module docs). A
    /// refused command changes nothing.
    ///
    /// # Errors
    ///
    /// The command's reject reason.
    pub(crate) fn run_craft_command(&mut self, body: &CoreCommand) -> Result<(), RejectReason> {
        let (name, result) = match *body {
            CoreCommand::CraftItem { actor, recipe } => {
                ("create", self.command_craft(actor, recipe))
            }
            CoreCommand::BreakDownItem { actor, item } => {
                ("breakdown", self.command_breakdown(actor, item))
            }
            _ => ("other", Err(RejectReason::UnsupportedCommand)),
        };
        let key = match &result {
            Ok(()) => format!("craft:{name}:accepted"),
            Err(RejectReason::CannotCraft(why)) => {
                format!("craft:{name}:rejected:{}", refusal_name(*why))
            }
            Err(RejectReason::NoUpgradeScreen) => format!("craft:{name}:rejected:no_screen"),
            Err(_) => format!("craft:{name}:rejected:actor"),
        };
        self.count_craft(key);
        result
    }

    /// The checks both commands share: the actor leads, a screen is open,
    /// the game crafts and creation is on. Returns the station.
    fn check_craft_screen(&self, actor: EntityId) -> Result<CraftStation, RejectReason> {
        self.check_actor(actor, true, None, true)?;
        let mode = self
            .upgrade_screen_mode()
            .ok_or(RejectReason::NoUpgradeScreen)?;
        if !self.game_crafts() {
            return Err(refuse(CraftRefusal::NoCrafting));
        }
        if mode.creation_disabled {
            return Err(refuse(CraftRefusal::CreationDisabled));
        }
        Ok(mode.station)
    }

    fn command_craft(&mut self, actor: EntityId, row: u16) -> Result<(), RejectReason> {
        let station = self.check_craft_screen(actor)?;
        let recipe = self
            .screen_table()
            .and_then(|t| t.get(row))
            .cloned()
            .ok_or(refuse(CraftRefusal::NoSuchRecipe))?;
        if self.best_party_skill(recipe.skill) < recipe.rank {
            return Err(refuse(CraftRefusal::SkillTooLow));
        }
        let piece = station.piece();
        let cost = create_cost(station, self.template_piece_value(&recipe.template));
        if self.craft_piece_count(piece) < cost {
            return Err(refuse(CraftRefusal::NotEnoughPieces));
        }
        if !self.items.stat.templates.contains_key(&recipe.template) {
            return Err(refuse(CraftRefusal::TemplateUnavailable));
        }
        // Made first, then paid: the template is known and the leader holds
        // items, so the make cannot fail half-way.
        let item = self
            .create_item_on(&recipe.template, actor, 1)
            .map_err(|_| refuse(CraftRefusal::TemplateUnavailable))?;
        self.change_craft_pool(piece, -i64::from(cost));
        self.count_craft("craft:created".to_owned());
        let tick = self.tick;
        self.out.push(CoreEvent::ItemCrafted {
            tick,
            actor,
            station,
            recipe: row,
            item,
            piece,
            spent: cost,
        });
        Ok(())
    }

    fn command_breakdown(&mut self, actor: EntityId, id: ItemId) -> Result<(), RejectReason> {
        let station = self.check_craft_screen(actor)?;
        let gained = self.breakdown_check(id, station).map_err(refuse)?;
        let Some((stack, base_item)) = self
            .items
            .store
            .get(id)
            .map(|it| (it.stack_size, it.base_item))
        else {
            return Err(refuse(CraftRefusal::NoSuchItem));
        };
        if stack > 1 {
            if let Some(it) = self.items.store.get_mut(id) {
                it.stack_size -= 1;
            }
        } else {
            self.destroy_item(id);
        }
        let piece = station.piece();
        self.change_craft_pool(piece, i64::from(gained));
        self.count_craft("craft:broken_down".to_owned());
        let tick = self.tick;
        self.out.push(CoreEvent::ItemBrokenDown {
            tick,
            actor,
            station,
            item: id,
            base_item,
            piece,
            gained,
        });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table() -> CraftingTable {
        let mut t = TwoDa::new(
            [
                "label",
                "skill",
                "group",
                "level",
                "align",
                "base_skill",
                "dunno",
                "overridetag",
            ]
            .map(str::to_owned)
            .to_vec(),
        );
        let row = |v: [&str; 8]| v.map(|c| (c != "****").then(|| c.to_owned())).to_vec();
        t.push_row(row(["SYN_A", "4", "1", "0", "0", "3", "0", "****"]));
        t.push_row(row(["****", "4", "1", "0", "0", "3", "0", "****"]));
        t.push_row(row(["syn_b", "x", "1", "0", "0", "3", "0", "****"]));
        t.push_row(row(["syn_c", "12", "****", "0", "0", "7", "0", "SYN_TAG"]));
        CraftingTable::from_twoda(&t)
    }

    #[test]
    fn the_table_reads_rows_and_keeps_row_numbers() {
        let t = table();
        assert_eq!(t.len(), 4);
        assert_eq!(
            t.get(0),
            Some(&CraftRecipe {
                template: "syn_a".into(),
                rank: 4,
                skill: 3,
                group: 1,
            })
        );
        assert_eq!(t.get(1), None, "no template");
        assert_eq!(t.get(2), None, "no rank");
        assert_eq!(
            t.get(3)
                .map(|r| (r.template.as_str(), r.rank, r.skill, r.group)),
            Some(("syn_tag", 12, 7, 0)),
            "the override tag wins over the label"
        );
        assert_eq!(t.templates().collect::<Vec<_>>(), ["syn_a", "syn_tag"]);
        assert!(!t.is_empty());
        assert!(CraftingTable::default().is_empty());
    }

    #[test]
    fn the_lab_table_skips_group_five_and_reads_skilllevel() {
        let mut t = TwoDa::new(
            ["label", "skilllevel", "group", "base_skill"]
                .map(str::to_owned)
                .to_vec(),
        );
        let row = |v: [&str; 4]| v.map(|c| Some(c.to_owned())).to_vec();
        t.push_row(row(["syn_med", "9", "1", "7"]));
        t.push_row(row(["syn_part", "1", "5", "7"]));
        t.push_row(row(["syn_mine", "3", "2", "1"]));
        let lab = CraftingTable::from_lab_twoda(&t);
        assert_eq!(lab.get(0).map(|r| (r.rank, r.skill)), Some((9, 7)));
        assert_eq!(lab.get(1), None, "group 5 is skipped");
        assert_eq!(
            lab.get(2).map(|r| (r.rank, r.skill, r.group)),
            Some((3, 1, 2))
        );
    }

    #[test]
    fn piece_value_is_zero_for_plot_else_rounded_and_at_least_one() {
        assert_eq!(piece_value_of(1000, 1000, true), 0);
        assert_eq!(piece_value_of(1000, 1000, false), 1000);
        assert_eq!(piece_value_of(0, 1000, false), 1);
        assert_eq!(
            piece_value_of(1, 400, false),
            1,
            "0.4 rounds to 0, floored to 1"
        );
        assert_eq!(piece_value_of(3, 500, false), 2, "1.5 rounds up");
        assert_eq!(piece_value_of(1001, 2000, false), 2002);
        assert_eq!(piece_value_of(u32::MAX, 1_000_000, false), u32::MAX);
    }

    #[test]
    fn cost_and_yield_follow() {
        use CraftStation::{LabStation as L, Workbench as W};
        assert_eq!(create_cost(W, 0), 1);
        assert_eq!(create_cost(W, 19), 1);
        assert_eq!(create_cost(W, 40), 2);
        assert_eq!(create_cost(W, 1_000), 50);
        assert_eq!(create_cost(L, 1), 1);
        assert_eq!(create_cost(L, 1_000), 500);
        // The whole base at rank 20 and above, none-but-one below.
        assert_eq!(breakdown_yield(W, 1_000, 20), 50);
        assert_eq!(breakdown_yield(W, 1_000, 99), 50);
        assert_eq!(breakdown_yield(W, 1_000, 10), 25);
        assert_eq!(breakdown_yield(W, 1_000, 1), 2);
        assert_eq!(breakdown_yield(W, 1_000, 0), 1, "never below 1");
        assert_eq!(breakdown_yield(W, 1_000, -4), 1);
        assert_eq!(breakdown_yield(L, 1_000, 10), 250);
        assert_eq!(breakdown_yield(L, u32::MAX, 20), u32::MAX / 2);
    }

    #[test]
    fn the_confirmation_thresholds_follow_hit_dice() {
        assert_eq!(confirm_cost_above(0), 0);
        assert_eq!(confirm_cost_above(4), 200);
        assert_eq!(confirm_cost_above(30), 1_500, "creation has no cap");
        assert_eq!(confirm_yield_above(4), 200);
        assert_eq!(confirm_yield_above(30), 250, "breakdown caps at 250");
        assert_eq!(confirm_yield_above(-3), 0);
    }
}
