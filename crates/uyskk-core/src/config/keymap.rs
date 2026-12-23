use std::{collections::HashMap, error::Error, fmt, str::FromStr};

use crate::key::{Key, KeyEvent};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Function {
    ToggleKana,
    ToggleHalfwidthKatakana,
    HiraganaMode,
    DirectMode,
    FullwidthAsciiMode,
    Commit,
    Enter,
    Cancel,
    Backspace,
    NextCandidate,
    PreviousCandidate,
    NextRow,
    PreviousRow,
    NextPage,
    PreviousPage,
    PurgeCandidate,
    Paste,
    Abbrev,
    Complete,
    NextCompletion,
    PreviousCompletion,
    CursorBackward,
    CursorForward,
    CursorStart,
    CursorEnd,
    Prefix,
    Suffix,
    StartReading,
    StickyShift,
}

const NORMAL: u8 = 1;
const COMPOSING: u8 = 2;
const SELECTING: u8 = 4;

impl Function {
    fn states(self) -> u8 {
        match self {
            Self::ToggleKana
            | Self::ToggleHalfwidthKatakana
            | Self::HiraganaMode
            | Self::DirectMode
            | Self::FullwidthAsciiMode
            | Self::Commit
            | Self::Enter
            | Self::Cancel
            | Self::Backspace
            | Self::Paste
            | Self::StickyShift => NORMAL | COMPOSING | SELECTING,
            Self::NextCandidate => COMPOSING | SELECTING,
            Self::PreviousCandidate
            | Self::NextRow
            | Self::PreviousRow
            | Self::NextPage
            | Self::PreviousPage
            | Self::PurgeCandidate
            | Self::Suffix => SELECTING,
            Self::Abbrev | Self::StartReading => NORMAL | SELECTING,
            Self::Complete
            | Self::NextCompletion
            | Self::PreviousCompletion
            | Self::CursorBackward
            | Self::CursorForward
            | Self::CursorStart
            | Self::CursorEnd
            | Self::Prefix => COMPOSING,
        }
    }

    /// Whether both functions can apply in one conversion state, so that they cannot share a key.
    pub fn overlaps(self, other: Self) -> bool {
        self.states() & other.states() != 0
    }

    pub(crate) fn applies_while_idle(self) -> bool {
        self.states() & NORMAL != 0
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseFunctionError(String);

impl fmt::Display for ParseFunctionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "unknown function: {}", self.0)
    }
}

impl Error for ParseFunctionError {}

impl FromStr for Function {
    type Err = ParseFunctionError;

    fn from_str(name: &str) -> Result<Self, Self::Err> {
        Ok(match name {
            "toggle_kana" => Self::ToggleKana,
            "toggle_halfwidth_katakana" => Self::ToggleHalfwidthKatakana,
            "hiragana_mode" => Self::HiraganaMode,
            "direct_mode" => Self::DirectMode,
            "fullwidth_ascii_mode" => Self::FullwidthAsciiMode,
            "commit" => Self::Commit,
            "enter" => Self::Enter,
            "cancel" => Self::Cancel,
            "backspace" => Self::Backspace,
            "next_candidate" => Self::NextCandidate,
            "previous_candidate" => Self::PreviousCandidate,
            "next_row" => Self::NextRow,
            "previous_row" => Self::PreviousRow,
            "next_page" => Self::NextPage,
            "previous_page" => Self::PreviousPage,
            "purge_candidate" => Self::PurgeCandidate,
            "paste" => Self::Paste,
            "abbrev" => Self::Abbrev,
            "complete" => Self::Complete,
            "next_completion" => Self::NextCompletion,
            "previous_completion" => Self::PreviousCompletion,
            "cursor_backward" => Self::CursorBackward,
            "cursor_forward" => Self::CursorForward,
            "cursor_start" => Self::CursorStart,
            "cursor_end" => Self::CursorEnd,
            "prefix" => Self::Prefix,
            "suffix" => Self::Suffix,
            "start_reading" => Self::StartReading,
            "sticky_shift" => Self::StickyShift,
            _ => return Err(ParseFunctionError(name.to_owned())),
        })
    }
}

