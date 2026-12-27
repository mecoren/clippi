//! Window manager — unified window state, positioning, and poll loop.
//!
//! --- Owns the window lifecycle: show/hide, activate, position calculation, ---
//! --- auto-hide on focus loss, and hotkey-triggered show. Replaces the ---
//! Slint-era `Frontend` + `FocusService` + `HotkeyService` + `Looper` combo.

use std::cell::Cell;
use std::rc::Rc;
#[cfg(target_os = "windows")]
use std::sync::atomic::AtomicIsize;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use gpui::*;

use crate::ui::preview::{
    dock_preview_bounds, PreviewConnectorView, PreviewFlyoutTarget, PreviewFlyoutView,
    PreviewWindowEvent, PreviewWindowView,
};
#[cfg(target_os = "macos")]
use crate::ui::quick_paste::QUICK_WINDOW_CORNER_RADIUS;
use crate::ui::quick_paste::{
    quick_window_height, QuickPasteEvent, QuickPasteView, QUICK_WINDOW_WIDTH,
};
use clippi_core::core::cache_cleanup::{
    cache_cleanup_due, cleanup_marker_for_interval, retention_cleanup_due, transfer_cleanup_due,
};
use clippi_core::core::data_operation::{DataOperationGuard, DataOperationState};
use clippi_core::core::frontend::{
    clamp_to_work_area, PositionMode, DEFAULT_WINDOW_HEIGHT, DEFAULT_WINDOW_WIDTH, PANEL_OFFSET_X,
    SUPPRESS_DURATION_MS,
};
use clippi_core::core::i18n_keys::I18nKey;
use clippi_core::platform::focus::{start_focus_watcher, FocusWatcher};
use clippi_core::platform::hotkey::{
    create_hotkey_listener, hotkey_display, HotkeyEvent, HotkeyListener, HotkeyRecordingPress,
    QuickAction,
};
use clippi_core::platform::keyboard_hook::{self, QuickKey};
use clippi_core::platform::monitor;
use clippi_core::platform::tray::{TrayAction, TrayManager};
#[cfg(target_os = "windows")]
use clippi_core::platform::windows_hotkeys;
use clippi_core::services::config_sync::{ConfigSyncResult, ConfigSyncService};
use clippi_core::services::gpui_clipboard::GpuiClipboardService;
use clippi_core::services::gpui_sync::GpuiSyncService;
use clippi_core::services::transfer_station::GpuiTransferService;
use clippi_core::services::update;
use clippi_core::state::app::AppState;

/// Shared foreground app name for cross-service coordination.
pub type ForegroundAppName = Arc<Mutex<String>>;

/// Native window handle for a GPUI window (HWND / NSWindow).
fn native_window_handle(window: &Window) -> Option<isize> {
    match raw_window_handle::HasWindowHandle::window_handle(window)
        .ok()?
        .as_raw()
    {
        #[cfg(target_os = "windows")]
        raw_window_handle::RawWindowHandle::Win32(handle) => Some(handle.hwnd.get()),
        #[cfg(target_os = "macos")]
        raw_window_handle::RawWindowHandle::AppKit(handle) => {
            let view = handle.ns_view.as_ptr() as *mut objc2::runtime::AnyObject;
            let native: *mut objc2_app_kit::NSWindow = unsafe { objc2::msg_send![view, window] };
            Some(native as isize)
        }
        _ => None,
    }
}

/// A logical-screen `Bounds` as a connector `ScreenRect`.
fn screen_rect_of(bounds: &Bounds<Pixels>) -> crate::ui::preview::connector::ScreenRect {
    (
        f32::from(bounds.origin.x),
        f32::from(bounds.origin.y),
        f32::from(bounds.size.width),
        f32::from(bounds.size.height),
    )
}

/// The target's 1px tall pointer anchor in logical screen pixels: the
/// vertical center the flyout docks to. The connector derives its own source
/// anchor from the flyout's animated rect, keeping both ends on one clock.
fn flyout_anchor(
    target: &PreviewFlyoutTarget,
    card: crate::ui::preview::connector::ScreenRect,
) -> crate::ui::preview::connector::ScreenRect {
    let pointer_screen_y = card.1 + (target.pointer_y - target.card_top);
    crate::ui::preview::connector::pointer_anchor_rect(card, pointer_screen_y)
}

/// One flyout rect animation, stepped once per rendered frame. Carried between
/// `on_next_frame` callbacks; the generation token lets a hide or direct
/// placement stop the loop. Retargets while the loop is running only rewrite
/// the shared `target` cell, so the spring keeps its clock and velocity and
/// pointer motion never restarts the motion or drops elapsed time.
struct FlyoutAnim {
    attachment: Rc<clippi_core::platform::preview_flyout::Attachment>,
    wm: Entity<WindowManager>,
    /// Shared goal rect; retargets rewrite it between frames.
    target: Rc<Cell<[f32; 4]>>,
    /// Shared logical (unrounded) position. The spring integrates this instead
    /// of re-reading the pixel-snapped native rect, whose 1 px rounding would
    /// keep the position error above the settle threshold forever.
    position: Rc<Cell<Option<[f32; 4]>>>,
    /// Shared with the WindowManager so a retarget inherits the velocity.
    velocity: Rc<Cell<[f32; 4]>>,
    /// Whether a spring loop is currently scheduled. Cleared on settle so a
    /// stationary flyout stops requesting frames.
    running: Rc<Cell<bool>>,
    last: Instant,
    /// Native canvas origin seen so far.
    canvas_origin: Option<(f32, f32)>,
    generation: Rc<Cell<u64>>,
    my_generation: u64,
}

/// Advance the flyout card by one vsync. Runs inside GPUI's frame callback: the
/// native canvas never resizes, only the in-app card rect moves, so paint and
/// composite land together instead of stretching a stale swapchain against a
/// freshly resized native window (which read as jitter). The connector line is
/// fed the same rect each step.
fn flyout_anim_step(window: &mut Window, cx: &mut App, mut anim: FlyoutAnim) {
    if anim.generation.get() != anim.my_generation {
        // A newer generation owns the shared state now; leave `running`,
        // position and velocity untouched or we would clobber that loop.
        return;
    }
    let current = anim.position.get().or_else(|| {
        anim.attachment
            .current_rect()
            .map(|rect| [rect.0, rect.1, rect.2, rect.3])
    });
    let Some(current) = current else {
        anim.running.set(false);
        return;
    };
    let dt = anim.last.elapsed().as_secs_f32();
    anim.last = Instant::now();
    let target = anim.target.get();
    let (axes, velocity, settled) = spring_step_rect(current, anim.velocity.get(), target, dt);
    let rect = if settled { target } else { axes };
    let rect_tuple = (rect[0], rect[1], rect[2], rect[3]);
    anim.velocity.set(if settled { [0.; 4] } else { velocity });
    anim.position.set(Some(rect));
    if !anim.attachment.place(rect_tuple) {
        anim.running.set(false);
        if let Some(view) = anim.wm.read(cx).preview_flyout_view.clone() {
            view.update(cx, |view, cx| view.set_anim_size(None, cx));
        }
        return;
    }
    let origin = anim
        .attachment
        .canvas_origin()
        .unwrap_or((rect[0], rect[1]));
    if anim.canvas_origin != Some(origin) {
        anim.canvas_origin = Some(origin);
        // The first place creates the work-area canvas; its re-entrant
        // `WM_SIZE` bounds callback is skipped while the App is borrowed here,
        // so sync the viewport explicitly before the draw that follows. Later
        // frames keep the same canvas and skip the redundant relayout.
        window.bounds_changed(cx);
    }
    if let Some(view) = anim.wm.read(cx).preview_flyout_view.clone() {
        view.update(cx, |view, cx| {
            view.set_card_screen_rect(origin, rect_tuple, cx)
        });
    }
    if let Some(connector) = anim.wm.read(cx).preview_connector_view.clone() {
        connector.update(cx, |view, cx| view.set_target_rect(rect_tuple, cx));
    }
    if settled {
        // Hand the frame back to the settled card's content view and stop
        // requesting frames until the next retarget.
        anim.running.set(false);
        if let Some(view) = anim.wm.read(cx).preview_flyout_view.clone() {
            view.update(cx, |view, cx| view.set_anim_size(None, cx));
        }
        return;
    }
    window.on_next_frame(move |window, cx| flyout_anim_step(window, cx, anim));
}

/// One spring step across the four rect axes. Pure so the convergence and
/// mid-flight retarget behavior can be unit tested without a window.
fn spring_step_rect(
    current: [f32; 4],
    velocity: [f32; 4],
    target: [f32; 4],
    dt: f32,
) -> ([f32; 4], [f32; 4], bool) {
    let mut axes = current;
    let mut next_velocity = velocity;
    for (axis, value) in axes.iter_mut().enumerate() {
        let (x, v) =
            crate::ui::design::motion::spring_step(*value, next_velocity[axis], target[axis], dt);
        *value = x;
        next_velocity[axis] = v;
    }
    let settled = (0..4).all(|axis| {
        crate::ui::design::motion::spring_settled(axes[axis], next_velocity[axis], target[axis])
    });
    (axes, next_velocity, settled)
}

/// UI-thread-only, scoped suspension for native dialogs. Separate from the
/// user's auto-hide preference; overlapping dialogs each retain their scope.
#[derive(Default)]
struct NativeDialogState {
    active: Cell<usize>,
    resume_after: Cell<Option<Instant>>,
}

impl NativeDialogState {
    fn suspend(self: &Rc<Self>) -> NativeDialogGuard {
        self.active.set(self.active.get() + 1);
        self.resume_after.set(None);
        NativeDialogGuard(self.clone())
    }

    fn is_suppressed(&self, now: Instant) -> bool {
        self.active.get() > 0 || self.resume_after.get().is_some_and(|until| now <= until)
    }
}

/// Dropping the foreground task (including cancellation) restores auto-hide.
pub struct NativeDialogGuard(Rc<NativeDialogState>);

impl Drop for NativeDialogGuard {
    fn drop(&mut self) {
        let remaining = self.0.active.get() - 1;
        self.0.active.set(remaining);
        if remaining == 0 {
            // Native focus restoration can arrive after the dialog resolves.
            self.0.resume_after.set(Some(
                Instant::now() + Duration::from_millis(SUPPRESS_DURATION_MS),
            ));
        }
    }
}

/// Result from a completed data maintenance job.
#[derive(Debug, Clone)]
pub enum DataMaintenanceResult {
    Cleanup {
        stats: clippi_core::core::cache_cleanup::CleanupStats,
        cache_marker: Option<String>,
        retention_marker: Option<String>,
        show_toast: bool,
    },
    ClearClipboard {
        stats: clippi_core::core::cache_cleanup::ClearClipboardStats,
        cache_marker: Option<String>,
    },
    Failed(String),
}

/// Backoff applied after a partially failed maintenance job. The 200ms poll
/// loop would otherwise re-trigger the job immediately because the success
/// markers are not advanced.
const MAINTENANCE_RETRY_BACKOFF: std::time::Duration = std::time::Duration::from_secs(3600);

/// Trailing-edge debounce before window geometry is persisted after a change.
const GEOMETRY_DEBOUNCE: std::time::Duration = std::time::Duration::from_millis(500);

fn geometry_retry_delay(retry_count: u32) -> Duration {
    let backoff_secs = (1u64 << retry_count.saturating_sub(1).min(5)).min(30);
    Duration::from_secs(backoff_secs)
}

/// Visibility-guard decision for one window (04-spec v2 G2, issue-75).
///
/// Pure and cross-platform so `#[cfg(test)]` can exercise the full
/// state-bit × hwnd-validity × HWND-visibility combination table (AC2)
/// without a live window. It reads only the passed inputs and never
/// consults or writes any Clippi state, so no parallel visibility flag is
/// introduced — `visible` / `quick_visible` remain the only visibility
/// truth (G2/G6).
///
/// Returns `true` (re-hide) exactly when the Clippi state bit says the
/// window should be hidden but the HWND is actually visible:
/// `!state_visible && hwnd_valid && hwnd_visible`. An invalid `hwnd`
/// (`hwnd == 0`) always yields `false` and is safely skipped.
///
/// This cross-platform pure helper is referenced only by the Windows-only
/// guard (`poll_visibility_guard`) and `#[cfg(test)]` modules; on macOS /
/// Linux non-test builds it is intentionally unused, so silence the
/// warn-by-default `dead_code` lint (repo convention: zero warnings).
#[allow(dead_code)]
fn visibility_guard_should_hide(state_visible: bool, hwnd_valid: bool, hwnd_visible: bool) -> bool {
    hwnd_valid && !state_visible && hwnd_visible
}

/// Retry bringing the just-shown main window to the foreground.
///
/// The summoning hotkey normally grants the activation, but Windows can still
/// refuse it (foreground lock, an elevated foreground window, another app that
/// keeps the focus). A panel that is visible but never focused looks exactly
/// like "the hotkey did nothing", and `auto_hide` used to dismiss it a moment
/// later. This is the documented `AttachThreadInput` activation workaround: it
/// briefly shares the foreground thread's input state so `SetForegroundWindow`
/// is allowed, then detaches.
#[cfg(target_os = "windows")]
fn retry_main_window_activation(hwnd: isize) {
    use windows_sys::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetForegroundWindow, GetWindowThreadProcessId, SetForegroundWindow,
    };
    // SAFETY: foreground queries are read-only; `AttachThreadInput` /
    // `SetForegroundWindow` only affect this session's input focus and are
    // paired (attach is always detached).
    unsafe {
        let raw = hwnd as *mut std::ffi::c_void;
        let foreground = GetForegroundWindow();
        let mut foreground_pid = 0u32;
        let foreground_thread = if foreground.is_null() {
            0
        } else {
            GetWindowThreadProcessId(foreground, &mut foreground_pid)
        };
        let current_thread = GetCurrentThreadId();
        let attached = foreground_thread != 0
            && foreground_thread != current_thread
            && AttachThreadInput(current_thread, foreground_thread, 1) != 0;
        let activated = SetForegroundWindow(raw) != 0;
        if attached {
            AttachThreadInput(current_thread, foreground_thread, 0);
        }
        log::info!(
            "wm show activation retry hwnd=0x{hwnd:X} attached={attached} activated={activated}"
        );
    }
}

pub struct WebDavBackendForm {
    pub name: String,
    pub root_url: String,
    pub path: String,
    pub username: String,
    pub password: String,
}

#[cfg(target_os = "windows")]
static BLOCK_SYSTEM_WINDOW_BEHAVIORS: AtomicBool = AtomicBool::new(false);
#[cfg(target_os = "windows")]
static ORIGINAL_WNDPROC: AtomicIsize = AtomicIsize::new(0);
#[cfg(target_os = "windows")]
static IN_MOVE_OPERATION: AtomicBool = AtomicBool::new(false);

/// Convert a desired quick-window client size to the HWND's outer size,
/// plus the client-area position offset inside the native window.
///
/// `SetWindowPos` sizes the complete native window, while GPUI lays out inside
/// the client area. GPUI's `WM_NCCALCSIZE` handler applies asymmetric insets
/// (left/right/bottom = frame_thickness, top = 0–1 px) even for borderless
/// popups, shifting the client origin.  The returned offsets let the caller
/// compensate the window position so the rendered content lands at the
/// intended screen coordinates.
#[cfg(target_os = "windows")]
fn quick_outer_size_for_client(
    hwnd: *mut std::ffi::c_void,
    client_width: i32,
    client_height: i32,
) -> (i32, i32, i32, i32) {
    // ^ (outer_width, outer_height, client_left_offset, client_top_offset)
    use windows_sys::Win32::Foundation::{GetLastError, POINT, RECT};
    use windows_sys::Win32::Graphics::Gdi::ClientToScreen;
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetClientRect, GetWindowRect};

    let mut window_rect = RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    let mut client_rect = RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    // SAFETY: `hwnd` is the quick window owned by this process and both APIs
    // only write to the provided stack-allocated RECT values.
    let measured = unsafe {
        GetWindowRect(hwnd, &mut window_rect) != 0 && GetClientRect(hwnd, &mut client_rect) != 0
    };
    if !measured {
        log::warn!(
            "quick window frame measurement failed: win32 error {}",
            unsafe { GetLastError() }
        );
        return (client_width, client_height, 0, 0);
    }

    let frame_width =
        ((window_rect.right - window_rect.left) - (client_rect.right - client_rect.left)).max(0);
    let frame_height =
        ((window_rect.bottom - window_rect.top) - (client_rect.bottom - client_rect.top)).max(0);

    // Measure where the client origin sits on screen relative to the window
    // origin.  On the first call (window still hidden) the offset is typically
    // (0,0); after `WM_NCCALCSIZE` has run it reflects the actual insets.
    // SAFETY: `hwnd` is our window; `ClientToScreen` writes to stack POINT.
    let mut client_origin = POINT { x: 0, y: 0 };
    let left_offset = unsafe { ClientToScreen(hwnd, &mut client_origin) }
        .checked_sub(1) // 0 means failure
        .map(|_| (client_origin.x - window_rect.left).max(0))
        .unwrap_or(0);
    let top_offset = (client_origin.y - window_rect.top).max(0);

    (
        client_width + frame_width,
        client_height + frame_height,
        left_offset,
        top_offset,
    )
}

/// Move and size the quick window without holding GPUI's application borrow.
///
/// Win32 delivers `WM_DPICHANGED`, `WM_SIZE`, and `WM_MOVE` synchronously from
/// `SetWindowPos`. Calling it from an entity update prevents GPUI's native
/// callbacks from borrowing the app to synchronize `Window::scale_factor()`.
#[cfg(target_os = "windows")]
fn position_quick_window_windows(
    hwnd: isize,
    x: i32,
    y: i32,
    quick_h: f32,
    scale: f32,
    compensate_client_offset: bool,
) {
    use windows_sys::Win32::Foundation::GetLastError;

    let hwnd = hwnd as *mut std::ffi::c_void;
    if hwnd.is_null() {
        return;
    }

    let client_w = (QUICK_WINDOW_WIDTH * scale) as i32;
    let client_h = (quick_h * scale) as i32;
    let (win_w, win_h, left_offset, top_offset) =
        quick_outer_size_for_client(hwnd, client_w, client_h);
    let (left_offset, top_offset) = if compensate_client_offset {
        (left_offset, top_offset)
    } else {
        (0, 0)
    };

    let positioned = clippi_core::platform::quick_window::show_at(
        hwnd as isize,
        x - left_offset,
        y - top_offset,
        win_w,
        win_h,
    );
    if !positioned {
        log::warn!("failed to position quick window: win32 error {}", unsafe {
            GetLastError()
        });
    }
}

/// Window subclass procedure that intercepts system behaviors while preserving
/// manual resize. Only active when `BLOCK_SYSTEM_WINDOW_BEHAVIORS` is true.
///
/// Handles:
/// - `WM_NCLBUTTONDBLCLK` on `HTCAPTION` → suppress double-click maximize
/// - `WM_WINDOWPOSCHANGING` during move → set `SWP_NOSIZE` to prevent Aero Snap
#[cfg(target_os = "windows")]
unsafe extern "system" fn clippi_subclass_proc(
    hwnd: *mut std::ffi::c_void,
    msg: u32,
    w_param: usize,
    l_param: isize,
) -> isize {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        HTCAPTION, SWP_NOSIZE, WINDOWPOS, WM_ENTERSIZEMOVE, WM_EXITSIZEMOVE, WM_NCLBUTTONDBLCLK,
        WM_WINDOWPOSCHANGING,
    };

    let original = ORIGINAL_WNDPROC.load(Ordering::Acquire);

    if BLOCK_SYSTEM_WINDOW_BEHAVIORS.load(Ordering::Acquire) {
        match msg {
            // Suppress double-click maximize on the title bar
            WM_NCLBUTTONDBLCLK if w_param == HTCAPTION as usize => {
                return 0;
            }
            // Track whether we're in a move operation (started from title bar drag)
            WM_ENTERSIZEMOVE => {
                IN_MOVE_OPERATION.store(w_param == HTCAPTION as usize, Ordering::Release);
            }
            WM_EXITSIZEMOVE => {
                IN_MOVE_OPERATION.store(false, Ordering::Release);
            }
            // Prevent Aero Snap during move operations — during a pure move
            // (title bar drag), any size change indicates snap, which we block.
            WM_WINDOWPOSCHANGING if IN_MOVE_OPERATION.load(Ordering::Acquire) => {
                let wp = &mut *(l_param as *mut WINDOWPOS);
                wp.flags |= SWP_NOSIZE;
            }
            _ => {}
        }
    }

    // Forward to original window procedure
    let orig_fn: unsafe extern "system" fn(*mut std::ffi::c_void, u32, usize, isize) -> isize =
        std::mem::transmute(original);
    orig_fn(hwnd, msg, w_param, l_param)
}

/// Events emitted by WindowManager for consumption by RootView.
pub enum WindowManagerEvent {
    SystemAccentChanged,
    /// Clipboard data changed; RootView should refresh its list.
    ClipboardChanged,
    /// Transfer activity changed without changing list contents.
    TransferStateChanged,
    /// Pin state changed (unpinned on hotkey show, or toggled by titlebar).
    PinnedChanged(bool),
    /// Tray menu "Settings" clicked — switch to settings view.
    OpenSettings,
    /// Hotkey recording completed (success or error) — RootView should
    /// notify SettingsPanel to re-render with updated hotkey / recording state.
    HotkeyRecordingComplete,
    /// Sync backend status or settings changed.
    SyncChanged,
    /// A background source-file existence probe completed; repaint cards
    /// without replacing the list or resetting selection.
    FileStatusChanged,
    /// A background favicon fetch published a new cache file; repaint cards
    /// that show link icons, without touching the list contents.
    FaviconReady,
    /// A background file-icon job finished writing its PNG; refresh cached
    /// card icon paths and repaint without replacing the list.
    IconCacheReady,
    /// Paste shortcut recording completed for an app.
    PasteShortcutRecorded {
        app_name: String,
        shortcut: String,
    },
    /// Window was hidden — RootView should dismiss all floating panels.
    WindowHidden,
    /// The panel is about to hide: fade its content out. The real hide follows
    /// when the fade has run its course.
    WindowHiding,
    /// The panel was shown (or a pending hide was cancelled): fade it back in.
    /// `fresh` is true for a real show (start from transparent) and false when
    /// an in-flight hide was cancelled (fade from the current opacity).
    WindowShown {
        fresh: bool,
    },
    /// Memory release requested — subscribers must synchronously drop their
    /// live objects (list items, image caches) before the allocator pressure
    /// relief runs in the next app update.
    ReleaseUiResources,
    /// Main window DPI changed — RootView should force a re-render.
    #[cfg(target_os = "windows")]
    DpiChanged,
    /// Open settings and switch to the version tab.
    OpenVersionSettings,
    /// An update is available — RootView should show a notification toast.
    UpdateAvailable,
    /// Update progress changed — RootView should refresh toast / settings page.
    UpdateProgress(update::UpdatePhase),
    BitmapPasteFinished,
    /// A background data maintenance task completed or failed.
    DataMaintenanceToast(String),
    DataOperationChanged,
    /// Reset RootView to clipboard history page (when always_reset_to_clipboard is on).
    ResetToClipboard,
    ResetSourceFilter,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum UpdateCheckMode {
    Manual,
    Scheduled,
}

/// Non-persistent runtime status for the Win+V takeover feature (Windows only).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)]
pub enum WinVTakeoverStatus {
    Disabled,
    RegistryUpdateRequired,
    HotkeyUnavailable,
    Active,
    RegistryError,
}

/// Master switch for macOS hidden-surface compaction (doc §8.3 rollback).
/// When enabled, hidden windows are resized to 1×1 so GPUI's MetalRenderer
/// drops its large drawable-sized intermediate textures; when disabled, the
/// previous `orderOut + release_memory` behavior is kept unchanged.
#[cfg(target_os = "macos")]
const MACOS_SURFACE_COMPACTION_ENABLED: bool = true;

/// Saved state needed to restore a macOS window after hidden-surface
/// compaction (doc §3.1). Pure data — no Objective-C objects.
#[cfg(target_os = "macos")]
#[derive(Clone, Copy)]
struct MacosCompactedWindowState {
    /// Logical content size captured before compaction, in points.
    content_size: (f64, f64),
    /// Original content minimum size, restored before un-compacting.
    content_min_size: (f64, f64),
    /// Geometry confirmed before compaction, for shutdown persistence (doc §4.4).
    saved_geometry: (i32, i32, f32, f32),
    /// Generation of the latest compact/restore operation for this window.
    /// Async tasks compare it with `WindowManager::surface_generation` so a
    /// stale operation cannot mutate a newer window state (doc §4.1).
    generation: u64,
}

/// Unified window manager entity.
///
/// Owns the window lifecycle and all cross-service polling. Created once
/// in `main.rs` and stored as an `Entity<WindowManager>`. RootView
/// subscribes to clipboard and pin events.
pub struct WindowManager {
    // --- Window state ---
    position_mode: PositionMode,
    /// When true, the next `calculate_position()` forces "remember" mode.
    /// Set by tray actions so the window opens at the last-saved position
    /// instead of following the cursor (which is near the tray at the screen edge).
    tray_triggered: bool,
    pinned: bool,
    auto_hide: bool,
    visible: bool,
    suppress_until: Option<Instant>,
    /// A hide waiting for the panel's fade-out to finish. Until it clears, the
    /// window stays visible (so the visibility guard and hotkey toggle see a
    /// consistent state) and further hide requests are ignored.
    closing_started: Option<Instant>,
    /// Keeps the deferred-hide task alive (dropping a `Task` cancels it).
    _close_task: Option<Task<()>>,
    native_dialogs: Rc<NativeDialogState>,

    // --- Platform resources ---
    hotkey: Option<Box<dyn HotkeyListener>>,
    /// Runtime status for Win+V takeover (Windows only).
    win_v_takeover_status: WinVTakeoverStatus,
    /// Timestamp of last periodic registry re-check for Win+V takeover.
    #[cfg(target_os = "windows")]
    last_win_v_recheck: Option<Instant>,
    #[cfg(any(target_os = "windows", target_os = "macos"))]
    sidebar_attachment: Option<std::rc::Rc<clippi_core::platform::tag_window::Attachment>>,
    #[cfg(any(target_os = "windows", target_os = "macos"))]
    sidebar_allowed: bool,
    focus_watcher: Option<FocusWatcher>,
    foreground_app_name: ForegroundAppName,

    // --- Geometry cache (physical pixels on Windows, logical on macOS) ---
    saved_x: i32,
    saved_y: i32,
    saved_w: f32,
    saved_h: f32,

    // --- Debounced geometry persistence ---
    /// True while the in-memory geometry differs from what is on disk.
    geometry_dirty: bool,
    /// When the geometry last changed; flush happens 500 ms after this.
    geometry_last_change: Option<Instant>,
    /// Failed-write retry count (drives 1/2/4/8/16/30 s backoff).
    geometry_retry_count: u32,
    /// Earliest allowed retry after a failed write.
    geometry_next_retry: Option<Instant>,

    // --- Hotkey blacklist ---
    blacklist: Vec<String>,

    /// When Some(app_name), the current recording is for a paste shortcut (not global hotkey).
    pub recording_paste_shortcut_app: Option<String>,
    /// When Some(id), recording a per-item custom hotkey for this item.
    recording_item_hotkey_id: Option<i64>,
    /// Paste format selected during per-item hotkey recording.
    recording_item_hotkey_format: Option<String>,
    /// When Some(slot), recording a latest-N hotkey for this slot (0-9).
    recording_latest_slot: Option<usize>,

    // --- Dependencies ---
    state: Entity<AppState>,
    clipboard_service: GpuiClipboardService,
    sync_service: GpuiSyncService,
    transfer_service: GpuiTransferService,

    // --- Raw window handle (HWND on Windows) ---
    #[allow(dead_code)]
    hwnd: isize,
    #[cfg(target_os = "windows")]
    last_system_dpi: u32,
    #[cfg(target_os = "macos")]
    ns_window: isize,
    /// GPUI handle for the main window — needed to resize through the GPUI
    /// path so the MetalRenderer rebuilds its drawable-sized resources.
    #[cfg(target_os = "macos")]
    main_window: Option<AnyWindowHandle>,
    /// Non-None while the main window is hidden and compacted to 1×1.
    #[cfg(target_os = "macos")]
    main_compacted_state: Option<MacosCompactedWindowState>,
    /// Non-None while the Quick Paste window is hidden and compacted to 1×1.
    #[cfg(target_os = "macos")]
    quick_compacted_state: Option<MacosCompactedWindowState>,
    /// Bumped on every compact/restore so stale async surface tasks abort.
    #[cfg(target_os = "macos")]
    surface_generation: u64,
    /// Set once when a restore poll times out; disables further compaction so
    /// a broken restore path can never lock the user out of the window.
    #[cfg(target_os = "macos")]
    macos_compaction_disabled: bool,
    /// Keeps the pending compaction confirmation tasks alive (dropping a
    /// `Task` cancels it).
    #[cfg(target_os = "macos")]
    _main_compact_task: Option<Task<()>>,
    #[cfg(target_os = "macos")]
    _quick_compact_task: Option<Task<()>>,
    #[cfg(target_os = "macos")]
    _main_restore_task: Option<Task<()>>,
    #[cfg(target_os = "macos")]
    _quick_restore_task: Option<Task<()>>,
    quick_window: Option<AnyWindowHandle>,
    quick_view: Option<Entity<QuickPasteView>>,
    quick_visible: bool,
    /// Tracks the current mouse-button state so click-outside handling reacts
    /// once per press instead of repeatedly while a button is held.
    quick_mouse_down: bool,
    /// Prevents click-outside and hotkey toggle hides for a short period after
    /// the quick window is shown. This debounces double hotkey events arriving
    /// in the same poll tick and gives the async positioning task time to
    /// complete before the window can be dismissed.
    quick_suppress_until: Option<Instant>,
    _quick_subscription: Option<Subscription>,
    #[cfg(target_os = "windows")]
    quick_hwnd: isize,
    #[cfg(target_os = "macos")]
    quick_ns_window: isize,
    // --- Standalone preview window ---
    preview_window: Option<AnyWindowHandle>,
    preview_window_id: Option<WindowId>,
    preview_view: Option<Entity<PreviewWindowView>>,
    /// When the preview closes, hand focus back to the main panel only for a
    /// user-initiated close. Hiding the main panel must not steal focus from
    /// whatever app the user switched to.
    preview_close_focus_main: bool,
    /// Async window creation in flight; prevents duplicate opens while the
    /// `open_window` task has not resolved yet.
    preview_opening: bool,
    _preview_subscription: Option<Subscription>,
    _preview_closed_subscription: Option<Subscription>,
    // --- Hover preview flyout (owned, non-activating popup) ---
    preview_flyout_window: Option<AnyWindowHandle>,
    preview_flyout_opening: bool,
    preview_flyout_view: Option<Entity<PreviewFlyoutView>>,
    preview_flyout_attachment: Option<Rc<clippi_core::platform::preview_flyout::Attachment>>,
    preview_flyout_expanded: bool,
    /// The flyout's native handle; owner of the connector overlay window.
    preview_flyout_native: Option<isize>,
    /// Generation token for the flyout rect animation: hide and direct
    /// placements bump it so the previous frame-stepped callback stops instead
    /// of fighting the new one. Retargets keep the running loop and only
    /// rewrite the shared goal.
    preview_flyout_anim_gen: Rc<Cell<u64>>,
    /// Flyout spring velocity, shared across retargets so the motion never
    /// restarts while the pointer moves between (or within) cards.
    preview_flyout_spring_velocity: Rc<Cell<[f32; 4]>>,
    /// Shared goal rect for the running spring loop.
    preview_flyout_anim_target: Rc<Cell<[f32; 4]>>,
    /// Logical (unrounded) card rect; the spring integrates this instead of
    /// the pixel-snapped native rect.
    preview_flyout_logical_rect: Rc<Cell<Option<[f32; 4]>>>,
    /// Whether a spring loop is currently scheduled.
    preview_flyout_anim_running: Rc<Cell<bool>>,
    /// In-flight first placement of the flyout window (native window move).
    /// Kept alive while it runs; dropping cancels a placement that has not
    /// started yet. See [`Self::place_preview_flyout_deferred`].
    preview_flyout_place_task: Option<Task<()>>,
    _preview_flyout_closed_subscription: Option<Subscription>,
    // --- Card → flyout connector overlay (click-through) ---
    preview_connector_window: Option<AnyWindowHandle>,
    preview_connector_opening: bool,
    preview_connector_gen: Rc<Cell<u64>>,
    preview_connector_view: Option<Entity<PreviewConnectorView>>,
    preview_connector_overlay: Option<Rc<clippi_core::platform::preview_overlay::Overlay>>,
    /// In-flight connector overlay placement (native window move).
    preview_connector_place_task: Option<Task<()>>,
    /// Band the connector overlay currently covers; `None` while hidden.
    /// Retargets skip the native move unless this changes.
    preview_connector_region: Option<crate::ui::preview::connector::ScreenRect>,
    // --- Monitor topology cache (issue-75 P2, Windows only) ---
    /// Last seen monitor snapshot; compared every 200 ms poll to detect
    /// topology / work-area changes (04-spec C1). Seeded on the first poll
    /// without reacting.
    #[cfg(target_os = "windows")]
    last_monitor_snapshot: Option<monitor::MonitorSnapshot>,
    /// Bumped on every detected topology change. Async migration tasks
    /// capture it and abort when a newer change superseded them, so rapid
    /// re-plug sequences never apply stale positions (04-spec C5).
    #[cfg(target_os = "windows")]
    topology_generation: u64,
    /// Keeps the in-flight async monitor-migration positioning tasks alive
    /// (dropping a `Task` cancels it). One slot per window — main and quick
    /// are never visible simultaneously.
    #[cfg(target_os = "windows")]
    _main_monitor_migration_task: Option<Task<()>>,
    #[cfg(target_os = "windows")]
    _quick_monitor_migration_task: Option<Task<()>>,
    // --- Visibility guard log-dedup bookkeeping (issue-75 v2 G5) ---
    /// True while the main window is inside a continuous "state bit hidden
    /// but HWND visible" episode, so `log::warn!` fires once per episode
    /// instead of every 200 ms tick. NOT visibility truth — the only
    /// visibility truth remains `visible` / `quick_visible`; this field
    /// only throttles logging (G5) and never participates in a decision.
    #[cfg(target_os = "windows")]
    main_guard_episode_logged: bool,
    /// Same log-dedup bookkeeping for the quick window (issue-75 v2 G5).
    #[cfg(target_os = "windows")]
    quick_guard_episode_logged: bool,
    /// Log-dedup for the *inverse* desync episode (state bit says visible while
    /// the HWND is hidden). Logging only — it never decides anything.
    #[cfg(target_os = "windows")]
    main_inverse_guard_logged: bool,
    /// Consecutive poll ticks in which the main panel was visible, dismissible
    /// and not foreground.
    ///
    /// A single tick is too eager: activation can be in flight, or another
    /// Clippi window (quick popup, tag sidebar) can hold the focus for a moment.
    /// Auto-hide only fires once the loss persists, which is what "hide when the
    /// user left" means.
    main_focus_lost_ticks: u8,
    /// Whether the panel has been the foreground window at least once since the
    /// current show. Auto-hide is a focus-*loss* behaviour; a panel that never
    /// gained focus (activation refused by the OS) must not be dismissed as if
    /// the user had moved on — that made the panel flash and vanish.
    main_foreground_since_show: bool,
    // --- System tray ---
    tray: Option<TrayManager>,

    // --- Poll task ---
    _poll_task: Option<Task<()>>,
    /// One-shot main-window show task. Native positioning must run outside an
    /// app/entity update so synchronous DPI (Windows) and `windowDidMove:`
    /// (macOS) callbacks can re-borrow GPUI.
    _main_show_task: Option<Task<()>>,
    /// True while the main-window show or macOS surface restore is in flight,
    /// until the window is shown and its post-show reload has finished.
    ///
    /// The hotkey toggle and the inverse visibility guard need to tell "already
    /// on screen" apart from "show in flight": `_main_show_task` cannot do that
    /// because the slot keeps its `Some` after the task has run to completion.
    /// Cleared by the task itself on every exit path and by `hide()` (which
    /// cancels both show and restore tasks).
    main_show_pending: bool,
    /// Fast poll for quick-action hotkeys when quick window is visible (16ms ≈ 60fps).
    _quick_poll_task: Option<Task<()>>,
    /// One-shot native positioning task. On Windows this must run outside an
    /// app/entity update so synchronous DPI callbacks can re-borrow GPUI.
    #[cfg(target_os = "windows")]
    _quick_position_task: Option<Task<()>>,
    /// Fast poll used only while recording a shortcut, so a short key press
    /// cannot fall between two ticks of the 200 ms service loop.
    _recording_poll_task: Option<Task<()>>,

    // --- Update state ---
    /// Pending update info from background check thread (consumed by poll loop).
    pending_update: Arc<Mutex<Option<update::UpdateInfo>>>,
    pending_download_info: Arc<Mutex<Option<update::UpdateInfo>>>,
    /// Pending update phase from background download/install thread.
    pending_update_phase: Arc<Mutex<update::UpdatePhase>>,
    /// Result of the restart installer launch (consumed by poll_update).
    pending_restart_result: Arc<Mutex<Option<Result<(), String>>>>,
    /// True while the background GitHub release check is running.
    update_check_running: Arc<AtomicBool>,
    /// Set by background cleanup when expired rows were removed and AppState should reload.
    pending_cleanup_refresh: Arc<AtomicBool>,
    /// Log-dedup for "cleanup refresh deferred because both windows are hidden".
    cleanup_refresh_deferred_logged: bool,
    /// Custom hotkeys deleted by background cleanup and waiting to be unregistered.
    pending_cleanup_hotkey_unregister: Arc<Mutex<Vec<i64>>>,
    /// If Some, a background maintenance job is running.
    maintenance_job_running: bool,
    data_operation: DataOperationState,
    data_operation_observed: bool,
    /// Pending result from a completed maintenance job.
    pending_maintenance_result: Arc<Mutex<Option<DataMaintenanceResult>>>,
    /// When a maintenance job partially failed, retry no earlier than this
    /// instant (markers are not advanced on failure, so without a backoff
    /// the 200ms poll loop would re-trigger the job immediately).
    maintenance_retry_after: Option<Instant>,

