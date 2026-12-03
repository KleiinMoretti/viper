# Changelog

All notable changes to VIper are documented here.

## v0.2.21 - 2026-12-03
- **Stylized Keyboard & Mouse Keycap Glyphs**: Replaced Xbox controller button prompts across the game's UI (map, phone, weapon wheel, carry/pickup prompts, and HUD hints) with GTA VI-styled Keyboard & Mouse keycaps and mouse button icons that follow your active bindings and layout, automatically reverting to native Xbox icons whenever a physical controller is used.
- **Compact Wide-Key Spacing**: Tuned widths for wide keys (`ENTER`, `Backspace`, `SPACE`, `SHIFT`, `TAB`, `CTRL`, `ESC`) so prompts keep clean, even spacing beside right-hand and left-hand HUD labels.

## v0.2.20-beta.5 - 2026-12-03
- **Marketplace Download Counts & Sorting**: Mod thumbnails in the Marketplace now display download counts and are sorted by most downloaded first.
- **My Mods Tab (Creators)**: Developers can sign in with their developer token (saved in Windows Credential Manager), view their live mods and download counts, edit metadata and thumbnails live, upload new versions, and withdraw pending submissions.
- Includes all `0.2.20-beta.4` changes (Performance Mode card, Bake Shaders, Trainer upgrades, and Saved Vehicles).

