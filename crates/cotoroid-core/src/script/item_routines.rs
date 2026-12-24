// SPDX-License-Identifier: GPL-3.0-or-later

//! The item routines (ADR-0025 decision 8, `specs/items.md` section 5),
//! bound by name and signature with the core's other world routines
//! (registered from `routines.rs`).
//!
//! An item is a script object with a handle in a reserved range
//! (`objects::encode_item`); the routines of `routines.rs` that take any
//! object (`GetTag`, `GetIsObjectValid`, `DestroyObject`, `GetPlotFlag`,
//! `SetPlotFlag`) ask the small helpers at the end of this file first.
//! Nothing here names a module, tag or resref of the game.

use cotoroid_ncs::NssType;
use cotoroid_ncs::nss::ConstValue;
use cotoroid_ncs::vm::{ActionCall, ActionHandler, HostError, HostValue, ObjectId};
use cotoroid_protocol::{EntityId, EntityKind, ScriptObject};

use super::objects;
use crate::items::{ItemAction, ItemId, ItemRefusal, slots};
use crate::world::World;

type R = Result<HostValue, HostError>;

use NssType::{Int as I, Object as O, String as S, Void};

/// `(name, return type, parameter types, handler)` of every item routine
/// (K1 `nwscript.nss` signatures).
pub(super) const TABLE: &[(&str, NssType, &[NssType], ActionHandler<World>)] = &[
    ("GetItemPossessor", O, &[O], get_item_possessor),
    ("GetItemPossessedBy", O, &[O, S], get_item_possessed_by),
    ("CreateItemOnObject", O, &[S, O, I], create_item_on_object),
    ("GetItemInSlot", O, &[I, O], get_item_in_slot),
    ("GetLastWeaponUsed", O, &[O], get_last_weapon_used),
    (
        "GetFirstItemInInventory",
        O,
        &[O],
        get_first_item_in_inventory,
    ),
    (
        "GetNextItemInInventory",
        O,
        &[O],
        get_next_item_in_inventory,
    ),
    ("GetBaseItemType", I, &[O], get_base_item_type),
    ("GetItemStackSize", I, &[O], get_item_stack_size),
    ("SetItemStackSize", Void, &[O, I], set_item_stack_size),
    ("GetNumStackedItems", I, &[O], get_num_stacked_items),
    ("ActionEquipItem", Void, &[O, I, I], action_equip_item),
    ("ActionUnequipItem", Void, &[O, I], action_unequip_item),
    ("ActionGiveItem", Void, &[O, O], action_give_item),
    ("ActionTakeItem", Void, &[O, O], action_take_item),
    ("GiveItem", Void, &[O, O], give_item),
    (
        "ActionEquipMostDamagingMelee",
        Void,
        &[O, I],
        action_equip_most_damaging_melee,
    ),
    (
        "ActionEquipMostDamagingRanged",
        Void,
        &[O],
        action_equip_most_damaging_ranged,
    ),
    ("GetHasInventory", I, &[O], get_has_inventory),
    (
        "SetItemNonEquippable",
        Void,
        &[O, I],
        set_item_non_equippable,
    ),
];

/// `BASE_ITEM_INVALID` of the K1 `nwscript.nss` when the registry lacks it.
const BASE_ITEM_INVALID_FALLBACK: i32 = 256;

fn arg_object(c: &ActionCall<'_>, i: usize) -> ObjectId {
    match c.args.get(i) {
        Some(HostValue::Object(o)) => *o,
        _ => ObjectId::INVALID,
    }
}

fn arg_int(c: &ActionCall<'_>, i: usize) -> i32 {
    match c.args.get(i) {
        Some(HostValue::Int(v)) => *v,
        _ => 0,
    }
}

fn arg_string(c: &ActionCall<'_>, i: usize) -> String {
    match c.args.get(i) {
        Some(HostValue::String(s)) => String::from_utf8_lossy(s.as_bytes()).into_owned(),
        _ => String::new(),
    }
}

