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

/// For a game that began in the middle of the story. Its party may have been where the others are, and has opened, killed and
/// disarmed all there is. No party has been in all of these.
const K1_LATER: [Plan; 2] = [
    Plan {
        door: "unk_m44aa",
        container: "unk_m44aa",
        talk: "korr_m36aa",
        talker: "kor36_dakvesser",
        fight: "korr_m38aa",
        mine: "korr_m39aa",
        ..K1
    },
    Plan {
        door: "tar_m10aa",
        container: "tar_m10aa",
        talk: "unk_m44aa",
        talker: "unk44_brokdr001",
        fight: "unk_m44aa",
        mine: "tar_m10aa",
        ..K1
    },
];

const K2_LATER: [Plan; 2] = [
    Plan {
        door: "852nih",
        container: "711kor",
        talk: "503ond",
        talker: "kiph",
        fight: "506ond",
        enemy: "",
        mine: "506ond",
        ..K2
    },
    Plan {
        door: "506ond",
        container: "305nar",
        talk: "304nar",
        talker: "DevThug",
        fight: "852nih",
        enemy: "",
        mine: "711kor",
        ..K2
    },
];

/// Where else a step can be played in a later game, if the usual area has nothing left for it.
pub fn later(profile: &str) -> &'static [Plan] {
    match profile.split_once('-') {
        Some(("k1", _)) => &K1_LATER,
        Some(("k2", _)) => &K2_LATER,
        _ => &[],
    }
}

/// Where the pages are opened, and with what.
#[derive(Debug, Clone, Copy)]
pub struct Places {
    /// An area without enemies near the beginning.
    pub quiet: &'static str,
    /// One with enemies.
    pub fight: &'static str,
    /// One in which everything of [`Places::things`] can be had but the card. An area knows only the things that its scripts and people
    /// name.
    pub market: &'static str,
    /// The same for the thing with places for parts, and a part.
    pub smith: &'static str,
    /// One with a shop, and a script there that opens it.
    pub shop: (&'static str, &'static str),
    /// One where there are people to join.
    pub camp: &'static str,
    /// Who can come along: their places in the party and their templates.
    pub friends: &'static [(i32, &'static str)],
    /// The ship, and the workbench there by its tag.
    pub ship: &'static str,
    pub bench: &'static str,
    /// The answer that opens it, if it asks something first.
    pub answer: usize,
    /// Where one is asked who comes along, and the script that asks. In the camp it is one that brings back the first of the friends, who was away.
    pub crew: (&'static str, &'static str),
    /// An area with a script that lets one travel, then the ship with the map of the galaxy, by its tag. Without a ship the script opens
    /// the map itself.
    pub planets: (&'static str, &'static str),
    pub map: (&'static str, &'static str),
    /// Something for the right hand, something with places for parts, a part for it, a mine, and a belt for stealth.
    pub weapon: &'static str,
    pub host: &'static str,
    pub part: &'static str,
    pub trap: &'static str,
    pub belt: &'static str,
    pub race: &'static str,
    pub turret: &'static str,
    /// An area, and a script there that begins a match of Pazaak.
    pub pazaak: (&'static str, &'static str),
    /// There is a page for the parts of a swoop bike.
    pub has_bike: bool,
    /// Areas with a way out on foot, one of which is walked. The later ones are for when there is none in the first.
    pub ways: [&'static str; 3],
}

const K1_PLACES: Places = Places {
    quiet: "danm13",
    fight: "danm14aa",
    market: "tar_m04aa",
    smith: "danm14ae",
    shop: ("danm13", "k_pdan_generals"),
    camp: "danm13",
    friends: &[(0, "p_bastilla"), (2, "p_carth")],
    ship: "ebo_m12aa",
    bench: "RepairTable1",
    answer: 1,
    crew: ("danm13", "k_pdan_addbast"),
    planets: ("danm13", "k_pdan_vandar03"),
    map: ("ebo_m12aa", "GalaxyMap"),
    weapon: "g_w_vbroswrd01",
    host: "g_w_lghtsbr01",
    part: "g_w_sbrcrstl01",
    trap: "g_i_trapkit001",
    belt: "g_i_belt010",
    race: "tar_m03mg",
    turret: "m12ab",
    pazaak: ("danm13", "k_pdan_sol07"),
    has_bike: false,
    ways: ["danm14aa", "danm13", "tar_m02aa"],
};

const K2_PLACES: Places = Places {
    quiet: "203tel",
    fight: "232tel",
    market: "003ebo",
    smith: "003ebo",
    shop: ("602dan", "a_adum_store"),
    camp: "203tel",
    friends: &[(0, "p_atton"), (6, "p_kreia")],
    ship: "003ebo",
    bench: "Workbench",
    answer: 2,
    crew: ("301nar", "a_start_party"),
    planets: ("003ebo", "a_galaxymap"),
    map: ("", ""),
    weapon: "w_melee_02",
    host: "w_blaste_08",
    part: "u_r_targ_01",
    trap: "g_i_trapkit001",
    belt: "a_belt_03",
    race: "211tel",
    turret: "107per",
    pazaak: ("601dan", "a_pato_pazaak"),
    has_bike: true,
    ways: ["303nar", "602dan", "601dan"],
};

/// What is played on the pages for a profile, if it is known.
pub fn places(profile: &str) -> Option<Places> {
    match profile.split_once('-')?.0 {
        "k1" => Some(K1_PLACES),
        "k2" => Some(K2_PLACES),
        _ => None,
    }
}

/// Where the opening of a game leads. The party has to be sent somewhere, and it ends when the first area is left, wherever that leads.
pub fn towards(profile: &str) -> Option<&'static str> {
    match profile.split_once('-')?.0 {
        "k1" => Some("end_m01ab"),
        "k2" => Some("103per"),
        _ => None,
    }
}

impl Places {
    /// All things that the steps give the leader.
    pub fn things(&self) -> [&'static str; 7] {
        [
            self.weapon,
            self.host,
            self.part,
            self.trap,
            self.belt,
            MEDPAC,
            CARD,
        ]
    }
}

/// Different things for a pack that is longer than the page. The areas in [`Places::market`] know them in both games.
pub const MORE: [&str; 16] = [
    "g_i_adrnaline001",
    "g_i_adrnaline002",
    "g_i_adrnaline003",
    "g_i_cmbtshot001",
    "g_i_medeqpmnt02",
    "g_i_medeqpmnt03",
    "g_i_medeqpmnt04",
    "g_i_progspike01",
    "g_i_parts01",
    "g_i_drdrepeqp001",
    "g_w_stungren01",
    "g_w_cryobgren001",
    "g_w_poisngren01",
    "g_w_adhsvgren001",
    "g_w_sonicgren01",
    "g_w_iongren01",
];

/// What heals, and a card for Pazaak, in both games.
pub const MEDPAC: &str = "g_i_medeqpmnt01";
pub const CARD: &str = "g_i_pazcard_001";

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
