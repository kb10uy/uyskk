use std::{
    io::{self, BufRead},
    sync::Arc,
};

use uyskk_core::{Config, Engine, KeyEvent, MemoryDictionary};

const ENTRIES: &[(&str, &[&str])] = &[
    ("にほんご", &["日本語"]),
    ("かんじ", &["漢字", "感じ", "幹事"]),
    ("へんかん", &["変換"]),
    ("おくr", &["送", "贈"]),
    ("おおk", &["大", "多"]),
    ("かk", &["書", "欠"]),
    ("つかt", &["使"]),
    ("かんがe", &["考"]),
];

fn main() -> io::Result<()> {
    let mut dictionary = MemoryDictionary::new();
    for (key, candidates) in ENTRIES {
        dictionary.insert(key, candidates);
    }
    let mut engine = Engine::new(Arc::new(Config::default()), Arc::new(dictionary));

    for line in io::stdin().lock().lines() {
        let line = line?;
        let mut committed = String::new();
        let mut passed = Vec::new();
        for token in line.split_whitespace() {
            let key: KeyEvent = match token.parse() {
                Ok(key) => key,
                Err(error) => {
                    eprintln!("{error}");
                    continue;
                }
            };
            let result = engine.process_key(&key);
            committed.push_str(&result.committed);
            if !result.consumed {
                passed.push(token);
            }
            if let Some(error) = result.error {
                eprintln!("{error}");
            }
        }

        let snapshot = engine.snapshot();
        println!("mode: {:?}", snapshot.mode);
        println!("committed: {committed:?}");
        println!("preedit: {:?}", snapshot.preedit.to_string());
        if let Some(candidates) = snapshot.candidates {
            let texts: Vec<_> = candidates.items.iter().map(|candidate| &candidate.text).collect();
            println!("candidates: {texts:?}, selected: {}", candidates.selected);
        }
        if !passed.is_empty() {
            println!("passed through: {}", passed.join(" "));
        }
        println!();
    }
    Ok(())
}