/// The live entity behind object argument `i`.
fn entity(w: &World, c: &ActionCall<'_>, i: usize) -> Option<EntityId> {
    match objects::decode(arg_object(c, i)) {
        Some(ScriptObject::Entity(e)) if w.contains(e) => Some(e),
        _ => None,
    }
}

/// The live item behind object argument `i`; an object that is not an item
/// is counted.
fn item(w: &mut World, c: &ActionCall<'_>, i: usize) -> Option<ItemId> {
    let raw = arg_object(c, i);
    match objects::decode_item(raw) {
        Some(id) if w.item(id).is_some() => Some(id),
        Some(_) => None,
        None => {
            if raw != ObjectId::INVALID {
                w.items.stats.not_an_item += 1;
            }
            None
        }
    }
}

fn caller(w: &World, c: &ActionCall<'_>) -> Option<ScriptObject> {
    objects::decode(c.context.caller).filter(|o| w.object_exists(*o))
}

fn item_value(id: Option<ItemId>) -> HostValue {
    HostValue::Object(id.map_or(ObjectId::INVALID, objects::encode_item))
}

fn entity_value(w: &World, e: Option<EntityId>) -> HostValue {
    let live = e.filter(|e| w.contains(*e));
    HostValue::Object(live.map_or(ObjectId::INVALID, |e| {
        objects::encode(ScriptObject::Entity(e))
    }))
}

fn b(v: bool) -> HostValue {
    HostValue::Int(i32::from(v))
}

fn unmodelled(w: &mut World, routine: &str) {
    *w.items
        .stats
        .unmodelled
        .entry(routine.to_owned())
        .or_insert(0) += 1;
}

// ---- reads -------------------------------------------------------------------

/// `GetItemPossessor(oItem)`: the creature or container that holds the item
/// (equipped or not), else `OBJECT_INVALID`.
fn get_item_possessor(w: &mut World, c: ActionCall<'_>) -> R {
    let owner = item(w, &c, 0).and_then(|id| w.items().owner_of(id));
    Ok(entity_value(w, owner))
}

/// `GetItemPossessedBy(oCreature, sItemTag)`: the first item with the tag
/// (ASCII case-insensitive) in the creature's inventory, then among its
/// equipment by slot. An empty tag finds nothing. A party member's
/// inventory is the party's pack (ADR-0037 decision 5, ADR-0025 amendment
/// 15): after its own, the other members' inventories are searched in party
/// order, before its equipment. Content asks `GetItemPossessedBy(GetFirstPC(),
/// ...)` of items a companion picked up (the bantha fodder of Tatooine).
fn get_item_possessed_by(w: &mut World, c: ActionCall<'_>) -> R {
    let tag = arg_string(&c, 1);
    let found = entity(w, &c, 0)
        .filter(|_| !tag.is_empty())
        .and_then(|owner| {
            let others: Vec<EntityId> = if w.control().in_party(owner) {
                w.control()
                    .party()
                    .iter()
                    .copied()
                    .filter(|m| *m != owner)
                    .collect()
            } else {
                Vec::new()
            };
            let store = w.items();
            let equipped: Vec<_> = store
                .equipment(owner)
                .into_iter()
                .map(|(_, id)| id)
                .collect();
            // The party pack first (ADR-0058), then any member still
            // holding a pack of its own.
            let mut holders = vec![w.pack_holder(owner)];
            for m in std::iter::once(owner).chain(others) {
                if !holders.contains(&m) {
                    holders.push(m);
                }
            }
            let pack: Vec<_> = holders
                .into_iter()
                .flat_map(|m| store.inventory(m).iter().copied())
                .collect();
            pack.into_iter().chain(equipped).find(|id| {
                store
                    .get(*id)
                    .is_some_and(|i| i.tag.eq_ignore_ascii_case(&tag))
            })
        });
    Ok(item_value(found))
}

