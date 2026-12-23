use std::{
    fs::{self, File},
    io::{self, Write},
    path::Path,
    sync::{Mutex, OnceLock, PoisonError},
};

static FILE: OnceLock<Mutex<File>> = OnceLock::new();

pub fn start(path: &Path) -> io::Result<File> {
    if let Some(directory) = path.parent() {
        fs::create_dir_all(directory)?;
    }
    let _ = fs::rename(path, path.with_extension("old.log"));
    File::create(path)
}

pub fn open(path: &Path) {
    match start(path) {
        Ok(file) => drop(FILE.set(Mutex::new(file))),
        Err(error) => report(format!("{}: {error}", path.display())),
    }
}

pub fn report(message: String) {
    eprintln!("uyskk-server: {message}");
    if let Some(file) = FILE.get() {
        let mut file = file.lock().unwrap_or_else(PoisonError::into_inner);
        let _ = writeln!(file, "{message}");
    }
}

#[cfg(test)]
mod tests {
    use std::{env, process};

    use super::*;

    #[test]
    fn a_new_log_keeps_the_one_before_it() {
        let directory = env::temp_dir().join(format!("uyskk-server-test-{}-log", process::id()));
        let path = directory.join("nested").join("server.log");
        writeln!(start(&path).unwrap(), "first").unwrap();
        writeln!(start(&path).unwrap(), "second").unwrap();
        writeln!(start(&path).unwrap(), "third").unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "third\n");
        assert_eq!(fs::read_to_string(path.with_extension("old.log")).unwrap(), "second\n");
        fs::remove_dir_all(directory).unwrap();
    }
}
