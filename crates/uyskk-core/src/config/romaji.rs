use std::collections::{HashMap, HashSet};

const VOWELS: [char; 5] = ['a', 'i', 'u', 'e', 'o'];

const ROWS: &[(&str, [&str; 5])] = &[
    ("", ["あ", "い", "う", "え", "お"]),
    ("k", ["か", "き", "く", "け", "こ"]),
    ("ky", ["きゃ", "きぃ", "きゅ", "きぇ", "きょ"]),
    ("g", ["が", "ぎ", "ぐ", "げ", "ご"]),
    ("gy", ["ぎゃ", "ぎぃ", "ぎゅ", "ぎぇ", "ぎょ"]),
    ("s", ["さ", "し", "す", "せ", "そ"]),
    ("sy", ["しゃ", "しぃ", "しゅ", "しぇ", "しょ"]),
    ("sh", ["しゃ", "し", "しゅ", "しぇ", "しょ"]),
    ("z", ["ざ", "じ", "ず", "ぜ", "ぞ"]),
    ("zy", ["じゃ", "じぃ", "じゅ", "じぇ", "じょ"]),
    ("j", ["じゃ", "じ", "じゅ", "じぇ", "じょ"]),
    ("jy", ["じゃ", "じぃ", "じゅ", "じぇ", "じょ"]),
    ("t", ["た", "ち", "つ", "て", "と"]),
    ("ty", ["ちゃ", "ちぃ", "ちゅ", "ちぇ", "ちょ"]),
    ("ch", ["ちゃ", "ち", "ちゅ", "ちぇ", "ちょ"]),
    ("cy", ["ちゃ", "ちぃ", "ちゅ", "ちぇ", "ちょ"]),
    ("ts", ["つぁ", "つぃ", "つ", "つぇ", "つぉ"]),
    ("th", ["てぁ", "てぃ", "てゅ", "てぇ", "てょ"]),
    ("d", ["だ", "ぢ", "づ", "で", "ど"]),
    ("dy", ["ぢゃ", "ぢぃ", "ぢゅ", "ぢぇ", "ぢょ"]),
    ("dh", ["でゃ", "でぃ", "でゅ", "でぇ", "でょ"]),
    ("n", ["な", "に", "ぬ", "ね", "の"]),
    ("ny", ["にゃ", "にぃ", "にゅ", "にぇ", "にょ"]),
    ("h", ["は", "ひ", "ふ", "へ", "ほ"]),
    ("hy", ["ひゃ", "ひぃ", "ひゅ", "ひぇ", "ひょ"]),
    ("f", ["ふぁ", "ふぃ", "ふ", "ふぇ", "ふぉ"]),
    ("fy", ["ふゃ", "ふぃ", "ふゅ", "ふぇ", "ふょ"]),
    ("b", ["ば", "び", "ぶ", "べ", "ぼ"]),
    ("by", ["びゃ", "びぃ", "びゅ", "びぇ", "びょ"]),
    ("p", ["ぱ", "ぴ", "ぷ", "ぺ", "ぽ"]),
    ("py", ["ぴゃ", "ぴぃ", "ぴゅ", "ぴぇ", "ぴょ"]),
    ("m", ["ま", "み", "む", "め", "も"]),
    ("my", ["みゃ", "みぃ", "みゅ", "みぇ", "みょ"]),
    ("y", ["や", "", "ゆ", "いぇ", "よ"]),
    ("r", ["ら", "り", "る", "れ", "ろ"]),
    ("ry", ["りゃ", "りぃ", "りゅ", "りぇ", "りょ"]),
    ("w", ["わ", "うぃ", "う", "うぇ", "を"]),
    ("v", ["ゔぁ", "ゔぃ", "ゔ", "ゔぇ", "ゔぉ"]),
    ("x", ["ぁ", "ぃ", "ぅ", "ぇ", "ぉ"]),
    ("xy", ["ゃ", "", "ゅ", "", "ょ"]),
    ("xw", ["ゎ", "ゐ", "", "ゑ", ""]),
];

