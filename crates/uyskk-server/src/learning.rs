use std::{
    io,
    sync::{
        Arc, OnceLock,
        mpsc::{self, Receiver, Sender},
    },
    thread,
    time::Duration,
};

use uyskk_core::{Candidate, Dictionary, DictionaryError, LookupKey};
use uyskk_dictionary::{DictionaryStack, PersonalDictionary};

use crate::settings::{Directories, Settings};

/// Open the configured dictionaries with the personal dictionary on top.
pub fn open(settings: &Settings, directories: &Directories, save_delay: Duration, warn: fn(String)) -> DictionaryStack {
    let mut dictionaries = settings.open_dictionaries(&directories.config, warn);
    let path = settings.personal_path(directories);
    let opened = PersonalDictionary::open(&path, |line, reason| {
        warn(format!("{}:{line}: {reason}", path.display()));
    });
    match opened {
        Ok(dictionary) => {
            let report = move |error| warn(format!("{}: {error}", path.display()));
            dictionaries.push(Learner::start(dictionary, save_delay, report));
        }
        Err(error) => {
            let reason = format!("{}: {error}", path.display());
            warn(reason.clone());
            dictionaries.push(Unavailable(reason));
        }
    }
    dictionaries
}

#[derive(Default)]
pub struct Loading(OnceLock<DictionaryStack>);

impl Loading {
    pub fn finish(&self, dictionaries: DictionaryStack) {
        let _ = self.0.set(dictionaries);
    }
}

impl Dictionary for Loading {
    fn lookup(&self, key: &LookupKey<'_>) -> Result<Vec<Candidate>, DictionaryError> {
        self.0.wait().lookup(key)
    }

    fn learn(&self, key: &LookupKey<'_>, candidate: &Candidate) -> Result<(), DictionaryError> {
        self.0.wait().learn(key, candidate)
    }

    fn forget(&self, key: &LookupKey<'_>, candidate: &Candidate) -> Result<(), DictionaryError> {
        self.0.wait().forget(key, candidate)
    }
}

/// The personal dictionary, saved once it has been left alone for a while.
pub struct Learner {
    dictionary: Arc<PersonalDictionary>,
    changes: Sender<()>,
}

impl Learner {
    pub fn start(dictionary: PersonalDictionary, delay: Duration, report: impl Fn(io::Error) + Send + 'static) -> Self {
        let dictionary = Arc::new(dictionary);
        let (changes, received) = mpsc::channel();
        let saved = Arc::clone(&dictionary);
        thread::spawn(move || save_when_quiet(&saved, &received, delay, report));
        Self { dictionary, changes }
    }
}

fn save_when_quiet(
    dictionary: &PersonalDictionary,
    changes: &Receiver<()>,
    delay: Duration,
    report: impl Fn(io::Error),
) {
    while changes.recv().is_ok() {
        while changes.recv_timeout(delay).is_ok() {}
        if let Err(error) = dictionary.save() {
            report(error);
        }
    }
}

impl Dictionary for Learner {
    fn lookup(&self, key: &LookupKey<'_>) -> Result<Vec<Candidate>, DictionaryError> {
        self.dictionary.lookup(key)
    }

    fn learn(&self, key: &LookupKey<'_>, candidate: &Candidate) -> Result<(), DictionaryError> {
        self.dictionary.learn(key, candidate)?;
        let _ = self.changes.send(());
        Ok(())
    }

    fn forget(&self, key: &LookupKey<'_>, candidate: &Candidate) -> Result<(), DictionaryError> {
        self.dictionary.forget(key, candidate)?;
        let _ = self.changes.send(());
        Ok(())
    }
}

/// Stands in for a personal dictionary that could not be read.
pub struct Unavailable(pub String);

impl Dictionary for Unavailable {
    fn lookup(&self, _key: &LookupKey<'_>) -> Result<Vec<Candidate>, DictionaryError> {
        Ok(Vec::new())
    }

