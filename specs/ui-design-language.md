<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# Cotoroid UI design language

How Cotoroid's interface looks, in both games. What a screen must achieve is in [docs/UI_PRINCIPLES.md](../docs/UI_PRINCIPLES.md), and where the two disagree the principles win.

**Decision (2026-12-31).** This replaces the design language of 2026-11-02. It is taken from three screens drawn and chosen as the reference: the **inventory**, the **conversation** and **combat**. Cotoroid still has one modern GUI, drawn by us. Content supplies the words, icons, portraits, models and sounds, not the layouts.

**Status: built in the Siloxide frontend, for every screen of both games (2026-12-31).** The Godot frontend still draws the earlier look, from the values in `frontends/godot/scripts/ui_kit.gd`, and its tests hold screens to that. Section 11 says how a frontend is changed over. Section 13 lists what is still open.

Presentation only: nothing here changes who decides an outcome. Screens show what the core's queries answer, and send commands the core can refuse.

## 1. Character

**An instrument panel built round a person.** The original games drew a background with shaped openings, and set the controls into them. We do the same with our own drawing: a lit display fills the screen, its curves divide it into bays, and each group of controls sits in a bay of its own.

What makes it ours:

1. **One circle.** Panel edges, bars and frames are arcs of a few concentric circles, not separate curves (section 4).
2. **Light behind the controls, dark behind the subject.** The lit display lies under the panels. The character, or whatever the screen is about, stands in a dark bay.
3. **The subject comes first.** It has room round it, and nothing overlaps it.
4. **One highlight colour a game**, and it only ever means "this one".
5. **The same shapes in both games, in different light**: blue and gold in KotOR I, green and yellow in KotOR II.

The background is drawn, so it uses no game textures. The game's own art is for things: item models, icons and faces.

## 2. Colour tokens

A screen names tokens, never raw colours. The game being played picks the column. Two digits after a colour are its opacity in hexadecimal.

| Token | KotOR I | KotOR II | Used for |
|---|---|---|---|
| `LIT_1`, `LIT_2`, `LIT_3` | `#1573C8`, `#0C589F`, `#083A70` | `#128069`, `#0A5D4A`, `#063E31` | The lit display, from the middle outwards |
| `BAY_1`, `BAY_2`, `BAY_3` | `#0A2547`, `#04102A`, `#020614` | `#07352A`, `#021A13`, `#01100B` | The dark bay, from the middle outwards |
| `CRESCENT` | `#0D4F8C` | `#095A46` | The solid sliver along a bay's edge |
| `PANEL` | `#03122B` B3 | `#021B13` B3 | Panels over the lit display |
| `CELL` | `#030F27` D6 | `#01160F` D6 | Tiles, rows and slots |
| `HUD` | `#030F24` ED | `#01140E` ED | Panels over the game world |
| `PLATE` | `#020A1A` DB | `#010D09` DB | Behind subtitles and loose text over the world |
| `LINE` | `#4FA9E0` | `#45B896` | Every outline |
| `KEY` | `#020C1F` | `#01130D` | Key caps, number badges |
| `TEXT` | `#F4FBFF` | `#F3FFFB` | Names, values, reading text |
| `TEXT_2` | `#D3EBFD` | `#CDF5E8` | Secondary lines |
| `LABEL` | `#B4DAF5` | `#A9E8D5` | Labels, headings of small panels, tabs at rest in KotOR II |
| `HIGHLIGHT` | `#FFA400` | `#FFE05C` | The current choice |
| `ON_HIGHLIGHT` | `#231500` | `#241A05` | Text on a filled highlight |
| `CHOSEN` | `#3A2600` | `#45430E` | Fill behind a chosen row or slot |
| `VITALITY` | `#FF6558` | `#FF6E5F` | Health, the player's and enemies' |
| `FORCE` | `#7FDCFF` | `#86F5D3` | Force |
| `DARK_SIDE` | `#FF7870` | `#FF7C74` | What belongs to the dark side: the heading, the frames and the lines between its powers |
| `LIGHT_SIDE` | `#A8D8FF` | `#9CD4FF` | The same for the light side |
| `TRACK` | `#01081A` | `#010D09` | The empty part of a bar beside the dark bay |
| `TRACK_HUD` | `#0F2C52` | `#0C3A2D` | The empty part of a bar on a `HUD` panel |
| `BETTER`, `WORSE` | `#7DFF95`, `#FFAB9F` | `#CEFF8C`, `#FFB5A8` | A comparison, always with an arrow and a word |

