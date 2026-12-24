// SPDX-License-Identifier: GPL-3.0-or-later

//! The swoop upgrade screen's and the Force forms' part of the
//! `CotoroidWorld` node (protocol v46, ADR-0066): the panel reads the three
//! slots and the parts the core lists and sends `EquipSwoopPart` and
//! `CloseSwoopUpgradeScreen`; the HUD reads a creature's forms and sends
//! `SetForm`. Glue only: the stepper holds the logic (`stepper/
//! swoop_upgrade.rs`, `stepper/forms.rs`) and the core validates every
//! command and decides every fit.

use cotoroid_protocol::FormsView;
use godot::prelude::*;

use super::player_screens_api::{pack, unpack};
use super::{CotoroidWorld, saturating_i64};

fn command_id(id: cotoroid_protocol::CommandId) -> i64 {
    saturating_i64(id.0)
}

fn text(s: &str) -> Variant {
    GString::from(s).to_variant()
}

impl CotoroidWorld {
    /// A creature's forms as a dictionary (also under `forms` in the sheet):
    /// `current` (-1 for none), `active`, `known`: `id`, `name`, `icon` (the
    /// path of a cached PNG, empty when none), `lightsaber`, `usable`.
    pub(super) fn forms_dict(&self, forms: &FormsView) -> VarDictionary {
        let mut d = VarDictionary::new();
        d.set("current", forms.current.map_or(-1, i64::from));
        d.set("active", forms.active);
        let mut known: Array<VarDictionary> = Array::new();
        for f in &forms.known {
            let mut e = VarDictionary::new();
            e.set("id", i64::from(f.id));
            e.set("name", &text(&f.name));
            let icon = (!f.icon.is_empty()).then_some(f.icon.as_str());
            e.set("icon", &self.icon_file_path(icon).to_variant());
            e.set("lightsaber", f.lightsaber);
            e.set("usable", f.usable);
            known.push(&e);
        }
        d.set("known", &known.to_variant());
        d
    }
}

#[godot_api(secondary)]
impl CotoroidWorld {
    /// True while the core's play context is the swoop upgrade screen.
    #[func]
    fn swoop_screen_open(&self) -> bool {
        self.stepper
            .as_ref()
            .is_some_and(crate::stepper::Stepper::swoop_screen_open)
    }

    /// Counts swoop upgrade screens opened (0 before the first).
    #[func]
    fn swoop_screen_serial(&self) -> i64 {
        self.stepper
            .as_ref()
            .map_or(0, |s| saturating_i64(s.swoop_screen_serial()))
    }

    /// Counts everything that can change what the swoop panel shows.
    #[func]
    fn swoop_change_serial(&self) -> i64 {
        self.stepper
            .as_ref()
            .map_or(0, |s| saturating_i64(s.swoop_change_serial()))
    }

    /// The swoop panel's one-line message: the last refusal
    /// (`equip refused: cannot_equip_swoop_part:wrong_slot`); empty otherwise.
    #[func]
    fn swoop_message(&self) -> GString {
        self.stepper
            .as_ref()
            .map_or_else(GString::new, |s| GString::from(s.swoop_message()))
    }

    /// The open screen as a dictionary, empty without a screen: `slots`
    /// (`slot` 0 engine, 1 accelerator, 2 frame; `equipped` the row held;
    /// `level`) and `parts` in row order (`row`, `group`, `level`, `name`,
    /// `description`, `equipped_in`, -1 when in no slot; `held` false for a part
    /// the party lacks).
    #[func]
    fn swoop_screen_view(&self) -> VarDictionary {
        let mut out = VarDictionary::new();
        let Some(view) = self
            .stepper
            .as_ref()
            .and_then(crate::stepper::Stepper::swoop_screen_view)
        else {
            return out;
        };
        let mut slots: Array<VarDictionary> = Array::new();
        for s in &view.slots {
            let mut d = VarDictionary::new();
            d.set("slot", i64::from(s.slot));
            d.set("equipped", i64::from(s.equipped));
            d.set("level", i64::from(s.level));
            slots.push(&d);
        }
        let mut parts: Array<VarDictionary> = Array::new();
        for p in &view.parts {
            let mut d = VarDictionary::new();
            d.set("row", i64::from(p.row));
            d.set("group", i64::from(p.group));
            d.set("level", i64::from(p.level));
            d.set("name", &text(&p.name));
            d.set("description", &text(&p.description));
            d.set("equipped_in", p.equipped_in.map_or(-1, i64::from));
            d.set("held", p.held);
            parts.push(&d);
        }
        out.set("slots", &slots.to_variant());
        out.set("parts", &parts.to_variant());
        out
    }

