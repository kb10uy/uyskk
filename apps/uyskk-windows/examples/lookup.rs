#[cfg(windows)]
fn main() {
    use std::env;

    use uyskk_core::{Dictionary, LookupKey};
    use uyskk_windows::dictionary::ServerDictionary;

    let dictionary = ServerDictionary::new();
    if let Err(error) = dictionary.refresh() {
        eprintln!("{error}");
    }
    println!("settings: {:?}", dictionary.take_settings());
    for stem in env::args().skip(1) {
        match dictionary.lookup(&LookupKey {
            stem: &stem,
            okuri: None,
            numbers: &[],
        }) {
            Ok(candidates) => {
                let texts: Vec<&str> = candidates.iter().map(|candidate| candidate.text.as_str()).collect();
                println!("{stem}: {}", texts.join(" / "));
            }
            Err(error) => println!("{stem}: {error}"),
        }
    }
}

#[cfg(not(windows))]
fn main() {}
