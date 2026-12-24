<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Pazaak

Status: provisional (ADR-0043; rules from a behaviour description since amendment 2, the opponent's policy from a later one since amendment 3, KotOR II since amendment 4). Code: `crates/cotoroid-core/src/pazaak/` (`mod.rs` state and rules, `ai.rs` the opponent, `cards.rs` decks and cards, `session.rs` the match and the commands, `policy.rs` the simple player policy) and `src/script/pazaak_routines.rs`. Sources: the content (counts), walkthroughs (model summaries), a behaviour description (medium confidence, unverified). Every value below is provisional unless the content gives it.

Sections 1 to 7 are both games' rules and KotOR I's numbers; section 8 is what KotOR II does differently.

## 1. Routines

| Routine | Behaviour |
|---|---|
| `PlayPazaak(nOpponentPazaakDeck, sEndScript, nMaxWager, bShowTutorial = FALSE, oOpponent = OBJECT_SELF)` | asks for a match; refused (counted) while one is asked for or open |
| `GetLastPazaakResult()` | 1 after a won match, 0 after a lost or abandoned one and before any |

Call sites in K1CP: `PlayPazaak` 34 (33 scripts), `GetLastPazaakResult` 37 (34 scripts). Deck argument constants: 1 (19 sites), 2 (6), 3 (9). Maximum stake constants: 0 (15), 5, 20 (3), 40 (2), 75 (2), 100 (2), 120, 200 (4), 500, 600, 750 (2). Tutorial flag: 0 (28), 1 (6).

## 2. Cards

* **Main deck:** four of each value 1 to 10, shuffled from the world's stream when the match starts drawing and again when it runs out; kept across the sets of a match.
* **Side-deck cards:** plus N (adds N), minus N (subtracts N), flip N (its holder chooses plus or minus when it is played); N from 1 to 6. A deck is ten cards.
* **Opponent decks:** `pazaakdecks.2da`, ten cells per row, `+N`, `-N`, `*N` (flip). A negative number picks a row at random, uniformly over rows 0 to 3 (row 0 included, `min(rows, 4)` rows); another number that is not a row gives an empty hand.
* **Player cards:** items of the base item row labelled `pazaak_card`; the card is read from the tag's trailing number `n` in 1..=18: kind `(n-1)/6` (0 plus, 1 minus, 2 flip), value `(n-1)%6+1`. A stack counts once per unit. The default side deck is the first ten cards in the packs of the party, leader first; `PazaakSideDeck` replaces it (see Side deck below).
* **Hand:** four cards drawn without replacement from the side deck when the match starts; each is played once per match. Played cards stay in the pack.

## 3. A set

1. The side that leads draws a main-deck card, face up (`PazaakCardDealt`).
2. It may play one hand card (`PazaakPlayCard`; once per turn).
3. It ends the turn (`PazaakEndTurn`) or stands (`PazaakStand`).
4. A total of exactly 20 or a ninth card on the table stands the side at once, after the draw or after a hand card.
5. At the end of a turn or a stand the tables are judged, the active side first:
   * a total over 20: that side busts and loses the set;
   * both standing: the higher total wins; equal totals are a tie that does not count. A full table is judged by its total;
   * both totals over 20: a tie, no set point (cannot occur in play, the first bust ends the set).
6. Otherwise the turn passes to the other side, or stays when the other side stands.
7. A tie is played again under the same set number. The player leads every set. A finished set waits 90 ticks.

Three sets win the match. A `PazaakQuit` is a loss, except from the `Wager` stage, where it settles 0 credits and result 0 and still runs the completion script.

## 4. The opponent

A pure function of the tables, its hand, its sets won and whether it played a card this turn (no random number; `pazaak::ai::decide`, provisional, ADR-0043 amendment 3). It acts once every 45 ticks. `P_eff` is the player's effective total (a bust counts as above 20). In order:

1. **Early stand.** The player stands lower and the opponent is at 20 or under: stand.
2. **Evaluation passes** over the unused hand (a flip card tried as minus, then plus; a bust candidate scores far below all): `S_min` the lowest non-bust total, `S_max` the highest with its card and sign. On a tie a flip card already chosen gives way to the later card; a fixed card is kept.
3. **Proactive play** when `S_max >= 18`, `S_max >= P_eff` and (`S_max >= 20`, or `S_max >= 19` and `S_min >= 12`, or `S_min >= 14`): play the `S_max` card.
4. **Over 20.** Concede the set (end the turn, keep the cards) when the opponent has won fewer than two sets, `P_eff >= 18` and `S_max < P_eff`; else play the `S_max` card (bust recovery); with no card that helps, end the turn.
5. **After a card this turn** only step 6 runs.
6. **Stand or end turn.** End the turn while a standing player is ahead; below 18 end the turn unless the minimum reachable is 16 or more; else stand.

The stand-at-17 rule is gone for the opponent (the player's simple policy keeps it). On a tie between cards a flip card already chosen gives way to the later card and a fixed card is kept (step 2).

## 5. The stake

Every match waits in the `Wager` stage, where the side deck is chosen. The stake is 1 to the smaller of the call's maximum and the party's credits (0 is `WagerTooLow`); with a maximum of 0 or no credits it is 0, and `PazaakWager { amount: 0 }` starts the match. Credits move when the match ends: a win adds the stake, a loss or quit takes it (clamped to the credits), `CreditsChanged` reports it. No XP or other effect.

## 6. What a frontend draws and sends

`Query::Pazaak` answers `PazaakView`: `stage` (`Wager`, `PlayerTurn`, `OpponentTurn`, `SetOver`), `set`, `opponent_deck`, `opponent`, `tutorial`, `max_wager`, `max_bet`, `wager`, `credits`, `player` and `opponent_table` (`PazaakTableView`: `cards` of `PazaakTableCard { value, from_hand }`, `total`, `standing`, `sets_won`), `hand` (`PazaakHandCard { card, used }`), `opponent_hand_left`, `card_played_this_turn`, `last_set`, `can_play_card`, `can_end_turn`, `can_stand`, `card_warning_below`. Commands: `PazaakSideDeck { cards }`, `PazaakWager { amount }`, `PazaakPlayCard { hand_index, minus, two }`, `PazaakEndTurn`, `PazaakStand`, `PazaakQuit`. Events narrate the match (`PazaakOpened` to `PazaakClosed`). The frontend keeps stepping the world while the context is `Pazaak`; the opponent plays in the step.

## 7. State and tests

Saved: the match (stage, tables, hands, delay), the result, the draw counter, a pending end script, the chosen side deck; skipped while default. Tests: `crates/cotoroid-core/tests/pazaak.rs`, ADR-0043. Tutorial guards are a frontend rule: in a tutorial match the panel asks for confirmation (Go back, the default, or Continue) before End turn at a total of 16 or more or Stand below 14; the core accepts both at any total.

## 8. KotOR II

`GameTraits::pazaak` (ADR-0043 amendment 4; medium confidence, the card notations from the content). Everything not listed is as above.

* **Special cards** (`pazaak::lay`): a tiebreaker (plus or minus 1), a double (what the card before it counts now), flip 2 and 4 and flip 3 and 6 (turn the sign of every such card on their holder's table, plus or minus, then count 1), a variable card (plus or minus 1 or 2; `two` on `PazaakPlayCard`). Item tags end in 21, 20, 22, 23 and 19; deck cells are `TT`, `$$`, `F1`, `F2` and `VV`. KotOR I reads none of them.
* **Nine cards** at 20 or under win the set once both sides stand, unless the other table is full too (`NineCards`; amendment 5).
* **Equal totals** go to the side that alone has a tiebreaker on its table (`Tiebreaker`); else a tie.
* **The player stands by itself** when ahead of a standing opponent, both below 20.
* **A negative deck number** picks from all rows of the table.
* **The opponent** weighs a special card by the total it leaves and adds nothing for a tiebreaker; only an ordinary flip card gives way on a tie.
* **Tutorial:** the screen also asks before a hand card on a total below 13 (`card_warning_below`).

## Side deck command (68f, ADR-0043 amendment 1)

`PazaakSideDeck { cards: Option<Vec<PazaakCard>> }` (class none, at once, admissible while paused) chooses the player's side deck, or `None` for the default (the first ten cards held). Accepted with no match open or asked for, while a requested match has not opened, and in the wager stage, which every match now has; any other stage is `WrongStage` (the hands are dealt). 1 to 10 cards (`SideDeckSize`), each held by the party, a stack once per unit, no more of a card than is held (`CardNotHeld`). The choice is saved state and stays for later matches. A recording carries it, so a replay deals the same hands. Provisional.
