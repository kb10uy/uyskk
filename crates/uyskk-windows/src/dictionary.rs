use uyskk_core::MemoryDictionary;

const ENTRIES: &[(&str, &[&str])] = &[
    ("にほんご", &["日本語"]),
    ("かんじ", &["漢字", "感じ", "幹事"]),
    ("へんかん", &["変換"]),
    ("にゅうりょく", &["入力"]),
    ("おくr", &["送", "贈"]),
    ("かk", &["書", "欠"]),
    ("つかt", &["使"]),
    ("かんがe", &["考"]),
];

pub fn builtin() -> MemoryDictionary {
    let mut dictionary = MemoryDictionary::new();
    for (key, candidates) in ENTRIES {
        dictionary.insert(key, candidates);
    }
    dictionary
}
