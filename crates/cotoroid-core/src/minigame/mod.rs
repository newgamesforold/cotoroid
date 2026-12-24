// SPDX-License-Identifier: GPL-3.0-or-later

//! The minigame stand-in (ADR-0041, `specs/minigame.md`).
//!
//! The game has two minigames that are not built: the swoop race and the
//! Ebon Hawk turret game (modules whose area file carries a `MiniGame`
//! struct; Pazaak is played for real, ADR-0043). Until they are, a **host
//! option**
//! ([`MinigameStandIn`]) ends a minigame module at once with a chosen result
//! by *running the content's own scripts* against a headless, virtual
//! minigame: the module's `MiniGame` struct is read ([`MinigameDecl`]), its
//! followers' `OnCreate` scripts run, and then the player's heartbeat script
//! runs on a virtual clock while the virtual craft moves by the rules of
//! the original game (and the gun banks the area declares hit through the
//! `OnDamage` and `OnDeath` scripts) until the content queues a continuation
//! that starts a module or ends the game: the content's own completion path,
//! which writes its own result globals.
//!
//! The option is like the dialogue skip policy (ADR-0018 amendment 5): a
//! field of the world that is neither saved nor hashed nor in a snapshot.
//! With it left at [`MinigameStandIn::Off`] nothing here runs.
//!
//! Nothing here names a module, script, tag or global of the game.

use std::collections::BTreeMap;
use std::sync::Arc;

use cotoroid_ncs::vm::ObjectId;
use cotoroid_protocol::{CoreEvent, GameEndKind, Tick};

use crate::world::World;

mod decl;
pub mod play;
mod standin;
mod swoop_upgrade;

pub use decl::*;
pub use standin::{FORWARD_SCALE, MAX_SESSION_MS, Pickup, STEP_MS, Session, advance, race_course};
pub use swoop_upgrade::{SWOOP_SLOTS, SwoopEquipped, SwoopRow, SwoopUpgradeTable};
pub(crate) use swoop_upgrade::{SwoopScreenState, is_swoop_command, swoop_refusal_name};

/// How a minigame module is run (ADR-0049 decision 1): a host option, not
/// saved, hashed or in a snapshot.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum MinigameMode {
    /// Nothing is done: a minigame module is entered and stays (the default).
    #[default]
    Off,
    /// The virtual player does as well as the content lets it: it holds
    /// fire through the race, so the content shifts up as soon as the speed
    /// allows, and its gun banks hit every shot until the enemies are
    /// destroyed.
    Win,
    /// The virtual player does as badly as it can without stopping: it
    /// starts the race and never shifts up, and it does not fire while the
    /// enemies' gun banks hit it every shot.
    Lose,
    /// The real game, played tick by tick on integer state (ADR-0049).
    Play,
}

/// The name the option had while it only stood in (ADR-0041).
pub type MinigameStandIn = MinigameMode;

impl MinigameMode {
    /// The CLI word for the option (`win`, `lose`, `off`).
    #[must_use]
    pub fn word(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Win => "win",
            Self::Lose => "lose",
            Self::Play => "play",
        }
    }

    /// The option for a CLI word, or `None`.
    #[must_use]
    pub fn from_word(word: &str) -> Option<Self> {
        match word.trim().to_ascii_lowercase().as_str() {
            "off" | "none" => Some(Self::Off),
            "play" => Some(Self::Play),
            "win" => Some(Self::Win),
            "lose" => Some(Self::Lose),
            _ => None,
        }
    }
}

/// The follower handles scripts hold: the `0x7E` special range with bit 22
/// set and the follower index in the low 22 bits.
const FOLLOWER_FLAG: u32 = 1 << 22;
const FOLLOWER_MASK: u32 = FOLLOWER_FLAG - 1;
const SPECIAL_HIGH: u32 = 0x7E;

/// The VM handle of a follower.
#[must_use]
pub fn encode_follower(index: usize) -> ObjectId {
    let i = u32::try_from(index).unwrap_or(0) & FOLLOWER_MASK;
    ObjectId((SPECIAL_HIGH << 24) | FOLLOWER_FLAG | i)
}

