use uyskk_core::{InputMode, Key, KeyEvent, Modifiers};
use windows::Win32::{
    Foundation::{LPARAM, WPARAM},
    UI::Input::KeyboardAndMouse::{
        GetKeyboardState, ToUnicode, VIRTUAL_KEY, VK_BACK, VK_CONTROL, VK_CONVERT, VK_DELETE, VK_DOWN, VK_END,
        VK_ESCAPE, VK_HOME, VK_IME_OFF, VK_IME_ON, VK_KANJI, VK_LCONTROL, VK_LEFT, VK_LMENU, VK_MENU, VK_NEXT,
        VK_NONCONVERT, VK_OEM_AUTO, VK_OEM_ENLW, VK_PRIOR, VK_RCONTROL, VK_RETURN, VK_RIGHT, VK_RMENU, VK_SHIFT,
        VK_SPACE, VK_TAB, VK_UP,
    },
};

use super::mode;

const PRESSED: u8 = 0x80;
const KEEP_KEYBOARD_STATE: u32 = 4;

pub fn from_message(wparam: WPARAM, lparam: LPARAM) -> Option<KeyEvent> {
    let mut state = [0; 256];
    unsafe { GetKeyboardState(&mut state) }.ok()?;
    translate(VIRTUAL_KEY(wparam.0 as u16), (lparam.0 >> 16) as u32 & 0xff, &state)
}

pub fn mode_switch(wparam: WPARAM, current: InputMode) -> Option<InputMode> {
    match VIRTUAL_KEY(wparam.0 as u16) {
        VK_KANJI | VK_OEM_AUTO | VK_OEM_ENLW => Some(mode::toggled(current)),
        VK_IME_ON if mode::consumes_keys(current) => Some(current),
        VK_IME_ON => Some(InputMode::Hiragana),
        VK_IME_OFF => Some(InputMode::Direct),
        _ => None,
    }
}

fn translate(key: VIRTUAL_KEY, scan_code: u32, state: &[u8; 256]) -> Option<KeyEvent> {
    let pressed = |key: VIRTUAL_KEY| state[usize::from(key.0)] & PRESSED != 0;
    let mut modifiers = Modifiers {
        shift: pressed(VK_SHIFT),
        ctrl: pressed(VK_CONTROL),
        alt: pressed(VK_MENU),
    };
    let key = match key {
        VK_SPACE => Key::Space,
        VK_RETURN => Key::Enter,
        VK_TAB => Key::Tab,
        VK_BACK => Key::Backspace,
        VK_DELETE => Key::Delete,
        VK_ESCAPE => Key::Escape,
        VK_LEFT => Key::Left,
        VK_RIGHT => Key::Right,
        VK_UP => Key::Up,
        VK_DOWN => Key::Down,
        VK_HOME => Key::Home,
        VK_END => Key::End,
        VK_PRIOR => Key::PageUp,
        VK_NEXT => Key::PageDown,
        VK_CONVERT => Key::Henkan,
        VK_NONCONVERT => Key::Muhenkan,
        _ => {
            modifiers.shift = false;
            Key::Char(character(key, scan_code, state)?)
        }
    };
    Some(KeyEvent { key, modifiers })
}

fn character(key: VIRTUAL_KEY, scan_code: u32, state: &[u8; 256]) -> Option<char> {
    let mut state = *state;
    for modifier in [VK_CONTROL, VK_LCONTROL, VK_RCONTROL, VK_MENU, VK_LMENU, VK_RMENU] {
        state[usize::from(modifier.0)] = 0;
    }
    let mut buffer = [0; 8];
    let length = unsafe {
        ToUnicode(
            u32::from(key.0),
            scan_code,
            Some(&state),
            &mut buffer,
            KEEP_KEYBOARD_STATE,
        )
    };
    if length != 1 {
        return None;
    }
    char::from_u32(u32::from(buffer[0])).filter(|ch| !ch.is_control())
}

#[cfg(test)]
mod tests {
    use windows::Win32::UI::Input::KeyboardAndMouse::{VK_A, VK_F1};

    use super::*;

    fn state(pressed: &[VIRTUAL_KEY]) -> [u8; 256] {
        let mut state = [0; 256];
        for key in pressed {
            state[usize::from(key.0)] = PRESSED;
        }
        state
    }

    fn event(token: &str) -> Option<KeyEvent> {
        Some(token.parse().unwrap())
    }

    #[test]
    fn named_keys_keep_shift() {
        assert_eq!(translate(VK_SPACE, 0, &state(&[])), event("SPC"));
        assert_eq!(translate(VK_SPACE, 0, &state(&[VK_SHIFT])), event("S-SPC"));
        assert_eq!(translate(VK_BACK, 0, &state(&[])), event("DEL"));
        assert_eq!(translate(VK_RETURN, 0, &state(&[VK_CONTROL])), event("C-RET"));
        assert_eq!(translate(VK_NEXT, 0, &state(&[VK_MENU])), event("A-PageDown"));
        assert_eq!(translate(VK_CONVERT, 0, &state(&[])), event("Henkan"));
        assert_eq!(translate(VK_NONCONVERT, 0, &state(&[VK_SHIFT])), event("S-Muhenkan"));
    }

    #[test]
    fn characters_absorb_shift_and_keep_other_modifiers() {
        assert_eq!(translate(VK_A, 0, &state(&[])), event("a"));
        assert_eq!(translate(VK_A, 0, &state(&[VK_SHIFT])), event("A"));
        assert_eq!(translate(VK_A, 0, &state(&[VK_CONTROL])), event("C-a"));
        assert_eq!(translate(VK_A, 0, &state(&[VK_CONTROL, VK_MENU])), event("C-A-a"));
    }

    #[test]
    fn keys_without_a_character_are_not_events() {
        assert_eq!(translate(VK_SHIFT, 0, &state(&[VK_SHIFT])), None);
        assert_eq!(translate(VK_F1, 0, &state(&[])), None);
    }

    #[test]
    fn ime_keys_switch_the_mode() {
        let switch = |key: VIRTUAL_KEY, mode| mode_switch(WPARAM(usize::from(key.0)), mode);
        for key in [VK_KANJI, VK_OEM_AUTO, VK_OEM_ENLW] {
            assert_eq!(switch(key, InputMode::Direct), Some(InputMode::Hiragana));
            assert_eq!(switch(key, InputMode::Katakana), Some(InputMode::Direct));
        }
        assert_eq!(switch(VK_IME_ON, InputMode::Direct), Some(InputMode::Hiragana));
        assert_eq!(switch(VK_IME_ON, InputMode::Katakana), Some(InputMode::Katakana));
        assert_eq!(switch(VK_IME_OFF, InputMode::Katakana), Some(InputMode::Direct));
        assert_eq!(switch(VK_A, InputMode::Direct), None);
    }
}
