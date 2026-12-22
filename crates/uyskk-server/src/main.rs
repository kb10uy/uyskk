#![cfg_attr(not(windows), allow(dead_code))]

mod learning;
mod serve;
mod settings;

use std::process::ExitCode;

#[cfg(windows)]
fn run() -> std::io::Result<std::convert::Infallible> {
    use std::{io, sync::Arc, thread, time::Duration};

    use uyskk_protocol::pipe::{self, Listener};

    use crate::settings::{Directories, Settings};

    const SAVE_DELAY: Duration = Duration::from_secs(2);

    let name = pipe::default_name()?;
    let mut listener =
        Listener::bind(&name).map_err(|error| io::Error::new(error.kind(), format!("{name}: {error}")))?;
    let directories = Directories::find()?;
    let settings = Settings::load(&directories.config).unwrap_or_else(|error| {
        let path = directories.config.join("config.toml");
        eprintln!("uyskk-server: {}: {error}", path.display());
        Settings::default()
    });
    let dictionaries = learning::open(&settings, &directories, SAVE_DELAY, |warning| {
        eprintln!("uyskk-server: {warning}");
    });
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
