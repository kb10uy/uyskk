use std::sync::Arc;

use uyskk_core::{Candidates, Choice, Config, Dictionary, Engine, InputMode, KeyEvent, ProcessResult};

use crate::report;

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
    fn new(candidates: &Candidates<'_>, config: &Config) -> Option<Self> {
        let page = candidates.page.clone()?;
        let total = candidates.items.len();
        let mut labels = candidates.labels.chars();
        let rows = candidates.items[page.clone()].iter().map(|candidate| Row {
            label: labels
                .next()
                .map_or_else(String::new, |label| format!("{}. ", label.to_ascii_uppercase())),
            text: candidate.text.clone(),
            annotation: candidate.annotation.clone().unwrap_or_default(),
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

/// The engine of one input context and the state that C++ reads after a key.
pub struct Session {
    config: Arc<Config>,
    engine: Engine,
    committed: String,
    preedit: String,
    page: Option<Page>,
}

impl Session {
    pub fn new(config: Arc<Config>, dictionary: Arc<dyn Dictionary>, mode: InputMode) -> Self {
        let mut engine = Engine::new(Arc::clone(&config), dictionary);
        engine.set_mode(mode);
        Self {
            config,
            engine,
            committed: String::new(),
            preedit: String::new(),
            page: None,
        }
    }

    pub fn process_key(&mut self, key: &KeyEvent) -> bool {
        let result = self.engine.process_key(key);
        self.accept(result)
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
        if let Some(error) = result.error {
            report(error.to_string());
        }
        self.committed = result.committed;
        let snapshot = self.engine.snapshot();
        self.preedit = snapshot.preedit.to_string();
        self.page = snapshot
            .candidates
            .and_then(|candidates| Page::new(&candidates, &self.config));
        result.consumed
    }

    pub fn mode(&self) -> InputMode {
        self.engine.mode()
    }

    /// Select a mode, which discards what is being composed.
    pub fn set_mode(&mut self, mode: InputMode) {
        self.engine.set_mode(mode);
        self.clear();
    }

    pub fn reset(&mut self) {
        self.engine.reset();
        self.clear();
    }

    fn clear(&mut self) {
        self.committed.clear();
        self.preedit.clear();
        self.page = None;
    }

    pub fn committed(&self) -> &str {
        &self.committed
    }

    pub fn preedit(&self) -> &str {
        &self.preedit
    }

    pub fn page(&self) -> Option<&Page> {
        self.page.as_ref()
    }
}