/// The follower index a VM handle names, or `None`.
#[must_use]
pub fn decode_follower(id: ObjectId) -> Option<usize> {
    let raw = id.0;
    if raw >> 24 != SPECIAL_HIGH || raw & FOLLOWER_FLAG == 0 || raw & (1 << 23) != 0 {
        return None;
    }
    Some((raw & FOLLOWER_MASK) as usize)
}

/// Counters of the stand-in (tooling; not hashed, not saved).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MinigameStats {
    /// Sessions run, by outcome label (`ended`, `abandoned`).
    pub sessions: BTreeMap<String, u64>,
    /// Sessions by `module:kind:mode`, in the order they ran.
    pub log: Vec<String>,
    /// Loop steps run in all sessions.
    pub steps: u64,
    /// Virtual milliseconds the sessions ran.
    pub virtual_ms: u64,
    /// Script runs the sessions made.
    pub script_runs: u64,
    /// Calls of the minigame routines, by name.
    pub routine_calls: BTreeMap<String, u64>,
    /// `EndGame` calls, by argument.
    pub end_game: BTreeMap<i32, u64>,
    /// Scripts a declaration names that the module did not load.
    pub scripts_missing: u64,
}

/// The minigame state of a world: what the area declares and the session. A
/// host field, in no snapshot, hash or save. The stand-in option is a player
/// setting (`World::settings`), carried across module changes with the rest.
#[derive(Debug, Clone, Default)]
pub struct MinigameHost {
    /// What the loaded area declares.
    pub decl: Option<Arc<MinigameDecl>>,
    /// Whether the session still has to run for this entry into the module.
    pub armed: bool,
    /// What the loaded module's tracks, boxes and layout gave (ADR-0049).
    pub assets: Option<Arc<play::assets::PlayAssets>>,
    /// The running stand-in session.
    pub session: Option<Session>,
    /// The running real session (ADR-0049).
    pub play: Option<Box<play::PlaySession>>,
    /// `swoopupgrade.2da`: content, read again on a load.
    pub swoop_upgrades: Option<Arc<SwoopUpgradeTable>>,
    /// The counters.
    pub stats: MinigameStats,
}
impl World {
    /// Sets the stand-in option (a host option; ADR-0041).
    pub fn set_minigame_stand_in(&mut self, option: MinigameStandIn) {
        self.settings.minigame_stand_in = option;
    }

    /// The stand-in option.
    #[must_use]
    pub fn minigame_stand_in(&self) -> MinigameStandIn {
        self.settings.minigame_stand_in
    }

    /// The tick a script ended the game at (`EndGame`), or `None` while it
    /// goes on (ADR-0041 amendment 1).
    #[must_use]
    pub fn game_ended(&self) -> Option<Tick> {
        self.game_ended.map(|(tick, _)| tick)
    }

    /// Which end the game came to, once it has (ADR-0050): the campaign's end
    /// when a script had started the credit sequence before `EndGame`, or
    /// asked for no end-game screen in a game whose credits are a film
    /// (amendment 1), a loss otherwise. `None` while the game goes on.
    #[must_use]
    pub fn game_end_kind(&self) -> Option<GameEndKind> {
        self.game_ended.map(|(_, kind)| kind)
    }

    /// The tick a script started the credit sequence at (`StartCreditSequence`,
    /// ADR-0050), or `None` before.
    #[must_use]
    pub fn credits_started(&self) -> Option<Tick> {
        self.credits_started
    }

    /// Notes that a script started the credit sequence: the first call keeps
    /// the tick (ADR-0050). No sequence runs in the core; the frontend rolls
    /// the credits when the game ends.
    pub(crate) fn start_credit_sequence(&mut self) {
        if self.credits_started.is_none() {
            self.credits_started = Some(self.tick());
        }
    }