/// `GetItemInSlot(nInventorySlot, oCreature)`.
fn get_item_in_slot(w: &mut World, c: ActionCall<'_>) -> R {
    let slot = u8::try_from(arg_int(&c, 0))
        .ok()
        .filter(|s| *s <= slots::MAX_SLOT);
    let Some(slot) = slot else {
        w.items.stats.bad_slot_reads += 1;
        return Ok(item_value(None));
    };
    let found = entity(w, &c, 1).and_then(|e| w.item_in_slot(e, slot));
    Ok(item_value(found))
}

/// `GetLastWeaponUsed(oCreature)`: the weapon item of the creature's last
/// attack round, while it still exists; invalid for an unarmed round, a
/// creature that never attacked, or an item since destroyed.
fn get_last_weapon_used(w: &mut World, c: ActionCall<'_>) -> R {
    let found = entity(w, &c, 0)
        .and_then(|e| w.combatant(e).and_then(|r| r.last_weapon))
        .filter(|i| w.items.store.get(*i).is_some());
    Ok(item_value(found))
}

/// The object a walk runs over: a live creature or container. A merchant
/// store never is (its walks answer invalid, stocked or not), and an item is
/// no holder here (ADR-0025 amendment 30).
fn walkable(w: &mut World, c: &ActionCall<'_>) -> Option<EntityId> {
    let e = entity(w, c, 0)?;
    if w.entities
        .get(&e)
        .is_some_and(|x| x.kind == EntityKind::Store)
    {
        w.items.stats.refuse("walk", ItemRefusal::BadTarget);
        return None;
    }
    Some(e)
}

/// `GetFirstItemInInventory(oTarget)`: starts the walk over the inventory
/// (not the equipped items) of a creature or container.
fn get_first_item_in_inventory(w: &mut World, c: ActionCall<'_>) -> R {
    let found = walkable(w, &c).and_then(|e| w.items.store.first(e));
    Ok(item_value(found))
}

/// `GetNextItemInInventory(oTarget)`.
fn get_next_item_in_inventory(w: &mut World, c: ActionCall<'_>) -> R {
    let found = walkable(w, &c).and_then(|e| w.items.store.next_item(e));
    Ok(item_value(found))
}

/// `GetBaseItemType(oItem)`: the base item row, `BASE_ITEM_INVALID` for
/// anything that is not an item.
fn get_base_item_type(w: &mut World, c: ActionCall<'_>) -> R {
    let invalid = w
        .script
        .as_ref()
        .and_then(
            |s| match s.engine.registry().resolve_const("BASE_ITEM_INVALID") {
                Some(ConstValue::Int(v)) => Some(*v),
                _ => None,
            },
        )
        .unwrap_or(BASE_ITEM_INVALID_FALLBACK);
    let base = item(w, &c, 0)
        .and_then(|id| w.item(id))
        .map(|i| i.base_item);
    Ok(HostValue::Int(base.unwrap_or(invalid)))
}

/// `GetItemStackSize(oItem)`: 0 for anything that is not an item.
fn get_item_stack_size(w: &mut World, c: ActionCall<'_>) -> R {
    let n = item(w, &c, 0)
        .and_then(|id| w.item(id))
        .map_or(0, |i| i32::try_from(i.stack_size).unwrap_or(i32::MAX));
    Ok(HostValue::Int(n))
}

/// `GetNumStackedItems(oItem)`: the size of the item's stack.
fn get_num_stacked_items(w: &mut World, c: ActionCall<'_>) -> R {
    get_item_stack_size(w, c)
}

/// `GetHasInventory(oObject)`: a creature or the player has one, a
/// placeable has one when its template says `HasInventory`; nothing else.
fn get_has_inventory(w: &mut World, c: ActionCall<'_>) -> R {
    let has = entity(w, &c, 0).is_some_and(|e| match w.entities.get(&e).map(|x| x.kind) {
        Some(EntityKind::Creature | EntityKind::Player) => true,
        Some(EntityKind::Placeable) => w.interactable(e).is_some_and(|i| i.has_inventory),
        _ => false,
    });
    Ok(b(has))
}