    // ── Config sync ──
    config_sync_service: ConfigSyncService,
    /// Snapshot downloaded from the backend, awaiting user confirmation.
    config_sync_pending_snapshot: Option<clippi_core::core::config_sync::ConfigSnapshot>,
}

impl EventEmitter<WindowManagerEvent> for WindowManager {}

impl WindowManager {
    /// Create the window manager and start all background services.
    pub fn new(state: Entity<AppState>, cx: &mut Context<Self>) -> Self {
        let settings = state.read(cx).settings.clone();

        // --- Hotkey is NOT created here — it's deferred via init_hotkey() ---
        // --- so the user can't trigger show_and_focus before GPUI has ---
        // --- finished initialising its input/IME pipeline. ---

        // --- Initialize focus watcher ---
        let focus_watcher = match start_focus_watcher() {
            Ok(fw) => Some(fw),
            Err(e) => {
                log::error!("Failed to start focus watcher: {e}");
                None
            }
        };

        let foreground_app_name = Arc::new(Mutex::new(String::new()));

        let clipboard_service = GpuiClipboardService::new(
            settings.clipboard_app_blacklist.clone(),
            settings.record_images,
            settings.record_files,
        );
        let sync_service = GpuiSyncService::new(&settings, state.read(cx).sync_dirty.clone());
        let transfer_service = GpuiTransferService::new(&settings);
        let config_sync_service = ConfigSyncService::new();

        // --- Initialize tray ---
        let tray = Some(TrayManager::new());

        let mut wm = Self {
            position_mode: PositionMode::from_str(&settings.window_position_mode),
            tray_triggered: false,
            pinned: false,
            auto_hide: settings.auto_hide,
            visible: !settings.silent_start,
            suppress_until: Some(Instant::now() + Duration::from_millis(SUPPRESS_DURATION_MS)),
            native_dialogs: Rc::default(),
            hotkey: None,
            win_v_takeover_status: WinVTakeoverStatus::Disabled,
            #[cfg(target_os = "windows")]
            last_win_v_recheck: None,
            #[cfg(any(target_os = "windows", target_os = "macos"))]
            sidebar_attachment: None,
            #[cfg(any(target_os = "windows", target_os = "macos"))]
            sidebar_allowed: true,
            focus_watcher,
            foreground_app_name,
            saved_x: settings.saved_window_x,
            saved_y: settings.saved_window_y,
            saved_w: settings.saved_window_width,
            saved_h: settings.saved_window_height,
            geometry_dirty: false,
            geometry_last_change: None,
            geometry_retry_count: 0,
            geometry_next_retry: None,
            blacklist: settings.hotkey_blacklist.clone(),
            recording_paste_shortcut_app: None,
            recording_item_hotkey_id: None,
            recording_item_hotkey_format: None,
            recording_latest_slot: None,
            state,
            clipboard_service,
            sync_service,
            transfer_service,
            tray,
            hwnd: 0,
            #[cfg(target_os = "windows")]
            last_system_dpi: 0,
            #[cfg(target_os = "macos")]
            ns_window: 0,
            #[cfg(target_os = "macos")]
            main_window: None,
            #[cfg(target_os = "macos")]
            main_compacted_state: None,
            #[cfg(target_os = "macos")]
            quick_compacted_state: None,
            #[cfg(target_os = "macos")]
            surface_generation: 0,
            #[cfg(target_os = "macos")]
            macos_compaction_disabled: false,
            #[cfg(target_os = "macos")]
            _main_compact_task: None,
            #[cfg(target_os = "macos")]
            _quick_compact_task: None,
            #[cfg(target_os = "macos")]
            _main_restore_task: None,
            #[cfg(target_os = "macos")]
            _quick_restore_task: None,
            quick_window: None,
            quick_view: None,
            quick_visible: false,
            quick_mouse_down: false,
            quick_suppress_until: None,
            _quick_subscription: None,
            #[cfg(target_os = "windows")]
            quick_hwnd: 0,
            #[cfg(target_os = "macos")]
            quick_ns_window: 0,
            preview_window: None,
            preview_window_id: None,
            preview_view: None,
            preview_close_focus_main: false,
            preview_opening: false,
            _preview_subscription: None,
            _preview_closed_subscription: None,
            preview_flyout_window: None,
            preview_flyout_opening: false,
            preview_flyout_view: None,
            preview_flyout_attachment: None,
            preview_flyout_expanded: false,
            preview_flyout_native: None,
            preview_flyout_anim_gen: Rc::new(Cell::new(0)),
            preview_flyout_spring_velocity: Rc::new(Cell::new([0.; 4])),
            preview_flyout_anim_target: Rc::new(Cell::new([0.; 4])),
            preview_flyout_logical_rect: Rc::new(Cell::new(None)),
            preview_flyout_anim_running: Rc::new(Cell::new(false)),
            preview_flyout_place_task: None,
            _preview_flyout_closed_subscription: None,
            preview_connector_window: None,
            preview_connector_opening: false,
            preview_connector_gen: Rc::new(Cell::new(0)),
            preview_connector_view: None,
            preview_connector_overlay: None,
            preview_connector_place_task: None,
            preview_connector_region: None,
            #[cfg(target_os = "windows")]
            last_monitor_snapshot: None,
            #[cfg(target_os = "windows")]
            topology_generation: 0,
            #[cfg(target_os = "windows")]
            _main_monitor_migration_task: None,
            #[cfg(target_os = "windows")]
            _quick_monitor_migration_task: None,
            #[cfg(target_os = "windows")]
            main_guard_episode_logged: false,
            #[cfg(target_os = "windows")]
            quick_guard_episode_logged: false,
            #[cfg(target_os = "windows")]
            main_inverse_guard_logged: false,
            main_focus_lost_ticks: 0,
            main_foreground_since_show: false,
            _poll_task: None,
            _main_show_task: None,
            main_show_pending: false,
            closing_started: None,
            _close_task: None,
            _quick_poll_task: None,
            #[cfg(target_os = "windows")]
            _quick_position_task: None,
            _recording_poll_task: None,
            pending_update: Arc::new(Mutex::new(None)),
            pending_download_info: Arc::new(Mutex::new(None)),
            pending_update_phase: Arc::new(Mutex::new(update::UpdatePhase::Idle)),
            pending_restart_result: Arc::new(Mutex::new(None)),
            update_check_running: Arc::new(AtomicBool::new(false)),
            pending_cleanup_refresh: Arc::new(AtomicBool::new(false)),
            cleanup_refresh_deferred_logged: false,
            pending_cleanup_hotkey_unregister: Arc::new(Mutex::new(Vec::new())),
            maintenance_job_running: false,
            data_operation: DataOperationState::default(),
            data_operation_observed: false,
            pending_maintenance_result: Arc::new(Mutex::new(None)),
            maintenance_retry_after: None,
            config_sync_service,
            config_sync_pending_snapshot: None,
        };

        // --- Share the batch_pasting flag with AppState so it can suppress ---
        // --- clipboard recording during batch paste operations. ---
        let batch_pasting = wm.clipboard_service.batch_pasting();
        // Share the skip_next flag — used for one-shot internal clipboard
        // --- writes (OCR paste, re-copy) that should be consumed by the ---
        // --- listener without creating a new history entry. ---
        let skip_next = wm.clipboard_service.skip_next();
        wm.state.update(cx, |s, _cx| {
            s.batch_pasting = batch_pasting;
            s.skip_next = skip_next;
        });

        // --- Start the unified poll loop ---
        wm.start_poll_loop(cx);

        wm
    }

    // --- Poll loop ---

    fn start_poll_loop(&mut self, cx: &mut Context<Self>) {
        self._poll_task = Some(cx.spawn(async move |weak_self, cx| loop {
            cx.background_executor()
                .timer(Duration::from_millis(
                    clippi_core::services::poll_loop::POLL_INTERVAL_MS,
                ))
                .await;
            let Some(this) = weak_self.upgrade() else {
                break;
            };
            this.update(cx, |wm, cx| wm.poll(cx));
        }));
    }

    /// Fast poll (16ms ≈ 60fps) for quick-action hotkeys when quick window is visible.
    /// Gives responsive keyboard navigation without the 200ms main poll delay.
    fn start_quick_poll(&mut self, cx: &mut Context<Self>) {
        self._quick_poll_task = Some(cx.spawn(async move |weak_self, cx| loop {
            cx.background_executor()
                .timer(Duration::from_millis(16))
                .await;
            let Some(this) = weak_self.upgrade() else {
                break;
            };
            let visible = this.update(cx, |wm, _cx| wm.quick_visible);
            if !visible {
                break;
            }
            this.update(cx, |wm, cx| {
                wm.poll_hotkey(cx);
                wm.update_quick_type_shortcuts(cx);
                // Runs before the key batch so the Shift/Ctrl state the keys
                // are matched against is the freshest one in this tick.
                wm.poll_quick_click_outside(cx);
                wm.poll_quick_keys(cx);
            });
        }));
    }

    /// Drain the keys the quick popup claimed through the low-level keyboard
    /// hook and apply them to the popup.
    ///
    /// The popup is `WS_EX_NOACTIVATE`: it can never own a focused input
    /// widget, so a desktop-wide hook is the only input path that can see
    /// keystrokes while it is on screen. Every key is applied through the same
    /// handlers the global quick-action hotkeys use.
    fn poll_quick_keys(&mut self, cx: &mut Context<Self>) {
        if !self.quick_visible {
            return;
        }
        for key in keyboard_hook::take_events() {
            self.handle_quick_key(key, cx);
        }
    }
    fn update_quick_type_shortcuts(&self, cx: &Context<Self>) {
        let state = self.state.read(cx);
        let count = if state.settings.alt_shortcuts_enabled {
            super::filter_bar::visible_filter_types(&state.settings.type_filter_config).len()
        } else {
            0
        };
        keyboard_hook::set_type_shortcut_count(count);
    }

    /// Apply one claimed key to the quick popup.
    fn handle_quick_key(&mut self, key: QuickKey, cx: &mut Context<Self>) {
        if !self.quick_visible {
            return;
        }
        let Some(view) = self.quick_view.clone() else {
            return;
        };
        match key {
            QuickKey::Previous => self.handle_quick_action(QuickAction::Previous, cx),
            QuickKey::Next => self.handle_quick_action(QuickAction::Next, cx),
            QuickKey::PreviousPage => self.handle_quick_action(QuickAction::PreviousPage, cx),
            QuickKey::NextPage => self.handle_quick_action(QuickAction::NextPage, cx),
            QuickKey::PreviousAltMode => self.handle_quick_action(QuickAction::PreviousAltMode, cx),
            QuickKey::NextAltMode => self.handle_quick_action(QuickAction::NextAltMode, cx),
            QuickKey::Paste => self.handle_quick_action(QuickAction::Paste, cx),
            QuickKey::PastePlain => self.handle_quick_action(QuickAction::PasteShift, cx),
            QuickKey::PasteAdvanced => self.handle_quick_action(QuickAction::PasteCtrl, cx),
            QuickKey::Pick(slot) => self.handle_quick_action(QuickAction::Pick(slot), cx),
            QuickKey::PickPlain(slot) => {
                let id = view.update(cx, |view, cx| view.select_visible_slot(slot, cx));
                if let Some(id) = id {
                    self.quick_paste_plain(id, cx);
                }
            }
            QuickKey::ToggleTypeFilter(slot) => {
                let state = self.state.read(cx);
                let key = super::filter_bar::type_filter_for_shortcut(
                    &state.settings.type_filter_config,
                    state.settings.alt_shortcuts_enabled,
                    slot,
                );
                if let Some(key) = key {
                    self.state
                        .update(cx, |state, _cx| state.quick_toggle_type_filter(key));
                    view.update(cx, |view, cx| view.reset_scroll(cx));
                }
            }
            QuickKey::Close => {
                // Esc first clears a half-typed query; only an empty search box
                // closes the popup, so a search is never dismissed by accident.
                if view.read(cx).query().is_empty() {
                    self.handle_quick_action(QuickAction::Close, cx);
                } else {
                    view.update(cx, |view, cx| view.clear_query(cx));
                }
            }
            QuickKey::Char(character) => {
                view.update(cx, |view, cx| view.push_query_char(character, cx));
            }
            QuickKey::Backspace => {
                view.update(cx, |view, cx| view.pop_query_char(cx));
            }
            // Tab turns the search box on, or off again: the entry that exists
            // because the click it replaces would dismiss a launcher palette.
            QuickKey::SearchToggle => {
                view.update(cx, |view, cx| view.toggle_search(cx));
            }
        }
    }

    fn start_recording_poll(&mut self, cx: &mut Context<Self>) {
        self._recording_poll_task = Some(cx.spawn(async move |weak_self, cx| loop {
            cx.background_executor()
                .timer(Duration::from_millis(16))
                .await;
            let Some(this) = weak_self.upgrade() else {
                break;
            };
            let recording = this.update(cx, |wm, cx| {
                wm.poll_recording(cx);
                wm.hotkey
                    .as_ref()
                    .is_some_and(|hotkey| hotkey.is_recording())
            });
            if !recording {
                break;
            }
        }));
    }

    fn poll(&mut self, cx: &mut Context<Self>) {
        if crate::ui::design::palette::refresh_system_accent() {
            cx.emit(WindowManagerEvent::SystemAccentChanged);
            if let Some(view) = &self.quick_view {
                view.update(cx, |_, cx| cx.notify());
            }
        }
        let operation_active = self.data_operation.is_active();
        if operation_active != self.data_operation_observed {
            self.data_operation_observed = operation_active;
            cx.emit(WindowManagerEvent::DataOperationChanged);
        }
        // --- 1. Hotkey press -> show window ---
        self.poll_hotkey(cx);

        // 2. Hotkey recording — check for completion
        self.poll_recording(cx);

        // --- 3. Hotkey blacklist — dynamic register/unregister ---
        self.poll_blacklist();

        // --- 3b. Clean up hotkeys for deleted items ---
        self.poll_hotkey_cleanup(cx);

        // --- 4. Clipboard changes -> update state + notify ---
        self.poll_clipboard(cx);

        self.poll_bitmap_paste(cx);

        // --- 4b. External editor mirrors — read saved edits back ---
        if self
            .state
            .update(cx, |state, _cx| state.poll_external_editor_edits())
        {
            cx.emit(WindowManagerEvent::ClipboardChanged);
        }

        // 5. Focus / auto-hide logic (also updates foreground app info in AppState)
        self.poll_focus(cx);

        // --- 6. Tray events ---
        self.poll_tray(cx);

        // 7. Capture window geometry for persistence
        self.capture_window_geometry(cx);
        self.poll_geometry_flush(cx);

        // --- 7b. Monitor topology change detection (Windows, issue-75 C1) ---
        // Periodic snapshot comparison inside the single 200 ms poll loop —
        // no second UI polling loop. Reacts only to actual topology /
        // work-area changes; hidden windows stay hidden (C2).
        #[cfg(target_os = "windows")]
        self.poll_monitor_topology(cx);

        // --- 7c. Visibility guard (Windows, issue-75 v2 G1) ---
        // Every tick, re-hide any window whose HWND was shown by an external
        // path (GPUI display-change handling, system behavior, future paths)
        // while the Clippi state bit says hidden (G1–G6). Runs inside the
        // single 200 ms poll loop — no second UI polling loop. A topology
        // change detected in 7b is covered by the guard in the same tick.
        #[cfg(target_os = "windows")]
        self.poll_visibility_guard(cx);

        // --- 8. Cloud sync ---
        self.poll_sync(cx);

        // --- 9. Auto-update ---
        self.poll_update(cx);

        // --- 10. Periodic cache cleanup ---
        self.poll_cleanup(cx);

        self.poll_cleanup_refresh(cx);

        // --- 10b. Collect maintenance job results ---
        self.poll_maintenance_result(cx);

        // --- 11. Transfer station status check ---
        self.poll_transfer(cx);

        // --- 12. Background file availability probes ---
        if clippi_core::services::file_status::take_status_changed() {
            cx.emit(WindowManagerEvent::FileStatusChanged);
        }

        // --- 13. Periodic Win+V takeover registry re-check (Windows only) ---
        #[cfg(target_os = "windows")]
        self.periodic_win_v_recheck(cx);

        // --- 14. Config sync results ---
        self.poll_config_sync(cx);

        // --- 15. Working-set trim requested by a finished background checkpoint ---
        // Runs here, on the UI thread and after the checkpoint thread is gone,
        // so the process settles at the lowest working set the OS allows.
        if clippi_core::platform::util::take_working_set_trim_request() {
            clippi_core::platform::util::trim_process_working_set();
            log::info!("wm working set trim applied at=+{}ms", crate::startup_ms());
        }
    }

    fn poll_cleanup_refresh(&mut self, cx: &mut Context<Self>) {
        let hotkey_ids = self
            .pending_cleanup_hotkey_unregister
            .lock()
            .map(|mut ids| std::mem::take(&mut *ids))
            .unwrap_or_default();
        if !hotkey_ids.is_empty() {
            if let Some(ref mut hk) = self.hotkey {
                for id in hotkey_ids {
                    hk.unregister_item_hotkey(id);
                }
            }
        }
        if self.pending_cleanup_refresh.swap(false, Ordering::AcqRel) {
            // A show in flight reloads right after it paints, so leaving the
            // refresh for it avoids a duplicate scan in the same tick.
            if (self.visible && !self.main_show_pending) || self.quick_visible {
                self.cleanup_refresh_deferred_logged = false;
                self.state.update(cx, |state, _cx| {
                    state.reload_items();
                    state.reload_tags();
                });
                cx.emit(WindowManagerEvent::ClipboardChanged);
            } else {
                // Both windows are hidden, so the in-memory list is empty by
                // design and the next show reloads it anyway. Reloading here
                // would pay for the (possibly slow) keyword scan with nothing
                // on screen to show for it.
                self.pending_cleanup_refresh.store(true, Ordering::Release);
                if !self.cleanup_refresh_deferred_logged {
                    self.cleanup_refresh_deferred_logged = true;
                    log::info!("wm cleanup refresh deferred: windows hidden");
                }
            }
        }
    }

    /// Collect results from a completed background maintenance job.
    fn poll_maintenance_result(&mut self, cx: &mut Context<Self>) {
        let result = self
            .pending_maintenance_result
            .lock()
            .ok()
            .and_then(|mut slot| slot.take());

        let Some(result) = result else {
            return;
        };

        self.maintenance_job_running = false;

        match result {
            DataMaintenanceResult::Cleanup {
                mut stats,
                cache_marker,
                retention_marker,
                show_toast,
            } => {
                let deleted_file_paths = std::mem::take(&mut stats.deleted_file_paths);
                // Success markers only advance for phases that completed
                // without failure (design §11 stage G / §16 Phase 0 #8).
                let cache_ok = stats.scan_complete && stats.cache_remove_failed == 0;
                let retention_ok = !stats.retention_failed;
                let need_retry = (cache_marker.is_some() && !cache_ok)
                    || (retention_marker.is_some() && !retention_ok);
                self.maintenance_retry_after = if need_retry {
                    Some(Instant::now() + MAINTENANCE_RETRY_BACKOFF)
                } else {
                    None
                };
                self.state.update(cx, |state, _cx| {
                    if stats.sync_dirty {
                        state.sync_dirty.store(true, Ordering::SeqCst);
                    }
                    if !deleted_file_paths.is_empty() {
                        state.clear_deleted_file_transfer_associations(deleted_file_paths);
                    }
                    if cache_ok {
                        if let Some(marker) = cache_marker {
                            state.settings.cleanup_last_date = marker;
                        }
                    }
                    if retention_ok {
                        if let Some(marker) = retention_marker {
                            state.settings.retention_cleanup_last_date = marker;
                        }
                    }
                    state.settings.save();
                });
                if stats.expired_items > 0 || stats.stale_items > 0 {
                    self.pending_cleanup_refresh.store(true, Ordering::Release);
                }
                if !stats.deleted_hotkey_item_ids.is_empty() {
                    if let Ok(mut ids) = self.pending_cleanup_hotkey_unregister.lock() {
                        ids.extend(stats.deleted_hotkey_item_ids.iter().copied());
                    }
                }
                if !stats.is_empty() || need_retry {
                    log::info!(
                        "cleanup: {} orphan images, {} unreferenced icons, {} expired tombstones, {} expired items, {} stale items ({} scanned, {} pending, {} protected, {} unknown, {} invalid metadata, {} removal failures; complete: {})",
                        stats.orphan_images,
                        stats.unreferenced_icons,
                        stats.expired_tombstones,
                        stats.expired_items,
                        stats.stale_items,
                        stats.stale_scanned,
                        stats.stale_pending_confirmation,
                        stats.stale_protected,
                        stats.stale_unknown,
                        stats.invalid_metadata,
                        stats.cache_remove_failed,
                        stats.scan_complete,
                    );
                }
                let message = Self::cleanup_toast_message(stats.is_empty(), need_retry);
                if show_toast {
                    cx.emit(WindowManagerEvent::DataMaintenanceToast(message));
                }
            }
            DataMaintenanceResult::ClearClipboard {
                mut stats,
                cache_marker,
            } => {
                let deleted_file_paths = std::mem::take(&mut stats.deleted_file_paths);
                // Post-clear cache maintenance failure must not advance the
                // cache marker either.
                let cache_ok = stats.scan_complete && stats.cache_remove_failed == 0;
                self.maintenance_retry_after = if !cache_ok {
                    Some(Instant::now() + MAINTENANCE_RETRY_BACKOFF)
                } else {
                    None
                };
                self.state.update(cx, |state, _cx| {
                    if stats.sync_dirty {
                        state.sync_dirty.store(true, Ordering::SeqCst);
                    }
                    if !deleted_file_paths.is_empty() {
                        state.clear_deleted_file_transfer_associations(deleted_file_paths);
                    }
                    if cache_ok {
                        if let Some(marker) = cache_marker {
                            state.settings.cleanup_last_date = marker;
                        }
                    }
                    state.settings.save();
                });
                if stats.deleted_items > 0 {
                    self.pending_cleanup_refresh.store(true, Ordering::Release);
                }
                if !stats.deleted_hotkey_item_ids.is_empty() {
                    if let Ok(mut ids) = self.pending_cleanup_hotkey_unregister.lock() {
                        ids.extend(stats.deleted_hotkey_item_ids.iter().copied());
                    }
                }
                log::info!(
                    "clear clipboard: {} items ({} favorites), {} orphan images, {} unreferenced icons ({} removal failures; complete: {})",
                    stats.deleted_items,
                    stats.deleted_favorites,
                    stats.orphan_images,
                    stats.unreferenced_icons,
                    stats.cache_remove_failed,
                    stats.scan_complete,
                );
                let message = if stats.deleted_items == 0 {
                    I18nKey::ToastClearDataEmpty.text().to_string()
                } else {
                    I18nKey::ToastClearDataDone.fmt(&[&stats.deleted_items.to_string()])
                };
                cx.emit(WindowManagerEvent::DataMaintenanceToast(message));
            }
            DataMaintenanceResult::Failed(e) => {
                log::error!("data maintenance failed: {e}");
                self.maintenance_retry_after = Some(Instant::now() + MAINTENANCE_RETRY_BACKOFF);
                cx.emit(WindowManagerEvent::DataMaintenanceToast(
                    I18nKey::ToastDataMaintenanceFailed.text().to_string(),
                ));
            }
        }
    }

    /// Choose the user-facing toast for a completed cleanup run. A failed
    /// scan or removal phase (`need_retry`) always reports the cleanup as
    /// incomplete — otherwise a silent failure would look like a successful
    /// (or empty) cleanup.
    fn cleanup_toast_message(stats_is_empty: bool, need_retry: bool) -> String {
        if need_retry {
            I18nKey::ToastCleanupFailed.text().to_string()
        } else if stats_is_empty {
            I18nKey::ToastCleanupNone.text().to_string()
        } else {
            I18nKey::ToastCleanupDone.text().to_string()
        }
    }

    /// Request an immediate cleanup from the settings UI.
    pub fn request_cleanup(&mut self, cx: &mut Context<Self>) -> bool {
        if self.is_maintenance_running() {
            return false;
        }

        let settings = self.state.read(cx).settings.clone();
        let interval = settings.cleanup_interval.as_str();
        let today = chrono::Local::now().date_naive();
        let retention_days = settings.retention_days;

        let options = clippi_core::core::cache_cleanup::CleanupOptions {
            clean_orphan_cache: true,
            clean_expired_tombstones: true,
            retention_days: if retention_days > 0 {
                Some(retention_days)
            } else {
                None
            },
            clean_stale_items: settings.cleanup_stale_items,
        };

        let db_path = settings.resolve_db_path();
        let sync_scope = clippi_core::core::cache_cleanup::CleanupSyncScope {
            include_images: settings.sync_include_images,
            favorites_only: settings.sync_favorites_only,
            device_name: clippi_core::services::backends::local_folder::hostname(),
        };
        let pending_result = self.pending_maintenance_result.clone();
        let cache_marker = cleanup_marker_for_interval(interval, today);
        let retention_marker = (retention_days > 0).then(|| today.format("%Y-%m-%d").to_string());
        self.maintenance_job_running = true;

        std::thread::spawn(move || {
            // Maintenance runs against the schema the main window already
            // opened; `open` would re-run the migration chain and the icon
            // prune (a write transaction) just to delete rows.
            let result =
                match clippi_core::core::db::Database::open_for_job(&db_path.to_string_lossy()) {
                    Ok(db) => {
                        let stats = clippi_core::core::cache_cleanup::run_cleanup_with_options(
                            &db,
                            &options,
                            Some(&sync_scope),
                        );
                        DataMaintenanceResult::Cleanup {
                            stats,
                            cache_marker: Some(cache_marker),
                            retention_marker,
                            show_toast: true,
                        }
                    }
                    Err(e) => {
                        log::error!("request_cleanup: failed to open DB: {e}");
                        DataMaintenanceResult::Failed(e.to_string())
                    }
                };
            if let Ok(mut slot) = pending_result.lock() {
                *slot = Some(result);
            }
        });

        true
    }

    /// Request a clear-clipboard operation from the settings UI.
    pub fn request_clear_data(
        &mut self,
        include_favorites: bool,
        include_tagged: bool,
        include_noted: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.is_maintenance_running() {
            return false;
        }

        let settings = self.state.read(cx).settings.clone();
        let db_path = settings.resolve_db_path();
        let device_name = clippi_core::services::backends::local_folder::hostname();
        let pending_result = self.pending_maintenance_result.clone();
        let today = chrono::Local::now().date_naive();
        let cache_marker = cleanup_marker_for_interval(settings.cleanup_interval.as_str(), today);
        self.maintenance_job_running = true;

        std::thread::spawn(move || {
            // Maintenance runs against the schema the main window already
            // opened; `open` would re-run the migration chain and the icon
            // prune (a write transaction) just to delete rows.
            let result =
                match clippi_core::core::db::Database::open_for_job(&db_path.to_string_lossy()) {
                    Ok(db) => {
                        // Clear clipboard history in a transaction.
                        let clear_result = match db.clear_clipboard_history(
                            &device_name,
                            include_favorites,
                            include_tagged,
                            include_noted,
                        ) {
                            Ok(r) => r,
                            Err(e) => {
                                log::error!("request_clear_data: clear failed: {e}");
                                if let Ok(mut slot) = pending_result.lock() {
                                    *slot = Some(DataMaintenanceResult::Failed(format!(
                                        "Clear failed: {e}"
                                    )));
                                }
                                return;
                            }
                        };

                        // Post-clear cache maintenance.
                        let maintenance =
                            clippi_core::core::cache_cleanup::run_cache_maintenance(&db);

                        let stats = clippi_core::core::cache_cleanup::ClearClipboardStats {
                            deleted_items: clear_result.deleted_items,
                            deleted_favorites: clear_result.deleted_favorites,
                            deleted_hotkey_item_ids: clear_result.deleted_hotkey_item_ids,
                            deleted_file_paths: clear_result.deleted_file_paths,
                            orphan_images: maintenance.orphan_images,
                            unreferenced_icons: maintenance.unreferenced_icons,
                            sync_dirty: clear_result.tombstones_written > 0,
                            cache_remove_failed: maintenance.cache_remove_failed,
                            scan_complete: maintenance.scan_complete,
                        };
                        // Only advance the cache marker when maintenance finished
                        // without failure; otherwise retry on a later cycle.
                        let cache_ok =
                            maintenance.scan_complete && maintenance.cache_remove_failed == 0;
                        DataMaintenanceResult::ClearClipboard {
                            stats,
                            cache_marker: cache_ok.then_some(cache_marker),
                        }
                    }
                    Err(e) => {
                        log::error!("request_clear_data: failed to open DB: {e}");
                        DataMaintenanceResult::Failed(e.to_string())
                    }
                };
            if let Ok(mut slot) = pending_result.lock() {
                *slot = Some(result);
            }
        });

        true
    }

    /// Whether maintenance or an exclusive local storage operation is running.
    pub fn is_maintenance_running(&self) -> bool {
        self.maintenance_job_running || self.data_operation.is_active()
    }

    pub fn is_data_operation_running(&self) -> bool {
        self.data_operation.is_active()
    }

    pub fn try_start_data_operation(&self) -> Option<DataOperationGuard> {
        self.data_operation
            .try_acquire(self.maintenance_job_running)
    }

    // ── Config sync ──

    /// Collect completed config-sync results from the background thread.
    fn poll_config_sync(&mut self, cx: &mut Context<Self>) {
        let Some(result) = self.config_sync_service.take_result() else {
            return;
        };

        match result {
            ConfigSyncResult::Uploaded => {
                self.state.update(cx, |state, cx| {
                    state.show_toast(I18nKey::ConfigSyncToastUploaded.text());
                    cx.notify();
                });
                cx.emit(WindowManagerEvent::SyncChanged);
            }
            ConfigSyncResult::Downloaded(snapshot) => {
                self.config_sync_pending_snapshot = Some(*snapshot);
                cx.emit(WindowManagerEvent::SyncChanged);
            }
            ConfigSyncResult::Error(e) => {
                use clippi_core::core::config_sync::ConfigSyncError;
                log::warn!("Config sync error: {e}");
                let msg = match &e {
                    ConfigSyncError::RemoteNotFound => {
                        I18nKey::ConfigSyncToastNotFound.text().to_string()
                    }
                    ConfigSyncError::Transport(detail) => {
                        I18nKey::ConfigSyncToastTransport.fmt(&[detail])
                    }
                    ConfigSyncError::TooLarge => {
                        I18nKey::ConfigSyncToastTooLarge.text().to_string()
                    }
                    ConfigSyncError::InvalidSnapshot(detail)
                    | ConfigSyncError::InvalidTimestamp(detail)
                    | ConfigSyncError::InvalidFieldValue(detail) => {
                        I18nKey::ConfigSyncToastInvalidSnapshot.fmt(&[detail])
                    }
                    ConfigSyncError::UnsupportedVersion(v) => {
                        I18nKey::ConfigSyncToastUnsupportedVersion.fmt(&[&v.to_string()])
                    }
                    other => format!("{other}"),
                };
                self.state.update(cx, |state, cx| {
                    state.show_warning_toast(msg);
                    cx.notify();
                });
                cx.emit(WindowManagerEvent::SyncChanged);
            }
        }
    }

    /// Whether a config-sync operation is currently in flight.
    pub fn is_config_sync_busy(&self) -> bool {
        self.config_sync_service.is_busy()
    }

    /// Get the downloaded snapshot (if any) awaiting user confirmation.
    pub fn config_sync_pending_snapshot(
        &self,
    ) -> Option<&clippi_core::core::config_sync::ConfigSnapshot> {
        self.config_sync_pending_snapshot.as_ref()
    }

    /// Clear the pending snapshot (user dismissed the confirmation dialog).
    pub fn clear_config_sync_pending_snapshot(&mut self) {
        self.config_sync_pending_snapshot = None;
    }

    /// Start uploading local config to the given backend.
    pub fn start_config_upload(
        &mut self,
        backend: Arc<dyn clippi_core::services::backends::ConfigSnapshotBackend>,
        cx: &mut Context<Self>,
    ) -> bool {
        let settings = self.state.read(cx).settings.clone();
        self.config_sync_service.start_upload(settings, backend)
    }

    /// Start downloading config from the given backend.
    pub fn start_config_download(
        &mut self,
        backend: Arc<dyn clippi_core::services::backends::ConfigSnapshotBackend>,
    ) -> bool {
        self.config_sync_pending_snapshot = None;
        self.config_sync_service.start_download(backend)
    }

    /// Apply the downloaded snapshot: backup, merge, save, restart.
    pub fn apply_config_snapshot(&mut self, cx: &mut Context<Self>) {
        if self.data_operation.is_active() {
            self.state.update(cx, |state, cx| {
                state.show_warning_toast(I18nKey::LocalBackupBusy.text());
                cx.notify();
            });
            return;
        }
        let snapshot = match self.config_sync_pending_snapshot.take() {
            Some(s) => s,
            None => {
                self.state.update(cx, |state, cx| {
                    state.show_warning_toast(I18nKey::ConfigSyncToastInvalidSnapshot.text());
                    cx.notify();
                });
                return;
            }
        };

        // Merge whitelist fields onto current settings.
        let current = self.state.read(cx).settings.clone();
        let merged = snapshot.settings.apply_to(&current);

        // Backup current config. Backup success is a precondition for
        // continuing — without it there is no way to recover the previous
        // settings if the merge or save fails.
        let config_path = clippi_core::core::paths::config_path();
        let now = chrono::Utc::now().format("%Y%m%dT%H%M%SZ");
        let backup_path =
            config_path.with_file_name(format!("clippi.toml.before-cloud-apply.{now}.bak"));
        if let Err(e) = std::fs::copy(&config_path, &backup_path) {
            log::error!(
                "Failed to create config backup {}: {e}; aborting apply",
                backup_path.display()
            );
            self.state.update(cx, |state, cx| {
                state.show_warning_toast(I18nKey::ConfigSyncToastSaveFailed.text());
                cx.notify();
            });
            return;
        }
        log::info!("Config backup saved to {}", backup_path.display());

        // Save merged config to disk first, then commit it to memory so a
        // later `settings.save()` (debounced geometry flush, shutdown, any
        // setting change) cannot overwrite the freshly applied cloud config
        // with the stale in-memory copy.
        if let Err(e) = merged.save_atomic_to(&config_path) {
            log::error!("Failed to save merged config: {e}");
            self.state.update(cx, |state, cx| {
                state.show_warning_toast(I18nKey::ConfigSyncToastSaveFailed.text());
                cx.notify();
            });
            return;
        }
        self.state.update(cx, |state, _cx| {
            state.settings = merged.clone();
        });

        // Restart: only shut down when the new process actually started.
        // On spawn failure the merged config stays on disk and in memory
        // (recoverable from the backup), and the current process keeps
        // running — the next manual restart picks up the new config.
        match clippi_core::core::settings::spawn_new_process() {
            Ok(()) => {
                log::info!("Restarting after cloud config apply");
                // Graceful shutdown: WAL checkpoint + geometry save run
                // with the merged settings already committed to AppState.
                self.prepare_shutdown(cx);
                cx.quit();
            }
            Err(e) => {
                log::error!("Restart after config apply failed: {e}");
                self.state.update(cx, |state, cx| {
                    state.show_warning_toast(I18nKey::ConfigSyncToastRestartFailed.text());
                    cx.notify();
                });
            }
        }
    }

    fn poll_transfer(&mut self, cx: &mut Context<Self>) {
        let window_visible = self.visible;
        let service = &mut self.transfer_service;
        let outcome = self
            .state
            .update(cx, |state, _cx| service.poll(state, window_visible));
        if outcome.data_changed {
            // Use TransferStateChanged to avoid scroll reset — the list items
            // are synced in-place via sync_items_from_state, matching tag ops.
            cx.emit(WindowManagerEvent::TransferStateChanged);
        } else if outcome.state_changed {
            cx.emit(WindowManagerEvent::TransferStateChanged);
        }
    }

    fn poll_hotkey(&mut self, cx: &mut Context<Self>) {
        // A run of buffered `Main` presses means the user pressed the hotkey
        // again because the panel had not answered yet. Toggling once per press
        // would leave the panel in the opposite state from the one asked for,
        // and a toggle-hide cancels a show task that has not painted yet (the
        // `visible` bit is set before `ShowWindow` runs). Drain the queue first
        // and apply the whole burst as a single intent.
        let mut main_presses = 0usize;
        loop {
            let event = self.hotkey.as_mut().and_then(|hk| hk.poll_event());
            let Some(event) = event else {
                break;
            };
            if matches!(event, HotkeyEvent::Main) {
                // Collapse a consecutive run of the same key into one intent,
                // but keep it in order relative to other hotkeys: a different
                // event flushes the run first.
                main_presses = main_presses.saturating_add(1);
                continue;
            }
            if main_presses > 0 {
                self.flush_main_presses(main_presses, cx);
                main_presses = 0;
            }
            match event {
                // Consumed above so a run of presses collapses to one intent.
                HotkeyEvent::Main => {}
                HotkeyEvent::Quick => {
                    if self.quick_visible {
                        // Debounce: ignore toggle-hide if the window was just
                        // shown — a second hotkey event arriving in the same
                        // poll tick must not immediately dismiss the popup.
                        if self
                            .quick_suppress_until
                            .is_some_and(|until| Instant::now() <= until)
                        {
                            continue;
                        }
                        self.dismiss_quick_window(cx);
                    } else {
                        self.show_quick_window(cx);
                    }
                }
                HotkeyEvent::QuickAction(action) => self.handle_quick_action(action, cx),
                HotkeyEvent::PastePlain => self.paste_plain_from_clipboard(cx),
                HotkeyEvent::CustomItem(item_id) => {
                    // Dismiss quick window if visible.
                    if self.quick_visible {
                        self.dismiss_quick_window(cx);
                    }
                    let state = self.state.clone();
                    let format = state.read(cx).get_item_hotkey_format(item_id);
                    state.update(cx, move |s, _cx| {
                        Self::paste_item_with_format(s, item_id, format);
                    });
                }
                HotkeyEvent::LatestItem(slot) => {
                    if self.quick_visible {
                        self.dismiss_quick_window(cx);
                    }
                    let state = self.state.clone();
                    let item_id = {
                        let s = state.read(cx);
                        s.latest_hotkey_item_id(slot)
                    };
                    let format = state
                        .read(cx)
                        .settings
                        .latest_hotkeys
                        .get(slot)
                        .and_then(|e| {
                            if e.paste_format.is_empty() {
                                None
                            } else {
                                serde_json::from_str(&e.paste_format).ok()
                            }
                        })
                        .unwrap_or(clippi_core::core::types::HotkeyPasteFormat::Default);
                    if let Some(id) = item_id {
                        state.update(cx, move |s, _cx| {
                            Self::paste_item_with_format(s, id, format);
                        });
                    }
                }
            }
        }

        if main_presses > 0 {
            self.flush_main_presses(main_presses, cx);
        }
    }

    /// Apply a run of `Main` presses as a single toggle.
    fn flush_main_presses(&mut self, n: usize, cx: &mut Context<Self>) {
        if n > 1 {
            log::info!(
                "wm hotkey drained n={n} visible={} suppress_left_ms={} show_pending={}",
                self.visible,
                self.suppress_remaining_ms(),
                self.main_show_pending
            );
        }
        self.apply_main_toggle(cx);
    }

