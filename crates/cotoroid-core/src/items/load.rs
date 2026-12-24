// SPDX-License-Identifier: GPL-3.0-or-later

//! Reading items at module load (ADR-0025 decisions 2 and 3).
//!
//! * A creature's template (and GIT instance) carries `ItemList` (the
//!   inventory) and `Equip_ItemList` (the equipment); a placeable's carries
//!   `ItemList` (its contents). An entry names an item template
//!   (`InventoryRes`, `EquippedRes`) or, in a saved game, carries the item's
//!   own fields. The instance's list replaces the template's.
//! * The struct id of an `Equip_ItemList` entry is the slot **flag**
//!   (`1 << slot`, KotOR.js `ModuleCreatureArmorSlot`); one that is not a
//!   single bit puts the item in the first slot its base item allows
//!   (reone `Creature::equip`), counted.
//! * The templates a script can create items from are the ones this loader
//!   found: inventory entries, and string constants that are the first
//!   argument of a `CreateItemOnObject` or `CreateItemOnFloor` call, or the
//!   template of a `CreateObject` call of the item type, in a loaded program (the way
//!   `ExecuteScript` targets are found), and, for a program with a create call
//!   whose template is computed, any other string constant of the program
//!   that names a template the stack holds, or that a template of the stack
//!   continues with a number of one to three digits, or several joined by
//!   underscores (a name built as `"prefix" + IntToString(n)`, which is how
//!   KotOR II names all of its random loot; ADR-0025 amendment 23). A name no program holds a
//!   constant for cannot be found without running the script; a create with
//!   one is refused and counted at run time.
//!
//! Missing and unreadable things are counted, never errors.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use cotoroid_formats::gff::{Gff, Struct};
use cotoroid_formats::ncs::{Opcode, Operands};
use cotoroid_formats::uti::Uti;
use cotoroid_formats::utm::{BUY_SELL_BUYS, BUY_SELL_SELLS, Utm};
use cotoroid_protocol::{EntityId, EntityKind};

use super::ops::template_key;
use super::{BaseItemTable, Item, ItemLocation, ItemStatic, slots};
use crate::stores::{StockEntry, StoreState};
use crate::world::World;

/// Where item templates come from (the module loader's resource reads).
pub trait UtiSource<E> {
    /// The bytes of `name.uti`; `Ok(None)` when the stack does not hold it.
    ///
    /// # Errors
    ///
    /// Whatever the stack reports.
    fn read_uti(&mut self, name: &str) -> Result<Option<Vec<u8>>, E>;
    /// Whether the stack holds `name.uti` (a lookup, not a read).
    fn uti_exists(&mut self, name: &str) -> bool;
    /// The templates the stack holds whose name is `prefix` and one to
    /// three digits, or several such numbers joined by underscores, sorted (a
    /// listing, not a read).
    fn uti_numbered(&mut self, prefix: &str) -> Vec<String>;
    /// The template `name` is used, read now or taken from the loader's own
    /// cache (a caller that records what a build depends on).
    fn used(&mut self, _name: &str) {}
}

