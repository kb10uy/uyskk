use uyskk_core::{Candidate, Dictionary, DictionaryError, LookupKey, numeric_key};

use crate::{generated, merge};

const KANJI: [&str; 10] = ["〇", "一", "二", "三", "四", "五", "六", "七", "八", "九"];
const DAIJI: [&str; 10] = ["零", "壱", "弐", "参", "四", "伍", "六", "七", "八", "九"];
const KANJI_PLACES: [&str; 4] = ["", "十", "百", "千"];
const DAIJI_PLACES: [&str; 4] = ["", "拾", "百", "阡"];
const MYRIADS: [&str; 17] = [
    "万",
    "億",
    "兆",
    "京",
    "垓",
    "𥝱",
    "穣",
    "溝",
    "澗",
    "正",
    "載",
    "極",
    "恒河沙",
    "阿僧祇",
    "那由他",
    "不可思議",
    "無量大数",
];
const EXPANSIONS: usize = 1000;

/// Converts the numbers typed in a reading through the entries that have `#` in their place, as DDSKK does.
pub struct Numeric<D>(pub D);

fn positional(
    digits: &str,
    numerals: &[&str; 10],
    places: &[&str; 4],
    myriads: &[&str],
    omit_one: bool,
) -> Option<String> {
    let digits = digits.trim_start_matches('0');
    if digits.is_empty() {
        return Some(numerals[0].to_owned());
    }
    if digits.len() > 4 * (myriads.len() + 1) {
        return None;
    }
    let mut text = String::new();
    let mut group_used = false;
    for (index, digit) in digits.bytes().enumerate() {
        let place = digits.len() - 1 - index;
        let value = usize::from(digit - b'0');
        if value != 0 {
            if !(omit_one && value == 1 && !place.is_multiple_of(4)) {
                text.push_str(numerals[value]);
            }
            text.push_str(places[place % 4]);
            group_used = true;
        }
        if place.is_multiple_of(4) {
            if group_used && place > 0 {
                text.push_str(myriads[place / 4 - 1]);
            }
            group_used = false;
        }
    }
    Some(text)
}

fn separated(digits: &str) -> String {
    let digits = match digits.trim_start_matches('0') {
        "" => "0",
        trimmed => trimmed,
    };
    let mut text = String::new();
    for (index, ch) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index) % 3 == 0 {
            text.push(',');
        }
        text.push(ch);
    }
    text
}

fn fullwidth(digit: char) -> char {
    char::from_u32(digit as u32 + 0xFEE0).unwrap_or(digit)
}

fn kanji(digit: char) -> &'static str {
    KANJI[usize::from(digit as u8 - b'0')]
}

/// The number in the form that `#` and a type digit name, or nothing for a type without a form.
fn convert(kind: char, digits: &str) -> Option<String> {
    Some(match kind {
        '0' => digits.to_owned(),
        '1' => digits.chars().map(fullwidth).collect(),
        '2' => digits.chars().map(kanji).collect(),
        '3' => positional(digits, &KANJI, &KANJI_PLACES, &MYRIADS, true)?,
        '5' => {
            let myriads = MYRIADS.map(|myriad| if myriad == "万" { "萬" } else { myriad });
            positional(digits, &DAIJI, &DAIJI_PLACES, &myriads, false)?
        }
        '8' => separated(digits),
        '9' => match digits.as_bytes() {
            &[first, second] => format!("{}{}", fullwidth(first.into()), kanji(second.into())),
            _ => return None,
        },
        _ => return None,
    })
}

