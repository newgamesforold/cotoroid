<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# ADR 0044: Character creation and the player spec

- **Title:** Three optional player-spec fields (name, portrait, chosen feats) and a `creation` flag, the opt-in creation check, the pure creation query, the player's level-1 picks for every spec, the name on the sheet, and the provisional creation rules
- **Status:** Accepted (2026-11-01; the spec fields and the name). The provisional values are the creation rules of decision 6.
- **Date:** 2026-11-01
- **Decision (2026-11-01):** the default player takes its level-1 feat pick and skill points by the recommended build. Every default-run hash changes once.
- **Protocol:** unchanged. Creation is not a world command, the query runs with no world, and no snapshot or event carries the name.
- **Save:** the saved spec and sheet gain optional fields (ADR-0031 amendment 24); the content fingerprint prefix goes from `cotoroid-content-v18` to **`cotoroid-content-v19`**; the container (format version 1) is unchanged.
- **Amends:** ADR-0019 (decision 3: the spec fields, the opt-in check, the `creation` field, the level-1 picks; decision 1: the name on the sheet), ADR-0031 (amendment 24), ADR-0017 decision 3 (header fields only when set). ADR-0026 amendment 1 (level-up) gains one rule: a creature with no level takes its first character level with four times the skill points.
- **Spec:** `specs/creature.md` section 3.
- **Amended 2026-12-27 by ADR-0021:** the name of a player from an original save is that of its creature.
- **Builds on:** ADR-0019, ADR-0026 (amendment 9: the corrected skill-point rule), ADR-0027 amendment 4 (the recommended policies), ADR-0038 (the level-up options query).

## Context

New Game started the default player (a female human scout) with no name, no chosen feat and no skill ranks: the original's creation spends both, and the core had no way to name the player. A pure creation query that shares level-up's builder, three spec fields, an opt-in legality check, and, by decision, the same level-1 picks for every spec built from scratch were wanted.

## Decision

1. **The spec fields** (`PlayerSpec`, `crates/cotoroid-core/src/creature.rs`), after the existing ones, each `serde(default)` and skipped when unset, so a spec without them keeps its header line byte for byte (`{"classes":[],"gender":null,"appearance":null,"abilities":null}` for the default):
   - `name: Option<PlayerName { first, last }>` (the last name is skipped when empty);
   - `portrait: Option<i32>`, a `portraits.2da` row: without `appearance`, the body is the row's cell in the first class's build column (the existing `PortraitColumn::for_class_label` rule);
   - `feats: Vec<i32>`, the feats picked beside the granted ones;
   - `creation: bool`, written only when true: the spec was made by the creator and passed the check.

   CLI `module load|run`: `--pc-name=First[:Last]`, `--pc-portrait=<row>`, `--pc-feat=<row>` (repeatable). The Godot adapter's `CotoroidWorld` exports `pc_name`, `pc_portrait`, `pc_feat`. Both go through `PlayerSpec::with_creation_args`.

2. **The level-1 picks.** Every player sheet built from its spec (not one carried across a module change, not one restored from a save) gets them in `effects::progression::fill_player_sheet` (`fresh` true), which the module load calls through `fill_player` after the rules handle is attached; the creation query calls the same function. CLI, Godot and the bot therefore build the same player. `build_full` was chosen; the fill sits after it because it needs the rules tables, which `build_full` does not take.
   - **Skills.** Budget `max(1, skillpointbase / 2 + Int mod) × 4` for the first class. A spec without skills takes `RulesTables::auto_skill_picks_template` (new): the trainable skills in `<code>_reco` order (unranked last, table order breaking ties), each bought to its cap while points allow, partial ranks when they run short, the rest unspent. Named skills win and are charged at their cost (2 for an untrainable one). Unspent points stay in `progression.skill_points`.
   - **Feats.** The class's level-1 `featgain` picks. A spec without feats takes them by `auto_feat_picks_recommended` (`<code>_recom`), after the skills. Named feats win and are added as given. Unspent picks stay in `progression.feat_picks`.
   - The picks go into the sheet, never into the spec, so the header holds what was asked for. Picks are for character level 1 only; a spec with more levels takes no picks for its later levels (unchanged).
   - The rules crate's `level_gain` now gives four times the points when the creature has no level, so level-up's options for a level 0 to 1 step show the first level's budget.

