<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# What makes a good RPG interface: the evidence

Research of 2026-12-30. It feeds [UI_PRINCIPLES.md](UI_PRINCIPLES.md), which is the document to design from. This one says where each principle comes from and how far to trust it.

## 1. How to read this

**Kinds of evidence**, strongest first:

| Mark | Kind | What it can tell us |
|---|---|---|
| **M** | Measured study | What people did, in that study's setting |
| **G** | Platform or standards guideline | An agreed, testable number, rarely with a study behind it |
| **D** | Developer statement or patch note | What a team intended, or thought worth changing after release |
| **C** | Critic or design analysis | One informed person's experience |
| **P** | Player report or mod | That a need exists, not how common it is |

**How each source was checked:**

- ✔ The claim was confirmed against the source a second time, by a three-vote check or by opening it again.
- ○ One researcher opened it, mostly through a tool that summarises pages.
- † Seen in search results only. Nothing here rests on a † alone.

**What the evidence cannot do.** No study was found of a pausable party RPG's interface, of an RPG inventory, or of wheels on a gamepad stick. The measured work is on shooters, strategy games and office software. Applying it to our game is a judgement, and the principles say so where it matters.

## 2. Short answer

1. **Legibility is the best-supported topic and the most often failed.** God of War, Ghost of Tsushima, Cyberpunk 2077 and Rogue Trader all improved text size or contrast after release.
2. **No display style wins everywhere.** In measured tests a number in the world was best for ammunition and a number on the HUD was best for health.
3. **"Unobtrusive" can mean "unseen".** Veilguard's testers stopped noticing the top corners, and did not use a central combat mechanic.
4. **Controller and mouse need their own layouts.** Interfaces built for one and handed to the other are the most repeated complaint in the set.
5. **Inventories fail in the same way each time:** no sorting, key figures hidden behind a hover, no bulk actions. Patches and mods then add the same fixes.
6. **Players want the rules shown, in layers:** the result first, the breakdown on request, and a log that names its sources.

## 3. Games: what they got right and wrong

### Party RPGs

| Game | Right | Wrong, or fixed later |
|---|---|---|
| Baldur's Gate 3 | Controller interface rebuilt as wheels the player can rearrange; a light trigger pull peeks (D ✔ [1]) | Wheels grow unless trimmed, small icons on a pad (C ○ [2]). Patch 7: reactions are ticked and confirmed once, not refused one at a time (D ✔ [3]). Some spell tooltips were wrong (C ○ [4]) |
| Rogue Trader | Glossary links inside tooltips (D ○ [5]) | Patch 1.2 added inventory sorting and filters, effective as well as maximum range, a log that always names who did the damage, and stronger contrast for dialogue replies (D ✔ [5]) |
| Pathfinder: Wrath | Later added controller support, a better battle log and inventory search (D ○ [6]) | On console, menus over a real-time fight are very demanding (C ○ [7]) |
| Pillars of Eternity, Deadfire | Pausing fades spell effects so the field can be read; hover definitions for terms (D ✔ [8], ○ [9]) | The director put most combat complaints about the first game down to needless complexity that was hard to follow. The sequel slowed combat and tidied about 30 afflictions into a system (D ✔ [8]) |
| Divinity: Original Sin 2 | | A patch let players stop new skills filling the hotbar (D ○ [10]) |
| Dragon Age: Origins, Inquisition | Inquisition's shop toggles its two views the same way each time (C ○ [11]) | Inquisition on PC: tactical view built for pads, no queue of several orders (C ○ [12]). Four separate crafting benches, slow character switching with no clear order (C ○ [11]) |
| Dragon Age: The Veilguard | | A deliberately quiet HUD: testers missed the top corners and barely used combo detonations (D ✔ [13]) |
| Mass Effect | Legendary Edition added a junk flag, bulk selling and sorting (D ○ [14]) | Mass Effect 3's journal mixes finished and active quests and does not record progress (C ○ [15]) |
| Solasta | Clear options and optional visible dice (C ○ [16]) | |

### Story and open-world RPGs

