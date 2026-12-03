//! Keyboard & Mouse keycap glyphs: the ids the game shows them under. The art is drawn by
//! `movie/keycaps.py` (flat keycaps in the style of the game's own button glyphs) into the icon
//! movie `movie/build.sh` builds.

/// Every distinct Keyboard & Mouse visual glyph in the K&M icon movie (served as the game's `input_icons.gfx`) as
/// `platform_xbsx.input_icons.Main_Button_<id>` (see `icon_movie`).
///
/// IDs start at 100 so they never collide with GTA VI's native Xbox button IDs (0..50).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
#[repr(u16)]
pub enum KeycapId {
    // Letters (100..125)
    A = 100,
    B,
    C,
    D,
    E,
    F,
    G,
    H,
    I,
    J,
    K,
    L,
    M,
    N,
    O,
    P,
    Q,
    R,
    S,
    T,
    U,
    V,
    W,
    X,
    Y,
    Z,
    // Digits (126..135)
    Num0 = 126,
    Num1,
    Num2,
    Num3,
    Num4,
    Num5,
    Num6,
    Num7,
    Num8,
    Num9,
    // Wide modifier / action keys (136..145)
    Space = 136,
    Shift,
    Tab,
    Ctrl,
    Alt,
    Esc,
    Enter,
    Backspace,
    Caps,
    Del,
    // Arrow keys (146..149)
    Up = 146,
    Down,
    Left,
    Right,
    // Mouse icons (150..156)
    Lmb = 150,
    Rmb,
    Mmb,
    Scroll,
    Mouse4,
    Mouse5,
    Mouse,
    // Multi-key / group icons (157..161)
    Wasd = 157,
    Arrows,
    Qe,
    UpDown,
    LeftRight,
    // Extra navigation / function keys (162..165)
    PgUp = 162,
    PgDn,
    Home,
    End,
}

impl KeycapId {
    #[cfg(test)]
    pub const ALL: &'static [KeycapId] = &[
        Self::A,
        Self::B,
        Self::C,
        Self::D,
        Self::E,
        Self::F,
        Self::G,
        Self::H,
        Self::I,
        Self::J,
        Self::K,
        Self::L,
        Self::M,
        Self::N,
        Self::O,
        Self::P,
        Self::Q,
        Self::R,
        Self::S,
        Self::T,
        Self::U,
        Self::V,
        Self::W,
        Self::X,
        Self::Y,
        Self::Z,
        Self::Num0,
        Self::Num1,
        Self::Num2,
        Self::Num3,
        Self::Num4,
        Self::Num5,
        Self::Num6,
        Self::Num7,
        Self::Num8,
        Self::Num9,
        Self::Space,
        Self::Shift,
        Self::Tab,
        Self::Ctrl,
        Self::Alt,
        Self::Esc,
        Self::Enter,
        Self::Backspace,
        Self::Caps,
        Self::Del,
        Self::Up,
        Self::Down,
        Self::Left,
        Self::Right,
        Self::Lmb,
        Self::Rmb,
        Self::Mmb,
        Self::Scroll,
        Self::Mouse4,
        Self::Mouse5,
        Self::Mouse,
        Self::Wasd,
        Self::Arrows,
        Self::Qe,
        Self::UpDown,
        Self::LeftRight,
        Self::PgUp,
        Self::PgDn,
        Self::Home,
        Self::End,
    ];

    pub const fn button_id(self) -> u32 {
        self as u16 as u32
    }

    /// Maps a `kbm::Bind::label()` / prompt label string to its stylized `KeycapId`.
    pub fn from_label(label: &str) -> Option<Self> {
        Some(match label {
            "A" => Self::A,
            "B" => Self::B,
            "C" => Self::C,
            "D" => Self::D,
            "E" => Self::E,
            "F" => Self::F,
            "G" => Self::G,
            "H" => Self::H,
            "I" => Self::I,
            "J" => Self::J,
            "K" => Self::K,
            "L" => Self::L,
            "M" => Self::M,
            "N" => Self::N,
            "O" => Self::O,
            "P" => Self::P,
            "Q" => Self::Q,
            "R" => Self::R,
            "S" => Self::S,
            "T" => Self::T,
            "U" => Self::U,
            "V" => Self::V,
            "W" => Self::W,
            "X" => Self::X,
            "Y" => Self::Y,
            "Z" => Self::Z,
            "0" | "Num0" => Self::Num0,
            "1" | "Num1" => Self::Num1,
            "2" | "Num2" => Self::Num2,
            "3" | "Num3" => Self::Num3,
            "4" | "Num4" => Self::Num4,
            "5" | "Num5" => Self::Num5,
            "6" | "Num6" => Self::Num6,
            "7" | "Num7" => Self::Num7,
            "8" | "Num8" => Self::Num8,
            "9" | "Num9" => Self::Num9,
            "Space" => Self::Space,
            "Shift" | "LShift" | "RShift" => Self::Shift,
            "Tab" => Self::Tab,
            "Ctrl" | "LCtrl" | "RCtrl" => Self::Ctrl,
            "Alt" | "LAlt" | "RAlt" => Self::Alt,
            "Esc" => Self::Esc,
            "Enter" => Self::Enter,
            "Backspace" => Self::Backspace,
            "Caps" | "CapsLock" => Self::Caps,
            "Del" | "Delete" => Self::Del,
            "Up" => Self::Up,
            "Down" => Self::Down,
            "Left" => Self::Left,
            "Right" => Self::Right,
            "LMB" => Self::Lmb,
            "RMB" => Self::Rmb,
            "MMB" => Self::Mmb,
            "Scroll" | "WheelUp" | "WheelDown" => Self::Scroll,
            "Mouse4" | "M4" => Self::Mouse4,
            "Mouse5" | "M5" => Self::Mouse5,
            "Mouse" => Self::Mouse,
            "WASD" | "Move" => Self::Wasd,
            "Arrows" => Self::Arrows,
            "Q/E" => Self::Qe,
            "Up/Down" => Self::UpDown,
            "Left/Right" => Self::LeftRight,
            "Up / T" => Self::T,
            "PageUp" => Self::PgUp,
            "PageDown" => Self::PgDn,
            "Home" => Self::Home,
            "End" => Self::End,
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_icon_movie_has_every_keycap() {
        // movie/keycaps.py draws the art; this keeps its ids and these in step.
        let gfx = crate::icon_movie::KEYCAPS_GFX;
        for &id in KeycapId::ALL {
            let name = alloc::format!("platform_xbsx.input_icons.Main_Button_{}\0", id.button_id());
            assert!(gfx.windows(name.len()).any(|w| w == name.as_bytes()), "no art for {id:?}");
        }
    }

    #[test]
    fn maps_every_common_kbm_label() {
        for label in [
            "W",
            "A",
            "S",
            "D",
            "E",
            "F",
            "Q",
            "R",
            "T",
            "C",
            "V",
            "M",
            "Space",
            "Tab",
            "Shift",
            "Ctrl",
            "Esc",
            "Enter",
            "Backspace",
            "LMB",
            "RMB",
            "MMB",
            "Scroll",
            "Mouse4",
            "Mouse5",
            "Mouse",
            "WASD",
            "Arrows",
            "Q/E",
            "Up",
            "Down",
            "Left",
            "Right",
        ] {
            assert!(KeycapId::from_label(label).is_some(), "missing KeycapId for {label:?}");
        }
    }
}
