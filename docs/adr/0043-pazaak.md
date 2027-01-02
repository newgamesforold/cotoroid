<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# ADR 0043: Pazaak in the core

- **Title:** The Pazaak match as a modal play context, its rules, the opponent, the stake, `PlayPazaak` and `GetLastPazaakResult`, the `Pazaak*` commands, and the v30 additions
- **Status:** Accepted (2026-10-30; the choices marked provisional below are provisional).
- **Date:** 2026-10-30
- **Protocol:** Adds variants under **v30**. `PROTOCOL_VERSION` is bumped by a separate change, not here. Amendment 4 adds KotOR II's cards under **v53**.
- **Save:** The content fingerprint prefix goes from `cotoroid-content-v15` to **`cotoroid-content-v16`** (ADR-0031 amendment 21). The container (format version 1) is unchanged.
- **Amends:** ADR-0016 (a third modal screen in the context), ADR-0013 decision 6 (five more commands in the paused-command table), ADR-0037 (the stake moves the party's credits), ADR-0041 ("Not decided": Pazaak is built; there is no stand-in, the CLI plays it).
- **Spec:** `specs/pazaak.md`.
- **Builds on:** ADR-0040 (the galaxy map is the template for a modal context), ADR-0037 (credits), ADR-0006 (determinism), ADR-0012 (the end script).

## Context

`PlayPazaak` (34 call sites in 33 scripts) and `GetLastPazaakResult` (37 sites in 34 scripts) were the only Pazaak routines in the registry and both were missing. The opening of a match, the result and the end script are all a script's business; the engine owns the game in between. Evidence, in order of rank:

- **No behaviour description** of Pazaak existed at this point. Every value below that no other source gives is provisional and names it.
- **The content** (counts and structure only). `PlayPazaak(int nOpponentPazaakDeck, string sEndScript, int nMaxWager, int bShowTutorial = FALSE, object oOpponent = OBJECT_SELF)`. Over K1CP's 34 sites: the deck argument is a constant at all of them (1: 19, 2: 6, 3: 9), the maximum stake a constant (0: 15, 5: 1, 20: 3, 40: 2, 75: 2, 100: 2, 120: 1, 200: 4, 500: 1, 600: 1, 750: 2), the tutorial flag a constant (0: 28, 1: 6). The end script is read as a string constant where the load scan finds one (not counted per site). `GetLastPazaakResult` is compared with a constant 0 at 17 of its 37 sites and with 1 at 19, and tested as a truth value at 1 (the instructions that follow each site, `ncs args --follow 4`). `pazaakdecks.2da` has 4 rows (0 to 3) of ten cells `+N`, `-N` or `*N` (N 1 to 6); rows 1 to 3 are the opponents' decks the calls name. `baseitems.2da` has two Pazaak rows (labels `Pazaak_Card`, `Pazaak_Sideboard`); the profile has 18 card templates and one sideboard template, none with an item property (`cotoroid-cli content pazaak`).
- **Published guides to the original** (summarised, not page text): sets are won by the higher total, a total over 20 at the end of a turn is a bust, three sets win the match, ties do not count, a side deck of 10 cards from the collection, four drawn at random into the hand, each hand card used once, one hand card per turn, "A ends the turn, Y stands", the first card of each turn drawn and played face up automatically, stake caps per opponent. One guide says 10 once; another reading took 20. Nine cards on the table winning a set is the tabletop game's rule, not the guides'.
- **The references.** KotOR.js has the game in `PazaakManager`; it was not ported (no `docs/THIRD_PARTY.md` entry).

## Decision

1. **The state** (`crates/cotoroid-core/src/pazaak/`, `World::pazaak`): the match asked for or in progress, the result, the draw counter, an end script waiting, the player's chosen side deck. `#[serde(default, skip_serializing_if = "PazaakState::is_default")]`, so a world that never met Pazaak saves the bytes it saved before it (ADR-0031 amendment 21). The opponents' decks (`pazaakdecks.2da`) are content, read when a module is loaded or a save restored, never saved or hashed (`World::pazaak_decks`).
2. **The routines** (`script/pazaak_routines.rs`, K1 signatures): `PlayPazaak(nOpponentPazaakDeck, sEndScript, nMaxWager, bShowTutorial, oOpponent)` asks for a match, refused (counted) while one is asked for or open; `GetLastPazaakResult()` answers 1 after a won match and 0 after a lost or abandoned one, and before any match. The end script is **loaded into the engine at module load** when a loaded script calls `PlayPazaak` with a constant (the scan of `module/party_kits.rs`, closed over `ExecuteScript`); nothing in the engine names it. There are no other Pazaak routines in the registry.
3. **The modal context.** `PlayContext::Pazaak`, the same device as the galaxy map: the call asks, the match **opens** in the first Pazaak phase in which the context is the world (`CoreEvent::PazaakOpened`, the leader's steer ends), commands without a class only (`WrongContext` for the rest), the control state's `screen_open` serves it. The Pazaak phase runs in `World::step` right after the galaxy phase. The core does not freeze the world; a frontend that holds the clock must keep stepping, since the opponent plays in the phase.
4. **The rules** (provisional as listed; `specs/pazaak.md` has the full text):
   - the main deck is drawn with replacement, uniformly 1 to 10;
   - a turn begins with the active side drawing a main-deck card face up (`CardDealt`), then it may play one hand card (once per turn), then it ends the turn or stands;
   - the end of a turn is judged: over 20 loses the set (a bust), nine cards on the table at 20 or less win it, exactly 20 makes the side stand, both standing compares totals (higher wins, equal is a tie that does not count and the set is played again under the same number, the other side leading);
   - a side that stands takes no more cards; the other plays on alone;
   - the first set is led by the player, then the lead alternates;
   - three sets win the match; `PazaakQuit` gives it up (a loss).
5. **The hands.** At the start of the match each side's hand is four cards drawn without replacement from its side deck (fewer if the deck is smaller). The player's side deck is the one set by `set_pazaak_side_deck` (the chooser) or, by default, the card items in the packs of the party, leader first, a stack counted once per unit, the first ten. The opponent's is the row of `pazaakdecks.2da`; a number that is not a row gives an empty hand, counted. Played cards are not consumed from the pack. A card item's kind and value are read from its tag's trailing number `n` (1 to 18): kind `(n-1)/6` (plus, minus, flip), value `(n-1)%6 + 1`.
6. **The opponent** (`pazaak/ai.rs`): a pure function of the tables and its hand, no random number. It acts once every 45 ticks (`OPPONENT_DELAY_TICKS`), a finished set waits 90 ticks (`SET_PAUSE_TICKS`) before the next. Rules: over 20, play the hand card that brings the total to the highest value at or under 20, else end the turn; if the player stands at `P`, stand when above it, otherwise play the card that lifts the total into `P+1..=20` (the lowest), else stand on 20, else draw again; if the player is still drawing, stand at 17 or more, else play a card that reaches 19 or 20, else draw again.
7. **The stake.** `nMaxWager` is the largest stake the call allows; the stake the player may set is the smaller of that and the party's credits. When it is 0 the match starts at once with a stake of 0; otherwise it waits in the `Wager` stage for `PazaakWager { amount }`. The stake changes the credits **only when the match ends**: a win adds it, a loss or a quit takes it (at most what the party has), `CreditsChanged` is reported, `PazaakClosed` carries the stake and the credits left. The opponent pays and receives nothing; `bShowTutorial` is carried to the view and changes no rule.
8. **The end.** `PazaakClosed`, the result is set, the context returns to the world, the end script runs in the next Pazaak phase (the same step) with the party leader as `OBJECT_SELF` (`ScriptSource::Pazaak`). The Pazaak routines do not give XP or any other effect.
9. **The random stream** is stream **11** of the world's seed (`PAZAAK_STREAM`; 1 script, 2 combat, 3 variants, 4 initiative and walking, 7 traps), a pure draw at word position `16 * draws`, the counter being saved. Hand picks and main-deck cards use it in the order the rules draw them. A test hook (`force_pazaak_draws`, `#[doc(hidden)]`) replaces the next faces.
10. **Commands** (v30, class none, acting at once, admissible while paused): `PazaakWager { amount }`, `PazaakPlayCard { hand_index, minus }`, `PazaakEndTurn`, `PazaakStand`, `PazaakQuit`. Refusals: `RejectReason::NoPazaakMatch` (nothing is open) and `CannotPlayPazaak(PazaakRefusal)` with `WrongStage`, `WagerTooHigh`, `NotEnoughCredits`, `NoSuchCard`, `CardUsed`, `CardAlreadyPlayed`. A refused command changes nothing.
11. **Events** (v30): `PazaakOpened`, `PazaakStarted`, `PazaakSetStarted`, `PazaakCardDealt`, `PazaakCardPlayed`, `PazaakTurnEnded`, `PazaakStood`, `PazaakSetEnded`, `PazaakClosed`. **Query** `Query::Pazaak` answering `QueryResult::Pazaak(Option<PazaakView>)` (pure, not hashed; `None` when no match is open). The snapshot does not change. Types: `PazaakSide`, `PazaakCardKind`, `PazaakCard`, `PazaakHandCard`, `PazaakTableCard`, `PazaakSetOutcome`, `PazaakSetReason`, `PazaakMatchEnd`, `PazaakRefusal`, `PazaakStage`, `PazaakTableView`, `PazaakView`; `PlayContext::Pazaak`, `SteerStopReason::Pazaak`, `ScriptSource::Pazaak`. All are additions; no existing encoding changes.
12. **The CLI** (`module run --pazaak off|play`, `module_pazaak.rs`). The ADR-0041 stand-in ends a minigame without playing it; this plays the real game over the ordinary commands. `play` runs the **simple policy** (`pazaak::policy::simple_policy`, a function of `PazaakView`) in the driver of the run: stake the most allowed, and on its turn the same rules as the opponent's mirrored (fix a bust with a card, stand at 17, beat a standing opponent, reach 19 or 20 with a card). The run prints a `pazaak:` line (requests, matches by end, sets by outcome, commands by outcome, credits won and lost, end scripts, result reads, last result). `content pazaak` prints the card templates (tags and property triples; private logs only). `ncs args` gained `--follow N` and string/object constants in its argument walk, used to count the call sites above.

## Consequences

- **Fingerprint v16.** A v15 checkpoint is refused up front (`content:`). A world that never calls a Pazaak routine writes no new bytes.
- **Hashes.** No run that does not call `PlayPazaak` changes (the protocol version constant is bumped by a separate change and moves every hash anyway). A run that does gets a modal context and a match: with `--pazaak off` it stops there, with `play` it goes on through the content's own end script.
- **Routines.** Two more world routines are bound. The synthetic `nwscript.nss` declares them.
- **Frontend.** The screen is drawn from `PazaakView`; the Godot adapter compiles against the additions and draws nothing yet.

## Not decided

- The rules the sources do not give: the result values beyond 0 and 1, the shape of the main deck, the card values of the templates, the opponent's play and its difficulty, the stake rule and whether the opponent's creature or the story changes anything, the lead of a set, what a tutorial changes, XP.
- The side-deck chooser, the Sideboard item (`Pazaak_Sideboard`: not read), the shop price list, rewards for beating opponents many times (the content's scripts, not the engine's).

## Alternatives considered

- **Play the match inside the routine** (a synchronous loop that returns the result): rejected, the player must act and the match must be saved, shown and replayed.
- **A stand-in that returns win or lose** (the ADR-0041 device): rejected, the real game is wanted; the CLI policy covers the headless need.
- **Opponent actions in the command's tick:** rejected, a frontend needs the pacing and a save must be able to fall between two actions.
- **A shuffled 40-card main deck:** not built, the draw with replacement needs no saved deck; the choice is provisional.

## Tests

`crates/cotoroid-core/tests/pazaak.rs`: `the_call_opens_a_modal_context_and_the_world_keeps_running`, `the_view_is_pure_and_has_everything_a_frontend_draws`, `the_context_refuses_world_commands_and_pazaak_commands_need_a_match`, `a_second_call_while_a_match_is_open_is_refused_and_counted`, `a_turn_draws_one_card_and_a_bust_at_the_end_of_it_loses_the_set`, `a_card_that_pulls_the_total_back_under_twenty_saves_the_turn`, `one_hand_card_per_turn_each_card_once_and_a_flip_card_chooses_its_sign`, `nine_cards_at_twenty_or_less_win_the_set`, `twenty_stands_by_itself_and_equal_totals_are_a_tie_that_does_not_count`, `the_higher_total_wins_when_both_stand`, `three_sets_win_the_match_and_quitting_loses_it`, `the_stake_is_set_in_the_wager_stage_and_paid_at_the_end`, `a_stake_above_the_credits_is_refused_and_no_credits_means_no_stake_stage`, `a_whole_match_by_the_policy_pays_the_stake_and_the_script_reads_the_result`, `the_opponent_s_choices_are_deterministic`, `the_default_side_deck_is_the_cards_held_and_a_chosen_deck_replaces_it`, `a_save_in_the_middle_of_a_match_resumes_exactly`, `a_world_that_never_met_pazaak_saves_no_pazaak_state`, `the_end_script_is_run_from_the_pazaak_source`; the unit tests of `pazaak/mod.rs`, `ai.rs`, `cards.rs`; the protocol round trip `v30_pazaak_types_json_round_trip_and_the_commands_are_classless_and_admissible_while_paused`.

## Amendment 1 (2026-10-30): the side deck is a command (protocol v30)

The screen handed the chosen side deck to the core with the in-process `World::set_pazaak_side_deck`, outside the command stream, so a recording of a run with a chosen deck did not replay to the live run's hashes. The choice is now a command.

- **Command** `CoreCommand::PazaakSideDeck { cards: Option<Vec<PazaakCard>> }`, class none, acting at once, admissible while paused (v30, unreleased: `PROTOCOL_VERSION` is not bumped). `Some(cards)` chooses the deck, `None` goes back to the default (decision 5: the first ten cards held).
- **When.** Accepted while no match is open or asked for, while a requested match has not opened, and in the wager stage of an open match. So it can come before a match whose call allows no stake (that match starts, and deals its hands, in the step it opens), and in the wager stage next to the stake. Once the hands are dealt (any other stage) it is refused with `WrongStage`; the choice then waits for the next match. The choice stays until changed (it is saved state, `PazaakState::side_deck`, as before: no new field, fingerprint v16 unchanged).
- **Rules (provisional).** A deck has 1 to 10 cards (`SideDeckSize` otherwise: an empty deck, or more than ten). Every card must be one the party holds: the cards in the packs of the party, a stack counted once per unit (the same scan as the default deck, without its limit of ten); a deck may not use more of a card than is held (`CardNotHeld`). Cards are checked when the command arrives, not again when the match starts (played cards are not consumed). The original's minimum deck size, per-kind limit and Sideboard item are not modelled.
- **Refusals** are `RejectReason::CannotPlayPazaak(PazaakRefusal::{WrongStage, SideDeckSize, CardNotHeld})` (the two new variants are `SideDeckSize` and `CardNotHeld`; `NoPazaakMatch` is never given for this command). A refused command changes nothing. Counters: `side_deck:accepted`, `side_deck:rejected:<reason>`.
- **The world method.** `World::set_pazaak_side_deck` is now `pub(crate)`, the command's implementation; a test-only hook `force_pazaak_side_deck` (hidden) stores a deck unchecked.
- **Adapter.** `Stepper::set_pazaak_side_deck` queues the command and returns its id; the panel's chooser queues it ahead of `PazaakWager` in the same batch (commands run in submission order, so the hand is dealt from the chosen deck).
- **Tests.** `the_side_deck_command_checks_the_count_and_the_cards_held_and_stays_in_the_wager_stage`, `the_side_deck_command_works_with_no_match_and_overrides_the_default_of_a_free_match`, `a_recorded_run_with_a_chosen_side_deck_replays_to_the_same_hashes` (`tests/pazaak.rs`), the protocol round trip in `v30_pazaak_types_json_round_trip_...`, the adapter tests in `stepper/pazaak.rs` and `tests/pazaak_adapters.rs`.

## Amendment 2 (2026-11-05): the rules follow a behaviour description (protocol v39)

A behaviour description (every requirement medium confidence, its test cases unverified) answers the open Pazaak rules.

- **Main deck.** Four of each value 1 to 10, shuffled from the Pazaak stream, drawn without replacement and rebuilt when empty. It belongs to the match and is kept across sets. `Match::deck` holds the cards still to draw (left out of the save while empty). Replaces the draw with replacement.
- **A full table** stands the side; it no longer wins the set. `PazaakSetReason::NineCards` goes. A full table is judged by its total like any other.
- **Forced stand.** A total of exactly 20, or a ninth card, stands the side at once: after the draw or after a hand card, with no card or end of turn after it. Before, 20 stood only at the end of the turn.
- **The player leads every set,** a replayed tie too. Before, the lead alternated.
- **Every match waits in the wager stage,** a free one too, so the side deck is chosen before every match. A match with nothing to stake (a maximum of 0, or no credits) starts on `PazaakWager { amount: 0 }`. Before, it started at once with the default deck.
- **The stake** is at least 1 when one is offered: 0 is refused with the new `PazaakRefusal::WagerTooLow`. Settlement is unchanged (a win adds, a loss or quit takes, floored at 0).
- **A negative deck selector** picks a row of `pazaakdecks.2da` at random from the Pazaak stream, leaving out row 0 (the unused player default). The content passes 1 to 3 only.
- **Unchanged and confirmed:** the result is 1 for a win and 0 for a loss or a quit, set before the end script; a tied set gives no point; a hand card is spent for the match; the hand and scores carry over to the next set.
- **Not answered:** XP, deck persistence after a match, the tutorial, a cancelled match and the opponent's full policy. These stay as built (provisional). The opponent does not weigh the set score, which the behaviour description says the original's policy considers.
- **Screen.** The stake picker runs from 1 to the most that can be staked and is hidden on a free match. Start waits until ten cards are chosen, or all that are held when fewer.
- **Tests.** `the_main_deck_is_four_of_each_value_and_is_kept_across_sets`, `a_hand_card_that_reaches_twenty_stands_at_once`, `a_negative_deck_selector_picks_a_deck_of_the_table`, `a_full_table_stands_by_itself_and_is_judged_by_its_total`, and `twenty_stands_by_itself_and_equal_totals_are_a_tie_that_does_not_count`, `three_sets_win_the_match_and_quitting_loses_it` and `the_stake_is_set_in_the_wager_stage_and_paid_at_the_end` rewritten (`tests/pazaak.rs`); `a_full_table_is_judged_by_totals_higher_wins_and_a_tie_does_not_count` (`pazaak/mod.rs`).

## Amendment 3 (2026-11-15): the opponent's full policy; a selector that includes row 0

- **Status:** Accepted (2026-11-15; medium confidence, provisional). No protocol, save-schema or fingerprint change.
- **Opponent.** Decision 4 is replaced by the described policy. `decide(&Match) -> Action` is still a pure function of the tables, the opponent's hand, its sets won (`Match.foe.sets`) and `card_played`; it draws no random number. The evaluation passes are `ai::evaluate(raw, hand, maximize) -> Pick`. The steps (early stand, the two passes, proactive thresholds, bust concession, bust recovery, stand or end turn) are in `specs/minigame.md`.
- **Selector.** A negative deck selector is uniform over profile rows 0 to 3 (row 0 included), clamped to the rows the table has. The draw count is unchanged.
- **Tie.** `judge` returns a Tie with reason Equal when both tables are over 20.
- **Tutorial.** The turn guards are a frontend rule; the core still accepts End turn and Stand at any total.
- **Wager-stage quit.** Settles 0 credits and result 0.
- **Hashes.** The opponent's actions change; a recorded run that plays Pazaak diverges. Long recorded runs were **not** re-run.

## Amendment 4 (2026-12-20): KotOR II's cards and rules (protocol v53)

- **Status:** Accepted (2026-12-20; a behaviour description, medium confidence, provisional unless the content gives it). KotOR I plays as before. What differs is data, `GameTraits::pazaak` (`specs/games.md`).
- **Cards.** KotOR II has five more side cards. How each is written is content, read in the installed game: the deck table's cells `TT`, `$$`, `F1`, `F2`, `VV`, and the item tags' trailing numbers 19 to 23 (the same as the items' model variation; their descriptions agree with the rules below).

| Card | Tag number | Deck cell | Played |
|---|---|---|---|
| Tiebreaker | 21 | `TT` | plus or minus 1, the holder's choice |
| Double | 20 | `$$` | counts what the card before it on the table counts now, its sign included |
| Flip 2 and 4 | 22 | `F1` | turns the sign of every card on its holder's table that counts 2 or 4, plus or minus, wherever it came from; then counts 1 |
| Flip 3 and 6 | 23 | `F2` | the same for 3 and 6 |
| Variable | 19 | `VV` | plus or minus 1 or 2, the holder's choice |

- **A turned card** keeps its new value for the rest of the set, so a later double copies it and a later turner turns it back. A double of a tiebreaker copies its number only: it is not a tiebreaker.
- **A full table** of nine cards at 20 or under wins the set at once while the other side has fewer than nine, whatever the totals (`PazaakSetReason::NineCards`). This replaces amendment 2's rule for KotOR II only. Two full tables would be judged by their totals; the first to fill ends the set, so play does not reach that.
- **Equal totals** go to the side that alone has a tiebreaker card on its table (`PazaakSetReason::Tiebreaker`); with one on both tables or on neither the set is a tie.
- **The player stands by itself** when the opponent stands below 20 and the player's total is above it and below 20, after a draw or a hand card.
- **Random deck.** A negative selector picks from every row of `pazaakdecks.2da` (KotOR I: the first four). The installed table has 15 rows; they are read, never copied.
- **The opponent** keeps its policy (amendment 3). In both passes a special card is weighed only by the total it leaves, a bust as before: a tiebreaker as minus then plus 1 with nothing added for what it does to a tie, a variable card as minus 1, plus 1, minus 2, plus 2, a double and the sign turners by laying them on a copy of the table. A tie replaces an already chosen ordinary flip card and nothing else, so special cards are kept like fixed ones. It does not aim for nine cards.
- **The tutorial** of KotOR II also asks before a hand card is played on a total below 13. `PazaakView::card_warning_below` tells the frontend; the core accepts the card at any total, as with the other two questions.
- **Protocol v53**, additions only: the `PazaakCardKind`s `Tiebreaker`, `Double`, `FlipTwoFour`, `FlipThreeSix`, `Variable`; `two` on `PazaakPlayCard` (a variable card counts 2; left out while false); the two `PazaakSetReason`s; `card_warning_below` on the view (left out while unset).
- **Saves.** No schema change. A match and a stored side deck hold cards as before; the new kinds are new values of a field that exists, and every older save means what it meant.
- **Where the description is silent** KotOR I's rule stands: the stake, quitting, the pacing, the side deck's default and its limits, and that cards stay in the pack.
- **Screen.** A tiebreaker has the two sign buttons of a flip card, a variable card four; the pad's X changes the sign and keeps the size. The special cards are gold, counted in the side-deck summary when any is held, and the footer says in our own words what the one pointed at does.
- **Tools.** `content pazaak` also prints each card item's model variation and the deck table as counts.
- **Tests.** `tests/pazaak.rs`: `the_player_plays_each_special_card_with_the_sign_and_size_chosen`, `nine_cards_win_the_set_at_once_in_the_second_game`, `a_tiebreaker_on_one_table_alone_wins_equal_totals`, `the_player_stands_by_itself_when_ahead_of_a_standing_opponent_in_the_second_game`, `a_negative_deck_selector_picks_any_row_in_the_second_game`, `a_tutorial_match_of_the_second_game_asks_before_a_card_on_a_low_total`, `the_special_card_items_join_the_side_deck_in_the_second_game_only`, `a_match_with_special_cards_plays_out_and_a_save_in_the_middle_resumes_it`; the unit tests of `pazaak/mod.rs`, `ai.rs` and `cards.rs`.

## Amendment 5 (2026-12-20): a full table wins when both sides have finished

- **Status:** Accepted, KotOR II only; a behaviour description (medium confidence). No protocol or save-schema change.
- **Rule.** Nine cards at 20 or under stand their side, and win the set when the other side stands too with fewer than nine. Replaces "at once" in amendment 4: the other side plays on, and may fill its own table, which leaves the totals to decide.
- **Unchanged.** A double laid on a tiebreaker breaks no tie. The sign turners still turn minus cards back: the description says they do not, but the patched cards' own text says they change the sign either way.
- **The opponent** keeps its policy, which does not look at a full table on the other side; whether the original's does is unknown.
- **Test.** `pazaak::nine_cards_win_the_set_once_both_stand_in_the_second_game`.

## Amendment 6 (2027-01-02): a sign turner turns plus cards only and counts nothing

- **Status:** Accepted, KotOR II. No protocol or save-schema change. Corrects amendments 4 and 5.
- **Evidence.** Play of KotOR II: with a 3, a minus 2, a 1 and a 2 on the table, Flip 2 and 4 made the 2 a minus 2, left the minus 2 alone and brought the total from 4 to 0.
- **Rule.** Flip 2 and 4 and Flip 3 and 6 make every card that counts plus one of their numbers count minus. Cards that count minus stay, and the turner itself counts 0. The opponent weighs them by the same rule.
- **Test.** `pazaak::tests::a_sign_turner_makes_its_two_plus_numbers_minus_and_counts_nothing`.
