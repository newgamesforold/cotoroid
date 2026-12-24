<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# The party: members, leader, engagement and puppets

Area: world and AI
Games: KotOR I partial (party size and member scripts Provisional from reference engines; engagement Provisional; most membership and leader rules Unknown), KotOR II partial (puppets, character switching, engagement events and the combat-state rules Provisional; leader rules, following and module change not checked)
Last reviewed: 2026-12-19

The party is the player's character plus companions who follow and fight alongside. One member leads and is steered by the player. The others run content scripts like any creature. KotOR II adds a second kind of ally, the puppet, which fights beside a companion without a party seat. This page covers who is in the party, the lead, when companions start fighting, and puppets. How a creature chooses an attack is on [creature-ai.md](creature-ai.md); who counts as an enemy is on [factions-and-perception.md](factions-and-perception.md).

## Summary

- (KotOR I) The party is the player's character and at most two companions. Reference engines agree. Members other than the leader are run by scripts.
- (KotOR I) The engine does not make a companion start a fight. It raises events (seen, attacked, round ended) and the content decides.
- (KotOR I) The end-of-round event is withheld from the current leader and from some other creatures, so a kill does not by itself trigger new targeting.
- (KotOR I) When a physical attack happens, nearby hostile-minded party members are put in combat, with no target.
- (KotOR I) Players have three aggression controls: Solo Mode, Stationary, Ranged.
- (KotOR II) The party seats are the player and two companions; there are twelve companion slots.
- (KotOR II) Engagement works as in KotOR I: a death clears everyone aiming at the dead creature, the end-of-round event is withheld the same way, and a physical attack puts nearby hostile-minded members in combat. The combat-state query takes a second argument that counts only direct combat.
- (KotOR II) Puppets are autonomous allies outside the party. At most two are active, from three slots.
- (KotOR II) Switching control to a companion sets the main character aside until the switch back.

## KotOR I

### Membership and the lead

| Question | Answer | Status |
| --- | --- | --- |
| Party size | The player and up to two others | Provisional: reference engine (reone `9417f636`, KotOR.js `002dfe03`, xoreos `6774724d`) |
| Who runs non-leader members | Content scripts; one reference engine runs the master AI script on members each round | Provisional: reference engine (reone `9417f636`, KotOR.js `002dfe03`, xoreos `6774724d`) |
| Follow distance | Reference engines use values from about 1 m to 5 m | Provisional: reference engine (reone `9417f636`, KotOR.js `002dfe03`, xoreos `6774724d`); the original's distances are Unknown |
| How the leader is chosen, how a switch is accepted or refused, who leads after a death or a removal | not established | Unknown |
| Which actions are refused while a conversation holds the party | not established | Unknown |
| What members do across a module change | not established | Unknown |
| What Solo Mode does exactly | A player-set control that limits companion aggression (name known from play); the exact effect is not established | Unknown |

Leadership does matter to the AI in one established way: the end-of-round event is never given to the current leader, and this is decided when the round ends, so changing leaders mid-fight changes who is silenced at once. The leader's perception also uses a separate pair of distances (see [creature-ai.md](creature-ai.md)). (Provisional.)

### What starts a companion's fight

The engine raises events. Whether the content engages on them is the content's choice and is not described here.

| Event or step | Raised when | Status |
| --- | --- | --- |
| Seen | A creature's sight bit for another flips from 0 to 1 on a perception tick. A creature already seen when combat starts is not announced again. | Provisional |
| Physically attacked | A physical attack, hit or miss, reaches a living creature that is not an unconscious party member. | Provisional |
| Round ended | A combat round ends normally and no suppressor applies. | Provisional |
| Party propagation | Any physical attack: every party member within range of either fighter whose reputation toward the other side is hostile enters combat and gets combat audio. Range is 30 units while in combat, else the member's sight distance. No target, queue entry or script is given. | Provisional |

The round-ended event is withheld when the round was cancelled, the front action is a movement entry, a suppression flag is set, the creature is the leader, the creature is dead, or the creature is a party member at zero hit points or below. A companion that kills its last target therefore gets no fresh targeting from that event. When a creature dies, everyone aiming at it clears at once, with no round-ended event. (Provisional.)

Consequence for design: a companion that saw a hostile before combat began gets no new seen event when the leader attacks it, so any engagement that depends on that event does not happen by itself. Players have reported companions charging unengaged enemies during fights with Solo Mode off, so some content route does engage them. (Provisional; the content route is Unknown.)

