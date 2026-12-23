use std::rc::Rc;

use uyskk_core::InputMode;
use windows::{
    Foundation::Numerics::Vector2,
    Win32::{
        Foundation::RECT,
        Graphics::{
            Direct2D::{
                Common::D2D_RECT_F, D2D1_DRAW_TEXT_OPTIONS_NONE, D2D1_ROUNDED_RECT, ID2D1RenderTarget, ID2D1StrokeStyle,
            },
            DirectWrite::{DWRITE_FONT_WEIGHT_NORMAL, IDWriteTextLayout},
        },
    },
    core::Result,
};

use super::{
    drawing::{Factories, Palette},
    popup::{Content, Popup},
};
use crate::mode;

const SIZE: f32 = 28.0;
const GLYPH_SIZE: f32 = 16.0;
const OUTLINE_RADIUS: f32 = 4.0;
const OUTLINE_WIDTH: f32 = 1.0;
const DURATION_MILLISECONDS: u32 = 1200;

struct Glyph {
    layout: IDWriteTextLayout,
    filled: bool,
}

impl Content for Glyph {
    fn draw(&self, target: &ID2D1RenderTarget, width: f32, height: f32) -> Result<()> {
        let palette = Palette::current();
        let (surface, ink) = if self.filled {
            (palette.accent, palette.on_accent)
        } else {
            (palette.surface, palette.text)
        };
        unsafe {
            target.Clear(Some(&surface));
            if !self.filled {
                let inset = OUTLINE_WIDTH / 2.0;
                let outline = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: inset,
                        top: inset,
                        right: width - inset,
                        bottom: height - inset,
                    },
                    radiusX: OUTLINE_RADIUS,
                    radiusY: OUTLINE_RADIUS,
                };
                let brush = target.CreateSolidColorBrush(&palette.secondary, None)?;
                target.DrawRoundedRectangle(&outline, &brush, OUTLINE_WIDTH, None::<&ID2D1StrokeStyle>);
            }
            let brush = target.CreateSolidColorBrush(&ink, None)?;
            target.DrawTextLayout(
                Vector2::new(0.0, 0.0),
                &self.layout,
                &brush,
                D2D1_DRAW_TEXT_OPTIONS_NONE,
            );
        }
        Ok(())
    }
}

pub struct ModeChip {
    popup: Popup,
    factories: Rc<Factories>,
}

impl ModeChip {
    pub fn new(factories: Rc<Factories>) -> Result<Self> {
        Ok(Self {
            popup: Popup::new(factories.clone())?,
            factories,
        })
    }

    pub fn show(&self, mode: InputMode, anchor: RECT) -> Result<()> {
        let glyph = Glyph {
            layout: self
                .factories
                .centered(mode::glyph(mode), GLYPH_SIZE, DWRITE_FONT_WEIGHT_NORMAL, SIZE)?,
            filled: mode::consumes_keys(mode),
        };
        self.popup.show(Box::new(glyph), (SIZE, SIZE), Some(anchor))?;
        self.popup.hide_after(DURATION_MILLISECONDS);
        Ok(())
    }

    pub fn hide(&self) {
        self.popup.hide();
    }
}
