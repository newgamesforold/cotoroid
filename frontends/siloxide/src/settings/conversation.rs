// SPDX-License-Identifier: GPL-3.0-or-later
//! How conversations are shown.

use siloxide::settings::{Setting, SettingsList};

/// Add these settings to the list.
pub fn add(list: SettingsList) -> SettingsList {
    list.section("dialogue", "Conversations")
        .add(Setting::choice(
            "dialogue.text_scale",
            "Conversation text size",
            &[
                ("0.85", "Small"),
                ("1", "Normal"),
                ("1.15", "Large"),
                ("1.3", "Larger"),
                ("1.5", "Largest"),
            ],
            "1",
        ))
        .add(Setting::choice(
            "dialogue.panel_opacity",
            "Conversation panel background",
            &[
                ("0.6", "Light"),
                ("0.75", "Medium"),
                ("0.86", "Solid"),
                ("1", "Opaque"),
            ],
            "0.86",
        ))
        .add(Setting::choice(
            "dialogue.input_lock",
            "Reply safety delay",
            &[
                ("0", "None"),
                ("0.2", "Short"),
                ("0.35", "Normal"),
                ("0.6", "Long"),
            ],
            "0.35",
        ))
        .add(Setting::choice(
            "dialogue.lip_sync",
            "Lip sync",
            &[("enhanced", "Enhanced"), ("original", "Original")],
            "enhanced",
        ))
        .add(Setting::switch(
            "dialogue.typewriter",
            "Terminal text types out",
            true,
        ))
}
