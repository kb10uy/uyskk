use uyskk_core::Candidates;

pub const PADDING: f32 = 4.0;
pub const ROW_HEIGHT: f32 = 28.0;
pub const ROW_PADDING: f32 = 8.0;
pub const ANNOTATION_GAP: f32 = 12.0;
pub const LABEL_WIDTH: f32 = 12.0;
pub const LABEL_GAP: f32 = 8.0;
pub const FOOTER_HEIGHT: f32 = 22.0;
pub const MAX_WIDTH: f32 = 320.0;

const CHROME_WIDTH: f32 = 2.0 * (PADDING + ROW_PADDING);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub label: Option<char>,
    pub text: String,
    pub annotation: Option<String>,
    pub selected: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Page {
    pub rows: Vec<Row>,
    pub position: usize,
    pub total: usize,
}

impl Page {
    pub fn new(candidates: &Candidates<'_>) -> Option<Self> {
        let range = candidates.page.clone()?;
        let mut labels = candidates.labels.chars();
        let rows = range
            .clone()
            .zip(candidates.items.get(range)?)
            .map(|(index, candidate)| Row {
                label: labels.next().map(|label| label.to_ascii_uppercase()),
                text: candidate.text.clone(),
                annotation: candidate.annotation.clone(),
                selected: index == candidates.selected,
            })
            .collect();
        Some(Self {
            rows,
            position: candidates.selected + 1,
            total: candidates.items.len(),
        })
    }

    pub fn footer(&self) -> String {
        format!("{} / {}", self.position, self.total)
    }

    pub fn label_column(&self) -> f32 {
        if self.rows.iter().any(|row| row.label.is_some()) {
            LABEL_WIDTH + LABEL_GAP
        } else {
            0.0
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RowWidth {
    pub text: f32,
    pub annotation: Option<f32>,
}

pub fn window_size(rows: &[RowWidth], footer: f32, label_column: f32) -> (f32, f32) {
    let chrome = CHROME_WIDTH + label_column;
    let widest = |width: fn(&RowWidth) -> f32| rows.iter().map(width).fold(0.0, f32::max);
    let annotated = widest(|row| row.text + row.annotation.map_or(0.0, |width| ANNOTATION_GAP + width));
    let content = annotated
        .min(MAX_WIDTH - chrome)
        .max(widest(|row| row.text))
        .max(footer - label_column);
    let height = 2.0 * PADDING + rows.len() as f32 * ROW_HEIGHT + FOOTER_HEIGHT;
    (content + chrome, height)
}

pub fn annotation_width(window_width: f32, text: f32, label_column: f32) -> f32 {
    (window_width - CHROME_WIDTH - label_column - text - ANNOTATION_GAP).max(0.0)
}

#[cfg(test)]
mod tests {
    use uyskk_core::{Candidate, CandidateList};

    use super::*;

    fn items(count: usize) -> Vec<Candidate> {
        (0..count).map(|index| Candidate::new(index.to_string())).collect()
    }

    fn page_with(items: &[Candidate], selected: usize, labels: &str) -> Option<Page> {
        Page::new(&Candidates {
            items,
            selected,
            page: CandidateList::default().page(selected, items.len()),
            labels,
        })
    }

    fn page(items: &[Candidate], selected: usize) -> Option<Page> {
        page_with(items, selected, "")
    }

    fn texts(page: &Page) -> Vec<&str> {
        page.rows.iter().map(|row| row.text.as_str()).collect()
    }

    #[test]
    fn lists_nothing_for_the_first_candidates() {
        let items = items(20);
        for selected in 0..4 {
            assert_eq!(page(&items, selected), None);
        }
    }

    #[test]
    fn pages_start_at_the_first_listed_candidate() {
        let items = items(20);

        let first = page(&items, 4).unwrap();
        assert_eq!(texts(&first), ["4", "5", "6", "7", "8", "9", "10"]);
        assert_eq!((first.position, first.total), (5, 20));
        assert_eq!(first.footer(), "5 / 20");
        assert_eq!(texts(&page(&items, 10).unwrap()), texts(&first));

        assert_eq!(
            texts(&page(&items, 11).unwrap()),
            ["11", "12", "13", "14", "15", "16", "17"]
        );
        assert_eq!(texts(&page(&items, 19).unwrap()), ["18", "19"]);
    }

    #[test]
    fn marks_only_the_selected_row_and_keeps_annotations() {
        let mut items = items(6);
        items[5].annotation = Some("note".to_owned());

        let page = page(&items, 5).unwrap();
        let selected: Vec<_> = page.rows.iter().map(|row| row.selected).collect();
        assert_eq!(selected, [false, true]);
        assert_eq!(page.rows[0].annotation, None);
        assert_eq!(page.rows[1].annotation.as_deref(), Some("note"));
    }

    #[test]
    fn labels_follow_the_rows_and_add_a_column() {
        let items = items(20);
        let labels = |page: &Page| page.rows.iter().filter_map(|row| row.label).collect::<String>();

        let full = page_with(&items, 12, "asdfjkl").unwrap();
        assert_eq!(labels(&full), "ASDFJKL");
        assert_eq!(full.label_column(), LABEL_WIDTH + LABEL_GAP);

        assert_eq!(labels(&page_with(&items, 19, "1234567").unwrap()), "12");
        assert_eq!(labels(&page_with(&items, 4, "as").unwrap()), "AS");
        assert_eq!(page(&items, 4).unwrap().label_column(), 0.0);
    }

    fn row(text: f32, annotation: Option<f32>) -> RowWidth {
        RowWidth { text, annotation }
    }

    #[test]
    fn window_fits_the_widest_row_and_all_rows() {
        let rows = [row(40.0, None), row(30.0, Some(50.0))];
        let (width, height) = window_size(&rows, 20.0, 0.0);
        assert_eq!(width, 30.0 + ANNOTATION_GAP + 50.0 + CHROME_WIDTH);
        assert_eq!(height, 2.0 * PADDING + 2.0 * ROW_HEIGHT + FOOTER_HEIGHT);
    }

    #[test]
    fn long_annotations_stop_at_the_maximum_width() {
        let (width, _) = window_size(&[row(40.0, Some(1000.0))], 20.0, 0.0);
        assert_eq!(width, MAX_WIDTH);
        assert_eq!(
            annotation_width(width, 40.0, 0.0),
            MAX_WIDTH - CHROME_WIDTH - 40.0 - ANNOTATION_GAP
        );

        let (width, _) = window_size(&[row(40.0, Some(1000.0))], 20.0, 20.0);
        assert_eq!(width, MAX_WIDTH);
        assert_eq!(
            annotation_width(width, 40.0, 20.0),
            MAX_WIDTH - CHROME_WIDTH - 20.0 - 40.0 - ANNOTATION_GAP
        );
    }

    #[test]
    fn long_candidates_and_footers_widen_the_window() {
        let (width, _) = window_size(&[row(500.0, Some(100.0))], 20.0, 0.0);
        assert_eq!(width, 500.0 + CHROME_WIDTH);
        assert_eq!(annotation_width(width, 500.0, 0.0), 0.0);

        let (width, _) = window_size(&[row(10.0, None)], 60.0, 0.0);
        assert_eq!(width, 60.0 + CHROME_WIDTH);

        let (width, _) = window_size(&[row(10.0, None)], 20.0, 20.0);
        assert_eq!(width, 10.0 + 20.0 + CHROME_WIDTH);
    }
}
