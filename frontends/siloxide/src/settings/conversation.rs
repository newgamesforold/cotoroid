// SPDX-License-Identifier: GPL-3.0-or-later
//! How conversations are shown.

use siloxide::settings::{Setting, SettingsList};

/// Add these settings to the list.
pub fn add(list: SettingsList) -> SettingsList {
    list.section("dialogue", "Conversations")
        .add(
            Setting::choice(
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
            )
            .help("The size of the lines and replies in a conversation and on a computer terminal."),
        )
        .add(
            Setting::choice(
                "dialogue.panel_opacity",
                "Conversation panel background",
                &[
                    ("0.6", "Light"),
                    ("0.75", "Medium"),
                    ("0.86", "Solid"),
                    ("1", "Opaque"),
                ],
                "0.86",
            )
            .help(
                "How solid the panel behind conversation text is. More solid is easier to read over a bright scene.",
            ),
        )
        .add(
            Setting::choice(
                "dialogue.input_lock",
                "Reply safety delay",
                &[
                    ("0", "None"),
                    ("0.2", "Short"),
                    ("0.35", "Normal"),
                    ("0.6", "Long"),
                ],
                "0.35",
            )
            .help(
                "Replies ignore clicks and keys for a moment after they appear, so a press meant to skip a line cannot pick a \
                 reply by accident.",
            ),
        )
        .add(
            Setting::choice(
                "dialogue.lip_sync",
                "Lip sync",
                &[("enhanced", "Enhanced"), ("original", "Original")],
                "enhanced",
            )
            .help(
                "Enhanced: jaw, lips and tongue follow the words of the voice you hear. Alien speech, and speech that is not \
                 English, uses the game's own mouth shapes. Original: mouths move as in the original game. Takes effect from \
                 the next line.",
            ),
        )
        .add(
            Setting::switch("dialogue.typewriter", "Terminal text types out", true).help(
                "On: a computer terminal's text appears as if typed (any key or click shows it all). Off: at once.",
            ),
        )
}
