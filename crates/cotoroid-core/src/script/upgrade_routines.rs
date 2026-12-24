// SPDX-License-Identifier: GPL-3.0-or-later

//! The workbench routine (ADR-0030 amendment 5), bound by name
//! and signature with the core's other world routines (registered from
//! `routines.rs`). The screen is `crate::items::upgrades`.
//!
//! * `ShowUpgradeScreen(oItem = OBJECT_INVALID)` asks for the upgrade
//!   screen, naming the item to show first (the lightsaber a conversation
//!   has just assembled, or none). A call while the screen is open changes
//!   nothing (counted).
//!
//! Nothing here names an item, tag or module of the game.

use cotoroid_ncs::NssType;
use cotoroid_ncs::vm::{ActionCall, ActionHandler, HostError, HostValue};

use cotoroid_protocol::CraftStation;

use super::objects;
use crate::items::upgrades::ScreenMode;
use crate::world::World;

type R = Result<HostValue, HostError>;

use NssType::{Object as O, Void};

/// `(name, return type, parameter types, handler)` of the workbench routine
/// (K1 `nwscript.nss` signature).
pub(super) const TABLE: &[(&str, NssType, &[NssType], ActionHandler<World>)] =
    &[("ShowUpgradeScreen", Void, &[O], show_upgrade_screen)];

/// `ShowUpgradeScreen(oItem, oCharacter, nDisableItemCreation, nDisableUpgrade,
/// sOverride2DA)`: `oItem` is shown first; `oCharacter` is
/// stored with the screen (skills use the best party value);
/// `nDisableItemCreation` locks creation and breakdown; `nDisableUpgrade`
/// locks upgrading (and Back from creation leaves the screen); a non-empty
/// `sOverride2DA` replaces the workbench table. The original's stack pop
/// fails when a script passes exactly 3 arguments (a count above 2 pops both
/// flags); the compiler fills the defaults here, so that mismatch is noted,
/// not reproduced.
fn show_upgrade_screen(w: &mut World, c: ActionCall<'_>) -> R {
    let item = match c.args.first() {
        Some(HostValue::Object(o)) => objects::decode_item(*o),
        _ => None,
    }
    .filter(|i| w.items().get(*i).is_some());
    let flag = |i: usize| matches!(c.args.get(i), Some(HostValue::Int(v)) if *v != 0);
    let character = match c.args.get(1) {
        Some(HostValue::Object(o)) => match objects::decode(*o) {
            Some(cotoroid_protocol::ScriptObject::Entity(e)) if w.contains(e) => Some(e),
            _ => None,
        },
        _ => None,
    };
    let override_table = match c.args.get(4) {
        Some(HostValue::String(s)) if !s.is_empty() => Some(
            String::from_utf8_lossy(s.as_bytes())
                .trim()
                .to_ascii_lowercase(),
        ),
        _ => None,
    };
    let mode = ScreenMode {
        station: CraftStation::Workbench,
        creation_disabled: flag(2),
        upgrade_disabled: flag(3),
        override_table,
        character,
    };
    let _ = w.upgrade_request_screen_mode(item, mode);
    Ok(HostValue::Void)
}
