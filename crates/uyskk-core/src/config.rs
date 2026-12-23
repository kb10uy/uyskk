mod keymap;
mod romaji;

use std::ops::Range;

pub use keymap::{Function, Keymap, ParseFunctionError};
pub use romaji::RomajiTable;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CandidateList {
    pub inline: usize,
    pub page_size: usize,
    pub labels: Vec<String>,
}

impl CandidateList {
    pub fn page(&self, selected: usize, total: usize) -> Option<Range<usize>> {
        let listed = selected.checked_sub(self.inline)?;
        let start = self.inline + listed / self.size() * self.size();
        Some(start..total.min(start + self.size()))
    }

    pub(crate) fn size(&self) -> usize {
        self.page_size.max(1)
    }

    pub(crate) fn row(&self, label: char) -> Option<usize> {
        let row = |labels: &String| labels.chars().take(self.size()).position(|ch| ch == label);
        self.labels.iter().find_map(row)
    }
}

impl Default for CandidateList {
    fn default() -> Self {
        Self {
            inline: 4,
            page_size: 7,
            labels: vec!["asdfjkl".to_owned(), "1234567".to_owned()],
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SelectionBackspace {
    #[default]
    Commit,
    Previous,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Behavior {
    pub auto_start_conversion: Vec<String>,
    pub commit_unique_candidate: bool,
    pub backspace_in_selection: SelectionBackspace,
    pub delete_okuri_on_cancel: bool,
}

#[derive(Debug, Clone, Default)]
pub struct Config {
    pub romaji: RomajiTable,
    pub keymap: Keymap,
    pub candidate_list: CandidateList,
    pub behavior: Behavior,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_start_after_the_inline_candidates() {
        let list = CandidateList::default();
        assert_eq!(list.page(0, 20), None);
        assert_eq!(list.page(3, 20), None);
        assert_eq!(list.page(4, 20), Some(4..11));
        assert_eq!(list.page(10, 20), Some(4..11));
        assert_eq!(list.page(11, 20), Some(11..18));
        assert_eq!(list.page(19, 20), Some(18..20));
    }

    #[test]
    fn a_list_without_inline_candidates_starts_at_the_first() {
        let list = CandidateList {
            inline: 0,
            page_size: 0,
            ..CandidateList::default()
        };
        assert_eq!(list.page(0, 3), Some(0..1));
        assert_eq!(list.page(2, 3), Some(2..3));
    }

    #[test]
    fn every_label_set_names_the_rows_of_a_page() {
        let list = CandidateList::default();
        assert_eq!(list.row('a'), Some(0));
        assert_eq!(list.row('l'), Some(6));
        assert_eq!(list.row('3'), Some(2));
        assert_eq!(list.row('8'), None);
        assert_eq!(list.row('q'), None);
        let short = CandidateList {
            page_size: 3,
            ..CandidateList::default()
        };
        assert_eq!(short.row('d'), Some(2));
        assert_eq!(short.row('f'), None);
    }
}
