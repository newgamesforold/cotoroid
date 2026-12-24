// SPDX-License-Identifier: GPL-3.0-or-later

//! VM object handles (ADR-0012 section 6).
//!
//! The VM's `object` is an opaque `u32`. The core encodes a
//! [`ScriptObject`] in it:
//!
//! | bits 31..24 | bits 23..0 | meaning |
//! |---|---|---|
//! | generation `g < 0x7E` | slot index | entity `EntityId { index, generation: g }` |
//! | `0x7E` | `0` | the module |
//! | `0x7E` | `1` | the area |
//! | `0x7E` | bit 23 set | an item `ItemId(low 23 bits)` (ADR-0025; not an entity) |
//! | `0x7F` | `0` | `OBJECT_INVALID` (`0x7F000000`) |
//!
//! Anything else decodes to nothing. An entity handle whose slot holds
//! another generation, or no entity at all (destroyed), is *stale*: every
//! routine treats it as `OBJECT_INVALID`. An entity that cannot be encoded
//! (index of 2^24 or more, generation of `0x7E` or more) is passed to
//! scripts as `OBJECT_INVALID`.

use cotoroid_ncs::vm::ObjectId;
use cotoroid_protocol::{EntityId, ScriptObject};

const INDEX_BITS: u32 = 24;
const INDEX_MASK: u32 = (1 << INDEX_BITS) - 1;
const SPECIAL: u32 = 0x7E;
const MODULE_ID: u32 = SPECIAL << INDEX_BITS;
const AREA_ID: u32 = (SPECIAL << INDEX_BITS) | 1;
/// Set in the low 24 bits of a `0x7E` handle that names an item (ADR-0025).
const ITEM_FLAG: u32 = 1 << 23;
/// The largest item number a handle can hold.
const ITEM_MASK: u32 = ITEM_FLAG - 1;

/// The VM handle of a script object (`OBJECT_INVALID` when it cannot be
/// encoded).
#[must_use]
pub fn encode(object: ScriptObject) -> ObjectId {
    match object {
        ScriptObject::Module => ObjectId(MODULE_ID),
        ScriptObject::Area => ObjectId(AREA_ID),
        ScriptObject::Entity(id) => {
            if id.index > INDEX_MASK || id.generation >= SPECIAL {
                ObjectId::INVALID
            } else {
                ObjectId((id.generation << INDEX_BITS) | id.index)
            }
        }
    }
}

/// The script object a VM handle names, before any liveness check; `None`
/// for `OBJECT_INVALID` and for values no object can have.
#[must_use]
pub fn decode(id: ObjectId) -> Option<ScriptObject> {
    let raw = id.0;
    let high = raw >> INDEX_BITS;
    let index = raw & INDEX_MASK;
    match high {
        SPECIAL => match index {
            0 => Some(ScriptObject::Module),
            1 => Some(ScriptObject::Area),
            _ => None,
        },
        g if g < SPECIAL => Some(ScriptObject::Entity(EntityId::new(index, g))),
        _ => None,
    }
}

/// The VM handle of an item (`OBJECT_INVALID` when the number does not fit
/// 23 bits).
#[must_use]
pub fn encode_item(item: crate::items::ItemId) -> ObjectId {
    if item.0 > ITEM_MASK {
        ObjectId::INVALID
    } else {
        ObjectId(MODULE_ID | ITEM_FLAG | item.0)
    }
}

/// The item a VM handle names, before any liveness check; `None` for every
/// handle that is not an item handle.
#[must_use]
pub fn decode_item(id: ObjectId) -> Option<crate::items::ItemId> {
    let raw = id.0;
    (raw >> INDEX_BITS == SPECIAL && raw & ITEM_FLAG != 0)
        .then_some(crate::items::ItemId(raw & ITEM_MASK))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn item_handles_round_trip_and_are_not_entities() {
        use crate::items::ItemId;
        for n in [0, 1, 4096, ITEM_MASK] {
            let h = encode_item(ItemId(n));
            assert_eq!(decode_item(h), Some(ItemId(n)));
            assert_eq!(decode(h), None, "an item handle is no script object");
        }
        assert_eq!(encode_item(ItemId(ITEM_MASK + 1)), ObjectId::INVALID);
        assert_eq!(decode_item(ObjectId::INVALID), None);
        assert_eq!(decode_item(encode(ScriptObject::Module)), None);
        assert_eq!(decode_item(encode(ScriptObject::Area)), None);
        assert_eq!(
            decode_item(encode(ScriptObject::Entity(EntityId::new(5, 1)))),
            None
        );
    }

    #[test]
    fn round_trip_and_reserved_values() {
        for object in [
            ScriptObject::Module,
            ScriptObject::Area,
            ScriptObject::Entity(EntityId::new(0, 0)),
            ScriptObject::Entity(EntityId::new(258, 0)),
            ScriptObject::Entity(EntityId::new(INDEX_MASK, 0x7D)),
        ] {
            assert_eq!(decode(encode(object)), Some(object));
        }
        assert_eq!(decode(ObjectId::INVALID), None);
        assert_eq!(decode(ObjectId(0x7E00_0002)), None);
        assert_eq!(decode(ObjectId(0xFFFF_FFFF)), None);
        assert_eq!(
            encode(ScriptObject::Entity(EntityId::new(1 << 24, 0))),
            ObjectId::INVALID
        );
        assert_eq!(
            encode(ScriptObject::Entity(EntityId::new(1, 0x7E))),
            ObjectId::INVALID
        );
        // Generation is part of the handle: a stale generation decodes to a
        // different id than the live one.
        let live = encode(ScriptObject::Entity(EntityId::new(5, 1)));
        let stale = encode(ScriptObject::Entity(EntityId::new(5, 0)));
        assert_ne!(live, stale);
    }
}
