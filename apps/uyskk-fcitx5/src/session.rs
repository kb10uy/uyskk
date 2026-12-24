use std::sync::Arc;

use uyskk_core::{Candidates, Choice, Config, Engine, InputMode, KeyEvent, ProcessResult};

use crate::{OpenShelf, report};

pub struct Row {
    pub label: String,
    pub text: String,
    pub annotation: String,
}

/// The page of the candidate list to show.
pub struct Page {
    pub rows: Vec<Row>,
    pub selected: usize,
    pub has_previous: bool,
    pub has_next: bool,
    pub position: String,
}

impl Page {
    fn new(candidates: &Candidates<'_>, config: &Config, annotations: bool) -> Option<Self> {
        let page = candidates.page.clone()?;
        let total = candidates.items.len();
        let mut labels = candidates.labels.chars();
        let rows = candidates.items[page.clone()].iter().map(|candidate| Row {
            label: labels
                .next()
                .map_or_else(String::new, |label| format!("{}. ", label.to_ascii_uppercase())),
            text: candidate.text.clone(),
            annotation: candidate.annotation.clone().filter(|_| annotations).unwrap_or_default(),
        });
        let before = page.start.checked_sub(1);
        Some(Self {
            rows: rows.collect(),
            selected: candidates.selected - page.start,
            has_previous: before.is_some_and(|index| config.candidate_list.page(index, total).is_some()),
            has_next: page.end < total,
            position: format!("{} / {total}", candidates.selected + 1),
        })
    }
}

fn notice(message: &str) -> String {
    format!("uySKK: {}", message.lines().next().unwrap_or_default().trim_end())
}

/// The engine of one input context and the state that C++ reads after a key.
pub struct Session {
    shared: OpenShelf,
    config: Arc<Config>,
    engine: Engine,
    committed: String,
    preedit: String,
    cursor: usize,
    page: Option<Page>,
    notice: String,
}

impl Session {
    pub fn new(shared: OpenShelf, mode: InputMode) -> Self {
        let config = Arc::clone(&shared.view.borrow().config);
        let mut engine = Engine::new(Arc::clone(&config), shared.shelf.clone());
        engine.set_mode(mode);
        Self {
            shared,
            config,
            engine,
            committed: String::new(),
            preedit: String::new(),
            cursor: 0,
            page: None,
            notice: String::new(),
        }
    }

    pub fn process_key(&mut self, key: &KeyEvent) -> bool {
        self.follow_config();
        let result = self.engine.process_key(key);
        self.accept(result)
    }

    /// Whether the key asks for `paste` with the text of the clipboard instead of `process_key`.
    pub fn pastes(&mut self, key: &KeyEvent) -> bool {
        self.follow_config();
        self.engine.pastes(key)
    }

    pub fn paste(&mut self, text: &str) -> bool {
        let result = self.engine.paste(text);
        self.accept(result)
    }

    // Only a key applies a new configuration, so that a row that is clicked is the one that was shown.
    fn follow_config(&mut self) {
        let config = Arc::clone(&self.shared.view.borrow().config);
        if !Arc::ptr_eq(&config, &self.config) {
            self.engine.set_config(Arc::clone(&config));
            self.config = config;
        }
    }

    /// Commit the candidate on a row of the page.
    pub fn select(&mut self, row: usize) -> bool {
        self.engine.choose(Choice::Row(row)).consumed && self.choose(Choice::Commit)
    }

    pub fn choose(&mut self, choice: Choice) -> bool {
        let result = self.engine.choose(choice);
        self.accept(result)
    }

    fn accept(&mut self, result: ProcessResult) -> bool {
        self.committed = result.committed;
        let snapshot = self.engine.snapshot();
        // What a lookup led to is where the user pauses. Typing would dismiss the notice at once.
        let looked_up = snapshot.candidates.is_some() || !snapshot.preedit.registrations.is_empty();
        self.preedit = snapshot.preedit.to_string();
        self.cursor = snapshot.preedit.cursor();
        let annotations = self.shared.view.borrow().annotations;
        self.page = snapshot
            .candidates
            .and_then(|candidates| Page::new(&candidates, &self.config, annotations));
        self.notice = match result.error {
            Some(error) => {
                report(error.to_string());
                notice(&error.to_string())
            }
            None if looked_up => self
                .shared
                .shelf
                .take_unread()
                .map_or_else(String::new, |reason| notice(&reason)),
            None => String::new(),
        };
        result.consumed
    }

    /// Read the configuration again for every session, and tell the outcome in this one.
    pub fn reload(&mut self) {
        self.committed.clear();
        self.notice = match self.shared.reload() {
            Ok(()) => notice("設定を再読み込みしました"),
            Err(reason) => notice(&reason),
        };
    }

    pub fn update(&mut self) {
        self.committed.clear();
        self.notice = match self.shared.shelf.update() {
            Ok(()) => notice("辞書の更新を始めました"),
            Err(reason) => notice(&reason),
        };
    }

    pub fn mode(&self) -> InputMode {
        self.engine.mode()
    }

    pub fn set_learning(&mut self, learning: bool) {
        self.engine.set_learning(learning);
    }

    /// Select a mode, which discards what is being composed.
    pub fn set_mode(&mut self, mode: InputMode) {
        self.engine.set_mode(mode);
        self.clear();
    }

    /// Select a mode with a key, which leaves what is being composed alone if the mode is the current one.
    pub fn switch_mode(&mut self, mode: InputMode) {
        if mode == self.mode() {
            self.committed.clear();
            self.notice.clear();
        } else {
            self.set_mode(mode);
        }
    }

    pub fn reset(&mut self) {
        self.engine.reset();
        self.clear();
    }

    fn clear(&mut self) {
        self.committed.clear();
        self.preedit.clear();
        self.cursor = 0;
        self.page = None;
        self.notice.clear();
    }

    pub fn committed(&self) -> &str {
        &self.committed
    }

    pub fn preedit(&self) -> &str {
        &self.preedit
    }

    /// The UTF-8 byte offset of the caret in the preedit.
    pub fn cursor(&self) -> usize {
        self.cursor
    }

    pub fn notice(&self) -> &str {
        &self.notice
    }

    pub fn dismiss_notice(&mut self) {
        self.notice.clear();
    }

    pub fn page(&self) -> Option<&Page> {
        self.page.as_ref()
    }
}
