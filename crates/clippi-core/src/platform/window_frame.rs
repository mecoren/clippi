//! Native window frame policy for the main window.
//!
//! DWM owns the frame: it draws the rounded corners, the 1px window stroke and
//! the drop shadow, so the panel fills the client area as a square and gets
//! clipped by the system frame. The client still covers the whole window
//! rectangle, which keeps the painted content flush with the window edges while
//! `WS_THICKFRAME` keeps the native resize border alive.
//!
//! The frame policy is keyed on a raw `HWND`: each UI shell takes the handle
//! out of its own window object and passes it in, so nothing here depends on a
//! UI framework.

#[cfg(target_os = "windows")]
#[path = "window_frame_windows.rs"]
mod implementation;

/// Apply the DWM frame policy to a top-level window: rounded corners, 1 px
/// stroke, shadow and `WS_THICKFRAME` resize edges.
#[cfg(target_os = "windows")]
pub use implementation::install;

/// Other platforms keep their native decoration (no-op here).
#[cfg(not(target_os = "windows"))]
pub fn install(_hwnd: isize) {}

#[cfg(target_os = "windows")]
mod block_impl {
    use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};

    static BLOCK_SYSTEM_WINDOW_BEHAVIORS: AtomicBool = AtomicBool::new(false);
    static ORIGINAL_WNDPROC: AtomicIsize = AtomicIsize::new(0);
    static IN_MOVE_OPERATION: AtomicBool = AtomicBool::new(false);

    /// Window subclass procedure that intercepts system behaviors while
    /// preserving manual resize. Only active while the block flag is set.
    unsafe extern "system" fn subclass_proc(
        hwnd: *mut std::ffi::c_void,
        msg: u32,
        w_param: usize,
        l_param: isize,
    ) -> isize {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            HTCAPTION, SWP_NOSIZE, WINDOWPOS, WM_ENTERSIZEMOVE, WM_EXITSIZEMOVE,
            WM_NCLBUTTONDBLCLK, WM_WINDOWPOSCHANGING,
        };

        let original = ORIGINAL_WNDPROC.load(Ordering::Acquire);
        if BLOCK_SYSTEM_WINDOW_BEHAVIORS.load(Ordering::Acquire) {
            match msg {
                WM_NCLBUTTONDBLCLK if w_param == HTCAPTION as usize => return 0,
                WM_ENTERSIZEMOVE => {
                    IN_MOVE_OPERATION.store(w_param == HTCAPTION as usize, Ordering::Release);
                }
                WM_EXITSIZEMOVE => IN_MOVE_OPERATION.store(false, Ordering::Release),
                WM_WINDOWPOSCHANGING if IN_MOVE_OPERATION.load(Ordering::Acquire) => {
                    // SAFETY: Windows passes a valid WINDOWPOS for this message.
                    let wp = unsafe { &mut *(l_param as *mut WINDOWPOS) };
                    wp.flags |= SWP_NOSIZE;
                }
                _ => {}
            }
        }
        let orig_fn: unsafe extern "system" fn(*mut std::ffi::c_void, u32, usize, isize) -> isize =
            unsafe { std::mem::transmute(original) };
        unsafe { orig_fn(hwnd, msg, w_param, l_param) }
    }

    pub(super) fn apply(hwnd: isize, block: bool) {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            GetWindowLongW, SetWindowLongPtrW, SetWindowLongW, SetWindowPos, GWLP_WNDPROC,
            GWL_STYLE, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER,
            WS_MAXIMIZEBOX,
        };

        if hwnd == 0 {
            return;
        }
        BLOCK_SYSTEM_WINDOW_BEHAVIORS.store(block, Ordering::Release);
        let hwnd = hwnd as *mut std::ffi::c_void;
        // SAFETY: the caller passes the main window's HWND on the UI thread.
        unsafe {
            let style = GetWindowLongW(hwnd, GWL_STYLE);
            let new_style = if block {
                style & !(WS_MAXIMIZEBOX as i32)
            } else {
                style | WS_MAXIMIZEBOX as i32
            };
            SetWindowLongW(hwnd, GWL_STYLE, new_style);
            SetWindowPos(
                hwnd,
                std::ptr::null_mut(),
                0,
                0,
                0,
                0,
                SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
            );
            if block && ORIGINAL_WNDPROC.load(Ordering::Acquire) == 0 {
                let old_proc =
                    SetWindowLongPtrW(hwnd, GWLP_WNDPROC, subclass_proc as *const () as isize);
                ORIGINAL_WNDPROC.store(old_proc, Ordering::Release);
            }
        }
    }
}

/// 屏蔽系统窗口行为（标题栏双击最大化、拖动时的 Aero Snap），保留手动缩放。
#[cfg(target_os = "windows")]
pub fn set_block_system_behaviors(hwnd: isize, block: bool) {
    block_impl::apply(hwnd, block);
}

/// 非 Windows 平台不支持屏蔽系统窗口行为。
#[cfg(not(target_os = "windows"))]
pub fn set_block_system_behaviors(_hwnd: isize, _block: bool) {}
