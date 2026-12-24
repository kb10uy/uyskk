use std::{
    collections::HashSet,
    error::Error,
    io::{self, ErrorKind, Read, Write},
};

use uyskk_core::{
    Behavior, Candidate, CandidateList, Config, Function, InputMode, KeyEvent, Keymap, LookupKey, Okuri, RomajiTable,
    SelectionBackspace,
};

pub const VERSION: u32 = 9;

pub const MAX_FRAME: usize = 1 << 20;
const HELLO: u8 = 1;
const LOOKUP: u8 = 2;
const LEARN: u8 = 3;
const FORGET: u8 = 4;
const SETTINGS: u8 = 5;
const RELOAD: u8 = 6;
const COMPLETE: u8 = 7;
const UPDATE: u8 = 8;
const CANDIDATES: u8 = 2;
const ERROR: u8 = 3;
const DONE: u8 = 4;
const READINGS: u8 = 6;
const FIRST_WITH_KEYMAP: u32 = 4;
const FIRST_WITH_SOURCES: u32 = 7;
const FIRST_WITH_RULES: u32 = 8;
const MODES: [InputMode; 5] = [
    InputMode::Hiragana,
    InputMode::Katakana,
    InputMode::HalfwidthKatakana,
    InputMode::FullwidthAscii,
    InputMode::Direct,
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OkuriText {
    pub consonant: char,
    pub kana: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lookup {
    pub stem: String,
    pub okuri: Option<OkuriText>,
}

impl Lookup {
    pub fn key(&self) -> LookupKey<'_> {
        LookupKey {
            stem: &self.stem,
            okuri: self.okuri.as_ref().map(|okuri| Okuri {
                consonant: okuri.consonant,
                kana: &okuri.kana,
            }),
            numbers: &[],
        }
    }
}

impl From<&LookupKey<'_>> for Lookup {
    fn from(key: &LookupKey<'_>) -> Self {
        Self {
            stem: key.stem.to_owned(),
            okuri: key.okuri.map(|okuri| OkuriText {
                consonant: okuri.consonant,
                kana: okuri.kana.to_owned(),
            }),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RomajiRule {
    pub input: String,
    pub output: String,
    pub next: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrontendSettings {
    pub inline: u32,
    pub page_size: u32,
    pub labels: Vec<String>,
    pub chip_on_focus: bool,
    pub functions: Vec<(String, Vec<String>)>,
    pub conversion_points: Vec<(char, char)>,
    pub rules: Vec<RomajiRule>,
    pub behavior: Behavior,
    pub initial_mode: Option<InputMode>,
    pub candidate_font: String,
    pub candidate_font_size: u32,
    pub candidate_max_width: u32,
    pub candidate_annotations: bool,
    pub chip_on_mode_change: bool,
    pub chip_duration: u32,
}

impl FrontendSettings {
    pub fn new(config: &Config) -> Self {
        let functions = Function::ALL.into_iter().map(|function| {
            let mut keys: Vec<String> = config.keymap.keys(function).map(|key| key.to_string()).collect();
            keys.sort_unstable();
            (function.name().to_owned(), keys)
        });
        let mut conversion_points: Vec<(char, char)> = config.keymap.conversion_points().collect();
        conversion_points.sort_unstable();
        let rule = |(input, output, next): (&str, &str, &str)| RomajiRule {
            input: input.to_owned(),
            output: output.to_owned(),
            next: next.to_owned(),
        };
        let mut rules: Vec<RomajiRule> = config.romaji.rules().map(rule).collect();
        rules.sort_unstable_by(|left, right| left.input.cmp(&right.input));
        Self {
            inline: config.candidate_list.inline as u32,
            page_size: config.candidate_list.page_size as u32,
            labels: config.candidate_list.labels.clone(),
            chip_on_focus: true,
            functions: functions.collect(),
            conversion_points,
            rules,
            behavior: config.behavior.clone(),
            initial_mode: None,
            candidate_font: String::new(),
            candidate_font_size: 16,
            candidate_max_width: 320,
            candidate_annotations: true,
            chip_on_mode_change: true,
            chip_duration: 1200,
        }
    }

    pub fn config(&self) -> io::Result<Config> {
        let mut keymap = Keymap::empty();
        for (name, keys) in &self.functions {
            let function: Function = name.parse().map_err(invalid)?;
            for token in keys {
                keymap.bind(token.parse::<KeyEvent>().map_err(invalid)?, function);
            }
        }
        for (key, romaji) in &self.conversion_points {
            keymap.set_conversion_point(*key, *romaji);
        }

        let mut romaji = RomajiTable::empty();
        for rule in &self.rules {
            if rule.input.is_empty() {
                return Err(invalid("a romaji rule has an empty input"));
            }
            romaji.insert(&rule.input, &rule.output, &rule.next);
        }

        Ok(Config {
            romaji,
            keymap,
            candidate_list: CandidateList {
                inline: self.inline as usize,
                page_size: self.page_size as usize,
                labels: self.labels.clone(),
            },
            behavior: self.behavior.clone(),
        })
    }
}

impl Default for FrontendSettings {
    fn default() -> Self {
        Self::new(&Config::default())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    Hello {
        version: u32,
    },
    Lookup(Lookup),
    Learn {
        key: Lookup,
        text: String,
        source: Option<String>,
    },
    Forget {
        key: Lookup,
        text: String,
        source: Option<String>,
    },
    Settings,
    Reload,
    Update,
    Complete {
        prefix: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Response {
    Hello { version: u32 },
    Candidates(Vec<Candidate>),
    Error(String),
    Done,
    Settings(FrontendSettings),
    Readings(Vec<String>),
}

fn invalid(reason: impl Into<Box<dyn Error + Send + Sync>>) -> io::Error {
    io::Error::new(ErrorKind::InvalidData, reason)
}

fn put_u32(body: &mut Vec<u8>, value: u32) {
    body.extend(value.to_le_bytes());
}

fn put_text(body: &mut Vec<u8>, text: &str) {
    put_u32(body, text.len() as u32);
    body.extend(text.as_bytes());
}

fn put_list<T>(body: &mut Vec<u8>, items: &[T], put: impl Fn(&mut Vec<u8>, &T)) {
    put_u32(body, items.len() as u32);
    for item in items {
        put(body, item);
    }
}

fn put_optional<T>(body: &mut Vec<u8>, value: Option<T>, put: impl FnOnce(&mut Vec<u8>, T)) {
    body.push(value.is_some().into());
    if let Some(value) = value {
        put(body, value);
    }
}

struct Fields<'a>(&'a [u8]);

impl<'a> Fields<'a> {
    fn take(&mut self, length: usize) -> io::Result<&'a [u8]> {
        let (head, rest) = self
            .0
            .split_at_checked(length)
            .ok_or_else(|| invalid("truncated message"))?;
        self.0 = rest;
        Ok(head)
    }

    fn u8(&mut self) -> io::Result<u8> {
        Ok(self.take(1)?[0])
    }

    fn u32(&mut self) -> io::Result<u32> {
        let bytes = self.take(4)?;
        Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }

    fn text(&mut self) -> io::Result<String> {
        let length = self.u32()? as usize;
        let text = str::from_utf8(self.take(length)?).map_err(|_| invalid("text is not UTF-8"))?;
        Ok(text.to_owned())
    }

    fn char(&mut self) -> io::Result<char> {
        char::from_u32(self.u32()?).ok_or_else(|| invalid("invalid character"))
    }

    fn list<T>(&mut self, read: impl Fn(&mut Self) -> io::Result<T>) -> io::Result<Vec<T>> {
        (0..self.u32()?).map(|_| read(self)).collect()
    }

    fn flag(&mut self) -> io::Result<bool> {
        match self.u8()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(invalid("invalid flag")),
        }
    }

    fn optional<T>(&mut self, read: impl FnOnce(&mut Self) -> io::Result<T>) -> io::Result<Option<T>> {
        match self.flag()? {
            false => Ok(None),
            true => read(self).map(Some),
        }
    }

    fn lookup(&mut self) -> io::Result<Lookup> {
        Ok(Lookup {
            stem: self.text()?,
            okuri: self.optional(|fields| {
                Ok(OkuriText {
                    consonant: fields.char()?,
                    kana: fields.text()?,
                })
            })?,
        })
    }

    fn finish<T>(self, value: T) -> io::Result<T> {
        if self.0.is_empty() {
            Ok(value)
        } else {
            Err(invalid("trailing bytes"))
        }
    }
}

fn removed_rules(rules: &[RomajiRule]) -> Vec<String> {
    let kept: HashSet<&str> = rules.iter().map(|rule| rule.input.as_str()).collect();
    let defaults = RomajiTable::default();
    let mut removed: Vec<String> = defaults
        .rules()
        .filter(|(input, ..)| !kept.contains(input))
        .map(|(input, ..)| input.to_owned())
        .collect();
    removed.sort_unstable();
    removed
}

fn put_lookup(body: &mut Vec<u8>, lookup: &Lookup) {
    put_text(body, &lookup.stem);
    put_optional(body, lookup.okuri.as_ref(), |body, okuri| {
        put_u32(body, okuri.consonant.into());
        put_text(body, &okuri.kana);
    });
}

impl Request {
    pub fn encode(&self) -> Vec<u8> {
        let mut body = Vec::new();
        match self {
            Self::Hello { version } => {
                body.push(HELLO);
                put_u32(&mut body, *version);
            }
            Self::Lookup(lookup) => {
                body.push(LOOKUP);
                put_lookup(&mut body, lookup);
            }
            Self::Learn { key, text, source } => {
                body.push(LEARN);
                put_lookup(&mut body, key);
                put_text(&mut body, text);
                put_optional(&mut body, source.as_deref(), put_text);
            }
            Self::Forget { key, text, source } => {
                body.push(FORGET);
                put_lookup(&mut body, key);
                put_text(&mut body, text);
                put_optional(&mut body, source.as_deref(), put_text);
            }
            Self::Settings => body.push(SETTINGS),
            Self::Reload => body.push(RELOAD),
            Self::Update => body.push(UPDATE),
            Self::Complete { prefix } => {
                body.push(COMPLETE);
                put_text(&mut body, prefix);
            }
        }
        body
    }

    pub fn decode(body: &[u8]) -> io::Result<Self> {
        Self::decode_version(body, VERSION)
    }

    /// Decode a request from a client that speaks an earlier version.
    pub fn decode_version(body: &[u8], version: u32) -> io::Result<Self> {
        let mut fields = Fields(body);
        let source = |fields: &mut Fields<'_>| match version >= FIRST_WITH_SOURCES {
            true => fields.optional(Fields::text),
            false => Ok(None),
        };
        let request = match fields.u8()? {
            HELLO => Self::Hello { version: fields.u32()? },
            LOOKUP => Self::Lookup(fields.lookup()?),
            LEARN => Self::Learn {
                key: fields.lookup()?,
                text: fields.text()?,
                source: source(&mut fields)?,
            },
            FORGET => Self::Forget {
                key: fields.lookup()?,
                text: fields.text()?,
                source: source(&mut fields)?,
            },
            SETTINGS => Self::Settings,
            RELOAD => Self::Reload,
            UPDATE => Self::Update,
            COMPLETE => Self::Complete { prefix: fields.text()? },
            _ => return Err(invalid("unknown request")),
        };
        fields.finish(request)
    }
}

impl Response {
    pub fn encode(&self, version: u32) -> Vec<u8> {
        let mut body = Vec::new();
        match self {
            Self::Hello { version } => {
                body.push(HELLO);
                put_u32(&mut body, *version);
            }
            Self::Candidates(candidates) => {
                body.push(CANDIDATES);
                put_u32(&mut body, candidates.len() as u32);
                for candidate in candidates {
                    put_text(&mut body, &candidate.text);
                    put_optional(&mut body, candidate.annotation.as_deref(), put_text);
                    if version >= FIRST_WITH_SOURCES {
                        put_optional(&mut body, candidate.source.as_deref(), put_text);
                    }
                }
            }
            Self::Error(message) => {
                body.push(ERROR);
                put_text(&mut body, message);
            }
            Self::Done => body.push(DONE),
            Self::Readings(readings) => {
                body.push(READINGS);
                put_list(&mut body, readings, |body, reading| put_text(body, reading));
            }
            Self::Settings(settings) => {
                body.push(SETTINGS);
                put_u32(&mut body, settings.inline);
                put_u32(&mut body, settings.page_size);
                put_list(&mut body, &settings.labels, |body, labels| put_text(body, labels));
                body.push(settings.chip_on_focus.into());
                if version >= FIRST_WITH_KEYMAP {
                    put_list(&mut body, &settings.functions, |body, (name, keys)| {
                        put_text(body, name);
                        put_list(body, keys, |body, key| put_text(body, key));
                    });
                    put_list(&mut body, &settings.conversion_points, |body, (key, romaji)| {
                        put_u32(body, (*key).into());
                        put_u32(body, (*romaji).into());
                    });
                    if version < FIRST_WITH_RULES {
                        put_list(&mut body, &removed_rules(&settings.rules), |body, input| {
                            put_text(body, input);
                        });
                    }
                    put_list(&mut body, &settings.rules, |body, rule| {
                        put_text(body, &rule.input);
                        put_text(body, &rule.output);
                        put_text(body, &rule.next);
                    });
                }
                if version >= FIRST_WITH_RULES {
                    let behavior = &settings.behavior;
                    put_list(&mut body, &behavior.auto_start_conversion, |body, kana| {
                        put_text(body, kana)
                    });
                    body.push(behavior.commit_unique_candidate.into());
                    body.push((behavior.backspace_in_selection == SelectionBackspace::Previous).into());
                    body.push(behavior.delete_okuri_on_cancel.into());
                    put_optional(&mut body, settings.initial_mode, |body, mode| {
                        body.extend(MODES.iter().position(|other| *other == mode).map(|index| index as u8));
                    });
                    put_text(&mut body, &settings.candidate_font);
                    put_u32(&mut body, settings.candidate_font_size);
                    put_u32(&mut body, settings.candidate_max_width);
                    body.push(settings.candidate_annotations.into());
                    body.push(settings.chip_on_mode_change.into());
                    put_u32(&mut body, settings.chip_duration);
                }
            }
        }
        body
    }

    pub fn decode(body: &[u8]) -> io::Result<Self> {
        let mut fields = Fields(body);
        let response = match fields.u8()? {
            HELLO => Self::Hello { version: fields.u32()? },
            CANDIDATES => {
                let count = fields.u32()?;
                let mut candidates = Vec::new();
                for _ in 0..count {
                    candidates.push(Candidate {
                        text: fields.text()?,
                        annotation: fields.optional(Fields::text)?,
                        source: fields.optional(Fields::text)?,
                    });
                }
                Self::Candidates(candidates)
            }
            ERROR => Self::Error(fields.text()?),
            DONE => Self::Done,
            READINGS => Self::Readings(fields.list(Fields::text)?),
            SETTINGS => Self::Settings(FrontendSettings {
                inline: fields.u32()?,
                page_size: fields.u32()?,
                labels: fields.list(Fields::text)?,
                chip_on_focus: fields.flag()?,
                functions: fields.list(|fields| Ok((fields.text()?, fields.list(Fields::text)?)))?,
                conversion_points: fields.list(|fields| Ok((fields.char()?, fields.char()?)))?,
                rules: fields.list(|fields| {
                    Ok(RomajiRule {
                        input: fields.text()?,
                        output: fields.text()?,
                        next: fields.text()?,
                    })
                })?,
                behavior: Behavior {
                    auto_start_conversion: fields.list(Fields::text)?,
                    commit_unique_candidate: fields.flag()?,
                    backspace_in_selection: match fields.flag()? {
                        false => SelectionBackspace::Commit,
                        true => SelectionBackspace::Previous,
                    },
                    delete_okuri_on_cancel: fields.flag()?,
                },
                initial_mode: fields.optional(|fields| {
                    let mode = MODES.get(usize::from(fields.u8()?)).copied();
                    mode.ok_or_else(|| invalid("invalid input mode"))
                })?,
                candidate_font: fields.text()?,
                candidate_font_size: fields.u32()?,
                candidate_max_width: fields.u32()?,
                candidate_annotations: fields.flag()?,
                chip_on_mode_change: fields.flag()?,
                chip_duration: fields.u32()?,
            }),
            _ => return Err(invalid("unknown response")),
        };
        fields.finish(response)
    }
}

pub fn write_frame(writer: &mut impl Write, body: &[u8]) -> io::Result<()> {
    if body.len() > MAX_FRAME {
        return Err(io::Error::new(ErrorKind::InvalidInput, "message is too long"));
    }
    let mut frame = Vec::with_capacity(4 + body.len());
    put_u32(&mut frame, body.len() as u32);
    frame.extend(body);
    writer.write_all(&frame)
}

pub fn read_frame(reader: &mut impl Read) -> io::Result<Vec<u8>> {
    let mut length = [0; 4];
    reader.read_exact(&mut length)?;
    let length = u32::from_le_bytes(length) as usize;
    if length > MAX_FRAME {
        return Err(invalid("frame is too long"));
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body)?;
    Ok(body)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use uyskk_core::{Engine, MemoryDictionary, parse_key_sequence};

    use super::*;

    fn lookup(stem: &str, okuri: Option<(char, &str)>) -> Request {
        Request::Lookup(Lookup {
            stem: stem.to_owned(),
            okuri: okuri.map(|(consonant, kana)| OkuriText {
                consonant,
                kana: kana.to_owned(),
            }),
        })
    }

    fn plain() -> FrontendSettings {
        FrontendSettings {
            labels: Vec::new(),
            chip_on_focus: false,
            ..FrontendSettings::default()
        }
    }

    fn switched() -> Behavior {
        Behavior {
            auto_start_conversion: vec!["を".to_owned(), "、".to_owned()],
            commit_unique_candidate: true,
            backspace_in_selection: SelectionBackspace::Previous,
            delete_okuri_on_cancel: true,
        }
    }

    fn customized() -> FrontendSettings {
        let key = |token: &str| token.parse::<KeyEvent>().unwrap();
        let mut config = Config {
            candidate_list: CandidateList {
                inline: 0,
                page_size: 9,
                labels: vec!["あいう".to_owned(), String::new()],
            },
            behavior: switched(),
            ..Config::default()
        };
        let bindings: [(Function, &[&str]); 4] = [
            (Function::NextCandidate, &["SPC", "TAB"]),
            (Function::PurgeCandidate, &[]),
            (Function::DirectMode, &["C-l"]),
            (Function::Cancel, &["x"]),
        ];
        for (function, keys) in bindings {
            config.keymap.unbind(function);
            for token in keys {
                config.keymap.bind(key(token), function);
            }
        }
        config.keymap.set_conversion_point('+', ';');
        config.romaji.remove("zl");
        for (input, output, next) in [(";", "っ", ""), ("ng", "ん", "g"), ("la", "ぁ", "")] {
            config.romaji.insert(input, output, next);
        }
        FrontendSettings {
            initial_mode: Some(InputMode::HalfwidthKatakana),
            candidate_font: "游明朝".to_owned(),
            candidate_font_size: 20,
            candidate_max_width: 480,
            candidate_annotations: false,
            chip_on_mode_change: false,
            chip_duration: 800,
            ..FrontendSettings::new(&config)
        }
    }

    #[test]
    fn requests_round_trip() {
        let requests = [
            Request::Hello { version: VERSION },
            lookup("かんじ", None),
            lookup("おく", Some(('r', "り"))),
            lookup("", Some(('っ', ""))),
            Request::Learn {
                key: Lookup {
                    stem: "おく".to_owned(),
                    okuri: Some(OkuriText {
                        consonant: 'r',
                        kana: "り".to_owned(),
                    }),
                },
                text: "送".to_owned(),
                source: None,
            },
            Request::Forget {
                key: Lookup {
                    stem: "#かい".to_owned(),
                    okuri: None,
                },
                text: "３回".to_owned(),
                source: Some("#1回".to_owned()),
            },
            Request::Settings,
            Request::Reload,
            Request::Update,
            Request::Complete {
                prefix: "かん".to_owned(),
            },
        ];
        for request in requests {
            assert_eq!(Request::decode(&request.encode()).unwrap(), request);
        }
    }

    #[test]
    fn responses_round_trip() {
        let annotated = Candidate {
            annotation: Some("橋を架ける".to_owned()),
            ..Candidate::new("架\t/;\n")
        };
        let generated = Candidate {
            source: Some("#3".to_owned()),
            ..Candidate::new("三")
        };
        let responses = [
            Response::Hello { version: 9 },
            Response::Candidates(Vec::new()),
            Response::Candidates(vec![Candidate::new("漢字"), annotated, Candidate::new(""), generated]),
            Response::Error("辞書を読めません".to_owned()),
            Response::Done,
            Response::Settings(customized()),
            Response::Settings(plain()),
            Response::Readings(Vec::new()),
            Response::Readings(vec!["かんじ".to_owned(), "かんたん".to_owned()]),
        ];
        for response in responses {
            assert_eq!(Response::decode(&response.encode(VERSION)).unwrap(), response);
        }
    }

    #[test]
    fn an_earlier_version_learns_and_gets_candidates_without_sources() {
        let key = Lookup {
            stem: "かんじ".to_owned(),
            okuri: None,
        };
        let mut body = vec![LEARN];
        put_lookup(&mut body, &key);
        put_text(&mut body, "漢字");
        let learn = Request::Learn {
            key,
            text: "漢字".to_owned(),
            source: None,
        };
        assert_eq!(Request::decode_version(&body, 6).unwrap(), learn);
        assert!(Request::decode(&body).is_err());
        let generated = Candidate {
            source: Some("#3".to_owned()),
            ..Candidate::new("三")
        };
        let earlier = Response::Candidates(vec![generated]).encode(6);
        assert_eq!(earlier, Response::Candidates(vec![Candidate::new("三")]).encode(6));
        assert_eq!(
            earlier.len() + 1,
            Response::Candidates(vec![Candidate::new("三")]).encode(VERSION).len()
        );
    }

    #[test]
    fn an_earlier_version_gets_the_settings_it_knows() {
        let mut head = vec![SETTINGS];
        put_u32(&mut head, 0);
        put_u32(&mut head, 9);
        put_list(&mut head, &["あいう", ""], |body, labels| put_text(body, labels));
        head.push(1);
        assert_eq!(Response::Settings(customized()).encode(3), head);

        let earlier = Response::Settings(customized()).encode(7);
        let mut fields = Fields(earlier.strip_prefix(head.as_slice()).unwrap());
        let functions = fields
            .list(|fields| Ok((fields.text()?, fields.list(Fields::text)?)))
            .unwrap();
        assert_eq!(functions, customized().functions);
        let points = fields.list(|fields| Ok((fields.char()?, fields.char()?))).unwrap();
        assert_eq!(points, customized().conversion_points);
        assert_eq!(fields.list(Fields::text).unwrap(), ["zl"]);
        let rules = fields
            .list(|fields| Ok((fields.text()?, fields.text()?, fields.text()?)))
            .unwrap();
        assert_eq!(rules.len(), customized().rules.len());
        assert!(rules.contains(&("ng".to_owned(), "ん".to_owned(), "g".to_owned())));
        fields.finish(()).unwrap();

        let bare = FrontendSettings {
            rules: Vec::new(),
            ..plain()
        };
        let removed = removed_rules(&bare.rules);
        assert_eq!(removed.len(), RomajiTable::default().rules().count());
        assert!(removed.is_sorted());
    }

    #[test]
    fn settings_describe_the_whole_configuration_they_come_from() {
        let key = |token: &str| token.parse::<KeyEvent>().unwrap();
        let settings = FrontendSettings::default();
        assert_eq!(settings.functions.len(), Function::ALL.len());
        let keys = |name: &str| {
            settings
                .functions
                .iter()
                .find(|(function, _)| function == name)
                .unwrap()
        };
        assert_eq!(keys("cancel").1, ["C-g", "ESC"]);
        assert_eq!(keys("hiragana_mode").1, [""; 0]);
        assert!(settings.conversion_points.is_sorted());
        assert!(settings.rules.is_sorted_by(|left, right| left.input < right.input));

        let config = settings.config().unwrap();
        assert_eq!(FrontendSettings::new(&config), settings);
        assert_eq!(config.candidate_list, CandidateList::default());
        assert_eq!(config.behavior, Behavior::default());
        assert_eq!(
            config.keymap.functions(&key("Left")),
            [Function::PreviousPage, Function::CursorBackward]
        );
        assert_eq!(
            FrontendSettings::new(&customized().config().unwrap()).rules,
            customized().rules
        );

        let bare = FrontendSettings {
            functions: Vec::new(),
            conversion_points: Vec::new(),
            rules: Vec::new(),
            ..plain()
        };
        let config = bare.config().unwrap();
        assert_eq!(config.keymap.functions(&key("C-j")), []);
        assert_eq!(config.keymap.conversion_point('K'), None);
        assert!(!config.romaji.continues("", 'k'));
    }

    #[test]
    fn settings_become_the_configuration_of_an_engine() {
        let key = |token: &str| token.parse::<KeyEvent>().unwrap();
        let config = plain().config().unwrap();
        let list = CandidateList {
            labels: Vec::new(),
            ..CandidateList::default()
        };
        assert_eq!(config.candidate_list, list);
        assert_eq!(config.keymap.functions(&key("x")), [Function::PreviousCandidate]);
        assert_eq!(config.keymap.conversion_point('+'), None);
        assert!(config.romaji.continues("z", 'l'));

        let config = customized().config().unwrap();
        assert_eq!(config.candidate_list.inline, 0);
        assert_eq!(config.candidate_list.page_size, 9);
        assert_eq!(config.candidate_list.labels, ["あいう", ""]);
        assert_eq!(config.behavior, switched());
        let bound = [
            ("SPC", Some(Function::NextCandidate)),
            ("TAB", Some(Function::NextCandidate)),
            ("X", None),
            ("l", None),
            ("C-l", Some(Function::DirectMode)),
            ("x", Some(Function::Cancel)),
            ("C-g", None),
            ("ESC", None),
            ("q", Some(Function::ToggleKana)),
        ];
        for (token, function) in bound {
            assert_eq!(
                config.keymap.functions(&key(token)).first().copied(),
                function,
                "{token}"
            );
        }
        assert_eq!(config.keymap.conversion_point('+'), Some(';'));
        assert_eq!(config.keymap.conversion_point('K'), Some('k'));
        assert!(!config.romaji.continues("z", 'l'));
        let mut pending = String::new();
        let kana: String = "la;ngo"
            .chars()
            .map(|ch| config.romaji.feed(&mut pending, ch))
            .collect();
        assert_eq!((kana.as_str(), pending.as_str()), ("ぁっんご", ""));
    }

    #[test]
    fn an_engine_follows_the_settings() {
        let mut dictionary = MemoryDictionary::new();
        dictionary.insert("かんじ", &["漢字", "感じ"]);
        let settings = FrontendSettings {
            inline: 4,
            behavior: Behavior::default(),
            ..customized()
        };
        let mut engine = Engine::new(Arc::new(settings.config().unwrap()), Arc::new(dictionary));
        let steps = [
            ("l a", "ぁ", ""),
            ("+", "", "▽っ"),
            ("x", "", ""),
            ("K a n j i TAB", "", "▼漢字"),
            ("X", "漢字X", ""),
            ("K a n j i SPC TAB x", "", "▽かんじ"),
            ("C-l", "かんじ", ""),
        ];
        for (keys, committed, preedit) in steps {
            let keys = parse_key_sequence(keys).unwrap();
            let typed: String = keys.iter().map(|key| engine.process_key(key).committed).collect();
            assert_eq!(
                (typed.as_str(), engine.snapshot().preedit.to_string().as_str()),
                (committed, preedit)
            );
        }
        assert_eq!(engine.snapshot().mode, InputMode::Direct);
    }

    #[test]
    fn settings_that_an_engine_cannot_follow_are_rejected() {
        let functions = |name: &str, key: &str| FrontendSettings {
            functions: vec![(name.to_owned(), vec![key.to_owned()])],
            ..plain()
        };
        let rejected = [
            (functions("jump", "a"), "unknown function: jump"),
            (functions("commit", "Ctrl-k"), "invalid key: Ctrl-k"),
            (
                FrontendSettings {
                    rules: vec![RomajiRule {
                        input: String::new(),
                        output: "ん".to_owned(),
                        next: String::new(),
                    }],
                    ..plain()
                },
                "a romaji rule has an empty input",
            ),
        ];
        for (settings, reason) in rejected {
            let error = settings.config().unwrap_err();
            assert_eq!(
                (error.kind(), error.to_string().as_str()),
                (ErrorKind::InvalidData, reason)
            );
        }
    }

    #[test]
    fn lookups_convert_to_and_from_keys() {
        let key = LookupKey {
            stem: "おく",
            okuri: Some(Okuri {
                consonant: 'r',
                kana: "り",
            }),
            numbers: &[],
        };
        let lookup = Lookup::from(&key);
        assert_eq!(lookup.key(), key);
        assert_eq!(lookup.okuri.unwrap().kana, "り");
    }

    #[test]
    fn malformed_messages_are_rejected() {
        let valid = lookup("おく", Some(('r', "り"))).encode();
        for length in 0..valid.len() {
            assert!(Request::decode(&valid[..length]).is_err(), "{length} bytes");
        }
        let mut trailing = valid.clone();
        trailing.push(0);
        assert!(Request::decode(&trailing).is_err());
        assert!(Request::decode(&[9]).is_err());
        assert!(Response::decode(&[9]).is_err());
        assert!(Request::decode(&[LOOKUP, 1, 0, 0, 0, 0xff, 0]).is_err());
        assert!(Request::decode(&[LOOKUP, 0, 0, 0, 0, 2]).is_err());
        assert!(Response::decode(&[CANDIDATES, 0xff, 0xff, 0xff, 0xff]).is_err());
    }

    #[test]
    fn frames_carry_bodies_back_to_back() {
        let mut stream = Vec::new();
        write_frame(&mut stream, b"first").unwrap();
        write_frame(&mut stream, b"").unwrap();
        write_frame(&mut stream, b"third").unwrap();
        let mut reader = stream.as_slice();
        assert_eq!(read_frame(&mut reader).unwrap(), b"first");
        assert_eq!(read_frame(&mut reader).unwrap(), b"");
        assert_eq!(read_frame(&mut reader).unwrap(), b"third");
        assert_eq!(read_frame(&mut reader).unwrap_err().kind(), ErrorKind::UnexpectedEof);
    }

    #[test]
    fn oversized_and_truncated_frames_are_rejected() {
        assert!(write_frame(&mut Vec::new(), &vec![0; MAX_FRAME + 1]).is_err());
        let length = (MAX_FRAME as u32 + 1).to_le_bytes();
        assert_eq!(
            read_frame(&mut length.as_slice()).unwrap_err().kind(),
            ErrorKind::InvalidData
        );
        let truncated = [3, 0, 0, 0, 1, 2];
        assert_eq!(
            read_frame(&mut truncated.as_slice()).unwrap_err().kind(),
            ErrorKind::UnexpectedEof
        );
    }
}
