| `alignment_story` | none | the three global numbers the engine keeps about the player's alignment and the script it runs after the notice of a shift (`G_PC_Align_Val`, `G_PC_Light_Total`, `G_PC_Dark_Total`, and the alignment-notice script; ADR-0027 amendment 45) | high: original saves, the script's header | original saves |
| `level_global` | none | the global number in which the engine keeps the main character's taken level for the scripts (`G_PC_LEVEL`; ADR-0027 amendment 49) | high: observed in original saves, no script writes it | original saves |
| `influence_alignment_drift` | no (no influence routines) | yes: a companion's alignment drifts with its influence and the player's alignment (`specs/party.md` section 17) | KotOR II medium confidence | a behaviour description |
| `influence_drift_exempt_tags` | none | one companion tag, held at its base alignment, no drift (a content name, kept as data) | KotOR II medium confidence | a behaviour description |
| `skill_points_halved` | yes | no: a level gives the whole sum, the first four times | Measured in original saves | ADR-0026 am. 53 |
| `class_skills_of_any_class` | no: the cost follows the class advanced | yes: a class skill of any class held costs one point | Measured in original saves | ADR-0026 am. 53 |
| `class_skill_feats` | none | `feat.2da` rows 183 to 189 make one skill each a class skill | Measured in original saves for one of them | ADR-0026 am. 53 |
| `effect_caps` | net: abilities 10, attack 20, saves 20, skills 50; damage none | each side: abilities 60 up and 90 down, attack 60, saves 60, skills 90, damage 108 | medium confidence | ADR-0026 am. 52 |
| `evasion_voids_damage` | no | yes: none instead of half on a passed Reflex save | the feat's description | ADR-0026 am. 52 |
| `survival_raises_saves` | no (no such feat) | yes: 1 to 5 on every save below half vitality | the feat's description; the steps medium confidence | ADR-0026 am. 52 |
| `wookiee_toughness_tiers` | none | rows 224 and 225, the second and third tier | the feats' descriptions; medium confidence | ADR-0026 am. 54 |
| `damage_cut_feats` | none | rows 150 to 152 and 169 to 171 (Ignore Pain, Inner Strength): 5, 10, 15 per cent off a hit, the greatest alone | Inner Strength measured in original saves; Ignore Pain the feats' descriptions | ADR-0026 am. 56 |
| `party_toughness_percent` | 0: 2 points | 10 for a party member, at least 2 points | Measured in original saves | ADR-0026 am. 56 |
| `resistance_after_feats` | no (nothing recorded decides) | yes | Measured in original saves | ADR-0026 am. 56 |
| `combat.prestige_damage_feats` | no such feats | rows 153 to 155 any weapon, 172 to 174 melee: 2, 4, 6 damage | the melee line measured in original saves; the other the feats' descriptions | ADR-0022 am. 45 |
| `combat.unarmed_feats` | no such feats | rows 212 to 219 and 209 to 211: 1d4 a tier with bare hands, and Echani Strike's knockdown | Measured in original saves; chance and save the feats' descriptions | ADR-0022 am. 45 |
| `force_focus_dc`, `force_scream_dc` | 1, 2, 4; 0 | 2, 3, 4; 5 | the feats' descriptions; the Scream medium confidence | ADR-0028 am. 12 |
| `save_dc_without_creature` | 10 | 14 | KotOR I provisional; KotOR II medium confidence | ADR-0028 am. 12 |
| `deflection_weighs_weapon_and_feats` | no | yes: energy weapons only, a decrease subtracts, Deflect adds, Precise Shot subtracts | the feats measured in original saves, the rest medium confidence | ADR-0022 am. 40 |
| `sight_reads_posture` | no: hearing alone | yes, and an observer that runs loses 5 more from its sight | medium confidence | ADR-0030 am. 29, 31 |
| `pazaak` | no special cards, a full table is judged by its total, the player always ends its own turn, a random deck is one of the first 4 rows | five special cards and the tiebreaker rule, nine cards win the set, the player stands by itself when ahead of a standing opponent, a random deck is any row, the tutorial asks below 13 | the cards read in the content; the rules a behaviour description, medium confidence | ADR-0043 am. 4 |
<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Games: what differs between the KotOR I and KotOR II engines

