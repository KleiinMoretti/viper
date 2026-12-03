//! The keycap icon library the game's `input_icons.gfx` requests are answered with.
//!
//! The game's AS3 `rockstar.input_icons.InputIconV2` loads "input_icons.gfx" with a `Loader` and
//! instantiates `platform_xbsx.input_icons.Main_Button_<iconID>` from that movie's application
//! domain. The mod points that name at this movie (`movie/build.sh`): its root loads the game's own
//! movie (requested as "input_icons_game.gfx") into the same domain, then hands that loader to
//! `InputIconV2.assets`, so the game sees its own movie while the keycaps
//! (`Main_Button_100..`) resolve next to its Xbox icons.

/// The keycap library (`movie/build.sh`).
pub static KEYCAPS_GFX: &[u8] = include_bytes!("../movie/input_icons.gfx");
