<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
<!--
Notes for a GitHub release. Copy this file outside the checkout, fill in every <...>,
delete the lines that do not apply, and put it on the release with:
    gh release edit v<version> --repo newgamesforold/cotoroid --notes-file <copy>
Upload pictures by dragging them into the release's edit box on GitHub.
Highlights are what a player would notice, five at most. The rest goes under "All changes".
-->

![Cotoroid](https://raw.githubusercontent.com/newgamesforold/cotoroid/v<version>/site/img/banner.png)

<One or two sentences: what this release is about.>

| Your system | Download |
|---|---|
| **Windows 10 or 11** | [Cotoroid-<version>-Setup.exe](https://github.com/newgamesforold/cotoroid/releases/download/v<version>/Cotoroid-<version>-Setup.exe) |
| **Linux (x86-64)** | [Cotoroid-<version>-linux-x86_64.tar.gz](https://github.com/newgamesforold/cotoroid/releases/download/v<version>/Cotoroid-<version>-linux-x86_64.tar.gz) |

> [!IMPORTANT]
> You need your own copy of KOTOR (the Windows version from Steam, GOG or disc). For KOTOR II, the Linux version from Steam works too. Cotoroid contains no game data.

[Watch the trailer](https://www.youtube.com/watch?v=96a4eviJuzM)

## Highlights

- **<What the player can now do>.** <One sentence.>
- **<What was fixed>.** <One sentence.>

## Before you install

> [!WARNING]
> **Windows will warn you about the installer.** It isn't code-signed, so SmartScreen shows "Windows protected your PC". Check the file against `SHA256SUMS.txt`, then choose **More info → Run anyway**.

- The first start offers to import your saves from the original game, then gets your game ready. This takes time and disk space; setup shows how much before it begins.
- KOTOR is ready to play. KOTOR II is experimental, under active development and off by default: turn it on during setup, or later under **Settings → Game files**.
- <Anything that affects existing saves or settings, or delete this line.>

## Known problems

- <Problem, and the way round it if there is one.>

Found a bug? Please tell us: choose **Report a problem** in the pause menu, or [open an issue](https://github.com/newgamesforold/cotoroid/issues).

<details>
<summary><b>All changes</b></summary>

<This version's section of CHANGELOG.md. Links must be full URLs here.>

</details>

<details>
<summary><b>Check your download</b></summary>

Windows (PowerShell):

```powershell
Get-FileHash .\Cotoroid-<version>-Setup.exe
```

Linux:

```bash
sha256sum -c SHA256SUMS.txt --ignore-missing
```

The result must match the line for that file in `SHA256SUMS.txt`.

</details>

---

Cotoroid is a fan project. It is not affiliated with, endorsed by or sponsored by Lucasfilm, Disney, BioWare, Obsidian, Aspyr or Electronic Arts.