const RULES: &[(&str, &str)] = &[
    ("n", "ん"),
    ("nn", "ん"),
    ("n'", "ん"),
    ("xtu", "っ"),
    ("xtsu", "っ"),
    ("-", "ー"),
    (",", "、"),
    (".", "。"),
    ("[", "「"),
    ("]", "」"),
    (":", "："),
    (";", "；"),
    ("?", "？"),
    ("z,", "‥"),
    ("z-", "〜"),
    ("z.", "…"),
    ("z/", "・"),
    ("z[", "『"),
    ("z]", "』"),
    ("zh", "←"),
    ("zj", "↓"),
    ("zk", "↑"),
    ("zl", "→"),
];

const DOUBLED_CONSONANTS: &str = "bcdfghjkmprstvwxyz";

#[derive(Debug, Clone)]
struct Rule {
    output: String,
    next: String,
}

#[derive(Debug, Clone)]
pub struct RomajiTable {
    rules: HashMap<String, Rule>,
    prefixes: HashSet<String>,
}

fn prefixes(input: &str) -> impl Iterator<Item = String> {
    input.char_indices().skip(1).map(|(index, _)| input[..index].to_owned())
}

impl RomajiTable {
    pub fn empty() -> Self {
        Self {
            rules: HashMap::new(),
            prefixes: HashSet::new(),
        }
    }

    pub fn rules(&self) -> impl Iterator<Item = (&str, &str, &str)> {
        self.rules
            .iter()
            .map(|(input, rule)| (input.as_str(), rule.output.as_str(), rule.next.as_str()))
    }

    pub fn insert(&mut self, input: &str, output: &str, next: &str) {
        self.prefixes.extend(prefixes(input));
        self.rules.insert(
            input.to_owned(),
            Rule {
                output: output.to_owned(),
                next: next.to_owned(),
            },
        );
    }

    pub fn remove(&mut self, input: &str) {
        if self.rules.remove(input).is_some() {
            self.prefixes = self.rules.keys().flat_map(|input| prefixes(input)).collect();
        }
    }

    pub fn continues(&self, pending: &str, ch: char) -> bool {
        let candidate = format!("{pending}{ch}");
        self.prefixes.contains(&candidate) || self.rules.contains_key(&candidate)
    }

    pub fn feed(&self, pending: &mut String, ch: char) -> String {
        let mut output = String::new();
        loop {
            let candidate = format!("{pending}{ch}");
            if self.prefixes.contains(&candidate) {
                *pending = candidate;
            } else if let Some(rule) = self.rules.get(&candidate) {
                output.push_str(&rule.output);
                pending.clone_from(&rule.next);
            } else if pending.is_empty() {
                output.push(ch);
            } else {
                output.push_str(&self.flush(pending));
                continue;
            }
            return output;
        }
    }

    pub fn flush(&self, pending: &mut String) -> String {
        let output = self.rules.get(pending.as_str()).map(|rule| rule.output.clone());
        pending.clear();
        output.unwrap_or_default()
    }
}