    fn learn(&self, _key: &LookupKey<'_>, _candidate: &Candidate) -> Result<(), DictionaryError> {
        Err(DictionaryError::new(format!("nothing is learned: {}", self.0)))
    }

    fn forget(&self, key: &LookupKey<'_>, candidate: &Candidate) -> Result<(), DictionaryError> {
        self.learn(key, candidate)
    }
}

pub struct Refusing(pub String);

impl Dictionary for Refusing {
    fn lookup(&self, _key: &LookupKey<'_>) -> Result<Vec<Candidate>, DictionaryError> {
        Err(DictionaryError::new(self.0.clone()))
    }

    fn learn(&self, _key: &LookupKey<'_>, _candidate: &Candidate) -> Result<(), DictionaryError> {
        Err(DictionaryError::new(self.0.clone()))
    }

    fn forget(&self, key: &LookupKey<'_>, candidate: &Candidate) -> Result<(), DictionaryError> {
        self.learn(key, candidate)
    }
}

#[cfg(test)]
mod tests {
    use std::{
        env, fs,
        path::{Path, PathBuf},
        process,
        time::Instant,
    };

    use super::*;

    const LONG: Duration = Duration::from_secs(60);

    fn scratch(name: &str) -> PathBuf {
        let directory = env::temp_dir().join(format!("uyskk-learning-test-{}-{name}", process::id()));
        let _ = fs::remove_dir_all(&directory);
        directory
    }

    fn learner(path: &Path, delay: Duration) -> Learner {
        let dictionary = PersonalDictionary::open(path, |_, e| panic!("{e}")).unwrap();
        Learner::start(dictionary, delay, |error| panic!("{error}"))
    }