Aggression controls: **Solo Mode**, **Stationary** (the companion holds position in a fight) and **Ranged** (the companion prefers distance). There is no passive stance. (Provisional.)

### Downed members

Whether a party member at zero hit points is unconscious, dead or revived after a fight is Unknown. Only the end-of-round rule above treats such a member specially.

## KotOR II

| Part | Status |
| --- | --- |
| Party seats: the player and two companions | Provisional |
| Twelve companion slots, numbered 0 to 11 | Provisional |
| Leader rules, following, module change | Not checked |
| Engagement events, the end-of-round event, the combat-state query | Provisional, below |
| Switching control to a companion | Provisional |
| Puppets | Provisional |

### Engagement and the combat state

Status: Provisional (behaviour description, medium confidence). The same rules as KotOR I, checked on KotOR II for each point below except where noted.

- A death clears every creature in the area that was aiming at the dead one, with no end-of-round event, and takes away its queued attacks on the dead creature.
- The end-of-round event is withheld under the same conditions, including the leader test made when the round ends. A companion that kills its last foe therefore does not pick the next idle hostile 10 to 25 m away by this event.
- The combat state ends at once on a target's death, at once on a cancel-combat call, or when its 8-second window runs out. Whether the window stands still during a pause and runs on in a conversation, as in KotOR I, is not checked.
- Out of combat, a non-leader uses its own perception pair and the leader a long-sight, short-hearing pair; in combat a non-leader uses the single combat pair. The line-of-sight test uses the same eye height as KotOR I; the separate height used for the sight distance is not checked. Events fire only when a seen or heard bit flips. Switching to the combat pair does not re-announce creatures already seen; leaving combat makes those between the two ranges vanish on the next tick.
- A physical attack, hit or miss, puts every nearby hostile-minded party member in combat as in KotOR I, with no target, queue entry or script, and the attacked creature gets its attacked event if it is alive and not an unconscious party member.
- **The combat-state query.** Its second argument is optional. Omitted or 0, it answers the combat flag. Non-zero, it also needs the creature to be in direct hostile combat, so a member put in combat only by the party rule above answers false. KotOR I has no such argument.

### Switching control to a companion

Switching to an available companion makes that companion the player creature. The main character is taken out of play and kept aside. Switching back (companion slot -1) puts the main character back where the companion is standing. The shared pack stays shared, and its items now report the new player creature as holder. A save made while a companion plays keeps the main character aside and the controlled slot, so a load can switch back. When the main character returns, its equipment is restored to its slots where the item still fits. The first-player query names the new player creature after a switch. (Provisional; gear that no longer fits and failure recovery are Unknown.) Field: `GameTraits::switch_sets_protagonist_aside` in `specs/games.md`.

### Puppets

A puppet is a script-created ally. It is not a party member.

| Question | Rule |
| --- | --- |
| Slots | Three availability slots (0, 1, 2) with fixed script constants and no table; a separate active roster capped at two. A slot must be available before a puppet is spawned or added. An active puppet takes none of the companion seats. |
| Making a slot available | By template or by existing creature. Needs slot 0 to 2 and not already available. On success returns 1 and keeps a snapshot for the slot; otherwise 0. Another routine refreshes a slot's snapshot from a creature, checking only the slot range and that the creature is valid. |
| Adding to the party | Needs fewer than two active puppets, an available slot not yet active, a valid creature not bound to another slot. The puppet is then flagged as such (the query answers 1 only while active), follows as a party follower, and shows a HUD marker. It stays out of the party count, index and membership queries, cannot be made leader through the roster, and acts as an autonomous ally. |
| Owner | A companion id 0 to 11 can be bound to a slot; both must be available and the companion's creature must exist. The owner query looks only in the active party (companions and the main character) and answers the invalid object for a creature that is not a puppet in a slot or has an owner outside the party. |
| Spawning | Creates a slot's creature near a location from its snapshot, on walkable ground, without adding it to the roster. |
| Joining | When a companion bound to a puppet joins the active party, the puppet appears beside it and is enrolled if the slot is available and not active. |
| Leaving | When the companion leaves, including being sent to base, an active puppet is removed from the roster, its state saved, its flag cleared and the creature removed. |
| Entering a module | Active puppets are rebuilt from their snapshots beside their active owner; with no active owner they stay where the snapshot put them. |
| Stealth | The owner entering or leaving stealth mirrors onto its active puppet. |
| Failures | Out-of-range slot, double registration, double activation, double binding and a full roster each fail with no partial change. |
| Following | `ActionFollowOwner(range)` (default 2.5) on an active puppet: if the flat distance to the owner (height ignored) is within range it completes; beyond it, the puppet runs toward the owner and the action queues itself again. With no active owner it completes at once. After a path failure the puppet idles and waits 2.0 to just under 4.0 seconds (a random draw) before trying again; it never teleports. |
| Saving | The party table keeps a puppet count, the active puppet ids, and three availability entries (available, selected). Each companion keeps its bound slot, -1 when absent. Slot states are kept per slot. One of the slots is rebuilt by a special case when the table is repaired. |

