// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! Read-only lookups of the profile's script constants (ADR-0026 amendment 30): a frontend names a
//! `VFX_*` number or `DAMAGE_TYPE_*` bits by the engine's own constant names. Synthetic module and
//! its synthetic `nwscript.nss`; no game content.

use crate::combat_common;

use combat_common::*;

#[test]
fn a_constant_is_found_by_name_and_named_by_value() {
    let w = load(&module(), 0);
    let v = w
        .int_constant("OBJECT_TYPE_ITEM")
        .expect("the synthetic nwscript declares it");
    assert_eq!(v, 2);
    assert_eq!(
        w.int_constant_name("OBJECT_TYPE_", v),
        Some("OBJECT_TYPE_ITEM")
    );
    assert_eq!(w.int_constant_name("SYN_", 42), Some("SYN_UNUSED"));
    assert_eq!(w.int_constant("NO_SUCH_CONSTANT"), None);
    assert_eq!(w.int_constant_name("NO_SUCH_PREFIX_", v), None);
    assert_eq!(w.int_constant_name("OBJECT_TYPE_", 9999), None);
}
