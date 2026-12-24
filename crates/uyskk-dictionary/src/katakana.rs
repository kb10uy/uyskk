use uyskk_core::{Candidate, Dictionary, DictionaryError, LookupKey, to_katakana};

pub struct Katakana;

impl Dictionary for Katakana {
    fn lookup(&self, key: &LookupKey<'_>) -> Result<Vec<Candidate>, DictionaryError> {
        let hiragana = |ch: char| matches!(ch, 'ぁ'..='ゖ');
        let written =
            key.okuri.is_none() && key.stem.chars().all(|ch| hiragana(ch) || ch == 'ー') && key.stem.contains(hiragana);
        Ok(written
            .then(|| Candidate::new(to_katakana(key.stem)))
            .into_iter()
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use uyskk_core::Okuri;

    use super::*;
    use crate::{DictionaryStack, SkkDictionary};

    fn texts(dictionary: &impl Dictionary, stem: &str, okuri: Option<Okuri<'_>>) -> Vec<String> {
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
    fn writes_kana_readings_without_okurigana_in_katakana() {
        assert_eq!(texts(&Katakana, "てすと", None), ["テスト"]);
        assert_eq!(texts(&Katakana, "さーばー", None), ["サーバー"]);
        assert_eq!(texts(&Katakana, "ゔぁ", None), ["ヴァ"]);
        for stem in ["", "ー", "skk", "12かい", "#かい", "ちょう>", "てすt", "テスト"] {
            assert_eq!(texts(&Katakana, stem, None), [""; 0], "{stem}");
        }
        let okuri = Okuri {
            consonant: 'r',
            kana: "り",
        };
        assert_eq!(texts(&Katakana, "おく", Some(okuri)), [""; 0]);
    }

    #[test]
    fn comes_after_the_candidates_of_the_dictionaries_above_it() {
        let mut stack = DictionaryStack::default();
        stack.push(Katakana);
        stack.push(SkkDictionary::parse(
            "てすと /試験/テスト;test/\n",
            |_, reason| panic!("{reason}"),
        ));
        assert_eq!(texts(&stack, "てすと", None), ["試験", "テスト"]);
        assert_eq!(texts(&stack, "ほげ", None), ["ホゲ"]);
    }
}
