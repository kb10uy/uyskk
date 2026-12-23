#![cfg_attr(not(windows), allow(dead_code))]
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod log;
mod serve;

use std::process::ExitCode;

#[cfg(windows)]
const MAX_CONNECTIONS: usize = 1024;

#[cfg(windows)]
fn accept<S: serve::Service + Send + Sync + 'static>(
    listener: &mut uyskk_protocol::pipe::Listener,
    service: &std::sync::Arc<S>,
    limit: usize,
) -> std::io::Error {
    use std::{sync::Arc, thread};

    loop {
        let stream = match listener.accept() {
            Ok(stream) => stream,
            Err(error) => return error,
        };
        let connections = Arc::strong_count(service) - 1;
        if connections >= limit {
            continue;
        }
        let service = Arc::clone(service);
        let spawned = thread::Builder::new().spawn(move || {
            let _ = serve::serve(&stream, &stream, &*service);
        });
        if let Err(error) = spawned {
            log::report(format!("a connection was refused: {error}"));
        }
    }
}

#[cfg(windows)]
fn run() -> std::io::Result<std::convert::Infallible> {
    use std::{env, io, sync::Arc, time::Duration};

    use uyskk_protocol::pipe::{self, Listener};
    use uyskk_shelf::{Directories, Shelf};

    const LOG: &str = if cfg!(debug_assertions) {
        "server-dev.log"
    } else {
        "server.log"
    };

    const SAVE_DELAY: Duration = Duration::from_secs(2);

    for variable in ["APPDATA", "LOCALAPPDATA"] {
        unsafe { env::remove_var(variable) };
    }
    let name = pipe::default_name()?;
    let mut listener =
        Listener::bind(&name).map_err(|error| io::Error::new(error.kind(), format!("{name}: {error}")))?;
    let directories = Directories::find()?;
    log::open(&directories.cache.join(LOG));
    let shelf = Arc::new(Shelf::open(directories, SAVE_DELAY, log::report));
    let error = accept(&mut listener, &shelf, MAX_CONNECTIONS);
    shelf.save();
    Err(error)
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

#[cfg(all(test, windows))]
mod tests {
    use std::{
        env, fs, process,
        sync::Arc,
        thread,
        time::{Duration, Instant},
    };

    use uyskk_protocol::pipe::{Client, Listener};
    use uyskk_shelf::{Directories, Shelf};

    use super::*;

    const TIMEOUT: Duration = Duration::from_secs(5);

    #[test]
    fn connections_beyond_the_limit_are_refused_until_one_ends() {
        let directory = env::temp_dir().join(format!("uyskk-server-test-{}-limit", process::id()));
        let _ = fs::remove_dir_all(&directory);
        let directories = Directories {
            config: directory.join("config"),
            data: directory.join("data"),
            cache: directory.join("cache"),
        };
        let shelf = Arc::new(Shelf::open(directories, Duration::from_secs(60), |warning| {
            panic!("{warning}")
        }));
        let name = format!(r"\\.\pipe\uyskk-server-test-{}-limit", process::id());
        let mut listener = Listener::bind(&name).unwrap();
        thread::spawn(move || accept(&mut listener, &shelf, 2));

        let first = Client::connect(&name, TIMEOUT).unwrap();
        let _second = Client::connect(&name, TIMEOUT).unwrap();
        assert!(Client::connect(&name, TIMEOUT).is_err());
        drop(first);
        let started = Instant::now();
        while Client::connect(&name, TIMEOUT).is_err() {
            assert!(started.elapsed() < TIMEOUT, "the connection that ended still counts");
            thread::sleep(Duration::from_millis(10));
        }
    }
}
