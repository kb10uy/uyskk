use std::{
    cell::{Cell, RefCell},
    ptr,
};

use windows::{
    Foundation::Numerics::Vector2,
    Win32::{
        Foundation::{
            COLORREF, D2DERR_RECREATE_TARGET, ERROR_CLASS_ALREADY_EXISTS, HWND, LPARAM, LRESULT, RECT, SIZE, WPARAM,
        },
        Graphics::{
            Direct2D::{
                Common::{D2D_RECT_F, D2D1_ALPHA_MODE_IGNORE, D2D1_COLOR_F, D2D1_PIXEL_FORMAT},
                D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT, D2D1_FACTORY_TYPE_SINGLE_THREADED,
                D2D1_RENDER_TARGET_PROPERTIES, D2D1_ROUNDED_RECT, D2D1CreateFactory, ID2D1DCRenderTarget, ID2D1Factory,
                ID2D1RenderTarget,
            },
            DirectWrite::{
                DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_WEIGHT_NORMAL, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_TRAILING,
                DWRITE_TEXT_METRICS, DWRITE_TRIMMING, DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                DWRITE_WORD_WRAPPING_NO_WRAP, DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat,
                IDWriteTextLayout,
            },
            Dwm::{DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUNDSMALL, DwmSetWindowAttribute},
            Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
            Gdi::{
                BeginPaint, COLOR_HIGHLIGHT, COLOR_HIGHLIGHTTEXT, EndPaint, GetMonitorInfoW, GetSysColor,
                InvalidateRect, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromRect, PAINTSTRUCT, SYS_COLOR_INDEX,
            },
        },
        System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW},
        UI::{
            HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI},
            WindowsAndMessaging::{
                CS_DROPSHADOW, CreateWindowExW, DefWindowProcW, DestroyWindow, GWLP_USERDATA, GetClientRect,
                GetWindowLongPtrW, HTTRANSPARENT, HWND_TOPMOST, MA_NOACTIVATE, RegisterClassExW, SW_HIDE,
                SWP_NOACTIVATE, SWP_SHOWWINDOW, SetWindowLongPtrW, SetWindowPos, ShowWindow, WM_ERASEBKGND,
                WM_MOUSEACTIVATE, WM_NCHITTEST, WM_PAINT, WNDCLASSEXW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
                WS_EX_TOPMOST, WS_POPUP,
            },
        },
    },
    core::{Error, PCWSTR, Result, w},
};

use crate::{
    candidates::{
        ANNOTATION_GAP, FOOTER_HEIGHT, PADDING, Page, ROW_HEIGHT, ROW_PADDING, Row, RowWidth, annotation_width,
        window_size,
    },
    guard, log, module,
    placement::place,
};

const CLASS_NAME: PCWSTR = w!("uySKK candidate window");
const FONT_FAMILY: PCWSTR = w!("Yu Gothic UI");
const LOCALE: PCWSTR = w!("ja-jp");
const CANDIDATE_SIZE: f32 = 16.0;
const ANNOTATION_SIZE: f32 = 13.0;
const FOOTER_SIZE: f32 = 12.0;
const SELECTION_RADIUS: f32 = 4.0;
const ANCHOR_GAP: f32 = 4.0;
const UNBOUNDED: f32 = 100_000.0;
const DEFAULT_DPI: f32 = 96.0;

struct Palette {
    surface: D2D1_COLOR_F,
    text: D2D1_COLOR_F,
    secondary: D2D1_COLOR_F,
    selection: D2D1_COLOR_F,
    selected_text: D2D1_COLOR_F,
}

fn rgb(value: u32) -> D2D1_COLOR_F {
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

fn applications_use_light_theme() -> bool {
    let mut value = 1u32;
    let mut size = size_of::<u32>() as u32;
    let result = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some(ptr::from_mut(&mut value).cast()),
            Some(&mut size),
        )
    };
    result.is_err() || value != 0
}

impl Palette {
    fn current() -> Self {
        let (surface, text, secondary) = if applications_use_light_theme() {
            (0xf9f9f9, 0x1a1a1a, 0x5f5f5f)
        } else {
            (0x2c2c2c, 0xffffff, 0xc5c5c5)
        };
        Self {
            surface: rgb(surface),
            text: rgb(text),
            secondary: rgb(secondary),
            selection: system_color(COLOR_HIGHLIGHT),
            selected_text: system_color(COLOR_HIGHLIGHTTEXT),
        }
    }
}

struct RowLayout {
    text: IDWriteTextLayout,
    text_width: f32,
    annotation: Option<(IDWriteTextLayout, f32)>,
}

struct Renderer {
    direct2d: ID2D1Factory,
    directwrite: IDWriteFactory,
    candidate: IDWriteTextFormat,
    annotation: IDWriteTextFormat,
    footer: IDWriteTextFormat,
}

