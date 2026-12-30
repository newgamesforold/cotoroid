<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Releasing Cotoroid packages

How the Windows installer and the Linux portable package are built, what they contain and how a release is published. Design: ADR-0061 and `specs/installer.md`. The Windows packager is `tooling/package-windows.ps1` (with `tooling/installer/cotoroid.iss`); the Linux packager is `tooling/package-linux.sh`.

Releases are published on the public source repository, `https://github.com/newgamesforold/cotoroid`, as GitHub releases on a version tag. There is no separate releases repository. The first releases are **unsigned**: Windows SmartScreen warns before the installer runs ("Windows protected your PC"; the user chooses More info, then Run anyway). Signing can be added later without changing the scripts' layout.

## Rules for a release

- Build every package from a **clean checkout of the tagged commit** of the public repository: no uncommitted or untracked files, `HEAD` is the tag `v<version>`.
- Build the Windows and the Linux package from the **same tag**.
- A package holds the engine only. It never holds game content (see "What a package never contains").
- Nothing is installed by the scripts. The Godot editor, its export templates and Inno Setup are installed by the person building.

## Linux portable package

Prerequisites:

- A Godot 4.8.x standard Linux binary, given with `--godot`, the `GODOT_BIN` or `GODOT` environment variable, or found as `godot4` or `godot` on `PATH`.
- The matching Godot Linux export template at `${XDG_DATA_HOME:-$HOME/.local/share}/godot/export_templates/<version>/linux_release.x86_64`. The version must match the editor exactly (for example `4.8.stable`). The script stops and says where it looked if it is missing.
- The Rust toolchain pinned by `rust-toolchain.toml`.
- For the package's own `bsdtar`: a C compiler, `make`, `curl`, `xz` and the static compression libraries (Debian and Ubuntu: `zlib1g-dev liblzma-dev libbz2-dev`). `tooling/build-bsdtar.sh` downloads the pinned libarchive release once and checks its hash.
- `config/install-identities.toml` and `frontends/godot/brand/icon.png` in the checkout.

Command:

```bash
tooling/package-linux.sh --version 0.4.0 --godot /path/to/Godot_v4.8-stable_linux.x86_64
```

Options (from `--help`): `--version <semver>` (default: the workspace version in `Cargo.toml`), `--godot <path>`, `--out <dir>` (default `target/package-linux`), `--trial` (below), `--skip-build` (reuse the binaries in `target/release` instead of running `cargo build`; needs `--trial`), `-h`/`--help`.

It refuses uncommitted or untracked files, and a `HEAD` that is not the tag `v<version>`. With `--trial` it packs them all the same, for a package to try before the tag exists; `BUILD.txt` in the package then says so.

It builds `libcotoroid_godot.so` and `cotoroid-cli` in release mode, exports the `Linux` preset of `frontends/godot/export_presets.cfg` as `cotoroid` and `cotoroid.pck` (stamping the version into `project.godot` for the export and restoring it afterwards), and stages the engine files, `config/install-identities.toml`, the smoke flipbooks that `cotoroid-cli assets smoke-bake` makes from no game content, `tools/bsdtar` with its licence (it opens `.7z` and `.rar` mods; built from source and tested on both by `tooling/build-bsdtar.sh`), a `.desktop` file, the icon and `install-desktop.sh` (which installs or, with `--uninstall`, removes a per-user launcher). It then refuses to pack if a staged file has a banned extension or contains a path of the building computer, runs `cotoroid-cli leak-check`, and writes:

- `target/package-linux/Cotoroid-<version>-linux-x86_64.tar.gz`
- `target/package-linux/Cotoroid-<version>-linux-x86_64.tar.gz.sha256`

The Linux script does not tag or publish. Do those yourself (see "Publishing").

## Windows installer

Prerequisites:

