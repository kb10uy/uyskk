mod decode;
mod katakana;
mod numeric;
mod parse;
mod personal;

use std::{collections::HashMap, fmt, fs, io, path::Path};

pub use katakana::Katakana;
pub use numeric::Numeric;
use parse::Entry;
pub use personal::PersonalDictionary;
use uyskk_core::{Candidate, Dictionary, DictionaryError, LookupKey};

/// Code that a dictionary names, which generates the candidates of its `(lua …)` calls.
pub trait Code: Send + Sync {
    /// The candidates of a call, or none if it fails.
    fn call(&self, function: &str, arguments: &[String], key: &LookupKey<'_>) -> Vec<Candidate>;
}

#[derive(Default)]
pub struct SkkDictionary {
    entries: HashMap<String, Entry>,
    code: Option<Box<dyn Code>>,
    strict: bool,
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

    /// Run the `(lua …)` calls of the entries with this code, which are left out without it.
    pub fn set_code(&mut self, code: impl Code + 'static) {
        self.code = Some(Box::new(code));
    }

    pub fn set_strict(&mut self, strict: bool) {
        self.strict = strict;
    }

    fn evaluate(&self, candidate: &Candidate, key: &LookupKey<'_>) -> Vec<Candidate> {
        let Some(source) = &candidate.source else {
            return vec![candidate.clone()];
        };
        let (Some(code), Ok(Some((function, arguments)))) = (&self.code, parse::call(source)) else {
            return Vec::new();
        };
        let generated = code.call(function, &arguments, key).into_iter();
        generated
            .map(|generated| Candidate {
                text: generated.text,
                annotation: generated.annotation.or_else(|| candidate.annotation.clone()),
                source: Some(source.clone()),
            })
            .collect()
    }

    /// Move a candidate to the front of its entry, adding what is missing.
    pub fn promote(&mut self, key: &LookupKey<'_>, text: &str) {
        let entry = self.entries.entry(name(key)).or_default();
        move_to_front(&mut entry.candidates, text);
        let Some(kana) = key.okuri.map(|okuri| okuri.kana).filter(|kana| !kana.is_empty()) else {
            return;
        };
        let index = entry
            .blocks
            .iter()
            .position(|(block, _)| block == kana)
            .unwrap_or_else(|| {
                entry.blocks.push((kana.to_owned(), Vec::new()));
                entry.blocks.len() - 1
            });
        move_to_front(&mut entry.blocks[index].1, text);
    }
}

impl SkkDictionary {
    /// Take a candidate out of its entry and of every okurigana block.
    pub fn remove(&mut self, key: &LookupKey<'_>, text: &str) {
        let name = name(key);
        let Some(entry) = self.entries.get_mut(&name) else {
            return;
        };
        let kept = |candidate: &Candidate| candidate.source.is_some() || candidate.text != text;
        entry.candidates.retain(kept);
        for (_, block) in &mut entry.blocks {
            block.retain(kept);
        }
        entry.blocks.retain(|(_, block)| !block.is_empty());
        if entry.candidates.is_empty() && entry.blocks.is_empty() {
            self.entries.remove(&name);
        }
    }

    /// Readings without okurigana that are longer than the prefix and start with it, in code point order.
    pub fn completions(&self, prefix: &str) -> Vec<String> {
        let mut readings: Vec<String> = self
            .entries
            .keys()
            .filter(|key| key.len() > prefix.len() && key.starts_with(prefix) && !has_okurigana(key))
            .cloned()
            .collect();
        readings.sort_unstable();
        readings
    }
}

fn name(key: &LookupKey<'_>) -> String {
    let mut name = key.stem.to_owned();
    name.extend(key.okuri.map(|okuri| okuri.consonant));
    name
}

fn move_to_front(candidates: &mut Vec<Candidate>, text: &str) {
    let found = candidates
        .iter()
        .position(|candidate| candidate.source.is_none() && candidate.text == text);
    let candidate = match found {
        Some(index) => candidates.remove(index),
        None => Candidate::new(text),
    };
    candidates.insert(0, candidate);
}

fn has_okurigana(key: &str) -> bool {
    key.ends_with(|last: char| last.is_ascii_lowercase()) && !key.starts_with(|first: char| first.is_ascii())
}

impl fmt::Display for SkkDictionary {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut keys: Vec<&String> = self.entries.keys().collect();
        keys.sort_unstable();
        let (mut with_okurigana, without): (Vec<&String>, Vec<&String>) =
            keys.into_iter().partition(|key| has_okurigana(key));
        with_okurigana.reverse();
        writeln!(f, ";; -*- coding: utf-8 -*-")?;
        writeln!(f, ";; okuri-ari entries.")?;
        for key in with_okurigana {
            writeln!(f, "{key} {}", self.entries[key])?;
        }
        writeln!(f, ";; okuri-nasi entries.")?;
        for key in without {
            writeln!(f, "{key} {}", self.entries[key])?;
        }
        Ok(())
    }
}