Rules:

- **The highlight means "this is the chosen one", everywhere**: the current tab, person, item, target, action and reply, and the one main button of a view. It is never decoration, and no screen has a second highlight colour.
- **Colour is never the only signal.** Pair it with a shape, a word or a number.
- **Contrast is measured at the worst spot**: at least 4.5:1 for text and for graphics that carry information. The table meets it: on a panel over the brightest part of the display, and on `HUD` and `PLATE` over pure white, every text and highlight colour is 6.7:1 or better and `VITALITY` 4.6:1 or better. `VITALITY` is at least 4.6:1 against either track.
- Text does not sit straight on the lit display.
- The computer terminal keeps its phosphor colours, each a named constant.

## 3. Type

Saira for all interface text, Saira Italic for words the player says in the record of a conversation (*proposed*), and JetBrains Mono only for the computer terminal. Figures are tabular, so numbers in a column line up.

Everything is written in sentence case. There are no capitals for style and no wide letter spacing.

**Everything scales with the window height.** The unit is

`u = floor(max(height / 54, F) x S)` px, at least 8, where

- `height / 54` has **no upper cap**: 13 at 720p, 20 at 1080p, 26 at 1440p, 40 at 2160p, so a 4K screen gets the same proportions as 1080p, only sharper;
- `F` is the floor, 10 px (reached only by a window under 540 px tall). For a window that does not fill the screen, `F` is raised to `10 x D`, where `D` is the desktop's display scaling (Windows DPI / 96, or the platform's screen scale; 1 to 3), but never past `height / 40`, so a small window on a high-DPI desktop stays as legible as the desktop's own text without overflowing;
- `S` is the player's **Interface scale** (Settings, Graphics page: 75%, 85%, 100%, 115%, 130% or 150%; default 100%). It is a frontend setting (`graphics/ui_scale` in the Godot settings file), not part of a save, and applies at once: `ui_kit.gd set_player_scale` re-applies every adopted screen and tells the screens that lay themselves out on the window's size.

So 720p at 150% is 20 (the same as 1080p at 100%) and 4K at 75% is 30. Width never changes the unit. Sizes, gaps and tiles are multiples of `u`, never fixed pixels; a size computed from `u` by hand is recomputed whenever `u` changes. A panel whose content can outgrow the window at the smallest size (720p at 150%) scrolls or wraps; it never clips. Tooltips and hover cards are kept inside the window. `unit_for(height, scale, os_scale)` is the pure function; `smoke/ui_gallery.tscn` checks every screen at each size and scale.

| Role | Size | Weight | Used for |
|---|---|---|---|
| `person` | 3.0u | 650 | The name of the character the screen is about |
| `title` | 2.0u | 650 | The title of a list or page |
| `value` | 2.0u | 700 | A big number, such as vitality |
| `line` | 1.5u | 500 | The spoken line in a conversation |
| `item` | 1.25u | 600 | An item's name on a tile |
| `heading` | 1.2u | 600 | The heading of a small panel, a tab |
| `body` | 1.1u | 500 | Reading text, rows, buttons |
| `small` | 1.0u | 500 | Labels, secondary lines, hints |
| `mark` | 0.9u | 600 | Key caps, number badges. Nothing is smaller |

`mark` is 18 px at 1080p, which is the smallest the principles allow at a desk.

- Reading text is at most 80 characters a line. A subtitle is about 60, and two or three lines high.
- Wrapped lines are balanced, so that no line holds one word.
- Long names wrap to two lines on a tile and shorten with an ellipsis in a row. Before a word is broken or cut, the letters get smaller, down to about two thirds.
- A scroll bar keeps `0.6u` away from what it scrolls.

## 4. Shape

**The circle.** With `H` the window's height, the middle bay is cut by two circles. Each has its centre at half height, `0.45H` beyond the middle of the screen on the far side of the edge it draws. Everything beside the bay is an arc round the same centre:

| Arc | Radius |
|---|---|
| Edge of the dark bay | `0.81H` |
| Panels beside the bay | `0.87H` |
| Panels in the bottom corners in combat | `0.92H` |

