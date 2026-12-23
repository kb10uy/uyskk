#[cfg(windows)]
fn main() -> windows::core::Result<()> {
    use std::{env, rc::Rc};

    use uyskk_windows::{
        drawing::Factories,
        notice::{self, Notice},
    };
    use windows::Win32::{
        Foundation::RECT,
        UI::{
            HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext},
            WindowsAndMessaging::{DispatchMessageW, GetMessageW, MSG, SetTimer, WM_TIMER},
        },
    };

    let mut arguments = env::args().skip(1);
    let error = arguments
        .next()
        .unwrap_or_else(|| "dictionary server: no answer".to_owned());
    let seconds = arguments.next().and_then(|argument| argument.parse().ok()).unwrap_or(3);

    unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) }?;
    let notice = Notice::new(Rc::new(Factories::new()?))?;
    let caret = RECT {
        left: 200,
        top: 200,
        right: 202,
        bottom: 224,
    };
    notice.show(&notice::text(&error), caret)?;

    let mut message = MSG::default();
    unsafe {
        SetTimer(None, 0, seconds * 1000, None);
        while GetMessageW(&mut message, None, 0, 0).as_bool()
            && !(message.message == WM_TIMER && message.hwnd.is_invalid())
        {
            DispatchMessageW(&message);
        }
    }
    Ok(())
}

#[cfg(not(windows))]
fn main() {}
