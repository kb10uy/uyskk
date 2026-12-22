use windows::Win32::Foundation::{POINT, RECT, SIZE};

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
