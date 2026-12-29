// SPDX-License-Identifier: GPL-3.0-or-later
//! Where each step is played. The areas were chosen with `--survey`; which door, box or enemy it is follows from the area.

/// The player's strength and other abilities in a step. Whoever fights is weak, so that the enemy lasts, and whoever breaks a
/// lock is strong.
pub fn abilities(step: &str) -> &'static str {
    if step == "door" {
        "40,14,18,14,18,14"
    } else {
        "8,14,18,14,18,14"
    }
}

/// The areas of one game.
#[derive(Debug, Clone, Copy)]
pub struct Plan {
    pub door: &'static str,
    pub container: &'static str,
    pub talk: &'static str,
    /// The tag of someone there who asks something.
    pub talker: &'static str,
    pub fight: &'static str,
    /// The tag of an enemy there who does not run away, or nothing for anyone.
    pub enemy: &'static str,
    pub mine: &'static str,
    /// What is thrown.
    pub grenade: &'static str,
    /// The rows of the powers that the player knows.
    pub powers: &'static [&'static str],
}

/// `Stun` and `Wound` in `spells.2da`, for the living.
const STUN_AND_WOUND: &[&str] = &["46", "50"];
/// `Stun Droid` and `Shock`, for a droid.
const STUN_DROID_AND_SHOCK: &[&str] = &["47", "43"];

const K1: Plan = Plan {
    door: "tar_m09aa",
    container: "danm13",
    talk: "danm14aa",
    talker: "dan14_adum",
    fight: "danm14aa",
    enemy: "",
    mine: "kas_m24aa",
    grenade: "g_w_fraggren01",
    powers: STUN_AND_WOUND,
};

const K2: Plan = Plan {
    door: "302nar",
    container: "232tel",
    talk: "203tel",
    talker: "203_Moza",
    fight: "232tel",
    enemy: "g_drdtelmil2",
    mine: "231tel",
    grenade: "g_w_fraggren01",
    powers: STUN_DROID_AND_SHOCK,
};

/// What is played for a profile, if it is known.
pub fn of(profile: &str) -> Option<Plan> {
    match profile.split_once('-')?.0 {
        "k1" => Some(K1),
        "k2" => Some(K2),
        _ => None,
    }
}

impl Plan {
    /// The area of a step.
    pub fn area(&self, step: &str) -> &'static str {
        match step {
            "door" => self.door,
            "talk" => self.talk,
            "fight" => self.fight,
            "mine" => self.mine,
            _ => self.container,
        }
    }
}
