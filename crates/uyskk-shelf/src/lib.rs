mod fetch;
mod learning;
mod rule;
mod settings;

use std::{
    collections::HashMap,
    mem,
    panic::{self, AssertUnwindSafe},
    path::{Path, PathBuf},
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, RwLock},
    thread,
    time::{Duration, Instant},
};

use uyskk_core::{Candidate, Dictionary, DictionaryError, LookupKey};
use uyskk_dictionary::{DictionaryStack, Numeric};
use uyskk_protocol::FrontendSettings;

use learning::{Learner, Loading, ReadOnly, Refusing, Unavailable};
pub use settings::Directories;
use settings::{OkuriganaMatch, Settings};

const FETCH_INTERVAL: Duration = Duration::from_secs(60);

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
    unread: Mutex<Vec<String>>,
}

#[derive(Clone)]
struct Job {
    settings: Arc<Settings>,
    learner: Arc<dyn Dictionary + Send + Sync>,
}

#[derive(Default)]
struct Queue {
    loading: bool,
    next: Option<Job>,
    latest: Option<Job>,
}

#[derive(Default)]
struct Fetching {
    running: bool,
    pending: Option<bool>,
    attempts: HashMap<String, (Instant, Option<String>)>,
    failures: Vec<String>,
}

struct Shared {
    directories: Directories,
    warn: fn(String),
    fetch_interval: Duration,
    served: RwLock<Served>,
    queue: Mutex<Queue>,
    settled: Condvar,
    fetching: Mutex<Fetching>,
}

impl Shared {
    fn queue(&self) -> MutexGuard<'_, Queue> {
        self.queue.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn fetching(&self) -> MutexGuard<'_, Fetching> {
        self.fetching.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn enqueue(self: &Arc<Self>, job: Job) -> Result<(), String> {
        let mut queue = self.queue();
        if queue.loading {
            queue.next = Some(job.clone());
        } else {
            let shared = Arc::clone(self);
            let first = job.clone();
            thread::Builder::new()
                .spawn(move || shared.load(first))
                .map_err(|error| format!("the dictionaries cannot be loaded: {error}"))?;
            queue.loading = true;
        }
        queue.latest = Some(job);
        Ok(())
    }

    fn load(&self, mut job: Job) {
        loop {
            let opened = panic::catch_unwind(AssertUnwindSafe(|| {
                job.settings.open_dictionaries(&self.directories, self.warn)
            }));
            let (mut dictionaries, unread) = opened.unwrap_or_else(|_| {
                let reason = "the dictionaries could not be loaded".to_owned();
                (self.warn)(reason.clone());
                let mut refusing = DictionaryStack::default();
                refusing.push(Refusing(reason));
                (refusing, Vec::new())
            });
            dictionaries.push(job.learner);
            let mut served = self.served.write().unwrap_or_else(PoisonError::into_inner);
            let replaced = served
                .dictionaries
                .finish(dictionaries)
                .err()
                .map(|dictionaries| mem::replace(&mut served.dictionaries, Arc::new(Loading::from(dictionaries))));
            served.unread = Mutex::new(unread);
            drop(served);
            drop(replaced);
            let mut queue = self.queue();
            match queue.next.take() {
                Some(next) => job = next,
                None => {
                    queue.loading = false;
                    self.settled.notify_all();
                    return;
                }
            }
        }
    }

    fn start_fetching(self: &Arc<Self>, refresh: bool) {
        let mut fetching = self.fetching();
        if fetching.running {
            fetching.pending = Some(fetching.pending.unwrap_or(false) || refresh);
            return;
        }
        let shared = Arc::clone(self);
        match thread::Builder::new().spawn(move || shared.fetch(refresh)) {
            Ok(_) => fetching.running = true,
            Err(error) => (self.warn)(format!("the dictionaries cannot be fetched: {error}")),
        }
    }