| Game | Right | Wrong, or fixed later |
|---|---|---|
| Cyberpunk 2077 | Health and stamina appear when relevant (C ○ [17]). Update 2.0 reworked perks, journal and tooltips (D ○ [18]) | Launch: decoration in the same red as information, map hard to read, weak comparison, no bulk actions (C ○ [17]). Larger fonts, a larger HUD and less HUD decoration came as options in 2.1, three years after release (D ✔ [19]) |
| The Witcher 3 | Patch 1.07: weightless materials, a stash, a books tab that greys read books, and pinned recipes that mark ingredients in shops (D ○ [20]). The 4.0 map starts with fewer markers and an "All" switch (D ○ [21]) | All of those were missing at launch |
| Skyrim, Starfield | Browsing items as 3D objects (D ○ [22]) | Single-column lists, the model over half the screen, weight only on hover, Back leaving the whole menu (C ○ [23]). Starfield could not sort by value or weight; StarUI added it (C ○ [24]) |
| Fallout 4 | | A device frame that wastes space, hard-to-read font, buttons that change meaning, replies that do not predict the line (C ○ [25]) |
| The Outer Worlds 2 | Progression can be browsed for planning (D ○ [26]) | With no carry limit, one critic ended with 142 weapons (C ○ [27]): removing a limit does not remove clutter |
| Kingdom Come: Deliverance 2 | Strong period style | That style pushes information off the screen (C ○ [28]). Patch 1.2 shrank map icons and clarified the overload colour (D ○ [29]) |
| Disco Elysium | Checks show the odds before the player commits, the reply says what will be attempted, and red and white mark whether it can be tried again (D ✔ [30]) | |
| KotOR I and II | The journal was praised in its day (C ○ [31]) | Cluttered menus, several clicks to reach an item (C ○ [32]). The Switch port left 4:3 layouts in oversized boxes (C ○ [33]) |

### Rockstar and other action games

Good evidence on how much to show, on wheels and on prompts. They say little about parties or paused combat.

| Game | Right | Wrong, or fixed later |
|---|---|---|
| Red Dead Redemption 2 | Sparse HUD; the minimap can be enlarged, become a compass or go away (C ○ [34]) | One prompt searched a stranger's saddlebag by mistake; jumbled controls (C ○ [35]). Small text and subtitles that could not be resized (C ○ [36], [37]). Scrolling past unused guns in the wheel (C ○ [37]) |
| GTA IV, V, Online | IV's phone rings in the world but opens a clear 2D menu (C ○ [38]). Rockstar reportedly tried many replacements for the weapon wheel in GTA 6 and went back to it (C ○ [39]) | IV's constant phone calls are remembered as interruption (C ○ [40]) |
| Destiny | A free cursor on a pad allowed dense screens with tooltips. It took weeks of tuning: slowing over buttons felt right, snapping felt erratic (D ✔ [41]) | Copies of it are widely disliked (P ○ [42]) |
| God of War | Ragnarök rebuilt its interface with a larger minimum size, text up to XX-Large and separate icon size (D ✔ [43]) | The 2018 game's text patch still could not be read from a couch (C ○ [44]) |
| Ghost of Tsushima | Wind guides the player in place of a minimap, with the map still there (D ○ [45]) | Larger text for subtitles, objectives and prompts came in a patch (D ○ [46]) |
| Elden Ring | Sparse HUD praised for exploration (C ○ [47]) | Icons and effects poorly explained (C ○ [47]). A Recent Items tab and a map key came in patch 1.12 (D ✔ [48]) |
| Zelda: BotW, TotK | Only essential information, shown when needed (D ○ [49]) | One long list for fusing items; favourites wanted (C ○ [50]) |
| Diablo IV | Text sizes, coloured outlines, screen reader (D ○ [51]) | PC players found the menus shaped for controllers (P ○ [52]) |
| Dead Space | Health and ammunition shown on the character and weapon (D ○ [53]) | Pale holograms hard to read (C ○ [54]) |
| Star Wars Jedi: Survivor | | A 3D map that is hard to read, with no flat view (C ○ [55]) |

### The Star Wars look

The studio that made the screens for *Solo* aged its graphics with flicker and dirt, and worked to keep them from looking like a phone or a laptop (D ✔ [85]). This is about film sets, not usable interfaces, so it informs the look and not the layout. Our screenshots of the Ebon Hawk show the games' own version: solid blue screens with line drawings, rows of small lamps, and heavy frames.

### Strong visual style