    /// Apply the summed `Main` intent of one poll tick.
    fn apply_main_toggle(&mut self, cx: &mut Context<Self>) {
        // 淡出途中又按了呼出键：视为反悔，取消隐藏并把面板淡回来。
        if self.closing_started.is_some() {
            self.show_and_focus(cx);
            return;
        }
        if self.visible {
            // A show that has not reached the screen yet must never be toggled
            // off: `hide()` cancels `_main_show_task`, so the panel would never
            // paint even though the hotkey was pressed.
            if self.main_show_pending {
                log::info!("wm hotkey ignored: show in flight");
                return;
            }
            // Ignore duplicate events from the gesture that opened the window,
            // just like the quick-window toggle. Logged so a report where a
            // press appears to do nothing can be told apart from a press that
            // never arrived.
            if self.is_suppressed() {
                log::info!(
                    "wm hotkey ignored: suppressed suppress_left_ms={}",
                    self.suppress_remaining_ms()
                );
                return;
            }
            self.hide_with_reason("hotkey", cx);
        } else {
            self.show_and_focus(cx);
        }
    }

    /// Milliseconds left in the post-show suppression window (0 when unarmed).
    fn suppress_remaining_ms(&self) -> u128 {
        self.suppress_until
            .map(|until| until.saturating_duration_since(Instant::now()).as_millis())
            .unwrap_or(0)
    }

    /// 「快捷粘贴纯文本」触发（spec §3）：读取当前系统剪贴板 → §4 映射 →
    /// 无操作则静默结束；否则纯文本写回（防自记录）→ 模拟粘贴。
    /// 全程不弹出/隐藏/移动任何 Clippi 窗口、不抢占焦点（spec §3.2）。
    fn paste_plain_from_clipboard(&mut self, cx: &mut Context<Self>) {
        use clippi_core::core::paste_plain::{
            map_to_plain_paste, ClipboardContentClass, PastePlainDecision,
        };
        use clippi_core::platform::clipboard::{
            classify_clipboard_for_plain_paste, with_clipboard_context,
        };

        // §3.1 黑名单语义：前台应用命中「快捷键黑名单」（与主/快速热键一致，
        // 该应用内不触发 Clippi）或 Clippi 自身前台时静默不执行。注意这里
        // 用的是 hotkey_blacklist；剪贴板应用黑名单（clipboard_app_blacklist）
        // 只控制内容是否记录，不参与本功能的执行闸门。poll_blacklist 的正常
        // 注销是兜底，这里是竞态窗口内的显式闸门。
        if self.is_paste_plain_trigger_blocked() {
            log::debug!("paste-plain hotkey: trigger blocked (blacklist / self foreground)");
            return;
        }

        // §3.3.1 只读判定：不触发图片落盘/缩略图/OCR/QR 等附带副作用（§3.4）。
        let class = with_clipboard_context(classify_clipboard_for_plain_paste)
            .unwrap_or(ClipboardContentClass::Empty);

        // §3.3.2 映射；「无操作」→ 静默结束，不写剪贴板、不模拟粘贴（§4.3/§4.4）。
        let PastePlainDecision::Paste(text) = map_to_plain_paste(class) else {
            log::debug!("paste-plain hotkey: clipboard not mappable, no-op");
            return;
        };

        // §3.3.3 纯文本写回，复用既有防自记录一次性标志（AC-6）。
        let batch_pasting = self.clipboard_service.batch_pasting();
        let skip_next = self.clipboard_service.skip_next();
        let wrote = clippi_core::state::app::AppState::with_internal_clipboard_write(
            &batch_pasting,
            &skip_next,
            || clippi_core::services::clipboard_ops::write_text_to_clipboard(&text),
        );
        if !wrote {
            log::warn!("paste-plain hotkey: failed to write plain text back to clipboard");
            return;
        }

        // 短验证，与既有粘贴路径一致；失败不回滚（§6.4 明确接受写回保留）。
        clippi_core::services::clipboard_ops::verify_clipboard_content(&text, 200);

        // §3.3.4 复用模拟粘贴（含前台窗口焦点恢复）。粘贴失败时剪贴板保留已
        // 写回的纯文本（§6.4），记日志、不弹窗。
        //
        // 必须用 `paste_after_delay`（后台线程）而非 `paste_sync`：本流程在
        // Clippi 隐藏时由全局热键触发，前台是目标应用。`paste_sync` 会同步阻塞
        // GPUI 主线程，期间 SetForegroundWindow 的前台切换无法被消息泵处理，
        // 焦点校验超时后 Ctrl+V 落到非目标上下文，导致"剪贴板已写入但未粘贴"。
        // 与全局热键粘贴（paste_item_plain / paste_as_rgb 等）保持一致的异步路径。
        clippi_core::platform::paste::restore_paste_target();
        let shortcuts = std::sync::Arc::new(self.state.read(cx).settings.paste_shortcuts.clone());
        clippi_core::platform::paste::paste_after_delay(shortcuts);
    }

    /// §3.1 黑名单闸门：与 poll_blacklist 的判定一致（前台应用命中快捷键
    /// 黑名单，或 Clippi 自身窗口在前台）。
    fn is_paste_plain_trigger_blocked(&self) -> bool {
        let fg_name = self
            .foreground_app_name
            .lock()
            .ok()
            .map(|fg| fg.clone())
            .unwrap_or_default();
        self.is_self_foreground() || (!fg_name.is_empty() && self.blacklist.contains(&fg_name))
    }

    /// Poll for hotkey recording completion.
    /// When the user is recording a new hotkey (initiated from the settings UI),
    /// check if they've pressed a key combo. On success, update the hotkey and
    /// persist to settings. On failure, store the error for toast display.
    ///
    /// Note: `start_hotkey_recording()` unregisters the current hotkey so that
    /// `poll_hotkey()` won't fire during recording. On completion the new
    /// hotkey is registered (via `update_hotkey`); on error the old hotkey is
    /// re-registered.
    fn poll_recording(&mut self, cx: &mut Context<Self>) {
        if !self.visible && !self.quick_visible {
            self.cancel_active_hotkey_recording(cx);
            return;
        }
        if let Some(ref mut hk) = self.hotkey {
            // poll_recording_pressed() returns None when not recording —            // it checks the hotkey's internal is_recording flag directly,
            // --- avoiding any AppState synchronization gap. ---
            if let Some(recording_press) = hk.poll_recording_pressed() {
                let new_hotkey = match recording_press {
                    #[cfg(target_os = "windows")]
                    HotkeyRecordingPress::AwaitingDouble(_) => {
                        self.state.update(cx, |state, cx| {
                            state.pending_single_hotkey = None;
                            state.show_toast(I18nKey::HotkeyModifierAwaiting.text());
                            cx.notify();
                        });
                        cx.notify();
                        return;
                    }
                    #[cfg(target_os = "windows")]
                    HotkeyRecordingPress::PendingCleared => {
                        self.state.update(cx, |state, _cx| {
                            state.pending_single_hotkey = None;
                        });
                        cx.notify();
                        return;
                    }
                    HotkeyRecordingPress::AwaitingSingle(candidate) => {
                        self.state.update(cx, |state, _cx| {
                            state.pending_single_hotkey = Some(candidate);
                        });
                        cx.notify();
                        return;
                    }
                    // A protected single key (letter/digit/space/...) was
                    // pressed — keep recording and explain why nothing was
                    // recorded.
                    HotkeyRecordingPress::Rejected => {
                        self.state.update(cx, |state, _cx| {
                            state.pending_single_hotkey = None;
                            state.toast_message =
                                Some(I18nKey::HotkeyProtectedSingleKey.text().to_string());
                            state.toast_is_warning = true;
                        });
                        return;
                    }
                    HotkeyRecordingPress::Cancel => {
                        self.recording_paste_shortcut_app = None;
                        self.recording_item_hotkey_id = None;
                        self.recording_item_hotkey_format = None;
                        self.recording_latest_slot = None;
                        hk.finish_recording();
                        hk.register();
                        self.state.update(cx, |state, _cx| {
                            state.hotkey_recording = false;
                            state.recording_quick_hotkey = false;
                            state.recording_paste_plain_hotkey = false;
                        });
                        cx.emit(WindowManagerEvent::HotkeyRecordingComplete);
                        cx.notify();
                        return;
                    }
                    HotkeyRecordingPress::Hotkey(new_hotkey) => {
                        self.state.update(cx, |state, _cx| {
                            state.pending_single_hotkey = None;
                            if state.toast_message.as_deref()
                                == Some(I18nKey::HotkeyModifierAwaiting.text())
                            {
                                state.toast_message = None;
                            }
                        });
                        new_hotkey
                    }
                };
                // Check if recording for paste shortcut
                if let Some(app_name) = self.recording_paste_shortcut_app.take() {
                    hk.finish_recording();
                    hk.register();
                    if !new_hotkey.is_empty() {
                        cx.emit(WindowManagerEvent::PasteShortcutRecorded {
                            app_name,
                            shortcut: new_hotkey,
                        });
                    }
                    return;
                }

                // Check if recording for quick window hotkey
                let recording_quick = self.state.read(cx).recording_quick_hotkey;
                if recording_quick {
                    hk.finish_recording();
                    hk.register();
                    if !new_hotkey.is_empty() {
                        match hk.update_quick_hotkey(&new_hotkey) {
                            Ok(()) => {
                                self.state.update(cx, |state, _cx| {
                                    state.settings.quick_hotkey = new_hotkey;
                                    state.settings.save();
                                    state.recording_quick_hotkey = false;
                                });
                            }
                            Err(e) => {
                                self.state.update(cx, |state, _cx| {
                                    state.toast_message = Some(e);
                                    state.toast_is_warning = true;
                                    state.recording_quick_hotkey = false;
                                });
                            }
                        }
                    } else {
                        self.state.update(cx, |state, _cx| {
                            state.recording_quick_hotkey = false;
                            state.pending_single_hotkey = None;
                        });
                    }
                    cx.emit(WindowManagerEvent::HotkeyRecordingComplete);
                    return;
                }

                // Check if recording for the paste-plain hotkey.
                let recording_paste_plain = self.state.read(cx).recording_paste_plain_hotkey;
                if recording_paste_plain {
                    hk.finish_recording();
                    hk.register();
                    if !new_hotkey.is_empty() {
                        match hk.update_paste_plain_hotkey(&new_hotkey) {
                            Ok(()) => {
                                self.state.update(cx, |state, _cx| {
                                    state.settings.paste_plain_hotkey = new_hotkey;
                                    state.settings.save();
                                    state.recording_paste_plain_hotkey = false;
                                });
                            }
                            Err(e) => {
                                // Conflict / protected key — keep the previous
                                // registration intact and notify (spec §6.3).
                                self.state.update(cx, |state, _cx| {
                                    state.toast_message = Some(e);
                                    state.toast_is_warning = true;
                                    state.recording_paste_plain_hotkey = false;
                                });
                            }
                        }
                    } else {
                        self.state.update(cx, |state, _cx| {
                            state.recording_paste_plain_hotkey = false;
                            state.pending_single_hotkey = None;
                        });
                    }
                    cx.emit(WindowManagerEvent::HotkeyRecordingComplete);
                    return;
                }

                // Check if recording for a per-item custom hotkey.
                if let Some(item_id) = self.recording_item_hotkey_id.take() {
                    let format = self.recording_item_hotkey_format.take().unwrap_or_default();
                    hk.finish_recording();
                    if !new_hotkey.is_empty() {
                        self.commit_item_hotkey(item_id, &new_hotkey, &format, cx);
                    } else {
                        self.cancel_custom_recording(cx);
                    }
                    return;
                }

                // Check if recording for a latest-N slot hotkey.
                if let Some(slot) = self.recording_latest_slot.take() {
                    hk.finish_recording();
                    if !new_hotkey.is_empty() {
                        self.commit_latest_hotkey(slot, &new_hotkey, cx);
                    } else {
                        self.cancel_custom_recording(cx);
                    }
                    return;
                }

                if !new_hotkey.is_empty() {
                    // Guide to takeover if user tries to record Win+V.
                    #[cfg(target_os = "windows")]
                    if new_hotkey.eq_ignore_ascii_case("Win+V")
                        && !self.state.read(cx).settings.replace_system_win_v
                    {
                        hk.finish_recording();
                        hk.register();
                        self.state.update(cx, |state, _cx| {
                            state.hotkey_recording = false;
                            state.toast_message =
                                Some(I18nKey::WinVGuideToTakeover.text().to_string());
                            state.toast_is_warning = true;
                        });
                        cx.emit(WindowManagerEvent::HotkeyRecordingComplete);
                        return;
                    }

                    match hk.update_hotkey(&new_hotkey) {
                        Ok(()) => {
                            // --- update_hotkey already registered the new hotkey. ---
                            hk.finish_recording();
                            hk.register();
                            self.state.update(cx, |state, _cx| {
                                state.settings.hotkey = new_hotkey.clone();
                                state.settings.save();
                                state.hotkey_recording = false;
                            });
                            cx.emit(WindowManagerEvent::HotkeyRecordingComplete);
                        }
                        Err(e) => {
                            // --- update_hotkey failed — the hotkey is still the ---
                            // --- old one and unregistered. Re-register it and ---
                            // --- show the error. ---
                            hk.finish_recording();
                            hk.register();
                            self.state.update(cx, |state, _cx| {
                                state.hotkey_recording = false;
                                state.toast_message = Some(e);
                                state.toast_is_warning = true;
                            });
                            cx.emit(WindowManagerEvent::HotkeyRecordingComplete);
                        }
                    }
                }
            }
        }
    }

    fn poll_blacklist(&mut self) {
        let fg_name = self
            .foreground_app_name
            .lock()
            .ok()
            .map(|fg| fg.clone())
            .unwrap_or_default();

        // Keep the main toggle available in Clippi while protecting text input
        // from plain single-key shortcuts and disabling paste shortcuts.
        let self_foreground = self.is_self_foreground();
        if self_foreground {
            if let Some(ref mut hk) = self.hotkey {
                hk.register_main_only();
            }
        } else if !fg_name.is_empty() && self.blacklist.contains(&fg_name) {
            if let Some(ref mut hk) = self.hotkey {
                hk.unregister();
            }
        } else if let Some(ref mut hk) = self.hotkey {
            hk.register();
        }
    }

    /// Unregister custom hotkeys for deleted items.
    fn poll_hotkey_cleanup(&mut self, cx: &mut Context<Self>) {
        let ids: Vec<i64> = self.state.update(cx, |state, _cx| {
            std::mem::take(&mut state.pending_hotkey_unregister)
        });
        if !ids.is_empty() {
            if let Some(ref mut hk) = self.hotkey {
                for id in ids {
                    hk.unregister_item_hotkey(id);
                }
            }
        }
    }

    fn poll_clipboard(&mut self, cx: &mut Context<Self>) {
        // A show that has not painted yet already has a reload queued in
        // `after_main_window_shown`; reloading here in the same tick would run
        // the (possibly slow) scan twice.
        let ui_present = (self.visible && !self.main_show_pending) || self.quick_visible;
        let changed = self.state.update(cx, |state, _cx| {
            self.clipboard_service.poll_state(state, ui_present)
        });
        if changed {
            cx.emit(WindowManagerEvent::ClipboardChanged);
            // Async thumbnail generation completed — the main list refreshes
            // via ClipboardChanged, but the Quick Paste popup needs an
            // explicit redraw so placeholders are replaced by thumbnails.
            self.notify_quick_asset_ready(cx);
        }

        // A background favicon fetch published a new cache file. Cards read the
        // icon straight from that file, so the lists only need a repaint:
        // replacing their items would drop selection and scroll position.
        if clippi_core::services::favicon::take_favicon_ready() {
            cx.emit(WindowManagerEvent::FaviconReady);
            self.notify_quick_asset_ready(cx);
        }
        if crate::ui::clipboard_card::take_icon_cache_ready() {
            cx.emit(WindowManagerEvent::IconCacheReady);
            self.notify_quick_asset_ready(cx);
        }
    }

    /// Redraw the Quick Paste popup after a background asset (thumbnail or
    /// favicon) landed. The main list is refreshed through its own event.
    fn notify_quick_asset_ready(&mut self, cx: &mut Context<Self>) {
        if !self.quick_visible {
            return;
        }
        if let Some(view) = self.quick_view.clone() {
            view.update(cx, |view, cx| view.notify_asset_ready(cx));
        }
    }

    fn poll_bitmap_paste(&mut self, cx: &mut Context<Self>) {
        if self.state.read(cx).take_bitmap_paste_finished() {
            cx.emit(WindowManagerEvent::BitmapPasteFinished);
        }
    }

    fn poll_sync(&mut self, cx: &mut Context<Self>) {
        let sync_service = &mut self.sync_service;
        let outcome = self.state.update(cx, |state, _cx| sync_service.poll(state));
        if outcome.data_changed {
            cx.emit(WindowManagerEvent::ClipboardChanged);
        }
        if outcome.state_changed {
            cx.emit(WindowManagerEvent::SyncChanged);
        }
    }

    fn poll_focus(&mut self, cx: &mut Context<Self>) {
        // Refresh the shared input-owner record in the existing poll loop.
        // Tray-restored custom windows do not always emit usable focus events.
        #[cfg(target_os = "windows")]
        clippi_core::platform::focus::sample_paste_target();
        // Update foreground app name for blacklist
        self.update_foreground_app_name(cx);

        // Any Clippi-owned window counts as "still in Clippi": the tag sidebar
        // and native dialogs are separate windows, and losing focus to them must
        // not close the panel.
        let is_own_fg = self.is_own_window_foreground();
        if is_own_fg {
            self.main_foreground_since_show = true;
        }

        // Keep the Alt hint badges in step with the live keyboard even when a
        // modifier event never reaches the window (`poll_alt_hint`).
        self.poll_alt_hint(cx);

        // --- Auto-hide logic for main window ---
        // --- Guard conditions: any true → skip auto-hide ---
        // Only a pending Alt/Win gesture temporarily suspends focus-loss hiding.
        // Leaving the recorder for another application follows normal auto-hide
        // behavior, which cancels recording as part of hide().
        let recording_system_menu = self
            .hotkey
            .as_ref()
            .is_some_and(|hotkey| hotkey.recording_system_menu_gesture());
        // A panel that has never held the foreground has not *lost* it: Windows
        // can refuse the activation (foreground lock, an elevated foreground
        // window), and treating that as "the user left" made the panel vanish a
        // moment after appearing — reported as "the panel will not stay open".
        // In that state it stays until the hotkey (or a click elsewhere after it
        // gains focus) closes it.
        if !self.auto_hide
            || self.pinned
            || !self.visible
            || self.is_suppressed()
            || is_own_fg
            || self.preview_window.is_some()
            || !self.main_foreground_since_show
            || recording_system_menu
        {
            self.main_focus_lost_ticks = 0;
            return;
        }

        // Require the loss to persist across poll ticks. A single sample right
        // after a show can be an activation still in flight (or a transient
        // owner switch), and hiding on that looks like "the panel flashed and
        // vanished". Two consecutive ticks (≈400 ms) mean the user really moved
        // on.
        self.main_focus_lost_ticks = self.main_focus_lost_ticks.saturating_add(1);
        if self.main_focus_lost_ticks < 2 {
            return;
        }
        self.main_focus_lost_ticks = 0;
        self.hide_with_reason("auto_hide", cx);
    }

    /// Hide the shortcut badges for the Alt that is still held by the gesture
    /// that summoned this window, and watch for its release.
    ///
    /// The gate itself lives in `AppState`; the watcher only exists so the
    /// release is noticed within a frame. [`Self::poll_alt_hint`] reconciles the
    /// state too, but a release immediately followed by the next press would
    /// fall between two 200 ms poll ticks and leave the gate armed — the press
    /// would then be ignored exactly when the user expects the hints.
    fn arm_alt_hint_gate(&mut self, cx: &mut Context<Self>) {
        self.state.update(cx, |state, cx| {
            if state.arm_alt_hint_gate() {
                cx.notify();
            }
        });
        // Detached: the task ends on its own once the gate is disarmed or the
        // window hides. A stale instance from a previous show can linger for a
        // single tick, which is harmless — it polls the same gate.
        cx.spawn(async move |weak_self, cx| loop {
            cx.background_executor()
                .timer(Duration::from_millis(16))
                .await;
            let Some(this) = weak_self.upgrade() else {
                break;
            };
            let keep_watching = this.update(cx, |wm, cx| wm.poll_alt_hint_gate(cx));
            if !keep_watching {
                break;
            }
        })
        .detach();
    }

    /// Disarm the gate once the carried-over Alt is released.
    ///
    /// Returns whether the release watcher should keep polling.
    fn poll_alt_hint_gate(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.visible || !self.state.read(cx).alt_hint_gated {
            return false;
        }
        if clippi_core::platform::hotkey::alt_is_down() {
            return true;
        }
        self.apply_alt_hint(false, cx);
        false
    }

    /// Reconcile the hint badges with the live keyboard once per poll tick.
    ///
    /// Modifier events are the normal path. This is the fallback for events
    /// the window never sees: the release of the Alt that summoned the panel
    /// (delivered before the window owns the keyboard, after which Windows
    /// suppresses the redundant `ModifiersChanged`), or a later press whose
    /// event was suppressed for the same reason. Without it a missed release
    /// would leave the badges stuck on and a missed press would keep them
    /// hidden.
    fn poll_alt_hint(&mut self, cx: &mut Context<Self>) {
        if !self.visible {
            return;
        }
        let (active, enabled) = {
            let state = self.state.read(cx);
            (
                state.main_window_active,
                state.settings.alt_shortcuts_enabled,
            )
        };
        // A visible but unfocused panel must not light up for Alt pressed in
        // the window (or application) that does have the focus.
        if !active || !enabled {
            return;
        }
        let down = clippi_core::platform::hotkey::alt_is_down();
        // A still-held Alt behind an armed gate is the summoning gesture; the
        // release watcher owns that transition.
        if down && self.state.read(cx).alt_hint_gated {
            return;
        }
        self.apply_alt_hint(down, cx);
    }

    /// Push an observed Alt state into the badges, repainting on change.
    fn apply_alt_hint(&mut self, down: bool, cx: &mut Context<Self>) {
        self.state.update(cx, |state, cx| {
            if state.observe_alt(down) {
                cx.notify();
            }
        });
    }

    /// Hide the quick window if the user clicks outside its bounds.
    fn poll_quick_click_outside(&mut self, cx: &mut Context<Self>) {
        if !self.quick_visible {
            return;
        }
        // Debounce: ignore click-outside during the suppress window right after
        // show, before the async positioning task has completed.
        let suppressed = self
            .quick_suppress_until
            .is_some_and(|until| Instant::now() <= until);

        #[cfg(target_os = "windows")]
        {
            use windows_sys::Win32::Foundation::{POINT, RECT};
            use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
            use windows_sys::Win32::UI::WindowsAndMessaging::{GetCursorPos, GetWindowRect};

            const VK_LBUTTON: i32 = 0x01;
            const VK_RBUTTON: i32 = 0x02;
            const VK_MBUTTON: i32 = 0x04;
            const VK_SHIFT: i32 = 0x10;
            const VK_CONTROL: i32 = 0x11;

            // Check both the current down bit and the latched "pressed since last
            // poll" bit. The latter catches short clicks that begin and end
            // between two 16 ms quick-loop ticks.
            unsafe {
                let states =
                    [VK_LBUTTON, VK_RBUTTON, VK_MBUTTON].map(|vkey| GetAsyncKeyState(vkey));
                let mouse_down = states.iter().any(|state| (state & i16::MIN) != 0);
                let pressed = states.iter().any(|state| (state & 0x0001) != 0)
                    || (mouse_down && !self.quick_mouse_down);
                self.quick_mouse_down = mouse_down;

                // ── Modifier key state ──
                let shift_held = (GetAsyncKeyState(VK_SHIFT) & i16::MIN) != 0;
                let ctrl_held = (GetAsyncKeyState(VK_CONTROL) & i16::MIN) != 0;
                if let Some(ref view) = self.quick_view {
                    view.update(cx, |view, cx| {
                        view.set_modifiers(shift_held, ctrl_held, cx);
                    });
                }

                if pressed && !suppressed {
                    // Button activity since last poll — check cursor position.
                    let mut cursor = POINT { x: 0, y: 0 };
                    if GetCursorPos(&mut cursor) != 0 {
                        let hwnd = self.quick_hwnd as *mut std::ffi::c_void;
                        let mut rect = RECT {
                            left: 0,
                            top: 0,
                            right: 0,
                            bottom: 0,
                        };
                        if !hwnd.is_null()
                            && GetWindowRect(hwnd, &mut rect) != 0
                            && (cursor.x < rect.left
                                || cursor.x >= rect.right
                                || cursor.y < rect.top
                                || cursor.y >= rect.bottom)
                        {
                            self.dismiss_quick_window(cx);
                        }
                    }
                }
            }
        }

        #[cfg(target_os = "macos")]
        {
            use objc2_app_kit::NSEvent;

            let mouse_down = NSEvent::pressedMouseButtons() != 0;
            let pressed = mouse_down && !self.quick_mouse_down;
            self.quick_mouse_down = mouse_down;

            // ── Modifier key state ──
            {
                let flags = NSEvent::modifierFlags_class();
                let shift_held = flags.contains(objc2_app_kit::NSEventModifierFlags::Shift);
                let ctrl_held = flags.contains(objc2_app_kit::NSEventModifierFlags::Control)
                    || flags.contains(objc2_app_kit::NSEventModifierFlags::Command);
                if let Some(ref view) = self.quick_view {
                    view.update(cx, |view, cx| {
                        view.set_modifiers(shift_held, ctrl_held, cx);
                    });
                }
            }

            if suppressed || !pressed || self.quick_ns_window == 0 {
                return;
            }

            // `NSEvent::mouseLocation` and `NSWindow::frame` both use the native
            // bottom-left global coordinate space, so this remains correct on
            // secondary displays without doing a top-left conversion.
            let window = unsafe { &*(self.quick_ns_window as *const objc2_app_kit::NSWindow) };
            let cursor = NSEvent::mouseLocation();
            let frame = window.frame();
            let outside = cursor.x < frame.origin.x
                || cursor.x >= frame.origin.x + frame.size.width
                || cursor.y < frame.origin.y
                || cursor.y >= frame.origin.y + frame.size.height;
            if outside {
                self.dismiss_quick_window(cx);
            }
        }
    }

    // --- Tray event polling ---

    fn poll_tray(&mut self, cx: &mut Context<Self>) {
        let action = match self.tray.as_ref() {
            Some(t) => t.poll(),
            None => return,
        };

        match action {
            Some(TrayAction::Show) => {
                self.tray_triggered = true;
                self.show_and_focus(cx);
                self.tray_triggered = false;
            }
            Some(TrayAction::OpenSettings) => {
                if !self.visible {
                    self.tray_triggered = true;
                    self.show_and_focus(cx);
                    self.tray_triggered = false;
                }
                cx.emit(WindowManagerEvent::OpenSettings);
            }
            Some(TrayAction::Restart) => {
                self.do_restart(cx);
            }
            Some(TrayAction::Quit) => {
                self.do_quit(cx);
            }
            Some(TrayAction::CheckUpdate) => {
                // Emit OpenVersionSettings BEFORE start_update_check so the
                // RootView switches to the version tab first. Otherwise the
                // UpdateProgress(Checking) event arrives while current_view is
                // still "clipboard" and the on-version-tab suppression fails.
                cx.emit(WindowManagerEvent::OpenVersionSettings);
                self.start_update_check(cx);
                if !self.visible {
                    self.tray_triggered = true;
                    self.show_and_focus(cx);
                    self.tray_triggered = false;
                }
            }
            None => {}
        }
    }

    /// Capture the current window size from the platform and update
    /// saved_w / saved_h. Called from the poll loop while the window
    /// is visible.
    fn capture_window_geometry(&mut self, cx: &mut Context<Self>) {
        #[cfg(not(target_os = "windows"))]
        let _ = cx;

        if !self.visible {
            return;
        }

        #[cfg(target_os = "windows")]
        {
            use windows_sys::Win32::Foundation::RECT;
            use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
            use windows_sys::Win32::UI::WindowsAndMessaging::GetWindowRect;

            if self.hwnd == 0 {
                return;
            }
            let hwnd = self.hwnd as *mut std::ffi::c_void;

            // Detect DPI changes and force layout invalidation.
            let current_dpi = unsafe { GetDpiForWindow(hwnd) } as u32;
            if current_dpi != self.last_system_dpi && self.last_system_dpi != 0 {
                self.last_system_dpi = current_dpi;
                cx.emit(WindowManagerEvent::DpiChanged);
                // GPUI has already handled WM_DPICHANGED and WM_SIZE. Emitting
                // the event is sufficient to invalidate Clippi's own views;
                // synchronously nudging the HWND here would re-enter GPUI while
                // the application state is borrowed.
                return;
            }
            self.last_system_dpi = current_dpi;

            let mut rect = RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            };
            let ok = unsafe { GetWindowRect(hwnd, &mut rect) };
            if ok == 0 {
                return;
            }
            let phys_w = rect.right - rect.left;
            let phys_h = rect.bottom - rect.top;
            if phys_w <= 0 || phys_h <= 0 {
                return;
            }

            // Convert physical → logical using window's actual DPI.
            let scale = current_dpi as f32 / 96.0;
            let logical_w = phys_w as f32 / scale;
            let logical_h = phys_h as f32 / scale;

            let phys_x = rect.left;
            let phys_y = rect.top;

            let changed = (self.saved_w - logical_w).abs() > 1.0
                || (self.saved_h - logical_h).abs() > 1.0
                || self.saved_x != phys_x
                || self.saved_y != phys_y;

            if changed {
                self.saved_w = logical_w;
                self.saved_h = logical_h;
                self.saved_x = phys_x;
                self.saved_y = phys_y;

                self.mark_geometry_dirty();
            }
        }

        #[cfg(target_os = "macos")]
        {
            // Never read geometry from a compacted (1×1) window — persist only
            // pre-compaction geometry (doc §4.2). `prepare_shutdown` restores
            // the saved values when exiting in compacted state.
            if self.ns_window == 0 || self.main_compacted_state.is_some() {
                return;
            }
            let Some(primary_height) = monitor::primary_screen_height() else {
                return;
            };
            let frame = unsafe { (&*(self.ns_window as *const objc2_app_kit::NSWindow)).frame() };
            let rect = monitor::cocoa_rect_to_top_left(
                primary_height,
                frame.origin.x,
                frame.origin.y,
                frame.size.width,
                frame.size.height,
            );
            if rect.width <= 0 || rect.height <= 0 {
                return;
            }

            let changed = self.saved_x != rect.x
                || self.saved_y != rect.y
                || (self.saved_w - rect.width as f32).abs() > 1.0
                || (self.saved_h - rect.height as f32).abs() > 1.0;
            if changed {
                self.saved_x = rect.x;
                self.saved_y = rect.y;
                self.saved_w = rect.width as f32;
                self.saved_h = rect.height as f32;
                self.mark_geometry_dirty();
            }
        }
    }

    /// Mark geometry dirty and schedule a trailing-edge flush 500 ms after
    /// the last change. New changes reset the debounce and the backoff.
    fn mark_geometry_dirty(&mut self) {
        self.geometry_dirty = true;
        self.geometry_last_change = Some(Instant::now());
        self.geometry_retry_count = 0;
        self.geometry_next_retry = None;
    }

    /// Poll-driven trailing-edge flush: writes settings only after the window
    /// geometry has been stable for `GEOMETRY_DEBOUNCE`. Failed writes keep
    /// the dirty flag and retry with 1/2/4/8/16/30 s backoff; a new geometry
    /// change resets the backoff via `mark_geometry_dirty`.
    fn poll_geometry_flush(&mut self, cx: &mut Context<Self>) {
        if !self.geometry_dirty {
            return;
        }
        let now = Instant::now();
        if now.duration_since(self.geometry_last_change.unwrap_or(now)) < GEOMETRY_DEBOUNCE {
            return;
        }
        if self.geometry_next_retry.is_some_and(|at| now < at) {
            return;
        }
        self.flush_geometry_now(cx);
    }

    /// Persist immediately and keep the debounce/retry state consistent for
    /// both poll-driven and forced (hide/shutdown) flushes.
    fn flush_geometry_now(&mut self, cx: &mut Context<Self>) {
        let now = Instant::now();
        if self.persist_geometry(cx) {
            self.geometry_dirty = false;
            self.geometry_last_change = None;
            self.geometry_retry_count = 0;
            self.geometry_next_retry = None;
        } else {
            self.geometry_dirty = true;
            if self.geometry_last_change.is_none() {
                self.geometry_last_change = Some(now);
            }
            self.geometry_retry_count = self.geometry_retry_count.saturating_add(1);
            self.geometry_next_retry = Some(now + geometry_retry_delay(self.geometry_retry_count));
        }
    }

    /// Force a geometry flush (hide / shutdown), bypassing the debounce.
    /// Serializes the latest in-memory `AppState.settings` at flush time so a
    /// config-sync apply (disk-then-memory) can never be overwritten by a
    /// stale settings copy.
    fn persist_geometry(&mut self, cx: &mut Context<Self>) -> bool {
        let (x, y, width, height) = (self.saved_x, self.saved_y, self.saved_w, self.saved_h);
        self.state.update(cx, |state, _cx| {
            if width > 0.0 && height > 0.0 {
                state.settings.saved_window_x = x;
                state.settings.saved_window_y = y;
                state.settings.saved_window_width = width;
                state.settings.saved_window_height = height;
            }
            match state.settings.save_result() {
                Ok(()) => true,
                Err(e) => {
                    log::error!("Failed to save window geometry settings: {e}");
                    false
                }
            }
        })
    }

    // --- Monitor topology change handling (issue-75 P2, Windows only) ---
    //
    // Poll step 7b detects topology / work-area changes by comparing a cached
    // snapshot against a fresh enumeration, then — for already-visible
    // windows only — migrates them onto a remaining monitor (C3) and
    // re-applies the quick window's design bounds (C4). None of these paths
    // calls any show/focus entry (`show_and_focus` / `show_quick_window`,
    // AC1) and none writes the visibility state bits (C2).

    /// Use the same visible bars for popup creation, positioning, and rendering.
    fn current_quick_height(&self, cx: &mut Context<Self>) -> f32 {
        quick_window_height(self.state.read(cx))
    }

    /// C4 terminal positioning fallback for the quick window: when the caret /
    /// cursor monitor queries fail, resolve a deterministic position through
    /// the C3 fallback chain from a fresh monitor snapshot. Never returns
    /// `(0,0)`; `None` means no remaining monitor yields a valid target, in
    /// which case the caller keeps the window hidden (04-spec §4).
    #[cfg(any(target_os = "windows", target_os = "macos"))]
    fn quick_position_c3_fallback(&self, quick_h: f32) -> Option<(i32, i32)> {
        let snapshot = monitor::enumerate_monitors()?;
        if snapshot.is_empty() {
            return None;
        }
        let target = monitor::pick_migration_target(&snapshot.monitors, monitor::get_cursor_pos())?;
        let scale = monitor::get_scale_factor(target.x, target.y);
        let win_w = (QUICK_WINDOW_WIDTH * scale) as i32;
        let win_h = (quick_h * scale) as i32;
        Some(clamp_to_work_area(
            target.x, target.y, win_w, win_h, &target,
        ))
    }

    /// Poll step 7b: compare the cached monitor snapshot with a fresh
    /// enumeration and react to actual topology / work-area changes (C1:
    /// disconnect, turn-off, signal loss, reconnect, resolution / work-area
    /// change). The snapshot is deterministic (position-sorted, P1), so an
    /// unchanged topology always compares equal and produces no reaction.
    #[cfg(target_os = "windows")]
    fn poll_monitor_topology(&mut self, cx: &mut Context<Self>) {
        let Some(snapshot) = monitor::enumerate_monitors() else {
            // Enumeration failure: keep the cached snapshot — a transient
            // failure must not be treated as "no monitors".
            log::warn!("monitor topology: EnumDisplayMonitors failed; keeping last snapshot");
            return;
        };

        let Some(previous) = &self.last_monitor_snapshot else {
            // First poll: seed the cache without reacting — there is no
            // baseline to compare against yet.
            self.last_monitor_snapshot = Some(snapshot);
            return;
        };

        if previous == &snapshot {
            return;
        }

        log::info!(
            "monitor topology changed: {} monitor(s) now (was {})",
            snapshot.monitors.len(),
            previous.monitors.len()
        );
        self.topology_generation = self.topology_generation.wrapping_add(1);
        let generation = self.topology_generation;
        self.last_monitor_snapshot = Some(snapshot.clone());

        // C2: read-only visibility branches — hidden windows stay hidden.
        if self.visible {
            self.migrate_main_window_on_topology_change(&snapshot, generation, cx);
        }
        if self.quick_visible {
            self.reapply_quick_window_on_topology_change(&snapshot, generation, cx);
        }
    }

    /// Poll step 7c (Windows, issue-75 v2): visibility guard G1–G6.
    ///
    /// Every 200 ms tick, for each window, compares the Clippi state bit
    /// (`visible` / `quick_visible`) with the HWND's actual visibility
    /// (`IsWindowVisible`). When the state bit says hidden but the HWND is
    /// visible, an external path (GPUI 0.2.2 `handle_display_change_msg`
    /// unconditional `ShowWindow(SW_SHOWNORMAL)` — verified events.rs
    /// L842-844; system behavior; future paths) has shown the window
    /// against the state machine: re-hide it with the exact primitives the
    /// normal hide paths use (G3), leaving every state bit untouched (they
    /// are already false). Restores "state bit hidden ⇒ HWND invisible".
    ///
    /// G1: mounted right after the topology poll (7b) inside the single
    /// 200 ms poll loop — no second UI polling loop; a topology change
    /// detected in 7b is covered by the guard in the same tick.
    ///
    /// G4: the hide calls run synchronously inside the poll update. This is
    /// safe because gpui-0.2.2 handles every message they dispatch without
    /// synchronously re-borrowing the app (source-verified in events.rs):
    /// `WM_SHOWWINDOW(0)` returns `None` without a callback (L1180-1185),
    /// `WM_ACTIVATE` is dispatched through the executor (L749-764), and
    /// `WM_WINDOWPOSCHANGED`/`WM_WINDOWPOSCHANGING` have no GPUI handler
    /// (only Clippi's subclass touches them during title-bar drags). The
    /// `SWP_NOACTIVATE|SWP_NOMOVE|SWP_NOSIZE|SWP_NOZORDER` flags suppress
    /// the geometry messages that drive the documented DPI re-entrancy
    /// trap. No re-entrancy evidence found ⇒ synchronous path kept; if a
    /// future change introduces re-entrancy, switch to `cx.spawn()` +
    /// yield and re-check "state bit still hidden + hwnd unchanged" before
    /// hiding (mirroring the migration-task re-check pattern).
    ///
    /// G5: `log::warn!` fires once per continuous episode (`*_guard_episode_logged`
    /// toggles on first hit and resets when the window is consistent again) —
    /// never every tick.
    ///
    /// G6: the guard can only act while the state bit is false, so it is
    /// mutually exclusive by state bit with the C3 migration (true state)
    /// and the 16 ms quick poll (`quick_visible == true` only); under
    /// `silent_start` (`visible == false` from startup) the guard is active
    /// from the first poll tick. An invalid `hwnd` is skipped safely (G2).
    #[cfg(target_os = "windows")]
    fn poll_visibility_guard(&mut self, _cx: &mut Context<Self>) {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            IsWindowVisible, SetWindowPos, ShowWindow, SWP_HIDEWINDOW, SWP_NOACTIVATE, SWP_NOMOVE,
            SWP_NOSIZE, SWP_NOZORDER, SW_HIDE,
        };