    fn fetch(self: &Arc<Self>, mut refresh: bool) {
        let agent = fetch::agent();
        loop {
            let latest = self.queue().latest.clone();
            let urls: Vec<String> = latest
                .iter()
                .flat_map(|job| job.settings.urls())
                .map(str::to_owned)
                .collect();
            let mut changed = false;
            let mut failures = Vec::new();
            for url in urls {
                let cache = fetch::cache_path(&self.directories.cache, &url);
                if !refresh && cache.exists() {
                    continue;
                }
                let recent = self.fetching().attempts.get(&url).and_then(|(at, failure)| {
                    let recent = at.elapsed() < self.fetch_interval;
                    recent.then(|| failure.clone())
                });
                let failure = recent.unwrap_or_else(|| {
                    let fetched = panic::catch_unwind(AssertUnwindSafe(|| fetch::fetch(&agent, &url, &cache)));
                    let failure = match fetched {
                        Ok(Ok(fetched)) => {
                            changed |= fetched;
                            None
                        }
                        Ok(Err(error)) => Some(format!("{url}: {error}")),
                        Err(_) => Some(format!("{url}: the dictionary could not be fetched")),
                    };
                    if let Some(reason) = &failure {
                        (self.warn)(reason.clone());
                    }
                    let attempt = (Instant::now(), failure.clone());
                    self.fetching().attempts.insert(url, attempt);
                    failure
                });
                failures.extend(failure);
            }
            let latest = self.queue().latest.clone();
            if let Some(job) = latest.filter(|_| changed)
                && let Err(reason) = self.enqueue(job)
            {
                (self.warn)(reason);
            }
            let mut fetching = self.fetching();
            fetching.failures = failures;
            match fetching.pending.take() {
                Some(next) => refresh = next,
                None => {
                    fetching.running = false;
                    return;
                }
            }
        }
    }
}

pub struct Shelf {
    save_delay: Duration,
    personal: Mutex<HashMap<PathBuf, Arc<Learner>>>,
    shared: Arc<Shared>,
}

impl Shelf {
    pub fn open(directories: Directories, save_delay: Duration, warn: fn(String)) -> Self {
        Self::open_fetching_every(FETCH_INTERVAL, directories, save_delay, warn)
    }

    fn open_fetching_every(
        fetch_interval: Duration,
        directories: Directories,
        save_delay: Duration,
        warn: fn(String),
    ) -> Self {
        let refusing = Arc::new(Loading::default());
        let shelf = Self {
            save_delay,
            personal: Mutex::default(),
            shared: Arc::new(Shared {
                directories,
                warn,
                fetch_interval,
                served: RwLock::new(Served {
                    settings: FrontendSettings::default(),
                    dictionaries: Arc::clone(&refusing),
                    unread: Mutex::default(),
                }),
                queue: Mutex::default(),
                settled: Condvar::new(),
                fetching: Mutex::default(),
            }),
        };
        if let Err(reason) = shelf.reload() {
            let mut dictionaries = DictionaryStack::default();
            dictionaries.push(Refusing(reason));
            let _ = refusing.finish(dictionaries);
        }
        shelf
    }

    fn dictionaries(&self) -> Arc<Loading> {
        let served = self.shared.served.read().unwrap_or_else(PoisonError::into_inner);
        Arc::clone(&served.dictionaries)
    }

    pub fn settings(&self) -> FrontendSettings {
        let served = self.shared.served.read().unwrap_or_else(PoisonError::into_inner);
        served.settings.clone()
    }

    /// Take the reason why a dictionary was left out or not fetched, one for each. They are known once a lookup has
    /// been answered.
    pub fn take_unread(&self) -> Option<String> {
        let served = self.shared.served.read().unwrap_or_else(PoisonError::into_inner);
        let unread = served.unread.lock().unwrap_or_else(PoisonError::into_inner).pop();
        unread.or_else(|| self.shared.fetching().failures.pop())
    }