    fn key(stem: &str) -> LookupKey<'_> {
        LookupKey { stem, okuri: None }
    }

    fn wait_for(path: &Path) -> String {
        let started = Instant::now();
        loop {
            if let Ok(text) = fs::read_to_string(path) {
                return text;
            }
            assert!(
                started.elapsed() < Duration::from_secs(10),
                "{} was not saved",
                path.display()
            );
            thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn saves_once_learning_has_been_quiet() {
        let directory = scratch("quiet");
        let path = directory.join("personal.dic");
        let learner = learner(&path, Duration::from_millis(300));
        learner.learn(&key("かんじ"), &Candidate::new("漢字")).unwrap();
        learner.learn(&key("かんじ"), &Candidate::new("感じ")).unwrap();
        assert!(!path.exists());
        assert_eq!(learner.lookup(&key("かんじ")).unwrap().len(), 2);
        assert!(wait_for(&path).contains("かんじ /感じ/漢字/\n"));
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn saves_at_once_when_it_is_dropped() {
        let directory = scratch("dropped");
        let path = directory.join("personal.dic");
        let learner = learner(&path, LONG);
        learner.learn(&key("かんじ"), &Candidate::new("漢字")).unwrap();
        drop(learner);
        assert!(wait_for(&path).contains("かんじ /漢字/\n"));
        fs::remove_dir_all(directory).unwrap();
    }

    fn texts(dictionary: &impl Dictionary, stem: &str) -> Vec<String> {
        let candidates = dictionary.lookup(&key(stem)).unwrap();
        candidates.into_iter().map(|candidate| candidate.text).collect()
    }

    #[test]
    fn what_was_learned_comes_first_after_a_restart() {
        let directory = scratch("restart");
        let directories = Directories {
            config: directory.join("config"),
            data: directory.join("data"),
            cache: directory.join("cache"),
        };
        fs::create_dir_all(&directories.config).unwrap();
        fs::write(directories.config.join("base.dic"), "かんじ /漢字;文字/幹事/感じ/\n").unwrap();
        fs::write(
            directories.config.join("config.toml"),
            "[[dictionaries]]\npath = \"base.dic\"\n",
        )
        .unwrap();
        let settings = Settings::load(&directories.config).unwrap();

        let dictionaries = open(&settings, &directories, LONG, |warning| panic!("{warning}"));
        assert_eq!(texts(&dictionaries, "かんじ"), ["漢字", "幹事", "感じ"]);
        dictionaries.learn(&key("かんじ"), &Candidate::new("感じ")).unwrap();
        dictionaries.learn(&key("とうろく"), &Candidate::new("登録")).unwrap();
        dictionaries.learn(&key("かんじ"), &Candidate::new("監事")).unwrap();
        dictionaries.forget(&key("かんじ"), &Candidate::new("監事")).unwrap();
        dictionaries.learn(&key("かんじ"), &Candidate::new("感じ")).unwrap();
        assert_eq!(texts(&dictionaries, "かんじ"), ["感じ", "漢字", "幹事"]);
        drop(dictionaries);
        wait_for(&directories.data.join("personal.dic"));

        let dictionaries = open(&settings, &directories, LONG, |warning| panic!("{warning}"));
        assert_eq!(texts(&dictionaries, "かんじ"), ["感じ", "漢字", "幹事"]);
        assert_eq!(texts(&dictionaries, "とうろく"), ["登録"]);
        let annotated = dictionaries.lookup(&key("かんじ")).unwrap();
        assert_eq!(annotated[1].annotation.as_deref(), Some("文字"));
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn a_personal_dictionary_that_cannot_be_read_is_left_alone() {
        let directory = scratch("broken");
        let directories = Directories {
            config: directory.clone(),
            data: directory.clone(),
            cache: directory.clone(),
        };
        fs::create_dir_all(&directory).unwrap();
        fs::write(directory.join("personal.dic"), [b'a', 0x80, 0x80]).unwrap();
        let dictionaries = open(&Settings::default(), &directories, LONG, |_| {});
        assert!(dictionaries.learn(&key("かんじ"), &Candidate::new("漢字")).is_err());
        assert_eq!(texts(&dictionaries, "かんじ"), [""; 0]);
        drop(dictionaries);
        assert_eq!(fs::read(directory.join("personal.dic")).unwrap(), [b'a', 0x80, 0x80]);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn requests_wait_until_the_dictionaries_are_loaded() {
        let loading = Arc::new(Loading::default());
        let asking = Arc::clone(&loading);
        let asked = thread::spawn(move || texts(&*asking, "かんじ"));
        thread::sleep(Duration::from_millis(50));
        assert!(!asked.is_finished());
        let mut dictionaries = DictionaryStack::default();
        dictionaries.push(PersonalDictionary::default());
        dictionaries.learn(&key("かんじ"), &Candidate::new("漢字")).unwrap();
        loading.finish(dictionaries);
        assert_eq!(asked.join().unwrap(), ["漢字"]);
    }

    #[test]
    fn a_refusing_dictionary_answers_everything_with_its_reason() {
        let mut dictionaries = DictionaryStack::default();
        dictionaries.push(Refusing("config.toml: malformed".to_owned()));
        let error = Err(DictionaryError::new("config.toml: malformed"));
        assert_eq!(dictionaries.lookup(&key("かんじ")), error.clone().map(|()| Vec::new()));
        assert_eq!(dictionaries.learn(&key("かんじ"), &Candidate::new("漢字")), error);
        assert_eq!(dictionaries.forget(&key("かんじ"), &Candidate::new("漢字")), error);
    }

    #[test]
    fn an_unavailable_dictionary_refuses_to_learn() {
        let unavailable = Unavailable("personal.dic: invalid data".to_owned());
        assert_eq!(unavailable.lookup(&key("かんじ")), Ok(Vec::new()));
        let error = unavailable.learn(&key("かんじ"), &Candidate::new("漢字")).unwrap_err();
        assert_eq!(error.to_string(), "nothing is learned: personal.dic: invalid data");
    }
}
