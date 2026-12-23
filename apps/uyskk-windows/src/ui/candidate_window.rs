use std::rc::Rc;

use windows::{
    Foundation::Numerics::Vector2,
    Win32::{
        Foundation::RECT,
        Graphics::{
            Direct2D::{
                Common::{D2D_RECT_F, D2D1_COLOR_F},
                D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT, D2D1_ROUNDED_RECT, ID2D1RenderTarget,
            },
            DirectWrite::{
                DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_TRAILING, DWRITE_TRIMMING,
                DWRITE_TRIMMING_GRANULARITY_CHARACTER, IDWriteTextFormat, IDWriteTextLayout,
            },
        },
    },
    core::Result,
};

use super::{
    candidates::{ANNOTATION_GAP, PADDING, Page, ROW_PADDING, Row, RowWidth, Style, annotation_width},
    drawing::{Factories, Palette, text_width},
    popup::{Content, Popup},
};

const ANNOTATION_SIZE: f32 = 13.0;
const FOOTER_SIZE: f32 = 12.0;
const LABEL_SIZE: f32 = 12.0;
const SELECTION_RADIUS: f32 = 4.0;
const UNBOUNDED: f32 = 100_000.0;

struct RowLayout {
    text: IDWriteTextLayout,
    text_width: f32,
    annotation: Option<(IDWriteTextLayout, f32)>,
}

struct Renderer {
    factories: Rc<Factories>,
    style: Style,
    candidate: IDWriteTextFormat,
    annotation: IDWriteTextFormat,
    footer: IDWriteTextFormat,
    label: IDWriteTextFormat,
}

impl Renderer {
    fn new(factories: Rc<Factories>, style: Style) -> Result<Self> {
        let format = |size: f32| factories.text_format_of(&style.font, size);
        let candidate = format(style.font_size)?;
        let annotation = format(style.scaled(ANNOTATION_SIZE))?;
        let footer = format(style.scaled(FOOTER_SIZE))?;
        let label = format(style.scaled(LABEL_SIZE))?;
        let trimming = DWRITE_TRIMMING {
            granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
            ..Default::default()
        };
        unsafe {
            let ellipsis = factories.directwrite.CreateEllipsisTrimmingSign(&annotation)?;
            annotation.SetTrimming(&trimming, &ellipsis)?;
            footer.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_TRAILING)?;
            label.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
        }
        Ok(Self {
            factories,
            style,
            candidate,
            annotation,
            footer,
            label,
        })
    }

    fn row(&self, row: &Row) -> Result<RowLayout> {
        let height = self.style.row_height();
        let text = self.factories.layout(&row.text, &self.candidate, UNBOUNDED, height)?;
        let annotation = match &row.annotation {
            Some(annotation) => {
                let layout = self.factories.layout(annotation, &self.annotation, UNBOUNDED, height)?;
                let width = text_width(&layout)?;
                Some((layout, width))
            }
            None => None,
        };
        Ok(RowLayout {
            text_width: text_width(&text)?,
            text,
            annotation,
        })
    }

    fn footer(&self, page: &Page, width: f32) -> Result<IDWriteTextLayout> {
        self.factories
            .layout(&page.footer(), &self.footer, width, self.style.footer_height())
    }

    fn measure(&self, page: &Page) -> Result<(f32, f32)> {
        let mut widths = Vec::with_capacity(page.rows.len());
        for row in &page.rows {
            let layout = self.row(row)?;
            widths.push(RowWidth {
                text: layout.text_width,
                annotation: layout.annotation.map(|(_, width)| width),
            });
        }
        let footer = text_width(&self.footer(page, UNBOUNDED)?)?;
        Ok(self.style.window_size(&widths, footer, self.style.label_column(page)))
    }

    fn draw(&self, target: &ID2D1RenderTarget, page: &Page, window_width: f32) -> Result<()> {
        let palette = Palette::current();
        let edge = PADDING + ROW_PADDING;
        let label_column = self.style.label_column(page);
        let content = edge + label_column;
        let row_height = self.style.row_height();
        unsafe {
            let brush = |color: &D2D1_COLOR_F| target.CreateSolidColorBrush(color, None);
            let text = brush(&palette.text)?;
            let secondary = brush(&palette.secondary)?;
            let accent = brush(&palette.accent)?;
            let on_accent = brush(&palette.on_accent)?;

            target.Clear(Some(&palette.surface));
            let mut top = PADDING;
            for row in &page.rows {
                let layout = self.row(row)?;
                let (primary, muted) = if row.selected {
                    let highlight = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: PADDING,
                            top,
                            right: window_width - PADDING,
                            bottom: top + row_height,
                        },
                        radiusX: SELECTION_RADIUS,
                        radiusY: SELECTION_RADIUS,
                    };
                    target.FillRoundedRectangle(&highlight, &accent);
                    (&on_accent, &on_accent)
                } else {
                    (&text, &secondary)
                };
                let options = D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT;
                if let Some(label) = row.label {
                    let mut buffer = [0; 4];
                    let label = self.factories.layout(
                        label.encode_utf8(&mut buffer),
                        &self.label,
                        self.style.label_width(),
                        row_height,
                    )?;
                    target.DrawTextLayout(Vector2::new(edge, top), &label, muted, Default::default());
                }
                target.DrawTextLayout(Vector2::new(content, top), &layout.text, primary, options);
                if let Some((annotation, _)) = &layout.annotation {
                    annotation.SetMaxWidth(annotation_width(window_width, layout.text_width, label_column))?;
                    let left = content + layout.text_width + ANNOTATION_GAP;
                    target.DrawTextLayout(Vector2::new(left, top), annotation, muted, options);
                }
                top += row_height;
            }
            let footer = self.footer(page, window_width - 2.0 * edge)?;
            target.DrawTextLayout(Vector2::new(edge, top), &footer, &secondary, Default::default());
        }
        Ok(())
    }
}

struct PageContent {
    renderer: Rc<Renderer>,
    page: Page,
}

impl Content for PageContent {
    fn draw(&self, target: &ID2D1RenderTarget, width: f32, _height: f32) -> Result<()> {
        self.renderer.draw(target, &self.page, width)
    }
}

pub struct CandidateWindow {
    popup: Popup,
    renderer: Rc<Renderer>,
}

impl CandidateWindow {
    pub fn new(factories: Rc<Factories>, style: Style) -> Result<Self> {
        Ok(Self {
            popup: Popup::new(factories.clone())?,
            renderer: Rc::new(Renderer::new(factories, style)?),
        })
    }

    pub fn style(&self) -> &Style {
        &self.renderer.style
    }

    pub fn show(&self, page: Page, anchor: Option<RECT>) -> Result<()> {
        let size = self.renderer.measure(&page)?;
        let content = PageContent {
            renderer: self.renderer.clone(),
            page,
        };
        self.popup.show(Box::new(content), size, anchor)
    }

    pub fn reposition(&self, anchor: RECT) -> Result<()> {
        self.popup.reposition(anchor)
    }

    pub fn hide(&self) {
        self.popup.hide();
    }
}
