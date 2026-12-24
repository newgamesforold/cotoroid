// SPDX-License-Identifier: GPL-3.0-or-later

//! The active-effects call of `CotoroidWorld`: which effect groups (shields and
//! what they have left, buffs, harms) a creature is under now. Glue only: the
//! groups are derived from the world's effect list (`stepper/active_effects.rs`).

use godot::prelude::*;

use super::{CotoroidWorld, saturating_i64};

#[godot_api(secondary)]
impl CotoroidWorld {
    /// The effect groups on the creature in slot `index` (any creature), one
    /// dictionary each, shields first, then harms, then buffs: `key` (stable
    /// id), `spell_id` (-1 for none), `name`, `glyph` (the category of a
    /// fallback glyph), `path` (the icon's PNG, "" for none), `good`,
    /// `permanent`, `ticks_left` and `ticks_total` (the whole length; both 0 when permanent), `shield_left` (-1 for no
    /// shield), `shield_max` (-1 when not known) and `lines` (a readable line
    /// per effect). Empty for an unknown slot or without a stepper.
    #[func]
    fn active_effects(&self, index: i64) -> VarArray {
        let mut out = VarArray::new();
        let Some(stepper) = self.stepper.as_ref() else {
            return out;
        };
        let Ok(slot) = usize::try_from(index) else {
            return out;
        };
        for g in stepper.active_effects(slot) {
            let mut d = VarDictionary::new();
            d.set("key", &GString::from(g.key.as_str()));
            d.set("spell_id", i64::from(g.spell_id));
            d.set("name", &GString::from(g.name.as_str()));
            d.set("glyph", &GString::from(g.glyph));
            let path = if g.icon.is_empty() {
                GString::new()
            } else {
                self.icon_file_path(Some(g.icon.as_str()))
            };
            d.set("path", &path);
            d.set("good", g.good);
            d.set("permanent", g.permanent);
            d.set("ticks_left", saturating_i64(g.ticks_left));
            d.set("ticks_total", saturating_i64(g.ticks_total));
            d.set("shield_left", i64::from(g.shield_left));
            d.set("shield_max", i64::from(g.shield_max));
            let mut lines = PackedStringArray::new();
            for l in &g.lines {
                lines.push(&GString::from(l.as_str()));
            }
            d.set("lines", &lines);
            out.push(&d.to_variant());
        }
        out
    }
}
