use std::{
    env,
    fmt::Display,
    io::{self, BufRead},
    path::{Path, PathBuf},
    sync::Arc,
};

use uyskk_core::{Config, Dictionary, Engine, KeyEvent, MemoryDictionary};
use uyskk_dictionary::{DictionaryStack, Numeric, SkkDictionary};
use uyskk_lua::LuaCode;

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

fn load_dictionary() -> io::Result<Arc<dyn Dictionary>> {
    let mut args = env::args_os().skip(1);
    if args.len() == 0 {
        let mut dictionary = MemoryDictionary::new();
        for (key, candidates) in ENTRIES {
            dictionary.insert(key, candidates);
        }
        return Ok(Arc::new(Numeric(dictionary)));
    }
    let usage = || {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "usage: uyskk-repl [[--encoding LABEL] [--lua PATH] --dict PATH]...",
        )
    };
    let mut stack = DictionaryStack::default();
    let (mut encoding, mut lua) = (None, None);
    while let Some(option) = args.next() {
        let value = args.next().ok_or_else(usage)?;
        match option.to_str() {
            Some("--encoding") => encoding = Some(value.into_string().map_err(|_| usage())?),
            Some("--lua") => lua = Some(PathBuf::from(value)),
            Some("--dict") => {
                let path = PathBuf::from(value);
                let failed =
                    |path: &Path, error: &dyn Display| io::Error::other(format!("{}: {error}", path.display()));
                let mut dictionary = SkkDictionary::load(&path, encoding.take().as_deref(), |line, reason| {
                    eprintln!("{}:{line}: {reason}", path.display());
                })
                .map_err(|error| io::Error::new(error.kind(), failed(&path, &error)))?;
                if let Some(lua) = lua.take() {
                    let code =
                        LuaCode::load(&lua, |warning| eprintln!("{warning}")).map_err(|error| failed(&lua, &error))?;
                    dictionary.set_code(code);
                }
                stack.push(dictionary);
            }
            _ => return Err(usage()),
        }
    }
    if encoding.is_some() || lua.is_some() {
        return Err(usage());
    }
    Ok(Arc::new(Numeric(stack)))
}

fn main() -> io::Result<()> {
    let mut engine = Engine::new(Arc::new(Config::default()), load_dictionary()?);

    for line in io::stdin().lock().lines() {
        let line = line?;
        let mut committed = String::new();
        let mut passed = Vec::new();
        for token in line.split_whitespace() {
            let result = match (token.strip_prefix("paste:"), token.parse::<KeyEvent>()) {
                (Some(text), _) => engine.paste(text),
                (None, Ok(key)) => engine.process_key(&key),
                (None, Err(error)) => {
                    eprintln!("{error}");
                    continue;
                }
            };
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
            if let Some(annotation) = &candidates.items[candidates.selected].annotation {
                println!("annotation: {annotation:?}");
            }
        }
        if !passed.is_empty() {
            println!("passed through: {}", passed.join(" "));
        }
        println!();
    }
    Ok(())
}