- **Scope:** the register of `GameTraits` (`crates/cotoroid-resources/src/game.rs`, ADR-0064): every engine difference the code has to know, with its source. Differences in content (2DA columns, GFF fields, script routines) are not here: they are read from the content.
- **Sources:** reference engines as in `specs/resources.md` (X xoreos, R reone, J KotOR.js, P PyKotor), public store pages, and behaviour descriptions. A trait with one reference or none is **provisional**.

## Traits

| Trait | KotOR I | KotOR II | Evidence | Source / question |
|---|---|---|---|---|
| `executable` | `swkotor.exe` | `swkotor2.exe` | Agreed | Store installs; setup's check only |
| `voice_dir` | `streamwaves` | `streamvoice` | Agreed | `specs/resources.md` §7.2 (R `loadGlobalResources`) |
| `patch_erf` | yes | no | Agreed | `specs/resources.md` O4 (X indexes it in the KotOR I engine only) |
| `module_dlg_erf` | no | yes, below the RIMs | Agreed; replacement by a `.mod`: KotOR II, medium confidence | `specs/resources.md` RL3 (X, R, J, P). A `.mod` replaces it too |
| `module_rim_before_s_rim` | no (`_s.rim` first, RL4) | yes: base `.rim`, `_s.rim`, `_dlg.erf` | KotOR II medium confidence | ADR-0007 am. 5 |
| `override_scope` | top level + `textures` | top level and the folders directly in it | Medium confidence | ADR-0007 am. 2 (K1); ADR-0007 am. 6 (K2) |
| `default_new_game_module` | the first module of the game's story | the first module of the game's story | K1: provisional. K2: medium confidence | provisional for K1 |
| `creation_class_labels` | `soldier`, `scout`, `scoundrel` | `jediguardian`, `jediconsular`, `jedisentinel` | KotOR II medium confidence | K1: the original's class screen; K2: its screen offers the three Jedi classes, rows 3 to 5 |
| `default_player_class_label` | `scout` | `jediguardian` | K1: decision. K2: provisional | K2: the first class its screen offers |
| `absent_speaker_passes_over` | yes | no: the owner of the conversation speaks | KotOR I inferred from content (ADR-0018 am. 22); KotOR II provisional | KotOR II telepathy conversations open on lines by a speaker not yet in the area |
| `camera_ray_from_speaker` | no: from the point the camera aims at | yes: from the speaker, but for the wide shot | KotOR II: a behaviour description; KotOR I as built | ADR-0029 am. 30 |
| `conversation_waits_after_film` | 0 ticks | 30 ticks after `PlayMovie` | KotOR I: two scripts do both, neither puts off anything that needs it; KotOR II provisional, from original saves | ADR-0018 am. 50 |
| `braces_hold_notes` | no | yes: text in braces is not shown | Content of both games | ADR-0018 am. 48 |
| `twoda_row_caps` | `placeables.2da` 256, `upcrystals.2da` 256, `upgrade.2da` 32 | none | PyKotor; for KotOR II also its own tables, which are longer | ADR-0054 am. 3 |
| `craft` | none (no crafting) | the components and chemicals `itemtype` (51, 50) and the recipe table names (`itemcreate`, `chemicalcreate`) | KotOR II medium confidence | ADR-0065 am. 1, `specs/items.md` section 18 |
| `upgrade_categories` | none: slots from the item's gated properties | four categories by `itemtype` with their slot types (lightsabers 39 to 41, blasters 3 to 5, melee 0 to 2, armour 31 to 38) and the `UpgradeLevel` gate | KotOR II medium confidence | `specs/items.md` sections 16 and 18 |
| `switch_sets_protagonist_aside` | no: the main character stays in the module (ADR-0027 am. 15; am. 22 across modules) | yes: set aside at the switch as a snapshot, the companion is the player creature (ADR-0027 am. 23); at the switch back the companion and their followers go to the table (am. 40) | KotOR II medium confidence | a behaviour description |
| `placement_names_doors` | no: a door placed in an area goes by its template's tag | yes: by the tag its placement gives it | Measured in original saves of both games, wherever the two differ | `specs/module-loading.md`. A trigger goes by its template's tag in both games |
| `credits_are_a_film` | no: `StartCreditSequence` and `credits.2da`; an `EndGame` without them is a loss | yes: a script queues the credits film, and `EndGame(0)` is the campaign's end | Content of both games and the script header | ADR-0050 am. 1 |
| `made_npc_gets_share` | no: experience is raised on joining only (ADR-0027 am. 4) | yes: an NPC made from the party table has at least 80 % of the main character's experience (ADR-0027 am. 35) | Measured in original KotOR II saves; KotOR I not measured | ADR-0027 am. 35 |
| `selectability_tells_membership` | no: `GetNPCSelectability` answers the flag of `SetNPCSelectability`, 0 for an NPC not in the party table | yes: 1 for a member of the party, 0 for an NPC in the table, -1 for one who is not (ADR-0027 am. 41) | KotOR II: its own script header, and every script read agrees; KotOR I not stated by its header | What KotOR II answers for an NPC whose flag is off is not known; 0 is provisional |
| `lightsabers_cut_doors` | no: a lightsaber's hits on a door lose its hardness, like any weapon's | yes: they ignore it | KotOR II: a force field of hardness 125 stands in the only way on, its own content says a lightsaber breaks it, and players report doing so. No lightsaber carries a door property | **Provisional**: whether the original ignores hardness or opens the door with one full stab is not known, and KotOR I was not checked (round 2026-12-12 Q12) |
| `last_weapon_per_strike` | no: `GetLastWeaponUsed` is the main-hand weapon, set once at the start of each attack round | yes: replaced at each delivered strike with the weapon in that strike's hand, so the off-hand weapon after a two-weapon round | KotOR II medium confidence | KotOR I was not checked; ADR-0022 am. 36 |
| `combat` (`CombatTraits`) | Strength whole in either hand; Flurry attack and defence -4, -2, -1; Power Attack and Power Blast +5, +8, +10 damage; no limit on attacks from effects; +10 to hit in melee against a ranged weapon and +10 with a ranged one within 5 m | Strength half in the off hand and one and a half times with both hands on the weapon (a bonus only); Flurry attack -4, -2, 0 and defence -2, -1, 0; Power modes +3, +7, +12 damage, critical multiplier +1 and a knockdown on a critical; Superior Two-Weapon Fighting; at most 2 extra attacks from effects; the main character's Charisma on the party's attack rolls; dual strike and targeting feats; +6 against a ranged weapon and nothing at close range, both moved by the Close Combat feats; Superior Weapon Focus with a lightsaber | Strength, Flurry, the power modes' numbers, Superior Two-Weapon Fighting, Charisma, dual strike and targeting measured in original saves or stated by the game's feat descriptions; the one and a half times, the limit and the knockdown medium confidence (a behaviour description) | ADR-0022 am. 39, `specs/combat.md` section 13 |
| `use_range_follows_body` | yes: the range of using a placeable is the actor's personal space plus 0.75 m (ADR-0015 am. 34) | no: the fixed 1.5 m | KotOR I medium confidence (static analysis, unverified live); KotOR II has no description of its own | The tighter 0.1 m of a safe exact use point is not built: no use point is read from the models |
| `tutorial` | `ShowTutorialWindow` 0, 1 and 2 are the swoop race, return to base and movement keys rows of `tutorial.2da`, found by label; the texts are its `message` columns | the window number is the row; the texts are its `message_pc` columns (a second set is the Xbox's) | Agreed: the script headers' constants and the tables' columns; the windows the content asks for fit the areas that ask | ADR-0029 am. 26 |
| `original_save_k2_fields` | no: a save of it applies none of KotOR II's additions, and a KotOR II save is refused (`game-mismatch`) | yes: the party table's pools, swoop rows, puppets and influence, the summary's extra fields, and the creature fields `CurrentForm`, `BonusForcePoints`, `BaseCNPCAlignmen`, `AssignedPup` are read (`specs/saves.md` section 12.4) | KotOR II medium confidence (labels unverified against a real file) | a behaviour description |
| `force_forms` | no (no forms) | yes: the current form changes combat, in-combat Force recovery and Potency/Mastery's cost (`specs/powers.md` §15) | KotOR II medium confidence | a behaviour description |
| `force_adjust_cost` | no: the alignment percent table | yes: `forceadjust.2da`, Charisma, room Force rating, minimum 1 (`specs/powers.md` §15) | KotOR II medium confidence | a behaviour description |
| `room_force_moves_saves` | no | yes: the room's Force rating is added to all three saves at alignment 60 or above and taken off at 40 or below, at most 60 added and no limit to what is taken off (ADR-0026 am. 55 and 57) | KotOR II confirmed | original saves |
| `force_points_follow_wisdom` | no: Wisdom and Charisma on each Jedi level | yes: Wisdom alone, on every level; the main character's first gives nothing | Measured in original saves (`specs/creature.md` section 12) | original saves |
| `local_booleans`, `local_numbers` | 96, 8 | 160, 32 | Measured in original saves | ADR-0012 am. 29 |
| `hit_point_feats` | none | `feat.2da` row 206 adds 25 | Measured | original saves |
| `experience_feats` | none | `feat.2da` row 202 (Mentor): 3, 5, 7 per cent from levels 1, 7, 13 | The feat's description; measured in original saves | original saves |
| `door_locks_itself` | yes: `ActionLockObject` run by a door on itself locks it | no: the lock stays as it was | KotOR I provisional; KotOR II measured in original saves | original saves |
| `followers_enter_at_arrival` | yes: members other than the leader placed in a trigger by an arrival enter it after the area's `OnEnter` (ADR-0012 am. 40) | no: they count as inside and enter only by walking in (am. 13), pending research | KotOR I medium confidence (a behaviour description); KotOR II **provisional**: the description says they enter, but at `004ebo` the main character placed behind a leading companion would enter the exit trigger `tr_leave_ehawk` and leave the ship | asked again; the leader enters before the area's `OnEnter` in both games |
| `start_clears_its_queue` | no: its start has no `bDontClearAllActions` | yes: unless `bDontClearAllActions`, the start clears its caller's queue before joining it | KotOR II medium confidence | ADR-0018 am. 44 |
| `delayed_start_dropped_while_talking` | no | no: the description says yes, but a scene that starts its conversation half a second after marking itself played, its own conversation still running, would be lost | KotOR II medium confidence; held off | ADR-0018 am. 44 |
| `start_needs_a_living_party` | no (not described) | yes: no scripted start while the first slot is filled and the first three slots have no hit points left | KotOR II medium confidence, the health reading inferred | ADR-0018 am. 44 |
| `script_queries_skip_removed_bodies` | yes: from `destroyobjectdelay` seconds (3 when blank) after death, tag lookups and nearest-object queries no longer find an ordinary dead creature, though its body lies 60 s | no: its dead are found until the body goes | KotOR I measured in original saves (almost no ordinary dead creature) and a behaviour description, medium confidence; KotOR II saves hold many bodies | ADR-0025 am. 32 |
| `placement_steps_by_personal_space` | no: the free-spot search of a jump or a made creature steps 1.0 m | yes: it steps by the creature's personal space (never under 0.5 m, ours) | medium confidence, a behaviour description | ADR-0015 am. 35 |
| `arrival_search_mm` | `(20 000, 10 000)`: an arrival point off the walkmesh is searched for within 20 m for the leader and 10 m for a follower's formation point | `(20 000, 10 000)` as well | medium confidence in both games | ADR-0012 am. 42, am. 45 |
| `map_domain` | `(440, 256)`: the map's marker domain; the first 440 columns of the 512-wide picture | `(588, 294)`: spread over the whole picture | medium confidence | ADR-0048 am. 5 |
| `instant_cast_restarts_round` | yes: an instant-flag cast reaching execution while the caster's round is started resets its round clock to 1,500 ms (ADR-0028 amendment of 2026-12-18) | no: an instant cast leaves the round clock alone | KotOR I medium confidence (a behaviour description); KotOR II not established (the description calls it first-game only) | ADR-0028 |
| `queued_surrender_skips_controlled` | no: not established | yes: a queued surrender whose creature is the party member selected for direct control ends with no effect (ADR-0012 am. 41) | KotOR II medium confidence (a behaviour description); KotOR I not established | ADR-0012 am. 41 |
| `graded_locks` | no | yes: `OpenLockDiff` gives the Security difficulty: 21 + `OpenLockDiffMod` for grades 0 to 2, 7 + the main character's level at the first visit more for grade 3, the `OpenLockDC` for grade 4; 5 less or more on the easy and the difficult setting | a behaviour description, confirmed by the message logs of original saves | ADR-0030 am. 26 |
| `grass_has_own_colour` | no: the area has no such property; grass takes the light of the floor | yes: a tuft is its picture times the area's `Grass_Emissive`, unlit | pictures in original saves, five areas; medium confidence | ADR-0039 am. 11 |
| `lock_blast` | none: no such action | a mine can be attached to a lock; by row of `traps.2da` fragmentation, plasma and sonic mines add 0, 3, 9, 9 and 12 (minor, average, deadly, strong, devastating), the others 0 | a behaviour description; the sum is in the message logs of original saves | ADR-0030 am. 27 |
| `mastery_families` | none: the first Jedi class alone | the six prestige classes 11 to 16 in the families of 3 to 5; every family held counts | medium confidence | original saves |
| `light_consular_ability` | Charisma | Wisdom | medium confidence | original saves |
| `dark_sentinel_dexterity` | 0: immunity to poison | 3 | medium confidence | original saves |
| `long_template_names_are_cut` | no: the object goes without its template | yes: the first 16 bytes | KotOR II medium confidence | ADR-0007 am. 6 |
| `main_character_feats` | none | row 206 | Measured | original saves |
| `companions_hold_mastery` | no: the player alone | yes; a Sentinel's Constitution gives no hit points | Measured in original saves; medium | original saves |
| `dark_body_up_to` | 30: the body shows its dark texture from here down | 40 | High confidence | original saves |
| `script_animation_rows_above` | none | 10000: a higher number is that row of `animations.2da` | KotOR II medium confidence | ADR-0031 am. 43 |
| `last_direct_animation` | 32 | 46 | KotOR II medium confidence | ADR-0031 am. 43 |
| `worship_meditates` | no: constant 4 is unknown | yes: it plays `meditate` | KotOR II medium confidence | ADR-0031 am. 44 |
| `dark_appearance_rows` | none | row 454 becomes 669 on the dark side (a companion's own clothes) | High confidence by trace; no dark one in the original saves observed | a behaviour description |
| `player_poison_ends_on_travel` | yes: the main character's poison is gone after an area change | no: not known | KotOR I observed in the original | ADR-0026 am. 48 |
| `beam_looks` | sixteen `visualeffects.2da` rows that stay on a body, as beams do | the same and two spray beams (2068, 2069) | High confidence | ADR-0026 am. 51 |
| `pc_speaker_is_the_leader` | no: `GetPCSpeaker` is always the main character | yes: the creature under direct control | Medium confidence, both games | ADR-0018 am. 41 |
| `unequipped_items_go_by_name` | no: by base item and name, like any item gained | yes: by name alone | KotOR I measured in original saves; KotOR II medium confidence and in keeping with them | ADR-0025 am. 26 |
| `stealth_power_bonus` | none | Improved and Master Force Camouflage (rows 157, 158) add 4 and 8 to Stealth at all times, the highest only; a camouflage holder with no rank counts one | KotOR II: the figures from the powers' descriptions, the rest provisional | ADR-0024 am. 25 |
| `stealth_without_ranks` | none | three powers (156 to 158) and feat 201 give the Stealth skill and let their holder enter stealth without a worn unit | KotOR II medium confidence | ADR-0026 am. 45, ADR-0024 am. 24 |
| `creature_balance` | no (neither the field nor the table) | yes: `MultiplierSet` and `autobalance.2da` | Measured; medium confidence | original saves |
| `absent_multiplier_set` | none | 3: a template with no `MultiplierSet` field is of that set; one that says 0 is not balanced | KotOR II measured in original saves | ADR-0026 am. 58 |
| `multiclass_overwrites_second_slot` | no: a third class is refused (`TooManyClasses`) | yes: slot 1 is overwritten with the new class at level 0, slot 0 stays | KotOR II medium confidence | `specs/creature.md` section 11 |
| `multiclass_xp_from_hit_dice` | no: the first threshold above the experience held | yes: `exptable[hit dice] - experience`, when positive | KotOR II medium confidence | a behaviour description |
| `force_power_user_types` | `1` | `1`, `5` | KotOR II medium confidence | a behaviour description |
| `power_level_columns` | none (the label's end) | the weapon master (class 11): `weapmstr` | KotOR II provisional (the column name) | a behaviour description |
| `force_user_classes` | none | classes 3 to 5 and 11 to 16 | KotOR II medium confidence | a behaviour description |
| `force_user_level_feats` | none | feats 212 to 219 (granted by total Force-user levels) | KotOR II medium confidence | a behaviour description |
| `class_power_grants` | none | 19 `(class, class level, spell)` milestones of the prestige classes 12 to 16 | KotOR II medium confidence | a behaviour description |
| `form_grant_classes`, `form_grants` | none | classes 3 to 5 grant spells 258, 259, 260, 265 at total Force-user levels 11 to 14 | KotOR II provisional (the order of the pairing) | a behaviour description |

## Install discovery (`cotoroid-setup`, ADR-0064 decision 8)

| Item | KotOR I | KotOR II | Evidence |
|---|---|---|---|
| Steam app id | 32370 | 208580 | Store fact |
| GOG product id | 1207666283 | 1421404581 | Store fact (gogdb) |
| Retail registry key | `BioWare\SW\KOTOR` | `LucasArts\KotOR2` | K2 provisional |
| Common folders | `steamapps\common\swkotor`, ... | `steamapps\common\Knights of the Old Republic II`, ... | K2 provisional |
| Original saves | `<root>/saves` | `<root>/saves`, Steam Cloud `<root>/cloudsaves/<steamid>/` | K2 provisional |

## Community patches (`cotoroid-setup`, ADR-0064 am. 2)

| Patch | Game | Version | Markers (8 each, in `config/install-identities.toml` `[[patch]]`) |
|---|---|---|---|
| K1CP | KotOR I | 1.10.0 | `[[k1cp]]` (unchanged) |
| TSLRCM | KotOR II | 1.8.6 | `.mod` modules TSLRCM adds and K2CP leaves alone |
| K2CP | KotOR II | 1.6.3 | area models and items K2CP adds to `override/` |

Both KotOR II patches found at known versions make the `k2-patched` profile. Only one patch, or an unknown version, is refused by `setup choose` with a message; it is never stored as `k2-vanilla`.

## Routines whose prototype differs between the games

The profile's `nwscript.nss` stays the authority for ids and signatures. Where KotOR II appends parameters to a KotOR I routine, the core registers the same handler under both prototypes (`Binder::register_variant`, the `K2_SHAPES` table in `cotoroid-core/src/script/routines.rs`), and the binder takes the one equal to the registry's. A handler reads its arguments by position and never reads past what its game declares. There is no prefix matching, so a prototype of neither game is still refused.

| Routine | KotOR II adds | Today | Question |
|---|---|---|---|
| `ActionStartConversation` | `nBarkX`, `nBarkY`, `bDontClearAllActions` | ignored (ADR-0012 am. 33) | which queue is cleared is not known |
| `AdjustAlignment` | `bDontModifyNPCs` | keeps the companions' alignment | |
| `BarkString` | `nBarkX`, `nBarkY` | ignored (ADR-0012 am. 33) | |
| `CreateItemOnObject` | `nHideMessage` | the gain is not told (ADR-0025 am. 24) | |
| `DestroyObject` | `nHideFeedback` | the loss of an item is not told (ADR-0025 am. 24) | |
| `GetIsInCombat` | `bOnlyCountReal` | leaves out the fake combat state | |
| `MusicBackgroundChangeDay`, `...Night` | `nStreamingMusic` | ignored; no script sets it | |
| `PlayMovie` | `nStreamingMusic` | ignored (three calls) | |
| `ShowPartySelectionGUI` | `nAllowCancel` | ignored; what the screen does is unknown | |
| `ShowUpgradeScreen` | `oCharacter`, `nDisableItemCreation`, `nDisableUpgrade`, `sOverride2DA` | the two flags reach the screen (provisional, ADR-0065); `oCharacter` and `sOverride2DA` ignored | |

## Routines of one game only

A routine declared by only one game's `nwscript.nss` is listed in `ONE_GAME_ROUTINES` (`cotoroid-core/src/script/routines.rs`, `Binder::mark_optional`). Where the profile does not declare it, it is reported as `absent` and not refused. Any other handler name the registry does not declare is still refused (`extra`) in both games, so a misspelt name is caught (`the_synthetic_file_declares_every_handler`). Today the list holds:

- `YavinHackCloseDoor` (KotOR I) and `YavinHackDoorClose`, its name in KotOR II;
- `UnlockAllSongs`, `DisplayMessageBox`, `DisplayDatapad` and `EnableRendering` (KotOR II, ADR-0029 amendment 28);
- `ActionForceFollowObject`, `SendMessageToPC` and `SoundObjectSetPosition`, which both games declare and the shared synthetic test file does not;
- `GetScriptParameter` and `GetScriptStringParameter` (KotOR II);
- the crafting routines of `cotoroid-core/src/script/craft_routines.rs` (KotOR II);
- the plain routines of `cotoroid-core/src/script/plain_routines.rs`. Four of those are in both games' `nwscript.nss` (`GetModuleName`, `GetGameDifficulty`, `GetItemHasItemProperty`, `FaceObjectAwayFromObject`) and are listed only because the shared synthetic test file does not declare them.

### Provisional behaviour of the plain routines

| Routine | Built |
|---|---|
| `YavinHackDoorClose` | what KotOR I's `YavinHackCloseDoor` does (`specs/engine-actions.md` section 10) |
| `ActionForceFollowObject` | the subject runs after the object and stands within the distance, until its queue is cleared (`specs/scheduler.md` section 20) |
| `DisplayMessageBox`, `DisplayDatapad` | a popup in the style of the tutorial windows; the game is held while it shows (ADR-0029 amendment 28) |
| `EnableRendering` | the object is not drawn, and everything else about it goes on |
| `SoundObjectSetPosition` | the sound object and what it is playing stand at the point |
| `SendMessageToPC` | the script log and the player's message log (ADR-0029 amendment 35) |
| `UnlockAllSongs` | nothing, counted: there is no list of songs |
| `GetModuleName` | the talk-table text the IFO's `Mod_Name` refers to (KotOR II's modules carry only a reference, whose text is the module's code in capitals), else its substring in the talk table's language, else empty; rebuilt on restore, never saved |
| `GetObjectPersonalSpace` | `creperspace` of the creature's appearance, no cap; 0.0 for anything else |
| `GetRandomDestination` | whole-metre offsets from minus the range to one less than the range on each axis, on walkable ground; up to 20 tries, each three quarters as far and turned a right angle (the two steps provisional); else the creature's own position; the zero vector for no creature |
| `GetSkillRankBase`, `AdjustCreatureSkills` | the base ranks alone, stored as a byte that wraps, answered as a signed byte; 0 for a skill the table lacks |
| `Modify*SavingThrowBase` | adds to the sheet's `fortbonus`, `refbonus` or `willbonus` in signed byte arithmetic |
| `GetCombatActionsPending` | an action on the creature's queue, or a queued combat order of the player (ADR-0047) |
| `SetFadeUntilScript` | withdraws the engine's own lifts (entry fade-in, line-fade lift), so only `SetGlobalFadeIn` lifts the fade |
| `GetGameDifficulty` | Easy, Normal, Difficult map to `GAME_DIFFICULTY_EASY`, `_NORMAL`, `_DIFFICULT` |
| `DisableHealthRegen` | a saved world flag (`SurvivalState::health_regen_disabled`); while set, no hit points return by the table, in either table shape (a nonzero value suppresses the update; the original saves it in the party table as `PT_DISABLEREGEN`, default 0; read since `k2-saves`, `specs/saves.md` section 12.4: non-zero turns the flag on). Treat Injury ranks add nothing to the amount; the fixed `timeperhp` step with a carried fraction equals the original's scaling |
| `GetLastWeaponUsed` | the weapon item in the hand of the creature's last delivered strike (`GameTraits::last_weapon_per_strike`, KotOR II; after a two-weapon round the off-hand weapon), in KotOR I the main-hand weapon at the start of its last attack round (ADR-0022 amendment 36); invalid when unarmed or the item is gone; never saved beyond the combatant |
| `ForceHeartbeat` | the creature's heartbeat script runs at once as the creature (nested in the caller), then its heartbeat timer restarts from now (next beat one drawn period later, a job is created if it had none); an invalid target or a non-creature does nothing; a dead creature still counts (medium confidence) |
| `SetHealTarget`, `GetHealTarget` | stored per creature, read back while the target exists, else invalid. The original does not save it; ours does, so a restored world goes on exactly |
| `ActionSwitchWeapons` | PROVISIONAL: the core has no weapon sets; the action completes at once with no effect, counted (`routine_defaults`) |
| `SetFakeCombatState`, `CreatureFlourishWeapon` | the fake combat state (`World::in_fake_combat`): `GetIsInCombat` counts it unless its second argument is set, and the frontend draws the fighting pose; no rule reads it, and real combat ends it. No flourish is drawn |
| `SetCreatureAILevel`, `ResetCreatureAILevel`, `SetForceAlwaysUpdate`, `SetOrientOnClick`, `SetKeepStealthInDialog` | no-ops, counted in `routine_defaults` by name. The original stores a number no routine reads back; what its engine does with it is not known |
| `DisableMap` | the map screen and the small map stay shut until a script opens them; kept in the party table |
| `ChangeObjectAppearance` | a creature takes another `appearance.2da` row and shows its body; the head of a split body stays its own (provisional) |
| `RebuildPartyTable` | `specs/party.md`, ADR-0027 amendment 29 |
| `IsMeditating`, `SetInputClass`, `PlayOverlayAnimation` | no; taken and counted; taken and counted (nothing is drawn) |
| `ITEM_PROPERTY_DOORCUTTING`, `_DOORSABERING` | a hit with a weapon carrying the first takes every hit point of a door or placeable (`UseStats::door_cutting_hits`); the second does nothing. Only the plasma torch carries the first (64); no item carries the other |

## Not traits (read from content)

- The script routine table: each profile's own `nwscript.nss` (ADR-0009). KotOR II's extra routines appear as unbound in the binder report until handlers exist.
- MDL layout: the engine tag in each model's header (`specs/formats/mdl-mdx.md`).
- DLG fields (`Script2`, parameters, `Active2`, `Not`, `NodeUnskippable`): present or absent per file (`specs/dialogue.md`).
- 2DA tables and columns: `cotoroid-rules` loads by name and column label.

## Known open differences (K2 track, not yet modelled)

These are listed so nobody takes them for traits. Influence (modelled provisionally, `specs/party.md` section 17); prestige classes; Force forms and lightsaber forms (state and the Force-point routines modelled provisionally, `specs/powers.md` section 15; effects open); party "puppets" (modelled provisionally, `specs/party.md` section 18); the larger party table; the `nwscript.nss` dialect in `cotoroid-nsc` (KotOR I dialect today). Workbench and lab crafting and item breakdown are modelled provisionally (`specs/items.md` section 18; the swoop upgrade screen is not). The default player hook scripts (`PLAYER_HOOKS`) all exist in KotOR II content; whether KotOR II runs the same ones is not known.