- The gap between two neighbouring arcs holds the crescent and the character's curved bars. It is the same width all the way round.
- A panel that touches the bay takes its slanted edge from the circle. Its other edges are straight, and only the outer corners of a whole group are rounded, by about `1.5u`. Tiles within the group meet with square corners and a gap of `0.4u`.
- **Outlines** are `0.1u` wide in `LINE`. The chosen thing's outline is `0.15u` to `0.2u` in `HIGHLIGHT`.
- **Bars are curved** where they stand beside a figure or a face, and straight over an enemy:
  - beside the character: along the bay's edge, vitality on the left and Force on the right;
  - round a portrait: two short arcs, vitality on the left and Force on the right;
  - over an enemy and in the target panel: a plain straight bar. The one over an enemy gets smaller with the distance as the enemy does, between `1.8u` and `5u` wide.
- **People are circles.** A face is centred in its circle and fills most of it.
- No drop shadows, no glow, no scan lines, and no ornament that looks like a control.

**Wide screens.** Pages and the controls of a fight use the whole width of a screen up to 2.4 times as wide as it is high, which fills one of 21:9. On a wider one they keep to that much in the middle, and the lit display or the game world fills the rest.

**Small and narrow windows.** A window is *tight* when it is less than `44u` high, such as 1080p at an interface scale of 150%, and *narrow* when it is less than 1.7 times as wide as high.

- In a tight window the bay gives way first: a list covers it, with its card beside the list in place of below. Lists drop the columns that matter least, and tiles have one line for a name.
- In a narrow window the vitality and Force figures stand one below the other, and the explanation of a setting goes below the settings.
- Where the top strip has no room for all of its tabs, it names the open page between the two arrows, or shoulder buttons, that turn to the next.

## 5. Control states

Every interactive control has all of these, and looks the same on every screen:

| State | Look |
|---|---|
| Rest | `CELL` fill, `LINE` outline, `TEXT` |
| Hover | A slightly lighter fill |
| Focus (keyboard, controller) | A thick `HIGHLIGHT` outline; on a filled highlight, a `TEXT` outline |
| Chosen | `CHOSEN` fill, `HIGHLIGHT` outline and text |
| Main action | Filled `HIGHLIGHT` with `ON_HIGHLIGHT` text. At most one in a view |
| Unavailable | Icon and text dimmed, still readable at 3:1. It can be pointed at, and says why |

Focus and chosen are different things and can be on different controls: focus is always the thicker outline.

## 6. Screen types

### A. Workspace: a place the player goes

Character, level-up, inventory, journal, map, store, upgrade bench, party selection, galaxy map, Pazaak and the bar picker.

- **Background:** the lit display covers the window. Thin rings and lines cross it faintly, all round the same centre.
- **Top strip:** the tabs of the main screens on the left, credits on the right. With a controller the shoulder buttons stand at both ends of the tabs, and Settings is one of them.
- **Bottom strip:** key hints on the left, messages and refusals on the right.
- **Between them:** a dark bay for the subject and panels in the spaces round it.
- Opening holds the clock. Esc goes back one level, then closes.

**The inventory is the pattern.**

| Place | What is there |
|---|---|
| Middle bay | The character, whole, turned a little, with space above the head and below the feet. Vitality and Force figures at the top corners, their curved bars down the sides |
| Left | Name and level; the two weapons as wide tiles with their damage; the party at the bottom |
| Right | The seven worn items as tiles in two columns, and the button that opens the pack as the eighth |

**Choosing an item for a slot** keeps the character on screen. The bay slides to the left and gets slimmer, so that both of its bars stay whole, and the character's name stands over them. A list takes the right, and the character holds the item pointed at.

- A row is one line, `2.5u` high, with a column for each thing worth comparing. For weapons: **Hands** (Both hands, One hand, or Off hand for what is light enough for the left), **Damage**, **Average**, **Critical** and **Against now**. For other gear: what it does, in words.
- The card below the list says what it is about: **In use now** or **Chosen**. It shows **In use** beside **With this**, line by line, and one main button that says what it replaces. The thing's 3D model is beside its words, and its icon where there is no model. Armour that the character cannot wear is shown on someone in the party who can.
- For a hand, the head of the list has the **families of weapons** to choose from, each with its count: Lightsabers, Melee, Pistols, Rifles, Heavy. Only those that are there are named, and none if all are of one. In a small window they have a line of their own.

**The whole pack** is a list first, so nobody stands there. It has three columns: the kinds with their counts and the party on the left, the list from top to foot in the middle (15 rows at a time), and the chosen item on the right with its model, its numbers against those in use, and the main button. Page Up, Page Down, Home and End go through the list. Choosing a kind puts the arrow keys on the list. Under Weapons, once chosen, are their families. Where the kinds stand in one line, as in a store or a small window, the families take the place of the other kinds, and All leads back.