/// What the item load found (counts and resref names only).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ItemReport {
    /// Rows read from `baseitems.2da`.
    pub base_item_rows: usize,
    /// The profile has no `baseitems.2da`.
    pub base_items_unavailable: bool,
    /// Objects (creatures and placeables) that had an item list.
    pub objects_with_lists: usize,
    /// `ItemList` entries seen.
    pub inventory_entries: usize,
    /// `Equip_ItemList` entries seen.
    pub equipment_entries: usize,
    /// Entries that carry the item's own fields instead of a template name.
    pub inline_entries: usize,
    /// Entries with neither a template name nor a base item.
    pub entries_unusable: usize,
    /// Items created at load.
    pub items_loaded: usize,
    /// Of those, equipped.
    pub equipped_at_load: usize,
    /// Equipment entries on an object that cannot wear anything.
    pub equipment_on_non_creature: usize,
    /// Equipment entries whose struct id is not a slot: the first slot the
    /// base item allows was used.
    pub equip_slot_inferred: usize,
    /// Equipment entries put in the inventory because no slot could take
    /// them (none allowed, or the slot was taken).
    pub equip_slot_unplaceable: usize,
    /// Equipment entries whose slot the base item's `equipableslots` does
    /// not list (kept in the slot the entry names).
    pub equip_slot_outside_mask: usize,
    /// Items whose base item has no `baseitems.2da` row.
    pub unknown_base_item: usize,
    /// Distinct template names read.
    pub templates_named: usize,
    /// Template names not in the resource stack.
    pub templates_missing: Vec<String>,
    /// Template names in the stack that did not read as a UTI.
    pub templates_unreadable: Vec<String>,
    /// How many templates have an optional field absent, by label.
    pub missing_fields: BTreeMap<String, usize>,
    /// `CreateItemOnObject` call sites in the loaded programs.
    pub create_sites: usize,
    /// Of those, with a string constant as the template.
    pub create_sites_constant: usize,
    /// Of those, with a computed template (the name is not a constant at
    /// the call).
    pub create_sites_computed: usize,
    /// Distinct template names those constants name.
    pub create_named: usize,
    /// Of those, newly read (no inventory entry named them).
    pub create_loaded: usize,
    /// Other string constants of programs with a create site that were
    /// looked up as templates.
    pub create_probed: usize,
    /// Of those, templates the stack holds (read).
    pub create_probe_hits: usize,
    /// Templates read because such a constant and a number name them.
    pub create_numbered: usize,
    /// Stores loaded (ADR-0037).
    pub stores: usize,
    /// `ItemList` entries of those stores.
    pub store_entries: usize,
    /// Of those, infinite.
    pub store_entries_infinite: usize,
    /// Stock items made (entries whose template or fields read).
    pub store_items_loaded: usize,
    /// `INVENTORY_SLOT_*` constants of the registry that were compared with
    /// the K1 list.
    pub slot_constants_checked: usize,
    /// Of those, with another value (should be 0).
    pub slot_constants_mismatched: usize,
    /// K1 slot constants the registry does not declare (the profile may not
    /// have them).
    pub slot_constants_absent: Vec<String>,
}

/// Reads item lists into a world and collects the templates (see the module
/// docs).
#[derive(Debug)]
pub struct ItemLoader {
    table: BaseItemTable,
    /// Every template name asked for; `None` when it could not be read.
    templates: BTreeMap<String, Option<Uti>>,
    report: ItemReport,
}

/// Whether a byte can be part of a resref.
fn is_resref_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'-'
}

fn list<'a>(instance: &'a Struct, template: Option<&'a Struct>, label: &str) -> &'a [Struct] {
    instance
        .get_list(label)
        .or_else(|| template.and_then(|t| t.get_list(label)))
        .unwrap_or(&[])
}

/// The template name an entry names, lowercase; `None` for none or an
/// empty one.
fn entry_resref(entry: &Struct, label: &str) -> Option<String> {
    entry
        .get_resref(label)
        .map(|r| r.as_str().to_owned())
        .or_else(|| entry.get_string(label).map(str::to_owned))
        .map(|v| template_key(&v))
        .filter(|v| !v.is_empty())
}

impl ItemLoader {
    /// A loader with the `baseitems.2da` table (`None`: the profile has
    /// none).
    #[must_use]
    pub fn new(table: Option<BaseItemTable>) -> Self {
        let mut report = ItemReport::default();
        let table = match table {
            Some(t) => {
                report.base_item_rows = t.len();
                t
            }
            None => {
                report.base_items_unavailable = true;
                BaseItemTable::default()
            }
        };
        Self {
            table,
            templates: BTreeMap::new(),
            report,
        }
    }