impl Dictionary for SkkDictionary {
    fn lookup(&self, key: &LookupKey<'_>) -> Result<Vec<Candidate>, DictionaryError> {
        let Some(entry) = self.entries.get(&name(key)) else {
            return Ok(Vec::new());
        };
        let blocks = |typed: bool| {
            entry
                .blocks
                .iter()
                .filter(move |(kana, _)| key.okuri.is_some_and(|okuri| okuri.kana == kana) == typed)
                .flat_map(|(_, candidates)| candidates)
        };
        let others = blocks(false).filter(|_| !self.strict);
        let candidates = blocks(true).chain(&entry.candidates).chain(others);
        Ok(merge(candidates.flat_map(|candidate| self.evaluate(candidate, key))))
    }
}

/// Whether code generated the candidate, which is then neither learned nor forgotten.
pub(crate) fn generated(candidate: &Candidate) -> bool {
    candidate
        .source
        .as_deref()
        .is_some_and(|source| source != candidate.text && matches!(parse::call(source), Ok(Some(_))))
}

pub(crate) fn merge(candidates: impl IntoIterator<Item = Candidate>) -> Vec<Candidate> {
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

    fn learn(&self, key: &LookupKey<'_>, candidate: &Candidate) -> Result<(), DictionaryError> {
        self.dictionaries
            .iter()
            .try_for_each(|dictionary| dictionary.learn(key, candidate))
    }

    fn forget(&self, key: &LookupKey<'_>, candidate: &Candidate) -> Result<(), DictionaryError> {
        self.dictionaries
            .iter()
            .try_for_each(|dictionary| dictionary.forget(key, candidate))
    }

    fn complete(&self, prefix: &str) -> Result<Vec<String>, DictionaryError> {
        let mut readings: Vec<String> = Vec::new();
        for dictionary in self.dictionaries.iter().rev() {
            for reading in dictionary.complete(prefix)? {
                if !readings.contains(&reading) {
                    readings.push(reading);
                }
            }
        }
        Ok(readings)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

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
                numbers: &[],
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
            numbers: &[],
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
                numbers: &[],
            })
            .unwrap();
        assert_eq!(candidates.len(), 2);
        assert_eq!(candidates[0].annotation.as_deref(), Some("first"));
        assert_eq!(candidates[1].text, "う゛");
    }

    fn key<'a>(stem: &'a str, okuri: Option<(char, &'a str)>) -> LookupKey<'a> {
        LookupKey {
            stem,
            okuri: okuri.map(|(consonant, kana)| Okuri { consonant, kana }),
            numbers: &[],
        }
    }

    fn texts(dictionary: &impl Dictionary, key: &LookupKey<'_>) -> Vec<String> {
        let candidates = dictionary.lookup(key).unwrap();
        candidates.into_iter().map(|candidate| candidate.text).collect()
    }

    #[test]
    fn a_strict_dictionary_hides_what_is_only_in_the_blocks_for_other_okurigana() {
        let text = "おおk /大/多/[く/多/]/[き/大/巨/]/";
        let mut dictionary = SkkDictionary::parse(text, |_, e| panic!("{e}"));
        assert_eq!(texts(&dictionary, &key("おお", Some(('k', "く")))), ["多", "大", "巨"]);
        dictionary.set_strict(true);
        assert_eq!(texts(&dictionary, &key("おお", Some(('k', "く")))), ["多", "大"]);
        assert_eq!(texts(&dictionary, &key("おお", Some(('k', "き")))), ["大", "巨", "多"]);
        assert_eq!(texts(&dictionary, &key("おお", Some(('k', "け")))), ["大", "多"]);
    }

    #[test]
    fn learning_moves_a_candidate_to_the_front_and_adds_what_is_missing() {
        let mut dictionary = SkkDictionary::parse("かんじ /漢字;文字/幹事/", |_, e| panic!("{e}"));
        dictionary.promote(&key("かんじ", None), "幹事");
        dictionary.promote(&key("かんじ", None), "感じ");
        dictionary.promote(&key("へんかん", None), "変換");
        assert_eq!(texts(&dictionary, &key("かんじ", None)), ["感じ", "幹事", "漢字"]);
        assert_eq!(texts(&dictionary, &key("へんかん", None)), ["変換"]);
        let kept = dictionary.lookup(&key("かんじ", None)).unwrap();
        assert_eq!(kept[2].annotation.as_deref(), Some("文字"));
    }

    #[test]
    fn learning_with_okurigana_fills_the_block_of_the_kana_typed() {
        let mut dictionary = SkkDictionary::default();
        dictionary.promote(&key("おお", Some(('k', "き"))), "大");
        dictionary.promote(&key("おお", Some(('k', "く"))), "多");
        dictionary.promote(&key("おお", Some(('k', ""))), "覆");
        assert_eq!(texts(&dictionary, &key("おお", Some(('k', "き")))), ["大", "覆", "多"]);
        assert_eq!(texts(&dictionary, &key("おお", Some(('k', "く")))), ["多", "覆", "大"]);
        assert_eq!(texts(&dictionary, &key("おお", Some(('k', "け")))), ["覆", "多", "大"]);
    }

    #[test]
    fn removing_takes_a_candidate_out_of_the_entry_and_its_blocks() {
        let text = "おおk /大/多/[く/多/]/[き/大/多/]/\nかんじ /漢字/\n";
        let mut dictionary = SkkDictionary::parse(text, |_, e| panic!("{e}"));
        dictionary.remove(&key("おお", Some(('k', "き"))), "多");
        dictionary.remove(&key("かんじ", None), "漢字");
        dictionary.remove(&key("かんじ", None), "漢字");
        dictionary.remove(&key("おお", Some(('k', "く"))), "無");
        let expected = concat!(
            ";; -*- coding: utf-8 -*-\n",
            ";; okuri-ari entries.\n",
            "おおk /大/[き/大/]/\n",
            ";; okuri-nasi entries.\n",
        );
        assert_eq!(dictionary.to_string(), expected);
    }

    #[test]
    fn a_stack_forgets_only_what_the_personal_dictionary_holds() {
        let personal = Arc::new(PersonalDictionary::default());
        let mut stack = DictionaryStack::default();
        stack.push(SkkDictionary::parse("かんじ /漢字/幹事/", |_, e| panic!("{e}")));
        stack.push(Arc::clone(&personal));
        for text in ["幹事", "感じ"] {
            stack.learn(&key("かんじ", None), &Candidate::new(text)).unwrap();
        }
        assert_eq!(texts(&stack, &key("かんじ", None)), ["感じ", "幹事", "漢字"]);
        for text in ["幹事", "感じ"] {
            stack.forget(&key("かんじ", None), &Candidate::new(text)).unwrap();
        }
        assert_eq!(texts(&stack, &key("かんじ", None)), ["漢字", "幹事"]);
        assert_eq!(texts(&personal, &key("かんじ", None)), [""; 0]);
    }

    #[test]
    fn writes_a_dictionary_that_reads_back_the_same() {
        let mut dictionary = SkkDictionary::parse("かんじ /漢字;文字/\nabbr /略語/", |_, e| panic!("{e}"));
        dictionary.promote(&key("おく", Some(('r', "り"))), "送");
        dictionary.promote(&key("あ", Some(('u', "う"))), "会");
        dictionary.promote(&key("io", None), "I/O; \"x\\y\"");
        dictionary.promote(&key("io", None), "[");
        dictionary.promote(&key("io", None), "(concat)");
        dictionary.promote(&key("io", None), "(skk-today)");
        dictionary.promote(&key("io", None), "(T_T)");
        dictionary.promote(&key("あい", None), "愛");
        let text = dictionary.to_string();
        let expected = concat!(
            ";; -*- coding: utf-8 -*-\n",
            ";; okuri-ari entries.\n",
            "おくr /送/[り/送/]/\n",
            "あu /会/[う/会/]/\n",
            ";; okuri-nasi entries.\n",
            "abbr /略語/\n",
            "io /(T_T)/(concat \"(skk-today)\")/(concat \"(concat)\")/(concat \"[\")/(concat \"I\\057O\\073 \\\"x\\\\y\\\"\")/\n",
            "あい /愛/\n",
            "かんじ /漢字;文字/\n",
        );
        assert_eq!(text, expected);
        let reread = SkkDictionary::parse(&text, |_, e| panic!("{e}"));
        assert_eq!(reread.to_string(), text);
        assert_eq!(
            texts(&reread, &key("io", None)),
            ["(T_T)", "(skk-today)", "(concat)", "[", "I/O; \"x\\y\""]
        );
    }

    #[test]
    fn a_stack_teaches_every_dictionary_that_learns() {
        let personal = Arc::new(PersonalDictionary::default());
        let mut stack = DictionaryStack::default();
        stack.push(SkkDictionary::parse("かんじ /漢字/幹事/感じ/", |_, e| {
            panic!("{e}")
        }));
        stack.push(Arc::clone(&personal));
        stack.learn(&key("かんじ", None), &Candidate::new("幹事")).unwrap();
        assert_eq!(texts(&stack, &key("かんじ", None)), ["幹事", "漢字", "感じ"]);
        assert_eq!(texts(&personal, &key("かんじ", None)), ["幹事"]);
    }

    #[test]
    fn only_the_personal_dictionary_completes_readings() {
        let personal = Arc::new(PersonalDictionary::default());
        let mut stack = DictionaryStack::default();
        stack.push(SkkDictionary::parse(
            "かんじ /漢字/\nかんたん /簡単/\n",
            |_, e| panic!("{e}"),
        ));
        stack.push(Arc::clone(&personal));
        for stem in ["かんり", "かん", "かんい"] {
            stack.learn(&key(stem, None), &Candidate::new("x")).unwrap();
        }
        stack
            .learn(&key("かん", Some(('j', "じ"))), &Candidate::new("感"))
            .unwrap();
        assert_eq!(stack.complete("かん").unwrap(), ["かんい", "かんり"]);
    }

    #[test]
    fn prefers_matching_okurigana_without_hiding_other_candidates() {
        let dictionary = SkkDictionary::parse("おおk /大/多/[く/多/]/[き/大/]/", |_, e| panic!("{e}"));
        for (kana, expected) in [("く", ["多", "大"]), ("き", ["大", "多"]), ("け", ["大", "多"])] {
            let key = LookupKey {
                stem: "おお",
                okuri: Some(Okuri { consonant: 'k', kana }),
                numbers: &[],
            };
            assert_eq!(dictionary.lookup(&key).unwrap(), expected.map(Candidate::new));
        }
    }

    #[test]
    fn offers_candidates_of_other_okurigana_after_the_ordinary_ones() {
        let dictionary = SkkDictionary::parse("おおk /覆/[く/多/]/[き/大/]/", |_, e| panic!("{e}"));
        for (kana, expected) in [
            ("く", ["多", "覆", "大"]),
            ("き", ["大", "覆", "多"]),
            ("け", ["覆", "多", "大"]),
        ] {
            assert_eq!(texts(&dictionary, &key("おお", Some(('k', kana)))), expected);
        }
    }
}
