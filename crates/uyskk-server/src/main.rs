#![cfg_attr(not(windows), allow(dead_code))]
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod learning;
mod serve;
mod settings;

use std::process::ExitCode;

#[cfg(windows)]
fn run() -> std::io::Result<std::convert::Infallible> {
    use std::{io, sync::Arc, thread, time::Duration};

    use uyskk_protocol::pipe::{self, Listener};

    use crate::{
        learning::Loading,
        settings::{Directories, Settings},
    };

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
    let frontend = Arc::new(settings.frontend());
    let dictionaries = Arc::new(Loading::default());
    let loading = Arc::clone(&dictionaries);
    thread::spawn(move || {
        loading.finish(learning::open(&settings, &directories, SAVE_DELAY, |warning| {
            eprintln!("uyskk-server: {warning}");
        }));
    });
    loop {
        let stream = listener.accept()?;
        let dictionaries = Arc::clone(&dictionaries);
        let frontend = Arc::clone(&frontend);
        thread::spawn(move || {
            let _ = serve::serve(&stream, &stream, &*dictionaries, &frontend);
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
