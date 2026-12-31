// SPDX-License-Identifier: GPL-3.0-or-later
//! Two people in a hall, for effects to be shown on, and pictures of it.

// Each file of tests uses some of it.
#![allow(dead_code)]

mod content;

pub use content::content;

use std::path::PathBuf;

use cotoroid_protocol::{CoreEvent, EntityId, PresentationChange, Tick};
use cotoroid_siloxide::area::cast::Cast;
use cotoroid_siloxide::area::tiers::{Level, Tiers};
use cotoroid_siloxide::fx::Effects;
use cotoroid_siloxide::play::Play;
use siloxide::prelude::*;
use siloxide::testing::Robot;

use crate::common::Content;

/// Where the pictures go that someone wants to look at.
const PICTURES: &str = "COTOROID_FX_PICTURES";

/// The visual effects of the content. Their places are their numbers.
pub const EFFECTS: [&str; 18] = [
    "VFX_FNF_GRENADE_FRAGMENTATION",
    "VFX_FNF_GRENADE_THERMAL",
    "VFX_FNF_GRENADE_PLASMA",
    "VFX_FNF_GRENADE_CRYOBAN",
    "VFX_FNF_GRENADE_ION",
    "VFX_FNF_GRENADE_STUN",
    "VFX_FNF_GRENADE_SONIC",
    "VFX_FNF_GRENADE_POISON",
    "VFX_FNF_GRENADE_ADHESIVE",
    "VFX_BEAM_FLAME_SPRAY",
    "VFX_BEAM_COLD_RAY",
    "VFX_BEAM_ION_RAY_01",
    "VFX_BEAM_STUN_RAY",
    "VFX_BEAM_DRAIN_LIFE",
    "VFX_BEAM_LIGHTNING_DARK_L",
    "VFX_DUR_KNIGHTS_SPEED",
    "VFX_IMP_THING",
    "VFX_DUR_SHELL",
];

/// The powers of the content and their sides. Their places are their numbers.
pub const POWERS: [(&str, &str); 42] = [
    ("FORCE_PUSH", "-"),
    ("FORCE_WAVE", "-"),
    ("FORCE_WHIRLWIND", "-"),
    ("WOUND", "E"),
    ("CHOKE", "E"),
    ("KILL", "E"),
    ("SLOW", "E"),
    ("AFFLICTION", "E"),
    ("PLAGUE", "E"),
    ("DRAIN_LIFE", "E"),
    ("DEATH_FIELD", "E"),
    ("FEAR", "E"),
    ("HORROR", "E"),
    ("INSANITY", "E"),
    ("DROID_STUN", "-"),
    ("DROID_DISABLE", "-"),
    ("DROID_DESTROY", "-"),
    ("STUN", "G"),
    ("STASIS", "G"),
    ("MASS_STASIS", "G"),
    ("HEAL", "G"),
    ("CURE", "G"),
    ("AFFECT_MIND", "G"),
    ("DOMINATE", "G"),
    ("RESIST_COLD_HEAT_ENERGY", "-"),
    ("RESIST_POISON_DISEASE_SONIC", "-"),
    ("RESIST_FORCE", "-"),
    ("FORCE_IMMUNITY", "-"),
    ("SPEED_BURST", "-"),
    ("KNIGHT_SPEED", "-"),
    ("SPEED_MASTERY", "-"),
    ("FORCE_MIND", "G"),
    ("KNIGHT_MIND", "G"),
    ("MIND_MASTERY", "G"),
    ("SUPRESS_FORCE", "-"),
    ("FORCE_BREACH", "-"),
    ("SHOCK", "E"),
    ("LIGHTNING", "E"),
    ("FORCE_STORM", "E"),
    ("LIGHT_SABER_THROW", "-"),
    ("FORCE_SHIELD", "G"),
    ("FORCE_ARMOR", "G"),
];

/// The number of a power of the content.
pub fn power(name: &str) -> i32 {
    let place = POWERS.iter().position(|own| own.0 == name);
    place.expect("a power") as i32
}

/// The number of an effect of the content.
pub fn effect(name: &str) -> i32 {
    let place = EFFECTS.iter().position(|own| own.contains(name));
    place.expect("an effect") as i32
}

pub struct Stage {
    pub robot: Robot,
    /// The files are needed while the game goes on.
    _content: Content,
}

impl Stage {
    pub fn new() -> Result<Self, BoxError> {
        let content = content::content()?;
        Self::with(content)
    }

    pub fn with(content: Content) -> Result<Self, BoxError> {
        Self::seen(content, Level::Full)
    }

    /// For a player who wants to see so much.
    pub fn at(level: Level) -> Result<Self, BoxError> {
        Self::seen(content::content()?, level)
    }

    /// Other content, for a player who wants to see so much.
    pub fn with_at(content: Content, level: Level) -> Result<Self, BoxError> {
        Self::seen(content, level)
    }

    fn seen(mut content: Content, level: Level) -> Result<Self, BoxError> {
        let is_seen = std::env::var_os(PICTURES).is_some();
        content.size = if is_seen {
            Vec2::new(480.0, 270.0)
        } else {
            Vec2::new(160.0, 90.0)
        };
        let mut robot = content.robot_after(|tree| {
            tree.insert_resource(Tiers {
                level,
                ..Tiers::default()
            });
        })?;
        robot.game().delta = 1.0 / 30.0;
        robot.wait(0.3)?;
        Ok(Self {
            robot,
            _content: content,
        })
    }

    pub fn play(&mut self) -> &Play {
        self.robot.tree().resource::<Play>().expect("a game")
    }

    pub fn play_mut(&mut self) -> &mut Play {
        self.robot.tree().resource_mut::<Play>().expect("a game")
    }

    pub fn tick(&mut self) -> u64 {
        self.play().stepper.tick().0
    }

    /// Someone in the scene, by the index of the stepper.
    pub fn id(&mut self, index: usize) -> EntityId {
        self.play().stepper.entity_id(index).expect("someone")
    }

    /// Two people who have bodies: the player and someone else.
    pub fn pair(&mut self) -> [usize; 2] {
        let player = self.play().stepper.player_index().expect("a player");
        let cast = self.robot.tree().resource::<Cast>().expect("a cast");
        let other = cast
            .members
            .iter()
            .enumerate()
            .position(|(index, member)| index != player && member.body.is_some())
            .expect("someone else with a body");
        [player, other]
    }

    /// Tell of something that the core shows.
    pub fn present(&mut self, change: PresentationChange) {
        self.show(|tick| CoreEvent::Presentation { tick, change });
    }

    /// Show something as if the core had said it now.
    pub fn show(&mut self, event: impl FnOnce(Tick) -> CoreEvent) {
        let now = Tick(self.tick());
        self.effects_mut().show(event(now));
    }

    pub fn effects(&mut self) -> &Effects {
        self.robot.tree().resource::<Effects>().expect("effects")
    }

    pub fn effects_mut(&mut self) -> &mut Effects {
        self.robot
            .tree()
            .resource_mut::<Effects>()
            .expect("effects")
    }

    /// Save what is seen now, if someone wants to look at it.
    pub fn picture(&mut self, name: &str) -> Result<(), BoxError> {
        if let Some(folder) = std::env::var_os(PICTURES) {
            let file = PathBuf::from(folder).join(format!("{name}.png"));
            self.robot.save_picture(file)?;
        }
        Ok(())
    }
}
