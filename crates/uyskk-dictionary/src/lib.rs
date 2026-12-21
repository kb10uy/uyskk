mod decode;
mod parse;

use std::{
    collections::{HashMap, HashSet},
    fs, io,
    path::Path,
};

use parse::Entry;
use uyskk_core::{Candidate, Dictionary, LookupError, LookupKey};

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
    fn lookup(&self, key: &LookupKey<'_>) -> Result<Vec<Candidate>, LookupError> {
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
        let mut seen = HashSet::new();
        Ok(preferred
            .chain(&entry.candidates)
            .filter(|candidate| seen.insert(&candidate.text))
            .cloned()
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use uyskk_core::Okuri;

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
