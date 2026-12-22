#![cfg_attr(not(windows), allow(dead_code))]

mod serve;
mod settings;

use std::process::ExitCode;

#[cfg(windows)]
fn run() -> std::io::Result<std::convert::Infallible> {
    use std::{io, path::PathBuf, sync::Arc, thread};

    use uyskk_protocol::pipe::{self, Listener};

    use crate::settings::Settings;

    let name = pipe::default_name()?;
    let mut listener =
        Listener::bind(&name).map_err(|error| io::Error::new(error.kind(), format!("{name}: {error}")))?;
    let directory = settings::directory().unwrap_or_else(|| PathBuf::from("."));
    let settings = Settings::load(&directory).unwrap_or_else(|error| {
        eprintln!("uyskk-server: {}: {error}", directory.join("config.toml").display());
        Settings::default()
    });
    let dictionaries = settings.open_dictionaries(&directory, |warning| eprintln!("uyskk-server: {warning}"));
    let dictionaries = Arc::new(dictionaries);
    loop {
        let stream = listener.accept()?;
        let dictionaries = Arc::clone(&dictionaries);
        thread::spawn(move || {
            let _ = serve::serve(&stream, &stream, &*dictionaries);
        });
    }
}

#[cfg(not(windows))]
fn run() -> std::io::Result<std::convert::Infallible> {
    Err(std::io::Error::other("only Windows needs a dictionary server"))
}

fn main() -> ExitCode {
    let Err(error) = run();
    eprintln!("uyskk-server: {error}");
    ExitCode::FAILURE
}