    pub fn settle(&self) {
        let queue = self.shared.queue();
        drop(
            self.shared
                .settled
                .wait_while(queue, |queue| queue.loading)
                .unwrap_or_else(PoisonError::into_inner),
        );
    }

    pub fn reload(&self) -> Result<(), String> {
        let shared = &self.shared;
        let mut personal = self.personal.lock().unwrap_or_else(PoisonError::into_inner);
        let (settings, frontend) = Settings::load(&shared.directories.config).map_err(|error| {
            let reason = error.to_string();
            (shared.warn)(reason.clone());
            reason
        })?;
        let path = settings.personal_path(&shared.directories);
        let key = personal_key(&path);
        let opened = match personal.get(&key) {
            Some(learner) => Ok(Arc::clone(learner)),
            None => learning::open_personal(&path, self.save_delay, shared.warn)
                .map(|learner| Arc::clone(personal.entry(key).or_insert(Arc::new(learner)))),
        };
        let mut learner: Arc<dyn Dictionary + Send + Sync> = match opened {
            Ok(learner) => {
                learner.set_strict(settings.behavior.okurigana_match == OkuriganaMatch::Strict);
                learner
            }
            Err(reason) => Arc::new(Unavailable(reason)),
        };
        if !settings.behavior.learning {
            learner = Arc::new(ReadOnly(learner));
        }
        let fetched = settings.urls().next().is_some();
        let settings = Arc::new(settings);
        shared.enqueue(Job { settings, learner })?;
        shared.served.write().unwrap_or_else(PoisonError::into_inner).settings = frontend;
        if fetched {
            shared.start_fetching(false);
        }
        Ok(())
    }

    pub fn update(&self) -> Result<(), String> {
        let latest = self.shared.queue().latest.clone();
        if !latest.is_some_and(|job| job.settings.urls().next().is_some()) {
            return Err("no dictionary has a `url`".to_owned());
        }
        self.shared.start_fetching(true);
        Ok(())
    }

    /// Save what was learned without waiting for the delay, for a process that is about to exit.
    pub fn save(&self) {
        let personal = self.personal.lock().unwrap_or_else(PoisonError::into_inner);
        for (path, learner) in &*personal {
            if let Err(error) = learner.save() {
                (self.shared.warn)(format!("{}: {error}", path.display()));
            }
        }
    }
}

impl Dictionary for Shelf {
    fn lookup(&self, key: &LookupKey<'_>) -> Result<Vec<Candidate>, DictionaryError> {
        Numeric(self.dictionaries()).lookup(key)
    }

    fn learn(&self, key: &LookupKey<'_>, candidate: &Candidate) -> Result<(), DictionaryError> {
        Numeric(self.dictionaries()).learn(key, candidate)
    }

    fn forget(&self, key: &LookupKey<'_>, candidate: &Candidate) -> Result<(), DictionaryError> {
        Numeric(self.dictionaries()).forget(key, candidate)
    }

    fn complete(&self, prefix: &str) -> Result<Vec<String>, DictionaryError> {
        self.dictionaries().complete(prefix)
    }
}

#[cfg(test)]
mod tests {
    use std::{
        env, fs, process,
        time::{Duration, Instant},
    };

