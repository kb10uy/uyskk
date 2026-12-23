use std::rc::Rc;

use windows::{
    Foundation::Numerics::Vector2,
    Win32::{
        Foundation::RECT,
        Graphics::{
            Direct2D::{D2D1_DRAW_TEXT_OPTIONS_NONE, ID2D1RenderTarget},
            DirectWrite::{
                DWRITE_PARAGRAPH_ALIGNMENT_NEAR, DWRITE_TEXT_METRICS, DWRITE_WORD_WRAPPING_EMERGENCY_BREAK,
                IDWriteTextLayout,
            },
        },
    },
    core::Result,
};

use super::{
    drawing::{Factories, Palette},
    popup::{Content, Popup},
};

const TEXT_SIZE: f32 = 12.0;
const PADDING: (f32, f32) = (10.0, 6.0);
const MAX_TEXT_WIDTH: f32 = 420.0;
const DURATION_MILLISECONDS: u32 = 5000;

pub const RELOADED: &str = "uySKK: 設定を再読み込みしました";
pub const UPDATING: &str = "uySKK: 辞書の更新を始めました";

pub fn text(error: &str) -> String {
    format!("uySKK: {}", error.lines().next().unwrap_or_default().trim_end())
}

struct Message {
    layout: IDWriteTextLayout,
}

impl Content for Message {
    fn draw(&self, target: &ID2D1RenderTarget, _width: f32, _height: f32) -> Result<()> {
        let palette = Palette::current();
        unsafe {
            target.Clear(Some(&palette.surface));
            let brush = target.CreateSolidColorBrush(&palette.text, None)?;
            target.DrawTextLayout(
                Vector2::new(PADDING.0, PADDING.1),
                &self.layout,
                &brush,
                D2D1_DRAW_TEXT_OPTIONS_NONE,
            );
        }
        Ok(())
    }
}

pub struct Notice {
    popup: Popup,
    factories: Rc<Factories>,
}

impl Notice {
    pub fn new(factories: Rc<Factories>) -> Result<Self> {
        Ok(Self {
            popup: Popup::new(factories.clone())?,
            factories,
        })
    }

    pub fn show(&self, text: &str, anchor: RECT) -> Result<()> {
        let format = self.factories.text_format(TEXT_SIZE)?;
        let layout = self.factories.layout(text, &format, MAX_TEXT_WIDTH, 0.0)?;
        let mut metrics = DWRITE_TEXT_METRICS::default();
        unsafe {
            layout.SetWordWrapping(DWRITE_WORD_WRAPPING_EMERGENCY_BREAK)?;
            layout.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_NEAR)?;
            layout.GetMetrics(&mut metrics)?;
        }
        let size = (
            metrics.widthIncludingTrailingWhitespace + 2.0 * PADDING.0,
            metrics.height + 2.0 * PADDING.1,
        );
        self.popup.show(Box::new(Message { layout }), size, Some(anchor))?;
        self.popup.hide_after(DURATION_MILLISECONDS);
        Ok(())
    }

    pub fn hide(&self) {
        self.popup.hide();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_text_is_the_first_line_of_the_error() {
        assert_eq!(text("no server"), "uySKK: no server");
        assert_eq!(
            text("config.toml: parse error\r\n  |\n1 | x"),
            "uySKK: config.toml: parse error"
        );
        assert_eq!(text(""), "uySKK: ");
    }
}