    /// A loader for an object made at run time (ADR-0012 amendment 5): the
    /// templates the lists of `template` and `instance` name, taken from the
    /// static data of the world. No resource is read; a name the static data
    /// lacks is counted in the report like a missing template.
    #[must_use]
    pub fn for_object(stat: &ItemStatic, template: Option<&Struct>, instance: &Struct) -> Self {
        let mut loader = Self::new(None);
        loader.table = stat.table.clone();
        for (label, res) in [
            ("ItemList", "InventoryRes"),
            ("Equip_ItemList", "EquippedRes"),
        ] {
            for entry in list(instance, template, label) {
                let Some(name) = entry_resref(entry, res) else {
                    continue;
                };
                let found = stat.templates.get(&name).cloned();
                loader.templates.insert(name, found);
            }
        }
        loader
    }

    /// Reads the templates the item lists of `template` and `instance` name
    /// into the loader (and so into the world's static data at
    /// [`Self::finish`]), without putting any item anywhere. Module loading
    /// calls it for the templates `CreateObject` can make, so a created
    /// creature finds its items at run time (ADR-0012 amendment 5).
    ///
    /// # Errors
    ///
    /// Only what `read` returns.
    pub fn preload_lists<E>(
        &mut self,
        template: Option<&Struct>,
        instance: &Struct,
        read: &mut dyn UtiSource<E>,
    ) -> Result<(), E> {
        for (label, res) in [
            ("ItemList", "InventoryRes"),
            ("Equip_ItemList", "EquippedRes"),
        ] {
            for entry in list(instance, template, label) {
                self.entry_item(entry, res, read)?;
            }
        }
        Ok(())
    }

    /// Reads the templates of `upcrystals.2da` (each colour
    /// crystal and each saber it makes) into the loader, so a colour swap at
    /// the workbench finds them in the world's static data and a restore
    /// re-reads them by name.
    ///
    /// # Errors
    ///
    /// Only what `read` returns.
    pub fn preload_colour_templates<E>(&mut self, read: &mut dyn UtiSource<E>) -> Result<(), E> {
        let names: Vec<String> = self
            .table
            .upgrades()
            .colours()
            .iter()
            .flat_map(|c| std::iter::once(c.crystal.clone()).chain(c.hilts.iter().cloned()))
            .filter(|n| !n.is_empty())
            .collect();
        for name in names {
            self.template(&name, read)?;
        }
        Ok(())
    }

    /// (ADR-0065) Reads the templates of the item creation recipes into the
    /// loader, so `CraftItem` finds them in the world's static data. None
    /// without `itemcreate.2da` (KotOR I).
    ///
    /// # Errors
    ///
    /// Only what `read` returns.
    pub fn preload_recipe_templates<E>(&mut self, read: &mut dyn UtiSource<E>) -> Result<(), E> {
        let names: Vec<String> = self
            .table
            .crafting()
            .templates()
            .map(str::to_owned)
            .collect();
        for name in names {
            self.template(&name, read)?;
        }
        Ok(())
    }

    /// The template `name` (read once; a failure is remembered).
    /// Reads the templates of the swoop parts into the
    /// loader, so the swoop screen names the parts the party lacks and an
    /// unequipped part can be made. None without `swoopupgrade.2da` (KotOR I).
    ///
    /// # Errors
    ///
    /// Only what `read` returns.
    pub(crate) fn preload_swoop_templates<E>(
        &mut self,
        table: Option<&crate::minigame::SwoopUpgradeTable>,
        read: &mut dyn UtiSource<E>,
    ) -> Result<(), E> {
        for name in table.into_iter().flat_map(|t| t.templates()) {
            self.template(name, read)?;
        }
        Ok(())
    }