#[derive(Debug, Clone)]
pub struct Keymap {
    functions: HashMap<KeyEvent, Vec<Function>>,
    conversion_points: HashMap<char, char>,
}

impl Keymap {
    /// Bind a key to a function, taking it from the functions that overlap with it.
    pub fn bind(&mut self, key: KeyEvent, function: Function) {
        let functions = self.functions.entry(key).or_default();
        functions.retain(|bound| !bound.overlaps(function));
        functions.push(function);
    }

    pub fn unbind(&mut self, function: Function) {
        self.functions.retain(|_, functions| {
            functions.retain(|bound| *bound != function);
            !functions.is_empty()
        });
    }

    pub fn functions(&self, key: &KeyEvent) -> &[Function] {
        self.functions.get(key).map_or(&[], Vec::as_slice)
    }

    pub fn set_conversion_point(&mut self, key: char, romaji: char) {
        self.conversion_points.insert(key, romaji);
    }

    pub fn conversion_point(&self, key: char) -> Option<char> {
        self.conversion_points.get(&key).copied()
    }
}

impl Default for Keymap {
    fn default() -> Self {
        let functions = [
            (KeyEvent::new(Key::Char('q')), Function::ToggleKana),
            (KeyEvent::ctrl(Key::Char('q')), Function::ToggleHalfwidthKatakana),
            (KeyEvent::new(Key::Char('l')), Function::DirectMode),
            (KeyEvent::new(Key::Char('L')), Function::FullwidthAsciiMode),
            (KeyEvent::ctrl(Key::Char('j')), Function::Commit),
            (KeyEvent::new(Key::Enter), Function::Enter),
            (KeyEvent::ctrl(Key::Char('m')), Function::Enter),
            (KeyEvent::ctrl(Key::Char('g')), Function::Cancel),
            (KeyEvent::new(Key::Escape), Function::Cancel),
            (KeyEvent::new(Key::Backspace), Function::Backspace),
            (KeyEvent::ctrl(Key::Char('h')), Function::Backspace),
            (KeyEvent::new(Key::Space), Function::NextCandidate),
            (KeyEvent::new(Key::Char('x')), Function::PreviousCandidate),
            (KeyEvent::new(Key::Down), Function::NextRow),
            (KeyEvent::new(Key::Up), Function::PreviousRow),
            (KeyEvent::new(Key::PageDown), Function::NextPage),
            (KeyEvent::new(Key::Right), Function::NextPage),
            (KeyEvent::new(Key::PageUp), Function::PreviousPage),
            (KeyEvent::new(Key::Left), Function::PreviousPage),
            (KeyEvent::new(Key::Char('X')), Function::PurgeCandidate),
            (KeyEvent::ctrl(Key::Char('v')), Function::Paste),
            (KeyEvent::new(Key::Char('/')), Function::Abbrev),
            (KeyEvent::new(Key::Tab), Function::Complete),
            (KeyEvent::new(Key::Char('.')), Function::NextCompletion),
            (KeyEvent::new(Key::Char(',')), Function::PreviousCompletion),
            (KeyEvent::shift(Key::Tab), Function::PreviousCompletion),
            (KeyEvent::new(Key::Left), Function::CursorBackward),
            (KeyEvent::ctrl(Key::Char('b')), Function::CursorBackward),
            (KeyEvent::new(Key::Right), Function::CursorForward),
            (KeyEvent::ctrl(Key::Char('f')), Function::CursorForward),
            (KeyEvent::new(Key::Home), Function::CursorStart),
            (KeyEvent::ctrl(Key::Char('a')), Function::CursorStart),
            (KeyEvent::new(Key::End), Function::CursorEnd),
            (KeyEvent::ctrl(Key::Char('e')), Function::CursorEnd),
            (KeyEvent::new(Key::Char('>')), Function::Prefix),
            (KeyEvent::new(Key::Char('>')), Function::Suffix),
            (KeyEvent::new(Key::Char('Q')), Function::StartReading),
        ];
        let conversion_points = ('A'..='Z')
            .filter(|ch| !matches!(ch, 'L' | 'Q' | 'X'))
            .map(|ch| (ch, ch.to_ascii_lowercase()));
        let mut keymap = Self {
            functions: HashMap::new(),
            conversion_points: conversion_points.collect(),
        };
        for (key, function) in functions {
            keymap.bind(key, function);
        }
        keymap
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_keymap_binds_functions() {
        let keymap = Keymap::default();
        let rows = [
            (KeyEvent::new(Key::Char('q')), &[Function::ToggleKana][..]),
            (KeyEvent::ctrl(Key::Char('j')), &[Function::Commit]),
            (KeyEvent::ctrl(Key::Char('v')), &[Function::Paste]),
            (KeyEvent::new(Key::Char('/')), &[Function::Abbrev]),
            (KeyEvent::new(Key::Tab), &[Function::Complete]),
            (KeyEvent::shift(Key::Tab), &[Function::PreviousCompletion]),
            (KeyEvent::new(Key::Space), &[Function::NextCandidate]),
            (
                KeyEvent::new(Key::Left),
                &[Function::PreviousPage, Function::CursorBackward],
            ),
            (KeyEvent::new(Key::Char('>')), &[Function::Prefix, Function::Suffix]),
            (KeyEvent::new(Key::Char('a')), &[]),
            (KeyEvent::ctrl(Key::Space), &[]),
        ];
        for (key, functions) in rows {
            assert_eq!(keymap.functions(&key), functions, "{key:?}");
        }
    }

    #[test]
    fn default_conversion_points_exclude_function_letters() {
        let keymap = Keymap::default();
        assert_eq!(keymap.conversion_point('K'), Some('k'));
        assert_eq!(keymap.conversion_point('k'), None);
        for ch in ['L', 'Q', 'X', '1', 'あ'] {
            assert_eq!(keymap.conversion_point(ch), None);
        }
    }

    #[test]
    fn bindings_can_be_changed() {
        let mut keymap = Keymap::default();
        keymap.bind(KeyEvent::new(Key::Tab), Function::NextCandidate);
        keymap.set_conversion_point(';', 'n');
        assert_eq!(keymap.functions(&KeyEvent::new(Key::Tab)), [Function::NextCandidate]);
        assert_eq!(keymap.conversion_point(';'), Some('n'));
    }

    #[test]
    fn a_key_is_taken_only_from_the_functions_that_overlap() {
        let mut keymap = Keymap::default();
        let left = KeyEvent::new(Key::Left);
        keymap.bind(left, Function::Complete);
        assert_eq!(keymap.functions(&left), [Function::PreviousPage, Function::Complete]);
        keymap.bind(left, Function::NextCandidate);
        assert_eq!(keymap.functions(&left), [Function::NextCandidate]);
        assert!(Function::Abbrev.overlaps(Function::Commit));
        assert!(!Function::Abbrev.overlaps(Function::CursorEnd));
    }

    #[test]
    fn a_function_loses_all_its_keys_at_once() {
        let mut keymap = Keymap::default();
        keymap.unbind(Function::Cancel);
        keymap.unbind(Function::PreviousPage);
        assert_eq!(keymap.functions(&KeyEvent::ctrl(Key::Char('g'))), []);
        assert_eq!(keymap.functions(&KeyEvent::new(Key::Escape)), []);
        assert_eq!(keymap.functions(&KeyEvent::ctrl(Key::Char('j'))), [Function::Commit]);
        assert_eq!(keymap.functions(&KeyEvent::new(Key::Left)), [Function::CursorBackward]);
    }

    #[test]
    fn functions_have_names() {
        assert_eq!("toggle_kana".parse(), Ok(Function::ToggleKana));
        assert_eq!("hiragana_mode".parse(), Ok(Function::HiraganaMode));
        assert_eq!("fullwidth_ascii_mode".parse(), Ok(Function::FullwidthAsciiMode));
        assert_eq!("paste".parse(), Ok(Function::Paste));
        assert_eq!("abbrev".parse(), Ok(Function::Abbrev));
        assert_eq!("next_completion".parse(), Ok(Function::NextCompletion));
        assert_eq!("cursor_backward".parse(), Ok(Function::CursorBackward));
        assert_eq!("sticky_shift".parse(), Ok(Function::StickyShift));
        let error = "Commit".parse::<Function>().unwrap_err();
        assert_eq!(error.to_string(), "unknown function: Commit");
    }
}