    use super::*;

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
        LookupKey {
            stem,
            okuri: None,
            numbers: &[],
        }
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
    fn converts_numbers_and_learns_the_entry_that_converted_them() {
        let directory = scratch("numeric");
        fs::write(directory.join("config").join("base.dic"), "#かい /#1回/#3回/\n").unwrap();
        configure(&directory, "[[dictionaries]]\npath = \"base.dic\"\n");
        let shelf = open(&directory, |warning| panic!("{warning}"));
        assert_eq!(texts(&shelf, "12かい"), ["１２回", "十二回"]);
        let chosen = shelf.lookup(&key("12かい")).unwrap().remove(1);
        shelf.learn(&key("12かい"), &chosen).unwrap();
        assert_eq!(texts(&shelf, "3かい"), ["三回", "３回"]);
        shelf.save();
        let saved = fs::read_to_string(directory.join("data").join(PERSONAL)).unwrap();
        assert!(saved.contains("#かい /#3回/\n"), "{saved}");
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn reading_the_configuration_again_replaces_the_settings_and_the_dictionaries() {
        let directory = scratch("reload");
        fs::write(directory.join("config").join("first.dic"), "かんじ /漢字/\n").unwrap();
        fs::write(directory.join("config").join("second.dic"), "かんじ /幹事/\n").unwrap();
        configure(&directory, "[[dictionaries]]\npath = \"first.dic\"\n");
        let shelf = open(&directory, |warning| panic!("{warning}"));
        assert_eq!(shelf.settings(), FrontendSettings::default());
        shelf.learn(&key("とうろく"), &Candidate::new("登録")).unwrap();
        assert_eq!(texts(&shelf, "かんじ"), ["漢字"]);

        configure(
            &directory,
            "[[dictionaries]]\npath = \"second.dic\"\n[view]\ncandidate_page_size = 3\n",
        );
        assert_eq!(texts(&shelf, "かんじ"), ["漢字"]);
        shelf.reload().unwrap();
        assert_eq!(shelf.settings().page_size, 3);
        shelf.settle();
        assert_eq!(texts(&shelf, "かんじ"), ["幹事"]);
        assert_eq!(texts(&shelf, "とうろく"), ["登録"]);
        assert!(!directory.join("data").join(PERSONAL).exists());
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn lookups_are_answered_while_the_configuration_is_read_again_and_again() {
        let directory = scratch("again");
        fs::write(directory.join("config").join("first.dic"), "かんじ /漢字/\n").unwrap();
        fs::write(directory.join("config").join("second.dic"), "かんじ /幹事/\n").unwrap();
        configure(&directory, "[[dictionaries]]\npath = \"first.dic\"\n");
        let shelf = open(&directory, |warning| panic!("{warning}"));
        assert_eq!(texts(&shelf, "かんじ"), ["漢字"]);
        for name in ["second", "first"].into_iter().cycle().take(41) {
            configure(&directory, &format!("[[dictionaries]]\npath = \"{name}.dic\"\n"));
            shelf.reload().unwrap();
            let answered = texts(&shelf, "かんじ");
            assert!(answered == ["漢字"] || answered == ["幹事"], "{answered:?}");
        }
        shelf.settle();
        assert_eq!(texts(&shelf, "かんじ"), ["幹事"]);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn a_dictionary_that_cannot_be_read_is_told_once_for_every_reading() {
        let directory = scratch("unread");
        fs::write(directory.join("config").join("base.dic"), "かんじ /漢字/\n").unwrap();
        configure(
            &directory,
            "[[dictionaries]]\npath = \"missing.dic\"\n[[dictionaries]]\npath = \"base.dic\"\n",
        );
        let shelf = open(&directory, |_| {});
        for _ in 0..2 {
            assert_eq!(texts(&shelf, "かんじ"), ["漢字"]);
            assert!(shelf.take_unread().unwrap().contains("missing.dic: "));
            assert_eq!(shelf.take_unread(), None);
            shelf.reload().unwrap();
            shelf.settle();
        }
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn a_configuration_that_cannot_be_read_again_changes_nothing() {
        let directory = scratch("malformed");
        fs::write(directory.join("config").join("base.dic"), "かんじ /漢字/\n").unwrap();
        configure(
            &directory,
            "[[dictionaries]]\npath = \"base.dic\"\n[view]\nchip_on_focus = false\n",
        );
        let shelf = open(&directory, |_| {});
        fs::create_dir_all(directory.join("config").join("rules")).unwrap();
        fs::write(
            directory.join("config").join("rules").join("broken.toml"),
            "[keymap.functions]\nfly = [\"a\"]\n",
        )
        .unwrap();
        configure(&directory, "rule = \"broken\"\n");
        let reason = shelf.reload().unwrap_err();
        assert!(
            reason.contains("broken.toml: ") && reason.contains("unknown function: fly"),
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
        assert_eq!(shelf.settings(), FrontendSettings::default());

        configure(&directory, "[[dictionaries]]\npath = \"base.dic\"\n");
        shelf.reload().unwrap();
        shelf.settle();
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
        shelf.settle();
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
        shelf.settle();
        assert_eq!(texts(&shelf, "かんじ"), [""; 0]);
        shelf.learn(&key("かんじ"), &Candidate::new("感じ")).unwrap();
        fs::remove_file(directory.join("config").join("config.toml")).unwrap();
        shelf.reload().unwrap();
        shelf.settle();
        assert_eq!(texts(&shelf, "かんじ"), ["漢字"]);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn a_shelf_that_is_set_not_to_learn_keeps_its_personal_dictionary_as_it_is() {
        let directory = scratch("readonly");
        let shelf = open(&directory, |warning| panic!("{warning}"));
        shelf.learn(&key("かんじ"), &Candidate::new("漢字")).unwrap();
        configure(&directory, "[behavior]\nlearning = false\n");
        shelf.reload().unwrap();
        shelf.settle();
        shelf.learn(&key("かんじ"), &Candidate::new("感じ")).unwrap();
        shelf.forget(&key("かんじ"), &Candidate::new("漢字")).unwrap();
        assert_eq!(texts(&shelf, "かんじ"), ["漢字"]);
        assert_eq!(shelf.complete("かん").unwrap(), ["かんじ"]);
        configure(&directory, "");
        shelf.reload().unwrap();
        shelf.settle();
        shelf.learn(&key("かんじ"), &Candidate::new("感じ")).unwrap();
        assert_eq!(texts(&shelf, "かんじ"), ["感じ", "漢字"]);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn the_personal_dictionary_follows_the_behavior_of_the_dictionaries() {
        let directory = scratch("personal-behavior");
        let learned = |shelf: &Shelf, kana: &'static str| {
            let okuri = Some(uyskk_core::Okuri { consonant: 'k', kana });
            let candidates = shelf
                .lookup(&LookupKey {
                    stem: "おお",
                    okuri,
                    numbers: &[],
                })
                .unwrap();
            candidates
                .into_iter()
                .map(|candidate| candidate.text)
                .collect::<Vec<_>>()
        };
        let shelf = open(&directory, |warning| panic!("{warning}"));
        for (kana, text) in [("く", "多"), ("き", "大")] {
            let okuri = Some(uyskk_core::Okuri { consonant: 'k', kana });
            let key = LookupKey {
                stem: "おお",
                okuri,
                numbers: &[],
            };
            shelf.learn(&key, &Candidate::new(text)).unwrap();
        }
        assert_eq!(learned(&shelf, "く"), ["多", "大"]);
        assert_eq!(texts(&shelf, "てすと"), [""; 0]);
        configure(
            &directory,
            "[behavior]\nokurigana_match = \"strict\"\nkatakana_candidate = true\n",
        );
        shelf.reload().unwrap();
        shelf.settle();
        assert_eq!(learned(&shelf, "け"), ["大", "多"]);
        assert_eq!(texts(&shelf, "てすと"), ["テスト"]);
        shelf.learn(&key("てすと"), &Candidate::new("テスト")).unwrap();
        configure(&directory, "");
        shelf.reload().unwrap();
        shelf.settle();
        assert_eq!(texts(&shelf, "てすと"), ["テスト"]);
        assert_eq!(texts(&shelf, "ほげ"), [""; 0]);
        fs::remove_dir_all(directory).unwrap();
    }

    fn open_fetching_every(interval: Duration, directory: &Path, warn: fn(String)) -> Shelf {
        let directories = Directories {
            config: directory.join("config"),
            data: directory.join("data"),
            cache: directory.join("cache"),
        };
        Shelf::open_fetching_every(interval, directories, LONG, warn)
    }

    fn fetched(shelf: &Shelf) {
        let started = Instant::now();
        while shelf.shared.fetching().running {
            assert!(started.elapsed() < Duration::from_secs(10), "the fetch did not end");
            thread::sleep(Duration::from_millis(5));
        }
        shelf.settle();
    }

    #[test]
    fn a_dictionary_with_a_url_is_fetched_once_and_again_only_when_asked() {
        use std::sync::atomic::{AtomicBool, Ordering};

        use fetch::testing::{Answer, site};

        static REVISED: AtomicBool = AtomicBool::new(false);
        let directory = scratch("fetched");
        let site = site(|_| {
            Answer::ok(if REVISED.load(Ordering::SeqCst) {
                "かんじ /幹事/\n"
            } else {
                "かんじ /感じ/\n"
            })
        });
        fs::write(directory.join("config").join("base.dic"), "かんじ /漢字/\n").unwrap();
        configure(
            &directory,
            &format!(
                "[[dictionaries]]\npath = \"base.dic\"\n[[dictionaries]]\nurl = \"{}/remote.dic\"\n",
                site.origin
            ),
        );
        let shelf = open_fetching_every(Duration::ZERO, &directory, |warning| panic!("{warning}"));
        fetched(&shelf);
        assert_eq!(texts(&shelf, "かんじ"), ["感じ", "漢字"]);
        assert_eq!(site.count(), 1);

        REVISED.store(true, Ordering::SeqCst);
        shelf.reload().unwrap();
        fetched(&shelf);
        assert_eq!(texts(&shelf, "かんじ"), ["感じ", "漢字"]);
        assert_eq!(site.count(), 1);

        shelf.update().unwrap();
        fetched(&shelf);
        assert_eq!(texts(&shelf, "かんじ"), ["幹事", "漢字"]);
        assert_eq!(site.count(), 2);
        shelf.update().unwrap();
        fetched(&shelf);
        assert_eq!(site.count(), 3);
        assert_eq!(shelf.take_unread(), None);
        drop(shelf);

        let again = open_fetching_every(Duration::ZERO, &directory, |warning| panic!("{warning}"));
        fetched(&again);
        assert_eq!(texts(&again, "かんじ"), ["幹事", "漢字"]);
        assert_eq!(site.count(), 3);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn a_dictionary_that_cannot_be_fetched_is_told_and_not_asked_for_again_too_soon() {
        use fetch::testing::{Answer, site};

        let directory = scratch("unfetched");
        let site = site(|_| Answer {
            status: "404 Not Found",
            headers: "",
            body: Vec::new(),
        });
        let url = format!("{}/absent.dic", site.origin);
        fs::write(directory.join("config").join("base.dic"), "かんじ /漢字/\n").unwrap();
        configure(
            &directory,
            &format!("[[dictionaries]]\npath = \"base.dic\"\n[[dictionaries]]\nurl = \"{url}\"\n"),
        );
        let shelf = open_fetching_every(LONG, &directory, |_| {});
        fetched(&shelf);
        assert_eq!(texts(&shelf, "かんじ"), ["漢字"]);
        let reason = shelf.take_unread().unwrap();
        assert!(
            reason.starts_with(&format!("{url}: ")) && reason.contains("404"),
            "{reason}"
        );
        assert_eq!(shelf.take_unread(), None);

        for _ in 0..3 {
            shelf.reload().unwrap();
            shelf.update().unwrap();
            fetched(&shelf);
            assert_eq!(shelf.take_unread().as_deref(), Some(reason.as_str()));
        }
        assert_eq!(site.count(), 1);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn a_shelf_without_a_url_has_nothing_to_update() {
        let directory = scratch("nothing-to-update");
        let shelf = open(&directory, |warning| panic!("{warning}"));
        assert_eq!(shelf.update(), Err("no dictionary has a `url`".to_owned()));
        assert!(!shelf.shared.fetching().running);
        fs::remove_dir_all(directory).unwrap();
    }
}