**About someone.** The name stands over the model, and below the feet is a curved scale from the dark side to the light side with a mark where they are. Everyone is drawn at one scale, so a tall companion looks tall. The page of the character has the abilities on the left and the defence, the attack, the saving throws and all eight skills on the right. Ranks, bonus and total of a skill are columns, as base, modifier and score of an ability are. The page of the powers has the list on the left and what the chosen one does on the right, and no skills.

**The party** stands side by side, with name, level, vitality and Force over each and the buttons for the behaviour in a fight below, under that heading and with a line that says what the chosen one does. Where a party is chosen, those who come along stand in three places, each with a **Remove** button unless the story wants them, and the companions are in one row below. Nobody is shown before all of the first ones can be, so that they don't come one after the other.

**What leads to what.** Feats and powers are a board of chains, each from the left to the right with arrows between. Known is filled and has a tick, what can be chosen has an outline, the chosen one has the highlight, and the rest is faint and says in its tooltip what it needs. Powers are in three groups: dark side, universal, light side, in their colours. The board takes the place of the model. What the one that is pointed at does stands below it or beside it.

**No scroll bars where it can be helped.** At 100% the pages about someone and the steps of a level fit without one, except the longest lists of powers and feats.

**A workspace whose subject is not a person** puts its subject in the bay instead: the map, the chart of the galaxy, the item on the bench. The journal and the message log have none, and are panels on the lit display. So are the settings, the mods and the setup.

**From a list to what can be done.** The buttons of the card stand apart from the list, so the focus needs a way between them. Pressing a row, or going right from it, leads to the card's main button; left or up leads back to the same row.

### B. Stage: the character is the subject

Character creation, and later anything of the same kind. The dark bay widens to most of the window, and the controls sit in panels at its sides, following the same circles. Title at top left, main action at bottom right, hints at bottom left.

### C. Modal and overlay

- **Modal:** pause menu, save and load, settings, confirmation, death, locks. The world dimmed by 60%, one `HUD` panel in the middle on a rounded piece of the lit display, which shows as a border round it and between its parts. Focus on the first safe action.
- **Overlay:** the display while playing, conversations, combat, toasts, loading. Panels keep to the edges, never the middle of the view, and hide when a screen opens.

**Conversation.** The scene matters more than the interface, and shots were not framed to leave space for it.

- While someone speaks, only their name and the line show, on `PLATE` near the bottom.
- When it is the player's turn, one slim panel rises from the bottom edge, `54u` wide at most, just tall enough for its replies. The line moves up to sit above it.
- Each reply is a full sentence with its number. One that was given before is grey, with its tag.
- A subtitle has letters of one size, `1.3u`, whatever is said. A long line has more lines, never smaller letters.
- **What the game puts in brackets is not speech** and never looks like it. A check, such as Persuade or Treat Injury, is an outlined tag before the answer, without a number. Persuasion is gold, a lie or a threat red, a Force power has the colour of the Force, machines are green, and everything else is in the colour of labels. An instruction after an answer is smaller and in the colour of labels. A whole line of that kind, such as what someone does, has a panel of its own in place of a subtitle. The brackets themselves are left out of all three.
- Bottom left: **What was said**, which opens the record on the side away from the speaker. Bottom right: **Skip** or **Choose**.
- The panel lets nothing through, so the edge of a black bar is not seen in it. A setting makes it lighter.
- The panel never covers the speaker's face. In a wide scene it may lie on the lower black bar.
- **A computer fills the window.** Nothing of the area is seen round its screen, but the console that the screen belongs to, drawn after the one that stands in the area: pale steel with a strip of lamps, switches on the right and two wings with lit panes, or a bowl of carved stone for those of the Rakata. It has the same colours in both games, and nothing of it can be used. Only what a camera of the area sees is shown, on a monitor above the screen. The lamps change slowly, and stand still with Less motion (`talk/console.rs`, `console.wgsl`).
- **What was said** takes the place of the replies while it is open.
- What is said takes at most 17% of the height and the replies at most 24%, at any size of the letters; the rest is scrolled to. A line of more than 130 letters, and any line over replies, is set smaller.

**Combat.** Two states, and the difference between them is plain at a glance.

