use windows::{
    Win32::{
        Foundation::{HWND, POINT, RECT, SIZE},
        Graphics::Gdi::ClientToScreen,
        UI::{
            TextServices::TF_E_NOLAYOUT,
            WindowsAndMessaging::{GA_ROOT, GetAncestor},
        },
    },
    core::Result,
};

pub fn anchor(extent: Result<RECT>, corner: impl FnOnce() -> Option<RECT>) -> Option<RECT> {
    match extent {
        Ok(extent) if extent != RECT::default() => Some(extent),
        Err(error) if error.code() == TF_E_NOLAYOUT => None,
        _ => corner(),
    }
}

pub fn window_corner(window: HWND) -> Option<RECT> {
    let mut corner = POINT::default();
    let found = unsafe { ClientToScreen(GetAncestor(window, GA_ROOT), &mut corner) };
    found.as_bool().then_some(RECT {
        left: corner.x,
        top: corner.y,
        right: corner.x,
        bottom: corner.y,
    })
}

pub fn place(anchor: RECT, size: SIZE, area: RECT, gap: i32) -> POINT {
    let below = anchor.bottom + gap;
    let above = anchor.top - gap - size.cy;
    let y = if below + size.cy > area.bottom && above >= area.top {
        above
    } else {
        below
    };
    let x = anchor.left.min(area.right - size.cx).max(area.left);
    POINT { x, y }
}

#[cfg(test)]
mod tests {
    use windows::{
        Win32::{
            Foundation::{E_NOTIMPL, TRUE},
            UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, WINDOW_EX_STYLE, WS_CHILD, WS_POPUP},
        },
        core::w,
    };

    use super::*;

    const AREA: RECT = RECT {
        left: 0,
        top: 0,
        right: 1000,
        bottom: 800,
    };
    const SIZE: SIZE = SIZE { cx: 200, cy: 100 };

    fn anchor(left: i32, top: i32) -> RECT {
        RECT {
            left,
            top,
            right: left + 50,
            bottom: top + 20,
        }
    }

    #[test]
    fn the_corner_stands_in_for_an_extent_that_is_not_reported() {
        let corner = || Some(anchor(7, 9));
        assert_eq!(
            super::anchor(Ok(anchor(300, 400)), || unreachable!()),
            Some(anchor(300, 400))
        );
        assert_eq!(super::anchor(Ok(RECT::default()), corner), Some(anchor(7, 9)));
        assert_eq!(super::anchor(Err(E_NOTIMPL.into()), corner), Some(anchor(7, 9)));
        assert_eq!(super::anchor(Err(E_NOTIMPL.into()), || None), None);
        assert_eq!(super::anchor(Err(TF_E_NOLAYOUT.into()), || unreachable!()), None);
    }

    #[test]
    fn the_corner_is_that_of_the_top_level_window() {
        let create = |style, parent, x, y| unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("STATIC"),
                None,
                style,
                x,
                y,
                300,
                200,
                parent,
                None,
                None,
                None,
            )
            .unwrap()
        };
        let top = create(WS_POPUP, None, 120, 80);
        let child = create(WS_CHILD, Some(top), 10, 20);
        let corner = RECT {
            left: 120,
            top: 80,
            right: 120,
            bottom: 80,
        };
        assert_eq!(window_corner(child), Some(corner));
        assert_eq!(window_corner(top), Some(corner));
        assert_eq!(window_corner(HWND::default()), None);
        assert_eq!(unsafe { DestroyWindow(top) }.map(|()| TRUE), Ok(TRUE));
    }

    #[test]
    fn sits_below_the_left_edge_of_the_anchor() {
        assert_eq!(place(anchor(300, 400), SIZE, AREA, 4), POINT { x: 300, y: 424 });
    }

    #[test]
    fn flips_above_when_there_is_no_room_below() {
        assert_eq!(place(anchor(300, 700), SIZE, AREA, 4), POINT { x: 300, y: 596 });
    }

    #[test]
    fn stays_below_when_there_is_no_room_above_either() {
        let short = RECT { bottom: 150, ..AREA };
        assert_eq!(place(anchor(300, 60), SIZE, short, 4), POINT { x: 300, y: 84 });
    }

    #[test]
    fn stays_inside_the_sides_of_the_area() {
        assert_eq!(place(anchor(900, 400), SIZE, AREA, 4).x, 800);
        assert_eq!(place(anchor(-30, 400), SIZE, AREA, 4).x, 0);
    }
}
