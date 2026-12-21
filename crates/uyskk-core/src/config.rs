use crate::{keymap::Keymap, romaji::RomajiTable};

#[derive(Debug, Clone, Default)]
pub struct Config {
    pub romaji: RomajiTable,
    pub keymap: Keymap,
}
