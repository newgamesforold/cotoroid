<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# ADR 0046: The reply record

- **Title:** The core remembers the replies taken and offered in each conversation file, and `ReplyView` says when a reply has nothing left down its branch
- **Status:** Accepted (2026-11-02: a reply greys out only once everything in its conversation branch is done, and the record is saved).
- **Date:** 2026-11-02
- **Protocol:** `PROTOCOL_VERSION` 33 → **34**. By ADR-0031 decision 5 every checkpoint, Cotoroid save and playtest recording made under 33 is refused (`protocol:33`) and must be made again. The content fingerprint and the container are unchanged.
- **Amends:** ADR-0018 (the dialogue state gains a saved field).
- **Spec:** `specs/dialogue.md` section 13.

## Context

The conversation screen should show which replies the player has finished with. Greying every reply once picked would hide content: a reply can lead to several further options, and the player could miss them. What counts is the branch, not the one reply. The record has to last between conversations and across saves, so it is world state.

## Decision

1. **The record.** `DialogueState::reply_records` maps a DLG resref to a `ReplyRecord`:
   - `chosen`: the replies taken, automatic ones included;
   - `offered`: each entry reached, with the replies offered on its last visit.

   It is written when an entry is entered and when a reply is taken. It is left out of a save while empty and travels across a module change, as the custom tokens do. There is one record: a module left behind is kept as a frozen world, and that world's copy is cleared, because the next carry overwrites it.
2. **The rule.** `ReplyView::exhausted` (v34) is true when the reply was taken and every reply the record knows further down its branch was taken too. The walk follows the reply's entry links to the entries reached, then the replies those entries last offered.
3. **What the walk does not count.**
   - A reply on screen, other than the one being asked about. The player can see it, so a topic that returns to its menu is spent without the menu's other topics. This also covers files that offer the same reply list again under an answer.
   - A reply the last visit to its entry no longer offered: a condition has hidden it.
   - A branch never entered. The record knows only what the player has seen, because conditions are scripts and cannot be judged without running them. So a reply that unlocks later turns its branch white again once it is offered.
4. **No gameplay effect.** Nothing in the simulation reads the record. A conversation's flow, its conditions and its scripts are unchanged, and a spent reply can still be selected. It is hashed with the rest of the dialogue state, so the state hash moves with it.
5. **Indices.** The record stores reply and entry indices, not the digest of the file. If a file changes between a save and its load, the record may name the wrong replies. The result is a reply wrongly grey or white, never a wrong outcome, so it is accepted.
6. **Frontends.** `CotoroidWorld.dialogue_reply_exhausted(i)`. The conversation panel draws a spent reply in the dim colour at a lighter weight, with a hollow number badge. The terminal draws it dimmer with `·` in place of the `>` prompt. Check tags such as `[Persuade]` need no contract change: they are the start of the reply's text, and the panel draws them as badges.

## Consequences

- Size, measured on the canonical chain (UPTO=7): 4,012 bytes at tick 419,100 (the opening module through the first planet and into a later base), on a save of 11,288,669 bytes, 0.04%. Without clearing the kept worlds' copies it was 32,042 bytes.
- Existing Cotoroid saves and the canonical chain's `s*` saves must be remade (decision header). Canonical hashes move wherever a conversation has run, with no change in what happens: on the canonical chain to 420,000 only the hash and save-file lines differ between the two builds, out of 284 lines of output.
- A choice that closes itself keeps its parents white until the player revisits the entry and the record learns the other option has gone. That errs towards showing too much, which is the intended side.

## Tests

`crates/cotoroid-core/tests/dialogue_reply_record.rs`; `godot_headless_synthetic_terminal_panel` (`term_spent_reply`).

## Amendment 1. Follow observed destinations and stop at earlier menus

Each reply record also stores the entry indices actually reached through each
chosen reply. A chosen reply that only ended the conversation has an empty set.
The walk considers these destinations and uses each destination's last offered
reply list. The active conversation keeps its path of entry indices. On return
to an entry already on that path, the path drops the intervening entries. When
the walk reaches any entry on the active path, it stops there. Each topic at
an earlier menu has its own exploration status.

Both saved fields default to empty and are omitted while empty. An older save
retains its chosen and offered history. For its chosen replies without observed
destinations, the walk uses the original rule until each is taken again. An
older active conversation begins tracking its path at the next entry reached.
This preserves the original snapshot hash and payload when restoring an older
save.

The two Godot panels keep spent text dim on focus and hover. The row highlight
still shows which reply has focus.

## Amendment 2. A hub follows its last pick, and wakes when what its conditions read changes

