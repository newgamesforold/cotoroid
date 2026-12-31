<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# Interface principles

**Status: accepted, 2026-12-30.** These say what a good Cotoroid screen must achieve, in either frontend. They do not say how: shapes, colours, layouts and components belong to the design language, [specs/ui-design-language.md](../specs/ui-design-language.md), which can change while these stay. The evidence is in [UI_RESEARCH.md](UI_RESEARCH.md), with a comparison of our screens today.

## How to use them

Each principle has a **Check**, a question or test to put to a finished screen or a sketch. When two principles pull apart, the earlier question wins:

1. **Can the player read it?**
2. **Can they tell what is happening and what they can do?**
3. **Can they do it quickly, with the device in their hands?**
4. **Does it feel like this game?**

The order settles conflicts. It does not make the fourth question optional: a screen that works but could belong to any game is not finished.

**Support** says how firm the ground is:

- **Strong:** published guidelines, or several independent sources that agree.
- **Fair:** one good study, or several developers and critics with the same experience.
- **Ours:** our own idea, where the research was thin or silent. Each one says what would make us drop it.

No study covers a pausable party RPG, so even strong principles need trying on our own screens.

## Identity

**1. Unmistakably ours.** Support: ours.
Any part of the interface can be recognised without its title. That comes from a few distinctive choices made everywhere, not from adding ornament.
*Check:* mix a cropped piece of our screen with pieces from other space games. Can people pick it out?
*Drop it if* being distinctive keeps costing clarity.

**2. It belongs to its world.** Support: ours.
The interface feels as if it comes from the place and time of the story, in its look, words, sound and motion. It draws on this setting, not on science fiction in general or on the devices of today. Where the two games differ in mood the interface may follow, and it still works the same way in both.
*Check:* put another space game's words on the screen. If nothing feels out of place, it does not belong to our world yet.
*Drop a detail if* the player has to know the setting to understand it.

**3. Style serves use.** Support: fair.
Character never makes a screen harder to read, slower to use or easier to misread, and players who need a calmer version can have one.
*Check:* take the decoration away. If the screen becomes easier to use, the decoration was in the way.

## Reading

**4. Readable from where the player sits.** Support: strong.
Text suits the viewing distance, at a desk or across a room, and the player can make it larger without losing anything.
*Check:* the smallest letters as drawn are at least 18 px high at 1080p for a desk and 26 px for a TV, and can grow to twice the desk size with nothing cut off.

**5. Clear against anything.** Support: strong.
Text and symbols stand out from whatever is behind them, at the worst moment and not on average.
*Check:* at least 4.5:1 for text and for graphics that carry information, and 3:1 for large or disabled text, measured at the worst spot.

**6. Comfortable to read at length.** Support: strong.
This is a game of long conversations, so long text is set for reading and not to fill the space.
*Check:* no more than 80 characters a line on the widest screen, and 40 in subtitles, two lines at a time.

**7. Nothing speaks through one channel only.** Support: strong.
No colour, picture or sound is the only carrier of something the player needs.
*Check:* use the screen in greyscale, then with the sound off. Is anything lost?

## Attention

**8. The form fits the question.** Support: fair.
A rough judgement needs a shape, a threshold needs an exact number, and a place needs to be shown in the world. Everything on screen helps with some decision.
*Check:* name the decision each element serves. If there is none, remove it.

**9. What needs a decision comes to the player.** Support: fair.
Urgent things appear where attention already is. Players should not have to patrol the edges of the screen.
*Check:* mid-fight, ask what just happened. If they missed it, it was in the wrong place.

**10. Quiet by default, never hidden.** Support: fair.
Show what matters now, keep the rest one step away, and let players decide how much they see.
*Check:* can everything that is hidden be brought back with one action?

## Combat

**11. A pause explains the fight.** Support: fair.
Pausing is for thinking, so the paused screen shows who is doing what, what comes next and who is in danger.
*Check:* pause at a random moment. Can someone who was not watching describe the fight in ten seconds?

**12. The rules are open, in layers, and true.** Support: fair.
The result comes first, the reasons on request, and a record afterwards. Every figure is the one the game really uses.
*Check:* trace any number to its parts. Do the preview, the explanation and the record agree?

**13. The player's arrangement is theirs.** Support: strong.
Nothing the player has learned to reach moves by itself. Good defaults mean that nobody has to arrange anything.
*Check:* level up, change leader and reload. Is every ability where it was?

