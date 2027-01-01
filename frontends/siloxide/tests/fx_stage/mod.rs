// SPDX-License-Identifier: GPL-3.0-or-later
//! Two people in a hall, for effects to be shown on, and pictures of it.

// Each file of tests uses some of it.
#![allow(dead_code)]

pub mod content;

pub use content::content;

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use cotoroid_nsc::IncludeResolver;
use cotoroid_protocol::{CoreEvent, EntityId, PresentationChange, Tick};
use cotoroid_resources::ResourceType;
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
pub const EFFECTS: [&str; 20] = [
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
    "VFX_DUR_HOLD",
    "VFX_IMP_CURE",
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

/// The list of what scripts can call, and what they include.
struct Sources<'a>(&'a Play);

impl IncludeResolver for Sources<'_> {
    fn resolve(&self, name: &str) -> Option<Vec<u8>> {
        self.0.audio.read(name, ResourceType::Nss).ok().flatten()
    }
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

    /// Forget what is shown of lasting things, so that it is shown as after a load.
    pub fn show_anew(&mut self) {
        let effects = self.effects_mut();
        effects.visuals.forget();
        effects.powers.forget();
    }

    /// Run a line of NWScript as someone, so that the core really has the effects of it.
    pub fn script(&mut self, by: usize, code: &str) -> Result<(), BoxError> {
        static SCRIPTS: AtomicUsize = AtomicUsize::new(0);
        let play = self.play_mut();
        let sources = Sources(play);
        let words = IncludeResolver::resolve(&sources, "nwscript").ok_or("no nwscript")?;
        let words = cotoroid_ncs::nss::parse(&words)?;
        let source = format!("void main() {{ {code} }}\n");
        let name = format!("stage{:06}", SCRIPTS.fetch_add(1, Ordering::Relaxed));
        let options = cotoroid_nsc::Options { name: name.clone() };
        let bytes = cotoroid_nsc::compile(source.as_bytes(), &sources, &words, &options)?;
        let tick = play.stepper.tick().0 + 1;
        if !play.stepper.world.test_add_script(&name, &bytes)
            || !play.stepper.force_script(tick, &name, Some(by))
        {
            return Err("the script does not run".into());
        }
        self.robot.wait(0.2)?;
        Ok(())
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
