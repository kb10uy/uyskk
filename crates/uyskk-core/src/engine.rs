use std::{fmt, mem, sync::Arc};

use crate::{
    config::Config,
    dictionary::{Candidate, Dictionary, LookupError, LookupKey, Okuri},
    kana::{to_fullwidth_ascii, to_halfwidth_katakana, to_katakana},
    key::{Key, KeyEvent},
    keymap::Function,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum InputMode {
    Hiragana,
    Katakana,
    HalfwidthKatakana,
    FullwidthAscii,
    Direct,
}

impl InputMode {
    fn kana(self, hiragana: &str) -> String {
        match self {
            Self::Katakana => to_katakana(hiragana),
            Self::HalfwidthKatakana => to_halfwidth_katakana(hiragana),
            Self::Hiragana | Self::FullwidthAscii | Self::Direct => hiragana.to_owned(),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProcessResult {
    pub consumed: bool,
    pub committed: String,
    pub error: Option<LookupError>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Preedit {
    Normal {
        pending: String,
    },
    Composing {
        reading: String,
        okuri: Option<String>,
        pending: String,
    },
    Selecting {
        candidate: String,
        okuri: String,
    },
}

impl fmt::Display for Preedit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Normal { pending } => f.write_str(pending),
            Self::Composing {
                reading,
                okuri,
                pending,
            } => {
                write!(f, "▽{reading}")?;
                if let Some(okuri) = okuri {
                    write!(f, "*{okuri}")?;
                }
                f.write_str(pending)
            }
            Self::Selecting { candidate, okuri } => write!(f, "▼{candidate}{okuri}"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Candidates<'a> {
    pub items: &'a [Candidate],
    pub selected: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot<'a> {
    pub mode: InputMode,
    pub preedit: Preedit,
    pub candidates: Option<Candidates<'a>>,
}

struct OkuriInput {
    consonant: char,
    kana: String,
}

struct Composing {
    reading: String,
    okuri: Option<OkuriInput>,
}

impl Composing {
    fn push(&mut self, kana: &str) {
        match &mut self.okuri {
            Some(okuri) => okuri.kana.push_str(kana),
            None => self.reading.push_str(kana),
        }
    }

    fn okuri_kana(&self) -> &str {
        self.okuri.as_ref().map_or("", |okuri| &okuri.kana)
    }

    fn unmarked(mut self) -> Self {
        if let Some(okuri) = self.okuri.take() {
            self.reading.push_str(&okuri.kana);
        }
        self
    }
}

struct Selecting {
    source: Composing,
    candidates: Vec<Candidate>,
    index: usize,
}

impl Selecting {
    fn text(&self, mode: InputMode) -> String {
        format!(
            "{}{}",
            self.candidates[self.index].text,
            mode.kana(self.source.okuri_kana())
        )
    }
}

enum State {
    Normal,
    Composing(Composing),
    Selecting(Selecting),
}

enum Command {
    Function(Function),
    Input { ch: char, point: bool },
}

enum Dispatch {
    PassThrough,
    Ignore,
    Run(Command),
}

pub struct Engine {
    config: Arc<Config>,
    dictionary: Arc<dyn Dictionary>,
    mode: InputMode,
    state: State,
    pending: String,
}

impl Engine {
    pub fn new(config: Arc<Config>, dictionary: Arc<dyn Dictionary>) -> Self {
        Self {
            config,
            dictionary,
            mode: InputMode::Hiragana,
            state: State::Normal,
            pending: String::new(),
        }
    }

    pub fn would_consume(&self, key: &KeyEvent) -> bool {
        !matches!(self.dispatch(key), Dispatch::PassThrough)
    }

    pub fn process_key(&mut self, key: &KeyEvent) -> ProcessResult {
        let mut result = ProcessResult::default();
        match self.dispatch(key) {
            Dispatch::PassThrough => {}
            Dispatch::Ignore => result.consumed = true,
            Dispatch::Run(command) => {
                result.consumed = true;
                match command {
                    Command::Function(function) => self.run(function, &mut result),
                    Command::Input { ch, point } => self.input(ch, point, &mut result),
                }
            }
        }
        result
    }

    pub fn snapshot(&self) -> Snapshot<'_> {
        let (preedit, candidates) = match &self.state {
            State::Normal => (
                Preedit::Normal {
                    pending: self.pending.clone(),
                },
                None,
            ),
            State::Composing(composing) => (
                Preedit::Composing {
                    reading: self.mode.kana(&composing.reading),
                    okuri: composing.okuri.as_ref().map(|okuri| self.mode.kana(&okuri.kana)),
                    pending: self.pending.clone(),
                },
                None,
            ),
            State::Selecting(selecting) => (
                Preedit::Selecting {
                    candidate: selecting.candidates[selecting.index].text.clone(),
                    okuri: self.mode.kana(selecting.source.okuri_kana()),
                },
                Some(Candidates {
                    items: &selecting.candidates,
                    selected: selecting.index,
                }),
            ),
        };
        Snapshot {
            mode: self.mode,
            preedit,
            candidates,
        }
    }

    pub fn set_mode(&mut self, mode: InputMode) {
        self.reset();
        self.mode = mode;
    }

    pub fn reset(&mut self) {
        self.state = State::Normal;
        self.pending.clear();
    }

    fn is_composing(&self) -> bool {
        !self.pending.is_empty() || !matches!(self.state, State::Normal)
    }

    fn dispatch(&self, key: &KeyEvent) -> Dispatch {
        let function = self.config.keymap.function(key);
        let text = key.text();
        match self.mode {
            InputMode::Direct if function == Some(Function::Commit) => {
                return Dispatch::Run(Command::Function(Function::Commit));
            }
            InputMode::Direct => return Dispatch::PassThrough,
            InputMode::FullwidthAscii => {
                return match (function, text) {
                    (Some(Function::Commit), _) => Dispatch::Run(Command::Function(Function::Commit)),
                    (_, Some(ch)) if ch == ' ' || ch.is_ascii_graphic() => {
                        Dispatch::Run(Command::Input { ch, point: false })
                    }
                    _ => Dispatch::PassThrough,
                };
            }
            InputMode::Hiragana | InputMode::Katakana | InputMode::HalfwidthKatakana => {}
        }

        let input = match (key.key, text) {
            (Key::Char(_), Some(ch)) => Some(match self.config.keymap.conversion_point(ch) {
                Some(romaji) => (romaji, true),
                None => (ch, false),
            }),
            _ => None,
        };
        if let Some((ch, point)) = input
            && !self.pending.is_empty()
            && self.config.romaji.continues(&self.pending, ch)
        {
            return Dispatch::Run(Command::Input { ch, point });
        }
        if let Some(function) = function
            && self.applies(function)
        {
            return Dispatch::Run(Command::Function(function));
        }
        match (input, text) {
            (Some((ch, point)), _) => Dispatch::Run(Command::Input { ch, point }),
            (None, Some(ch)) if self.is_composing() => Dispatch::Run(Command::Input { ch, point: false }),
            (None, _) if self.is_composing() => Dispatch::Ignore,
            (None, _) => Dispatch::PassThrough,
        }
    }

    fn applies(&self, function: Function) -> bool {
        match function {
            Function::ToggleKana
            | Function::ToggleHalfwidthKatakana
            | Function::DirectMode
            | Function::FullwidthAsciiMode
            | Function::Commit => true,
            Function::Enter | Function::Cancel | Function::Backspace => self.is_composing(),
            Function::NextCandidate => !matches!(self.state, State::Normal),
            Function::PreviousCandidate => matches!(self.state, State::Selecting(_)),
        }
    }

    fn run(&mut self, function: Function, result: &mut ProcessResult) {
        match function {
            Function::Commit if matches!(self.mode, InputMode::Direct | InputMode::FullwidthAscii) => {
                self.mode = InputMode::Hiragana;
            }
            Function::Commit | Function::Enter => self.commit(self.mode, result),
            Function::ToggleKana | Function::ToggleHalfwidthKatakana => {
                let target = match (function, self.mode) {
                    (Function::ToggleKana, InputMode::Hiragana) => InputMode::Katakana,
                    (Function::ToggleHalfwidthKatakana, InputMode::Hiragana | InputMode::Katakana) => {
                        InputMode::HalfwidthKatakana
                    }
                    _ => InputMode::Hiragana,
                };
                if matches!(self.state, State::Composing(_)) {
                    self.commit(target, result);
                } else {
                    self.commit(self.mode, result);
                    self.mode = target;
                }
            }
            Function::DirectMode => {
                self.commit(self.mode, result);
                self.mode = InputMode::Direct;
            }
            Function::FullwidthAsciiMode => {
                self.commit(self.mode, result);
                self.mode = InputMode::FullwidthAscii;
            }
            Function::Cancel => self.cancel(),
            Function::Backspace => self.backspace(result),
            Function::NextCandidate => self.next_candidate(result),
            Function::PreviousCandidate => self.previous_candidate(),
        }
    }

    fn input(&mut self, ch: char, point: bool, result: &mut ProcessResult) {
        if self.mode == InputMode::FullwidthAscii {
            result.committed.push(to_fullwidth_ascii(ch));
            return;
        }
        if matches!(self.state, State::Selecting(_)) {
            self.commit(self.mode, result);
        }

        let first = self.pending.chars().next().unwrap_or(ch);
        let kana = self.config.romaji.feed(&mut self.pending, ch);
        let rest = self.pending.chars().next();
        let ready = match &mut self.state {
            State::Normal if !point => {
                result.committed.push_str(&self.mode.kana(&kana));
                false
            }
            State::Normal => {
                let mut reading = String::new();
                if rest.is_some() {
                    result.committed.push_str(&self.mode.kana(&kana));
                } else {
                    reading = kana;
                }
                self.state = State::Composing(Composing { reading, okuri: None });
                false
            }
            State::Composing(composing) => {
                match &mut composing.okuri {
                    Some(okuri) => {
                        if okuri.kana.is_empty()
                            && kana.is_empty()
                            && let Some(rest) = rest
                        {
                            okuri.consonant = rest;
                        }
                        okuri.kana.push_str(&kana);
                    }
                    None if point && !composing.reading.is_empty() => match rest {
                        Some(rest) => {
                            composing.reading.push_str(&kana);
                            composing.okuri = Some(OkuriInput {
                                consonant: rest,
                                kana: String::new(),
                            });
                        }
                        None => composing.okuri = Some(OkuriInput { consonant: first, kana }),
                    },
                    None => composing.reading.push_str(&kana),
                }
                rest.is_none() && !composing.okuri_kana().is_empty()
            }
            State::Selecting(_) => false,
        };
        if ready {
            self.convert(result);
        }
    }

    fn commit(&mut self, kana: InputMode, result: &mut ProcessResult) {
        let flushed = self.config.romaji.flush(&mut self.pending);
        match mem::replace(&mut self.state, State::Normal) {
            State::Normal => result.committed.push_str(&kana.kana(&flushed)),
            State::Composing(mut composing) => {
                composing.push(&flushed);
                result.committed.push_str(&kana.kana(&composing.unmarked().reading));
            }
            State::Selecting(selecting) => result.committed.push_str(&selecting.text(self.mode)),
        }
    }

    fn cancel(&mut self) {
        self.pending.clear();
        if let State::Selecting(selecting) = mem::replace(&mut self.state, State::Normal) {
            self.state = State::Composing(selecting.source.unmarked());
        }
    }

    fn backspace(&mut self, result: &mut ProcessResult) {
        if self.pending.pop().is_some() {
            if let State::Composing(composing) = &mut self.state
                && self.pending.is_empty()
                && composing.okuri.as_ref().is_some_and(|okuri| okuri.kana.is_empty())
            {
                composing.okuri = None;
            }
            return;
        }
        match mem::replace(&mut self.state, State::Normal) {
            State::Normal => {}
            State::Composing(mut composing) => {
                if let Some(okuri) = &mut composing.okuri {
                    okuri.kana.pop();
                    if okuri.kana.is_empty() {
                        composing.okuri = None;
                    }
                } else if composing.reading.pop().is_none() {
                    return;
                }
                self.state = State::Composing(composing);
            }
            State::Selecting(selecting) => {
                let mut text = selecting.text(self.mode);
                text.pop();
                result.committed.push_str(&text);
            }
        }
    }

    fn next_candidate(&mut self, result: &mut ProcessResult) {
        match &mut self.state {
            State::Selecting(selecting) => {
                if selecting.index + 1 < selecting.candidates.len() {
                    selecting.index += 1;
                }
            }
            State::Composing(composing) if composing.okuri.is_none() => {
                composing.reading.push_str(&self.config.romaji.flush(&mut self.pending));
                if !composing.reading.is_empty() {
                    self.convert(result);
                }
            }
            State::Composing(_) | State::Normal => {}
        }
    }

    fn previous_candidate(&mut self) {
        match &mut self.state {
            State::Selecting(selecting) if selecting.index > 0 => selecting.index -= 1,
            _ => self.cancel(),
        }
    }

    fn convert(&mut self, result: &mut ProcessResult) {
        let State::Composing(composing) = mem::replace(&mut self.state, State::Normal) else {
            return;
        };
        let key = LookupKey {
            stem: &composing.reading,
            okuri: composing.okuri.as_ref().map(|okuri| Okuri {
                consonant: okuri.consonant,
                kana: &okuri.kana,
            }),
        };
        let candidates = self.dictionary.lookup(&key).unwrap_or_else(|error| {
            result.error = Some(error);
            Vec::new()
        });
        self.state = if candidates.is_empty() {
            State::Composing(composing.unmarked())
        } else {
            State::Selecting(Selecting {
                source: composing,
                candidates,
                index: 0,
            })
        };
    }
}
