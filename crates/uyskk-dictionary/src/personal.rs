use std::{
    ffi::OsString,
    fs::{self, File},
    io::{self, ErrorKind, Write},
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard, PoisonError},
};

use uyskk_core::{Candidate, Dictionary, DictionaryError, LookupKey};

use crate::{SkkDictionary, decode};

const MAX_ENTRY: usize = 4096;

#[derive(Default)]
struct State {
    dictionary: SkkDictionary,
    changed: bool,
}

/// The dictionary that learns, kept in memory and saved on request.
#[derive(Default)]
pub struct PersonalDictionary {
    path: PathBuf,
    state: Mutex<State>,
    saving: Mutex<()>,
}

fn beside(path: &Path, suffix: &str) -> PathBuf {
    let mut name = OsString::from(path);
    name.push(suffix);
    PathBuf::from(name)
}

impl PersonalDictionary {
    /// Read the file, which may be missing, and keep what was read as a backup.
    pub fn open(path: impl Into<PathBuf>, warn: impl FnMut(usize, &str)) -> io::Result<Self> {
        let path = path.into();
        let dictionary = match fs::read(&path) {
            Ok(bytes) => {
                let dictionary = SkkDictionary::parse(&decode::decode(&bytes, None)?, warn);
                fs::write(beside(&path, ".bak"), bytes)?;
                dictionary
            }
            Err(error) if error.kind() == ErrorKind::NotFound => SkkDictionary::default(),
            Err(error) => return Err(error),
        };
        let state = State {
            dictionary,
            changed: false,
        };
        Ok(Self {
            path,
            state: Mutex::new(state),
            saving: Mutex::default(),
        })
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn set_strict(&self, strict: bool) {
        self.state().dictionary.set_strict(strict);
    }

    /// Write the file if something was learned since the last save.
    ///
    /// A save on another thread is waited for, so that the file is complete afterwards.
    pub fn save(&self) -> io::Result<bool> {
        let _saving = self.saving.lock().unwrap_or_else(PoisonError::into_inner);
        let text = {
            let mut state = self.state();
            if !state.changed {
                return Ok(false);
            }
            state.changed = false;
            state.dictionary.to_string()
        };
        let written = self.replace(&text);
        if written.is_err() {
            self.state().changed = true;
        }
        written.map(|()| true)
    }

    fn replace(&self, text: &str) -> io::Result<()> {
        if let Some(directory) = self.path.parent() {
            fs::create_dir_all(directory)?;
        }
        let temporary = beside(&self.path, ".tmp");
        let mut file = File::create(&temporary)?;
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        drop(file);
        fs::rename(temporary, &self.path)
    }
}

impl Dictionary for PersonalDictionary {
    fn lookup(&self, key: &LookupKey<'_>) -> Result<Vec<Candidate>, DictionaryError> {
        self.state().dictionary.lookup(key)
    }

    fn learn(&self, key: &LookupKey<'_>, candidate: &Candidate) -> Result<(), DictionaryError> {
        let invalid = |ch: char| matches!(ch, ' ' | '\t' | '\r' | '\n');
        if key.stem.is_empty()
            || key.stem.starts_with(";;")
            || key.stem.contains(invalid)
            || key.okuri.is_some_and(|okuri| {
                invalid(okuri.consonant) || okuri.kana.contains(['/', '\r', '\n']) || okuri.kana.ends_with(']')
            })
            || candidate.text.is_empty()
        {
            return Err(DictionaryError::new("entry cannot be saved in an SKK dictionary"));
        }
        let kana = key.okuri.map_or(0, |okuri| okuri.kana.len());
        if key.stem.len() + kana + candidate.text.len() > MAX_ENTRY {
            return Err(DictionaryError::new("entry is too long to learn"));
        }
        let mut state = self.state();
        state.dictionary.promote(key, &candidate.text);
        state.changed = true;
        Ok(())
    }

    fn forget(&self, key: &LookupKey<'_>, candidate: &Candidate) -> Result<(), DictionaryError> {
        let mut state = self.state();
        state.dictionary.remove(key, &candidate.text);
        state.changed = true;
        Ok(())
    }

    fn complete(&self, prefix: &str) -> Result<Vec<String>, DictionaryError> {
        Ok(self.state().dictionary.completions(prefix))
    }
}

#[cfg(test)]
mod tests {
    use std::{env, process};

    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let directory = env::temp_dir().join(format!("uyskk-personal-test-{}-{name}", process::id()));
        let _ = fs::remove_dir_all(&directory);
        directory
    }

