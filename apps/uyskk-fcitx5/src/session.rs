use std::sync::Arc;

use uyskk_core::{Config, Dictionary, Engine, InputMode, KeyEvent};

use crate::report;

/// The engine of one input context and the texts that C++ reads after a key.
pub struct Session {
    engine: Engine,
    committed: String,
    preedit: String,
}

impl Session {
    pub fn new(config: Arc<Config>, dictionary: Arc<dyn Dictionary>, mode: InputMode) -> Self {
        let mut engine = Engine::new(config, dictionary);
        engine.set_mode(mode);
        Self {
            engine,
            committed: String::new(),
            preedit: String::new(),
        }
    }

    pub fn process_key(&mut self, key: &KeyEvent) -> bool {
        let result = self.engine.process_key(key);
        if let Some(error) = result.error {
            report(error.to_string());
        }
        self.committed = result.committed;
        self.preedit = self.engine.snapshot().preedit.to_string();
        result.consumed
    }

    pub fn reset(&mut self) {
        self.engine.reset();
        self.committed.clear();
        self.preedit.clear();
    }

    pub fn committed(&self) -> &str {
        &self.committed
    }

    pub fn preedit(&self) -> &str {
        &self.preedit
    }
}
