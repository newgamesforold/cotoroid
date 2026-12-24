// SPDX-License-Identifier: GPL-3.0-or-later

//! The party selection screen's part of the `CotoroidWorld` node (protocol
//! v11, ADR-0027 amendment 1): the panel reads the slots the core reports and
//! sends `ChooseParty` or `CancelPartySelection`; the verification script
//! schedules a `ChooseParty`. Glue only: the stepper holds the logic
//! (`stepper/party_screen.rs`) and the core validates every command. There is
//! no game text on this screen: ids and resrefs only.

use godot::prelude::*;

use super::{CotoroidWorld, saturating_i64};
use crate::session::TemplateFace;
use crate::stepper::Stepper;

impl CotoroidWorld {
    /// The first name of the companion made from `template`: the core's, else
    /// the one the template gives, through the talk table. `None` when neither
    /// has one. The core comes first because the template may live in another
    /// module's archive, which the loaded module cannot read (ADR-0027
    /// amendment 48).
    pub(super) fn template_name(&self, template: &str) -> Option<String> {
        let known = self.stepper.as_ref().and_then(|s| {
            let npc = s.template_npc(template)?;
            s.companion_first_name(npc)
        });
        if known.is_some() {
            return known;
        }
        let face = self.audio_resources.as_ref()?.template_face(template)?;
        self.face_name(&face)
    }

    /// The name of a template's face: the talk table's text, else its own.
    fn face_name(&self, face: &TemplateFace) -> Option<String> {
        face.name_strref
            .and_then(|s| self.stepper.as_ref()?.talk_text(s))
            .or_else(|| Some(self.stepper.as_ref()?.own_text(face.name_text.as_deref()?)))
    }
}

#[godot_api(secondary)]
impl CotoroidWorld {
    /// True while the core's play context is the party selection screen.
    #[func]
    fn party_screen_open(&self) -> bool {
        self.stepper
            .as_ref()
            .is_some_and(Stepper::party_screen_open)
    }

    /// Counts screens opened (0 before the first): a panel rebuilds its rows
    /// when it changes.
    #[func]
    fn party_screen_serial(&self) -> i64 {
        self.stepper
            .as_ref()
            .map_or(0, |s| saturating_i64(s.party_screen_serial()))
    }

    /// The exit script of the open screen (a lowercase resref, empty when
    /// none or when no screen is open).
    #[func]
    fn party_screen_exit_script(&self) -> GString {
        self.stepper
            .as_ref()
            .and_then(Stepper::party_screen_view)
            .map_or_else(GString::new, |v| GString::from(v.exit_script.as_str()))
    }

    /// The most NPCs the screen can pick (0 when no screen is open).
    #[func]
    fn party_screen_max_picks(&self) -> i64 {
        self.stepper
            .as_ref()
            .and_then(Stepper::party_screen_view)
            .map_or(0, |v| i64::from(v.max_picks))
    }

    /// The slots of the open screen, one row each: `npc` (the NPC id),
    /// `template` (a resref, empty when none), `selectable`, `forced`,
    /// `chosen`, `stance` (the stance kept for the slot, as `party_stance`
    /// names it), `name` (the companion's first name, empty when it has none),
    /// `portrait` (the absolute path of its portrait PNG, empty when none; load
    /// it with `Image.load_from_file`) and `entity` (the entity index of the creature that stands
    /// for it, -1 when none or when it has no index). Empty without a screen.
    #[func]
    fn party_screen_slots(&self) -> Array<VarDictionary> {
        let mut out = Array::new();
        let Some(stepper) = self.stepper.as_ref() else {
            return out;
        };
        let Some(view) = stepper.party_screen_view() else {
            return out;
        };
        for slot in &view.slots {
            let mut d = VarDictionary::new();
            d.set("npc", i64::from(slot.npc));
            d.set(
                "template",
                &GString::from(slot.template.as_deref().unwrap_or("")).to_variant(),
            );
            d.set("selectable", slot.selectable);
            d.set("forced", slot.forced);
            d.set("chosen", slot.chosen);
            d.set("stance", &GString::from(slot.stance.name()).to_variant());
            let face = slot
                .template
                .as_deref()
                .and_then(|t| self.audio_resources.as_ref()?.template_face(t));
            // A template in another module's archive has no file here: the
            // core knows the companion (ADR-0027 amendment 48).
            let name = stepper
                .companion_first_name(slot.npc)
                .or_else(|| self.face_name(face.as_ref()?));
            d.set(
                "name",
                &GString::from(name.as_deref().unwrap_or("")).to_variant(),
            );
            let alignment = stepper
                .companion_alignment(slot.npc)
                .or_else(|| face.as_ref()?.good_evil);
            let stage = alignment.map_or(0, cotoroid_core::alignment::dark_stage);
            let portrait = face.and_then(|f| f.portrait).or_else(|| {
                let (appearance, _) = stepper.companion_body(slot.npc)?;
                self.audio_resources
                    .as_ref()?
                    .portrait_of_appearance(appearance, false)
            });
            d.set(
                "portrait",
                &self.portrait_path(portrait.as_deref(), stage).to_variant(),
            );
            let entity = slot
                .entity
                .and_then(|e| stepper.index_of(e))
                .map_or(-1, |i| saturating_i64(i as u64));
            d.set("entity", entity);
            out.push(&d);
        }
        out
    }

    /// Queues `ChooseParty` with the NPC ids `members`. Returns the
    /// command's id. The core validates it (HUD: last result).
    #[func]
    fn choose_party(&mut self, members: PackedInt32Array) -> i64 {
        self.stepper.as_mut().map_or(-1, |s| {
            saturating_i64(s.choose_party(members.as_slice().to_vec()).0)
        })
    }

    /// Queues `CancelPartySelection`. Returns the command's id. The core
    /// refuses it while an NPC is forced.
    #[func]
    fn cancel_party_selection(&mut self) -> i64 {
        self.stepper
            .as_mut()
            .map_or(-1, |s| saturating_i64(s.cancel_party_selection().0))
    }

    /// Schedules `ChooseParty` with the NPC ids `members` at core tick `tick`
    /// (verification scripts; same meaning as `cotoroid-cli module run
    /// --party-select TICK:SLOTS`). Ids continue in call order, after the
    /// set-leaders and before the replies. Returns the command's id, or -1.
    #[func]
    fn schedule_choose_party(&mut self, tick: i64, members: PackedInt32Array) -> i64 {
        let (Some(stepper), Ok(tick)) = (self.stepper.as_mut(), u64::try_from(tick)) else {
            return -1;
        };
        saturating_i64(
            stepper
                .schedule_choose_party(tick, members.as_slice().to_vec())
                .0,
        )
    }

    /// Whether the scene holds the clock while the screen is open (see
    /// `set_hold_clock_for_screens`).
    #[func]
    fn hold_clock_for_screens(&self) -> bool {
        self.stepper
            .as_ref()
            .is_some_and(Stepper::hold_clock_for_screens)
    }

    /// Opt in to holding the clock while the party selection screen is open
    /// (ADR-0013 decision 6): the core is then driven with `apply`, not
    /// `step`, so no time passes until the panel answers. Off by default; a
    /// headless run has nobody to answer and must not pause. A stepper made
    /// by a later `load_module*` starts with it off.
    #[func]
    fn set_hold_clock_for_screens(&mut self, hold: bool) {
        if let Some(s) = self.stepper.as_mut() {
            s.set_hold_clock_for_screens(hold);
        }
    }
}
