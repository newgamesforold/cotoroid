// SPDX-License-Identifier: GPL-3.0-or-later

//! The lookups behind the script cues the scene draws (effects-gaps audit
//! package A, ADR-0029 amendment 6): a row of a 2DA (the rumble and video
//! effect tables), the talk-table text of a string reference (barks), the
//! tutorial window a script names, and the text of a message box and of a
//! datapad (ADR-0029 amendment 28). Presentation only: the core timed nothing
//! here and nothing reaches it.

use cotoroid_formats::twoda::TwoDa;
use godot::prelude::*;

use super::CotoroidWorld;
use crate::cues::{row_cells, tutorial_row, tutorial_strrefs};

impl CotoroidWorld {
    /// The 2DA `name` through the resource stack, `None` when there is no
    /// stack or no such table.
    fn cue_table(&self, name: &str) -> Option<TwoDa> {
        let bytes = self
            .audio_resources
            .as_ref()?
            .read(name, cotoroid_resources::ResourceType::TwoDa)
            .ok()??;
        TwoDa::parse(&bytes).ok()
    }
}

/// A popup's `{ok, title, pages, icon}`: one page, or none and not `ok`.
fn popup(title: &str, text: Option<&str>) -> VarDictionary {
    let mut pages = PackedStringArray::new();
    if let Some(text) = text {
        pages.push(&GString::from(text));
    }
    let mut out = VarDictionary::new();
    out.set("ok", text.is_some());
    out.set("title", &GString::from(title).to_variant());
    out.set("pages", &pages.to_variant());
    out.set("icon", &GString::new().to_variant());
    out
}

#[godot_api(secondary)]
impl CotoroidWorld {
    /// Row `row` of the 2DA `table` as a dictionary of lowercase column name to
    /// text; a `****` cell is left out. Empty when the table or the row is
    /// missing (the caller counts and says so).
    #[func]
    fn table_row(&self, table: GString, row: i64) -> VarDictionary {
        let mut out = VarDictionary::new();
        let (Some(t), Ok(row)) = (self.cue_table(&table.to_string()), usize::try_from(row)) else {
            return out;
        };
        for (name, text) in row_cells(&t, row) {
            out.set(
                &GString::from(name.as_str()).to_variant(),
                &GString::from(text.as_str()).to_variant(),
            );
        }
        out
    }

    /// The voice-over of string reference `strref` as `{resref, seconds}`: the talk table's sound
    /// resref (lowercase) and the length of that WAV from its header. `resref` is empty when the
    /// string has no sound; `seconds` is 0.0 when the WAV is missing or unreadable (barks).
    #[func]
    fn bark_voice(&self, strref: i64) -> VarDictionary {
        let mut out = VarDictionary::new();
        let resref = u32::try_from(strref)
            .ok()
            .and_then(|s| self.stepper.as_ref()?.world.talk_table()?.sound_resref(s))
            .unwrap_or_default();
        let seconds = if resref.is_empty() {
            0.0
        } else {
            self.audio_resources
                .as_ref()
                .and_then(|r| {
                    r.read(&resref, cotoroid_resources::ResourceType::Wav)
                        .ok()
                        .flatten()
                })
                .map_or(0.0, |bytes| crate::cues::wav_seconds(&bytes))
        };
        out.set("resref", &GString::from(resref.as_str()));
        out.set("seconds", seconds);
        out
    }

    /// The talk-table text of string reference `strref`, trimmed; empty when
    /// the table has none.
    #[func]
    fn strref_text(&self, strref: i64) -> GString {
        u32::try_from(strref)
            .ok()
            .and_then(|s| self.stepper.as_ref()?.talk_text(s))
            .map_or_else(GString::new, |t| GString::from(t.as_str()))
    }

    /// The tutorial window `window` (a `ShowTutorialWindow` argument) as
    /// `{ok, row, pages, icon}`: `pages` are the talk-table texts of the row's
    /// messages in order, the player's name filled in; key placeholders are
    /// the frontend's (`keymap.gd` `fill_keys`), which knows the bindings.
    /// `ok` is false when `tutorial.2da` is missing, the
    /// window names no row, or the row has no text.
    #[func]
    fn tutorial_window(&self, window: i64) -> VarDictionary {
        let mut out = VarDictionary::new();
        out.set("ok", false);
        let (Some(t), Some(resources)) =
            (self.cue_table("tutorial"), self.audio_resources.as_ref())
        else {
            return out;
        };
        let game = resources.manager.game().traits().tutorial;
        let Some(row) = i32::try_from(window)
            .ok()
            .and_then(|w| tutorial_row(&t, w, &game))
        else {
            return out;
        };
        let mut pages = PackedStringArray::new();
        for strref in tutorial_strrefs(&t, row, &game) {
            if let Some(text) = self.stepper.as_ref().and_then(|s| s.named_text(strref)) {
                pages.push(&GString::from(text.as_str()));
            }
        }
        let icon = row_cells(&t, row)
            .into_iter()
            .find(|(name, _)| name == "icon")
            .map(|(_, v)| v)
            .unwrap_or_default();
        out.set("ok", !pages.is_empty());
        out.set("row", row as i64);
        out.set("pages", &pages.to_variant());
        out.set("icon", &GString::from(icon.as_str()).to_variant());
        out
    }

    /// The message box a script shows (`DisplayMessageBox`) as `{ok, title,
    /// pages, icon}`: the text of `strref` with the player's name filled in,
    /// and the path of the picture `icon` names, empty when there is none.
    /// It has no title. `ok` is false when the talk table has no such text.
    #[func]
    fn message_box(&self, strref: i64, icon: GString) -> VarDictionary {
        let text = u32::try_from(strref)
            .ok()
            .and_then(|r| self.stepper.as_ref()?.named_text(r));
        let mut out = popup("", text.as_deref());
        out.set("icon", &self.gui_icon(icon).to_variant());
        out
    }

    /// The datapad a script shows (`DisplayDatapad`) as `{ok, title, pages,
    /// icon}`: the item's name and its description, from the references of the
    /// event, else from the item itself (a text its template carries has no
    /// reference). `ok` is false when it has no description.
    #[func]
    fn datapad(&self, item: i64, name_ref: i64, description_ref: i64) -> VarDictionary {
        let Some(stepper) = self.stepper.as_ref() else {
            return popup("", None);
        };
        let (name, description) = stepper.datapad_text(
            u32::try_from(item).ok().map(cotoroid_protocol::ItemId),
            u32::try_from(name_ref).ok(),
            u32::try_from(description_ref).ok(),
        );
        popup(&name.unwrap_or_default(), description.as_deref())
    }

    /// The video effect a script enabled (`EnableVideoEffect`), -1 for none.
    #[func]
    fn script_video_effect(&self) -> i64 {
        self.stepper
            .as_ref()
            .and_then(|s| s.snapshot().presentation.video_effect)
            .map_or(-1, i64::from)
    }

    /// The video effect of the conversation entry in force (`CamVidEffect`),
    /// -1 for none, for an entry without one and once the conversation ended.
    #[func]
    fn content_video_effect(&self) -> i64 {
        self.stepper
            .as_ref()
            .and_then(|s| s.camera_shot()?.shot.video_effect)
            .map_or(-1, i64::from)
    }
}