| | Running | Paused |
|---|---|---|
| Frame | None; the panels stand on the picture | The lit display closes in at the top and bottom, its edges arcs |
| Top centre | The target: name, health, chance to hit, damage | The same |
| Top left | | **Last round**: what happened, one short line each |
| Top right | | **What it is doing**: about the target only |
| Lines | | From each companion on screen to their target |
| Bottom | The party, the plan, the actions, the quick items | The same, in the same places |
| The word by the pause key | **Running** | **Paused**, in the highlight colour |

- **The bottom row.** The panels in the two corners are as wide as each other, and as wide as the party or the quick items need. The plan and the actions have all the room between them, with the same gap on both sides. On a wide screen the members, the quick items and the actions stand further apart. With large letters the display closes in as far as the panels go, so that none of them reaches into the picture.
- **Over the enemies.** Enemies have no letters or numbers of their own, so any number of them can be shown.
  - The target has a pointer in the highlight colour and a larger health bar.
  - The player's planned actions stand over whom they are aimed at, as icons in order, each with its number in the plan. The one happening now has a highlight rim.
  - A companion's action stands on their line. When the companion is off screen, it stands over their target with their face on it.
  - Everyone else has a thin health bar and nothing more.
  - Pointing at an action in the plan lights up whom it is aimed at.
- The small map gives way to the fight. Any pause closes the display, also without an enemy.
- **What it is doing** has three lines: whom the enemy is attacking, with their face; the effects on it; and the sum behind the chance to hit. Passing effects come first with the time they have left. Permanent ones, which mostly come from equipment, follow as **Always: …**. The player can open the full sum with one key.
- **The party** is always at the bottom left: a circle each, with the two arcs, their vitality in figures and what they are doing.
- **The plan** shows the current action with the round running round it, then up to four orders ([ADR-0047](../docs/adr/0047-combat-orders.md)). Every action keeps its place and its key.

## 7. Components

All come from the kit, so a screen never draws its own.

| Component | Spec |
|---|---|
| Panel | `PANEL` or `HUD` fill, one outline, edges from section 4 |
| Tab | Text in the top strip. The current one has a highlight outline and text |
| Button | `CELL` fill, `LINE` outline. It names its action |
| Main button | Filled highlight. May carry a second, smaller line that says what it does |
| Item tile | The slot's name at the top, the item's 3D model in the middle, its name at the bottom. The model fills about 85% of the space |
| Empty slot | The same tile with a line icon of what goes there. Line icons are for empty slots only |
| List row | Picture, name, then the columns, all in one line. In a tight window a second line under the name says what has no column. Chosen: `CHOSEN` fill and outline |
| Column heading | Sorts when pressed; the sorted one is in the highlight colour with an arrow |
| Number to change | An arrow to the left with a minus, the number in a box, an arrow to the right with a plus, everywhere. What a step costs is said once, over the rows or in a column of its own |
| Board of chains | See "What leads to what" in section 6 |
| Filter | A word and a count. The one in use has a highlight outline |
| Comparison | **Now** and **With this**, and the difference with an arrow and a word |
| Portrait | A circle with the two arcs, the name below. The current person has a highlight ring |
| Action slot | Icon and key. Chosen: outline and fill |
| Order | A disc with the action's icon and its number in the plan |
| Wheel | A ring of `HUD` panels round the stick, with the name and cost in the middle. Chosen: a tint of the highlight and its outline |
| Quick item | A slot with how many are left, the icon and the key, one below the other, and over it what it is for in a word. The order is fixed: Heal, Shield, Stim, Grenade, then Stealth. Antidotes are with Heal. While a droid leads, what is built into it follows Grenade. Mines are laid from the pack. Where a slot would be too narrow for its word, they are tiles in two rows |
| Key hint | The key on a `KEY` cap, then the action. Names come from the key map |
| Tooltip | A `HUD` panel over the control: name, cost, what it does, what choosing it replaces. Never the only place for needed information |
| Empty list | One line in the list's place that says so |

### Pictures and models

Show the real thing wherever the game has one, and always where the player is choosing between things.

| Thing | Picture |
|---|---|
| A worn item or a weapon in hand | Its 3D model. Weapons lie level, blade lit |
| An item in a list | Its model or icon |
| Action, power, feat, skill, class, planet, quick item | The game's own icon. A plain attack shows the weapon in hand |
| A party member | The 3D model where they are the subject, else their face in a circle |

Where a thing has no picture, leave an empty space of the same size, so that names stay in one column. Pictures come from the player's own copy of the game while it runs and are never committed.