## v0.2.17 - 2026-12-01
- **Custom Runtime Modded Compatibility**: Pass `VICTORY_ALLOW_MODDED=1` to Custom runtimes (such as Foxhound and other VIctory-based wrappers) so 1440p, DLSS, and Frame Generation work with VIper's modded game executable when supported by the runtime.
- **Several menus per mod**: `Mod::menu` can be called more than once (actions `menu`, `menu_2`, ...), and `Mod::named_menu` names a menu's action, so mods bundled into one image no longer drop each other's menus. One menu is open at a time.
- **Help text expires again**: `Game::help_text(text, ms)` handed the game milliseconds where it takes seconds, so a 4-second hint stayed up for over an hour and every later hint and message waited behind it.
- **Spawned peds are visible**: `Game::spawn_ped` made a ped from its model alone, with no outfit, so it had nothing to draw (the trainer's companion, bodyguards). It now puts the model's default outfit on as soon as that has streamed in.
- **Hot reload no longer runs the game out of movie slots**: the game keeps only a handful of movie-store slots free. A refused movie load kept its slot and a reloaded copy collided with its predecessor's scenes, so repeated hot reloads used the slots up and the next load stopped the game. Refused loads now give the slot back, a full store is refused instead of crashing, and a reloaded copy takes free scene ids.
- **Hot reload keeps its movies**: a mod's movies are no longer lost with every reload (two store slots each time, until overlays were refused after about five). The stopping copy parks its movies, and the new copy's `Game::load_movie` of the same bytes takes them over (`Movie::adopted`; `Game::movie_scene_count` for diagnostics). Seven reloads in a row now leave the count unchanged.
- **`Game::subtitle` lines are queued as speaker-less lines** (mode 1). The game draws mode 2 only for lines with live speaker entities. The game's own Subtitles option must also be on, or nothing is drawn.

## v0.2.16-beta.2 - 2026-11-30
- **Mods with assets**: Marketplace mods can now ship extra files (3D models, textures) next to their DLL. They are downloaded and SHA-256 checked into `mods/` on install, removed on uninstall, and a mod whose DLL was renamed between versions no longer leaves the old DLL behind.
- **Model Swapper** (replaces Character Swap): native in-game mesh replacement for soldiers, the player and the P-996 LAZER, with a one-click *Brainrot Army* preset (Ballerina Cappuccina, Tung Tung Sahur, Cappuccino Assassino, Bombardiro Crocodilo). Fixed crashes when entering a jet (a borrowed shader group was freed when the player's high-detail parts unloaded) and when many soldiers unloaded at once (unchecked read of a freed model). The settings page now keeps hand-edited settings when saving.
- **Debug mode**: one `debug = true` switch (Model Swapper settings page or `[mod]` in its toml) turns on verbose diagnostic logging, draw-hook counters and the debug tools; off by default, which also makes normal play cheaper.
- **Performance**: fewer memory checks per frame and per scan in the model swap code, and the texture hooks on the render thread only scan the entries in use.

## v0.2.15 - 2026-11-29
- **VIctory Version Picker**: Choose between `Latest (...)` or any previous upstream VIctory-NVIDIA release right in the launcher's VIctory Runtime selector (fetched in a single cached request and remembered across launches), making it easy to roll back if a new VIctory release has issues.
- **Release Tooling**: Added `./publish.sh` and `./publish-beta.sh` release scripts and enforced non-empty `CHANGELOG.md` entries in `viper-release`.

## v0.2.14 - 2026-11-29
- **Menu Arrow Key Deduplication**: Fixed double-stepping in in-game menus (F4 Trainer, pause menu, etc.) by reading `GetAsyncKeyState` as a single zero-lag keyboard source when focused instead of OR-merging with the game's delayed `KEYBOARD_STATE` buffer, and removing duplicate `Frontend*`/`GameMenu*` arrow injections in `viper_kbm`.

## v0.2.13 - 2026-11-29
- **Latest VIctory (`v2026.11.29.01`) Compatibility**: Fixed VIper keyboard hotkeys and mod menus (F4 Trainer, arrow keys, etc.) not responding in VIctory's default gamepad mode by merging focused Win32 key state (`GetAsyncKeyState`) alongside the game's keyboard buffer, and enabled `VICTORY_ALLOW_MODDED=1` when launching VIctory.
- **Native `victory play` Launch**: Default VIctory runtime now uses VIctory's `play` entry point so upstream tuned settings and F1 menu preferences apply cleanly.
- Includes `v0.2.13-beta.2` / `v0.2.13-beta.3`: Entity Inspector (60m sorted), Nearby Peds (60m), camera-centered What Am I Looking At, and mouse capture default.

## v0.2.13-beta.3 - 2026-11-29
- **Mouse Capture On By Default**: The game window now captures the mouse from launch, so mouse look and steering work without enabling it in the F1 menu (turning it off in F1 still sticks).

## v0.2.13-beta.2 - 2026-11-29
- **Entity Inspector**: Now logs all entities within 60m sorted by distance.
- **Nearby Peds (60m)**: Added a new trainer action to list nearby peds within 60m.
- **What Am I Looking At**: Now casts from the center of the gameplay camera while ignoring the player ped.

## v0.2.12 - 2026-11-29
- **Controller Mod Menu Toggle**: Now requires `RB + D-pad Down` so plain `D-pad Down` stays free for expanding the minimap / character wheel.
- **Trainer — Money**: Added a new *Player → Money* page to give $1,000, $5,000, or $10,000, or fill your wallet (up to the $20,000 wallet cap).

## v0.2.11 - 2026-11-29
- **VIctory Auto-Updater**: The built-in VIctory runtime now checks `trustno1-coder/VIctory-NVIDIA` on launch and automatically updates to the latest release (fixing low FPS from stale `victory.exe` builds).
- **Custom `victory.exe` Protection**: VIper's managed copy is now saved as `viper-victory.exe`, so custom `victory.exe` setups are never overwritten.
- **Clear Wanted**: Now also clears the red wanted / recognition / APB state (clothing & vehicle).

## v0.2.10-beta.1 - 2026-11-28
- Initial opt-in beta for the built-in VIctory auto-updater (`viper-victory.exe`) and Clear Wanted red wanted / recognition / APB state fix.

## v0.2.9 - 2026-11-28
- Moved VIper releases, auto-updates, downloads, and launcher links to GitLab.

## v0.2.8 - 2026-11-28
- Fixed spawned vehicles being invisible and the seating/player freeze.
- Statically linked `WebView2Loader` (fixes the `"WebView2Loader.dll not found"` update error).
- Fixed `viper_kbm` linkage.
- Loaded saved external VIctory settings.

## v0.2.5 - 2026-11-28
- Relicensed the entire repository to GNU GPL-3.0-or-later.

## v0.1.6 - 2026-11-26
- **SDK**: Added APIs for entities (pools, script handles, position, heading, rotation, velocity, health, alpha, forces, freeze, delete), peds (health, ragdoll, proofs, config flags, combat, tasks, sequences, relationship groups & squads), vehicles (seats, engine, doors, wheels, power, dirt, tint, customization items, tyres), and props.
- **Streaming & World**: Added model/animation/particle/texture streaming, clock, weather, timecycle modifiers, traffic density, explosions, fire, particles, interiors, water height, and line/capsule probes.
- **UI & Misc**: Added help text, subtitles, banners, blips, text labels, Scaleform movies, textures, cameras, cutscene detection/skip, audio, outfits, stats, inventory items, scripts, mod event bus, per-mod settings/storage, and an in-game console.
