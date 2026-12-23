#[cfg(windows)]
fn main() -> windows::core::Result<()> {
    use std::{env, rc::Rc};

    use uyskk_windows::{chip::ModeChip, drawing::Factories, mode::MODES};
    use windows::Win32::{
        Foundation::RECT,
        UI::{
            HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext},
            WindowsAndMessaging::{DispatchMessageW, GetMessageW, MSG, SetTimer, WM_TIMER},
        },
    };

    let mut arguments = env::args().skip(1).map(|argument| argument.parse().ok());
    let mode = MODES[arguments.next().flatten().unwrap_or(0).min(MODES.len() - 1)];
    let seconds = arguments.next().flatten().unwrap_or(3);

    unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) }?;
    let chip = ModeChip::new(Rc::new(Factories::new()?))?;
    let caret = RECT {
        left: 200,
        top: 200,
        right: 202,
        bottom: 224,
    };
    chip.show(mode, caret, 1200)?;

    let mut message = MSG::default();
    unsafe {
        SetTimer(None, 0, seconds as u32 * 1000, None);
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