| Game | Lesson |
|---|---|
| Persona 5, Metaphor: ReFantazio | Persona 5's early menus could not be read and were reworked. A separate layout for each menu is costly (D ○ [56]). The designer accepts that some players need a calmer option (D ○ [57]) |
| Clair Obscur: Expedition 33 | Interface scaling and clearer text reportedly came in patches (†) |

## 4. Studies

| Finding | Kind | Who and how far it carries |
|---|---|---|
| Of four kinds of information, no display type was best throughout. For ammunition, a number on the weapon won. For health, a number on the HUD won (76% escaped in time) and a HUD bar was worst (46%), though players preferred the bar [58] | M ✔ | 24 expert shooter players in the health test, on a 75-inch TV. The task had a fixed 20% threshold, which favours numbers. A bar with a number was not tested |
| Without the HUD, experts felt more immersed and novices did not [59] | M ✔ | 24 players, one shooter level. The main interaction just missed significance |
| What is on the HUD and where it sits both matter, and the effect differs by expertise and genre [60] | M ✔ | Abstract only. Shooters and strategy games |
| Interfaces drawn in the world did not raise involvement by themselves; players often preferred overlays for clarity [61] | M ○ | Interviews about Assassin's Creed |
| Marking menus: errors stay under 10% up to 8 items on two levels, or 4 items on four. Items on the vertical and horizontal axes are the most reliable [62] | M ✔ | 12 users, pen and mouse, not a gamepad stick |
| A one-level wheel took 17.6 s a trial against 19.7 s for a line of items. With submenus the difference was no longer significant [63] | M ○ | 18 players pointing a Wii Remote |
| When positions were shuffled, a grid beat a line and a wheel [64] | M ○ | 12 people, student work. Suggests wheels depend on stable positions |
| Menus that rearrange themselves were slower than fixed ones. Most people preferred menus they could arrange themselves [65] | M ✔ | 27 people, office software |
| A thumbstick pointed at about half the rate of a mouse (2.39 against 4.73 bits per second) [66] | M ○ | Small pilot |
| Of 116 game design principles, 48 told well-rated games from poorly rated ones, among them consistent controls and immediate feedback [67] | M ○ | 54 players' own reports. No RPGs |
| Ten game usability heuristics, from problems in reviews of 108 PC games [68] | M ✔ | Abstract only. Useful for reviews, not proof |
| In 23 RPGs, about two thirds of dialogue choices differed by what the line does. A preview that hides intent causes unwanted acts [69] | M ○ | 355 sampled choices. The advice on previews is argued, not tested |
| Timed choices felt immersive but stressful, and led to less thought [70] | M ○ | Interviews and 30 survey answers |

## 5. Guidelines with numbers

| Topic | Number | Source |
|---|---|---|
| Text size, body height as drawn | 18 px at 1080p and 36 px at 4K on PC; 26 px and 52 px on a TV | G ✔ [71] |
| Text scaling | To 200% of those sizes, with nothing lost and no scrolling in two directions | G ✔ [71] |
| Line length and spacing | 80 characters at most; line spacing 1.5 | G ✔ [71] |
| Contrast | 4.5:1 for text and for graphics that carry information; 3:1 for large text and for disabled text; 7:1 in a high-contrast mode. Measured at the worst spot | G ✔ [72] |
| Colour and sound | Never the only carrier of anything critical | G ✔ [73] |
| Subtitles | 40 characters a line, two lines, at least the sizes above | G ✔ [74] |
| Input | Remap everything; no required long holds, rapid presses or button combinations; pointer controls act on release | G ✔ [75] |
| Navigation | Same order and prompts everywhere; lists wrap, grids do not; two ways to find things in large sets | G ✔ [76] |
| Focus | Always visible and on screen; a dialog takes focus and keeps it | G ✔ [77] |
| Time limits | Timed on-screen text adjustable to at least 10 times its default | G ✔ [78] |
| Flashing | No more than about 3 flashes a second, or about 20% of the screen | G ✔ [79] |
| Pointer targets | 24 x 24 CSS px at least, or enough space around them | G ✔ [80] |
| Response | 0.1 s feels instant; 1 s keeps the train of thought; after 10 s show progress | G ○ [81] |
| Hover | Reveal after 0.3 to 0.5 s of rest | G ○ [82] |
| TV edge | Keep important content about 5% inside the screen | G ○ [83] |
| Learning | At most three new things at once; teach by doing; unattended messages may not be seen at all | C ✔ [84] |