        // --- Main window ---
        let main_hwnd = self.hwnd;
        let main_hwnd_visible = unsafe { IsWindowVisible(main_hwnd as *mut std::ffi::c_void) } != 0;
        if self.main_show_pending && main_hwnd_visible && self.visible {
            self.main_show_pending = false;
        }
        if visibility_guard_should_hide(self.visible, main_hwnd != 0, main_hwnd_visible) {
            if !self.main_guard_episode_logged {
                self.main_guard_episode_logged = true;
                log::warn!(
                    "visibility guard: main window shown while hidden state bit set (visible={}, hwnd=0x{:X}, IsWindowVisible=true); re-hiding",
                    self.visible,
                    main_hwnd
                );
            }
            // G3: reuse the hide() primitive — SW_HIDE clears WS_VISIBLE;
            // idempotent on an already-hidden window. SAFETY: `hwnd` is our
            // own main window.
            let hwnd = main_hwnd as *mut std::ffi::c_void;
            if !hwnd.is_null() {
                unsafe { ShowWindow(hwnd, SW_HIDE) };
            }
        } else {
            self.main_guard_episode_logged = false;
        }

        // Inverse desync (the direction no other path repairs): the state bit
        // says visible but the HWND is hidden, so the next hotkey press would be
        // consumed as a toggle-hide and the user could not summon the panel
        // again without pressing twice. Repairing the state bit makes the next
        // press a summon; the window is never force-shown here.
        //
        // A show in flight (`main_show_pending`) is expected to be transient and
        // a fresh show is protected by the suppression window, so neither can
        // trip this.
        let inverse_desync = self.visible
            && main_hwnd != 0
            && !main_hwnd_visible
            && !self.main_show_pending
            && !self.is_suppressed();
        if inverse_desync {
            if !self.main_inverse_guard_logged {
                self.main_inverse_guard_logged = true;
                log::warn!(
                    "wm desync: main visible=true but IsWindowVisible=false (hwnd=0x{main_hwnd:X}); repairing state bit so the next hotkey summons"
                );
            }
            self.visible = false;
        } else {
            self.main_inverse_guard_logged = false;
        }

