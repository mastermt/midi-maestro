//! Keep a maximized window on the monitor where the user left it.
//!
//! On some multi-monitor setups the maximize button places the window across
//! both screens. These helpers decide when that happened and which monitor
//! should receive the window.

/// Axis-aligned rectangle in physical pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScreenRect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl ScreenRect {
    pub fn right(self) -> i32 {
        self.x.saturating_add(self.width)
    }

    pub fn bottom(self) -> i32 {
        self.y.saturating_add(self.height)
    }

    pub fn center(self) -> (i32, i32) {
        (self.x + self.width / 2, self.y + self.height / 2)
    }

    pub fn contains_point(self, x: i32, y: i32) -> bool {
        x >= self.x && y >= self.y && x < self.right() && y < self.bottom()
    }
}

/// Overlap of two rectangles, in square pixels.
pub fn overlap_area(a: ScreenRect, b: ScreenRect) -> i64 {
    let width = a.right().min(b.right()) - a.x.max(b.x);
    let height = a.bottom().min(b.bottom()) - a.y.max(b.y);
    if width <= 0 || height <= 0 {
        0
    } else {
        i64::from(width) * i64::from(height)
    }
}

/// How many monitors the window covers by more than a thin border.
pub fn covered_monitors(window: ScreenRect, monitors: &[ScreenRect], min_overlap_px: i32) -> usize {
    let min_area = i64::from(min_overlap_px.max(1)).pow(2);
    monitors
        .iter()
        .filter(|monitor| overlap_area(window, **monitor) >= min_area)
        .count()
}

/// Monitor that contains the point, or the monitor with the largest overlap.
pub fn monitor_for_window(window: ScreenRect, monitors: &[ScreenRect]) -> Option<ScreenRect> {
    let (cx, cy) = window.center();
    if let Some(monitor) = monitors.iter().copied().find(|monitor| monitor.contains_point(cx, cy)) {
        return Some(monitor);
    }
    monitors
        .iter()
        .copied()
        .max_by_key(|monitor| overlap_area(window, *monitor))
        .filter(|monitor| overlap_area(window, *monitor) > 0)
}

/// Work area of each monitor, in physical pixels.
pub fn monitor_work_areas(window: &winit::window::Window) -> Vec<ScreenRect> {
    window
        .available_monitors()
        .filter_map(|monitor| work_area_for_monitor(&monitor))
        .collect()
}

/// Outer window rectangle in physical pixels.
pub fn window_rect(window: &winit::window::Window) -> Option<ScreenRect> {
    let position = window.outer_position().ok()?;
    let size = window.outer_size();
    Some(ScreenRect {
        x: position.x,
        y: position.y,
        width: size.width as i32,
        height: size.height as i32,
    })
}

/// Move the window onto one monitor and maximize it there.
pub fn maximize_on_monitor(window: &winit::window::Window, monitor: ScreenRect) {
    window.set_maximized(false);
    window.set_outer_position(winit::dpi::PhysicalPosition::new(monitor.x + 40, monitor.y + 40));
    window.set_maximized(true);
}

/// Size the window to one monitor's work area without using the maximize state.
pub fn fill_monitor(window: &winit::window::Window, monitor: ScreenRect) {
    window.set_maximized(false);
    place_outer_rect(window, monitor);
}

fn work_area_for_monitor(monitor: &winit::monitor::MonitorHandle) -> Option<ScreenRect> {
    let position = monitor.position();
    let size = monitor.size();
    let fallback = ScreenRect {
        x: position.x,
        y: position.y,
        width: size.width as i32,
        height: size.height as i32,
    };
    #[cfg(windows)]
    if let Some(work) = windows_work_area(fallback) {
        return Some(work);
    }
    Some(fallback)
}

fn place_outer_rect(window: &winit::window::Window, rect: ScreenRect) {
    #[cfg(windows)]
    if windows_place(window, rect) {
        return;
    }
    window.set_outer_position(winit::dpi::PhysicalPosition::new(rect.x, rect.y));
    let _ = window.request_inner_size(winit::dpi::PhysicalSize::new(
        rect.width.max(1) as u32,
        rect.height.max(1) as u32,
    ));
}