    fn template<E>(&mut self, name: &str, read: &mut dyn UtiSource<E>) -> Result<Option<Uti>, E> {
        read.used(name);
        if let Some(t) = self.templates.get(name) {
            return Ok(t.clone());
        }
        let parsed = match read.read_uti(name)? {
            None => {
                self.report.templates_missing.push(name.to_owned());
                None
            }
            Some(bytes) => match Gff::parse(&bytes).ok().and_then(|g| Uti::from_gff(&g).ok()) {
                Some(u) => {
                    for label in &u.missing {
                        *self
                            .report
                            .missing_fields
                            .entry((*label).to_owned())
                            .or_insert(0) += 1;
                    }
                    Some(u)
                }
                None => {
                    self.report.templates_unreadable.push(name.to_owned());
                    None
                }
            },
        };
        self.report.templates_named += 1;
        self.templates.insert(name.to_owned(), parsed.clone());
        Ok(parsed)
    }

    /// The item an entry describes: its template, or its own fields.
    fn entry_item<E>(
        &mut self,
        entry: &Struct,
        label: &str,
        read: &mut dyn UtiSource<E>,
    ) -> Result<Option<Uti>, E> {
        if let Some(name) = entry_resref(entry, label) {
            let mut uti = self.template(&name, read)?;
            // The item is named by the file it came from, the key its texts and
            // a restore look it up by, not by the `TemplateResRef` inside the
            // file: mods copy and rename a template and leave the old name there
            // (ADR-0025 amendment 25).
            if let Some(u) = uti.as_mut() {
                u.resref = Some(name);
            }
            return Ok(uti);
        }
        if entry.get("BaseItem").is_some() {
            return Ok(match Uti::from_struct(entry) {
                Ok(u) => {
                    self.report.inline_entries += 1;
                    Some(u)
                }
                Err(_) => {
                    self.report.entries_unusable += 1;
                    None
                }
            });
        }
        self.report.entries_unusable += 1;
        Ok(None)
    }

    /// Gives the upgrades an item's `Upgrades` mask restored their templates.
    fn name_upgrades(&self, item: &mut Item) {
        if item.upgrades.is_empty() {
            return;
        }
        super::upgrades::name_installed(&mut item.upgrades, self.table.upgrades(), &|t| {
            self.templates
                .get(t)
                .and_then(Option::as_ref)
                .map(|u| u.base_item)
        });
    }

    fn note_base(&mut self, base_item: i32) {
        if !self.table.is_empty() && self.table.get(base_item).is_none() {
            self.report.unknown_base_item += 1;
        }
    }

