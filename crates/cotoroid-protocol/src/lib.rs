// SPDX-License-Identifier: GPL-3.0-or-later

//! Frontend-neutral protocol between the authoritative Cotoroid core and any
//! frontend.
//!
//! Commands (intents) go in; tick-indexed events and an immutable snapshot come
//! out. This crate has no dependency on Godot, Bevy or wgpu.
//!
//! # Units
//!
//! Positions are integer millimetres ([`Position`]). Integers keep the
//! simulation bit-exact across platforms and make state hashing trivial; a
//! frontend converts to its own float units at the presentation boundary.
//! Facings are binary angles ([`Facing`], 65,536 per turn), never floats
//! (ADR-0006, ADR-0010).
//!
//! # Per tick and static data (protocol v2, ADR-0010)
//!
//! Every tick produces events and a [`WorldSnapshot`] that holds only what
//! changes: per entity its id, kind, position, facing and target. What does
//! not change while a module is loaded (rooms, entity descriptors with tag,
//! template and model, walkmesh and trigger debug geometry) is a read-only
//! [`ModuleView`] that a frontend asks for once; it is never part of a
//! snapshot or of the determinism hash.
//!
//! # Scripts in the world (protocol v3, ADR-0012)
//!
//! When the core runs the module's own scripts it reports every script run
//! ([`CoreEvent::ScriptRan`]), every call of an engine routine that has no
//! implementation yet ([`CoreEvent::ScriptActionUnimplemented`]), dropped
//! continuations, per-tick budget hits, trigger crossings and destroyed
//! entities. A destroyed entity leaves the snapshot; its descriptor stays in
//! the [`ModuleView`]. Script objects that are not entities (the module and
//! the area) are named by [`ScriptObject`].
//!
//! # Animations (protocol v4, ADR-0012 amendment 1)
//!
//! [`CoreEvent::AnimationStarted`] tells a frontend which animation to play on
//! an entity and for how long; the core, not the frontend's animation player,
//! decides how long an animation action occupies the entity's queue.
//!
//! # Command identity, control and steering (protocol v5, ADR-0013 to ADR-0015)
//!
//! Every command travels in a [`Command`] envelope with an issuer-chosen
//! [`CommandId`], and gets exactly one [`CoreEvent::CommandResult`] in
//! submission order, before any consequence event. A rejected command changes
//! nothing. The core decides who the player controls and which command
//! classes content has locked ([`ControlView`], in every snapshot). Direct
//! movement is a persistent [`CoreCommand::Steer`] intent; queued actions have
//! [`ActionId`]s.
//!
//! # Dialogue (protocol v6, ADR-0018)
//!
//! The core runs conversations from content. A conversation in progress is
//! [`PlayContext::Conversation`] in the control view and a [`DialogueView`]
//! in every snapshot (integers only: talk-table references, never text).
//! The player answers with [`CoreCommand::SelectReply`], skips a line with
//! [`CoreCommand::SkipNode`] and aborts with
//! [`CoreCommand::AbortConversation`]. Node, reply, end and journal facts
//! are events; resolved text is a read-only [`Query`] (ADR-0016).
//!
//! # Interaction (protocol v7, ADR-0020)
//!
//! Clicking an object (or a modern contextual key) is
//! [`CoreCommand::Interact`]: the core queues an approach-and-act action on
//! the leader, walks it into range, faces the target and acts (talk, open,
//! open a container, use). The act and a failure are events
//! ([`CoreEvent::InteractionCompleted`], [`CoreEvent::InteractionFailed`]);
//! door and container open state changes are [`CoreEvent::OpenStateChanged`].
//! [`Query::Affordances`] lists, for an actor, every object with a default
//! action and why it is unavailable, with the same eligibility rule the
//! command is validated with.
//!
//! # Combat (protocol v8, ADR-0022)
//!
//! Attacking a hostile is [`CoreCommand::Attack`]: the leader approaches
//! into weapon range (the `Interact` approach) and fights rounds of three
//! seconds until the target dies, with every roll, modifier, defence and
//! damage reported as numbers ([`CoreEvent::AttackResolved`],
//! [`CoreEvent::Damaged`], [`CoreEvent::Died`]). A started round is
//! committed: a steer given during it is accepted and then reported as
//! [`CoreEvent::SteerSuppressed`] until the round ends. [`DefaultAction::Attack`] is the default action of a hostile in
//! [`Query::Affordances`]. Commands while paused are refused outside the
//! paused-command table with [`RejectReason::NotWhilePaused`].
//!
//! # Module transitions (v8 additions, ADR-0023)
//!
//! A door or trigger that links to another module, or a script's
//! `StartNewModule`, changes the module the world is in at the end of a tick.
//! [`CoreEvent::ModuleChanged`] is the last event of that tick and the
//! snapshot returned with it is the new module's: the frontend discards its
//! scene and all entity handles, reads the new [`ModuleView`] and builds from
//! the snapshot (the player is entity 0 of every module). A request the core
//! cannot honour is [`CoreEvent::ModuleTransitionRefused`] and changes
//! nothing. The default action of a transition door is
//! [`DefaultAction::Transition`]. These additions open protocol v8 (ADR-0023);
//! the combat ADR (ADR-0022) adds its own v8 variants alongside them.
//!
//! # Level-up (protocol v10, ADR-0026 amendment 1)
//!
//! A creature whose experience gives a higher level than its hit dice has a
//! pending level. [`CoreCommand::LevelUp`] takes it with the picks of
//! [`LevelUpChoices`] (skill ranks, feats, Force powers, all table rows);
//! a refusal is [`RejectReason::CannotLevelUp`] with a [`LevelUpRefusal`].
//! [`CoreEvent::LevelGained`] reports every level taken, by the command or by
//! the automatic policy of a run.
//!
//! # The party (protocol v9, ADR-0027)
//!
//! The party is up to three active members, the player among them, plus the
//! available NPCs the content has recruited. [`ControlView`] already lists the
//! members in join order, the leader and solo mode; v9 adds
//! [`CoreCommand::SetLeader`] (the character switch; admissible while paused),
//! the events [`CoreEvent::LeaderChanged`], [`CoreEvent::PartyMemberJoined`],
//! [`CoreEvent::PartyMemberLeft`] and [`CoreEvent::SoloModeChanged`], and
//! [`Query::Party`] for the available NPCs. Non-leader members follow the
//! leader inside the core; a frontend only shows them. After a
//! [`CoreEvent::ModuleChanged`] the members have new handles in the new
//! module's snapshot and [`ModuleView`].
//!
//! # Effects, saving throws and experience (protocol v9, ADR-0026)
//!
//! Effects that scripts apply to creatures are reported when they arrive
//! ([`CoreEvent::EffectApplied`], with their kind, numbers, creator and
//! expiry) and when they leave ([`CoreEvent::EffectRemoved`]: expired,
//! removed, cleared or spent). A saving throw is a roll of the combat log
//! ([`CoreEvent::SavingThrowRolled`]), and an experience change is
//! [`CoreEvent::ExperienceChanged`]. [`ModifierSource`] gains the sources of
//! the derived view: the class save, Constitution, Wisdom, a template bonus,
//! effects, armour and natural armour. These are v9 additions; other v9
//! additions come from ADR-0027 and the ADR-0025 amendment.
//!
//! # Items and containers (v9 additions, ADR-0025 amendment 1)
//!
//! Items are not entities. They have an [`ItemId`] and live in an inventory
//! or an equipment slot ([`ItemPlace`]). The player takes items out of an
//! open container with [`CoreCommand::TakeItem`] and [`CoreCommand::TakeAll`],
//! puts one in with [`CoreCommand::PutItem`] (v33, ADR-0045),
//! and equips or unequips with [`CoreCommand::Equip`] and
//! [`CoreCommand::Unequip`]; all four act at once (no queued action), are
//! admissible while paused, and are answered with a result and, on success,
//! [`CoreEvent::ItemMoved`], [`CoreEvent::ItemEquipped`] or
//! [`CoreEvent::ItemUnequipped`]. An `Interact` that opens a container
//! reports its contents in [`CoreEvent::ContainerOpened`]. What a creature,
//! the player or a container holds is read with [`Query::Inventory`] and
//! [`Query::Equipment`]; every change to what a holder holds, by any path,
//! ends the tick with [`CoreEvent::ItemsChanged`]. Three more [`ScriptHook`]s (`AcquireItem`,
//! `UnacquireItem`, `InventoryDisturbed`) carry the content's item events.
//!
//! # Item text (v20 additions, ADR-0025 amendment 2)
//!
//! [`ItemView`] gains [`ItemView::text`], an [`ItemText`]: whether the item
//! is identified and the talk-table references of its name and of the
//! description that applies. **The references are state** and travel in
//! events; **the resolved strings are presentation** and appear only in the
//! answers to [`Query::Inventory`], [`Query::Equipment`] and [`Query::Store`]
//! (a talk table resolves them at the moment of the query). No event and no
//! snapshot carries a resolved string, so the determinism hash does not
//! depend on the language of the talk table.
//!
//! # Player screens (v21 additions, ADR-0038)
//!
//! Three read-only queries serve the level-up, character and journal
//! screens: [`Query::LevelUpOptions`] (what one pending level may take, by
//! class, from the same checks `LevelUp` validates with),
//! [`Query::CharacterSheet`] (the derived sheet) and [`Query::JournalText`]
//! (the journal with quest names and entry text). Their answers carry table
//! rows and talk-table references **and** resolved strings; the strings are
//! presentation, present only in query answers (ADR-0025 amendment 2).
//! [`LevelUpChoices::abilities`] spends the ability-score point a level may
//! grant, [`LevelUpRefusal::BadAbility`] refuses a bad pick, and
//! `CoreEvent::LevelGained.abilities` reports the points taken (all three
//! absent from the encoding while empty, so older command files parse).
//!
//! # Stores and credits (v19 additions, ADR-0037)
//!
//! A script's `OpenStore` opens a store for the party and reports
//! [`CoreEvent::StoreOpened`] with the stock and its prices. The leader
//! trades with [`CoreCommand::Buy`] and [`CoreCommand::Sell`] and shuts the
//! store with [`CoreCommand::CloseStore`]; all three act at once, are in the
//! `Interaction` class, are admissible while paused, and are answered
//! `Accepted { action: None }` with a [`CoreEvent::ItemBought`],
//! [`CoreEvent::ItemSold`] or [`CoreEvent::StoreClosed`], or rejected with
//! [`RejectReason::CannotTrade`]. The credits are the party's; a script's
//! change to them is [`CoreEvent::CreditsChanged`]. [`Query::Store`] and
//! [`Query::Credits`] read a store and the credits at any time.
//!
//! # Force powers (v10 additions, ADR-0028)
//!
//! A creature casts a Force power from content (`ActionCastSpellAtObject`,
//! `ActionCastSpellAtLocation`, a power talent). A cast that starts is
//! [`CoreEvent::CastStarted`] (its cost and its impact and end ticks); one
//! that takes effect is [`CoreEvent::CastCompleted`] (the Force points spent
//! and left); one that ends without effect is [`CoreEvent::CastFailed`]
//! ([`CastFailure`]). The impact script reports as a run of
//! [`ScriptSource::Spell`], and `EventSpellCastAt` fires
//! [`ScriptHook::SpellCastAt`]. A cast's approach stops a steer with
//! [`SteerStopReason::Cast`]. These are v10 additions; other v10 additions
//! are described in the sections around it.
//!
//! # Presentation state (protocol v10, ADR-0029)
//!
//! What scripts set for the player to see and hear, and what gameplay may
//! read, is core state with core-side timing: a fade is a start tick, an end
//! tick and a colour, and the snapshot carries its opacity for the tick
//! ([`FadeView`]); the area's unescapable flag, the camera's facing and mode,
//! the music, ambient sound and sound-object switches, the lightsabers'
//! power and the video effect are in [`PresentationView`]
//! ([`WorldSnapshot::presentation`]). Every change is also one
//! [`CoreEvent::Presentation`] with a [`PresentationChange`]; a scripted
//! attack of a cutscene is [`CoreEvent::CutsceneAttack`]. A frontend only
//! draws and plays. These are v10 additions; other v10 additions are described in
//! the sections around it.
//!
//! # Player actions (protocol v11, ADR-0030)
//!
//! The leader uses an item ([`CoreCommand::UseItem`]: a medpac, a stim, a
//! grenade), casts a Force power ([`CoreCommand::CastPower`]) and acts on a
//! locked door or container with a skill ([`CoreCommand::Security`]) or by
//! force ([`CoreCommand::Bash`]). The first two queue the ADR-0028 cast; the
//! third is an `Interact` with another act; the fourth an attack on the
//! object. A refusal is [`RejectReason::CannotUse`], [`RejectReason::CannotCast`]
//! or [`RejectReason::CannotUnlock`]. [`CoreEvent::ItemUsed`],
//! [`CoreEvent::UnlockAttempted`] and [`CoreEvent::LockChanged`] report the
//! outcomes; an [`Affordance`] of a locked object lists the extra actions
//! ([`ExtraAction`]); [`Query::Powers`] lists what a creature can cast. Two
//! more [`ScriptHook`]s (`Unlock`, `ActivateItem`) carry the content's events.
//! These are v11 additions; other v11 additions are described in the sections
//! around it.
//!
//! # The party selection screen (protocol v11, ADR-0027 amendment 1)
//!
//! `ShowPartySelectionGUI` opens a modal screen: [`PlayContext::PartySelection`]
//! in the [`ControlView`], [`CoreEvent::PartySelectionOpened`], and the
//! screen's slots in [`Query::PartySelection`]. While it is open the context
//! refuses movement, interaction and dialogue; a frontend holds the clock with
//! `apply` (ADR-0013 decision 6). [`CoreCommand::ChooseParty`] confirms the
//! pick and [`CoreCommand::CancelPartySelection`] closes the screen when no NPC
//! is forced; [`CoreEvent::PartySelectionClosed`] ends it, and
//! [`CoreEvent::NpcSpawned`] describes an NPC that was made from its
//! template. Other v11 additions are described in the sections around it.
//!
//! # The galaxy map (protocol v25, ADR-0040)
//!
//! `ShowGalaxyMap` opens a modal screen: [`PlayContext::GalaxyMap`] in the
//! [`ControlView`], [`CoreEvent::GalaxyMapOpened`], and the planets in
//! [`Query::GalaxyMap`] ([`GalaxyMapView`]). While it is open the context
//! refuses movement, interaction and dialogue; a frontend holds the clock
//! with `apply` (ADR-0013 decision 6). [`CoreCommand::ChoosePlanet`] picks a
//! planet (the core then runs the content's selection script) and
//! [`CoreCommand::CancelGalaxyMap`] closes the screen unchanged;
//! [`CoreEvent::GalaxyMapClosed`] ends it. Refusals are
//! [`RejectReason::NoGalaxyMap`] and [`RejectReason::CannotChoosePlanet`]
//! ([`PlanetRefusal`]).
//!
//! # The workbench (protocol v30, ADR-0030 amendment 5)
//!
//! `ShowUpgradeScreen` opens a modal screen: [`PlayContext::UpgradeScreen`],
//! [`CoreEvent::UpgradeScreenOpened`], and the party's upgradeable items in
//! [`Query::UpgradeScreen`] ([`UpgradeScreenView`]); one item's slots, what
//! they hold and which pack items fit are in [`Query::UpgradeItem`]
//! ([`UpgradeItemView`]). [`CoreCommand::InstallUpgrade`],
//! [`CoreCommand::RemoveUpgrade`] and [`CoreCommand::CloseUpgradeScreen`]
//! act only while it is open ([`RejectReason::NoUpgradeScreen`],
//! [`RejectReason::CannotUpgrade`], [`UpgradeRefusal`]).
//!
//! # Objects made at run time, visual effects and the map (protocol v11)
//!
//! [`CoreEvent::ObjectCreated`] announces an entity made by `CreateObject`
//! with the [`EntityDescriptor`] a frontend needs (ADR-0012 amendment 5);
//! [`PresentationChange::VisualEffectAtLocation`] and
//! [`PresentationChange::MapReveal`] report `ApplyEffectAtLocation` and
//! `RevealMap`, and [`PresentationView::map`] is the revealed part of the
//! map. These are v11 additions; other v11 additions are described in the
//! sections around it.
//!
//! # Conversation and flyby cameras (protocol v11, ADR-0029 amendment 1)
//!
//! [`ModuleView::cameras`] lists the area's static cameras
//! ([`StaticCameraView`]) and [`CameraShot::field_of_view_millideg`] carries
//! an entry's field of view; a frontend places a content camera from the
//! [`CoreEvent::DialogueCamera`] directives with them. The core still never
//! moves a camera.
//!
//! # Presentation states in the snapshot (protocol v12, ADR-0010 amendment 4)
//!
//! [`EntityView`] carries [`EntityView::dead`], [`EntityView::open`] and
//! [`EntityView::in_combat`] directly in every snapshot, so frontends read
//! resting presentation/animation states without reconstructing them from
//! event history (immediately correct on save loads, module changes, and
//! effect changes).
//!
//! # Protocol v40 (ADR-0055 step 39 -> 40)
//!
//! No wire type changed. The bump marks a save-schema change in the core:
//! the player settings (difficulty, party and enemy tactics, stances) are
//! saved as one nested `settings` struct of the world instead of four flat
//! fields; saves of protocol 39 are migrated.
//!
//! # Protocol v41 (ADR-0055 step 40 -> 41)
//!
//! No wire type changed. The bump marks a save-schema change in the core:
//! the engine-structure store is saved sparse (released records leave
//! holes, handles are never reused), and a kept world no longer saves its
//! stale copy of it (ADR-0012 amendment 24); saves of protocol 40 are
//! migrated.
//!
//! # Protocol v42 (ADR-0055 step 41 -> 42)
//!
//! Companions wait for you (ADR-0056 decision 16) added
//! `CompanionEngagement`, `CoreCommand::SetCompanionEngagement` and
//! `WorldSnapshot::companion_engagement` within v41; a later amendment
//! removed them again (the rule is always on). The bump marks the
//! save-schema change in the core: the `companion_engagement` key of the
//! world's `settings` is gone; saves of protocol 42 are migrated.
//!
//! Companion item use (ADR-0056 decision 17) appended
//! [`CompanionItems`], `CoreCommand::SetCompanionItems` and
//! `WorldSnapshot::companion_items` within v42: additive, as
//! `SetEnemyTactics` was. The world's `settings` gains a `companion_items`
//! key, left out while both are on, so earlier saves load unchanged.
//!
//! Fake casts (ADR-0028, the fake-cast amendment) appended `CastStarted::fake` within
//! v42: additive, left out when false. Events are not saved.
//!
//! Visual causes (ADR-0062) appended `spell` and `creator` to
//! `PresentationChange::VisualEffectOnObject`, `VisualEffectAtLocation` and
//! `Beam` within v42: additive, left out when `None`. Presentation events
//! are not saved.
//!
//! Held creatures (ADR-0020 amendment 3) appended `Unavailable::Held`
//! within v43: additive. Command results and affordances are not saved.
//!
//! KotOR II crafting (ADR-0065, v44): [`CoreCommand::CraftItem`],
//! [`CoreCommand::BreakDownItem`], [`Query::CraftScreen`]
//! ([`CraftScreenView`]), [`CoreEvent::ItemCrafted`],
//! [`CoreEvent::ItemBrokenDown`], [`RejectReason::CannotCraft`]
//! ([`CraftRefusal`]) and [`UpgradeRefusal::UpgradesDisabled`];
//! `CoreEvent::UpgradeScreenOpened` and [`UpgradeScreenView`] gain the
//! station and the two disable flags, left out at their defaults. The saved
//! upgrade-screen request gains the same three fields, left out at their
//! defaults, so earlier saves load unchanged (`migrate::unchanged`).
//!
//! KotOR II crafting refined (ADR-0065 amendment 1, v45): components and
//! chemicals are party pools ([`CoreEvent::CraftPiecesChanged`]); [`CraftScreenView`]
//! loses `piece_value` and gains the confirmation thresholds and
//! `needs_confirm` per row; [`CoreCommand::InstallUpgradeUnequipping`],
//! [`UpgradeRefusal::LevelTooHigh`] and [`UpgradeRefusal::WouldUnequip`]. The
//! saved upgrade-screen request gains `override_table` and `character`,
//! the commerce state two pools, each left out at its default.
//!
//! KotOR II screens (ADR-0066, v46): a companion's influence change
//! ([`CoreEvent::InfluenceChanged`]), the Force form of a creature
//! ([`FormsView`] in [`CharacterSheetView::forms`], [`CoreCommand::SetForm`],
//! [`CoreEvent::FormChanged`]) and the swoop upgrade screen
//! ([`PlayContext::SwoopUpgradeScreen`], [`Query::SwoopUpgradeScreen`],
//! [`CoreCommand::EquipSwoopPart`], [`CoreCommand::CloseSwoopUpgradeScreen`],
//! [`CoreEvent::SwoopUpgradeScreenOpened`] and `Closed`). The saved swoop
//! screen request and the status-summary counter are left out at their
//! defaults, so earlier saves load unchanged (`migrate::unchanged`). Appended
//! within the version: [`CoreEvent::BonusForcePointsChanged`], the effect tag
//! [`EffectKind::ForceBody`] and [`PowerView::vitality`] (left out at 0).
//!
//! Creatures in the fight (ADR-0020 amendment 4) appended
//! `Unavailable::Fighting` within v46: additive. Command results and
//! affordances are not saved.
//!
//! Closing a container (ADR-0045 amendment 1, v47): [`CoreCommand::CloseContainer`]
//! closes an open container and runs its `OnClosed`, where
//! `GetInventoryDisturbItem` reads the container's last disturbance. The saved
//! disturbance is left out when there is none, so earlier saves load unchanged
//! (`migrate::unchanged`).
//!
//! The KotOR II swoop race (ADR-0049 amendment 15 and ADR-0066 amendment 2,
//! v48): [`CoreCommand::MinigameInput`] gains `jump`, the held jump of a race
//! whose player declares `OnBrake`, and [`SwoopPartView`] gains `held`: the
//! screen lists the parts the party lacks too, and fitting one is refused as
//! [`SwoopPartRefusal::NotHeld`]. Nothing in a save changes
//! (`migrate::unchanged`).
//!
//! Blasting a lock open with a mine (ADR-0030 amendment 27, v50; KotOR II):
//! [`CoreCommand::AttachMine`], [`ObjectAction::AttachMine`],
//! [`SkillEffect::MineAttached`], [`UnlockMethod::Mine`] and
//! [`TrapRefusal::AlreadyMined`]. A save holds a mine only while one waits to
//! go off, so nothing in an older save changes (`migrate::unchanged`).
//!
//! Short content digests in a save (ADR-0067, v51): no type here changes; the
//! save's content manifest keeps the start of each digest, which a migration
//! step cuts in older saves.
//!
//! The entry fade-in hold is gone (ADR-0029 amendment 24, v52):
//! `PresentationView::hold_world_fade_in` and `PresentationChange::HoldWorldFadeIn`
//! are removed; the core never set or sent them since amendment 16. No saved
//! type changes, so the save schema stays (ADR-0068).
//!
//! KotOR II's Pazaak (ADR-0043 amendment 4, v53): five [`PazaakCardKind`]s,
//! [`CoreCommand::PazaakPlayCard`] gains `two`, [`PazaakSetReason::NineCards`]
//! and [`PazaakSetReason::Tiebreaker`], and [`PazaakView`] gains
//! `card_warning_below`. The new fields are left out while unset, so what
//! KotOR I sends reads as before. A save may hold the new kinds; no saved
//! field changes, so the save schema stays (ADR-0068).
//!
//! Popups, hidden objects and a moved sound (ADR-0029 amendment 28, v54):
//! [`PresentationChange::MessageBox`], [`PresentationChange::Datapad`],
//! [`PresentationChange::Rendering`] and [`SoundCue::Position`], and
//! [`PresentationView::hidden`], left out while nothing is hidden. What a
//! save gains with them is save schema 2, not a protocol type.
//!
//! Changing any type here changes a shared contract and requires an ADR
//! (AGENTS.md rule 9). Bump [`PROTOCOL_VERSION`] when the wire shape changes.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Version of this protocol. Carried in every [`WorldSnapshot`].
pub const PROTOCOL_VERSION: u32 = 54;

// ---- (v28) Skills (ADR-0042) ----

/// (v28) Why `UseSkill` refuses (ADR-0042), in check order after the actor
/// and target checks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum SkillRefusal {
    /// The skill id is not a row of `skills.2da`.
    NotASkill,
    /// The skill has no action (Awareness, Persuade work through scripts).
    Passive,
    /// The skill is not built yet (Demolitions, Stealth).
    Deferred,
    /// No ranks in a skill that cannot be used untrained.
    Untrained,
    /// The target is not one the skill works on.
    WrongTarget,
    /// The skill needs an item (spikes, parts, medical equipment) and the party has none.
    NeedsItem,
    /// The item named is not the kind the skill spends, or the party does not hold it.
    WrongItem,
    /// Nothing to do (the target is at full hit points).
    NothingToDo,
    /// (67c, ADR-0024 amendment 7) Stealth cannot be entered now: the actor
    /// is in combat or in a conversation.
    StealthBlocked,
}

// ---- (67c, under v29) Stealth (ADR-0024 amendment 7) ----

/// (67c) Why `SetStealth` refuses entering stealth mode (leaving is never
/// refused).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum StealthRefusal {
    /// The actor is not a creature with a sheet.
    NotACreature,
    /// No trained Stealth skill and no stealth field generator equipped.
    NotAllowed,
    /// The actor is in combat.
    InCombat,
    /// A conversation is in progress.
    InConversation,
}

/// (67c) Why a creature's stealth mode started or ended
/// ([`CoreEvent::StealthChanged`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum StealthCause {
    /// `SetStealth` or the Stealth skill.
    Command,
    /// The creature attacked.
    Attacked,
    /// The creature was hit.
    Hit,
    /// A conversation started with it.
    Conversation,
    /// It used a skill other than Stealth. No longer raised:
    /// skill use coexists with stealth. The variant stays for the wire format.
    SkillUsed,
    /// It died.
    Death,
    /// It entered combat (combat cancels stealth).
    Combat,
}

// ---- (69a, v31) Survival: rest, revival, the party down (ADR-0027 amendment 8) ----

/// (69a, v31) Why `Rest` refuses (ADR-0027 amendment 8), in check order.
/// The original has no rest command; this is a Cotoroid addition that a
/// frontend may leave out (`specs/party.md` section 15).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum RestRefusal {
    /// The play context is not the world (a conversation, a cutscene, a
    /// modal screen).
    NotInWorld,
    /// Every party member is down (the party is down, the game is over).
    PartyDown,
    /// The area forbids resting (the area's `NoRest` flag).
    NoRestHere,
    /// A living party member is in combat.
    InCombat,
    /// A living party member sees a hostile creature, or a hostile sees one.
    HostileInSight,
    /// The original has no rest, so `Rest` is
    /// refused first. The rules above are kept, reached only by tests.
    /// Formerly named `NotInClassic`; the alias reads old logs.
    #[serde(alias = "NotInClassic")]
    NotInGame,
}

/// Why `RapidTransit` refuses (ADR-0048 amendment 1), in check
/// order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum TransitRefusal {
    /// The play context is not the world (a conversation, a cutscene, a
    /// modal screen).
    NotInWorld,
    /// A lock blocks the player's input (a script restricted the player).
    InputLocked,
    /// No script has shown the map's return button (`SetReturnStrref` with
    /// `bShow` false or never called).
    NoReturnButton,
    /// The area is unescapable (`SetAreaUnescapable`, the area's
    /// `Unescapable` field): the button is disabled.
    Unescapable,
    /// The content has no `k_sup_gohawk` script.
    NoScript,
    /// Some active party member is more than 30 m from the
    /// leader (message string reference 38452).
    PartySpread,
    /// A creature a party member holds hostile has that
    /// member marked seen (message string reference 38462).
    HostileSpotter,
}

/// (v38, ADR-0052) The mastery a player holds at an end of the alignment
/// scale, by its Jedi class.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AlignmentMastery {
    /// Alignment 100, Jedi Guardian.
    LightGuardian,
    /// Alignment 100, Jedi Consular.
    LightConsular,
    /// Alignment 100, Jedi Sentinel.
    LightSentinel,
    /// Alignment 0, Jedi Guardian.
    DarkGuardian,
    /// Alignment 0, Jedi Consular.
    DarkConsular,
    /// Alignment 0, Jedi Sentinel.
    DarkSentinel,
}

impl AlignmentMastery {
    /// A lower-snake word for the frontend.
    #[must_use]
    pub const fn word(self) -> &'static str {
        match self {
            Self::LightGuardian => "light_guardian",
            Self::LightConsular => "light_consular",
            Self::LightSentinel => "light_sentinel",
            Self::DarkGuardian => "dark_guardian",
            Self::DarkConsular => "dark_consular",
            Self::DarkSentinel => "dark_sentinel",
        }
    }
}

/// (v37, ADR-0050) How the game ended ([`CoreEvent::GameEnded`]), told from
/// what the scripts did, never from a name: a game that ends after a script
/// started the credit sequence (`StartCreditSequence`) is the campaign's end.
/// So is one that ends without the end-game screen in a game whose credits are
/// a film (KotOR II, amendment 1).
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[non_exhaustive]
pub enum GameEndKind {
    /// Any other `EndGame`: the game is lost (a frontend shows its game-over
    /// screen).
    #[default]
    Over,
    /// The campaign is over: a frontend rolls the credits, unless they were a
    /// film the script queued, and returns to its title.
    Credits,
}

/// (69a, v31) Why a downed party member got up ([`CoreEvent::Revived`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum ReviveCause {
    /// The fight is over: no living party member is in combat.
    FightOver,
}

/// (69a, v31) What a member had after a `Rest` ([`CoreEvent::Rested`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct RestedMember {
    /// The member.
    pub entity: EntityId,
    /// Hit points afterwards.
    pub hit_points: i32,
    /// Force points afterwards.
    pub force_points: i32,
}

/// (v28) What a skill attempt did ([`CoreEvent::SkillUsed`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum SkillEffect {
    /// Hit points restored (Treat Injury, Repair).
    Healed { amount: i32 },
    /// The terminal accepted the spike.
    ComputerAccessed,
    /// The check failed.
    Failed,
    /// (67c) Stealth mode was entered (`active`) or left.
    Stealth { active: bool },
    /// (v29) A trap was disarmed (ADR-0030 amendment).
    TrapDisarmed,
    /// (v29) A trap was disarmed and its kit recovered into the pack.
    TrapRecovered,
    /// (v29) A mine was laid; `trap` is the new trap object.
    MineLaid { trap: EntityId },
    /// (v29) The attempt went badly and set the trap off.
    TrapSetOff,
    /// (v50) A mine was attached to a lock; it goes off three seconds later
    /// ([`CoreEvent::UnlockAttempted`] with [`UnlockMethod::Mine`]).
    MineAttached,
}

// ---- (v29) Mines and traps (ADR-0030 amendment 3) ----

/// (v29) Why `DisarmTrap`, `RecoverTrap` or `SetTrap` refuses, in check order
/// after the actor and target checks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum TrapRefusal {
    /// The target is not an armed trap.
    NotATrap,
    /// The party has not found the trap yet.
    NotDetected,
    /// The trap cannot be disarmed (`TrapDisarmable` is off).
    NotDisarmable,
    /// The trap has no kit to recover (a trap of the area, not a mine type).
    NotRecoverable,
    /// No ranks in Demolitions and the skill cannot be used untrained.
    Untrained,
    /// `SetTrap`: the item is not a trap kit the party holds, or the profile has no such trap.
    WrongItem,
    /// `SetTrap`: the world has no script engine to run the trap (no mine can be laid).
    NoScripts,
    /// (v50) `AttachMine`: the object has a trap the party knows of, or a mine
    /// is already on its lock.
    AlreadyMined,
}

/// (v29) A trap the party can see, in [`WorldSnapshot::traps`]: detected (or
/// laid by the party) and still armed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrapView {
    /// The trap object (a trigger, door or placeable).
    pub entity: EntityId,
    /// The trap type (a row of `traps.2da`).
    pub base_type: i32,
    /// The party can disarm it.
    pub disarmable: bool,
    /// A mine the party laid.
    pub laid: bool,
}

// ---- (v10) Force powers (ADR-0028) ------------------------------------------------

/// (v10) Why a Force power cast ended without taking effect (ADR-0028).
/// Nothing is spent for a failed cast.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum CastFailure {
    /// The caster had fewer Force points than the power costs, when the
    /// cast was to start or when it was to take effect.
    NotEnoughForcePoints {
        /// The power's cost (`spells.2da` `forcepoints`).
        needed: i32,
        /// The caster's current Force points.
        had: i32,
    },
    /// The target object no longer exists.
    TargetGone,
    /// The target creature was dead before the cast started.
    TargetDead,
    /// No path brings the caster within the power's range.
    Unreachable,
    /// The caster died.
    CasterDead,
    /// The cast was cancelled before it took effect (a steer during the
    /// approach, a `Replace` command, `ClearAllActions`, a `MoveIntent`).
    Cancelled(CancelCause),
    /// (v11) The cast is an item's and the item is gone (ADR-0030).
    ItemGone,
    /// (69c, added without a version bump) The caster is under
    /// `EffectPsychicStatic` and cannot use a Force power.
    Silenced,
    /// (ADR-0028 amendment 9, added without a version
    /// bump) The power requires equipment the caster does not hold (a
    /// lightsaber for a saber throw).
    MissingEquipment,
    /// (ADR-0028 amendment 9, added without a version
    /// bump) The caster wears equipment the power forbids (armour: the
    /// `forbiditemmask` column of `spells.2da`).
    ForbiddenEquipment,
}

// ---- (v11) player actions (ADR-0030) ----------------------------------------------

/// (v11) Why `UseItem` refuses (ADR-0030), in check order after the actor
/// checks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum UseRefusal {
    /// The item does not exist.
    NoSuchItem,
    /// No member of the party holds the item.
    NotPossessed,
    /// The item has no usable property (it casts nothing).
    NotUsable,
    /// The item's power is not a row of the profile's `spells.2da`.
    UnknownPower,
    /// (v29) `UseItemAt`: the point is not on the walkable
    /// floor (further than the snap distance from it).
    NotOnFloor,
    /// (v35, ADR-0047) `QueueMode::Free` on an item whose power is hostile,
    /// or aimed at something other than the actor or a party member.
    NotFree,
    /// (v35, ADR-0047) `QueueMode::Free` in combat when the actor has used
    /// a free item within the last round.
    ItemThisRound,
    /// (ADR-0030 amendment 10) The base item is for droids only
    /// (`baseitems.2da` `droidorhuman` 2: a droid repair kit) and the actor
    /// is not a droid. The item's script acts on its user, so a droid uses
    /// it on itself.
    DroidOnly,
    /// (ADR-0030 amendment 10) The base item is not for droids
    /// (`droidorhuman` 1: a medpac) and the actor is a droid.
    NotForDroids,
    /// (ADR-0028 amendment 8) The item's power acts on its user only
    /// (`spells.2da` `itemtargeting` 1 or range `P`: an energy shield) and
    /// the target is someone else, or a place.
    SelfOnly,
}

/// (v11) Why `CastPower` refuses (ADR-0030), in check order after the actor
/// checks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum CastRefusal {
    /// The power is not a row of the profile's `spells.2da`.
    NotAPower,
    /// The actor does not know the power.
    NotKnown,
    /// The actor has fewer Force points than the power costs.
    NotEnoughForcePoints {
        /// The cost.
        needed: i32,
        /// The actor's current Force points.
        had: i32,
    },
    /// (ADR-0028 amendment 8) The power acts on its caster only
    /// (`spells.2da` range `P`) and the target is someone else.
    SelfOnly,
    /// (ADR-0028 amendment 9) The power requires
    /// equipment the actor does not hold (a lightsaber).
    MissingEquipment,
    /// (ADR-0028 amendment 9) The actor wears equipment
    /// the power forbids (armour).
    ForbiddenEquipment,
    /// (ADR-0028, the droid-power amendment) The power is
    /// for droids (`spells.2da` `exclusion` bit 1) and the target is living.
    DroidsOnly,
    /// (ADR-0028, the droid-power amendment) The power is
    /// not for droids (`exclusion` bit 2) and the target is one.
    NotOnDroids,
}

/// (v11) Why `Security` or `Bash` refuses (ADR-0030), in check order after
/// the actor and target checks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum LockRefusal {
    /// The target is not a door or a placeable (or is static).
    NotLockable,
    /// The target is not locked.
    NotLocked,
    /// `Security` on a lock that only its key opens.
    KeyRequired,
    /// `Security` by an actor with no ranks in a skill that cannot be used
    /// untrained.
    Untrained,
    /// `Bash` on a plot object.
    Plot,
    /// `Bash` on an object with no hit points to take.
    Unbreakable,
    /// `Bash` on an object already destroyed.
    Destroyed,
}

/// (v11) How a lock was opened ([`CoreEvent::UnlockAttempted`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum UnlockMethod {
    /// A Security skill check.
    Security,
    /// A key in the party's pack.
    Key,
    /// (v50) A mine on the lock (KotOR II): the roll is a
    /// fixed 20 and the bonus the share of the Demolitions skill that counts.
    Mine {
        /// What the mine adds to the total.
        strength: i32,
    },
}

/// (v11) An action a locked object offers besides its default action.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum ObjectAction {
    /// Open the lock with the Security skill ([`CoreCommand::Security`]).
    Security,
    /// Break the object ([`CoreCommand::Bash`]).
    Bash,
    /// (v50) Blast the lock open with a mine of the party
    /// ([`CoreCommand::AttachMine`]). The core names the mine: the weakest
    /// that opens the lock, else the strongest the actor can attach.
    AttachMine {
        /// The mine to send with the command.
        item: ItemId,
        /// Outside combat it can be attached and its blast opens this lock.
        opens: bool,
    },
}

/// (v11) One extra action of an [`Affordance`] and the reason its command
/// would be refused now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtraAction {
    /// Which action.
    pub action: ObjectAction,
    /// Why its command would be refused (`None`: it would be accepted).
    pub unavailable: Option<RejectReason>,
}

/// (v11) One Force power a creature can cast, as [`Query::Powers`] lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PowerView {
    /// The row of `spells.2da`.
    pub spell: i32,
    /// The row's `label` (a resource label, not display text).
    pub label: String,
    /// The Force points it costs the caster now (under `EffectForceBody` the
    /// share its hit points pay is [`Self::vitality`], not in here).
    pub cost: i32,
    /// (v46, ADR-0066) The hit points it costs the caster now, under
    /// `EffectForceBody`; left out while 0. A query answer only, never saved.
    #[serde(default, skip_serializing_if = "is_zero_i32")]
    pub vitality: i32,
    /// Its reach in millimetres (`None`: no limit).
    pub range_mm: Option<i64>,
    /// The power is cast against an enemy (`hostilesetting` is 1).
    pub hostile: bool,
    /// The creature has the points for it now.
    pub affordable: bool,
    /// The line it belongs to: the first power of its `spells.2da`
    /// `prerequisites` chain (itself when it names none). A query answer
    /// only, never saved (ADR-0047 amendment 7).
    #[serde(default)]
    pub line: i32,
    /// How many powers of its line come before it (0 for the first).
    #[serde(default)]
    pub tier: u32,
    /// (ADR-0028 amendment 9) Why the owner's current
    /// gear blocks the power: `MissingEquipment` or `ForbiddenEquipment`.
    /// A query answer only, never saved.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blocked: Option<CastRefusal>,
    /// (ADR-0047 amendment 8) A conversation checks for the power and there is
    /// nothing to cast it at (a blank `range`): it has no place on an action
    /// bar. Left out while false. A query answer only, never saved.
    #[serde(default, skip_serializing_if = "is_false")]
    pub conversation: bool,
}

// ---- (v9) items (ADR-0025 amendment 1) ------------------------------------------

/// (v9) The handle of an item: never reused within a run, and kept by an item
/// when it is carried to another module (ADR-0025 amendment 3). An item
/// is not an entity (ADR-0025 decision 1).
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize,
)]
pub struct ItemId(pub u32);

/// (v9) Where an item is: in the inventory of a creature, the player or a
/// container, or in an equipment slot of a creature or the player.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum ItemPlace {
    /// In the pack (or contents) of `EntityId`.
    Inventory(EntityId),
    /// Worn or wielded.
    Equipped {
        /// The creature or player wearing it.
        owner: EntityId,
        /// The `INVENTORY_SLOT_*` number (head 0, body 1, hands 3, right
        /// weapon 4, left weapon 5, left arm 7, right arm 8, implant 9, belt
        /// 10, creature weapons 14 to 16, creature armour 17).
        slot: u8,
    },
}

/// (v20) The text of one item: whether it is identified, the talk-table
/// references of its name and of the description that applies, and, in the
/// answer to a query, those texts resolved (ADR-0025 amendment 2).
///
/// The references and `identified` are **state**: they are the same in every
/// language, appear in events and enter the determinism hash. `name` and
/// `description` are **presentation**: they are filled only by
/// [`Query::Inventory`], [`Query::Equipment`] and [`Query::Store`], from the
/// talk table attached to the world at the moment of the query, and are
/// `None` in every event and in the default value. They are not serialized
/// when `None`, so an event's JSON carries no text field.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItemText {
    /// The item is identified: the description shown is the identified one
    /// (`DescIdentified`), else the plain one (`Description`).
    #[serde(default)]
    pub identified: bool,
    /// The talk-table reference of the name (`LocalizedName`), when it has
    /// one.
    #[serde(default)]
    pub name_ref: Option<u32>,
    /// The talk-table reference of the description that applies, when it has
    /// one.
    #[serde(default)]
    pub description_ref: Option<u32>,
    /// The resolved name: the talk-table entry, else the embedded substring
    /// of the template. Query answers only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The resolved description that applies. Query answers only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

impl ItemText {
    /// The same text without the resolved strings: the form events carry.
    #[must_use]
    pub fn without_resolved(&self) -> Self {
        Self {
            name: None,
            description: None,
            ..self.clone()
        }
    }
}

/// (v9) One item as a frontend lists it: ids and numbers, and since v20 its
/// [`ItemText`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItemView {
    /// The item.
    pub item: ItemId,
    /// The row of `baseitems.2da`.
    pub base_item: i32,
    /// How many units the item stands for.
    pub stack: u32,
    /// The item's script tag, as stored (empty when none).
    pub tag: String,
    /// The slots the base item can be equipped in, as a bit mask over the
    /// slot numbers (`1 << slot`); 0 when it cannot be equipped or the
    /// profile's base item table does not know it.
    pub equip_slots: u32,
    /// (v11) The item casts a power when used ([`CoreCommand::UseItem`]).
    #[serde(default)]
    pub usable: bool,
    /// (v20) The item's text: identified flag and references always, the
    /// resolved strings in query answers only (ADR-0025 amendment 2).
    #[serde(default)]
    pub text: ItemText,
}

/// (v9) One equipped item and its slot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EquippedView {
    /// The `INVENTORY_SLOT_*` number.
    pub slot: u8,
    /// The item in it.
    pub item: ItemView,
}

/// (v9) Why `TakeItem` or `TakeAll` refuses (ADR-0025 amendment 1), in
/// check order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum TakeRefusal {
    /// The container is not a placeable with an inventory.
    NotAContainer,
    /// The container is not open (open it with `Interact` first).
    NotOpen,
    /// The container is locked.
    Locked,
    /// The actor is farther from the container than a placeable's range.
    OutOfRange,
    /// `TakeItem`: no such item.
    NoSuchItem,
    /// `TakeItem`: the item is not in this container.
    NotInContainer,
    /// `TakeAll`: the container holds nothing.
    Empty,
    /// (v33) `PutItem`: the item is not in the actor's pack (equipped items
    /// are not put).
    NotInPack,
    /// (v33) `PutItem`: the item is a plot item, which stays with the party.
    PlotItem,
}

/// (v9) Why `Equip` or `Unequip` refuses (ADR-0025 amendment 1), in check
/// order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum EquipRefusal {
    /// The actor cannot wear anything (not a creature or the player).
    NotACreature,
    /// No such item.
    NoSuchItem,
    /// The item is not in the actor's possession.
    NotPossessed,
    /// `Unequip`: the item is not equipped.
    NotEquipped,
    /// A script marked the item non-equippable (`SetItemNonEquippable`).
    NonEquippable,
    /// The slot number is outside 0..=31.
    BadSlot,
    /// The item's base item does not allow the slot (or is unknown).
    SlotNotAllowed,
    /// (v29) A proficiency feat of the base item is missing (ADR-0030
    /// amendment 2).
    NotProficient,
    /// (v29) The wearer's body is excluded: a droid wearing what only others
    /// may, the other way round, a denied sub-race or a racial limit.
    WrongBody,
    /// (v29) A class limit property of the item is not met.
    ClassLimit,
    /// (v29) A feat limit property of the item is not met.
    FeatLimit,
    /// (v29) An alignment limit property of the item is not met.
    AlignmentLimit,
    /// (v29) An off-hand weapon while the main hand holds a weapon that uses
    /// both hands.
    OffHandBlocked,
    /// (v39, additive) A body-armour change while the wearer is in combat (ADR-0025 amendment 12).
    InCombat,
    /// (v49) An ability the item asks for is too low (KotOR II implants ask
    /// for Constitution; ADR-0030 amendment 21).
    AbilityLimit,
}

// ---- (v19) stores (ADR-0037) ---------------------------------------------------

/// (v19) Why `Buy` or `Sell` refuses (ADR-0037), in check order after the
/// actor checks of ADR-0014 decision 3.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum TradeRefusal {
    /// No store is open (a script opens one with `OpenStore`).
    NoStoreOpen,
    /// The named entity is not the store that is open.
    WrongStore,
    /// The count is 0.
    BadCount,
    /// `Buy`: the store does not stock the item, or `Sell`: no such item.
    NoSuchItem,
    /// `Buy`: the store sells nothing to the player (`BuySellFlag`).
    StoreDoesNotSell,
    /// `Sell`: the store buys nothing from the player (`BuySellFlag`).
    StoreDoesNotBuy,
    /// `Buy`: the store holds fewer units of the entry than asked for.
    NotEnoughStock,
    /// `Buy`: the player has fewer credits than the price.
    NotEnoughCredits,
    /// `Sell`: the item is a plot item.
    PlotItem,
    /// `Sell`: the item is not in the player's possession.
    NotPossessed,
    /// `Sell`: the item is worn or wielded (unequip it first), or the
    /// count is above the stack.
    NotInPack,
}

/// (v19) One entry of a store's stock as a frontend lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StockView {
    /// The item (a stack of `stack` units; infinite entries show their
    /// template's stack).
    pub item: ItemView,
    /// The store never runs out of it.
    pub infinite: bool,
    /// What the player pays for one unit, in credits.
    pub price: u32,
}

/// (v19) What the store would pay for one unit of an item the player holds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackOffer {
    /// The item in the player's pack.
    pub item: ItemId,
    /// What the store pays for one unit, in credits (0 when refused).
    pub price: u32,
    /// Why a `Sell` of the item would be refused, when it would.
    pub refusal: Option<TradeRefusal>,
}

/// (v19) A store as a frontend shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoreView {
    /// The store.
    pub store: EntityId,
    /// The store is the open one.
    pub open: bool,
    /// The store buys from the player.
    pub buys: bool,
    /// The store sells to the player.
    pub sells: bool,
    /// The player's credits.
    pub credits: u32,
    /// The stock, in the store's order.
    pub stock: Vec<StockView>,
    /// What the store pays for each item of the leader's pack, in pack
    /// order.
    pub pack: Vec<PackOffer>,
}

/// (v7) Whether a queued command replaces the actor's queue or joins its
/// end (ADR-0020; the paused-command table of ADR-0013 decision 6 admits
/// both forms, ADR-0013 amendment 2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum QueueMode {
    /// Clear the actor's queue and stop what it is doing, then queue.
    Replace,
    /// Queue after the actions already queued.
    Append,
    /// (v35, ADR-0047) Join the actor's order list, ahead of its attack:
    /// `Attack`, `ModeAttack`, `CastPower`, `UseItem` and `UseItemAt`.
    Order,
    /// (v35, ADR-0047) Take effect at once, leaving every queue, round and
    /// order alone: `UseItem` of an item whose power is not hostile.
    Free,
}

/// (v35, ADR-0047) Why an order left the order list without being run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum OrderDropReason {
    /// A `Replace` of something other than `Attack` or `ModeAttack`.
    Replaced,
    /// A non-`Stop` steer.
    Steer,
    /// A `MoveIntent`.
    MoveIntent,
    /// `ClearOrders`.
    ClearOrders,
    /// The actor died.
    ActorDead,
    /// The party left the module.
    ModuleChange,
}

/// (v7) What acting on an object does by default (ADR-0020, ADR-0016
/// decision 5). Combat adds `Attack`; items add `PickUp`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum DefaultAction {
    /// Start the object's conversation (a creature, or a placeable with a
    /// conversation).
    Talk,
    /// Open a closed door (a locked one fires its `OnFailToOpen` instead).
    Open,
    /// Open a container (a placeable with an inventory). Counted: there is
    /// no inventory yet.
    OpenContainer,
    /// Use a placeable (`OnUsed`).
    Use,
    /// Close an open door. Never a default action: only a script's
    /// `ActionCloseDoor` does it.
    Close,
    /// (v8) Attack a hostile creature, sent as [`CoreCommand::Attack`]
    /// (ADR-0022).
    Attack,
    /// (v8) Leave through a door whose `LinkedToModule` names a module
    /// (ADR-0023). Offered only when the world has a module source;
    /// otherwise the door is `Unavailable::TransitionNotBuilt`.
    Transition,
    /// (v11) Open a lock with the Security skill; sent as
    /// [`CoreCommand::Security`] (ADR-0030). Never a default action: it is an
    /// [`ExtraAction`] of a locked object, and the act of an `Interact` that
    /// a `Security` command queued.
    Security,
}

/// (v7) Why an object offers no default action to an actor now
/// (ADR-0020). Part of [`RejectReason::CannotInteract`] and of an
/// [`Affordance`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum Unavailable {
    /// The object's kind has no default action (waypoints, triggers, the
    /// player, ...).
    NoAction,
    /// The actor names itself.
    SelfTarget,
    /// A creature with neither a conversation nor a dialogue hook.
    NoDialogue,
    /// A placeable whose `Useable` flag is off, or a static door or
    /// placeable.
    NotUseable,
    /// A door that is already open.
    AlreadyOpen,
    /// A door that leads to another module: transitions are not built.
    TransitionNotBuilt,
    /// (v8) A hostile creature: its default action is
    /// [`DefaultAction::Attack`], sent with [`CoreCommand::Attack`], so
    /// `Interact` refuses it (ADR-0022).
    Hostile,
    /// (v8) A dead creature.
    Dead,
    /// (v11) A `Security` attempt on an object that is not locked (ADR-0030).
    NotLocked,
    /// (v43, ADR-0020 amendment 3) A creature with a
    /// conversation that a state effect holds (paralysis, stun, sleep,
    /// horror and their cut-scene kinds, choke, push, whirlwind): the player
    /// cannot talk to it until the effect ends.
    Held,
    /// (v46, ADR-0020 amendment 4) A creature with a conversation that is in
    /// the fight: in combat itself (`GetIsInCombat`: a round in progress, or
    /// one that ended less than eight seconds ago), or perceiving (seeing or
    /// hearing) a creature it holds hostile that is in combat. The player cannot talk to it until it
    /// is out of the fight. Terminals, doors, containers, bodies and
    /// creatures that perceive no enemy fighting stay usable in a fight.
    Fighting,
}

/// (v7) Why something other than the interaction's own act ended it
/// ([`InteractionFailure::Cancelled`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum CancelCause {
    /// An accepted `Steer` of the actor (ADR-0015 decision 3).
    Steer,
    /// An accepted `MoveIntent` of the actor.
    MoveIntent,
    /// `ClearAllActions` on the actor.
    ClearAllActions,
    /// A later `Interact` with `QueueMode::Replace`.
    Replaced,
    /// A conversation started while a player's interaction was pending.
    Conversation,
    /// (v8) The actor died (ADR-0022).
    Death,
}

/// (v7) Why an interaction ended without its act (ADR-0020).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum InteractionFailure {
    /// The target no longer exists.
    TargetGone,
    /// No path gets the actor within range of the target.
    Unreachable,
    /// The target no longer offers the action (for example a door opened
    /// by someone else meanwhile).
    NotAvailable(Unavailable),
    /// Something else ended it.
    Cancelled(CancelCause),
}

/// (v7) What an act did (ADR-0020). The content hooks it queued are listed
/// in [`CoreEvent::InteractionCompleted`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum InteractEffect {
    /// A conversation with the target was asked for (the dialogue runtime
    /// starts or refuses it).
    ConversationRequested,
    /// A door opened.
    DoorOpened,
    /// A door closed (`ActionCloseDoor`).
    DoorClosed,
    /// A door or container was locked: its `OnFailToOpen` was queued.
    Locked,
    /// A container opened (counted; there is no inventory yet).
    ContainerOpened,
    /// A container that was already open (nothing changed).
    ContainerAlreadyOpen,
    /// A placeable was used: its `OnUsed` was queued.
    Used,
    /// Nothing to do (closing a closed door).
    Nothing,
    /// (v8) A module transition was requested (ADR-0023); the world
    /// changes module at the end of the tick
    /// ([`CoreEvent::ModuleChanged`]) or refuses
    /// ([`CoreEvent::ModuleTransitionRefused`]).
    TransitionRequested,
    /// (v11) A `Security` attempt opened the lock; the default act followed
    /// (ADR-0030).
    Unlocked,
    /// (v11) A `Security` attempt failed; the lock holds and its
    /// `OnFailToOpen` was queued (ADR-0030).
    PickFailed,
}

/// (v8) What asked for a module transition (ADR-0023 decision 1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum TransitionSource {
    /// The leader acted on a door with `LinkedToModule`.
    Door,
    /// The leader entered a trigger with `LinkedToModule`.
    Trigger,
    /// A script called `StartNewModule`.
    Script,
}

/// (v8) Why a requested module transition did not happen (ADR-0023
/// decision 5). The world is unchanged.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum TransitionRefusal {
    /// The world has no module source (a world not built from a profile,
    /// or one a frontend did not give one).
    NoModuleSource,
    /// The target name is not a valid resource name.
    InvalidName,
    /// The source holds no module of that name.
    ModuleNotFound,
    /// The target module has no object with the waypoint tag.
    WaypointNotFound,
    /// The module is in the source but did not load.
    LoadFailed,
}

/// (v7) One object an actor may act on, as `Query::Affordances` lists it
/// (ADR-0016 decision 5, ADR-0020).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Affordance {
    /// The object.
    pub target: EntityId,
    /// Its kind.
    pub kind: EntityKind,
    /// Its default action now (`None` when it has none).
    pub action: Option<DefaultAction>,
    /// The ground distance from the actor, in millimetres.
    pub distance_mm: u64,
    /// The actor is within the action's range now (the act would not need
    /// an approach).
    pub in_range: bool,
    /// Line of sight from the actor (eye to eye, ADR-0024): `None` only when
    /// the world has no walkmesh to test against.
    pub line_of_sight: Option<bool>,
    /// Whether the actor regards a creature target as hostile (ADR-0024
    /// `hostility`, the actor's reputation toward the target); `None` for
    /// doors and placeables.
    pub hostile: Option<bool>,
    /// A door's or container's open state.
    pub open: Option<bool>,
    /// A door's or placeable's lock flag.
    pub locked: Option<bool>,
    /// Why `Interact` would be refused now (`None`: it would be accepted).
    pub unavailable: Option<RejectReason>,
    /// (v11) The extra actions a locked door or placeable offers (Security,
    /// Bash), each with the reason its command would be refused now.
    #[serde(default)]
    pub extra: Vec<ExtraAction>,
}

/// (v6) The identity of an entered dialogue node: one counter per world,
/// increased every time a conversation enters an entry (ADR-0018). A
/// dialogue command names the node it answers, so an answer to a node that
/// is no longer current is refused instead of applied to the next one.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize,
)]
pub struct DialogueNodeId(pub u64);

/// (v6) The identity of a conversation instance: one counter per world.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize,
)]
pub struct ConversationId(pub u64);

/// (v5) An issuer-chosen command identity (ADR-0013 decision 1). The core
/// only echoes it in the command's result; it never changes an outcome.
/// Issuers are expected to count up within a session; the core does not
/// enforce uniqueness.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize,
)]
pub struct CommandId(pub u64);

/// (v5) The identity of a queued action, from one counter per world
/// (ADR-0015 decision 2).
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize,
)]
pub struct ActionId(pub u64);

/// (v5) The envelope of every command handed to the core (ADR-0013
/// decision 1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Command {
    /// The issuer's identity for this command, echoed in its result.
    pub id: CommandId,
    /// What is asked.
    pub body: CoreCommand,
}

impl Command {
    /// Wraps a command body.
    #[must_use]
    pub const fn new(id: CommandId, body: CoreCommand) -> Self {
        Self { id, body }
    }
}

/// (v5) How fast a steered actor moves (ADR-0015 decision 3). `Stop` only
/// appears in a [`CoreCommand::Steer`]; an [`EntityView`] reports `Walk` or
/// `Run` while the entity moves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Gait {
    /// End the steer.
    Stop,
    /// Walk.
    Walk,
    /// Run.
    Run,
}

/// (v5) The class of a player command, which a lock's scope names
/// (ADR-0014 decision 2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum CommandClass {
    /// `Steer`, `MoveIntent`.
    Movement,
    /// Using, talking to or attacking an object, talents, items (the first
    /// such command declares this class when it is added).
    Interaction,
    /// (v6) Answering, skipping or aborting a conversation (`SelectReply`,
    /// `SkipNode`, `AbortConversation`; ADR-0018).
    Dialogue,
    /// (v9) Changing the party: `SetLeader` (ADR-0027). No lock blocks it
    /// yet (a register row asks whether `NoClicksFor` should).
    Party,
}

/// (v5) A kind of input lock (ADR-0014 decision 2). Locks are independent:
/// each has its own scope and release rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum LockKind {
    /// `NoClicksFor`: until a tick.
    NoClicks,
    /// `SetPlayerRestrictMode` with a non-zero value.
    RestrictMode,
}

/// (v5) One active lock as a frontend sees it: its kind and the command
/// classes it blocks (ADR-0014 decision 8).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LockView {
    /// The lock.
    pub kind: LockKind,
    /// The classes it blocks, in [`CommandClass`] order (may be empty).
    pub blocks: Vec<CommandClass>,
}

/// (v5) What the player is doing, as the core sees it (ADR-0014 decision 2).
/// Conversations, minigames and transitions add variants with their systems.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum PlayContext {
    /// Free play in the world.
    World,
    /// (v6) A conversation is in progress (ADR-0018). A bark does not enter
    /// this context.
    Conversation {
        /// The object that owns the conversation (`OBJECT_SELF` of its
        /// scripts).
        owner: ScriptObject,
        /// The speaker of the current entry, when it is an entity.
        speaker: Option<EntityId>,
    },
    /// (v11) The party selection screen is open (`ShowPartySelectionGUI`,
    /// ADR-0027 amendment 1). Only commands without a class are permitted
    /// (`ChooseParty`, `CancelPartySelection`, `Wait`, `LevelUp`); movement,
    /// interaction, dialogue and the leader switch get `WrongContext`. The
    /// screen's slots are in [`Query::PartySelection`].
    PartySelection,
    /// (v25) The galaxy map is open (`ShowGalaxyMap`, ADR-0040). Only
    /// commands without a class are permitted (`ChoosePlanet`,
    /// `CancelGalaxyMap`, `Wait`, `LevelUp`); everything else gets
    /// `WrongContext`. The planets are in [`Query::GalaxyMap`].
    GalaxyMap,
    /// (v30) The upgrade screen is open (`ShowUpgradeScreen`, ADR-0030
    /// amendment 5). Only commands without a class are permitted
    /// (`InstallUpgrade`, `RemoveUpgrade`, `CloseUpgradeScreen`, `Wait`,
    /// `LevelUp`); everything else gets `WrongContext`. The screen is in
    /// [`Query::UpgradeScreen`].
    UpgradeScreen,
    /// (v30) A Pazaak match is open (`PlayPazaak`, ADR-0043). Only commands
    /// without a class are permitted (the `Pazaak*` commands, `Wait`,
    /// `LevelUp`); everything else gets `WrongContext`. The tables are in
    /// [`Query::Pazaak`].
    Pazaak,
    /// (v36) A real minigame session is open (ADR-0049). Only commands
    /// without a class are permitted (`MinigameInput`, `MinigameAim`, `Wait`,
    /// `LevelUp`); everything else gets `WrongContext`. The static scene is
    /// in [`Query::MinigameScene`], the moving state in
    /// [`WorldSnapshot::minigame`].
    Minigame {
        /// Race or turret.
        kind: MinigameKind,
    },
    /// (v46, ADR-0066) The swoop upgrade screen is open
    /// (`ShowSwoopUpgradeScreen`, KotOR II). Only commands without a class
    /// are permitted (`EquipSwoopPart`, `CloseSwoopUpgradeScreen`, `Wait`,
    /// `LevelUp`); everything else gets `WrongContext`. The screen is in
    /// [`Query::SwoopUpgradeScreen`].
    SwoopUpgradeScreen,
}

/// (v6) Who owns the camera (ADR-0014 decision 9): the frontend's own
/// camera (`Player`), or content while a conversation's camera directives
/// are in force (`Content`). The frontend yields its camera while it is
/// `Content`; how a content camera is placed is presentation, from the
/// [`CoreEvent::DialogueCamera`] directives.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum CameraOwner {
    /// The frontend's camera.
    Player,
    /// A conversation (later also a cutscene).
    Content,
}

/// (v5) The core's control authority, in every snapshot (ADR-0014
/// decision 8).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ControlView {
    /// The actor the player controls directly (`None` only in a world with
    /// no entity).
    pub leader: Option<EntityId>,
    /// The party in order, leader included.
    pub party: Vec<EntityId>,
    /// Solo mode.
    pub solo: bool,
    /// The play context.
    pub context: PlayContext,
    /// The active locks, in [`LockKind`] order.
    pub locks: Vec<LockView>,
    /// (v6) Who owns the camera (ADR-0014 decision 9, ADR-0018).
    pub camera: CameraOwner,
}

/// (v5) The outcome of one command (ADR-0013 decision 2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum CommandOutcome {
    /// The command was applied.
    Accepted {
        /// The action the command queued, if it queued one.
        action: Option<ActionId>,
    },
    /// The command was refused and changed nothing.
    Rejected(RejectReason),
    /// A later command of the same batch for the same key applies instead
    /// (ADR-0013 decision 5); this one changed nothing.
    Superseded,
}

/// (v5) Why a steer ended without a new `Steer` from the frontend
/// (ADR-0015 decision 3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum SteerStopReason {
    /// A `MoveIntent` for the actor was accepted.
    MoveIntent,
    /// A script teleported the actor (`JumpTo*`).
    Teleport,
    /// `ClearAllActions` on the actor.
    ClearAllActions,
    /// The actor was destroyed.
    Destroyed,
    /// A lock whose scope contains `Movement` was taken.
    InputLocked(LockKind),
    /// The party leader changed.
    LeaderChanged,
    /// A queued movement action of the actor (a scripted `ActionMoveTo*`)
    /// took over its locomotion.
    ScriptedMove,
    /// (v6) A conversation started; its context refuses movement
    /// (ADR-0018).
    Conversation,
    /// (v7) An interaction of the actor took over its locomotion (its
    /// approach started, or a `Replace` interaction was accepted;
    /// ADR-0020).
    Interaction,
    /// (v8) An attack of the actor took over its locomotion (its approach
    /// started, or a `Replace` attack was accepted; ADR-0022).
    Attack,
    /// (v8) The actor died (ADR-0022).
    Death,
    /// (v10) The approach of a Force power cast of the actor took over its
    /// locomotion (ADR-0028).
    Cast,
    /// (v11) The party selection screen opened; its context refuses
    /// movement (ADR-0027 amendment 1).
    PartyScreen,
    /// (v25) The galaxy map opened; its context refuses movement
    /// (ADR-0040).
    GalaxyMap,
    /// (v30) The upgrade screen opened; its context refuses movement.
    UpgradeScreen,
    /// (v30) A Pazaak match opened; its context refuses movement
    /// (ADR-0043).
    Pazaak,
    /// (v36) A real minigame session opened; its context refuses movement
    /// (ADR-0049).
    Minigame,
    /// (v46) The swoop upgrade screen opened; its context refuses movement
    /// (ADR-0066).
    SwoopUpgradeScreen,
}

/// A simulation tick counter. Tick 0 is the state before the first step.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Tick(pub u64);

/// Stable, generational entity handle.
///
/// `index` is a slot number; `generation` distinguishes successive occupants of
/// the same slot, so a stale handle never aliases a newer entity. Ordering is
/// by `index`, then `generation`, which is the order used for snapshots.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct EntityId {
    /// Slot number.
    pub index: u32,
    /// Slot generation.
    pub generation: u32,
}

// The two `skip_serializing_if` helpers of the 66a `AttackResolved` fields.
#[allow(clippy::trivially_copy_pass_by_ref)]
const fn is_zero_i32(v: &i32) -> bool {
    *v == 0
}

const fn is_zero_u32(v: &u32) -> bool {
    *v == 0
}

#[allow(clippy::trivially_copy_pass_by_ref)]
const fn is_false(v: &bool) -> bool {
    !*v
}

fn default_entity_id() -> EntityId {
    EntityId::new(u32::MAX, u32::MAX)
}

impl EntityId {
    /// Creates a handle from its parts.
    #[must_use]
    pub const fn new(index: u32, generation: u32) -> Self {
        Self { index, generation }
    }
}

/// A position in world space, in integer millimetres.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct Position {
    /// X in millimetres.
    pub x_mm: i64,
    /// Y in millimetres.
    pub y_mm: i64,
    /// Z in millimetres.
    pub z_mm: i64,
}

impl Position {
    /// Creates a position from millimetre coordinates.
    #[must_use]
    pub const fn new(x_mm: i64, y_mm: i64, z_mm: i64) -> Self {
        Self { x_mm, y_mm, z_mm }
    }
}

/// A facing as a binary angle: `0..=65535` covers one full turn, so the value
/// wraps naturally (1 unit = 1/65536 turn, about 0.0055 degrees).
///
/// It is the rotation of the entity's model about +Z, counter-clockwise seen
/// from above. At facing 0 a model looks along +Y, which is the convention of
/// KotOR models: a creature whose GIT direction vector is `(x, y)` has facing
/// `angle(x, y) - QUARTER_TURN`, a door or placeable with `Bearing` b has facing
/// `b / 2pi` turns (ADR-0010).
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize,
)]
pub struct Facing(pub u16);

impl Facing {
    /// Units per full turn.
    pub const UNITS_PER_TURN: u32 = 65_536;
    /// A quarter turn (90 degrees).
    pub const QUARTER_TURN: u16 = 16_384;
    /// A half turn (180 degrees).
    pub const HALF_TURN: u16 = 32_768;
}

/// What an entity is. Static for the entity's lifetime.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum EntityKind {
    /// An entity with no content behind it (the synthetic world's entity).
    Generic,
    /// The player character.
    Player,
    /// A creature placed by the area's GIT.
    Creature,
    /// A door.
    Door,
    /// A placeable.
    Placeable,
    /// A waypoint.
    Waypoint,
    /// A trigger (a polygon on the ground).
    Trigger,
    /// A sound emitter.
    Sound,
    /// An encounter (spawn polygon and spawn points).
    Encounter,
    /// A store.
    Store,
    /// A static camera.
    Camera,
}

/// An intent submitted by a frontend (or a tool) to the core, as the body of
/// a [`Command`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum CoreCommand {
    /// Ask an entity to move towards `target` along a planned path. Not a
    /// player gesture (ADR-0013 decision 10): the bot, tools,
    /// tests and scripted moves use it.
    MoveIntent {
        /// Entity to move.
        entity: EntityId,
        /// Destination.
        target: Position,
    },
    /// Do nothing this tick.
    Wait,
    /// (v5) Direct movement of the leader along a world-space heading until
    /// the intent changes (ADR-0015 decision 3). `Gait::Stop` ends it.
    Steer {
        /// The actor (must be the leader).
        actor: EntityId,
        /// The world-space heading, in the facing unit (the direction a
        /// model with this facing looks along).
        heading: Facing,
        /// Walk, run or stop.
        gait: Gait,
    },
    /// (v6) Answer the current entry of the conversation with one of the
    /// offered replies (ADR-0018). Only the leader answers.
    SelectReply {
        /// The actor (must be the leader).
        actor: EntityId,
        /// The node being answered ([`DialogueView::node`]).
        node: DialogueNodeId,
        /// Index into the offered replies ([`DialogueView::replies`],
        /// 0 is the first).
        reply: u32,
    },
    /// (v6) Skip the rest of the current entry's line, as if its time had
    /// run out (ADR-0018). Refused for an unskippable conversation.
    SkipNode {
        /// The actor (must be the leader).
        actor: EntityId,
        /// The node being skipped.
        node: DialogueNodeId,
    },
    /// (v6) Abort the conversation: its abort script runs instead of its
    /// end script (ADR-0018).
    AbortConversation {
        /// The actor (must be the leader).
        actor: EntityId,
    },
    /// (v7) Act on an object: the leader walks into range, faces it and
    /// does its default action (ADR-0020). The result carries the id of
    /// the queued action; the act or the failure is an event.
    Interact {
        /// The actor (must be the leader).
        actor: EntityId,
        /// The object acted on.
        target: EntityId,
        /// Replace the actor's queue, or join its end.
        queue: QueueMode,
    },
    /// (v8) Attack a hostile creature: the leader approaches into weapon
    /// range and fights rounds until the target dies (ADR-0022). The result
    /// carries the id of the queued action; rolls, damage, death and the
    /// end of the attack are events.
    Attack {
        /// The actor (must be the leader).
        actor: EntityId,
        /// The creature attacked.
        target: EntityId,
        /// Replace the actor's queue, or join its end. A started round is
        /// committed: `Replace` ends the old attack when its round ends.
        queue: QueueMode,
    },
    /// (v9) Take direct control of a party member: it becomes the leader
    /// (the character switch; ADR-0027). The old leader's steer ends
    /// (`SteerStopReason::LeaderChanged`) and it starts following the new
    /// one. Admissible while paused. Naming the current
    /// leader is accepted and changes nothing.
    SetLeader {
        /// The member that becomes the leader.
        actor: EntityId,
    },
    /// (v9) Take one item out of an open container into the actor's pack
    /// (ADR-0025 amendment 1). Immediate (no queued action): the result is
    /// `Accepted { action: None }` and the move is an
    /// [`CoreEvent::ItemMoved`].
    TakeItem {
        /// The actor (must be the leader).
        actor: EntityId,
        /// The open container the item is in.
        container: EntityId,
        /// The item.
        item: ItemId,
    },
    /// (v33) Put one unit of an item (a stack keeps the rest) from the party's
    /// pack into an open container (ADR-0045). Immediate, like `TakeItem`; the move is a
    /// [`CoreEvent::ItemMoved`] and the container's `OnInvDisturbed` runs.
    /// Refused with [`RejectReason::CannotTake`]: the container checks of
    /// `TakeItem`, then `NoSuchItem`, `NotInPack` or `PlotItem`.
    PutItem {
        /// The actor (must be the leader).
        actor: EntityId,
        /// The open container.
        container: EntityId,
        /// The item, from the actor's pack.
        item: ItemId,
    },
    /// (v9) Take everything out of an open container, in the container's
    /// order. Immediate; one [`CoreEvent::ItemMoved`] per item.
    TakeAll {
        /// The actor (must be the leader).
        actor: EntityId,
        /// The open container.
        container: EntityId,
    },
    /// (v47) Close an open container: the player leaves its screen (ADR-0045
    /// amendment 1). Immediate; reported as
    /// [`CoreEvent::OpenStateChanged`], and the container's `OnClosed` runs.
    /// No range check. Accepted without a change when the container is
    /// already closed, or is a body.
    CloseContainer {
        /// The actor (must be the leader).
        actor: EntityId,
        /// The container.
        container: EntityId,
    },
    /// (v9) Equip an item the actor holds in a slot. An item already in the
    /// slot goes back to the pack. Immediate; any party member may equip.
    Equip {
        /// The creature that wears it (a party member).
        actor: EntityId,
        /// The item, from the actor's pack or another slot.
        item: ItemId,
        /// The `INVENTORY_SLOT_*` number.
        slot: u8,
    },
    /// (v9) Take an equipped item off, into the actor's pack. Immediate.
    Unequip {
        /// The creature that wears it (a party member).
        actor: EntityId,
        /// The equipped item.
        item: ItemId,
    },
    /// (v19) Buy `count` units of a stock item from the open store
    /// (ADR-0037). Immediate (no queued action): the result is
    /// `Accepted { action: None }` and the purchase is a
    /// [`CoreEvent::ItemBought`]. Admissible while paused.
    Buy {
        /// The buyer (must be the leader).
        actor: EntityId,
        /// The open store.
        store: EntityId,
        /// The stock item (from [`StockView::item`]).
        item: ItemId,
        /// How many units.
        count: u32,
    },
    /// (v19) Sell `count` units of an item in the leader's pack to the open
    /// store (ADR-0037). Immediate; the sale is a [`CoreEvent::ItemSold`].
    Sell {
        /// The seller (must be the leader).
        actor: EntityId,
        /// The open store.
        store: EntityId,
        /// The item in the pack.
        item: ItemId,
        /// How many units.
        count: u32,
    },
    /// (v19) Close the open store (ADR-0037). Immediate, and accepted when
    /// no store is open (it changes nothing then).
    CloseStore {
        /// The customer (must be the leader).
        actor: EntityId,
    },
    /// (v10) Take a pending level (ADR-0026 amendment 1): the actor gains
    /// one level in the chosen class, with the picks of `choices`. Acts at
    /// once, admissible while paused; refused unless the experience table
    /// gives the actor a higher level than it has.
    LevelUp {
        /// The creature that levels (the player or a party member).
        actor: EntityId,
        /// The picks.
        choices: LevelUpChoices,
    },
    /// (v11) Use an item: the leader casts the power the item carries at
    /// `target` (a medpac on a party member, a grenade at an enemy; ADR-0030).
    /// The cast is the ADR-0028 cast action, so the content's impact script
    /// gives the effect; charges and stacks go down when it takes effect and
    /// the module's item-activation hook fires. Queues an action.
    UseItem {
        /// The actor (must be the leader).
        actor: EntityId,
        /// The item, in the pack of a party member.
        item: ItemId,
        /// The object the power is cast at (the actor itself for a heal).
        target: EntityId,
        /// Replace the actor's queue, or join its end.
        queue: QueueMode,
    },
    /// (v11) Cast a Force power the actor knows (ADR-0030, through the
    /// ADR-0028 cast action). Queues an action; the cost and the refusals are
    /// the command's result.
    CastPower {
        /// The actor (must be the leader).
        actor: EntityId,
        /// The power (a row of `spells.2da`).
        power: i32,
        /// The object the power is cast at.
        target: EntityId,
        /// Replace the actor's queue, or join its end.
        queue: QueueMode,
    },
    /// (v11) Open a locked door or container with the Security skill: the
    /// leader walks up, tries once and, on success, opens it (ADR-0030).
    Security {
        /// The actor (must be the leader).
        actor: EntityId,
        /// The locked door or container.
        target: EntityId,
        /// Replace the actor's queue, or join its end.
        queue: QueueMode,
    },
    /// (v28) Use a skill on a target, optionally with an item (ADR-0042): the
    /// leader walks up and makes one attempt.
    UseSkill {
        /// The actor (must be the leader).
        actor: EntityId,
        /// The skill (a row of `skills.2da`).
        skill: i32,
        /// The object the skill is used on.
        target: EntityId,
        /// The item to spend (`None`: the first fitting stack in the party).
        item: Option<ItemId>,
        /// Replace the actor's queue, or join its end.
        queue: QueueMode,
    },
    /// (v29) Disarm a detected trap with Demolitions: the leader walks up and
    /// makes one attempt (ADR-0030 amendment 3).
    DisarmTrap {
        /// The actor (must be the leader).
        actor: EntityId,
        /// The detected trap.
        target: EntityId,
        /// Replace the actor's queue, or join its end.
        queue: QueueMode,
    },
    /// (v29) Disarm a detected trap and take its kit: a harder Demolitions
    /// check.
    RecoverTrap {
        /// The actor (must be the leader).
        actor: EntityId,
        /// The detected trap.
        target: EntityId,
        /// Replace the actor's queue, or join its end.
        queue: QueueMode,
    },
    /// (v29) Lay a mine from a trap kit at the actor's feet: a Demolitions
    /// check against the trap's set difficulty.
    SetTrap {
        /// The actor (must be the leader).
        actor: EntityId,
        /// The trap kit (an item with the trap property) in the party's pack.
        item: ItemId,
        /// Replace the actor's queue, or join its end.
        queue: QueueMode,
    },
    /// (v50) Attach a mine to a locked door or container: the leader walks up
    /// and makes one Demolitions check; three seconds later the mine goes off
    /// against the lock (ADR-0030 amendment 27). KotOR II only.
    AttachMine {
        /// The actor (must be the leader).
        actor: EntityId,
        /// The mine (an item with the trap property) in the party's pack.
        item: ItemId,
        /// The locked door or container.
        target: EntityId,
        /// Replace the actor's queue, or join its end.
        queue: QueueMode,
    },
    /// (v29) Use an item at a point on the floor (a grenade
    /// thrown at the ground; ADR-0030 amendment 4): [`Self::UseItem`] with a
    /// place instead of an object. The point is snapped to the walkable
    /// floor; a point further than 1.5 m from it is refused with
    /// [`UseRefusal::NotOnFloor`].
    UseItemAt {
        /// The actor (must be the leader).
        actor: EntityId,
        /// The item, in the pack of a party member.
        item: ItemId,
        /// The place aimed at.
        point: Position,
        /// Replace the actor's queue, or join its end.
        queue: QueueMode,
    },
    /// (v11) Break a locked door or container: the leader attacks it in
    /// rounds until it is destroyed (ADR-0030, an attack on an object).
    Bash {
        /// The actor (must be the leader).
        actor: EntityId,
        /// The locked, breakable door or container.
        target: EntityId,
        /// Replace the actor's queue, or join its end.
        queue: QueueMode,
    },
    /// (v11) Confirm the party selection screen (ADR-0027 amendment 1):
    /// `members` are the NPC ids picked (party-table slots), in the order
    /// they join. The forced NPCs must be among them, each must be an
    /// available, selectable NPC, and at most two may be picked (the player
    /// makes the third). Acts at once, admissible while paused; refused
    /// with `NoPartySelection` when no screen is open.
    ChooseParty {
        /// The NPC ids picked.
        members: Vec<i32>,
    },
    /// (v11) Close the party selection screen without a pick: the party
    /// stays as it is and the exit script still runs. Refused while an NPC
    /// is forced (`CannotChooseParty(ForcedCannotCancel)`). Admissible while
    /// paused.
    CancelPartySelection,
    /// (v25) Pick a planet on the galaxy map (ADR-0040): the planet must be
    /// a row of the planet table that is available, selectable and not the
    /// one the map opened on. On acceptance the planet becomes the selected
    /// one (`GetSelectedPlanet`), the screen closes
    /// ([`CoreEvent::GalaxyMapClosed`]) and the content's selection script
    /// runs in the same tick's galaxy phase. Acts at once, admissible while
    /// paused; refused with `NoGalaxyMap` when no map is open.
    ChoosePlanet {
        /// The planet: a row of `planetary.2da`.
        planet: i32,
    },
    /// (v25) Close the galaxy map without a pick; the selected planet and
    /// the world are unchanged and no script runs. Admissible while paused;
    /// refused with `NoGalaxyMap` when no map is open.
    CancelGalaxyMap,
    /// (v30) Put an upgrade item of the party's pack into slot `slot` of
    /// `host` (ADR-0030 amendment 5). Acts at once and queues nothing;
    /// refused with `NoUpgradeScreen` unless the upgrade screen is open and
    /// with `CannotUpgrade` otherwise. Admissible while paused.
    InstallUpgrade {
        /// The leader.
        actor: EntityId,
        /// The weapon or armour (in a party pack or worn by a party member).
        host: ItemId,
        /// The slot: an index into [`UpgradeItemView::slots`].
        slot: u8,
        /// The upgrade item, in a party pack.
        upgrade: ItemId,
    },
    /// (v45) [`CoreCommand::InstallUpgrade`] that also takes the host off its
    /// wearer: the answer to `UpgradeRefusal::WouldUnequip`.
    /// The host is put in the leader's pack after the install.
    InstallUpgradeUnequipping {
        /// The leader.
        actor: EntityId,
        /// The worn weapon or armour.
        host: ItemId,
        /// The slot: an index into [`UpgradeItemView::slots`].
        slot: u8,
        /// The upgrade item, in a party pack.
        upgrade: ItemId,
    },
    /// (v30) Take the upgrade in slot `slot` of `host` back to the leader's
    /// pack. Same rules as `InstallUpgrade`.
    RemoveUpgrade {
        /// The leader.
        actor: EntityId,
        /// The weapon or armour.
        host: ItemId,
        /// The slot: an index into [`UpgradeItemView::slots`].
        slot: u8,
    },
    /// (v30) Close the upgrade screen. Refused with `NoUpgradeScreen` when
    /// none is open. Admissible while paused.
    CloseUpgradeScreen {
        /// The leader.
        actor: EntityId,
    },
    /// (v44) Make one item from a recipe at the open station (KotOR II item
    /// creation, ADR-0065): spends the recipe's cost from the party pack's
    /// components (workbench) or chemicals (lab station) and puts the item
    /// in the pack. Acts at once and queues nothing; refused with
    /// `NoUpgradeScreen` unless the upgrade screen is open and with
    /// `CannotCraft` otherwise. Admissible while paused.
    CraftItem {
        /// The leader.
        actor: EntityId,
        /// The recipe: a row of `itemcreate.2da`
        /// ([`CraftRecipeView::recipe`]).
        recipe: u16,
    },
    /// (v44) Break one unit of a party-pack item down into components
    /// (workbench) or chemicals (lab station) (ADR-0065). Same rules as
    /// `CraftItem`.
    BreakDownItem {
        /// The leader.
        actor: EntityId,
        /// The item, in a party pack ([`CraftBreakdownView::item`]).
        item: ItemId,
    },
    /// (v30) Choose the side deck for the next Pazaak match (ADR-0043
    /// amendment 1): `Some(cards)` (1 to 10 cards, each one the party holds,
    /// a stack counted once per unit) or `None` for the default (the first ten
    /// cards held). Accepted while no match is open (the choice stays for the
    /// matches that follow) and in the wager stage; refused once the hands are
    /// dealt. Acts at once, admissible while paused.
    PazaakSideDeck {
        /// The chosen cards, or `None` to play the default.
        cards: Option<Vec<PazaakCard>>,
    },
    /// (v30) Set the stake of the Pazaak match that waits for one (ADR-0043):
    /// `0..=` the smaller of the call's maximum and the party's credits. The
    /// match starts. Acts at once, admissible while paused.
    PazaakWager {
        /// The credits staked.
        amount: u32,
    },
    /// (v30) Play one card of the hand on the player's turn (once per turn;
    /// each hand card once per match). A flip, tiebreaker or variable card is
    /// played as a plus or a minus card by `minus`, and a variable card counts
    /// 2 instead of 1 by `two`; the other kinds ignore both.
    PazaakPlayCard {
        /// The hand slot (`0..4`).
        hand_index: u8,
        /// The card counts minus.
        minus: bool,
        /// (v53) A variable card counts 2.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        two: bool,
    },
    /// (v30) End the player's turn with the table as it is.
    PazaakEndTurn,
    /// (v30) Stand: the player takes no more cards this set.
    PazaakStand,
    /// (v30) Give the match up: a loss, the stake is paid.
    PazaakQuit,
    /// (v36, ADR-0049) The held input of a real minigame: `steer` in
    /// `-1000..=1000` (negative left) and whether fire is held. A persistent
    /// intent, sent on change; it stays until changed. Admissible while
    /// paused, so a key released during a pause is not stale.
    MinigameInput {
        /// Steering, thousandths of full deflection.
        steer: i16,
        /// Fire is held: the guns, and the gear shift of a race.
        fire: bool,
        /// (v48) Jump is held (the KotOR II swoop race; nothing in a game
        /// whose player has no jump script).
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        jump: bool,
    },
    /// (v36, ADR-0049) Aim delta of the turret in thousandths of a degree.
    /// The deltas of one tick are summed. Not admissible while paused.
    MinigameAim {
        /// Change of the first aim axis, in thousandths of a degree.
        x_mdeg: i32,
        /// Change of the second aim axis, in thousandths of a degree.
        z_mdeg: i32,
    },
    /// (67c, ADR-0024 amendment 7) Enter or leave stealth mode. Acts at once
    /// and queues nothing; leaving is never refused, entering is refused with
    /// `CannotStealth`. Admissible while paused.
    SetStealth {
        /// The actor (must be the leader).
        actor: EntityId,
        /// Stealth mode on or off.
        enabled: bool,
    },
    /// (69a, v31, ADR-0027 amendment 8) The party rests: every living
    /// member's hit points and Force points are restored. Acts at once and
    /// queues nothing; refused with `CannotRest` in combat, with a hostile
    /// in sight, in an area that forbids it, outside the world context, and
    /// when every member is down. Not admissible while paused. A Cotoroid
    /// addition: the original has no rest command.
    Rest,
    /// (66a, ADR-0022 amendment 12) `Attack` with an attack mode for its
    /// first round: the leader approaches and fights as for `Attack`, and
    /// the first round it starts uses `mode` at the highest rank of the
    /// mode's feat chain the actor has (Flurry, Rapid Shot, Power Attack,
    /// Critical Strike, Sniper Shot, Power Blast); later rounds are
    /// ordinary. Refused `CannotAttack(ModeUnavailable)` when the actor has
    /// no rank of the mode or its weapon is of the wrong kind (melee modes
    /// need a melee weapon, ranged modes a ranged one). Same class, checks
    /// and paused-table row as `Attack`.
    ModeAttack {
        /// The actor (must be the leader).
        actor: EntityId,
        /// The creature attacked.
        target: EntityId,
        /// The mode of the first round.
        mode: AttackMode,
        /// Replace the actor's queue, or join its end.
        queue: QueueMode,
    },
    /// (v35, ADR-0047) Remove one order of a party member, or all of them
    /// (`None`). An order no longer on the list is not an error: it may have
    /// started in the meantime. Admissible while paused.
    ClearOrders {
        /// Whose orders.
        actor: EntityId,
        /// The order's action id, or `None` for all.
        action: Option<ActionId>,
    },
    /// (provisional) Rapid transit from the map screen: run the
    /// content script `k_sup_gohawk` (the button's script, ADR-0048
    /// amendment 2). Acts at once and queues nothing; the script, not the
    /// core, decides the destination (it usually starts a module). Refused
    /// with `CannotTransit`: outside the world context, while input is
    /// locked, when no script has shown the return button
    /// (`SetReturnStrref`), when the area is unescapable, and when the
    /// content has no `k_sup_gohawk`. Admissible while paused.
    RapidTransit,
    /// (provisional) The map screen opened: run the content script
    /// `k_sup_guiopen`, which shows or hides the return button
    /// (`SetReturnStrref`) for this opening (ADR-0048 amendment 1). Acts at
    /// once, queues nothing, refuses nothing but a non-world context
    /// (`CannotTransit(NotInWorld)`); a missing script does nothing. The
    /// frontend sends it each time the map opens and reads the button from the
    /// next snapshot. Admissible while paused.
    MapOpened,
    /// Set the game difficulty. Acts at once and queues nothing; the
    /// setting takes effect for damage applied after it. Accepted at any time,
    /// in a conversation, in combat, under any input lock and while paused:
    /// the original lets the player change it in the options mid-game. Never
    /// refused.
    SetDifficulty {
        /// The new setting.
        difficulty: Difficulty,
    },
    /// (ADR-0056) Set how the party's companions choose their combat
    /// actions. Acts at once and queues nothing; the setting takes effect for
    /// the next combat choice a companion's script makes. Accepted at any
    /// time, like [`CoreCommand::SetDifficulty`]: in a conversation, in
    /// combat, under any input lock and while paused. Never refused.
    SetPartyTactics {
        /// The new setting.
        tactics: PartyTactics,
    },
    /// (ADR-0056 decision 13) Set the stance of one party member: how the
    /// tactician weighs its choices under [`PartyTactics::Smart`] (Classic
    /// ignores it). Acts at once and queues nothing; the stance is kept per
    /// companion (its party-table slot, the player character as itself), so
    /// it survives leaving and rejoining the party. Accepted at any time, like
    /// [`CoreCommand::SetPartyTactics`]; refused (`UnknownEntity`,
    /// `NotInParty`) only for a creature that is not a party member with a
    /// slot of its own (or the player character).
    SetPartyStance {
        /// The party member.
        member: EntityId,
        /// The new stance.
        stance: PartyStance,
    },
    /// (ADR-0056 decision 13) Set whether creatures hostile to the party
    /// make their combat choices with the core's tactician. Acts at once and
    /// queues nothing; accepted at any time, like
    /// [`CoreCommand::SetPartyTactics`]. Never refused.
    SetEnemyTactics {
        /// The new setting.
        tactics: EnemyTactics,
    },
    /// (ADR-0056 decision 17, within v42) Set which pack items a companion's AI
    /// may use (healing items, buff items). Acts at once and queues nothing;
    /// accepted at any time, like [`CoreCommand::SetEnemyTactics`]. Never
    /// refused.
    SetCompanionItems {
        /// The new setting.
        items: CompanionItems,
    },
    /// (ADR-0056 decision 14, appended within v40) Set the stance kept for a
    /// party-table slot, whether or not its companion is in the party now:
    /// the party selection screen sets the stance of a companion it is about
    /// to bring. The same store as [`CoreCommand::SetPartyStance`], which
    /// stays the command for the player character. Acts at once and queues
    /// nothing; accepted at any time and while paused; refused
    /// (`CannotChooseParty(UnknownNpc)`) only for an NPC id the party table
    /// does not have.
    SetSlotStance {
        /// The NPC id (the party table slot).
        npc: i32,
        /// The new stance.
        stance: PartyStance,
    },
    /// (v46, ADR-0066) Set the current Force form of a party member (KotOR
    /// II). Acts at once and queues nothing; accepted at any
    /// time and while paused. Setting the form that is current is accepted
    /// and changes nothing. Refused with `UnknownEntity`, `NotInParty` or
    /// `CannotSetForm` (the game has no forms, the number is not a form, or
    /// the creature does not know it).
    SetForm {
        /// The party member.
        creature: EntityId,
        /// The form: a row of `spells.2da` (258 to 268).
        form: i32,
    },
    /// (v46, ADR-0066) Put a part into a slot of the open swoop upgrade
    /// screen. Acts at once; refused with
    /// `NoSwoopUpgradeScreen` unless the screen is open and with
    /// `CannotEquipSwoopPart` otherwise. The part is not consumed.
    EquipSwoopPart {
        /// The slot, 0 to 2 (engine, accelerator, frame).
        slot: i32,
        /// The row of `swoopupgrade.2da` ([`SwoopPartView::row`]).
        row: i32,
    },
    /// (v46, ADR-0066) Close the swoop upgrade screen. Refused with
    /// `NoSwoopUpgradeScreen` when none is open. Admissible while paused.
    CloseSwoopUpgradeScreen,
}

/// (ADR-0056 decision 13) How the tactician weighs one companion's choices
/// under [`PartyTactics::Smart`]. Each stance only changes the tactician's
/// existing numbers (heal threshold, Force-point reserve, whom it buffs,
/// targeting weights, retreat); none adds a behaviour. Classic ignores it.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[non_exhaustive]
pub enum PartyStance {
    /// The tactician's own numbers (phases 1 to 4).
    #[default]
    Balanced,
    /// Damage first: no Force reserve, buffs on itself, finishing blows,
    /// no retreat, heals only the badly hurt.
    Aggressive,
    /// Heals early, buffs others first, holds a larger reserve, prefers
    /// control powers, retreats earlier.
    Support,
    /// Spends little: no packs or stims unless someone is badly hurt, Force
    /// powers only for heals and control, plain attacks.
    Conserve,
}

impl PartyStance {
    /// Every stance, in declaration order.
    pub const ALL: [Self; 4] = [
        Self::Balanced,
        Self::Aggressive,
        Self::Support,
        Self::Conserve,
    ];

    /// Whether this is the default; the wire and saved forms leave it out.
    #[must_use]
    pub const fn is_balanced(&self) -> bool {
        matches!(self, Self::Balanced)
    }

    /// A stable snake-case name (counters, CLI, frontend).
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Balanced => "balanced",
            Self::Aggressive => "aggressive",
            Self::Support => "support",
            Self::Conserve => "conserve",
        }
    }

    /// The stance a name (as [`PartyStance::name`], any case) stands for.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        let name = name.trim().to_ascii_lowercase();
        Self::ALL.into_iter().find(|s| s.name() == name)
    }
}

/// (ADR-0056 decision 13) Whether creatures hostile to the party use the
/// core's tactician (phases 1 and 2: attack modes by expected value, powers
/// valued by what their scripts do, no friendly fire on their own allies).
/// The core's own value and the player-facing default are both Classic.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[non_exhaustive]
pub enum EnemyTactics {
    /// The content's AI scripts decide alone, as in the original game.
    #[default]
    Classic,
    /// The scripts still run; the core's tactician then makes a hostile
    /// creature's combat choice.
    Smart,
}

impl EnemyTactics {
    /// Whether this is the default; the wire and saved forms leave it out.
    #[must_use]
    pub const fn is_classic(&self) -> bool {
        matches!(self, Self::Classic)
    }

    /// A stable snake-case name (counters, CLI, frontend settings).
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Classic => "classic",
            Self::Smart => "smart",
        }
    }

    /// The setting a name (as [`EnemyTactics::name`], any case) stands for.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "classic" => Some(Self::Classic),
            "smart" => Some(Self::Smart),
            _ => None,
        }
    }
}

/// (ADR-0056 decision 17, within v42) Which of the party's pack items a companion
/// (a party member that is not the leader) may use of its own accord, under
/// either party tactics: the content's AI scripts and the core's tactician
/// are offered only those. Both are on by default, as in the original game;
/// one turned off keeps those items for the player.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct CompanionItems {
    /// Healing items (medpacs, droid repair kits). Left out while on.
    #[serde(default = "companion_items_on", skip_serializing_if = "is_on")]
    pub healing: bool,
    /// Other friendly items (shields, stims, adrenals). Left out while on.
    #[serde(default = "companion_items_on", skip_serializing_if = "is_on")]
    pub buffs: bool,
}

const fn companion_items_on() -> bool {
    true
}

#[allow(clippy::trivially_copy_pass_by_ref)]
const fn is_on(v: &bool) -> bool {
    *v
}

impl Default for CompanionItems {
    fn default() -> Self {
        Self {
            healing: true,
            buffs: true,
        }
    }
}

impl CompanionItems {
    /// Whether both are on (the default); the wire and saved forms leave it
    /// out.
    #[must_use]
    pub const fn is_default(&self) -> bool {
        self.healing && self.buffs
    }
}

/// (ADR-0056 decision 13) A party member's stance, as the snapshot reports
/// it (only members whose stance is not Balanced).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PartyStanceView {
    /// The party member.
    pub member: EntityId,
    /// Its stance.
    pub stance: PartyStance,
}

/// (ADR-0056 decision 13) What the tactician decided for a companion and the
/// companion is carrying out now, read from the action at the head of its
/// queue. Presentation only: never in a hash or a save.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum PartyIntent {
    /// Attacking `target`, with the attack mode of `feat` (`None`: plain).
    Attack {
        /// The foe.
        target: EntityId,
        /// The mode's feat row (`feat.2da`).
        feat: Option<i32>,
    },
    /// Closing in on `target` to join the party's fight (an attack whose
    /// first round has not begun, by a companion not yet in combat).
    Join {
        /// The foe.
        target: EntityId,
    },
    /// Using the hostile power `power` on `target`.
    Power {
        /// The `spells.2da` row.
        power: i32,
        /// What it is aimed at (`None`: a place).
        target: Option<EntityId>,
        /// The item it is used from (a worn item's power).
        item: Option<ItemId>,
    },
    /// Healing `target` with `power` (a Force power, a special ability, or a
    /// pack when `item` is set).
    Heal {
        /// The `spells.2da` row.
        power: i32,
        /// The member healed.
        target: Option<EntityId>,
        /// The pack used.
        item: Option<ItemId>,
    },
    /// Strengthening `target` with `power` (a buff; a stim when `item` is set).
    Buff {
        /// The `spells.2da` row.
        power: i32,
        /// The member buffed.
        target: Option<EntityId>,
        /// The item used.
        item: Option<ItemId>,
    },
    /// Falling back, badly hurt (ADR-0056 decision 11.4).
    Retreat,
}

/// (ADR-0056 decision 13) A companion's intent, as the snapshot reports it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PartyIntentView {
    /// The companion.
    pub member: EntityId,
    /// What it is doing.
    pub intent: PartyIntent,
}

/// (ADR-0056) How the party's companions (the members that are not the
/// leader) make their combat choices.
///
/// The core's own value, for a world that never received
/// [`CoreCommand::SetPartyTactics`], is [`PartyTactics::Classic`]: headless
/// runs, tests, replays and the canon chain keep their outcomes. The
/// player-facing default is [`PartyTactics::Smart`]: the frontend's settings
/// send it to every world it creates or restores.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[non_exhaustive]
pub enum PartyTactics {
    /// The content's AI scripts decide alone, as in the original game.
    #[default]
    Classic,
    /// The content's scripts still run; the core's tactician then replaces a
    /// companion's combat choice with the one it expects to do best.
    Smart,
}

impl PartyTactics {
    /// Whether this is the core's own value; the wire and saved forms leave
    /// it out.
    #[must_use]
    pub const fn is_classic(&self) -> bool {
        matches!(self, Self::Classic)
    }

    /// A stable snake-case name (counters, CLI, frontend settings).
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Classic => "classic",
            Self::Smart => "smart",
        }
    }

    /// The setting a name (as [`PartyTactics::name`], any case) stands for.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "classic" => Some(Self::Classic),
            "smart" => Some(Self::Smart),
            _ => None,
        }
    }
}

/// The game difficulty. It changes only the damage an active-party
/// creature receives (see `cotoroid-core`'s `combat::damage`); enemy hit points
/// and attack rolls do not change. Normal is the default.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[non_exhaustive]
pub enum Difficulty {
    /// Party damage is halved (row 0 of `difficultyopt.2da`).
    Easy,
    /// Party damage is unchanged (row 1).
    #[default]
    Normal,
    /// Party damage is one and a half times (row 2).
    Difficult,
}

impl Difficulty {
    /// Whether this is the default; the wire and saved forms leave it out.
    #[must_use]
    pub const fn is_normal(&self) -> bool {
        matches!(self, Self::Normal)
    }

    /// The row of `difficultyopt.2da` this setting reads.
    #[must_use]
    pub const fn table_row(self) -> usize {
        match self {
            Self::Easy => 0,
            Self::Normal => 1,
            Self::Difficult => 2,
        }
    }

    /// A stable snake-case name (counters, CLI).
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Easy => "easy",
            Self::Normal => "normal",
            Self::Difficult => "difficult",
        }
    }

    /// The setting a name (as [`Difficulty::name`], any case) stands for.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "easy" => Some(Self::Easy),
            "normal" => Some(Self::Normal),
            "difficult" => Some(Self::Difficult),
            _ => None,
        }
    }
}

/// (66a, ADR-0022 amendment 12) The six attack modes. Each is a chain of
/// three feats (`feat.2da` `successor`); the rank is the place in the
/// chain. All their numbers are provisional.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum AttackMode {
    /// Melee: one more attack, a penalty to every attack and to defence.
    Flurry,
    /// Ranged: one more attack, a penalty to every attack.
    RapidShot,
    /// Melee: an attack penalty for a damage bonus.
    PowerAttack,
    /// Melee: a wider critical threat range, a defence penalty.
    CriticalStrike,
    /// Ranged: a wider critical threat range, a defence penalty.
    SniperShot,
    /// Ranged: an attack penalty for a damage bonus.
    PowerBlast,
}

impl AttackMode {
    /// Every mode, in declaration order.
    pub const ALL: [Self; 6] = [
        Self::Flurry,
        Self::RapidShot,
        Self::PowerAttack,
        Self::CriticalStrike,
        Self::SniperShot,
        Self::PowerBlast,
    ];

    /// Whether the mode needs a ranged weapon (else a melee one).
    #[must_use]
    pub const fn ranged(self) -> bool {
        matches!(self, Self::RapidShot | Self::SniperShot | Self::PowerBlast)
    }
}

/// (v25) Why `ChoosePlanet` refuses (ADR-0040), in check order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum PlanetRefusal {
    /// The number is not a row of the planet table.
    UnknownPlanet,
    /// The planet is not available: the map does not draw it.
    NotAvailable,
    /// The planet is drawn but not selectable (locked out).
    NotSelectable,
    /// The planet is the one the map opened on (the party is there).
    AlreadyThere,
}

/// (v11) Why `ChooseParty` or `CancelPartySelection` refuses (ADR-0027
/// amendment 1), in check order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum PartyChoiceRefusal {
    /// An NPC id is not in the party table (or is not an available NPC).
    UnknownNpc,
    /// The NPC is in the table but not selectable (`SetNPCSelectability`).
    NotSelectable,
    /// The same NPC id is named twice.
    Duplicate,
    /// More NPCs are named than the party holds besides the player.
    TooMany,
    /// A forced NPC is not among the picks.
    ForcedMissing,
    /// `CancelPartySelection` while an NPC is forced.
    ForcedCannotCancel,
}

/// (v10) The picks of a [`CoreCommand::LevelUp`] (ADR-0026 amendment 1).
/// Everything is a table row number, so the value is replayable text.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LevelUpChoices {
    /// The class (a row of `classes.2da`) the level is taken in; `None`
    /// takes the policy's class (the last class of the actor's list).
    pub class: Option<i32>,
    /// Skill ranks bought: `(skill row, ranks)` in order.
    pub skills: Vec<(i32, u32)>,
    /// Feats chosen (`feat.2da` rows); each takes a regular pick if it
    /// can, else a bonus pick.
    pub feats: Vec<i32>,
    /// Force powers chosen (`spells.2da` rows).
    pub powers: Vec<i32>,
    /// After the named picks, spend whatever is left by the automatic
    /// policy (skill points, feat picks, power picks, ability points).
    pub fill_automatic: bool,
    /// (v21) Ability-score points spent: `(ability, points)` with the
    /// ability numbered as `ABILITY_*` (0 strength to 5 charisma). A level
    /// grants points only at the levels the rules tables name
    /// ([`LevelUpOptionsView::ability_points`]); points not spent are lost.
    /// Absent from the encoding while empty.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub abilities: Vec<(u8, u32)>,
}

/// (v10) Why `LevelUp` refuses (ADR-0026 amendment 1), in check order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum LevelUpRefusal {
    /// The actor has no creature sheet.
    NotACreature,
    /// The actor is dead.
    Dead,
    /// The world has no rules tables (a synthetic world).
    NoRules,
    /// The actor is at the level cap of the tables.
    AtLevelCap,
    /// The experience table does not give the actor a higher level.
    NoPendingLevel,
    /// The class is not a row of `classes.2da`, or is not a class a
    /// character can take (`playerclass` is 0), or the actor already holds
    /// three classes and the class is a fourth.
    BadClass,
    /// A skill pick names a skill row that does not exist, cannot be
    /// trained by the class, or lifts a rank past the cap.
    BadSkill,
    /// The skill picks cost more than the points available.
    NotEnoughSkillPoints,
    /// A feat pick names a feat that is not selectable by the class, is
    /// held already, has unmet prerequisites, or there is no pick left.
    BadFeat,
    /// A power pick is not a power the class can learn now, is known
    /// already, or there is no pick left.
    BadPower,
    /// (v21) An ability pick names an ability outside 0 to 5, or the picks
    /// spend more ability points than the level grants. Checked last.
    BadAbility,
}

impl CoreCommand {
    /// The command's class, which lock scopes name (ADR-0014 decision 2).
    /// `Wait` has none, so no lock blocks it.
    #[must_use]
    pub const fn class(&self) -> Option<CommandClass> {
        match self {
            Self::MoveIntent { .. } | Self::Steer { .. } => Some(CommandClass::Movement),
            Self::SelectReply { .. } | Self::SkipNode { .. } | Self::AbortConversation { .. } => {
                Some(CommandClass::Dialogue)
            }
            Self::Interact { .. }
            | Self::Attack { .. }
            | Self::ModeAttack { .. }
            | Self::UseItem { .. }
            | Self::UseItemAt { .. }
            | Self::CastPower { .. }
            | Self::UseSkill { .. }
            | Self::SetStealth { .. }
            | Self::DisarmTrap { .. }
            | Self::RecoverTrap { .. }
            | Self::SetTrap { .. }
            | Self::AttachMine { .. }
            | Self::Security { .. }
            | Self::Bash { .. }
            | Self::PutItem { .. }
            | Self::TakeItem { .. }
            | Self::TakeAll { .. }
            | Self::CloseContainer { .. }
            | Self::Equip { .. }
            | Self::Unequip { .. }
            | Self::Buy { .. }
            | Self::Sell { .. }
            | Self::CloseStore { .. } => Some(CommandClass::Interaction),
            Self::SetLeader { .. } => Some(CommandClass::Party),
            Self::Wait
            | Self::LevelUp { .. }
            | Self::ChooseParty { .. }
            | Self::CancelPartySelection
            | Self::ChoosePlanet { .. }
            | Self::CancelGalaxyMap
            | Self::InstallUpgrade { .. }
            | Self::InstallUpgradeUnequipping { .. }
            | Self::RemoveUpgrade { .. }
            | Self::CloseUpgradeScreen { .. }
            | Self::CraftItem { .. }
            | Self::BreakDownItem { .. }
            | Self::PazaakSideDeck { .. }
            | Self::PazaakWager { .. }
            | Self::PazaakPlayCard { .. }
            | Self::PazaakEndTurn
            | Self::PazaakStand
            | Self::PazaakQuit
            | Self::MinigameInput { .. }
            | Self::MinigameAim { .. }
            | Self::ClearOrders { .. }
            | Self::RapidTransit
            | Self::MapOpened
            | Self::SetDifficulty { .. }
            | Self::SetPartyTactics { .. }
            | Self::SetPartyStance { .. }
            | Self::SetSlotStance { .. }
            | Self::SetEnemyTactics { .. }
            | Self::SetCompanionItems { .. }
            | Self::SetForm { .. }
            | Self::EquipSwoopPart { .. }
            | Self::CloseSwoopUpgradeScreen
            | Self::Rest => None,
        }
    }

    /// The paused-command table of ADR-0013 decision 6: whether the
    /// command may be applied while the game is paused (`World::apply`,
    /// Phase 3). Queueing with `QueueMode::Append` is admissible
    /// (`Interact`, ADR-0020; `Attack`, ADR-0022); `Steer`, `MoveIntent`,
    /// `Wait` and the dialogue commands are not (ADR-0018 decision 4).
    /// Since ADR-0013 decision 6, amendment 2, the `Replace`
    /// form of a queueing command is admissible too: it does exactly what
    /// the same command does on the first unpaused tick (a committed round
    /// is deferred to its end). Each new command adds its row here in the
    /// change that adds it.
    #[must_use]
    pub const fn admissible_while_paused(&self) -> bool {
        match self {
            // The queue mode does not matter: `Append` and `Replace` both
            // run through the same phase 1 as in a step.
            Self::Interact { .. }
            | Self::Attack { .. }
            | Self::ModeAttack { .. }
            | Self::UseItem { .. }
            | Self::UseItemAt { .. }
            | Self::CastPower { .. }
            | Self::UseSkill { .. }
            | Self::SetStealth { .. }
            | Self::DisarmTrap { .. }
            | Self::RecoverTrap { .. }
            | Self::SetTrap { .. }
            | Self::AttachMine { .. }
            | Self::Security { .. }
            | Self::Bash { .. } => true,
            // Switching characters is allowed while paused (ADR-0027).
            Self::SetLeader { .. } => true,
            // (v35) Taking back a plan is what a pause is for (ADR-0047).
            Self::ClearOrders { .. } => true,
            // The map screen holds the clock; its button acts at once.
            Self::RapidTransit | Self::MapOpened => true,
            // The options screen can be open over a paused game.
            Self::SetDifficulty { .. } => true,
            // (ADR-0056) Likewise the party tactics setting.
            Self::SetPartyTactics { .. } => true,
            // (ADR-0056 decision 13) Likewise a stance and the enemy setting.
            Self::SetPartyStance { .. }
            | Self::SetSlotStance { .. }
            | Self::SetEnemyTactics { .. }
            | Self::SetCompanionItems { .. }
            | Self::SetForm { .. }
            | Self::EquipSwoopPart { .. }
            | Self::CloseSwoopUpgradeScreen => true,
            // (v9) Item commands act at once and queue nothing; the original
            // lets the player manage items while paused (ADR-0025
            // amendment 1).
            Self::TakeItem { .. }
            | Self::PutItem { .. }
            | Self::CloseContainer { .. }
            | Self::TakeAll { .. }
            | Self::Equip { .. }
            | Self::Unequip { .. }
            | Self::Buy { .. }
            | Self::Sell { .. }
            | Self::CloseStore { .. } => true,
            // (v10) A level is taken at once and queues nothing.
            Self::LevelUp { .. } => true,
            // (v11) The screen answers at once and queues nothing.
            Self::ChooseParty { .. } | Self::CancelPartySelection => true,
            // (v25) The galaxy map answers at once and queues nothing.
            Self::ChoosePlanet { .. } | Self::CancelGalaxyMap => true,
            // (v30) The upgrade screen answers at once and queues nothing.
            Self::InstallUpgrade { .. }
            | Self::InstallUpgradeUnequipping { .. }
            | Self::RemoveUpgrade { .. }
            | Self::CloseUpgradeScreen { .. }
            | Self::CraftItem { .. }
            | Self::BreakDownItem { .. }
            | Self::PazaakSideDeck { .. }
            | Self::PazaakWager { .. }
            | Self::PazaakPlayCard { .. }
            | Self::PazaakEndTurn
            | Self::PazaakStand
            | Self::PazaakQuit
            | Self::MinigameInput { .. } => true,
            // (v31) A rest passes no time but is not a pause activity.
            Self::Rest
            | Self::MinigameAim { .. }
            | Self::MoveIntent { .. }
            | Self::Wait
            | Self::Steer { .. }
            | Self::SelectReply { .. }
            | Self::SkipNode { .. }
            | Self::AbortConversation { .. } => false,
        }
    }
}

/// Why a command was rejected. State is unchanged when a command is rejected.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum RejectReason {
    /// The command named an entity that does not exist (or a stale handle).
    UnknownEntity,
    /// The target position lies outside the permitted world bounds.
    TargetOutOfBounds,
    /// The core does not understand this command.
    UnsupportedCommand,
    /// (v2) The world has a walkmesh and the target is not on a walkable face.
    TargetOffMesh,
    /// (v2) The entity to move is not standing on a walkable face, so no path
    /// can start from it.
    EntityOffMesh,
    /// (v2) Start and target are on the walkmesh but not connected.
    Unreachable,
    /// (v2) The entity's kind cannot move (doors, placeables, triggers, ...).
    NotMovable,
    /// (v3) A script made the entity not commandable (`SetCommandable`).
    NotCommandable,
    /// (v5) The actor is not in the party (ADR-0014 decision 3).
    NotInParty,
    /// (v5) The command needs direct control and the actor is not the
    /// leader.
    NotLeader,
    /// (v5) An active lock whose scope contains the command's class blocks
    /// it.
    InputLocked(LockKind),
    /// (v5) The current play context does not permit this command.
    WrongContext,
    /// (v6) A dialogue command while no conversation is in progress (the
    /// `World` row of the context table, ADR-0018).
    NoConversation,
    /// (v6) `SelectReply` while the current entry is still being spoken,
    /// or for a bark: no reply is offered yet.
    NotAwaitingReply,
    /// (v6) The command names a node that is not the current one, or an
    /// earlier dialogue command of the same batch already acts on it.
    StaleNode,
    /// (v6) The reply index is not below the number of offered replies.
    NoSuchReply,
    /// (v6) `SkipNode` for a conversation that is not skippable, or after
    /// the line has ended.
    NotSkippable,
    /// (v6) The conversation is paused (`ActionPauseConversation`).
    DialoguePaused,
    /// (v7) The command's target (not its actor) does not exist.
    UnknownTarget,
    /// (v7) The target offers no default action to the actor now
    /// (ADR-0020).
    CannotInteract(Unavailable),
    /// (v8) The target cannot be attacked by the actor now (ADR-0022).
    CannotAttack(AttackRefusal),
    /// (v8) The actor is dead (ADR-0022; checked after the leader check,
    /// ADR-0014 decision 3).
    ActorDead,
    /// (v8) `World::apply` (tactical pause) refuses a command outside the
    /// paused-command table, [`CoreCommand::admissible_while_paused`]
    /// (ADR-0013 decision 6).
    NotWhilePaused,
    /// (v9) `TakeItem` or `TakeAll` refused (ADR-0025 amendment 1).
    CannotTake(TakeRefusal),
    /// (v9) `Equip` or `Unequip` refused (ADR-0025 amendment 1).
    CannotEquip(EquipRefusal),
    /// (v10) `LevelUp` refused (ADR-0026 amendment 1).
    CannotLevelUp(LevelUpRefusal),
    /// (v35) The actor's order list is full (ADR-0047).
    OrdersFull,
    /// (v11) `UseItem` refused (ADR-0030).
    CannotUse(UseRefusal),
    /// (v11) `CastPower` refused (ADR-0030).
    CannotCast(CastRefusal),
    /// (v11) `Security` or `Bash` refused (ADR-0030).
    CannotUnlock(LockRefusal),
    /// (v28) `UseSkill` refused (ADR-0042).
    CannotUseSkill(SkillRefusal),
    /// (v29) `DisarmTrap`, `RecoverTrap` or `SetTrap` refused (ADR-0030
    /// amendment 3).
    CannotTrap(TrapRefusal),
    /// (v11) `ChooseParty` or `CancelPartySelection` while no party selection
    /// screen is open (ADR-0027 amendment 1).
    NoPartySelection,
    /// (v11) `ChooseParty` or `CancelPartySelection` refused (ADR-0027
    /// amendment 1).
    CannotChooseParty(PartyChoiceRefusal),
    /// (v19) `Buy` or `Sell` refused (ADR-0037).
    CannotTrade(TradeRefusal),
    /// (v25) `ChoosePlanet` or `CancelGalaxyMap` while no galaxy map is open
    /// (ADR-0040).
    NoGalaxyMap,
    /// (v25) `ChoosePlanet` refused (ADR-0040).
    CannotChoosePlanet(PlanetRefusal),
    /// (v30) A `Pazaak*` command while no Pazaak match is open (ADR-0043).
    NoPazaakMatch,
    /// (v30) A `Pazaak*` command refused (ADR-0043).
    CannotPlayPazaak(PazaakRefusal),
    /// (v36) A `Minigame*` command while no real minigame session is open
    /// (ADR-0049).
    NoMinigame,
    /// (v36) A `Minigame*` command refused (ADR-0049).
    CannotPlayMinigame(MinigameRefusal),
    /// (67c) `SetStealth` refused (ADR-0024 amendment 7).
    CannotStealth(StealthRefusal),
    /// (v31) `Rest` refused (ADR-0027 amendment 8).
    CannotRest(RestRefusal),
    /// (v30) `InstallUpgrade`, `RemoveUpgrade` or `CloseUpgradeScreen` while
    /// no upgrade screen is open (ADR-0030 amendment 5).
    NoUpgradeScreen,
    /// (v30) `InstallUpgrade` or `RemoveUpgrade` refused (ADR-0030
    /// amendment 5).
    CannotUpgrade(UpgradeRefusal),
    /// `RapidTransit` refused (ADR-0048 amendment 1).
    CannotTransit(TransitRefusal),
    /// (v44) `CraftItem` or `BreakDownItem` refused (ADR-0065).
    CannotCraft(CraftRefusal),
    /// (v46) `EquipSwoopPart` or `CloseSwoopUpgradeScreen` while no swoop
    /// upgrade screen is open (ADR-0066).
    NoSwoopUpgradeScreen,
    /// (v46) `EquipSwoopPart` refused (ADR-0066).
    CannotEquipSwoopPart(SwoopPartRefusal),
    /// (v46) `SetForm` refused (ADR-0066).
    CannotSetForm(FormRefusal),
}

// ---- (v8) combat (ADR-0022) ----------------------------------------------------

/// (v8) Why `Attack` refuses its target (ADR-0022), in check order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum AttackRefusal {
    /// The actor names itself.
    SelfTarget,
    /// The target is not a creature (bashing doors and placeables is not
    /// built).
    NotACreature,
    /// The target is dead.
    Dead,
    /// The target is not hostile to the actor.
    NotHostile,
    /// (66a, ADR-0022 amendment 12) `ModeAttack`: the actor has no rank of
    /// the mode, or its weapon is of the wrong kind for it.
    ModeUnavailable,
}

/// (v8) Where one modifier of an attack roll, a defence or a damage roll
/// comes from (ADR-0016 decision 7, the combat log contract).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum ModifierSource {
    /// The base attack bonus of the class list (`cotoroid-rules`).
    BaseAttackBonus,
    /// The Strength modifier.
    Strength,
    /// The Dexterity modifier.
    Dexterity,
    /// The base defence (10).
    DefenceBase,
    /// The class defence bonus (`acbonus.2da`).
    ClassDefence,
    /// (v9) The base save of the class list (the class saving throw tables).
    ClassSave,
    /// (v9) The Constitution modifier (Fortitude).
    Constitution,
    /// (v9) The Wisdom modifier (Will).
    Wisdom,
    /// (v9) A bonus field of the creature template (`fortbonus`, `refbonus`,
    /// `willbonus`).
    TemplateBonus,
    /// (v9) The effects on the creature (ADR-0026).
    Effect,
    /// (v9) The armour worn in the body slot (`baseitems.2da` `baseac`).
    Armour,
    /// (v9) The template's natural armour (`NaturalAC`).
    NaturalArmour,
    /// (66a) The penalty of an iterative attack (ADR-0022 amendment 12).
    /// No longer produced: KotOR has no iterative attacks
    /// (ADR-0022 amendment 13); kept so that recorded
    /// events still read.
    Iterative,
    /// (66a) The two-weapon penalty of either hand, after the feats.
    TwoWeapon,
    /// (66a) An attack mode's bonus or penalty (attack, damage or the
    /// user's own defence).
    AttackMode,
    /// (v29, 67a) A passive feat: weapon focus (attack), weapon
    /// specialisation (damage).
    Feat,
}

/// (v8) One modifier and its source.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Modifier {
    /// Where it comes from.
    pub source: ModifierSource,
    /// Its value.
    pub value: i32,
}

/// (v8) Where an attack's damage dice and critical range come from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum WeaponSource {
    /// No weapon: the unarmed default.
    Unarmed,
    /// A creature weapon (claw, bite).
    CreatureWeapon,
    /// An equipped item, by its `baseitems.2da` row.
    Item {
        /// The base item row.
        base_item: u32,
    },
    /// A profile a test installed.
    Test,
}

/// (v8) The damage of a hit, as rolled (ADR-0022).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DamageRoll {
    /// Each damage die, in draw order.
    pub dice: Vec<u32>,
    /// Faces of each die.
    pub sides: u32,
    /// The modifiers added to the dice.
    pub modifiers: Vec<Modifier>,
    /// The critical multiplier applied (1 for a normal hit).
    pub multiplier: u32,
    /// `max(1, dice + modifiers) * multiplier`.
    pub total: i32,
    /// The damage type (`DAMAGE_TYPE_*` bits).
    pub damage_type: i32,
}

/// (v8) Why an attack action ended (ADR-0022).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum AttackEndReason {
    /// The target is dead.
    TargetDead,
    /// The target no longer exists.
    TargetGone,
    /// No path gets the actor within weapon range.
    Unreachable,
    /// The actor died.
    ActorDead,
    /// The target is no longer hostile (a player's attack only).
    NotHostile,
    /// (v11) A `Bash` whose object was unlocked meanwhile (ADR-0030).
    NoLongerBashable,
    /// Something else ended it.
    Cancelled(CancelCause),
    /// (v35) An attack given as an order has fought its one round (ADR-0047).
    OrderDone,
}

/// (v8) What dealt damage.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum DamageCause {
    /// A hit of this attack action.
    Attack(ActionId),
    /// A script's `ApplyEffectToObject` with `EffectDamage`.
    Effect,
    /// (v10) A scripted attack of a cutscene (`CutsceneAttack`, ADR-0029).
    Cutscene,
}

/// (v8) Why less damage was applied than dealt.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum DamagePrevented {
    /// The target has its plot flag: it loses no hit points.
    Plot,
    /// The target has its minimum-one-hit-point flag: it stops at 1.
    MinOneHp,
}

/// (v8) What killed a creature.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum DeathCause {
    /// Damage took its hit points to 0.
    Damage,
    /// A script's `ApplyEffectToObject` with `EffectDeath`.
    Effect,
}

// ---- (v17) Combat animation reactions and paired choreography (ADR-0036) --------

/// (v17, ADR-0036) Visual details of a defender's reaction to an attack.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CombatReactionVisual {
    /// Clip name in defender model.
    pub clip: String,
    /// Authoritative start tick of the reaction.
    pub start_tick: Tick,
    /// Duration of the reaction in ticks.
    pub ticks: u64,
    /// Semantic kind of reaction.
    pub kind: ReactionKind,
}

/// (v17, ADR-0036) Category of reaction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum ReactionKind {
    /// Hit reaction (damage animation).
    Damage,
    /// Miss reaction (dodge animation).
    Dodge,
    /// Deflection / weapon clash (parry animation).
    Parry,
}

/// (v17, ADR-0036) Why a defender reaction was skipped.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum ReactionSkippedReason {
    /// Defender is dead or dying.
    Dead,
    /// Defender is staged in an animated conversation.
    Staged,
    /// Defender is busy casting a power.
    BusyCasting,
    /// Defender is busy attacking in a committed round.
    BusyAttacking,
    /// Defender is busy moving.
    BusyMoving,
    /// Defender is busy with an active scripted animation (Action::Animate).
    BusyAnimating,
    /// Another attack on this tick already claimed the defender's visual reaction slot.
    BusyReactionActive,
    /// No mapping row found in 2da tables and generic fallback unavailable.
    MissingMapping,
    /// Reaction clip is absent in defender's model.
    MissingClip,
}

// ---- (v9) effects, saving throws and experience (ADR-0026) ----------------------

/// (v9) The kind of an applied effect (ADR-0026 decision 1). Only the kinds
/// the core models; every other constructor is counted and never reaches a
/// frontend.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum EffectKind {
    /// `EffectHeal`: hit points restored at once (`values`: the amount).
    Heal,
    /// `EffectResurrection`: a dead creature lives again.
    Resurrection,
    /// `EffectDamage` (`values`: amount, damage type, damage power).
    Damage,
    /// `EffectDeath`.
    Death,
    /// `EffectHealForcePoints` (`values`: the amount).
    HealForcePoints,
    /// `EffectDamageForcePoints` (`values`: the amount).
    DamageForcePoints,
    /// `EffectAbilityIncrease` (`values`: ability, amount).
    AbilityIncrease,
    /// `EffectAbilityDecrease` (`values`: ability, amount).
    AbilityDecrease,
    /// `EffectACIncrease` (`values`: amount, `AC_*_BONUS`, damage type).
    DefenceIncrease,
    /// `EffectACDecrease` (`values`: amount, `AC_*_BONUS`, damage type).
    DefenceDecrease,
    /// `EffectAttackIncrease` (`values`: amount, `ATTACK_BONUS_*`).
    AttackIncrease,
    /// `EffectAttackDecrease` (`values`: amount, `ATTACK_BONUS_*`).
    AttackDecrease,
    /// `EffectDamageIncrease` (`values`: amount, damage type).
    DamageIncrease,
    /// `EffectDamageDecrease` (`values`: amount, damage type).
    DamageDecrease,
    /// `EffectSavingThrowIncrease` (`values`: `SAVING_THROW_*`, amount,
    /// `SAVING_THROW_TYPE_*`).
    SavingThrowIncrease,
    /// `EffectSavingThrowDecrease` (as the increase).
    SavingThrowDecrease,
    /// `EffectSkillIncrease` (`values`: skill, amount).
    SkillIncrease,
    /// `EffectSkillDecrease` (`values`: skill, amount).
    SkillDecrease,
    /// `EffectMovementSpeedIncrease` (`values`: the added percent).
    MovementSpeedIncrease,
    /// `EffectMovementSpeedDecrease` (`values`: the removed percent).
    MovementSpeedDecrease,
    /// `EffectTemporaryHitpoints` (`values`: amount, still unspent).
    TemporaryHitPoints,
    /// `EffectTemporaryForcePoints` (`values`: amount, still unspent).
    TemporaryForcePoints,
    /// `EffectParalyze`: cannot act or move.
    Paralyze,
    /// `EffectStunned`: cannot act or move.
    Stunned,
    /// `EffectDroidStun`: cannot act or move.
    DroidStun,
    /// `EffectSleep`: cannot act or move.
    Sleep,
    /// `EffectHorrified`: cannot act or move.
    Horrified,
    /// `EffectCutSceneParalyze`: cannot act or move.
    CutSceneParalyze,
    /// `EffectCutSceneStunned`: cannot act or move.
    CutSceneStunned,
    /// `EffectCutSceneHorrified`: cannot act or move.
    CutSceneHorrified,
    /// (v29, 67a) `EffectPoison` (`values`: the poison type).
    Poison,
    /// (v29, 67a) `EffectImmunity` (`values`: the immunity type).
    Immunity,
    /// (v29, 67a) `EffectDamageResistance` (`values`: damage type, amount,
    /// limit, absorbed so far).
    DamageResistance,
    /// (v29, 67a) `EffectDamageReduction` (`values`: amount, damage power,
    /// limit, absorbed so far).
    DamageReduction,
    /// (v29, 67a) `EffectDamageImmunityIncrease` (`values`: damage type,
    /// percent).
    DamageImmunityIncrease,
    /// (v29, 67a) `EffectDamageImmunityDecrease` (`values`: damage type,
    /// percent).
    DamageImmunityDecrease,
    /// (v29, 67a) `EffectRegenerate` (`values`: amount, interval in ticks).
    Regenerate,
    /// (v29, 67a) `EffectHaste`.
    Haste,
    /// (v29, 67a) `EffectSlow`.
    Slow,
    /// (v29, 67a) `EffectConcealment` (`values`: the percent).
    Concealment,
    /// (v29, 67a) `EffectMissChance` (`values`: the percent).
    MissChance,
    /// (v29, 67a) `EffectDisguise` (`values`: the appearance row;
    /// presentation reads it).
    Disguise,
    /// (v29, 67a) `EffectAssuredHit`.
    AssuredHit,
    /// (v29, 67a) `EffectAssuredDeflection` (`values`: the return flag).
    AssuredDeflection,
    /// (v29, 67a) `EffectInvisibility` (`values`: the invisibility type).
    Invisibility,
    /// (v29, 67a) `EffectTrueSeeing`.
    TrueSeeing,
    /// (v29, 67a) `EffectSeeInvisible`.
    SeeInvisible,
    /// (v29, 67a) `EffectEntangle`: cannot move.
    Entangle,
    /// (v29, 67a) `EffectFrightened`.
    Frightened,
    /// (v29, 67a) `EffectForceResistanceIncrease` (`values`: the value).
    ForceResistanceIncrease,
    /// (v29, 67a) `EffectForceResistanceDecrease` (`values`: the value).
    ForceResistanceDecrease,
    /// (v29, 67a) `EffectSpellImmunity` (`values`: the power row, or the
    /// all-powers constant).
    SpellImmunity,
    /// (v29, 67a) `EffectModifyAttacks` (`values`: extra attacks).
    ModifyAttacks,
    /// (v29, 67a) `EffectChoke`: cannot act or move.
    Choke,
    /// (69c, added without a version bump) `EffectForcePushed`: the
    /// creature is thrown back and knocked down; cannot act or move.
    ForcePushed,
    /// (69c) `EffectForcePushTargeted` (`values`: centre x and y in mm, 1 when
    /// the direct-line test is ignored): as `ForcePushed`, from a place.
    ForcePushTargeted,
    /// (69c) `EffectForceFizzle`: a power fizzled at the hand (a cue; never kept).
    ForceFizzle,
    /// (69c) `EffectForceResisted` (`values`: the index of the source entity,
    /// -1 for none): a power was resisted (a cue; never kept).
    ForceResisted,
    /// (69c) `EffectForceShield` (`values`: `forceshields.2da` row, the damage
    /// types it absorbs, the points it has left).
    ForceShield,
    /// (69c) `EffectLightsaberThrow` (`values`: the entity index of each of
    /// three targets, -1 for none, then the advanced-damage flag; a cue).
    LightsaberThrow,
    /// (69c) `EffectWhirlWind`: lifted and held; cannot act or move.
    WhirlWind,
    /// (69c) `EffectBodyFuel`: a lasting effect; at each combat-round reset while it lasts the holder's ordinary Force points are refilled to the maximum; it takes no hit points.
    BodyFuel,
    /// (69c) `EffectPsychicStatic`: the holder cannot cast Force powers.
    PsychicStatic,
    /// (69c) `EffectBlasterDeflectionIncrease` (`values`: per cent).
    BlasterDeflectionIncrease,
    /// (69c) `EffectBlasterDeflectionDecrease` (`values`: per cent).
    BlasterDeflectionDecrease,
    /// (69c) `EffectConfused`: the holder's attacks often go astray.
    Confused,
    /// (v39, appended; ADR-0026 amendment 14) `EffectVisualEffect` applied as
    /// a temporary or permanent effect to a creature (`values`: the `VFX_*`
    /// number). Kept so that scripts can find and remove it; it changes
    /// nothing in play. Its look is the `VisualEffectOnObject` event that
    /// names this effect as `kept`.
    Visual,
    /// (v39, appended; ADR-0026 amendment 19) `EffectBeam` applied as a
    /// temporary or permanent effect to a creature (`values`: the `VFX_*`
    /// number, the effector's slot index, the `BODY_NODE_*` of the effector,
    /// 1 if it misses). Kept so that scripts can find and remove it; it
    /// changes nothing in play. Its look is the `Beam` event that names this
    /// effect as `kept`.
    Beam,
    /// (v46, appended within the version; ADR-0066) `EffectForceBody`
    /// (KotOR II; `values`: the level, 0 Force Body, 1 Improved, 2 Master):
    /// while it lasts the holder pays part of each Force power's cost in
    /// hit points (`specs/powers.md` section 15).
    ForceBody,
}

/// (v9) How long an effect lasts (`DURATION_TYPE_*`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum EffectDuration {
    /// Applied once; not kept.
    Instant,
    /// Kept until its expiry tick.
    Temporary,
    /// Kept until removed.
    Permanent,
}

/// (v9) Why an effect left a creature.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum EffectEnd {
    /// Its expiry tick came (at the start of that tick).
    Expired,
    /// A script's `RemoveEffect` (of it or of an effect linked with it).
    Removed,
    /// A script's `ClearAllEffects`.
    Cleared,
    /// Its temporary points were spent.
    Depleted,
}

/// (v9) One of the three saving throws.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum SaveKind {
    /// Fortitude.
    Fortitude,
    /// Reflex.
    Reflex,
    /// Will.
    Will,
}

/// (v9) The result of a saving throw (the routines' 0, 1 and 2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum SaveResult {
    /// The roll failed.
    Failed,
    /// The roll succeeded.
    Succeeded,
    /// The creature is immune to the save type.
    Immune,
}

/// A tick-indexed fact produced by the core.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum CoreEvent {
    /// An entity changed position during `tick`.
    EntityMoved {
        /// Tick in which the move happened.
        tick: Tick,
        /// The entity that moved.
        entity: EntityId,
        /// Position before the move.
        from: Position,
        /// Position after the move.
        to: Position,
    },
    /// An entity arrived at its target during `tick`.
    TargetReached {
        /// Tick in which the target was reached.
        tick: Tick,
        /// The entity that arrived.
        entity: EntityId,
    },
    /// (v2) A `MoveIntent` was accepted on a walkmesh world and the core
    /// planned this path. `corners` are the points the entity will walk
    /// through, in order, ending at the (height-snapped) target; the current
    /// position is not included. Emitted once per accepted intent.
    PathPlanned {
        /// Tick in which the path was planned.
        tick: Tick,
        /// The entity that will move.
        entity: EntityId,
        /// The corners of the path.
        corners: Vec<Position>,
    },
    /// (v5) The result of one command (ADR-0013 decision 2): exactly one
    /// per command, in submission order, before any consequence event.
    CommandResult {
        /// Tick of the step that received the command.
        tick: Tick,
        /// The command's id.
        id: CommandId,
        /// What happened.
        outcome: CommandOutcome,
    },
    /// (v5) A steer ended for a reason other than a new `Steer` from the
    /// frontend (ADR-0015 decision 3).
    SteerStopped {
        /// Tick of the stop.
        tick: Tick,
        /// The actor that was steered.
        actor: EntityId,
        /// Why.
        reason: SteerStopReason,
    },
    /// (v3) A script ran: an event hook or a continuation. Emitted once per
    /// run, after the run ends, in run order (a nested run, for example a
    /// user-defined event signalled synchronously, ends and is reported
    /// before the run that started it).
    ScriptRan {
        /// Tick of the run.
        tick: Tick,
        /// The script's resref (lowercase).
        script: String,
        /// `OBJECT_SELF` of the run.
        caller: ScriptObject,
        /// What started the run.
        source: ScriptSource,
        /// How it ended.
        outcome: ScriptOutcome,
        /// Instructions executed.
        instructions: u64,
    },
    /// (v3) A script called an engine routine that the core does not
    /// implement yet. In fallback mode the call returned its type's default
    /// value; in strict mode the script was aborted.
    ScriptActionUnimplemented {
        /// Tick of the call.
        tick: Tick,
        /// The calling script's resref.
        script: String,
        /// The routine's name (from the profile's `nwscript.nss`).
        routine: String,
    },
    /// (v3) A queued continuation or event was discarded without running.
    ContinuationDropped {
        /// Tick in which it was discarded.
        tick: Tick,
        /// The script the continuation belongs to.
        script: String,
        /// Why.
        reason: DropReason,
    },
    /// (v3) The per-tick script budget ran out; `deferred` due runs were
    /// left queued for the next tick (they keep their order).
    ScriptBudgetHit {
        /// Tick of the budget hit.
        tick: Tick,
        /// Runs left in the queue.
        deferred: u32,
    },
    /// (v3) An entity was destroyed (by `DestroyObject`). It is absent from
    /// this and every later snapshot; its handle is stale from now on.
    EntityDestroyed {
        /// Tick of the destruction.
        tick: Tick,
        /// The destroyed entity.
        entity: EntityId,
    },
    /// (v3) A creature (or the player) entered a trigger or encounter polygon.
    TriggerEntered {
        /// Tick of the crossing.
        tick: Tick,
        /// The trigger or encounter.
        trigger: EntityId,
        /// Who entered.
        entity: EntityId,
    },
    /// (v3) A creature (or the player) left a trigger or encounter polygon.
    TriggerExited {
        /// Tick of the crossing.
        tick: Tick,
        /// The trigger or encounter.
        trigger: EntityId,
        /// Who left.
        entity: EntityId,
    },
    /// (v4) A script started an animation on an entity (`ActionPlayAnimation`
    /// when the action reaches the front of the entity's queue,
    /// `PlayAnimation` at once). The core owns the timing (ADR-0012
    /// amendment 1); the frontend plays `animation` on the entity's model if
    /// the model has it and ignores the event otherwise.
    AnimationStarted {
        /// Tick in which the animation starts.
        tick: Tick,
        /// The animated entity.
        entity: EntityId,
        /// The animation's name in the entity's model (lowercase, as in the
        /// MDL and `animations.2da`).
        animation: String,
        /// Play it in a loop (`true`) or once (`false`).
        looping: bool,
        /// Playback speed in thousandths (1000 is normal speed).
        speed_milli: u32,
        /// How long the animation plays, in ticks, counted from `tick`. For a
        /// looping animation without a duration the animation plays until
        /// the next animation starts on the entity (`None`).
        ticks: Option<u64>,
    },
    /// (v6) A conversation started (ADR-0018). Followed by its first
    /// `DialogueNodeEntered`, or by `DialogueEnded` when no starting entry
    /// passes its condition.
    DialogueStarted {
        /// Tick of the start.
        tick: Tick,
        /// The conversation.
        conversation: ConversationId,
        /// The conversation's resref (lowercase).
        dialogue: String,
        /// Its owner (`OBJECT_SELF` of its scripts).
        owner: ScriptObject,
        /// The object addressed (normally the player).
        listener: Option<EntityId>,
        /// Cinematic, computer or bark.
        kind: DialogueKind,
        /// What asked for it.
        source: DialogueStartSource,
    },
    /// (v6) A request to start a conversation was refused; nothing changed
    /// except this event.
    DialogueStartRefused {
        /// Tick of the request.
        tick: Tick,
        /// The requested resref (lowercase; empty when none could be
        /// determined).
        dialogue: String,
        /// The object whose script or action asked.
        caller: ScriptObject,
        /// Why.
        reason: DialogueRefusal,
    },
    /// (v6) The conversation entered an entry (an NPC line). Emitted after
    /// the entry's quest fields, its script and the conditions of its
    /// replies have run (ADR-0018), so `replies` is the offered list.
    DialogueNodeEntered {
        /// Tick of the entry.
        tick: Tick,
        /// The conversation.
        conversation: ConversationId,
        /// The node's identity (dialogue commands name it).
        node: DialogueNodeId,
        /// Index into the conversation's entry list.
        entry: u32,
        /// Who speaks the line.
        speaker: Option<EntityId>,
        /// (v14) The selected voice-over resref (lowercase), when its WAV
        /// header resolved. `Sound` takes precedence over `VO_ResRef`.
        #[serde(default)]
        voice_resref: Option<String>,
        /// (v16) Candidate lip sync resrefs (lowercase, deduplicated, Sound then VO_ResRef).
        #[serde(default)]
        lip_resrefs: Vec<String>,
        /// Who it is addressed to.
        listener: Option<EntityId>,
        /// The line.
        text: DialogueText,
        /// The custom tokens in force for this line, by number
        /// (`SetCustomToken`).
        tokens: Vec<TokenValue>,
        /// The replies whose conditions passed, in list order.
        replies: Vec<ReplyView>,
        /// How long the line is spoken, in ticks.
        ticks: u64,
        /// Where that length came from.
        timing: NodeTiming,
    },
    /// (v14) An accepted `SkipNode` ended the current voice line immediately.
    DialogueNodeSkipped {
        /// Tick.
        tick: Tick,
        /// The conversation.
        conversation: ConversationId,
        /// The skipped node.
        node: DialogueNodeId,
    },
    /// (v6) The current entry's line has ended and its replies are offered:
    /// a `SelectReply` for this node is now accepted.
    DialogueAwaitingReply {
        /// Tick.
        tick: Tick,
        /// The conversation.
        conversation: ConversationId,
        /// The node.
        node: DialogueNodeId,
    },
    /// (v6) A reply was taken: chosen by a `SelectReply`, or taken
    /// automatically (`automatic`: the only offered reply had no text).
    DialogueReplyChosen {
        /// Tick.
        tick: Tick,
        /// The conversation.
        conversation: ConversationId,
        /// The node that was answered.
        node: DialogueNodeId,
        /// Index into the offered replies.
        index: u32,
        /// Index into the conversation's reply list.
        reply: u32,
        /// Taken without a command.
        automatic: bool,
    },
    /// (v6) `ActionPauseConversation` / `ActionResumeConversation` changed
    /// the conversation's pause state.
    DialoguePauseChanged {
        /// Tick.
        tick: Tick,
        /// The conversation.
        conversation: ConversationId,
        /// Paused now.
        paused: bool,
    },
    /// (v6) A camera directive for the conversation (ADR-0014 decision 9):
    /// presentation the core decides and the frontend realises.
    DialogueCamera {
        /// Tick.
        tick: Tick,
        /// The conversation.
        conversation: ConversationId,
        /// The shot.
        shot: CameraShot,
    },
    /// (v6) The conversation ended. Its end or abort script (and the
    /// owner's end-of-dialogue hook) run after this event.
    DialogueEnded {
        /// Tick.
        tick: Tick,
        /// The conversation.
        conversation: ConversationId,
        /// Why.
        reason: DialogueEndReason,
    },
    /// (v6) A dialogue condition script did not return a value: it counts
    /// as false (ADR-0018).
    DialogueConditionFailed {
        /// Tick.
        tick: Tick,
        /// The conversation.
        conversation: ConversationId,
        /// The condition script's resref.
        script: String,
        /// What went wrong.
        failure: ConditionFailure,
    },
    /// (v6) A journal quest changed state (a dialogue node's quest fields,
    /// or `AddJournalQuestEntry` / `RemoveJournalQuestEntry`).
    JournalUpdated {
        /// Tick.
        tick: Tick,
        /// The quest's tag (lowercase).
        quest: String,
        /// The new state (0 when removed).
        state: i32,
        /// The state before (`None`: not in the journal).
        previous: Option<i32>,
        /// What changed it.
        source: JournalSource,
    },
    /// (v7) An interaction acted on its target (ADR-0020): the actor was in
    /// range and faced it. Emitted before the hooks it queued run.
    InteractionCompleted {
        /// Tick.
        tick: Tick,
        /// The interaction's action.
        action: ActionId,
        /// Who acted.
        actor: EntityId,
        /// On what.
        target: EntityId,
        /// The action done.
        act: DefaultAction,
        /// What it did.
        effect: InteractEffect,
        /// Ticks from the action's first step to the act (0: in range at
        /// once).
        approach_ticks: u64,
        /// The target's hooks the act queued (due now), in order.
        hooks: Vec<ScriptHook>,
    },
    /// (v7) An interaction ended without acting (ADR-0020).
    InteractionFailed {
        /// Tick.
        tick: Tick,
        /// The interaction's action.
        action: ActionId,
        /// Its actor.
        actor: EntityId,
        /// Its target.
        target: EntityId,
        /// Why.
        reason: InteractionFailure,
    },
    /// (v7) A door or container opened or closed (ADR-0020). A frontend
    /// plays the matching clip; a closed door blocks, an open one does not (ADR-0015 amendment 4).
    OpenStateChanged {
        /// Tick.
        tick: Tick,
        /// The door or placeable.
        entity: EntityId,
        /// Open now.
        open: bool,
        /// Who opened or closed it.
        by: Option<EntityId>,
    },
    /// (v8) A combat round started and its attack was resolved (ADR-0022):
    /// the natural d20, the attack bonus and the defence with their
    /// modifiers, the critical threat and its confirmation, and the damage
    /// rolled. Every number is drawn from the world's combat dice in a
    /// fixed order. The damage lands at `hit_tick` ([`CoreEvent::Damaged`]);
    /// the round ends at `round_end`.
    AttackResolved {
        /// Tick of the round's start.
        tick: Tick,
        /// The attack action.
        action: ActionId,
        /// Who attacks.
        attacker: EntityId,
        /// Whom.
        target: EntityId,
        /// The round of this action, from 1.
        round: u32,
        /// The natural d20.
        roll: u32,
        /// The attack bonus (the sum of `bonus_modifiers`).
        bonus: i32,
        /// Its modifiers.
        bonus_modifiers: Vec<Modifier>,
        /// The target's defence (the sum of `defence_modifiers`).
        defence: i32,
        /// Its modifiers.
        defence_modifiers: Vec<Modifier>,
        /// The attack hits.
        hit: bool,
        /// The natural roll is in the weapon's threat range and the attack
        /// hits.
        threat: bool,
        /// The confirmation d20 of a threat.
        confirm_roll: Option<u32>,
        /// The threat was confirmed: the damage is multiplied.
        critical: bool,
        /// The damage of a hit.
        damage: Option<DamageRoll>,
        /// Where the dice came from.
        weapon: WeaponSource,
        /// When the damage lands.
        hit_tick: Tick,
        /// The round's last tick.
        round_end: Tick,
        /// (v26) When each shot of a ranged attack leaves the barrel, in
        /// order (its discharge profile; ADR-0022 amendment 11);
        /// empty for a melee attack or a clip with a `hit` event.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        shots: Vec<Tick>,
        /// (v26) The index in `shots` of the shot that carries the roll; its
        /// bolt arrives at `hit_tick`. The other shots are decorative misses.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        roll_shot: Option<u32>,
        /// (added within v39 with no bump, as `attack` was
        /// in 66a) The hand of each shot in `shots`, parallel to it: `true`
        /// the off (left) hand, `false` the main (right) hand. Empty when the
        /// profile has no hand mask (melee, a single weapon, a maskless
        /// profile) and for an older event; a frontend then guesses.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        shot_hands: Vec<bool>,
        /// (66a, ADR-0022 amendment 12) The place of this attack in its
        /// round, from 0: the main hand's first attack, then a mode's extra
        /// attack, the iterative attacks and the off-hand attack, each with
        /// its own event. Left out of the wire form when 0.
        #[serde(default, skip_serializing_if = "is_zero_u32")]
        attack: u32,
        /// (66a) The attack is the off hand's (a second weapon, or the
        /// other end of a double weapon). Left out when false.
        #[serde(default, skip_serializing_if = "is_false")]
        off_hand: bool,
        /// (66a) The attack mode of the round, if one. Left out when none.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        mode: Option<AttackMode>,
        /// (v53; ADR-0022 amendment 43) The bolt
        /// of this attack is sent back to the attacker and arrives one
        /// flight after `hit_tick`. Left out when false.
        #[serde(default, skip_serializing_if = "is_false")]
        bolt_returns: bool,
    },
    /// (66a, ADR-0022 amendment 12) Two creatures about to start their
    /// first rounds against each other in the same tick rolled initiative:
    /// d20 plus the Dexterity modifier each, from a seeded draw; `first`
    /// starts its round now and the other one tick later. Emitted once per
    /// contest.
    InitiativeRolled {
        /// Tick.
        tick: Tick,
        /// One fighter (the lower handle).
        actor: EntityId,
        /// Its d20.
        roll: u32,
        /// Its Dexterity modifier.
        modifier: i32,
        /// The other fighter.
        opponent: EntityId,
        /// Its d20.
        opponent_roll: u32,
        /// Its Dexterity modifier.
        opponent_modifier: i32,
        /// Who acts first.
        first: EntityId,
    },
    /// (v8) A creature took damage (ADR-0022).
    Damaged {
        /// Tick.
        tick: Tick,
        /// The damaged creature.
        target: EntityId,
        /// Who dealt it.
        source: Option<EntityId>,
        /// What dealt it.
        cause: DamageCause,
        /// The damage dealt.
        amount: i32,
        /// Its type (`DAMAGE_TYPE_*` bits).
        damage_type: i32,
        /// The hit points lost.
        applied: i32,
        /// Why `applied` is below `amount`, if it is.
        prevented: Option<DamagePrevented>,
        /// The hit points left.
        hit_points: i32,
    },
    /// (v8) A creature died (ADR-0022). Its queue was cleared and its
    /// `OnDeath` hook is queued due now.
    Died {
        /// Tick.
        tick: Tick,
        /// The dead creature.
        entity: EntityId,
        /// Who killed it.
        killer: Option<EntityId>,
        /// How.
        cause: DeathCause,
    },
    /// (v8) A combat round of an attack action ended; the attacker's
    /// `OnEndCombatRound` hook is queued due now.
    CombatRoundEnded {
        /// Tick (the round's last tick).
        tick: Tick,
        /// The attack action.
        action: ActionId,
        /// The attacker.
        actor: EntityId,
        /// Its target.
        target: EntityId,
        /// The round, from 1.
        round: u32,
    },
    /// (v17, ADR-0036) The presentation plan for a combat round: attacker and defender
    /// animations, durations, impact tick, and reaction selection/skip diagnostics.
    CombatRoundVisual {
        /// Tick in which the attack round started.
        tick: Tick,
        /// The attack action.
        action: ActionId,
        /// The attacker.
        attacker: EntityId,
        /// The target.
        target: EntityId,
        /// The round number, from 1.
        round: u32,
        /// Attacker combat wield code (0..=9).
        attacker_wield: u8,
        /// Defender combat wield code (0..=9).
        defender_wield: u8,
        /// Selected attack animation clip name (lowercase).
        attack_clip: String,
        /// Duration of the attack animation in ticks.
        attack_ticks: u64,
        /// Authoritative hit/impact tick.
        hit_tick: Tick,
        /// The defender's reaction visual, if eligible and available.
        reaction: Option<CombatReactionVisual>,
        /// Why a defender reaction was skipped, if none was scheduled.
        skipped_reaction_reason: Option<ReactionSkippedReason>,
        /// Whether paired melee choreography was used (`c<wield>a1..5`).
        paired: bool,
    },
    /// (v35) An order left its actor's order list without being run
    /// (ADR-0047).
    OrderDropped {
        /// Tick.
        tick: Tick,
        /// The order's action id.
        action: ActionId,
        /// Whose order.
        actor: EntityId,
        /// Why.
        reason: OrderDropReason,
    },
    /// (v35) A party member sees a living hostile that no party member saw
    /// at the last perception pass (ADR-0047). Changes nothing; pausing on
    /// it is the frontend's choice.
    EnemySighted {
        /// Tick of the perception pass.
        tick: Tick,
        /// The hostile.
        hostile: EntityId,
        /// The first party member that sees it.
        observer: EntityId,
        /// No party member saw any living hostile before this pass.
        encounter_start: bool,
    },
    /// (v8) An attack action ended (ADR-0022).
    AttackEnded {
        /// Tick.
        tick: Tick,
        /// The attack action.
        action: ActionId,
        /// The attacker.
        actor: EntityId,
        /// Its target.
        target: EntityId,
        /// Rounds fought.
        rounds: u32,
        /// Why.
        reason: AttackEndReason,
    },
    /// (v8) An accepted `Steer` waits for the actor's committed round to end
    /// (ADR-0015 decision 3): it takes effect at
    /// `until`: the end of the clip for a player's attack (ADR-0047), else
    /// the round's last tick.
    SteerSuppressed {
        /// Tick.
        tick: Tick,
        /// The actor.
        actor: EntityId,
        /// When the steer takes effect.
        until: Tick,
    },
    /// (v8) The world changed module (ADR-0023). Emitted last in the tick
    /// in which the transition was requested; the snapshot returned with it
    /// is the new module's, and every entity handle of the old module is
    /// void. A frontend discards its scene, reads the new
    /// [`ModuleView`] and builds from the snapshot. The player is entity 0
    /// in every module world.
    ModuleChanged {
        /// Tick.
        tick: Tick,
        /// What asked for it.
        source: TransitionSource,
        /// The module left (lowercase).
        from: String,
        /// The module entered (lowercase).
        module: String,
        /// Its area.
        area: String,
        /// The module was restored from its kept state (it had been left
        /// before) rather than loaded from content.
        reentered: bool,
        /// The waypoint tag the player arrived at (lowercase; empty: the
        /// module's entry point).
        waypoint: String,
        /// Where the player stands.
        arrival: Position,
        /// The player's facing.
        facing: Facing,
    },
    /// (v8) A requested module transition did not happen (ADR-0023).
    ModuleTransitionRefused {
        /// Tick.
        tick: Tick,
        /// What asked for it.
        source: TransitionSource,
        /// The module asked for (lowercase).
        module: String,
        /// The waypoint asked for (lowercase; may be empty).
        waypoint: String,
        /// Why.
        reason: TransitionRefusal,
    },
    /// (v9) The leader changed (ADR-0027). The snapshot of the same tick
    /// has the new [`ControlView::leader`]; a frontend moves its camera to
    /// `to`.
    LeaderChanged {
        /// Tick.
        tick: Tick,
        /// The leader before (`None` only when the party was empty).
        from: Option<EntityId>,
        /// The leader now.
        to: EntityId,
        /// What changed it.
        cause: LeaderCause,
    },
    /// (v9) A creature joined the party (ADR-0027). `npc` is the party
    /// table's NPC id; the player is never reported.
    PartyMemberJoined {
        /// Tick.
        tick: Tick,
        /// The new member.
        member: EntityId,
        /// Its NPC id.
        npc: i32,
    },
    /// (v9) A creature left the party (ADR-0027).
    PartyMemberLeft {
        /// Tick.
        tick: Tick,
        /// The former member (it stays in the world unless it was
        /// destroyed).
        member: EntityId,
        /// Its NPC id.
        npc: i32,
        /// Why.
        reason: PartyLeaveReason,
    },
    /// (v9) Solo mode was switched (ADR-0027); the non-leader members stand
    /// still while it is on.
    SoloModeChanged {
        /// Tick.
        tick: Tick,
        /// The new value.
        solo: bool,
    },
    /// (v9) An effect reached a creature (ADR-0026). An instant effect
    /// (`duration` `Instant`) acted at once and is not kept; its
    /// consequences follow (`Damaged`, `Died`, ...). A kept effect stays
    /// until `expires` (temporary) or until it is removed.
    EffectApplied {
        /// Tick.
        tick: Tick,
        /// The creature.
        target: EntityId,
        /// The effect's id (one counter per world, never reused).
        effect: u64,
        /// What it does.
        kind: EffectKind,
        /// Its numbers, in the order the kind documents.
        values: Vec<i32>,
        /// Who applied it (`OBJECT_SELF` of the applying script).
        creator: Option<EntityId>,
        /// The spell id (`-1`: none).
        spell: i32,
        /// How long it lasts.
        duration: EffectDuration,
        /// The tick at whose start it is removed (temporary effects).
        expires: Option<Tick>,
    },
    /// (v9) A kept effect left a creature (ADR-0026).
    EffectRemoved {
        /// Tick.
        tick: Tick,
        /// The creature.
        target: EntityId,
        /// The effect's id.
        effect: u64,
        /// What it did.
        kind: EffectKind,
        /// Why it left.
        reason: EffectEnd,
    },
    /// (v9) A saving throw was rolled (ADR-0026; the combat log contract of
    /// ADR-0016 decision 7). The d20 is drawn from the combat dice.
    SavingThrowRolled {
        /// Tick.
        tick: Tick,
        /// The creature that saves.
        creature: EntityId,
        /// Which save.
        save: SaveKind,
        /// The difficulty.
        dc: i32,
        /// The save type (`SAVING_THROW_TYPE_*`).
        save_type: i32,
        /// The natural d20 (`None` when immune: nothing is drawn).
        roll: Option<u32>,
        /// The save bonus.
        bonus: i32,
        /// Its parts.
        modifiers: Vec<Modifier>,
        /// The result.
        result: SaveResult,
    },
    /// (v38, ADR-0052) The player's alignment or mastery changed.
    AlignmentChanged {
        /// Tick.
        tick: Tick,
        /// The player.
        creature: EntityId,
        /// The value now, 0 (dark) to 100 (light).
        alignment: i32,
        /// The change; 0 when only the mastery changed (a class change at an
        /// end of the scale).
        change: i32,
        /// The mastery just reached.
        mastery_gained: Option<AlignmentMastery>,
        /// The mastery just left.
        mastery_lost: Option<AlignmentMastery>,
    },
    /// (v9) A creature's experience changed (`GiveXPToCreature`, `SetXP`).
    ExperienceChanged {
        /// Tick.
        tick: Tick,
        /// The creature.
        creature: EntityId,
        /// The experience now.
        experience: i32,
        /// The change.
        change: i32,
        /// The experience table gives a higher level than the creature has
        /// (a `LevelUp` command or the automatic policy takes it, ADR-0026
        /// amendment 1; otherwise the level stays pending).
        level_pending: bool,
    },
    /// (v10) A creature took a level (ADR-0026 amendment 1): the numbers of
    /// the gain, in the order the tables give them. Emitted by the
    /// `LevelUp` command and by the automatic policy alike (`automatic`).
    LevelGained {
        /// Tick.
        tick: Tick,
        /// The creature.
        creature: EntityId,
        /// The class the level was taken in (a row of `classes.2da`).
        class: i32,
        /// The levels held in that class now.
        class_level: i32,
        /// The hit dice (total level) now.
        level: i32,
        /// Hit points gained (also added to the current hit points).
        hit_points: i32,
        /// The maximum hit points now (the sheet's base value).
        max_hit_points: i32,
        /// Force points gained (maximum and current).
        force_points: i32,
        /// The change of the base attack bonus.
        attack_bonus: i32,
        /// The change of the base saves: fortitude, reflex, will.
        saves: [i32; 3],
        /// Skill points gained.
        skill_points: i32,
        /// Skill ranks bought: `(skill row, ranks)`.
        skills: Vec<(i32, u32)>,
        /// Feat picks gained: regular and bonus.
        feat_picks: [i32; 2],
        /// Feats the creature has gained: the class's automatic grants
        /// first, then the picks.
        feats: Vec<i32>,
        /// Force power picks gained.
        power_picks: i32,
        /// Powers the creature has gained.
        powers: Vec<i32>,
        /// Taken by the automatic policy (no `LevelUp` command).
        automatic: bool,
        /// (v21) Ability-score points taken: `(ability, points)`. Absent
        /// from the encoding while empty.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        abilities: Vec<(u8, u32)>,
    },
    /// (v10) A script changed the presentation state (ADR-0029): a fade, a
    /// flag of the area, the camera, music, a sound or a movie. A frontend
    /// draws and plays; the snapshot's `presentation` has the state.
    Presentation {
        /// Tick.
        tick: Tick,
        /// What changed.
        change: PresentationChange,
    },
    /// (v11) An object was made at run time (`CreateObject`, ADR-0012
    /// amendment 5): a creature, placeable or waypoint made from its
    /// template. The `descriptor` is the static description a frontend
    /// would have found in the [`ModuleView`] had the object been placed
    /// by the area; `EntityDescriptor::git_index` is `None`. The entity is
    /// in the snapshot of this tick and later ones.
    ObjectCreated {
        /// Tick.
        tick: Tick,
        /// What the new entity is.
        descriptor: EntityDescriptor,
        /// The object whose script made it, when that is an entity.
        creator: Option<EntityId>,
    },
    /// (v10) A scripted attack of a cutscene started (`CutsceneAttack`,
    /// ADR-0029 decision 7): no dice are rolled; the damage lands at
    /// `hit_tick` when the result is a hit.
    CutsceneAttack {
        /// Tick.
        tick: Tick,
        /// The attacker.
        attacker: EntityId,
        /// The target.
        target: EntityId,
        /// The script's animation constant.
        animation: i32,
        /// The script's `ATTACK_RESULT_*`.
        result: i32,
        /// The damage a hit deals.
        damage: i32,
        /// When the damage lands.
        hit_tick: Tick,
        /// (v26) When each shot of a ranged attack leaves the barrel, in
        /// order (its discharge profile; ADR-0022 amendment 11);
        /// empty for a melee attack or a clip with a `hit` event.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        shots: Vec<Tick>,
        /// (v26) The index in `shots` of the shot that carries the roll; its
        /// bolt arrives at `hit_tick`. The other shots are decorative misses.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        roll_shot: Option<u32>,
        /// (added within v39 with no bump, as `attack` was
        /// in 66a) The hand of each shot in `shots`, parallel to it: `true`
        /// the off (left) hand, `false` the main (right) hand. Empty when the
        /// profile has no hand mask (melee, a single weapon, a maskless
        /// profile) and for an older event; a frontend then guesses.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        shot_hands: Vec<bool>,
    },
    /// (v9) An `Interact` opened a container, or reached one that was
    /// already open (`reopened`): the contents, in the container's order
    /// (ADR-0025 amendment 1). A frontend shows its container panel and
    /// takes with [`CoreCommand::TakeItem`] and [`CoreCommand::TakeAll`].
    ContainerOpened {
        /// Tick.
        tick: Tick,
        /// The container.
        container: EntityId,
        /// Who opened it.
        actor: EntityId,
        /// The container was already open.
        reopened: bool,
        /// What it holds now.
        items: Vec<ItemView>,
    },
    /// (v9) An item changed holder: taken out of a container, given,
    /// transferred by a script (ADR-0025 amendment 1). An equip or an unequip
    /// is [`CoreEvent::ItemEquipped`] or [`CoreEvent::ItemUnequipped`]
    /// instead. Creation, destruction and stack changes have no event of
    /// their own; [`CoreEvent::ItemsChanged`] names the holders of every
    /// change at the end of the tick.
    ItemMoved {
        /// Tick.
        tick: Tick,
        /// The item that moved.
        item: ItemId,
        /// The item that holds its units afterwards: `item`, or the stack it
        /// merged into (then `item` is gone).
        held_as: ItemId,
        /// Where it was.
        from: ItemPlace,
        /// Where it is now.
        to: ItemPlace,
        /// The units that moved (the stack size of `item`).
        units: u32,
    },
    /// (v9) An item was equipped.
    ItemEquipped {
        /// Tick.
        tick: Tick,
        /// The wearer.
        owner: EntityId,
        /// The item.
        item: ItemId,
        /// The slot.
        slot: u8,
        /// The item that was in the slot and went back to the pack, or the
        /// stack there that it joined.
        displaced: Option<ItemId>,
    },
    /// (v9) An item was taken off.
    ItemUnequipped {
        /// Tick.
        tick: Tick,
        /// The wearer.
        owner: EntityId,
        /// The item.
        item: ItemId,
        /// The slot it left.
        slot: u8,
        /// The item that holds its units in the pack: `item`, or the stack
        /// it merged into.
        held_as: ItemId,
    },
    /// (v10) A Force power cast started (ADR-0028): the caster stopped,
    /// faced its target and began conjuring. From here the cast is
    /// committed: a steer waits until `end_tick`.
    CastStarted {
        /// Tick.
        tick: Tick,
        /// The cast action.
        action: ActionId,
        /// The caster.
        caster: EntityId,
        /// The power (`spells.2da` row).
        spell: i32,
        /// The target object (`None` for a cast at a location).
        target: Option<EntityId>,
        /// The target location (a cast at a location).
        location: Option<Position>,
        /// The Force points it will cost (spent when it takes effect).
        cost: i32,
        /// The tick the power takes effect (its impact script runs).
        impact_tick: Tick,
        /// The last tick of the cast.
        end_tick: Tick,
        /// (ADR-0028, the fake-cast amendment, within v42) A fake cast
        /// (`ActionCastFakeSpellAt*`): a show of the cast animation only,
        /// with no impact script. A frontend draws no designed look of the
        /// power for it; the script's own visuals are the show. Left out
        /// when false.
        #[serde(default, skip_serializing_if = "is_false")]
        fake: bool,
    },
    /// (v10) A cast took effect (ADR-0028): its Force points were spent and
    /// the power's impact script ran with the caster as `OBJECT_SELF`. The
    /// effects and saving throws of that script are their own events.
    CastCompleted {
        /// Tick.
        tick: Tick,
        /// The cast action.
        action: ActionId,
        /// The caster.
        caster: EntityId,
        /// The power.
        spell: i32,
        /// The target object.
        target: Option<EntityId>,
        /// The target location.
        location: Option<Position>,
        /// Force points spent.
        spent: i32,
        /// The caster's Force points afterwards.
        force_points: i32,
        /// The power has an impact script and it was loaded (it ran).
        impact_ran: bool,
    },
    /// (v10) A cast ended without taking effect; nothing was spent
    /// (ADR-0028).
    CastFailed {
        /// Tick.
        tick: Tick,
        /// The cast action.
        action: ActionId,
        /// The caster.
        caster: EntityId,
        /// The power.
        spell: i32,
        /// Why.
        reason: CastFailure,
    },
    /// (v11) An item's power took effect and the item was spent (ADR-0030):
    /// a charge or a unit of the stack went, and the module's
    /// item-activation hook was queued.
    ItemUsed {
        /// Tick.
        tick: Tick,
        /// The cast action.
        action: ActionId,
        /// Who used it.
        actor: EntityId,
        /// The item (it may be gone: `consumed`).
        item: ItemId,
        /// The row of `baseitems.2da`.
        base_item: i32,
        /// The power cast.
        spell: i32,
        /// The object the power was cast at.
        target: Option<EntityId>,
        /// Charges left on the item (0 when it carries none).
        charges_left: i32,
        /// Units left under this id (0 when the last one was spent). The first
        /// charge of a stack leaves one: the others go aside, unused.
        stack_left: u32,
        /// The last unit went: the item is destroyed after its activation
        /// hook has run.
        consumed: bool,
    },
    /// (v11) A lock was tried (ADR-0030): a Security check or a key.
    UnlockAttempted {
        /// Tick.
        tick: Tick,
        /// Who tried.
        actor: EntityId,
        /// The locked door or container.
        target: EntityId,
        /// How.
        method: UnlockMethod,
        /// The natural d20 of a Security check, the fixed 20 of a mine
        /// (`None` for a key).
        roll: Option<u32>,
        /// The actor's Security skill value (ranks, key ability, effects); for
        /// a mine the share of Demolitions that counts.
        bonus: i32,
        /// The lock's difficulty class (`OpenLockDC`).
        dc: i32,
        /// The lock opened.
        success: bool,
    },
    /// (v28) A skill attempt (ADR-0042).
    SkillUsed {
        /// Tick.
        tick: Tick,
        /// Who.
        actor: EntityId,
        /// The skill.
        skill: i32,
        /// The target.
        target: EntityId,
        /// The natural d20 (`None`: no check).
        roll: Option<u32>,
        /// The skill value.
        bonus: i32,
        /// The difficulty class.
        dc: i32,
        /// What came of it.
        effect: SkillEffect,
    },
    /// (v29) A party member found a trap by the passive search (ADR-0030
    /// amendment 3).
    TrapDetected {
        /// Tick.
        tick: Tick,
        /// The trap.
        trap: EntityId,
        /// Who found it.
        detector: EntityId,
        /// The natural d20.
        roll: u32,
        /// The detector's Awareness value.
        bonus: i32,
        /// The difficulty class, with the distance added.
        dc: i32,
    },
    /// (v29) A trap went off (its script ran).
    TrapTriggered {
        /// Tick.
        tick: Tick,
        /// The trap.
        trap: EntityId,
        /// The creature that set it off.
        victim: Option<EntityId>,
        /// The trap type (a row of `traps.2da`).
        base_type: i32,
    },
    /// (v11) A door or container was locked or unlocked (ADR-0030).
    LockChanged {
        /// Tick.
        tick: Tick,
        /// The door or container.
        entity: EntityId,
        /// Locked now.
        locked: bool,
        /// Who did it.
        by: Option<EntityId>,
    },
    /// (v11) The party selection screen opened (`ShowPartySelectionGUI`,
    /// ADR-0027 amendment 1). Its slots are in [`Query::PartySelection`].
    PartySelectionOpened {
        /// Tick.
        tick: Tick,
        /// The exit script (lowercase; empty when the call named none).
        exit_script: String,
        /// The forced NPC ids, in the order the call gave them.
        forced: Vec<i32>,
    },
    /// (v11) The party selection screen closed.
    PartySelectionClosed {
        /// Tick.
        tick: Tick,
        /// How.
        reason: PartySelectionEnd,
    },
    /// (v25) The galaxy map opened (`ShowGalaxyMap`, ADR-0040). Its planets
    /// are in [`Query::GalaxyMap`].
    GalaxyMapOpened {
        /// Tick.
        tick: Tick,
        /// The planet the map opened on (the argument of the call).
        selected: i32,
    },
    /// (v25) The galaxy map closed (ADR-0040).
    GalaxyMapClosed {
        /// Tick.
        tick: Tick,
        /// How.
        reason: GalaxyMapEnd,
    },
    /// (v30) The upgrade screen opened (`ShowUpgradeScreen`, ADR-0030
    /// amendment 5). Its items are in [`Query::UpgradeScreen`].
    UpgradeScreenOpened {
        /// Tick.
        tick: Tick,
        /// The item the call named, when it named a live one.
        selected: Option<ItemId>,
        /// (v44) The station: the workbench (`ShowUpgradeScreen`) or the lab
        /// station (`ShowChemicalUpgradeScreen`, KotOR II). Left out for the
        /// workbench.
        #[serde(default, skip_serializing_if = "CraftStation::is_workbench")]
        station: CraftStation,
        /// (v44) Item creation and breakdown are off
        /// (`nDisableItemCreation`, KotOR II): the screen is upgrades only.
        /// Left out when false.
        #[serde(default, skip_serializing_if = "is_false")]
        creation_disabled: bool,
        /// (v44) Upgrading is off (`nDisableUpgrade`, KotOR II; always at the
        /// lab station): the screen goes straight to item creation. Left out
        /// when false.
        #[serde(default, skip_serializing_if = "is_false")]
        upgrade_disabled: bool,
    },
    /// (v30) The upgrade screen closed (a command, or a module change).
    UpgradeScreenClosed {
        /// Tick.
        tick: Tick,
    },
    /// (v30) An upgrade went into a slot.
    UpgradeInstalled {
        /// Tick.
        tick: Tick,
        /// The leader.
        actor: EntityId,
        /// The host item.
        host: ItemId,
        /// The slot index.
        slot: u8,
        /// The slot's upgrade type (`upgrade.2da` `upgradetype`).
        upgrade_type: u8,
        /// The upgrade's row in `upgrade.2da`.
        row: u16,
        /// The row of `baseitems.2da` of the upgrade.
        base_item: i32,
    },
    /// (v30) An upgrade came out of a slot into the leader's pack.
    UpgradeRemoved {
        /// Tick.
        tick: Tick,
        /// The leader.
        actor: EntityId,
        /// The host item.
        host: ItemId,
        /// The slot index.
        slot: u8,
        /// The slot's upgrade type.
        upgrade_type: u8,
        /// The upgrade's row in `upgrade.2da`.
        row: u16,
        /// The pack item that now holds the upgrade (it may have merged
        /// into a stack).
        item: ItemId,
    },
    /// (v44) `CraftItem` made an item (ADR-0065). The pieces spent and the
    /// item gained also show in `ItemsChanged`.
    ItemCrafted {
        /// Tick.
        tick: Tick,
        /// The leader.
        actor: EntityId,
        /// The station.
        station: CraftStation,
        /// The recipe (`itemcreate.2da` row).
        recipe: u16,
        /// The pack item that now holds the new item (it may have merged into
        /// a stack).
        item: ItemId,
        /// What was spent.
        piece: CraftPiece,
        /// How many were spent.
        spent: u32,
    },
    /// (v44) `BreakDownItem` broke one unit of an item down (ADR-0065).
    ItemBrokenDown {
        /// Tick.
        tick: Tick,
        /// The leader.
        actor: EntityId,
        /// The station.
        station: CraftStation,
        /// The item broken (gone unless it was a stack of more than one).
        item: ItemId,
        /// Its row of `baseitems.2da`.
        base_item: i32,
        /// What it gave.
        piece: CraftPiece,
        /// How many it gave.
        gained: u32,
    },
    /// (v45) The party's component or chemical pool changed:
    /// a Components or Chemicals item reached the party and became pool
    /// units, or a station spent or gave pieces.
    CraftPiecesChanged {
        /// Tick.
        tick: Tick,
        /// Which pool.
        piece: CraftPiece,
        /// The pool afterwards.
        pieces: u32,
        /// The change (negative when pieces were spent).
        delta: i64,
    },
    /// (v46, ADR-0066) A companion's influence changed (`SetInfluence`,
    /// `ModifyInfluence`): the frontend shows "Influence
    /// gained" when `change` is above 0 and "Influence lost" when it is below.
    /// Not sent while a script holds the notice back
    /// (`SuppressStatusSummaryEntry`).
    InfluenceChanged {
        /// Tick.
        tick: Tick,
        /// The NPC id (the party table slot, 0 to 11).
        npc: i32,
        /// The companion's creature, when it is in the world.
        creature: Option<EntityId>,
        /// The influence now (0 to 100).
        influence: i32,
        /// The new value less the old one (never 0).
        change: i32,
    },
    /// (v46, ADR-0066) A creature's current Force form changed (a command or
    /// a script's `SetCurrentForm`). Not sent when the
    /// stored form stays as it was.
    FormChanged {
        /// Tick.
        tick: Tick,
        /// The creature.
        creature: EntityId,
        /// The form now (a row of `spells.2da`), `None` for none.
        form: Option<i32>,
    },
    /// (v46, ADR-0066; appended within the version) A player-created
    /// character's bonus Force points changed by a script's
    /// `SetBonusForcePoints` or `AddBonusForcePoints`: the
    /// frontend shows "Bonus Force points gained" when `change` is above 0
    /// and "Bonus Force points lost" when it is below. Only the player's own
    /// character; not sent for a change of 0 (the original prints "gained"
    /// for an amount of exactly 0).
    BonusForcePointsChanged {
        /// Tick.
        tick: Tick,
        /// The creature.
        creature: EntityId,
        /// The bonus Force points now (signed).
        bonus: i32,
        /// What the call changed them by: for a set, the new value less the
        /// old one; for an add, the amount (never 0).
        change: i32,
    },
    /// (v46, ADR-0066) The swoop upgrade screen opened
    /// (`ShowSwoopUpgradeScreen`, KotOR II). Its parts are in
    /// [`Query::SwoopUpgradeScreen`].
    SwoopUpgradeScreenOpened {
        /// Tick.
        tick: Tick,
    },
    /// (v46, ADR-0066) The swoop upgrade screen closed (a command, or a
    /// module change).
    SwoopUpgradeScreenClosed {
        /// Tick.
        tick: Tick,
    },
    /// (v30) A Pazaak match opened (`PlayPazaak`, ADR-0043). The tables are
    /// in [`Query::Pazaak`]. When `max_wager` is above 0 and the party has
    /// credits the match waits for [`CoreCommand::PazaakWager`]; otherwise
    /// [`CoreEvent::PazaakStarted`] follows in the same tick.
    PazaakOpened {
        /// Tick.
        tick: Tick,
        /// The row of `pazaakdecks.2da` the opponent plays.
        opponent_deck: i32,
        /// The largest stake the call allows.
        max_wager: u32,
        /// The call asked for the tutorial.
        tutorial: bool,
    },
    /// (v30) The stake is set and the match is under way; the hands are
    /// dealt (the player's is in [`Query::Pazaak`]).
    PazaakStarted {
        /// Tick.
        tick: Tick,
        /// The credits staked.
        wager: u32,
    },
    /// (v30) A set began.
    PazaakSetStarted {
        /// Tick.
        tick: Tick,
        /// The set number, from 1 (a tied set is played again under the
        /// same number).
        set: u8,
        /// Who takes the first turn.
        first: PazaakSide,
    },
    /// (v30) A main-deck card was drawn and laid face up at the start of a
    /// turn.
    PazaakCardDealt {
        /// Tick.
        tick: Tick,
        /// Whose table.
        side: PazaakSide,
        /// The card (1 to 10).
        value: i8,
        /// The table's total afterwards.
        total: i32,
    },
    /// (v30) A hand card was played.
    PazaakCardPlayed {
        /// Tick.
        tick: Tick,
        /// Whose table.
        side: PazaakSide,
        /// The card.
        card: PazaakCard,
        /// What it counts (negative for a minus card or a flip played
        /// minus).
        value: i8,
        /// The table's total afterwards.
        total: i32,
    },
    /// (v30) A side ended its turn without standing.
    PazaakTurnEnded {
        /// Tick.
        tick: Tick,
        /// Whose turn ended.
        side: PazaakSide,
        /// The table's total.
        total: i32,
    },
    /// (v30) A side stands: it takes no more cards this set.
    PazaakStood {
        /// Tick.
        tick: Tick,
        /// Who.
        side: PazaakSide,
        /// The table's total.
        total: i32,
    },
    /// (v30) A set ended.
    PazaakSetEnded {
        /// Tick.
        tick: Tick,
        /// The outcome.
        outcome: PazaakSetOutcome,
        /// Why.
        reason: PazaakSetReason,
        /// Sets the player has won.
        player_sets: u8,
        /// Sets the opponent has won.
        opponent_sets: u8,
    },
    /// (v30) The match ended: the stake is paid ([`CoreEvent::CreditsChanged`]
    /// when it moved the credits), `GetLastPazaakResult` answers, the end
    /// script runs in the next galaxy-like phase and the context returns to
    /// the world.
    PazaakClosed {
        /// Tick.
        tick: Tick,
        /// How it ended.
        end: PazaakMatchEnd,
        /// The credits staked.
        wager: u32,
        /// The party's credits afterwards.
        credits: u32,
    },
    /// (v36, ADR-0049) A real minigame session opened.
    MinigameOpened {
        /// Tick.
        tick: Tick,
        /// Race or turret.
        kind: MinigameKind,
    },
    /// (v36) The session ended with the module.
    MinigameClosed {
        /// Tick.
        tick: Tick,
    },
    /// (v36) A bullet left a gun bank.
    MinigameShot {
        /// Tick.
        tick: Tick,
        /// Bullet id.
        bullet: u32,
        /// The shooter.
        shooter: u16,
        /// The bank.
        bank: u8,
    },
    /// (v36) A bullet ended: it hit a follower, or its life ran out.
    MinigameBulletEnded {
        /// Tick.
        tick: Tick,
        /// Bullet id.
        bullet: u32,
        /// The follower hit, or `None` when its life ran out.
        hit: Option<u16>,
    },
    /// (v36) The craft touched a follower or an obstacle (exactly one is
    /// `Some`).
    MinigameContact {
        /// Tick.
        tick: Tick,
        /// The follower touched.
        follower: Option<u16>,
        /// The obstacle touched.
        obstacle: Option<u16>,
    },
    /// (v36) A follower's hit points changed.
    MinigameDamaged {
        /// Tick.
        tick: Tick,
        /// The follower.
        follower: u16,
        /// The change (negative: damage).
        change: i32,
    },
    /// (v36) A follower died.
    MinigameFollowerDied {
        /// Tick.
        tick: Tick,
        /// The follower.
        follower: u16,
    },
    /// (v36) `SWMG_PlayAnimation`, the three integers carried as they come.
    MinigameAnimation {
        /// Tick.
        tick: Tick,
        /// The follower.
        follower: u16,
        /// The animation name.
        animation: String,
        /// First integer argument.
        looping: i32,
        /// Second integer argument.
        queue: i32,
        /// Third integer argument.
        overlay: i32,
    },
    /// (v36) `SWMG_RemoveAnimation`.
    MinigameAnimationRemoved {
        /// Tick.
        tick: Tick,
        /// The follower.
        follower: u16,
        /// The animation name.
        animation: String,
    },
    /// (v11) A party table NPC was made from its template (the party
    /// selection screen or `SpawnAvailableNPC`, ADR-0027 amendment 1): the
    /// creature, its NPC id and what a frontend needs to draw it. When the
    /// screen made it, a `PartyMemberJoined` follows.
    NpcSpawned {
        /// Tick.
        tick: Tick,
        /// The new creature.
        entity: EntityId,
        /// Its NPC id.
        npc: i32,
        /// Where it stands.
        position: Position,
        /// Its facing.
        facing: Facing,
        /// The static facts a frontend draws it from (also added to the
        /// [`ModuleView`]).
        descriptor: EntityDescriptor,
    },
    /// (v19) A store opened for the party (`OpenStore`, ADR-0037): a
    /// frontend shows its store panel and trades with [`CoreCommand::Buy`],
    /// [`CoreCommand::Sell`] and [`CoreCommand::CloseStore`].
    StoreOpened {
        /// Tick.
        tick: Tick,
        /// The store.
        store: EntityId,
        /// Who it opened for.
        customer: EntityId,
        /// The party's credits.
        credits: u32,
        /// The store buys from the player.
        buys: bool,
        /// The store sells to the player.
        sells: bool,
        /// The stock, in the store's order, with prices.
        stock: Vec<StockView>,
    },
    /// (v19) The open store closed (a command, a script, or a module
    /// change).
    StoreClosed {
        /// Tick.
        tick: Tick,
        /// The store.
        store: EntityId,
    },
    /// (v19) The leader bought from the open store.
    ItemBought {
        /// Tick.
        tick: Tick,
        /// The store.
        store: EntityId,
        /// The buyer.
        buyer: EntityId,
        /// The item that holds the units in the buyer's pack (a new item,
        /// or the stack they merged into).
        item: ItemId,
        /// The row of `baseitems.2da`.
        base_item: i32,
        /// How many units.
        units: u32,
        /// The credits paid.
        price: u32,
        /// The party's credits afterwards.
        credits: u32,
    },
    /// (v19) The leader sold to the open store.
    ItemSold {
        /// Tick.
        tick: Tick,
        /// The store.
        store: EntityId,
        /// The seller.
        seller: EntityId,
        /// The item that was sold from (it is gone when the whole stack
        /// went).
        item: ItemId,
        /// The row of `baseitems.2da`.
        base_item: i32,
        /// How many units.
        units: u32,
        /// The credits received.
        price: u32,
        /// The party's credits afterwards.
        credits: u32,
    },
    /// (v19) The party's credits changed by a script (`GiveGoldToCreature`,
    /// `TakeGoldFromCreature`; ADR-0037). A purchase or a sale reports in
    /// its own event.
    CreditsChanged {
        /// Tick.
        tick: Tick,
        /// The party's credits afterwards.
        credits: u32,
        /// The change (negative when credits were taken).
        delta: i64,
    },
    /// (67c, ADR-0024 amendment 7) A creature entered or left stealth mode.
    StealthChanged {
        /// Tick.
        tick: Tick,
        /// The creature.
        entity: EntityId,
        /// In stealth mode now.
        active: bool,
        /// Why.
        cause: StealthCause,
    },
    /// (67c, ADR-0024 amendment 7) An observer detected a stealthed
    /// creature: `roll + bonus >= dc`.
    StealthDetected {
        /// Tick.
        tick: Tick,
        /// Who noticed.
        observer: EntityId,
        /// The stealthed creature.
        target: EntityId,
        /// The natural d20.
        roll: u32,
        /// The observer's Awareness plus the distance band.
        bonus: i32,
        /// 10 plus the target's Stealth.
        dc: i32,
    },
    /// (69a, v31, ADR-0027 amendment 8) A downed party member got up with
    /// `hit_points` (the fight is over). Its `dead` flag is false again.
    Revived {
        /// Tick.
        tick: Tick,
        /// The member.
        entity: EntityId,
        /// Hit points it got up with.
        hit_points: i32,
        /// Why.
        cause: ReviveCause,
    },
    /// (69a, v31, ADR-0027 amendment 8) Every member of the party is down:
    /// the game is over. Sent once; nobody gets up afterwards. A frontend
    /// shows its game-over screen (the original's: load a save).
    PartyDown {
        /// Tick.
        tick: Tick,
    },
    /// (70a, v32, ADR-0041 amendment 1) A script ended the game
    /// (`EndGame`). Sent once. `kind` says which end it is (v37, ADR-0050):
    /// a loss (the turret game lost) shows the game-over
    /// screen (the original's: load a save); the campaign's end rolls the
    /// credits.
    GameEnded {
        /// Tick.
        tick: Tick,
        /// The script's `nShowEndGameGui` (not 0: show the end-game screen).
        show_gui: bool,
        /// (v37) Which end.
        kind: GameEndKind,
    },
    /// (69a, v31, ADR-0027 amendment 8) A `Rest` was accepted.
    Rested {
        /// Tick.
        tick: Tick,
        /// The living members, in party order, with what they have now.
        members: Vec<RestedMember>,
    },
    /// (additive) Floating feedback text over a
    /// creature after a Force power was blocked or saved against: a script's
    /// `DisplayFeedBackText`. `row` is the `feedbacktext` row the script named
    /// (0 Resisted, 1 Immune, 2 Saved); `strref` is its talk-table reference
    /// (the frontend resolves the text, 0: none known); the text stays up
    /// `duration_ticks` (5 s).
    FeedbackText {
        /// Tick.
        tick: Tick,
        /// The creature the text floats over.
        target: EntityId,
        /// The `feedbacktext` row.
        row: i32,
        /// Its talk-table string reference (0: none).
        strref: u32,
        /// How long it stays, in ticks.
        duration_ticks: u32,
    },
    /// (additive, ADR-0025 amendment 17) The tick's last event:
    /// the creatures, the player and the containers whose items changed in
    /// it, in entity order. Any change counts: an item created, destroyed,
    /// moved in or out, equipped or unequipped, its stack size or charges
    /// changed, by a command, an action or a script. A frontend re-reads
    /// [`Query::Inventory`] and [`Query::Equipment`] of these holders instead
    /// of polling. Absent when nothing changed.
    ItemsChanged {
        /// Tick.
        tick: Tick,
        /// The holders whose items changed.
        holders: Vec<EntityId>,
    },
    /// (additive, ADR-0025 amendment 24) A script of KotOR II made
    /// or destroyed an item and asked that the player is not told
    /// (`CreateItemOnObject`'s `nHideMessage`, `DestroyObject`'s
    /// `nHideFeedback`). The change itself shows in
    /// [`CoreEvent::ItemsChanged`] as any other; a frontend leaves these
    /// units out of its gained and lost lines.
    ItemNoticeHidden {
        /// Tick.
        tick: Tick,
        /// The item: the one that now holds the units, or the one destroyed.
        item: ItemId,
        /// How many units came or went.
        units: u32,
        /// Whether they came (`true`) or went.
        gained: bool,
    },
    /// (additive, ADR-0028 amendment 6) A cast that had
    /// already taken effect ([`CoreEvent::CastCompleted`]) was cut short while
    /// its caster still held the pose: `ClearAllActions`, a `MoveIntent` or
    /// the caster's death. Nothing is refunded and the effect stands; the
    /// frontend drops the cast pose. `reason` is `Cancelled(cause)` or
    /// `CasterDead`. A cast cut before it took effect is
    /// [`CoreEvent::CastFailed`] instead.
    CastCut {
        /// Tick.
        tick: Tick,
        /// The cast action.
        action: ActionId,
        /// The caster.
        caster: EntityId,
        /// The power.
        spell: i32,
        /// Why it ended.
        reason: CastFailure,
    },
    /// (v40) Content asked the host to autosave (`DoSinglePlayerAutoSave`,
    /// ADR-0058). Saving is the frontend's; it decides when and where.
    AutoSaveRequested {
        /// Tick.
        tick: Tick,
    },
}

// ---- (v9) the party (ADR-0027) --------------------------------------------------

/// (v11) How the party selection screen ended (ADR-0027 amendment 1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum PartySelectionEnd {
    /// `ChooseParty` was accepted; the exit script runs.
    Confirmed,
    /// `CancelPartySelection` was accepted; the exit script does not run
    /// (ADR-0027 amendment 6).
    Cancelled,
}

/// (v25) How the galaxy map ended (ADR-0040).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum GalaxyMapEnd {
    /// `ChoosePlanet` was accepted; the selection script runs.
    Chosen {
        /// The planet picked.
        planet: i32,
    },
    /// `CancelGalaxyMap` was accepted.
    Cancelled,
}

/// (v25) One planet on the galaxy map (a row of the planet table).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanetView {
    /// The row, its `label`, the talk-table reference of its `name` and the
    /// resolved name (ADR-0025 amendment 2).
    pub planet: RowText,
    /// The talk-table reference of the `description` column.
    pub description_ref: Option<u32>,
    /// The resolved description; `None` without a talk table or text.
    pub description: Option<String>,
    /// The `guitag` column (lowercase; empty when the row has none): the
    /// name of the map control that draws the planet.
    pub gui_tag: String,
    /// The map draws the planet (`SetPlanetAvailable`).
    pub available: bool,
    /// The planet can be picked (`SetPlanetSelectable`).
    pub selectable: bool,
}

// ---- (v30) the workbench (ADR-0030 amendment 5) --------------------------------

/// (v30) Why `InstallUpgrade` or `RemoveUpgrade` refuses (ADR-0030
/// amendment 5), in check order after the actor and screen checks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum UpgradeRefusal {
    /// The host or the upgrade is not an item.
    NoSuchItem,
    /// The host is not in a party pack and not worn by a party member, or
    /// the upgrade is not in a party pack.
    NotPossessed,
    /// The host has no upgrade slots.
    NoSlots,
    /// The slot index is not one of the host's slots.
    NoSuchSlot,
    /// `InstallUpgrade`: the item is not an upgrade item.
    NotAnUpgrade,
    /// `InstallUpgrade`: the upgrade's type is not the slot's.
    WrongType,
    /// `InstallUpgrade`: the slot holds an upgrade already.
    SlotFilled,
    /// `RemoveUpgrade`: the slot holds nothing.
    SlotEmpty,
    /// `InstallUpgrade`: the host already holds this upgrade row in another
    /// slot (ADR-0030 amendment 12; appended without a bump).
    AlreadyInstalled,
    /// `RemoveUpgrade`: the slot cannot be emptied (a lightsaber's colour
    /// crystal can only be swapped; ADR-0030 amendment 14; appended without a
    /// bump).
    CannotEmpty,
    /// (v44) The screen was opened with upgrading off (`nDisableUpgrade`, or
    /// the lab station; ADR-0065).
    UpgradesDisabled,
    /// (v45) `InstallUpgrade`: the upgrade item's `UpgradeLevel` is above
    /// the host's.
    LevelTooHigh,
    /// (v45) `InstallUpgrade` on a worn host: the upgrade adds a feat limit
    /// the wearer lacks, so the host would come off. Send
    /// `InstallUpgradeUnequipping` after the player confirms.
    WouldUnequip,
}

/// (ADR-0030 amendment 14) What an upgrade slot takes. Appended without a
/// bump; a view without the field is a power slot.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[non_exhaustive]
pub enum UpgradeSlotKind {
    /// The upgrades of `upgrade.2da` of the slot's type: empty or filled, and
    /// emptied by `RemoveUpgrade`.
    #[default]
    Upgrade,
    /// A lightsaber's colour crystal: always filled (a hilt with a known
    /// colour), swapped by `InstallUpgrade` of another colour crystal, never
    /// emptied. `InstalledUpgradeView::row` and `UpgradeCandidateView::row`
    /// are rows of `upcrystals.2da` here, not of `upgrade.2da`.
    Colour,
}

impl UpgradeSlotKind {
    /// Whether this is the ordinary kind (serde skip helper).
    #[must_use]
    pub const fn is_upgrade(&self) -> bool {
        matches!(self, Self::Upgrade)
    }
}

/// (v30) An upgrade held in a slot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstalledUpgradeView {
    /// The row of `upgrade.2da`.
    pub row: u16,
    /// The row of `baseitems.2da` of the upgrade.
    pub base_item: i32,
    /// The upgrade's script tag.
    pub tag: String,
    /// The upgrade's name and description (resolved in query answers).
    pub text: ItemText,
}

/// (v30) A pack item that fits a slot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpgradeCandidateView {
    /// The pack item (send it as `InstallUpgrade::upgrade`).
    pub item: ItemView,
    /// Its row in `upgrade.2da`.
    pub row: u16,
    /// A property of the host waits for exactly this upgrade, so the
    /// install turns it on.
    pub activates: bool,
}

/// (v30) One upgrade slot of an item.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpgradeSlotView {
    /// The slot index (`InstallUpgrade::slot`, `RemoveUpgrade::slot`).
    pub slot: u8,
    /// The slot's upgrade type (`upgradetype` of `upgrade.2da`).
    pub upgrade_type: u8,
    /// What it holds.
    pub installed: Option<InstalledUpgradeView>,
    /// The party-pack items that fit it (empty while it is filled).
    pub fits: Vec<UpgradeCandidateView>,
    /// (ADR-0030 amendment 14) What the slot takes; left out while it is an
    /// ordinary upgrade slot. A colour slot lists its fits while filled.
    #[serde(default, skip_serializing_if = "UpgradeSlotKind::is_upgrade")]
    pub kind: UpgradeSlotKind,
}

/// (v30) A property of an item that acts only while a given upgrade is
/// installed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpgradeGateView {
    /// The row of `upgrade.2da` the property waits for.
    pub row: u16,
    /// Whether that upgrade is installed (the property acts when the item
    /// is worn).
    pub active: bool,
    /// The item property id (`ITEM_PROPERTY_*`).
    pub property: i32,
    /// Its subtype.
    pub subtype: i32,
    /// Its cost table row (`CostTable`), -1 when none.
    pub cost_table: i32,
    /// Its cost value row (`CostValue`), -1 when none.
    pub cost_value: i32,
    /// (68f) The property as text: its name, then `: ` and the subtype's
    /// name, then `, ` and the value's label, resolved through the talk table
    /// attached at the moment of the query (ADR-0030 amendment 6). `None` when
    /// the tables or the talk table give no name; a frontend then shows the
    /// ids. Query answers only; not serialized when `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}

/// (v30) One item's upgrade slots (`Query::UpgradeItem`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpgradeItemView {
    /// The item.
    pub item: ItemView,
    /// The party member wearing it; `None` when it is in a pack.
    pub equipped_by: Option<EntityId>,
    /// The slots, in index order (ascending upgrade type); empty when the
    /// item cannot be upgraded.
    pub slots: Vec<UpgradeSlotView>,
    /// The properties that wait for an upgrade, in item order.
    pub gates: Vec<UpgradeGateView>,
}

/// (v30) One upgradeable item of the screen's list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpgradeHostView {
    /// The item.
    pub item: ItemView,
    /// The party member wearing it; `None` when it is in a pack.
    pub equipped_by: Option<EntityId>,
    /// Number of slots.
    pub slot_count: u8,
    /// Number of slots that hold an upgrade.
    pub filled: u8,
}

/// (v30) The upgrade screen as a frontend shows it (`Query::UpgradeScreen`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpgradeScreenView {
    /// The item the opening call named, when it named a live one.
    pub selected: Option<ItemId>,
    /// The party's items that have slots (worn first by member, then the
    /// packs, each in handle order).
    pub hosts: Vec<UpgradeHostView>,
    /// (v44) The station (ADR-0065). Left out for the workbench.
    #[serde(default, skip_serializing_if = "CraftStation::is_workbench")]
    pub station: CraftStation,
    /// (v44) Item creation and breakdown are off. Left out when false.
    #[serde(default, skip_serializing_if = "is_false")]
    pub creation_disabled: bool,
    /// (v44) Upgrading is off. Left out when false.
    #[serde(default, skip_serializing_if = "is_false")]
    pub upgrade_disabled: bool,
}

// ---- (v44) KotOR II crafting (ADR-0065) ----------------------------------------

/// (v44) Where the party crafts (ADR-0065).
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[non_exhaustive]
pub enum CraftStation {
    /// The workbench (`ShowUpgradeScreen`): upgrades, and item creation and
    /// breakdown with components.
    #[default]
    Workbench,
    /// The lab station (`ShowChemicalUpgradeScreen`): item creation and
    /// breakdown with chemicals.
    LabStation,
}

impl CraftStation {
    /// Whether this is the workbench (serde skip helper).
    #[must_use]
    pub const fn is_workbench(&self) -> bool {
        matches!(self, Self::Workbench)
    }

    /// What the station's recipes cost and its breakdown gives.
    #[must_use]
    pub const fn piece(self) -> CraftPiece {
        match self {
            Self::Workbench => CraftPiece::Components,
            Self::LabStation => CraftPiece::Chemicals,
        }
    }
}

/// (v44) What crafting spends and breakdown gives: stackable items of the
/// party's pack (ADR-0065).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum CraftPiece {
    /// Components (the workbench).
    Components,
    /// Chemicals (the lab station).
    Chemicals,
}

/// (v44) Why `CraftItem` or `BreakDownItem` refuses (ADR-0065), in check
/// order after the actor and screen checks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum CraftRefusal {
    /// The game has no crafting: the profile's base item table has no row
    /// for the station's pieces (KotOR I).
    NoCrafting,
    /// The screen was opened with item creation off
    /// (`nDisableItemCreation`).
    CreationDisabled,
    /// `CraftItem`: the recipe is not a row of `itemcreate.2da`.
    NoSuchRecipe,
    /// `CraftItem`: the recipe belongs to the other station.
    WrongStation,
    /// `CraftItem`: the crafter's skill rank is below the recipe's.
    SkillTooLow,
    /// `CraftItem`: the party has fewer pieces than the recipe costs.
    NotEnoughPieces,
    /// `CraftItem`: the world does not have the recipe's item template.
    TemplateUnavailable,
    /// `BreakDownItem`: no such item.
    NoSuchItem,
    /// `BreakDownItem`: the item is not in a party pack (worn items are not
    /// broken down).
    NotPossessed,
    /// `BreakDownItem`: the item belongs to the other station.
    WrongItemStation,
    /// `BreakDownItem`: a plot item.
    PlotItem,
    /// `BreakDownItem`: components or chemicals themselves.
    IsPiece,
    /// `BreakDownItem`: the item has upgrades installed (take them out
    /// first).
    HasUpgrades,
    /// `BreakDownItem`: the item would give nothing (its value is below one
    /// piece).
    NothingToGain,
}

/// (v44) One recipe of the open station (`Query::CraftScreen`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CraftRecipeView {
    /// The recipe: the row of `itemcreate.2da` (send it as
    /// `CraftItem::recipe`).
    pub recipe: u16,
    /// The item template (lowercase).
    pub template: String,
    /// The row of `baseitems.2da` of the item; -1 when the world does not
    /// have the template.
    pub base_item: i32,
    /// The item's text (name and description resolved in query answers).
    pub text: ItemText,
    /// The screen's category (`group`).
    pub group: u8,
    /// The skill the recipe needs (`base_skill`, a row of `skills.2da`).
    pub skill: i32,
    /// The rank it needs (`skill`).
    pub rank: i32,
    /// What it costs, in the station's pieces.
    pub cost: u32,
    /// The crafter's rank meets the recipe's.
    pub skill_met: bool,
    /// The party has the pieces.
    pub affordable: bool,
    /// The world has the template (a recipe whose template could not be read
    /// is listed but refused).
    pub template_known: bool,
    /// (v45) The cost is above `confirm_cost_above`: confirm first.
    pub needs_confirm: bool,
    /// (ADR-0065 amendment 2) The upgrade slots the product fits
    /// ([`UpgradeSlotView::upgrade_type`]); left out when it is no upgrade.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub upgrade_type: Option<u8>,
}

/// (v44) One party-pack item the open station can break down.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CraftBreakdownView {
    /// The item (send it as `BreakDownItem::item`).
    pub item: ItemView,
    /// The pieces one unit gives.
    pub gives: u32,
    /// (v45) `gives` is above `confirm_yield_above`: confirm first.
    pub needs_confirm: bool,
}

/// (v44) The item creation side of the open upgrade screen
/// (`Query::CraftScreen`, ADR-0065).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CraftScreenView {
    /// The station.
    pub station: CraftStation,
    /// What it spends and gives.
    pub piece: CraftPiece,
    /// The party pack's count of those pieces.
    pub pieces: u32,
    /// (v45) The most a creation may cost before the screen confirms
    /// (`HitDice * 50` of the crafter).
    pub confirm_cost_above: u32,
    /// (v45) The most a breakdown may give before the screen confirms
    /// (`min(250, HitDice * 50)`).
    pub confirm_yield_above: u32,
    /// The crafter: the leader.
    pub crafter: Option<EntityId>,
    /// Item creation and breakdown are off (`nDisableItemCreation`): the
    /// lists are shown, the commands refuse.
    pub creation_disabled: bool,
    /// The station's recipes, in table order.
    pub recipes: Vec<CraftRecipeView>,
    /// The party-pack items the station can break down, in member then
    /// handle order.
    pub breakdown: Vec<CraftBreakdownView>,
}

/// (v25) The galaxy map as a frontend shows it (ADR-0040).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GalaxyMapView {
    /// The planet the map opened on: the one the party is at, per the
    /// content. `ChoosePlanet` refuses it (`AlreadyThere`).
    pub here: i32,
    /// The selected planet (`GetSelectedPlanet`).
    pub selected: i32,
    /// Every row of the planet table, in row order.
    pub planets: Vec<PlanetView>,
}

// ---- (v46) KotOR II screens (ADR-0066) ------------------------------------------------

/// (v46) Why `SetForm` refused (ADR-0066), in check order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum FormRefusal {
    /// The game has no Force forms (the trait is off).
    NoForms,
    /// The number is not a form (`spells.2da` rows 258 to 268).
    NotAForm,
    /// The creature has not learned the form as a power.
    NotKnown,
}

/// (v46) Why `EquipSwoopPart` refused (ADR-0066), in check order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum SwoopPartRefusal {
    /// The slot is not 0 to 2.
    NoSuchSlot,
    /// The row is not listed on the screen ([`SwoopUpgradeScreenView::parts`]).
    NotListed,
    /// The part's group is not the slot (row 0 fits every slot).
    WrongSlot,
    /// (v48) The part is listed but the party does not hold it
    /// ([`SwoopPartView::held`]).
    NotHeld,
}

/// (v46) One Force form a creature knows ([`FormsView::known`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FormOption {
    /// The form: the row of `spells.2da` (send it as `SetForm::form`).
    pub id: i32,
    /// The form's name: the `name` column through the talk table, the row's
    /// label when there is no text. Query answers only.
    pub name: String,
    /// The `iconresref` column, lowercase (empty when the row has none).
    pub icon: String,
    /// A lightsaber form (258 to 264); the others are Force forms.
    pub lightsaber: bool,
    /// The form can be active now: for a lightsaber form the creature holds
    /// a lightsaber in its right hand; a Force form is always usable.
    pub usable: bool,
}

/// (v46) The Force forms of a creature (KotOR II), in
/// [`CharacterSheetView::forms`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FormsView {
    /// The current form (a row of `spells.2da`), `None` for none.
    pub current: Option<i32>,
    /// The current form is active now (a lightsaber form needs a lightsaber
    /// in the right hand).
    pub active: bool,
    /// The forms the creature knows, in row order.
    pub known: Vec<FormOption>,
}

/// (v46) One slot of the swoop upgrade screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SwoopSlotView {
    /// The slot: 0 engine, 1 accelerator, 2 frame.
    pub slot: i32,
    /// The row of `swoopupgrade.2da` equipped (0 is the stock part).
    pub equipped: i32,
    /// That row's `level`.
    pub level: i32,
}

/// (v46) One part the swoop upgrade screen lists.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SwoopPartView {
    /// The row of `swoopupgrade.2da` (send it as `EquipSwoopPart::row`).
    pub row: i32,
    /// The `group` column: the slot the part fits (0 engine, 1 accelerator,
    /// 2 frame).
    pub group: i32,
    /// The `level` column.
    pub level: i32,
    /// The part's name: the template item's name, the row's label when it
    /// has none. Query answers only.
    pub name: String,
    /// The description (`desc_strref` through the talk table), empty when
    /// there is none. Query answers only.
    pub description: String,
    /// The slot the part is equipped in now, if any.
    pub equipped_in: Option<i32>,
    /// (v48) The part can be fitted: it is the stock part or its item is in
    /// the party's packs. A part that is neither held nor equipped is shown
    /// greyed.
    pub held: bool,
}

/// (v46) The swoop upgrade screen as a frontend shows it
/// (`Query::SwoopUpgradeScreen`, ADR-0066).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SwoopUpgradeScreenView {
    /// The three slots and what they hold.
    pub slots: Vec<SwoopSlotView>,
    /// The parts listed, in row order: the stock part, every part with a
    /// level (held or not, v48) and the ones equipped.
    pub parts: Vec<SwoopPartView>,
}

// ---- (v36) The real minigames (ADR-0049) --------------------------------------------

/// (v36) The kind of a minigame, from the area's `MiniGame.Type` (ADR-0049).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum MinigameKind {
    /// `Type` 1: the swoop race.
    Race,
    /// `Type` 2: the turret game.
    Turret,
    /// Any other `Type`, kept as read.
    Other(i32),
}

impl MinigameKind {
    /// The kind of a `MiniGame.Type` value.
    #[must_use]
    pub const fn from_type(value: i32) -> Self {
        match value {
            1 => Self::Race,
            2 => Self::Turret,
            other => Self::Other(other),
        }
    }
}

/// (v36) Why a `Minigame*` command was refused (ADR-0049).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum MinigameRefusal {
    /// `MinigameInput::steer` outside `-1000..=1000`.
    SteerOutOfRange,
    /// `MinigameAim` in a race.
    WrongKind,
    /// The player's craft is destroyed.
    CraftDestroyed,
}

/// (v36) The player's craft as a frontend draws it. Integers only.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CraftView {
    /// Where it is (track sample, layout position and offset).
    pub position: Position,
    /// The offset (race: across the track; turret: the aim in degrees), in
    /// millionths of a unit or of a degree, three axes.
    pub offset_micro: [i64; 3],
    /// The speed, in thousandths.
    pub speed_milli: i64,
    /// The speed the craft is moving toward, in thousandths.
    pub target_speed_milli: i64,
    /// Times the content has raised the target speed: the only gear-like
    /// fact the engine has.
    pub raises: u16,
    /// Hit points.
    pub hit_points: i32,
    /// Maximum hit points.
    pub max_hit_points: i32,
    /// Inside the invulnerability period.
    pub invulnerable: bool,
    /// The rotation, a quaternion `x, y, z, w` in Q30.
    pub rotation_q30: [i32; 4],
}

/// (v36) A living enemy follower, still or moving (ADR-0049 am. 4).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FollowerView {
    /// The follower index (player 0, enemies, obstacles).
    pub index: u16,
    /// Where it is.
    pub position: Position,
    /// Its rotation in Q30.
    pub rotation_q30: [i32; 4],
    /// Hit points.
    pub hit_points: i32,
}

/// (v36) A bullet in flight.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BulletView {
    /// The bullet id, ascending in firing order.
    pub id: u32,
    /// The follower that fired it.
    pub shooter: u16,
    /// The gun bank it came from.
    pub bank: u8,
    /// Where it is.
    pub position: Position,
}

/// (v36) The running minigame session, in every snapshot while one is open
/// (ADR-0049). Left out of the wire form while there is none.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MinigameView {
    /// Race or turret.
    pub kind: MinigameKind,
    /// Ticks stepped in the session.
    pub clock_ticks: u64,
    /// The player's craft.
    pub craft: CraftView,
    /// Living enemy followers, still or moving, by index (ADR-0049 am. 4).
    pub followers: Vec<FollowerView>,
    /// Dead follower indices, ascending.
    pub gone: Vec<u16>,
    /// Bullets in flight, by id.
    pub bullets: Vec<BulletView>,
    /// The speed blur the content asked for, in thousandths.
    pub speed_blur_milli: Option<u32>,
    /// Near and far clip planes in millimetres.
    pub clip_mm: (i64, i64),
}

/// (v36) A gun bank as a frontend draws and sounds it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GunBankSceneView {
    /// The gun model, lowercase resref, may be empty.
    pub gun_model: String,
    /// The bullet model.
    pub bullet_model: String,
    /// `Fire_Sound`.
    pub fire_sound: String,
    /// `Collision_Sound`.
    pub collision_sound: String,
}

/// (v36) What never changes about one follower during a session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FollowerSceneView {
    /// The follower index.
    pub index: u16,
    /// 0 the player, 1 an enemy.
    pub role: u8,
    /// `RotatingModel` and the other models of the follower, in file order.
    pub models: Vec<String>,
    /// The `Track` model resref.
    pub track: String,
    /// The track's layout position.
    pub track_position: Position,
    /// `Sphere_Radius` in millimetres.
    pub radius_mm: i64,
    /// Sound resrefs by slot label (`Engine`, `Death`, ...), ascending.
    pub sounds: Vec<(String, String)>,
    /// Its gun banks.
    pub banks: Vec<GunBankSceneView>,
}

/// (v36) A static obstacle or pad.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ObstacleSceneView {
    /// The follower index.
    pub index: u16,
    /// The model resref.
    pub model: String,
    /// Where it stands.
    pub position: Position,
    /// (v40, ADR-0049 amendment 7) The box a craft hits, minimum and maximum
    /// corners in the layout's millimetres: the model's `hitbump` box about
    /// where it stands, which can lie far from `position`. `None` when the
    /// model has no box. Appended within v40; left out of the wire form when
    /// `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hit_box: Option<[Position; 2]>,
}

/// (v36) What a frontend needs to build the minigame's scene once
/// ([`Query::MinigameScene`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MinigameSceneView {
    /// Race or turret.
    pub kind: MinigameKind,
    /// The player and the enemies.
    pub followers: Vec<FollowerSceneView>,
    /// The obstacles and pads.
    pub obstacles: Vec<ObstacleSceneView>,
    /// `Camera` model.
    pub camera: String,
    /// `CameraRotate`, three axes, in millionths.
    pub camera_rotate_micro: [i64; 3],
    /// `CameraViewAngle` in thousandths of a degree.
    pub camera_view_angle_milli: i64,
    /// `Music` resref.
    pub music: String,
}

// ---- (v30) Pazaak (ADR-0043) -------------------------------------------------------

/// (v30) A side of a Pazaak match.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum PazaakSide {
    /// The player.
    Player,
    /// The opponent.
    Opponent,
}

/// (v30) The kinds of side-deck card.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum PazaakCardKind {
    /// Adds its value.
    Plus,
    /// Subtracts its value.
    Minus,
    /// Its holder chooses plus or minus when it is played.
    Flip,
    /// (v53) Plus or minus 1, its holder's choice; on the table it wins a set
    /// that both sides stand on the same total (KotOR II, as the kinds below).
    Tiebreaker,
    /// (v53) Counts what the card before it on the table counts.
    Double,
    /// (v53) Turns the sign of every 2 and 4 on its holder's table, then
    /// counts 1.
    FlipTwoFour,
    /// (v53) Turns the sign of every 3 and 6 on its holder's table, then
    /// counts 1.
    FlipThreeSix,
    /// (v53) Plus or minus 1 or 2, its holder's choice.
    Variable,
}

/// (v30) A side-deck card.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct PazaakCard {
    /// The kind.
    pub kind: PazaakCardKind,
    /// The value, 1 to 6. For a kind whose value is not its own it is fixed: 1
    /// for a tiebreaker and the two sign turners, 0 for a double, 2 (the most it
    /// counts) for a variable card.
    pub value: u8,
}

/// (v30) A card of the player's hand.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PazaakHandCard {
    /// The card.
    pub card: PazaakCard,
    /// Already played this match.
    pub used: bool,
}

/// (v30) A card on a table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PazaakTableCard {
    /// What it counts.
    pub value: i8,
    /// The hand card it was, or `None` for a main-deck card.
    pub from_hand: Option<PazaakCard>,
}

/// (v30) How a set came out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum PazaakSetOutcome {
    /// The player won it.
    Player,
    /// The opponent won it.
    Opponent,
    /// Neither: a tie, which does not count.
    Tie,
}

/// (v30) Why a set ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum PazaakSetReason {
    /// One side went over 20.
    Bust,
    /// Both stand and one total is higher.
    Higher,
    /// Both stand on the same total.
    Equal,
    /// (v53) One side filled its table without going over 20 (KotOR II).
    NineCards,
    /// (v53) Both stand on the same total and one side alone has a tiebreaker
    /// card on its table (KotOR II).
    Tiebreaker,
}

/// (v30) How a match ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum PazaakMatchEnd {
    /// The player won three sets (`GetLastPazaakResult` 1).
    Won,
    /// The opponent won three sets (0).
    Lost,
    /// The player gave up (0).
    Quit,
}

/// (v30) Why a `Pazaak*` command was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum PazaakRefusal {
    /// The match is not at that point (a wager outside the wager stage, a
    /// card or a turn command outside the player's turn).
    WrongStage,
    /// The stake is above the call's maximum.
    WagerTooHigh,
    /// A stake of nothing when one is offered: the least is 1.
    WagerTooLow,
    /// The stake is above the party's credits.
    NotEnoughCredits,
    /// The side deck has no cards or more than ten.
    SideDeckSize,
    /// The side deck has a card the party does not hold (or more of a card
    /// than it holds).
    CardNotHeld,
    /// The hand has no such slot.
    NoSuchCard,
    /// The hand card was played already.
    CardUsed,
    /// A card was played this turn already.
    CardAlreadyPlayed,
}

/// (v30) Where a match is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum PazaakStage {
    /// Waiting for [`CoreCommand::PazaakWager`].
    Wager,
    /// The player's turn: play a card, end the turn or stand.
    PlayerTurn,
    /// The opponent's turn: the core plays it over the next ticks.
    OpponentTurn,
    /// A set is over; the next begins after a pause.
    SetOver,
}

/// (v30) One side's table.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PazaakTableView {
    /// The cards in play order.
    pub cards: Vec<PazaakTableCard>,
    /// The total.
    pub total: i32,
    /// The side stands.
    pub standing: bool,
    /// Sets won.
    pub sets_won: u8,
}

/// (v30) The Pazaak match as a frontend shows it (ADR-0043). A frontend draws
/// both tables, the totals, the player's `hand` (the opponent's hand is
/// hidden: `opponent_hand_left` counts it), the sets won and whose turn it
/// is, and offers `can_play_card`, `can_end_turn`, `can_stand` and, in the
/// wager stage, a stake between 0 and `max_bet`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PazaakView {
    /// Where the match is.
    pub stage: PazaakStage,
    /// The set being played, from 1.
    pub set: u8,
    /// The row of `pazaakdecks.2da` the opponent plays.
    pub opponent_deck: i32,
    /// The opponent creature of the call, when it named one.
    pub opponent: Option<EntityId>,
    /// The call asked for the tutorial.
    pub tutorial: bool,
    /// The largest stake the call allows.
    pub max_wager: u32,
    /// The largest stake now: the smaller of `max_wager` and the credits.
    pub max_bet: u32,
    /// The stake (0 until it is set).
    pub wager: u32,
    /// The party's credits.
    pub credits: u32,
    /// The player's table.
    pub player: PazaakTableView,
    /// The opponent's table.
    pub opponent_table: PazaakTableView,
    /// The player's hand (empty until the stake is set).
    pub hand: Vec<PazaakHandCard>,
    /// Cards the opponent has left in its hand.
    pub opponent_hand_left: u8,
    /// A hand card was played this turn.
    pub card_played_this_turn: bool,
    /// How the last set came out.
    pub last_set: Option<PazaakSetOutcome>,
    /// It is the player's turn and a hand card can be played.
    pub can_play_card: bool,
    /// It is the player's turn.
    pub can_end_turn: bool,
    /// It is the player's turn.
    pub can_stand: bool,
    /// (v53) In a tutorial match a frontend asks before the player plays a hand
    /// card on a total below this; `None`: it does not ask.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub card_warning_below: Option<i32>,
}

/// (v11) One slot on the party selection screen.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PartySlotView {
    /// The NPC id (the party table slot).
    pub npc: i32,
    /// The creature template (lowercase), when the slot has one.
    pub template: Option<String>,
    /// The slot may be picked (`SetNPCSelectability`).
    pub selectable: bool,
    /// The call forced this NPC: it is always picked and cannot be taken
    /// out.
    pub forced: bool,
    /// The slot is picked now (the forced ones, the current members, and
    /// whatever the pick was last changed to).
    pub chosen: bool,
    /// The creature that stands for the slot in the module, when there
    /// is one.
    pub entity: Option<EntityId>,
    /// (ADR-0056 decision 14, appended within v40) The stance kept for the
    /// slot, in the party or not. Left out of the wire form while Balanced.
    #[serde(default, skip_serializing_if = "PartyStance::is_balanced")]
    pub stance: PartyStance,
}

/// (v11) The party selection screen as a frontend shows it (ADR-0027
/// amendment 1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PartySelectionView {
    /// The exit script (lowercase; empty when none).
    pub exit_script: String,
    /// The forced NPC ids.
    pub forced: Vec<i32>,
    /// The most NPCs that can be picked (the party size less the player).
    pub max_picks: u32,
    /// The slots of the party table by NPC id.
    pub slots: Vec<PartySlotView>,
}

/// (v9) What changed the leader (ADR-0027).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum LeaderCause {
    /// A [`CoreCommand::SetLeader`].
    Command,
    /// A script (`SetPartyLeader`).
    Script,
    /// The old leader left the party or was destroyed or died, and the next
    /// member took over.
    Succession,
}

/// (v9) Why a member left the party (ADR-0027).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum PartyLeaveReason {
    /// A script removed it (`RemovePartyMember`).
    Removed,
    /// It was destroyed.
    Destroyed,
}

/// (v9) One NPC of the party table (ADR-0027).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AvailableNpcView {
    /// The NPC id (the party table slot).
    pub npc: i32,
    /// The NPC may be picked for the party.
    pub selectable: bool,
    /// The creature that stands for it in the loaded module, if there is
    /// one.
    pub entity: Option<EntityId>,
    /// The creature is an active party member.
    pub in_party: bool,
}

/// (v9) The party table as a frontend can show it (ADR-0027).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PartyView {
    /// The leader.
    pub leader: Option<EntityId>,
    /// The active members in join order, the player first.
    pub members: Vec<EntityId>,
    /// The most active members the party holds, the player included.
    pub max_members: u32,
    /// Solo mode.
    pub solo: bool,
    /// The available NPCs by NPC id.
    pub available: Vec<AvailableNpcView>,
}

/// (v6) The presentation of a conversation (DLG `ConversationType`, and the
/// shape of its first entry for barks; ADR-0018).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum DialogueKind {
    /// A normal conversation (type 0, and any type other than 1).
    Cinematic,
    /// A computer terminal (type 1).
    Computer,
    /// A one-liner: the first entry's only reply is empty and ends the
    /// conversation. It does not change the play context or the camera.
    Bark,
}

/// (v6) What asked for a conversation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum DialogueStartSource {
    /// `ActionStartConversation` reached the front of `caller`'s queue.
    Action {
        /// The object whose queue held the action.
        caller: ScriptObject,
    },
    /// `BeginConversation`, called by a script with `caller` as
    /// `OBJECT_SELF`; `in_dialog_hook` when that script was the owner's
    /// dialogue hook (`OnDialog`) fired by `ActionStartConversation`.
    Begin {
        /// `OBJECT_SELF` of the calling script.
        caller: ScriptObject,
        /// Called from the owner's dialogue hook.
        in_dialog_hook: bool,
    },
}

/// (v6) Why a start request was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum DialogueRefusal {
    /// A conversation is already in progress or starting.
    Busy,
    /// No conversation of that name is loaded (or none could be named).
    Missing,
    /// The owner or the listener does not exist.
    NoParticipant,
}

/// (v6) Why a conversation ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum DialogueEndReason {
    /// It ran to an end: an entry without offered replies, or a reply with
    /// no passing next entry. The end script runs.
    Finished,
    /// No starting entry passed its condition. The end script runs.
    NoStartingEntry,
    /// The player aborted it (`AbortConversation`). The abort script runs.
    PlayerAbort,
    /// Its owner was destroyed. The abort script cannot run (no
    /// `OBJECT_SELF`).
    OwnerGone,
    /// After a load, the conversation's resource is missing or has another
    /// digest than the one saved. Nothing runs.
    ContentChanged,
}

/// (v6) Where a line's length came from (ADR-0018).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum NodeTiming {
    /// The voice-over's WAV header.
    VoiceOver,
    /// The node's `Delay` field (seconds).
    Delay,
    /// The text-length rule (talk-table text length).
    Text,
    /// The default length (no voice-over, no delay, no known text length).
    Default,
    /// (v11) The entry's camera animation, read from the camera model
    /// (ADR-0029 amendment 1).
    CameraAnimation,
}

/// (v6) Why a condition counted as false without returning one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum ConditionFailure {
    /// The script aborted.
    Aborted,
    /// The script ran out of instructions.
    BudgetExhausted,
    /// The script is not loaded.
    ProgramMissing,
    /// The script completed without leaving an `int`.
    NoValue,
    /// The run was refused (nesting limit or tick budget).
    Refused,
}

/// (v6) What changed a journal quest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum JournalSource {
    /// A dialogue node's `Quest` / `QuestEntry` fields.
    Dialogue,
    /// A script routine.
    Script,
}

/// (v6) A line's text as the core carries it: a talk-table reference, and
/// whether the node embeds text of its own. The text itself is resolved by
/// a query (ADR-0016 decision 6), never put in a snapshot or an event.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct DialogueText {
    /// The talk-table string reference, if any.
    pub strref: Option<u32>,
    /// The node carries embedded substrings.
    pub embedded: bool,
}

impl DialogueText {
    /// No text at all (an empty reply is a "continue").
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.strref.is_none() && !self.embedded
    }
}

/// (v6) One custom token value (`SetCustomToken`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TokenValue {
    /// The token number (`<CUSTOMn>`).
    pub number: i32,
    /// The value, as the script set it.
    pub value: String,
}

/// (v6) One offered reply.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReplyView {
    /// Index into the offered replies (what `SelectReply` names).
    pub index: u32,
    /// Index into the conversation's reply list.
    pub reply: u32,
    /// The reply's text.
    pub text: DialogueText,
    /// (v34) Taken before, with nothing left to take further down its branch
    /// (ADR-0046). A frontend shows it as spent; it can still be selected.
    #[serde(default)]
    pub exhausted: bool,
}

/// (v6) A camera directive of a conversation entry (DLG `CameraAngle`,
/// `CameraID`, `CameraAnimation`, the root `CameraModel`) or of
/// `SetDialogPlaceableCamera`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CameraShot {
    /// `CameraAngle` as stored (0 when absent).
    pub angle: u32,
    /// `CameraID` (or the `SetDialogPlaceableCamera` argument), when set.
    pub camera_id: Option<i32>,
    /// The static camera of the area with that id, when one exists.
    pub static_camera: Option<EntityId>,
    /// `CameraAnimation`, when set.
    pub animation: Option<u16>,
    /// The conversation's `CameraModel` (lowercase), when set.
    pub model: Option<String>,
    /// (v11) `CamFieldOfView` of the entry in thousandths of a degree, when the
    /// entry sets one (0 and absent mean unset). It is the vertical field of
    /// view of a camera animation's shot (ADR-0029 amendment 1).
    #[serde(default)]
    pub field_of_view_millideg: Option<u32>,
    /// (v39, appended; ADR-0029 amendment 6) `CamVidEffect` of the entry: a
    /// row of `videoeffects.2da`, drawn while the entry is current. Row 0 is a
    /// real effect; -1 and an absent field are no effect (`None`). A frontend
    /// ends the effect with the conversation, which removes the shot.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub video_effect: Option<i32>,
    /// (v39, appended; ADR-0029 amendment 7) `CamHeightOffset` of the entry in
    /// millimetres: how far a speaker shot's camera stands above (or, when
    /// negative, below) where the shot would put it. `None` for an absent,
    /// zero or non-finite field. Provisional meaning.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub camera_height_offset_mm: Option<i32>,
    /// (v39, appended; ADR-0029 amendment 7) `TarHeightOffset` of the entry in
    /// millimetres: the same for the point a speaker shot looks at.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_height_offset_mm: Option<i32>,
    /// (v43, appended; ADR-0029 amendment 11) For a dynamic
    /// shot whose node has `CameraAngle` 0: the angle the conversation's shot
    /// cycle gives it (1, 2 or 3; 2 for the first entry and the first reply
    /// cut). `None` for every other shot.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cycled_angle: Option<u32>,
    /// (v43, appended) The conversation sets `OldHitCheck`:
    /// legacy framing (no camera hook, no side inversion on a swapped pair,
    /// the eye pulled in every frame instead of a cut to a close-up).
    #[serde(default, skip_serializing_if = "is_false")]
    pub old_hit_check: bool,
    /// (v43, appended) `CU_PB_Range` of `dialoganimations.2da`
    /// in millimetres for the speaker's node animation (`Animation` 10000 and
    /// up), when it is set and not zero.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speaker_pullback_mm: Option<i32>,
    /// (v43, appended) The same for the listener's node animation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub listener_pullback_mm: Option<i32>,
    /// (v43, appended) The cut taken when the player's reply
    /// is awaited: the first offered reply's camera, with the player as the
    /// speaker and the previous speaker as the listener.
    #[serde(default, skip_serializing_if = "is_false")]
    pub reply_wait: bool,
}

/// (v6) Where a conversation stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum DialoguePhase {
    /// The entry's line is being spoken for `ticks_left` more ticks.
    Speaking {
        /// Ticks until the line ends (counted down while not paused).
        ticks_left: u64,
    },
    /// The line has ended; a reply is awaited.
    AwaitingReply,
}

/// (v6) The conversation in progress, in every snapshot while one is
/// (ADR-0016 decision 6, ADR-0018). Integers only.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DialogueView {
    /// The conversation.
    pub conversation: ConversationId,
    /// Cinematic, computer or bark.
    pub kind: DialogueKind,
    /// Its owner.
    pub owner: ScriptObject,
    /// The current speaker.
    pub speaker: Option<EntityId>,
    /// The current listener.
    pub listener: Option<EntityId>,
    /// The current node.
    pub node: DialogueNodeId,
    /// Index of the current entry.
    pub entry: u32,
    /// Its text.
    pub text: DialogueText,
    /// (v14) The selected voice-over resref (lowercase), when its WAV header
    /// resolved. `Sound` takes precedence over `VO_ResRef`.
    #[serde(default)]
    pub voice_resref: Option<String>,
    /// (v16) Candidate lip sync resrefs (lowercase, deduplicated, Sound then VO_ResRef).
    #[serde(default)]
    pub lip_resrefs: Vec<String>,
    /// The offered replies.
    pub replies: Vec<ReplyView>,
    /// Speaking or awaiting a reply.
    pub phase: DialoguePhase,
    /// Paused by a script.
    pub paused: bool,
    /// `SkipNode` is accepted (while the line is spoken).
    pub skippable: bool,
    /// (v15) Actor staging record for animated cutscenes (ADR-0033).
    #[serde(default)]
    pub staging: Option<DialogueStagingView>,
    /// (v15) The active camera directive in force (ADR-0033).
    #[serde(default)]
    pub active_camera: Option<ActiveCameraView>,
    /// (v22) The conversation file asks that its participants' held items
    /// (weapons) are hidden while it lasts (the DLG byte `UnequipItems`;
    /// ADR-0018 amendment 4). Off when the file has no such field. A bark has
    /// no conversation context, so a frontend ignores the flag for one.
    #[serde(default)]
    pub hides_held_items: bool,
    /// (v22) The conversation file asks that its participants' head gear is
    /// hidden while it lasts (the DLG byte `UnequipHItem`; ADR-0018
    /// amendment 4). Off when the file has no such field.
    #[serde(default)]
    pub hides_head_gear: bool,
}

/// (v15) A bound participant's authoritative staging playback state in an
/// animated conversation (ADR-0033).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StagedActorView {
    /// The entity participating in staging.
    pub entity: EntityId,
    /// The resolved stunt model resref (lowercase).
    pub stunt_model: String,
    /// The active animation clip name (lowercase), or `None` if awaiting first clip.
    pub clip: Option<String>,
    /// Generation counter incremented each time a new clip starts.
    pub generation: u64,
    /// Tick when the active clip started.
    pub start_tick: Tick,
    /// Playback ticks elapsed since the clip began, through a script's pause
    /// of the conversation as well (ADR-0018 amendment 53).
    pub elapsed_playback_ticks: u64,
    /// Duration of the active clip in ticks.
    pub duration_ticks: u64,
    /// Whether the active clip loops.
    pub looping: bool,
    /// True while the conversation is paused; the clip goes on.
    pub paused: bool,
}

/// (v15) The actor staging record owned by the conversation (ADR-0033).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DialogueStagingView {
    /// The conversation identity.
    pub conversation: ConversationId,
    /// Deterministically ordered actor staging states (sorted by `EntityId`).
    pub actors: Vec<StagedActorView>,
}

impl DialogueStagingView {
    /// Look up the staging view of `entity`.
    #[must_use]
    pub fn actor(&self, entity: EntityId) -> Option<&StagedActorView> {
        self.actors.iter().find(|a| a.entity == entity)
    }

    /// Whether `entity` is currently owned by staging.
    #[must_use]
    pub fn is_staged(&self, entity: EntityId) -> bool {
        self.actors.iter().any(|a| a.entity == entity)
    }
}

/// (v15) The active camera directive in force for a conversation (ADR-0033).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActiveCameraView {
    /// The conversation identity.
    pub conversation: ConversationId,
    /// The conversation node that originated the active shot.
    pub node: DialogueNodeId,
    /// The directive shot parameters.
    pub shot: CameraShot,
    /// Tick when the shot was issued.
    pub start_tick: Tick,
    /// Playback ticks elapsed for this shot, through a script's pause of the
    /// conversation as well (ADR-0018 amendment 53).
    pub elapsed_playback_ticks: u64,
    /// True while the conversation is paused; the flight goes on.
    pub paused: bool,
}

/// (v6) A read-only question to the core (ADR-0016 decision 4). Answered
/// by `World::query` between steps; never hashed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum Query {
    /// The text of the conversation in progress, resolved from the
    /// profile's talk table with the line's custom tokens.
    DialogueText,
    /// (v7) Every object with a default action, for `actor`, in canonical
    /// order (ground distance in millimetres, then `EntityId`; ADR-0016
    /// decision 5, ADR-0020).
    Affordances {
        /// Whose affordances.
        actor: EntityId,
    },
    /// (v9) The party table: leader, members, the available NPCs (ADR-0027).
    Party,
    /// (v11) The party selection screen: its forced NPCs and slots, when it is
    /// open (ADR-0027 amendment 1).
    PartySelection,
    /// (v9) What `owner` holds in its pack, or what a container holds, in
    /// order (ADR-0025 amendment 1). Equipped items are not in it.
    Inventory {
        /// A creature, the player or a container.
        owner: EntityId,
    },
    /// (v9) What `owner` wears or wields, by slot.
    Equipment {
        /// A creature or the player.
        owner: EntityId,
    },
    /// (v11) The Force powers `owner` knows, with cost and reach (ADR-0030).
    Powers {
        /// A creature or the player.
        owner: EntityId,
    },
    /// (v18) Character status: health, alive state, pending level, derived skills, and active action (ADR-0035).
    CharacterStatus {
        /// Whose status.
        actor: EntityId,
    },
    /// (v18) Journal quest entries in stable alphabetical order by lowercase tag (ADR-0035).
    Journal,
    /// (v18) Default level-up choices computed by the rules progression policy for one pending level (ADR-0035).
    DefaultLevelUpChoices {
        /// Whose level-up choices.
        actor: EntityId,
    },
    /// (v18) Item activation, use category, target kinds, stack/charges, and slot equipment comparisons (ADR-0035).
    ItemOptions {
        /// The actor querying or evaluating the item.
        actor: EntityId,
        /// The item to evaluate.
        item: ItemId,
    },
    /// (v18) Active conversation resource identity and entry index for plot graph binding (ADR-0035).
    DialogueIdentity,
    /// (v19) A store: its stock with prices, what it pays for the leader's
    /// pack, and whether it is the open one (ADR-0037).
    Store {
        /// The store entity.
        store: EntityId,
    },
    /// (v19) The party's credits (ADR-0037).
    Credits,
    /// (v21) What one pending level of `actor` may take, class by class
    /// (ADR-0038). The checks are those `LevelUp` validates with, so every
    /// pick offered is accepted when sent alone.
    LevelUpOptions {
        /// Whose level.
        actor: EntityId,
    },
    /// (v21) The derived character sheet of a creature (ADR-0038).
    CharacterSheet {
        /// Whose sheet.
        actor: EntityId,
    },
    /// (v21) The journal of [`Query::Journal`] with quest names and the
    /// text of each current entry (ADR-0038).
    JournalText,
    /// (v25) The galaxy map, when it is open (ADR-0040).
    GalaxyMap,
    /// (v30) The upgrade screen, when it is open: the party's items that
    /// have upgrade slots (ADR-0030 amendment 5).
    UpgradeScreen,
    /// (v30) One item's upgrade slots, what is in them, which pack items
    /// fit each, and the properties that wait for an upgrade. A pure
    /// function of the world; it answers whether or not the screen is open.
    UpgradeItem {
        /// The weapon or armour.
        item: ItemId,
    },
    /// (v44) The item creation side of the open upgrade screen: the
    /// station's recipes with cost and availability, and what it can break
    /// down (ADR-0065).
    CraftScreen,
    /// (v46) The swoop upgrade screen, when it is open (ADR-0066).
    SwoopUpgradeScreen,
    /// (v30) The Pazaak match, when one is open (ADR-0043).
    Pazaak,
    /// (v36) The static scene of the open real minigame (ADR-0049).
    MinigameScene,
    /// (v35) What each party member is doing in combat (ADR-0047).
    CombatStatus,
    /// (v35) What one attack would do (ADR-0047): chance, damage, critical.
    /// Rolls nothing and changes nothing.
    AttackPreview {
        /// The attacker.
        actor: EntityId,
        /// The target.
        target: EntityId,
        /// The mode, as `ModeAttack` would take it; `None` for a plain attack.
        mode: Option<AttackMode>,
    },
    /// (v35) The party's items with an activation power, grouped (ADR-0047).
    Quickbar {
        /// Whose quickbar; an actor outside the party has none.
        actor: EntityId,
    },
    /// (v35) The sphere a power reaches, for a preview (ADR-0047). Changes
    /// nothing.
    PowerArea {
        /// Who would use it.
        actor: EntityId,
        /// The power (a row of `spells.2da`).
        power: i32,
    },
    /// (v39, ADR-0047 am. 4) Whether an attack of `actor` on `target` would
    /// be wasted on the target's defences, why, and a better option the
    /// actor has (the combat hint). Rolls nothing and changes nothing.
    AttackEffectiveness {
        /// The attacker.
        actor: EntityId,
        /// The target.
        target: EntityId,
        /// The attack judged.
        attack: HintAttack,
    },
}

/// (v6) The answer to one [`Query`], in request order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum QueryResult {
    /// No conversation in progress (`None`), or its text.
    DialogueText(Option<DialogueTextView>),
    /// (v7) The affordances of the actor (empty when it does not exist).
    Affordances(Vec<Affordance>),
    /// (v9) The party table.
    Party(PartyView),
    /// (v11) The party selection screen, when one is open.
    PartySelection(Option<PartySelectionView>),
    /// (v9) The pack or contents, empty for an owner that holds nothing or
    /// does not exist.
    Inventory(Vec<ItemView>),
    /// (v9) The equipment by slot, empty for an owner that wears nothing.
    Equipment(Vec<EquippedView>),
    /// (v11) The powers `owner` knows, by row; empty for an owner that knows
    /// none or does not exist.
    Powers(Vec<PowerView>),
    /// (v18) Character status, or `None` if the entity does not exist or has no creature sheet.
    CharacterStatus(Option<CharacterStatusView>),
    /// (v18) Journal quest entries, in alphabetical order by lowercase tag.
    Journal(Vec<JournalEntryView>),
    /// (v18) Default level-up choices or a typed refusal.
    DefaultLevelUpChoices(Result<LevelUpChoices, LevelUpRefusal>),
    /// (v18) Item activation and equipment options, or `None` if the item or actor does not exist.
    ItemOptions(Option<ItemOptionsView>),
    /// (v18) Active conversation identity, or `None` if no conversation is active.
    DialogueIdentity(Option<DialogueIdentityView>),
    /// (v19) The store, or `None` when the entity is not a store.
    Store(Option<StoreView>),
    /// (v19) The party's credits.
    Credits(u32),
    /// (v21) The options of one pending level, or the refusal `LevelUp`
    /// would give for the actor and its state (not a pick refusal).
    LevelUpOptions(Result<LevelUpOptionsView, LevelUpRefusal>),
    /// (v21) The character sheet, or `None` when the entity does not exist
    /// or has no creature sheet.
    CharacterSheet(Option<CharacterSheetView>),
    /// (v21) The journal with texts, in the order of [`QueryResult::Journal`].
    JournalText(Vec<JournalTextView>),
    /// (v25) The galaxy map, or `None` when none is open.
    GalaxyMap(Option<GalaxyMapView>),
    /// (v30) The open upgrade screen, or `None`.
    UpgradeScreen(Option<UpgradeScreenView>),
    /// (v30) One item's upgrade slots, or `None` when the item is unknown.
    UpgradeItem(Option<UpgradeItemView>),
    /// (v44) The item creation side of the open screen, or `None` when no
    /// screen is open or the game has no crafting.
    CraftScreen(Option<CraftScreenView>),
    /// (v46) The open swoop upgrade screen, or `None`.
    SwoopUpgradeScreen(Option<SwoopUpgradeScreenView>),
    /// (v30) The Pazaak match, or `None` when none is open.
    Pazaak(Option<PazaakView>),
    /// (v36) The static scene of the open real minigame, or `None`.
    MinigameScene(Option<MinigameSceneView>),
    /// (v35) Each party member, in party order (ADR-0047).
    CombatStatus(Vec<MemberCombatView>),
    /// (v35) The preview, or why there is none.
    AttackPreview(Result<AttackPreviewView, AttackPreviewRefusal>),
    /// (v35) The quickbar, by base item and power.
    Quickbar(Vec<QuickbarEntry>),
    /// (v35) The sphere of a power; `None` when it has none to draw.
    PowerArea(Option<PowerAreaView>),
    /// (v39, ADR-0047 am. 4) The combat hint, or why there is none.
    AttackEffectiveness(Result<EffectivenessView, AttackPreviewRefusal>),
}

/// (v35) What the sphere of a power is centred on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PowerAreaCentre {
    /// The object or place aimed at.
    Target,
    /// The one who uses it.
    Caster,
}

/// (v35) The answer to [`Query::PowerArea`]: the largest sphere the power's
/// impact script searches.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PowerAreaView {
    /// The radius in millimetres.
    pub radius_mm: i64,
    /// What it is centred on.
    pub centre: PowerAreaCentre,
}

// ---- (v35) combat status (ADR-0047) ----------------------------------------------

/// (v35) What a combat action is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum CombatActionKind {
    /// An attack, with or without a mode.
    Attack,
    /// A Force power or another cast with no item.
    Cast,
    /// The use of an item.
    Item,
    /// Anything else on the queue.
    Other,
}

/// (v35) An action on a queue or an order list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct CombatActionView {
    /// Its id.
    pub action: ActionId,
    /// What it is.
    pub kind: CombatActionKind,
    /// The object it aims at.
    pub target: Option<EntityId>,
    /// The place it aims at.
    pub point: Option<Position>,
    /// The power it casts (a row of `spells.2da`).
    pub power: Option<i32>,
    /// The attack mode of its round.
    pub mode: Option<AttackMode>,
    /// The item it uses.
    pub item: Option<ItemId>,
    /// It was given as an order, not as the attack the character returns to.
    pub order: bool,
}

/// (v35) The times of the round or cast at the front of a queue.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct CombatRoundView {
    /// Its first tick.
    pub start: Tick,
    /// When the first hit lands or the power takes effect.
    pub hit: Tick,
    /// When the attack clip ends (none on a cast).
    pub visual_end: Option<Tick>,
    /// Its last tick.
    pub end: Tick,
}

/// (v35) One party member in combat (`Query::CombatStatus`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemberCombatView {
    /// The member.
    pub member: EntityId,
    /// The action at the front of its queue.
    pub current: Option<CombatActionView>,
    /// That action's round or cast in progress.
    pub round: Option<CombatRoundView>,
    /// While an order runs at the front: the attack behind it, which resumes
    /// when the order ends.
    pub resumes: Option<CombatActionView>,
    /// Its orders, next first.
    pub orders: Vec<CombatActionView>,
    /// The tick the next free item is allowed; `None` when one is allowed
    /// now.
    pub next_free_item: Option<Tick>,
}

/// (v35) Why [`Query::AttackPreview`] gives no preview.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum AttackPreviewRefusal {
    /// The actor does not exist or is not a creature.
    UnknownActor,
    /// The target does not exist.
    UnknownTarget,
    /// `Attack` or `ModeAttack` would refuse it for this reason.
    Attack(AttackRefusal),
    /// (v39, ADR-0047 am. 4) [`Query::AttackEffectiveness`] only: the actor
    /// does not know the power, or the item is not the party's or casts no
    /// power of the profile's table.
    Unavailable,
}

/// (v39, ADR-0047 am. 4) The attack [`Query::AttackEffectiveness`] judges.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum HintAttack {
    /// The actor's weapon now, with a mode as `ModeAttack` would take it.
    Weapon {
        /// The mode; `None` for a plain attack.
        mode: Option<AttackMode>,
    },
    /// A Force power the actor knows (a row of `spells.2da`).
    Power {
        /// The power.
        power: i32,
    },
    /// An item of the party's packs used on the target (a grenade): judged by
    /// the power it casts.
    Item {
        /// The item.
        item: ItemId,
    },
}

/// (v39, ADR-0047 am. 4) How much of an attack gets through.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[non_exhaustive]
pub enum HintVerdict {
    /// Most of it gets through.
    Full,
    /// At least the reduced share is removed (provisional 50 per cent).
    Reduced,
    /// At least the wasted share is removed (provisional 90 per cent), or the
    /// target is immune.
    Wasted,
}

/// (v39, ADR-0047 am. 4) One reason an attack loses damage. Damage types are
/// `DAMAGE_TYPE_*` bits; naming them is the frontend's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum HintReason {
    /// A force shield absorbs damage of this type.
    Shield {
        /// The damage type absorbed.
        damage_type: i32,
    },
    /// The target's damage immunity to this type removes some or all of it.
    Immune {
        /// The damage type.
        damage_type: i32,
    },
    /// Damage resistance (and toughness feats) remove this much of a hit.
    Resisted {
        /// Points of an average hit.
        amount: i32,
    },
    /// Damage reduction removes this much of a hit; a weapon of greater
    /// damage power passes it.
    DamageReduction {
        /// Points of an average hit.
        amount: i32,
    },
    /// The target deflects bolts.
    Deflected,
    /// The target's Force resistance stops the power this often.
    ForceResisted {
        /// Whole per cent.
        percent: u32,
    },
    /// The target is immune to the power.
    SpellImmune,
    /// The target has the immunity (`IMMUNITY_TYPE_*`) the power's
    /// `immunitytype` names.
    EffectImmune {
        /// The `IMMUNITY_TYPE_*` value.
        immunity_type: i32,
    },
}

/// (v39, ADR-0047 am. 4) A better option the attacker has.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum HintAlternative {
    /// Equip this weapon (or, for a power or item judged, attack with the
    /// weapon in hand).
    Weapon {
        /// The weapon.
        item: ItemId,
    },
    /// Use this Force power.
    Power {
        /// The power.
        power: i32,
    },
    /// Use this item (a grenade), the lowest id of its quickbar group.
    Item {
        /// The item.
        item: ItemId,
    },
}

/// (v39, ADR-0047 am. 4) The answer to [`Query::AttackEffectiveness`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EffectivenessView {
    /// The attacker.
    pub actor: EntityId,
    /// The target.
    pub target: EntityId,
    /// The attack judged.
    pub attack: HintAttack,
    /// How much gets through.
    pub verdict: HintVerdict,
    /// Why damage is lost, in a fixed order.
    pub reasons: Vec<HintReason>,
    /// The share of the attack lost, whole per cent 0 to 100.
    pub removed_percent: u32,
    /// An average hit before the target's defences; `None` for a power or
    /// item, whose damage the content does not state.
    pub incoming: Option<i32>,
    /// What gets through of an average hit; `None` as for `incoming`.
    pub expected: Option<i32>,
    /// A better option the actor has now, if any.
    pub better: Option<HintAlternative>,
}

/// (v35) Which side of the roll a [`PreviewTerm`] sits on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum PreviewTermKind {
    /// Adds to the attacker's d20 (`value` as it is added).
    Attack,
    /// Adds to the number the attacker's d20 plus bonus must reach.
    Defence,
    /// A per cent chance that a hit misses (concealment, a miss chance,
    /// blaster deflection, confusion, an unseen target); `value` is the
    /// per cent.
    MissChance,
    /// The defender may deflect the bolt with a d20 roll
    /// that is not part of the hit chance above: `value` is what it adds to
    /// that d20 (a hit that the roll deflects does not land).
    Deflection,
}

/// (v35) One signed term behind a hit chance, in the order they are summed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PreviewTerm {
    /// Which side it is on.
    pub kind: PreviewTermKind,
    /// Where it comes from (none for a [`PreviewTermKind::MissChance`]).
    pub source: Option<ModifierSource>,
    /// Its signed value.
    pub value: i32,
}

/// (v35) A damage range, both ends included, before the target's
/// resistance and immunity (the `total` of a resolved `DamageRoll`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DamageRange {
    /// The least.
    pub min: i32,
    /// The most.
    pub max: i32,
}

/// (v35) What one attack of `actor` on `target` would do, asked of
/// [`Query::AttackPreview`]. It rolls nothing and changes nothing. It
/// describes the round's first main-hand attack; `attacks` is how many the
/// round makes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttackPreviewView {
    /// The attacker.
    pub actor: EntityId,
    /// The target.
    pub target: EntityId,
    /// The mode previewed.
    pub mode: Option<AttackMode>,
    /// The weapon is ranged.
    pub ranged: bool,
    /// The chance to hit, in whole per cent, 0 to 100, with the natural 1
    /// and 20 and the effects counted.
    pub hit_percent: u32,
    /// The sum of the [`PreviewTermKind::Attack`] terms.
    pub attack_bonus: i32,
    /// The sum of the [`PreviewTermKind::Defence`] terms.
    pub defence: i32,
    /// The lowest natural d20 that hits (2 to 20), before the effects.
    pub needed_roll: u32,
    /// The per cent chance a hit misses through the effects, 0 to 100.
    pub miss_percent: u32,
    /// The effects make every hit land.
    pub assured: bool,
    /// The effects deflect the attack: it cannot hit.
    pub deflected: bool,
    /// The damage of a hit that is not a critical.
    pub damage: DamageRange,
    /// The lowest natural d20 that threatens a critical (20: only a 20).
    pub threat_from: u32,
    /// The critical multiplier.
    pub critical_multiplier: u32,
    /// The damage of a confirmed critical.
    pub critical_damage: DamageRange,
    /// The chance a swing is a confirmed critical, in whole per cent.
    pub critical_percent: u32,
    /// How many attacks the round makes (modes, haste, a second weapon).
    pub attacks: u32,
    /// The terms behind the chance: attack, then defence, then miss chance.
    pub terms: Vec<PreviewTerm>,
}

/// (v35) One line of the quickbar (`Query::Quickbar`): the party's items of
/// one base item and power.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuickbarEntry {
    /// The base item (`baseitems.2da` row).
    pub base_item: i32,
    /// The power it casts (`spells.2da` row).
    pub power: i32,
    /// The units held across all stacks and all party members' packs.
    pub count: u32,
    /// An item to pass to `UseItem` (the lowest id of the group).
    pub item: ItemId,
    /// The power is cast against an enemy.
    pub hostile: bool,
    /// The item is thrown: a hostile power with a range.
    pub thrown: bool,
    /// A healing item: a friendly power in the healing talent category, by
    /// the same test as `ItemUseCategory::HealingItem`.
    pub healing: bool,
    /// The quick slot this entry shares with others of its kind (ADR-0047
    /// amendment 6), from the data only.
    pub group: QuickGroup,
    /// (ADR-0028 amendment 8) The item is used on its user only (an energy
    /// shield): it is never given to another member. Left out while false.
    #[serde(default, skip_serializing_if = "is_false")]
    pub self_only: bool,
}

/// The quick-slot group of a [`QuickbarEntry`] (ADR-0047 amendment 6): the
/// HUD shows one slot per group with a default the player picks. Decided
/// from the power's talent `category`, its `exclusion` cell and whether it is
/// hostile and thrown, never from a named item.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum QuickGroup {
    /// A friendly power in the healing talent family (`category` 0x14xx):
    /// medpacs, droid repair kits.
    Healing,
    /// A friendly power in the enhancement category 0x1808 with a nonzero
    /// `exclusion` (it does not stack with another of its exclusion).
    Stims,
    /// A friendly power in the enhancement category 0x1808 whose
    /// `exclusion` is 0 (energy shields).
    Shields,
    /// A hostile power with a range: thrown at an enemy.
    Grenades,
    /// Anything else.
    Other,
}

impl QuickGroup {
    /// The group's word, as the frontend adapter passes it on.
    #[must_use]
    pub const fn word(self) -> &'static str {
        match self {
            Self::Healing => "healing",
            Self::Stims => "stims",
            Self::Shields => "shields",
            Self::Grenades => "grenades",
            Self::Other => "other",
        }
    }
}

// ---- (v21) player screens (ADR-0038) ---------------------------------------------

/// (v21) A table row named for display: its number, its `label` column (a
/// resource label, never display text), the talk-table reference of its
/// name and the name resolved at the moment of the query (ADR-0025
/// amendment 2: the reference is state, the string is presentation and
/// appears only in query answers).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RowText {
    /// The row number in its table.
    pub row: i32,
    /// The row's `label` (empty when the table has none).
    pub label: String,
    /// The talk-table reference of the row's `name` column.
    pub name_ref: Option<u32>,
    /// The resolved name; `None` without a talk table or without text.
    pub name: Option<String>,
}

/// (v21) One skill a class can train at a pending level.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LevelUpSkillView {
    /// The skill (`skills.2da` row).
    pub skill: RowText,
    /// The class lists it as a class skill (1 point per rank); else it is
    /// cross-class (2 points per rank).
    pub class_skill: bool,
    /// Ranks held now.
    pub ranks: i32,
    /// Points one more rank costs.
    pub cost: i32,
    /// The most ranks the skill may hold at the new level.
    pub max_rank: i32,
}

/// (v21) A feat selectable at a pending level.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LevelUpFeatView {
    /// The feat (`feat.2da` row).
    pub feat: RowText,
    /// Selectable in a regular pick, and a regular pick is left.
    pub regular: bool,
    /// Selectable in a bonus pick, and a bonus pick is left. A feat for
    /// which only this is true is a bonus-feat choice. `LevelUp` spends a
    /// regular pick first when both are true.
    pub bonus: bool,
    /// Why the feat is listed but greyed out: neither
    /// `regular` nor `bonus` is true and this names the first requirement
    /// that is short. Absent for a selectable feat.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub needs: Option<LevelUpFeatNeed>,
}

/// What a greyed feat on the level-up screen still needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum LevelUpFeatNeed {
    /// This character level.
    Level(u32),
    /// This ability score (`ability` 0 strength to 5 charisma).
    Ability {
        /// The ability, 0 to 5.
        ability: u8,
        /// The score it needs.
        minimum: i32,
    },
    /// This base attack bonus.
    AttackBonus(i32),
    /// A rank in this skill (`skills.2da` row).
    Skill(i32),
}

/// (v21) What taking a pending level in one class gives and offers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LevelUpClassView {
    /// The class (`classes.2da` row).
    pub class: RowText,
    /// Levels the actor holds in the class now (0: a new class).
    pub held_levels: u32,
    /// The levels it would hold after this one.
    pub class_level: u32,
    /// Hit points the level adds (the table's gain, at least 1).
    pub hit_points: i32,
    /// Force points the level adds.
    pub force_points: i32,
    /// The change of the base attack bonus.
    pub attack_bonus: i32,
    /// The change of the base saves: fortitude, reflex, will.
    pub saves: [i32; 3],
    /// Skill points to spend: the level's and any unspent ones.
    pub skill_points: i32,
    /// Every skill the class can train, in table order.
    pub skills: Vec<LevelUpSkillView>,
    /// Feats the class grants at this class level without a pick.
    pub granted_feats: Vec<RowText>,
    /// Feat picks to spend: regular, bonus.
    pub feat_picks: [i32; 2],
    /// Every feat selectable now, in table order.
    pub feats: Vec<LevelUpFeatView>,
    /// Force power picks to spend.
    pub power_picks: i32,
    /// Every Force power learnable now, in table order.
    pub powers: Vec<RowText>,
}

/// (v21) The options of one pending level (the answer to
/// [`Query::LevelUpOptions`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LevelUpOptionsView {
    /// The actor.
    pub actor: EntityId,
    /// The hit dice now.
    pub level: u32,
    /// The level the actor reaches.
    pub new_level: u32,
    /// Ability-score points the level grants (0 at most levels). They do
    /// not carry to the next level.
    pub ability_points: u32,
    /// The six base ability scores in `ABILITY_*` order.
    pub abilities: [i32; 6],
    /// The classes the level may be taken in: the classes the actor holds,
    /// then the classes it could add, in table order within each group.
    pub classes: Vec<LevelUpClassView>,
}

/// (v21) One ability on the sheet.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SheetAbilityView {
    /// The base score.
    pub base: i32,
    /// The effective score (effects included).
    pub effective: i32,
    /// The effective score's modifier.
    pub modifier: i32,
}

/// (v21) A class held, as the sheet lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SheetClassView {
    /// The class (`classes.2da` row).
    pub class: RowText,
    /// Levels held in it.
    pub level: i32,
}

/// (v21) A skill on the sheet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SheetSkillView {
    /// The skill (`skills.2da` row).
    pub skill: RowText,
    /// Ranks bought.
    pub ranks: i32,
    /// The effective value: ranks, key ability modifier and bonuses.
    pub value: i32,
}

/// (v21) A Force power on the sheet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SheetPowerView {
    /// The power (`spells.2da` row).
    pub spell: RowText,
    /// The Force points it costs (0 when the profile has no cost for it).
    pub cost: i32,
}

/// (v21) The derived character sheet (the answer to
/// [`Query::CharacterSheet`]): the same numbers combat reads, none of them
/// stored.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CharacterSheetView {
    /// The creature.
    pub actor: EntityId,
    /// Talk-table references of the first and the last name.
    pub name_refs: [Option<u32>; 2],
    /// The name resolved (first and last joined by a space); `None` for a
    /// creature without one (the player is not named by the core).
    pub name: Option<String>,
    /// The classes in position order.
    pub classes: Vec<SheetClassView>,
    /// The hit dice (total level).
    pub level: u32,
    /// Experience points.
    pub experience: i32,
    /// Experience at which the next level starts; `None` at the level cap
    /// or without rules tables.
    pub next_level_experience: Option<i64>,
    /// The level the experience reaches when higher than `level`.
    pub pending_level: Option<u32>,
    /// The six abilities in `ABILITY_*` order.
    pub abilities: [SheetAbilityView; 6],
    /// Current hit points.
    pub hit_points: i32,
    /// Maximum hit points (derived).
    pub max_hit_points: i32,
    /// Current Force points.
    pub force_points: i32,
    /// Maximum Force points.
    pub max_force_points: i32,
    /// The defence.
    pub defence: i32,
    /// The base attack bonus of the class list.
    pub base_attack_bonus: i32,
    /// The attack bonus with a melee weapon: base, effective Strength
    /// modifier and the bonuses of effects.
    pub melee_attack_bonus: i32,
    /// The attack bonus with a ranged weapon (Dexterity instead).
    pub ranged_attack_bonus: i32,
    /// The saves against no type: fortitude, reflex, will.
    pub saves: [i32; 3],
    /// Every skill of the profile's table, in table order.
    pub skills: Vec<SheetSkillView>,
    /// The feats held, in the order the sheet lists them.
    pub feats: Vec<RowText>,
    /// The Force powers known, in list order.
    pub powers: Vec<SheetPowerView>,
    /// `GoodEvil`: 0 (dark side) to 100 (light side); 50 is neutral.
    pub alignment: i32,
    /// (v38) The mastery held now.
    pub mastery: Option<AlignmentMastery>,
    /// (v46, ADR-0066) The creature's Force forms (KotOR II). `None`, and
    /// left out of the wire form, in a game without forms and for a
    /// creature that knows none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub forms: Option<FormsView>,
}

/// (v21) One journal entry with its texts (an element of the answer to
/// [`Query::JournalText`]).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct JournalTextView {
    /// Lowercase quest tag, as in [`JournalEntryView::tag`].
    pub tag: String,
    /// Quest state, as in [`JournalEntryView::state`].
    pub state: i32,
    /// The journal's sort priority of the quest (lower first), when the
    /// journal defines the quest.
    pub priority: Option<u32>,
    /// Talk-table reference of the quest's name.
    pub name_ref: Option<u32>,
    /// The quest's name resolved.
    pub name: Option<String>,
    /// Talk-table reference of the current entry's text.
    pub text_ref: Option<u32>,
    /// The current entry's text resolved; `None` when the journal has no
    /// entry for the state.
    pub text: Option<String>,
    /// The current entry completes the quest.
    pub ends_quest: bool,
}

/// (v18) Character status: health, alive state, pending level, derived skills, and active action (ADR-0035).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CharacterStatusView {
    /// The actor.
    pub actor: EntityId,
    /// Whether the actor is alive.
    pub alive: bool,
    /// Current hit points.
    pub current_hp: i32,
    /// Maximum hit points.
    pub max_hp: i32,
    /// Pending character level, if any.
    pub pending_level: Option<u32>,
    /// Effective skill values (ranks + modifiers + effects), indexed by `skills.2da` row.
    pub skills: BTreeMap<i32, i32>,
    /// Active front action on the actor's queue, if any.
    pub current_action: Option<CurrentActionView>,
}

/// (v18) Information about an entity's current action (ADR-0035).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CurrentActionView {
    /// Action id assigned by the world.
    pub action_id: ActionId,
    /// Kind of action.
    pub kind: ActionKind,
    /// Execution phase of the action.
    pub phase: ActionPhase,
    /// Target of the action, if any.
    pub target: Option<ActionTargetView>,
}

/// (v18) Action kinds exposed in the protocol (ADR-0035).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum ActionKind {
    DoCommand,
    Wait,
    MoveTo,
    MoveAway,
    JumpTo,
    Animate,
    StartConversation,
    PauseConversation,
    Interact,
    Item,
    Attack,
    Cast,
}

/// (v18) High-level phase of an action (ADR-0035).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum ActionPhase {
    Queued,
    Approaching,
    Executing,
    Committed,
}

/// (v18) Semantic target of an action (ADR-0035).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ActionTargetView {
    Entity(EntityId),
    Position(Position),
}

/// (v18) One journal quest entry (ADR-0035).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct JournalEntryView {
    /// Lowercase normalized quest tag.
    pub tag: String,
    /// Quest state integer.
    pub state: i32,
}

/// (v18) Normalized use classification of an item (ADR-0035).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum ItemUseCategory {
    /// Healing item for the one asked about: non-hostile use of category
    /// 0x1408 (a medpac) or 0x1404 (a droid repair kit) that fits its body.
    HealingItem,
    /// Another usable category.
    Other,
    /// Missing, unreadable or non-usable.
    Unknown,
}

/// (v18) Target kinds legal for using an item (ADR-0035).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct LegalTargetKinds {
    pub self_target: bool,
    pub creature: bool,
    pub placeable: bool,
    pub door: bool,
    pub item: bool,
}

/// (v18) Equipment eligibility and comparison for one slot (ADR-0035).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EquipmentSlotOption {
    /// Equipment slot number.
    pub slot: u8,
    /// Whether equipping into this slot is legal.
    pub legal: bool,
    /// Integer comparison relative to currently equipped gear:
    /// positive if candidate is an upgrade, 0 if equal/incomparable, negative if downgrade.
    /// Given for a legal slot, and for an item of the open store that would
    /// be legal once bought (`legal` is false until then).
    pub comparison: Option<i32>,
}

/// (v18) Item activation and equipment options (ADR-0035).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItemOptionsView {
    /// The item.
    pub item: ItemId,
    /// Activation power row in `spells.2da`, if usable.
    pub activation_power: Option<i32>,
    /// Raw talent category parsed from `spells.2da` `"category"`.
    pub raw_talent_category: Option<i32>,
    /// Normalized classification.
    pub use_category: ItemUseCategory,
    /// Target kinds legal for activation.
    pub legal_target_kinds: LegalTargetKinds,
    /// Charges remaining, if applicable.
    pub charges: Option<i32>,
    /// Current stack size.
    pub stack_size: u32,
    /// Equipment slot options.
    pub equipment: Vec<EquipmentSlotOption>,
}

/// (v18) Active dialogue resource identity and entry index (ADR-0035).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DialogueIdentityView {
    /// Conversation resource resref (lowercase).
    pub resref: String,
    /// Current dialogue entry index.
    pub entry: u32,
    /// Conversation instance ID.
    pub conversation_id: ConversationId,
}

/// (v6) Resolved text of the current entry and its offered replies. A text
/// is `None` when no talk table is attached and the node embeds none.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DialogueTextView {
    /// The node.
    pub node: DialogueNodeId,
    /// The entry's text.
    pub entry: Option<String>,
    /// The offered replies' texts, in offered order.
    pub replies: Vec<Option<String>>,
}

/// (v3) An object a script can be run on or refer to: the module, the area,
/// or an entity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum ScriptObject {
    /// The module.
    Module,
    /// The (single loaded) area.
    Area,
    /// An entity.
    Entity(EntityId),
}

/// (v3) An event hook of a script object (the content field that names the
/// script, per kind, is listed in `specs/scheduler.md`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum ScriptHook {
    /// Module `Mod_OnModLoad`.
    ModuleLoad,
    /// Module `Mod_OnClientEntr` (the player enters the module).
    ClientEnter,
    /// Periodic heartbeat (module, area, creatures, placeables, doors,
    /// triggers, encounters).
    Heartbeat,
    /// Creature `ScriptSpawn`.
    Spawn,
    /// User-defined event (`SignalEvent` with `EventUserDefined`).
    UserDefined,
    /// Area `OnEnter`, trigger `ScriptOnEnter`, encounter `OnEntered`.
    Enter,
    /// Area `OnExit`, trigger `ScriptOnExit`, encounter `OnExit`.
    Exit,
    /// (v6) Creature `ScriptDialogue` (`OnDialog`), fired when
    /// `ActionStartConversation` addresses the creature (ADR-0018).
    Dialogue,
    /// (v6) Creature `ScriptEndDialogu`, placeable `OnEndDialogue`: the
    /// owner's hook when its conversation ends.
    EndDialogue,
    /// (v7) Door and placeable `OnOpen` (ADR-0020).
    Open,
    /// (v7) Door and placeable `OnClosed`.
    Closed,
    /// (v7) Door and placeable `OnFailToOpen` (opening a locked one).
    FailToOpen,
    /// (v7) Placeable `OnUsed`.
    Used,
    /// (v8) Creature `ScriptAttacked` (`OnPhysicalAttacked`): a round
    /// against it started (ADR-0022).
    Attacked,
    /// (v8) Creature `ScriptDamaged` (`OnDamaged`).
    Damaged,
    /// (v8) Creature `ScriptDeath` (`OnDeath`).
    Death,
    /// (v8) Creature `ScriptEndRound` (`OnEndCombatRound`): a round of its
    /// attack ended.
    EndRound,
    /// (v8; ADR-0024) Creature `ScriptOnNotice` (`OnPerception`):
    /// fired for each seen, vanished, heard or inaudible change of the
    /// creature's perception. The kind and the object are read with
    /// `GetLastPerceived` and `GetLastPerception*`.
    Perception,
    /// (v9) Module `Mod_OnAcquirItem`: a party member gained an item
    /// (ADR-0025 amendment 1). `GetModuleItemAcquired` and
    /// `GetModuleItemAcquiredFrom` read it.
    AcquireItem,
    /// (v9) Module `Mod_OnUnAqreItem`: a party member lost an item.
    /// `GetModuleItemLost` and `GetModuleItemLostBy` read it.
    UnacquireItem,
    /// (v9) Door and placeable `OnInvDisturbed`: an item was put into or
    /// taken out of its inventory. `GetInventoryDisturbType`,
    /// `GetInventoryDisturbItem` and `GetLastDisturbed` read it.
    InventoryDisturbed,
    /// (v10) Creature `ScriptSpellAt` (`OnSpellCastAt`): a script signalled
    /// `EventSpellCastAt` to the creature (ADR-0028). `GetLastSpellCaster`,
    /// `GetLastSpell` and `GetLastSpellHarmful` read it.
    SpellCastAt,
    /// (v11) Door and placeable `OnUnlock`: a lock was opened by a skill or
    /// a key (ADR-0030).
    Unlock,
    /// (v11) Module `Mod_OnActvtItem`: an item was used. `GetItemActivated`,
    /// `GetItemActivator`, `GetItemActivatedTarget` and
    /// `GetItemActivatedTargetLocation` read it (ADR-0030).
    ActivateItem,
    /// (v29) Door, placeable and trigger `OnTrapTriggered` (ADR-0030
    /// amendment 3).
    TrapTriggered,
    /// (v29) Door, placeable and trigger `OnDisarm`.
    Disarm,
    /// (v31) Module `Mod_OnPlrDeath`: the player character died
    /// (`GetLastPlayerDied` reads who; ADR-0027 amendment 8).
    PlayerDeath,
}

/// (v3) What started a script run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ScriptSource {
    /// An event hook fired.
    Hook(ScriptHook),
    /// A `DelayCommand` continuation came due.
    Delay,
    /// An `AssignCommand` continuation ran on its assignee.
    Assign,
    /// An `ActionDoCommand` reached the front of its owner's action queue.
    DoCommand,
    /// (v6) A conversation ran one of its scripts (ADR-0018).
    Dialogue(DialogueScript),
    /// (v10) A Force power took effect: its impact script (`spells.2da`
    /// `impactscript` of this row) ran with the caster as `OBJECT_SELF`
    /// (ADR-0028).
    Spell(i32),
    /// (v11) The exit script of the party selection screen ran, with the
    /// module as `OBJECT_SELF` (ADR-0027 amendment 1).
    PartySelection,
    /// (v25) The galaxy map's selection script ran after `ChoosePlanet`,
    /// with the party leader as `OBJECT_SELF` (ADR-0040).
    GalaxyMap,
    /// (v30) The end script of a Pazaak match ran, with the party leader as
    /// `OBJECT_SELF` (ADR-0043).
    Pazaak,
    /// The rapid-transit script `k_sup_gohawk` ran after
    /// `RapidTransit`, with the party leader as `OBJECT_SELF` (ADR-0048
    /// amendment 2).
    RapidTransit,
    /// The map-open script `k_sup_guiopen` ran after
    /// `MapOpened`, with the party leader as `OBJECT_SELF`.
    MapOpened,
}

/// (v6) Which script of a conversation ran.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DialogueScript {
    /// A link's `Active` condition (starting list, an entry's replies, a
    /// reply's next entries).
    Condition,
    /// A node's `Script` (an entry when entered, a reply when taken).
    Node,
    /// The root `EndConversation` script.
    End,
    /// The root `EndConverAbort` script.
    Abort,
}

/// (v3) How a script run ended.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ScriptOutcome {
    /// Ran to its end.
    Completed,
    /// Aborted by the VM (`kind` is the VM error kind of ADR-0011, for
    /// example `division_by_zero` or `unbound_action`).
    Aborted {
        /// The error kind.
        kind: String,
        /// The failing instruction's byte offset, when known.
        offset: Option<u32>,
    },
    /// The per-script instruction budget ran out.
    BudgetExhausted,
}

/// (v3) Why a queued continuation or event did not run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum DropReason {
    /// Its `OBJECT_SELF` (the caller, or the assignee) no longer exists.
    CallerGone,
    /// The program it belongs to is not loaded (or has another digest).
    ProgramMissing,
    /// `AssignCommand` named an invalid object.
    InvalidAssignee,
    /// The synchronous event nesting limit was reached.
    NestingLimit,
    /// A synchronous (nested) run was refused because the tick's script
    /// instruction budget was already spent.
    TickBudget,
}

/// Read-only view of one entity.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntityView {
    /// Entity handle.
    pub id: EntityId,
    /// (v2) What the entity is.
    pub kind: EntityKind,
    /// Current position.
    pub position: Position,
    /// (v2) Current facing.
    pub facing: Facing,
    /// Current movement target: the goal of a planned path, if any.
    pub target: Option<Position>,
    /// (v5) The gait while the entity moves (`Run` on a path, the steer's
    /// gait while steered), `None` while idle (ADR-0015 decision 7).
    pub gait: Option<Gait>,
    /// (v12) True when the entity is dead (ADR-0010 amendment 4).
    pub dead: bool,
    /// (v12) Open state for doors and placeables (`Some(open)`), `None` for
    /// other entity kinds (ADR-0010 amendment 4).
    pub open: Option<bool>,
    /// (v12) True while the creature is in combat (ADR-0010 amendment 4).
    pub in_combat: bool,
    /// (v13) Lowercase model resref of equipped right-hand weapon, if any.
    pub right_weapon_model: Option<String>,
    /// (v13) Lowercase model resref of equipped left-hand weapon, if any.
    pub left_weapon_model: Option<String>,
    /// (v13) Combat animation wield code (0..=9).
    pub combat_wield: u8,
}

/// (v2) Static facts about one entity, from content. Part of [`ModuleView`],
/// never of a snapshot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntityDescriptor {
    /// Entity handle.
    pub id: EntityId,
    /// What the entity is.
    pub kind: EntityKind,
    /// Tag (from the GIT entry, else from the template), as stored.
    pub tag: Option<String>,
    /// Template resref (lowercase), if the entity has one.
    pub template: Option<String>,
    /// Model resref (lowercase) resolved from content (template -> 2DA row ->
    /// model), when one exists in the resource stack.
    pub model: Option<String>,
    /// Head model resref (lowercase) to attach at the body model's
    /// `headhook` node (ADR-0010 amendment, `specs/module-loading.md`):
    /// `Some` only for a creature whose body is a split ("B" model type)
    /// body and whose head row resolved to a model in the stack. Static,
    /// like the rest of the descriptor; `serde(default)` keeps older
    /// serialised views readable.
    #[serde(default)]
    pub head: Option<String>,
    /// Index of the entity in its GIT list (`None` for the player).
    pub git_index: Option<u32>,
    /// (v14) Resolved sound-object playback settings, with GIT instance
    /// overrides applied. Static content metadata only.
    #[serde(default)]
    pub sound_audio: Option<SoundObjectAudioView>,
}

/// (v14) Sound-object playback settings resolved from UTS content.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SoundObjectAudioView {
    /// The audio resrefs, in the UTS `Sounds` list order.
    pub resources: Vec<String>,
    /// Stable seed derived from session seed and entity identity.
    pub seed: u64,
    /// UTS base volume, in the resource's 0..127 units.
    pub volume: u8,
    /// UTS volume variation, in the resource's 0..127 units.
    pub volume_variation: u8,
    /// UTS pitch variation in thousandths (FLOAT field).
    pub pitch_variation_permille: u16,
    /// UTS repeat interval in milliseconds.
    pub interval_ms: u32,
    /// UTS repeat interval variation in milliseconds.
    pub interval_variation_ms: u32,
    /// Minimum audible distance in millimetres.
    pub min_distance_mm: u32,
    /// Vertical offset of the emitter from its entity, in millimetres.
    pub elevation_mm: i32,
    /// Maximum audible distance in millimetres.
    pub max_distance_mm: u32,
    /// The object uses positional attenuation.
    pub positional: bool,
    /// The object is active when the module loads.
    pub active: bool,
    /// The single-buffer continuous-play setting.
    pub continuous: bool,
    /// The playlist looping setting.
    pub looping: bool,
    /// The object chooses clips randomly.
    pub random: bool,
    /// The object chooses a random point around its position.
    pub random_position: bool,
    /// Random point range along X, in millimetres.
    pub random_range_x_mm: u32,
    /// Random point range along Y, in millimetres.
    pub random_range_y_mm: u32,
}

/// (v14) A row of an area audio 2DA mapping.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AudioTrackView {
    /// The row id used by area defaults and script cues.
    pub id: i32,
    /// The mapped audio resref (lowercase), when the row has one.
    pub resource: Option<String>,
}

/// (v23) The area's lighting settings as its ARE stores them (ADR-0039).
/// Colours are the raw GFF words, `0x00BBGGRR` (red in the low byte); a
/// frontend decodes them and decides how to draw them. Fog distances are
/// integer millimetres so the view stays `Eq`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AreaLightingView {
    /// `DynAmbientColor`: the ambient light of creatures and other models.
    #[serde(default)]
    pub dynamic_ambient: Option<u32>,
    /// `SunAmbientColor`.
    #[serde(default)]
    pub sun_ambient: Option<u32>,
    /// `SunDiffuseColor`.
    #[serde(default)]
    pub sun_diffuse: Option<u32>,
    /// `SunFogOn` (false when absent).
    #[serde(default)]
    pub fog_on: bool,
    /// `SunFogNear`, millimetres (0 when absent or not finite).
    #[serde(default)]
    pub fog_near_mm: i32,
    /// `SunFogFar`, millimetres (0 when absent or not finite).
    #[serde(default)]
    pub fog_far_mm: i32,
    /// `SunFogColor`.
    #[serde(default)]
    pub fog_color: Option<u32>,
    /// (v24) `DefaultEnvMap`: the area's default environment map (lowercase
    /// resref), when it names one (ADR-0039 amendment 1).
    #[serde(default)]
    pub default_envmap: Option<String>,
    /// (v39, additive) `WindPower`: the ARE's wind strength, 0 for none. Not
    /// written while 0: this view is part of a saved module, and a save made
    /// before the field must restore to the same bytes.
    #[serde(default, skip_serializing_if = "is_zero_i32")]
    pub wind_power: i32,
    /// (v39, additive) The area's grass (ADR-0039 amendment 2), when the ARE
    /// names a grass texture. Not written while `None`, as above.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grass: Option<AreaGrassView>,
    /// (v39, additive) The `camerastyle.2da` row the ARE's `CameraStyle` names,
    /// resolved (ADR-0039 amendment 3). Not written while `None`, as above.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub camera_style: Option<AreaCameraStyleView>,
}

/// (v39, additive) The area's camera style: one row of `camerastyle.2da`,
/// as fixed point so the view stays `Eq` (ADR-0039 amendment 3). The orbit
/// camera takes it as its default framing; the core uses none of it.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AreaCameraStyleView {
    /// The row index (the ARE's `CameraStyle`).
    pub row: i32,
    /// `distance`: how far behind the followed creature, horizontally,
    /// millimetres.
    pub distance_mm: i32,
    /// `height`: how far above the creature's camera height, millimetres.
    pub height_mm: i32,
    /// `pitch`: the angle of the view from straight down, thousandths of a
    /// degree (90 000 is level). Carried for the record; the orbit camera aims
    /// at its target and derives its own angle.
    pub pitch_millideg: i32,
    /// `viewangle`: the field of view, thousandths of a degree.
    pub view_angle_millideg: i32,
}

/// (v39, additive) The area's grass as its ARE and `surfacemat.2da` state it
/// (ADR-0039 amendment 2). Floats are fixed point so the view stays `Eq`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AreaGrassView {
    /// `Grass_TexName` (lowercase): a 2x2 atlas of tufts.
    pub tex_name: String,
    /// `Grass_Density`, thousandths.
    pub density_milli: i32,
    /// `Grass_QuadSize`, millimetres.
    pub quad_size_mm: i32,
    /// `Grass_Ambient`, raw colour word (`0x00BBGGRR`).
    pub ambient: u32,
    /// `Grass_Diffuse`, raw colour word.
    pub diffuse: u32,
    /// `Grass_Emissive`, raw colour word: the colour of the grass whatever
    /// light falls on it. 0 in a game whose grass has none.
    pub emissive: u32,
    /// `Grass_Prob_UL`, `_UR`, `_LL`, `_LR`, thousandths.
    pub probability_milli: [i32; 4],
    /// The `surfacemat.2da` rows whose `Grass` cell is 1, ascending: the
    /// walkmesh materials grass grows on.
    pub materials: Vec<u32>,
}

/// (v14) Resolved area audio defaults and full track maps from the area's
/// music and ambient 2DAs.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AreaAudioView {
    /// GIT `MusicDay` row.
    pub music_day: Option<i32>,
    /// GIT `MusicNight` row.
    pub music_night: Option<i32>,
    /// GIT `MusicBattle` row.
    pub music_battle: Option<i32>,
    /// GIT `AmbientSndDay` row.
    pub ambient_day: Option<i32>,
    /// GIT `AmbientSndNight` row.
    pub ambient_night: Option<i32>,
    /// GIT `MusicDelay` default.
    pub music_delay: Option<i32>,
    /// GIT `AmbientSndDayVol` default.
    pub ambient_day_volume: Option<i32>,
    /// GIT `AmbientSndNitVol` default.
    pub ambient_night_volume: Option<i32>,
    /// Rows from `ambientmusic.2da`, used by defaults and script track ids.
    pub music_tracks: Vec<AudioTrackView>,
    /// Rows from `ambientsound.2da`, used by defaults and script track ids.
    pub ambient_tracks: Vec<AudioTrackView>,
}

/// (v2) One room of the area layout.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoomView {
    /// Room model resref (lowercase), as named by the layout.
    pub model: String,
    /// Where the layout places the room model.
    pub position: Position,
}

/// (v2) How the core treats a walkmesh face.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum FaceClass {
    /// Walkable by the content's `surfacemat.2da`; used for pathing.
    Walkable,
    /// Not walkable (or a material the table does not know).
    NonWalkable,
    /// Zero area or a repeated vertex: kept for counting, never located or
    /// pathed through.
    Degenerate,
}

/// (v2) One walkmesh face for debug drawing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct FaceView {
    /// Indices into [`WalkmeshView::vertices`].
    pub vertices: [u32; 3],
    /// The core's classification.
    pub class: FaceClass,
    /// Surface material id, as stored.
    pub material: u32,
    /// Layout index of the room the face came from.
    pub room: u32,
}

/// (v2) The area walkmesh as the core uses it (quantised, in area space).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct WalkmeshView {
    /// Vertices in millimetres.
    pub vertices: Vec<Position>,
    /// Faces in core face order.
    pub faces: Vec<FaceView>,
}

/// (v2) A closed polygon on the ground (trigger or encounter area).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolygonView {
    /// The entity the polygon belongs to.
    pub entity: EntityId,
    /// Vertices in area space, in order.
    pub points: Vec<Position>,
}

/// (v11) A static camera of the area (GIT `CameraList`), as content stored it,
/// in fixed point so the view stays `Eq` (ADR-0029 amendment 1). How the pose
/// is read (the quaternion's order and the pitch) is the frontend's
/// presentation; the numbers are the file's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct StaticCameraView {
    /// The camera entity (`EntityKind::Camera`).
    pub entity: EntityId,
    /// `CameraID`, the id the conversation's `CameraID` names.
    pub camera_id: i32,
    /// `Position` in area space.
    pub position: Position,
    /// `Height`, millimetres above the position.
    pub height_mm: i32,
    /// `Pitch`, thousandths of a degree.
    pub pitch_millideg: i32,
    /// `FieldOfView`, thousandths of a degree (0 when the camera has none).
    pub field_of_view_millideg: i32,
    /// `Orientation` as stored, four components in file order, in millionths.
    pub orientation_micro: [i32; 4],
}

/// (v2) Read-only static description of a loaded module, queried once by a
/// frontend (not per tick, not hashed).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModuleView {
    /// Module name (lowercase).
    pub module: String,
    /// The loaded area's resref (lowercase).
    pub area: String,
    /// Rooms in layout order.
    pub rooms: Vec<RoomView>,
    /// The player entity.
    pub player: EntityId,
    /// The module entry point, height-snapped when it lies on the walkmesh.
    pub entry: Position,
    /// The facing at the entry point.
    pub entry_facing: Facing,
    /// Every entity's static facts, sorted by id.
    pub entities: Vec<EntityDescriptor>,
    /// The walkmesh.
    pub walkmesh: WalkmeshView,
    /// Trigger and encounter polygons.
    pub polygons: Vec<PolygonView>,
    /// (v11) The area's static cameras (GIT `CameraList`), in list order
    /// (ADR-0029 amendment 1). Content data a frontend places a camera from
    /// when a [`CameraShot::static_camera`] names one of them.
    #[serde(default)]
    pub cameras: Vec<StaticCameraView>,
    /// (v14) Area music and ambient audio defaults and resource mappings.
    #[serde(default)]
    pub audio: AreaAudioView,
    /// (v23) The area's ambient, sun and fog settings from its ARE
    /// (ADR-0039). Presentation only.
    #[serde(default)]
    pub lighting: AreaLightingView,
}

// ---- (v10) presentation state (ADR-0029) ---------------------------------------

/// (v10) Which way a screen fade goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FadeDirection {
    /// To the fade colour (`SetGlobalFadeOut`): the screen ends covered.
    Out,
    /// From the fade colour (`SetGlobalFadeIn`): the screen ends clear.
    In,
}

/// (v10) Where the screen fade stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum FadePhase {
    /// No fade is in force: the screen is clear.
    Clear,
    /// A fade was asked for and its wait has not run out.
    Waiting,
    /// The opacity is changing.
    Ramping,
    /// A fade out finished: the screen stays covered until a fade in.
    Held,
}

/// (v10) The global screen fade at the snapshot's tick (ADR-0029 decision 1).
/// Integers only: the opacity is computed by the core, and a frontend draws
/// a rectangle of `colour` at `alpha_permille`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct FadeView {
    /// Where it stands.
    pub phase: FadePhase,
    /// The direction of the last fade asked for.
    pub direction: FadeDirection,
    /// The fade colour, red, green and blue in thousandths (0 to 1000).
    pub colour: [u16; 3],
    /// The opacity now, in thousandths (0 clear, 1000 covered).
    pub alpha_permille: u16,
    /// The tick the opacity starts to change.
    pub start: Tick,
    /// The tick it has finished changing.
    pub end: Tick,
}

impl Default for FadeView {
    fn default() -> Self {
        Self {
            phase: FadePhase::Clear,
            direction: FadeDirection::In,
            colour: [0; 3],
            alpha_permille: 0,
            start: Tick(0),
            end: Tick(0),
        }
    }
}

/// (v10) What a script set for the camera (ADR-0029 decision 3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct CameraView {
    /// The facing the camera was last told to look along
    /// (`SetCameraFacing`), as a core facing; `None` until a script sets it.
    pub facing: Option<Facing>,
    /// How many times a script set the facing (a frontend applies a facing
    /// when this changes; a repeated value is still a new order).
    pub facing_serial: u32,
    /// The camera mode a script last set (`CAMERA_MODE_*`), if any.
    pub mode: Option<i32>,
}

/// (v10) A music or ambient-sound switch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[non_exhaustive]
pub enum SoundSwitch {
    /// No script asked: the area's own setting.
    #[default]
    Default,
    /// A script started it.
    Playing,
    /// A script stopped it.
    Stopped,
}

/// (v10) The area's music as scripts changed it (ADR-0029 decision 5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct MusicView {
    /// The background music.
    pub background: SoundSwitch,
    /// The battle music.
    pub battle: SoundSwitch,
    /// (v14) Effective battle-music state. An explicit `battle` script
    /// switch wins; `Default` follows hostile combat involving the party.
    #[serde(default)]
    pub battle_music_active: bool,
    /// The background music's delay, when a script set it.
    pub delay: Option<i32>,
    /// The day track, when a script changed it.
    pub day_track: Option<i32>,
    /// The night track, when a script changed it.
    pub night_track: Option<i32>,
    /// The battle track, when a script changed it.
    pub battle_track: Option<i32>,
    /// The music volume in thousandths, when a script set it.
    pub volume_permille: Option<u16>,
}

/// (v10) The area's ambient sound as scripts changed it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AmbientView {
    /// The ambient sound.
    pub switch: SoundSwitch,
    /// The day track, when a script changed it.
    pub day_track: Option<i32>,
    /// The night track, when a script changed it.
    pub night_track: Option<i32>,
    /// The day volume, when a script set it.
    pub day_volume: Option<i32>,
    /// The night volume, when a script set it.
    pub night_volume: Option<i32>,
}

/// (v10) A sound object a script switched.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SoundObjectView {
    /// The sound object.
    pub entity: EntityId,
    /// A script started it and has not stopped it.
    pub playing: bool,
    /// Its volume, when a script set it.
    pub volume: Option<i32>,
}

/// (v10) A lightsaber a script switched.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct LightsaberView {
    /// The wielder.
    pub entity: EntityId,
    /// The script's override replaces the game's own power state.
    pub overridden: bool,
    /// The power state the script asked for.
    pub powered: bool,
}

/// (v10) The map's return button as a script set it (`SetReturnStrref`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReturnButtonView {
    /// The button is shown.
    pub shown: bool,
    /// Its label (a string reference).
    pub strref: i32,
    /// The message it shows (a string reference).
    pub message_strref: i32,
}

/// (v11) One revealed part of the area map (`RevealMap` with a point).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MapRevealView {
    /// The world point the script gave.
    pub position: Position,
    /// The radius in map grid cells.
    pub radius: i32,
}

/// (v11) What `RevealMap` revealed of the area map (ADR-0012 amendment 5).
/// The core does not model fog of war: a frontend draws the map from this.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct MapView {
    /// The whole map is revealed (`RevealMap` without a point, or with a
    /// point and the default radius).
    pub all: bool,
    /// The points revealed with a radius, in call order (at most 256; the
    /// oldest are dropped first and counted in `dropped`).
    pub reveals: Vec<MapRevealView>,
    /// Reveals dropped because the list was full.
    pub dropped: u32,
}

/// (v10) The presentation state, in every snapshot (ADR-0029).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct PresentationView {
    /// The global screen fade.
    pub fade: FadeView,
    /// The area is unescapable (`SetAreaUnescapable`, the area's
    /// `Unescapable` field): the party cannot be changed or the map left.
    pub unescapable: bool,
    /// The map's return button, when a script set it.
    pub return_button: Option<ReturnButtonView>,
    /// The camera.
    pub camera: CameraView,
    /// The music.
    pub music: MusicView,
    /// The ambient sound.
    pub ambient: AmbientView,
    /// The sound objects a script switched, in entity order.
    pub sounds: Vec<SoundObjectView>,
    /// The lightsabers a script switched, in entity order.
    pub lightsabers: Vec<LightsaberView>,
    /// The video effect a script enabled (`EnableVideoEffect`), if any.
    pub video_effect: Option<i32>,
    /// (v11) What `RevealMap` revealed of the area map.
    #[serde(default)]
    pub map: MapView,
    /// (v39, appended; ADR-0029 amendment 4) The script loop each room plays
    /// (`PlayRoomAnimation`), in room order: the last one asked for per room.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub room_animations: Vec<RoomAnimationView>,
    /// (v39, appended; ADR-0026 amendments 15 and 59) The lasting visual effects on
    /// creatures, placeables and doors (kept `EffectKind::Visual` effects), in holder then id
    /// order: a frontend draws any it is not showing, so a restored world
    /// shows the looks that were on when it was saved.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub kept_visuals: Vec<KeptVisualView>,
    /// (v39, appended; ADR-0026 amendment 20, C8 of the effects-gaps audit) The
    /// effects on creatures a script gave an icon (`SetEffectIcon`), in holder then
    /// id order, for the HUD. Not written while there are none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub effect_icons: Vec<EffectIconView>,
    /// (v54, ADR-0029 amendment 28) The objects a script told not to be drawn
    /// (`EnableRendering`), in entity order. They are in the world as before:
    /// only the picture lacks them. Not written while there are none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hidden: Vec<EntityId>,
}

/// (v39, appended; ADR-0026 amendment 20) An effect on a creature that has an icon.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct EffectIconView {
    /// The creature.
    pub entity: EntityId,
    /// The `effecticon.2da` row (its label column) the script named.
    pub icon: i32,
    /// The effect's id (as in `EffectRemoved`).
    pub effect: u64,
    /// `DURATION_TYPE_PERMANENT`.
    pub permanent: bool,
    /// The tick at whose start a temporary one ends.
    pub expires: Option<Tick>,
}

/// (v39, appended; ADR-0026 amendment 15) A lasting visual effect on a
/// creature.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeptVisualView {
    /// The creature.
    pub entity: EntityId,
    /// The `VFX_*` number.
    pub effect: i32,
    /// The kept effect's id (as in `VisualEffectOnObject.kept` and
    /// `EffectRemoved`).
    pub kept: u64,
    /// `DURATION_TYPE_PERMANENT`.
    pub permanent: bool,
    /// The tick at whose start a temporary one ends.
    pub expires: Option<Tick>,
    /// (v39, appended; ADR-0026 amendment 19) Set for a kept `EffectBeam`
    /// (`effect` is then the beam's `VFX_*` number and `entity` its target):
    /// where the beam starts. Not written for an ordinary visual.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub beam: Option<KeptBeamView>,
}

/// (v39, appended; ADR-0026 amendment 19) The start of a kept beam.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeptBeamView {
    /// The effector, where the beam starts.
    pub source: EntityId,
    /// `BODY_NODE_*` on the effector.
    pub body_part: i32,
    /// The beam misses its target.
    pub miss: bool,
}

/// (v39, appended; ADR-0029 amendment 4) A room a script set looping
/// (`PlayRoomAnimation`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoomAnimationView {
    /// The room's model name (an area layout room, lowercase).
    pub room: String,
    /// The `ANIMATION_ROOM_SCRIPTLOOP*` number (1 to 20): the room model's
    /// `scriptloopNN` clip.
    pub animation: i32,
}

/// (v10) A music change.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum MusicCue {
    /// `MusicBackgroundPlay`.
    BackgroundPlay,
    /// `MusicBackgroundStop`.
    BackgroundStop,
    /// `MusicBackgroundSetDelay`.
    BackgroundDelay(i32),
    /// `MusicBackgroundChangeDay`.
    BackgroundDay(i32),
    /// `MusicBackgroundChangeNight`.
    BackgroundNight(i32),
    /// `MusicBattlePlay`.
    BattlePlay,
    /// `MusicBattleStop`.
    BattleStop,
    /// `MusicBattleChange`.
    BattleTrack(i32),
    /// `SetMusicVolume`, in thousandths.
    Volume(u16),
}

/// (v10) An ambient-sound change.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum AmbientCue {
    /// `AmbientSoundPlay`.
    Play,
    /// `AmbientSoundStop`.
    Stop,
    /// `AmbientSoundChangeDay`.
    DayTrack(i32),
    /// `AmbientSoundChangeNight`.
    NightTrack(i32),
    /// `AmbientSoundSetDayVolume`.
    DayVolume(i32),
    /// `AmbientSoundSetNightVolume`.
    NightVolume(i32),
}

/// (v10) A sound-object change.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum SoundCue {
    /// `SoundObjectPlay`.
    Play,
    /// `SoundObjectStop`.
    Stop,
    /// `SoundObjectFadeAndStop`: fade out over this many ticks, then stop.
    FadeAndStop {
        /// The fade's length in ticks.
        ticks: u64,
    },
    /// `SoundObjectSetVolume`.
    Volume(i32),
    /// `SoundObjectSetFixedVariance`: the playback rate of the sound in
    /// thousandths (1000 is normal), already mapped from the script's meter
    /// value `M` as `1 + M/3` and held to 0.5 through 2.0. A frontend applies it as a pitch scale.
    PlaybackRate {
        /// The rate in thousandths, 500 through 2000.
        rate_milli: u16,
    },
    /// (v54) `SoundObjectSetPosition`: the sound object stands here from now
    /// on, and what it is playing goes with it. The snapshot's entity has the
    /// position too.
    Position {
        /// Where it stands.
        position: Position,
    },
}

/// (v10) One change of the presentation state (ADR-0029). The events carry
/// the numbers a script gave, after the core converted them (seconds to
/// ticks, colours to thousandths).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum PresentationChange {
    /// `SetGlobalFadeOut`/`SetGlobalFadeIn`: the fade, from this tick.
    Fade {
        /// Out (to the colour) or in (from it).
        direction: FadeDirection,
        /// Ticks before the opacity starts to change.
        wait_ticks: u64,
        /// Ticks the change takes (0: it jumps).
        length_ticks: u64,
        /// The colour in thousandths.
        colour: [u16; 3],
    },
    /// `SetAreaUnescapable`.
    Unescapable {
        /// The flag now.
        value: bool,
    },
    /// `SetReturnStrref`.
    ReturnButton {
        /// The button is shown.
        shown: bool,
        /// Its label.
        strref: i32,
        /// Its message.
        message_strref: i32,
    },
    /// `SetCameraFacing`.
    CameraFacing {
        /// The facing, as a core facing.
        facing: Facing,
    },
    /// `SetCameraMode`.
    CameraModeOrder {
        /// The mode (`CAMERA_MODE_*`).
        mode: i32,
    },
    /// A music routine.
    Music {
        /// What changed.
        cue: MusicCue,
    },
    /// An ambient-sound routine.
    Ambient {
        /// What changed.
        cue: AmbientCue,
    },
    /// A sound-object routine.
    Sound {
        /// The sound object.
        entity: EntityId,
        /// What changed.
        cue: SoundCue,
    },
    /// (v14) `PlaySound` naming an audio resource (lowercase).
    NamedSound {
        /// The name the script gave.
        name: String,
        /// (v14) The entity whose script called `PlaySound`.
        #[serde(default = "default_entity_id")]
        caller: EntityId,
    },
    /// `PlayRumblePattern`/`StopRumblePattern`.
    Rumble {
        /// The pattern.
        pattern: i32,
        /// Started (`true`) or stopped.
        start: bool,
    },
    /// `PlayMovie`: a movie to show now (lowercase name).
    Movie {
        /// The movie.
        name: String,
    },
    /// `QueueMovie`: a movie queued for `PlayMovieQueue`.
    MovieQueued {
        /// The movie.
        name: String,
        /// The player may skip it.
        skippable: bool,
    },
    /// `PlayMovieQueue`: the queued movies are shown now.
    MovieQueuePlayed {
        /// The queue may be skipped.
        skippable: bool,
        /// How many movies the queue held.
        movies: u32,
    },
    /// `SetLightsaberPowered`.
    Lightsaber {
        /// The wielder.
        entity: EntityId,
        /// The script's override replaces the game's state.
        overridden: bool,
        /// The power state asked for.
        powered: bool,
        /// The change is shown as a transition.
        transition: bool,
    },
    /// `EnableVideoEffect`/`DisableVideoEffect`.
    VideoEffect {
        /// The effect (`VIDEO_EFFECT_*`), `None` when disabled.
        effect: Option<i32>,
    },
    /// `ShowTutorialWindow`.
    TutorialWindow {
        /// The window (`TUTORIAL_WINDOW_*`).
        window: i32,
    },
    /// `BarkString`: overhead text for a creature.
    Bark {
        /// The creature.
        entity: EntityId,
        /// The string reference.
        strref: i32,
    },
    /// (v11) `ApplyEffectAtLocation` with a visual effect (ADR-0012
    /// amendment 5): a frontend plays the effect (`VFX_*` constant) at the
    /// place. The core times nothing: the effect has no gameplay result.
    VisualEffectAtLocation {
        /// The `VFX_*` number the effect was made with.
        effect: i32,
        /// Where it plays.
        position: Position,
        /// The duration type was `DURATION_TYPE_PERMANENT`.
        permanent: bool,
        /// The duration of a temporary effect, in ticks (0: instant or
        /// permanent).
        ticks: u64,
        /// (ADR-0062, within v42) The power whose impact script applied it
        /// (a `spells.2da` row: a Force power or an item's power); `None` from
        /// any other script.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        spell: Option<i32>,
        /// (ADR-0062, within v42) The object whose script applied it
        /// (`OBJECT_SELF`); `None` when it was not an object.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        creator: Option<EntityId>,
    },
    /// (v27) `ApplyEffectToObject` with a visual effect (ADR-0012 amendment
    /// 6): a frontend plays the effect (`VFX_*` number, a `visualeffects.2da`
    /// row) on the object, wherever it stands when the event is drawn. The
    /// core times nothing.
    VisualEffectOnObject {
        /// The `VFX_*` number the effect was made with.
        effect: i32,
        /// The object the effect is on (creature, placeable, door ...).
        entity: EntityId,
        /// The duration type was `DURATION_TYPE_PERMANENT`.
        permanent: bool,
        /// The duration of a temporary effect, in ticks (0: instant or
        /// permanent).
        ticks: u64,
        /// (v39, appended; ADR-0026 amendment 14) The id of the kept
        /// `EffectKind::Visual` effect this look belongs to: a frontend ends
        /// the look at that effect's `EffectRemoved` (removed, expired, or
        /// its holder died or left). `None`: not kept (instant, or not on a
        /// creature); the look ends by its own length.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        kept: Option<u64>,
        /// (ADR-0062, within v42) The power whose impact script applied it
        /// (a `spells.2da` row: a Force power or an item's power); `None` from
        /// any other script.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        spell: Option<i32>,
        /// (ADR-0062, within v42) The object whose script applied it
        /// (`OBJECT_SELF`); `None` when it was not an object.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        creator: Option<EntityId>,
    },
    /// (v11) `RevealMap` (ADR-0012 amendment 5): part of the area map, or all
    /// of it, is revealed. The snapshot's `presentation.map` has the state.
    MapReveal {
        /// The world point, or `None` for the whole map.
        position: Option<Position>,
        /// The radius in map grid cells the script gave.
        radius: i32,
    },
    /// (v39, appended; ADR-0012 amendment 17) `ApplyEffectToObject` with an
    /// `EffectBeam` leaf: a frontend draws the beam (`VFX_*` number, a
    /// `visualeffects.2da` row whose `progfx_duration` names the beam) from the
    /// effector's body node to the target, wherever both stand when it is
    /// drawn. The core times nothing: the beam has no gameplay result.
    Beam {
        /// The `VFX_*` number the beam was made with.
        effect: i32,
        /// The effector (`oEffector`), where the beam starts.
        source: EntityId,
        /// The object the effect was applied to, where the beam ends.
        target: EntityId,
        /// The effector's body node (`BODY_NODE_*`: 0 hand, 1 chest, 2 head,
        /// 3 left hand, 4 right hand); other values as given.
        body_part: i32,
        /// `bMissEffect`: the beam misses the target.
        miss: bool,
        /// The duration type was `DURATION_TYPE_PERMANENT`.
        permanent: bool,
        /// The duration of a temporary effect, in ticks (0: instant or
        /// permanent).
        ticks: u64,
        /// (v39, appended; ADR-0026 amendment 19) The id of the kept
        /// `EffectKind::Beam` effect this beam belongs to: a frontend ends the
        /// beam at that effect's `EffectRemoved` (removed, expired, or its
        /// holder died or left). `None`: not kept (instant, or not on a
        /// creature); the beam ends by its own length.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        kept: Option<u64>,
        /// (ADR-0062, within v42) The power whose impact script applied it
        /// (a `spells.2da` row: a Force power or an item's power); `None` from
        /// any other script.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        spell: Option<i32>,
        /// (ADR-0062, within v42) The object whose script applied it
        /// (`OBJECT_SELF`); `None` when it was not an object.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        creator: Option<EntityId>,
    },
    /// (v39, appended; ADR-0029 amendment 4) `PlayRoomAnimation`: the room
    /// starts looping its `scriptloopNN` clip from now, in place of the loop
    /// a script set before. The snapshot's `presentation.room_animations` has
    /// the state.
    RoomAnimation {
        /// The room's model name (lowercase).
        room: String,
        /// The `ANIMATION_ROOM_SCRIPTLOOP*` number.
        animation: i32,
    },
    /// (v39, appended; ADR-0012 amendment 17) `DestroyObject` without
    /// `bNoFade`: the object is shown fading out instead of vanishing. Sent in
    /// the tick of the destruction, just before its `EntityDestroyed`; a
    /// frontend keeps a copy where the object stood, holds it for `hold_ticks`
    /// (`fDelayUntilFade`), then fades it. Presentation only: the core removes
    /// the object in this tick either way.
    FadeOut {
        /// The object being destroyed.
        entity: EntityId,
        /// Ticks the copy stays fully visible before it starts to fade.
        hold_ticks: u64,
    },
    /// (v54, ADR-0029 amendment 28) `DisplayMessageBox` (KotOR II): a popup
    /// with one text and an optional picture. Every call shows one.
    MessageBox {
        /// The talk-table reference of the text.
        strref: i32,
        /// The resref of the picture (lowercase); empty for none.
        icon: String,
    },
    /// (v54, ADR-0029 amendment 28) `DisplayDatapad` (KotOR II): a popup with
    /// the name and the description of an item. Every call shows one.
    Datapad {
        /// The item.
        item: ItemId,
        /// Its text as an event carries it: references, no resolved string
        /// ([`ItemText::without_resolved`]).
        text: ItemText,
    },
    /// (v54, ADR-0029 amendment 28) `EnableRendering` (KotOR II): the object
    /// is drawn again or no longer drawn. The snapshot's
    /// `presentation.hidden` has the state.
    Rendering {
        /// The object.
        entity: EntityId,
        /// It is drawn.
        shown: bool,
    },
}

/// Immutable view of the world at the end of a tick.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorldSnapshot {
    /// Protocol version this snapshot was produced with.
    pub protocol_version: u32,
    /// Tick the snapshot describes.
    pub tick: Tick,
    /// All entities, sorted by [`EntityId`].
    pub entities: Vec<EntityView>,
    /// (v5) Control authority: leader, party, context and active locks.
    pub control: ControlView,
    /// (v6) The conversation in progress, if any (ADR-0018).
    pub dialogue: Option<DialogueView>,
    /// (v10) What scripts set for the player to see and hear (ADR-0029).
    #[serde(default)]
    pub presentation: PresentationView,
    /// (66f, ADR-0015 amendment 10) The creatures the party leader is
    /// walking through now, in handle order: a pass starts after the leader's
    /// walk was held for 120 ticks and lasts while the bodies overlap. A
    /// frontend may fade them; no rule reads it. Left out of the wire form
    /// while empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub passing: Vec<EntityId>,
    /// (67c, ADR-0024 amendment 7) The creatures in stealth mode, in handle
    /// order, so a frontend can draw them tinted. Left out of the wire form
    /// while empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stealthed: Vec<EntityId>,
    /// (v29, ADR-0030 amendment 3) The traps the party can see: detected (or
    /// laid by the party) and armed, in handle order. Left out of the wire
    /// form while empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub traps: Vec<TrapView>,
    /// (v36, ADR-0049) The real minigame session, while one is open. Left out
    /// of the wire form while there is none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub minigame: Option<MinigameView>,
    /// The game difficulty. Left out of the wire form while Normal.
    #[serde(default, skip_serializing_if = "Difficulty::is_normal")]
    pub difficulty: Difficulty,
    /// (ADR-0056) The party tactics setting. Left out of the wire form while
    /// Classic.
    #[serde(default, skip_serializing_if = "PartyTactics::is_classic")]
    pub party_tactics: PartyTactics,
    /// (ADR-0056 decision 13) The party members whose stance is not
    /// Balanced, in party order. Left out of the wire form while empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub party_stances: Vec<PartyStanceView>,
    /// (ADR-0056 decision 13) What each companion the tactician decides for
    /// is carrying out, in party order. Presentation only: read from the
    /// companions' queues, and left out of the determinism hash
    /// (`cotoroid-core`'s `determinism_hash`). Left out of the wire form
    /// while empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub party_intents: Vec<PartyIntentView>,
    /// (ADR-0056 decision 13) The enemy tactics setting. Left out of the wire
    /// form while Classic.
    #[serde(default, skip_serializing_if = "EnemyTactics::is_classic")]
    pub enemy_tactics: EnemyTactics,
    /// (ADR-0056 decision 17, within v42) Which pack items companions may use. Left
    /// out of the wire form while both are on.
    #[serde(default, skip_serializing_if = "CompanionItems::is_default")]
    pub companion_items: CompanionItems,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_area_without_grass_or_wind_adds_nothing_to_a_save() {
        let text = serde_json::to_string(&AreaLightingView::default()).expect("encodes");
        assert!(!text.contains("wind_power"), "{text}");
        assert!(!text.contains("grass"), "{text}");
        assert!(!text.contains("camera_style"), "{text}");
    }

    #[test]
    fn entity_ids_order_by_index_then_generation() {
        assert!(EntityId::new(0, 5) < EntityId::new(1, 0));
        assert!(EntityId::new(1, 0) < EntityId::new(1, 1));
    }

    #[test]
    fn command_json_round_trip() {
        let cmd = CoreCommand::MoveIntent {
            entity: EntityId::new(3, 2),
            target: Position::new(1, -2, 3),
        };
        let json = serde_json::to_string(&cmd).unwrap();
        let back: CoreCommand = serde_json::from_str(&json).unwrap();
        assert_eq!(cmd, back);
    }

    #[test]
    fn v2_types_json_round_trip() {
        let id = EntityId::new(1, 0);
        let event = CoreEvent::PathPlanned {
            tick: Tick(3),
            entity: id,
            corners: vec![Position::new(1, 2, 3), Position::new(-4, 5, 6)],
        };
        let json = serde_json::to_string(&event).unwrap();
        assert_eq!(serde_json::from_str::<CoreEvent>(&json).unwrap(), event);
        let view = ModuleView {
            module: "m".into(),
            area: "a".into(),
            rooms: vec![RoomView {
                model: "r".into(),
                position: Position::new(0, 0, 0),
            }],
            player: id,
            entry: Position::new(7, 8, 9),
            entry_facing: Facing(Facing::QUARTER_TURN),
            entities: vec![EntityDescriptor {
                id,
                kind: EntityKind::Door,
                tag: Some("t".into()),
                template: None,
                model: Some("m".into()),
                head: Some("h".into()),
                git_index: Some(0),
                sound_audio: None,
            }],
            walkmesh: WalkmeshView {
                vertices: vec![Position::new(0, 0, 0); 3],
                faces: vec![FaceView {
                    vertices: [0, 1, 2],
                    class: FaceClass::Degenerate,
                    material: 7,
                    room: 0,
                }],
            },
            polygons: vec![PolygonView {
                entity: id,
                points: vec![Position::new(1, 1, 1)],
            }],
            cameras: vec![StaticCameraView {
                entity: id,
                camera_id: 17,
                position: Position::new(1, 2, 3),
                height_mm: 1_500,
                pitch_millideg: -10_000,
                field_of_view_millideg: 55_000,
                orientation_micro: [707_107, 0, 0, 707_107],
            }],
            audio: AreaAudioView::default(),
            lighting: AreaLightingView {
                dynamic_ambient: Some(0x0040_8020),
                sun_ambient: None,
                sun_diffuse: Some(0x00FF_FFFF),
                fog_on: true,
                fog_near_mm: 5_000,
                fog_far_mm: 40_000,
                fog_color: Some(0x0010_2030),
                default_envmap: Some("cm_test".into()),
                wind_power: 3,
                grass: Some(AreaGrassView {
                    tex_name: "grass_t".into(),
                    density_milli: 2_500,
                    quad_size_mm: 400,
                    ambient: 1,
                    diffuse: 2,
                    emissive: 3,
                    probability_milli: [250, 250, 250, 250],
                    materials: vec![3, 7],
                }),
                camera_style: Some(AreaCameraStyleView {
                    row: 2,
                    distance_mm: 6_250,
                    height_mm: 2_000,
                    pitch_millideg: 80_000,
                    view_angle_millideg: 55_000,
                }),
            },
        };
        let json = serde_json::to_string(&view).unwrap();
        assert_eq!(serde_json::from_str::<ModuleView>(&json).unwrap(), view);
        // (v23) A view serialised before `lighting` existed reads with no
        // lighting settings.
        let mut old: serde_json::Value = serde_json::from_str(&json).unwrap();
        old.as_object_mut().unwrap().remove("lighting");
        assert_eq!(
            serde_json::from_value::<ModuleView>(old).unwrap().lighting,
            AreaLightingView::default()
        );
        // A view serialised before `head` existed still reads (ADR-0010
        // amendment: additive, version unchanged).
        let mut value: serde_json::Value = serde_json::from_str(&json).unwrap();
        value["entities"][0].as_object_mut().unwrap().remove("head");
        value["entities"][0]
            .as_object_mut()
            .unwrap()
            .remove("sound_audio");
        value.as_object_mut().unwrap().remove("audio");
        let old: ModuleView = serde_json::from_value(value).unwrap();
        assert_eq!(old.entities[0].head, None);
        assert_eq!(old.entities[0].sound_audio, None);
        assert_eq!(old.audio, AreaAudioView::default());
        let entity = EntityView {
            id,
            kind: EntityKind::Player,
            position: Position::new(1, 2, 3),
            facing: Facing(65_535),
            target: None,
            gait: Some(Gait::Run),
            dead: false,
            open: None,
            in_combat: false,
            right_weapon_model: None,
            left_weapon_model: None,
            combat_wield: 8,
        };
        let json = serde_json::to_string(&entity).unwrap();
        assert!(json.contains("\"facing\":65535"), "{json}");
        assert_eq!(serde_json::from_str::<EntityView>(&json).unwrap(), entity);
        for reason in [
            RejectReason::TargetOffMesh,
            RejectReason::EntityOffMesh,
            RejectReason::Unreachable,
            RejectReason::NotMovable,
            RejectReason::NotCommandable,
        ] {
            let json = serde_json::to_string(&reason).unwrap();
            assert_eq!(serde_json::from_str::<RejectReason>(&json).unwrap(), reason);
        }
    }

    #[test]
    fn v3_and_v4_script_events_json_round_trip() {
        let id = EntityId::new(4, 0);
        let events = vec![
            CoreEvent::ScriptRan {
                tick: Tick(1),
                script: "s".into(),
                caller: ScriptObject::Module,
                source: ScriptSource::Hook(ScriptHook::ModuleLoad),
                outcome: ScriptOutcome::Aborted {
                    kind: "division_by_zero".into(),
                    offset: Some(40),
                },
                instructions: 12,
            },
            CoreEvent::ScriptRan {
                tick: Tick(2),
                script: "t".into(),
                caller: ScriptObject::Entity(id),
                source: ScriptSource::Assign,
                outcome: ScriptOutcome::Completed,
                instructions: 3,
            },
            CoreEvent::ScriptActionUnimplemented {
                tick: Tick(2),
                script: "t".into(),
                routine: "R".into(),
            },
            CoreEvent::ContinuationDropped {
                tick: Tick(3),
                script: "t".into(),
                reason: DropReason::CallerGone,
            },
            CoreEvent::ScriptBudgetHit {
                tick: Tick(3),
                deferred: 2,
            },
            CoreEvent::EntityDestroyed {
                tick: Tick(4),
                entity: id,
            },
            CoreEvent::TriggerEntered {
                tick: Tick(5),
                trigger: id,
                entity: EntityId::new(0, 0),
            },
            CoreEvent::TriggerExited {
                tick: Tick(6),
                trigger: id,
                entity: EntityId::new(0, 0),
            },
            CoreEvent::AnimationStarted {
                tick: Tick(7),
                entity: id,
                animation: "pause1".into(),
                looping: true,
                speed_milli: 1000,
                ticks: None,
            },
            CoreEvent::AnimationStarted {
                tick: Tick(8),
                entity: id,
                animation: "bow".into(),
                looping: false,
                speed_milli: 1500,
                ticks: Some(90),
            },
        ];
        let json = serde_json::to_string(&events).unwrap();
        assert!(!json.contains('.'), "no float in v3/v4 events: {json}");
        assert_eq!(
            serde_json::from_str::<Vec<CoreEvent>>(&json).unwrap(),
            events
        );
    }

    #[test]
    fn v5_types_json_round_trip() {
        fn round_trip<T>(value: &T)
        where
            T: Serialize + for<'de> Deserialize<'de> + PartialEq + std::fmt::Debug,
        {
            let json = serde_json::to_string(value).unwrap();
            assert!(!json.contains('.'), "no float in v5 types: {json}");
            assert_eq!(&serde_json::from_str::<T>(&json).unwrap(), value, "{json}");
        }
        let id = EntityId::new(0, 0);
        let commands = vec![
            Command::new(
                CommandId(1),
                CoreCommand::MoveIntent {
                    entity: id,
                    target: Position::new(1, 2, 3),
                },
            ),
            Command::new(CommandId(2), CoreCommand::Wait),
            Command::new(
                CommandId(u64::MAX),
                CoreCommand::Steer {
                    actor: id,
                    heading: Facing(12_345),
                    gait: Gait::Walk,
                },
            ),
        ];
        round_trip(&commands);
        for gait in [Gait::Stop, Gait::Walk, Gait::Run] {
            round_trip(&gait);
        }
        let mut outcomes = vec![
            CommandOutcome::Accepted { action: None },
            CommandOutcome::Accepted {
                action: Some(ActionId(9)),
            },
            CommandOutcome::Superseded,
        ];
        for reason in [
            RejectReason::UnknownEntity,
            RejectReason::TargetOutOfBounds,
            RejectReason::UnsupportedCommand,
            RejectReason::NotInParty,
            RejectReason::NotLeader,
            RejectReason::InputLocked(LockKind::NoClicks),
            RejectReason::InputLocked(LockKind::RestrictMode),
            RejectReason::WrongContext,
        ] {
            round_trip(&reason);
            outcomes.push(CommandOutcome::Rejected(reason));
        }
        let mut events: Vec<CoreEvent> = outcomes
            .iter()
            .enumerate()
            .map(|(i, outcome)| CoreEvent::CommandResult {
                tick: Tick(3),
                id: CommandId(i as u64),
                outcome: *outcome,
            })
            .collect();
        for reason in [
            SteerStopReason::MoveIntent,
            SteerStopReason::Teleport,
            SteerStopReason::ClearAllActions,
            SteerStopReason::Destroyed,
            SteerStopReason::InputLocked(LockKind::NoClicks),
            SteerStopReason::LeaderChanged,
            SteerStopReason::ScriptedMove,
        ] {
            events.push(CoreEvent::SteerStopped {
                tick: Tick(4),
                actor: id,
                reason,
            });
        }
        round_trip(&events);
        round_trip(&ActionId(7));
        round_trip(&CommandId(8));
        let snapshot = WorldSnapshot {
            protocol_version: PROTOCOL_VERSION,
            tick: Tick(5),
            entities: vec![EntityView {
                id,
                kind: EntityKind::Player,
                position: Position::new(1, 2, 3),
                facing: Facing(4),
                target: Some(Position::new(5, 6, 7)),
                gait: Some(Gait::Walk),
                dead: false,
                open: None,
                in_combat: false,
                right_weapon_model: None,
                left_weapon_model: None,
                combat_wield: 8,
            }],
            control: ControlView {
                leader: Some(id),
                party: vec![id],
                solo: false,
                context: PlayContext::World,
                locks: vec![
                    LockView {
                        kind: LockKind::NoClicks,
                        blocks: vec![CommandClass::Movement, CommandClass::Interaction],
                    },
                    LockView {
                        kind: LockKind::RestrictMode,
                        blocks: vec![],
                    },
                ],
                camera: CameraOwner::Player,
            },
            dialogue: None,
            presentation: PresentationView::default(),
            passing: Vec::new(),
            stealthed: Vec::new(),
            traps: Vec::new(),
            minigame: None,
            difficulty: Difficulty::Normal,
            party_tactics: PartyTactics::Classic,
            party_stances: Vec::new(),
            party_intents: Vec::new(),
            enemy_tactics: EnemyTactics::Classic,
            companion_items: CompanionItems::default(),
        };
        round_trip(&snapshot);
    }

    #[test]
    fn v6_dialogue_types_json_round_trip() {
        fn round_trip<T>(value: &T)
        where
            T: Serialize + for<'de> Deserialize<'de> + PartialEq + std::fmt::Debug,
        {
            let json = serde_json::to_string(value).unwrap();
            assert!(!json.contains('.'), "no float in v6 types: {json}");
            assert_eq!(&serde_json::from_str::<T>(&json).unwrap(), value, "{json}");
        }
        let id = EntityId::new(0, 0);
        let npc = EntityId::new(2, 0);
        let node = DialogueNodeId(7);
        let conversation = ConversationId(3);
        let commands = vec![
            Command::new(
                CommandId(1),
                CoreCommand::SelectReply {
                    actor: id,
                    node,
                    reply: 1,
                },
            ),
            Command::new(CommandId(2), CoreCommand::SkipNode { actor: id, node }),
            Command::new(CommandId(3), CoreCommand::AbortConversation { actor: id }),
        ];
        round_trip(&commands);
        for c in &commands {
            assert_eq!(c.body.class(), Some(CommandClass::Dialogue));
        }
        for reason in [
            RejectReason::NoConversation,
            RejectReason::NotAwaitingReply,
            RejectReason::StaleNode,
            RejectReason::NoSuchReply,
            RejectReason::NotSkippable,
            RejectReason::DialoguePaused,
        ] {
            round_trip(&reason);
        }
        let text = DialogueText {
            strref: Some(42),
            embedded: false,
        };
        assert!(!text.is_empty());
        assert!(DialogueText::default().is_empty());
        let reply = ReplyView {
            index: 0,
            reply: 4,
            text: DialogueText::default(),
            exhausted: false,
        };
        let shot = CameraShot {
            angle: 6,
            camera_id: Some(2),
            static_camera: Some(npc),
            animation: Some(1201),
            model: Some("cam".into()),
            field_of_view_millideg: Some(34_500),
            video_effect: None,
            camera_height_offset_mm: None,
            target_height_offset_mm: None,
            cycled_angle: None,
            old_hit_check: false,
            speaker_pullback_mm: None,
            listener_pullback_mm: None,
            reply_wait: false,
        };
        let events = vec![
            CoreEvent::DialogueStarted {
                tick: Tick(1),
                conversation,
                dialogue: "d".into(),
                owner: ScriptObject::Entity(npc),
                listener: Some(id),
                kind: DialogueKind::Cinematic,
                source: DialogueStartSource::Begin {
                    caller: ScriptObject::Entity(npc),
                    in_dialog_hook: true,
                },
            },
            CoreEvent::DialogueStartRefused {
                tick: Tick(1),
                dialogue: String::new(),
                caller: ScriptObject::Area,
                reason: DialogueRefusal::Busy,
            },
            CoreEvent::DialogueNodeEntered {
                tick: Tick(1),
                conversation,
                node,
                entry: 0,
                speaker: Some(npc),
                voice_resref: None,
                lip_resrefs: Vec::new(),
                listener: Some(id),
                text,
                tokens: vec![TokenValue {
                    number: 0,
                    value: "v".into(),
                }],
                replies: vec![reply],
                ticks: 180,
                timing: NodeTiming::Text,
            },
            CoreEvent::DialogueAwaitingReply {
                tick: Tick(2),
                conversation,
                node,
            },
            CoreEvent::DialogueReplyChosen {
                tick: Tick(3),
                conversation,
                node,
                index: 0,
                reply: 4,
                automatic: true,
            },
            CoreEvent::DialoguePauseChanged {
                tick: Tick(3),
                conversation,
                paused: true,
            },
            CoreEvent::DialogueCamera {
                tick: Tick(3),
                conversation,
                shot,
            },
            CoreEvent::DialogueConditionFailed {
                tick: Tick(3),
                conversation,
                script: "c".into(),
                failure: ConditionFailure::Aborted,
            },
            CoreEvent::DialogueEnded {
                tick: Tick(4),
                conversation,
                reason: DialogueEndReason::PlayerAbort,
            },
            CoreEvent::JournalUpdated {
                tick: Tick(4),
                quest: "q".into(),
                state: 10,
                previous: None,
                source: JournalSource::Dialogue,
            },
            CoreEvent::ScriptRan {
                tick: Tick(4),
                script: "e".into(),
                caller: ScriptObject::Entity(npc),
                source: ScriptSource::Dialogue(DialogueScript::End),
                outcome: ScriptOutcome::Completed,
                instructions: 3,
            },
            CoreEvent::SteerStopped {
                tick: Tick(1),
                actor: id,
                reason: SteerStopReason::Conversation,
            },
        ];
        round_trip(&events);
        let snapshot = WorldSnapshot {
            protocol_version: PROTOCOL_VERSION,
            tick: Tick(5),
            entities: vec![],
            control: ControlView {
                leader: Some(id),
                party: vec![id],
                solo: false,
                context: PlayContext::Conversation {
                    owner: ScriptObject::Entity(npc),
                    speaker: Some(npc),
                },
                locks: vec![],
                camera: CameraOwner::Content,
            },
            dialogue: Some(DialogueView {
                conversation,
                kind: DialogueKind::Computer,
                owner: ScriptObject::Entity(npc),
                speaker: Some(npc),
                listener: Some(id),
                node,
                entry: 1,
                text,
                voice_resref: None,
                lip_resrefs: Vec::new(),
                replies: vec![reply],
                phase: DialoguePhase::Speaking { ticks_left: 9 },
                paused: false,
                skippable: true,
                staging: None,
                active_camera: None,
                hides_held_items: false,
                hides_head_gear: false,
            }),
            presentation: PresentationView::default(),
            passing: Vec::new(),
            stealthed: Vec::new(),
            traps: Vec::new(),
            minigame: None,
            difficulty: Difficulty::Normal,
            party_tactics: PartyTactics::Classic,
            party_stances: Vec::new(),
            party_intents: Vec::new(),
            enemy_tactics: EnemyTactics::Classic,
            companion_items: CompanionItems::default(),
        };
        round_trip(&snapshot);
        round_trip(&vec![Query::DialogueText]);
        round_trip(&vec![QueryResult::DialogueText(Some(DialogueTextView {
            node,
            entry: Some("x".into()),
            replies: vec![None],
        }))]);
        const { assert!(PROTOCOL_VERSION >= 6) };
    }

    #[test]
    fn v7_interaction_types_json_round_trip() {
        fn round_trip<T>(value: &T)
        where
            T: Serialize + for<'de> Deserialize<'de> + PartialEq + std::fmt::Debug,
        {
            let json = serde_json::to_string(value).unwrap();
            assert!(!json.contains('.'), "no float in v7 types: {json}");
            assert_eq!(&serde_json::from_str::<T>(&json).unwrap(), value, "{json}");
        }
        let actor = EntityId::new(0, 0);
        let target = EntityId::new(3, 0);
        for queue in [QueueMode::Replace, QueueMode::Append] {
            round_trip(&CoreCommand::Interact {
                actor,
                target,
                queue,
            });
        }
        for reason in [
            RejectReason::UnknownTarget,
            RejectReason::CannotInteract(Unavailable::NoAction),
            RejectReason::CannotInteract(Unavailable::SelfTarget),
            RejectReason::CannotInteract(Unavailable::NoDialogue),
            RejectReason::CannotInteract(Unavailable::NotUseable),
            RejectReason::CannotInteract(Unavailable::AlreadyOpen),
            RejectReason::CannotInteract(Unavailable::TransitionNotBuilt),
        ] {
            round_trip(&reason);
        }
        round_trip(&SteerStopReason::Interaction);
        for hook in [
            ScriptHook::Open,
            ScriptHook::Closed,
            ScriptHook::FailToOpen,
            ScriptHook::Used,
            ScriptHook::Perception,
        ] {
            round_trip(&hook);
        }
        round_trip(&CoreEvent::InteractionCompleted {
            tick: Tick(4),
            action: ActionId(9),
            actor,
            target,
            act: DefaultAction::Open,
            effect: InteractEffect::DoorOpened,
            approach_ticks: 31,
            hooks: vec![ScriptHook::Open],
        });
        for reason in [
            InteractionFailure::TargetGone,
            InteractionFailure::Unreachable,
            InteractionFailure::NotAvailable(Unavailable::AlreadyOpen),
            InteractionFailure::Cancelled(CancelCause::Steer),
            InteractionFailure::Cancelled(CancelCause::MoveIntent),
            InteractionFailure::Cancelled(CancelCause::ClearAllActions),
            InteractionFailure::Cancelled(CancelCause::Replaced),
            InteractionFailure::Cancelled(CancelCause::Conversation),
        ] {
            round_trip(&CoreEvent::InteractionFailed {
                tick: Tick(5),
                action: ActionId(9),
                actor,
                target,
                reason,
            });
        }
        round_trip(&CoreEvent::OpenStateChanged {
            tick: Tick(6),
            entity: target,
            open: true,
            by: Some(actor),
        });
        round_trip(&vec![Query::Affordances { actor }]);
        // The module-transition additions (marked v8, ADR-0023).
        round_trip(&CoreEvent::ModuleChanged {
            tick: Tick(7),
            source: TransitionSource::Door,
            from: "from_mod".into(),
            module: "to_mod".into(),
            area: "to_area".into(),
            reentered: true,
            waypoint: "wp_in".into(),
            arrival: Position::new(1, -2, 3),
            facing: Facing(4_096),
        });
        for reason in [
            TransitionRefusal::NoModuleSource,
            TransitionRefusal::InvalidName,
            TransitionRefusal::ModuleNotFound,
            TransitionRefusal::WaypointNotFound,
            TransitionRefusal::LoadFailed,
        ] {
            round_trip(&CoreEvent::ModuleTransitionRefused {
                tick: Tick(8),
                source: TransitionSource::Script,
                module: "m".into(),
                waypoint: String::new(),
                reason,
            });
        }
        round_trip(&CoreEvent::InteractionCompleted {
            tick: Tick(9),
            action: ActionId(2),
            actor,
            target,
            act: DefaultAction::Transition,
            effect: InteractEffect::TransitionRequested,
            approach_ticks: 0,
            hooks: vec![],
        });
        round_trip(&TransitionSource::Trigger);
        round_trip(&vec![QueryResult::Affordances(vec![Affordance {
            target,
            kind: EntityKind::Door,
            action: Some(DefaultAction::Open),
            distance_mm: 1234,
            in_range: true,
            line_of_sight: None,
            hostile: None,
            open: Some(false),
            locked: Some(true),
            unavailable: Some(RejectReason::InputLocked(LockKind::NoClicks)),
            extra: vec![ExtraAction {
                action: ObjectAction::Security,
                unavailable: None,
            }],
        }])]);
        const { assert!(PROTOCOL_VERSION >= 7) };
    }

    #[test]
    fn v8_combat_types_json_round_trip() {
        fn round_trip<T>(value: &T)
        where
            T: Serialize + for<'de> Deserialize<'de> + PartialEq + std::fmt::Debug,
        {
            let json = serde_json::to_string(value).unwrap();
            assert!(!json.contains('.'), "no float in v8 types: {json}");
            assert_eq!(&serde_json::from_str::<T>(&json).unwrap(), value, "{json}");
        }
        let actor = EntityId::new(0, 0);
        let target = EntityId::new(1, 0);
        for queue in [QueueMode::Replace, QueueMode::Append] {
            round_trip(&CoreCommand::Attack {
                actor,
                target,
                queue,
            });
        }
        for reason in [
            RejectReason::CannotAttack(AttackRefusal::SelfTarget),
            RejectReason::CannotAttack(AttackRefusal::NotACreature),
            RejectReason::CannotAttack(AttackRefusal::Dead),
            RejectReason::CannotAttack(AttackRefusal::NotHostile),
            RejectReason::ActorDead,
            RejectReason::NotWhilePaused,
            RejectReason::CannotInteract(Unavailable::Hostile),
            RejectReason::CannotInteract(Unavailable::Dead),
        ] {
            round_trip(&reason);
        }
        round_trip(&DefaultAction::Attack);
        round_trip(&SteerStopReason::Attack);
        round_trip(&SteerStopReason::Death);
        for hook in [
            ScriptHook::Attacked,
            ScriptHook::Damaged,
            ScriptHook::Death,
            ScriptHook::EndRound,
        ] {
            round_trip(&hook);
        }
        let modifiers = vec![
            Modifier {
                source: ModifierSource::BaseAttackBonus,
                value: 1,
            },
            Modifier {
                source: ModifierSource::Strength,
                value: -1,
            },
        ];
        round_trip(&CoreEvent::AttackResolved {
            tick: Tick(10),
            action: ActionId(3),
            attacker: actor,
            target,
            round: 1,
            roll: 19,
            bonus: 0,
            bonus_modifiers: modifiers.clone(),
            defence: 12,
            defence_modifiers: vec![
                Modifier {
                    source: ModifierSource::DefenceBase,
                    value: 10,
                },
                Modifier {
                    source: ModifierSource::Dexterity,
                    value: 1,
                },
                Modifier {
                    source: ModifierSource::ClassDefence,
                    value: 1,
                },
            ],
            hit: true,
            threat: true,
            confirm_roll: Some(4),
            critical: false,
            damage: Some(DamageRoll {
                dice: vec![3],
                sides: 4,
                modifiers: vec![Modifier {
                    source: ModifierSource::Strength,
                    value: 1,
                }],
                multiplier: 1,
                total: 4,
                damage_type: 1,
            }),
            weapon: WeaponSource::Item { base_item: 2 },
            hit_tick: Tick(100),
            round_end: Tick(189),
            shots: vec![Tick(38), Tick(68)],
            roll_shot: Some(1),
            shot_hands: Vec::new(),
            attack: 0,
            off_hand: false,
            mode: None,
            bolt_returns: false,
        });
        // (66a) An ordinary attack's wire form has none of the new fields;
        // an extra attack's has them.
        let ordinary = CoreEvent::AttackResolved {
            tick: Tick(1),
            action: ActionId(1),
            attacker: actor,
            target,
            round: 1,
            roll: 3,
            bonus: 0,
            bonus_modifiers: Vec::new(),
            defence: 10,
            defence_modifiers: Vec::new(),
            hit: false,
            threat: false,
            confirm_roll: None,
            critical: false,
            damage: None,
            weapon: WeaponSource::Unarmed,
            hit_tick: Tick(91),
            round_end: Tick(180),
            shots: Vec::new(),
            roll_shot: None,
            shot_hands: Vec::new(),
            attack: 0,
            off_hand: false,
            mode: None,
            bolt_returns: false,
        };
        let json = serde_json::to_string(&ordinary).unwrap();
        assert!(
            !json.contains("\"attack\"")
                && !json.contains("off_hand")
                && !json.contains("\"mode\""),
            "{json}"
        );
        let CoreEvent::AttackResolved {
            hit_tick,
            round_end,
            ..
        } = ordinary.clone()
        else {
            unreachable!()
        };
        let extra = CoreEvent::AttackResolved {
            tick: Tick(1),
            action: ActionId(1),
            attacker: actor,
            target,
            round: 1,
            roll: 3,
            bonus: -5,
            bonus_modifiers: vec![Modifier {
                source: ModifierSource::Iterative,
                value: -5,
            }],
            defence: 10,
            defence_modifiers: Vec::new(),
            hit: false,
            threat: false,
            confirm_roll: None,
            critical: false,
            damage: None,
            weapon: WeaponSource::Unarmed,
            hit_tick,
            round_end,
            shots: Vec::new(),
            roll_shot: None,
            shot_hands: Vec::new(),
            attack: 2,
            off_hand: true,
            mode: Some(AttackMode::Flurry),
            bolt_returns: true,
        };
        round_trip(&extra);
        round_trip(&ordinary);
        // (66a) The fields of an extra attack, and the mode command.
        round_trip(&CoreEvent::InitiativeRolled {
            tick: Tick(4),
            actor,
            roll: 7,
            modifier: -1,
            opponent: target,
            opponent_roll: 15,
            opponent_modifier: 2,
            first: target,
        });
        for mode in AttackMode::ALL {
            round_trip(&mode);
            for queue in [QueueMode::Replace, QueueMode::Append] {
                let command = CoreCommand::ModeAttack {
                    actor,
                    target,
                    mode,
                    queue,
                };
                assert!(command.admissible_while_paused());
                assert_eq!(command.class(), Some(CommandClass::Interaction));
                round_trip(&command);
            }
        }
        round_trip(&RejectReason::CannotAttack(AttackRefusal::ModeUnavailable));
        for source in [
            ModifierSource::Iterative,
            ModifierSource::TwoWeapon,
            ModifierSource::AttackMode,
        ] {
            round_trip(&source);
        }
        for weapon in [
            WeaponSource::Unarmed,
            WeaponSource::CreatureWeapon,
            WeaponSource::Test,
        ] {
            round_trip(&weapon);
        }
        for (cause, prevented) in [
            (DamageCause::Attack(ActionId(3)), None),
            (DamageCause::Effect, Some(DamagePrevented::Plot)),
            (DamageCause::Effect, Some(DamagePrevented::MinOneHp)),
        ] {
            round_trip(&CoreEvent::Damaged {
                tick: Tick(100),
                target,
                source: Some(actor),
                cause,
                amount: 4,
                damage_type: 1,
                applied: 4,
                prevented,
                hit_points: 6,
            });
        }
        for cause in [DeathCause::Damage, DeathCause::Effect] {
            round_trip(&CoreEvent::Died {
                tick: Tick(100),
                entity: target,
                killer: Some(actor),
                cause,
            });
        }
        round_trip(&CoreEvent::CombatRoundEnded {
            tick: Tick(189),
            action: ActionId(3),
            actor,
            target,
            round: 1,
        });
        for reason in [
            AttackEndReason::TargetDead,
            AttackEndReason::TargetGone,
            AttackEndReason::Unreachable,
            AttackEndReason::ActorDead,
            AttackEndReason::NotHostile,
            AttackEndReason::Cancelled(CancelCause::Steer),
            AttackEndReason::Cancelled(CancelCause::Death),
        ] {
            round_trip(&CoreEvent::AttackEnded {
                tick: Tick(190),
                action: ActionId(3),
                actor,
                target,
                rounds: 2,
                reason,
            });
        }
        round_trip(&CoreEvent::SteerSuppressed {
            tick: Tick(20),
            actor,
            until: Tick(189),
        });
        const { assert!(PROTOCOL_VERSION >= 8) };
    }

    #[test]
    fn v9_item_types_json_round_trip() {
        fn round_trip<T>(value: &T)
        where
            T: Serialize + for<'de> Deserialize<'de> + PartialEq + std::fmt::Debug,
        {
            let json = serde_json::to_string(value).unwrap();
            assert!(!json.contains('.'), "no float in v9 types: {json}");
            assert_eq!(&serde_json::from_str::<T>(&json).unwrap(), value, "{json}");
        }
        let actor = EntityId::new(0, 0);
        let container = EntityId::new(3, 0);
        let view = |n: u32| ItemView {
            item: ItemId(n),
            base_item: 7,
            stack: 2,
            tag: "t".into(),
            equip_slots: 0x10,
            usable: true,
            text: ItemText::default(),
        };
        for body in [
            CoreCommand::TakeItem {
                actor,
                container,
                item: ItemId(4),
            },
            CoreCommand::PutItem {
                actor,
                container,
                item: ItemId(4),
            },
            CoreCommand::TakeAll { actor, container },
            CoreCommand::CloseContainer { actor, container },
            CoreCommand::Equip {
                actor,
                item: ItemId(4),
                slot: 4,
            },
            CoreCommand::Unequip {
                actor,
                item: ItemId(4),
            },
        ] {
            round_trip(&body);
            assert_eq!(body.class(), Some(CommandClass::Interaction));
            assert!(body.admissible_while_paused(), "{body:?}");
        }
        for reason in [
            TakeRefusal::NotAContainer,
            TakeRefusal::NotOpen,
            TakeRefusal::Locked,
            TakeRefusal::OutOfRange,
            TakeRefusal::NoSuchItem,
            TakeRefusal::NotInPack,
            TakeRefusal::PlotItem,
            TakeRefusal::NotInContainer,
            TakeRefusal::Empty,
        ] {
            round_trip(&RejectReason::CannotTake(reason));
        }
        for reason in [
            EquipRefusal::NotACreature,
            EquipRefusal::NoSuchItem,
            EquipRefusal::NotPossessed,
            EquipRefusal::NotEquipped,
            EquipRefusal::NonEquippable,
            EquipRefusal::BadSlot,
            EquipRefusal::SlotNotAllowed,
            EquipRefusal::NotProficient,
            EquipRefusal::WrongBody,
            EquipRefusal::ClassLimit,
            EquipRefusal::FeatLimit,
            EquipRefusal::AlignmentLimit,
            EquipRefusal::OffHandBlocked,
            EquipRefusal::InCombat,
            EquipRefusal::AbilityLimit,
        ] {
            round_trip(&RejectReason::CannotEquip(reason));
        }
        round_trip(&CoreEvent::ContainerOpened {
            tick: Tick(9),
            container,
            actor,
            reopened: true,
            items: vec![view(1), view(2)],
        });
        round_trip(&CoreEvent::ItemMoved {
            tick: Tick(10),
            item: ItemId(1),
            held_as: ItemId(5),
            from: ItemPlace::Inventory(container),
            to: ItemPlace::Equipped {
                owner: actor,
                slot: 4,
            },
            units: 3,
        });
        round_trip(&CoreEvent::ItemEquipped {
            tick: Tick(11),
            owner: actor,
            item: ItemId(1),
            slot: 4,
            displaced: Some(ItemId(2)),
        });
        round_trip(&CoreEvent::ItemUnequipped {
            tick: Tick(12),
            owner: actor,
            item: ItemId(1),
            slot: 4,
            held_as: ItemId(1),
        });
        round_trip(&Query::Inventory { owner: container });
        round_trip(&Query::Equipment { owner: actor });
        round_trip(&QueryResult::Inventory(vec![view(1)]));
        round_trip(&QueryResult::Equipment(vec![EquippedView {
            slot: 4,
            item: view(1),
        }]));
        for hook in [
            ScriptHook::AcquireItem,
            ScriptHook::UnacquireItem,
            ScriptHook::InventoryDisturbed,
        ] {
            round_trip(&hook);
        }
    }

    #[test]
    fn level_up_types_round_trip_without_floats() {
        const { assert!(PROTOCOL_VERSION >= 10) };
        fn round_trip<T>(value: &T)
        where
            T: Serialize + for<'de> Deserialize<'de> + PartialEq + std::fmt::Debug,
        {
            let json = serde_json::to_string(value).unwrap();
            assert!(!json.contains('.'), "no float in v10 types: {json}");
            assert_eq!(&serde_json::from_str::<T>(&json).unwrap(), value, "{json}");
        }
        let actor = EntityId::new(0, 0);
        let choices = LevelUpChoices {
            class: Some(3),
            skills: vec![(0, 2), (4, 1)],
            feats: vec![7, 9],
            powers: vec![12],
            fill_automatic: true,
            abilities: vec![(2, 1)],
        };
        let body = CoreCommand::LevelUp {
            actor,
            choices: choices.clone(),
        };
        round_trip(&body);
        // No class for the policy; the empty value is the default.
        assert_eq!(body.class(), None);
        assert!(body.admissible_while_paused());
        assert_eq!(
            serde_json::from_str::<LevelUpChoices>("{}").unwrap(),
            LevelUpChoices::default()
        );
        round_trip(&choices);
        for reason in [
            LevelUpRefusal::NotACreature,
            LevelUpRefusal::Dead,
            LevelUpRefusal::NoRules,
            LevelUpRefusal::AtLevelCap,
            LevelUpRefusal::NoPendingLevel,
            LevelUpRefusal::BadClass,
            LevelUpRefusal::BadSkill,
            LevelUpRefusal::NotEnoughSkillPoints,
            LevelUpRefusal::BadFeat,
            LevelUpRefusal::BadPower,
            LevelUpRefusal::BadAbility,
        ] {
            round_trip(&RejectReason::CannotLevelUp(reason));
        }
        round_trip(&CoreEvent::LevelGained {
            tick: Tick(9),
            creature: actor,
            class: 3,
            class_level: 2,
            level: 5,
            hit_points: 11,
            max_hit_points: 60,
            force_points: 4,
            attack_bonus: 1,
            saves: [1, 0, 1],
            skill_points: 4,
            skills: vec![(0, 2)],
            feat_picks: [1, 0],
            feats: vec![7],
            power_picks: 1,
            powers: vec![12],
            automatic: false,
            abilities: vec![(2, 1)],
        });
    }

    #[test]
    fn paused_table_admits_both_forms_of_an_attack() {
        let id = EntityId::new(0, 0);
        let attack = |queue| CoreCommand::Attack {
            actor: id,
            target: id,
            queue,
        };
        assert!(attack(QueueMode::Append).admissible_while_paused());
        assert!(attack(QueueMode::Replace).admissible_while_paused());
        assert_eq!(
            attack(QueueMode::Replace).class(),
            Some(CommandClass::Interaction)
        );
    }

    #[test]
    fn paused_table_admits_both_forms_of_an_interaction() {
        let id = EntityId::new(0, 0);
        let interact = |queue| CoreCommand::Interact {
            actor: id,
            target: id,
            queue,
        };
        assert!(interact(QueueMode::Append).admissible_while_paused());
        assert!(interact(QueueMode::Replace).admissible_while_paused());
        assert_eq!(
            interact(QueueMode::Append).class(),
            Some(CommandClass::Interaction)
        );
        for c in [
            CoreCommand::Wait,
            CoreCommand::MoveIntent {
                entity: id,
                target: Position::default(),
            },
            CoreCommand::Steer {
                actor: id,
                heading: Facing(0),
                gait: Gait::Run,
            },
            CoreCommand::AbortConversation { actor: id },
        ] {
            assert!(!c.admissible_while_paused(), "{c:?}");
        }
    }

    #[test]
    fn paused_table_admits_both_queue_forms_of_every_queueing_command() {
        // ADR-0013 decision 6, amendment 2: `Replace` joins
        // `Append` for every command that queues an action.
        let id = EntityId::new(0, 0);
        for queue in [QueueMode::Append, QueueMode::Replace] {
            for c in [
                CoreCommand::Interact {
                    actor: id,
                    target: id,
                    queue,
                },
                CoreCommand::Attack {
                    actor: id,
                    target: id,
                    queue,
                },
                CoreCommand::UseItem {
                    actor: id,
                    item: ItemId(1),
                    target: id,
                    queue,
                },
                CoreCommand::CastPower {
                    actor: id,
                    power: 1,
                    target: id,
                    queue,
                },
                CoreCommand::Security {
                    actor: id,
                    target: id,
                    queue,
                },
                CoreCommand::Bash {
                    actor: id,
                    target: id,
                    queue,
                },
            ] {
                assert!(c.admissible_while_paused(), "{c:?}");
                assert_eq!(c.class(), Some(CommandClass::Interaction));
            }
        }
        // Movement stays refused: a steer or a move intent orders motion.
        assert!(
            !CoreCommand::Steer {
                actor: id,
                heading: Facing(0),
                gait: Gait::Run,
            }
            .admissible_while_paused()
        );
        assert!(
            !CoreCommand::MoveIntent {
                entity: id,
                target: Position::default(),
            }
            .admissible_while_paused()
        );
    }

    #[test]
    fn command_classes() {
        let id = EntityId::new(0, 0);
        assert_eq!(
            CoreCommand::MoveIntent {
                entity: id,
                target: Position::default()
            }
            .class(),
            Some(CommandClass::Movement)
        );
        assert_eq!(
            CoreCommand::Steer {
                actor: id,
                heading: Facing(0),
                gait: Gait::Stop
            }
            .class(),
            Some(CommandClass::Movement)
        );
        assert_eq!(CoreCommand::Wait.class(), None);
    }
    #[test]
    fn v9_party_types_json_round_trip() {
        fn round_trip<T>(value: &T)
        where
            T: serde::Serialize + serde::de::DeserializeOwned + PartialEq + std::fmt::Debug,
        {
            let json = serde_json::to_string(value).unwrap();
            assert_eq!(&serde_json::from_str::<T>(&json).unwrap(), value, "{json}");
        }
        let a = EntityId::new(0, 0);
        let b = EntityId::new(2, 0);
        round_trip(&CoreCommand::SetLeader { actor: b });
        for cause in [
            LeaderCause::Command,
            LeaderCause::Script,
            LeaderCause::Succession,
        ] {
            round_trip(&CoreEvent::LeaderChanged {
                tick: Tick(3),
                from: Some(a),
                to: b,
                cause,
            });
        }
        round_trip(&CoreEvent::PartyMemberJoined {
            tick: Tick(4),
            member: b,
            npc: 2,
        });
        for reason in [PartyLeaveReason::Removed, PartyLeaveReason::Destroyed] {
            round_trip(&CoreEvent::PartyMemberLeft {
                tick: Tick(5),
                member: b,
                npc: 2,
                reason,
            });
        }
        round_trip(&CoreEvent::SoloModeChanged {
            tick: Tick(6),
            solo: true,
        });
        round_trip(&Query::Party);
        round_trip(&QueryResult::Party(PartyView {
            leader: Some(a),
            members: vec![a, b],
            max_members: 3,
            solo: false,
            available: vec![AvailableNpcView {
                npc: 2,
                selectable: true,
                entity: Some(b),
                in_party: true,
            }],
        }));
        const { assert!(PROTOCOL_VERSION >= 9) };
    }

    #[test]
    fn set_leader_is_a_party_command_admissible_while_paused() {
        let id = EntityId::new(1, 0);
        let c = CoreCommand::SetLeader { actor: id };
        assert_eq!(c.class(), Some(CommandClass::Party));
        // Switching characters is allowed while paused.
        assert!(c.admissible_while_paused());
    }

    #[test]
    fn v9_effect_events_round_trip_without_floats() {
        fn round_trip<T>(value: &T)
        where
            T: Serialize + for<'de> Deserialize<'de> + PartialEq + std::fmt::Debug,
        {
            let json = serde_json::to_string(value).unwrap();
            assert!(!json.contains('.'), "no float in v9 types: {json}");
            assert_eq!(&serde_json::from_str::<T>(&json).unwrap(), value, "{json}");
        }
        let target = EntityId::new(1, 0);
        round_trip(&CoreEvent::EffectApplied {
            tick: Tick(5),
            target,
            effect: 7,
            kind: EffectKind::AbilityIncrease,
            values: vec![0, 2],
            creator: Some(EntityId::new(0, 0)),
            spell: -1,
            duration: EffectDuration::Temporary,
            expires: Some(Tick(65)),
        });
        for reason in [
            EffectEnd::Expired,
            EffectEnd::Removed,
            EffectEnd::Cleared,
            EffectEnd::Depleted,
        ] {
            round_trip(&CoreEvent::EffectRemoved {
                tick: Tick(65),
                target,
                effect: 7,
                kind: EffectKind::TemporaryHitPoints,
                reason,
            });
        }
        for (save, result) in [
            (SaveKind::Fortitude, SaveResult::Failed),
            (SaveKind::Reflex, SaveResult::Succeeded),
            (SaveKind::Will, SaveResult::Immune),
        ] {
            round_trip(&CoreEvent::SavingThrowRolled {
                tick: Tick(3),
                creature: target,
                save,
                dc: 15,
                save_type: 0,
                roll: Some(11),
                bonus: 4,
                modifiers: vec![
                    Modifier {
                        source: ModifierSource::ClassSave,
                        value: 2,
                    },
                    Modifier {
                        source: ModifierSource::Constitution,
                        value: 2,
                    },
                ],
                result,
            });
        }
        round_trip(&CoreEvent::AlignmentChanged {
            tick: Tick(5),
            creature: target,
            alignment: 100,
            change: 4,
            mastery_gained: Some(AlignmentMastery::LightGuardian),
            mastery_lost: None,
        });
        round_trip(&CoreEvent::ExperienceChanged {
            tick: Tick(9),
            creature: target,
            experience: 1250,
            change: 250,
            level_pending: true,
        });
    }

    #[test]
    fn v10_power_events_round_trip_without_floats() {
        fn round_trip<T>(value: &T)
        where
            T: Serialize + for<'de> Deserialize<'de> + PartialEq + std::fmt::Debug,
        {
            let json = serde_json::to_string(value).unwrap();
            assert!(!json.contains('.'), "no float in v10 types: {json}");
            assert_eq!(&serde_json::from_str::<T>(&json).unwrap(), value, "{json}");
        }
        let caster = EntityId::new(3, 0);
        let target = Some(EntityId::new(4, 1));
        round_trip(&CoreEvent::CastStarted {
            tick: Tick(10),
            action: ActionId(7),
            caster,
            spell: 43,
            target,
            location: None,
            cost: 20,
            impact_tick: Tick(100),
            end_tick: Tick(189),
            fake: false,
        });
        round_trip(&CoreEvent::CastStarted {
            tick: Tick(10),
            action: ActionId(8),
            caster,
            spell: 35,
            target,
            location: None,
            cost: 0,
            impact_tick: Tick(20),
            end_tick: Tick(99),
            fake: true,
        });
        round_trip(&CoreEvent::CastCompleted {
            tick: Tick(100),
            action: ActionId(7),
            caster,
            spell: 43,
            target: None,
            location: Some(Position::new(1_000, -2_000, 30)),
            spent: 20,
            force_points: 5,
            impact_ran: true,
        });
        for reason in [
            CastFailure::NotEnoughForcePoints { needed: 20, had: 4 },
            CastFailure::TargetGone,
            CastFailure::TargetDead,
            CastFailure::Unreachable,
            CastFailure::CasterDead,
            CastFailure::MissingEquipment,
            CastFailure::ForbiddenEquipment,
            CastFailure::Cancelled(CancelCause::Steer),
        ] {
            round_trip(&CoreEvent::CastFailed {
                tick: Tick(11),
                action: ActionId(8),
                caster,
                spell: 46,
                reason,
            });
        }
        round_trip(&CoreEvent::CastCut {
            tick: Tick(12),
            action: ActionId(8),
            caster,
            spell: 46,
            reason: CastFailure::Cancelled(CancelCause::ClearAllActions),
        });
        round_trip(&ScriptHook::SpellCastAt);
        round_trip(&ScriptSource::Spell(43));
        round_trip(&SteerStopReason::Cast);
        const { assert!(PROTOCOL_VERSION >= 10) };
    }

    #[test]
    fn v10_presentation_types_json_round_trip() {
        fn round_trip<T>(value: &T)
        where
            T: Serialize + for<'de> Deserialize<'de> + PartialEq + std::fmt::Debug,
        {
            let json = serde_json::to_string(value).unwrap();
            assert!(!json.contains('.'), "no float in v10 types: {json}");
            assert_eq!(&serde_json::from_str::<T>(&json).unwrap(), value, "{json}");
        }
        let e = EntityId::new(4, 0);
        let changes = vec![
            PresentationChange::Fade {
                direction: FadeDirection::Out,
                wait_ticks: 30,
                length_ticks: 90,
                colour: [0, 500, 1000],
            },
            PresentationChange::Unescapable { value: true },
            PresentationChange::ReturnButton {
                shown: false,
                strref: 5,
                message_strref: 6,
            },
            PresentationChange::CameraFacing {
                facing: Facing(900),
            },
            PresentationChange::CameraModeOrder { mode: 2 },
            PresentationChange::Music {
                cue: MusicCue::BackgroundDay(7),
            },
            PresentationChange::Music {
                cue: MusicCue::Volume(800),
            },
            PresentationChange::Ambient {
                cue: AmbientCue::NightVolume(3),
            },
            PresentationChange::Sound {
                entity: e,
                cue: SoundCue::FadeAndStop { ticks: 120 },
            },
            PresentationChange::Sound {
                entity: e,
                cue: SoundCue::PlaybackRate { rate_milli: 1500 },
            },
            PresentationChange::NamedSound {
                name: "n".into(),
                caller: EntityId::new(1, 0),
            },
            PresentationChange::Rumble {
                pattern: 1,
                start: true,
            },
            PresentationChange::Movie { name: "m".into() },
            PresentationChange::MovieQueued {
                name: "q".into(),
                skippable: true,
            },
            PresentationChange::MovieQueuePlayed {
                skippable: false,
                movies: 2,
            },
            PresentationChange::Lightsaber {
                entity: e,
                overridden: true,
                powered: false,
                transition: true,
            },
            PresentationChange::VideoEffect { effect: None },
            PresentationChange::TutorialWindow { window: 2 },
            PresentationChange::Bark {
                entity: e,
                strref: 9,
            },
            PresentationChange::Sound {
                entity: e,
                cue: SoundCue::Position {
                    position: Position::new(1, -2, 3),
                },
            },
            PresentationChange::MessageBox {
                strref: 12,
                icon: "syn_icon".into(),
            },
            PresentationChange::Datapad {
                item: ItemId(4),
                text: ItemText {
                    identified: true,
                    name_ref: Some(5),
                    description_ref: None,
                    name: None,
                    description: None,
                },
            },
            PresentationChange::Rendering {
                entity: e,
                shown: false,
            },
        ];
        for change in changes {
            round_trip(&CoreEvent::Presentation {
                tick: Tick(3),
                change,
            });
        }
        round_trip(&CoreEvent::CutsceneAttack {
            tick: Tick(4),
            attacker: e,
            target: EntityId::new(5, 0),
            animation: 100,
            result: 1,
            damage: 6,
            hit_tick: Tick(94),
            shots: Vec::new(),
            roll_shot: None,
            shot_hands: Vec::new(),
        });
        round_trip(&CoreEvent::Damaged {
            tick: Tick(5),
            target: e,
            source: None,
            amount: 1,
            applied: 1,
            damage_type: 8,
            cause: DamageCause::Cutscene,
            prevented: None,
            hit_points: 3,
        });
        let view = PresentationView {
            hidden: vec![e],
            fade: FadeView {
                phase: FadePhase::Ramping,
                direction: FadeDirection::Out,
                colour: [1, 2, 3],
                alpha_permille: 400,
                start: Tick(2),
                end: Tick(12),
            },
            unescapable: true,
            return_button: Some(ReturnButtonView {
                shown: true,
                strref: 1,
                message_strref: 2,
            }),
            camera: CameraView {
                facing: Some(Facing(7)),
                facing_serial: 2,
                mode: Some(1),
            },
            music: MusicView {
                background: SoundSwitch::Stopped,
                battle: SoundSwitch::Playing,
                battle_music_active: true,
                delay: Some(5),
                day_track: Some(1),
                night_track: Some(2),
                battle_track: Some(3),
                volume_permille: Some(900),
            },
            ambient: AmbientView {
                switch: SoundSwitch::Playing,
                day_track: Some(4),
                night_track: None,
                day_volume: Some(60),
                night_volume: None,
            },
            sounds: vec![SoundObjectView {
                entity: e,
                playing: true,
                volume: Some(70),
            }],
            lightsabers: vec![LightsaberView {
                entity: e,
                overridden: true,
                powered: true,
            }],
            video_effect: Some(1),
            map: MapView::default(),
            room_animations: vec![RoomAnimationView {
                room: "m01aa_01a".into(),
                animation: 2,
            }],
            kept_visuals: vec![KeptVisualView {
                entity: EntityId::new(4, 0),
                effect: 1043,
                kept: 12,
                permanent: false,
                expires: Some(Tick(90)),
                beam: None,
            }],
            effect_icons: vec![EffectIconView {
                entity: EntityId::new(4, 0),
                icon: 7,
                effect: 12,
                permanent: false,
                expires: Some(Tick(90)),
            }],
        };
        round_trip(&view);
        round_trip(&PresentationView::default());
        assert_eq!(PresentationView::default().fade.phase, FadePhase::Clear);
        // A snapshot written before v10 has no presentation: it reads as the
        // default.
        let current = WorldSnapshot {
            protocol_version: 9,
            tick: Tick(1),
            entities: vec![],
            control: ControlView {
                leader: None,
                party: vec![],
                solo: false,
                context: PlayContext::World,
                locks: vec![],
                camera: CameraOwner::Player,
            },
            dialogue: None,
            presentation: PresentationView::default(),
            passing: Vec::new(),
            stealthed: Vec::new(),
            traps: Vec::new(),
            minigame: None,
            difficulty: Difficulty::Normal,
            party_tactics: PartyTactics::Classic,
            party_stances: Vec::new(),
            party_intents: Vec::new(),
            enemy_tactics: EnemyTactics::Classic,
            companion_items: CompanionItems::default(),
        };
        let mut json: serde_json::Value = serde_json::to_value(&current).unwrap();
        json.as_object_mut().unwrap().remove("presentation");
        let snap: WorldSnapshot = serde_json::from_value(json).unwrap();
        assert_eq!(snap.presentation, PresentationView::default());
        assert_eq!(PROTOCOL_VERSION, 54);
    }

    #[test]
    fn the_passing_list_is_left_out_of_the_wire_form_while_empty() {
        let mut snap = WorldSnapshot {
            protocol_version: PROTOCOL_VERSION,
            tick: Tick(1),
            entities: vec![],
            control: ControlView {
                leader: None,
                party: vec![],
                solo: false,
                context: PlayContext::World,
                locks: vec![],
                camera: CameraOwner::Player,
            },
            dialogue: None,
            presentation: PresentationView::default(),
            passing: Vec::new(),
            stealthed: Vec::new(),
            traps: Vec::new(),
            minigame: None,
            difficulty: Difficulty::Normal,
            party_tactics: PartyTactics::Classic,
            party_stances: Vec::new(),
            party_intents: Vec::new(),
            enemy_tactics: EnemyTactics::Classic,
            companion_items: CompanionItems::default(),
        };
        let json = serde_json::to_string(&snap).unwrap();
        assert!(!json.contains("passing"), "{json}");
        assert_eq!(serde_json::from_str::<WorldSnapshot>(&json).unwrap(), snap);
        snap.passing = vec![EntityId::new(3, 0)];
        let json = serde_json::to_string(&snap).unwrap();
        assert!(json.contains("\"passing\""), "{json}");
        assert_eq!(serde_json::from_str::<WorldSnapshot>(&json).unwrap(), snap);
    }

    #[test]
    fn v35_combat_order_types_json_round_trip() {
        assert_eq!(PROTOCOL_VERSION, 54);
        fn round_trip<T>(value: &T)
        where
            T: Serialize + for<'de> Deserialize<'de> + PartialEq + std::fmt::Debug,
        {
            let json = serde_json::to_string(value).unwrap();
            assert_eq!(&serde_json::from_str::<T>(&json).unwrap(), value, "{json}");
        }
        let actor = EntityId::new(0, 0);
        let hostile = EntityId::new(1, 0);
        for queue in [QueueMode::Order, QueueMode::Free] {
            round_trip(&CoreCommand::UseItem {
                actor,
                item: ItemId(3),
                target: actor,
                queue,
            });
        }
        let clear = CoreCommand::ClearOrders {
            actor,
            action: Some(ActionId(4)),
        };
        assert!(clear.admissible_while_paused());
        assert_eq!(clear.class(), None);
        round_trip(&clear);
        round_trip(&RejectReason::OrdersFull);
        round_trip(&RejectReason::CannotUse(UseRefusal::NotFree));
        round_trip(&RejectReason::CannotUse(UseRefusal::ItemThisRound));
        round_trip(&RejectReason::CannotUse(UseRefusal::DroidOnly));
        round_trip(&RejectReason::CannotUse(UseRefusal::NotForDroids));
        round_trip(&RejectReason::CannotUse(UseRefusal::SelfOnly));
        round_trip(&RejectReason::CannotCast(CastRefusal::SelfOnly));
        round_trip(&RejectReason::CannotCast(CastRefusal::MissingEquipment));
        round_trip(&RejectReason::CannotCast(CastRefusal::ForbiddenEquipment));
        round_trip(&RejectReason::CannotCast(CastRefusal::DroidsOnly));
        round_trip(&RejectReason::CannotCast(CastRefusal::NotOnDroids));
        round_trip(&AttackEndReason::OrderDone);
        for reason in [
            OrderDropReason::Replaced,
            OrderDropReason::Steer,
            OrderDropReason::MoveIntent,
            OrderDropReason::ClearOrders,
            OrderDropReason::ActorDead,
            OrderDropReason::ModuleChange,
        ] {
            round_trip(&CoreEvent::OrderDropped {
                tick: Tick(5),
                action: ActionId(4),
                actor,
                reason,
            });
        }
        round_trip(&CoreEvent::EnemySighted {
            tick: Tick(6),
            hostile,
            observer: actor,
            encounter_start: true,
        });
        round_trip(&Query::CombatStatus);
        let order = CombatActionView {
            order: true,
            action: ActionId(4),
            kind: CombatActionKind::Item,
            target: None,
            point: Some(Position::new(1, 2, 3)),
            power: Some(7),
            mode: Some(AttackMode::Flurry),
            item: Some(ItemId(3)),
        };
        round_trip(&QueryResult::CombatStatus(vec![MemberCombatView {
            member: actor,
            resumes: None,
            current: Some(order),
            round: Some(CombatRoundView {
                start: Tick(1),
                hit: Tick(49),
                visual_end: Some(Tick(91)),
                end: Tick(180),
            }),
            orders: vec![order],
            next_free_item: Some(Tick(200)),
        }]));
        round_trip(&Query::AttackPreview {
            actor,
            target: hostile,
            mode: Some(AttackMode::PowerAttack),
        });
        round_trip(&Query::Quickbar { actor });
        round_trip(&QueryResult::AttackPreview(Err(
            AttackPreviewRefusal::Attack(AttackRefusal::Dead),
        )));
        let range = DamageRange { min: 2, max: 9 };
        round_trip(&QueryResult::AttackPreview(Ok(AttackPreviewView {
            actor,
            target: hostile,
            mode: None,
            ranged: false,
            hit_percent: 65,
            attack_bonus: 4,
            defence: 14,
            needed_roll: 10,
            miss_percent: 0,
            assured: false,
            deflected: false,
            damage: range,
            threat_from: 19,
            critical_multiplier: 2,
            critical_damage: DamageRange { min: 4, max: 18 },
            critical_percent: 3,
            attacks: 1,
            terms: vec![PreviewTerm {
                kind: PreviewTermKind::Defence,
                source: Some(ModifierSource::DefenceBase),
                value: 10,
            }],
        })));
        round_trip(&Query::PowerArea {
            actor: EntityId::new(1, 0),
            power: 87,
        });
        round_trip(&QueryResult::PowerArea(Some(PowerAreaView {
            radius_mm: 4_000,
            centre: PowerAreaCentre::Target,
        })));
        round_trip(&QueryResult::Quickbar(vec![QuickbarEntry {
            base_item: 5,
            power: 7,
            count: 3,
            item: ItemId(3),
            hostile: true,
            thrown: true,
            healing: false,
            group: QuickGroup::Grenades,
            self_only: false,
        }]));
    }

    #[test]
    fn v39_attack_effectiveness_types_json_round_trip() {
        assert_eq!(PROTOCOL_VERSION, 54);
        fn round_trip<T>(value: &T)
        where
            T: Serialize + for<'de> Deserialize<'de> + PartialEq + std::fmt::Debug,
        {
            let json = serde_json::to_string(value).unwrap();
            assert_eq!(&serde_json::from_str::<T>(&json).unwrap(), value, "{json}");
        }
        let (actor, target) = (EntityId::new(1, 0), EntityId::new(4, 2));
        for attack in [
            HintAttack::Weapon { mode: None },
            HintAttack::Weapon {
                mode: Some(AttackMode::RapidShot),
            },
            HintAttack::Power { power: 21 },
            HintAttack::Item { item: ItemId(9) },
        ] {
            round_trip(&Query::AttackEffectiveness {
                actor,
                target,
                attack,
            });
        }
        round_trip(&QueryResult::AttackEffectiveness(Err(
            AttackPreviewRefusal::Unavailable,
        )));
        round_trip(&QueryResult::AttackEffectiveness(Err(
            AttackPreviewRefusal::Attack(AttackRefusal::SelfTarget),
        )));
        for verdict in [HintVerdict::Full, HintVerdict::Reduced, HintVerdict::Wasted] {
            round_trip(&verdict);
        }
        for better in [
            None,
            Some(HintAlternative::Weapon { item: ItemId(5) }),
            Some(HintAlternative::Power { power: 3 }),
            Some(HintAlternative::Item { item: ItemId(6) }),
        ] {
            round_trip(&QueryResult::AttackEffectiveness(Ok(EffectivenessView {
                actor,
                target,
                attack: HintAttack::Weapon { mode: None },
                verdict: HintVerdict::Wasted,
                reasons: vec![
                    HintReason::Shield { damage_type: 4096 },
                    HintReason::Immune { damage_type: 128 },
                    HintReason::Resisted { amount: 5 },
                    HintReason::DamageReduction { amount: 4 },
                    HintReason::Deflected,
                    HintReason::ForceResisted { percent: 35 },
                    HintReason::SpellImmune,
                    HintReason::EffectImmune { immunity_type: 6 },
                ],
                removed_percent: 100,
                incoming: Some(9),
                expected: Some(0),
                better,
            })));
        }
    }

    #[test]
    fn set_difficulty_json_round_trip_and_names() {
        let command = CoreCommand::SetDifficulty {
            difficulty: Difficulty::Easy,
        };
        let json = serde_json::to_string(&command).unwrap();
        assert_eq!(serde_json::from_str::<CoreCommand>(&json).unwrap(), command);
        assert_eq!(command.class(), None);
        assert!(command.admissible_while_paused());
        assert_eq!(Difficulty::default(), Difficulty::Normal);
        for d in [Difficulty::Easy, Difficulty::Normal, Difficulty::Difficult] {
            assert_eq!(Difficulty::from_name(d.name()), Some(d));
        }
        assert_eq!(Difficulty::from_name(" HARD "), None);
        assert_eq!(Difficulty::Easy.table_row(), 0);
        assert_eq!(Difficulty::Normal.table_row(), 1);
        assert_eq!(Difficulty::Difficult.table_row(), 2);
    }

    #[test]
    fn set_party_tactics_json_round_trip_and_names_adr0056() {
        let command = CoreCommand::SetPartyTactics {
            tactics: PartyTactics::Smart,
        };
        let json = serde_json::to_string(&command).unwrap();
        assert_eq!(serde_json::from_str::<CoreCommand>(&json).unwrap(), command);
        assert_eq!(command.class(), None);
        assert!(command.admissible_while_paused());
        assert_eq!(PartyTactics::default(), PartyTactics::Classic);
        assert!(PartyTactics::Classic.is_classic());
        assert!(!PartyTactics::Smart.is_classic());
        for t in [PartyTactics::Classic, PartyTactics::Smart] {
            assert_eq!(PartyTactics::from_name(t.name()), Some(t));
        }
        assert_eq!(
            PartyTactics::from_name(" SMART "),
            Some(PartyTactics::Smart)
        );
        assert_eq!(PartyTactics::from_name("clever"), None);
    }

    #[test]
    fn set_party_stance_and_enemy_tactics_json_round_trip_and_names_adr0056() {
        for stance in PartyStance::ALL {
            let command = CoreCommand::SetPartyStance {
                member: EntityId::new(4, 1),
                stance,
            };
            let json = serde_json::to_string(&command).unwrap();
            assert_eq!(serde_json::from_str::<CoreCommand>(&json).unwrap(), command);
            assert_eq!(command.class(), None);
            assert!(command.admissible_while_paused());
            assert_eq!(PartyStance::from_name(stance.name()), Some(stance));
            let by_slot = CoreCommand::SetSlotStance { npc: 3, stance };
            let json = serde_json::to_string(&by_slot).unwrap();
            assert_eq!(serde_json::from_str::<CoreCommand>(&json).unwrap(), by_slot);
            assert_eq!(by_slot.class(), None);
            assert!(by_slot.admissible_while_paused());
        }
        assert_eq!(PartyStance::default(), PartyStance::Balanced);
        assert!(PartyStance::Balanced.is_balanced() && !PartyStance::Support.is_balanced());
        assert_eq!(
            PartyStance::from_name(" Conserve "),
            Some(PartyStance::Conserve)
        );
        assert_eq!(PartyStance::from_name("berserk"), None);
        for tactics in [EnemyTactics::Classic, EnemyTactics::Smart] {
            let command = CoreCommand::SetEnemyTactics { tactics };
            let json = serde_json::to_string(&command).unwrap();
            assert_eq!(serde_json::from_str::<CoreCommand>(&json).unwrap(), command);
            assert_eq!(command.class(), None);
            assert!(command.admissible_while_paused());
            assert_eq!(EnemyTactics::from_name(tactics.name()), Some(tactics));
        }
        assert_eq!(EnemyTactics::default(), EnemyTactics::Classic);
        assert_eq!(EnemyTactics::from_name("SMART"), Some(EnemyTactics::Smart));
        assert_eq!(EnemyTactics::from_name("cunning"), None);
        // The intents round-trip too.
        let intents = [
            PartyIntent::Attack {
                target: EntityId::new(9, 0),
                feat: Some(11),
            },
            PartyIntent::Join {
                target: EntityId::new(9, 0),
            },
            PartyIntent::Power {
                power: 3,
                target: Some(EntityId::new(9, 0)),
                item: None,
            },
            PartyIntent::Heal {
                power: 1,
                target: Some(EntityId::new(2, 0)),
                item: Some(ItemId(5)),
            },
            PartyIntent::Buff {
                power: 2,
                target: None,
                item: None,
            },
            PartyIntent::Retreat,
        ];
        for intent in intents {
            let view = PartyIntentView {
                member: EntityId::new(1, 0),
                intent,
            };
            let json = serde_json::to_string(&view).unwrap();
            assert_eq!(
                serde_json::from_str::<PartyIntentView>(&json).unwrap(),
                view
            );
        }
    }

    #[test]
    fn rapid_transit_types_json_round_trip() {
        let json = serde_json::to_string(&CoreCommand::RapidTransit).unwrap();
        assert_eq!(
            serde_json::from_str::<CoreCommand>(&json).unwrap(),
            CoreCommand::RapidTransit
        );
        assert_eq!(CoreCommand::RapidTransit.class(), None);
        assert!(CoreCommand::RapidTransit.admissible_while_paused());
        assert_eq!(CoreCommand::MapOpened.class(), None);
        assert!(CoreCommand::MapOpened.admissible_while_paused());
        let json = serde_json::to_string(&CoreCommand::MapOpened).unwrap();
        assert_eq!(
            serde_json::from_str::<CoreCommand>(&json).unwrap(),
            CoreCommand::MapOpened
        );
        let json = serde_json::to_string(&ScriptSource::MapOpened).unwrap();
        assert_eq!(
            serde_json::from_str::<ScriptSource>(&json).unwrap(),
            ScriptSource::MapOpened
        );
        for r in [
            TransitRefusal::NotInWorld,
            TransitRefusal::InputLocked,
            TransitRefusal::NoReturnButton,
            TransitRefusal::Unescapable,
            TransitRefusal::NoScript,
            TransitRefusal::PartySpread,
            TransitRefusal::HostileSpotter,
        ] {
            let reason = RejectReason::CannotTransit(r);
            let json = serde_json::to_string(&reason).unwrap();
            assert_eq!(serde_json::from_str::<RejectReason>(&json).unwrap(), reason);
        }
        let json = serde_json::to_string(&ScriptSource::RapidTransit).unwrap();
        assert_eq!(
            serde_json::from_str::<ScriptSource>(&json).unwrap(),
            ScriptSource::RapidTransit
        );
    }

    #[test]
    fn v31_survival_types_json_round_trip() {
        assert_eq!(PROTOCOL_VERSION, 54);
        let json = serde_json::to_string(&CoreCommand::Rest).unwrap();
        assert_eq!(
            serde_json::from_str::<CoreCommand>(&json).unwrap(),
            CoreCommand::Rest
        );
        assert_eq!(CoreCommand::Rest.class(), None);
        assert!(!CoreCommand::Rest.admissible_while_paused());
        for r in [
            RestRefusal::NotInWorld,
            RestRefusal::PartyDown,
            RestRefusal::NoRestHere,
            RestRefusal::InCombat,
            RestRefusal::HostileInSight,
            RestRefusal::NotInGame,
        ] {
            let reason = RejectReason::CannotRest(r);
            let json = serde_json::to_string(&reason).unwrap();
            assert_eq!(serde_json::from_str::<RejectReason>(&json).unwrap(), reason);
        }
        let who = EntityId::new(2, 0);
        for e in [
            CoreEvent::Revived {
                tick: Tick(9),
                entity: who,
                hit_points: 1,
                cause: ReviveCause::FightOver,
            },
            CoreEvent::PartyDown { tick: Tick(9) },
            CoreEvent::GameEnded {
                tick: Tick(9),
                show_gui: true,
                kind: GameEndKind::Credits,
            },
            CoreEvent::Rested {
                tick: Tick(9),
                members: vec![RestedMember {
                    entity: who,
                    hit_points: 20,
                    force_points: 5,
                }],
            },
        ] {
            let json = serde_json::to_string(&e).unwrap();
            assert_eq!(serde_json::from_str::<CoreEvent>(&json).unwrap(), e);
        }
        let hook = ScriptHook::PlayerDeath;
        let json = serde_json::to_string(&hook).unwrap();
        assert_eq!(serde_json::from_str::<ScriptHook>(&json).unwrap(), hook);
    }

    #[test]
    fn stealth_types_json_round_trip_and_the_flag_is_skipped_while_empty() {
        let body = CoreCommand::SetStealth {
            actor: EntityId::new(0, 0),
            enabled: true,
        };
        let json = serde_json::to_string(&body).unwrap();
        assert_eq!(serde_json::from_str::<CoreCommand>(&json).unwrap(), body);
        assert_eq!(body.class(), Some(CommandClass::Interaction));
        assert!(body.admissible_while_paused());
        for r in [
            RejectReason::CannotStealth(StealthRefusal::InCombat),
            RejectReason::CannotUseSkill(SkillRefusal::StealthBlocked),
        ] {
            let json = serde_json::to_string(&r).unwrap();
            assert_eq!(serde_json::from_str::<RejectReason>(&json).unwrap(), r);
        }
        for e in [
            CoreEvent::StealthChanged {
                tick: Tick(3),
                entity: EntityId::new(0, 0),
                active: false,
                cause: StealthCause::Hit,
            },
            CoreEvent::StealthDetected {
                tick: Tick(60),
                observer: EntityId::new(2, 0),
                target: EntityId::new(0, 0),
                roll: 14,
                bonus: 7,
                dc: 12,
            },
        ] {
            let json = serde_json::to_string(&e).unwrap();
            assert_eq!(serde_json::from_str::<CoreEvent>(&json).unwrap(), e);
        }
        let json = serde_json::to_string(&SkillEffect::Stealth { active: true }).unwrap();
        assert_eq!(
            serde_json::from_str::<SkillEffect>(&json).unwrap(),
            SkillEffect::Stealth { active: true }
        );
        let mut snap = WorldSnapshot {
            protocol_version: PROTOCOL_VERSION,
            tick: Tick(1),
            entities: vec![],
            control: ControlView {
                leader: None,
                party: vec![],
                solo: false,
                context: PlayContext::World,
                locks: vec![],
                camera: CameraOwner::Player,
            },
            dialogue: None,
            presentation: PresentationView::default(),
            passing: Vec::new(),
            stealthed: Vec::new(),
            traps: Vec::new(),
            minigame: None,
            difficulty: Difficulty::Normal,
            party_tactics: PartyTactics::Classic,
            party_stances: Vec::new(),
            party_intents: Vec::new(),
            enemy_tactics: EnemyTactics::Classic,
            companion_items: CompanionItems::default(),
        };
        let json = serde_json::to_string(&snap).unwrap();
        assert!(!json.contains("stealthed"), "{json}");
        snap.stealthed = vec![EntityId::new(0, 0)];
        let json = serde_json::to_string(&snap).unwrap();
        assert!(json.contains("\"stealthed\""), "{json}");
        assert_eq!(serde_json::from_str::<WorldSnapshot>(&json).unwrap(), snap);
    }

    #[test]
    fn v29_trap_types_json_round_trip_and_the_trap_list_is_left_out_while_empty() {
        assert_eq!(PROTOCOL_VERSION, 54);
        let trap = EntityId::new(4, 0);
        for body in [
            CoreCommand::DisarmTrap {
                actor: EntityId::new(0, 0),
                target: trap,
                queue: QueueMode::Replace,
            },
            CoreCommand::RecoverTrap {
                actor: EntityId::new(0, 0),
                target: trap,
                queue: QueueMode::Append,
            },
            CoreCommand::SetTrap {
                actor: EntityId::new(0, 0),
                item: ItemId(3),
                queue: QueueMode::Replace,
            },
            CoreCommand::AttachMine {
                actor: EntityId::new(0, 0),
                item: ItemId(3),
                target: trap,
                queue: QueueMode::Replace,
            },
        ] {
            let json = serde_json::to_string(&body).unwrap();
            assert_eq!(serde_json::from_str::<CoreCommand>(&json).unwrap(), body);
            assert_eq!(body.class(), Some(CommandClass::Interaction));
            assert!(body.admissible_while_paused());
        }
        let r = RejectReason::CannotTrap(TrapRefusal::NotDetected);
        let json = serde_json::to_string(&r).unwrap();
        assert_eq!(serde_json::from_str::<RejectReason>(&json).unwrap(), r);
        for e in [
            CoreEvent::TrapDetected {
                tick: Tick(3),
                trap,
                detector: EntityId::new(0, 0),
                roll: 14,
                bonus: 3,
                dc: 11,
            },
            CoreEvent::TrapTriggered {
                tick: Tick(4),
                trap,
                victim: Some(EntityId::new(0, 0)),
                base_type: 4,
            },
            CoreEvent::SkillUsed {
                tick: Tick(5),
                actor: EntityId::new(0, 0),
                skill: 1,
                target: trap,
                roll: Some(9),
                bonus: 2,
                dc: 12,
                effect: SkillEffect::MineLaid { trap },
            },
        ] {
            let json = serde_json::to_string(&e).unwrap();
            assert_eq!(serde_json::from_str::<CoreEvent>(&json).unwrap(), e);
        }
        let mut snap = WorldSnapshot {
            protocol_version: PROTOCOL_VERSION,
            tick: Tick(1),
            entities: vec![],
            control: ControlView {
                leader: None,
                party: vec![],
                solo: false,
                context: PlayContext::World,
                locks: vec![],
                camera: CameraOwner::Player,
            },
            dialogue: None,
            presentation: PresentationView::default(),
            passing: Vec::new(),
            stealthed: Vec::new(),
            traps: Vec::new(),
            minigame: None,
            difficulty: Difficulty::Normal,
            party_tactics: PartyTactics::Classic,
            party_stances: Vec::new(),
            party_intents: Vec::new(),
            enemy_tactics: EnemyTactics::Classic,
            companion_items: CompanionItems::default(),
        };
        let json = serde_json::to_string(&snap).unwrap();
        assert!(!json.contains("traps"), "{json}");
        snap.traps = vec![TrapView {
            entity: trap,
            base_type: 4,
            disarmable: true,
            laid: false,
        }];
        let json = serde_json::to_string(&snap).unwrap();
        assert!(json.contains("\"traps\""), "{json}");
        assert_eq!(serde_json::from_str::<WorldSnapshot>(&json).unwrap(), snap);
    }

    #[test]
    fn v28_skill_types_json_round_trip() {
        let body = CoreCommand::UseSkill {
            actor: EntityId::new(0, 0),
            skill: 7,
            target: EntityId::new(3, 0),
            item: Some(ItemId(2)),
            queue: QueueMode::Replace,
        };
        let json = serde_json::to_string(&body).unwrap();
        assert_eq!(serde_json::from_str::<CoreCommand>(&json).unwrap(), body);
        assert_eq!(body.class(), Some(CommandClass::Interaction));
        assert!(body.admissible_while_paused());
        let r = RejectReason::CannotUseSkill(SkillRefusal::NeedsItem);
        let json = serde_json::to_string(&r).unwrap();
        assert_eq!(serde_json::from_str::<RejectReason>(&json).unwrap(), r);
        let e = CoreEvent::SkillUsed {
            tick: Tick(3),
            actor: EntityId::new(0, 0),
            skill: 7,
            target: EntityId::new(3, 0),
            roll: None,
            bonus: 4,
            dc: 0,
            effect: SkillEffect::Healed { amount: 18 },
        };
        let json = serde_json::to_string(&e).unwrap();
        assert_eq!(serde_json::from_str::<CoreEvent>(&json).unwrap(), e);
    }

    #[test]
    fn v11_player_action_types_json_round_trip() {
        fn round_trip<T>(value: &T)
        where
            T: Serialize + for<'de> Deserialize<'de> + PartialEq + std::fmt::Debug,
        {
            let json = serde_json::to_string(value).unwrap();
            let back: T = serde_json::from_str(&json).unwrap();
            assert_eq!(&back, value);
        }
        let actor = EntityId::new(0, 0);
        let target = EntityId::new(3, 0);
        for body in [
            CoreCommand::UseItem {
                actor,
                item: ItemId(4),
                target,
                queue: QueueMode::Replace,
            },
            CoreCommand::CastPower {
                actor,
                power: 43,
                target,
                queue: QueueMode::Append,
            },
            CoreCommand::Security {
                actor,
                target,
                queue: QueueMode::Replace,
            },
            CoreCommand::Bash {
                actor,
                target,
                queue: QueueMode::Append,
            },
        ] {
            round_trip(&body);
            assert_eq!(body.class(), Some(CommandClass::Interaction));
        }
        for reason in [
            RejectReason::CannotUse(UseRefusal::NotUsable),
            RejectReason::CannotUse(UseRefusal::UnknownPower),
            RejectReason::CannotCast(CastRefusal::NotKnown),
            RejectReason::CannotCast(CastRefusal::NotEnoughForcePoints { needed: 20, had: 3 }),
            RejectReason::CannotUnlock(LockRefusal::KeyRequired),
            RejectReason::CannotUnlock(LockRefusal::Plot),
        ] {
            round_trip(&reason);
        }
        round_trip(&CoreEvent::ItemUsed {
            tick: Tick(5),
            action: ActionId(2),
            actor,
            item: ItemId(4),
            base_item: 55,
            spell: 12,
            target: Some(target),
            charges_left: 0,
            stack_left: 2,
            consumed: false,
        });
        round_trip(&CoreEvent::UnlockAttempted {
            tick: Tick(6),
            actor,
            target,
            method: UnlockMethod::Security,
            roll: Some(14),
            bonus: 5,
            dc: 18,
            success: true,
        });
        round_trip(&UnlockMethod::Mine { strength: 9 });
        round_trip(&ObjectAction::AttachMine {
            item: ItemId(4),
            opens: true,
        });
        round_trip(&CoreEvent::LockChanged {
            tick: Tick(6),
            entity: target,
            locked: false,
            by: Some(actor),
        });
        round_trip(&CastFailure::ItemGone);
        round_trip(&CastFailure::MissingEquipment);
        round_trip(&CastFailure::ForbiddenEquipment);
        round_trip(&ScriptHook::Unlock);
        round_trip(&ScriptHook::ActivateItem);
        round_trip(&DefaultAction::Security);
        round_trip(&Unavailable::NotLocked);
        round_trip(&InteractEffect::PickFailed);
        round_trip(&AttackEndReason::NoLongerBashable);
        round_trip(&Query::Powers { owner: actor });
        // ADR-0028 amendment 9: `blocked` is left out when empty and defaults to it.
        let open = PowerView {
            spell: 1,
            label: String::new(),
            cost: 0,
            vitality: 0,
            range_mm: None,
            hostile: false,
            affordable: true,
            line: 1,
            tier: 0,
            blocked: None,
            conversation: false,
        };
        let json = serde_json::to_string(&open).unwrap();
        assert!(!json.contains("blocked"));
        // So is `conversation` (ADR-0047 amendment 8).
        assert!(!json.contains("conversation"));
        let old: PowerView = serde_json::from_str(&json).unwrap();
        assert_eq!(old.blocked, None);
        assert!(!old.conversation);
        round_trip(&QueryResult::Powers(vec![PowerView {
            spell: 43,
            label: "x".into(),
            cost: 20,
            vitality: 6,
            range_mm: Some(15_000),
            hostile: true,
            affordable: false,
            line: 43,
            tier: 0,
            blocked: Some(CastRefusal::ForbiddenEquipment),
            conversation: true,
        }]));
    }

    #[test]
    fn v11_party_selection_types_json_round_trip() {
        fn round_trip<T>(value: &T)
        where
            T: Serialize + for<'de> Deserialize<'de> + PartialEq + std::fmt::Debug,
        {
            let json = serde_json::to_string(value).unwrap();
            assert_eq!(&serde_json::from_str::<T>(&json).unwrap(), value, "{json}");
        }
        let id = EntityId::new(7, 0);
        round_trip(&CoreCommand::ChooseParty {
            members: vec![1, 0],
        });
        round_trip(&CoreCommand::ChooseParty { members: vec![] });
        round_trip(&CoreCommand::CancelPartySelection);
        round_trip(&PlayContext::PartySelection);
        round_trip(&ScriptSource::PartySelection);
        round_trip(&SteerStopReason::PartyScreen);
        round_trip(&RejectReason::NoPartySelection);
        for why in [
            PartyChoiceRefusal::UnknownNpc,
            PartyChoiceRefusal::NotSelectable,
            PartyChoiceRefusal::Duplicate,
            PartyChoiceRefusal::TooMany,
            PartyChoiceRefusal::ForcedMissing,
            PartyChoiceRefusal::ForcedCannotCancel,
        ] {
            round_trip(&RejectReason::CannotChooseParty(why));
        }
        round_trip(&CoreEvent::PartySelectionOpened {
            tick: Tick(3),
            exit_script: "exit".into(),
            forced: vec![0, 2],
        });
        for reason in [PartySelectionEnd::Confirmed, PartySelectionEnd::Cancelled] {
            round_trip(&CoreEvent::PartySelectionClosed {
                tick: Tick(4),
                reason,
            });
        }
        round_trip(&CoreEvent::NpcSpawned {
            tick: Tick(5),
            entity: id,
            npc: 0,
            position: Position::new(1, 2, 3),
            facing: Facing(4),
            descriptor: EntityDescriptor {
                id,
                kind: EntityKind::Creature,
                tag: Some("T".into()),
                template: Some("t".into()),
                model: Some("m".into()),
                head: None,
                git_index: None,
                sound_audio: None,
            },
        });
        round_trip(&Query::PartySelection);
        round_trip(&QueryResult::PartySelection(None));
        round_trip(&QueryResult::PartySelection(Some(PartySelectionView {
            exit_script: "exit".into(),
            forced: vec![0],
            max_picks: 2,
            slots: vec![PartySlotView {
                npc: 0,
                template: Some("t".into()),
                selectable: true,
                forced: true,
                chosen: true,
                entity: Some(id),
                stance: PartyStance::Support,
            }],
        })));
        const { assert!(PROTOCOL_VERSION >= 11) };
    }

    #[test]
    fn v11_objects_effects_and_map_round_trip() {
        const { assert!(PROTOCOL_VERSION >= 11) };
        fn round_trip<T>(value: &T)
        where
            T: Serialize + for<'de> Deserialize<'de> + PartialEq + std::fmt::Debug,
        {
            let json = serde_json::to_string(value).unwrap();
            assert_eq!(&serde_json::from_str::<T>(&json).unwrap(), value, "{json}");
        }
        round_trip(&CoreEvent::ObjectCreated {
            tick: Tick(7),
            descriptor: EntityDescriptor {
                id: EntityId::new(9, 0),
                kind: EntityKind::Creature,
                tag: Some("t".into()),
                template: Some("tpl".into()),
                model: Some("m".into()),
                head: None,
                git_index: None,
                sound_audio: None,
            },
            creator: Some(EntityId::new(2, 0)),
        });
        for change in [
            PresentationChange::VisualEffectAtLocation {
                effect: 1019,
                position: Position::new(1, 2, 3),
                permanent: false,
                ticks: 120,
                spell: None,
                creator: None,
            },
            PresentationChange::VisualEffectOnObject {
                effect: 1043,
                entity: EntityId::new(7, 1),
                permanent: true,
                ticks: 0,
                kept: Some(9),
                spell: Some(28),
                creator: Some(EntityId::new(3, 0)),
            },
            PresentationChange::RoomAnimation {
                room: "m01aa_01a".into(),
                animation: 3,
            },
            PresentationChange::MapReveal {
                position: None,
                radius: -1,
            },
            PresentationChange::MapReveal {
                position: Some(Position::new(4, 5, 6)),
                radius: 3,
            },
            PresentationChange::Beam {
                effect: 2038,
                source: EntityId::new(3, 0),
                target: EntityId::new(7, 1),
                body_part: 1,
                miss: false,
                permanent: false,
                ticks: 60,
                kept: Some(11),
                spell: Some(35),
                creator: Some(EntityId::new(3, 0)),
            },
            PresentationChange::FadeOut {
                entity: EntityId::new(7, 1),
                hold_ticks: 30,
            },
        ] {
            round_trip(&CoreEvent::Presentation {
                tick: Tick(3),
                change,
            });
        }
        let map = MapView {
            all: false,
            reveals: vec![MapRevealView {
                position: Position::new(1, 2, 3),
                radius: 5,
            }],
            dropped: 2,
        };
        round_trip(&map);
        // A presentation view written before v11 has no map: it reads as
        // the default.
        let mut json = serde_json::to_value(PresentationView::default()).unwrap();
        json.as_object_mut().unwrap().remove("map");
        let view: PresentationView = serde_json::from_value(json).unwrap();
        assert_eq!(view.map, MapView::default());
    }

    #[test]
    fn v14_audio_types_round_trip_and_read_pre_audio_json() {
        fn round_trip<T>(value: &T)
        where
            T: Serialize + for<'de> Deserialize<'de> + PartialEq + std::fmt::Debug,
        {
            let json = serde_json::to_string(value).unwrap();
            assert_eq!(&serde_json::from_str::<T>(&json).unwrap(), value, "{json}");
        }
        const { assert!(PROTOCOL_VERSION >= 14) };
        let mut old_music = serde_json::to_value(MusicView::default()).unwrap();
        old_music
            .as_object_mut()
            .unwrap()
            .remove("battle_music_active");
        assert_eq!(
            serde_json::from_value::<MusicView>(old_music).unwrap(),
            MusicView::default()
        );
        round_trip(&AreaAudioView {
            music_day: Some(1),
            music_night: Some(2),
            music_battle: Some(3),
            ambient_day: Some(4),
            ambient_night: Some(5),
            music_delay: Some(6),
            ambient_day_volume: Some(70),
            ambient_night_volume: Some(50),
            music_tracks: vec![AudioTrackView {
                id: 1,
                resource: Some("track".into()),
            }],
            ambient_tracks: vec![AudioTrackView {
                id: 4,
                resource: None,
            }],
        });
        round_trip(&SoundObjectAudioView {
            resources: vec!["clip".into()],
            seed: 17,
            volume: 70,
            volume_variation: 5,
            pitch_variation_permille: 125,
            interval_ms: 1_000,
            interval_variation_ms: 250,
            min_distance_mm: 1_000,
            elevation_mm: -100,
            max_distance_mm: 10_000,
            positional: true,
            active: true,
            continuous: false,
            looping: true,
            random: true,
            random_position: true,
            random_range_x_mm: 2_000,
            random_range_y_mm: 3_000,
        });

        let change = PresentationChange::NamedSound {
            name: "clip".into(),
            caller: EntityId::new(2, 1),
        };
        let mut old_change = serde_json::to_value(&change).unwrap();
        old_change["NamedSound"]
            .as_object_mut()
            .unwrap()
            .remove("caller");
        assert_eq!(
            serde_json::from_value::<PresentationChange>(old_change).unwrap(),
            PresentationChange::NamedSound {
                name: "clip".into(),
                caller: EntityId::new(u32::MAX, u32::MAX),
            }
        );

        let node_event = CoreEvent::DialogueNodeEntered {
            tick: Tick(2),
            conversation: ConversationId(3),
            node: DialogueNodeId(4),
            entry: 0,
            speaker: Some(EntityId::new(5, 0)),
            voice_resref: Some("line".into()),
            lip_resrefs: vec!["line_lip".into()],
            listener: Some(EntityId::new(6, 0)),
            text: DialogueText::default(),
            tokens: Vec::new(),
            replies: Vec::new(),
            ticks: 90,
            timing: NodeTiming::VoiceOver,
        };
        let mut old_node_event = serde_json::to_value(&node_event).unwrap();
        old_node_event["DialogueNodeEntered"]
            .as_object_mut()
            .unwrap()
            .remove("voice_resref");
        old_node_event["DialogueNodeEntered"]
            .as_object_mut()
            .unwrap()
            .remove("lip_resrefs");
        let mut expected_node_event = node_event;
        if let CoreEvent::DialogueNodeEntered {
            voice_resref,
            lip_resrefs,
            ..
        } = &mut expected_node_event
        {
            *voice_resref = None;
            *lip_resrefs = Vec::new();
        }
        assert_eq!(
            serde_json::from_value::<CoreEvent>(old_node_event).unwrap(),
            expected_node_event
        );

        let node = CoreEvent::DialogueNodeSkipped {
            tick: Tick(4),
            conversation: ConversationId(1),
            node: DialogueNodeId(2),
        };
        round_trip(&node);
    }

    #[test]
    fn v25_galaxy_map_types_json_round_trip() {
        fn round_trip<T>(value: &T)
        where
            T: Serialize + for<'de> Deserialize<'de> + PartialEq + std::fmt::Debug,
        {
            let json = serde_json::to_string(value).unwrap();
            assert_eq!(&serde_json::from_str::<T>(&json).unwrap(), value, "{json}");
        }
        const { assert!(PROTOCOL_VERSION >= 25) };
        round_trip(&CoreCommand::ChoosePlanet { planet: 3 });
        round_trip(&CoreCommand::CancelGalaxyMap);
        round_trip(&PlayContext::GalaxyMap);
        round_trip(&ScriptSource::GalaxyMap);
        round_trip(&SteerStopReason::GalaxyMap);
        round_trip(&RejectReason::NoGalaxyMap);
        for why in [
            PlanetRefusal::UnknownPlanet,
            PlanetRefusal::NotAvailable,
            PlanetRefusal::NotSelectable,
            PlanetRefusal::AlreadyThere,
        ] {
            round_trip(&RejectReason::CannotChoosePlanet(why));
        }
        round_trip(&CoreEvent::AutoSaveRequested { tick: Tick(3) });
        round_trip(&CoreEvent::GalaxyMapOpened {
            tick: Tick(3),
            selected: 1,
        });
        for reason in [GalaxyMapEnd::Chosen { planet: 3 }, GalaxyMapEnd::Cancelled] {
            round_trip(&CoreEvent::GalaxyMapClosed {
                tick: Tick(4),
                reason,
            });
        }
        round_trip(&Query::GalaxyMap);
        round_trip(&QueryResult::GalaxyMap(None));
        round_trip(&QueryResult::GalaxyMap(Some(GalaxyMapView {
            here: 1,
            selected: 1,
            planets: vec![PlanetView {
                planet: RowText {
                    row: 1,
                    label: "Synth".into(),
                    name_ref: Some(7),
                    name: Some("Synth".into()),
                },
                description_ref: Some(8),
                description: None,
                gui_tag: "lbl_synth".into(),
                available: true,
                selectable: false,
            }],
        })));
    }

    #[test]
    fn v30_pazaak_types_json_round_trip_and_the_commands_are_classless_and_admissible_while_paused()
    {
        fn round_trip<T>(value: &T)
        where
            T: Serialize + for<'de> Deserialize<'de> + PartialEq + std::fmt::Debug,
        {
            let json = serde_json::to_string(value).unwrap();
            assert!(!json.contains('.'), "no float in v30 types: {json}");
            assert_eq!(&serde_json::from_str::<T>(&json).unwrap(), value, "{json}");
        }
        let card = PazaakCard {
            kind: PazaakCardKind::Flip,
            value: 4,
        };
        let commands = [
            CoreCommand::PazaakWager { amount: 40 },
            CoreCommand::PazaakSideDeck { cards: None },
            CoreCommand::PazaakSideDeck {
                cards: Some(vec![card, card]),
            },
            CoreCommand::PazaakPlayCard {
                hand_index: 2,
                minus: true,
                two: false,
            },
            CoreCommand::PazaakEndTurn,
            CoreCommand::PazaakStand,
            CoreCommand::PazaakQuit,
        ];
        for c in &commands {
            round_trip(c);
            assert_eq!(c.class(), None);
            assert!(c.admissible_while_paused());
        }
        round_trip(&PlayContext::Pazaak);
        round_trip(&ScriptSource::Pazaak);
        round_trip(&SteerStopReason::Pazaak);
        round_trip(&RejectReason::NoPazaakMatch);
        round_trip(&RejectReason::CannotPlayPazaak(PazaakRefusal::CardUsed));
        round_trip(&RejectReason::CannotPlayPazaak(PazaakRefusal::SideDeckSize));
        round_trip(&RejectReason::CannotPlayPazaak(PazaakRefusal::CardNotHeld));
        let side = PazaakSide::Opponent;
        for e in [
            CoreEvent::PazaakOpened {
                tick: Tick(1),
                opponent_deck: 2,
                max_wager: 50,
                tutorial: true,
            },
            CoreEvent::PazaakStarted {
                tick: Tick(2),
                wager: 10,
            },
            CoreEvent::PazaakSetStarted {
                tick: Tick(3),
                set: 1,
                first: side,
            },
            CoreEvent::PazaakCardDealt {
                tick: Tick(4),
                side,
                value: 7,
                total: 7,
            },
            CoreEvent::PazaakCardPlayed {
                tick: Tick(5),
                side,
                card,
                value: -4,
                total: 3,
            },
            CoreEvent::PazaakTurnEnded {
                tick: Tick(6),
                side,
                total: 3,
            },
            CoreEvent::PazaakStood {
                tick: Tick(7),
                side,
                total: 18,
            },
            CoreEvent::PazaakSetEnded {
                tick: Tick(8),
                outcome: PazaakSetOutcome::Tie,
                reason: PazaakSetReason::Equal,
                player_sets: 1,
                opponent_sets: 0,
            },
            CoreEvent::PazaakClosed {
                tick: Tick(9),
                end: PazaakMatchEnd::Won,
                wager: 10,
                credits: 110,
            },
        ] {
            round_trip(&e);
        }
        round_trip(&Query::Pazaak);
        round_trip(&QueryResult::Pazaak(None));
        let table = PazaakTableView {
            cards: vec![PazaakTableCard {
                value: -4,
                from_hand: Some(card),
            }],
            total: -4,
            standing: false,
            sets_won: 0,
        };
        round_trip(&QueryResult::Pazaak(Some(PazaakView {
            stage: PazaakStage::PlayerTurn,
            set: 1,
            opponent_deck: 1,
            opponent: None,
            tutorial: false,
            max_wager: 20,
            max_bet: 20,
            wager: 5,
            credits: 100,
            player: table.clone(),
            opponent_table: table,
            hand: vec![PazaakHandCard { card, used: true }],
            opponent_hand_left: 4,
            card_played_this_turn: false,
            last_set: Some(PazaakSetOutcome::Player),
            can_play_card: true,
            can_end_turn: true,
            can_stand: true,
            card_warning_below: None,
        })));
    }

    #[test]
    fn the_second_games_pazaak_cards_round_trip_and_an_older_play_command_still_reads() {
        for kind in [
            PazaakCardKind::Tiebreaker,
            PazaakCardKind::Double,
            PazaakCardKind::FlipTwoFour,
            PazaakCardKind::FlipThreeSix,
            PazaakCardKind::Variable,
        ] {
            let card = PazaakCard { kind, value: 1 };
            let json = serde_json::to_string(&card).unwrap();
            assert_eq!(serde_json::from_str::<PazaakCard>(&json).unwrap(), card);
        }
        for reason in [PazaakSetReason::NineCards, PazaakSetReason::Tiebreaker] {
            let json = serde_json::to_string(&reason).unwrap();
            assert_eq!(
                serde_json::from_str::<PazaakSetReason>(&json).unwrap(),
                reason
            );
        }
        let play = |two| CoreCommand::PazaakPlayCard {
            hand_index: 1,
            minus: true,
            two,
        };
        let plain = serde_json::to_string(&play(false)).unwrap();
        assert!(!plain.contains("two"), "left out while unset: {plain}");
        for c in [play(false), play(true)] {
            let json = serde_json::to_string(&c).unwrap();
            assert_eq!(serde_json::from_str::<CoreCommand>(&json).unwrap(), c);
        }
    }

    #[test]
    fn the_galaxy_map_commands_have_no_class_and_are_admissible_while_paused() {
        for c in [
            CoreCommand::ChoosePlanet { planet: 3 },
            CoreCommand::CancelGalaxyMap,
        ] {
            assert_eq!(c.class(), None);
            assert!(c.admissible_while_paused());
        }
    }

    #[test]
    fn the_screen_commands_have_no_class_and_are_admissible_while_paused() {
        for c in [
            CoreCommand::ChooseParty { members: vec![0] },
            CoreCommand::CancelPartySelection,
        ] {
            assert_eq!(c.class(), None);
            assert!(c.admissible_while_paused());
        }
    }

    #[test]
    fn v13_entity_presentation_states_json_round_trip() {
        const { assert!(PROTOCOL_VERSION >= 13) };
        let entity = EntityView {
            id: EntityId::new(1, 0),
            kind: EntityKind::Door,
            position: Position::new(100, 200, 300),
            facing: Facing(1024),
            target: None,
            gait: None,
            dead: false,
            open: Some(true),
            in_combat: false,
            right_weapon_model: Some("w_blstrpstl_001".into()),
            left_weapon_model: None,
            combat_wield: 5,
        };
        let json = serde_json::to_string(&entity).unwrap();
        assert_eq!(serde_json::from_str::<EntityView>(&json).unwrap(), entity);
    }

    #[test]
    fn v15_actor_staging_and_active_camera_json_round_trip() {
        const { assert!(PROTOCOL_VERSION >= 15) };
        let staging = DialogueStagingView {
            conversation: ConversationId(42),
            actors: vec![StagedActorView {
                entity: EntityId::new(1, 0),
                stunt_model: "c_stunt01".into(),
                clip: Some("cut001w".into()),
                generation: 1,
                start_tick: Tick(100),
                elapsed_playback_ticks: 30,
                duration_ticks: 90,
                looping: false,
                paused: false,
            }],
        };
        assert!(staging.is_staged(EntityId::new(1, 0)));
        assert!(!staging.is_staged(EntityId::new(2, 0)));
        let json = serde_json::to_string(&staging).unwrap();
        assert_eq!(
            serde_json::from_str::<DialogueStagingView>(&json).unwrap(),
            staging
        );

        let active_camera = ActiveCameraView {
            conversation: ConversationId(42),
            node: DialogueNodeId(5),
            shot: CameraShot {
                angle: 6,
                camera_id: Some(1),
                static_camera: Some(EntityId::new(2, 0)),
                animation: None,
                model: None,
                field_of_view_millideg: Some(55000),
                video_effect: None,
                camera_height_offset_mm: None,
                target_height_offset_mm: None,
                cycled_angle: None,
                old_hit_check: false,
                speaker_pullback_mm: None,
                listener_pullback_mm: None,
                reply_wait: false,
            },
            start_tick: Tick(100),
            elapsed_playback_ticks: 30,
            paused: false,
        };
        let cam_json = serde_json::to_string(&active_camera).unwrap();
        assert_eq!(
            serde_json::from_str::<ActiveCameraView>(&cam_json).unwrap(),
            active_camera
        );
    }

    /// The height offsets ride on the shot, are left out when unset, and an older
    /// shot without them still reads.
    #[test]
    fn a_camera_shot_carries_height_offsets_and_reads_without_them() {
        let mut shot = CameraShot {
            angle: 2,
            camera_id: None,
            static_camera: None,
            animation: None,
            model: None,
            field_of_view_millideg: None,
            video_effect: None,
            camera_height_offset_mm: None,
            target_height_offset_mm: None,
            cycled_angle: None,
            old_hit_check: false,
            speaker_pullback_mm: None,
            listener_pullback_mm: None,
            reply_wait: false,
        };
        let plain = serde_json::to_string(&shot).unwrap();
        assert!(!plain.contains("height_offset"), "{plain}");
        assert_eq!(serde_json::from_str::<CameraShot>(&plain).unwrap(), shot);
        shot.camera_height_offset_mm = Some(800);
        shot.target_height_offset_mm = Some(-150);
        let json = serde_json::to_string(&shot).unwrap();
        assert_eq!(serde_json::from_str::<CameraShot>(&json).unwrap(), shot);
    }

    /// An attack's `shot_hands` was added within v39; an
    /// empty list is left out of the wire form and an older event without it
    /// reads as empty.
    #[test]
    fn an_attack_carries_shot_hands_and_reads_without_them() {
        let mut event = CoreEvent::CutsceneAttack {
            tick: Tick(4),
            attacker: EntityId::new(1, 0),
            target: EntityId::new(5, 0),
            animation: 100,
            result: 1,
            damage: 6,
            hit_tick: Tick(94),
            shots: vec![Tick(10), Tick(34)],
            roll_shot: Some(1),
            shot_hands: Vec::new(),
        };
        let plain = serde_json::to_string(&event).unwrap();
        assert!(!plain.contains("shot_hands"), "{plain}");
        assert_eq!(serde_json::from_str::<CoreEvent>(&plain).unwrap(), event);
        if let CoreEvent::CutsceneAttack { shot_hands, .. } = &mut event {
            *shot_hands = vec![false, true];
        }
        let json = serde_json::to_string(&event).unwrap();
        assert!(json.contains("\"shot_hands\":[false,true]"), "{json}");
        assert_eq!(serde_json::from_str::<CoreEvent>(&json).unwrap(), event);
    }

    #[test]
    fn v16_lip_sync_types_json_round_trip() {
        const { assert!(PROTOCOL_VERSION >= 16) };
        let view = DialogueView {
            conversation: ConversationId(1),
            kind: DialogueKind::Cinematic,
            owner: ScriptObject::Area,
            speaker: None,
            listener: None,
            node: DialogueNodeId(2),
            entry: 0,
            text: DialogueText::default(),
            voice_resref: Some("v_talk".into()),
            lip_resrefs: vec!["s_talk".into(), "v_talk".into()],
            replies: Vec::new(),
            phase: DialoguePhase::Speaking { ticks_left: 30 },
            paused: false,
            skippable: true,
            staging: None,
            active_camera: None,
            hides_held_items: false,
            hides_head_gear: false,
        };
        let json = serde_json::to_string(&view).unwrap();
        let back: DialogueView = serde_json::from_str(&json).unwrap();
        assert_eq!(back, view);

        // Deserializing without lip_resrefs yields empty Vec.
        let mut val: serde_json::Value = serde_json::to_value(&view).unwrap();
        val.as_object_mut().unwrap().remove("lip_resrefs");
        let back_default: DialogueView = serde_json::from_value(val).unwrap();
        assert!(back_default.lip_resrefs.is_empty());
    }

    #[test]
    fn v22_dialogue_hiding_options_json_round_trip_and_default_off() {
        const { assert!(PROTOCOL_VERSION >= 22) };
        let view = DialogueView {
            conversation: ConversationId(1),
            kind: DialogueKind::Cinematic,
            owner: ScriptObject::Area,
            speaker: None,
            listener: None,
            node: DialogueNodeId(2),
            entry: 0,
            text: DialogueText::default(),
            voice_resref: None,
            lip_resrefs: Vec::new(),
            replies: Vec::new(),
            phase: DialoguePhase::Speaking { ticks_left: 30 },
            paused: false,
            skippable: true,
            staging: None,
            active_camera: None,
            hides_held_items: true,
            hides_head_gear: false,
        };
        let json = serde_json::to_string(&view).unwrap();
        let back: DialogueView = serde_json::from_str(&json).unwrap();
        assert_eq!(back, view);

        // A view written before v22 has neither field and reads as both off.
        let mut val: serde_json::Value = serde_json::to_value(&view).unwrap();
        let obj = val.as_object_mut().unwrap();
        assert!(obj.remove("hides_held_items").is_some());
        assert!(obj.remove("hides_head_gear").is_some());
        let old: DialogueView = serde_json::from_value(val).unwrap();
        assert!(!old.hides_held_items && !old.hides_head_gear);
    }

    #[test]
    fn v18_playtest_queries_json_round_trip() {
        const { assert!(PROTOCOL_VERSION >= 18) };
        let char_status = CharacterStatusView {
            actor: EntityId::new(0, 0),
            alive: true,
            current_hp: 25,
            max_hp: 30,
            pending_level: Some(2),
            skills: [(0, 4), (1, 2)].into_iter().collect(),
            current_action: Some(CurrentActionView {
                action_id: ActionId(1),
                kind: ActionKind::Attack,
                phase: ActionPhase::Committed,
                target: Some(ActionTargetView::Entity(EntityId::new(5, 1))),
            }),
        };
        let journal_entry = JournalEntryView {
            tag: "k_dan_murder".into(),
            state: 10,
        };
        let item_options = ItemOptionsView {
            item: ItemId(1),
            activation_power: Some(64),
            raw_talent_category: Some(0x1408),
            use_category: ItemUseCategory::HealingItem,
            legal_target_kinds: LegalTargetKinds {
                self_target: true,
                creature: true,
                placeable: false,
                door: false,
                item: false,
            },
            charges: None,
            stack_size: 5,
            equipment: vec![EquipmentSlotOption {
                slot: 1,
                legal: true,
                comparison: Some(2),
            }],
        };
        let dialogue_id = DialogueIdentityView {
            resref: "end_trask".into(),
            entry: 3,
            conversation_id: ConversationId(7),
        };

        let queries = vec![
            Query::CharacterStatus {
                actor: EntityId::new(0, 0),
            },
            Query::Journal,
            Query::DefaultLevelUpChoices {
                actor: EntityId::new(0, 0),
            },
            Query::ItemOptions {
                actor: EntityId::new(0, 0),
                item: ItemId(1),
            },
            Query::DialogueIdentity,
        ];

        let results = vec![
            QueryResult::CharacterStatus(Some(char_status.clone())),
            QueryResult::Journal(vec![journal_entry.clone()]),
            QueryResult::DefaultLevelUpChoices(Ok(LevelUpChoices {
                class: Some(2),
                skills: vec![(0, 1)],
                feats: vec![5],
                powers: vec![],
                fill_automatic: false,
                abilities: vec![],
            })),
            QueryResult::ItemOptions(Some(item_options.clone())),
            QueryResult::DialogueIdentity(Some(dialogue_id.clone())),
        ];

        for q in &queries {
            let s = serde_json::to_string(q).unwrap();
            let back: Query = serde_json::from_str(&s).unwrap();
            assert_eq!(&back, q);
        }

        for r in &results {
            let s = serde_json::to_string(r).unwrap();
            let back: QueryResult = serde_json::from_str(&s).unwrap();
            assert_eq!(&back, r);
        }
    }

    #[test]
    fn v21_player_screen_queries_json_round_trip() {
        const { assert!(PROTOCOL_VERSION >= 21) };
        let actor = EntityId::new(0, 0);
        let row = |n: i32| RowText {
            row: n,
            label: format!("row{n}"),
            name_ref: Some(100 + u32::try_from(n).unwrap()),
            name: Some(format!("Name {n}")),
        };
        let options = LevelUpOptionsView {
            actor,
            level: 3,
            new_level: 4,
            ability_points: 1,
            abilities: [12, 16, 12, 14, 12, 10],
            classes: vec![LevelUpClassView {
                class: row(0),
                held_levels: 3,
                class_level: 4,
                hit_points: 7,
                force_points: 0,
                attack_bonus: 1,
                saves: [1, 0, 0],
                skill_points: 5,
                skills: vec![LevelUpSkillView {
                    skill: row(1),
                    class_skill: true,
                    ranks: 2,
                    cost: 1,
                    max_rank: 7,
                }],
                granted_feats: vec![row(2)],
                feat_picks: [1, 0],
                feats: vec![LevelUpFeatView {
                    feat: row(3),
                    regular: true,
                    bonus: false,
                    needs: None,
                }],
                power_picks: 0,
                powers: vec![],
            }],
        };
        let sheet = CharacterSheetView {
            actor,
            name_refs: [Some(5), None],
            name: Some("Name".into()),
            classes: vec![SheetClassView {
                class: row(0),
                level: 3,
            }],
            level: 3,
            experience: 3000,
            next_level_experience: Some(6000),
            pending_level: None,
            abilities: [SheetAbilityView {
                base: 12,
                effective: 14,
                modifier: 2,
            }; 6],
            hit_points: 20,
            max_hit_points: 24,
            force_points: 0,
            max_force_points: 0,
            defence: 13,
            base_attack_bonus: 3,
            melee_attack_bonus: 5,
            ranged_attack_bonus: 6,
            saves: [3, 5, 3],
            skills: vec![SheetSkillView {
                skill: row(1),
                ranks: 2,
                value: 4,
            }],
            feats: vec![row(2)],
            powers: vec![SheetPowerView {
                spell: row(4),
                cost: 8,
            }],
            alignment: 50,
            mastery: Some(AlignmentMastery::DarkConsular),
            forms: None,
        };
        let journal = JournalTextView {
            tag: "quest_tag".into(),
            state: 20,
            priority: Some(3),
            name_ref: Some(7),
            name: Some("Quest".into()),
            text_ref: Some(8),
            text: Some("Text".into()),
            ends_quest: true,
        };
        for q in [
            Query::LevelUpOptions { actor },
            Query::CharacterSheet { actor },
            Query::JournalText,
        ] {
            let s = serde_json::to_string(&q).unwrap();
            assert_eq!(serde_json::from_str::<Query>(&s).unwrap(), q);
        }
        for r in [
            QueryResult::LevelUpOptions(Ok(options)),
            QueryResult::LevelUpOptions(Err(LevelUpRefusal::NoPendingLevel)),
            QueryResult::CharacterSheet(Some(sheet)),
            QueryResult::CharacterSheet(None),
            QueryResult::JournalText(vec![journal, JournalTextView::default()]),
        ] {
            let s = serde_json::to_string(&r).unwrap();
            assert!(!s.contains('.'), "no float in v21 types: {s}");
            assert_eq!(serde_json::from_str::<QueryResult>(&s).unwrap(), r);
        }
    }

    #[test]
    fn v21_level_up_additions_leave_old_encodings_alone() {
        const { assert!(PROTOCOL_VERSION >= 21) };
        // A command file written before v21 parses, and a value without
        // ability picks encodes without the field.
        let old = r#"{"class":3,"skills":[[0,2]],"feats":[7],"powers":[],"fill_automatic":true}"#;
        let parsed: LevelUpChoices = serde_json::from_str(old).unwrap();
        assert!(parsed.abilities.is_empty());
        assert_eq!(serde_json::to_string(&parsed).unwrap(), old);
        let with = LevelUpChoices {
            abilities: vec![(1, 1)],
            ..parsed
        };
        assert!(
            serde_json::to_string(&with)
                .unwrap()
                .ends_with(r#""abilities":[[1,1]]}"#)
        );
        // An event without abilities encodes without the field and an old
        // event body (no field) parses.
        let event = CoreEvent::LevelGained {
            tick: Tick(1),
            creature: EntityId::new(0, 0),
            class: 0,
            class_level: 1,
            level: 1,
            hit_points: 1,
            max_hit_points: 1,
            force_points: 0,
            attack_bonus: 0,
            saves: [0; 3],
            skill_points: 0,
            skills: vec![],
            feat_picks: [0; 2],
            feats: vec![],
            power_picks: 0,
            powers: vec![],
            automatic: true,
            abilities: vec![],
        };
        let json = serde_json::to_string(&event).unwrap();
        assert!(!json.contains("abilities"), "{json}");
        assert_eq!(serde_json::from_str::<CoreEvent>(&json).unwrap(), event);
    }

    #[test]
    fn v17_combat_animation_reaction_types_json_round_trip() {
        const { assert!(PROTOCOL_VERSION >= 17) };
        let visual = CoreEvent::CombatRoundVisual {
            tick: Tick(100),
            action: ActionId(5),
            attacker: EntityId::new(1, 0),
            target: EntityId::new(2, 0),
            round: 1,
            attacker_wield: 2,
            defender_wield: 1,
            attack_clip: "c2a1".into(),
            attack_ticks: 60,
            hit_tick: Tick(125),
            reaction: Some(CombatReactionVisual {
                clip: "c1d1".into(),
                start_tick: Tick(100),
                ticks: 60,
                kind: ReactionKind::Damage,
            }),
            skipped_reaction_reason: None,
            paired: true,
        };
        let json = serde_json::to_string(&visual).unwrap();
        let back: CoreEvent = serde_json::from_str(&json).unwrap();
        assert_eq!(back, visual);

        let skipped = CoreEvent::CombatRoundVisual {
            tick: Tick(100),
            action: ActionId(6),
            attacker: EntityId::new(3, 0),
            target: EntityId::new(2, 0),
            round: 1,
            attacker_wield: 7,
            defender_wield: 1,
            attack_clip: "b7a1".into(),
            attack_ticks: 60,
            hit_tick: Tick(120),
            reaction: None,
            skipped_reaction_reason: Some(ReactionSkippedReason::BusyReactionActive),
            paired: false,
        };
        let json = serde_json::to_string(&skipped).unwrap();
        let back: CoreEvent = serde_json::from_str(&json).unwrap();
        assert_eq!(back, skipped);
    }

    #[test]
    fn v19_store_types_json_round_trip() {
        fn round_trip<T>(value: &T)
        where
            T: Serialize + for<'de> Deserialize<'de> + PartialEq + std::fmt::Debug,
        {
            let json = serde_json::to_string(value).unwrap();
            assert!(!json.contains('.'), "no float in v19 types: {json}");
            assert_eq!(&serde_json::from_str::<T>(&json).unwrap(), value, "{json}");
        }
        const { assert!(PROTOCOL_VERSION >= 19) };
        let actor = EntityId::new(0, 0);
        let store = EntityId::new(7, 0);
        let view = |n: u32| ItemView {
            item: ItemId(n),
            base_item: 5,
            stack: 1,
            tag: String::new(),
            equip_slots: 0,
            usable: false,
            text: ItemText::default(),
        };
        for body in [
            CoreCommand::Buy {
                actor,
                store,
                item: ItemId(4),
                count: 2,
            },
            CoreCommand::Sell {
                actor,
                store,
                item: ItemId(4),
                count: 1,
            },
            CoreCommand::CloseStore { actor },
        ] {
            round_trip(&body);
            assert_eq!(body.class(), Some(CommandClass::Interaction));
            assert!(body.admissible_while_paused(), "{body:?}");
        }
        for reason in [
            TradeRefusal::NoStoreOpen,
            TradeRefusal::WrongStore,
            TradeRefusal::BadCount,
            TradeRefusal::NoSuchItem,
            TradeRefusal::StoreDoesNotSell,
            TradeRefusal::StoreDoesNotBuy,
            TradeRefusal::NotEnoughStock,
            TradeRefusal::NotEnoughCredits,
            TradeRefusal::PlotItem,
            TradeRefusal::NotPossessed,
            TradeRefusal::NotInPack,
        ] {
            round_trip(&RejectReason::CannotTrade(reason));
        }
        let stock = vec![StockView {
            item: view(1),
            infinite: true,
            price: 120,
        }];
        round_trip(&CoreEvent::StoreOpened {
            tick: Tick(3),
            store,
            customer: actor,
            credits: 500,
            buys: true,
            sells: false,
            stock: stock.clone(),
        });
        round_trip(&CoreEvent::StoreClosed {
            tick: Tick(4),
            store,
        });
        round_trip(&CoreEvent::ItemBought {
            tick: Tick(5),
            store,
            buyer: actor,
            item: ItemId(9),
            base_item: 5,
            units: 2,
            price: 240,
            credits: 260,
        });
        round_trip(&CoreEvent::ItemSold {
            tick: Tick(6),
            store,
            seller: actor,
            item: ItemId(9),
            base_item: 5,
            units: 1,
            price: 30,
            credits: 290,
        });
        round_trip(&CoreEvent::CreditsChanged {
            tick: Tick(7),
            credits: 10,
            delta: -280,
        });
        round_trip(&CoreEvent::ItemNoticeHidden {
            tick: Tick(7),
            item: ItemId(3),
            units: 2,
            gained: true,
        });
        round_trip(&CoreEvent::ItemsChanged {
            tick: Tick(7),
            holders: vec![
                EntityId {
                    index: 1,
                    generation: 0,
                },
                EntityId {
                    index: 4,
                    generation: 2,
                },
            ],
        });
        let store_view = StoreView {
            store,
            open: true,
            buys: true,
            sells: true,
            credits: 500,
            stock,
            pack: vec![
                PackOffer {
                    item: ItemId(2),
                    price: 30,
                    refusal: None,
                },
                PackOffer {
                    item: ItemId(3),
                    price: 0,
                    refusal: Some(TradeRefusal::PlotItem),
                },
            ],
        };
        round_trip(&vec![Query::Store { store }, Query::Credits]);
        round_trip(&vec![
            QueryResult::Store(Some(store_view)),
            QueryResult::Store(None),
            QueryResult::Credits(7),
        ]);
    }

    #[test]
    fn v20_item_text_round_trips_and_an_event_form_has_no_resolved_strings() {
        const { assert!(PROTOCOL_VERSION >= 20) };
        let resolved = ItemText {
            identified: true,
            name_ref: Some(1234),
            description_ref: Some(5678),
            name: Some("syn name".into()),
            description: Some("syn description".into()),
        };
        let json = serde_json::to_string(&resolved).unwrap();
        assert_eq!(serde_json::from_str::<ItemText>(&json).unwrap(), resolved);
        // The event form keeps the state and drops the strings, and its JSON
        // has no field for them.
        let event_form = resolved.without_resolved();
        assert_eq!(
            (
                event_form.identified,
                event_form.name_ref,
                event_form.description_ref
            ),
            (true, Some(1234), Some(5678))
        );
        assert_eq!((&event_form.name, &event_form.description), (&None, &None));
        let json = serde_json::to_string(&event_form).unwrap();
        assert!(!json.contains("\"name\"") && !json.contains("\"description\""));
        // An item view written before v20 (no `text`) reads with the default.
        let old = r#"{"item":1,"base_item":3,"stack":2,"tag":"t","equip_slots":0}"#;
        let view: ItemView = serde_json::from_str(old).unwrap();
        assert_eq!(view.text, ItemText::default());
        assert!(!view.usable);
    }
}

#[cfg(test)]
mod v29_throw_tests {
    use super::*;

    #[test]
    fn use_item_at_round_trips_and_is_a_paused_interaction_command() {
        let body = CoreCommand::UseItemAt {
            actor: EntityId::new(0, 0),
            item: ItemId(4),
            point: Position::new(2_000, -500, 0),
            queue: QueueMode::Replace,
        };
        let json = serde_json::to_string(&body).unwrap();
        let back: CoreCommand = serde_json::from_str(&json).unwrap();
        assert_eq!(back, body);
        assert_eq!(body.class(), Some(CommandClass::Interaction));
        assert!(body.admissible_while_paused());
        let refusal = RejectReason::CannotUse(UseRefusal::NotOnFloor);
        let json = serde_json::to_string(&refusal).unwrap();
        assert_eq!(
            serde_json::from_str::<RejectReason>(&json).unwrap(),
            refusal
        );
    }
}

#[cfg(test)]
mod workbench_tests {
    //! (v30) The workbench additions round-trip (ADR-0030 amendment 5).
    use super::*;

    fn rt<T>(v: &T)
    where
        T: Serialize + for<'de> Deserialize<'de> + PartialEq + std::fmt::Debug,
    {
        let json = serde_json::to_string(v).unwrap();
        assert_eq!(&serde_json::from_str::<T>(&json).unwrap(), v);
    }

    #[test]
    fn the_upgrade_screen_commands_events_and_queries_round_trip() {
        const { assert!(PROTOCOL_VERSION >= 30) };
        let actor = EntityId::new(1, 0);
        for c in [
            CoreCommand::InstallUpgrade {
                actor,
                host: ItemId(3),
                slot: 1,
                upgrade: ItemId(9),
            },
            CoreCommand::RemoveUpgrade {
                actor,
                host: ItemId(3),
                slot: 0,
            },
            CoreCommand::CloseUpgradeScreen { actor },
        ] {
            rt(&c);
            assert_eq!(c.class(), None);
            assert!(c.admissible_while_paused());
        }
        rt(&PlayContext::UpgradeScreen);
        rt(&RejectReason::NoUpgradeScreen);
        for r in [
            UpgradeRefusal::NoSuchItem,
            UpgradeRefusal::NotPossessed,
            UpgradeRefusal::NoSlots,
            UpgradeRefusal::NoSuchSlot,
            UpgradeRefusal::NotAnUpgrade,
            UpgradeRefusal::WrongType,
            UpgradeRefusal::SlotFilled,
            UpgradeRefusal::SlotEmpty,
            UpgradeRefusal::AlreadyInstalled,
            UpgradeRefusal::CannotEmpty,
        ] {
            rt(&RejectReason::CannotUpgrade(r));
        }
        rt(&CoreEvent::UpgradeScreenOpened {
            tick: Tick(4),
            selected: Some(ItemId(2)),
            station: CraftStation::Workbench,
            creation_disabled: false,
            upgrade_disabled: false,
        });
        rt(&CoreEvent::UpgradeScreenClosed { tick: Tick(5) });
        rt(&CoreEvent::UpgradeInstalled {
            tick: Tick(6),
            actor,
            host: ItemId(3),
            slot: 0,
            upgrade_type: 4,
            row: 16,
            base_item: 64,
        });
        rt(&CoreEvent::UpgradeRemoved {
            tick: Tick(7),
            actor,
            host: ItemId(3),
            slot: 0,
            upgrade_type: 4,
            row: 16,
            item: ItemId(11),
        });
        rt(&Query::UpgradeScreen);
        rt(&Query::UpgradeItem { item: ItemId(3) });
        rt(&QueryResult::UpgradeScreen(None));
        rt(&QueryResult::UpgradeItem(None));
        let view = ItemView {
            item: ItemId(9),
            base_item: 64,
            stack: 1,
            tag: String::new(),
            equip_slots: 0,
            usable: false,
            text: ItemText::default(),
        };
        rt(&QueryResult::UpgradeItem(Some(UpgradeItemView {
            item: view.clone(),
            equipped_by: Some(actor),
            slots: vec![UpgradeSlotView {
                slot: 0,
                upgrade_type: 4,
                installed: Some(InstalledUpgradeView {
                    row: 16,
                    base_item: 64,
                    tag: String::new(),
                    text: ItemText::default(),
                }),
                fits: vec![UpgradeCandidateView {
                    item: view.clone(),
                    row: 17,
                    activates: true,
                }],
                kind: UpgradeSlotKind::Colour,
            }],
            gates: vec![UpgradeGateView {
                row: 16,
                active: true,
                property: 12,
                subtype: 0,
                cost_table: 2,
                cost_value: 1,
                text: Some("Property A: Subtype B, Value C".into()),
            }],
        })));
        rt(&QueryResult::UpgradeScreen(Some(UpgradeScreenView {
            selected: Some(ItemId(3)),
            hosts: vec![UpgradeHostView {
                item: view,
                equipped_by: None,
                slot_count: 2,
                filled: 1,
            }],
            station: CraftStation::Workbench,
            creation_disabled: false,
            upgrade_disabled: false,
        })));
    }

    #[test]
    fn the_crafting_commands_events_and_queries_round_trip() {
        const { assert!(PROTOCOL_VERSION >= 44) };
        let actor = EntityId::new(1, 0);
        for c in [
            CoreCommand::CraftItem { actor, recipe: 7 },
            CoreCommand::BreakDownItem {
                actor,
                item: ItemId(4),
            },
        ] {
            rt(&c);
            assert_eq!(c.class(), None);
            assert!(c.admissible_while_paused());
        }
        for r in [
            CraftRefusal::NoCrafting,
            CraftRefusal::CreationDisabled,
            CraftRefusal::NoSuchRecipe,
            CraftRefusal::WrongStation,
            CraftRefusal::SkillTooLow,
            CraftRefusal::NotEnoughPieces,
            CraftRefusal::TemplateUnavailable,
            CraftRefusal::NoSuchItem,
            CraftRefusal::NotPossessed,
            CraftRefusal::WrongItemStation,
            CraftRefusal::PlotItem,
            CraftRefusal::IsPiece,
            CraftRefusal::HasUpgrades,
            CraftRefusal::NothingToGain,
        ] {
            rt(&RejectReason::CannotCraft(r));
        }
        rt(&RejectReason::CannotUpgrade(
            UpgradeRefusal::UpgradesDisabled,
        ));
        // The opening event of protocol 43 reads as the workbench with
        // everything on, and the workbench writes the same text as before.
        let old = r#"{"UpgradeScreenOpened":{"tick":4,"selected":null}}"#;
        let opened = CoreEvent::UpgradeScreenOpened {
            tick: Tick(4),
            selected: None,
            station: CraftStation::Workbench,
            creation_disabled: false,
            upgrade_disabled: false,
        };
        assert_eq!(serde_json::from_str::<CoreEvent>(old).unwrap(), opened);
        assert_eq!(serde_json::to_string(&opened).unwrap(), old);
        rt(&CoreEvent::UpgradeScreenOpened {
            tick: Tick(4),
            selected: None,
            station: CraftStation::LabStation,
            creation_disabled: true,
            upgrade_disabled: true,
        });
        rt(&CoreEvent::ItemCrafted {
            tick: Tick(5),
            actor,
            station: CraftStation::Workbench,
            recipe: 7,
            item: ItemId(12),
            piece: CraftPiece::Components,
            spent: 30,
        });
        rt(&CoreEvent::ItemBrokenDown {
            tick: Tick(6),
            actor,
            station: CraftStation::LabStation,
            item: ItemId(4),
            base_item: 64,
            piece: CraftPiece::Chemicals,
            gained: 3,
        });
        rt(&CoreEvent::CraftPiecesChanged {
            tick: Tick(7),
            piece: CraftPiece::Chemicals,
            pieces: 15,
            delta: -5,
        });
        rt(&CoreCommand::InstallUpgradeUnequipping {
            actor,
            host: ItemId(3),
            slot: 1,
            upgrade: ItemId(9),
        });
        for r in [UpgradeRefusal::LevelTooHigh, UpgradeRefusal::WouldUnequip] {
            rt(&RejectReason::CannotUpgrade(r));
        }
        assert_eq!(CraftStation::Workbench.piece(), CraftPiece::Components);
        assert_eq!(CraftStation::LabStation.piece(), CraftPiece::Chemicals);
        rt(&Query::CraftScreen);
        rt(&QueryResult::CraftScreen(None));
        let view = ItemView {
            item: ItemId(4),
            base_item: 64,
            stack: 2,
            tag: String::new(),
            equip_slots: 0,
            usable: false,
            text: ItemText::default(),
        };
        rt(&QueryResult::CraftScreen(Some(CraftScreenView {
            station: CraftStation::LabStation,
            piece: CraftPiece::Chemicals,
            pieces: 40,
            confirm_cost_above: 100,
            confirm_yield_above: 100,
            crafter: Some(actor),
            creation_disabled: false,
            recipes: vec![CraftRecipeView {
                recipe: 7,
                template: "syn_stim".into(),
                base_item: 64,
                text: ItemText::default(),
                group: 3,
                skill: 7,
                rank: 4,
                cost: 2,
                skill_met: true,
                affordable: true,
                template_known: true,
                needs_confirm: false,
                upgrade_type: Some(3),
            }],
            breakdown: vec![CraftBreakdownView {
                item: view,
                gives: 1,
                needs_confirm: true,
            }],
        })));
    }

    #[test]
    fn v46_screen_types_json_round_trip() {
        fn rt<T>(value: &T) -> String
        where
            T: Serialize + for<'de> Deserialize<'de> + PartialEq + std::fmt::Debug,
        {
            let json = serde_json::to_string(value).unwrap();
            assert!(!json.contains('.'), "no float in v46 types: {json}");
            assert_eq!(&serde_json::from_str::<T>(&json).unwrap(), value, "{json}");
            json
        }
        assert_eq!(PROTOCOL_VERSION, 54);
        let creature = EntityId::new(2, 0);
        rt(&CoreEvent::InfluenceChanged {
            tick: Tick(3),
            npc: 4,
            creature: Some(creature),
            influence: 60,
            change: -5,
        });
        rt(&CoreEvent::InfluenceChanged {
            tick: Tick(3),
            npc: 4,
            creature: None,
            influence: 100,
            change: 50,
        });
        rt(&CoreEvent::FormChanged {
            tick: Tick(4),
            creature,
            form: Some(258),
        });
        rt(&CoreEvent::FormChanged {
            tick: Tick(4),
            creature,
            form: None,
        });
        rt(&CoreEvent::BonusForcePointsChanged {
            tick: Tick(4),
            creature,
            bonus: -3,
            change: -10,
        });
        rt(&CoreEvent::BonusForcePointsChanged {
            tick: Tick(4),
            creature,
            bonus: 10,
            change: 10,
        });
        rt(&EffectKind::ForceBody);
        rt(&CoreEvent::SwoopUpgradeScreenOpened { tick: Tick(5) });
        rt(&CoreEvent::SwoopUpgradeScreenClosed { tick: Tick(6) });
        rt(&PlayContext::SwoopUpgradeScreen);
        rt(&SteerStopReason::SwoopUpgradeScreen);
        rt(&RejectReason::NoSwoopUpgradeScreen);
        for r in [
            SwoopPartRefusal::NoSuchSlot,
            SwoopPartRefusal::NotListed,
            SwoopPartRefusal::WrongSlot,
            SwoopPartRefusal::NotHeld,
        ] {
            rt(&RejectReason::CannotEquipSwoopPart(r));
        }
        for r in [
            FormRefusal::NoForms,
            FormRefusal::NotAForm,
            FormRefusal::NotKnown,
        ] {
            rt(&RejectReason::CannotSetForm(r));
        }
        for c in [
            CoreCommand::SetForm {
                creature,
                form: 265,
            },
            CoreCommand::EquipSwoopPart { slot: 1, row: 4 },
            CoreCommand::CloseSwoopUpgradeScreen,
        ] {
            rt(&c);
            assert_eq!(c.class(), None);
            assert!(c.admissible_while_paused());
        }
        rt(&Query::SwoopUpgradeScreen);
        rt(&QueryResult::SwoopUpgradeScreen(None));
        rt(&QueryResult::SwoopUpgradeScreen(Some(
            SwoopUpgradeScreenView {
                slots: vec![
                    SwoopSlotView {
                        slot: 0,
                        equipped: 2,
                        level: 3,
                    },
                    SwoopSlotView {
                        slot: 1,
                        equipped: 0,
                        level: 0,
                    },
                ],
                parts: vec![SwoopPartView {
                    row: 2,
                    group: 0,
                    level: 3,
                    name: "Part".into(),
                    description: "Text".into(),
                    equipped_in: Some(0),
                    held: true,
                }],
            },
        )));
        let forms = FormsView {
            current: Some(258),
            active: true,
            known: vec![
                FormOption {
                    id: 258,
                    name: "Form".into(),
                    icon: "ip_form".into(),
                    lightsaber: true,
                    usable: true,
                },
                FormOption {
                    id: 265,
                    name: "Force form".into(),
                    icon: String::new(),
                    lightsaber: false,
                    usable: true,
                },
            ],
        };
        rt(&forms);
        // `None` forms stay off the wire form of a sheet.
        let none: Option<FormsView> = None;
        let json = serde_json::to_string(&none).unwrap();
        assert_eq!(json, "null");
    }

    #[test]
    fn v36_minigame_types_json_round_trip() {
        fn round_trip<T>(value: &T) -> String
        where
            T: Serialize + for<'de> Deserialize<'de> + PartialEq + std::fmt::Debug,
        {
            let json = serde_json::to_string(value).unwrap();
            assert!(!json.contains('.'), "no float in v36 types: {json}");
            assert_eq!(&serde_json::from_str::<T>(&json).unwrap(), value, "{json}");
            json
        }
        assert_eq!(PROTOCOL_VERSION, 54);
        for c in [
            CoreCommand::MinigameInput {
                steer: -1000,
                fire: true,
                jump: true,
            },
            CoreCommand::MinigameAim {
                x_mdeg: -5,
                z_mdeg: 7,
            },
        ] {
            round_trip(&c);
            assert_eq!(c.class(), None);
        }
        assert!(
            CoreCommand::MinigameInput {
                steer: 0,
                fire: false,
                jump: false
            }
            .admissible_while_paused()
        );
        assert!(
            !CoreCommand::MinigameAim {
                x_mdeg: 0,
                z_mdeg: 0
            }
            .admissible_while_paused()
        );
        for kind in [
            MinigameKind::Race,
            MinigameKind::Turret,
            MinigameKind::Other(9),
        ] {
            round_trip(&kind);
            round_trip(&PlayContext::Minigame { kind });
            round_trip(&CoreEvent::MinigameOpened {
                tick: Tick(1),
                kind,
            });
        }
        assert_eq!(MinigameKind::from_type(1), MinigameKind::Race);
        assert_eq!(MinigameKind::from_type(2), MinigameKind::Turret);
        assert_eq!(MinigameKind::from_type(5), MinigameKind::Other(5));
        round_trip(&SteerStopReason::Minigame);
        round_trip(&RejectReason::NoMinigame);
        for r in [
            MinigameRefusal::SteerOutOfRange,
            MinigameRefusal::WrongKind,
            MinigameRefusal::CraftDestroyed,
        ] {
            round_trip(&RejectReason::CannotPlayMinigame(r));
        }
        let p = Position::new(1, -2, 3);
        let view = MinigameView {
            kind: MinigameKind::Race,
            clock_ticks: 90,
            craft: CraftView {
                position: p,
                offset_micro: [1, -2, 3],
                speed_milli: 70_000,
                target_speed_milli: 120_000,
                raises: 2,
                hit_points: 999,
                max_hit_points: 999,
                invulnerable: true,
                rotation_q30: [0, 0, 0, 1 << 30],
            },
            followers: vec![FollowerView {
                index: 3,
                position: p,
                rotation_q30: [0, 0, 0, 1 << 30],
                hit_points: 10,
            }],
            gone: vec![1, 2],
            bullets: vec![BulletView {
                id: 4,
                shooter: 0,
                bank: 1,
                position: p,
            }],
            speed_blur_milli: Some(500),
            clip_mm: (100, 40_000_000),
        };
        round_trip(&view);
        let scene = MinigameSceneView {
            kind: MinigameKind::Turret,
            followers: vec![FollowerSceneView {
                index: 0,
                role: 0,
                models: vec!["a".into(), "b".into()],
                track: "trk".into(),
                track_position: p,
                radius_mm: 40_000,
                sounds: vec![("engine".into(), "snd".into())],
                banks: vec![GunBankSceneView {
                    gun_model: "g".into(),
                    bullet_model: "b".into(),
                    fire_sound: "f".into(),
                    collision_sound: "c".into(),
                }],
            }],
            obstacles: vec![ObstacleSceneView {
                index: 5,
                model: "o".into(),
                position: p,
                hit_box: Some([p, p]),
            }],
            camera: "cam".into(),
            camera_rotate_micro: [0, 1, 2],
            camera_view_angle_milli: 65_000,
            music: "mus".into(),
        };
        round_trip(&scene);
        round_trip(&Query::MinigameScene);
        round_trip(&QueryResult::MinigameScene(Some(scene)));
        round_trip(&QueryResult::MinigameScene(None));
        // (ADR-0049 am. 7) An obstacle with no box leaves the key out.
        let bare = ObstacleSceneView {
            index: 1,
            model: "o".into(),
            position: p,
            hit_box: None,
        };
        let json = serde_json::to_string(&bare).expect("json");
        assert!(!json.contains("hit_box"), "{json}");
        round_trip(&bare);
        let tick = Tick(2);
        for e in [
            CoreEvent::MinigameClosed { tick },
            CoreEvent::MinigameShot {
                tick,
                bullet: 1,
                shooter: 0,
                bank: 1,
            },
            CoreEvent::MinigameBulletEnded {
                tick,
                bullet: 1,
                hit: Some(4),
            },
            CoreEvent::MinigameBulletEnded {
                tick,
                bullet: 1,
                hit: None,
            },
            CoreEvent::MinigameContact {
                tick,
                follower: None,
                obstacle: Some(3),
            },
            CoreEvent::MinigameDamaged {
                tick,
                follower: 1,
                change: -30,
            },
            CoreEvent::MinigameFollowerDied { tick, follower: 1 },
            CoreEvent::MinigameAnimation {
                tick,
                follower: 0,
                animation: "go".into(),
                looping: 1,
                queue: 0,
                overlay: 0,
            },
            CoreEvent::MinigameAnimationRemoved {
                tick,
                follower: 0,
                animation: "go".into(),
            },
        ] {
            round_trip(&e);
        }
    }

    #[test]
    fn a_snapshot_with_no_session_has_no_minigame_key() {
        let mut snap = WorldSnapshot {
            protocol_version: PROTOCOL_VERSION,
            tick: Tick(1),
            entities: vec![],
            control: ControlView {
                leader: None,
                party: vec![],
                solo: false,
                context: PlayContext::World,
                locks: vec![],
                camera: CameraOwner::Player,
            },
            dialogue: None,
            presentation: PresentationView::default(),
            passing: Vec::new(),
            stealthed: Vec::new(),
            traps: Vec::new(),
            minigame: None,
            difficulty: Difficulty::Normal,
            party_tactics: PartyTactics::Classic,
            party_stances: Vec::new(),
            party_intents: Vec::new(),
            enemy_tactics: EnemyTactics::Classic,
            companion_items: CompanionItems::default(),
        };
        let json = serde_json::to_string(&snap).unwrap();
        assert!(!json.contains("minigame"), "{json}");
        let back: WorldSnapshot = serde_json::from_str(&json).unwrap();
        assert_eq!(back, snap);
        snap.control.context = PlayContext::Minigame {
            kind: MinigameKind::Race,
        };
        let json = serde_json::to_string(&snap).unwrap();
        assert!(json.contains("Minigame"), "the context names it");
    }
}
