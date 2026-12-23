use std::{
    collections::HashMap,
    error::Error,
    io::{self, ErrorKind, Read, Write},
};

use uyskk_core::{Candidate, CandidateList, Config, Function, KeyEvent, Keymap, LookupKey, Okuri, RomajiTable};

pub const VERSION: u32 = 7;

pub const MAX_FRAME: usize = 1 << 20;
const HELLO: u8 = 1;
const LOOKUP: u8 = 2;
const LEARN: u8 = 3;
const FORGET: u8 = 4;
const SETTINGS: u8 = 5;
const RELOAD: u8 = 6;
const COMPLETE: u8 = 7;
const CANDIDATES: u8 = 2;
const ERROR: u8 = 3;
const DONE: u8 = 4;
const READINGS: u8 = 6;
const FIRST_WITH_KEYMAP: u32 = 4;
const FIRST_WITH_SOURCES: u32 = 7;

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
    pub removed_rules: Vec<String>,
    pub rules: Vec<RomajiRule>,
}

impl FrontendSettings {
    pub fn config(&self) -> io::Result<Config> {
        let mut keymap = Keymap::default();
        let mut bindings = Vec::new();
        for (name, keys) in &self.functions {
            let function: Function = name.parse().map_err(invalid)?;
            keymap.unbind(function);
            for token in keys {
                bindings.push((token, token.parse::<KeyEvent>().map_err(invalid)?, function));
            }
        }
        let mut bound: HashMap<KeyEvent, Vec<Function>> = HashMap::new();
        for (token, key, function) in bindings {
            let functions = bound.entry(key).or_default();
            if functions
                .iter()
                .any(|&other| other != function && other.overlaps(function))
            {
                return Err(invalid(format!(
                    "{token} is bound to more than one function in the same state"
                )));
            }
            functions.push(function);
            keymap.bind(key, function);
        }
        for (key, romaji) in &self.conversion_points {
            keymap.set_conversion_point(*key, *romaji);
        }

        let mut romaji = RomajiTable::default();
        for input in &self.removed_rules {
            romaji.remove(input);
        }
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
        })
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
                    put_list(&mut body, &settings.removed_rules, |body, input| put_text(body, input));
                    put_list(&mut body, &settings.rules, |body, rule| {
                        put_text(body, &rule.input);
                        put_text(body, &rule.output);
                        put_text(body, &rule.next);
                    });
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
                removed_rules: fields.list(Fields::text)?,
                rules: fields.list(|fields| {
                    Ok(RomajiRule {
                        input: fields.text()?,
                        output: fields.text()?,
                        next: fields.text()?,
                    })
                })?,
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

    use uyskk_core::{Engine, InputMode, MemoryDictionary, parse_key_sequence};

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
            inline: 4,
            page_size: 7,
            labels: Vec::new(),
            chip_on_focus: false,
            functions: Vec::new(),
            conversion_points: Vec::new(),
            removed_rules: Vec::new(),
            rules: Vec::new(),
        }
    }

    fn customized() -> FrontendSettings {
        let rule = |input: &str, output: &str, next: &str| RomajiRule {
            input: input.to_owned(),
            output: output.to_owned(),
            next: next.to_owned(),
        };
        FrontendSettings {
            inline: 0,
            page_size: 9,
            labels: vec!["あいう".to_owned(), String::new()],
            chip_on_focus: true,
            functions: vec![
                ("next_candidate".to_owned(), vec!["SPC".to_owned(), "TAB".to_owned()]),
                ("purge_candidate".to_owned(), Vec::new()),
                ("direct_mode".to_owned(), vec!["C-l".to_owned()]),
                ("cancel".to_owned(), vec!["x".to_owned()]),
            ],
            conversion_points: vec![('+', ';')],
            removed_rules: vec!["zl".to_owned()],
            rules: vec![rule(";", "っ", ""), rule("ng", "ん", "g"), rule("la", "ぁ", "")],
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
            Response::Hello { version: 7 },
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
        let earlier = Response::Settings(customized()).encode(3);
        let mut current = Response::Settings(FrontendSettings {
            inline: 0,
            page_size: 9,
            labels: vec!["あいう".to_owned(), String::new()],
            chip_on_focus: true,
            ..plain()
        })
        .encode(VERSION);
        current.truncate(current.len() - 16);
        assert_eq!(earlier, current);
        assert_eq!(*earlier.last().unwrap(), 1);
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
    fn functions_of_different_states_share_a_key() {
        let settings = FrontendSettings {
            functions: vec![
                ("complete".to_owned(), vec!["TAB".to_owned()]),
                ("cursor_forward".to_owned(), vec!["TAB".to_owned()]),
            ],
            ..plain()
        };
        assert!(settings.config().is_err());
        let settings = FrontendSettings {
            functions: vec![
                ("next_page".to_owned(), vec!["TAB".to_owned()]),
                ("complete".to_owned(), vec!["TAB".to_owned()]),
            ],
            ..plain()
        };
        let config = settings.config().unwrap();
        let tab = "TAB".parse::<KeyEvent>().unwrap();
        assert_eq!(config.keymap.functions(&tab), [Function::NextPage, Function::Complete]);
    }

    #[test]
    fn settings_that_an_engine_cannot_follow_are_rejected() {
        let functions = |functions: &[(&str, &[&str])]| FrontendSettings {
            functions: functions
                .iter()
                .map(|(name, keys)| (name.to_string(), keys.iter().map(|key| key.to_string()).collect()))
                .collect(),
            ..plain()
        };
        let rejected = [
            (functions(&[("jump", &["a"])]), "unknown function: jump"),
            (functions(&[("commit", &["C-j", "Ctrl-k"])]), "invalid key: Ctrl-k"),
            (
                functions(&[("commit", &["C-j"]), ("enter", &["RET", "C-j"])]),
                "C-j is bound to more than one function in the same state",
            ),
            (
                functions(&[("complete", &["Left"]), ("cursor_backward", &["Left"])]),
                "Left is bound to more than one function in the same state",
            ),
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
        assert!(functions(&[("commit", &["C-j", "C-j"])]).config().is_ok());
    }

    #[test]
    fn lookups_convert_to_and_from_keys() {
        let key = LookupKey {
            stem: "おく",
            okuri: Some(Okuri {
                consonant: 'r',
                kana: "り",
            }),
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