impl<D: Dictionary> Numeric<D> {
    /// Every text that a candidate of a numeric entry stands for, given the numbers in order.
    fn expand(&self, template: &str, numbers: &[&str]) -> Result<Vec<String>, DictionaryError> {
        let mut texts = vec![String::new()];
        let mut numbers = numbers.iter();
        let mut chars = template.chars().peekable();
        while let Some(ch) = chars.next() {
            let Some(kind) = chars.peek().copied().filter(|kind| ch == '#' && kind.is_ascii_digit()) else {
                texts.iter_mut().for_each(|text| text.push(ch));
                continue;
            };
            chars.next();
            let Some(&number) = numbers.next() else {
                return Ok(Vec::new());
            };
            let forms: Vec<String> = match kind {
                '4' => {
                    let key = LookupKey {
                        stem: number,
                        okuri: None,
                        numbers: &[],
                    };
                    self.0
                        .lookup(&key)?
                        .into_iter()
                        .map(|candidate| candidate.text)
                        .collect()
                }
                _ => convert(kind, number).into_iter().collect(),
            };
            if texts.len().saturating_mul(forms.len()) > EXPANSIONS {
                return Ok(Vec::new());
            }
            texts = texts
                .iter()
                .flat_map(|text| forms.iter().map(move |form| format!("{text}{form}")))
                .collect();
        }
        Ok(texts)
    }

    fn source_key<'a>(key: &LookupKey<'a>, candidate: &'a Candidate, stem: &'a str) -> (LookupKey<'a>, Candidate) {
        match &candidate.source {
            Some(source) => (
                LookupKey {
                    stem,
                    okuri: key.okuri,
                    numbers: &[],
                },
                Candidate::new(source.clone()),
            ),
            None => (*key, candidate.clone()),
        }
    }
}

impl<D: Dictionary> Dictionary for Numeric<D> {
    fn lookup(&self, key: &LookupKey<'_>) -> Result<Vec<Candidate>, DictionaryError> {
        let mut candidates = self.0.lookup(key)?;
        let (stem, numbers) = numeric_key(key.stem);
        if !numbers.is_empty() {
            let numeric = LookupKey {
                stem: &stem,
                okuri: key.okuri,
                numbers: &numbers,
            };
            for entry in self.0.lookup(&numeric)? {
                for text in self.expand(&entry.text, &numbers)? {
                    candidates.push(Candidate {
                        text,
                        annotation: entry.annotation.clone(),
                        source: Some(entry.source.clone().unwrap_or_else(|| entry.text.clone())),
                    });
                }
            }
        }
        Ok(merge(candidates))
    }

    fn learn(&self, key: &LookupKey<'_>, candidate: &Candidate) -> Result<(), DictionaryError> {
        if generated(candidate) {
            return Ok(());
        }
        let (stem, _) = numeric_key(key.stem);
        let (key, candidate) = Self::source_key(key, candidate, &stem);
        self.0.learn(&key, &candidate)
    }

    fn forget(&self, key: &LookupKey<'_>, candidate: &Candidate) -> Result<(), DictionaryError> {
        if generated(candidate) {
            return Ok(());
        }
        let (stem, _) = numeric_key(key.stem);
        let (key, candidate) = Self::source_key(key, candidate, &stem);
        self.0.forget(&key, &candidate)
    }

