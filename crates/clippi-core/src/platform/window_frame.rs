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
