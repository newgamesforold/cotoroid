<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# ADR 0069: Report a problem

- **Title:** The pause menu has "Report a problem". It opens the project's issue form in the browser, filled in, and can attach a save and a marked screenshot, which stay off until the player ticks them. The same files can be exported without opening an issue, to add to one already open.
- **Status:** Accepted (2026-12-17).
- **Date:** 2026-12-17
- **Protocol:** Unchanged. No command, event or snapshot changes.
- **Save schema:** Unchanged. A report's save is an ordinary save with ADR-0059's Full capture. The Godot game now keeps the recent commands (decision 4), so its saves carry the existing `commands.recent` debug entry.
- **Amends:** ADR-0059 decision 5 ("Godot: nothing yet"): Godot asks for a Full capture for a report's save, and keeps the recent commands from the start.

## Context

When something goes wrong in the game, the player has to describe it, say which build and game they run, and find a save, in a separate place. Most reports then lack what a developer needs to see the problem: the save, the area, the build. ADR-0059 kept a Full debug capture for a future report feature.

GitHub's API can open an issue but cannot attach files to one. Signing in to GitHub from the game would therefore not carry the save or the screenshot. A relay server of our own would carry them, but would hold players' data and need hosting and abuse handling.

## Decision

### 1. Where

- The pause menu's first page has **Report a problem**, between Load and Settings, when the world can make a report.

### 2. The form

- A title (one line, at most 120 characters), a kind (Something is wrong, Looks wrong, Stuck in the story, Crash or freeze, Other), and what happened (at most 4,000 characters).
- **Attach a save of this moment** and **Attach a screenshot**: both **off** until the player ticks them. The screenshot box is greyed when there is no frame.
- **Mark up screenshot** opens the screenshot to mark: drag to ring a spot, or Pen to draw freehand; with a pad, the stick moves a cross and accept rings the spot. Undo and Clear. Marking ticks Attach a screenshot.
- **Open the issue page** and **Export files only** (greyed until a box is ticked), and Back.
- The words stay while the menu is open; a new pause starts a new report.

### 3. Sending: the browser, then the player

- **Open the issue page** opens `https://github.com/newgamesforold/cotoroid/issues/new` with the issue form `in-game-report.yml`, filled in through the link: the title (`[<kind>] <title>`), the kind, what happened, and the details.
- **The details** are one `Name: value` line each. They start with `Report: <id>`, where the id is the UTC time `YYYY-MM-DD_HHMMSS`. Then the game adds the build, core version, game, profile, mod set, module, tick, save schema and protocol, and the frontend adds OS, CPU, GPU, graphics API, renderer, Godot version and window size.
- **The link is capped at 7,000 characters.** Past that, the description is cut in the link and the whole issue text goes to the clipboard, and the Done page says so.
- **Files cannot travel in a link.** When a box is ticked, the files are written (decision 5), the folder is shown with the zip selected, and the Done page tells the player to drag them into the issue.
- **Export files only** writes the same files and opens no issue. It copies the details to the clipboard, so that the player can drag the files into a comment on an issue already open and paste the details with them.
- The Done page can show the files again, open the issue page again, and copy the issue text or the details again.

### 4. The save

- A report's save is the world as a save, with ADR-0059's **Full** capture: every diagnostic of the current world and of every kept one.
- It is not one of the player's saves. It is written only into the report, is never listed by Load, and changes nothing in the run: no parent, no run folder, and the thumbnail taken for the player's next save is kept.
- **The Godot game keeps the recent commands** (ADR-0059's option, the last 256) from the moment a world is installed, so that a report's save can replay the moments before it. Every save the game writes therefore carries `commands.recent`. The CLI keeps its own default.

### 5. The files

- Reports are written to `<private_root>/logs/reports/<game>/<id>/`, with the game's other logs and never in the repository. Old reports stay there until the player deletes them.
- `cotoroid-report-<id>.zip` holds `report.txt` (the whole issue text, then the last 200 lines of the game's log) and, when ticked, `<id>.cotsav`.
- `screenshot-<id>.png`, when ticked, is beside the zip and not inside it, so the issue shows it. It is the frame taken when the pause menu opened, before the menu drew, at full size, with the marks drawn in.
- A file that cannot be written refuses the report, in words, and nothing is opened.

### 6. Privacy

- ADR-0059 decision 4 applies to everything a report holds. The log tail is scrubbed: the home folders, the game's user-data folder, the lab root and the user name are replaced by `~`, ignoring case and slash direction. Names shorter than three characters are left, as they would match ordinary words.
- Nothing is sent by the game. The player sees the issue before submitting it, and files go only when the player drags them in.
- The form tells the player that the save holds their character, party and progress, and the issue form says that issues are public.

### 7. For maintainers

- `cotoroid-cli report open <zip> [--to <name>]` reads a report's zip as untrusted input. It prints the details, installs the save as a named Cotoroid save (`report-<id>` by default) in the folder of the save's own game, prints what `saves cotoroid inspect` and `--actions` print for it, and gives the command to resume it.

## Consequences

- A report from the game carries the build, the area and the system without the player looking them up, and the save and a marked picture when the player chooses.
- The player needs a GitHub account to send a report, and drags the files in by hand.
- The issue link names the public repository. A build of a fork reports to the main project unless the constant `issue_report::ISSUES_NEW` is changed.
- Every Godot save carries up to 256 recent commands, a few kilobytes.

## Not done

- Reporting from the title screen, before a game is loaded, and offering a report after a crash on the next start.
- Undo and Clear by pad on the marking page: a pad player leaves with Back and keeps the marks.