// ---- writes ------------------------------------------------------------------

/// `CreateItemOnObject(sItemTemplate, oTarget, nStackSize)`: see
/// [`World::create_item_on`]; `OBJECT_INVALID` when refused. KotOR II appends
/// `nHideMessage` (argument 3): when set, the player is not told
/// ([`CoreEvent::ItemNoticeHidden`]).
fn create_item_on_object(w: &mut World, c: ActionCall<'_>) -> R {
    let template = arg_string(&c, 0);
    // An item named as the target (a container item) takes nothing: the
    // answer is invalid and nothing is made (ADR-0025 amendment 30).
    if objects::decode_item(arg_object(&c, 1)).is_some() {
        w.items.stats.refuse("create", ItemRefusal::BadTarget);
        return Ok(item_value(None));
    }
    let created = entity(w, &c, 1)
        .and_then(|target| w.create_item_on(&template, target, arg_int(&c, 2)).ok());
    if let Some(item) = created.filter(|_| arg_int(&c, 3) != 0) {
        w.hide_item_notice(
            item,
            u32::try_from(arg_int(&c, 2).max(1)).unwrap_or(1),
            true,
        );
    }
    Ok(item_value(created))
}

/// `SetItemStackSize(oItem, nStackSize)`.
fn set_item_stack_size(w: &mut World, c: ActionCall<'_>) -> R {
    if let Some(id) = item(w, &c, 0) {
        w.set_stack_size(id, arg_int(&c, 1));
    }
    Ok(HostValue::Void)
}

/// `SetItemNonEquippable(oItem, bNonEquippable)`.
fn set_item_non_equippable(w: &mut World, c: ActionCall<'_>) -> R {
    let flag = arg_int(&c, 1) != 0;
    if let Some(id) = item(w, &c, 0)
        && let Some(i) = w.items.store.get_mut(id)
    {
        i.non_equippable = flag;
    }
    Ok(HostValue::Void)
}

/// `GiveItem(oItem, oGiveTo)`: moves the item at once, from whoever holds it.
fn give_item(w: &mut World, c: ActionCall<'_>) -> R {
    if let (Some(id), Some(to)) = (item(w, &c, 0), entity(w, &c, 1)) {
        let _ = w.transfer_item(id, to);
    }
    Ok(HostValue::Void)
}

fn queue(w: &mut World, c: &ActionCall<'_>, action: ItemAction) {
    if let Some(owner) = caller(w, c) {
        w.queue_item_action(owner, action);
    }
}

/// `ActionEquipItem(oItem, nInventorySlot, bInstant)`: queued on the
/// caller; `bInstant` is ignored.
fn action_equip_item(w: &mut World, c: ActionCall<'_>) -> R {
    let slot = u8::try_from(arg_int(&c, 1)).unwrap_or(u8::MAX);
    if let Some(id) = item(w, &c, 0) {
        queue(w, &c, ItemAction::Equip { item: id, slot });
    }
    Ok(HostValue::Void)
}

/// `ActionUnequipItem(oItem, bInstant)`.
fn action_unequip_item(w: &mut World, c: ActionCall<'_>) -> R {
    if let Some(id) = item(w, &c, 0) {
        queue(w, &c, ItemAction::Unequip { item: id });
    }
    Ok(HostValue::Void)
}

/// `ActionGiveItem(oItem, oGiveTo)`: the caller gives an item it holds.
fn action_give_item(w: &mut World, c: ActionCall<'_>) -> R {
    if let (Some(id), Some(to)) = (item(w, &c, 0), entity(w, &c, 1)) {
        queue(w, &c, ItemAction::Give { item: id, to });
    }
    Ok(HostValue::Void)
}

