mod learning;

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError, RwLock},
    thread,
    time::Duration,
};

use uyskk_core::{Candidate, Dictionary, DictionaryError, LookupKey};
use uyskk_dictionary::DictionaryStack;
use uyskk_protocol::FrontendSettings;

use crate::{
    serve::Service,
    settings::{Directories, Settings},
};
use learning::{Loading, Refusing, Unavailable};

type Personal = Arc<dyn Dictionary + Send + Sync>;

// Resolve aliases even before the first save creates the file.
fn personal_key(path: &Path) -> PathBuf {
    for ancestor in path.ancestors() {
        if let Ok(mut resolved) = ancestor.canonicalize() {
            if let Ok(rest) = path.strip_prefix(ancestor)
                && !rest.as_os_str().is_empty()
            {
                resolved.push(rest);
            }
            return resolved;
        }
    }
    path.to_owned()
}

struct Served {
    settings: FrontendSettings,
    dictionaries: Arc<Loading>,
}

pub struct Shelf {
    directories: Directories,
    save_delay: Duration,
    warn: fn(String),
    personal: Mutex<HashMap<PathBuf, Personal>>,
    served: RwLock<Served>,
}

impl Shelf {
    pub fn open(directories: Directories, save_delay: Duration, warn: fn(String)) -> Self {
        let refusing = Arc::new(Loading::default());
        let shelf = Self {
            directories,
            save_delay,
            warn,
            personal: Mutex::default(),
            served: RwLock::new(Served {
                settings: Settings::default().frontend(),
                dictionaries: Arc::clone(&refusing),
            }),
        };
        if let Err(reason) = shelf.reload() {
            let mut dictionaries = DictionaryStack::default();
            dictionaries.push(Refusing(reason));
            refusing.finish(dictionaries);
        }
        shelf
    }

    fn dictionaries(&self) -> Arc<Loading> {
        let served = self.served.read().unwrap_or_else(PoisonError::into_inner);
        Arc::clone(&served.dictionaries)
    }
}

impl Dictionary for Shelf {
    fn lookup(&self, key: &LookupKey<'_>) -> Result<Vec<Candidate>, DictionaryError> {
        self.dictionaries().lookup(key)
    }

    fn learn(&self, key: &LookupKey<'_>, candidate: &Candidate) -> Result<(), DictionaryError> {
        self.dictionaries().learn(key, candidate)
    }

    fn forget(&self, key: &LookupKey<'_>, candidate: &Candidate) -> Result<(), DictionaryError> {
        self.dictionaries().forget(key, candidate)
    }
}

impl Service for Shelf {
    fn dictionary(&self) -> &dyn Dictionary {
        self
    }

    fn settings(&self) -> FrontendSettings {
        let served = self.served.read().unwrap_or_else(PoisonError::into_inner);
        served.settings.clone()
    }

    fn reload(&self) -> Result<(), String> {
        let mut personal = self.personal.lock().unwrap_or_else(PoisonError::into_inner);
        let settings = Settings::load(&self.directories.config).map_err(|error| {
            let reason = format!("{}: {error}", self.directories.config.join("config.toml").display());
            (self.warn)(reason.clone());
            reason
        })?;
        let path = settings.personal_path(&self.directories);
        let key = personal_key(&path);
        let learner = match personal.get(&key) {
            Some(learner) => Arc::clone(learner),
            None => match learning::open_personal(&path, self.save_delay, self.warn) {
                Ok(learner) => Arc::clone(personal.entry(key).or_insert(Arc::new(learner))),
                Err(reason) => Arc::new(Unavailable(reason)),
            },
        };
        let loading = Arc::new(Loading::default());
        *self.served.write().unwrap_or_else(PoisonError::into_inner) = Served {
            settings: settings.frontend(),
            dictionaries: Arc::clone(&loading),
        };
        let directory = self.directories.config.clone();
        let warn = self.warn;
        thread::spawn(move || {
            let mut dictionaries = settings.open_dictionaries(&directory, warn);
            dictionaries.push(learner);
            loading.finish(dictionaries);
        });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::{
        env, fs, process,
        time::{Duration, Instant},
    };

    use uyskk_protocol::{Request, Response, read_frame, write_frame};

    use super::*;
    use crate::serve::serve;

    const PERSONAL: &str = if cfg!(debug_assertions) {
        "personal.dic.dev"
    } else {
        "personal.dic"
    };
    const LONG: Duration = Duration::from_secs(60);

    fn scratch(name: &str) -> PathBuf {
        let directory = env::temp_dir().join(format!("uyskk-shelf-test-{}-{name}", process::id()));
        let _ = fs::remove_dir_all(&directory);
        fs::create_dir_all(directory.join("config")).unwrap();
        directory
    }

    fn open(directory: &Path, warn: fn(String)) -> Shelf {
        let directories = Directories {
            config: directory.join("config"),
            data: directory.join("data"),
            cache: directory.join("cache"),
        };
        Shelf::open(directories, LONG, warn)
    }

    fn configure(directory: &Path, config: &str) {
        fs::write(directory.join("config").join("config.toml"), config).unwrap();
    }

    fn key(stem: &str) -> LookupKey<'_> {
        LookupKey { stem, okuri: None }
    }