Whether a puppet can be selected directly from the HUD is Unknown. Whether any behaviour other than the content's call to the follow action makes a puppet follow is not established; the content is the only caller seen. All of this is Provisional.

## Edge cases

- (KotOR I) A party of one gets no follow and no engagement help.
- (KotOR I) A party member at zero hit points is silenced from the round-ended event.
- (KotOR I) A conversation holding the party: what it does to a switch is Unknown.
- (KotOR II) A puppet whose owner is not in the party stays at its saved position; its follow action completes at once.
- (KotOR II) Removing a companion with the return-to-base routine removes its puppet immediately.
- (KotOR II) A full roster stops a further puppet from being enrolled when another owner joins.
- (KotOR II) A save made during companion control still records which slot is controlled.

## Evidence

| Claim | KotOR I | KotOR II | Evidence kind |
| --- | --- | --- | --- |
| Party is the player plus two | Provisional | Provisional | reference engine (KotOR I: reone `9417f636`, KotOR.js `002dfe03`, xoreos `6774724d`); behaviour description (KotOR II) |
| Non-leader members run scripts | Provisional | Not checked | reference engine (reone `9417f636`, KotOR.js `002dfe03`, xoreos `6774724d`) |
| Round-ended event is withheld from the leader and the fallen | Provisional | Provisional | behaviour description |
| Physical attack puts nearby party members in combat | Provisional | Provisional | behaviour description |
| A companion that already saw a hostile gets no new seen event | Provisional | Provisional | behaviour description |
| Aggression controls are Solo Mode, Stationary, Ranged | Provisional | Not checked | behaviour description |
| A death clears everyone aiming at the dead creature | Provisional | Provisional | behaviour description |
| The combat-state query's optional second argument counts direct combat only | Not applicable | Provisional | behaviour description |
| Switch sets the main character aside | Not checked | Provisional | behaviour description |
| Three puppet slots, two active, no party seat | Not checked | Provisional | behaviour description; synthetic test module `k2_puppets` |
| Puppet follow range and pause after a path failure | Not checked | Provisional | behaviour description; synthetic test module `k2_puppets` |
| Companion slots 0 to 11 | Not checked | Provisional | behaviour description |

## In Cotoroid

- Membership, leader, follow, module-change and downed-member rules where the original is Unknown are Cotoroid's choices: `specs/party.md` and `docs/adr/0027-party.md`.
- Engagement departs: the other members get one extra seen event when a new party fight begins, so content that waits for that event runs. See `specs/party.md` section 13 and `docs/adr/0027-party.md` amendment 6.
- An optional tactician replaces companion attack choices: `docs/adr/0056-party-tactics.md`.
- Puppets: `specs/party.md` section 18. Character switching: `GameTraits::switch_sets_protagonist_aside` in `specs/games.md`.

## Open questions

- (KotOR I) How is the leader chosen and switched, what refuses a switch, and who leads after the leader dies or leaves?
- (KotOR I) What are the original's follow distances and formation?
- (KotOR I) What happens to members across a module change, and under a conversation?
- (KotOR I) What state is a party member at zero hit points, and is it revived after a fight?
- (KotOR I) Which content route engages a companion that saw the hostile before the leader attacked?
- (KotOR I) Is the end-of-round suppression list complete for party members?
- (KotOR II) How do the leader, following and module change behave, and which content route engages a companion that saw the hostile first?
- (KotOR II) Can the player select an active puppet from the HUD?
- (KotOR II) What does a character switch do to active puppets?
- (KotOR II) What does the table repair routine do for its special slot?
- (KotOR II) What happens to equipment that no longer fits when the main character returns?