        // --- Quick window ---
        let quick_hwnd = self.quick_hwnd;
        let quick_hwnd_visible =
            unsafe { IsWindowVisible(quick_hwnd as *mut std::ffi::c_void) } != 0;
        if visibility_guard_should_hide(self.quick_visible, quick_hwnd != 0, quick_hwnd_visible) {
            if !self.quick_guard_episode_logged {
                self.quick_guard_episode_logged = true;
                log::warn!(
                    "visibility guard: quick window shown while hidden state bit set (quick_visible={}, quick_hwnd=0x{:X}, IsWindowVisible=true); re-hiding",
                    self.quick_visible,
                    quick_hwnd
                );
            }
            // G3: reuse the hide_quick_window() primitive —
            // SWP_HIDEWINDOW|NOACTIVATE|NOMOVE|NOSIZE|NOZORDER; idempotent.
            // SAFETY: `hwnd` is our own quick window.
            let hwnd = quick_hwnd as *mut std::ffi::c_void;
            if !hwnd.is_null() {
                unsafe {
                    SetWindowPos(
                        hwnd,
                        std::ptr::null_mut(),
                        0,
                        0,
                        0,
                        0,
                        SWP_HIDEWINDOW | SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER,
                    );
                }
            }
        } else {
            self.quick_guard_episode_logged = false;
        }
    }

    /// C3: when the visible main window's bounds no longer overlap any
    /// remaining monitor work area, migrate it onto the deterministic
    /// fallback target (cursor monitor → primary → first remaining) using
    /// the existing `clamp_to_work_area` primitive and the async
    /// `cx.spawn()` + yield `SetWindowPos` pattern (never inside an entity
    /// update — Windows DPI re-entrancy). With no remaining monitor the
    /// window keeps its position and no positioning happens (04-spec §4).
    #[cfg(target_os = "windows")]
    fn migrate_main_window_on_topology_change(
        &mut self,
        snapshot: &monitor::MonitorSnapshot,
        generation: u64,
        cx: &mut Context<Self>,
    ) {
        use windows_sys::Win32::Foundation::RECT;
        use windows_sys::Win32::UI::WindowsAndMessaging::GetWindowRect;

        if self.hwnd == 0 {
            return;
        }
        let hwnd = self.hwnd as *mut std::ffi::c_void;

        let mut rect = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        if unsafe { GetWindowRect(hwnd, &mut rect) } == 0 {
            log::warn!("monitor topology: GetWindowRect failed for main window");
            return;
        }
        let bounds = monitor::MonitorRect {
            x: rect.left,
            y: rect.top,
            width: rect.right - rect.left,
            height: rect.bottom - rect.top,
        };
        if !bounds.is_valid() {
            return;
        }

        if !monitor::window_needs_migration(&bounds, &snapshot.work_areas()) {
            return; // still overlaps a remaining work area — nothing to do.
        }

        let cursor = monitor::get_cursor_pos();
        let Some(target) = monitor::pick_migration_target(&snapshot.monitors, cursor) else {
            log::warn!(
                "monitor topology: no remaining monitor work area; leaving main window at ({},{})",
                bounds.x,
                bounds.y
            );
            return;
        };

        let (x, y) = clamp_to_work_area(bounds.x, bounds.y, bounds.width, bounds.height, &target);
        log::info!(
            "monitor topology: migrating main window ({},{}) → ({},{})",
            bounds.x,
            bounds.y,
            x,
            y
        );

        let hwnd_isize = self.hwnd;
        self._main_monitor_migration_task = Some(cx.spawn(async move |weak_self, cx| {
            // Yield until the poll update has released GPUI's AppCell borrow
            // so synchronous WM_DPICHANGED / WM_SIZE / WM_MOVE callbacks can
            // re-borrow (Windows DPI re-entrancy).
            cx.background_executor()
                .timer(Duration::from_millis(1))
                .await;

            let Some(this) = weak_self.upgrade() else {
                return;
            };
            let should_move = this.update(cx, |wm, _cx| {
                wm.visible && wm.hwnd == hwnd_isize && wm.topology_generation == generation
            });
            if !should_move || hwnd_isize == 0 {
                return;
            }

            use windows_sys::Win32::UI::WindowsAndMessaging::{
                SetWindowPos, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER,
            };
            let hwnd = hwnd_isize as *mut std::ffi::c_void;
            // SAFETY: `hwnd` is our own main window. SWP_NOACTIVATE keeps the
            // foreground app and SWP_NOSIZE preserves the GPUI-managed size —
            // only the position changes.
            unsafe {
                SetWindowPos(
                    hwnd,
                    std::ptr::null_mut(),
                    x,
                    y,
                    0,
                    0,
                    SWP_NOACTIVATE | SWP_NOSIZE | SWP_NOZORDER,
                );
            }
        }));
    }

    /// C4: after a topology change, re-apply the quick window's design bounds
    /// (`QUICK_WINDOW_WIDTH` × dynamic height) and, when its current bounds
    /// are off every remaining work area, migrate it through the C3 fallback
    /// chain. Uses the existing two-phase async positioning pattern
    /// (`position_quick_window_windows`), never a synchronous native call.
    #[cfg(target_os = "windows")]
    fn reapply_quick_window_on_topology_change(
        &mut self,
        snapshot: &monitor::MonitorSnapshot,
        generation: u64,
        cx: &mut Context<Self>,
    ) {
        use windows_sys::Win32::Foundation::RECT;
        use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
        use windows_sys::Win32::UI::WindowsAndMessaging::GetWindowRect;

        if self.quick_hwnd == 0 {
            return;
        }
        let quick_hwnd = self.quick_hwnd;
        let hwnd = quick_hwnd as *mut std::ffi::c_void;

        let mut rect = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        let bounds = if unsafe { GetWindowRect(hwnd, &mut rect) } != 0 {
            monitor::MonitorRect {
                x: rect.left,
                y: rect.top,
                width: rect.right - rect.left,
                height: rect.bottom - rect.top,
            }
        } else {
            log::warn!("monitor topology: GetWindowRect failed for quick window");
            return;
        };

        let quick_h = self.current_quick_height(cx);

        // Keep the current top-left when it still overlaps a remaining work
        // area; otherwise pick the C3 fallback target (cursor monitor →
        // primary → first remaining). No remaining monitor → keep position,
        // no positioning (04-spec §4).
        let (x, y) = if monitor::window_needs_migration(&bounds, &snapshot.work_areas()) {
            let cursor = monitor::get_cursor_pos();
            match monitor::pick_migration_target(&snapshot.monitors, cursor) {
                Some(target) => {
                    // Clamp the intended client size at the destination DPI;
                    // the old monitor's size can leave the popup off-screen.
                    let scale = monitor::get_scale_factor(target.x, target.y);
                    let pos = clamp_to_work_area(
                        bounds.x,
                        bounds.y,
                        (QUICK_WINDOW_WIDTH * scale) as i32,
                        (quick_h * scale) as i32,
                        &target,
                    );
                    log::info!(
                        "monitor topology: migrating quick window ({},{}) → ({},{})",
                        bounds.x,
                        bounds.y,
                        pos.0,
                        pos.1
                    );
                    pos
                }
                None => {
                    log::warn!(
                        "monitor topology: no remaining monitor work area; leaving quick window at ({},{})",
                        bounds.x,
                        bounds.y
                    );
                    return;
                }
            }
        } else {
            (bounds.x, bounds.y)
        };

        let target_sf = monitor::get_scale_factor(x, y);
        let quick_window = self.quick_window;
        self._quick_monitor_migration_task = Some(cx.spawn(async move |weak_self, cx| {
            // Yield until the poll update has released GPUI's AppCell borrow.
            cx.background_executor()
                .timer(Duration::from_millis(1))
                .await;

            let Some(this) = weak_self.upgrade() else {
                return;
            };
            let should_position = this.update(cx, |wm, _cx| {
                wm.quick_visible
                    && wm.quick_hwnd == quick_hwnd
                    && wm.topology_generation == generation
            });
            if !should_position || quick_hwnd == 0 {
                return;
            }

            // Phase 1: place with the window's current DPI so WM_DPICHANGED
            // can update GPUI before the final size compensation.
            let current_sf =
                unsafe { GetDpiForWindow(quick_hwnd as *mut std::ffi::c_void) } as f32 / 96.0;
            position_quick_window_windows(quick_hwnd, x, y, quick_h, current_sf, false);

            // Phase 2: enforce the target-monitor client size with the frame
            // insets measured after the DPI change (two-phase pattern).
            cx.background_executor()
                .timer(Duration::from_millis(1))
                .await;
            let should_finish = this.update(cx, |wm, _cx| {
                wm.quick_visible
                    && wm.quick_hwnd == quick_hwnd
                    && wm.topology_generation == generation
            });
            if !should_finish {
                return;
            }

            position_quick_window_windows(quick_hwnd, x, y, quick_h, target_sf, true);

            if let Some(handle) = quick_window {
                let _ = cx.update_window(handle, |_, window, _cx| window.refresh());
            }
        }));
    }

    /// Prepare for graceful shutdown: save geometry, flush WAL,
    /// release platform resources.
    fn prepare_shutdown(&mut self, cx: &mut Context<Self>) {
        #[cfg(target_os = "macos")]
        if let Some(state) = &self.main_compacted_state {
            // doc §4.4: never persist the compacted 1×1 geometry — reuse the
            // pre-compaction capture instead of re-reading the window.
            let (x, y, w, h) = state.saved_geometry;
            self.saved_x = x;
            self.saved_y = y;
            self.saved_w = w;
            self.saved_h = h;
        } else {
            self.capture_window_geometry(cx);
        }
        #[cfg(not(target_os = "macos"))]
        {
            self.capture_window_geometry(cx);
        }
        // Force a geometry flush on shutdown (bypasses the debounce).
        self.flush_geometry_now(cx);
        self.state.update(cx, |state, _cx| {
            if let Err(e) = state.db.checkpoint() {
                log::error!("WAL checkpoint failed (save geometry): {e}");
            }
        });
        self.shutdown(cx);
    }

    /// Fully quit the application.
    fn do_quit(&mut self, cx: &mut Context<Self>) {
        self.prepare_shutdown(cx);
        cx.quit();
    }

    /// Restart the application: flush, spawn new process, then quit.
    fn do_restart(&mut self, cx: &mut Context<Self>) {
        match clippi_core::core::settings::spawn_new_process() {
            Ok(()) => {
                self.prepare_shutdown(cx);
                cx.quit();
            }
            Err(e) => {
                log::warn!("Restart cancelled or failed: {e}");
                self.state.update(cx, |state, cx| {
                    state.show_warning_toast(I18nKey::ToastRestartFailed.text());
                    cx.notify();
                });
            }
        }
    }

    // --- Foreground detection ---

    /// Check if our own window is the current foreground window.
    /// Uses direct HWND comparison to avoid dependence on window title.
    fn is_self_foreground(&self) -> bool {
        #[cfg(target_os = "windows")]
        {
            use windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow;
            // SAFETY: `GetForegroundWindow` is a read-only query safe from any thread.
            self.hwnd != 0 && unsafe { GetForegroundWindow() } as isize == self.hwnd
        }
        #[cfg(not(target_os = "windows"))]
        {
            clippi_core::platform::blacklist::is_clippi_foreground()
        }
    }

    /// Whether any window owned by this process is the foreground window.
    ///
    /// Auto-hide must not read "focus moved to another Clippi window" — the tag
    /// sidebar, a native dialog, or a quick popup on platforms where it can take
    /// focus — as "the user left and the panel should close".
    fn is_own_window_foreground(&self) -> bool {
        if self.is_self_foreground() {
            return true;
        }
        #[cfg(target_os = "windows")]
        {
            use windows_sys::Win32::UI::WindowsAndMessaging::{
                GetForegroundWindow, GetWindowThreadProcessId,
            };
            // SAFETY: read-only Win32 queries on the current foreground window.
            unsafe {
                let fg = GetForegroundWindow();
                if fg.is_null() {
                    return false;
                }
                let mut pid = 0u32;
                GetWindowThreadProcessId(fg, &mut pid);
                pid == std::process::id()
            }
        }
        #[cfg(not(target_os = "windows"))]
        {
            clippi_core::platform::blacklist::is_clippi_foreground()
        }
    }

    /// Foreground window handle + owning application, for log diagnostics only.
    fn foreground_debug(&self) -> String {
        #[cfg(target_os = "windows")]
        {
            use windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow;
            // SAFETY: read-only query.
            let fg = unsafe { GetForegroundWindow() } as isize;
            let app = clippi_core::platform::focus::get_foreground_app_info()
                .map(|info| info.app_name)
                .unwrap_or_default();
            format!("0x{fg:X}/{app}")
        }
        #[cfg(not(target_os = "windows"))]
        {
            String::new()
        }
    }

    // --- Foreground tracking ---

    fn update_foreground_app_name(&mut self, cx: &mut Context<Self>) {
        use clippi_core::platform::focus::get_foreground_app_info;

        if self.is_self_foreground() {
            if let Ok(mut fg) = self.foreground_app_name.lock() {
                fg.clear();
            }
            // --- Keep the UI showing the last foreground app (don't clear AppState). ---
            return;
        }

        let Some(info) = get_foreground_app_info() else {
            return;
        };
        let app_changed = self
            .foreground_app_name
            .lock()
            .map(|mut foreground| {
                let changed = *foreground != info.app_name;
                if changed {
                    foreground.clone_from(&info.app_name);
                }
                changed
            })
            .unwrap_or(false);

        // Compare the complete payload, not just app name/title: a new process
        // with the same display name can still have a different icon.
        let state_changed = {
            let state = self.state.read(cx);
            state.foreground_app_name != info.app_name
                || state.foreground_window_title != info.window_title
                || state.foreground_app_icon_base64 != info.icon_base64
        };
        if !state_changed {
            return;
        }

        if app_changed {
            let _ = clippi_core::core::paths::cache_app_icon(&info.app_name, &info.icon_base64);
        }
        self.state.update(cx, move |state, _cx| {
            state.foreground_app_name = info.app_name;
            state.foreground_window_title = info.window_title;
            state.foreground_app_icon_base64 = info.icon_base64;
        });
    }

    // --- Position calculation ---

    fn calculate_position(&self) -> Option<(i32, i32)> {
        let (win_w, win_h) = self.effective_window_size();

        // Tray-triggered opens always use "remember" position — the cursor
        // is near the tray at the screen edge and center/follow look awkward.
        let mode = if self.tray_triggered {
            &PositionMode::Remember
        } else {
            &self.position_mode
        };

        match mode {
            PositionMode::Center => {
                let (cx, cy) = monitor::get_cursor_pos()?;
                let scale = monitor::get_scale_factor(cx, cy);
                self.calc_center((win_w * scale) as i32, (win_h * scale) as i32)
            }
            PositionMode::FollowMouse => {
                let (cx, cy) = monitor::get_cursor_pos()?;
                let scale = monitor::get_scale_factor(cx, cy);
                self.calc_follow_mouse(
                    (win_w * scale) as i32,
                    (win_h * scale) as i32,
                    (PANEL_OFFSET_X * scale) as i32,
                )
            }
            PositionMode::Remember => {
                if self.saved_w > 0.0
                    && self.saved_h > 0.0
                    && monitor::is_point_on_monitor(self.saved_x, self.saved_y)
                {
                    let scale = monitor::get_scale_factor(self.saved_x, self.saved_y);
                    self.calc_remember((win_w * scale) as i32, (win_h * scale) as i32)
                } else {
                    let (cx, cy) = monitor::get_cursor_pos()?;
                    let scale = monitor::get_scale_factor(cx, cy);
                    self.calc_center((win_w * scale) as i32, (win_h * scale) as i32)
                }
            }
        }
    }

    fn calc_center(&self, win_w: i32, win_h: i32) -> Option<(i32, i32)> {
        let (cx, cy) = monitor::get_cursor_pos()?;
        let area = monitor::get_monitor_work_area(cx, cy)?;
        let x = area.x + (area.width - win_w) / 2;
        let y = area.y + (area.height - win_h) / 2;
        Some((x, y))
    }

    fn calc_follow_mouse(&self, win_w: i32, win_h: i32, sidebar_offset: i32) -> Option<(i32, i32)> {
        let (cx, cy) = monitor::get_cursor_pos()?;
        let area = monitor::get_monitor_work_area(cx, cy)?;
        // --- Offset by sidebar width so the main panel aligns with the cursor ---
        Some(clamp_to_work_area(
            cx - sidebar_offset,
            cy,
            win_w,
            win_h,
            &area,
        ))
    }

    fn calc_remember(&self, win_w: i32, win_h: i32) -> Option<(i32, i32)> {
        let (sx, sy) = (self.saved_x, self.saved_y);
        if self.saved_w <= 0.0 || self.saved_h <= 0.0 {
            return None;
        }
        if !monitor::is_point_on_monitor(sx, sy) {
            return None;
        }
        let area = monitor::get_monitor_work_area(sx, sy)?;
        Some(clamp_to_work_area(sx, sy, win_w, win_h, &area))
    }

    fn effective_window_size(&self) -> (f32, f32) {
        let w = if self.saved_w > 0.0 {
            self.saved_w.max(DEFAULT_WINDOW_WIDTH)
        } else {
            DEFAULT_WINDOW_WIDTH
        };
        let h = if self.saved_h > 0.0 {
            self.saved_h.max(DEFAULT_WINDOW_HEIGHT)
        } else {
            DEFAULT_WINDOW_HEIGHT
        };
        (w, h)
    }

    fn is_suppressed(&self) -> bool {
        let now = Instant::now();
        self.native_dialogs.is_suppressed(now)
            || self
                .suppress_until
                .map(|until| now <= until)
                .unwrap_or(false)
    }

    /// Acquire before opening a native picker; keep the guard until it closes.
    /// No settings are changed or saved by this temporary suspension.
    pub fn suspend_auto_hide_for_dialog(&self) -> NativeDialogGuard {
        self.native_dialogs.suspend()
    }

    // --- Window operations (platform-specific) ---

    /// Show the window, calculate position, and bring it to foreground.
    ///
    /// When the window is already visible this only extends the suppress
    /// period and brings the window to foreground — it skips repositioning
    /// and item reload to avoid disrupting the current view.
    pub fn show_and_focus(&mut self, cx: &mut Context<Self>) {
        // 淡出途中被重新呼出：取消待执行的隐藏，让面板透明度回到 1。
        if self.closing_started.take().is_some() {
            self._close_task = None;
            cx.emit(WindowManagerEvent::WindowShown { fresh: false });
        }
        #[cfg(target_os = "windows")]
        if !self.visible {
            clippi_core::platform::focus_restore::capture();
        }
        // Sample immediately before taking focus; the event-driven record may
        // still refer to a tray window or the application behind a restored one.
        #[cfg(target_os = "windows")]
        clippi_core::platform::focus::sample_paste_target();
        if self.quick_visible {
            self.hide_quick_window(cx);
        }
        // Re-summoning the main panel retires the preview instead of stacking
        // two views of the same entry; focus then goes to the main window.
        if self.preview_window.is_some() {
            self.close_preview(false, cx);
        }
        // Armed at the state-bit flip *and* again once the window is really on
        // screen (`after_main_window_shown`). This first copy only has to cover
        // the sub-millisecond gap until the show task runs; keeping it also
        // stops `poll_focus` from auto-hiding a window whose show is in flight.
        self.suppress_until = Some(Instant::now() + Duration::from_millis(SUPPRESS_DURATION_MS));

        let was_already_visible = self.visible;
        self.visible = true;
        // 真实呼出：在 ShowWindow 之前就让视图把面板置为全透明，第一帧
        // 起就参与淡入，不会先闪一帧不透明内容。
        if !was_already_visible {
            cx.emit(WindowManagerEvent::WindowShown { fresh: true });
        }
        // A fresh summon starts a fresh focus-loss count.
        self.main_focus_lost_ticks = 0;
        self.main_foreground_since_show = false;
        // A summoning Alt+key hotkey is still holding Alt while the panel
        // appears, and the window takes that live modifier state in the moment
        // it gains focus. Gate the badges so the summoning gesture does not
        // light them up — and leave them stuck once its release is missed —
        // so only a fresh press on the focused panel reveals the hints.
        if !was_already_visible
            && self.state.read(cx).settings.alt_shortcuts_enabled
            && clippi_core::platform::hotkey::alt_is_down()
        {
            self.arm_alt_hint_gate(cx);
        }
        #[cfg(any(target_os = "windows", target_os = "macos"))]
        self.set_sidebar_allowed(self.sidebar_allowed);

        if was_already_visible {
            // --- Window is already open (e.g. user is in settings recording a ---
            // --- hotkey). Just bring to foreground without repositioning. ---
            #[cfg(target_os = "windows")]
            {
                use windows_sys::Win32::UI::WindowsAndMessaging::SetForegroundWindow;
                let hwnd = self.hwnd as *mut std::ffi::c_void;
                if !hwnd.is_null() {
                    unsafe { SetForegroundWindow(hwnd) };
                }
            }
            #[cfg(target_os = "macos")]
            {
                cx.activate(true);
                self.activate_macos_window();
            }
            cx.notify();
            return;
        }

        self.pinned = false;
        cx.emit(WindowManagerEvent::PinnedChanged(false));

        // Reset the source before loading, so the first visible frame uses all sources.
        let reset_source = self
            .state
            .update(cx, |state, _| state.reset_source_filter_for_show());
        if reset_source {
            cx.emit(WindowManagerEvent::ResetSourceFilter);
        }

        // `clear_search_on_show` empties the search box on the first frame
        // anyway, so drop the keyword BEFORE the reload: paying for the
        // (possibly slow) keyword scan and then discarding its result is what
        // made a summon take as long as the search did.
        if self.state.read(cx).settings.clear_search_on_show {
            self.state
                .update(cx, |state, _cx| state.clear_keyword_filters());
        }

        // When enabled, reset to clipboard history on every "show" action.
        // Skip when tray_triggered is true — those are directed navigations
        // (OpenSettings / OpenVersionSettings) that emit their own events after.
        // Read synchronously: `tray_triggered` is cleared as soon as this
        // function returns, so the spawned task must not look at it.
        let reset_to_clipboard =
            !self.tray_triggered && self.state.read(cx).settings.always_reset_to_clipboard;

        // NOTE: no `reload_items()` here. It used to run before the show task
        // was even spawned, so the panel could only appear after the whole scan.
        // It now runs in `after_main_window_shown()`, i.e. after `ShowWindow`.
        let keyword_active = self.state.read(cx).filters.has_keyword();
        if reset_to_clipboard {
            cx.emit(WindowManagerEvent::ResetToClipboard);
        }
        log::info!(
            "wm show begin hwnd=0x{:X} quick_visible={} keyword={} suppress_left_ms={} reset_clipboard={}",
            self.hwnd,
            self.quick_visible,
            keyword_active,
            self.suppress_remaining_ms(),
            reset_to_clipboard
        );

        #[cfg(target_os = "windows")]
        {
            let hwnd = self.hwnd;
            let position = self.calculate_position();
            self.main_show_pending = true;
            self._main_show_task = Some(cx.spawn(async move |weak_self, cx| {
                // Yield until the WindowManager update that handled the hotkey
                // or tray action has released GPUI's AppCell borrow.
                cx.background_executor().timer(Duration::from_millis(1)).await;

                let Some(this) = weak_self.upgrade() else {
                    return;
                };
                let proceed = this
                    .update(cx, |wm, _cx| {
                        if wm.hwnd == 0 {
                            log::info!("wm show aborted reason=hwnd_zero");
                            wm.main_show_pending = false;
                            return false;
                        }
                        if !(wm.visible && wm.hwnd == hwnd) {
                            log::info!(
                                "wm show aborted reason=state_changed visible={} hwnd=0x{:X} want=0x{hwnd:X}",
                                wm.visible,
                                wm.hwnd
                            );
                            wm.main_show_pending = false;
                            // Never leave the state bit claiming "visible" while
                            // this show never reached ShowWindow: the next hotkey
                            // press would be consumed as a toggle-hide.
                            wm.visible = false;
                            return false;
                        }
                        true
                    });
                if !proceed {
                    return;
                }

                use windows_sys::Win32::UI::WindowsAndMessaging::{
                    GetForegroundWindow, IsWindowVisible, SetForegroundWindow, SetWindowPos,
                    ShowWindow, HWND_TOP, SWP_NOACTIVATE, SWP_NOSIZE, SW_SHOW,
                };
                let raw = hwnd as *mut std::ffi::c_void;
                if let Some((x, y)) = position {
                    unsafe {
                        SetWindowPos(raw, HWND_TOP, x, y, 0, 0, SWP_NOACTIVATE | SWP_NOSIZE);
                    }
                }
                let (set_fg, is_visible, fg_self) = unsafe {
                    ShowWindow(raw, SW_SHOW);
                    // A launcher can supply STARTUPINFO(SW_HIDE), which Windows
                    // applies instead of the first ShowWindow argument. Retry
                    // only when the window is still hidden; subsequent calls
                    // honor SW_SHOW and do not require a second hotkey.
                    if IsWindowVisible(raw) == 0 {
                        ShowWindow(raw, SW_SHOW);
                    }
                    let is_visible = IsWindowVisible(raw) != 0;
                    let set_fg = is_visible && SetForegroundWindow(raw) != 0;
                    (
                        set_fg,
                        is_visible,
                        GetForegroundWindow() as isize == hwnd,
                    )
                };
                log::info!(
                    "wm show done hwnd=0x{hwnd:X} set_fg={set_fg} is_visible={is_visible} fg_self={fg_self}"
                );
                if !is_visible {
                    log::warn!("wm show failed: window is still hidden after retry");
                    this.update(cx, |wm, _cx| {
                        if wm.hwnd == hwnd {
                            wm.main_show_pending = false;
                            wm.visible = false;
                        }
                    });
                    return;
                }
                if !fg_self {
                    // The panel is on screen but another window kept the focus;
                    // retry the activation once before the first paint wait.
                    retry_main_window_activation(hwnd);
                }

                // Protect the freshly shown window while the first frame and the
                // reload are still to come, then give the message loop one turn
                // so WM_PAINT lands before the (possibly slow) reload blocks it.
                this.update(cx, |wm, _cx| {
                    wm.suppress_until =
                        Some(Instant::now() + Duration::from_millis(SUPPRESS_DURATION_MS));
                });
                cx.background_executor().timer(Duration::from_millis(1)).await;

                // Pixels are up: only now pay for the reload, and only after it
                // start the suppression window the panel is entitled to.
                this.update(cx, |wm, cx| wm.after_main_window_shown(cx));
            }));
        }

        #[cfg(target_os = "macos")]
        {
            // A hidden window is always left either compacted with its state
            // recorded, or at full size. The `is_some()` check covers the
            // former; `recover_lost_compaction_state` additionally claims a
            // window whose compaction state was dropped but whose surface is
            // still 1×1, which would otherwise be shown at 1×1. It only reports
            // success once a usable restore target exists — entering the restore
            // without one would leave the window unshown.
            if self.main_compacted_state.is_some() || self.recover_lost_compaction_state() {
                // Restore the full size before making the window visible to
                // avoid a 1×1 flash (doc §3.3).
                self.restore_main_macos_window(cx);
            } else {
                // Position and order front from a task, the way the Windows
                // branch below and `show_quick_macos_window_deferred` do: the
                // move has to happen outside the app borrow this update holds
                // (see `position_ns_window`), and deferring both steps together
                // keeps the window from appearing at the stale position first.
                let position = self.calculate_position();
                let ns_window = self.ns_window;
                self.main_show_pending = true;
                self._main_show_task = Some(cx.spawn(async move |weak_self, cx| {
                    // Yield until the WindowManager update that handled the
                    // hotkey or tray action has released GPUI's app borrow.
                    cx.background_executor()
                        .timer(Duration::from_millis(1))
                        .await;

                    let Some(this) = weak_self.upgrade() else {
                        return;
                    };
                    let proceed = this.update(cx, |wm, _cx| {
                        if ns_window == 0 {
                            log::info!("wm show aborted reason=ns_window_zero");
                            wm.main_show_pending = false;
                            return false;
                        }
                        if !(wm.visible && wm.ns_window == ns_window) {
                            log::info!(
                                "wm show aborted reason=state_changed visible={}",
                                wm.visible
                            );
                            wm.main_show_pending = false;
                            // See the Windows branch: never keep a "visible"
                            // state bit for a window that was not ordered front.
                            wm.visible = false;
                            return false;
                        }
                        true
                    });
                    if !proceed {
                        return;
                    }
                    if let Some((x, y)) = position {
                        WindowManager::position_ns_window(ns_window, x, y);
                    }
                    // The app must be active before ordering front, otherwise
                    // keyboard events keep going to the previous app (doc §3.3).
                    cx.update(|cx| cx.activate(true));
                    WindowManager::activate_ns_window(ns_window);
                    // Same two-step as the Windows branch: protect the window,
                    // let the first frame land, then reload.
                    this.update(cx, |wm, _cx| {
                        wm.suppress_until =
                            Some(Instant::now() + Duration::from_millis(SUPPRESS_DURATION_MS));
                    });
                    cx.background_executor()
                        .timer(Duration::from_millis(1))
                        .await;
                    this.update(cx, |wm, cx| wm.after_main_window_shown(cx));
                }));
            }
        }

        cx.notify();
    }

    /// Finish a fresh show once the window is actually on screen.
    ///
    /// Everything here used to run *before* the window was shown, which made the
    /// panel wait for the whole (possibly slow) item reload and burned the
    /// suppression window before the window existed. Called by the show task
    /// after `ShowWindow` on Windows and after the window is ordered front on
    /// macOS.
    fn after_main_window_shown(&mut self, cx: &mut Context<Self>) {
        let started = Instant::now();
        self.state.update(cx, |state, _cx| state.reload_items());
        let elapsed = started.elapsed();
        // The suppression window starts *after* the reload: the reload runs on
        // the UI thread, so nothing can consult the window while it happens, and
        // a press buffered during it must not toggle the panel off the moment it
        // becomes usable.
        self.suppress_until = Some(Instant::now() + Duration::from_millis(SUPPRESS_DURATION_MS));
        // A refused activation is not a focus loss: auto-hide stays disarmed
        // until the panel has actually held the foreground (`poll_focus`).
        self.main_foreground_since_show = self.is_own_window_foreground();
        if !self.main_foreground_since_show {
            log::info!(
                "wm show not foreground; auto-hide disarmed until the panel gains focus fg_self=false"
            );
        }
        self.main_show_pending = false;

        let (items, keyword) = {
            let state = self.state.read(cx);
            (state.items.len(), state.filters.has_keyword())
        };
        log::info!(
            "wm reload after show ms={} items={items} keyword={keyword} visible={} quick_visible={}",
            elapsed.as_millis(),
            self.visible,
            self.quick_visible
        );

        cx.emit(WindowManagerEvent::ClipboardChanged);
    }

    pub fn show_warning_toast(&self, message: impl Into<String>, cx: &mut Context<Self>) {
        self.state.update(cx, |state, cx| {
            state.show_warning_toast(message);
            cx.notify();
        });
    }

    /// Initialise the hotkey listener after GPUI has finished its first render.
    ///
    /// Creating the hotkey during `WindowManager::new()` (inside the `open_window`
    /// callback) registers the OS-level hotkey BEFORE GPUI's input/IME pipeline is
    /// ready. If the user presses the hotkey immediately the resulting `show_and_focus`
    /// shows the window with a non-functional text input pipeline.
    ///
    /// Deferring hotkey creation to after the first frame ensures the input pipeline
    /// is ready before the first `show_and_focus` can be triggered.
    pub fn init_hotkey(&mut self, cx: &mut Context<Self>) {
        let hotkey_str = self.state.read(cx).settings.hotkey.clone();
        let enabled = self.state.read(cx).settings.quick_hotkey_enabled;
        let quick_hotkey_str = if enabled {
            self.state.read(cx).settings.quick_hotkey.clone()
        } else {
            String::new()
        };
        let win_v_opens_quick = self.state.read(cx).settings.win_v_opens_quick_window;
        self.hotkey = match create_hotkey_listener(&hotkey_str, &quick_hotkey_str) {
            Ok(mut hk) => {
                hk.set_win_v_opens_quick_window(win_v_opens_quick);
                // If a fallback was used, persist the new hotkey and notify the user.
                if hk.main_fallback_used() {
                    let actual = hk.actual_main_hotkey().to_string();
                    let configured_display = hotkey_display(&hotkey_str);
                    let actual_display = hotkey_display(&actual);
                    self.state.update(cx, |state, _cx| {
                        state.settings.hotkey = actual.clone();
                        state.settings.save();
                        state.toast_message = Some(
                            I18nKey::HotkeyFallbackToast
                                .fmt(&[&configured_display, &actual_display]),
                        );
                        state.toast_is_warning = true;
                    });
                }
                if hk.quick_fallback_used() {
                    let actual = hk.actual_quick_hotkey().to_string();
                    let configured_display = hotkey_display(&quick_hotkey_str);
                    let actual_display = hotkey_display(&actual);
                    self.state.update(cx, |state, _cx| {
                        state.settings.quick_hotkey = actual.clone();
                        state.settings.save();
                        state.toast_message = Some(
                            I18nKey::HotkeyFallbackToast
                                .fmt(&[&configured_display, &actual_display]),
                        );
                        state.toast_is_warning = true;
                    });
                }
                Some(hk)
            }
            Err(e) => {
                log::error!("Failed to create hotkey listener: {e}");
                None
            }
        };
        // Reload custom hotkeys from persisted state.
        if let Some(ref mut hk) = self.hotkey {
            let state = self.state.read(cx);
            let item_hotkeys = state.db.get_all_custom_item_hotkeys().unwrap_or_else(|e| {
                log::error!("Failed to load custom item hotkeys: {e}");
                Vec::new()
            });
            let latest_hotkeys: Vec<(usize, String)> = state
                .settings
                .latest_hotkeys
                .iter()
                .enumerate()
                .filter(|(_, e)| !e.hotkey.is_empty())
                .map(|(i, e)| (i, e.hotkey.clone()))
                .collect();
            hk.reload_custom_hotkeys(&item_hotkeys, &latest_hotkeys);
        }

        // Register the paste-plain hotkey from persisted settings
        // (empty = disabled; spec §2.1/§2.3). Conflicts surface as a toast and
        // leave the hotkey unregistered — the existing registered hotkeys are
        // never disturbed (spec §6.3).
        self.reload_paste_plain_hotkey(cx);

        // After fallback hotkey is registered, attempt Win+V takeover if enabled.
        self.init_win_v_takeover(cx);

        log::info!(
            "startup: hotkeys ready at +{}ms listener={} main={:?} quick_enabled={}",
            crate::startup_ms(),
            self.hotkey.is_some(),
            hotkey_str,
            enabled
        );
    }

    // ── Win+V takeover (Windows only) ──

    /// Try to apply the Win+V takeover after the fallback hotkey is already
    /// registered.  Called from `init_hotkey()` at startup and from the
    /// enable/recheck flows.
    #[cfg(target_os = "windows")]
    fn init_win_v_takeover(&mut self, cx: &mut Context<Self>) {
        let replace = self.state.read(cx).settings.replace_system_win_v;
        if !replace {
            self.win_v_takeover_status = WinVTakeoverStatus::Disabled;
            return;
        }

        match windows_hotkeys::inspect_win_v_registry() {
            Ok(snapshot) => {
                if !snapshot.win_v_disabled {
                    self.win_v_takeover_status = WinVTakeoverStatus::RegistryUpdateRequired;
                    return;
                }
            }
            Err(e) => {
                log::warn!("Failed to read Win+V registry state: {e}");
                self.win_v_takeover_status = WinVTakeoverStatus::RegistryError;
                return;
            }
        }

        // Registry has V — try to register Win+V as an independent binding.
        // The user's own main hotkey is never touched by the takeover.
        if let Some(ref mut hk) = self.hotkey {
            match hk.set_win_v_takeover(true) {
                Ok(()) => {
                    log::info!("Win+V takeover: registered successfully");
                    self.win_v_takeover_status = WinVTakeoverStatus::Active;
                }
                Err(e) => {
                    log::warn!("Win+V takeover: register failed: {e}");
                    self.win_v_takeover_status = WinVTakeoverStatus::HotkeyUnavailable;
                }
            }
        } else {
            // Hotkey listener not available — cannot register anything.
            self.win_v_takeover_status = WinVTakeoverStatus::HotkeyUnavailable;
        }
    }

    /// Enable Win+V takeover: write registry, persist setting, try to register.
    #[cfg(target_os = "windows")]
    pub fn enable_win_v_takeover(&mut self, cx: &mut Context<Self>) -> Result<(), String> {
        let mutation = windows_hotkeys::configure_win_v_takeover()?;
        log::info!("Win+V takeover enable: {mutation}");

        self.state.update(cx, |state, _cx| {
            state.settings.replace_system_win_v = true;
            state.settings.save();
        });

        // Register Win+V alongside the existing hotkeys; the configured main
        // hotkey keeps working regardless of the outcome.
        if let Some(ref mut hk) = self.hotkey {
            match hk.set_win_v_takeover(true) {
                Ok(()) => {
                    self.win_v_takeover_status = WinVTakeoverStatus::Active;
                }
                Err(_) => {
                    self.win_v_takeover_status = WinVTakeoverStatus::HotkeyUnavailable;
                }
            }
        } else {
            self.win_v_takeover_status = WinVTakeoverStatus::HotkeyUnavailable;
        }
        cx.notify();
        Ok(())
    }

    /// Disable Win+V takeover: drop the independent binding, then clean up the
    /// registry.
    ///
    /// Uses a commit/rollback strategy for the registry half:
    /// 1. Unregister the takeover binding (the user's hotkey is untouched).
    /// 2. Clean up the registry.
    /// 3. If registry cleanup fails, re-register the takeover binding.
    /// 4. Only persist the setting change after the registry step succeeds.
    #[cfg(target_os = "windows")]
    pub fn disable_win_v_takeover(&mut self, cx: &mut Context<Self>) -> Result<(), String> {
        // Step 1: stop the takeover binding only; main/quick/etc. stay as-is.
        if let Some(ref mut hk) = self.hotkey {
            let _ = hk.set_win_v_takeover(false);
        }

        // Step 2: Clean up registry.
        match windows_hotkeys::restore_win_v_if_managed() {
            Ok(mutation) => {
                log::info!("Win+V takeover disable: {mutation}");
            }
            Err(e) => {
                log::error!("Win+V takeover: registry cleanup failed: {e}");
                // Rollback: re-register Win+V, keep the takeover enabled.
                let restored = if let Some(ref mut hk) = self.hotkey {
                    match hk.set_win_v_takeover(true) {
                        Ok(()) => true,
                        Err(re) => {
                            log::error!("Win+V takeover: rollback also failed ({re})");
                            false
                        }
                    }
                } else {
                    false
                };
                self.win_v_takeover_status = if restored {
                    WinVTakeoverStatus::Active
                } else {
                    WinVTakeoverStatus::HotkeyUnavailable
                };
                cx.notify();
                return Err(format!("Registry cleanup failed; Win+V kept: {e}"));
            }
        }

        // Step 3: All good — persist the setting change.
        self.state.update(cx, |state, _cx| {
            state.settings.replace_system_win_v = false;
            state.settings.save();
        });

        self.win_v_takeover_status = WinVTakeoverStatus::Disabled;
        cx.notify();
        Ok(())
    }

    /// Get the current Win+V takeover status.
    pub fn win_v_takeover_status(&self) -> WinVTakeoverStatus {
        self.win_v_takeover_status
    }

    /// 切换 Win+V 的目标窗口。只更新路由偏好，不重新注册任何绑定；
    /// 下一次按键即按新目标分发。
    pub fn set_win_v_opens_quick_window(&mut self, quick: bool) {
        if let Some(ref mut hk) = self.hotkey {
            hk.set_win_v_opens_quick_window(quick);
        }
    }

    #[cfg(not(target_os = "windows"))]
    pub fn enable_win_v_takeover(&mut self, _cx: &mut Context<Self>) -> Result<(), String> {
        Err("Win+V takeover is only available on Windows".into())
    }

    #[cfg(not(target_os = "windows"))]
    pub fn disable_win_v_takeover(&mut self, _cx: &mut Context<Self>) -> Result<(), String> {
        Err("Win+V takeover is only available on Windows".into())
    }

    /// Re-check the registry and try to register Win+V (user-triggered).
    #[cfg(target_os = "windows")]
    pub fn recheck_win_v_takeover(&mut self, cx: &mut Context<Self>) {
        match windows_hotkeys::inspect_win_v_registry() {
            Ok(snapshot) => {
                if !snapshot.win_v_disabled {
                    self.win_v_takeover_status = WinVTakeoverStatus::RegistryUpdateRequired;
                    cx.notify();
                    return;
                }
            }
            Err(e) => {
                log::warn!("Win+V recheck: registry read failed: {e}");
                self.win_v_takeover_status = WinVTakeoverStatus::RegistryError;
                cx.notify();
                return;
            }
        }

        if let Some(ref mut hk) = self.hotkey {
            match hk.set_win_v_takeover(true) {
                Ok(()) => {
                    log::info!("Win+V recheck: registered successfully");
                    self.win_v_takeover_status = WinVTakeoverStatus::Active;
                }
                Err(_) => {
                    self.win_v_takeover_status = WinVTakeoverStatus::HotkeyUnavailable;
                }
            }
        }
        cx.notify();
    }

    #[cfg(not(target_os = "windows"))]
    pub fn recheck_win_v_takeover(&mut self, _cx: &mut Context<Self>) {}

    /// Periodic registry re-check (called from 200 ms poll loop, throttled to 30 s).
    ///
    /// Entry condition is based on the persisted toggle, not the current runtime
    /// status, so that `RegistryUpdateRequired` and `RegistryError` also
    /// participate in automatic recovery.
    #[cfg(target_os = "windows")]
    fn periodic_win_v_recheck(&mut self, cx: &mut Context<Self>) {
        if !self.state.read(cx).settings.replace_system_win_v {
            return;
        }

        let now = Instant::now();
        if let Some(last) = self.last_win_v_recheck {
            if now.duration_since(last) < Duration::from_secs(30) {
                return;
            }
        }
        self.last_win_v_recheck = Some(now);

        match windows_hotkeys::inspect_win_v_registry() {
            Ok(snapshot) => {
                if !snapshot.win_v_disabled {
                    // V missing — Windows owns Win+V again. Drop only the
                    // takeover binding; the user's main hotkey was never moved.
                    if self.win_v_takeover_status == WinVTakeoverStatus::Active {
                        log::warn!(
                            "Win+V periodic: V removed from DisabledHotkeys; dropping takeover binding"
                        );
                        if let Some(ref mut hk) = self.hotkey {
                            let _ = hk.set_win_v_takeover(false);
                        }
                    }
                    self.win_v_takeover_status = WinVTakeoverStatus::RegistryUpdateRequired;
                    cx.notify();
                    return;
                }

                // V is present — attempt registration if not already Active.
                if self.win_v_takeover_status != WinVTakeoverStatus::Active {
                    if let Some(ref mut hk) = self.hotkey {
                        match hk.set_win_v_takeover(true) {
                            Ok(()) => {
                                log::info!("Win+V periodic: registered successfully");
                                self.win_v_takeover_status = WinVTakeoverStatus::Active;
                                cx.notify();
                            }
                            Err(_) => {
                                self.win_v_takeover_status = WinVTakeoverStatus::HotkeyUnavailable;
                                cx.notify();
                            }
                        }
                    } else {
                        self.win_v_takeover_status = WinVTakeoverStatus::HotkeyUnavailable;
                        cx.notify();
                    }
                }
            }
            Err(e) => {
                log::warn!("Win+V periodic: registry read failed: {e}");
                if self.win_v_takeover_status != WinVTakeoverStatus::RegistryError {
                    self.win_v_takeover_status = WinVTakeoverStatus::RegistryError;
                    cx.notify();
                }
            }
        }
    }

    /// Stubs for non-Windows platforms.
    #[cfg(not(target_os = "windows"))]
    fn init_win_v_takeover(&mut self, _cx: &mut Context<Self>) {
        self.win_v_takeover_status = WinVTakeoverStatus::Disabled;
    }

    /// Release memory without changing window visibility.
    ///
    /// Used when the window starts hidden (silent_start via
    /// `WindowOptions { show: false }`) and on hide — drops the in-memory
    /// items list, releases UI image caches, checkpoints the WAL, and trims
    /// the process working set.
    ///
    /// Cleanup order matters: live objects (items, image caches) must be
    /// dropped *before* the working-set trim runs, otherwise the pages cannot be
    /// returned. Subscribers release their objects synchronously on
    /// `ReleaseUiResources`, and the trim runs at the end of the background
    /// checkpoint — after the SQLite page cache is gone too.
    ///
    /// With macOS surface compaction the compaction confirmation task runs a
    /// *second* trim strictly after the hidden window's renderer has
    /// processed the 1×1 resize (doc §3.5, `compact_main_macos_window` /
    /// `compact_quick_macos_window`). Both are idempotent hints.
    ///
    /// `trim_working_set` controls the last step: the OS working-set trim is
    /// what brings Task Manager back down to a few MB after the panel is
    /// closed, but doing it during the silent-start release forces every page of
    /// the binary to be faulted back in by the first summon (much worse on a
    /// large debug build), so startup skips it and hide keeps it.
    pub fn release_memory(&mut self, trim_working_set: bool, cx: &mut Context<Self>) {
        let started = Instant::now();
        self.state.update(cx, |state, _cx| state.clear_items());
        // Synchronously release list items + image caches in subscribers.
        cx.emit(WindowManagerEvent::ReleaseUiResources);
        // The WAL checkpoint is off the UI thread: `wal_checkpoint(TRUNCATE)`
        // waits for every reader and touches the disk, which turned hide (and
        // the silent-start release) into multi-second freezes in a user log.
        // The working-set trim runs on that same background thread after the
        // checkpoint, so it cannot race a still-open SQLite page cache.
        let db_path = self
            .state
            .read(cx)
            .settings
            .resolve_db_path()
            .to_string_lossy()
            .into_owned();
        clippi_core::core::db::Database::spawn_background_checkpoint(
            &db_path,
            "release_memory",
            trim_working_set,
        );
        log::info!(
            "wm release memory ms={} trim={trim_working_set} at=+{}ms",
            started.elapsed().as_millis(),
            crate::startup_ms()
        );
    }

    /// Hide the window to background — does NOT exit the process.
    pub fn hide(&mut self, cx: &mut Context<Self>) {
        self.hide_with_reason("external", cx);
    }

    /// Hide the window and record why.
    ///
    /// With the window-transition preference on, this first asks the panel to
    /// fade out and defers the real hide by [`clippi_core::platform::window_motion::fade_out`];
    /// `quick_switch` stays synchronous because the quick window takes over at
    /// once. Every hide runs a synchronous WAL checkpoint and a settings write,
    /// so a slow hide is itself worth seeing in a user's log.
    pub fn hide_with_reason(&mut self, reason: &str, cx: &mut Context<Self>) {
        // The flyout is a separate native window, so it has to leave at the
        // first hide request rather than fade with the main panel.
        self.hide_preview_flyout(cx);
        // 已经在淡出：后来的隐藏请求不重复触发，也不打断当前淡出。快速粘贴
        // 窗接管时必须立即让位——主窗与快速窗不允许同时可见。
        if self.closing_started.is_some() {
            if reason == "quick_switch" {
                self.closing_started = None;
                self._close_task = None;
                self.hide_now("quick_switch", cx);
            }
            return;
        }
        // 快速粘贴窗接管时保持同步隐藏；窗口本就不可见时也没有可淡出的内容。
        // 呼出任务还在途时同样不做淡出：取消呼出会在屏幕外放一次透明度动画。
        let can_fade = reason != "quick_switch"
            && self.visible
            && !self.main_show_pending
            && clippi_core::platform::window_motion::enabled();
        if !can_fade {
            self.hide_now(reason, cx);
            return;
        }
        self.closing_started = Some(Instant::now());
        log::info!("wm hide fade begin reason={reason}");
        cx.emit(WindowManagerEvent::WindowHiding);
        let reason = reason.to_owned();
        let wait = clippi_core::platform::window_motion::fade_out();
        self._close_task = Some(cx.spawn(async move |weak_self, cx| {
            cx.background_executor().timer(wait).await;
            let Some(this) = weak_self.upgrade() else {
                return;
            };
            this.update(cx, |wm, cx| {
                // A show during the fade cleared the flag and cancelled this
                // task; only a still-pending hide reaches the real one.
                if wm.closing_started.take().is_some() {
                    wm.hide_now(&reason, cx);
                }
            });
        }));
    }

    /// The real hide: everything `hide_with_reason` used to do in one go.
    fn hide_now(&mut self, reason: &str, cx: &mut Context<Self>) {
        self.closing_started = None;
        self.hide_preview_flyout(cx);
        #[cfg(target_os = "windows")]
        clippi_core::platform::focus_restore::clear();
        let started = Instant::now();
        let (keyword_active, items_before) = {
            let state = self.state.read(cx);
            (state.filters.has_keyword(), state.items.len())
        };
        log::info!(
            "wm hide begin reason={reason} visible={} quick_visible={} show_pending={} show_task_set={} suppressed={} fg_self={} fg_own={} fg={} keyword={keyword_active} items={items_before}",
            self.visible,
            self.quick_visible,
            self.main_show_pending,
            self._main_show_task.is_some(),
            self.is_suppressed(),
            self.is_self_foreground(),
            self.is_own_window_foreground(),
            self.foreground_debug()
        );

        #[cfg(any(target_os = "windows", target_os = "macos"))]
        if let Some(attachment) = &self.sidebar_attachment {
            attachment.set_enabled(false);
        }
        self.cancel_active_hotkey_recording(cx);
        self._main_show_task = None;
        #[cfg(target_os = "windows")]
        {
            self._main_monitor_migration_task = None;
        }
        #[cfg(target_os = "macos")]
        {
            self._main_restore_task = None;
        }
        // The task above is cancelled, so no post-show work can run for it.
        self.main_show_pending = false;
        if self.quick_visible {
            self.hide_quick_window(cx);
        }
        // The preview belongs to the main panel: hiding the panel must take
        // the preview with it. `false` keeps focus where the user left it.
        if self.preview_window.is_some() {
            self.close_preview(false, cx);
        }
        // The hidden window stops receiving key events, so an Alt held at
        // hide time would otherwise leave the badge state stuck on next show.
        // The hint transitions are keyed by a generation that also moves on
        // here: no frame is rendered after this point, so without a fresh key
        // the next show would first paint whatever hint was frozen mid-fade
        // and only then animate it away.
        self.state.update(cx, |state, _cx| {
            state.set_alt_pressed(false);
            state.alt_hint_generation = state.alt_hint_generation.wrapping_add(1);
        });
        self.dismiss_ui(cx);
        let release_started = Instant::now();
        self.release_memory(true, cx);
        let release_ms = release_started.elapsed().as_millis();
        cx.emit(WindowManagerEvent::WindowHidden);

        #[cfg(target_os = "windows")]
        {
            use windows_sys::Win32::UI::WindowsAndMessaging::{ShowWindow, SW_HIDE};

            let hwnd = self.hwnd as *mut std::ffi::c_void;

            // --- Save position in Remember mode ---
            if self.position_mode == PositionMode::Remember && !hwnd.is_null() {
                use windows_sys::Win32::Foundation::POINT;
                use windows_sys::Win32::Graphics::Gdi::ClientToScreen;
                let mut pt = POINT { x: 0, y: 0 };
                // SAFETY: HWND is our own window. `ClientToScreen` translates
                // the client-origin to screen coordinates, writing into a
                // stack-allocated POINT.
                unsafe {
                    ClientToScreen(hwnd, &mut pt);
                }
                self.saved_x = pt.x;
                self.saved_y = pt.y;
            }

            if !hwnd.is_null() {
                // SAFETY: HWND is our own window. `ShowWindow(SW_HIDE)` hides it.
                unsafe { ShowWindow(hwnd, SW_HIDE) };
            }
        }

        #[cfg(target_os = "macos")]
        {
            // Cancel any in-flight restore so it cannot order the window
            // front after this hide (doc §4.1).
            self._main_restore_task = None;
            self.capture_window_geometry(cx);
            self.hide_macos_window();
            if MACOS_SURFACE_COMPACTION_ENABLED && !self.macos_compaction_disabled {
                self.compact_main_macos_window(cx);
            }
        }

        self.visible = false;
        self.main_focus_lost_ticks = 0;
        self.main_foreground_since_show = false;
        // Persist the final geometry immediately on hide (bypass debounce).
        let geometry_started = Instant::now();
        self.flush_geometry_now(cx);
        let geometry_ms = geometry_started.elapsed().as_millis();
        log::info!(
            "wm hide done reason={reason} ms={} release_ms={release_ms} geometry_ms={geometry_ms} items_after={}",
            started.elapsed().as_millis(),
            self.state.read(cx).items.len()
        );
    }

    fn show_quick_window(&mut self, cx: &mut Context<Self>) {
        #[cfg(target_os = "windows")]
        clippi_core::platform::focus_restore::cancel();
        #[cfg(target_os = "windows")]
        if self.quick_hwnd == 0 {
            return;
        }
        let Some(view) = self.quick_view.clone() else {
            return;
        };

        let switching_from_main = self.visible;

        // Main and quick window are never shown simultaneously.
        if switching_from_main {
            self.hide_with_reason("quick_switch", cx);
            // Windows chooses the successor when the main window hides. The
            // quick popup must not force-activate even a remembered paste target:
            // it may be stale or may own a transient launcher/search panel.
            #[cfg(target_os = "macos")]
            clippi_core::platform::paste::restore_paste_target();
        }

        // Sample the application the user was working in: the popup never
        // takes focus, so this is the window the paste has to land in.
        #[cfg(target_os = "windows")]
        clippi_core::platform::focus::sample_paste_target();

        self.state.update(cx, |state, cx| {
            // Announce the popup before rebuilding its page: with this flag set,
            // `reload_items()` still keeps the popup's own page current (see
            // `AppState::reload_items`), and while the popup is hidden that
            // second query is skipped.
            state.set_quick_window_visible(true);
            state.reset_quick_source_filter_for_show();
            state.reload_quick_items();
            cx.notify();
        });
        view.update(cx, |view, cx| view.reset_for_show(cx));
        self.quick_visible = true;
        self.quick_mouse_down = Self::mouse_buttons_down();
        // Debounce: prevent click-outside and hotkey toggle hides briefly after
        // show. This absorbs double hotkey events and lets async positioning
        // complete before the window is dismissible.
        self.quick_suppress_until = Some(Instant::now() + Duration::from_millis(400));
        // Auto-focus search reaches the popup too: the setting puts the search
        // box into its text-entry state as soon as the popup is up, so the user
        // never has to click it — and the click that would dismiss a launcher
        // palette underneath is never made. Unlike a focus hand-over this needs
        // nothing on screen and no retry: the keys come from the keyboard hook.
        if self.state.read(cx).settings.auto_focus_search {
            view.update(cx, |view, cx| view.activate_search(cx));
        }

        // Route keystrokes to the popup for this session. The hook claims the
        // keys the popup owns (navigation, paste, search text) and lets other
        // shortcuts through. Windows also passes through active IME composition.
        #[cfg(target_os = "windows")]
        {
            // Windows removes a low-level hook that overruns
            // `LowLevelHooksTimeout` without telling the process; the popup
            // then keeps painting and the mouse keeps working while arrows and
            // search are dead for the rest of the session. Reinstall per
            // session so that state cannot outlive one popup.
            if let Err(error) = keyboard_hook::refresh() {
                log::warn!("quick paste keyboard hook unavailable: {error}");
            }
        }
        #[cfg(target_os = "macos")]
        if !keyboard_hook::is_available() {
            if let Err(error) = keyboard_hook::install() {
                log::warn!("quick paste keyboard hook unavailable: {error}");
            }
        }
        let hook_available = keyboard_hook::is_available();
        // Do not register the fallback global navigation keys when the hook is
        // active: they can consume keys the hook deliberately passes to an IME.
        if let Some(ref mut hotkey) = self.hotkey {
            hotkey.set_quick_actions_enabled(!hook_available);
        }
        if hook_available {
            self.update_quick_type_shortcuts(cx);
            keyboard_hook::set_enabled(true);
        }

        // Compute dynamic window height based on visible bars (C4: semantics
        // of QUICK_WINDOW_WIDTH × calc_quick_window_height unchanged).
        let quick_h = self.current_quick_height(cx);

        // Positioning priority: Caret (Path A/B) → Cursor (Path D) → C3
        // fallback chain (issue-75 C4). Never fall back to window-centered
        // positioning — the window must follow the text caret or the mouse.
        // On Windows the terminal fallback resolves a deterministic position
        // from a fresh monitor snapshot; when no remaining monitor yields a
        // valid target the quick window stays hidden (04-spec §4 — never
        // (0,0)). macOS uses the same work-area fallback in logical points.
        let Some((x, y)) = self.calculate_quick_position(quick_h).or_else(|| {
            #[cfg(any(target_os = "windows", target_os = "macos"))]
            {
                self.quick_position_c3_fallback(quick_h)
            }
            #[cfg(not(any(target_os = "windows", target_os = "macos")))]
            {
                let (cx, cy) = monitor::get_cursor_pos().unwrap_or((0, 0));
                log::debug!(
                    "show_quick_window: positioning fallback, raw cursor=({},{})",
                    cx,
                    cy
                );
                Some((cx, cy))
            }
        }) else {
            log::warn!(
                "show_quick_window: no valid monitor for positioning (C4 fallback chain exhausted); keeping quick window hidden"
            );
            self.quick_suppress_until = None;
            self.hide_quick_window(cx);
            return;
        };

        #[cfg(target_os = "macos")]
        {
            if self.quick_compacted_state.is_some() {
                // Restore the minimum size and dynamic height, then confirm
                // the resize before ordering front (doc §3.4).
                self.restore_quick_macos_window(x, y, quick_h, cx);
            } else {
                // The popup can still be hidden-sized here (compaction
                // explicitly disabled, or a restore that failed to confirm).
                // Defect #87: applying the frame synchronously re-enters GPUI
                // from `setFrameSize:` while this update holds the app borrow,
                // so the resize callback is dropped and GPUI's viewport stays
                // 1×1 — the popup then paints only its outline. Reuse the same
                // deferred, confirm-before-show path as the compacted case.
                self.show_quick_macos_window_deferred(x, y, quick_h, cx);
            }
        }

        #[cfg(not(target_os = "windows"))]
        if let Some(handle) = self.quick_window {
            let _ = cx.update_window(handle, |_view, window, _cx| window.refresh());
        }

        // Start fast poll for responsive keyboard navigation.
        self.start_quick_poll(cx);

        #[cfg(target_os = "windows")]
        {
            use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;

            let quick_hwnd = self.quick_hwnd;
            let quick_window = self.quick_window;
            let target_sf = monitor::get_scale_factor(x, y);
            self._quick_position_task = Some(cx.spawn(async move |weak_self, cx| {
                // Yield until the WindowManager update that handled the hotkey
                // has released GPUI's AppCell borrow.
                cx.background_executor()
                    .timer(Duration::from_millis(1))
                    .await;

                let Some(this) = weak_self.upgrade() else {
                    return;
                };
                let should_position = this.update(cx, |wm, _cx| {
                    wm.quick_visible && wm.quick_hwnd == quick_hwnd
                });
                if !should_position || quick_hwnd == 0 {
                    return;
                }

                let hwnd = quick_hwnd as *mut std::ffi::c_void;
                let current_sf = unsafe { GetDpiForWindow(hwnd) } as f32 / 96.0;
                position_quick_window_windows(quick_hwnd, x, y, quick_h, current_sf, false);

                // Let WM_DPICHANGED update GPUI before measuring the new frame
                // insets and enforcing the final target-monitor client size.
                cx.background_executor()
                    .timer(Duration::from_millis(1))
                    .await;
                let should_finish = this.update(cx, |wm, _cx| {
                    wm.quick_visible && wm.quick_hwnd == quick_hwnd
                });
                if !should_finish {
                    return;
                }

                position_quick_window_windows(quick_hwnd, x, y, quick_h, target_sf, true);

                if let Some(handle) = quick_window {
                    let _ = cx.update_window(handle, |_, window, _cx| window.refresh());
                }
            }));
        }
    }

    fn hide_quick_window(&mut self, cx: &mut Context<Self>) {
        if !self.visible {
            self.cancel_active_hotkey_recording(cx);
        }
        // The popup is hidden from here on, so `reload_items()` may skip
        // rebuilding its page until it opens again.
        if self.quick_visible {
            self.state
                .update(cx, |state, _cx| state.set_quick_window_visible(false));
        }
        // Release the keyboard hook together with the popup: keystrokes belong
        // to the application the user is typing in again.
        keyboard_hook::set_enabled(false);
        if let Some(view) = self.quick_view.clone() {
            view.update(cx, |view, cx| view.blur_query(cx));
        }
        self._quick_poll_task = None; // cancel fast poll
        #[cfg(target_os = "windows")]
        {
            self._quick_position_task = None;
            self._quick_monitor_migration_task = None;
        }
        self.quick_visible = false;
        self.quick_mouse_down = false;
        if let Some(ref mut hotkey) = self.hotkey {
            hotkey.set_quick_actions_enabled(false);
        }

        // Release decoded thumbnails/favicons/file icons while hidden so the
        // popup no longer pins image memory between uses.
        if let Some(view) = self.quick_view.clone() {
            view.update(cx, |view, cx| view.release_images_for_hide(cx));
        }

        #[cfg(target_os = "windows")]
        if self.quick_hwnd != 0 && !clippi_core::platform::quick_window::hide(self.quick_hwnd) {
            log::warn!("failed to hide quick window without activation");
        }

        #[cfg(target_os = "macos")]
        {
            // A defensive Quick Paste restore poll may still be pending when
            // the user dismisses and immediately reopens the popup.
            self._quick_restore_task = None;
            self.hide_quick_macos_window();
            if MACOS_SURFACE_COMPACTION_ENABLED && !self.macos_compaction_disabled {
                self.compact_quick_macos_window(cx);
            }
        }
    }

    /// Hide quick window and release memory (app goes idle).
    ///
    /// Use when the quick window closes *without* an immediate main-window
    /// transition.  `hide()` and `show_and_focus()` call `hide_quick_window`
    /// directly and manage memory themselves.
    fn dismiss_quick_window(&mut self, cx: &mut Context<Self>) {
        self.hide_quick_window(cx);
        self.release_memory(true, cx);
    }

    // `return` avoids rust-analyzer false E0308 with #[cfg] arms.
    #[allow(clippy::needless_return)]
    fn mouse_buttons_down() -> bool {
        #[cfg(target_os = "windows")]
        {
            use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
            return [0x01, 0x02, 0x04]
                .into_iter()
                .any(|button| unsafe { (GetAsyncKeyState(button) & i16::MIN) != 0 });
        }
        #[cfg(target_os = "macos")]
        {
            return objc2_app_kit::NSEvent::pressedMouseButtons() != 0;
        }
        #[cfg(not(any(target_os = "windows", target_os = "macos")))]
        {
            false
        }
    }

    fn handle_quick_action(&mut self, action: QuickAction, cx: &mut Context<Self>) {
        if !self.quick_visible {
            return;
        }
        let Some(view) = self.quick_view.clone() else {
            return;
        };

        match action {
            QuickAction::Previous => {
                view.update(cx, |view, cx| view.select_previous(cx));
            }
            QuickAction::Next => {
                view.update(cx, |view, cx| view.select_next(cx));
            }
            QuickAction::PreviousPage => {
                view.update(cx, |view, cx| view.select_previous_page(cx));
            }
            QuickAction::NextPage => {
                view.update(cx, |view, cx| view.select_next_page(cx));
            }
            QuickAction::Paste => {
                let (id, shift, ctrl, has_alt) = view.update(cx, |view, vcx| {
                    let id = view.selected_item_id(vcx);
                    let shift = view.shift_held;
                    let ctrl = view.ctrl_held;
                    let has_alt = if ctrl {
                        view.ensure_alt_modes_for_selection(vcx)
                    } else {
                        view.has_alt_modes()
                    };
                    (id, shift, ctrl, has_alt)
                });
                if let Some(id) = id {
                    if shift {
                        self.quick_paste_plain(id, cx);
                    } else if ctrl && has_alt {
                        self.quick_execute_selected_advanced(cx);
                    } else {
                        self.quick_paste_item(id, cx);
                    }
                }
            }
            QuickAction::PasteShift => {
                let id = view.update(cx, |view, vcx| view.selected_item_id(vcx));
                if let Some(id) = id {
                    self.quick_paste_plain(id, cx);
                }
            }
            QuickAction::PasteCtrl => {
                self.quick_execute_selected_advanced(cx);
            }
            QuickAction::Close => {
                self.dismiss_quick_window(cx);
            }
            QuickAction::Pick(slot) => {
                let (id, shift, ctrl, has_alt) = view.update(cx, |view, cx| {
                    let id = view.select_visible_slot(slot, cx);
                    let shift = view.shift_held;
                    let ctrl = view.ctrl_held;
                    let has_alt = if ctrl {
                        view.ensure_alt_modes_for_selection(cx)
                    } else {
                        view.has_alt_modes()
                    };
                    (id, shift, ctrl, has_alt)
                });
                if let Some(id) = id {
                    if shift {
                        self.quick_paste_plain(id, cx);
                    } else if ctrl && has_alt {
                        self.quick_execute_selected_advanced(cx);
                    } else {
                        self.quick_paste_item(id, cx);
                    }
                }
            }
            QuickAction::PreviousAltMode => {
                view.update(cx, |view, cx| view.cycle_alt_mode(-1, cx));
            }
            QuickAction::NextAltMode => {
                view.update(cx, |view, cx| view.cycle_alt_mode(1, cx));
            }
        }
    }

    fn quick_execute_selected_advanced(&mut self, cx: &mut Context<Self>) {
        let Some(view) = self.quick_view.clone() else {
            return;
        };
        let result = view.update(cx, |view, cx| {
            if !view.ensure_alt_modes_for_selection(cx) {
                return None;
            }
            let mode = view.current_alt_mode.clone();
            view.resolve_advanced_action(&mode, cx)
        });
        if let Some((id, mode)) = result {
            self.quick_paste_alt(id, &mode, cx);
        }
    }

    pub fn quick_paste_item(&mut self, id: i64, cx: &mut Context<Self>) {
        let plain = self.state.read(cx).settings.copy_as_plain_text;
        self.state
            .update(cx, |state, _cx| state.paste_item(id, plain));
        self.clear_quick_modifiers(cx);
        self.dismiss_quick_window(cx);
    }

    pub fn quick_paste_plain(&mut self, id: i64, cx: &mut Context<Self>) {
        self.state
            .update(cx, |state, _cx| state.paste_item_plain(id));
        self.clear_quick_modifiers(cx);
        self.dismiss_quick_window(cx);
    }

    pub fn quick_paste_alt(&mut self, id: i64, mode: &str, cx: &mut Context<Self>) {
        if matches!(mode, "favorite" | "delete") {
            self.state.update(cx, |state, cx| {
                if mode == "favorite" {
                    state.quick_toggle_item_favorite(id);
                } else {
                    state.quick_delete_item(id);
                }
                cx.notify();
            });
            if let Some(view) = self.quick_view.clone() {
                view.update(cx, |view, cx| view.refresh_after_advanced_action(id, cx));
            }
            return;
        }
        match mode {
            "bitmap" => {
                self.state.update(cx, |s, _cx| s.paste_image_as_bitmap(id));
            }
            "path" => {
                self.state.update(cx, |s, _cx| s.paste_image_path(id));
            }
            "ocr" => {
                self.state.update(cx, |s, _cx| s.paste_ocr(id));
            }
            "rgb" => {
                self.state.update(cx, |s, _cx| s.paste_as_rgb(id));
            }
            "hex" => {
                self.state.update(cx, |s, _cx| s.paste_as_hex(id));
            }
            "file_path" => {
                self.state.update(cx, |s, _cx| s.paste_file_path(id));
            }
            _ => {
                let plain = self.state.read(cx).settings.copy_as_plain_text;
                self.state.update(cx, |s, _cx| s.paste_item(id, plain));
            }
        }
        self.clear_quick_modifiers(cx);
        self.dismiss_quick_window(cx);
    }

    /// Paste an item using the given format override (static, called from state.update).
    fn paste_item_with_format(
        state: &mut clippi_core::state::app::AppState,
        id: i64,
        format: clippi_core::core::types::HotkeyPasteFormat,
    ) {
        match format {
            clippi_core::core::types::HotkeyPasteFormat::Default => {
                state.paste_item(id, state.settings.copy_as_plain_text);
            }
            clippi_core::core::types::HotkeyPasteFormat::PlainText => {
                state.paste_item_plain(id);
            }
            clippi_core::core::types::HotkeyPasteFormat::ImageBitmap => {
                state.paste_image_as_bitmap(id);
            }
            clippi_core::core::types::HotkeyPasteFormat::ImagePath => {
                state.paste_image_path(id);
            }
            clippi_core::core::types::HotkeyPasteFormat::OcrText => {
                state.paste_ocr(id);
            }
            clippi_core::core::types::HotkeyPasteFormat::FilePath => {
                state.paste_file_path(id);
            }
            clippi_core::core::types::HotkeyPasteFormat::Rgb => {
                state.paste_as_rgb(id);
            }
            clippi_core::core::types::HotkeyPasteFormat::Hex => {
                state.paste_as_hex(id);
            }
        }
    }

    fn clear_quick_modifiers(&mut self, cx: &mut Context<Self>) {
        if let Some(ref view) = self.quick_view {
            view.update(cx, |view, cx| {
                view.set_modifiers(false, false, cx);
            });
        }
    }

    fn calculate_quick_position(&self, quick_h: f32) -> Option<(i32, i32)> {
        // ── Path A/B/C: caret anchor (Win32 or UIA) ──
        if let Some(anchor) = clippi_core::platform::text_input::get_text_input_anchor() {
            let scale = monitor::get_scale_factor(anchor.x, anchor.y);
            let win_w = (QUICK_WINDOW_WIDTH * scale) as i32;
            let win_h = (quick_h * scale) as i32;
            let area = monitor::get_monitor_work_area(anchor.x, anchor.y)?;
            let gap = (6.0 * scale).round() as i32;
            let below_y = anchor.y + anchor.height.max(1) + gap;
            let above_y = anchor.y - win_h - gap;
            let y = if below_y + win_h <= area.y + area.height {
                below_y
            } else {
                above_y
            };
            let pos = clamp_to_work_area(anchor.x, y, win_w, win_h, &area);
            log::info!(
                "quick_position: caret → ({},{}) scale={:.2}",
                pos.0,
                pos.1,
                scale
            );
            return Some(pos);
        }

        // ── Cursor fallback ──
        let (cx, cy) = monitor::get_cursor_pos()?;
        let scale = monitor::get_scale_factor(cx, cy);
        let win_w = (QUICK_WINDOW_WIDTH * scale) as i32;
        let win_h = (quick_h * scale) as i32;
        let area = monitor::get_monitor_work_area(cx, cy)?;
        let pos = clamp_to_work_area(cx, cy, win_w, win_h, &area);
        log::debug!(
            "quick_position: cursor → ({},{}) scale={:.2}",
            pos.0,
            pos.1,
            scale
        );
        Some(pos)
    }

    /// Clear all floating UI state.
    fn dismiss_ui(&self, cx: &mut Context<Self>) {
        self.state.update(cx, |state, _cx| {
            state.clear_selection();
        });
        // --- Note: context_menu, tag_picker etc. will be handled by RootView ---
        // --- observing WindowManager events and clearing its own state. ---
    }

    #[cfg(any(target_os = "windows", target_os = "macos"))]
    pub fn set_sidebar_attachment(
        &mut self,
        attachment: std::rc::Rc<clippi_core::platform::tag_window::Attachment>,
    ) {
        attachment.set_enabled(self.visible && self.sidebar_allowed);
        self.sidebar_attachment = Some(attachment);
    }

    #[cfg(any(target_os = "windows", target_os = "macos"))]
    pub fn set_sidebar_allowed(&mut self, allowed: bool) {
        self.sidebar_allowed = allowed;
        if let Some(attachment) = &self.sidebar_attachment {
            attachment.set_enabled(self.visible && allowed);
        }
    }

    // --- Public setters ---

    /// Store the raw window handle (HWND on Windows) for platform operations.
    #[cfg(target_os = "windows")]
    pub fn set_hwnd(&mut self, hwnd: isize) {
        self.hwnd = hwnd;
        // gpui-fast shows the window from an async task after the first frame.
        // Until that ShowWindow lands, the HWND is legitimately invisible while
        // the state bit is already true; keep the inverse visibility guard from
        // flipping the bit (and the next poll from hiding the freshly shown
        // window) during that window.
        if self.visible {
            self.main_show_pending = true;
            self.suppress_until =
                Some(Instant::now() + Duration::from_millis(SUPPRESS_DURATION_MS));
        }
        if let Err(error) = clippi_core::platform::ime::install(hwnd) {
            log::error!("Failed to initialize main window IME handling: {error}");
        }
        clippi_core::platform::focus::set_clippi_hwnd(hwnd);
        // 拖出需要一段不持有 GPUI 借用的窗口过程，见 `platform::drag_out`。
        clippi_core::platform::drag_out::install(hwnd);
    }

    pub fn set_quick_window(
        &mut self,
        handle: AnyWindowHandle,
        view: Entity<QuickPasteView>,
        cx: &mut Context<Self>,
    ) {
        self.quick_window = Some(handle);
        self.quick_view = Some(view.clone());
        #[cfg(target_os = "macos")]
        if let Err(error) = keyboard_hook::install() {
            log::warn!("quick paste keyboard hook unavailable: {error}");
        }
        self._quick_subscription = Some(cx.subscribe(
            &view,
            |this, _view, event: &QuickPasteEvent, cx| match event {
                QuickPasteEvent::Paste(id) => this.quick_paste_item(*id, cx),
                QuickPasteEvent::PastePlain(id) => this.quick_paste_plain(*id, cx),
                QuickPasteEvent::PasteAlt(id, mode) => {
                    this.quick_paste_alt(*id, mode, cx);
                }
            },
        ));
    }

    // --- Native hover preview flyout ---

    /// Show (or retarget) the hover flyout in its own non-activating window.
    /// Retargeting while the flyout is visible springs the window rect towards
    /// the pointer-anchored dock, so the panel and the connector line glide
    /// after the pointer instead of jumping between card centers.
    pub fn show_preview_flyout(&mut self, target: &PreviewFlyoutTarget, cx: &mut Context<Self>) {
        // The list defers this call out of render; the pointer may have left
        // and hidden the panel in the meantime.
        if !target.panel.read(cx).is_visible() {
            return;
        }
        if self.preview_flyout_expanded {
            // Hovering another card while enlarged swaps the full preview in
            // place (same item: nothing to do); the rect stays put.
            let Some(id) = target.panel.read(cx).item_id() else {
                return;
            };
            let Some(view) = self.preview_flyout_view.clone() else {
                return;
            };
            if view.read(cx).item_id(cx) == Some(id) {
                return;
            }
            let Some(item) = self.state.read(cx).load_full_item(id) else {
                return;
            };
            view.update(cx, |view, cx| view.expand(item, cx));
            // The enlarged sheet swapped items while staying in place; keep
            // the connector attached to the newly hovered card.
            let card = screen_rect_of(&target.card);
            if let Some(current) = self
                .preview_flyout_attachment
                .as_ref()
                .and_then(|attachment| attachment.current_rect())
            {
                self.update_connector(Some(card), current, false, cx);
            }
            return;
        }
        if self.preview_flyout_window.is_none() {
            if self.preview_flyout_opening {
                return;
            }
            self.create_preview_flyout(target.clone(), cx);
            return;
        }
        // A stale compact show must never shrink an expanded flyout, but a
        // wrapper still in full mode without the flag is reset to compact.
        if let Some(view) = &self.preview_flyout_view {
            if view.read(cx).is_expanded() {
                view.update(cx, |view, cx| view.collapse(cx));
            }
        }
        let Some(attachment) = self.preview_flyout_attachment.clone() else {
            return;
        };
        let card = screen_rect_of(&target.card);
        let anchor = flyout_anchor(target, card);
        let Some(docked) = attachment.docked_rect(
            target.card_top + (anchor.1 - card.1),
            anchor.3,
            f32::from(target.size.width),
            f32::from(target.size.height),
        ) else {
            return;
        };
        // The first show jumps into place; every retarget springs.
        let animate = attachment.is_shown();
        if !animate {
            log::info!("preview flyout show: panel visible, window ready");
        }
        self.update_connector(Some(card), docked, animate, cx);
        self.animate_flyout_to(docked, animate, cx);
    }

    pub fn hide_preview_flyout(&mut self, cx: &mut Context<Self>) {
        if let Some(view) = &self.preview_flyout_view {
            let view = view.clone();
            view.update(cx, |view, cx| {
                view.collapse(cx);
                view.clear_source_card(cx);
            });
        }
        self.preview_flyout_expanded = false;
        self.cancel_flyout_anim();
        if let Some(attachment) = &self.preview_flyout_attachment {
            attachment.hide();
        }
        self.hide_connector(cx);
    }

    /// Shrink the expanded flyout back to the compact sheet docked at
    /// `target` (the list already retargeted the compact panel content).
    /// The window rect animates; the connector line follows its frames.
    pub fn collapse_preview_flyout(
        &mut self,
        target: &PreviewFlyoutTarget,
        cx: &mut Context<Self>,
    ) {
        let Some(attachment) = self.preview_flyout_attachment.clone() else {
            self.hide_preview_flyout(cx);
            return;
        };
        let card = screen_rect_of(&target.card);
        let anchor = flyout_anchor(target, card);
        let Some(docked) = attachment.docked_rect(
            target.card_top + (anchor.1 - card.1),
            anchor.3,
            f32::from(target.size.width),
            f32::from(target.size.height),
        ) else {
            self.hide_preview_flyout(cx);
            return;
        };
        self.preview_flyout_expanded = false;
        if let Some(view) = &self.preview_flyout_view {
            view.update(cx, |view, cx| view.begin_collapse(cx));
        }
        self.update_connector(Some(card), docked, true, cx);
        self.animate_flyout_to(docked, true, cx);
    }

    /// Build the full preview off-canvas during the hover dwell. The expensive
    /// one-time parse and measure land while the pointer rests on the compact
    /// sheet, so the later grow animation only reveals a laid-out document.
    pub fn prewarm_preview_flyout(&mut self, item_id: i64, cx: &mut Context<Self>) {
        if self.preview_flyout_expanded {
            return;
        }
        let Some(view) = self.preview_flyout_view.clone() else {
            return;
        };
        if view.read(cx).item_id(cx) == Some(item_id) {
            return;
        }
        let Some(item) = self.state.read(cx).load_full_item(item_id) else {
            return;
        };
        view.update(cx, |view, cx| view.prewarm(item, cx));
    }

    /// Expand the **same** non-activating flyout window into the full preview.
    /// Explicit entries (toolbar/menu/Ctrl+P) still use `open_preview`.
    pub fn expand_preview_flyout(&mut self, item_id: i64, cx: &mut Context<Self>) {
        let Some(view) = self.preview_flyout_view.clone() else {
            self.open_preview(item_id, cx);
            return;
        };
        let Some(item) = self.state.read(cx).load_full_item(item_id) else {
            return;
        };
        let Some(attachment) = self.preview_flyout_attachment.clone() else {
            self.hide_preview_flyout(cx);
            self.open_preview(item_id, cx);
            return;
        };
        let Some(expanded) = attachment.expand_rect(760., 560.) else {
            self.hide_preview_flyout(cx);
            self.open_preview(item_id, cx);
            return;
        };
        self.preview_flyout_expanded = true;
        view.update(cx, |view, cx| view.expand(item, cx));
        // Cover the connector overlay for the whole animated region, then let
        // the animation feed the flyout rect frame by frame.
        self.update_connector(None, expanded, true, cx);
        self.animate_flyout_to(expanded, true, cx);
    }

    /// Move the flyout card to `to`, springing towards it when `animate` is
    /// requested (and motion is not reduced). The card advances once per
    /// rendered frame (see [`flyout_anim_step`]) inside the fixed native
    /// canvas, so the grow/shrink stays smooth and glued to the connector
    /// line. A retarget while the spring is running only swaps the goal.
    fn animate_flyout_to(
        &mut self,
        to: clippi_core::platform::preview_flyout::LogicalRect,
        animate: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(attachment) = self.preview_flyout_attachment.clone() else {
            return;
        };
        // The compact sheet shows a clipped excerpt and has no scroll target of
        // its own, so a notch over it must keep scrolling the list; the expanded
        // sheet owns the wheel (body scroll, image zoom). Read the content view
        // rather than the flag: the view is what actually holds the wheel.
        let expanded = self
            .preview_flyout_view
            .as_ref()
            .is_some_and(|view| view.read(cx).is_expanded());
        attachment.set_wheel_to_main(!expanded);
        let from = self
            .preview_flyout_logical_rect
            .get()
            .map(|rect| (rect[0], rect[1], rect[2], rect[3]))
            .or_else(|| attachment.current_rect())
            .unwrap_or(to);
        let Some(flyout_handle) = self.preview_flyout_window else {
            return;
        };
        let to_array = [to.0, to.1, to.2, to.3];

        // 首次展示（原生窗口还没有画布）、关闭动态或本次直接吸附时，窗口摆放
        // 必须回到任务体里执行：`SetWindowPos` 会同步派发 WM_MOVE / WM_SIZE /
        // WM_DISPLAYCHANGE，显示变化的回调会再次借用 App（`AsyncApp::update`），
        // 在借用内移动原生窗口会 panic（release 偶发闪退）。
        if !animate || cx.reduce_motion() || attachment.canvas_origin().is_none() {
            let generation = self.preview_flyout_anim_gen.clone();
            generation.set(generation.get().wrapping_add(1));
            self.preview_flyout_anim_running.set(false);
            self.preview_flyout_spring_velocity.set([0.; 4]);
            self.preview_flyout_anim_target.set(to_array);
            self.preview_flyout_logical_rect.set(Some(to_array));
            self.place_preview_flyout_deferred(to, cx);
            return;
        }

        // A running spring only swaps its goal and the clip layout size; its
        // clock, position and velocity carry straight through, so pointer
        // retargets advance by the full frame interval instead of restarting.
        if self.preview_flyout_anim_running.get() {
            self.preview_flyout_anim_target.set(to_array);
            if let Some(view) = self.preview_flyout_view.clone() {
                view.update(cx, |view, cx| view.set_anim_size(Some((to.2, to.3)), cx));
            }
            return;
        }

        if from == to && self.preview_flyout_spring_velocity.get() == [0.; 4] {
            self.preview_flyout_anim_target.set(to_array);
            self.preview_flyout_logical_rect.set(Some(to_array));
            return;
        }

        let generation = self.preview_flyout_anim_gen.clone();
        let my_generation = generation.get().wrapping_add(1);
        generation.set(my_generation);
        self.preview_flyout_anim_target.set(to_array);
        self.preview_flyout_logical_rect
            .set(Some([from.0, from.1, from.2, from.3]));
        self.preview_flyout_anim_running.set(true);
        let anim = FlyoutAnim {
            canvas_origin: attachment.canvas_origin(),
            attachment,
            wm: cx.entity(),
            target: self.preview_flyout_anim_target.clone(),
            position: self.preview_flyout_logical_rect.clone(),
            velocity: self.preview_flyout_spring_velocity.clone(),
            running: self.preview_flyout_anim_running.clone(),
            last: Instant::now(),
            generation,
            my_generation,
        };
        if let Some(view) = self.preview_flyout_view.clone() {
            view.update(cx, |view, cx| view.set_anim_size(Some((to.2, to.3)), cx));
        }
        let running = self.preview_flyout_anim_running.clone();
        if cx
            .update_window(flyout_handle, move |_, window, _| {
                window.on_next_frame(move |window, cx| flyout_anim_step(window, cx, anim));
            })
            .is_err()
        {
            running.set(false);
        }
    }

    /// Move the native flyout window to `to` from a task body.
    ///
    /// `SetWindowPos` dispatches WM_MOVE / WM_SIZE / WM_DISPLAYCHANGE
    /// synchronously. GPUI's display-change callback re-enters
    /// `AsyncApp::update`, so moving the window while the App is already
    /// borrowed panics (the release "闪退" case). The connector overlay follows
    /// the same pattern: native work in the task, view state written back after.
    fn place_preview_flyout_deferred(
        &mut self,
        to: clippi_core::platform::preview_flyout::LogicalRect,
        cx: &mut Context<Self>,
    ) {
        let Some(attachment) = self.preview_flyout_attachment.clone() else {
            return;
        };
        let Some(flyout_handle) = self.preview_flyout_window else {
            return;
        };
        let to_array = [to.0, to.1, to.2, to.3];
        self.preview_flyout_anim_target.set(to_array);
        self.preview_flyout_logical_rect.set(Some(to_array));
        let view = self.preview_flyout_view.clone();
        let connector = self.preview_connector_view.clone();
        let generation = self.preview_flyout_anim_gen.clone();
        let my_generation = generation.get();
        self.preview_flyout_place_task = Some(cx.spawn(async move |_, cx| {
            // 排到任务时可能已经隐藏或重定向：这次摆放作废。
            if generation.get() != my_generation {
                return;
            }
            if !attachment.place(to) {
                return;
            }
            let origin = attachment.canvas_origin().unwrap_or((to.0, to.1));
            if let Some(view) = view {
                view.update(cx, |view, cx| {
                    view.set_card_screen_rect(origin, to, cx);
                    view.set_anim_size(None, cx);
                });
            }
            if let Some(connector) = connector {
                connector.update(cx, |view, cx| view.set_target_rect(to, cx));
            }
            // 画布是在任务体里才真正显示的，GPUI 缓存的窗口 bounds 需要显式同步。
            let _ = cx.update_window(flyout_handle, |_, window, cx| {
                window.bounds_changed(cx);
            });
        }));
    }

    fn hide_connector(&mut self, cx: &mut Context<Self>) {
        if let Some(view) = &self.preview_connector_view {
            view.update(cx, |view, cx| view.hide(cx));
        }
        if let Some(overlay) = &self.preview_connector_overlay {
            overlay.hide();
        }
        self.preview_connector_region = None;
    }

    /// Retarget the connector line. On Windows the line lives in the flyout
    /// canvas (see [`Self::update_connector`]); the overlay path below serves
    /// macOS, where the flyout window tracks the card rect. The overlay is a
    /// vertical band spanning the card and the flyout (full work-area height,
    /// x padded for the bezier's bulge). The band only ever grows, so pointer
    /// retargets merely update view state: moving/resizing the transparent
    /// native window per mouse move rebuilt its swapchain and read as stutter,
    /// while a full work-area surface paid the composite cost on every frame.
    fn update_connector(
        &mut self,
        card: Option<crate::ui::preview::connector::ScreenRect>,
        target: crate::ui::preview::connector::ScreenRect,
        animate: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(attachment) = self.preview_flyout_attachment.clone() else {
            return;
        };
        // Windows paints the connector inside the fixed work-area flyout
        // canvas: the line and the card share one surface and one frame, so
        // there is no second native window to resize on expand or keep in
        // sync every animation frame.
        if attachment.connector_in_canvas() {
            if let (Some(card), Some(view)) = (card, self.preview_flyout_view.clone()) {
                view.update(cx, |view, cx| view.set_source_card(card, cx));
            }
            return;
        }
        if !self.ensure_connector_window(card, target, animate, cx) {
            return;
        }
        let Some(work) = attachment.work_area() else {
            return;
        };
        let pad = crate::ui::preview::connector::OVERLAY_PAD;
        let (mut left, mut right) = (target.0, target.0 + target.2);
        if let Some(card) = card {
            left = left.min(card.0);
            right = right.max(card.0 + card.2);
        }
        if let Some(current) = attachment.current_rect() {
            left = left.min(current.0);
            right = right.max(current.0 + current.2);
        }
        let need = (left - pad, work.1, right - left + 2. * pad, work.3);
        let region = match self.preview_connector_region {
            // Grow-only within the same work area; a monitor/DPI change
            // rebuilds the band from the current need.
            Some(old) if old.1 == work.1 && old.3 == work.3 => {
                let left = old.0.min(need.0);
                let right = (old.0 + old.2).max(need.0 + need.2);
                (left, old.1, right - left, old.3)
            }
            _ => need,
        };
        if let Some(view) = &self.preview_connector_view {
            view.update(cx, |view, cx| {
                view.retarget((region.0, region.1), card, target, animate, cx)
            });
        }
        if self.preview_connector_region == Some(region) {
            return;
        }
        self.preview_connector_region = Some(region);
        // Place the overlay window outside any App borrow (SetWindowPos
        // re-enters GPUI's WndProc synchronously), then refresh so GPUI lays
        // out the view at the new window size.
        let overlay_handle = self.preview_connector_window;
        if let Some(overlay) = self.preview_connector_overlay.clone() {
            let task = cx.spawn(async move |_, cx| {
                if overlay.place(region.0, region.1, region.2, region.3) {
                    if let Some(handle) = overlay_handle {
                        let _ = cx.update_window(handle, |_, window, _| window.refresh());
                    }
                }
            });
            self.preview_connector_place_task = Some(task);
        }
    }

    fn ensure_connector_window(
        &mut self,
        card: Option<crate::ui::preview::connector::ScreenRect>,
        target: crate::ui::preview::connector::ScreenRect,
        animate: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.preview_connector_view.is_some() {
            return true;
        }
        if self.preview_connector_opening {
            return false;
        }
        let Some(owner) = self.preview_flyout_native else {
            return false;
        };
        self.create_connector_window(owner, card, target, animate, cx);
        false
    }

    fn create_connector_window(
        &mut self,
        owner: isize,
        card: Option<crate::ui::preview::connector::ScreenRect>,
        target: crate::ui::preview::connector::ScreenRect,
        animate: bool,
        cx: &mut Context<Self>,
    ) {
        // `open_window` runs its content closure while this entity is already
        // borrowed (same re-entrancy trap as the flyout itself): stash the
        // native results and commit them after creation instead.
        let handle_slot: Rc<Cell<Option<AnyWindowHandle>>> = Rc::new(Cell::new(None));
        let overlay_slot: Rc<Cell<Option<Rc<clippi_core::platform::preview_overlay::Overlay>>>> =
            Rc::new(Cell::new(None));
        let handle_slot_for_window = handle_slot.clone();
        let overlay_slot_for_window = overlay_slot.clone();
        let connector_view = cx.new(PreviewConnectorView::new);
        let view_for_window = connector_view.clone();
        self.preview_connector_view = Some(connector_view);
        self.preview_connector_opening = true;
        let generation = self.preview_connector_gen.get();
        let options = WindowOptions {
            kind: WindowKind::PopUp,
            titlebar: None,
            window_background: WindowBackgroundAppearance::Transparent,
            window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                point(px(0.), px(0.)),
                size(px(100.), px(100.)),
            ))),
            show: false,
            focus: false,
            is_movable: false,
            is_resizable: false,
            is_minimizable: false,
            // Non-activating like the flyout: keep the connector line rendering
            // at full rate so it stays glued to the panel edge while the flyout
            // rect animates, instead of lagging at the inactive ~30fps limit.
            inactive_frame_interval: None,
            #[cfg(target_os = "windows")]
            window_min_size: None,
            #[cfg(not(target_os = "windows"))]
            window_min_size: Some(gpui::size(px(1.), px(1.))),
            ..Default::default()
        };
        let open_task = cx.open_window(options, move |window, _cx| {
            let overlay_native = native_window_handle(window);
            let overlay = overlay_native.and_then(|native| {
                match clippi_core::platform::preview_overlay::Overlay::install(owner, native) {
                    Ok(overlay) => Some(overlay),
                    Err(error) => {
                        log::error!("connector overlay policy unavailable: {error}");
                        None
                    }
                }
            });
            handle_slot_for_window.set(Some(gpui::Window::window_handle(window)));
            overlay_slot_for_window.set(overlay);
            // The overlay is a bare transparent canvas: wrapping it in the
            // component Root would paint a client window border (stroke +
            // rounded corners + shadow) around the whole card∪flyout region,
            // showing up as a large transparent frame. Return the view directly.
            view_for_window
        });
        let wm = cx.entity();
        cx.spawn(async move |_, cx| {
            let result = open_task.await;
            wm.update(cx, |wm, cx| {
                wm.preview_connector_opening = false;
                let stale = wm.preview_connector_gen.get() != generation;
                if stale {
                    if let Ok(handle) = result {
                        let handle: AnyWindowHandle = handle.into();
                        let _ = cx.update_window(handle, |_, window, _| window.remove_window());
                    }
                    return;
                }
                match result {
                    Ok(_) => {
                        let Some(handle) = handle_slot.get() else {
                            log::error!("connector overlay window has no handle");
                            wm.clear_preview_connector();
                            return;
                        };
                        wm.preview_connector_window = Some(handle);
                        wm.preview_connector_overlay = overlay_slot.take();
                        wm.update_connector(card, target, animate, cx);
                    }
                    Err(error) => {
                        log::error!("failed to create connector overlay window: {error}");
                        wm.clear_preview_connector();
                    }
                }
            });
        })
        .detach();
    }

    fn create_preview_flyout(&mut self, target: PreviewFlyoutTarget, cx: &mut Context<Self>) {
        let Some(main_native) = self.main_native_handle() else {
            log::warn!("preview flyout: main window native handle unavailable");
            return;
        };
        let panel = target.panel.clone();
        let size = target.size;
        // `open_window` runs its content closure while this entity is already
        // borrowed; calling `wm.update` from inside it would panic with
        // "cannot update WindowManager while it is already being updated".
        // Stash the native results and commit them after creation instead.
        let handle_slot: Rc<Cell<Option<AnyWindowHandle>>> = Rc::new(Cell::new(None));
        let attachment_slot: Rc<
            Cell<Option<Rc<clippi_core::platform::preview_flyout::Attachment>>>,
        > = Rc::new(Cell::new(None));
        let native_slot: Rc<Cell<Option<isize>>> = Rc::new(Cell::new(None));
        let handle_slot_for_window = handle_slot.clone();
        let attachment_slot_for_window = attachment_slot.clone();
        let native_slot_for_window = native_slot.clone();
        // One wrapper per flyout window: it hosts the compact sheet and the
        // full view, swapping content instead of opening another window.
        let flyout_view = cx.new(|cx| PreviewFlyoutView::new(panel, self.state.clone(), cx));
        let flyout_for_window = flyout_view.clone();
        self.preview_flyout_view = Some(flyout_view);
        self.preview_flyout_expanded = false;
        self.preview_flyout_opening = true;
        let generation = self.preview_flyout_anim_gen.get();
        let options = WindowOptions {
            kind: WindowKind::PopUp,
            titlebar: None,
            window_background: WindowBackgroundAppearance::Transparent,
            window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                point(px(0.), px(0.)),
                size,
            ))),
            show: false,
            focus: false,
            is_movable: false,
            is_resizable: false,
            is_minimizable: false,
            // This popup never activates, so GPUI would otherwise throttle its
            // redraws to ~30fps while the card rect animates every frame. The
            // skipped frames would read as stutter; render at full rate instead.
            inactive_frame_interval: None,
            // Windows: GPUI's cached non-client inset can clamp the exact
            // client size when the flyout moves between DPI scales.
            #[cfg(target_os = "windows")]
            window_min_size: None,
            #[cfg(not(target_os = "windows"))]
            window_min_size: Some(gpui::size(px(1.), px(1.))),
            ..Default::default()
        };
        let open_task = cx.open_window(options, move |window, cx| {
            let flyout_native = native_window_handle(window);
            native_slot_for_window.set(flyout_native);
            let attachment = flyout_native.and_then(|flyout| {
                match clippi_core::platform::preview_flyout::Attachment::install(
                    main_native,
                    flyout,
                ) {
                    Ok(attachment) => Some(attachment),
                    Err(error) => {
                        log::error!("preview flyout native policy unavailable: {error}");
                        None
                    }
                }
            });
            handle_slot_for_window.set(Some(gpui::Window::window_handle(window)));
            attachment_slot_for_window.set(attachment);
            cx.new(|cx| {
                let root = gpui_kit::component::Root::new(flyout_for_window, window, cx);
                // The canvas spans the whole work area and stays invisible:
                // the component root's opaque surface would otherwise paint a
                // full-screen sheet (server decorations already give it square
                // corners). Only the in-app card is meant to be seen.
                root.bg(gpui::transparent_black())
            })
        });
        let wm = cx.entity();
        cx.spawn(async move |_, cx| {
            let result = open_task.await;
            wm.update(cx, |wm, cx| {
                wm.preview_flyout_opening = false;
                let stale = wm.preview_flyout_anim_gen.get() != generation;
                if stale {
                    if let Ok(handle) = result {
                        let handle: AnyWindowHandle = handle.into();
                        let _ = cx.update_window(handle, |_, window, _| window.remove_window());
                    }
                    return;
                }
                match result {
                    Ok(_) => {
                        let Some(handle) = handle_slot.get() else {
                            log::error!("preview flyout window has no handle");
                            wm.clear_preview_flyout();
                            return;
                        };
                        wm.preview_flyout_native = native_slot.get();
                        wm.set_preview_flyout(handle, attachment_slot.take(), cx);
                        wm.show_preview_flyout(&target, cx);
                    }
                    Err(error) => {
                        log::error!("failed to create preview flyout window: {error}");
                        wm.clear_preview_flyout();
                    }
                }
            });
        })
        .detach();
    }

    fn set_preview_flyout(
        &mut self,
        handle: AnyWindowHandle,
        attachment: Option<Rc<clippi_core::platform::preview_flyout::Attachment>>,
        cx: &mut Context<Self>,
    ) {
        self.preview_flyout_window = Some(handle);
        self.preview_flyout_attachment = attachment;
        if self._preview_flyout_closed_subscription.is_none() {
            let wm = cx.entity();
            self._preview_flyout_closed_subscription =
                Some(cx.on_window_closed(move |cx, window_id| {
                    // May fire while the WindowManager is being updated (e.g.
                    // owner destruction); defer back into it.
                    let wm = wm.clone();
                    cx.defer(move |cx| {
                        wm.update(cx, |wm, cx| wm.on_preview_flyout_closed(window_id, cx));
                    });
                }));
        }
    }

    fn on_preview_flyout_closed(&mut self, window_id: WindowId, _cx: &mut Context<Self>) {
        if self
            .preview_flyout_window
            .is_some_and(|handle| handle.window_id() == window_id)
        {
            // The connector overlay is owned by (and destroyed with) the
            // flyout window; clear everything together.
            self.clear_preview_flyout();
            return;
        }
        if self
            .preview_connector_window
            .is_some_and(|handle| handle.window_id() == window_id)
        {
            self.clear_preview_connector();
        }
    }

    fn clear_preview_connector(&mut self) {
        let gen = self.preview_connector_gen.get().wrapping_add(1);
        self.preview_connector_gen.set(gen);
        self.preview_connector_opening = false;
        self.preview_connector_window = None;
        self.preview_connector_view = None;
        self.preview_connector_overlay = None;
        self.preview_connector_place_task = None;
    }

    fn clear_preview_flyout(&mut self) {
        self.preview_flyout_opening = false;
        self.preview_flyout_window = None;
        self.preview_flyout_view = None;
        self.preview_flyout_attachment = None;
        self.preview_flyout_expanded = false;
        self.preview_flyout_native = None;
        self.cancel_flyout_anim();
        self.clear_preview_connector();
    }

    /// Invalidate any in-flight flyout rect animation; its next frame callback
    /// sees the bumped generation and stops without rescheduling.
    fn cancel_flyout_anim(&mut self) {
        let gen = self.preview_flyout_anim_gen.get().wrapping_add(1);
        self.preview_flyout_anim_gen.set(gen);
        self.preview_flyout_spring_velocity.set([0.; 4]);
        self.preview_flyout_anim_running.set(false);
        self.preview_flyout_logical_rect.set(None);
        // 取消尚未执行的首次摆放；已排队的任务看到旧 generation 会直接返回。
        self.preview_flyout_place_task = None;
    }

    fn main_native_handle(&self) -> Option<isize> {
        #[cfg(target_os = "windows")]
        {
            (self.hwnd != 0).then_some(self.hwnd)
        }
        #[cfg(target_os = "macos")]
        {
            (self.ns_window != 0).then_some(self.ns_window)
        }
        #[cfg(not(any(target_os = "windows", target_os = "macos")))]
        {
            None
        }
    }

    // --- Standalone preview window ---

    /// Open (or retarget) the preview window for `item_id`.
    ///
    /// The window is created on demand and destroyed on close. GPUI 0.2.2 has
    /// no portable show/hide for an existing window (Windows `SW_HIDE` is not
    /// reversible through `Window::activate_window`), so recreating is both
    /// simpler and impossible to leave stale.
    pub fn open_preview(&mut self, item_id: i64, cx: &mut Context<Self>) {
        let Some(item) = self.state.read(cx).load_full_item(item_id) else {
            log::warn!("open_preview({item_id}): item not found");
            self.state.update(cx, |state, cx| {
                state.show_warning_toast(I18nKey::PreviewOpenFailed.text());
                cx.notify();
            });
            return;
        };

        if let (Some(handle), Some(view)) = (self.preview_window, self.preview_view.clone()) {
            let activated = cx
                .update_window(handle, |_, window, _cx| {
                    window.activate_window();
                    window.refresh();
                })
                .is_ok();
            if activated {
                view.update(cx, |view, cx| view.set_item(item, cx));
                self.preview_close_focus_main = true;
                self.state.update(cx, |state, _cx| {
                    state.set_preview_window_open(true);
                });
                return;
            }
            // The window disappeared behind our back (e.g. the OS destroyed
            // it); drop the stale handle and create a fresh one below.
            self.clear_preview_handles();
        }

        if self.preview_opening {
            return;
        }
        self.preview_opening = true;
        let state = self.state.clone();
        // `open_window` runs its content closure while this entity is already
        // borrowed; `wm.update` inside it would panic. Stash the handle/view
        // and commit them once the window has been created.
        let handle_slot: Rc<Cell<Option<AnyWindowHandle>>> = Rc::new(Cell::new(None));
        let view_slot: Rc<Cell<Option<Entity<PreviewWindowView>>>> = Rc::new(Cell::new(None));
        let handle_slot_for_window = handle_slot.clone();
        let view_slot_for_window = view_slot.clone();
        let options = WindowOptions {
            window_background: WindowBackgroundAppearance::Transparent,
            // Frameless: the preview draws its own 48 px header (drag area +
            // close/copy). `window_frame::install_for` keeps the DWM rounded
            // frame and the native resize border.
            titlebar: None,
            window_bounds: Some(WindowBounds::Windowed(self.preview_bounds(760., 560.))),
            window_min_size: Some(size(px(480.), px(360.))),
            show: true,
            focus: true,
            is_resizable: true,
            ..Default::default()
        };

        let open_task = cx.open_window(options, move |window, cx| {
            #[cfg(target_os = "windows")]
            if let Some(hwnd) = crate::window_hwnd(window) {
                clippi_core::platform::window_frame::install(hwnd);
            }
            let view = cx.new(|cx| PreviewWindowView::new(state.clone(), item, Some(window), cx));
            handle_slot_for_window.set(Some(gpui::Window::window_handle(window)));
            view_slot_for_window.set(Some(view.clone()));
            cx.new(|cx| gpui_kit::component::Root::new(view, window, cx))
        });
        let wm = cx.entity();
        cx.spawn(async move |_, cx| {
            let result = open_task.await;
            wm.update(cx, |wm, cx| {
                wm.preview_opening = false;
                match result {
                    Ok(_) => {
                        if let (Some(handle), Some(view)) = (handle_slot.get(), view_slot.take()) {
                            wm.set_preview_window(handle, view, cx);
                        } else {
                            log::error!("preview window created without a handle or view");
                        }
                    }
                    Err(error) => {
                        log::error!("failed to open preview window: {error}");
                        wm.state.update(cx, |state, cx| {
                            state.set_preview_window_open(false);
                            state.show_warning_toast(I18nKey::PreviewOpenFailed.text());
                            cx.notify();
                        });
                    }
                }
            });
        })
        .detach();
    }

    /// Close the preview window. `focus_main` is true only for a close the
    /// user performed *in* the preview; hiding the main panel passes false.
    pub fn close_preview(&mut self, focus_main: bool, cx: &mut Context<Self>) {
        self.preview_close_focus_main = focus_main;
        let Some(handle) = self.preview_window else {
            if self.state.read(cx).preview_window_open {
                self.state.update(cx, |state, _cx| {
                    state.set_preview_window_open(false);
                });
            }
            return;
        };
        self.preview_window = None;
        let window_id = self.preview_window_id;
        let removed = cx
            .update_window(handle, |_, window, _cx| window.remove_window())
            .is_ok();
        if !removed {
            // `on_window_closed` will not fire for a window that is already
            // gone; finish the cleanup here.
            if let Some(window_id) = window_id {
                self.on_preview_window_closed(window_id, cx);
            }
        }
    }

    /// Dock the preview next to the main window: right side first, flip to
    /// the left when the right cannot hold it, top-aligned with the main
    /// window. `saved_x/y` are physical pixels on Windows; `saved_w/h` are
    /// already logical, so only the origin and the work area are scaled.
    fn preview_bounds(&self, width: f32, height: f32) -> Bounds<Pixels> {
        let scale =
            clippi_core::platform::monitor::get_scale_factor(self.saved_x, self.saved_y).max(0.5);
        let preferred = size(px(width), px(height));
        let min = size(px(480.), px(360.));
        let work =
            clippi_core::platform::monitor::get_monitor_work_area(self.saved_x, self.saved_y)
                .map(|work| {
                    Bounds::new(
                        point(px(work.x as f32 / scale), px(work.y as f32 / scale)),
                        size(
                            px(work.width as f32 / scale),
                            px(work.height as f32 / scale),
                        ),
                    )
                })
                .unwrap_or_else(|| {
                    // No monitor lookup: give the dock enough room to the right.
                    Bounds::new(point(px(0.), px(0.)), size(px(3840.), px(2160.)))
                });

        if self.saved_w <= 0. || self.saved_h <= 0. {
            // Before the first placement there is no main-window rect. Put the
            // preview at the work area's left edge, still side-docked.
            return dock_preview_bounds(
                Bounds::new(work.origin, size(px(0.), px(0.))),
                work,
                preferred,
                min,
            );
        }

        let main = Bounds::new(
            point(
                px(self.saved_x as f32 / scale),
                px(self.saved_y as f32 / scale),
            ),
            size(px(self.saved_w), px(self.saved_h)),
        );
        dock_preview_bounds(main, work, preferred, min)
    }

    fn set_preview_window(
        &mut self,
        handle: AnyWindowHandle,
        view: Entity<PreviewWindowView>,
        cx: &mut Context<Self>,
    ) {
        self.preview_window = Some(handle);
        self.preview_window_id = Some(handle.window_id());
        self.preview_view = Some(view.clone());
        self.preview_close_focus_main = true;
        self.state.update(cx, |state, cx| {
            state.set_preview_window_open(true);
            cx.notify();
        });
        self._preview_subscription = Some(cx.subscribe(
            &view,
            |this, _view, event: &PreviewWindowEvent, cx| match event {
                // Emitted from inside the preview view's update; destroying
                // its window here would re-enter that update. Capture the id
                // so a retarget in the meantime is not closed by mistake.
                PreviewWindowEvent::Close => {
                    let expected = this.preview_window_id;
                    let wm = cx.entity();
                    cx.defer(move |cx| {
                        wm.update(cx, |wm, cx| {
                            if wm.preview_window_id == expected {
                                wm.close_preview(true, cx);
                            }
                        });
                    });
                }
            },
        ));
        if self._preview_closed_subscription.is_none() {
            let wm = cx.entity();
            self._preview_closed_subscription = Some(cx.on_window_closed(move |cx, window_id| {
                // `remove_window` is often called inside a WindowManager update;
                // updating the same entity here would re-enter it.
                let wm = wm.clone();
                cx.defer(move |cx| {
                    wm.update(cx, |wm, cx| wm.on_preview_window_closed(window_id, cx));
                });
            }));
        }
        cx.notify();
    }

    fn on_preview_window_closed(&mut self, window_id: WindowId, cx: &mut Context<Self>) {
        if self.preview_window_id != Some(window_id) {
            return;
        }
        self.clear_preview_handles();
        let focus_main = self.preview_close_focus_main;
        self.preview_close_focus_main = false;
        self.state.update(cx, |state, cx| {
            state.set_preview_window_open(false);
            cx.notify();
        });
        if focus_main {
            self.focus_main_after_preview(cx);
        }
        cx.notify();
    }

    fn clear_preview_handles(&mut self) {
        self.preview_opening = false;
        self.preview_window = None;
        self.preview_window_id = None;
        self.preview_view = None;
        self._preview_subscription = None;
    }

    fn focus_main_after_preview(&mut self, cx: &mut Context<Self>) {
        if !self.visible {
            return;
        }
        #[cfg(target_os = "windows")]
        {
            use windows_sys::Win32::UI::WindowsAndMessaging::SetForegroundWindow;
            let hwnd = self.hwnd as *mut std::ffi::c_void;
            if !hwnd.is_null() {
                // SAFETY: our own top-level window; foreground activation only.
                unsafe { SetForegroundWindow(hwnd) };
            }
        }
        #[cfg(target_os = "macos")]
        {
            cx.activate(true);
            self.activate_macos_window();
        }
        #[cfg(not(any(target_os = "windows", target_os = "macos")))]
        {
            let _ = cx;
        }
        #[cfg(target_os = "windows")]
        {
            let _ = cx;
        }
    }

    #[cfg(target_os = "windows")]
    pub fn set_quick_hwnd(&mut self, hwnd: isize) {
        use windows_sys::Win32::Graphics::Dwm::{
            DwmSetWindowAttribute, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
        };
        self.quick_hwnd = hwnd;
        let hwnd = hwnd as *mut std::ffi::c_void;
        if hwnd.is_null() {
            return;
        }

        // Explicitly round the native popup frame on Windows 11.
        unsafe {
            // Popup windows do not always receive Windows 11's automatic
            // rounding. Explicitly request the standard system radius so DWM
            // clips the fully painted rectangular background and frame as one.
            let corner_preference = DWMWCP_ROUND;
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE as u32,
                &corner_preference as *const _ as *const _,
                std::mem::size_of_val(&corner_preference) as u32,
            );
        }

        // The popup never activates, so its keystrokes have to be observed
        // through a desktop-wide low-level hook. A failure is not fatal: the
        // global quick-action hotkeys (arrows / Enter / digits) still drive the
        // popup, only the search field stays unavailable.
        if let Err(error) = keyboard_hook::install() {
            log::warn!("quick paste keyboard hook unavailable: {error}");
        }
        // Fail closed: a popup without the native non-activation policy must
        // never be shown. Installation owns the window's complete input policy.
        if let Err(error) = clippi_core::platform::quick_window::install(self.quick_hwnd) {
            log::error!("quick window non-activation policy unavailable: {error}");
            self.quick_hwnd = 0;
        }
    }

    /// Hide native macOS buttons while keeping the app's custom titlebar.
    #[cfg(target_os = "macos")]
    fn hide_ns_window_buttons(window: &objc2_app_kit::NSWindow) {
        use objc2_app_kit::NSWindowButton;
        for btn_id in [
            NSWindowButton::CloseButton,
            NSWindowButton::MiniaturizeButton,
            NSWindowButton::ZoomButton,
        ] {
            if let Some(btn) = window.standardWindowButton(btn_id) {
                btn.setHidden(true);
            }
        }
    }

    #[cfg(target_os = "macos")]
    pub fn set_ns_window(&mut self, ns_window: isize) {
        self.ns_window = ns_window;
        if ns_window == 0 {
            return;
        }
        let window = unsafe { &*(ns_window as *const objc2_app_kit::NSWindow) };
        clippi_core::platform::frame_pacing::configure(window);
        Self::hide_ns_window_buttons(window);
        window.setLevel(if self.pinned {
            objc2_app_kit::NSFloatingWindowLevel
        } else {
            objc2_app_kit::NSNormalWindowLevel
        });
        // Match native opacity to the solid main panel without changing its chrome.
        window.setOpaque(true);
        window.setBackgroundColor(Some(&objc2_app_kit::NSColor::blackColor()));
        window.setHasShadow(true);
    }

    #[cfg(target_os = "macos")]
    pub fn set_quick_ns_window(&mut self, ns_window: isize) {
        use objc2_quartz_core::kCACornerCurveContinuous;

        self.quick_ns_window = ns_window;
        if ns_window == 0 {
            return;
        }
        let window = unsafe { &*(ns_window as *const objc2_app_kit::NSWindow) };
        clippi_core::platform::frame_pacing::configure(window);
        Self::hide_ns_window_buttons(window);
        window.setLevel(objc2_app_kit::NSFloatingWindowLevel);
        window.setOpaque(false);
        window.setBackgroundColor(Some(&objc2_app_kit::NSColor::clearColor()));
        window.setHasShadow(true);

        // Let AppKit/Core Animation own the actual window clipping. A
        // continuous corner curve matches standard macOS panels and avoids the
        // jagged transparent corners produced by view-only GPUI rounding.
        if let Some(content_view) = window.contentView() {
            content_view.setWantsLayer(true);
            if let Some(layer) = content_view.layer() {
                layer.setCornerRadius(QUICK_WINDOW_CORNER_RADIUS as f64);
                layer.setCornerCurve(unsafe { kCACornerCurveContinuous });
                layer.setMasksToBounds(true);
            }
        }
    }

    /// Store the GPUI handle for the main window so hidden-surface compaction
    /// can resize through the GPUI path (doc §3.2).
    #[cfg(target_os = "macos")]
    pub fn set_main_window(&mut self, handle: AnyWindowHandle) {
        self.main_window = Some(handle);
    }

    /// Read the current content size (in logical points) of a macOS window.
    /// Mirrors GPUI's own `content_size()` implementation
    /// (`NSView::frame(contentView()).size`), so polling this is equivalent to
    /// asking GPUI whether its resize landed.
    #[cfg(target_os = "macos")]
    fn macos_window_content_size(&self, ns_window: isize) -> Option<(f64, f64)> {
        if ns_window == 0 {
            return None;
        }
        let _mtm = objc2::MainThreadMarker::new()?;
        // SAFETY: `ns_window` is one of our own NSWindow pointers, alive for
        // the process lifetime; the pointer is only used on the main thread.
        let window = unsafe { &*(ns_window as *const objc2_app_kit::NSWindow) };
        let content_view = window.contentView()?;
        let size = objc2_app_kit::NSView::frame(&content_view).size;
        Some((size.width, size.height))
    }

    /// True when the window content size matches `(w, h)` within 1 logical
    /// pixel (doc §3.3 tolerance).
    #[cfg(target_os = "macos")]
    fn macos_window_content_size_is(&self, ns_window: isize, w: f64, h: f64) -> bool {
        self.macos_window_content_size(ns_window)
            .is_some_and(|(cw, ch)| (cw - w).abs() <= 1.0 && (ch - h).abs() <= 1.0)
    }

    /// True when the window still carries the 1×1 surface left behind by hidden
    /// -surface compaction. Used to route a show through the restore path when
    /// the recorded compaction state is gone (failed restore, disabled
    /// compaction): showing a 1×1 window would leave GPUI's viewport at 1×1 and
    /// paint nothing but the window outline (issue #87).
    #[cfg(target_os = "macos")]
    fn macos_window_is_hidden_sized(&self, ns_window: isize) -> bool {
        self.macos_window_content_size(ns_window)
            .is_some_and(|(w, h)| w <= 1.0 && h <= 1.0)
    }

    /// Claim a main window that is still at the compacted 1×1 surface while its
    /// compaction state is gone, by rebuilding the restore target from the last
    /// confirmed full-size geometry.
    ///
    /// Returns `false` when the surface is not hidden-sized or no usable
    /// geometry was ever captured. That matters: `restore_main_macos_window`
    /// cannot restore without a target and returns immediately, so the caller
    /// must keep the plain show path in that case instead of leaving the window
    /// unshown.
    #[cfg(target_os = "macos")]
    fn recover_lost_compaction_state(&mut self) -> bool {
        if self.main_compacted_state.is_some() || !self.macos_window_is_hidden_sized(self.ns_window)
        {
            return false;
        }
        if self.saved_w <= 1.0 || self.saved_h <= 1.0 {
            log::warn!(
                "surface restore: main window is 1×1 with no saved full-size geometry; \
                 showing it as-is"
            );
            return false;
        }
        let Some(_mtm) = objc2::MainThreadMarker::new() else {
            log::warn!("surface restore: main-thread marker unavailable; showing the window as-is");
            return false;
        };
        // The minimum size is only ever relaxed while a compaction state exists,
        // so with the state gone the window still holds its original minimum.
        // SAFETY: our own NSWindow pointer, main thread only.
        let window = unsafe { &*(self.ns_window as *const objc2_app_kit::NSWindow) };
        let min_size = window.contentMinSize();
        log::warn!(
            "surface restore: main window left at 1×1 without compaction state; \
             restoring {:.0}×{:.0} from saved geometry",
            self.saved_w,
            self.saved_h
        );
        self.main_compacted_state = Some(MacosCompactedWindowState {
            content_size: (self.saved_w as f64, self.saved_h as f64),
            content_min_size: (min_size.width, min_size.height),
            saved_geometry: (self.saved_x, self.saved_y, self.saved_w, self.saved_h),
            // Replaced by the restore before any task compares generations.
            generation: 0,
        });
        true
    }

    /// Compact the hidden main window to 1×1 so GPUI's MetalRenderer drops its
    /// large drawable-sized intermediate textures (doc §3.2). The resize is
    /// requested through the GPUI path; a background task confirms it reached
    /// the renderer and only then runs the allocator pressure relief (doc §3.5).
    #[cfg(target_os = "macos")]
    fn compact_main_macos_window(&mut self, cx: &mut Context<Self>) {
        let Some(window_handle) = self.main_window else {
            return;
        };
        if self.ns_window == 0 {
            return;
        }
        let Some(_mtm) = objc2::MainThreadMarker::new() else {
            return;
        };
        // SAFETY: `self.ns_window` is our own NSWindow, alive for the process
        // lifetime; used only on the main thread.
        let window = unsafe { &*(self.ns_window as *const objc2_app_kit::NSWindow) };

        // Keep the original restore target while re-compacting a window whose
        // asynchronous restore was interrupted by another hide. Reading the
        // current frame in that state could capture 1×1 or a partially restored
        // size and corrupt both the next show and shutdown persistence.
        let previous_state = self.main_compacted_state;
        let (content_w, content_h, min_size, saved_geometry) = if let Some(state) = previous_state {
            (
                state.content_size.0,
                state.content_size.1,
                objc2_foundation::NSSize::new(state.content_min_size.0, state.content_min_size.1),
                state.saved_geometry,
            )
        } else {
            let Some((content_w, content_h)) = self.macos_window_content_size(self.ns_window)
            else {
                return;
            };
            if content_w <= 1.0 && content_h <= 1.0 {
                return;
            }
            (
                content_w,
                content_h,
                window.contentMinSize(),
                (self.saved_x, self.saved_y, self.saved_w, self.saved_h),
            )
        };

        self.surface_generation = self.surface_generation.wrapping_add(1);
        let generation = self.surface_generation;
        self.main_compacted_state = Some(MacosCompactedWindowState {
            content_size: (content_w, content_h),
            content_min_size: (min_size.width, min_size.height),
            saved_geometry,
            generation,
        });

        // Temporarily relax the minimum size so AppKit doesn't clamp the
        // shrink (doc §4.3).
        window.setContentMinSize(objc2_foundation::NSSize::new(1.0, 1.0));
        if cx
            .update_window(window_handle, |_view, window, _cx| {
                window.resize(size(px(1.0), px(1.0)));
            })
            .is_err()
        {
            // Resize request failed — restore the minimum size and drop the
            // new state. Preserve an older state if this was a re-compaction
            // of an interrupted restore; it still contains the only safe
            // full-size geometry and restore target.
            window.setContentMinSize(min_size);
            self.main_compacted_state = previous_state;
            return;
        }

        log::debug!("surface compact: main {content_w:.0}×{content_h:.0} → 1×1 (gen {generation})");
        let ns_window_ptr = self.ns_window;
        self._main_compact_task = Some(cx.spawn(async move |weak_self, cx| {
            let deadline = Instant::now() + Duration::from_millis(100);
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(10))
                    .await;
                let Some(this) = weak_self.upgrade() else {
                    return;
                };
                let (alive, still_hidden, reached) = this.update(cx, |wm, _cx| {
                    let alive = wm
                        .main_compacted_state
                        .as_ref()
                        .is_some_and(|s| s.generation == generation)
                        && wm.surface_generation == generation;
                    let reached = wm.macos_window_content_size_is(ns_window_ptr, 1.0, 1.0);
                    (alive, !wm.visible, reached)
                });
                if !alive || !still_hidden {
                    return; // superseded or re-shown before the shrink landed
                }
                if reached {
                    log::debug!("surface compact: main 1×1 resize confirmed (gen {generation})");
                    clippi_core::platform::util::trim_process_working_set();
                    return;
                }
                if Instant::now() >= deadline {
                    log::warn!("surface compact: main resize to 1×1 not confirmed within 100ms");
                    return;
                }
            }
        }));
    }

    /// Restore the main window from its compacted 1×1 surface before it is
    /// shown again (doc §3.3). The restore is confirmed by polling the native
    /// content size — the GPUI resize has no completion callback — and the
    /// window is only ordered front afterwards.
    #[cfg(target_os = "macos")]
    fn restore_main_macos_window(&mut self, cx: &mut Context<Self>) {
        let Some(state) = self.main_compacted_state else {
            return;
        };
        // Cancel and invalidate the shrink confirmation, but retain the saved
        // compacted state until the resize is confirmed and the window is
        // ordered front. Geometry polling and shutdown must continue to ignore
        // the native frame while this asynchronous restore is in flight.
        self._main_compact_task = None;
        self.surface_generation = self.surface_generation.wrapping_add(1);
        let restore_generation = self.surface_generation;
        if let Some(compacted) = self.main_compacted_state.as_mut() {
            compacted.generation = restore_generation;
        }

        let ns_window = self.ns_window;
        if ns_window == 0 {
            self.macos_compaction_disabled = true;
            self.visible = false;
            log::warn!("surface restore: main NSWindow unavailable; compaction disabled");
            return;
        }
        let Some(_mtm) = objc2::MainThreadMarker::new() else {
            self.macos_compaction_disabled = true;
            self.visible = false;
            log::warn!("surface restore: main-thread marker unavailable; compaction disabled");
            return;
        };
        // SAFETY: our own NSWindow pointer, main thread only.
        let window = unsafe { &*(ns_window as *const objc2_app_kit::NSWindow) };
        // Restore the minimum size first so the resize below isn't clamped
        // (doc §4.3).
        window.setContentMinSize(objc2_foundation::NSSize::new(
            state.content_min_size.0,
            state.content_min_size.1,
        ));

        let target = state.content_size;
        let target_w = target.0;
        let target_h = target.1;
        // Request the restore through the GPUI resize path so the renderer
        // rebuilds drawable-sized resources (doc §2.3).
        let requested = self.main_window.is_some_and(|handle| {
            cx.update_window(handle, |_view, window, _cx| {
                window.resize(size(px(target_w as f32), px(target_h as f32)));
            })
            .is_ok()
        });
        if !requested {
            // Fallback: set the content size synchronously via AppKit.
            window.setContentSize(objc2_foundation::NSSize::new(target_w, target_h));
        }
        log::debug!("surface restore: main → {target_w:.0}×{target_h:.0}");

        // Keep hotkey toggles and background reloads out until the restored
        // window is on screen and its first page has been loaded.
        self.main_show_pending = true;
        self._main_restore_task = Some(cx.spawn(async move |weak_self, cx| {
            let deadline = Instant::now() + Duration::from_millis(100);
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(10))
                    .await;
                let Some(this) = weak_self.upgrade() else {
                    return;
                };
                let (active, still_visible, reached) = this.update(cx, |wm, _cx| {
                    (
                        wm.surface_generation == restore_generation
                            && wm
                                .main_compacted_state
                                .as_ref()
                                .is_some_and(|s| s.generation == restore_generation),
                        wm.visible,
                        wm.macos_window_content_size_is(ns_window, target_w, target_h),
                    )
                });
                if !active || !still_visible {
                    return; // superseded or hidden again while restoring
                }
                if reached {
                    break;
                }
                if Instant::now() >= deadline {
                    // Never leave the user unable to open the window: force
                    // the size synchronously and disable further compaction.
                    this.update(cx, |wm, _cx| {
                        if wm.surface_generation != restore_generation
                            || wm
                                .main_compacted_state
                                .as_ref()
                                .is_none_or(|s| s.generation != restore_generation)
                        {
                            return;
                        }
                        wm.macos_compaction_disabled = true;
                        let Some(_mtm) = objc2::MainThreadMarker::new() else {
                            return;
                        };
                        // SAFETY: our own NSWindow pointer, main thread only.
                        let window = unsafe { &*(ns_window as *const objc2_app_kit::NSWindow) };
                        window.setContentSize(objc2_foundation::NSSize::new(target_w, target_h));
                    });
                    log::warn!(
                        "surface restore: main resize not confirmed within 100ms; \
                         compaction disabled (gen {restore_generation})"
                    );
                    break;
                }
            }

            // Size reached (or was forced) — show the window now.
            let Some(this) = weak_self.upgrade() else {
                return;
            };
            let shown = this.update(cx, |wm, _cx| {
                if !wm.visible
                    || wm.surface_generation != restore_generation
                    || wm
                        .main_compacted_state
                        .as_ref()
                        .is_none_or(|s| s.generation != restore_generation)
                {
                    return None;
                }
                // Clear the guard only in the same update that claims the
                // confirmed full-size window, before it is positioned and
                // ordered front. This prevents the 200 ms geometry poll from
                // ever observing an in-flight 1×1 restore as a normal
                // visible window.
                wm.main_compacted_state = None;
                Some((wm.calculate_position(), wm.ns_window))
            });
            // Position and order front outside the app borrow: the move must not
            // be made while an update is on the stack (see `position_ns_window`).
            // Nothing is awaited in between, so the window still appears at the
            // target position rather than jumping to it a frame later.
            if let Some((position, ns_window)) = shown {
                if let Some((x, y)) = position {
                    Self::position_ns_window(ns_window, x, y);
                }
                // Keep the existing activation semantics of `show_and_focus`
                // (doc §3.3): the app must be active before ordering front,
                // otherwise keyboard events keep going to the previous app.
                cx.update(|cx| cx.activate(true));
                Self::activate_ns_window(ns_window);
                log::debug!("surface restore: main window shown");
                this.update(cx, |wm, _cx| {
                    wm.suppress_until =
                        Some(Instant::now() + Duration::from_millis(SUPPRESS_DURATION_MS));
                });
                cx.background_executor()
                    .timer(Duration::from_millis(1))
                    .await;
                this.update(cx, |wm, cx| {
                    if wm.visible && wm.surface_generation == restore_generation {
                        wm.after_main_window_shown(cx);
                    }
                });
            }
        }));
    }

    /// Compact the hidden Quick Paste window to 1×1 (doc §3.4), mirroring
    /// `compact_main_macos_window`. The dynamic height is always re-applied by
    /// `show_quick_macos_window_deferred` on the next show, which re-applies
    /// the dynamic height through GPUI's resize path; only the minimum size
    /// needs to be restored here.
    #[cfg(target_os = "macos")]
    fn compact_quick_macos_window(&mut self, cx: &mut Context<Self>) {
        let Some(window_handle) = self.quick_window else {
            return;
        };
        if self.quick_ns_window == 0 || self.quick_compacted_state.is_some() {
            return;
        }
        let Some((content_w, content_h)) = self.macos_window_content_size(self.quick_ns_window)
        else {
            return;
        };
        if content_w <= 1.0 && content_h <= 1.0 {
            return; // already minimal
        }
        let Some(_mtm) = objc2::MainThreadMarker::new() else {
            return;
        };
        // SAFETY: our own NSWindow pointer, main thread only.
        let window = unsafe { &*(self.quick_ns_window as *const objc2_app_kit::NSWindow) };
        let min_size = window.contentMinSize();

        self.surface_generation = self.surface_generation.wrapping_add(1);
        let generation = self.surface_generation;
        self.quick_compacted_state = Some(MacosCompactedWindowState {
            content_size: (content_w, content_h),
            content_min_size: (min_size.width, min_size.height),
            // Quick Paste geometry is never persisted.
            saved_geometry: (0, 0, 0.0, 0.0),
            generation,
        });
        window.setContentMinSize(objc2_foundation::NSSize::new(1.0, 1.0));
        if cx
            .update_window(window_handle, |_view, window, _cx| {
                window.resize(size(px(1.0), px(1.0)));
            })
            .is_err()
        {
            window.setContentMinSize(min_size);
            self.quick_compacted_state = None;
            return;
        }

        log::debug!(
            "surface compact: quick {content_w:.0}×{content_h:.0} → 1×1 (gen {generation})"
        );
        let ns_window_ptr = self.quick_ns_window;
        self._quick_compact_task = Some(cx.spawn(async move |weak_self, cx| {
            let deadline = Instant::now() + Duration::from_millis(100);
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(10))
                    .await;
                let Some(this) = weak_self.upgrade() else {
                    return;
                };
                let (alive, still_hidden, reached) = this.update(cx, |wm, _cx| {
                    let alive = wm
                        .quick_compacted_state
                        .as_ref()
                        .is_some_and(|s| s.generation == generation)
                        && wm.surface_generation == generation;
                    let reached = wm.macos_window_content_size_is(ns_window_ptr, 1.0, 1.0);
                    (alive, !wm.quick_visible, reached)
                });
                if !alive || !still_hidden {
                    return; // superseded or re-shown before the shrink landed
                }
                if reached {
                    log::debug!("surface compact: quick 1×1 resize confirmed (gen {generation})");
                    clippi_core::platform::util::trim_process_working_set();
                    return;
                }
                if Instant::now() >= deadline {
                    log::warn!("surface compact: quick resize to 1×1 not confirmed within 100ms");
                    return;
                }
            }
        }));
    }

    /// Restore the Quick Paste window's compacted minimum size (doc §4.3) and
    /// hand off to the deferred show. The minimum size is restored first so
    /// AppKit cannot clamp the resize below; setting a minimum size never
    /// resizes the window, so it cannot re-enter GPUI and is safe to do inside
    /// this update.
    #[cfg(target_os = "macos")]
    fn restore_quick_macos_window(&mut self, x: i32, y: i32, height: f32, cx: &mut Context<Self>) {
        if self.quick_ns_window == 0 {
            // Window unavailable — drop the state so the next show uses the
            // normal positioning path.
            self.quick_compacted_state = None;
            return;
        }
        let Some(state) = self.quick_compacted_state.take() else {
            return;
        };
        if let Some(_mtm) = objc2::MainThreadMarker::new() {
            // SAFETY: our own NSWindow pointer, main thread only.
            let window = unsafe { &*(self.quick_ns_window as *const objc2_app_kit::NSWindow) };
            window.setContentMinSize(objc2_foundation::NSSize::new(
                state.content_min_size.0,
                state.content_min_size.1,
            ));
        }
        self.show_quick_macos_window_deferred(x, y, height, cx);
    }

    /// Apply the Quick Paste frame and order the popup front — deferred out of
    /// the current `WindowManager` update.
    ///
    /// AppKit reports a frame change synchronously (`setFrameSize:` for a
    /// resize, `windowDidMove:` for a move) and GPUI's macOS backend forwards
    /// both into `App::update`. Run while the poll loop already holds the app
    /// borrow, that nested update fails with `RefCell already borrowed` and is
    /// dropped. A dropped *resize* is fatal: the native window reaches the new
    /// size while GPUI's `viewport_size` stays at the old one, so after
    /// hidden-surface compaction every later frame is laid out into a 1×1
    /// viewport and culled down to a single quad — the "outline only" popup of
    /// issue #87.
    ///
    /// The size is therefore requested through GPUI's own platform path, which
    /// dispatches `setContentSize:` to the main queue instead of calling it
    /// inline, so AppKit's `setFrameSize:` runs after the current update
    /// released the borrow and `on_resize` can update `viewport_size`. The
    /// origin still goes through AppKit, where a dropped `windowDidMove:` costs
    /// nothing — see `position_quick_macos_window_origin`.
    ///
    /// The work runs from `cx.spawn()` after yielding, mirroring the Windows
    /// quick-window path, and the popup is ordered front only once the resize
    /// has been confirmed so it can never flash at the compacted size.
    #[cfg(target_os = "macos")]
    fn show_quick_macos_window_deferred(
        &mut self,
        x: i32,
        y: i32,
        height: f32,
        cx: &mut Context<Self>,
    ) {
        if self.quick_ns_window == 0 {
            return;
        }
        // Invalidate any in-flight compaction or restore for this window.
        self._quick_compact_task = None;
        self.surface_generation = self.surface_generation.wrapping_add(1);
        let generation = self.surface_generation;
        let ns_window = self.quick_ns_window;
        let target_w = QUICK_WINDOW_WIDTH as f64;
        let target_h = height as f64;

        self._quick_restore_task = Some(cx.spawn(async move |weak_self, cx| {
            // Yield until the WindowManager update that handled the hotkey has
            // released GPUI's app borrow; every step below re-enters GPUI and
            // would otherwise be dropped (see
            // `show_quick_macos_window_deferred`).
            cx.background_executor()
                .timer(Duration::from_millis(1))
                .await;

            let Some(this) = weak_self.upgrade() else {
                return;
            };
            let should_apply = this.update(cx, |wm, _cx| {
                wm.quick_visible && wm.surface_generation == generation
            });
            if !should_apply {
                return; // superseded, or hidden before the frame landed
            }

            // Size through GPUI's own path. `PlatformWindow::resize` on macOS
            // dispatches `setContentSize:` to the main queue instead of calling
            // it inline, so AppKit's `setFrameSize:` runs *after* the current
            // update released the app borrow and GPUI's `on_resize` can update
            // `viewport_size`. Calling AppKit's resize directly here would
            // re-enter the borrow we are currently inside.
            let window_handle = this.update(cx, |wm, _cx| wm.quick_window);
            if let Some(handle) = window_handle {
                let _ = cx.update_window(handle, |_view, window, _cx| {
                    window.resize(size(px(QUICK_WINDOW_WIDTH), px(height)));
                });
            }
            // Reposition through AppKit, outside the borrow for the same reason
            // the resize above goes through GPUI (see `position_ns_window`).
            let quick_ns_window = this.update(cx, |wm, _cx| wm.quick_ns_window);
            Self::position_ns_window(quick_ns_window, x, y);

            // Confirm the native size before showing so the popup can never
            // flash at the compacted 1×1 (or stale) size. The deadline keeps it
            // from being stuck hidden and disables compaction if a resize
            // misbehaves.
            let deadline = Instant::now() + Duration::from_millis(100);
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(5))
                    .await;
                let Some(this) = weak_self.upgrade() else {
                    return;
                };
                let decision = this.update(cx, |wm, _cx| {
                    if !wm.quick_visible || wm.surface_generation != generation {
                        return Some(false);
                    }
                    if wm.macos_window_content_size_is(ns_window, target_w, target_h) {
                        Some(true)
                    } else if Instant::now() >= deadline {
                        wm.macos_compaction_disabled = true;
                        log::warn!(
                            "quick show: resize not confirmed within 100ms; \
                                 compaction disabled (gen {generation})"
                        );
                        Some(true)
                    } else {
                        None
                    }
                });
                match decision {
                    Some(true) => {
                        this.update(cx, |wm, _cx| {
                            if wm.quick_visible && wm.surface_generation == generation {
                                wm.show_quick_macos_window();
                            }
                        });
                        return;
                    }
                    Some(false) => return,
                    None => {}
                }
            }
        }));
    }

    #[cfg(target_os = "macos")]
    fn show_quick_macos_window(&self) {
        if self.quick_ns_window == 0 {
            return;
        }
        unsafe {
            let window = &*(self.quick_ns_window as *const objc2_app_kit::NSWindow);
            window.orderFrontRegardless();
        }
    }

    #[cfg(target_os = "macos")]
    fn hide_quick_macos_window(&self) {
        if self.quick_ns_window == 0 {
            return;
        }
        unsafe {
            let window = &*(self.quick_ns_window as *const objc2_app_kit::NSWindow);
            window.orderOut(None);
        }
    }

    /// Move a native window's top-left origin through AppKit.
    ///
    /// `setFrameTopLeftPoint:` reports the move synchronously through AppKit's
    /// `windowDidMove:`, which GPUI forwards to `App::update` through `AsyncApp`.
    /// That cannot borrow the app a second time, so calling this while an update
    /// is still on the stack drops the callback and leaves GPUI's cached scale
    /// factor, viewport size and display id describing the screen the window
    /// just left — the issue #87 failure class. Every caller therefore runs in a
    /// task body, after the update that decided the position has returned.
    #[cfg(target_os = "macos")]
    fn position_ns_window(ns_window: isize, x: i32, y: i32) {
        if ns_window == 0 {
            return;
        }
        let Some(primary_height) = monitor::primary_screen_height() else {
            return;
        };
        let top = primary_height - y as f64;
        // SAFETY: our own NSWindow pointer, main thread only.
        unsafe {
            let window = &*(ns_window as *const objc2_app_kit::NSWindow);
            window.setFrameTopLeftPoint(objc2_foundation::NSPoint::new(x as f64, top));
        }
    }

    #[cfg(target_os = "macos")]
    fn hide_macos_window(&self) {
        if self.ns_window == 0 {
            return;
        }
        unsafe {
            let window = &*(self.ns_window as *const objc2_app_kit::NSWindow);
            window.orderOut(None);
        }
    }

    #[cfg(target_os = "macos")]
    fn activate_macos_window(&self) {
        Self::activate_ns_window(self.ns_window);
    }

    /// Bring a native window to the front and make it key.
    ///
    /// Unlike the frame setters this is safe inside an app borrow: AppKit's
    /// key-window notification reaches GPUI through the executor instead of a
    /// nested `App::update`.
    #[cfg(target_os = "macos")]
    fn activate_ns_window(ns_window: isize) {
        if ns_window == 0 {
            return;
        }
        // SAFETY: our own NSWindow pointer, main thread only.
        unsafe {
            let window = &*(ns_window as *const objc2_app_kit::NSWindow);
            window.makeKeyAndOrderFront(None);
        }
    }

    pub fn set_pinned(&mut self, pinned: bool, cx: &mut Context<Self>) {
        self.pinned = pinned;

        // --- Platform-level topmost / floating window control ---
        #[cfg(target_os = "windows")]
        {
            use windows_sys::Win32::UI::WindowsAndMessaging::{
                SetWindowPos, HWND_NOTOPMOST, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
                SWP_SHOWWINDOW,
            };
            let hwnd = self.hwnd as *mut std::ffi::c_void;
            if !hwnd.is_null() {
                let insert_after = if pinned { HWND_TOPMOST } else { HWND_NOTOPMOST };
                // SAFETY: HWND is our own window. `SetWindowPos` with
                // SWP_NOMOVE|SWP_NOSIZE|SWP_NOACTIVATE only changes Z-order.
                unsafe {
                    SetWindowPos(
                        hwnd,
                        insert_after,
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
                    );
                }
            }
        }
        #[cfg(target_os = "macos")]
        {
            if self.ns_window != 0 {
                let level = if pinned {
                    objc2_app_kit::NSFloatingWindowLevel
                } else {
                    objc2_app_kit::NSNormalWindowLevel
                };
                unsafe {
                    let window = &*(self.ns_window as *const objc2_app_kit::NSWindow);
                    window.setLevel(level);
                }
            }
        }

        #[cfg(any(target_os = "windows", target_os = "macos"))]
        if let Some(attachment) = &self.sidebar_attachment {
            attachment.refresh();
        }
        cx.emit(WindowManagerEvent::PinnedChanged(pinned));
    }

    pub fn set_auto_hide(&mut self, auto_hide: bool) {
        self.auto_hide = auto_hide;
    }

    /// Apply taskbar / Dock icon visibility based on settings.
    /// On Windows: toggles WS_EX_TOOLWINDOW extended style.
    /// On macOS: toggles NSApplication activation policy.
    pub fn apply_taskbar_visibility(&self, hide: bool, _cx: &mut Context<Self>) {
        #[cfg(target_os = "windows")]
        {
            use windows_sys::Win32::UI::WindowsAndMessaging::{
                GetWindowLongW, SetWindowLongW, SetWindowPos, GWL_EXSTYLE, SWP_FRAMECHANGED,
                SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, WS_EX_APPWINDOW,
                WS_EX_TOOLWINDOW,
            };

            let hwnd = self.hwnd as *mut std::ffi::c_void;
            if hwnd.is_null() {
                return;
            }

            // SAFETY: HWND is our own window. `GetWindowLongW`/`SetWindowLongW`
            // read/write our own extended style bits. `SetWindowPos` with
            // SWP_FRAMECHANGED forces a taskbar re-evaluation.
            unsafe {
                let mut ex_style = GetWindowLongW(hwnd, GWL_EXSTYLE);
                if hide {
                    // Remove APPWINDOW (forces taskbar) and add TOOLWINDOW (hides from taskbar)
                    ex_style &= !(WS_EX_APPWINDOW as i32);
                    ex_style |= WS_EX_TOOLWINDOW as i32;
                } else {
                    // Restore APPWINDOW (show in taskbar) and remove TOOLWINDOW
                    ex_style |= WS_EX_APPWINDOW as i32;
                    ex_style &= !(WS_EX_TOOLWINDOW as i32);
                }
                SetWindowLongW(hwnd, GWL_EXSTYLE, ex_style);
                // --- Force Windows to re-evaluate the window's taskbar button ---
                SetWindowPos(
                    hwnd,
                    std::ptr::null_mut(),
                    0,
                    0,
                    0,
                    0,
                    SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOZORDER,
                );
            }
        }
        #[cfg(target_os = "macos")]
        {
            let Some(mtm) = objc2::MainThreadMarker::new() else {
                return;
            };
            let app = objc2_app_kit::NSApplication::sharedApplication(mtm);
            let policy = if hide {
                objc2_app_kit::NSApplicationActivationPolicy::Accessory
            } else {
                objc2_app_kit::NSApplicationActivationPolicy::Regular
            };
            if !app.setActivationPolicy(policy) {
                log::warn!("Failed to set macOS activation policy for Dock icon visibility");
            }
        }
        #[cfg(not(any(target_os = "windows", target_os = "macos")))]
        {
            let _ = hide;
            let _ = _cx;
        }
    }

    #[cfg(any(target_os = "windows", target_os = "macos"))]
    pub fn set_hide_taskbar_icon(&mut self, hide: bool, cx: &mut Context<Self>) {
        self.apply_taskbar_visibility(hide, cx);
    }

    /// Update tray menu texts when language changes.
    pub fn update_tray_language(&mut self) {
        if let Some(ref mut tray) = self.tray {
            tray.update_language();
        }
    }

    pub fn set_position_mode(&mut self, mode: PositionMode) {
        self.position_mode = mode;
    }

    pub fn start_hotkey_recording(&mut self, cx: &mut Context<Self>) {
        // 接管与主快捷键是两套独立绑定：录制主快捷键只临时注销全部注册，
        // 结束后 register() 会同时恢复主快捷键与 Win+V 接管。
        if let Some(ref mut hk) = self.hotkey {
            hk.unregister();
            hk.start_recording();
            self.start_recording_poll(cx);
        }
    }

    /// Start recording the quick window hotkey.
    pub fn start_quick_hotkey_recording(&mut self, cx: &mut Context<Self>) {
        if let Some(ref mut hk) = self.hotkey {
            hk.unregister();
            hk.start_recording();
            self.start_recording_poll(cx);
        }
    }

    /// Reload quick hotkey registration (called when quick window is enabled).
    pub fn reload_quick_hotkey(&mut self, cx: &mut Context<Self>) {
        let quick_hotkey = self.state.read(cx).settings.quick_hotkey.clone();
        if let Some(ref mut hk) = self.hotkey {
            if let Err(e) = hk.update_quick_hotkey(&quick_hotkey) {
                self.state.update(cx, |state, _cx| {
                    state.settings.quick_hotkey_enabled = false;
                    state.settings.save();
                    state.toast_message = Some(e);
                    state.toast_is_warning = true;
                });
            }
            hk.set_quick_actions_enabled(false);
        }
    }

    /// Disable quick hotkey (called when quick window is disabled).
    pub fn disable_quick_hotkey(&mut self) {
        if let Some(ref mut hk) = self.hotkey {
            let _ = hk.update_quick_hotkey("");
        }
    }

    /// Start recording the 「快捷粘贴纯文本」hotkey (spec §2.6).
    /// The settings UI sets `AppState::recording_paste_plain_hotkey` before
    /// calling this, mirroring the quick-hotkey card flow.
    ///
    /// Consumed by the settings hotkey tab (rites-ui, phase 1).
    pub fn start_paste_plain_hotkey_recording(&mut self, cx: &mut Context<Self>) {
        if let Some(ref mut hk) = self.hotkey {
            hk.unregister();
            hk.start_recording();
            self.start_recording_poll(cx);
        }
    }

    /// Cancel a paste-plain hotkey recording — re-register the global hotkeys
    /// and clear the recording flag.
    ///
    /// Currently unreferenced: recording cancel is handled by the poll's
    /// `HotkeyRecordingPress::Cancel` branch and by
    /// [`cancel_active_hotkey_recording`] (Esc in RootView), both of which
    /// reset `recording_paste_plain_hotkey`. Kept as the public entry point
    /// for any future UI cancel path (mirrors `start_paste_plain_hotkey_recording`).
    #[allow(dead_code)]
    pub fn cancel_paste_plain_hotkey_recording(&mut self, cx: &mut Context<Self>) {
        self.state.update(cx, |state, _cx| {
            state.recording_paste_plain_hotkey = false;
            state.pending_single_hotkey = None;
        });
        if let Some(ref mut hk) = self.hotkey {
            hk.finish_recording();
            hk.register();
        }
    }

    /// Clear the paste-plain hotkey: unregister immediately and persist the
    /// empty value (spec §2.4 清空即停用). Other hotkeys are unaffected.
    ///
    /// Consumed by the settings hotkey tab (rites-ui, phase 1).
    pub fn clear_paste_plain_hotkey(&mut self, cx: &mut Context<Self>) {
        if let Some(ref mut hk) = self.hotkey {
            let _ = hk.update_paste_plain_hotkey("");
        }
        self.state.update(cx, |state, _cx| {
            state.settings.paste_plain_hotkey.clear();
            state.settings.save();
        });
        if self.state.read(cx).recording_paste_plain_hotkey {
            self.cancel_active_hotkey_recording(cx);
        }
        cx.notify();
    }

    /// Reload the paste-plain hotkey registration from settings (recording
    /// commits via poll_recording; this covers external apply paths).
    pub fn reload_paste_plain_hotkey(&mut self, cx: &mut Context<Self>) {
        let hotkey = self.state.read(cx).settings.paste_plain_hotkey.clone();
        if let Some(ref mut hk) = self.hotkey {
            if let Err(e) = hk.update_paste_plain_hotkey(&hotkey) {
                self.state.update(cx, |state, _cx| {
                    state.toast_message = Some(e);
                    state.toast_is_warning = true;
                });
            }
        }
    }

    /// Start recording a paste shortcut for the given app.
    pub fn start_paste_shortcut_recording(&mut self, app_name: String, cx: &mut Context<Self>) {
        self.recording_paste_shortcut_app = Some(app_name);
        self.start_hotkey_recording(cx); // reuse recording infra
        if let Some(hotkey) = &mut self.hotkey {
            hotkey.restrict_recording_to_keyboard();
        }
    }

    /// Cancel a paste shortcut recording — re-register the global hotkey
    /// and clear the recording flag.
    pub fn cancel_paste_shortcut_recording(&mut self) {
        self.recording_paste_shortcut_app = None;
        if let Some(ref mut hk) = self.hotkey {
            hk.finish_recording();
            hk.register();
        }
    }

    /// Start recording a per-item custom hotkey.
    pub fn start_item_hotkey_recording(&mut self, id: i64, format: String, cx: &mut Context<Self>) {
        self.recording_item_hotkey_id = Some(id);
        self.recording_item_hotkey_format = Some(format);
        self.recording_latest_slot = None;
        if let Some(ref mut hk) = self.hotkey {
            hk.start_custom_recording();
            self.start_recording_poll(cx);
        }
    }

    pub fn update_recording_item_hotkey_format(&mut self, format: String) {
        if self.recording_item_hotkey_id.is_some() {
            self.recording_item_hotkey_format = Some(format);
        }
    }

    pub fn recording_latest_slot(&self) -> Option<usize> {
        self.recording_latest_slot
    }

    /// Start recording a latest-N slot hotkey.
    pub fn start_latest_slot_recording(&mut self, slot: usize, cx: &mut Context<Self>) {
        self.recording_latest_slot = Some(slot);
        self.recording_item_hotkey_id = None;
        self.recording_item_hotkey_format = None;
        if let Some(ref mut hk) = self.hotkey {
            hk.start_custom_recording();
            self.start_recording_poll(cx);
        }
    }

    /// Unregister a latest-N slot hotkey (called from settings popup clear button).
    pub fn unregister_latest_slot_hotkey(&mut self, slot: usize) {
        if let Some(ref mut hk) = self.hotkey {
            hk.unregister_latest_hotkey(slot);
        }
    }

    /// Unregister a per-item hotkey (called when item is deleted or hotkey cleared).
    pub fn unregister_item_hotkey_if_set(&mut self, id: i64) {
        if let Some(ref mut hk) = self.hotkey {
            hk.unregister_item_hotkey(id);
        }
    }

    /// Cancel any custom recording (per-item or latest-N).
    pub fn cancel_custom_recording(&mut self, cx: &mut Context<Self>) {
        self.recording_item_hotkey_id = None;
        self.recording_item_hotkey_format = None;
        self.recording_latest_slot = None;
        if let Some(ref mut hk) = self.hotkey {
            hk.finish_recording();
            hk.register();
        }
        self.state.update(cx, |state, _cx| {
            state.pending_single_hotkey = None;
        });
    }

    /// Cancel the currently active hotkey recording, if any.
    pub fn cancel_active_hotkey_recording(&mut self, cx: &mut Context<Self>) -> bool {
        let state_recording = self.state.read(cx).hotkey_recording
            || self.state.read(cx).recording_quick_hotkey
            || self.recording_paste_shortcut_app.is_some()
            || self.recording_item_hotkey_id.is_some()
            || self.recording_latest_slot.is_some()
            || self
                .hotkey
                .as_ref()
                .is_some_and(|hotkey| hotkey.is_recording());
        if !state_recording {
            return false;
        }

        self._recording_poll_task = None;
        self.recording_paste_shortcut_app = None;
        self.recording_item_hotkey_id = None;
        self.recording_item_hotkey_format = None;
        self.recording_latest_slot = None;
        self.state.update(cx, |state, _cx| {
            state.hotkey_recording = false;
            state.recording_quick_hotkey = false;
            state.recording_paste_plain_hotkey = false;
            state.pending_single_hotkey = None;
            if state.toast_message.as_deref() == Some(I18nKey::HotkeyModifierAwaiting.text()) {
                state.toast_message = None;
            }
        });
        if let Some(ref mut hk) = self.hotkey {
            hk.finish_recording();
            hk.register();
        }
        cx.emit(WindowManagerEvent::HotkeyRecordingComplete);
        cx.notify();
        true
    }

    /// Confirm the first modifier-less key as a single-press hotkey.
    pub fn confirm_pending_single_hotkey(&mut self, cx: &mut Context<Self>) -> bool {
        let confirmed = self
            .hotkey
            .as_mut()
            .is_some_and(|hotkey| hotkey.confirm_pending_single());
        if confirmed {
            // Commit through the normal registration/persistence path inside
            // this click callback, before another recording poll can run.
            self.poll_recording(cx);
            cx.notify();
        }
        confirmed
    }

    /// Register the item hotkey that was just recorded.
    fn commit_item_hotkey(&mut self, id: i64, hotkey: &str, format: &str, cx: &mut Context<Self>) {
        let state = self.state.clone();
        if let Some(ref mut hk) = self.hotkey {
            match hk.register_item_hotkey(id, hotkey) {
                Ok(()) => {
                    state.update(cx, move |s, _cx| {
                        s.update_item_hotkey(id, hotkey, format);
                    });
                }
                Err(e) => {
                    state.update(cx, |s, _cx| {
                        s.toast_message = Some(e);
                        s.toast_is_warning = true;
                    });
                }
            }
        }
        self.cancel_custom_recording(cx);
        cx.emit(WindowManagerEvent::HotkeyRecordingComplete);
        cx.notify();
    }

    /// Register the latest-N slot hotkey that was just recorded.
    fn commit_latest_hotkey(&mut self, slot: usize, hotkey: &str, cx: &mut Context<Self>) {
        let state = self.state.clone();
        if let Some(ref mut hk) = self.hotkey {
            match hk.register_latest_hotkey(slot, hotkey) {
                Ok(()) => {
                    state.update(cx, |s, _cx| {
                        if slot < s.settings.latest_hotkeys.len() {
                            s.settings.latest_hotkeys[slot].hotkey = hotkey.to_string();
                            s.settings.save();
                        }
                    });
                }
                Err(e) => {
                    state.update(cx, |s, _cx| {
                        s.toast_message = Some(e);
                        s.toast_is_warning = true;
                    });
                }
            }
        }
        self.cancel_custom_recording(cx);
        cx.emit(WindowManagerEvent::HotkeyRecordingComplete);
        cx.notify();
    }

    pub fn toggle_sync_auto_enabled(&mut self, cx: &mut Context<Self>) {
        let settings = self.state.update(cx, |state, _cx| {
            let next = !state.settings.sync_auto_enabled;
            state.settings.sync_auto_enabled = next;
            if next {
                // 重新打开：按记忆恢复后端启用状态
                let saved_ids = &state.settings.saved_enabled_backend_ids;
                for backend in state.settings.sync_backends.iter_mut() {
                    backend.enabled = saved_ids.contains(&backend.id);
                }
            } else {
                // 关闭：保存当前启用状态，再全部关闭
                state.settings.saved_enabled_backend_ids = state
                    .settings
                    .sync_backends
                    .iter()
                    .filter(|b| b.enabled)
                    .map(|b| b.id.clone())
                    .collect();
                for backend in state.settings.sync_backends.iter_mut() {
                    backend.enabled = false;
                }
            }
            state.settings.save();
            state.sync = clippi_core::state::sync::SyncState::from_settings(&state.settings);
            Some(state.settings.clone())
        });
        if let Some(settings) = settings {
            self.sync_service.reload_from_settings(&settings);
            if settings.sync_auto_enabled {
                self.sync_service.trigger_pull_all();
            }
            cx.emit(WindowManagerEvent::SyncChanged);
        } else {
            cx.emit(WindowManagerEvent::SyncChanged);
        }
    }

    pub fn toggle_transfer_station(&mut self, cx: &mut Context<Self>) {
        let settings = self.state.update(cx, |state, _cx| {
            if state.settings.transfer_station_enabled && state.transfer_busy {
                state.toast_message = Some(I18nKey::TransferBusy.text().into());
                return state.settings.clone();
            }
            let has_backend = state
                .settings
                .sync_backends
                .iter()
                .any(|backend| backend.enabled);
            if !state.settings.transfer_station_enabled && !has_backend {
                state.toast_message = Some(I18nKey::TransferNoBackend.text().into());
                return state.settings.clone();
            }
            state.settings.transfer_station_enabled = !state.settings.transfer_station_enabled;
            if state.settings.transfer_station_enabled
                && !state.settings.sync_backends.iter().any(|backend| {
                    backend.enabled && backend.id == state.settings.transfer_backend_id
                })
            {
                state.settings.transfer_backend_id = state
                    .settings
                    .sync_backends
                    .iter()
                    .find(|backend| backend.enabled)
                    .map(|backend| backend.id.clone())
                    .unwrap_or_default();
            }
            if !state.settings.transfer_station_enabled {
                state.transfer_filter_active = false;
                state.pending_transfer_commands.clear();
                state.pending_transfer_downloads.clear();
                state.pending_transfer_uploads.clear();
            }
            state.settings.save();
            state.settings.clone()
        });
        self.transfer_service.reload_from_settings(&settings);
        cx.emit(WindowManagerEvent::SyncChanged);
        cx.emit(WindowManagerEvent::ClipboardChanged);
    }

    pub fn set_transfer_retention_days(&mut self, days: u32, cx: &mut Context<Self>) {
        self.state.update(cx, |state, _cx| {
            state.settings.transfer_retention_days = days;
            state.settings.save();
        });
        cx.emit(WindowManagerEvent::SyncChanged);
    }

    pub fn set_transfer_backend(&mut self, id: &str, cx: &mut Context<Self>) {
        let settings = self.state.update(cx, |state, _cx| {
            if state.transfer_busy && state.settings.transfer_backend_id != id {
                state.toast_message = Some(I18nKey::TransferBusy.text().into());
                return state.settings.clone();
            }
            if state
                .settings
                .sync_backends
                .iter()
                .any(|backend| backend.enabled && backend.id == id)
            {
                state.settings.transfer_backend_id = id.to_string();
                state.transfer_entries.clear();
                state.pending_transfer_downloads.clear();
                state.pending_transfer_uploads.clear();
                if state.transfer_filter_active {
                    state.pending_transfer_commands.push_back(
                        clippi_core::services::transfer_station::TransferCommand::Refresh,
                    );
                }
                state.settings.save();
            }
            state.settings.clone()
        });
        self.transfer_service.reload_from_settings(&settings);
        cx.emit(WindowManagerEvent::SyncChanged);
        cx.emit(WindowManagerEvent::ClipboardChanged);
    }

    pub fn toggle_sync_favorites_only(&mut self, cx: &mut Context<Self>) {
        let settings = self.state.update(cx, |state, _cx| {
            state.settings.sync_favorites_only = !state.settings.sync_favorites_only;
            state.settings.save();
            state.sync.favorites_only = state.settings.sync_favorites_only;
            state.settings.clone()
        });
        self.sync_service.reload_from_settings(&settings);
        cx.emit(WindowManagerEvent::SyncChanged);
    }

    pub fn toggle_sync_include_images(&mut self, cx: &mut Context<Self>) {
        let settings = self.state.update(cx, |state, _cx| {
            state.settings.sync_include_images = !state.settings.sync_include_images;
            // If turning off include_images, also turn off compress_images
            if !state.settings.sync_include_images {
                state.settings.sync_compress_images = false;
            }
            state.settings.save();
            state.sync.include_images = state.settings.sync_include_images;
            state.sync.compress_images = state.settings.sync_compress_images;
            state.settings.clone()
        });
        self.sync_service.reload_from_settings(&settings);
        cx.emit(WindowManagerEvent::SyncChanged);
    }

    pub fn toggle_sync_compress_images(&mut self, cx: &mut Context<Self>) {
        let settings = self.state.update(cx, |state, _cx| {
            state.settings.sync_compress_images = !state.settings.sync_compress_images;
            state.settings.save();
            state.sync.compress_images = state.settings.sync_compress_images;
            state.settings.clone()
        });
        self.sync_service.reload_from_settings(&settings);
        cx.emit(WindowManagerEvent::SyncChanged);
    }

    pub fn set_backend_sync_interval(&mut self, id: &str, secs: u64, cx: &mut Context<Self>) {
        let settings = self.state.update(cx, |state, _cx| {
            if let Some(config) = state.settings.sync_backends.iter_mut().find(|c| c.id == id) {
                config.sync_interval_secs = Some(secs);
                state.settings.save();
            }
            state.sync = clippi_core::state::sync::SyncState::from_settings(&state.settings);
            state.settings.clone()
        });
        self.sync_service.reload_from_settings(&settings);
        cx.emit(WindowManagerEvent::SyncChanged);
    }

    pub fn sync_backend_now(&mut self, id: &str, cx: &mut Context<Self>) {
        self.sync_service.trigger_backend_sync(id);
        cx.emit(WindowManagerEvent::SyncChanged);
    }

    /// Shared helper: push a new backend config and sync state.
    fn _add_backend_config(
        &mut self,
        config: clippi_core::core::settings::BackendConfig,
        cx: &mut Context<Self>,
    ) {
        if !self.state.read(cx).settings.sync_auto_enabled {
            return;
        }
        let settings = self.state.update(cx, |state, _cx| {
            state.settings.sync_backends.push(config);
            state.settings.save();
            state.sync = clippi_core::state::sync::SyncState::from_settings(&state.settings);
            state.settings.clone()
        });
        self.sync_service.reload_from_settings(&settings);
        cx.emit(WindowManagerEvent::SyncChanged);
    }

    /// Shared helper: update an existing backend and sync state.
    fn _update_backend_and_sync(&mut self, cx: &mut Context<Self>) {
        let settings = self.state.update(cx, |state, _cx| {
            state.sync = clippi_core::state::sync::SyncState::from_settings(&state.settings);
            state.settings.clone()
        });
        self.sync_service.reload_from_settings(&settings);
        cx.emit(WindowManagerEvent::SyncChanged);
    }

    pub fn add_local_folder_backend(
        &mut self,
        name: String,
        folder_path: String,
        cx: &mut Context<Self>,
    ) {
        self._add_backend_config(
            clippi_core::core::settings::BackendConfig {
                id: clippi_core::core::settings::generate_id(),
                enabled: true,
                backend_type: "local_folder".into(),
                name,
                folder_path,
                device_name: String::new(),
                last_sync_at: String::new(),
                last_item_count: 0,
                last_tag_count: 0,
                sync_interval_secs: Some(60),
                webdav_url: String::new(),
                webdav_root_url: String::new(),
                webdav_path: String::new(),
                webdav_username: String::new(),
                webdav_password: String::new(),
            },
            cx,
        );
    }

    pub fn add_webdav_backend(&mut self, form: WebDavBackendForm, cx: &mut Context<Self>) {
        let url = clippi_core::core::settings::compose_webdav_url(&form.root_url, &form.path);
        self._add_backend_config(
            clippi_core::core::settings::BackendConfig {
                id: clippi_core::core::settings::generate_id(),
                enabled: true,
                backend_type: "webdav".into(),
                name: form.name,
                folder_path: String::new(),
                device_name: clippi_core::services::backends::local_folder::hostname(),
                last_sync_at: String::new(),
                last_item_count: 0,
                last_tag_count: 0,
                sync_interval_secs: Some(600),
                webdav_url: url,
                webdav_root_url: form.root_url.trim().trim_end_matches('/').to_string(),
                webdav_path: form.path.trim().trim_matches('/').to_string(),
                webdav_username: form.username,
                webdav_password: form.password,
            },
            cx,
        );
    }

    pub fn edit_backend(
        &mut self,
        id: &str,
        name: String,
        folder_path: String,
        cx: &mut Context<Self>,
    ) {
        if !self.state.read(cx).settings.sync_auto_enabled {
            return;
        }
        self.state.update(cx, |state, _cx| {
            if let Some(config) = state.settings.sync_backends.iter_mut().find(|c| c.id == id) {
                config.name = name;
                config.folder_path = folder_path;
                state.settings.save();
            }
        });
        self._update_backend_and_sync(cx);
    }

    pub fn edit_webdav_backend(
        &mut self,
        id: &str,
        form: WebDavBackendForm,
        cx: &mut Context<Self>,
    ) {
        if !self.state.read(cx).settings.sync_auto_enabled {
            return;
        }
        let url = clippi_core::core::settings::compose_webdav_url(&form.root_url, &form.path);
        self.state.update(cx, |state, _cx| {
            if let Some(config) = state.settings.sync_backends.iter_mut().find(|c| c.id == id) {
                config.name = form.name;
                config.webdav_url = url;
                config.webdav_root_url = form.root_url.trim().trim_end_matches('/').to_string();
                config.webdav_path = form.path.trim().trim_matches('/').to_string();
                config.webdav_username = form.username;
                if !form.password.is_empty() {
                    config.webdav_password = form.password;
                }
                state.settings.save();
            }
        });
        self._update_backend_and_sync(cx);
    }

    pub fn remove_sync_backend(&mut self, id: &str, cx: &mut Context<Self>) {
        if !self.state.read(cx).settings.sync_auto_enabled {
            return;
        }
        let settings = self.state.update(cx, |state, _cx| {
            state
                .settings
                .sync_backends
                .retain(|config| config.id != id);
            state.settings.save();
            state.sync = clippi_core::state::sync::SyncState::from_settings(&state.settings);
            state.settings.clone()
        });
        self.sync_service.reload_from_settings(&settings);
        cx.emit(WindowManagerEvent::SyncChanged);
    }

    pub fn toggle_sync_backend(&mut self, id: &str, cx: &mut Context<Self>) {
        if !self.state.read(cx).settings.sync_auto_enabled {
            return;
        }
        let (settings, enabled) = self.state.update(cx, |state, _cx| {
            let mut enabled = false;
            if let Some(config) = state.settings.sync_backends.iter_mut().find(|c| c.id == id) {
                config.enabled = !config.enabled;
                enabled = config.enabled;
                state.settings.save();
            }
            state.sync = clippi_core::state::sync::SyncState::from_settings(&state.settings);
            (state.settings.clone(), enabled)
        });
        self.sync_service.reload_from_settings(&settings);
        if enabled {
            self.sync_service.trigger_backend_sync(id);
        }
        cx.emit(WindowManagerEvent::SyncChanged);
    }

    /// Apply system window behavior blocking (double-click maximize, Aero Snap, etc.)
    /// while preserving manual window resize.
    ///
    /// On Windows:
    /// - Removes `WS_MAXIMIZEBOX` to disable maximize button + double-click maximize.
    /// - Keeps `WS_THICKFRAME` so manual resize handles remain functional.
    /// - Installs a window subclass that intercepts `WM_WINDOWPOSCHANGING` during
    ///   title-bar drags to prevent Aero Snap (edge-triggered auto-resize).
    pub fn set_block_system_window_behaviors(&mut self, block: bool, _cx: &mut Context<Self>) {
        #[cfg(target_os = "windows")]
        {
            use windows_sys::Win32::UI::WindowsAndMessaging::{
                GetWindowLongW, SetWindowLongPtrW, SetWindowLongW, SetWindowPos, GWLP_WNDPROC,
                GWL_STYLE, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER,
                WS_MAXIMIZEBOX,
            };

            BLOCK_SYSTEM_WINDOW_BEHAVIORS.store(block, Ordering::Release);

            let hwnd = self.hwnd as *mut std::ffi::c_void;
            if hwnd.is_null() {
                return;
            }

            // SAFETY: HWND is our own window. `GetWindowLongW`/`SetWindowLongW`
            // read/write our own style bits. We only toggle MAXIMIZEBOX —
            // THICKFRAME (resize handles) is intentionally left untouched so
            // manual resize still works.
            unsafe {
                // --- Toggle WS_MAXIMIZEBOX window style ---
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

                // --- Install window subclass to intercept Aero Snap ---
                // We replace the window procedure once; the subclass proc checks
                // the BLOCK_SYSTEM_WINDOW_BEHAVIORS flag on every message.
                if block && ORIGINAL_WNDPROC.load(Ordering::Acquire) == 0 {
                    let old_proc = SetWindowLongPtrW(
                        hwnd,
                        GWLP_WNDPROC,
                        clippi_subclass_proc as *const () as isize,
                    );
                    ORIGINAL_WNDPROC.store(old_proc, Ordering::Release);
                }
            }
        }
        #[cfg(not(target_os = "windows"))]
        {
            let _ = block;
            let _ = _cx;
        }
    }

    /// Replace the internal blacklist with the given list (used for sync from settings).
    pub fn set_blacklist(&mut self, blacklist: Vec<String>) {
        self.blacklist = blacklist;
    }

    /// Push the clipboard-app blacklist snapshot to the listener thread.
    /// Call after every add / remove so the next poll picks up the change.
    pub fn set_clipboard_app_blacklist(&self, blacklist: Vec<String>) {
        self.clipboard_service.set_app_blacklist(blacklist);
    }

    pub fn set_record_images(&self, enabled: bool) {
        self.clipboard_service.set_record_images(enabled);
    }

    pub fn set_record_files(&self, enabled: bool) {
        self.clipboard_service.set_record_files(enabled);
    }

    // ─── Update ──────────────────────────────────────────────────────────────

    /// Poll the shared update state from background threads and emit events.
    fn poll_update(&mut self, cx: &mut Context<Self>) {
        // Read the phase first, then publish any resolved metadata before
        // exposing ReadyToRestart. A worker publishes metadata before phases.
        let current = self.pending_update_phase.lock().ok().and_then(|mut phase| {
            if *phase == update::UpdatePhase::Idle {
                None
            } else {
                Some(std::mem::replace(&mut *phase, update::UpdatePhase::Idle))
            }
        });
        if let Ok(mut pending) = self.pending_download_info.lock() {
            if let Some(info) = pending.take() {
                self.state
                    .update(cx, |s, _| s.update_available = Some(info));
            }
        }
        if let Some(current) = current {
            if current == update::UpdatePhase::UpToDate {
                self.state.update(cx, |s, _| s.update_available = None);
                if let Some(ref mut tray) = self.tray {
                    tray.set_update_available(false);
                }
            }
            self.state
                .update(cx, |s, _| s.update_phase = current.clone());
            cx.emit(WindowManagerEvent::UpdateProgress(current));
        }

        // 2. Check restart installer result (non-blocking — see do_update_restart)
        let is_installing = self.state.read(cx).update_phase == update::UpdatePhase::Installing;
        let restart_result: Option<Result<(), String>> = if is_installing {
            self.pending_restart_result
                .lock()
                .ok()
                .and_then(|mut p| p.take())
        } else {
            None
        };
        if let Some(result) = restart_result {
            match result {
                Ok(()) => {
                    log::info!("Windows silent update installer launched");
                    self.prepare_shutdown(cx);
                    cx.quit();
                    return; // Don't continue polling after quit
                }
                Err(error) => {
                    log::error!("Failed to launch prepared update: {error}");
                    let message = update::user_message_for_kind(update::UpdateErrorKind::Launch);
                    self.state.update(cx, |state, _| {
                        state.update_phase = update::UpdatePhase::Error(message.clone())
                    });
                    cx.emit(WindowManagerEvent::UpdateProgress(
                        update::UpdatePhase::Error(message),
                    ));
                }
            }
        }

        // 3. Read update info from background thread
        if let Ok(mut pending) = self.pending_update.lock() {
            if let Some(info) = pending.take() {
                log::info!(
                    "Update available: {} -> {}",
                    env!("CARGO_PKG_VERSION"),
                    info.latest_version
                );
                self.state
                    .update(cx, |s, _| s.update_available = Some(info.clone()));
                // Update tray red dot
                if let Some(ref mut tray) = self.tray {
                    tray.set_update_available(true);
                }
                cx.emit(WindowManagerEvent::UpdateAvailable);
            }
        }

        // 4. Periodic check: use the software update frequency and persist
        // attempt time, so offline restarts do not repeatedly surface errors.
        // The due check borrows the two fields it needs instead of cloning the
        // whole settings snapshot on every 200 ms tick.
        let update_due = {
            let settings = &self.state.read(cx).settings;
            settings.auto_check_updates
                && !self.update_check_running.load(Ordering::Acquire)
                && update::scheduled_update_check_due(
                    &settings.update_last_check_at,
                    chrono::Utc::now(),
                )
        };
        if update_due {
            self.start_scheduled_update_check(cx);
        }
    }

    /// Start an update check (manual or periodic). Spawns a background thread.
    pub fn start_update_check(&mut self, cx: &mut Context<Self>) {
        self.start_update_check_with_mode(UpdateCheckMode::Manual, cx);
    }

    fn start_scheduled_update_check(&mut self, cx: &mut Context<Self>) {
        self.start_update_check_with_mode(UpdateCheckMode::Scheduled, cx);
    }

    fn start_update_check_with_mode(&mut self, mode: UpdateCheckMode, cx: &mut Context<Self>) {
        if matches!(
            self.state.read(cx).update_phase,
            update::UpdatePhase::Checking
                | update::UpdatePhase::UpdateAvailable
                | update::UpdatePhase::Downloading { .. }
                | update::UpdatePhase::Verifying
                | update::UpdatePhase::Installing
                | update::UpdatePhase::ReadyToRestart
        ) {
            return;
        }
        if self
            .update_check_running
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return;
        }
        // Update channel defaults to "auto": both channels are queried and the
        // newest version either can serve is used. It is an advanced override and
        // deliberately not exposed in the settings UI.
        let channel =
            update::UpdateChannel::from_setting(&self.state.read(cx).settings.update_channel);
        self.state.update(cx, |s, _| {
            s.settings.update_last_check_at = chrono::Utc::now().to_rfc3339();
            s.settings.save();
            if mode == UpdateCheckMode::Manual {
                s.update_phase = update::UpdatePhase::Checking;
            }
        });
        if mode == UpdateCheckMode::Manual {
            cx.emit(WindowManagerEvent::UpdateProgress(
                update::UpdatePhase::Checking,
            ));
        }

        let pending = self.pending_update.clone();
        let pending_phase = self.pending_update_phase.clone();
        let running = self.update_check_running.clone();
        std::thread::spawn(move || {
            // The repository comes from Cargo.toml, so this build can only ever
            // see its own releases.
            let Some((owner, repo)) = update::repo_slug() else {
                log::warn!("[wm] update check skipped: Cargo.toml repository is not a GitHub URL");
                if let Ok(mut phase) = pending_phase.lock() {
                    *phase = update::UpdatePhase::UpToDate;
                }
                running.store(false, Ordering::Release);
                return;
            };
            let checker = update::UpdateChecker::new(env!("CARGO_PKG_VERSION"), owner, repo);
            log::info!("[wm] update check started (channel: {channel:?})");
            let result = checker.check_full(channel);
            match result {
                Ok(Some(info)) => {
                    log::info!(
                        "[wm] update available: {} (source: {:?})",
                        info.latest_version,
                        info.source
                    );
                    if let Ok(mut p) = pending.lock() {
                        *p = Some(info);
                    }
                    if let Ok(mut phase) = pending_phase.lock() {
                        *phase = update::UpdatePhase::UpdateAvailable;
                    }
                }
                Ok(None) => {
                    if let Ok(mut phase) = pending_phase.lock() {
                        *phase = update::UpdatePhase::UpToDate;
                    }
                }
                Err(error) => {
                    log::warn!(
                        "[wm] update check failed ({:?}): {}",
                        error.kind(),
                        error.detail()
                    );
                    if mode == UpdateCheckMode::Manual {
                        if let Ok(mut phase) = pending_phase.lock() {
                            *phase = update::UpdatePhase::Error(error.user_message());
                        }
                    } else if !error.is_network_failure() {
                        log::warn!("[wm] scheduled update check suppressed UI error");
                    }
                }
            }
            running.store(false, Ordering::Release);
        });
    }

    /// Start downloading, verifying, and preparing an update.
    pub fn start_update_download(&mut self, cx: &mut Context<Self>) {
        if matches!(
            self.state.read(cx).update_phase,
            update::UpdatePhase::Checking
                | update::UpdatePhase::Downloading { .. }
                | update::UpdatePhase::Verifying
                | update::UpdatePhase::Installing
                | update::UpdatePhase::ReadyToRestart
        ) {
            return;
        }
        if self.state.read(cx).update_available.is_none() {
            return;
        }
        let channel =
            update::UpdateChannel::from_setting(&self.state.read(cx).settings.update_channel);

        self.state
            .update(cx, |s, _| s.update_phase = update::UpdatePhase::Checking);
        cx.emit(WindowManagerEvent::UpdateProgress(
            update::UpdatePhase::Checking,
        ));

        let pending_phase = self.pending_update_phase.clone();
        let pending_phase_err = self.pending_update_phase.clone();
        let pending_download_info = self.pending_download_info.clone();
        std::thread::spawn(move || {
            let result = clippi_core::services::updater::download_latest_and_prepare(
                channel,
                move |phase| {
                    if let Ok(mut p) = pending_phase.lock() {
                        *p = phase;
                    }
                },
                move |info| {
                    if let Ok(mut pending) = pending_download_info.lock() {
                        *pending = Some(info);
                    }
                },
            );
            if let Err(e) = result {
                log::error!("[wm] update download/prepare failed: {e}");
                if let Ok(mut p) = pending_phase_err.lock() {
                    *p = update::UpdatePhase::Error(update::summarize_update_error(&e));
                }
            }
        });
    }

    /// Launch the prepared platform installer (non-blocking).
    ///
    /// Spawns the installer in a background thread and sets the phase to
    /// `Installing`. The result is picked up by `poll_update` so the UI
    /// stays responsive while waiting for the UAC dialog or platform prompt.
    pub fn do_update_restart(&mut self, cx: &mut Context<Self>) {
        let Some(info) = self.state.read(cx).update_available.clone() else {
            log::error!("do_update_restart called but update_available is None");
            return;
        };

        self.state
            .update(cx, |s, _| s.update_phase = update::UpdatePhase::Installing);
        cx.emit(WindowManagerEvent::UpdateProgress(
            update::UpdatePhase::Installing,
        ));

        #[cfg(target_os = "windows")]
        {
            let hwnd = self.hwnd;
            let pending = self.pending_restart_result.clone();
            std::thread::spawn(move || {
                let result = clippi_core::services::updater::launch_prepared_update(&info, hwnd);
                if let Ok(mut p) = pending.lock() {
                    *p = Some(result);
                }
            });
        }

        #[cfg(not(target_os = "windows"))]
        {
            let pending = self.pending_restart_result.clone();
            std::thread::spawn(move || {
                let result = clippi_core::services::updater::launch_prepared_update(&info, 0);
                if let Ok(mut p) = pending.lock() {
                    *p = Some(result);
                }
            });
        }
    }

    /// Release platform resources on shutdown.
    pub fn shutdown(&mut self, cx: &mut Context<Self>) {
        #[cfg(target_os = "macos")]
        {
            // Do not create new compaction tasks while quitting. The existing
            // tasks capture raw NSWindow pointers and must be cancelled before
            // GPUI/AppKit starts destroying those windows.
            self.macos_compaction_disabled = true;
            self.surface_generation = self.surface_generation.wrapping_add(1);
        }
        self.hide_quick_window(cx);
        #[cfg(target_os = "macos")]
        {
            self._main_compact_task = None;
            self._quick_compact_task = None;
            self._main_restore_task = None;
            self._quick_restore_task = None;
        }
        if let Some(ref mut hk) = self.hotkey {
            hk.stop();
        }
        if let Some(ref mut fw) = self.focus_watcher {
            fw.stop();
        }
        keyboard_hook::uninstall();
    }

    /// Run periodic maintenance for local caches, retained history, and transfer files.
    fn poll_cleanup(&mut self, cx: &mut Context<Self>) {
        if self.is_maintenance_running() {
            return; // A job is already in progress.
        }
        if let Some(retry_after) = self.maintenance_retry_after {
            if Instant::now() < retry_after {
                return; // A failed job is in its retry backoff window.
            }
            self.maintenance_retry_after = None;
        }

        // Due checks read a handful of fields; the full snapshot is only cloned
        // once a job is actually going to run.
        let today = chrono::Local::now().date_naive();
        let (cache_needed, retention_needed, transfer_needed) = {
            let state = self.state.read(cx);
            let settings = &state.settings;
            (
                cache_cleanup_due(
                    settings.cleanup_interval.as_str(),
                    &settings.cleanup_last_date,
                    today,
                ),
                retention_cleanup_due(
                    settings.retention_days,
                    &settings.retention_cleanup_last_date,
                    today,
                ),
                transfer_cleanup_due(
                    state.transfer_available(),
                    settings.transfer_retention_days,
                    &settings.transfer_cleanup_last_date,
                    today,
                ),
            )
        };

        if !cache_needed && !retention_needed && !transfer_needed {
            return;
        }

        let settings = self.state.read(cx).settings.clone();
        let interval = settings.cleanup_interval.as_str();
        let retention_days = settings.retention_days;

        if transfer_needed {
            let daily_marker = today.format("%Y-%m-%d").to_string();
            self.state.update(cx, |state, _cx| {
                state.queue_daily_transfer_cleanup();
                state.settings.transfer_cleanup_last_date = daily_marker;
                state.settings.save();
            });
        }

        if !cache_needed && !retention_needed {
            return;
        }

        // Build CleanupOptions based on what's due.
        let stale_enabled = settings.cleanup_stale_items && cache_needed;
        let options = clippi_core::core::cache_cleanup::CleanupOptions {
            clean_orphan_cache: cache_needed,
            clean_expired_tombstones: cache_needed,
            retention_days: if retention_needed && retention_days > 0 {
                Some(retention_days)
            } else {
                None
            },
            clean_stale_items: stale_enabled,
        };

        let db_path = settings.resolve_db_path();
        let sync_scope = clippi_core::core::cache_cleanup::CleanupSyncScope {
            include_images: settings.sync_include_images,
            favorites_only: settings.sync_favorites_only,
            device_name: clippi_core::services::backends::local_folder::hostname(),
        };
        let pending_result = self.pending_maintenance_result.clone();
        let cache_marker = cache_needed.then(|| cleanup_marker_for_interval(interval, today));
        let retention_marker = retention_needed.then(|| today.format("%Y-%m-%d").to_string());
        self.maintenance_job_running = true;

        std::thread::spawn(move || {
            // Maintenance runs against the schema the main window already
            // opened; `open` would re-run the migration chain and the icon
            // prune (a write transaction) just to delete rows.
            let result =
                match clippi_core::core::db::Database::open_for_job(&db_path.to_string_lossy()) {
                    Ok(db) => {
                        let stats = clippi_core::core::cache_cleanup::run_cleanup_with_options(
                            &db,
                            &options,
                            Some(&sync_scope),
                        );
                        DataMaintenanceResult::Cleanup {
                            stats,
                            cache_marker,
                            retention_marker,
                            show_toast: false,
                        }
                    }
                    Err(e) => {
                        log::error!("periodic cleanup: failed to open DB: {e}");
                        DataMaintenanceResult::Failed(e.to_string())
                    }
                };
            if let Ok(mut slot) = pending_result.lock() {
                *slot = Some(result);
            }
        });
    }
}