3. **The creation check** `PlayerSpec::check_creation(&RulesTables, &PortraitTable, &NameFilter) -> Result<(), Vec<CreationIssue>>` (`crates/cotoroid-core/src/creation.rs`). **Opt-in:** a CLI spec stays a tool input (ADR-0019 decision 3), so the bot, the canonical chain and `--pc-skill 6:4` keep working. It reports every issue: more than one class, a level other than 1, an unknown class, a class whose label is not in `CREATION_CLASS_LABELS` (`soldier`, `scout`, `scoundrel`, a named constant beside the portrait column rule), a gender other than 0 or 1, the point buy, the skills (not trainable, over the cap, over the budget), the feats (too many, or not pickable with the reason from `RulesTables::feat_pick_refusal`: not on the list, held, the level, a prerequisite feat, one of the "or" feats, a skill rank), the portrait (unknown, not `forpc`, the other sex, not human, no body in the class's column), an explicit appearance or Force, and the name.

4. **The creation query** `creation_view(&CreationTables, &PlayerSpec) -> CreationView`, pure, with no world. `CreationTables` holds the rules, the core `ClassTable` (as the module load reads `classes.2da`), the `PortraitTable`, the `NameFilter` and an optional talk table (row names resolve when one is given; each row always carries its reference). It returns the creation classes (hit die, default abilities, level-1 points, granted-feat count), the portraits for the draft's gender and class, the point-buy state, `options`: the protocol's `LevelUpOptionsView` for the level 0 to 1 step built by **the same builder as `World::level_up_options`** (`player_screens::level_up_options_for`), the recommended build, the feat candidates with refusals, the preview sheet (`build_full` plus `fill_player_sheet`) and its derived numbers, and the check's issues. `CreationView` is a core type, not a protocol type.

5. **The name.** `CreatureSheet` gains `name: Option<PlayerName>` (skipped when `None`), set from the spec. `GetName` of a creature whose sheet has a name answers it; the character sheet query shows it. The dialogue text query substitutes `<FullName>`, `<FirstName>` and `<LastName>` (`dialogue::text::NAME_TOKENS`); without a name they stay as written. The content's conversations were not counted for other name tokens: no inspection command reads talk-table text, so these three are the supported set. Events and the determinism hash carry no text, so the name changes a run's hash only through what scripts do with `GetName`.

6. **The creation rules, provisional:**

   | Rule | Value | Where |
   |---|---|---|
   | Point buy | start 8, pool 30, minimum 8, maximum 18; a step from `s` costs `max(1, modifier(s))` | `cotoroid_rules::creation` (`POINT_BUY_*`, `ability_step_cost`, `ability_score_cost`, `point_buy_cost`) |
   | Level-1 skill points | `max(1, base / 2 + Int mod) × 4` | `skill_points_for_level(.., true)` |
   | Skill cost and cap | class 1 a rank, cap 4; cross-class 2 a rank, cap 2 | `skill_terms` at level 1 |
   | Feat pick | the level-1 `featgain` picks; regular from `_list` 0 or 1 | `feat_slots_at`, `feat_pick_refusal` |
   | Name | at most 18 characters for the full name, printable, each part trimmed, a first name, not matched by `namefilter.2da` | `MAX_NAME_CHARS`, `name_issues` |

   **The name filter** is a list of lowercase strings the caller supplies (`NameFilter::from_twoda` reads every non-blank cell of `namefilter.2da`). A name is refused when its lowercase full name **contains** an entry (substring, which also covers a whole word; the stricter choice).

## Consequences

- Every default-run hash, the canonical chain and the bot-rate baselines change once. The fingerprint bump refuses v18 resume saves and recordings up front.
- Cotoroid saves and original saves restore their sheets as saved; the fill never runs on them.
- Synthetic level-up tests that computed level-ups by hand from a blank level-1 sheet take the picks off in their fixture (`without_level_one_picks`); `tests/creation_fill.rs` pins the picks themselves.

## Tests

`crates/cotoroid-rules`: `step_costs_follow_the_modifier_with_a_floor_of_one_cc_2`, `the_creation_template_fills_each_skill_to_its_cap_in_recommendation_order_cc_4`, `a_first_level_in_a_class_gives_the_hand_computed_gain` (now 20 points). `crates/cotoroid-core/src/creation_tests.rs`: point buy at every score, the Intelligence budget, the cross-class cap, a feat prerequisite refused with its reason, the recommended build legal for each class, creation and level-up agreeing on the level-1 step, the preview numbers equal to the world's character sheet, and two proptests (the query and the check never panic; an accepted draft built and filled in a world equals the query's preview). `crates/cotoroid-core/tests/creation_fill.rs`: the default player's template skills and recommended feat, named skills with the feat still filled, the default spec and "Start as" building the same sheet, the same spec giving the same hash twice, `GetName`. `crates/cotoroid-core/tests/dialogue.rs`: `name_tokens_take_the_players_name_and_stay_without_one`.

## Alternatives considered

- **Validate every spec.** Rejected: the CLI's specs are tool inputs (`--pc-skill 6:4` for the canonical chain), as ADR-0019 decided.
- **The picks in the spec header.** Rejected: the header holds what was asked for; the picks are derived, as `appearance` is.
- **A protocol creation command.** Rejected: creation happens before a world exists.

## Amendment 1 (2026-12-10): the classes offered come from the game

The three classes the creation screen offers are `GameTraits::creation_class_labels` of the profile's game (ADR-0064 amendment 4), matched against `classes.2da` labels: soldier, scout and scoundrel in KotOR I; Jedi Guardian, Jedi Consular and Jedi Sentinel in KotOR II (provisional). `check_creation` refuses a class the game's screen does not offer. KotOR I is unchanged. Tests: `kotor_two_creation_offers_the_jedi_classes_and_refuses_the_soldier`, `kotor_one_keeps_its_creation_classes_and_default_player`.
