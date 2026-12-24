use uyskk_core::InputMode;

/// The order of the menu.
pub const MODES: [InputMode; 5] = [
    InputMode::Hiragana,
    InputMode::Katakana,
    InputMode::HalfwidthKatakana,
    InputMode::FullwidthAscii,
    InputMode::Direct,
];

pub fn toggled(mode: InputMode) -> InputMode {
    if mode == InputMode::Direct {
        InputMode::Hiragana
    } else {
        InputMode::Direct
    }
}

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