    fn key(stem: &str) -> LookupKey<'_> {
        LookupKey {
            stem,
            okuri: None,
            numbers: &[],
        }
    }

    fn texts(dictionary: &PersonalDictionary, stem: &str) -> Vec<String> {
        let candidates = dictionary.lookup(&key(stem)).unwrap();
        candidates.into_iter().map(|candidate| candidate.text).collect()
    }

    #[test]
    fn refuses_unrepresentable_readings_before_learning() {
        let dictionary = PersonalDictionary::default();
        for stem in ["a b", "a\tb", "a\nb", ";;comment", ""] {
            assert!(dictionary.learn(&key(stem), &Candidate::new("AB")).is_err());
            assert!(texts(&dictionary, stem).is_empty());
        }
        assert!(!dictionary.save().unwrap());
    }

    #[test]
    fn refuses_an_entry_that_is_too_long() {
        let dictionary = PersonalDictionary::default();
        let fits = "字".repeat((MAX_ENTRY - "かんじ".len()) / 3);
        dictionary.learn(&key("かんじ"), &Candidate::new(&fits)).unwrap();
        for (stem, text) in [
            ("かんじ", format!("{fits}字")),
            (&*format!("{fits}かんじ"), "字".to_owned()),
        ] {
            let error = dictionary.learn(&key(stem), &Candidate::new(text)).unwrap_err();
            assert_eq!(error.to_string(), "entry is too long to learn");
        }
        assert_eq!(texts(&dictionary, "かんじ"), [fits]);
    }

    #[test]
    fn saves_what_it_learned_and_reads_it_back() {
        let directory = scratch("save");
        let path = directory.join("nested").join("personal.dic");
        let dictionary = PersonalDictionary::open(&path, |_, e| panic!("{e}")).unwrap();
        assert!(!dictionary.save().unwrap());
        assert!(!path.exists());
        dictionary.learn(&key("かんじ"), &Candidate::new("漢字")).unwrap();
        dictionary.learn(&key("かんじ"), &Candidate::new("感じ")).unwrap();
        assert!(dictionary.save().unwrap());
        assert!(!dictionary.save().unwrap());
        assert!(!beside(&path, ".tmp").exists());
        assert!(!beside(&path, ".bak").exists());

        let reopened = PersonalDictionary::open(&path, |_, e| panic!("{e}")).unwrap();
        assert_eq!(texts(&reopened, "かんじ"), ["感じ", "漢字"]);
        assert_eq!(fs::read(beside(&path, ".bak")).unwrap(), fs::read(&path).unwrap());
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn saves_what_it_forgot() {
        let directory = scratch("forget");
        let path = directory.join("personal.dic");
        let dictionary = PersonalDictionary::open(&path, |_, e| panic!("{e}")).unwrap();
        dictionary.learn(&key("かんじ"), &Candidate::new("漢字")).unwrap();
        dictionary.learn(&key("かんじ"), &Candidate::new("感じ")).unwrap();
        dictionary.save().unwrap();
        dictionary.forget(&key("かんじ"), &Candidate::new("感じ")).unwrap();
        assert_eq!(texts(&dictionary, "かんじ"), ["漢字"]);
        assert!(dictionary.save().unwrap());
        assert!(fs::read_to_string(&path).unwrap().contains("かんじ /漢字/\n"));
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn learns_the_text_without_the_annotation() {
        let dictionary = PersonalDictionary::default();
        let candidate = Candidate {
            annotation: Some("文字".to_owned()),
            ..Candidate::new("漢字")
        };
        dictionary.learn(&key("かんじ"), &candidate).unwrap();
        assert_eq!(dictionary.lookup(&key("かんじ")).unwrap(), [Candidate::new("漢字")]);
    }

    #[test]
    fn keeps_the_backup_of_the_content_found_and_reports_broken_lines() {
        let directory = scratch("backup");
        fs::create_dir_all(&directory).unwrap();
        let path = directory.join("personal.dic");
        let found = "かんじ /漢字/\nbroken\n";
        fs::write(&path, found).unwrap();
        let mut warnings = Vec::new();
        let dictionary = PersonalDictionary::open(&path, |line, _| warnings.push(line)).unwrap();
        assert_eq!(warnings, [2]);
        dictionary.learn(&key("かんじ"), &Candidate::new("感じ")).unwrap();
        dictionary.save().unwrap();
        assert_eq!(fs::read_to_string(beside(&path, ".bak")).unwrap(), found);
        assert!(fs::read_to_string(&path).unwrap().contains("かんじ /感じ/漢字/\n"));
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn refuses_a_file_it_cannot_read_and_leaves_it_alone() {
        let directory = scratch("unreadable");
        fs::create_dir_all(&directory).unwrap();
        let path = directory.join("personal.dic");
        fs::write(&path, [b'a', 0x80, 0x80]).unwrap();
        let error = PersonalDictionary::open(&path, |_, _| {}).err().unwrap();
        assert_eq!(error.kind(), ErrorKind::InvalidData);
        assert_eq!(fs::read(&path).unwrap(), [b'a', 0x80, 0x80]);
        assert!(!beside(&path, ".bak").exists());
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn retries_a_save_that_failed() {
        let directory = scratch("retry");
        fs::create_dir_all(directory.join("personal.dic")).unwrap();
        let dictionary = PersonalDictionary {
            path: directory.join("personal.dic"),
            state: Mutex::default(),
            saving: Mutex::default(),
        };
        dictionary.learn(&key("かんじ"), &Candidate::new("漢字")).unwrap();
        assert!(dictionary.save().is_err());
        fs::remove_dir(directory.join("personal.dic")).unwrap();
        assert!(dictionary.save().unwrap());
        fs::remove_dir_all(directory).unwrap();
    }
}
