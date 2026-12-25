use std::{collections::HashMap, error::Error, fmt, sync::Arc};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Okuri<'a> {
    pub consonant: char,
    pub kana: &'a str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LookupKey<'a> {
    pub stem: &'a str,
    pub okuri: Option<Okuri<'a>>,
    pub numbers: &'a [&'a str],
}

impl<'a> LookupKey<'a> {
    /// The key of a reading without okurigana.
    pub const fn okuri_nasi(stem: &'a str) -> Self {
        Self {
            stem,
            okuri: None,
            numbers: &[],
        }
    }

    /// The key of a reading with okurigana.
    pub const fn okuri_ari(stem: &'a str, consonant: char, kana: &'a str) -> Self {
        Self {
            stem,
            okuri: Some(Okuri { consonant, kana }),
            numbers: &[],
        }
    }
}

/// The reading of the numeric entries for a stem, with each run of ASCII digits replaced by `#`, and the numbers.
pub fn numeric_key(stem: &str) -> (String, Vec<&str>) {
    let mut key = String::new();
    let mut numbers = Vec::new();
    let mut rest = stem;
    while let Some(start) = rest.find(|ch: char| ch.is_ascii_digit()) {
        key.push_str(&rest[..start]);
        key.push('#');
        let length = rest[start..]
            .find(|ch: char| !ch.is_ascii_digit())
            .unwrap_or(rest.len() - start);
        numbers.push(&rest[start..start + length]);
        rest = &rest[start + length..];
    }
    key.push_str(rest);
    (key, numbers)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    pub text: String,
    pub annotation: Option<String>,
    /// The text of the entry that generated this candidate, which is what learning keeps.
    pub source: Option<String>,
}

impl Candidate {
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            annotation: None,
            source: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DictionaryError {
    message: String,
}

impl DictionaryError {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl fmt::Display for DictionaryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl Error for DictionaryError {}

pub trait Dictionary {
    fn lookup(&self, key: &LookupKey<'_>) -> Result<Vec<Candidate>, DictionaryError>;

    fn learn(&self, _key: &LookupKey<'_>, _candidate: &Candidate) -> Result<(), DictionaryError> {
        Ok(())
    }

    fn forget(&self, _key: &LookupKey<'_>, _candidate: &Candidate) -> Result<(), DictionaryError> {
        Ok(())
    }

    fn complete(&self, _prefix: &str) -> Result<Vec<String>, DictionaryError> {
        Ok(Vec::new())
    }
}

impl<T: Dictionary + ?Sized> Dictionary for Arc<T> {
    fn lookup(&self, key: &LookupKey<'_>) -> Result<Vec<Candidate>, DictionaryError> {
        (**self).lookup(key)
    }

    fn learn(&self, key: &LookupKey<'_>, candidate: &Candidate) -> Result<(), DictionaryError> {
        (**self).learn(key, candidate)
    }

    fn forget(&self, key: &LookupKey<'_>, candidate: &Candidate) -> Result<(), DictionaryError> {
        (**self).forget(key, candidate)
    }

    fn complete(&self, prefix: &str) -> Result<Vec<String>, DictionaryError> {
        (**self).complete(prefix)
    }
}

#[derive(Debug, Clone, Default)]
pub struct MemoryDictionary {
    entries: HashMap<String, Vec<Candidate>>,
}

impl MemoryDictionary {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn insert(&mut self, key: &str, candidates: &[&str]) {
        self.entries
            .insert(key.to_owned(), candidates.iter().copied().map(Candidate::new).collect());
    }
}

impl Dictionary for MemoryDictionary {
    fn lookup(&self, key: &LookupKey<'_>) -> Result<Vec<Candidate>, DictionaryError> {
        let mut entry = key.stem.to_owned();
        entry.extend(key.okuri.map(|okuri| okuri.consonant));
        Ok(self.entries.get(&entry).cloned().unwrap_or_default())
    }

    fn complete(&self, prefix: &str) -> Result<Vec<String>, DictionaryError> {
        let mut readings: Vec<String> = self
            .entries
            .keys()
            .filter(|key| key.len() > prefix.len() && key.starts_with(prefix))
            .filter(|key| {
                key.starts_with(|first: char| first.is_ascii())
                    || !key.ends_with(|last: char| last.is_ascii_lowercase())
            })
            .cloned()
            .collect();
        readings.sort_unstable();
        Ok(readings)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(dictionary: &MemoryDictionary, stem: &str, okuri: Option<Okuri<'_>>) -> Vec<String> {
        let candidates = dictionary
            .lookup(&LookupKey {
                stem,
                okuri,
                numbers: &[],
            })
            .unwrap();
        candidates.into_iter().map(|candidate| candidate.text).collect()
    }

    #[test]
    fn looks_up_entries_by_stem_and_consonant() {
        let mut dictionary = MemoryDictionary::new();
        dictionary.insert("かんじ", &["漢字", "幹事"]);
        dictionary.insert("おくr", &["送"]);

        assert_eq!(texts(&dictionary, "かんじ", None), ["漢字", "幹事"]);
        let okuri = Okuri {
            consonant: 'r',
            kana: "る",
        };
        assert_eq!(texts(&dictionary, "おく", Some(okuri)), ["送"]);
        assert!(texts(&dictionary, "おく", None).is_empty());
        assert!(texts(&dictionary, "みとうろく", None).is_empty());
    }

    #[test]
    fn completes_readings_without_okurigana_in_order() {
        let mut dictionary = MemoryDictionary::new();
        for key in ["かんじ", "かな", "か", "かいr", "kanji", "かんじる"] {
            dictionary.insert(key, &["x"]);
        }
        assert_eq!(dictionary.complete("か").unwrap(), ["かな", "かんじ", "かんじる"]);
        assert_eq!(dictionary.complete("ka").unwrap(), ["kanji"]);
        assert!(dictionary.complete("かんじる").unwrap().is_empty());
    }
}
