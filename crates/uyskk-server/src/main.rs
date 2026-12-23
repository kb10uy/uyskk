#![cfg_attr(not(windows), allow(dead_code))]
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod learning;
mod log;
mod serve;
mod settings;
mod shelf;

use std::process::ExitCode;

#[cfg(windows)]
fn run() -> std::io::Result<std::convert::Infallible> {
    use std::{io, sync::Arc, thread, time::Duration};

    use uyskk_protocol::pipe::{self, Listener};

    use crate::{settings::Directories, shelf::Shelf};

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
    let shelf = Arc::new(Shelf::open(directories, SAVE_DELAY, log::report));
    loop {
        let stream = listener.accept()?;
        let shelf = Arc::clone(&shelf);
        thread::spawn(move || {
            let _ = serve::serve(&stream, &stream, &*shelf);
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
