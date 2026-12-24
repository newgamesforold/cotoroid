// SPDX-License-Identifier: GPL-3.0-or-later

//! Read-only lookups of the profile's script constants (the local
//! `nwscript.nss`), for presentation: a frontend names a `VFX_*` number or the
//! `DAMAGE_TYPE_*` bits of a hit by the engine's own constant names, so its
//! looks key on the API, never on a module, tag or row number of the content.
//! Nothing here changes the world.

use cotoroid_ncs::nss::ConstValue;

use crate::world::World;

impl World {
    /// The integer value of constant `name` in the profile's registry
    /// (following references), `None` without a script engine or for an
    /// unknown or non-integer name.
    #[must_use]
    pub fn int_constant(&self, name: &str) -> Option<i32> {
        let script = self.script.as_ref()?;
        match script.engine.registry().resolve_const(name)? {
            ConstValue::Int(v) => Some(*v),
            _ => None,
        }
    }

    /// The name of the first integer constant, in declaration order, whose
    /// name starts with `prefix` and whose value is `value` (for example
    /// `int_constant_name("VFX_", 3009)`); `None` when there is none.
    #[must_use]
    pub fn int_constant_name(&self, prefix: &str, value: i32) -> Option<&str> {
        let script = self.script.as_ref()?;
        let registry = script.engine.registry();
        registry
            .constants()
            .iter()
            .filter(|c| c.name.starts_with(prefix))
            .find(|c| {
                matches!(registry.resolve_const(&c.name), Some(ConstValue::Int(v)) if *v == value)
            })
            .map(|c| c.name.as_str())
    }
}
