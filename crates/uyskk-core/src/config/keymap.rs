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
            _ => return Err(ParseFunctionError(name.to_owned())),
        })
    }
}

#[derive(Debug, Clone)]
pub struct Keymap {
    functions: HashMap<KeyEvent, Function>,
    conversion_points: HashMap<char, char>,
}

impl Keymap {
    pub fn bind(&mut self, key: KeyEvent, function: Function) {
        self.functions.insert(key, function);
    }

    pub fn unbind(&mut self, function: Function) {
        self.functions.retain(|_, bound| *bound != function);
    }

    pub fn function(&self, key: &KeyEvent) -> Option<Function> {
        self.functions.get(key).copied()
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
        ];
        let conversion_points = ('A'..='Z')
            .filter(|ch| !matches!(ch, 'L' | 'Q' | 'X'))
            .map(|ch| (ch, ch.to_ascii_lowercase()));
        Self {
            functions: functions.into_iter().collect(),
            conversion_points: conversion_points.collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_keymap_binds_functions() {
        let keymap = Keymap::default();
        assert_eq!(
            keymap.function(&KeyEvent::new(Key::Char('q'))),
            Some(Function::ToggleKana)
        );
        assert_eq!(keymap.function(&KeyEvent::ctrl(Key::Char('j'))), Some(Function::Commit));
        assert_eq!(keymap.function(&KeyEvent::ctrl(Key::Char('v'))), Some(Function::Paste));
        assert_eq!(keymap.function(&KeyEvent::new(Key::Char('/'))), Some(Function::Abbrev));
        assert_eq!(keymap.function(&KeyEvent::new(Key::Tab)), Some(Function::Complete));
        assert_eq!(
            keymap.function(&KeyEvent::shift(Key::Tab)),
            Some(Function::PreviousCompletion)
        );
        assert_eq!(
            keymap.function(&KeyEvent::new(Key::Space)),
            Some(Function::NextCandidate)
        );
        assert_eq!(keymap.function(&KeyEvent::new(Key::Char('a'))), None);
        assert_eq!(keymap.function(&KeyEvent::ctrl(Key::Space)), None);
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
        assert_eq!(keymap.function(&KeyEvent::new(Key::Tab)), Some(Function::NextCandidate));
        assert_eq!(keymap.conversion_point(';'), Some('n'));
    }

    #[test]
    fn a_function_loses_all_its_keys_at_once() {
        let mut keymap = Keymap::default();
        keymap.unbind(Function::Cancel);
        assert_eq!(keymap.function(&KeyEvent::ctrl(Key::Char('g'))), None);
        assert_eq!(keymap.function(&KeyEvent::new(Key::Escape)), None);
        assert_eq!(keymap.function(&KeyEvent::ctrl(Key::Char('j'))), Some(Function::Commit));
    }

    #[test]
    fn functions_have_names() {
        assert_eq!("toggle_kana".parse(), Ok(Function::ToggleKana));
        assert_eq!("hiragana_mode".parse(), Ok(Function::HiraganaMode));
        assert_eq!("fullwidth_ascii_mode".parse(), Ok(Function::FullwidthAsciiMode));
        assert_eq!("paste".parse(), Ok(Function::Paste));
        assert_eq!("abbrev".parse(), Ok(Function::Abbrev));
        assert_eq!("next_completion".parse(), Ok(Function::NextCompletion));
        let error = "Commit".parse::<Function>().unwrap_err();
        assert_eq!(error.to_string(), "unknown function: Commit");
    }
}