    /// Queues `EquipSwoopPart`. Returns the command's id, or -1 without a
    /// world or with numbers out of range. The core decides (message: last
    /// result).
    #[func]
    fn equip_swoop_part(&mut self, slot: i64, row: i64) -> i64 {
        let (Some(s), Ok(slot), Ok(row)) = (
            self.stepper.as_mut(),
            i32::try_from(slot),
            i32::try_from(row),
        ) else {
            return -1;
        };
        command_id(s.equip_swoop_part(slot, row))
    }

    /// Queues `CloseSwoopUpgradeScreen`. Returns the command's id, or -1.
    #[func]
    fn close_swoop_upgrade_screen(&mut self) -> i64 {
        self.stepper
            .as_mut()
            .map_or(-1, |s| command_id(s.close_swoop_upgrade_screen()))
    }

    /// Schedules `EquipSwoopPart` at core tick `tick` (verification scripts).
    #[func]
    fn schedule_equip_swoop_part(&mut self, tick: i64, slot: i64, row: i64) -> i64 {
        let (Some(s), Ok(tick), Ok(slot), Ok(row)) = (
            self.stepper.as_mut(),
            u64::try_from(tick),
            i32::try_from(slot),
            i32::try_from(row),
        ) else {
            return -1;
        };
        command_id(s.schedule_equip_swoop_part(tick, slot, row))
    }

    /// Schedules `CloseSwoopUpgradeScreen` at core tick `tick`.
    #[func]
    fn schedule_close_swoop_upgrade_screen(&mut self, tick: i64) -> i64 {
        let (Some(s), Ok(tick)) = (self.stepper.as_mut(), u64::try_from(tick)) else {
            return -1;
        };
        command_id(s.schedule_close_swoop_upgrade_screen(tick))
    }

    /// Counts what can change a creature's Force forms or whether the current
    /// one is active (a form change, an item change, a party or module
    /// change): the HUD indicator re-reads when it moves.
    #[func]
    fn forms_serial(&self) -> i64 {
        self.stepper
            .as_ref()
            .map_or(0, |s| saturating_i64(s.forms_serial()))
    }

    /// The Force forms of the creature `actor` (the packed handle of
    /// `party_members`), or an empty dictionary when the game has none or the
    /// creature knows none: `current` (-1 for none), `active`, `known` (`id`,
    /// `name`, `icon`, `lightsaber`, `usable`).
    #[func]
    fn forms_of(&self, actor: i64) -> VarDictionary {
        let (Some(stepper), Some(id)) = (self.stepper.as_ref(), unpack(actor)) else {
            return VarDictionary::new();
        };
        stepper
            .forms_of(id)
            .map_or_else(VarDictionary::new, |f| self.forms_dict(&f))
    }

    /// The forms of the party leader, as `forms_of`, with `actor` (the packed
    /// handle `set_form` takes) added; empty without forms.
    #[func]
    fn leader_forms(&self) -> VarDictionary {
        let Some(stepper) = self.stepper.as_ref() else {
            return VarDictionary::new();
        };
        let Some(leader) = stepper.leader_id() else {
            return VarDictionary::new();
        };
        let Some(forms) = stepper.forms_of(leader) else {
            return VarDictionary::new();
        };
        let mut d = self.forms_dict(&forms);
        d.set("actor", pack(leader));
        d
    }

    /// Queues `SetForm` of creature `actor` (a packed handle) to form `form`
    /// (a row of `spells.2da`). Returns the command's id, or -1. The core
    /// validates it (a form the creature does not know is refused).
    #[func]
    fn set_form(&mut self, actor: i64, form: i64) -> i64 {
        let (Some(s), Some(id), Ok(form)) =
            (self.stepper.as_mut(), unpack(actor), i32::try_from(form))
        else {
            return -1;
        };
        command_id(s.set_form(id, form))
    }
}
