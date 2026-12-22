use std::io::{self, ErrorKind, Read, Write};

use uyskk_core::{Candidate, LookupKey, Okuri};

pub const VERSION: u32 = 3;

const MAX_FRAME: usize = 1 << 20;
const HELLO: u8 = 1;
const LOOKUP: u8 = 2;
const LEARN: u8 = 3;
const FORGET: u8 = 4;
const SETTINGS: u8 = 5;
const CANDIDATES: u8 = 2;
const ERROR: u8 = 3;
const DONE: u8 = 4;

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
pub struct FrontendSettings {
    pub inline: u32,
    pub page_size: u32,
    pub labels: Vec<String>,
    pub chip_on_focus: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    Hello { version: u32 },
    Lookup(Lookup),
    Learn { key: Lookup, text: String },
    Forget { key: Lookup, text: String },
    Settings,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Response {
    Hello { version: u32 },
    Candidates(Vec<Candidate>),
    Error(String),
    Done,
    Settings(FrontendSettings),
}

fn invalid(reason: &str) -> io::Error {
    io::Error::new(ErrorKind::InvalidData, reason)
}

fn put_u32(body: &mut Vec<u8>, value: u32) {
    body.extend(value.to_le_bytes());
}

fn put_text(body: &mut Vec<u8>, text: &str) {
    put_u32(body, text.len() as u32);
    body.extend(text.as_bytes());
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
                    consonant: char::from_u32(fields.u32()?).ok_or_else(|| invalid("invalid consonant"))?,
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
            Self::Learn { key, text } => {
                body.push(LEARN);
                put_lookup(&mut body, key);
                put_text(&mut body, text);
            }
            Self::Forget { key, text } => {
                body.push(FORGET);
                put_lookup(&mut body, key);
                put_text(&mut body, text);
            }
            Self::Settings => body.push(SETTINGS),
        }
        body
    }

    pub fn decode(body: &[u8]) -> io::Result<Self> {
        let mut fields = Fields(body);
        let request = match fields.u8()? {
            HELLO => Self::Hello { version: fields.u32()? },
            LOOKUP => Self::Lookup(fields.lookup()?),
            LEARN => Self::Learn {
                key: fields.lookup()?,
                text: fields.text()?,
            },
            FORGET => Self::Forget {
                key: fields.lookup()?,
                text: fields.text()?,
            },
            SETTINGS => Self::Settings,
            _ => return Err(invalid("unknown request")),
        };
        fields.finish(request)
    }
}

impl Response {
    pub fn encode(&self) -> Vec<u8> {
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
                }
            }
            Self::Error(message) => {
                body.push(ERROR);
                put_text(&mut body, message);
            }
            Self::Done => body.push(DONE),
            Self::Settings(settings) => {
                body.push(SETTINGS);
                put_u32(&mut body, settings.inline);
                put_u32(&mut body, settings.page_size);
                put_u32(&mut body, settings.labels.len() as u32);
                for labels in &settings.labels {
                    put_text(&mut body, labels);
                }
                body.push(settings.chip_on_focus.into());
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
                    });
                }
                Self::Candidates(candidates)
            }
            ERROR => Self::Error(fields.text()?),
            DONE => Self::Done,
            SETTINGS => Self::Settings(FrontendSettings {
                inline: fields.u32()?,
                page_size: fields.u32()?,
                labels: (0..fields.u32()?).map(|_| fields.text()).collect::<io::Result<_>>()?,
                chip_on_focus: fields.flag()?,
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
            },
            Request::Forget {
                key: Lookup {
                    stem: "かんじ".to_owned(),
                    okuri: None,
                },
                text: "感じ".to_owned(),
            },
            Request::Settings,
        ];
        for request in requests {
            assert_eq!(Request::decode(&request.encode()).unwrap(), request);
        }
    }

    #[test]
    fn responses_round_trip() {
        let annotated = Candidate {
            text: "架\t/;\n".to_owned(),
            annotation: Some("橋を架ける".to_owned()),
        };
        let responses = [
            Response::Hello { version: 7 },
            Response::Candidates(Vec::new()),
            Response::Candidates(vec![Candidate::new("漢字"), annotated, Candidate::new("")]),
            Response::Error("辞書を読めません".to_owned()),
            Response::Done,
            Response::Settings(FrontendSettings {
                inline: 0,
                page_size: 9,
                labels: vec!["あいう".to_owned(), String::new()],
                chip_on_focus: true,
            }),
            Response::Settings(FrontendSettings {
                inline: 4,
                page_size: 7,
                labels: Vec::new(),
                chip_on_focus: false,
            }),
        ];
        for response in responses {
            assert_eq!(Response::decode(&response.encode()).unwrap(), response);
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