fn width(layout: &IDWriteTextLayout) -> Result<f32> {
    let mut metrics = DWRITE_TEXT_METRICS::default();
    unsafe { layout.GetMetrics(&mut metrics) }?;
    Ok(metrics.widthIncludingTrailingWhitespace)
}

impl Renderer {
    fn new() -> Result<Self> {
        unsafe {
            let direct2d: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let directwrite: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let format = |size: f32| -> Result<IDWriteTextFormat> {
                let format = directwrite.CreateTextFormat(
                    FONT_FAMILY,
                    None,
                    DWRITE_FONT_WEIGHT_NORMAL,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    size,
                    LOCALE,
                )?;
                format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
                Ok(format)
            };
            let candidate = format(CANDIDATE_SIZE)?;
            let annotation = format(ANNOTATION_SIZE)?;
            let footer = format(FOOTER_SIZE)?;
            let trimming = DWRITE_TRIMMING {
                granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                ..Default::default()
            };
            let ellipsis = directwrite.CreateEllipsisTrimmingSign(&annotation)?;
            annotation.SetTrimming(&trimming, &ellipsis)?;
            footer.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_TRAILING)?;
            Ok(Self {
                direct2d,
                directwrite,
                candidate,
                annotation,
                footer,
            })
        }
    }

    fn layout(&self, text: &str, format: &IDWriteTextFormat, width: f32, height: f32) -> Result<IDWriteTextLayout> {
        let text: Vec<u16> = text.encode_utf16().collect();
        unsafe { self.directwrite.CreateTextLayout(&text, format, width, height) }
    }

    fn row(&self, row: &Row) -> Result<RowLayout> {
        let text = self.layout(&row.text, &self.candidate, UNBOUNDED, ROW_HEIGHT)?;
        let annotation = match &row.annotation {
            Some(annotation) => {
                let layout = self.layout(annotation, &self.annotation, UNBOUNDED, ROW_HEIGHT)?;
                let width = width(&layout)?;
                Some((layout, width))
            }
            None => None,
        };
        Ok(RowLayout {
            text_width: width(&text)?,
            text,
            annotation,
        })
    }

    fn footer(&self, page: &Page, width: f32) -> Result<IDWriteTextLayout> {
        self.layout(&page.footer(), &self.footer, width, FOOTER_HEIGHT)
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
        let footer = width(&self.footer(page, UNBOUNDED)?)?;
        Ok(window_size(&widths, footer))
    }

    fn draw(&self, target: &ID2D1RenderTarget, page: &Page, window_width: f32) -> Result<()> {
        let palette = Palette::current();
        let content = PADDING + ROW_PADDING;
        unsafe {
            let brush = |color: &D2D1_COLOR_F| target.CreateSolidColorBrush(color, None);
            let text = brush(&palette.text)?;
            let secondary = brush(&palette.secondary)?;
            let selection = brush(&palette.selection)?;
            let selected_text = brush(&palette.selected_text)?;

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
                            bottom: top + ROW_HEIGHT,
                        },
                        radiusX: SELECTION_RADIUS,
                        radiusY: SELECTION_RADIUS,
                    };
                    target.FillRoundedRectangle(&highlight, &selection);
                    (&selected_text, &selected_text)
                } else {
                    (&text, &secondary)
                };
                let options = D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT;
                target.DrawTextLayout(Vector2::new(content, top), &layout.text, primary, options);
                if let Some((annotation, _)) = &layout.annotation {
                    annotation.SetMaxWidth(annotation_width(window_width, layout.text_width))?;
                    let left = content + layout.text_width + ANNOTATION_GAP;
                    target.DrawTextLayout(Vector2::new(left, top), annotation, muted, options);
                }
                top += ROW_HEIGHT;
            }
            let footer = self.footer(page, window_width - 2.0 * content)?;
            target.DrawTextLayout(Vector2::new(content, top), &footer, &secondary, Default::default());
        }
        Ok(())
    }
}

struct Shared {
    renderer: Renderer,
    target: RefCell<Option<ID2D1DCRenderTarget>>,
    page: RefCell<Option<Page>>,
    size: Cell<(f32, f32)>,
    anchor: Cell<Option<RECT>>,
    dpi: Cell<f32>,
}

