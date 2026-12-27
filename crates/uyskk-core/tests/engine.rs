use std::sync::{Arc, Mutex};

use uyskk_core::{
    Behavior, Choice, Config, Conversion, Dictionary, DictionaryError, Engine, Function, InputMode, Key, LookupKey,
    MemoryDictionary, ProcessResult, SelectionBackspace, parse_key_sequence,
};

const H: InputMode = InputMode::Hiragana;
const K: InputMode = InputMode::Katakana;
const HK: InputMode = InputMode::HalfwidthKatakana;
const F: InputMode = InputMode::FullwidthAscii;
const D: InputMode = InputMode::Direct;

type Row = (InputMode, &'static str, &'static str, &'static str, InputMode);

fn dictionary() -> MemoryDictionary {
    let mut dictionary = MemoryDictionary::new();
    dictionary.insert("にほんご", &["日本語"]);
    dictionary.insert("かんじ", &["漢字", "感じ", "幹事"]);
    dictionary.insert("おくr", &["送", "贈"]);
    dictionary.insert("かんがe", &["考"]);
    dictionary.insert("つかt", &["使"]);
    dictionary.insert("ふn", &["踏"]);
    dictionary.insert("かんj", &["感"]);
    dictionary.insert("かk", &["書"]);
    dictionary.insert("まt", &["待"]);
    dictionary.insert("skk", &["SKK", "Simple Kana to Kanji"]);
    dictionary
}

fn engine_with(dictionary: Arc<dyn Dictionary>) -> Engine {
    Engine::new(Arc::new(Config::default()), dictionary)
}

fn engine() -> Engine {
    engine_with(Arc::new(dictionary()))
}

fn behaving(behavior: Behavior, dictionary: Arc<dyn Dictionary>) -> Engine {
    let config = Config {
        behavior,
        ..Config::default()
    };
    Engine::new(Arc::new(config), dictionary)
}

fn feed(engine: &mut Engine, keys: &str) -> String {
    let keys = parse_key_sequence(keys).unwrap();
    keys.iter().map(|key| engine.process_key(key).committed).collect()
}

fn preedit(engine: &Engine) -> String {
    engine.snapshot().preedit.to_string()
}

fn consumes(engine: &Engine, keys: &str) -> Vec<bool> {
    let keys = parse_key_sequence(keys).unwrap();
    keys.iter().map(|key| engine.would_consume(key)).collect()
}

#[track_caller]
fn check(rows: &[Row]) {
    for &(mode, keys, expected_preedit, expected_committed, expected_mode) in rows {
        let mut engine = engine();
        engine.set_mode(mode);
        let committed = feed(&mut engine, keys);
        assert_eq!(
            (preedit(&engine).as_str(), committed.as_str(), engine.snapshot().mode),
            (expected_preedit, expected_committed, expected_mode),
            "{mode:?}: {keys}"
        );
    }
}

#[track_caller]
fn check_steps(steps: &[(&str, &str, &str)]) {
    let mut engine = engine();
    for (index, &(key, expected_preedit, expected_committed)) in steps.iter().enumerate() {
        let committed = feed(&mut engine, key);
        assert_eq!(
            (preedit(&engine).as_str(), committed.as_str()),
            (expected_preedit, expected_committed),
            "step {index}: {key}"
        );
    }
}

#[test]
fn switches_input_modes() {
    check(&[
        (H, "q", "", "", K),
        (H, "C-q", "", "", HK),
        (H, "l", "", "", D),
        (H, "L", "", "", F),
        (K, "q", "", "", H),
        (K, "C-q", "", "", HK),
        (K, "l", "", "", D),
        (HK, "q", "", "", H),
        (HK, "C-q", "", "", H),
        (D, "C-j", "", "", H),
        (F, "C-j", "", "", H),
        (H, "C-j", "", "", H),
        (K, "C-j", "", "", K),
        (H, "n q", "", "ん", K),
        (K, "n l", "", "ン", D),
        (H, "k q", "", "", K),
        (H, "l q l L C-j", "", "", H),
    ]);
}

#[test]
fn types_fullwidth_ascii() {
    check(&[
        (F, "a B 1 SPC ~", "", "ａＢ１\u{3000}～", F),
        (F, "q l L x /", "", "ｑｌＬｘ／", F),
        (F, "RET DEL C-a あ", "", "", F),
    ]);
}

#[test]
fn types_kana() {
    check(&[
        (H, "k", "k", "", H),
        (H, "k a", "", "か", H),
        (H, "k y", "ky", "", H),
        (H, "k y o u", "", "きょう", H),
        (H, "g a k k o u", "", "がっこう", H),
        (H, "h o n n", "", "ほん", H),
        (H, "h o n d a", "", "ほんだ", H),
        (H, "k z a", "", "ざ", H),
        (H, "z l", "", "→", H),
        (H, "z /", "", "・", H),
        (H, "x a", "", "ぁ", H),
        (H, "x t u", "", "っ", H),
        (H, "1 2 !", "", "12!", H),
        (H, "X", "", "X", H),
        (H, "あ", "", "あ", H),
        (K, "t e s u t o", "", "テスト", K),
        (K, "v u", "", "ヴ", K),
        (HK, "g a [ - ] .", "", "ｶﾞ｢ｰ｣｡", HK),
    ]);
}

#[test]
fn handles_pending_romaji() {
    check(&[
        (H, "n SPC", "", "ん ", H),
        (H, "k SPC", "", " ", H),
        (H, "a SPC", "", "あ", H),
        (H, "n RET", "", "ん", H),
        (H, "n C-j", "", "ん", H),
        (H, "k C-g", "", "", H),
        (H, "n ESC", "", "", H),
        (H, "k y DEL", "k", "", H),
        (H, "k y C-h C-h", "", "", H),
        (H, "k Left", "k", "", H),
    ]);
}

#[test]
fn composes_readings() {
    check(&[
        (H, "N", "▽n", "", H),
        (H, "N i", "▽に", "", H),
        (H, "A", "▽あ", "", H),
        (H, "K A", "▽か", "", H),
        (H, "n K a", "▽か", "ん", H),
        (H, "N i h o n g o", "▽にほんご", "", H),
        (H, "K a 1", "▽か1", "", H),
        (H, "K a /", "▽か/", "", H),
        (H, "K a / k a", "▽か/か", "", H),
        (K, "N i h o n g o", "▽ニホンゴ", "", K),
        (HK, "G a", "▽ｶﾞ", "", HK),
        (H, "N i C-j", "", "に", H),
        (H, "N i RET", "", "に", H),
        (H, "N i n C-j", "", "にん", H),
        (H, "N i C-g", "", "", H),
        (H, "N i ESC", "", "", H),
        (H, "N i DEL", "▽", "", H),
        (H, "N i DEL DEL", "", "", H),
        (H, "N i k DEL", "▽に", "", H),
        (H, "N i l", "", "に", D),
        (H, "N i L", "", "に", F),
        (H, "N i Left Home C-c", "▽に", "", H),
    ]);
}

#[test]
fn commits_readings_in_another_kana() {
    check(&[
        (H, "N i q", "", "ニ", H),
        (H, "N i n q", "", "ニン", H),
        (K, "N i q", "", "に", K),
        (HK, "N i q", "", "に", HK),
        (H, "G a C-q", "", "ｶﾞ", H),
        (K, "G a C-q", "", "ｶﾞ", K),
        (HK, "G a C-q", "", "が", HK),
    ]);
}

#[test]
fn converts_without_okurigana() {
    check(&[
        (H, "N i h o n g o SPC", "▼日本語", "", H),
        (K, "N i h o n g o SPC", "▼日本語", "", K),
        (H, "N i h o n g o SPC C-j", "", "日本語", H),
        (H, "N i h o n g o SPC RET", "", "日本語", H),
        (H, "K a n j i SPC", "▼漢字", "", H),
        (H, "K a n j i SPC SPC", "▼感じ", "", H),
        (H, "K a n j i SPC SPC SPC", "▼幹事", "", H),
        (H, "K a n j i SPC SPC x", "▼漢字", "", H),
        (H, "K a n j i SPC x", "▽かんじ", "", H),
        (H, "K a n j i SPC C-g", "▽かんじ", "", H),
        (H, "K a n j i SPC ESC SPC", "▼漢字", "", H),
        (H, "K a n j i SPC Left TAB", "▼漢字", "", H),
        (H, "Z DEL SPC", "▽", "", H),
    ]);
}

#[test]
fn leaves_selection_by_other_keys() {
    check(&[
        (H, "K a n j i SPC k a", "", "漢字か", H),
        (H, "K a n j i SPC N", "▽n", "漢字", H),
        (H, "K a n j i SPC SPC 1", "", "感じ1", H),
        (H, "K a n j i SPC q", "", "漢字", K),
        (H, "K a n j i SPC C-q", "", "漢字", HK),
        (H, "K a n j i SPC l", "", "漢字", D),
        (H, "K a n j i SPC L", "", "漢字", F),
        (H, "K a n j i SPC DEL", "", "漢", H),
        (H, "K a n j i SPC SPC C-h", "", "感", H),
    ]);
}

#[test]
fn converts_with_okurigana() {
    check(&[
        (H, "O k u R", "▽おく*r", "", H),
        (H, "O k u R u", "▼送る", "", H),
        (H, "O k u R u SPC", "▼贈る", "", H),
        (H, "O k u R u C-j", "", "送る", H),
        (H, "O k u R u k", "k", "送る", H),
        (H, "O k u R u C-g", "▽おくる", "", H),
        (H, "O k u R u x", "▽おくる", "", H),
        (H, "O k u R u DEL", "", "送", H),
        (K, "O k u R u", "▼送ル", "", K),
        (K, "O k u R u C-j", "", "送ル", K),
        (H, "K a n g a E", "▼考え", "", H),
        (H, "T u k a T t", "▽つか*っt", "", H),
        (H, "T u k a T t e", "▼使って", "", H),
        (H, "F u N d", "▽ふ*んd", "", H),
        (H, "F u N d a", "▼踏んだ", "", H),
        (H, "K a n J", "▽かん*j", "", H),
        (H, "K a n J i", "▼感じ", "", H),
        (H, "K a n Z i", "▼感じ", "", H),
        (H, "M a T i", "▼待ち", "", H),
        (H, "M a C h i", "▼待ち", "", H),
        (H, "M A T I", "▼待ち", "", H),
        (H, "M A C H I", "▼待ち", "", H),
        (H, "M a T i C-j", "", "待ち", H),
        (K, "M a C h i C-j", "", "待チ", K),
        (H, "K a K .", "▼書。", "", H),
        (H, "K a K 1", "▼書1", "", H),
    ]);
}

#[test]
fn edits_unfinished_okurigana() {
    check(&[
        (H, "O k u R DEL", "▽おく", "", H),
        (H, "O k u R DEL DEL", "▽お", "", H),
        (H, "T u k a T t DEL", "▽つか*っ", "", H),
        (H, "T u k a T t DEL DEL", "▽つか", "", H),
        (H, "T u k a T t DEL t e", "▼使って", "", H),
        (H, "O k u R SPC", "▽おく*r", "", H),
        (H, "O k u R C-j", "", "おく", H),
        (H, "O k u R q", "", "オク", H),
        (H, "O k u R C-g", "", "", H),
        (H, "T u k a T t C-j", "", "つかっ", H),
    ]);
}

#[test]
fn types_abbrev_readings_literally() {
    check(&[
        (H, "/", "▽", "", H),
        (H, "/ s k k", "▽skk", "", H),
        (H, "/ q l L x X Q / K a 1", "▽qlLxXQ/Ka1", "", H),
        (H, "n /", "▽", "ん", H),
        (H, "/ s k k C-j", "", "skk", H),
        (H, "/ s k k RET", "", "skk", H),
        (H, "/ s k k RET k a", "", "skkか", H),
        (H, "/ s k k C-g", "", "", H),
        (H, "/ s k k C-g k a", "", "か", H),
        (H, "/ s k DEL", "▽s", "", H),
        (H, "/ s DEL", "▽", "", H),
        (H, "/ s DEL k a", "▽ka", "", H),
        (H, "/ s DEL DEL", "", "", H),
        (H, "/ s DEL DEL k a", "", "か", H),
        (H, "/ SPC", "▽", "", H),
        (H, "/ SPC k a", "▽ka", "", H),
        (K, "/ k a", "▽ka", "", K),
        (K, "/ k a C-j", "", "ka", K),
        (HK, "/ k a C-j", "", "ka", HK),
    ]);
}

#[test]
fn commits_abbrev_readings_in_fullwidth_ascii() {
    check(&[
        (H, "/ S k k ! C-q", "", "Ｓｋｋ！", H),
        (K, "/ S k k ! C-q", "", "Ｓｋｋ！", K),
        (HK, "/ S k k ! C-q", "", "Ｓｋｋ！", HK),
        (H, "/ C-q", "", "", H),
        (H, "/ s C-q k a", "", "ｓか", H),
    ]);
}

#[test]
fn commits_abbrev_readings_unchanged_by_a_kana_key_that_types_nothing() {
    for mode in [H, K, HK] {
        let mut config = Config::default();
        config.keymap.bind(Key::Tab.into(), Function::ToggleKana);
        let mut engine = Engine::new(Arc::new(config), Arc::new(dictionary()));
        engine.set_mode(mode);
        assert_eq!(feed(&mut engine, "/ s k k TAB"), "skk", "{mode:?}");
        assert_eq!((preedit(&engine).as_str(), engine.snapshot().mode), ("", mode));
    }
}

#[test]
fn converts_abbrev_readings() {
    check(&[
        (H, "/ s k k SPC", "▼SKK", "", H),
        (H, "/ s k k SPC SPC", "▼Simple Kana to Kanji", "", H),
        (H, "/ s k k SPC SPC x", "▼SKK", "", H),
        (H, "/ s k k SPC C-j", "", "SKK", H),
        (H, "/ s k k SPC RET", "", "SKK", H),
        (K, "/ s k k SPC C-j", "", "SKK", K),
        (H, "/ s k k SPC k a", "", "SKKか", H),
        (H, "/ s k k SPC K a", "▽か", "SKK", H),
        (H, "/ s k k SPC /", "▽", "SKK", H),
        (H, "/ s k k SPC / k a", "▽ka", "SKK", H),
        (H, "K a n j i SPC / k a", "▽ka", "漢字", H),
        (H, "/ s k k SPC C-g", "▽skk", "", H),
        (H, "/ s k k SPC C-g q a", "▽skkqa", "", H),
        (H, "/ s k k SPC x q a", "▽skkqa", "", H),
        (H, "/ s k k SPC X Y q a", "▽skkqa", "", H),
    ]);
}

#[test]
fn registers_words_for_abbrev_readings() {
    check(&[
        (H, "/ f o o SPC", "[登録:foo]", "", H),
        (H, "/ f o o SPC k a", "[登録:foo]か", "", H),
        (H, "/ f o o SPC k a RET", "", "か", H),
        (H, "/ f o o SPC k a RET k a", "", "かか", H),
        (H, "/ f o o SPC C-g q a", "▽fooqa", "", H),
        (H, "/ f o o SPC RET q a", "▽fooqa", "", H),
        (H, "/ s k k SPC SPC SPC", "[登録:skk]", "", H),
        (H, "/ s k k SPC SPC SPC C-g", "▼Simple Kana to Kanji", "", H),
        (H, "H o g e SPC / s k", "[登録:ほげ]▽sk", "", H),
        (H, "H o g e SPC / s k RET", "[登録:ほげ]sk", "", H),
        (H, "H o g e SPC / s k k SPC RET RET", "", "SKK", H),
        (H, "/ f o o SPC / b a r SPC", "[登録:foo][登録:bar]", "", H),
    ]);
}

#[test]
fn reports_each_step() {
    check_steps(&[
        ("K", "▽k", ""),
        ("a", "▽か", ""),
        ("K", "▽か*k", ""),
        ("u", "▼書く", ""),
        ("C-j", "", "書く"),
    ]);
    check_steps(&[
        ("K", "▽k", ""),
        ("a", "▽か", ""),
        ("n", "▽かn", ""),
        ("j", "▽かんj", ""),
        ("i", "▽かんじ", ""),
        ("SPC", "▼漢字", ""),
        ("SPC", "▼感じ", ""),
        ("t", "t", "感じ"),
        ("o", "", "と"),
    ]);
}

#[test]
fn passes_keys_through_in_direct_mode() {
    let mut engine = engine();
    engine.set_mode(D);
    assert_eq!(consumes(&engine, "a K q l / RET SPC DEL C-c"), [false; 9]);
    assert_eq!(consumes(&engine, "C-j"), [true]);
}

#[test]
fn consumes_only_text_in_fullwidth_ascii_mode() {
    let mut engine = engine();
    engine.set_mode(F);
    assert_eq!(consumes(&engine, "a ~ SPC C-j"), [true; 4]);
    assert_eq!(consumes(&engine, "RET DEL ESC C-a A-a S-SPC Left あ"), [false; 8]);
}

#[test]
fn consumes_only_meaningful_keys_while_idle() {
    let engine = engine();
    assert_eq!(consumes(&engine, "a K 1 x あ q C-q l L C-j"), [true; 10]);
    assert_eq!(
        consumes(
            &engine,
            "RET C-m DEL C-h ESC C-g SPC S-SPC TAB Left C-c A-x Henkan Muhenkan"
        ),
        [false; 14]
    );
}

fn engine_with_mode_keys() -> Engine {
    let mut config = Config::default();
    config.keymap.bind(Key::Henkan.into(), Function::HiraganaMode);
    config.keymap.bind(Key::Muhenkan.into(), Function::DirectMode);
    Engine::new(Arc::new(config), Arc::new(dictionary()))
}

#[test]
fn selects_a_mode_whatever_the_mode_was() {
    let rows: &[Row] = &[
        (D, "Henkan", "", "", H),
        (F, "Henkan", "", "", H),
        (K, "Henkan", "", "", H),
        (HK, "Henkan", "", "", H),
        (H, "Henkan", "", "", H),
        (D, "Henkan Henkan a", "", "あ", H),
        (K, "K a Henkan", "", "カ", H),
        (K, "K a n j i SPC Henkan", "", "漢字", H),
        (H, "K a Henkan", "▽か", "", H),
        (H, "K a n j i SPC Henkan", "▼漢字", "", H),
        (H, "H o g e SPC l Henkan a", "[登録:ほげ]あ", "", H),
        (D, "Muhenkan", "", "", D),
        (F, "Muhenkan", "", "", D),
        (H, "Muhenkan", "", "", D),
        (K, "Muhenkan", "", "", D),
        (H, "K a Muhenkan", "", "か", D),
        (H, "K a n j i SPC Muhenkan a", "", "漢字", D),
        (H, "/ s k k Muhenkan", "", "skk", D),
        (K, "/ s k k Henkan", "", "skk", H),
        (H, "H o g e SPC L a Muhenkan a", "[登録:ほげ]ａa", "", D),
        (F, "l", "", "ｌ", F),
    ];
    for &(mode, keys, expected_preedit, expected_committed, expected_mode) in rows {
        let mut engine = engine_with_mode_keys();
        engine.set_mode(mode);
        let committed = feed(&mut engine, keys);
        assert_eq!(
            (preedit(&engine).as_str(), committed.as_str(), engine.snapshot().mode),
            (expected_preedit, expected_committed, expected_mode),
            "{mode:?}: {keys}"
        );
    }
}

#[test]
fn consumes_the_keys_that_select_a_mode_even_if_it_is_the_current_one() {
    let mut config = Config::default();
    for (keys, function) in [
        ("Henkan", Function::HiraganaMode),
        ("Muhenkan C-PageUp", Function::DirectMode),
        ("C-l", Function::FullwidthAsciiMode),
    ] {
        for key in parse_key_sequence(keys).unwrap() {
            config.keymap.bind(key, function);
        }
    }
    let mut engine = Engine::new(Arc::new(config), Arc::new(dictionary()));
    assert_eq!(consumes(&engine, "Henkan Muhenkan C-PageUp C-l"), [true; 4]);
    engine.set_mode(F);
    assert_eq!(consumes(&engine, "Henkan Muhenkan C-PageUp C-l"), [true; 4]);
    engine.set_mode(D);
    assert_eq!(consumes(&engine, "Henkan Muhenkan C-PageUp"), [true; 3]);
    assert_eq!(consumes(&engine, "l C-l PageUp"), [false; 3]);
}

#[test]
fn consumes_every_key_while_composing() {
    for keys in ["k", "K a", "O k u R", "K a n j i SPC", "/", "/ s k k"] {
        let mut engine = engine();
        feed(&mut engine, keys);
        assert_eq!(
            consumes(&engine, "a RET C-m DEL C-h ESC C-g SPC S-SPC TAB Left C-c A-x"),
            [true; 13],
            "{keys}"
        );
    }
}

#[test]
fn leaves_state_alone_for_unconsumed_keys() {
    let mut engine = engine();
    for key in parse_key_sequence("RET DEL SPC C-c Left").unwrap() {
        assert_eq!(engine.process_key(&key), ProcessResult::default());
    }
    assert_eq!(preedit(&engine), "");
}

#[test]
fn exposes_structured_preedit_and_candidates() {
    let mut engine = engine();
    assert_eq!(
        engine.snapshot().preedit.conversion,
        Conversion::Normal { pending: String::new() }
    );

    feed(&mut engine, "T u k a T t");
    let snapshot = engine.snapshot();
    assert_eq!(
        snapshot.preedit.conversion,
        Conversion::Composing {
            reading: "つか".to_owned(),
            okuri: Some("っ".to_owned()),
            pending: "t".to_owned(),
            cursor: "つか".len(),
        }
    );
    assert_eq!(snapshot.candidates, None);

    feed(&mut engine, "e");
    assert_eq!(
        engine.snapshot().preedit.conversion,
        Conversion::Selecting {
            candidate: "使".to_owned(),
            okuri: "って".to_owned(),
        }
    );

    feed(&mut engine, "C-j K a n j i SPC SPC");
    let candidates = engine.snapshot().candidates.unwrap();
    let texts: Vec<_> = candidates
        .items
        .iter()
        .map(|candidate| candidate.text.as_str())
        .collect();
    assert_eq!(texts, ["漢字", "感じ", "幹事"]);
    assert_eq!(candidates.selected, 1);
}

#[test]
fn takes_a_new_configuration_in_the_middle_of_a_selection() {
    let mut engine = engine();
    feed(&mut engine, "K a n j i SPC SPC");
    assert_eq!(engine.snapshot().candidates.unwrap().page, None);
    let mut config = Config::default();
    config.candidate_list.inline = 1;
    config.candidate_list.page_size = 1;
    engine.set_config(Arc::new(config));
    assert_eq!(engine.snapshot().candidates.unwrap().page, Some(1..2));
    assert_eq!(feed(&mut engine, "SPC a"), "幹事");
}

#[test]
fn reset_discards_uncommitted_input() {
    for keys in ["k", "K a n", "O k u R", "K a n j i SPC", "H o g e SPC a K a"] {
        let mut engine = engine();
        engine.set_mode(K);
        feed(&mut engine, keys);
        engine.reset();
        let snapshot = engine.snapshot();
        assert_eq!(
            (
                snapshot.preedit.to_string().as_str(),
                snapshot.candidates,
                snapshot.mode
            ),
            ("", None, K),
            "{keys}"
        );
    }
}

type RecordedKey = (String, Option<(char, String)>);
type LookupRow = (InputMode, &'static str, &'static str, Option<(char, &'static str)>);

#[derive(Default)]
struct Recording {
    keys: Mutex<Vec<RecordedKey>>,
}

impl Dictionary for Recording {
    fn lookup(&self, key: &LookupKey<'_>) -> Result<Vec<uyskk_core::Candidate>, DictionaryError> {
        let okuri = key.okuri.map(|okuri| (okuri.consonant, okuri.kana.to_owned()));
        self.keys.lock().unwrap().push((key.stem.to_owned(), okuri));
        Ok(Vec::new())
    }
}

#[test]
fn builds_lookup_keys() {
    let rows: &[LookupRow] = &[
        (H, "N i h o n g o SPC", "にほんご", None),
        (K, "N i h o n g o SPC", "にほんご", None),
        (H, "K a n SPC", "かん", None),
        (H, "K a I", "か", Some(('i', "い"))),
        (H, "O k u R u", "おく", Some(('r', "る"))),
        (K, "O k u R u", "おく", Some(('r', "る"))),
        (H, "K a n g a E", "かんが", Some(('e', "え"))),
        (H, "K a n g a t s E", "かんが", Some(('t', "つぇ"))),
        (H, "T u k a T t e", "つか", Some(('t', "って"))),
        (H, "F u N d a", "ふ", Some(('n', "んだ"))),
        (H, "K a n J i", "かん", Some(('j', "じ"))),
        (H, "K a n Z i", "かん", Some(('j', "じ"))),
        (H, "M a T i", "ま", Some(('t', "ち"))),
        (H, "M a C h i", "ま", Some(('t', "ち"))),
        (H, "M A C H I", "ま", Some(('t', "ち"))),
        (H, "K a F u", "か", Some(('h', "ふ"))),
        (H, "K a S h i", "か", Some(('s', "し"))),
        (H, "K a V u", "か", Some(('v', "ゔ"))),
        (H, "K a K .", "か", Some(('k', "。"))),
        (H, "O k u s S u", "おくっ", Some(('s', "す"))),
        (H, "O k u R k u", "おく", Some(('k', "く"))),
        (H, "A k A", "あ", Some(('k', "か"))),
        (H, "/ s k k SPC", "skk", None),
        (H, "/ G i t H u b SPC", "GitHub", None),
        (K, "/ k a SPC", "ka", None),
    ];
    for &(mode, keys, stem, okuri) in rows {
        let recording = Arc::new(Recording::default());
        let mut engine = engine_with(recording.clone());
        engine.set_mode(mode);
        feed(&mut engine, keys);
        let expected = (
            stem.to_owned(),
            okuri.map(|(consonant, kana)| (consonant, kana.to_owned())),
        );
        assert_eq!(*recording.keys.lock().unwrap(), [expected], "{mode:?}: {keys}");
    }
}

struct Failing;

impl Dictionary for Failing {
    fn lookup(&self, _key: &LookupKey<'_>) -> Result<Vec<uyskk_core::Candidate>, DictionaryError> {
        Err(DictionaryError::new("unavailable"))
    }

    fn complete(&self, _prefix: &str) -> Result<Vec<String>, DictionaryError> {
        Err(DictionaryError::new("unavailable"))
    }
}

#[test]
fn reports_lookup_errors() {
    let mut engine = engine_with(Arc::new(Failing));
    feed(&mut engine, "N i");
    let result = engine.process_key(&"SPC".parse().unwrap());
    assert_eq!(
        result,
        ProcessResult {
            consumed: true,
            committed: String::new(),
            error: Some(DictionaryError::new("unavailable")),
        }
    );
    assert_eq!(preedit(&engine), "▽に");
    feed(&mut engine, "C-g / k SPC a");
    assert_eq!(preedit(&engine), "▽ka");
}

#[test]
fn starts_registration_for_unknown_words_and_after_the_last_candidate() {
    check(&[
        (H, "H o g e SPC", "[登録:ほげ]", "", H),
        (K, "H o g e SPC", "[登録:ほげ]", "", K),
        (H, "K a n SPC", "[登録:かん]", "", H),
        (H, "N SPC", "[登録:ん]", "", H),
        (H, "H o g e R u", "[登録:ほげ*る]", "", H),
        (H, "K a n j i SPC SPC SPC SPC", "[登録:かんじ]", "", H),
        (H, "O k u R u SPC SPC", "[登録:おく*る]", "", H),
        (H, "K a n j i SPC SPC SPC Down Right PageDown", "▼幹事", "", H),
    ]);
}

#[test]
fn composes_the_word_inside_a_registration() {
    check(&[
        (H, "H o g e SPC h o", "[登録:ほげ]ほ", "", H),
        (H, "H o g e SPC h o g", "[登録:ほげ]ほg", "", H),
        (H, "H o g e SPC K a n j i", "[登録:ほげ]▽かんじ", "", H),
        (H, "H o g e SPC K a n j i SPC", "[登録:ほげ]▼漢字", "", H),
        (H, "H o g e SPC K a n j i SPC C-j", "[登録:ほげ]漢字", "", H),
        (H, "H o g e SPC K a n j i SPC RET", "[登録:ほげ]漢字", "", H),
        (H, "H o g e SPC K a n j i SPC k a", "[登録:ほげ]漢字か", "", H),
        (H, "H o g e SPC K a n j i C-g", "[登録:ほげ]", "", H),
        (H, "H o g e SPC a SPC i", "[登録:ほげ]あ い", "", H),
        (H, "H o g e SPC a i DEL", "[登録:ほげ]あ", "", H),
        (H, "H o g e SPC a k DEL DEL DEL", "[登録:ほげ]", "", H),
        (H, "H o g e SPC a C-j", "[登録:ほげ]あ", "", H),
        (H, "H o g e SPC q a", "[登録:ほげ]ア", "", K),
        (H, "H o g e SPC l R u s t SPC 1", "[登録:ほげ]Rust 1", "", D),
        (H, "H o g e SPC l a b DEL", "[登録:ほげ]a", "", D),
        (H, "H o g e SPC l a C-j i", "[登録:ほげ]aい", "", H),
        (H, "H o g e SPC L a SPC DEL 1", "[登録:ほげ]ａ１", "", F),
    ]);
}

#[test]
fn commits_the_registered_word() {
    check(&[
        (H, "H o g e SPC K a n j i SPC RET RET", "", "漢字", H),
        (H, "H o g e SPC K a n j i SPC k a RET", "", "漢字か", H),
        (H, "H o g e SPC h o g e RET", "", "ほげ", H),
        (H, "H o g e R u K a n j i SPC C-j RET", "", "漢字る", H),
        (K, "H o g e R u K a n j i SPC C-j RET", "", "漢字ル", K),
        (H, "K a n j i SPC SPC SPC SPC k a RET", "", "か", H),
        (H, "H o g e SPC k a n RET", "[登録:ほげ]かん", "", H),
        (H, "H o g e SPC k a n RET RET", "", "かん", H),
        (H, "O k u R u SPC SPC o RET", "", "おる", H),
        (H, "H o g e SPC q h o g e RET", "", "ホゲ", H),
        (H, "H o g e SPC l R u s t RET", "", "Rust", H),
        (H, "H o g e SPC L a RET", "", "ａ", H),
        (K, "H o g e SPC C-q a RET", "", "ｱ", K),
        (H, "H o g e SPC a RET a", "", "ああ", H),
    ]);
}

#[test]
fn leaves_a_registration_without_a_word() {
    check(&[
        (H, "H o g e SPC C-g", "▽ほげ", "", H),
        (H, "H o g e SPC RET", "▽ほげ", "", H),
        (H, "H o g e SPC a C-g", "▽ほげ", "", H),
        (H, "H o g e SPC a DEL RET", "▽ほげ", "", H),
        (H, "H o g e R u C-g", "▽ほげる", "", H),
        (H, "H o g e SPC l C-g", "▽ほげ", "", H),
        (H, "H o g e SPC q RET", "▽ほげ", "", H),
        (H, "H o g e SPC SPC SPC RET", "▽ほげ", "", H),
        (H, "H o g e SPC L SPC RET", "▽ほげ", "", H),
        (H, "H o g e SPC F u g a SPC SPC RET", "[登録:ほげ]▽ふが", "", H),
        (H, "K a n j i SPC SPC SPC SPC SPC RET", "▼幹事", "", H),
        (H, "H o g e SPC C-g C-g", "", "", H),
        (H, "K a n j i SPC SPC SPC SPC C-g", "▼幹事", "", H),
        (H, "K a n j i SPC SPC SPC SPC RET x", "▼感じ", "", H),
        (H, "K a n j i SPC SPC SPC SPC a C-g C-j", "", "幹事", H),
    ]);
}

#[test]
fn keeps_a_registration_whose_word_has_whitespace_around_it() {
    check(&[
        (H, "H o g e SPC a SPC RET", "[登録:ほげ]あ ", "", H),
        (H, "H o g e SPC SPC a RET", "[登録:ほげ] あ", "", H),
        (H, "H o g e SPC L a SPC RET", "[登録:ほげ]ａ　", "", F),
        (H, "H o g e SPC a SPC RET DEL RET", "", "あ", H),
        (H, "H o g e SPC a SPC RET C-g", "▽ほげ", "", H),
        (
            H,
            "H o g e SPC F u g a SPC a SPC RET",
            "[登録:ほげ][登録:ふが]あ ",
            "",
            H,
        ),
    ]);
}

#[test]
fn nests_registrations() {
    check(&[
        (H, "H o g e SPC F u g a SPC", "[登録:ほげ][登録:ふが]", "", H),
        (H, "H o g e SPC a F u g a SPC i", "[登録:ほげ]あ[登録:ふが]い", "", H),
        (
            H,
            "H o g e SPC a F u g a SPC K a n j i SPC",
            "[登録:ほげ]あ[登録:ふが]▼漢字",
            "",
            H,
        ),
        (
            H,
            "H o g e SPC a F u g a SPC K a n j i SPC C-j RET",
            "[登録:ほげ]あ漢字",
            "",
            H,
        ),
        (
            H,
            "H o g e SPC a F u g a SPC K a n j i SPC C-j RET RET",
            "",
            "あ漢字",
            H,
        ),
        (H, "H o g e SPC a F u g a SPC C-g", "[登録:ほげ]あ▽ふが", "", H),
        (H, "H o g e SPC a F u g a SPC C-g C-g C-g", "▽ほげ", "", H),
        (H, "H o g e SPC F u g a R u i RET", "[登録:ほげ]いる", "", H),
    ]);
}

#[test]
fn consumes_every_key_while_registering() {
    let keys = "a RET SPC DEL C-g C-c Left TAB ESC A-x あ";
    for prefix in [
        "H o g e SPC",
        "H o g e SPC a",
        "H o g e SPC l",
        "H o g e SPC L",
        "H o g e SPC q",
    ] {
        let mut engine = engine();
        feed(&mut engine, prefix);
        assert_eq!(consumes(&engine, keys), [true; 11], "{prefix}");
    }
    let mut engine = engine();
    assert_eq!(feed(&mut engine, "H o g e SPC l Left C-c TAB A-x あ a"), "");
    assert_eq!(preedit(&engine), "[登録:ほげ]a");
}

#[test]
fn exposes_the_registrations() {
    let mut engine = engine();
    feed(&mut engine, "H o g e R u a K a n j i SPC");
    let preedit = engine.snapshot().preedit;
    let expected = uyskk_core::Registering {
        reading: "ほげ".to_owned(),
        okuri: Some("る".to_owned()),
        text: "あ".to_owned(),
    };
    assert_eq!(preedit.registrations, [expected]);
    assert_eq!(
        preedit.conversion,
        Conversion::Selecting {
            candidate: "漢字".to_owned(),
            okuri: String::new(),
        }
    );
}

#[test]
fn pastes_text_into_the_reading_and_the_word() {
    let rows = [
        ("K a", "漢字", "▽か漢字", ""),
        ("K a n", "じ", "▽かんじ", ""),
        ("O k u R", "る", "▽おく*r", ""),
        ("/ s", "kk", "▽skk", ""),
        ("K a n j i SPC", "です", "", "漢字です"),
        ("K a n j i SPC X", "です", "▼漢字[削除?(Y/n)]", ""),
        ("K a n j i SPC", "\r\n", "▼漢字", ""),
        ("k", "x", "", "x"),
        ("H o g e SPC", "補\r\n下\t", "[登録:ほげ]補下", ""),
        ("H o g e SPC K a", "ん", "[登録:ほげ]▽かん", ""),
        ("H o g e SPC K a n j i SPC", "x", "[登録:ほげ]漢字x", ""),
        ("H o g e SPC l", "abc", "[登録:ほげ]abc", ""),
        ("H o g e SPC F u g a SPC", "x", "[登録:ほげ][登録:ふが]x", ""),
    ];
    for (keys, text, expected, committed) in rows {
        let mut engine = engine();
        feed(&mut engine, keys);
        let result = engine.paste(text);
        assert!(result.consumed, "{keys}");
        assert_eq!(
            (preedit(&engine).as_str(), result.committed.as_str()),
            (expected, committed),
            "{keys}"
        );
    }
    let mut engine = engine();
    assert_eq!(engine.paste("abc"), ProcessResult::default());
    assert_eq!(preedit(&engine), "");
    feed(&mut engine, "H o g e SPC");
    engine.paste("補下");
    assert_eq!(feed(&mut engine, "RET"), "補下");
}

#[test]
fn asks_for_the_clipboard_only_while_composing() {
    let paste = parse_key_sequence("C-v").unwrap().remove(0);
    let rows = [
        ("", false),
        ("l", false),
        ("K a", true),
        ("k", true),
        ("K a n j i SPC", true),
        ("K a n j i SPC X", false),
        ("H o g e SPC", true),
        ("H o g e SPC l", true),
        ("H o g e SPC L", true),
    ];
    for (keys, expected) in rows {
        let mut engine = engine();
        feed(&mut engine, keys);
        assert_eq!(engine.pastes(&paste), expected, "{keys}");
        assert!(!engine.pastes(&parse_key_sequence("v").unwrap()[0]), "{keys}");
        let before = preedit(&engine);
        let result = engine.process_key(&paste);
        assert_eq!(result.consumed, !keys.is_empty() && keys != "l", "{keys}");
        assert_eq!(result.committed, "", "{keys}");
        if expected {
            assert_eq!(preedit(&engine), before, "{keys}");
        }
    }
}

#[test]
fn learns_the_candidate_that_a_paste_commits() {
    let dictionary = Arc::new(Learning::default());
    let mut engine = engine_with(dictionary.clone());
    feed(&mut engine, "K a n j i SPC SPC");
    assert_eq!(engine.paste("です").committed, "感じです");
    assert_eq!(*dictionary.learned.lock().unwrap(), ["かんじ 感じ"]);
}

#[derive(Default)]
struct Learning {
    learned: Mutex<Vec<String>>,
    fails: bool,
}

impl Dictionary for Learning {
    fn lookup(&self, key: &LookupKey<'_>) -> Result<Vec<uyskk_core::Candidate>, DictionaryError> {
        dictionary().lookup(key)
    }

    fn learn(&self, key: &LookupKey<'_>, candidate: &uyskk_core::Candidate) -> Result<(), DictionaryError> {
        self.record("", key, candidate)
    }

    fn forget(&self, key: &LookupKey<'_>, candidate: &uyskk_core::Candidate) -> Result<(), DictionaryError> {
        self.record("forget ", key, candidate)
    }
}

impl Learning {
    fn record(
        &self,
        what: &str,
        key: &LookupKey<'_>,
        candidate: &uyskk_core::Candidate,
    ) -> Result<(), DictionaryError> {
        let okuri = key
            .okuri
            .map_or(String::new(), |okuri| format!("{}[{}]", okuri.consonant, okuri.kana));
        let learned = format!("{what}{}{okuri} {}", key.stem, candidate.text);
        self.learned.lock().unwrap().push(learned);
        if self.fails {
            Err(DictionaryError::new("read-only"))
        } else {
            Ok(())
        }
    }
}

#[test]
fn learns_the_candidate_that_is_committed() {
    let rows = [
        ("K a n j i SPC C-j", "かんじ 漢字"),
        ("K a n j i SPC SPC RET", "かんじ 感じ"),
        ("K a n j i SPC SPC a", "かんじ 感じ"),
        ("K a n j i SPC SPC SPC q", "かんじ 幹事"),
        ("K a n j i SPC l", "かんじ 漢字"),
        ("K a n j i SPC SPC DEL", "かんじ 感じ"),
        ("O k u R i SPC a", "おくr[り] 贈"),
        ("K a n g a E r u", "かんがe[え] 考"),
        ("M a T t e C-j", "まt[って] 待"),
        ("/ s k k SPC C-j", "skk SKK"),
        ("/ s k k SPC SPC /", "skk Simple Kana to Kanji"),
    ];
    for (keys, expected) in rows {
        let dictionary = Arc::new(Learning::default());
        let mut engine = engine_with(dictionary.clone());
        feed(&mut engine, keys);
        assert_eq!(*dictionary.learned.lock().unwrap(), [expected], "{keys}");
    }
}

#[test]
fn learns_nothing_without_a_commit_from_selection() {
    for keys in [
        "K a n j i SPC C-g",
        "K a n j i SPC x",
        "K a n j i C-j",
        "K a n j i SPC",
        "a i",
    ] {
        let dictionary = Arc::new(Learning::default());
        let mut engine = engine_with(dictionary.clone());
        feed(&mut engine, keys);
        engine.reset();
        assert!(dictionary.learned.lock().unwrap().is_empty(), "{keys}");
    }
}

#[test]
fn tells_the_dictionary_nothing_while_learning_is_off() {
    let rows = [
        ("K a n j i SPC SPC C-j", "感じ"),
        ("H o g e SPC h o g e RET", "ほげ"),
        ("K a n j i SPC SPC X Y C-j", "かんじ"),
    ];
    for (keys, committed) in rows {
        let dictionary = Arc::new(Learning::default());
        let mut engine = engine_with(dictionary.clone());
        engine.set_learning(false);
        assert_eq!(feed(&mut engine, keys), committed, "{keys}");
        assert!(dictionary.learned.lock().unwrap().is_empty(), "{keys}");
        engine.set_learning(true);
        feed(&mut engine, "K a n j i SPC C-j");
        assert_eq!(*dictionary.learned.lock().unwrap(), ["かんじ 漢字"], "{keys}");
    }
}

#[test]
fn learns_the_registered_word_for_the_key_that_started_it() {
    let rows: &[(&str, &[&str])] = &[
        ("H o g e SPC h o g e RET", &["ほげ ほげ"]),
        ("H o g e SPC K a n j i SPC SPC RET RET", &["かんじ 感じ", "ほげ 感じ"]),
        ("H o g e R u a RET", &["ほげr[る] あ"]),
        ("K a n j i SPC SPC SPC SPC l k RET", &["かんじ k"]),
        ("H o g e SPC F u g a SPC a RET i RET", &["ふが あ", "ほげ あい"]),
        ("/ f o o SPC a RET", &["foo あ"]),
        ("H o g e SPC a C-g", &[]),
        ("H o g e SPC RET", &[]),
        ("H o g e SPC SPC RET", &[]),
        ("H o g e SPC L SPC SPC RET", &[]),
        ("H o g e SPC a SPC i RET", &["ほげ あ い"]),
        ("H o g e SPC a SPC RET", &[]),
        ("H o g e SPC SPC a RET", &[]),
        ("H o g e SPC a SPC RET DEL RET", &["ほげ あ"]),
    ];
    for &(keys, expected) in rows {
        let dictionary = Arc::new(Learning::default());
        let mut engine = engine_with(dictionary.clone());
        feed(&mut engine, keys);
        assert_eq!(*dictionary.learned.lock().unwrap(), expected, "{keys}");
    }
}

#[test]
fn commits_the_registered_word_even_when_learning_fails() {
    let dictionary = Arc::new(Learning {
        fails: true,
        ..Default::default()
    });
    let mut engine = engine_with(dictionary);
    feed(&mut engine, "H o g e SPC a");
    let result = engine.process_key(&parse_key_sequence("RET").unwrap()[0]);
    assert_eq!(result.committed, "あ");
    assert_eq!(result.error, Some(DictionaryError::new("read-only")));
    assert_eq!(preedit(&engine), "");
}

#[test]
fn asks_before_it_forgets_a_candidate() {
    check(&[
        (H, "K a n j i SPC SPC X", "▼感じ[削除?(Y/n)]", "", H),
        (H, "O k u R u X", "▼送る[削除?(Y/n)]", "", H),
        (H, "K a n j i SPC SPC X Y", "▽かんじ", "", H),
        (H, "O k u R u X Y", "▽おくる", "", H),
        (H, "K a n j i SPC SPC X n", "▼感じ", "", H),
        (H, "K a n j i SPC SPC X y", "▼感じ", "", H),
        (H, "K a n j i SPC SPC X C-g", "▼感じ", "", H),
        (H, "K a n j i SPC SPC X RET", "▼感じ", "", H),
        (H, "K a n j i SPC SPC X X", "▼感じ", "", H),
        (H, "K a n j i SPC SPC X a C-j", "", "感じ", H),
        (H, "K a n j i X", "▽かんじX", "", H),
        (H, "X", "", "X", H),
        (H, "H o g e SPC K a n j i SPC X Y", "[登録:ほげ]▽かんじ", "", H),
    ]);
    let mut engine = engine();
    feed(&mut engine, "K a n j i SPC X");
    assert_eq!(consumes(&engine, "Y n a RET C-c Left あ"), [true; 7]);
    assert_eq!(engine.snapshot().candidates.unwrap().selected, 0);
}

#[test]
fn forgets_the_candidate_only_after_a_yes() {
    let rows: &[(&str, &[&str])] = &[
        ("K a n j i SPC SPC X Y", &["forget かんじ 感じ"]),
        ("O k u R u SPC X Y", &["forget おくr[る] 贈"]),
        ("K a n j i SPC SPC X n", &[]),
        ("K a n j i SPC SPC X n C-j", &["かんじ 感じ"]),
    ];
    for &(keys, expected) in rows {
        let dictionary = Arc::new(Learning::default());
        let mut engine = engine_with(dictionary.clone());
        feed(&mut engine, keys);
        assert_eq!(*dictionary.learned.lock().unwrap(), expected, "{keys}");
    }
    let dictionary = Arc::new(Learning {
        fails: true,
        ..Default::default()
    });
    let mut engine = engine_with(dictionary);
    feed(&mut engine, "K a n j i SPC X");
    let result = engine.process_key(&parse_key_sequence("Y").unwrap()[0]);
    assert_eq!(result.error, Some(DictionaryError::new("read-only")));
    assert_eq!(preedit(&engine), "▽かんじ");
}

#[test]
fn commits_even_when_learning_fails() {
    let dictionary = Arc::new(Learning {
        fails: true,
        ..Default::default()
    });
    let mut engine = engine_with(dictionary);
    feed(&mut engine, "K a n j i SPC");
    let result = engine.process_key(&parse_key_sequence("C-j").unwrap()[0]);
    assert_eq!(result.committed, "漢字");
    assert_eq!(result.error, Some(DictionaryError::new("read-only")));
    assert_eq!(preedit(&engine), "");
}

#[test]
fn keeps_invariants_for_random_key_sequences() {
    let keys = parse_key_sequence(
        "a i u e o k s t n h m y r w g z d b p x K S T N A I O R J q l L X Q 1 , . - [ ; ' / あ \
         C-q C-j C-g C-h C-m C-c C-v A-x RET SPC S-SPC DEL ESC TAB S-TAB Left Right Home End C-a C-e Delete Y Henkan Muhenkan",
    )
    .unwrap();
    let switched = Behavior {
        auto_start_conversion: vec!["お".to_owned(), "、".to_owned()],
        commit_unique_candidate: true,
        backspace_in_selection: SelectionBackspace::Previous,
        delete_okuri_on_cancel: true,
    };
    for mut engine in [engine_with_mode_keys(), behaving(switched, Arc::new(dictionary()))] {
        let mut seed = 0x2545_f491_4f6c_dd1d_u64;
        for _ in 0..50_000 {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            let key = &keys[(seed % keys.len() as u64) as usize];

            let before = (preedit(&engine), engine.snapshot().mode);
            let expected = engine.would_consume(key);
            let result = engine.process_key(key);
            assert_eq!(result.consumed, expected, "{key:?}");
            if !result.consumed {
                assert_eq!(result, ProcessResult::default(), "{key:?}");
                assert_eq!((preedit(&engine), engine.snapshot().mode), before, "{key:?}");
            }
            if let Some(candidates) = engine.snapshot().candidates {
                assert!(candidates.selected < candidates.items.len());
            }
        }
    }
}

fn listing_engine() -> Engine {
    let names: Vec<String> = (1..=20).map(|number| format!("候{number}")).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let mut dictionary = dictionary();
    dictionary.insert("こう", &names);
    engine_with(Arc::new(dictionary))
}

fn check_listing_steps(steps: &[(&str, &str)]) {
    let mut engine = listing_engine();
    for (index, &(keys, expected)) in steps.iter().enumerate() {
        assert_eq!(feed(&mut engine, keys), "", "step {index}: {keys}");
        assert_eq!(preedit(&engine), expected, "step {index}: {keys}");
    }
}

#[test]
fn moves_through_candidates_by_row_and_page() {
    check_listing_steps(&[
        ("K o u Down Up PageDown", "▽こう"),
        ("SPC", "▼候1"),
        ("PageDown", "▼候5"),
        ("PageDown", "▼候12"),
        ("Right", "▼候19"),
        ("PageDown", "▼候19"),
        ("Down", "▼候20"),
        ("Down", "▼候20"),
        ("PageUp", "▼候12"),
        ("Left", "▼候5"),
        ("PageUp", "▼候4"),
        ("PageUp", "▼候4"),
        ("Up", "▼候3"),
        ("Down", "▼候4"),
        ("Up Up Up", "▼候1"),
        ("Up", "▼候1"),
    ]);
}

#[test]
fn pages_with_the_candidate_keys_once_the_list_is_shown() {
    check_listing_steps(&[
        ("K o u SPC SPC SPC SPC", "▼候4"),
        ("SPC", "▼候5"),
        ("SPC", "▼候12"),
        ("Down", "▼候13"),
        ("SPC", "▼候19"),
        ("SPC", "[登録:こう]"),
        ("C-g", "▼候19"),
        ("Down Down PageDown Right", "▼候20"),
        ("PageUp PageDown", "▼候19"),
        ("x", "▼候12"),
        ("x", "▼候5"),
        ("x", "▼候4"),
        ("x", "▼候3"),
        ("x x x", "▽こう"),
    ]);
}

#[test]
fn leaves_a_list_without_inline_candidates_by_the_previous_key() {
    let mut config = Config::default();
    config.candidate_list.inline = 0;
    let names: Vec<String> = (1..=9).map(|number| format!("候{number}")).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let mut dictionary = dictionary();
    dictionary.insert("こう", &names);
    let mut engine = Engine::new(Arc::new(config), Arc::new(dictionary));

    feed(&mut engine, "K o u SPC SPC");
    assert_eq!(preedit(&engine), "▼候8");
    feed(&mut engine, "x");
    assert_eq!(preedit(&engine), "▼候1");
    assert_eq!(feed(&mut engine, "d"), "候3");
    feed(&mut engine, "K o u SPC x");
    assert_eq!(preedit(&engine), "▽こう");
}

#[test]
fn selects_listed_candidates_by_label() {
    let rows = [
        ("SPC SPC SPC a", "候4あ", ""),
        ("SPC SPC SPC SPC a", "候5", ""),
        ("SPC SPC SPC SPC l", "候11", ""),
        ("SPC SPC SPC SPC 3", "候7", ""),
        ("SPC SPC SPC SPC Down Down d", "候7", ""),
        ("SPC SPC SPC SPC SPC d", "候14", ""),
        ("SPC SPC SPC SPC 8", "候58", ""),
        ("SPC SPC SPC SPC PageDown j k", "候16", "k"),
        ("PageDown PageDown PageDown s", "候20", ""),
        ("PageDown PageDown PageDown d l 7", "", "▼候19"),
        ("PageDown PageDown PageDown C-j", "候19", ""),
    ];
    for (keys, expected_committed, expected_preedit) in rows {
        let mut engine = listing_engine();
        feed(&mut engine, "K o u SPC");
        let committed = feed(&mut engine, keys);
        assert_eq!(
            (committed.as_str(), preedit(&engine).as_str(), engine.snapshot().mode),
            (expected_committed, expected_preedit, H),
            "{keys}"
        );
    }
}

#[test]
fn takes_the_choice_of_whoever_draws_the_list() {
    let rows: &[(&str, &[Choice], &str, &str)] = &[
        ("SPC SPC SPC SPC", &[Choice::Row(2)], "", "▼候7"),
        ("SPC SPC SPC SPC", &[Choice::Row(6), Choice::Row(0)], "", "▼候5"),
        ("SPC SPC SPC SPC", &[Choice::Row(2), Choice::Commit], "候7", ""),
        ("SPC SPC SPC SPC", &[Choice::Commit], "候5", ""),
        ("SPC SPC SPC SPC", &[Choice::Row(2), Choice::Cancel], "", "▽こう"),
        ("PageDown PageDown PageDown", &[Choice::Row(1)], "", "▼候20"),
        ("SPC SPC SPC SPC Down", &[Choice::NextPage], "", "▼候12"),
        ("SPC SPC SPC SPC SPC", &[Choice::PreviousPage], "", "▼候5"),
        ("SPC SPC SPC SPC", &[Choice::PreviousPage], "", "▼候4"),
        ("PageDown PageDown PageDown", &[Choice::NextPage], "", "▼候19"),
    ];
    for &(keys, choices, expected_committed, expected_preedit) in rows {
        let mut engine = listing_engine();
        feed(&mut engine, "K o u SPC");
        feed(&mut engine, keys);
        let mut committed = String::new();
        for &choice in choices {
            let result = engine.choose(choice);
            assert!(result.consumed, "{keys} {choice:?}");
            committed.push_str(&result.committed);
        }
        assert_eq!(
            (committed.as_str(), preedit(&engine).as_str()),
            (expected_committed, expected_preedit),
            "{keys} {choices:?}"
        );
    }
}

#[test]
fn takes_no_choice_without_a_page_or_a_row_for_it() {
    let rows = [
        ("", Choice::Commit),
        ("K o u", Choice::Cancel),
        ("K o u SPC SPC SPC SPC", Choice::Row(0)),
        ("K o u SPC SPC SPC SPC", Choice::Commit),
        ("K o u SPC SPC SPC SPC SPC", Choice::Row(7)),
        ("K o u SPC SPC SPC SPC SPC", Choice::Row(usize::MAX)),
        ("K o u SPC PageDown PageDown PageDown", Choice::Row(2)),
        ("K o u SPC SPC SPC SPC SPC X", Choice::Commit),
        ("K o u SPC", Choice::NextPage),
    ];
    for (keys, choice) in rows {
        let mut engine = listing_engine();
        feed(&mut engine, keys);
        let before = preedit(&engine);
        assert_eq!(engine.choose(choice), ProcessResult::default(), "{keys} {choice:?}");
        assert_eq!(preedit(&engine), before, "{keys} {choice:?}");
    }
}

#[test]
fn adds_the_chosen_candidate_to_the_word_being_registered() {
    let dictionary = Arc::new(Learning::default());
    let mut engine = engine_with(dictionary.clone());
    feed(&mut engine, "H o g e SPC K a n j i SPC SPC SPC");
    let mut config = Config::default();
    config.candidate_list.inline = 0;
    engine.set_config(Arc::new(config));
    assert_eq!(engine.choose(Choice::Row(1)).committed, "");
    assert_eq!(engine.choose(Choice::Commit).committed, "");
    assert_eq!(preedit(&engine), "[登録:ほげ]感じ");
    assert_eq!(*dictionary.learned.lock().unwrap(), ["かんじ 感じ"]);
}

#[test]
fn consumes_labels_without_a_row() {
    let mut engine = listing_engine();
    feed(&mut engine, "K o u SPC PageDown PageDown PageDown");
    assert_eq!(consumes(&engine, "a s d l 1 7 8 PageDown Left"), [true; 9]);
}

#[test]
fn exposes_the_listed_page() {
    let mut engine = listing_engine();
    feed(&mut engine, "K o u SPC SPC SPC SPC");
    assert_eq!(engine.snapshot().candidates.unwrap().page, None);

    feed(&mut engine, "SPC");
    let snapshot = engine.snapshot();
    let candidates = snapshot.candidates.unwrap();
    assert_eq!(candidates.selected, 4);
    assert_eq!(candidates.page, Some(4..11));
    assert_eq!(candidates.labels, "asdfjkl");

    feed(&mut engine, "PageDown PageDown Down");
    let snapshot = engine.snapshot();
    let candidates = snapshot.candidates.unwrap();
    assert_eq!(candidates.selected, 19);
    assert_eq!(candidates.page, Some(18..20));
}

fn completing_engine() -> Engine {
    let mut dictionary = dictionary();
    dictionary.insert("かんたん", &["簡単"]);
    dictionary.insert("かんり", &["管理"]);
    dictionary.insert("sks", &["SKS"]);
    engine_with(Arc::new(dictionary))
}

#[test]
fn completes_readings_in_a_ring() {
    let mut engine = completing_engine();
    let steps = [
        ("K a n", "▽かn"),
        ("TAB", "▽かんじ"),
        ("TAB", "▽かんたん"),
        (".", "▽かんり"),
        ("TAB", "▽かん"),
        ("TAB", "▽かんじ"),
        (",", "▽かん"),
        ("S-TAB", "▽かんり"),
        ("SPC", "▼管理"),
    ];
    for (keys, expected) in steps {
        assert_eq!(feed(&mut engine, keys), "", "{keys}");
        assert_eq!(preedit(&engine), expected, "{keys}");
    }
}

#[test]
fn ends_a_completion_at_any_other_key() {
    let rows: &[(InputMode, &str, &str, &str)] = &[
        (H, "K a n TAB RET", "", "かんじ"),
        (H, "K a n TAB a", "▽かんじあ", ""),
        (H, "K a n TAB a .", "▽かんじあ。", ""),
        (H, "K a n TAB a TAB", "▽かんじあ", ""),
        (H, "K a n TAB DEL .", "▽かん。", ""),
        (H, "K a n TAB R u", "[登録:かんじ*る]", ""),
        (H, "K a n TAB C-g", "", ""),
        (H, "K a n TAB q", "", "カンジ"),
        (H, "K a n TAB , a", "▽かんあ", ""),
        (K, "K a n TAB", "▽カンジ", ""),
        (H, "/ s k TAB", "▽skk", ""),
        (H, "/ s k TAB .", "▽sks", ""),
        (H, "/ s k TAB . .", "▽sk", ""),
        (H, "/ s k TAB a .", "▽skka.", ""),
        (H, "/ s k .", "▽sk.", ""),
        (H, "M a TAB", "▽ま", ""),
        (H, "M a .", "▽ま。", ""),
        (H, "M a ,", "▽ま、", ""),
        (H, "K a n J TAB", "▽かん*j", ""),
        (H, "K a n Left TAB", "▽かんじ", ""),
        (H, "K a n TAB Left .", "▽かん。じ", ""),
        (H, "K a n j i SPC TAB", "▼漢字", ""),
        (H, "TAB .", "", "。"),
        (H, "H o g e SPC K a n TAB RET", "[登録:ほげ]かんじ", ""),
    ];
    for &(mode, keys, expected_preedit, expected_committed) in rows {
        let mut engine = completing_engine();
        engine.set_mode(mode);
        let committed = feed(&mut engine, keys);
        assert_eq!(
            (preedit(&engine).as_str(), committed.as_str()),
            (expected_preedit, expected_committed),
            "{mode:?}: {keys}"
        );
    }
}

#[test]
fn completes_only_while_composing_a_reading() {
    let engine = completing_engine();
    assert_eq!(consumes(&engine, "TAB S-TAB"), [false, false]);
    assert_eq!(consumes(&engine, ". ,"), [true, true]);
    let mut engine = completing_engine();
    feed(&mut engine, "K a n");
    assert_eq!(consumes(&engine, "TAB S-TAB"), [true, true]);
}

#[test]
fn reports_completion_errors() {
    let mut engine = engine_with(Arc::new(Failing));
    feed(&mut engine, "K a n");
    let result = engine.process_key(&"TAB".parse().unwrap());
    assert_eq!(result.error, Some(DictionaryError::new("unavailable")));
    assert_eq!(preedit(&engine), "▽かん");
    assert_eq!(feed(&mut engine, ". RET"), "かん。");
}

fn with_caret(engine: &Engine) -> String {
    let preedit = engine.snapshot().preedit;
    let mut text = preedit.to_string();
    text.insert(preedit.cursor(), '|');
    text
}

#[test]
fn moves_the_cursor_in_a_reading() {
    let rows: &[(InputMode, &str, &str, &str)] = &[
        (H, "K a n j i", "▽かんじ|", ""),
        (H, "K a n j i Left", "▽かん|じ", ""),
        (H, "K a n j i C-b C-b a", "▽かあ|んじ", ""),
        (H, "K a n j i C-a", "▽|かんじ", ""),
        (H, "K a n j i Home Right", "▽か|んじ", ""),
        (H, "K a n j i Home Left", "▽|かんじ", ""),
        (H, "K a n j i Home C-e", "▽かんじ|", ""),
        (H, "K a n j i Home End", "▽かんじ|", ""),
        (H, "K a n j i Left C-f Right", "▽かんじ|", ""),
        (H, "K a n j i Left k", "▽かんk|じ", ""),
        (H, "K a n j i Left k a", "▽かんか|じ", ""),
        (H, "K a n j i Left K a", "▽かんか|じ", ""),
        (H, "K a n j i Left DEL", "▽か|じ", ""),
        (H, "K a n j i Home DEL", "▽|かんじ", ""),
        (H, "K a n j i Left SPC", "▼漢字|", ""),
        (H, "K a n j i Left RET", "|", "かんじ"),
        (H, "K a n j i Left q", "|", "カンジ"),
        (H, "K a n j i Left C-g", "|", ""),
        (H, "K a n Left", "▽か|ん", ""),
        (H, "K a k Left", "▽|か", ""),
        (H, "K a n J Left", "▽かん*j|", ""),
        (H, "K a n j i SPC x Left", "▽かん|じ", ""),
        (H, "K a n j i Left SPC C-g", "▽かんじ|", ""),
        (K, "K a n j i Left", "▽カン|ジ", ""),
        (HK, "G a k k o u Left", "▽ｶﾞｯｺ|ｳ", ""),
        (H, "/ s k k Left x", "▽skx|k", ""),
        (H, "H o g e SPC K a n j i Left", "[登録:ほげ]▽かん|じ", ""),
        (H, "H o g e SPC k", "[登録:ほげ]k|", ""),
    ];
    for &(mode, keys, expected_preedit, expected_committed) in rows {
        let mut engine = engine();
        engine.set_mode(mode);
        let committed = feed(&mut engine, keys);
        assert_eq!(
            (with_caret(&engine).as_str(), committed.as_str()),
            (expected_preedit, expected_committed),
            "{mode:?}: {keys}"
        );
    }
}

#[test]
fn leaves_the_cursor_keys_to_the_application_while_idle() {
    let engine = engine();
    assert_eq!(consumes(&engine, "Left Right Home End"), [false; 4]);
    assert_eq!(consumes(&engine, "C-b C-f C-a C-e"), [false; 4]);
}

fn affix_engine() -> Engine {
    let mut dictionary = dictionary();
    dictionary.insert("ちょう>", &["超"]);
    dictionary.insert(">し", &["氏"]);
    dictionary.insert("おおがた", &["大型"]);
    dictionary.insert("かねだ", &["金田"]);
    engine_with(Arc::new(dictionary))
}

#[test]
fn converts_prefixes_and_suffixes() {
    let rows: &[(InputMode, &str, &str, &str)] = &[
        (H, "C h o u >", "▼超", ""),
        (H, "C h o u > C-j", "", "超"),
        (H, "C h o u > O o g a t a SPC", "▼大型", "超"),
        (H, "C h o u > C-g", "▽ちょう>", ""),
        (H, "C h o u n >", "[登録:ちょうん>]", ""),
        (H, "K a n j i Left >", "[登録:かんじ>]", ""),
        (H, "K a n e d a SPC >", "▽>", "金田"),
        (H, "K a n e d a SPC > s i SPC", "▼氏", "金田"),
        (H, "K a n e d a SPC > s i SPC C-j", "", "金田氏"),
        (H, "K DEL >", "▽>", ""),
        (H, "K DEL > s i SPC", "▼氏", ""),
        (K, "K a n e d a SPC >", "▽>", "金田"),
        (H, ">", "", ">"),
        (H, "/ a >", "▽a>", ""),
    ];
    for &(mode, keys, expected_preedit, expected_committed) in rows {
        let mut engine = affix_engine();
        engine.set_mode(mode);
        let committed = feed(&mut engine, keys);
        assert_eq!(
            (preedit(&engine).as_str(), committed.as_str()),
            (expected_preedit, expected_committed),
            "{mode:?}: {keys}"
        );
    }
}

#[test]
fn starts_a_reading_that_takes_numbers() {
    let mut dictionary = dictionary();
    dictionary.insert("12かい", &["12階"]);
    let rows: &[(InputMode, &str, &str, &str)] = &[
        (H, "Q", "▽", ""),
        (H, "Q 1 2 k a i", "▽12かい", ""),
        (H, "Q 1 2 k a i SPC", "▼12階", ""),
        (H, "k Q", "▽", ""),
        (H, "n Q", "▽", "ん"),
        (H, "K a n j i SPC Q", "▽", "漢字"),
        (H, "Q k a Q", "▽かQ", ""),
        (H, "Q C-g", "", ""),
        (K, "Q 1 k a i", "▽1カイ", ""),
    ];
    for &(mode, keys, expected_preedit, expected_committed) in rows {
        let mut engine = engine_with(Arc::new(dictionary.clone()));
        engine.set_mode(mode);
        let committed = feed(&mut engine, keys);
        assert_eq!(
            (preedit(&engine).as_str(), committed.as_str()),
            (expected_preedit, expected_committed),
            "{mode:?}: {keys}"
        );
    }
}

fn sticky_engine() -> Engine {
    let mut config = Config::default();
    config.keymap.bind(";".parse().unwrap(), Function::StickyShift);
    let mut dictionary = dictionary();
    dictionary.insert("かくs", &["隠"]);
    Engine::new(Arc::new(config), Arc::new(dictionary))
}

#[test]
fn shifts_the_next_key_with_a_sticky_key() {
    let rows: &[(InputMode, &str, &str, &str)] = &[
        (H, ";", "▽", ""),
        (H, "; k a n j i", "▽かんじ", ""),
        (H, "; k a n j i SPC", "▼漢字", ""),
        (H, "; o k u ;", "▽おく*", ""),
        (H, "; o k u ; r u", "▼送る", ""),
        (H, "; k a k u ; s u", "▼隠す", ""),
        (H, "; k a n ; j i", "▼感じ", ""),
        (H, "; k a n ;", "▽かん*", ""),
        (H, "; o k u ; R u", "▼送る", ""),
        (H, "; o k u ; DEL", "▽おく", ""),
        (H, "; o k u ; RET", "", "おく"),
        (H, "; o k u ; ;", "▽おく；", ""),
        (H, "; ;", "", "；"),
        (H, "; ; a", "", "；あ"),
        (K, "; ;", "", "；"),
        (H, "K a n j i SPC ;", "▽", "漢字"),
        (H, "K a n j i SPC ; k a", "▽か", "漢字"),
        (H, "k ;", "▽", ""),
        (H, "K a K ;", "▼書；", ""),
        (H, "; k a n j i Left ;", "▽かん；じ", ""),
        (H, "/ s ;", "▽s;", ""),
        (K, "; o k u ; r u", "▼送ル", ""),
        (D, ";", "", ""),
        (H, "H o g e SPC ; k a", "[登録:ほげ]▽か", ""),
        (H, "H o g e SPC ; ;", "[登録:ほげ]；", ""),
    ];
    for &(mode, keys, expected_preedit, expected_committed) in rows {
        let mut engine = sticky_engine();
        engine.set_mode(mode);
        let committed = feed(&mut engine, keys);
        assert_eq!(
            (preedit(&engine).as_str(), committed.as_str()),
            (expected_preedit, expected_committed),
            "{mode:?}: {keys}"
        );
    }
}

#[test]
fn leaves_a_sticky_key_to_the_application_in_direct_mode() {
    let mut engine = sticky_engine();
    engine.set_mode(D);
    assert_eq!(consumes(&engine, ";"), [false]);
}

#[derive(Default)]
struct Generating {
    learned: Mutex<Vec<String>>,
}

impl Dictionary for Generating {
    fn lookup(&self, key: &LookupKey<'_>) -> Result<Vec<uyskk_core::Candidate>, DictionaryError> {
        let numbers = uyskk_core::numeric_key(key.stem).1;
        Ok(self
            .learned
            .lock()
            .unwrap()
            .iter()
            .filter(|_| !numbers.is_empty())
            .map(|entry| {
                let (_, learned) = entry.split_once(' ').unwrap();
                uyskk_core::Candidate {
                    source: Some(learned.to_owned()),
                    ..uyskk_core::Candidate::new(learned.replace("#0", numbers[0]))
                }
            })
            .collect())
    }

    fn learn(&self, key: &LookupKey<'_>, candidate: &uyskk_core::Candidate) -> Result<(), DictionaryError> {
        let source = candidate.source.as_deref().unwrap_or("-");
        self.learned.lock().unwrap().push(format!("{} {source}", key.stem));
        Ok(())
    }
}

#[test]
fn registers_a_reading_with_numbers_as_a_numeric_entry() {
    let mut engine = engine_with(Arc::new(Generating::default()));
    feed(&mut engine, "Q d a i 1 0 0 SPC");
    assert_eq!(preedit(&engine), "[登録:だい#]");
    feed(&mut engine, "Q 1 2");
    assert_eq!(preedit(&engine), "[登録:だい#]▽12");

    let rows = [
        ("Q d a i 1 0 0 SPC # 0 b a n n RET", "だい100 #0ばん", "100ばん"),
        ("Q d a i 1 0 0 SPC h y a k u RET", "だい100 ひゃく", "ひゃく"),
        ("Q 1 2 h o n SPC # 0 h o n n RET", "12ほん #0ほん", "12ほん"),
        ("H o g e SPC h o g e RET", "ほげ ほげ", "ほげ"),
    ];
    for (keys, learned, committed) in rows {
        let dictionary = Arc::new(Generating::default());
        let mut engine = engine_with(dictionary.clone());
        assert_eq!(feed(&mut engine, keys), committed, "{keys}");
        assert_eq!(*dictionary.learned.lock().unwrap(), [learned], "{keys}");
    }
}

#[track_caller]
fn check_behavior(behavior: &Behavior, rows: &[(InputMode, &str, &str, &str)]) {
    for &(mode, keys, expected_preedit, expected_committed) in rows {
        let mut engine = behaving(behavior.clone(), Arc::new(dictionary()));
        engine.set_mode(mode);
        let committed = feed(&mut engine, keys);
        assert_eq!(
            (preedit(&engine).as_str(), committed.as_str()),
            (expected_preedit, expected_committed),
            "{keys}"
        );
    }
}

#[test]
fn starts_a_conversion_at_the_kana_that_are_set_to() {
    let behavior = Behavior {
        auto_start_conversion: vec!["を".to_owned(), "、".to_owned(), String::new()],
        ..Behavior::default()
    };
    check_behavior(
        &behavior,
        &[
            (H, "K a n j i w o", "▼漢字を", ""),
            (H, "K a n j i w o SPC", "▼感じを", ""),
            (H, "K a n j i w o C-j", "", "漢字を"),
            (H, "K a n j i , a", "", "漢字、あ"),
            (H, "K a n j i w o DEL", "", "漢字"),
            (K, "K a n j i w o", "▼漢字ヲ", ""),
            (H, "K a n j i w o C-g", "▽かんじを", ""),
            (H, "K a n j i w o x", "▽かんじを", ""),
            (H, "K a n j i w o C-g ,", "[登録:かんじを]", ""),
            (H, "K a n j i w", "▽かんじw", ""),
            (H, "K a n j i n o", "▽かんじの", ""),
            (H, "W o", "▽を", ""),
            (H, "W o w o", "[登録:を]", ""),
            (H, "K a n j i Left w o", "▽かんをじ", ""),
            (H, "O k u R i w o", "", "送りを"),
            (H, "/ s k k ,", "▽skk,", ""),
            (H, "H o g e w o", "[登録:ほげ]", ""),
            (H, "H o g e w o h o g e RET", "", "ほげを"),
            (H, "H o g e w o RET", "▽ほげを", ""),
        ],
    );
    check(&[(H, "K a n j i w o ,", "▽かんじを、", "", H)]);

    let learning = Arc::new(Learning::default());
    let mut engine = behaving(behavior, learning.clone());
    assert_eq!(feed(&mut engine, "K a n j i w o SPC C-j"), "感じを");
    assert_eq!(*learning.learned.lock().unwrap(), ["かんじ 感じ"]);
}

#[test]
fn commits_the_only_candidate_at_once_when_set_to() {
    let behavior = Behavior {
        commit_unique_candidate: true,
        ..Behavior::default()
    };
    check_behavior(
        &behavior,
        &[
            (H, "N i h o n g o SPC", "", "日本語"),
            (H, "K a n g a E r u", "", "考える"),
            (H, "K a n j i SPC", "▼漢字", ""),
            (H, "H o g e SPC", "[登録:ほげ]", ""),
            (H, "H o g e SPC N i h o n g o SPC", "[登録:ほげ]日本語", ""),
        ],
    );
    check(&[(H, "N i h o n g o SPC", "▼日本語", "", H)]);

    let learning = Arc::new(Learning::default());
    let mut engine = behaving(behavior, learning.clone());
    feed(&mut engine, "N i h o n g o SPC");
    assert_eq!(*learning.learned.lock().unwrap(), ["にほんご 日本語"]);
}

#[test]
fn backspace_goes_back_a_candidate_when_set_to() {
    let behavior = Behavior {
        backspace_in_selection: SelectionBackspace::Previous,
        ..Behavior::default()
    };
    check_behavior(
        &behavior,
        &[
            (H, "K a n j i SPC SPC DEL", "▼漢字", ""),
            (H, "K a n j i SPC SPC DEL C-h", "▽かんじ", ""),
            (H, "K a n j i SPC DEL DEL", "▽かん", ""),
            (H, "O k u R i DEL", "▽おくり", ""),
            (H, "K a n j i SPC X DEL", "▼漢字", ""),
        ],
    );
    let names: Vec<String> = (1..=20).map(|number| format!("候{number}")).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let mut listed = dictionary();
    listed.insert("こう", &names);
    let mut engine = behaving(behavior, Arc::new(listed));
    feed(&mut engine, "K o u SPC SPC SPC SPC SPC SPC");
    assert_eq!(preedit(&engine), "▼候12");
    feed(&mut engine, "DEL");
    assert_eq!(preedit(&engine), "▼候5");
}

#[test]
fn cancel_drops_the_okurigana_when_set_to() {
    let behavior = Behavior {
        delete_okuri_on_cancel: true,
        ..Behavior::default()
    };
    check_behavior(
        &behavior,
        &[
            (H, "O k u R i C-g", "▽おく", ""),
            (H, "O k u R i ESC", "▽おく", ""),
            (H, "O k u R i x", "▽おくり", ""),
            (H, "O k u R i SPC x x", "▽おくり", ""),
            (H, "K a n j i SPC C-g", "▽かんじ", ""),
        ],
    );
    check(&[(H, "O k u R i C-g", "▽おくり", "", H)]);
}