#[cfg(windows)]
fn windows_work_area(monitor: ScreenRect) -> Option<ScreenRect> {
    use windows_sys::Win32::Foundation::POINT;
    use windows_sys::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTONEAREST,
    };

    let (cx, cy) = monitor.center();
    let handle = unsafe { MonitorFromPoint(POINT { x: cx, y: cy }, MONITOR_DEFAULTTONEAREST) };
    if handle.is_null() {
        return None;
    }
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        rcMonitor: unsafe { std::mem::zeroed() },
        rcWork: unsafe { std::mem::zeroed() },
        dwFlags: 0,
    };
    let ok = unsafe { GetMonitorInfoW(handle, &mut info) };
    if ok == 0 {
        return None;
    }
    Some(ScreenRect {
        x: info.rcWork.left,
        y: info.rcWork.top,
        width: info.rcWork.right - info.rcWork.left,
        height: info.rcWork.bottom - info.rcWork.top,
    })
}

#[cfg(windows)]
fn windows_place(window: &winit::window::Window, rect: ScreenRect) -> bool {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::UI::WindowsAndMessaging::{SetWindowPos, SWP_NOACTIVATE, SWP_NOZORDER};

    let Ok(handle) = window.window_handle() else {
        return false;
    };
    let RawWindowHandle::Win32(win32) = handle.as_raw() else {
        return false;
    };
    let hwnd = win32.hwnd.get() as HWND;
    let placed = unsafe {
        SetWindowPos(
            hwnd,
            std::ptr::null_mut(),
            rect.x,
            rect.y,
            rect.width,
            rect.height,
            SWP_NOZORDER | SWP_NOACTIVATE,
        )
    };
    placed != 0
}

/// True when a maximized window is not sitting on a single monitor.
pub fn maximized_placement_is_wrong(
    window: ScreenRect,
    monitors: &[ScreenRect],
    home: Option<ScreenRect>,
) -> bool {
    if monitors.len() < 2 {
        return false;
    }
    if covered_monitors(window, monitors, 48) > 1 {
        return true;
    }
    let Some(home) = home else {
        return false;
    };
    let (cx, cy) = window.center();
    !home.contains_point(cx, cy)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn monitor(x: i32, y: i32) -> ScreenRect {
        ScreenRect {
            x,
            y,
            width: 1920,
            height: 1080,
        }
    }

    #[test]
    fn window_on_the_second_monitor_covers_one_screen() {
        let monitors = [monitor(0, 0), monitor(1920, 0)];
        let window = ScreenRect {
            x: 2100,
            y: 80,
            width: 1280,
            height: 800,
        };
        assert_eq!(covered_monitors(window, &monitors, 48), 1);
        assert!(!maximized_placement_is_wrong(window, &monitors, Some(monitors[1])));
    }

    #[test]
    fn maximize_centered_across_both_monitors_is_wrong() {
        let monitors = [monitor(0, 0), monitor(1920, 0)];
        let window = ScreenRect {
            x: 960,
            y: 140,
            width: 1920,
            height: 800,
        };
        assert_eq!(covered_monitors(window, &monitors, 48), 2);
        assert!(maximized_placement_is_wrong(window, &monitors, Some(monitors[1])));
        assert_eq!(monitor_for_window(window, &monitors), Some(monitors[1]));
    }

    #[test]
    fn maximize_that_lands_on_the_other_monitor_is_wrong() {
        let monitors = [monitor(0, 0), monitor(1920, 0)];
        let window = ScreenRect {
            x: 0,
            y: 0,
            width: 1920,
            height: 1080,
        };
        assert!(maximized_placement_is_wrong(window, &monitors, Some(monitors[1])));
    }

    #[test]
    fn a_single_monitor_never_needs_the_correction() {
        let monitors = [monitor(0, 0)];
        let window = ScreenRect {
            x: 0,
            y: 0,
            width: 1920,
            height: 1080,
        };
        assert!(!maximized_placement_is_wrong(window, &monitors, Some(monitors[0])));
    }
}