**14. The party reads as one picture.** Support: ours.
Three people are one situation. When all is well the display is calm, and whoever needs help stands out before anything is read.
*Check:* show the screen for one second. Can the player say who needs help?
*Drop it if* it pulls the eyes away from the fight.

**15. Consequences come before commitment.** Support: ours.
The player sees what an order will do, whom it could reach and what it replaces before giving it. Where the outcome cannot be known, we say so and promise nothing.
*Check:* compare the preview with what happened. They never contradict each other.
*Drop it if* it slows down orders people give without thinking.

**16. Time is always visible.** Support: ours.
The player always knows whether time is running, who stopped it and why, and when their next order takes effect.
*Check:* cover everything else. Can they tell whether time is running?
*Drop the last part if* players do not use it.

## Control

**17. Every device is a first choice.** Support: strong.
Mouse, keyboard and controller each get an interaction that suits them. None is an imitation of another, and all can do everything.
*Check:* finish a fight, a level-up and a shopping trip on each device alone, and compare the effort.

**18. Frequent actions become habits.** Support: fair.
The most used choices are few at a time, stay in place and are the easiest to reach.
*Check:* after an hour, can the player choose a favourite power without reading? A wheel has at most eight choices and two levels.

**19. Learn it once.** Support: strong.
The same action works the same way on every screen, the player always sees where they are, and going back is always one safe step.
*Check:* visit every screen with the fewest buttons possible. Does anything behave differently, trap you or throw you out?

**20. No feats of dexterity, no nasty surprises.** Support: strong.
Nothing requires speed, strength or awkward combinations. A harmless action never shares a control with a harmful one, and a mistake can be taken back.
*Check:* list the controls that change meaning, and what a mistake on each would cost.

**21. Quick to answer, slow to leave.** Support: fair.
The interface responds at once, and gives the player as long as they want to read.
*Check:* every press shows a response within 0.1 s, longer work shows that it is running, and nothing that must be read vanishes on its own.

## Managing things

**22. Large collections stay findable.** Support: strong.
The player can see what matters about each thing without opening it, and can put any large collection in order or narrow it down, wherever it appears.
*Check:* find the best usable weapon among 100 items in ten seconds.

**23. Comparison happens where the choice is made.** Support: fair.
It shows what would change, for the person it would change for, in parts and not as one score.
*Check:* can the player decide without leaving the screen or remembering a number?

**24. The game does the chores.** Support: strong.
Housekeeping is quick and safe, and the game never moves or removes the player's things in silence.
*Check:* come back from a long area with a full pack, and count the steps to be ready again.

**25. The player always knows where they stand.** Support: fair.
The current goal, what is done and what is next are clear, without everything else in the way.
*Check:* load a save after a month away. How long until you know what to do?

**26. The party answers, not only the leader.** Support: ours.
Whenever the question is "can we?", the game considers everyone and says who is best placed.
*Check:* at a lock, an item and a skill check, does the player learn who should do it without trying each person?
*Drop it where* it crowds out the thing itself.

## Story and learning

**27. No surprise from our own words.** Support: fair.
A reply tells the player what they will say and what they mean by it. What the game knows about a check can be seen, and hidden by those who prefer it. Odds are never invented, and choosing is never rushed.
*Check:* before each choice, ask what will happen. Surprises should come from the story, not from the wording.

**28. The game remembers, so the player need not.** Support: ours.
What was said, what was asked and what is still open can be found again, long after the conversation ended.
*Check:* return to a companion after ten hours. Can you find what they told you?
*Drop a reminder if* it turns conversations into a checklist.

**29. Growth is about who you become.** Support: ours.
Choices are explained by what they let the character do, now and later, before the figures behind them, and can be explored freely before they are final.
*Check:* can a player who does not know the rules explain what they chose and why?
*Drop it where* it hides a figure experts need.

**30. Lessons come at the moment of need.** Support: fair.
One thing at a time, learned by doing, never against the story or a fight for attention, and always there to be read again.
*Check:* can a player find what the game taught them an hour ago?

**31. No dead ends.** Support: ours.
Whenever the game says no, it says why and what would change the answer.
*Check:* try everything that is unavailable, and count the refusals that explain nothing.
*Drop an explanation if* it would spoil the story.

## Testing a screen

1. **By measurement**, where a check has a number.
2. **By review:** one person goes through the checks and lists the failures.
3. **By play:** a few people do set tasks while we count time, steps and mistakes. What people prefer and what serves them can differ, so watch as well as ask.

Try the principles marked "ours" first, with rough sketches.