    /// Loads the item lists of one object into the world. A creature has
    /// `ItemList` and `Equip_ItemList`, a placeable `ItemList`; other kinds
    /// have none and are not read.
    ///
    /// # Errors
    ///
    /// Only what `read` returns.
    pub fn load_object<E>(
        &mut self,
        world: &mut World,
        owner: EntityId,
        kind: EntityKind,
        template: Option<&Struct>,
        instance: &Struct,
        read: &mut dyn UtiSource<E>,
    ) -> Result<(), E> {
        if !matches!(kind, EntityKind::Creature | EntityKind::Placeable) {
            return Ok(());
        }
        let inventory = list(instance, template, "ItemList");
        let equipment = list(instance, template, "Equip_ItemList");
        if inventory.is_empty() && equipment.is_empty() {
            return Ok(());
        }
        self.report.objects_with_lists += 1;
        // Equipment first, so a taken slot is known when a duplicate comes.
        self.report.equipment_entries += equipment.len();
        for entry in equipment {
            let Some(uti) = self.entry_item(entry, "EquippedRes", read)? else {
                continue;
            };
            self.note_base(uti.base_item);
            if kind != EntityKind::Creature {
                self.report.equipment_on_non_creature += 1;
                continue;
            }
            let mut item = Item::from_uti(&uti, ItemLocation::Inventory(owner));
            self.name_upgrades(&mut item);
            // A worn item stays on the body unless its entry says otherwise
            // (ADR-0025 amendment 7): the content sets the flag only to 1.
            item.droppable = entry.get_integer("Dropable").is_some_and(|v| v != 0);
            let mask = self
                .table
                .get(uti.base_item)
                .map_or(0, |r| r.equipable_slots);
            let slot = match slots::slot_of_flag(entry.id) {
                Some(s) => {
                    if mask != 0 && mask & slots::flag(s) == 0 {
                        self.report.equip_slot_outside_mask += 1;
                    }
                    Some(s)
                }
                None => {
                    let inferred = slots::first_slot(mask);
                    if inferred.is_some() {
                        self.report.equip_slot_inferred += 1;
                    }
                    inferred
                }
            };
            match slot {
                Some(s) if world.items.store.equipped(owner, s).is_none() => {
                    item.location = ItemLocation::Equipped { owner, slot: s };
                    world.items.store.insert(item);
                    self.report.equipped_at_load += 1;
                }
                _ => {
                    self.report.equip_slot_unplaceable += 1;
                    world.items.store.insert(item);
                }
            }
            self.report.items_loaded += 1;
        }
        self.report.inventory_entries += inventory.len();
        for entry in inventory {
            let Some(uti) = self.entry_item(entry, "InventoryRes", read)? else {
                continue;
            };
            self.note_base(uti.base_item);
            let mut item = Item::from_uti(&uti, ItemLocation::Inventory(owner));
            self.name_upgrades(&mut item);
            // A creature's pack gives up what its entry flags, as its worn items do (ADR-0025
            // amendment 10); a placeable holds everything for the taking.
            item.droppable = kind != EntityKind::Creature
                || entry.get_integer("Dropable").is_some_and(|v| v != 0);
            world.items.store.insert(item);
            self.report.items_loaded += 1;
        }
        Ok(())
    }

    /// Loads one store (a GIT `StoreList` entry) into the world's commerce
    /// state (ADR-0037 decision 1): its rates and trade flags from the UTM
    /// (an instance field wins over the template's, like every other list),
    /// and its stock as items held by the store entity, in the UTM's order.
    /// The instance's `ItemList` replaces the template's (a saved store
    /// carries whole items, like a creature's list).
    ///
    /// # Errors
    ///
    /// Only what `read` returns.
    pub fn load_store<E>(
        &mut self,
        world: &mut World,
        store: EntityId,
        template: Option<&Struct>,
        instance: &Struct,
        read: &mut dyn UtiSource<E>,
    ) -> Result<(), E> {
        let from_template = template.map(Utm::from_struct);
        let from_instance = Utm::from_struct(instance);
        let pick = |f: fn(&Utm) -> Option<i32>| {
            f(&from_instance).or_else(|| from_template.as_ref().and_then(f))
        };
        let flag = from_instance
            .buy_sell_flag
            .or_else(|| from_template.as_ref().and_then(|t| t.buy_sell_flag))
            .unwrap_or(0);
        let entries = if instance.get("ItemList").is_some() || from_template.is_none() {
            from_instance.items.clone()
        } else {
            from_template
                .as_ref()
                .map(|t| t.items.clone())
                .unwrap_or_default()
        };
        let mut state = StoreState {
            template: from_instance
                .resref
                .clone()
                .or_else(|| from_template.as_ref().and_then(|t| t.resref.clone())),
            mark_up: pick(|u| u.mark_up).unwrap_or(0),
            mark_down: pick(|u| u.mark_down).unwrap_or(0),
            buys: flag & BUY_SELL_BUYS != 0,
            sells: flag & BUY_SELL_SELLS != 0,
            stock: Vec::new(),
        };
        self.report.stores += 1;
        self.report.store_entries += entries.len();
        for entry in entries {
            self.report.store_entries_infinite += usize::from(entry.infinite);
            let Some(uti) = self.entry_item(&entry.fields, "InventoryRes", read)? else {
                continue;
            };
            self.note_base(uti.base_item);
            let item = Item::from_uti(&uti, ItemLocation::Inventory(store));
            let id = world.items.store.insert(item);
            state.stock.push(StockEntry {
                item: id,
                infinite: entry.infinite,
            });
            self.report.store_items_loaded += 1;
        }
        world.commerce.stats.stores_loaded += 1;
        world.commerce.stats.stock_entries_loaded += state.stock.len() as u64;
        world.commerce.stores.insert(store, state);
        Ok(())
    }

