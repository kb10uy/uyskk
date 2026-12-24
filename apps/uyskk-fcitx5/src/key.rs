use uyskk_core::{InputMode, Key, KeyEvent, Modifiers};

use crate::mode;

const SHIFT: u32 = 1 << 0;
const CTRL: u32 = 1 << 2;
const ALT: u32 = 1 << 3;
// Hyper, Super, and Meta, including the virtual ones of GTK.
const FOREIGN: u32 = 1 << 5 | 1 << 6 | 1 << 26 | 1 << 27 | 1 << 28;

/// The mode that a key for switching input methods selects, whatever is bound in the engine.
pub fn mode_switch(sym: u32, states: u32, current: InputMode) -> Option<InputMode> {
    if states & FOREIGN != 0 {
        return None;
    }
    match sym {
        // Kanji, Zenkaku, Hankaku, and Zenkaku_Hankaku.
        0xff21 | 0xff28..=0xff2a => Some(mode::toggled(current)),
        // Hangul and Hangul_Hanja are what the kana and the eisu key of a JIS keyboard of Apple send.
        0xff31 if current == InputMode::Direct => Some(InputMode::Hiragana),
        0xff31 => Some(current),
        0xff34 => Some(InputMode::Direct),
        _ => None,
    }
}

/// Translate a keysym, the character it stands for or zero, and the state bits of Fcitx.
pub fn translate(sym: u32, unicode: u32, states: u32) -> Option<KeyEvent> {
    if states & FOREIGN != 0 {
        return None;
    }
    let mut modifiers = Modifiers {
        shift: states & SHIFT != 0,
        ctrl: states & CTRL != 0,
        alt: states & ALT != 0,
    };
    // The second keysym is that of the keypad.
    let key = match sym {
        0x0020 | 0xff80 => Key::Space,
        0xff0d | 0xff8d => Key::Enter,
        // Shift turns Tab into ISO_Left_Tab.
        0xff09 | 0xff89 | 0xfe20 => Key::Tab,
        0xff08 => Key::Backspace,
        0xffff | 0xff9f => Key::Delete,
        0xff1b => Key::Escape,
        0xff51 | 0xff96 => Key::Left,
        0xff52 | 0xff97 => Key::Up,
        0xff53 | 0xff98 => Key::Right,
        0xff54 | 0xff99 => Key::Down,
        0xff50 | 0xff95 => Key::Home,
        0xff57 | 0xff9c => Key::End,
        0xff55 | 0xff9a => Key::PageUp,
        0xff56 | 0xff9b => Key::PageDown,
        0xff23 => Key::Henkan,
        0xff22 => Key::Muhenkan,
        _ => {
            modifiers.shift = false;
            let ch = char::from_u32(unicode).filter(|ch| !ch.is_control())?;
            Key::Char(ch)
        }
    };
    Some(KeyEvent { key, modifiers })
}

#[cfg(test)]
mod tests {
    use super::*;

    const CAPS_LOCK: u32 = 1 << 1;
    const NUM_LOCK: u32 = 1 << 4;
    const SUPER: u32 = 1 << 6;

    fn event(token: &str) -> Option<KeyEvent> {
        Some(token.parse().unwrap())
    }

    fn character(ch: char, states: u32) -> Option<KeyEvent> {
        translate(u32::from(ch), u32::from(ch), states)
    }

    #[test]
    fn named_keys_keep_shift() {
        assert_eq!(character(' ', 0), event("SPC"));
        assert_eq!(character(' ', SHIFT), event("S-SPC"));
        assert_eq!(translate(0xff08, 0x08, 0), event("DEL"));
        assert_eq!(translate(0xff0d, 0x0d, CTRL), event("C-RET"));
        assert_eq!(translate(0xff56, 0, ALT), event("A-PageDown"));
        assert_eq!(translate(0xfe20, 0, SHIFT), event("S-TAB"));
        assert_eq!(translate(0xff23, 0, 0), event("Henkan"));
        assert_eq!(translate(0xff22, 0, SHIFT), event("S-Muhenkan"));
    }

    #[test]
    fn characters_absorb_shift_and_keep_other_modifiers() {
        assert_eq!(character('a', 0), event("a"));
        assert_eq!(character('A', SHIFT), event("A"));
        assert_eq!(character('j', CTRL), event("C-j"));
        assert_eq!(character('a', CTRL | ALT), event("C-A-a"));
    }

    #[test]
    fn locks_are_not_modifiers() {
        assert_eq!(character('A', CAPS_LOCK | NUM_LOCK), event("A"));
    }

    #[test]
    fn the_keypad_types_the_same_keys() {
        assert_eq!(translate(0xffb1, u32::from('1'), NUM_LOCK), event("1"));
        assert_eq!(translate(0xff8d, 0x0d, 0), event("RET"));
        assert_eq!(translate(0xff96, 0, 0), event("Left"));
    }

    #[test]
    fn input_method_keys_switch_the_mode() {
        for sym in [0xff21, 0xff28, 0xff29, 0xff2a] {
            assert_eq!(mode_switch(sym, 0, InputMode::Direct), Some(InputMode::Hiragana));
            assert_eq!(mode_switch(sym, ALT, InputMode::Katakana), Some(InputMode::Direct));
            assert_eq!(mode_switch(sym, SUPER, InputMode::Direct), None);
        }
        assert_eq!(mode_switch(0xff31, 0, InputMode::Direct), Some(InputMode::Hiragana));
        assert_eq!(mode_switch(0xff31, 0, InputMode::Katakana), Some(InputMode::Katakana));
        assert_eq!(mode_switch(0xff34, 0, InputMode::Katakana), Some(InputMode::Direct));
        assert_eq!(mode_switch(u32::from('a'), 0, InputMode::Direct), None);
    }

    #[test]
    fn other_keys_are_not_events() {
        assert_eq!(translate(0xffe1, 0, SHIFT), None);
        assert_eq!(translate(0xffbe, 0, 0), None);
        assert_eq!(character('a', SUPER), None);
    }
}
