use std::{
    io,
    path::Path,
    sync::{
        Arc, OnceLock,
        mpsc::{self, Receiver, Sender},
    },
    thread,
    time::{Duration, Instant},
};

use uyskk_core::{Candidate, Dictionary, DictionaryError, LookupKey};
use uyskk_dictionary::{DictionaryStack, PersonalDictionary};

pub fn open_personal(path: &Path, save_delay: Duration, warn: fn(String)) -> Result<Learner, String> {
    let opened = PersonalDictionary::open(path, |line, reason| {
        warn(format!("{}:{line}: {reason}", path.display()));
    });
    match opened {
        Ok(dictionary) => {
            let path = path.to_owned();
            let report = move |error| warn(format!("{}: {error}", path.display()));
            Ok(Learner::start(dictionary, save_delay, report))
        }
        Err(error) => {
            let reason = format!("{}: {error}", path.display());
            warn(reason.clone());
            Err(reason)
        }
    }
}

#[derive(Default)]
pub struct Loading(OnceLock<DictionaryStack>);

impl Loading {
    pub fn finish(&self, dictionaries: DictionaryStack) -> Result<(), DictionaryStack> {
        self.0.set(dictionaries)
    }
}

impl From<DictionaryStack> for Loading {
    fn from(dictionaries: DictionaryStack) -> Self {
        Self(OnceLock::from(dictionaries))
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

    fn complete(&self, prefix: &str) -> Result<Vec<String>, DictionaryError> {
        self.0.wait().complete(prefix)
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

    pub fn save(&self) -> io::Result<()> {
        self.dictionary.save().map(|_| ())
    }

    pub fn set_strict(&self, strict: bool) {
        self.dictionary.set_strict(strict);
    }
}

fn save_wait(elapsed: Duration, delay: Duration) -> Option<Duration> {
    let remaining = delay.saturating_mul(5).saturating_sub(elapsed);
    (!remaining.is_zero()).then_some(delay.min(remaining))
}

fn save_when_quiet(
    dictionary: &PersonalDictionary,
    changes: &Receiver<()>,
    delay: Duration,
    report: impl Fn(io::Error),
) {
    while changes.recv().is_ok() {
        let started = Instant::now();
        while let Some(wait) = save_wait(started.elapsed(), delay) {
            if changes.recv_timeout(wait).is_err() {
                break;
            }
        }
        while let Err(error) = dictionary.save() {
            report(error);
            let failed = Instant::now();
            while let Some(wait) = delay.checked_sub(failed.elapsed()) {
                match changes.recv_timeout(wait) {
                    Ok(()) => continue,
                    Err(mpsc::RecvTimeoutError::Timeout) => break,
                    Err(mpsc::RecvTimeoutError::Disconnected) => return,
                }
            }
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

    fn complete(&self, prefix: &str) -> Result<Vec<String>, DictionaryError> {
        self.dictionary.complete(prefix)
    }
}

pub struct ReadOnly(pub Arc<dyn Dictionary + Send + Sync>);

impl Dictionary for ReadOnly {
    fn lookup(&self, key: &LookupKey<'_>) -> Result<Vec<Candidate>, DictionaryError> {
        self.0.lookup(key)
    }

    fn complete(&self, prefix: &str) -> Result<Vec<String>, DictionaryError> {
        self.0.complete(prefix)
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

    fn complete(&self, _prefix: &str) -> Result<Vec<String>, DictionaryError> {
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
    use std::{env, fs, path::PathBuf, process, time::Instant};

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
        LookupKey {
            stem,
            okuri: None,
            numbers: &[],
        }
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
    fn continuous_typing_cannot_postpone_a_save_indefinitely() {
        let delay = Duration::from_secs(2);
        assert_eq!(save_wait(Duration::ZERO, delay), Some(delay));
        assert_eq!(save_wait(Duration::from_secs(9), delay), Some(Duration::from_secs(1)));
        assert_eq!(save_wait(Duration::from_secs(10), delay), None);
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
    fn retries_after_a_write_failure_without_another_change() {
        let directory = scratch("retry");
        let path = directory.join("personal.dic");
        let dictionary = PersonalDictionary::open(&path, |_, e| panic!("{e}")).unwrap();
        fs::create_dir_all(&path).unwrap();
        let blocked = path.clone();
        let learner = Learner::start(dictionary, Duration::from_millis(20), move |_| {
            fs::remove_dir(&blocked).unwrap();
        });
        learner.learn(&key("かんじ"), &Candidate::new("漢字")).unwrap();
        assert!(wait_for(&path).contains("かんじ /漢字/"));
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

    #[test]
    fn saves_at_once_when_it_is_asked_to() {
        let directory = scratch("asked");
        let path = directory.join("personal.dic");
        let learner = learner(&path, LONG);
        learner.learn(&key("かんじ"), &Candidate::new("漢字")).unwrap();
        learner.save().unwrap();
        assert!(fs::read_to_string(&path).unwrap().contains("かんじ /漢字/\n"));
        fs::remove_dir_all(directory).unwrap();
    }

    fn texts(dictionary: &impl Dictionary, stem: &str) -> Vec<String> {
        let candidates = dictionary.lookup(&key(stem)).unwrap();
        candidates.into_iter().map(|candidate| candidate.text).collect()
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
        assert!(loading.finish(dictionaries).is_ok());
        assert_eq!(asked.join().unwrap(), ["漢字"]);
        assert!(loading.finish(DictionaryStack::default()).is_err());
        assert_eq!(texts(&*loading, "かんじ"), ["漢字"]);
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