impl Shared {
    fn target(&self) -> Result<ID2D1DCRenderTarget> {
        if let Some(target) = self.target.borrow().as_ref() {
            return Ok(target.clone());
        }
        let properties = D2D1_RENDER_TARGET_PROPERTIES {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_IGNORE,
            },
            ..Default::default()
        };
        let target = unsafe { self.renderer.direct2d.CreateDCRenderTarget(&properties) }?;
        *self.target.borrow_mut() = Some(target.clone());
        Ok(target)
    }

    fn paint(&self, window: HWND) -> Result<()> {
        let mut paint = PAINTSTRUCT::default();
        let context = unsafe { BeginPaint(window, &mut paint) };
        let result = (|| {
            let page = self.page.borrow();
            let Some(page) = page.as_ref() else {
                return Ok(());
            };
            let mut client = RECT::default();
            let target = self.target()?;
            unsafe {
                GetClientRect(window, &mut client)?;
                target.BindDC(context, &client)?;
                target.SetDpi(self.dpi.get(), self.dpi.get());
                target.BeginDraw();
            }
            let drawn = self.renderer.draw(&target, page, self.size.get().0);
            let ended = unsafe { target.EndDraw(None, None) };
            if ended
                .as_ref()
                .is_err_and(|error| error.code() == D2DERR_RECREATE_TARGET)
            {
                self.target.borrow_mut().take();
            }
            drawn.and(ended)
        })();
        let _ = unsafe { EndPaint(window, &paint) };
        result
    }
}

unsafe extern "system" fn window_procedure(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match message {
        WM_PAINT => {
            let shared = unsafe { GetWindowLongPtrW(window, GWLP_USERDATA) } as *const Shared;
            if let Some(shared) = unsafe { shared.as_ref() }
                && let Err(error) = guard(|| shared.paint(window))
            {
                log(&format!("painting failed: {error}"));
            }
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_NCHITTEST => LRESULT(HTTRANSPARENT as isize),
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        _ => unsafe { DefWindowProcW(window, message, wparam, lparam) },
    }
}

pub struct CandidateWindow {
    window: HWND,
    shared: Box<Shared>,
}

impl CandidateWindow {
    pub fn new() -> Result<Self> {
        let instance = module();
        let class = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            style: CS_DROPSHADOW,
            lpfnWndProc: Some(window_procedure),
            hInstance: instance,
            lpszClassName: CLASS_NAME,
            ..Default::default()
        };
        if unsafe { RegisterClassExW(&class) } == 0 {
            let error = Error::from_thread();
            if error.code() != ERROR_CLASS_ALREADY_EXISTS.to_hresult() {
                return Err(error);
            }
        }
        let shared = Box::new(Shared {
            renderer: Renderer::new()?,
            target: RefCell::new(None),
            page: RefCell::new(None),
            size: Cell::new((0.0, 0.0)),
            anchor: Cell::new(None),
            dpi: Cell::new(DEFAULT_DPI),
        });
        let window = unsafe {
            CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
                CLASS_NAME,
                None,
                WS_POPUP,
                0,
                0,
                0,
                0,
                None,
                None,
                Some(instance),
                None,
            )
        }?;
        unsafe {
            SetWindowLongPtrW(window, GWLP_USERDATA, ptr::from_ref(shared.as_ref()) as isize);
            let corners = DWMWCP_ROUNDSMALL;
            let _ = DwmSetWindowAttribute(
                window,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                ptr::from_ref(&corners).cast(),
                size_of_val(&corners) as u32,
            );
        }
        Ok(Self { window, shared })
    }

    pub fn show(&self, page: Page, anchor: Option<RECT>) -> Result<()> {
        self.shared.size.set(self.shared.renderer.measure(&page)?);
        *self.shared.page.borrow_mut() = Some(page);
        match anchor.or(self.shared.anchor.get()) {
            Some(anchor) => self.reposition(anchor),
            None => Ok(()),
        }
    }

    pub fn reposition(&self, anchor: RECT) -> Result<()> {
        if self.shared.page.borrow().is_none() {
            return Ok(());
        }
        self.shared.anchor.set(Some(anchor));
        unsafe {
            let monitor = MonitorFromRect(&anchor, MONITOR_DEFAULTTONEAREST);
            let mut information = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            GetMonitorInfoW(monitor, &mut information).ok()?;
            let (mut dpi, mut vertical) = (0, 0);
            GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut vertical)?;
            let dpi = dpi as f32;
            let pixels = |length: f32| (length * dpi / DEFAULT_DPI).ceil() as i32;
            let (width, height) = self.shared.size.get();
            let size = SIZE {
                cx: pixels(width),
                cy: pixels(height),
            };
            let position = place(anchor, size, information.rcWork, pixels(ANCHOR_GAP));
            self.shared.dpi.set(dpi);
            SetWindowPos(
                self.window,
                Some(HWND_TOPMOST),
                position.x,
                position.y,
                size.cx,
                size.cy,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            )?;
            let _ = InvalidateRect(Some(self.window), None, false);
        }
        Ok(())
    }

    pub fn hide(&self) {
        if self.shared.page.borrow_mut().take().is_some() {
            self.shared.anchor.set(None);
            let _ = unsafe { ShowWindow(self.window, SW_HIDE) };
        }
    }
}

impl Drop for CandidateWindow {
    fn drop(&mut self) {
        unsafe {
            SetWindowLongPtrW(self.window, GWLP_USERDATA, 0);
            let _ = DestroyWindow(self.window);
        }
    }
}
