#[cfg(windows)]
fn main() -> windows::core::Result<()> {
    use std::{env, rc::Rc};

    use uyskk_core::{Candidate, CandidateList, Candidates};
    use uyskk_windows::{
        candidate_window::CandidateWindow,
        candidates::{Page, Style},
        drawing::Factories,
    };
    use windows::Win32::{
        Foundation::RECT,
        UI::{
            HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext},
            WindowsAndMessaging::{DispatchMessageW, GetMessageW, MSG, SetTimer, WM_TIMER},
        },
    };

    const ENTRIES: &[(&str, Option<&str>)] = &[
        ("書", None),
        ("欠", None),
        ("掛", None),
        ("賭", None),
        ("架", Some("橋を架ける")),
        ("駆", Some("馬が駆ける")),
        ("翔", None),
        (
            "懸",
            Some("命を懸ける。長い注釈はウィンドウの最大幅に収まるように末尾を省略する"),
        ),
        ("𠮟", Some("JIS X 0213 の第 3 水準")),
        ("🖊", Some("絵文字")),
        ("描", Some("絵を描く")),
        ("缺", None),
        ("搔", Some("頭を搔く")),
    ];

    let mut arguments = env::args().skip(1).map(|argument| argument.parse().ok());
    let selected = arguments.next().flatten().unwrap_or(5);
    let seconds = arguments.next().flatten().unwrap_or(10);
    let font_size = arguments.next().flatten().unwrap_or(16);

    let items: Vec<Candidate> = ENTRIES
        .iter()
        .map(|(text, annotation)| Candidate {
            annotation: annotation.map(str::to_owned),
            ..Candidate::new(*text)
        })
        .collect();
    let selected = selected.min(items.len() - 1);
    let list = CandidateList::default();
    let candidates = Candidates {
        items: &items,
        selected,
        page: list.page(selected, items.len()),
        labels: &list.labels[0],
    };
    let Some(page) = Page::new(&candidates, true) else {
        println!("candidate {selected} is shown without the window");
        return Ok(());
    };

    unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) }?;
    let style = Style::new("", font_size as u32, 320);
    let window = CandidateWindow::new(Rc::new(Factories::new()?), style)?;
    let anchor = RECT {
        left: 200,
        top: 200,
        right: 320,
        bottom: 224,
    };
    window.show(page, Some(anchor))?;

    let mut message = MSG::default();
    unsafe {
        SetTimer(None, 0, seconds as u32 * 1000, None);
        while GetMessageW(&mut message, None, 0, 0).as_bool() && message.message != WM_TIMER {
            DispatchMessageW(&message);
        }
    }
    Ok(())
}

#[cfg(not(windows))]
fn main() {}
