use std::{
    cell::{Cell, RefCell},
    ptr,
    rc::Rc,
};

use windows::{
    Win32::{
        Foundation::{D2DERR_RECREATE_TARGET, ERROR_CLASS_ALREADY_EXISTS, HWND, LPARAM, LRESULT, RECT, SIZE, WPARAM},
        Graphics::{
            Direct2D::{Common::D2D1_ALPHA_MODE_IGNORE, ID2D1DCRenderTarget, ID2D1RenderTarget},
            Dwm::{DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUNDSMALL, DwmSetWindowAttribute},
            Gdi::{
                BeginPaint, EndPaint, GetMonitorInfoW, InvalidateRect, MONITOR_DEFAULTTONEAREST, MONITORINFO,
                MonitorFromRect, PAINTSTRUCT,
            },
        },
        UI::{
            HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI},
            WindowsAndMessaging::{
                CS_DROPSHADOW, CreateWindowExW, DefWindowProcW, DestroyWindow, GWLP_USERDATA, GetClientRect,
                GetWindowLongPtrW, HTTRANSPARENT, HWND_TOPMOST, KillTimer, MA_NOACTIVATE, RegisterClassExW, SW_HIDE,
                SWP_NOACTIVATE, SWP_SHOWWINDOW, SetTimer, SetWindowLongPtrW, SetWindowPos, ShowWindow, WM_ERASEBKGND,
                WM_MOUSEACTIVATE, WM_NCHITTEST, WM_PAINT, WM_TIMER, WNDCLASSEXW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
                WS_EX_TOPMOST, WS_POPUP,
            },
        },
    },
    core::{Error, PCWSTR, Result, w},
};

use super::{
    drawing::{DEFAULT_DPI, Factories},
    placement::place,
};
use crate::{guard, log, module};

const CLASS_NAME: PCWSTR = w!("uySKK popup");
const ANCHOR_GAP: f32 = 4.0;
const HIDE_TIMER: usize = 1;

pub(crate) trait Content {
    fn draw(&self, target: &ID2D1RenderTarget, width: f32, height: f32) -> Result<()>;
}

struct Shared {
    factories: Rc<Factories>,
    target: RefCell<Option<ID2D1DCRenderTarget>>,
    content: RefCell<Option<Box<dyn Content>>>,
    size: Cell<(f32, f32)>,
    anchor: Cell<Option<RECT>>,
    dpi: Cell<f32>,
}

impl Shared {
    fn target(&self) -> Result<ID2D1DCRenderTarget> {
        if let Some(target) = self.target.borrow().as_ref() {
            return Ok(target.clone());
        }
        let target = self.factories.dc_target(D2D1_ALPHA_MODE_IGNORE)?;
        *self.target.borrow_mut() = Some(target.clone());
        Ok(target)
    }

    fn paint(&self, window: HWND) -> Result<()> {
        let mut paint = PAINTSTRUCT::default();
        let context = unsafe { BeginPaint(window, &mut paint) };
        let result = (|| {
            let content = self.content.borrow();
            let Some(content) = content.as_ref() else {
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
            let (width, height) = self.size.get();
            let drawn = content.draw(&target, width, height);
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

    fn hide(&self, window: HWND) {
        if self.content.borrow_mut().take().is_some() {
            self.anchor.set(None);
            unsafe {
                let _ = KillTimer(Some(window), HIDE_TIMER);
                let _ = ShowWindow(window, SW_HIDE);
            }
        }
    }
}

unsafe extern "system" fn window_procedure(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let shared = || unsafe { (GetWindowLongPtrW(window, GWLP_USERDATA) as *const Shared).as_ref() };
    match message {
        WM_PAINT => {
            if let Some(shared) = shared()
                && let Err(error) = guard(|| shared.paint(window))
            {
                log(&format!("painting failed: {error}"));
            }
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == HIDE_TIMER => {
            if let Some(shared) = shared() {
                let _ = guard(|| {
                    shared.hide(window);
                    Ok(())
                });
            }
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_NCHITTEST => LRESULT(HTTRANSPARENT as isize),
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        _ => unsafe { DefWindowProcW(window, message, wparam, lparam) },
    }
}

pub(crate) struct Popup {
    window: HWND,
    shared: Box<Shared>,
}

impl Popup {
    pub fn new(factories: Rc<Factories>) -> Result<Self> {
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
            factories,
            target: RefCell::new(None),
            content: RefCell::new(None),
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
            SetWindowLongPtrW(window, GWLP_USERDATA, ptr::from_ref(shared.as_ref()) as _);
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

    pub fn show(&self, content: Box<dyn Content>, size: (f32, f32), anchor: Option<RECT>) -> Result<()> {
        self.shared.size.set(size);
        *self.shared.content.borrow_mut() = Some(content);
        unsafe {
            let _ = KillTimer(Some(self.window), HIDE_TIMER);
        }
        match anchor.or(self.shared.anchor.get()) {
            Some(anchor) => self.reposition(anchor),
            None => Ok(()),
        }
    }

    pub fn reposition(&self, anchor: RECT) -> Result<()> {
        if self.shared.content.borrow().is_none() {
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

    pub fn hide_after(&self, milliseconds: u32) {
        unsafe { SetTimer(Some(self.window), HIDE_TIMER, milliseconds, None) };
    }

    pub fn hide(&self) {
        self.shared.hide(self.window);
    }
}

impl Drop for Popup {
    fn drop(&mut self) {
        unsafe {
            SetWindowLongPtrW(self.window, GWLP_USERDATA, 0);
            let _ = DestroyWindow(self.window);
        }
    }
}