/// `ActionTakeItem(oItem, oTakeFrom)`: the caller takes an item the other
/// object holds.
fn action_take_item(w: &mut World, c: ActionCall<'_>) -> R {
    if let (Some(id), Some(from)) = (item(w, &c, 0), entity(w, &c, 1)) {
        queue(w, &c, ItemAction::Take { item: id, from });
    }
    Ok(HostValue::Void)
}

/// `ActionEquipMostDamagingMelee(oVersus, bOffHand)`: `oVersus` is not used;
/// with `bOffHand` the weapon goes to the left weapon slot (ADR-0022
/// amendment 12).
fn action_equip_most_damaging_melee(w: &mut World, c: ActionCall<'_>) -> R {
    unmodelled(w, "ActionEquipMostDamagingMelee:versus");
    let off_hand = arg_int(&c, 1) != 0;
    queue(
        w,
        &c,
        ItemAction::EquipMostDamaging {
            ranged: false,
            off_hand,
        },
    );
    Ok(HostValue::Void)
}

/// `ActionEquipMostDamagingRanged(oVersus)`.
fn action_equip_most_damaging_ranged(w: &mut World, c: ActionCall<'_>) -> R {
    unmodelled(w, "ActionEquipMostDamagingRanged:versus");
    queue(
        w,
        &c,
        ItemAction::EquipMostDamaging {
            ranged: true,
            off_hand: false,
        },
    );
    Ok(HostValue::Void)
}

// ---- helpers for the routines that take any object -----------------------------

/// The tag of the item behind `raw`, if it is a live item.
pub(super) fn tag_of(w: &World, raw: ObjectId) -> Option<String> {
    let id = objects::decode_item(raw)?;
    w.item(id).map(|i| i.tag.clone())
}

/// The items with a tag (compared without case), as `GetObjectByTag` finds
/// them: those of the party, then every other, each in handle order.
pub(super) fn items_tagged(w: &World, tag: &cotoroid_ncs::vm::ScriptString) -> Vec<ItemId> {
    let (mut party, mut others) = (Vec::new(), Vec::new());
    for (id, item) in w.items().iter() {
        if item.tag.as_bytes().eq_ignore_ascii_case(tag.as_bytes()) {
            if w.control().in_party(item.location.owner()) {
                party.push(id);
            } else {
                others.push(id);
            }
        }
    }
    party.append(&mut others);
    party
}

/// Whether `raw` names a live item.
pub(super) fn is_live_item(w: &World, raw: ObjectId) -> bool {
    objects::decode_item(raw).is_some_and(|id| w.item(id).is_some())
}

/// `DestroyObject` on an item: destroys it at once (a delay is ignored and
/// counted). `false` when `raw` is not an item handle at all.
pub(super) fn destroy_if_item(w: &mut World, raw: ObjectId, delayed: bool, quiet: bool) -> bool {
    let Some(id) = objects::decode_item(raw) else {
        return false;
    };
    if delayed {
        w.items.stats.destroy_delay_ignored += 1;
    }
    if quiet && let Some(units) = w.item(id).map(|i| i.stack_size) {
        w.hide_item_notice(id, units, false);
    }
    w.destroy_item(id);
    true
}

/// The plot flag of an item, if `raw` is a live item.
pub(super) fn plot_of(w: &World, raw: ObjectId) -> Option<bool> {
    let id = objects::decode_item(raw)?;
    w.item(id).map(|i| i.plot)
}

/// `SetPlotFlag` on an item; `false` when `raw` is not a live item.
pub(super) fn set_plot_of(w: &mut World, raw: ObjectId, plot: bool) -> bool {
    let Some(id) = objects::decode_item(raw) else {
        return false;
    };
    match w.items.store.get_mut(id) {
        Some(i) => {
            i.plot = plot;
            true
        }
        None => false,
    }
}

/// The names of the item routines, in table order.
pub fn names() -> Vec<&'static str> {
    TABLE.iter().map(|t| t.0).collect()
}