    /// Ends the game (`EndGame`): the first call keeps the tick and sends
    /// [`CoreEvent::GameEnded`] with its kind (ADR-0050); later calls change
    /// nothing.
    pub(crate) fn end_game(&mut self, show_gui: bool) {
        if self.game_ended.is_some() {
            return;
        }
        let tick = self.tick();
        let film = self.game().traits().credits_are_a_film && !show_gui;
        let kind = if self.credits_started.is_some() || film {
            GameEndKind::Credits
        } else {
            GameEndKind::Over
        };
        self.game_ended = Some((tick, kind));
        self.out.push(CoreEvent::GameEnded {
            tick,
            show_gui,
            kind,
        });
    }

    /// What the loaded area declares as a minigame, if anything.
    #[must_use]
    pub fn minigame_decl(&self) -> Option<&Arc<MinigameDecl>> {
        self.minigame.decl.as_ref()
    }

    /// The counters of the stand-in.
    #[must_use]
    pub fn minigame_stats(&self) -> &MinigameStats {
        &self.minigame.stats
    }

    /// Installs the declaration at module load and arms the session.
    pub(crate) fn set_minigame_decl(&mut self, decl: Option<MinigameDecl>) {
        self.minigame.armed = decl.is_some();
        self.minigame.decl = decl.map(Arc::new);
    }

    /// Installs the assets read with the declaration.
    pub(crate) fn set_minigame_assets(&mut self, assets: Option<play::assets::PlayAssets>) {
        self.minigame.assets = assets.map(Arc::new);
    }

    /// Puts a declaration and its assets back on a world restored from a
    /// save, without arming (ADR-0049 decision 8): an entry into a kept
    /// module arms it.
    pub(crate) fn restore_minigame(
        &mut self,
        content: Option<(MinigameDecl, play::assets::PlayAssets)>,
    ) {
        match content {
            Some((decl, assets)) => {
                self.minigame.decl = Some(Arc::new(decl));
                self.minigame.assets = Some(Arc::new(assets));
            }
            None => {
                self.minigame.decl = None;
                self.minigame.assets = None;
            }
        }
    }

    /// The assets of the loaded module's minigame.
    #[must_use]
    pub fn minigame_assets(&self) -> Option<&Arc<play::assets::PlayAssets>> {
        self.minigame.assets.as_ref()
    }

    /// Arms the session again on an entry into a kept module.
    pub(crate) fn arm_minigame(&mut self) {
        self.minigame.armed = self.minigame.decl.is_some();
    }
}

/// Reads the declaration of an area and the assets its real game needs
/// (ADR-0049 decision 2); `None` when the area declares no minigame.
pub(crate) fn read_minigame(
    are: &cotoroid_formats::gff::Struct,
    lyt: &cotoroid_formats::lyt::Lyt,
    read: &mut dyn FnMut(&str, play::assets::ModelFile) -> Option<Vec<u8>>,
) -> Option<(MinigameDecl, play::assets::PlayAssets)> {
    let decl = parse(are)?;
    let assets = play::assets::load(&decl, lyt, read);
    Some((decl, assets))
}

/// Whether `body` is a command of the real minigames (ADR-0049).
pub(crate) fn is_minigame_command(body: &cotoroid_protocol::CoreCommand) -> bool {
    use cotoroid_protocol::CoreCommand as C;
    matches!(body, C::MinigameInput { .. } | C::MinigameAim { .. })
}

/// The log name of a refusal.
#[must_use]
pub(crate) fn refusal_name(r: cotoroid_protocol::MinigameRefusal) -> &'static str {
    use cotoroid_protocol::MinigameRefusal as R;
    match r {
        R::SteerOutOfRange => "steer_out_of_range",
        R::WrongKind => "wrong_kind",
        R::CraftDestroyed => "craft_destroyed",
        _ => "other",
    }
}

impl World {
    /// The moving state of the open real session, or `None` (ADR-0049).
    #[must_use]
    pub(crate) fn minigame_view(&self) -> Option<cotoroid_protocol::MinigameView> {
        self.play_view()
    }

    /// Runs one `Minigame*` command (validated and applied at once).
    pub(crate) fn run_minigame_command(
        &mut self,
        body: &cotoroid_protocol::CoreCommand,
    ) -> Result<(), cotoroid_protocol::RejectReason> {
        self.play_command(body)
    }
}
