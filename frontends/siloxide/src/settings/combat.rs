// SPDX-License-Identifier: GPL-3.0-or-later
//! What helps in a fight.

use siloxide::settings::{Setting, SettingsList};

/// The switches: the name, the title, whether it is on, and what it does.
const SWITCHES: [(&str, &str, bool, &str); 10] = [
    (
        "combat.pause_sighted",
        "Pause when an enemy is sighted",
        true,
        "Pauses once as an encounter starts, so shields, stims and weapons can be set before the first blow. Not for each \
         further enemy. Held until a conversation or cutscene ends.",
    ),
    (
        "combat.pause_order_failed",
        "Pause when an order fails",
        false,
        "A queued feat, power or throw that cannot be carried out (no Force points, target gone).",
    ),
    (
        "combat.pause_member_low",
        "Pause when a party member is low",
        false,
        "When a member's health falls below a quarter.",
    ),
    (
        "combat.pause_target_dead",
        "Pause when the target dies",
        false,
        "",
    ),
    (
        "combat.pause_queue_empty",
        "Pause when nothing is queued",
        false,
        "When the leader has no attack and no orders left in a fight.",
    ),
    ("combat.pause_every_round", "Pause every round", false, ""),
    (
        "combat.pause_wheel",
        "Pause when a wheel opens",
        true,
        "The Force wheel (hold the left trigger and push the right stick) holds the clock while it is open and puts it back \
         as it was when it closes.",
    ),
    (
        "combat.show_odds",
        "Show hit chance and damage",
        true,
        "The target panel gives the chance to hit and the damage range; the reasons show while the breakdown key is held.",
    ),
    (
        "combat.hints",
        "Combat hints",
        true,
        "While you aim, the target panel warns when the attack would be wasted on the target (a shield that absorbs blaster \
         bolts, an immunity, a power it resists) and names something you carry that would do better. A party member attacking \
         to no effect gets the same warning above the queue.",
    ),
    (
        "combat.auto_next",
        "Attack the nearest enemy when the target dies",
        true,
        "On sends an ordinary attack on the nearest enemy already in the fight that you can see; one that has not joined in \
         is left alone. Off: the character waits for you.",
    ),
];

/// Add these settings to the list.
pub fn add(list: SettingsList) -> SettingsList {
    let switches = SWITCHES.iter().map(|(name, title, is_on, help)| {
        let switch = Setting::switch(name, title, *is_on);
        if help.is_empty() {
            switch
        } else {
            switch.help(help)
        }
    });
    let list = switches.fold(list.section("combat", "Combat"), SettingsList::add);
    list.add(
        Setting::choice(
            "combat.item_mode",
            "Friendly items in combat",
            &[
                ("free", "One free per round"),
                ("action", "Takes an action"),
            ],
            "free",
        )
        .help(
            "Medpacs, stims and the like used in a fight. One free per round: at once, one for each character each round, and \
             nothing queued is touched. Takes an action: the item joins the queue as an order, like a grenade, and uses up a \
             round. Outside a fight an item is always used at once.",
        ),
    )
}
