use uyskk_core::Candidates;

pub const FIRST_LISTED: usize = 4;
pub const PAGE_SIZE: usize = 7;

pub const PADDING: f32 = 4.0;
pub const ROW_HEIGHT: f32 = 28.0;
pub const ROW_PADDING: f32 = 8.0;
pub const ANNOTATION_GAP: f32 = 12.0;
pub const FOOTER_HEIGHT: f32 = 22.0;
pub const MAX_WIDTH: f32 = 320.0;

const CHROME_WIDTH: f32 = 2.0 * (PADDING + ROW_PADDING);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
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
        let listed = candidates.selected.checked_sub(FIRST_LISTED)?;
        let start = FIRST_LISTED + listed / PAGE_SIZE * PAGE_SIZE;
        let rows = candidates
            .items
            .iter()
            .enumerate()
            .skip(start)
            .take(PAGE_SIZE)
            .map(|(index, candidate)| Row {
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
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RowWidth {
    pub text: f32,
    pub annotation: Option<f32>,
}

pub fn window_size(rows: &[RowWidth], footer: f32) -> (f32, f32) {
    let widest = |width: fn(&RowWidth) -> f32| rows.iter().map(width).fold(0.0, f32::max);
    let annotated = widest(|row| row.text + row.annotation.map_or(0.0, |width| ANNOTATION_GAP + width));
    let content = annotated
        .min(MAX_WIDTH - CHROME_WIDTH)
        .max(widest(|row| row.text))
        .max(footer);
    let height = 2.0 * PADDING + rows.len() as f32 * ROW_HEIGHT + FOOTER_HEIGHT;
    (content + CHROME_WIDTH, height)
}

pub fn annotation_width(window_width: f32, text: f32) -> f32 {
    (window_width - CHROME_WIDTH - text - ANNOTATION_GAP).max(0.0)
}

#[cfg(test)]
mod tests {
    use uyskk_core::Candidate;

    use super::*;

    fn items(count: usize) -> Vec<Candidate> {
        (0..count).map(|index| Candidate::new(index.to_string())).collect()
    }

    fn page(items: &[Candidate], selected: usize) -> Option<Page> {
        Page::new(&Candidates { items, selected })
    }

    fn texts(page: &Page) -> Vec<&str> {
        page.rows.iter().map(|row| row.text.as_str()).collect()
    }

    #[test]
    fn lists_nothing_for_the_first_candidates() {
        let items = items(20);
        for selected in 0..FIRST_LISTED {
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

    fn row(text: f32, annotation: Option<f32>) -> RowWidth {
        RowWidth { text, annotation }
    }

    #[test]
    fn window_fits_the_widest_row_and_all_rows() {
        let rows = [row(40.0, None), row(30.0, Some(50.0))];
        let (width, height) = window_size(&rows, 20.0);
        assert_eq!(width, 30.0 + ANNOTATION_GAP + 50.0 + CHROME_WIDTH);
        assert_eq!(height, 2.0 * PADDING + 2.0 * ROW_HEIGHT + FOOTER_HEIGHT);
    }

    #[test]
    fn long_annotations_stop_at_the_maximum_width() {
        let (width, _) = window_size(&[row(40.0, Some(1000.0))], 20.0);
        assert_eq!(width, MAX_WIDTH);
        assert_eq!(
            annotation_width(width, 40.0),
            MAX_WIDTH - CHROME_WIDTH - 40.0 - ANNOTATION_GAP
        );
    }

    #[test]
    fn long_candidates_and_footers_widen_the_window() {
        let (width, _) = window_size(&[row(500.0, Some(100.0))], 20.0);
        assert_eq!(width, 500.0 + CHROME_WIDTH);
        assert_eq!(annotation_width(width, 500.0), 0.0);

        let (width, _) = window_size(&[row(10.0, None)], 60.0);
        assert_eq!(width, 60.0 + CHROME_WIDTH);
    }
}
