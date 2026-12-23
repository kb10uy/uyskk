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
    pub const ALL: [Self; 29] = [
        Self::ToggleKana,
        Self::ToggleHalfwidthKatakana,
        Self::HiraganaMode,
        Self::DirectMode,
        Self::FullwidthAsciiMode,
        Self::Commit,
        Self::Enter,
        Self::Cancel,
        Self::Backspace,
        Self::NextCandidate,
        Self::PreviousCandidate,
        Self::NextRow,
        Self::PreviousRow,
        Self::NextPage,
        Self::PreviousPage,
        Self::PurgeCandidate,
        Self::Paste,
        Self::Abbrev,
        Self::Complete,
        Self::NextCompletion,
        Self::PreviousCompletion,
        Self::CursorBackward,
        Self::CursorForward,
        Self::CursorStart,
        Self::CursorEnd,
        Self::Prefix,
        Self::Suffix,
        Self::StartReading,
        Self::StickyShift,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::ToggleKana => "toggle_kana",
            Self::ToggleHalfwidthKatakana => "toggle_halfwidth_katakana",
            Self::HiraganaMode => "hiragana_mode",
            Self::DirectMode => "direct_mode",
            Self::FullwidthAsciiMode => "fullwidth_ascii_mode",
            Self::Commit => "commit",
            Self::Enter => "enter",
            Self::Cancel => "cancel",
            Self::Backspace => "backspace",
            Self::NextCandidate => "next_candidate",
            Self::PreviousCandidate => "previous_candidate",
            Self::NextRow => "next_row",
            Self::PreviousRow => "previous_row",
            Self::NextPage => "next_page",
            Self::PreviousPage => "previous_page",
            Self::PurgeCandidate => "purge_candidate",
            Self::Paste => "paste",
            Self::Abbrev => "abbrev",
            Self::Complete => "complete",
            Self::NextCompletion => "next_completion",
            Self::PreviousCompletion => "previous_completion",
            Self::CursorBackward => "cursor_backward",
            Self::CursorForward => "cursor_forward",
            Self::CursorStart => "cursor_start",
            Self::CursorEnd => "cursor_end",
            Self::Prefix => "prefix",
            Self::Suffix => "suffix",
            Self::StartReading => "start_reading",
            Self::StickyShift => "sticky_shift",
        }
    }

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
        Self::ALL
            .into_iter()
            .find(|function| function.name() == name)
            .ok_or_else(|| ParseFunctionError(name.to_owned()))
    }
}

#[derive(Debug, Clone)]
pub struct Keymap {
    functions: HashMap<KeyEvent, Vec<Function>>,
    conversion_points: HashMap<char, char>,
}

impl Keymap {
    pub fn empty() -> Self {
        Self {
            functions: HashMap::new(),
            conversion_points: HashMap::new(),
        }
    }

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

    pub fn keys(&self, function: Function) -> impl Iterator<Item = KeyEvent> {
        let bound = self
            .functions
            .iter()
            .filter(move |(_, functions)| functions.contains(&function));
        bound.map(|(key, _)| *key)
    }

    pub fn conversion_points(&self) -> impl Iterator<Item = (char, char)> {
        self.conversion_points.iter().map(|(key, romaji)| (*key, *romaji))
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
        let mut keymap = Self::empty();
        keymap.conversion_points.extend(conversion_points);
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
    fn a_keymap_lists_what_it_binds() {
        let keymap = Keymap::default();
        let mut keys: Vec<KeyEvent> = keymap.keys(Function::Cancel).collect();
        keys.sort_by_key(|key| key.to_string());
        assert_eq!(keys, [KeyEvent::ctrl(Key::Char('g')), KeyEvent::new(Key::Escape)]);
        assert_eq!(keymap.keys(Function::HiraganaMode).count(), 0);
        assert_eq!(keymap.conversion_points().count(), 23);
        assert!(keymap.conversion_points().any(|point| point == ('K', 'k')));

        let empty = Keymap::empty();
        assert_eq!(empty.functions(&KeyEvent::new(Key::Space)), []);
        assert_eq!(empty.conversion_point('K'), None);
        assert!(
            Function::ALL
                .into_iter()
                .all(|function| empty.keys(function).count() == 0)
        );
    }

    #[test]
    fn every_function_is_listed_once_under_its_name() {
        for (index, function) in Function::ALL.into_iter().enumerate() {
            assert_eq!(function.name().parse(), Ok(function));
            assert_eq!(Function::ALL.iter().position(|other| *other == function), Some(index));
        }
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