1. **Godot 4.8.x editor** and its **export templates** (Editor > Manage Export Templates). The script checks for `%APPDATA%\Godot\export_templates\<version>\windows_release_x86_64.exe` before exporting.
2. **Inno Setup 6**, for example `winget install JRSoftware.InnoSetup --scope user`. The script looks at `-IsccExe`, the `ISCC` environment variable, `PATH` and the usual Inno Setup 6 folders. Players never need it.
3. The **Rust toolchain** pinned by `rust-toolchain.toml`.
4. `config/install-identities.toml` in the checkout (the edition and patch hash manifest, ADR-0061). The script stops if it is missing.
5. For publishing only: the GitHub CLI (`gh`) signed in with write access to the public repository, and [uv](https://docs.astral.sh/uv/) for the check of the finished files.

Commands, from the repository root:

```powershell
# Once per shell, or pass -GodotExe
$env:GODOT = 'C:\Path\To\Godot_v4.8-stable_win64.exe'

# Build the installer only. Output: target\package\Cotoroid-0.4.0-Setup.exe
tooling\package-windows.ps1 -Version 0.4.0

# Build and publish, from a clean checkout of the public repository at the tag
git tag -a v0.4.0 -m 'Cotoroid 0.4.0'
git push origin v0.4.0
tooling\package-windows.ps1 -Version 0.4.0 -Upload -Repo newgamesforold/cotoroid -LinuxPackage path\to\Cotoroid-0.4.0-linux-x86_64.tar.gz -ReleaseKey D:\keys\release-key.secret
```

Parameters:

| Parameter | Meaning |
| --- | --- |
| `-Version` | Required. Semver, for example `0.4.0` or `0.4.0-rc1`. |
| `-GodotExe` | The Godot editor. Default `$env:GODOT`. |
| `-IsccExe` | `ISCC.exe`. Default `$env:ISCC`, then found. |
| `-OutDir` | Output folder, relative to the repository root unless absolute. Default `target\package`. |
| `-SignCommand` | A sign command for Inno Setup, with `$f` for the file. Optional; releases are unsigned without it. Not printed. |
| `-Upload` | Create the GitHub release (below). |
| `-Repo` | `owner/name` of the public repository. Required with `-Upload`. |
| `-LinuxPackage` | With `-Upload`: the Linux tarball of the same tag, attached to the same release. |
| `-ReleaseKey` | Required with `-Upload`: the secret release key file. `SHA256SUMS.txt` is signed with it. |

Before building anything, `-Upload` refuses: uncommitted or untracked files; no local tag `v<version>`, or a tag that is not `HEAD`; a checkout none of whose remotes is `github.com/<Repo>`; a `HEAD` that tracks material that belongs to the private archive; a missing `gh` or `uv`; a missing `-LinuxPackage` file, or one not named `Cotoroid-<version>-linux-x86_64.tar.gz`; a missing `-ReleaseKey`; and `config/release-key.pub` still saying `none`.

Steps, in order, stopping at the first failure:

1. Find `ISCC.exe`.
2. `cargo build --release -p cotoroid-godot -p cotoroid-cli` with a static C runtime (`-C target-feature=+crt-static`), so no C runtime redistributable is needed, and with the builder's user, cargo, rustup and checkout folders renamed in the source paths the compiler writes into the binaries. Both flags apply to that process only.
3. Export the `Windows Desktop` preset of `frontends/godot` to `Cotoroid.exe` and `Cotoroid.pck`. For the export only, the script writes the version and the Windows file details into `export_presets.cfg` and `project.godot` and puts both files back afterwards, also on failure (a copy left by an interrupted run is restored at the next start).
4. Stage the engine: `Cotoroid.exe`, `Cotoroid.pck`, `cotoroid_godot.dll`, `cotoroid-cli.exe`, `config\install-identities.toml`, `LICENSE.txt` (the repository `LICENSE`), `README.txt` (the repository `README.md`) and the baked smoke flipbooks `fx-smoke`. The script refuses to pack if any staged file has a game, save or converted-asset extension. It also refuses if any staged file contains a path of the building computer.
5. Draw the wizard images from `frontends/godot/brand` with `tooling\installer\make-wizard-art.ps1`, then compile `tooling\installer\cotoroid.iss` with Inno Setup into `Cotoroid-<version>-Setup.exe`.
6. With `-Upload`: stop if the build changed a tracked file; write `cotoroid-<version>-source.zip` from `git archive` of the tag and `SHA256SUMS.txt` over every asset; sign it as `SHA256SUMS.txt.sig` with `cotoroid-cli release sign`, and stop unless `cotoroid-cli release verify` accepts it with the key built into this build; copy all of it to `<OutDir>\release` and stop unless `tooling/check-release.py` finds nothing there; then `gh release create v<version> --verify-tag` on `<Repo>` with the installer, the source archive, the Linux tarball (if given), the checksums and their signature. `--verify-tag` means GitHub never creates the tag at another commit.

`cotoroid_godot.dll` must sit beside `Cotoroid.exe`; the export copies the library named by the `windows.release.x86_64` entry of `frontends/godot/cotoroid.gdextension`, and the script copies it again. In a checkout with no debug build, Godot logs "GDExtension dynamic library not found" during the export; it is harmless, because the editor looks for the debug library and the export uses the release one.

After the export, `tooling\installer\add-window-icon.ps1` adds `frontends/godot/brand/icon.ico` to `Cotoroid.exe` as the resource `GODOT_ICON`. Godot 4.8 opens its window with the icon of that name, but its exporter stores the project's icon under another, so without this step the taskbar shows Windows' generic program icon. The script stops the package when Windows does not find the icon afterwards. It must run before anything signs the exe.

## File details

`Cotoroid.exe` and the setup carry Windows file details set at the top of `tooling/package-windows.ps1`: the version as four numbers (a pre-release suffix such as `-rc1` is dropped there, and kept in the setup's text version and file name), company and publisher `newgamesforold` (the project's public account, as in the crates' `authors` fields), product name `Cotoroid`, and a GPL copyright line. Cotoroid is a fan project: no studio or publisher name goes into these fields, and the packages carry no logos of the games.

## What the installer does

- Installs per user into `%LOCALAPPDATA%\Programs\Cotoroid` without an administrator prompt, or, if the user chooses, for all users into `Program Files\Cotoroid`. It refuses a folder inside or containing the data folder (`%LOCALAPPDATA%\Cotoroid`) or the saves folder (`Saved Games\Cotoroid`).
- A first install asks for the install mode, the folder and a desktop shortcut. An update over an earlier install shows one page and reuses the earlier choices. The wizard follows Windows' light or dark mode.
- A newer installer replaces an older install in place. The `AppId` in `cotoroid.iss` must never change.
- Uninstall always deletes the rebuildable folders `caches`, `logs`, `saves-index` and `manifests` under `%LOCALAPPDATA%\Cotoroid`. It then asks, with three unticked boxes, whether to delete the saved games, the settings and stored install, and the added mods; a silent uninstall (`unins000.exe /VERYSILENT`) keeps those three. It never touches the game folder.

## What a package contains

- The Godot export of `frontends/godot` (scenes, scripts, shaders, fonts, `brand`, `data`; the `smoke/` test scenes are excluded).
- `cotoroid_godot.dll` or `libcotoroid_godot.so` (the gdext adapter) and `cotoroid-cli`, built in release mode.
- `config/install-identities.toml`: hashes only, no content.
- The smoke flipbooks, which Cotoroid's own code makes with no game content.
- `LICENSE` and the README.
- `BUILD.txt`: the version, the commit and its tag, whether the checkout was clean, and whether the binaries were built for this package.
- On the release page: the source archive of the tag (the GPL source offer) and `SHA256SUMS.txt`.

## What a package never contains

- Any game file (`.bif`, `.key`, `.tlk`, `.rim`, `.mod`, `.erf`, `.sav`, `.tpc`, `.ncs`, `.mdl`, `.mdx`, `.wav`, `.mp3`, extracted 2DA or GFF files), any patch such as K1CP, TSLRCM or K2CP, or any mod (ADR-0061; AGENTS.md rule 1).
- Converted assets. The engine converts from the player's own install into a cache on the player's machine.
- Saves, logs, local configuration, or code-signing secrets.
- Paths of the computer that built it, which would name its user.

- The name of whoever built it: no user name, home folder or build folder in a file, no owner in the Linux archive (`tar` writes the builder's user name beside every file unless told otherwise), and no text, date or camera data in a picture.

The packagers refuse to pack a staged file with a banned extension or a path of the building computer, and the Linux packager runs `cotoroid-cli leak-check`. `tooling/check-release.py` then looks through the finished files, also inside the Linux archive, the source archive and the Godot pack:

```bash
uv run tooling/check-release.py <folder with the files of the release> --stage target/package/stage
```

It also checks that `SHA256SUMS.txt` lists exactly these files, that all are of one version, that the source archive and, by their `BUILD.txt`, both packages are of the tag, and that a signature is there (`--unsigned` before it is). It reads the setup's content from the folder that it was made from, as the setup itself is compressed. It needs [uv](https://docs.astral.sh/uv/). It cannot tell whether an image or a table was converted from game content; look at what is new in a release yourself.

## The release key

The game installs an update only when the release's `SHA256SUMS.txt` carries a valid signature by the release key (ADR-0061 amendment 7). The public half is `config/release-key.pub`, built into every build; the secret half never enters a repository.

1. Once, on a trusted machine: `cotoroid-cli release keygen --out <a folder outside every checkout>`. It writes `release-key.secret` there (refusing a folder inside a Git checkout, and never replacing an existing key) and prints the public key.
2. Put the printed line into `config/release-key.pub` in place of `none`, and merge that before the release whose builds must check updates: a build only trusts the key it was built with.
3. Keep the secret file offline with a backup. Losing it means installed copies can no longer be updated from the game (players then install a newer release by hand once, which carries a new key); leaking it lets anyone with access to the GitHub account publish an update the game accepts, so make a new key and release at once.
4. To check a signed list by hand: `cotoroid-cli release verify SHA256SUMS.txt` (against the built-in key) or `--public <hex>`.

An update asks for the release list at `api.github.com` without a token. GitHub allows 60 such requests an hour per address, and the game asks at most once a day, conditionally on the last `ETag`.

## Publishing

1. Merge the release into `main` and let the checks pass (`tooling/merge-gate.sh --full` or the steps in AGENTS.md).
2. Tag the commit `v<version>` and push the tag to the public repository.
3. On Linux, from a clean checkout of the tag, run `tooling/package-linux.sh`.
4. On Windows, from a clean checkout of the tag, run `tooling\package-windows.ps1 -Upload -Repo newgamesforold/cotoroid -LinuxPackage <the tarball> -ReleaseKey <the secret key file>`. A release is offered to installed copies as soon as it is published; mark a test build as a pre-release (a `-rc` version) so only players who asked for test versions get it.
5. Replace the short notes the script wrote with a filled-in copy of [release-notes-template.md](release-notes-template.md): `gh release edit v<version> --repo newgamesforold/cotoroid --notes-file <copy>`.
6. If you put the release together by hand, from packages that were tested before, run `tooling/check-release.py` on the files before you publish; `-Upload` does it by itself.
7. Open the release page, check the attached files and checksums, and check the notes state that the packages are unsigned, that you need your own copy of the game, and that Cotoroid is not affiliated with the game's publishers or studios.

## Known limits

- The game updates itself only from a release published after its own key was in place; a copy built with `config/release-key.pub` set to `none` must be updated by hand once.
- The Windows and Linux packages are unsigned.
- The installer's "installed size" counts the installed files only; the caches the game builds later can be many gigabytes depending on the content profile and mods, and the uninstall question shows their size.
- The game and the uninstaller both take the saves folder as `%USERPROFILE%\Saved Games\Cotoroid`, not the Windows known-folder location, so they agree even if the user moved their Saved Games folder.
