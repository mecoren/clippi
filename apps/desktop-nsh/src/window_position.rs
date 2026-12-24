//! 主窗口定位计算（纯逻辑）：居中、跟随鼠标、记住位置，全部钳制到工作区。

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WorkArea {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

pub fn clamp_to_work_area(x: f32, y: f32, win_w: f32, win_h: f32, area: WorkArea) -> (f32, f32) {
    let max_x = (area.x + area.width - win_w).max(area.x);
    let max_y = (area.y + area.height - win_h).max(area.y);
    (x.clamp(area.x, max_x), y.clamp(area.y, max_y))
}

pub fn center_position(win_w: f32, win_h: f32, area: WorkArea) -> (f32, f32) {
    let x = area.x + (area.width - win_w) / 2.0;
    let y = area.y + (area.height - win_h) / 2.0;
    clamp_to_work_area(x, y, win_w, win_h, area)
}

pub fn follow_position(
    cursor_x: f32,
    cursor_y: f32,
    win_w: f32,
    win_h: f32,
    area: WorkArea,
) -> (f32, f32) {
    clamp_to_work_area(cursor_x - 16.0, cursor_y - 12.0, win_w, win_h, area)
}

/// 快速窗口在光标附近弹出：优先右下偏移，越界时翻到光标左上，最后钳制到工作区。
pub fn quick_position(
    cursor_x: f32,
    cursor_y: f32,
    win_w: f32,
    win_h: f32,
    area: WorkArea,
) -> (f32, f32) {
    let mut x = cursor_x + 12.0;
    let mut y = cursor_y + 12.0;
    if x + win_w > area.x + area.width {
        x = cursor_x - win_w - 12.0;
    }
    if y + win_h > area.y + area.height {
        y = cursor_y - win_h - 12.0;
    }
    clamp_to_work_area(x, y, win_w, win_h, area)
}

pub fn remember_position(
    saved_x: f32,
    saved_y: f32,
    saved_w: f32,
    saved_h: f32,
    area: WorkArea,
) -> Option<(f32, f32, f32, f32)> {
    if saved_w <= 0.0 || saved_h <= 0.0 {
        return None;
    }
    let w = saved_w.min(area.width.max(saved_w));
    let h = saved_h.min(area.height.max(saved_h));
    let (x, y) = clamp_to_work_area(saved_x, saved_y, w, h, area);
    Some((x, y, w, h))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area() -> WorkArea {
        WorkArea {
            x: 0.0,
            y: 0.0,
            width: 1920.0,
            height: 1040.0,
        }
    }

    #[test]
    fn center_places_window_in_middle() {
        assert_eq!(center_position(480.0, 720.0, area()), (720.0, 160.0));
    }

    #[test]
    fn follow_offsets_from_cursor_and_clamps_to_edges() {
        assert_eq!(
            follow_position(500.0, 200.0, 480.0, 720.0, area()),
            (484.0, 188.0)
        );
        assert_eq!(
            follow_position(500.0, 400.0, 480.0, 720.0, area()),
            (484.0, 320.0)
        );
        let (x, y) = follow_position(1910.0, 1030.0, 480.0, 720.0, area());
        assert_eq!((x, y), (1440.0, 320.0));
        let (x, y) = follow_position(0.0, 0.0, 480.0, 720.0, area());
        assert_eq!((x, y), (0.0, 0.0));
    }

    #[test]
    fn remember_restores_saved_size_and_position() {
        let restored = remember_position(100.0, 80.0, 560.0, 800.0, area());
        assert_eq!(restored, Some((100.0, 80.0, 560.0, 800.0)));
        let clamped = remember_position(1900.0, 1000.0, 560.0, 800.0, area());
        assert_eq!(clamped, Some((1360.0, 240.0, 560.0, 800.0)));
        assert_eq!(remember_position(0.0, 0.0, 0.0, 0.0, area()), None);
    }

    #[test]
    fn secondary_display_work_area_keeps_negative_origin() {
        let second = WorkArea {
            x: -1920.0,
            y: 0.0,
            width: 1920.0,
            height: 1040.0,
        };
        assert_eq!(center_position(480.0, 720.0, second), (-1200.0, 160.0));
    }

    #[test]
    fn quick_position_flips_and_clamps_near_edges() {
        assert_eq!(
            quick_position(500.0, 300.0, 430.0, 326.0, area()),
            (512.0, 312.0)
        );
        // 右下越界：翻到光标左上。
        assert_eq!(
            quick_position(1800.0, 1000.0, 430.0, 326.0, area()),
            (1358.0, 662.0)
        );
        // 光标靠左上时正常向右下偏移。
        assert_eq!(
            quick_position(20.0, 20.0, 430.0, 326.0, area()),
            (32.0, 32.0)
        );
        let small = WorkArea {
            x: 0.0,
            y: 0.0,
            width: 400.0,
            height: 300.0,
        };
        assert_eq!(
            quick_position(900.0, 900.0, 430.0, 326.0, small),
            (0.0, 0.0)
        );
    }
}