    /// Reads the templates that loaded programs can create items from (see
    /// the module docs): the string constants that are the first argument of
    /// a `CreateItemOnObject` call, and, for the call sites whose template is
    /// computed, every other string constant of a program that has such a
    /// call and that names a template the stack holds (a script that
    /// assigns `"name"` to a variable and passes the variable). Needs the
    /// script engine; does nothing when scripts are off.
    ///
    /// # Errors
    ///
    /// Only what `read` returns.
    pub fn close_over_creates<E>(
        &mut self,
        world: &World,
        read: &mut dyn UtiSource<E>,
    ) -> Result<(), E> {
        let Some(state) = world.script.as_deref() else {
            return Ok(());
        };
        // `CreateItemOnObject` and `CreateItemOnFloor` both
        // take the template as their first argument.
        let routines: Vec<u16> = ["CreateItemOnObject", "CreateItemOnFloor"]
            .into_iter()
            .filter_map(|name| state.engine.registry().routine_by_name(name).map(|r| r.id))
            .collect();
        // `CreateObject` of the item type makes a floor item too
        // (`object_routines.rs`): its template is the second argument, so
        // the constant two instructions before the call, after the type.
        let create_object = state
            .engine
            .registry()
            .routine_by_name("CreateObject")
            .map(|r| r.id);
        let item_type = crate::script::ObjectTypes::from_registry(state.engine.registry()).item;
        if routines.is_empty() && create_object.is_none() {
            return Ok(());
        }
        let mut named: BTreeSet<String> = BTreeSet::new();
        let mut others: BTreeSet<String> = BTreeSet::new();
        for program in state.engine.programs().values() {
            let ins = program.instructions();
            let mut sites = 0;
            let mut constants: Vec<String> = Vec::new();
            for (i, x) in ins.iter().enumerate() {
                if let (Opcode::ConstS, Operands::Str(s)) = (&x.opcode, &x.operands) {
                    constants.push(template_key(&String::from_utf8_lossy(s)));
                }
                let Operands::Action { routine: r, .. } = &x.operands else {
                    continue;
                };
                if x.opcode != Opcode::Action {
                    continue;
                }
                if Some(*r) == create_object {
                    if let Some(n) = item_object_template(ins, i, item_type) {
                        self.report.create_sites += 1;
                        self.report.create_sites_constant += 1;
                        named.insert(n);
                    }
                    continue;
                }
                if !routines.contains(r) {
                    continue;
                }
                sites += 1;
                self.report.create_sites += 1;
                let name = i.checked_sub(1).and_then(|p| ins.get(p)).and_then(|p| {
                    match (&p.opcode, &p.operands) {
                        (Opcode::ConstS, Operands::Str(s)) => {
                            Some(template_key(&String::from_utf8_lossy(s)))
                        }
                        _ => None,
                    }
                });
                match name.filter(|n| !n.is_empty()) {
                    Some(n) => {
                        self.report.create_sites_constant += 1;
                        named.insert(n);
                    }
                    None => self.report.create_sites_computed += 1,
                }
            }
            if sites > 0 {
                others.extend(constants.into_iter().filter(|c| !c.is_empty()));
            }
        }
        self.report.create_named = named.len();
        for name in &named {
            if !self.templates.contains_key(name) {
                self.template(name, read)?;
                if self.templates.get(name).is_some_and(Option::is_some) {
                    self.report.create_loaded += 1;
                }
            }
        }
        // Constants that are not a first argument but name a template the
        // stack holds. Names that are not a valid resref are not probed.
        for name in others.difference(&named) {
            if self.templates.contains_key(name) || !name.bytes().all(is_resref_byte) {
                continue;
            }
            self.report.create_probed += 1;
            if read.uti_exists(name) {
                self.template(name, read)?;
                if self.templates.get(name).is_some_and(Option::is_some) {
                    self.report.create_probe_hits += 1;
                }
                continue;
            }
            for built in read.uti_numbered(name) {
                if !self.templates.contains_key(&built) {
                    self.template(&built, read)?;
                    self.report.create_numbered += 1;
                }
            }
        }
        Ok(())
    }