## 8. Motion and sound

| What | Time |
|---|---|
| Hover, tooltip | 0.12 s |
| A panel or subtitle moving, the bay sliding | 0.3 s, fast at first and then easing |
| The frame closing in on a pause | 0.4 s, the same way |

- Input counts at once. No animation delays it, and nothing bounces.
- Time moves something only where time is the message: the round running round the current action.
- With reduced motion chosen, things appear in place. Siloxide has that setting ("Less motion"); the Godot frontend needs one.
- Buttons use the game's GUI sounds where a world is available (`gui_sound`: `Entered_Default`, `Clicked_Default`), through one kit call. A missing sound is silent.

## 9. Words

- Buttons name the action: **Save**, **Travel**, **Equip**. Avoid **OK** and **Yes**.
- Say what happens, not only its name: **Replaces Lightsaber**, **Next free item after this round**.
- A health bar speaks for itself; it gets no comment such as "badly hurt".
- **What an item does is said in few words, the number first:** "+2 Strength", "Resists 10 cold and fire damage", "Only for humans". Properties that say the same of different things share a line, and what the figures beside it show is left out (`item_effects.rs`).
- The player never sees internal names: no resrefs, NPC numbers, tags or row ids. Debug text stays behind the debug toggles.
- Game text comes from the talk table. Interface words are ours, and short.
- A refusal shows the core's reason, in `WORSE` with a sign, in the same place each time: the bottom strip of a workspace, under the buttons of a modal, beside the plan in combat.

## 10. Input

- Everything works with the mouse, with the keyboard and with a controller. Focus is always visible, and a screen opening focuses something sensible: never the button that closes it.
- Esc always goes back one level, then closes.
- Key names shown anywhere come from the key map, so they follow rebinding, and they change to controller buttons when a controller is in use.
- What a pointer shows on hover, focus shows too.

## 11. Conformance, and getting there

`crates/cotoroid-godot/tests/ui_conformance.rs` reads the scripts and fails when a screen breaks a checkable rule: its own `StyleBoxFlat`, a raw colour outside a named-constant allowance, or a screen script that does not use the kit. `smoke/ui_gallery.tscn` opens every screen against a stand-in world at each window size (by default 1280x720, 1920x1080, 2560x1440, 3840x2160, 2560x1080, 1920x1200 and 5120x1440) and Interface scale (`--scales=`, by default 100%, plus 720p at 150% and 2160p at 75%) for screenshots, and checks no control runs outside the window. `smoke/ui_unit.tscn` checks `unit_for` headlessly.

Neither checks the look described here yet. In the Siloxide frontend, its `gallery` example takes pictures of the screens with the real games behind them, and `playtest` plays all of them with the mouse, a gamepad and the cursor (its [README](../frontends/siloxide/README.md)). Its tests open the pages at several window sizes and scales and look for what leaves the window.

A frontend is changed over in this order:

1. **The kit:** tokens for both games, type roles, panels with circular edges, bars, portraits, the lit display. Tests check the tokens' contrast against the figures in section 2.
2. **The three reference screens:** inventory, conversation, combat.
3. **Every other workspace, then modals and character creation.**

Until a screen is converted it keeps the earlier look whole. No screen mixes the two. Both frontends follow this spec.

**What combat needs from the core.** Its effects and its chance to be hit already reach the interface for any creature (`active_effects`, `attack_preview`). Whom an enemy is attacking is in `Query::CharacterStatus`, which the Siloxide frontend shows and the Godot adapter does not pass on yet. That a reply ends the conversation is not known to the interface, so nothing says it yet. Which power an enemy is using is in no view: until a protocol change adds it (AGENTS.md rule 9), the panel says that it is using a power, and on whom.

## 12. Not in this spec

- A classic GUI, or original-style `.gui` parsing.
- The website.

## 13. Open questions

1. **Action icons.** The game's own icons stay for now. A redraw comes later and has to keep their character; plain line art was tried and rejected.
2. **Large fights.** The labels were tried with six enemies. If more get crowded, the thin bars of unhurt enemies go first.
3. **Who needs help.** Red arcs always look red. A person in danger needs to stand out at a glance (principle 14) without words.
4. **Larger text.** The principles ask for text at twice the desk size with nothing cut off; Interface scale stops at 150%. At 150% on a 4:3 screen, names on the tiles are cut short.
5. **The Godot frontend** has none of this yet.
