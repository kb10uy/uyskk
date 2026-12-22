mod decode;
mod jisx0213;
mod parse;

use std::{collections::HashMap, fs, io, path::Path};

use parse::Entry;
use uyskk_core::{Candidate, Dictionary, DictionaryError, LookupKey};

#[derive(Default)]
pub struct SkkDictionary {
    entries: HashMap<String, Entry>,
}

impl SkkDictionary {
    /// Load a dictionary, reporting malformed lines by one-based line number.
    pub fn load(path: impl AsRef<Path>, encoding: Option<&str>, warn: impl FnMut(usize, &str)) -> io::Result<Self> {
        let bytes = fs::read(path)?;
        Ok(Self::parse(&decode::decode(&bytes, encoding)?, warn))
    }

    pub fn parse(text: &str, mut warn: impl FnMut(usize, &str)) -> Self {
        let mut dictionary = Self::default();
        for (index, line) in text.lines().enumerate() {
            let line = line.trim_end();
            if line.is_empty() || line.starts_with(";;") {
                continue;
            }
            match parse::entry(line) {
                Ok((key, entry)) => {
                    let dest = dictionary.entries.entry(key.replace("う゛", "ゔ")).or_default();
                    dest.candidates.extend(entry.candidates);
                    dest.blocks.extend(entry.blocks);
                }
                Err(reason) => warn(index + 1, reason),
            }
        }
        dictionary
    }
}

impl Dictionary for SkkDictionary {
    fn lookup(&self, key: &LookupKey<'_>) -> Result<Vec<Candidate>, DictionaryError> {
        let mut name = key.stem.to_owned();
        name.extend(key.okuri.map(|okuri| okuri.consonant));
        let Some(entry) = self.entries.get(&name) else {
            return Ok(Vec::new());
        };
        let preferred = entry
            .blocks
            .iter()
            .filter(|(kana, _)| key.okuri.is_some_and(|okuri| okuri.kana == kana))
            .flat_map(|(_, candidates)| candidates);
        Ok(merge(preferred.chain(&entry.candidates).cloned()))
    }
}

fn merge(candidates: impl IntoIterator<Item = Candidate>) -> Vec<Candidate> {
    let mut merged: Vec<Candidate> = Vec::new();
    for candidate in candidates {
        match merged.iter_mut().find(|existing| existing.text == candidate.text) {
            Some(existing) if existing.annotation.is_none() => existing.annotation = candidate.annotation,
            Some(_) => {}
            None => merged.push(candidate),
        }
    }
    merged
}

/// Dictionaries in configuration order, with the highest priority last.
#[derive(Default)]
pub struct DictionaryStack {
    dictionaries: Vec<Box<dyn Dictionary + Send + Sync>>,
}

impl DictionaryStack {
    pub fn push(&mut self, dictionary: impl Dictionary + Send + Sync + 'static) {
        self.dictionaries.push(Box::new(dictionary));
    }
}

impl Dictionary for DictionaryStack {
    fn lookup(&self, key: &LookupKey<'_>) -> Result<Vec<Candidate>, DictionaryError> {
        let mut candidates = Vec::new();
        for dictionary in self.dictionaries.iter().rev() {
            candidates.extend(dictionary.lookup(key)?);
        }
        Ok(merge(candidates))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use uyskk_core::Okuri;

    #[test]
    fn later_dictionaries_take_priority_including_annotations() {
        let mut stack = DictionaryStack::default();
        for text in ["かんじ /漢字;old/幹事/感じ/", "かんじ /監事/漢字;new/", "かんじ /感じ/"] {
            stack.push(SkkDictionary::parse(text, |_, e| panic!("{e}")));
        }
        let candidates = stack
            .lookup(&LookupKey {
                stem: "かんじ",
                okuri: None,
            })
            .unwrap();
        let texts: Vec<_> = candidates.iter().map(|c| c.text.as_str()).collect();
        assert_eq!(texts, ["感じ", "監事", "漢字", "幹事"]);
        assert_eq!(candidates[2].annotation.as_deref(), Some("new"));
    }

    #[test]
    fn fills_missing_annotations_from_later_occurrences() {
        let mut stack = DictionaryStack::default();
        for text in ["おおk /多;many/", "おおk /大;big/多/[く/大/]/"] {
            stack.push(SkkDictionary::parse(text, |_, e| panic!("{e}")));
        }
        let key = LookupKey {
            stem: "おお",
            okuri: Some(Okuri {
                consonant: 'k',
                kana: "く",
            }),
        };
        let candidates = stack.lookup(&key).unwrap();
        let annotated: Vec<_> = candidates
            .iter()
            .map(|c| (c.text.as_str(), c.annotation.as_deref()))
            .collect();
        assert_eq!(annotated, [("大", Some("big")), ("多", Some("many"))]);
    }

    #[test]
    fn merges_normalized_keys_and_skips_broken_lines() {
        let mut warnings = Vec::new();
        let dictionary = SkkDictionary::parse(
            ";; comment\r\n\r\nう゛ /ヴ;first/\r\nbad\nゔ /ヴ;second/う゛/\nゔ /partial/[く/多/",
            |line, _| warnings.push(line),
        );
        assert_eq!(warnings, [4, 6]);
        let candidates = dictionary
            .lookup(&LookupKey {
                stem: "ゔ",
                okuri: None,
            })
            .unwrap();
        assert_eq!(candidates.len(), 2);
        assert_eq!(candidates[0].annotation.as_deref(), Some("first"));
        assert_eq!(candidates[1].text, "う゛");
    }

    #[test]
    fn prefers_matching_okurigana_without_hiding_other_candidates() {
        let dictionary = SkkDictionary::parse("おおk /大/多/[く/多/]/[き/大/]/", |_, e| panic!("{e}"));
        for (kana, expected) in [("く", ["多", "大"]), ("き", ["大", "多"]), ("け", ["大", "多"])] {
            let key = LookupKey {
                stem: "おお",
                okuri: Some(Okuri { consonant: 'k', kana }),
            };
            assert_eq!(dictionary.lookup(&key).unwrap(), expected.map(Candidate::new));
        }
    }
}