    /// The report so far.
    #[must_use]
    pub fn report(&self) -> &ItemReport {
        &self.report
    }

    /// The names of the templates this loader holds.
    pub(crate) fn template_names(&self) -> Vec<String> {
        self.templates.keys().cloned().collect()
    }

    /// The templates read so far as static item data, without touching a
    /// world (the encounters' own, ADR-0053).
    pub(crate) fn into_static(self) -> ItemStatic {
        ItemStatic {
            table: self.table,
            table_digest: String::new(),
            templates: self
                .templates
                .into_iter()
                .filter_map(|(n, t)| Some((n, t?)))
                .collect(),
        }
    }

    /// Installs the static data into the world and returns the report.
    pub fn finish(mut self, world: &mut World) -> ItemReport {
        let (checked, mismatched, absent) = super::check_slot_constants(world);
        self.report.slot_constants_checked = checked;
        self.report.slot_constants_mismatched = mismatched;
        self.report.slot_constants_absent = absent.into_iter().map(str::to_owned).collect();
        self.report.templates_missing.sort_unstable();
        self.report.templates_unreadable.sort_unstable();
        let templates = self
            .templates
            .into_iter()
            .filter_map(|(n, t)| Some((n, t?)))
            .collect();
        let table_digest = super::table_digest(&self.table);
        world.items.stat = Arc::new(ItemStatic {
            table: self.table,
            table_digest,
            templates,
        });
        for owner in world.items.store.owners() {
            world.apply_equipped_properties(owner);
        }
        self.report
    }
}

/// The most digits a computed template name ends in.
const NAME_DIGITS: usize = 3;

/// Those of `names` that are `prefix` and one to [`NAME_DIGITS`] digits: what
/// a script can build as `prefix + IntToString(n)`, with or without leading
/// zeros. Several numbers may follow, joined by underscores, and one may
/// stand before the first (`prefix + "_" + IntToString(n) + "_" +
/// IntToString(m)`).
pub(crate) fn numbered_names(names: &BTreeSet<String>, prefix: &str) -> Vec<String> {
    names
        .range(prefix.to_owned()..)
        .take_while(|n| n.starts_with(prefix))
        .filter(|n| {
            n.strip_prefix(prefix).is_some_and(|rest| {
                rest.strip_prefix('_').unwrap_or(rest).split('_').all(|d| {
                    (1..=NAME_DIGITS).contains(&d.len()) && d.bytes().all(|b| b.is_ascii_digit())
                })
            })
        })
        .cloned()
        .collect()
}

/// The template of a `CreateObject` call at `ins[at]` whose type is the
/// constant `item_type` and whose template is a string constant (pushed
/// last first: the type is the instruction before the call, the template
/// the one before that).
fn item_object_template(
    ins: &[cotoroid_formats::ncs::Instruction],
    at: usize,
    item_type: i32,
) -> Option<String> {
    let ty = ins.get(at.checked_sub(1)?)?;
    let template = ins.get(at.checked_sub(2)?)?;
    match (
        &ty.opcode,
        &ty.operands,
        &template.opcode,
        &template.operands,
    ) {
        (Opcode::ConstI, Operands::Int(v), Opcode::ConstS, Operands::Str(s)) if *v == item_type => {
            Some(template_key(&String::from_utf8_lossy(s))).filter(|n| !n.is_empty())
        }
        _ => None,
    }
}