impl Default for RomajiTable {
    fn default() -> Self {
        let mut table = Self::empty();
        for (consonants, row) in ROWS {
            for (vowel, kana) in VOWELS.iter().zip(row) {
                if !kana.is_empty() {
                    table.insert(&format!("{consonants}{vowel}"), kana, "");
                }
            }
        }
        for (input, output) in RULES {
            table.insert(input, output, "");
        }
        for ch in DOUBLED_CONSONANTS.chars() {
            table.insert(&format!("{ch}{ch}"), "っ", &ch.to_string());
        }
        table
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn convert(table: &RomajiTable, input: &str) -> (String, String) {
        let mut pending = String::new();
        let output = input.chars().map(|ch| table.feed(&mut pending, ch)).collect();
        (output, pending)
    }

    #[track_caller]
    fn check(input: &str, output: &str, pending: &str) {
        assert_eq!(
            convert(&RomajiTable::default(), input),
            (output.to_owned(), pending.to_owned()),
            "{input}"
        );
    }

    #[test]
    fn converts_syllables() {
        check("a", "あ", "");
        check("ka", "か", "");
        check("kyo", "きょ", "");
        check("shi", "し", "");
        check("tsa", "つぁ", "");
        check("tsi", "つぃ", "");
        check("tsu", "つ", "");
        check("tse", "つぇ", "");
        check("tso", "つぉ", "");
        check("xtsu", "っ", "");
        check("vu", "ゔ", "");
        check("nihongo", "にほんご", "");
    }

    #[test]
    fn keeps_incomplete_input_pending() {
        check("k", "", "k");
        check("ky", "", "ky");
        check("n", "", "n");
        check("z", "", "z");
        check("xts", "", "xts");
    }

    #[test]
    fn doubles_consonants() {
        check("kk", "っ", "k");
        check("kka", "っか", "");
        check("gakkou", "がっこう", "");
        check("zz", "っ", "z");
    }

    #[test]
    fn resolves_n() {
        check("nn", "ん", "");
        check("n'", "ん", "");
        check("nk", "ん", "k");
        check("na", "な", "");
        check("nya", "にゃ", "");
        check("kanji", "かんじ", "");
        check("konnnitiha", "こんにちは", "");
    }

    #[test]
    fn converts_symbols() {
        check("-", "ー", "");
        check(",.", "、。", "");
        check("zl", "→", "");
        check("z/", "・", "");
        check("za", "ざ", "");
    }

    #[test]
    fn drops_broken_input_and_keeps_unknown_characters() {
        check("kz", "", "z");
        check("kza", "ざ", "");
        check("z1", "1", "");
        check("1", "1", "");
        check("A", "A", "");
        check("n1", "ん1", "");
    }

    #[test]
    fn flushes_pending_input() {
        let table = RomajiTable::default();
        for (input, output) in [("n", "ん"), ("k", ""), ("ky", ""), ("", "")] {
            let mut pending = input.to_owned();
            assert_eq!(table.flush(&mut pending), output, "{input}");
            assert_eq!(pending, "");
        }
    }

    #[test]
    fn reports_whether_input_continues_a_rule() {
        let table = RomajiTable::default();
        assert!(table.continues("", 'k'));
        assert!(table.continues("k", 'y'));
        assert!(table.continues("z", 'l'));
        assert!(table.continues("k", 'a'));
        assert!(!table.continues("n", 'l'));
        assert!(!table.continues("", 'q'));
    }

    #[test]
    fn accepts_rules_with_a_next_state() {
        let mut table = RomajiTable::default();
        table.insert("ng", "ん", "g");
        assert_eq!(convert(&table, "dango"), ("だんご".to_owned(), String::new()));
        assert_eq!(convert(&table, "nga"), ("んが".to_owned(), String::new()));
        assert_eq!(convert(&table, "na"), ("な".to_owned(), String::new()));
    }

    #[test]
    fn a_table_lists_its_rules() {
        let table = RomajiTable::default();
        assert!(table.rules().any(|rule| rule == ("kk", "っ", "k")));
        assert!(table.rules().any(|rule| rule == ("ka", "か", "")));
        let mut copy = RomajiTable::empty();
        assert_eq!(convert(&copy, "ka"), ("ka".to_owned(), String::new()));
        for (input, output, next) in table.rules() {
            copy.insert(input, output, next);
        }
        assert_eq!(copy.rules().count(), table.rules().count());
        assert_eq!(convert(&copy, "gakkou"), ("がっこう".to_owned(), String::new()));
    }

    #[test]
    fn forgets_removed_rules_and_the_prefixes_only_they_had() {
        let mut table = RomajiTable::default();
        for input in ["zh", "xtsu", "nn", "absent"] {
            table.remove(input);
        }
        assert!(!table.continues("z", 'h'));
        assert!(table.continues("z", 'l'));
        assert!(!table.continues("xt", 's'));
        assert!(table.continues("x", 't'));
        assert_eq!(convert(&table, "zhzl"), ("→".to_owned(), String::new()));
        assert_eq!(convert(&table, "xtu"), ("っ".to_owned(), String::new()));
        assert_eq!(convert(&table, "nna"), ("んな".to_owned(), String::new()));
    }
}