#[cfg(test)]
mod geometry_persistence_tests {
    use super::geometry_retry_delay;
    use std::time::Duration;

    #[test]
    fn geometry_retry_delay_is_exponential_and_capped() {
        let delays: Vec<_> = (1..=7).map(geometry_retry_delay).collect();
        assert_eq!(delays, [1, 2, 4, 8, 16, 30, 30].map(Duration::from_secs));
    }
}

#[cfg(test)]
mod cleanup_toast_tests {
    use super::WindowManager;
    use clippi_core::core::i18n_keys::I18nKey;

    #[test]
    fn cleanup_toast_prefers_retry_over_empty_or_done() {
        // A failed scan with no deletions must not report "nothing to clean"
        // or "cleanup complete".
        assert_eq!(
            WindowManager::cleanup_toast_message(true, true),
            I18nKey::ToastCleanupFailed.text()
        );
        assert_eq!(
            WindowManager::cleanup_toast_message(false, true),
            I18nKey::ToastCleanupFailed.text()
        );
    }

    #[test]
    fn cleanup_toast_distinguishes_empty_from_done() {
        assert_eq!(
            WindowManager::cleanup_toast_message(true, false),
            I18nKey::ToastCleanupNone.text()
        );
        assert_eq!(
            WindowManager::cleanup_toast_message(false, false),
            I18nKey::ToastCleanupDone.text()
        );
    }
}