    fn texts(shelf: &Shelf, stem: &str) -> Vec<String> {
        let candidates = shelf.lookup(&key(stem)).unwrap();
        candidates.into_iter().map(|candidate| candidate.text).collect()
    }

    fn wait_for(path: &Path) {
        let started = Instant::now();
        while !path.exists() {
            assert!(
                started.elapsed() < Duration::from_secs(10),
                "{} was not saved",
                path.display()
            );
            thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn what_was_learned_comes_first_after_a_restart() {
        let directory = scratch("restart");
        fs::write(
            directory.join("config").join("base.dic"),
            "かんじ /漢字;文字/幹事/感じ/\n",
        )
        .unwrap();
        configure(&directory, "[[dictionaries]]\npath = \"base.dic\"\n");

        let shelf = open(&directory, |warning| panic!("{warning}"));
        assert_eq!(texts(&shelf, "かんじ"), ["漢字", "幹事", "感じ"]);
        shelf.learn(&key("かんじ"), &Candidate::new("感じ")).unwrap();
        shelf.learn(&key("とうろく"), &Candidate::new("登録")).unwrap();
        shelf.learn(&key("かんじ"), &Candidate::new("監事")).unwrap();
        shelf.forget(&key("かんじ"), &Candidate::new("監事")).unwrap();
        shelf.learn(&key("かんじ"), &Candidate::new("感じ")).unwrap();
        assert_eq!(texts(&shelf, "かんじ"), ["感じ", "漢字", "幹事"]);
        drop(shelf);
        wait_for(&directory.join("data").join(PERSONAL));

        let shelf = open(&directory, |warning| panic!("{warning}"));
        assert_eq!(texts(&shelf, "かんじ"), ["感じ", "漢字", "幹事"]);
        assert_eq!(texts(&shelf, "とうろく"), ["登録"]);
        let annotated = shelf.lookup(&key("かんじ")).unwrap();
        assert_eq!(annotated[1].annotation.as_deref(), Some("文字"));
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn reading_the_configuration_again_replaces_the_settings_and_the_dictionaries() {
        let directory = scratch("reload");
        fs::write(directory.join("config").join("first.dic"), "かんじ /漢字/\n").unwrap();
        fs::write(directory.join("config").join("second.dic"), "かんじ /幹事/\n").unwrap();
        configure(&directory, "[[dictionaries]]\npath = \"first.dic\"\n");
        let shelf = open(&directory, |warning| panic!("{warning}"));
        assert_eq!(shelf.settings(), Settings::default().frontend());
        shelf.learn(&key("とうろく"), &Candidate::new("登録")).unwrap();
        assert_eq!(texts(&shelf, "かんじ"), ["漢字"]);

        configure(
            &directory,
            "[[dictionaries]]\npath = \"second.dic\"\n[candidate_list]\npage_size = 3\n",
        );
        assert_eq!(texts(&shelf, "かんじ"), ["漢字"]);
        shelf.reload().unwrap();
        assert_eq!(shelf.settings().page_size, 3);
        assert_eq!(texts(&shelf, "かんじ"), ["幹事"]);
        assert_eq!(texts(&shelf, "とうろく"), ["登録"]);
        assert!(!directory.join("data").join(PERSONAL).exists());
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn a_client_has_the_configuration_read_again() {
        let directory = scratch("client");
        let shelf = open(&directory, |warning| panic!("{warning}"));
        configure(&directory, "[candidate_list]\npage_size = 3\n");
        let mut input = Vec::new();
        for request in [Request::Settings, Request::Reload, Request::Settings] {
            write_frame(&mut input, &request.encode()).unwrap();
        }
        let mut output = Vec::new();
        serve(input.as_slice(), &mut output, &shelf).unwrap_err();
        let mut reader = output.as_slice();
        let mut answer = || Response::decode(&read_frame(&mut reader).unwrap()).unwrap();
        let read_again = FrontendSettings {
            page_size: 3,
            ..Settings::default().frontend()
        };
        assert_eq!(answer(), Response::Settings(Settings::default().frontend()));
        assert_eq!(answer(), Response::Done);
        assert_eq!(answer(), Response::Settings(read_again));
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn a_configuration_that_cannot_be_read_again_changes_nothing() {
        let directory = scratch("malformed");
        fs::write(directory.join("config").join("base.dic"), "かんじ /漢字/\n").unwrap();
        configure(
            &directory,
            "[[dictionaries]]\npath = \"base.dic\"\n[mode_chip]\non_focus = false\n",
        );
        let shelf = open(&directory, |_| {});
        configure(&directory, "[keymap.functions]\nfly = [\"a\"]\n");
        let reason = shelf.reload().unwrap_err();
        assert!(
            reason.contains("config.toml") && reason.contains("unknown function: fly"),
            "{reason}"
        );
        assert!(!shelf.settings().chip_on_focus);
        assert_eq!(texts(&shelf, "かんじ"), ["漢字"]);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn a_server_that_started_with_a_malformed_configuration_serves_once_it_is_mended() {
        let directory = scratch("mended");
        fs::write(directory.join("config").join("base.dic"), "かんじ /漢字/\n").unwrap();
        configure(&directory, "dictionaries = 1\n");
        let shelf = open(&directory, |_| {});
        let refused = shelf.lookup(&key("かんじ")).unwrap_err().to_string();
        assert!(refused.contains("config.toml"), "{refused}");
        assert_eq!(shelf.reload().unwrap_err(), refused);
        assert_eq!(
            shelf
                .learn(&key("かんじ"), &Candidate::new("感じ"))
                .unwrap_err()
                .to_string(),
            refused
        );
        assert_eq!(shelf.settings(), Settings::default().frontend());

        configure(&directory, "[[dictionaries]]\npath = \"base.dic\"\n");
        shelf.reload().unwrap();
        assert_eq!(texts(&shelf, "かんじ"), ["漢字"]);
        shelf.learn(&key("かんじ"), &Candidate::new("感じ")).unwrap();
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn a_personal_dictionary_that_cannot_be_read_is_left_alone_and_tried_again() {
        let directory = scratch("broken");
        let path = directory.join("data").join(PERSONAL);
        fs::create_dir_all(directory.join("data")).unwrap();
        fs::write(&path, [b'a', 0x80, 0x80]).unwrap();
        let shelf = open(&directory, |_| {});
        assert!(shelf.learn(&key("かんじ"), &Candidate::new("漢字")).is_err());
        assert_eq!(texts(&shelf, "かんじ"), [""; 0]);
        shelf.reload().unwrap();
        assert!(shelf.learn(&key("かんじ"), &Candidate::new("漢字")).is_err());
        assert_eq!(fs::read(&path).unwrap(), [b'a', 0x80, 0x80]);

        fs::write(&path, "かんじ /感じ/\n").unwrap();
        shelf.reload().unwrap();
        shelf.learn(&key("かんじ"), &Candidate::new("漢字")).unwrap();
        assert_eq!(texts(&shelf, "かんじ"), ["漢字", "感じ"]);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn aliases_share_changes_before_the_first_save() {
        let directory = scratch("alias");
        configure(&directory, "[personal_dictionary]\npath = \"learned.dic\"\n");
        let shelf = open(&directory, |warning| panic!("{warning}"));
        shelf.learn(&key("かんじ"), &Candidate::new("漢字")).unwrap();
        configure(&directory, "[personal_dictionary]\npath = \"../config/learned.dic\"\n");
        shelf.reload().unwrap();
        assert_eq!(texts(&shelf, "かんじ"), ["漢字"]);
        assert_eq!(shelf.personal.lock().unwrap().len(), 1);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn another_personal_dictionary_takes_over_and_the_first_one_keeps_what_it_learned() {
        let directory = scratch("moved");
        let shelf = open(&directory, |warning| panic!("{warning}"));
        shelf.learn(&key("かんじ"), &Candidate::new("漢字")).unwrap();
        configure(&directory, "[personal_dictionary]\npath = \"other.dic\"\n");
        shelf.reload().unwrap();
        assert_eq!(texts(&shelf, "かんじ"), [""; 0]);
        shelf.learn(&key("かんじ"), &Candidate::new("感じ")).unwrap();
        fs::remove_file(directory.join("config").join("config.toml")).unwrap();
        shelf.reload().unwrap();
        assert_eq!(texts(&shelf, "かんじ"), ["漢字"]);
        fs::remove_dir_all(directory).unwrap();
    }
}
