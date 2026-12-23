use std::ptr;

use windows::{
    Win32::{
        Foundation::COLORREF,
        Graphics::{
            Direct2D::{
                Common::{D2D1_ALPHA_MODE, D2D1_COLOR_F, D2D1_PIXEL_FORMAT},
                D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_RENDER_TARGET_PROPERTIES, D2D1CreateFactory,
                ID2D1DCRenderTarget, ID2D1Factory,
            },
            DirectWrite::{
                DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT,
                DWRITE_FONT_WEIGHT_NORMAL, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_CENTER,
                DWRITE_TEXT_METRICS, DWRITE_WORD_WRAPPING_NO_WRAP, DWriteCreateFactory, IDWriteFactory,
                IDWriteTextFormat, IDWriteTextLayout,
            },
            Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
            Gdi::{COLOR_HIGHLIGHT, COLOR_HIGHLIGHTTEXT, GetSysColor, SYS_COLOR_INDEX},
        },
        System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW},
    },
    core::{HSTRING, PCWSTR, Result, w},
};

pub const DEFAULT_DPI: f32 = 96.0;
const FONT_FAMILY: PCWSTR = w!("Yu Gothic UI");
const LOCALE: PCWSTR = w!("ja-jp");

pub fn rgb(value: u32) -> D2D1_COLOR_F {
    let channel = |shift: u32| ((value >> shift) & 0xff) as f32 / 255.0;
    D2D1_COLOR_F {
        r: channel(16),
        g: channel(8),
        b: channel(0),
        a: 1.0,
    }
}

fn system_color(index: SYS_COLOR_INDEX) -> D2D1_COLOR_F {
    let COLORREF(color) = COLORREF(unsafe { GetSysColor(index) });
    rgb((color & 0xff) << 16 | (color & 0xff00) | (color >> 16) & 0xff)
}

fn uses_light_theme(name: PCWSTR) -> bool {
    let mut value = 1u32;
    let mut size = size_of::<u32>() as u32;
    let result = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
            name,
            RRF_RT_REG_DWORD,
            None,
            Some(ptr::from_mut(&mut value).cast()),
            Some(&mut size),
        )
    };
    result.is_err() || value != 0
}

pub fn taskbar_is_light() -> bool {
    uses_light_theme(w!("SystemUsesLightTheme"))
}

pub struct Palette {
    pub surface: D2D1_COLOR_F,
    pub text: D2D1_COLOR_F,
    pub secondary: D2D1_COLOR_F,
    pub accent: D2D1_COLOR_F,
    pub on_accent: D2D1_COLOR_F,
}

impl Palette {
    pub fn current() -> Self {
        let (surface, text, secondary) = if uses_light_theme(w!("AppsUseLightTheme")) {
            (0xf9f9f9, 0x1a1a1a, 0x5f5f5f)
        } else {
            (0x2c2c2c, 0xffffff, 0xc5c5c5)
        };
        Self {
            surface: rgb(surface),
            text: rgb(text),
            secondary: rgb(secondary),
            accent: system_color(COLOR_HIGHLIGHT),
            on_accent: system_color(COLOR_HIGHLIGHTTEXT),
        }
    }
}

pub struct Factories {
    pub(crate) direct2d: ID2D1Factory,
    pub(crate) directwrite: IDWriteFactory,
}

impl Factories {
    pub fn new() -> Result<Self> {
        unsafe {
            Ok(Self {
                direct2d: D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?,
                directwrite: DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?,
            })
        }
    }

    pub(crate) fn text_format(&self, size: f32) -> Result<IDWriteTextFormat> {
        self.weighted_text_format(FONT_FAMILY, size, DWRITE_FONT_WEIGHT_NORMAL)
    }

    pub(crate) fn text_format_of(&self, family: &str, size: f32) -> Result<IDWriteTextFormat> {
        if family.is_empty() {
            return self.text_format(size);
        }
        let family = HSTRING::from(family);
        self.weighted_text_format(PCWSTR(family.as_ptr()), size, DWRITE_FONT_WEIGHT_NORMAL)
    }

    fn weighted_text_format(&self, family: PCWSTR, size: f32, weight: DWRITE_FONT_WEIGHT) -> Result<IDWriteTextFormat> {
        unsafe {
            let format = self.directwrite.CreateTextFormat(
                family,
                None,
                weight,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size,
                LOCALE,
            )?;
            format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            Ok(format)
        }
    }

    pub(crate) fn layout(
        &self,
        text: &str,
        format: &IDWriteTextFormat,
        width: f32,
        height: f32,
    ) -> Result<IDWriteTextLayout> {
        let text: Vec<u16> = text.encode_utf16().collect();
        unsafe { self.directwrite.CreateTextLayout(&text, format, width, height) }
    }

    pub(crate) fn centered(
        &self,
        text: &str,
        size: f32,
        weight: DWRITE_FONT_WEIGHT,
        extent: f32,
    ) -> Result<IDWriteTextLayout> {
        let format = self.weighted_text_format(FONT_FAMILY, size, weight)?;
        let layout = self.layout(text, &format, extent, extent)?;
        unsafe { layout.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER) }?;
        Ok(layout)
    }

    pub(crate) fn dc_target(&self, alpha: D2D1_ALPHA_MODE) -> Result<ID2D1DCRenderTarget> {
        let properties = D2D1_RENDER_TARGET_PROPERTIES {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: alpha,
            },
            ..Default::default()
        };
        unsafe { self.direct2d.CreateDCRenderTarget(&properties) }
    }
}

pub(crate) fn text_width(layout: &IDWriteTextLayout) -> Result<f32> {
    let mut metrics = DWRITE_TEXT_METRICS::default();
    unsafe { layout.GetMetrics(&mut metrics) }?;
    Ok(metrics.widthIncludingTrailingWhitespace)
}