#[cfg(test)]
mod exit_tests {
    #[test]
    fn tray_quit_requests_platform_termination() {
        let source = include_str!("window_manager.rs");
        let start = source.find("fn do_quit").unwrap();
        let end = source[start..].find("fn do_restart").unwrap() + start;
        let body = &source[start..end];

        assert!(body.contains("cx.quit();"));
        assert!(!body.contains("cx.shutdown();"));
    }
}

#[cfg(test)]
mod visibility_guard_tests {
    use super::visibility_guard_should_hide;

    /// Mirror the actual main-window call form (`poll_visibility_guard`,
    /// 04-spec v2 G2): `hwnd_valid = main_hwnd != 0`.
    fn main_should_hide(state_visible: bool, hwnd_valid: bool, hwnd_visible: bool) -> bool {
        visibility_guard_should_hide(state_visible, hwnd_valid, hwnd_visible)
    }

    /// Mirror the actual quick-window call form (`poll_visibility_guard`,
    /// 04-spec v2 G2): `hwnd_valid = quick_hwnd != 0`.
    fn quick_should_hide(state_visible: bool, hwnd_valid: bool, hwnd_visible: bool) -> bool {
        visibility_guard_should_hide(state_visible, hwnd_valid, hwnd_visible)
    }

    // AC2 combination table (04-spec v2 §3): {state-bit, hwnd-valid,
    // HWND-visible} -> should-hide. The main and quick windows share the
    // same pure decision, so each row asserts both invocation forms.

