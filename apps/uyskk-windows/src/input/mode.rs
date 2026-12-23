use uyskk_core::InputMode;
use windows::Win32::UI::TextServices::{
    TF_CONVERSIONMODE_FULLSHAPE, TF_CONVERSIONMODE_KATAKANA, TF_CONVERSIONMODE_NATIVE,
};

pub const MODES: [InputMode; 5] = [
    InputMode::Hiragana,
    InputMode::Katakana,
    InputMode::HalfwidthKatakana,
    InputMode::FullwidthAscii,
    InputMode::Direct,
];

const CHARACTER_SET: u32 = TF_CONVERSIONMODE_NATIVE | TF_CONVERSIONMODE_KATAKANA | TF_CONVERSIONMODE_FULLSHAPE;

pub fn glyph(mode: InputMode) -> &'static str {
    match mode {
        InputMode::Hiragana => "あ",
        InputMode::Katakana => "ア",
        InputMode::HalfwidthKatakana => "ｱ",
        InputMode::FullwidthAscii => "Ａ",
        InputMode::Direct => "A",
    }
}

pub fn name(mode: InputMode) -> &'static str {
    match mode {
        InputMode::Hiragana => "ひらがな",
        InputMode::Katakana => "カタカナ",
        InputMode::HalfwidthKatakana => "半角カタカナ",
        InputMode::FullwidthAscii => "全角英数",
        InputMode::Direct => "直接入力",
    }
}

pub fn consumes_keys(mode: InputMode) -> bool {
    mode != InputMode::Direct
}

pub fn toggled(mode: InputMode) -> InputMode {
    if consumes_keys(mode) {
        InputMode::Direct
    } else {
        InputMode::Hiragana
    }
}

pub fn to_compartments(mode: InputMode, conversion: u32) -> (bool, u32) {
    let character_set = match mode {
        InputMode::Hiragana => TF_CONVERSIONMODE_NATIVE | TF_CONVERSIONMODE_FULLSHAPE,
        InputMode::Katakana => CHARACTER_SET,
        InputMode::HalfwidthKatakana => TF_CONVERSIONMODE_NATIVE | TF_CONVERSIONMODE_KATAKANA,
        InputMode::FullwidthAscii => TF_CONVERSIONMODE_FULLSHAPE,
        InputMode::Direct => return (false, conversion),
    };
    (true, conversion & !CHARACTER_SET | character_set)
}

pub fn from_compartments(open: bool, conversion: u32) -> InputMode {
    let has = |flag: u32| conversion & flag != 0;
    if !open {
        InputMode::Direct
    } else if !has(TF_CONVERSIONMODE_NATIVE) && has(TF_CONVERSIONMODE_FULLSHAPE) {
        InputMode::FullwidthAscii
    } else if !has(TF_CONVERSIONMODE_KATAKANA) || !has(TF_CONVERSIONMODE_NATIVE) {
        InputMode::Hiragana
    } else if has(TF_CONVERSIONMODE_FULLSHAPE) {
        InputMode::Katakana
    } else {
        InputMode::HalfwidthKatakana
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROMAN: u32 = 0x10;

    #[test]
    fn compartments_round_trip_every_mode() {
        for mode in MODES {
            let (open, conversion) = to_compartments(mode, 0);
            assert_eq!(from_compartments(open, conversion), mode);
        }
    }

    #[test]
    fn direct_mode_closes_the_keyboard_and_keeps_the_conversion_mode() {
        let (_, katakana) = to_compartments(InputMode::Katakana, 0);
        assert_eq!(to_compartments(InputMode::Direct, katakana), (false, katakana));
        assert_eq!(from_compartments(true, katakana), InputMode::Katakana);
    }

    #[test]
    fn other_conversion_flags_survive() {
        let (open, conversion) = to_compartments(InputMode::FullwidthAscii, CHARACTER_SET | ROMAN);
        assert!(open);
        assert_eq!(conversion, TF_CONVERSIONMODE_FULLSHAPE | ROMAN);
    }

    #[test]
    fn opening_the_keyboard_without_a_japanese_mode_selects_hiragana() {
        assert_eq!(from_compartments(true, 0), InputMode::Hiragana);
        assert_eq!(from_compartments(true, ROMAN), InputMode::Hiragana);
        assert_eq!(from_compartments(true, TF_CONVERSIONMODE_KATAKANA), InputMode::Hiragana);
        assert_eq!(from_compartments(false, CHARACTER_SET), InputMode::Direct);
    }

    #[test]
    fn toggling_switches_between_direct_and_hiragana() {
        assert_eq!(toggled(InputMode::Direct), InputMode::Hiragana);
        for mode in MODES.into_iter().filter(|mode| consumes_keys(*mode)) {
            assert_eq!(toggled(mode), InputMode::Direct);
        }
    }
}