## 6. Where sources disagree

| Question | The disagreement | Our reading |
|---|---|---|
| Hide the HUD? | Experts felt more immersed without it; Veilguard's players missed what was too quiet | Quiet by default, never for something that needs a decision, and the player's choice per element |
| Bar or number? | Players prefer bars, but did better with numbers | Show both. This pairing was not tested |
| Wheels or lists? | Wheels win when positions are fixed and lose when they move | Small wheels with fixed places, for a few frequent actions |
| Free cursor on a pad? | It worked for Destiny after long tuning; copies are disliked | Do not require one |
| Paraphrase or full reply? | Researchers say intent matters more than wording; critics and mods want the full line | Full line, plus a cue where its intent could be misread |
| Show checks and odds? | It informs, but some players distrust percentages or dislike seeing locked replies | Show by default, with settings |
| Carry limits? | Removing weight is praised, and also blamed for hoarding | Remove the chore, and still give tools to thin the pack |

## 7. What is missing

Where the research was silent, [UI_PRINCIPLES.md](UI_PRINCIPLES.md) proposes ideas of our own, marked "ours", each with a condition for dropping it.

- **Little or nothing found:** party frames, target panels, area previews, level-up previews and recommended builds, store screens, marking replies already chosen, and conversation logs.
- **Thin:** Avowed, The Outer Worlds 1, Final Fantasy XII and VII Remake, Clair Obscur, Horizon and Star Wars Outlaws, and GTA apart from its phone and wheel.
- **Not opened:** Federoff's heuristics, the full text of [60] and [68], and game UI books other than Celia Hodent's own articles.
- **Mods** show that a need exists. Nexus refused automated reading, so there are no download figures here.
- **Not answered anywhere:** whether a bar with a number beats either alone for a party of three, and how dense a list can be before larger text costs more than it gives. Both need a small test of our own.

## 8. Our interface today

Measured on 2026-12-30 from the colour and type settings and the Godot frontend's code, and from recent screenshots. No player tests were run, and Siloxide's code was only looked at briefly. Numbers refer to [UI_PRINCIPLES.md](UI_PRINCIPLES.md).

**Already in place:** full replies with a history, adjustable text size and backing in conversations; the queue shown for each member; hit chance with its parts; numbers beside health and Force bars; a wheel of eight; opening it pauses, optionally; a paused sign that can say why; the reach of grenades and area powers on the floor; inventory search, filters and comparison by member; prompts that follow the last device; undo and reasons at level-up.

| Gap | Principle | What we have now |
|---|---|---|
| The look is tidy but not distinctive | 1, 2 | Our judgement from screenshots: it could belong to many space games, and both games look the same |
| Small text is under the desk minimum | 4 | At 1080p, body text is 19 px and passes. `small` and `section` are 16 px and `caption` is 13 px, against 18 |
| No TV setting, and scale stops at 150% | 4 | At 150%, body text reaches 28 px and passes the TV minimum of 26. `small` (24) and `caption` (20) do not |
| Disabled text is too faint | 5 | 2.6:1 to 3.1:1, against 3:1 |
| No high-contrast or reduced-motion setting | 5, 3 | Siloxide has "Less motion" and "Fewer flashes" |
| Chosen and focused look alike without colour | 7 | Their colours differ by 1.07:1, so in greyscale only the fill separates them |
| Combat log cannot be filtered | 12 | One plain list mixed with other messages |
| A new power takes the first empty slot | 13 | Once per power, with no switch to stop it |
| Tooltips cannot be pinned or reached by controller | 17, 21 | Hover only; no delay setting |
| Holds have no alternative | 20 | The Force wheel must be held open |
| The store has no sort, filter or search | 22 | The inventory has them |
| The store compares for the leader only | 23, 26 | The inventory compares for the chosen member |
| No junk mark, sell-all-junk, lock, new or read marks | 24 | Not found |
| Quests cannot be tracked, and map markers cannot be switched | 25 | Not found |
| Conversations are forgotten | 28 | The history covers the current conversation only |
| Tutorials cannot be read again | 30 | Shown once per save |

## Sources

