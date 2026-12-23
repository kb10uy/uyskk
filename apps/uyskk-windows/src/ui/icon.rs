use std::ptr;

use windows::{
    Foundation::Numerics::Vector2,
    Win32::{
        Foundation::RECT,
        Graphics::{
            Direct2D::{
                Common::{D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F},
                D2D1_DRAW_TEXT_OPTIONS_NONE, D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE,
            },
            DirectWrite::DWRITE_FONT_WEIGHT_SEMI_BOLD,
            Gdi::{
                BITMAPINFO, BITMAPINFOHEADER, CreateBitmap, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS,
                DeleteDC, DeleteObject, HBITMAP, SelectObject,
            },
        },
        UI::WindowsAndMessaging::{CreateIconIndirect, HICON, ICONINFO},
    },
    core::Result,
};

use super::drawing::Factories;

struct Canvas {
    bitmap: HBITMAP,
    #[cfg(test)]
    bits: *const u32,
    size: i32,
}

impl Canvas {
    fn new(size: i32) -> Result<Self> {
        let information = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: size,
                biHeight: -size,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = ptr::null_mut();
        let bitmap = unsafe { CreateDIBSection(None, &information, DIB_RGB_COLORS, &mut bits, None, 0) }?;
        Ok(Self {
            bitmap,
            #[cfg(test)]
            bits: bits.cast(),
            size,
        })
    }

    fn draw(&self, factories: &Factories, glyph: &str, color: &D2D1_COLOR_F) -> Result<()> {
        let extent = self.size as f32;
        let bounds = RECT {
            right: self.size,
            bottom: self.size,
            ..Default::default()
        };
        unsafe {
            let context = CreateCompatibleDC(None);
            let previous = SelectObject(context, self.bitmap.into());
            let drawn = (|| {
                let target = factories.dc_target(D2D1_ALPHA_MODE_PREMULTIPLIED)?;
                target.BindDC(context, &bounds)?;
                let brush = target.CreateSolidColorBrush(color, None)?;
                let layout = factories.centered(glyph, extent, DWRITE_FONT_WEIGHT_SEMI_BOLD, extent)?;
                target.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
                target.BeginDraw();
                target.Clear(None);
                target.DrawTextLayout(Vector2::new(0.0, 0.0), &layout, &brush, D2D1_DRAW_TEXT_OPTIONS_NONE);
                target.EndDraw(None, None)
            })();
            SelectObject(context, previous);
            let _ = DeleteDC(context);
            drawn
        }
    }

    #[cfg(test)]
    fn pixels(&self) -> &[u32] {
        unsafe { std::slice::from_raw_parts(self.bits, (self.size * self.size) as usize) }
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        let _ = unsafe { DeleteObject(self.bitmap.into()) };
    }
}

pub fn glyph_icon(factories: &Factories, glyph: &str, size: i32, color: &D2D1_COLOR_F) -> Result<HICON> {
    let canvas = Canvas::new(size)?;
    canvas.draw(factories, glyph, color)?;
    let mask_bits = vec![0u8; ((size + 15) / 16 * 2 * size) as usize];
    unsafe {
        let mask = CreateBitmap(size, size, 1, 1, Some(mask_bits.as_ptr().cast()));
        let information = ICONINFO {
            fIcon: true.into(),
            hbmMask: mask,
            hbmColor: canvas.bitmap,
            ..Default::default()
        };
        let icon = CreateIconIndirect(&information);
        let _ = DeleteObject(mask.into());
        icon
    }
}

#[cfg(test)]
mod tests {
    use windows::Win32::UI::WindowsAndMessaging::DestroyIcon;

    use super::*;
    use crate::ui::drawing::rgb;

    const SIZE: i32 = 16;

    #[test]
    fn the_glyph_is_drawn_on_a_transparent_background() {
        let factories = Factories::new().unwrap();
        let canvas = Canvas::new(SIZE).unwrap();
        canvas.draw(&factories, "あ", &rgb(0xffffff)).unwrap();
        let pixels = canvas.pixels();
        let opaque = pixels.iter().filter(|pixel| *pixel >> 24 > 0x80).count();
        assert!(opaque > 10, "{opaque} opaque pixels");
        assert_eq!(pixels[0], 0);
        assert_eq!(pixels[pixels.len() - 1], 0);
    }

    #[test]
    fn an_icon_is_created() {
        let factories = Factories::new().unwrap();
        let icon = glyph_icon(&factories, "A", SIZE, &rgb(0)).unwrap();
        assert!(!icon.is_invalid());
        unsafe { DestroyIcon(icon) }.unwrap();
    }
}
