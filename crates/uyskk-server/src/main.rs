#![cfg_attr(not(windows), allow(dead_code))]
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod learning;
mod log;
mod serve;
mod settings;

use std::process::ExitCode;

#[cfg(windows)]
fn run() -> std::io::Result<std::convert::Infallible> {
    use std::{io, sync::Arc, thread, time::Duration};

    use uyskk_protocol::pipe::{self, Listener};

    use uyskk_dictionary::DictionaryStack;

    use crate::{
        learning::{Loading, Refusing},
        settings::{Directories, Settings},
    };

    const LOG: &str = if cfg!(debug_assertions) {
        "server-dev.log"
    } else {
        "server.log"
    };

    const SAVE_DELAY: Duration = Duration::from_secs(2);

    let name = pipe::default_name()?;
    let mut listener =
        Listener::bind(&name).map_err(|error| io::Error::new(error.kind(), format!("{name}: {error}")))?;
    let directories = Directories::find()?;
    log::open(&directories.cache.join(LOG));
    let settings = Settings::load(&directories.config).map_err(|error| {
        let reason = format!("{}: {error}", directories.config.join("config.toml").display());
        log::report(reason.clone());
        reason
    });
    let frontend = match &settings {
        Ok(settings) => settings.frontend(),
        Err(_) => Settings::default().frontend(),
    };
    let frontend = Arc::new(frontend);
    let dictionaries = Arc::new(Loading::default());
    let loading = Arc::clone(&dictionaries);
    thread::spawn(move || {
        loading.finish(match settings {
            Ok(settings) => learning::open(&settings, &directories, SAVE_DELAY, log::report),
            Err(reason) => {
                let mut refusing = DictionaryStack::default();
                refusing.push(Refusing(reason));
                refusing
            }
        });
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
    log::report(error.to_string());
    ExitCode::FAILURE
}