1. [Larian on the BG3 controller interface](https://blog.playstation.com/2023/09/05/how-baldurs-gate-3-adapts-its-expansive-rpg-gameplay-for-your-dualsense-controller/)
2. [RPGFan on BG3 on console](https://www.rpgfan.com/feature/baldurs-gate-iii-on-console-is-good-enough/)
3. [BG3 patch 7 notes](https://forums.larian.com/ubbthreads.php?ubb=showflat&Number=948592)
4. [PC Gamer on BG3 spell tooltips](https://www.pcgamer.com/games/baldurs-gate/baldur-s-gate-3-s-spell-tooltips-have-been-lying-to-you-for-potentially-months-though-if-you-ve-been-running-off-the-chance-to-hit-you-re-just-fine)
5. [Rogue Trader patch 1.2 notes](https://roguetrader.owlcat.games/news/en/38)
6. [Wrath of the Righteous Enhanced Edition](https://wrath.owlcat.games/news/65)
7. [Entertainium on Wrath on console](https://entertainium.co/?p=16156)
8. [Game Informer interview with Josh Sawyer](https://gameinformer.com/b/features/archive/2018/02/06/pillars-ii-director-interview.aspx)
9. [GameBanshee on a Deadfire developer stream](https://www.gamebanshee.com/news/120631-pillars-of-eternity-ii-deadfire-developer-livestream-interview.html)
10. [GamingBolt on a Divinity: Original Sin 2 patch](https://gamingbolt.com/?p=314720)
11. [Game Developer, The Menus of Dragon Age: Inquisition](https://gamedeveloper.com/design/the-menus-of-dragon-age-inquisition)
12. [Kotaku on Inquisition's PC version](https://kotaku.com/months-later-dragon-ages-pc-version-is-still-disappoin-1681031116)
13. [GamingBolt on Veilguard's UX](https://gamingbolt.com/dragon-age-the-veilguard-ux-designer-revealed-qa-teams-issues-with-figuring-out-combat-system)
14. [Gematsu on Mass Effect Legendary Edition](https://www.gematsu.com/2021/04/mass-effect-legendary-edition-details-gameplay-tuning-rebalancing-and-more)
15. [That Game's UX on Mass Effect 3's journal](https://www.thatgamesux.com/mass-effect-3-keeping-track-of-fetch-quests)
16. [RPGFan on Solasta](https://www.rpgfan.com/review/solasta-crown-of-the-magister/)
17. [Interface In Game on Cyberpunk 2077](https://interfaceingame.com/articles/cyberpunk-2077-ux-ui-critique/)
18. [Cyberpunk 2077 update 2.0](https://www.cyberpunk.net/en/news/49060/update-2-0)
19. [Cyberpunk 2077 update 2.1, accessibility](https://www.cyberpunk.net/en/news/49591/update-2-1-accessibility-features)
20. [PC Gamer on Witcher 3 patch 1.07](https://pcgamer.com/the-witcher-3-is-getting-a-very-large-update-in-version-107)
21. [VGC on the Witcher 3 next-gen update](https://www.videogameschronicle.com/news/the-witcher-3-next-gen-update-full-patch-notes/)
22. [Game Informer on Skyrim's menus](https://www.gameinformer.com/games/the_elder_scrolls_v_skyrim/b/xbox360/archive/2011/01/28/skyrim-menu-system-overhaul.aspx)
23. [That Game's UX on Skyrim](https://www.thatgamesux.com/skyrim-four-quick-thoughts-on-the-uis-usability) and [a repost of Schwarz's Skyrim analysis](https://yuting-jiang.blogspot.com/2011/10/3.html)
24. [Kotaku on StarUI](https://kotaku.com/starfield-pc-mod-inventory-starui-items-weapons-1850807995)
25. [Kotaku on Fallout 4's interface](https://kotaku.com/fallout-4s-user-interface-is-truly-terrible-1743826375)
26. [RPG Site interview on The Outer Worlds 2](https://rpgsite.net/interview/17785-outer-worlds-2-director-interview-respec-rpg-choice-consequences)
27. [Kotaku on The Outer Worlds 2's inventory](https://kotaku.com/outer-worlds-2-rpg-inventory-weight-encumbered-2000650641)
28. [TheSixthAxis on Kingdom Come: Deliverance 2](https://www.thesixthaxis.com/2025/02/03/kingdom-come-deliverance-2-review/)
29. [Escapist on its patch 1.2](https://www.escapistmagazine.com/full-patch-notes-for-kingdom-come-deliverance-2-update-1-2/)
30. [Disco Elysium devblog on active checks](https://discoelysium.com/devblog/2016/10/06/active-skill-checks)
31. [GameBanshee's KotOR review](https://www.gamebanshee.com/xdx8)
32. [GameGrin on KotOR](https://gamegrin.com/reviews/star-wars-knights-of-the-old-republic-review)
33. [PC Games on the Switch port](https://www.pcgames.de/Star-Wars-Knights-Of-The-Old-Republic-Spiel-35018/Tests/Review-Switch-Wertung-Deutsch-Termin-1383484/)
34. [ComicBook on RDR2's HUD](https://comicbook.com/gaming/news/red-dead-redemption-2-ps4-xbox-hud)
35. [Kotaku's RDR2 review](https://kotaku.com/red-dead-redemption-2-the-kotaku-review-1829984369)
36. [Can I Play That? on RDR2](https://caniplaythat.com/2019/02/19/deaf-game-review-red-dead-redemption-2/)
37. [Alexander Skogberg on RDR2's UX](https://alexanderskogberg.com/2018/12/ux-red-dead-redemption-2/)
38. [Game Developer on kinds of game interface](https://www.gamedeveloper.com/design/user-interface-design-in-video-games)
39. [TechRadar on GTA 6's weapon wheel](https://www.techradar.com/gaming/rockstar-spent-months-if-not-years-trying-a-million-different-things-that-would-replace-the-weapon-wheel-to-make-loadouts-more-realistic-in-gta-6)
40. [Ninja Refinery on GTA IV](https://www.ninjarefinery.com/retrospective-review-grand-theft-auto-iv/)
41. [Bungie's GDC 2016 talk on Destiny's interface, transcript](https://archive.org/stream/GDC2016Candland/GDC2016-Candland_djvu.txt)
42. [ResetEra thread and poll on free cursors](https://www.resetera.com/threads/i-hate-this-trend-of-uis-that-use-a-free-floating-cursor-on-console.337401/)
43. [God of War Ragnarök accessibility](https://blog.playstation.com/2022/05/19/god-of-war-ragnarok-accessibility-features-revealed/)
44. [Kotaku on God of War's text patch](https://kotaku.com/god-of-war-patch-increases-the-text-size-but-its-still-1825451101)
45. [Android Central interview on Ghost of Tsushima](https://www.androidcentral.com/ghost-tsushima-creative-director-interview)
46. [Push Square on Ghost of Tsushima patch 1.05](https://www.pushsquare.com/news/2020/07/ghost_of_tsushima_patch_1_05_adds_lethal_difficulty_easier_combat_setting_and_text_options)
47. [Kotaku on Elden Ring's UX](https://kotaku.com/elden-ring-ui-ux-user-experience-interface-fromsoftware-1848637410)
48. [Elden Ring patch 1.12](https://www.bandainamcoent.com/news/elden-ring-patch-notes-version-1-12)
49. [Translation of a talk on Breath of the Wild's interface](https://gist.github.com/idbrii/e39fe96279aa1670319bfa521d907399)
50. [Digital Trends on Tears of the Kingdom](https://www.digitaltrends.com/gaming/3-zelda-tears-of-the-kingdom-nitpicks/)
51. [Diablo IV accessibility](https://news.blizzard.com/en-us/article/23954932/combatting-demons-with-accessibility-in-diablo-iv)
52. [Diablo IV forum, UI feedback from PC players](https://us.forums.blizzard.com/en/d4/t/ui-feedback-pc-players-given-zero-love-in-design/9239)
53. [Game Developer on Dead Space's interface](https://gamedeveloper.com/design/video-designing-i-dead-space-i-s-immersive-user-interface)
54. [Design blog on Dead Space](https://www.iabdi.com/designblog/2022/3/18/h04cs7ub04vkmyfcs3t2krmfey5mc3)
55. [Gamepressure on Jedi: Survivor's map](https://www.gamepressure.com/star-wars-jedi-survivor/is-there-a-2d-map-in-the-game/z810b32)
56. [Push Square on Persona and Metaphor menus](https://www.pushsquare.com/news/2024/10/making-metaphor-refantazio-personas-immaculate-menus-is-really-annoying-says-director)
57. [PC Gamer on overstimulating menus](https://www.pcgamer.com/games/rpg/persona-and-metaphor-refantazios-ui-designer-is-open-to-accessibility-options-for-players-who-find-the-stylish-menus-overstimulating-that-is-something-we-understand-well-need-to-work-on-and-provide-in-the-future/)
58. [Peacocke et al. 2018, Entertainment Computing](https://www.yorku.ca/mack/ec2018.html)
59. [Iacovides et al. 2015, CHI PLAY](https://eprints.whiterose.ac.uk/id/eprint/130581/)
60. [Caroux and Isbister 2016, IJHCS](https://doi.org/10.1016/j.ijhcs.2015.11.001)
61. [DiGRA paper on Assassin's Creed interfaces](https://dl.digra.org/index.php/dl/article/download/514/514)
62. [Kurtenbach and Buxton, The Limits of Expert Performance](https://research.autodesk.com/app/uploads/2023/03/the-limits-of-expert.pdf_recyw5wL6ekPqcE4Q.pdf)
63. [Chertoff et al. 2009 on menus for games](https://www.cs.ucf.edu/~jjl/pubs/Chertoff_final.pdf)
64. [Student study of grid, line and wheel menus](https://pncaruana.github.io/docs/MenuEval.pdf)
65. [Findlater and McGrenere 2004, CHI](https://www.cs.ubc.ca/labs/edapt/papers/findlater2004.pdf)
66. [Study of game controller pointing, 2017](https://www.csit.carleton.ca/~rteather/pdfs/CHI2017_fitts_game_controllers.pdf)
67. [Desurvire and Wiberg, PLAY heuristics](https://ocw.metu.edu.tr/pluginfile.php/4129/mod_resource/content/0/ceit706_2/10/game_usability-_heuristics.pdf)
68. [Pinelle, Wong and Stach 2008, CHI](https://doi.org/10.1145/1357054.1357282)
69. [Rennick and Roberts, Game Studies 2025](https://gamestudies.org/2502/articles/rennick_roberts_improving_optionality)
70. [Study of timed choices](https://eprints.whiterose.ac.uk/id/eprint/216481/14/1-s2.0-S0747563224002929-main.pdf)
71. [XAG 101, text display](https://docs.xbox.com/build/game-principles/accessibility/xag-deep-dives/xag-101-text-display)
72. [XAG 102, contrast](https://docs.xbox.com/build/game-principles/accessibility/xag-deep-dives/xag-102-contrast)
73. [XAG 103, additional channels (archived copy)](https://learn.microsoft.com/en-us/xbox/accessibility/xbox-accessibility-guidelines/103)
74. [XAG 104, subtitles](https://docs.xbox.com/build/game-principles/accessibility/xag-deep-dives/xag-104-subtitles-captions)
75. [XAG 107, input](https://docs.xbox.com/build/game-principles/accessibility/xag-deep-dives/xag-107-input)
76. [XAG 112, navigation](https://docs.xbox.com/build/game-principles/accessibility/xag-deep-dives/xag-112-ui-navigation)
77. [XAG 113, focus](https://docs.xbox.com/build/game-principles/accessibility/xag-deep-dives/xag-113-ui-focus-handling)
78. [XAG 116, time limits](https://docs.xbox.com/build/game-principles/accessibility/xag-deep-dives/xag-116-time-limits)
79. [XAG 118, photosensitivity](https://docs.xbox.com/build/game-principles/accessibility/xag-deep-dives/xag-118-photosensitivity)
80. [WCAG 2.2](https://www.w3.org/TR/WCAG22/)
81. [Nielsen Norman Group on response times](https://www.nngroup.com/articles/response-times-3-important-limits/)
82. [Nielsen Norman Group on hover timing](https://www.nngroup.com/articles/timing-exposing-content/)
83. [Android TV layout guidelines](https://developer.android.com/design/ui/tv/guides/styles/layouts)
84. [Celia Hodent on the gamer's brain and onboarding](https://celiahodent.com/gamers-brain-ux-onboarding/)
85. [StarWars.com interview with BLIND on the screens of Solo](https://www.starwars.com/news/blind-ltd-solo)
