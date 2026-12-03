#!/usr/bin/env sh
# Rebuilds input_icons.gfx: the K&M keycap icons (`platform_xbsx.input_icons.Main_Button_100..`,
# ids in `src/keycap_art.rs`, drawn by keycaps.py with the Barlow fonts in fonts/). The mod serves
# it as the game's input_icons.gfx (`src/kbm_prompts.rs`), where the game's AS3 `InputIconV2`
# instantiates `Main_Button_<id>` from. Needs Haxe 4 and Pillow; the result is committed, so
# building the mod doesn't.
set -eu
cd "$(dirname "$0")"
out="$(mktemp -d)"
trap 'rm -rf "$out"' EXIT
mkdir -p "$out/art" "$out/src/platform_xbsx/input_icons"

python3 -I keycaps.py "$out/art"

for png in "$out"/art/Main_Button_*.png; do
  name="$(basename "$png" .png)"
  cat > "$out/src/platform_xbsx/input_icons/$name.hx" <<HX
package platform_xbsx.input_icons;

/** Bound to its timeline symbol by assemble.py. */
class $name extends flash.display.MovieClip {
	public function new() {
		super();
	}
}
HX
done

# The movie's root: loads the game's own icon movie (served as "input_icons_game.gfx" by the mod)
# into this movie's application domain, so lookups on it find the game's icons and UI art too.
cat > "$out/src/platform_xbsx/input_icons/ViperIconsRoot.hx" <<HX
package platform_xbsx.input_icons;

class ViperIconsRoot extends flash.display.MovieClip {
	static var game:flash.display.Loader;

	public function new() {
		super();
		game = new flash.display.Loader();
		game.contentLoaderInfo.addEventListener(flash.events.Event.COMPLETE, function(_) {
			// From now on InputIconV2 sees the game's movie as its assets (its root, its art),
			// in this domain, where the keycaps are too.
			try {
				var iv:Dynamic = flash.system.ApplicationDomain.currentDomain.getDefinition("rockstar.input_icons.InputIconV2");
				iv.assets = game;
			} catch (e:Dynamic) {
			}
		});
		game.load(new flash.net.URLRequest("input_icons_game.gfx"),
			new flash.system.LoaderContext(false, flash.system.ApplicationDomain.currentDomain));
	}
}
HX

haxe -cp "$out/src" -swf "$out/input_icons.swf" -swf-version 10 -D swf-header=64:64:30:000000 \
  -D no-swf-compress --macro 'include("platform_xbsx.input_icons")'
python3 -I assemble.py "$out/input_icons.swf" "$out/art" "$out/input_icons_full.swf" platform_xbsx.input_icons.ViperIconsRoot
python3 -I ../../../../crates/viper/menu/swf2gfx.py "$out/input_icons_full.swf" input_icons.gfx
printf 'input_icons.gfx: %s bytes\n' "$(wc -c < input_icons.gfx | tr -d ' ')"
