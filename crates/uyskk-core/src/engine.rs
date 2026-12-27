use std::{fmt, mem, ops::Range, sync::Arc};

use crate::{
    config::{Config, Function, SelectionBackspace},
    dictionary::{Candidate, Dictionary, DictionaryError, LookupKey, Okuri, numeric_key},
    kana::{okuri_consonant, to_fullwidth_ascii, to_halfwidth_katakana, to_katakana},
    key::{Key, KeyEvent},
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
            Self::FullwidthAscii => hiragana.chars().map(to_fullwidth_ascii).collect(),
            Self::Hiragana | Self::Direct => hiragana.to_owned(),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProcessResult {
    pub consumed: bool,
    pub committed: String,
    pub error: Option<DictionaryError>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    Row(usize),
    Commit,
    Cancel,
    NextPage,
    PreviousPage,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Registering {
    pub reading: String,
    pub okuri: Option<String>,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Preedit {
    pub registrations: Vec<Registering>,
    pub conversion: Conversion,
}

impl fmt::Display for Preedit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for registering in &self.registrations {
            write!(f, "[登録:{}", registering.reading)?;
            if let Some(okuri) = &registering.okuri {
                write!(f, "*{okuri}")?;
            }
            write!(f, "]{}", registering.text)?;
        }
        self.conversion.fmt(f)
    }
}

impl Preedit {
    /// The UTF-8 byte offset of the caret in the text that `Display` writes.
    pub fn cursor(&self) -> usize {
        let length = self.to_string().len();
        match &self.conversion {
            Conversion::Composing { reading, cursor, .. } => length - (reading.len() - cursor),
            _ => length,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Conversion {
    Normal {
        pending: String,
    },
    Composing {
        reading: String,
        okuri: Option<String>,
        pending: String,
        cursor: usize,
    },
    Selecting {
        candidate: String,
        okuri: String,
    },
    Purging {
        candidate: String,
        okuri: String,
    },
}

impl fmt::Display for Conversion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Normal { pending } => f.write_str(pending),
            Self::Composing {
                reading,
                okuri,
                pending,
                cursor,
            } => {
                let (before, after) = reading.split_at(*cursor);
                write!(f, "▽{before}")?;
                if let Some(okuri) = okuri {
                    write!(f, "*{okuri}")?;
                }
                write!(f, "{pending}{after}")
            }
            Self::Selecting { candidate, okuri } => write!(f, "▼{candidate}{okuri}"),
            Self::Purging { candidate, okuri } => write!(f, "▼{candidate}{okuri}[削除?(Y/n)]"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidates<'a> {
    pub items: &'a [Candidate],
    pub selected: usize,
    pub page: Option<Range<usize>>,
    pub labels: &'a str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot<'a> {
    pub mode: InputMode,
    pub preedit: Preedit,
    pub candidates: Option<Candidates<'a>>,
}

struct OkuriInput {
    point: Option<char>,
    kana: String,
}

struct Composing {
    reading: String,
    okuri: Option<OkuriInput>,
    tail: String,
    abbrev: bool,
    cursor: usize,
}

impl Composing {
    fn new(reading: String, abbrev: bool) -> Self {
        Self {
            cursor: reading.len(),
            reading,
            okuri: None,
            tail: String::new(),
            abbrev,
        }
    }

    fn insert(&mut self, kana: &str) {
        match &mut self.okuri {
            Some(okuri) => okuri.kana.push_str(kana),
            None => {
                self.reading.insert_str(self.cursor, kana);
                self.cursor += kana.len();
            }
        }
    }

    fn replace(&mut self, reading: String) {
        self.cursor = reading.len();
        self.reading = reading;
    }

    fn okuri_kana(&self) -> &str {
        self.okuri.as_ref().map_or("", |okuri| &okuri.kana)
    }

    fn following(&self) -> String {
        format!("{}{}", self.okuri_kana(), self.tail)
    }

    fn key(&self) -> LookupKey<'_> {
        LookupKey {
            stem: &self.reading,
            okuri: self.okuri.as_ref().map(|okuri| Okuri {
                consonant: okuri_consonant(&okuri.kana).or(okuri.point).unwrap_or_default(),
                kana: &okuri.kana,
            }),
            numbers: &[],
        }
    }

    fn unmarked(mut self) -> Self {
        if let Some(okuri) = self.okuri.take() {
            self.reading.push_str(&okuri.kana);
        }
        self.reading.push_str(&mem::take(&mut self.tail));
        self.cursor = self.reading.len();
        self
    }

    fn start_automatically(&mut self, keywords: &[String]) {
        let ends = |keyword: &&String| {
            !keyword.is_empty() && self.reading.len() > keyword.len() && self.reading.ends_with(keyword.as_str())
        };
        if self.okuri.is_none()
            && !self.abbrev
            && self.cursor == self.reading.len()
            && let Some(keyword) = keywords.iter().find(ends)
        {
            self.tail = self.reading.split_off(self.reading.len() - keyword.len());
            self.cursor = self.reading.len();
        }
    }
}

struct Selecting {
    source: Composing,
    candidates: Vec<Candidate>,
    index: usize,
}

impl Selecting {
    fn move_to(&mut self, target: Option<usize>) -> bool {
        match target {
            Some(target) if target < self.candidates.len() => {
                self.index = target;
                true
            }
            _ => false,
        }
    }

    fn text(&self, mode: InputMode) -> String {
        format!(
            "{}{}",
            self.candidates[self.index].text,
            mode.kana(&self.source.following())
        )
    }
}

struct Completion {
    readings: Vec<String>,
    index: usize,
}

enum State {
    Normal,
    Composing(Composing),
    Selecting(Selecting),
    Purging(Selecting),
}

enum Origin {
    Unknown(Composing),
    Exhausted(Selecting),
}

impl Origin {
    fn source(&self) -> &Composing {
        match self {
            Self::Unknown(composing) => composing,
            Self::Exhausted(selecting) => &selecting.source,
        }
    }
}

struct Registration {
    origin: Origin,
    mode: InputMode,
    text: String,
}

enum Command {
    Function(Function),
    Input { ch: char, point: bool },
    Select(usize),
    Confirm(bool),
    Sticky(Option<char>),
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
    registrations: Vec<Registration>,
    completion: Option<Completion>,
    learning: bool,
}

fn completes(function: Function) -> bool {
    matches!(
        function,
        Function::Complete | Function::NextCompletion | Function::PreviousCompletion
    )
}

impl Engine {
    pub fn new(config: Arc<Config>, dictionary: Arc<dyn Dictionary>) -> Self {
        Self {
            config,
            dictionary,
            mode: InputMode::Hiragana,
            state: State::Normal,
            pending: String::new(),
            registrations: Vec::new(),
            completion: None,
            learning: true,
        }
    }

    pub fn set_learning(&mut self, learning: bool) {
        self.learning = learning;
    }

    pub fn would_consume(&self, key: &KeyEvent) -> bool {
        !matches!(self.dispatch(key), Dispatch::PassThrough)
    }

    pub fn process_key(&mut self, key: &KeyEvent) -> ProcessResult {
        let mut result = ProcessResult::default();
        let depth = self.registrations.len();
        let dispatch = self.dispatch(key);
        if !matches!(dispatch, Dispatch::PassThrough)
            && !matches!(dispatch, Dispatch::Run(Command::Function(function)) if completes(function))
        {
            self.completion = None;
        }
        match dispatch {
            Dispatch::PassThrough => {}
            Dispatch::Ignore => result.consumed = true,
            Dispatch::Run(command) => {
                result.consumed = true;
                match command {
                    Command::Function(function) => self.run(function, &mut result),
                    Command::Input { ch, point } => self.input(ch, point, &mut result),
                    Command::Select(index) => self.select(index, &mut result),
                    Command::Confirm(yes) => self.confirm(yes, &mut result),
                    Command::Sticky(text) => self.sticky(text, &mut result),
                }
            }
        }
        self.deliver(depth, &mut result);
        result
    }

    pub fn pastes(&self, key: &KeyEvent) -> bool {
        matches!(self.dispatch(key), Dispatch::Run(Command::Function(Function::Paste)))
    }

    pub fn paste(&mut self, text: &str) -> ProcessResult {
        let mut result = ProcessResult {
            consumed: self.is_composing(),
            ..Default::default()
        };
        let text: String = text.chars().filter(|ch| !ch.is_control()).collect();
        if !result.consumed || text.is_empty() {
            return result;
        }
        self.completion = None;
        match &mut self.state {
            State::Composing(composing) if composing.okuri.is_none() => {
                composing.insert(&self.config.romaji.flush(&mut self.pending));
                composing.insert(&text);
            }
            State::Composing(_) | State::Purging(_) => {}
            State::Normal | State::Selecting(_) => {
                self.commit(self.mode, &mut result);
                result.committed.push_str(&text);
            }
        }
        self.deliver(self.registrations.len(), &mut result);
        result
    }

    pub fn choose(&mut self, choice: Choice) -> ProcessResult {
        let mut result = ProcessResult::default();
        let State::Selecting(selecting) = &mut self.state else {
            return result;
        };
        let list = &self.config.candidate_list;
        let Some(page) = list.page(selecting.index, selecting.candidates.len()) else {
            return result;
        };
        match choice {
            Choice::Row(row) => match page.start.checked_add(row) {
                Some(index) if index < page.end => selecting.index = index,
                _ => return result,
            },
            Choice::Commit => self.commit(self.mode, &mut result),
            Choice::Cancel => self.cancel(!self.config.behavior.delete_okuri_on_cancel),
            Choice::NextPage | Choice::PreviousPage => {
                self.turn_page(choice == Choice::NextPage);
            }
        }
        result.consumed = true;
        self.deliver(self.registrations.len(), &mut result);
        result
    }

    fn deliver(&mut self, depth: usize, result: &mut ProcessResult) {
        let depth = depth.min(self.registrations.len());
        if let Some(registration) = depth.checked_sub(1).and_then(|outer| self.registrations.get_mut(outer)) {
            registration.text.push_str(&mem::take(&mut result.committed));
        }
    }

    pub fn snapshot(&self) -> Snapshot<'_> {
        let (conversion, candidates) = match &self.state {
            State::Normal => (
                Conversion::Normal {
                    pending: self.pending.clone(),
                },
                None,
            ),
            State::Composing(composing) => (
                Conversion::Composing {
                    reading: self.mode.kana(&composing.reading),
                    okuri: composing.okuri.as_ref().map(|okuri| self.mode.kana(&okuri.kana)),
                    pending: self.pending.clone(),
                    cursor: self.mode.kana(&composing.reading[..composing.cursor]).len(),
                },
                None,
            ),
            State::Selecting(selecting) => (
                Conversion::Selecting {
                    candidate: selecting.candidates[selecting.index].text.clone(),
                    okuri: self.mode.kana(&selecting.source.following()),
                },
                Some(self.candidates(selecting)),
            ),
            State::Purging(selecting) => (
                Conversion::Purging {
                    candidate: selecting.candidates[selecting.index].text.clone(),
                    okuri: self.mode.kana(&selecting.source.following()),
                },
                Some(self.candidates(selecting)),
            ),
        };
        let registrations = self.registrations.iter().map(|registration| {
            let source = registration.origin.source();
            Registering {
                reading: numeric_key(&source.reading).0,
                okuri: source.okuri.as_ref().map(|okuri| okuri.kana.clone()),
                text: registration.text.clone(),
            }
        });
        Snapshot {
            mode: self.mode,
            preedit: Preedit {
                registrations: registrations.collect(),
                conversion,
            },
            candidates,
        }
    }

    pub fn set_config(&mut self, config: Arc<Config>) {
        self.config = config;
    }

    pub fn mode(&self) -> InputMode {
        self.mode
    }

    pub fn set_mode(&mut self, mode: InputMode) {
        self.reset();
        self.mode = mode;
    }

    pub fn reset(&mut self) {
        self.state = State::Normal;
        self.pending.clear();
        self.registrations.clear();
        self.completion = None;
    }

    fn candidates<'a>(&'a self, selecting: &'a Selecting) -> Candidates<'a> {
        let list = &self.config.candidate_list;
        Candidates {
            items: &selecting.candidates,
            selected: selecting.index,
            page: list.page(selecting.index, selecting.candidates.len()),
            labels: list.labels.first().map_or("", String::as_str),
        }
    }

    fn is_idle(&self) -> bool {
        self.pending.is_empty() && matches!(self.state, State::Normal)
    }

    fn is_composing(&self) -> bool {
        !self.is_idle() || !self.registrations.is_empty()
    }

    fn is_abbrev(&self) -> bool {
        matches!(&self.state, State::Composing(composing) if composing.abbrev)
    }

    fn dispatch(&self, key: &KeyEvent) -> Dispatch {
        let functions = self.config.keymap.functions(key);
        let text = key.text();
        if matches!(self.mode, InputMode::Direct | InputMode::FullwidthAscii) {
            let registering = !self.registrations.is_empty();
            let function = functions.iter().copied().find(|function| function.applies_while_idle());
            return match (function, text) {
                (Some(function @ (Function::Commit | Function::HiraganaMode)), _) => {
                    Dispatch::Run(Command::Function(function))
                }
                (Some(function @ (Function::Enter | Function::Cancel | Function::Backspace | Function::Paste)), _)
                    if registering =>
                {
                    Dispatch::Run(Command::Function(function))
                }
                (_, Some(ch))
                    if (registering || self.mode == InputMode::FullwidthAscii)
                        && (ch == ' ' || ch.is_ascii_graphic()) =>
                {
                    Dispatch::Run(Command::Input { ch, point: false })
                }
                (Some(Function::DirectMode), _) if self.mode == InputMode::FullwidthAscii => {
                    Dispatch::Run(Command::Function(Function::DirectMode))
                }
                // The mode is already selected, and the application must not get a repeated key.
                (Some(Function::DirectMode), None) => Dispatch::Ignore,
                (Some(Function::FullwidthAsciiMode), None) if self.mode == InputMode::FullwidthAscii => {
                    Dispatch::Ignore
                }
                _ if registering => Dispatch::Ignore,
                _ => Dispatch::PassThrough,
            };
        }

        if matches!(self.state, State::Purging(_)) {
            return Dispatch::Run(Command::Confirm(text == Some('Y')));
        }
        if let State::Selecting(selecting) = &self.state
            && let Some(page) = self.candidates(selecting).page
            && let Some(row) = text.and_then(|ch| self.config.candidate_list.row(ch))
        {
            return match page.start + row {
                index if index < page.end => Dispatch::Run(Command::Select(index)),
                _ => Dispatch::Ignore,
            };
        }
        if self.completion.is_some()
            && let Some(function) = functions.iter().copied().find(|&function| completes(function))
        {
            return Dispatch::Run(Command::Function(function));
        }
        if self.is_abbrev()
            && let (Key::Char(_), Some(ch)) = (key.key, text)
        {
            return Dispatch::Run(Command::Input { ch, point: false });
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
        if let Some(function) = functions.iter().copied().find(|&function| self.applies(function)) {
            return Dispatch::Run(match function {
                Function::StickyShift => Command::Sticky(text),
                _ => Command::Function(function),
            });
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
            | Function::HiraganaMode
            | Function::DirectMode
            | Function::FullwidthAsciiMode
            | Function::Commit => true,
            Function::Enter | Function::Cancel | Function::Backspace | Function::Paste => self.is_composing(),
            Function::NextCandidate => !matches!(self.state, State::Normal),
            Function::PreviousCandidate
            | Function::NextRow
            | Function::PreviousRow
            | Function::NextPage
            | Function::PreviousPage
            | Function::PurgeCandidate
            | Function::Suffix => matches!(self.state, State::Selecting(_)),
            Function::Prefix => {
                matches!(&self.state, State::Composing(composing) if composing.okuri.is_none() && !composing.abbrev)
            }
            Function::Abbrev | Function::StartReading => !matches!(self.state, State::Composing(_)),
            Function::Complete
            | Function::CursorBackward
            | Function::CursorForward
            | Function::CursorStart
            | Function::CursorEnd => matches!(&self.state, State::Composing(composing) if composing.okuri.is_none()),
            Function::NextCompletion | Function::PreviousCompletion => self.completion.is_some(),
            Function::StickyShift => match &self.state {
                State::Composing(composing) => {
                    !composing.abbrev
                        && composing.cursor == composing.reading.len()
                        && composing.okuri.as_ref().is_none_or(|okuri| {
                            okuri.point.is_none() && okuri.kana.is_empty() && self.pending.is_empty()
                        })
                }
                _ => true,
            },
        }
    }

    fn run(&mut self, function: Function, result: &mut ProcessResult) {
        if self.is_idle()
            && let Some(registration) = self.registrations.last_mut()
        {
            match function {
                Function::Enter => return self.end_registration(result),
                Function::Cancel => {
                    registration.text.clear();
                    return self.end_registration(result);
                }
                Function::Backspace => {
                    registration.text.pop();
                    return;
                }
                _ => {}
            }
        }
        match function {
            Function::Commit if matches!(self.mode, InputMode::Direct | InputMode::FullwidthAscii) => {
                self.mode = InputMode::Hiragana;
            }
            Function::Commit | Function::Enter => self.commit(self.mode, result),
            Function::ToggleKana | Function::ToggleHalfwidthKatakana => {
                let target = match (function, self.mode) {
                    (Function::ToggleHalfwidthKatakana, _) if self.is_abbrev() => InputMode::FullwidthAscii,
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
            Function::HiraganaMode => {
                if self.mode != InputMode::Hiragana {
                    self.commit(self.mode, result);
                    self.mode = InputMode::Hiragana;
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
            Function::Cancel => self.cancel(!self.config.behavior.delete_okuri_on_cancel),
            Function::Backspace => self.backspace(result),
            Function::NextCandidate => self.next_candidate(result),
            Function::PreviousCandidate => self.previous_candidate(),
            Function::NextRow => {
                self.step(true);
            }
            Function::PreviousRow => {
                self.step(false);
            }
            Function::NextPage => {
                self.turn_page(true);
            }
            Function::PreviousPage => {
                self.turn_page(false);
            }
            Function::PurgeCandidate => {
                if let State::Selecting(selecting) = mem::replace(&mut self.state, State::Normal) {
                    self.state = State::Purging(selecting);
                }
            }
            Function::Paste => {}
            Function::Complete | Function::NextCompletion => self.complete(true, result),
            Function::PreviousCompletion => self.complete(false, result),
            Function::CursorBackward | Function::CursorForward | Function::CursorStart | Function::CursorEnd => {
                self.move_cursor(function);
            }
            Function::Prefix => self.prefix(result),
            Function::Suffix => {
                self.commit(self.mode, result);
                self.state = State::Composing(Composing::new(">".to_owned(), false));
            }
            Function::Abbrev | Function::StartReading | Function::StickyShift => {
                self.commit(self.mode, result);
                self.state = State::Composing(Composing::new(String::new(), function == Function::Abbrev));
            }
        }
    }

    fn sticky(&mut self, text: Option<char>, result: &mut ProcessResult) {
        let State::Composing(composing) = &mut self.state else {
            return self.run(Function::StickyShift, result);
        };
        composing.insert(&self.config.romaji.flush(&mut self.pending));
        let again = composing.okuri.take().is_some();
        if !again && !composing.reading.is_empty() {
            composing.okuri = Some(OkuriInput {
                point: None,
                kana: String::new(),
            });
            return;
        }
        if composing.reading.is_empty() {
            self.state = State::Normal;
        }
        if let Some(ch) = text {
            self.input(ch, false, result);
        }
    }

    fn confirm(&mut self, yes: bool, result: &mut ProcessResult) {
        let State::Purging(selecting) = mem::replace(&mut self.state, State::Normal) else {
            return;
        };
        if !yes {
            self.state = State::Selecting(selecting);
            return;
        }
        let candidate = &selecting.candidates[selecting.index];
        if self.learning
            && let Err(error) = self.dictionary.forget(&selecting.source.key(), candidate)
        {
            result.error = Some(error);
        }
        self.state = State::Composing(selecting.source.unmarked());
    }

    fn input(&mut self, ch: char, point: bool, result: &mut ProcessResult) {
        match self.mode {
            InputMode::FullwidthAscii => return result.committed.push(to_fullwidth_ascii(ch)),
            InputMode::Direct => return result.committed.push(ch),
            InputMode::Hiragana | InputMode::Katakana | InputMode::HalfwidthKatakana => {}
        }
        if matches!(self.state, State::Selecting(_)) {
            self.commit(self.mode, result);
        }

        let kana = if self.is_abbrev() {
            ch.to_string()
        } else {
            self.config.romaji.feed(&mut self.pending, ch)
        };
        let complete = self.pending.is_empty();
        let typed = complete && !kana.is_empty();
        let ready = match &mut self.state {
            State::Normal if !point => {
                result.committed.push_str(&self.mode.kana(&kana));
                false
            }
            State::Normal => {
                let mut reading = String::new();
                if complete {
                    reading = kana;
                } else {
                    result.committed.push_str(&self.mode.kana(&kana));
                }
                self.state = State::Composing(Composing::new(reading, false));
                false
            }
            State::Composing(composing) => {
                match &mut composing.okuri {
                    Some(okuri) => {
                        okuri.point.get_or_insert(ch);
                        okuri.kana.push_str(&kana);
                    }
                    None if point && !composing.reading.is_empty() && composing.cursor == composing.reading.len() => {
                        let mut okuri = OkuriInput {
                            point: Some(ch),
                            kana: String::new(),
                        };
                        if complete {
                            okuri.kana = kana;
                        } else {
                            composing.insert(&kana);
                        }
                        composing.okuri = Some(okuri);
                    }
                    None => composing.insert(&kana),
                }
                if typed {
                    composing.start_automatically(&self.config.behavior.auto_start_conversion);
                }
                complete && !composing.following().is_empty()
            }
            State::Selecting(_) | State::Purging(_) => false,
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
                composing.insert(&flushed);
                result.committed.push_str(&kana.kana(&composing.unmarked().reading));
            }
            State::Selecting(selecting) | State::Purging(selecting) => {
                result.committed.push_str(&selecting.text(self.mode));
                self.learn(&selecting, result);
            }
        }
    }

    fn learn(&self, selecting: &Selecting, result: &mut ProcessResult) {
        let candidate = &selecting.candidates[selecting.index];
        if self.learning
            && let Err(error) = self.dictionary.learn(&selecting.source.key(), candidate)
        {
            result.error = Some(error);
        }
    }

    fn cancel(&mut self, keep_okuri: bool) {
        self.pending.clear();
        if let State::Selecting(mut selecting) = mem::replace(&mut self.state, State::Normal) {
            if !keep_okuri {
                selecting.source.okuri = None;
            }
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
        if self.config.behavior.backspace_in_selection == SelectionBackspace::Previous
            && matches!(self.state, State::Selecting(_))
        {
            return self.previous_candidate();
        }
        match mem::replace(&mut self.state, State::Normal) {
            State::Normal => {}
            State::Composing(mut composing) => {
                if let Some(okuri) = &mut composing.okuri {
                    okuri.kana.pop();
                    if okuri.kana.is_empty() {
                        composing.okuri = None;
                    }
                } else if composing.reading.is_empty() {
                    return;
                } else if let Some(ch) = composing.reading[..composing.cursor].chars().next_back() {
                    composing.cursor -= ch.len_utf8();
                    composing.reading.remove(composing.cursor);
                }
                self.state = State::Composing(composing);
            }
            State::Selecting(selecting) | State::Purging(selecting) => {
                let mut text = selecting.text(self.mode);
                text.pop();
                result.committed.push_str(&text);
                self.learn(&selecting, result);
            }
        }
    }

    fn on_page(&self) -> bool {
        matches!(&self.state, State::Selecting(selecting) if self.candidates(selecting).page.is_some())
    }

    fn next_candidate(&mut self, result: &mut ProcessResult) {
        if let State::Composing(composing) = &mut self.state {
            if composing.okuri.is_none() {
                composing.insert(&self.config.romaji.flush(&mut self.pending));
                if !composing.reading.is_empty() {
                    self.convert(result);
                }
            }
        } else {
            let moved = if self.on_page() {
                self.turn_page(true)
            } else {
                self.step(true)
            };
            if !moved && let State::Selecting(selecting) = mem::replace(&mut self.state, State::Normal) {
                self.register(Origin::Exhausted(selecting));
            }
        }
    }

    fn complete(&mut self, forward: bool, result: &mut ProcessResult) {
        let State::Composing(composing) = &mut self.state else {
            return;
        };
        let mut completion = match self.completion.take() {
            Some(completion) => completion,
            None => {
                composing.insert(&self.config.romaji.flush(&mut self.pending));
                if composing.reading.is_empty() {
                    return;
                }
                match self.dictionary.complete(&composing.reading) {
                    Ok(readings) if readings.is_empty() => return,
                    Ok(readings) => Completion {
                        readings: [mem::take(&mut composing.reading)]
                            .into_iter()
                            .chain(readings)
                            .collect(),
                        index: 0,
                    },
                    Err(error) => {
                        result.error = Some(error);
                        return;
                    }
                }
            }
        };
        let count = completion.readings.len();
        completion.index = if forward {
            (completion.index + 1) % count
        } else {
            (completion.index + count - 1) % count
        };
        composing.replace(completion.readings[completion.index].clone());
        self.completion = Some(completion);
    }

    fn prefix(&mut self, result: &mut ProcessResult) {
        let State::Composing(composing) = &mut self.state else {
            return;
        };
        composing.insert(&self.config.romaji.flush(&mut self.pending));
        let empty = composing.reading.is_empty();
        composing.replace(format!("{}>", composing.reading));
        if !empty {
            self.convert(result);
        }
    }

    fn move_cursor(&mut self, function: Function) {
        let State::Composing(composing) = &mut self.state else {
            return;
        };
        composing.insert(&self.config.romaji.flush(&mut self.pending));
        let (before, after) = composing.reading.split_at(composing.cursor);
        composing.cursor = match function {
            Function::CursorBackward => before.chars().next_back().map_or(0, |ch| before.len() - ch.len_utf8()),
            Function::CursorForward => after
                .chars()
                .next()
                .map_or(before.len(), |ch| before.len() + ch.len_utf8()),
            Function::CursorStart => 0,
            _ => composing.reading.len(),
        };
    }

    fn register(&mut self, origin: Origin) {
        self.pending.clear();
        self.state = State::Normal;
        self.registrations.push(Registration {
            origin,
            mode: self.mode,
            text: String::new(),
        });
    }

    fn end_registration(&mut self, result: &mut ProcessResult) {
        let Some(registration) = self.registrations.pop_if(|registration| {
            let word = registration.text.trim();
            word.is_empty() || word == registration.text
        }) else {
            return;
        };
        self.mode = registration.mode;
        if registration.text.trim().is_empty() {
            self.state = match registration.origin {
                Origin::Unknown(composing) => State::Composing(composing.unmarked()),
                Origin::Exhausted(selecting) => State::Selecting(selecting),
            };
            return;
        }
        let source = registration.origin.source();
        let key = source.key();
        let candidate = Candidate {
            source: Some(registration.text.clone()),
            ..Candidate::new(registration.text)
        };
        if self.learning
            && let Err(error) = self.dictionary.learn(&key, &candidate)
        {
            result.error = Some(error);
        }
        let generated = (numeric_key(key.stem).0 != key.stem)
            .then(|| self.dictionary.lookup(&key).ok())
            .flatten()
            .and_then(|candidates| {
                candidates
                    .into_iter()
                    .find(|generated| generated.source == candidate.source)
            });
        result.committed.push_str(&generated.unwrap_or(candidate).text);
        result.committed.push_str(&self.mode.kana(&source.following()));
    }

    fn previous_candidate(&mut self) {
        let moved = if self.on_page() {
            self.turn_page(false)
        } else {
            self.step(false)
        };
        if !moved {
            self.cancel(true);
        }
    }

    fn step(&mut self, forward: bool) -> bool {
        let State::Selecting(selecting) = &mut self.state else {
            return false;
        };
        let target = if forward {
            selecting.index.checked_add(1)
        } else {
            selecting.index.checked_sub(1)
        };
        selecting.move_to(target)
    }

    fn turn_page(&mut self, forward: bool) -> bool {
        let State::Selecting(selecting) = &mut self.state else {
            return false;
        };
        let list = &self.config.candidate_list;
        let page = list.page(selecting.index, selecting.candidates.len());
        let target = match (page, forward) {
            (Some(page), true) => Some(page.end),
            (None, true) => Some(list.inline),
            (Some(page), false) if page.start > list.inline => Some(page.start - list.size()),
            (Some(_), false) => list.inline.checked_sub(1),
            (None, false) => None,
        };
        selecting.move_to(target)
    }

    fn select(&mut self, index: usize, result: &mut ProcessResult) {
        if let State::Selecting(selecting) = &mut self.state {
            selecting.index = index;
        }
        self.commit(self.mode, result);
    }

    fn convert(&mut self, result: &mut ProcessResult) {
        let State::Composing(composing) = mem::replace(&mut self.state, State::Normal) else {
            return;
        };
        match self.dictionary.lookup(&composing.key()) {
            Ok(candidates) if candidates.is_empty() => self.register(Origin::Unknown(composing)),
            Ok(candidates) => {
                let unique = candidates.len() == 1 && self.config.behavior.commit_unique_candidate;
                self.state = State::Selecting(Selecting {
                    source: composing,
                    candidates,
                    index: 0,
                });
                if unique {
                    self.commit(self.mode, result);
                }
            }
            Err(error) => {
                result.error = Some(error);
                self.state = State::Composing(composing.unmarked());
            }
        }
    }
}