    fn complete(&self, prefix: &str) -> Result<Vec<String>, DictionaryError> {
        self.0.complete(prefix)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::{DictionaryStack, PersonalDictionary, SkkDictionary};

    fn texts(dictionary: &impl Dictionary, stem: &str) -> Vec<String> {
        let candidates = dictionary
            .lookup(&LookupKey {
                stem,
                okuri: None,
                numbers: &[],
            })
            .unwrap();
        candidates.into_iter().map(|candidate| candidate.text).collect()
    }

    fn numeric(text: &str) -> Numeric<SkkDictionary> {
        Numeric(SkkDictionary::parse(text, |_, e| panic!("{e}")))
    }

    #[test]
    fn replaces_each_number_of_the_reading_with_a_mark() {
        assert_eq!(numeric_key("1がつ23にち"), ("#がつ#にち".to_owned(), vec!["1", "23"]));
        assert_eq!(numeric_key("かんじ"), ("かんじ".to_owned(), vec![]));
        assert_eq!(numeric_key("mp3"), ("mp#".to_owned(), vec!["3"]));
    }

    #[test]
    fn converts_numbers_in_every_form() {
        let rows = [
            ('0', "0123", Some("0123")),
            ('1', "123", Some("１２３")),
            ('2', "1024", Some("一〇二四")),
            ('3', "0", Some("〇")),
            ('3', "10", Some("十")),
            ('3', "1234", Some("千二百三十四")),
            ('3', "10000", Some("一万")),
            ('3', "11000", Some("一万千")),
            ('3', "100000001", Some("一億一")),
            ('3', "120034005600", Some("千二百億三千四百万五千六百")),
            ('3', "100000000005", Some("千億五")),
            ('3', "1000012345", Some("十億一万二千三百四十五")),
            ('5', "1234", Some("壱阡弐百参拾四")),
            ('5', "10000", Some("壱萬")),
            ('8', "1234567", Some("1,234,567")),
            ('8', "000", Some("0")),
            ('8', "123", Some("123")),
            ('9', "76", Some("７六")),
            ('9', "7", None),
            ('6', "1", None),
        ];
        for (kind, digits, expected) in rows {
            assert_eq!(convert(kind, digits).as_deref(), expected, "#{kind} {digits}");
        }
        assert_eq!(convert('3', &"1".repeat(73)), None);
        assert!(convert('3', &"1".repeat(72)).unwrap().starts_with("千百十一無量大数"));
    }

    #[test]
    fn looks_up_numeric_entries_after_the_reading_as_typed() {
        let dictionary = numeric(concat!(
            "#かい /#1回/#3回;kanji/回/#0回#0/#7回/\n",
            "#がつ#にち /#1月#1日/\n",
            "12 /十二/拾弐/\n",
            "#ばん /#4番/\n",
            "12かい /12階/\n",
        ));
        assert_eq!(texts(&dictionary, "12かい"), ["12階", "１２回", "十二回", "回"]);
        assert_eq!(texts(&dictionary, "1がつ2にち"), ["１月２日"]);
        assert_eq!(texts(&dictionary, "12ばん"), ["十二番", "拾弐番"]);
        assert_eq!(texts(&dictionary, "かい"), [""; 0]);
        let candidates = dictionary
            .lookup(&LookupKey {
                stem: "3かい",
                okuri: None,
                numbers: &[],
            })
            .unwrap();
        assert_eq!(candidates[1].annotation.as_deref(), Some("kanji"));
        assert_eq!(candidates[1].source.as_deref(), Some("#3回"));
    }

    #[test]
    fn leaves_out_a_candidate_that_stands_for_too_many_texts() {
        let forms = ('a'..='z').map(String::from).collect::<Vec<_>>().join("/");
        let dictionary = numeric(&format!("1 /{forms}/\n#と#と# /#4#4/#4#4#4/\n"));
        assert_eq!(texts(&dictionary, "1と1と1").len(), 26 * 26);
    }

    #[test]
    fn learns_a_numeric_candidate_as_its_entry() {
        let personal = Arc::new(PersonalDictionary::default());
        let mut stack = DictionaryStack::default();
        stack.push(SkkDictionary::parse("#かい /#1回/#3回/\n", |_, e| panic!("{e}")));
        stack.push(Arc::clone(&personal));
        let dictionary = Numeric(stack);
        let key = LookupKey {
            stem: "5かい",
            okuri: None,
            numbers: &[],
        };
        let chosen = dictionary.lookup(&key).unwrap().remove(1);
        dictionary.learn(&key, &chosen).unwrap();
        assert_eq!(texts(&personal, "#かい"), ["#3回"]);
        assert_eq!(texts(&dictionary, "8かい"), ["八回", "８回"]);
        dictionary.learn(&key, &Candidate::new("5階")).unwrap();
        assert_eq!(texts(&personal, "5かい"), ["5階"]);
        dictionary.forget(&key, &chosen).unwrap();
        assert!(texts(&personal, "#かい").is_empty());
    }

    #[test]
    fn learns_a_registered_word_under_the_numeric_reading() {
        let personal = Arc::new(PersonalDictionary::default());
        let dictionary = Numeric(Arc::clone(&personal));
        let key = LookupKey {
            stem: "だい100",
            okuri: None,
            numbers: &[],
        };
        for word in ["第100", "第#1"] {
            let registered = Candidate {
                source: Some(word.to_owned()),
                ..Candidate::new(word)
            };
            dictionary.learn(&key, &registered).unwrap();
        }
        assert_eq!(texts(&personal, "だい#"), ["第#1", "第100"]);
        assert!(texts(&personal, "だい100").is_empty());
        assert_eq!(texts(&dictionary, "だい7"), ["第７", "第100"]);
    }
}
