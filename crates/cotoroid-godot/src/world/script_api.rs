// SPDX-License-Identifier: GPL-3.0-or-later

//! Test-only content scripts of the `CotoroidWorld` node: a verification run
//! can load a script of the module's content and run it at a tick, as
//! `cotoroid-cli module run --load-script` and `--run-script` do (`CreateObject` in a Godot scene, ADR-0012 amendment 5). A
//! second `#[godot_api]` block; the property `test_scripts` is in the main
//! one.

use godot::prelude::*;

use super::CotoroidWorld;

#[godot_api(secondary)]
impl CotoroidWorld {
    /// **Test-only.** Runs the content script `script` (named in
    /// `test_scripts`, loaded with the module) at core tick `tick`, with
    /// entity `entity_index` as `OBJECT_SELF` (-1 = the player). Call it
    /// after the load and before the first tick. Returns whether it was
    /// accepted (the script is loaded and the entity exists).
    #[func]
    fn force_script(&mut self, tick: i64, script: GString, entity_index: i64) -> bool {
        let (Some(stepper), Ok(tick)) = (self.stepper.as_mut(), u64::try_from(tick)) else {
            return false;
        };
        stepper.force_script(
            tick,
            &script.to_string(),
            usize::try_from(entity_index).ok(),
        )
    }
}
