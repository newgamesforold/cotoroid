<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Cutscene and actor staging (ADR-0033)

How content-driven animated cutscenes and actor staging work, and how to see one in the Godot frontend. The design is ADR-0033 (protocol v15 and later); this page is the practical side.

## How it works

- **The core is the authority.** The headless core decides which participants are staged, binds them to the animation a conversation names, runs the playback clock, clamps it, and reports the active camera in every snapshot. Godot only draws what the snapshot says. Timing never depends on Godot's animation playback.
- **Content drives it.** A conversation that sets its animated-cutscene flag, or that names a camera model, is staged. Camera shots and actor clips come from the game's own animation data, not from engine code.
- **Area space.** A staged actor is placed relative to the area origin using the transform the animation carries, so a clip authored against room geometry lines up with it. While an actor is staged, selection rings, nameplates and click-picking for it are suppressed.
- **Stunt variants need the cache.** The animation for a staged actor is played on a body model converted into a dedicated "stunt variant" (under `stunts/v1/` in the asset cache). If a variant is missing, the engine falls back to ordinary presentation without failing. Since ADR-0033 amendment 1 the Godot adapter converts a missing variant on first use into the cache it holds; a cache made by another converter version is never written to, so rebuild it.
- **Release.** When the cutscene ends, or the player skips it where skipping is allowed, staging is released, the camera returns to the follow camera and normal controls and rings come back.

## Seeing a staged scene

You need your own game install configured (see `docs/PLAYTEST.md`, section 1).

1. Build the CLI and the Godot extension (close any running Godot first; Windows locks the library):

   ```text
   cargo build --release -p cotoroid-cli
   cargo build -p cotoroid-godot
   ```

2. Build the asset cache for the module that holds the scene. This converts the module's models, textures, cameras and stunt variants (the stunt variants cover the player's body for the player options you pass, so use the same `--pc-*` options here as when you play):

   ```text
   cotoroid-cli --profile k1-patched assets build --module <module>
   ```

3. Run the module scene, with arguments after `--`:

   ```text
   godot --path frontends/godot res://scenes/module.tscn -- --profile=k1-patched --module=<module>
   ```

   Use the console build of Godot on Windows to see the log in the terminal.

The log shows a staged scene as lines of this form:

```text
staging: actor entity=<n> clip=<clip>
content_camera: shot serial=<n> kind=animated model=<camera model> clip=<clip>
```

`kind` is `animated` for a shot played from a camera model's animation, and the other kinds are the area's static camera and speaker shots.

## Troubleshooting

- **A character stands in a T-pose or default pose.** The stunt variant for that body is missing and could not be converted. Rebuild the cache with `assets build`; the log says `stunt variant <body> + <stunt> converted on first use` when the adapter converted one itself.
- **"no module: pass --profile=<p> --module=<m> after --".** Arguments for the game must follow `--`, or Godot's own runner swallows them.
- **A GDExtension or GDScript parse error.** Re-import the project headlessly: `godot --headless --path frontends/godot --editor --quit`.