**2026-12-07.** A party member's "talk about your family" reply stayed white
after every chapter of her story had been seen. The reply is a hub: its links lead to a different chapter at each
stage, each guarded by a condition script. The walk followed every entry it
had ever reached, so the answers not picked in a finished chapter counted
for ever, though that chapter can never open again. The rule is that a
reply must never go grey while a new option may be behind it, and the
dependency is tracked rather than guessed.

1. **The pick.** When the player takes a reply whose links have conditions,
   the core records, as `ReplyRecord::picks[reply]` (a `LastPick`), the entry
   it opened (`None`: it ended the conversation) and every engine action the
   conditions called: the routine id, the argument count, the arguments and
   the answer (`ReadCall`). The recording sits in the core's script host
   (`WorldHost::call`) while `ScriptState::read_trace` is set, which is only
   during that pick. The conditions run as they always did; nothing about
   the choice changes.
2. **Which calls can be checked.** Each routine has a `ReadKind`
   (`ScriptEngine::read_kind`):
   - **Pure** (`cotoroid_ncs::actions::pure_routine_names`: maths, vectors,
     units, conversions, strings): its answer follows from its arguments, so
     it is not recorded.
   - **Getter** (`script::read_trace::GETTERS`): a core routine that reads the
     world and changes nothing saved or hashed. Recorded.
   - **Other**: anything else, including `Random` and the dice, setters,
     actions, `ExecuteScript`, the inventory iterators (they move a saved
     cursor), an unbound routine, an argument or answer that is an engine
     structure, and a getter whose handler fails. A pick that meets one
     cannot be checked (`reads: None`). So does one whose conditions read an
     undeclared global (the count of undeclared names is saved), or that
     passed over a link because its speaker was absent.
3. **The check.** When an entry offers its replies, the core calls the
   recorded getters of every checkable pick of the file again, in order,
   with the conversation's owner as `OBJECT_SELF`, in one frame of its own
   (so `GetFirst…`/`GetNext…` iterate as they did). Scripts are deterministic
   and see the world only through engine actions, so if every answer is the
   same the conditions would open the same entry. A pick with any answer
   different is **stale**: `Conversation::stale`, worked out with the list
   and left out of a save while empty.
4. **The walk.** A reply in `stale` is not spent, and neither is a branch
   that reaches it: something new may be behind it. A reply with a checkable
   pick follows only the entry that pick opened. A reply whose pick could not
   be checked follows every entry it reached, as amendment 1 has it.
5. **Getters stay getters.** A routine joins `GETTERS` only after its
   handler and helpers are read and found to change nothing saved or
   hashed; counters in `#[serde(skip)]` fields and the run's own frame
   iterators are allowed. The list began with the 97 routines found so on
   2026-12-07, of those the K1 dialogue conditions call (133 routines over
   2,358 condition scripts in 1,178 conversation files). A unit test checks
   the list is sorted and each name has a core handler; an integration test
   calls each one the synthetic registry has and checks the state hash is
   unchanged.

### Consequences

- **The costs land on the bright side.** Right after a chapter ends, the
  stage variable it set wakes the hub, which shows white once until it is
  taken and gives its brush-off. A condition that reads the clock or combat
  state (`GetTimeHour`, `GetIsInCombat`) wakes its hub whenever that moves.
- **Uncheckable picks keep amendment 1's rule**, so nothing is greyer than
  before. Of the 2,358 condition scripts, for example, 127 call `Random`,
  123 `SetGlobalBoolean`, 94 `SetGlobalNumber` and 35 `GiveXPToCreature`.
- **A reply node script** runs before the conditions. If it changes what they
  read, the answers differ on every check and the hub stays white.
- **Saves.** `ReplyRecord::picks` and `Conversation::stale` are left out while
  empty, so an older save restores with the same payload and hash. A hub
  taken under the old rule keeps it until it is taken again (old saves
  are not repaired). The protocol is unchanged.
- **Cost.** At each entry that offers replies, a few getter calls for every
  checkable pick of the file: tens of calls for a party member's file.

### Tests

`crates/cotoroid-core/tests/dialogue_reply_record.rs`:
`a_hub_follows_its_last_chapter_and_wakes_when_a_new_one_opens`,
`a_pick_whose_conditions_change_the_world_keeps_the_old_rule`,
`a_pick_that_reads_an_undeclared_global_cannot_be_checked`,
`checking_a_pick_changes_nothing`,
`every_getter_in_the_synthetic_registry_changes_nothing`;
`script::read_trace::tests::the_getter_list_is_sorted_and_has_a_handler_each`.