    #[test]
    fn hidden_state_with_invisible_hwnd_does_not_hide_main() {
        // {隐藏, 有效, 不可见} -> 不动作
        assert!(!main_should_hide(false, true, false));
    }

    #[test]
    fn hidden_state_with_invisible_hwnd_does_not_hide_quick() {
        // {隐藏, 有效, 不可见} -> 不动作
        assert!(!quick_should_hide(false, true, false));
    }

    #[test]
    fn hidden_state_with_visible_hwnd_hides_main() {
        // {隐藏, 有效, 可见} -> 应隐藏（核心：GPUI 越权调起场景）
        assert!(main_should_hide(false, true, true));
    }

    #[test]
    fn hidden_state_with_visible_hwnd_hides_quick() {
        // {隐藏, 有效, 可见} -> 应隐藏
        assert!(quick_should_hide(false, true, true));
    }

    #[test]
    fn visible_state_with_visible_hwnd_does_not_hide_main() {
        // {可见, 有效, 可见} -> 不动作（主动唤出，守卫不误伤）
        assert!(!main_should_hide(true, true, true));
    }

    #[test]
    fn visible_state_with_visible_hwnd_does_not_hide_quick() {
        // {可见, 有效, 可见} -> 不动作（主动唤出，守卫不误伤）
        assert!(!quick_should_hide(true, true, true));
    }

    #[test]
    fn visible_state_with_invisible_hwnd_does_not_hide_main() {
        // {可见, 有效, 不可见} -> 不动作
        assert!(!main_should_hide(true, true, false));
    }

    #[test]
    fn visible_state_with_invisible_hwnd_does_not_hide_quick() {
        // {可见, 有效, 不可见} -> 不动作
        assert!(!quick_should_hide(true, true, false));
    }

    #[test]
    fn invalid_hwnd_never_hides_main_regardless_of_hwnd_visibility() {
        // {隐藏, hwnd=0(无效), HWND 任意} -> 不动作（hwnd_valid=false 时
        // hwnd_visible 无论何值均不动作，安全跳过）。
        assert!(!main_should_hide(false, false, false));
        assert!(!main_should_hide(false, false, true));
    }

    #[test]
    fn invalid_hwnd_never_hides_quick_regardless_of_hwnd_visibility() {
        // {隐藏, hwnd=0(无效), HWND 任意} -> 不动作。
        assert!(!quick_should_hide(false, false, false));
        assert!(!quick_should_hide(false, false, true));
    }

    #[test]
    fn visible_state_with_invalid_hwnd_does_not_hide() {
        // 状态位为可见 + hwnd 无效：任何 HWND 可见性均不动作。
        assert!(!main_should_hide(true, false, false));
        assert!(!main_should_hide(true, false, true));
        assert!(!quick_should_hide(true, false, false));
        assert!(!quick_should_hide(true, false, true));
    }
}

#[cfg(test)]
mod native_dialog_tests {
    use super::NativeDialogState;
    use std::rc::Rc;
    use std::time::{Duration, Instant};

    #[test]
    fn overlapping_dialogs_keep_auto_hide_suspended_until_the_last_closes() {
        let state = Rc::new(NativeDialogState::default());
        assert!(!state.is_suppressed(Instant::now()));
        let first = state.suspend();
        let second = state.suspend();
        drop(first);
        assert!(state.is_suppressed(Instant::now() + Duration::from_secs(3600)));
        drop(second);
        let until = state.resume_after.get().unwrap();
        assert!(state.is_suppressed(until));
        assert!(!state.is_suppressed(until + Duration::from_millis(1)));
    }

    #[test]
    fn cancelled_dialog_task_releases_its_suspension_and_new_dialogs_reset_grace() {
        let state = Rc::new(NativeDialogState::default());
        let guard = state.suspend();
        let task = async move {
            let _guard = guard;
            std::future::pending::<()>().await;
        };
        assert_eq!(state.active.get(), 1);
        drop(task);
        assert_eq!(state.active.get(), 0);
        assert!(state.resume_after.get().is_some());
        let next = state.suspend();
        assert!(state.resume_after.get().is_none());
        drop(next);
        let until = state.resume_after.get().unwrap();
        assert!(!state.is_suppressed(until + Duration::from_millis(1)));
    }
}

#[cfg(test)]
mod preview_flyout_spring_tests {
    use super::spring_step_rect;

    #[test]
    fn spring_rect_settles_on_the_unrounded_state() {
        let target = [100., 40., 340., 300.];
        let mut position = [0., 0., 340., 200.];
        let mut velocity = [0.; 4];
        let mut settled_frames = None;
        for frame in 1..=120 {
            let (axes, next_velocity, settled) =
                spring_step_rect(position, velocity, target, 1. / 60.);
            position = if settled { target } else { axes };
            velocity = if settled { [0.; 4] } else { next_velocity };
            if settled {
                settled_frames = Some(frame);
                break;
            }
        }
        let frames = settled_frames.expect("spring must settle");
        assert!(frames <= 45, "settled after {frames} frames");
        assert_eq!(position, target);
        assert_eq!(velocity, [0.; 4]);
    }

    #[test]
    fn mid_flight_retarget_keeps_position_and_velocity() {
        let first = [100., 100., 100., 100.];
        let mut position = [0., 0., 0., 0.];
        let mut velocity = [0.; 4];
        for _ in 0..4 {
            let (axes, next_velocity, settled) =
                spring_step_rect(position, velocity, first, 1. / 60.);
            assert!(!settled);
            position = axes;
            velocity = next_velocity;
        }
        let before_retarget = position;
        // Pointer reversal mid-flight: only the goal changes; the next step
        // starts from the current position and velocity instead of zero.
        let second = [-40., -40., 40., 40.];
        let (after_one, v1, _) = spring_step_rect(position, velocity, second, 1. / 60.);
        assert!(
            after_one[0] > before_retarget[0] - 20.,
            "no jump back to zero"
        );
        assert!(v1 != [0.; 4]);
        let mut position = after_one;
        let mut velocity = v1;
        let mut settled = false;
        for _ in 0..120 {
            let (axes, next_velocity, done) =
                spring_step_rect(position, velocity, second, 1. / 60.);
            position = if done { second } else { axes };
            velocity = if done { [0.; 4] } else { next_velocity };
            if done {
                settled = true;
                break;
            }
        }
        assert!(settled, "retargeted spring must settle");
        assert_eq!(position, second);
    }
}
