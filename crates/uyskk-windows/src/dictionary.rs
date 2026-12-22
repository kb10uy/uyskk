use uyskk_core::MemoryDictionary;

const ENTRIES: &[(&str, &[&str])] = &[
    ("にほんご", &["日本語"]),
    ("かんじ", &["漢字", "感じ", "幹事"]),
    ("へんかん", &["変換"]),
    ("にゅうりょく", &["入力"]),
    (
        "こう",
        &[
            "高", "校", "項", "工", "公", "甲", "光", "好", "幸", "後", "香", "候", "孝", "硬", "鋼",
        ],
    ),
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
