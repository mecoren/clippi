//! 运行时服务接线：200ms 轮询（剪贴板采集、同步、传输站、热键、托盘、系统外观）。
//! 所有服务在引擎线程执行；后台线程只通过服务自身的通道回传。

use clippi_core::core::i18n_keys::I18nKey;
use clippi_core::core::types::HotkeyPasteFormat;
use clippi_core::platform::hotkey::{
    HotkeyEvent, HotkeyListener, HotkeyRecordingPress, create_hotkey_listener,
};
use clippi_core::platform::tray::{TrayAction, TrayManager};
use clippi_core::services::backends::ConfigSnapshotBackend;
use clippi_core::services::config_sync::ConfigSyncService;
use clippi_core::services::gpui_clipboard::GpuiClipboardService;
use clippi_core::services::gpui_sync::GpuiSyncService;
use clippi_core::services::transfer_station::GpuiTransferService;
use nsh_core::desktop::{WindowAttributes, WindowFrame, WindowKind, WindowMode};
use nsh_core::element::desktop::{WindowRef, open_window, quit, window as app_window};

use crate::store::{self, SettingsHotkeyTarget};
use crate::window_position::{self, WorkArea};
use nsh_core::prelude::*;
use std::cell::{Cell, RefCell};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

pub static SHOW_REQUESTED: AtomicBool = AtomicBool::new(false);
static TRAY_AVAILABLE: AtomicBool = AtomicBool::new(false);

/// 托盘是否可用；不可用时关闭主窗口应直接退出，避免窗口隐藏后无法唤回。
pub fn tray_available() -> bool {
    TRAY_AVAILABLE.load(Ordering::SeqCst)
}

pub fn request_show() {
    SHOW_REQUESTED.store(true, Ordering::SeqCst);
}

fn headless() -> bool {
    std::env::var_os("CLIPPI_NSH_HEADLESS").is_some()
}

pub fn hide_main() {
    if let Some(window) = main_window()
        && window.state().is_some_and(|state| state.visible)
    {
        window.hide();
        store::release_hidden_resources();
        clippi_core::platform::util::trim_process_working_set();
    }
}

/// 应用任务栏图标与系统窗口行为设置。
pub fn apply_window_preferences() {
    let Some(window) = main_window() else {
        return;
    };
    let (hide_taskbar, block_system) = store::with_settings(|settings| {
        (
            settings.hide_taskbar_icon,
            settings.block_system_window_behaviors,
        )
    });
    let mut attributes = WindowAttributes::default();
    attributes.taskbar = Some(!hide_taskbar);
    attributes.maximizable = Some(!block_system);
    window.set(attributes);
    if !headless()
        && let Some(hwnd) = install_drag_out()
    {
        clippi_core::platform::window_frame::set_block_system_behaviors(hwnd, block_system);
    }
}

fn display_area_at(x: f32, y: f32) -> Option<WorkArea> {
    let displays = nsh_core::element::desktop::displays();
    let display = displays
        .iter()
        .find(|display| {
            let bounds = display.visible_bounds;
            x >= bounds.origin.x.0
                && x <= bounds.origin.x.0 + bounds.size.width.0
                && y >= bounds.origin.y.0
                && y <= bounds.origin.y.0 + bounds.size.height.0
        })
        .or_else(|| displays.iter().find(|display| display.primary))
        .or_else(|| displays.first())?;
    let bounds = display.visible_bounds;
    Some(WorkArea {
        x: bounds.origin.x.0,
        y: bounds.origin.y.0,
        width: bounds.size.width.0,
        height: bounds.size.height.0,
    })
}

fn position_main_window(window: &WindowRef) {
    let (mode, saved_x, saved_y, saved_w, saved_h) = store::with_settings(|settings| {
        (
            settings.window_position_mode.clone(),
            settings.saved_window_x,
            settings.saved_window_y,
            settings.saved_window_width,
            settings.saved_window_height,
        )
    });
    let (win_w, win_h) = window
        .state()
        .map(|state| {
            (
                state.content_bounds.size.width.0.max(324.0),
                state.content_bounds.size.height.0.max(480.0),
            )
        })
        .unwrap_or((480.0, 720.0));
    match mode.as_str() {
        "follow" => {
            let Some((cursor_x, cursor_y)) = clippi_core::platform::monitor::get_cursor_pos()
            else {
                return;
            };
            let scale =
                clippi_core::platform::monitor::get_scale_factor(cursor_x, cursor_y).max(0.1);
            let (cx, cy) = (cursor_x as f32 / scale, cursor_y as f32 / scale);
            let Some(area) = display_area_at(cx, cy) else {
                return;
            };
            let (x, y) = window_position::follow_position(cx, cy, win_w, win_h, area);
            window.set_bounds(WindowFrame {
                x: Some(px(x)),
                y: Some(px(y)),
                ..WindowFrame::default()
            });
        }
        "remember" => {
            let area = display_area_at(saved_x as f32, saved_y as f32)
                .or_else(|| display_area_at(0.0, 0.0));
            if let Some(area) = area {
                if let Some((x, y, w, h)) = window_position::remember_position(
                    saved_x as f32,
                    saved_y as f32,
                    saved_w,
                    saved_h,
                    area,
                ) {
                    window.set_bounds(WindowFrame {
                        x: Some(px(x)),
                        y: Some(px(y)),
                        width: Some(px(w)),
                        height: Some(px(h)),
                        animated: Some(false),
                    });
                } else {
                    let w = if saved_w > 0.0 { saved_w } else { win_w };
                    let h = if saved_h > 0.0 { saved_h } else { win_h };
                    let (x, y) = window_position::center_position(w, h, area);
                    window.set_bounds(WindowFrame {
                        x: Some(px(x)),
                        y: Some(px(y)),
                        width: Some(px(w)),
                        height: Some(px(h)),
                        animated: Some(false),
                    });
                }
                return;
            }
            window.center(None);
        }
        _ => window.center(None),
    }
}

#[derive(Clone, PartialEq, Eq)]
struct AppliedHotkeys {
    main: String,
    quick: String,
    quick_enabled: bool,
    paste_plain: String,
    win_v: bool,
    win_v_quick: bool,
}

struct Services {
    clipboard: GpuiClipboardService,
    sync: GpuiSyncService,
    transfer: GpuiTransferService,
    config_sync: ConfigSyncService,
    hotkey: Option<Box<dyn HotkeyListener>>,
    tray: Option<TrayManager>,
    last_system: (bool, Option<(u8, u8, u8)>),
    toast_since: Option<std::time::Instant>,
    applied: AppliedHotkeys,
    hotkey_registered: bool,
}

thread_local! {
    static SERVICES: RefCell<Option<Services>> = const { RefCell::new(None) };
    static MAIN_WINDOW: RefCell<Option<WindowRef>> = const { RefCell::new(None) };
    static PREVIEW_WINDOW: RefCell<Option<WindowRef>> = const { RefCell::new(None) };
    static QUICK_WINDOW: RefCell<Option<WindowRef>> = const { RefCell::new(None) };
    static STARTED: Cell<bool> = const { Cell::new(false) };
}

const QUICK_WINDOW_WIDTH: f32 = 430.0;
const QUICK_HEADER_HEIGHT: f32 = 40.0;
const QUICK_TYPE_BAR_HEIGHT: f32 = 30.0;
const QUICK_ROW_HEIGHT: f32 = 44.0;
const QUICK_HINT_HEIGHT: f32 = 34.0;

fn quick_window_size() -> (f32, f32) {
    let scale = store::current_font_scale();
    let type_bar = if store::with_settings(|settings| settings.alt_shortcuts_enabled)
        && !store::visible_type_keys().is_empty()
    {
        QUICK_TYPE_BAR_HEIGHT
    } else {
        0.0
    };
    let height = QUICK_HEADER_HEIGHT
        + type_bar
        + QUICK_ROW_HEIGHT * store::QUICK_VISIBLE_ROWS as f32
        + QUICK_HINT_HEIGHT;
    (QUICK_WINDOW_WIDTH * scale, height * scale)
}

fn position_quick_window(window: &WindowRef) {
    let (width, height) = quick_window_size();
    let cursor = clippi_core::platform::monitor::get_cursor_pos();
    let area =
        cursor.and_then(|(x, y)| clippi_core::platform::monitor::get_monitor_work_area(x, y));
    let (x, y) = match (cursor, area) {
        (Some((cursor_x, cursor_y)), Some(area)) => {
            let work_area = window_position::WorkArea {
                x: area.x as f32,
                y: area.y as f32,
                width: area.width as f32,
                height: area.height as f32,
            };
            window_position::quick_position(
                cursor_x as f32,
                cursor_y as f32,
                width,
                height,
                work_area,
            )
        }
        _ => {
            let state = main_window().and_then(|main| main.state());
            let (origin_x, origin_y) = state
                .map(|state| (state.bounds.origin.x.0, state.bounds.origin.y.0))
                .unwrap_or((0.0, 0.0));
            (origin_x + 32.0, origin_y + 32.0)
        }
    };
    window.set_bounds(WindowFrame {
        x: Some(px(x)),
        y: Some(px(y)),
        width: Some(px(width)),
        height: Some(px(height)),
        animated: Some(false),
    });
}

thread_local! {
    static MAIN_HWND: Cell<Option<isize>> = const { Cell::new(None) };
    /// 在 SERVICES 已被借用时（热键事件回调中）暂存快速动作回退开关，下一拍应用。
    static QUICK_FALLBACK_ACTIONS: Cell<Option<bool>> = const { Cell::new(None) };
}

/// 查找并缓存主窗口句柄，同时安装拖出子类与屏蔽系统窗口行为设置。
fn install_drag_out() -> Option<isize> {
    if let Some(hwnd) = MAIN_HWND.with(|cell| cell.get()) {
        return Some(hwnd);
    }
    let hwnd = clippi_core::platform::drag_out::find_window_by_title("Clippi")?;
    clippi_core::platform::drag_out::install(hwnd);
    MAIN_HWND.with(|cell| cell.set(Some(hwnd)));
    let block = store::with_settings(|settings| settings.block_system_window_behaviors);
    clippi_core::platform::window_frame::set_block_system_behaviors(hwnd, block);
    Some(hwnd)
}

/// 投递一次拖出请求：主窗口消息循环里执行 OLE DoDragDrop。
pub fn request_drag_out() -> bool {
    let Some(hwnd) = install_drag_out() else {
        return false;
    };
    clippi_core::platform::drag_out::request_drag_out(hwnd)
}

/// 显示（或重新定位）快速粘贴窗口；键盘输入由低层键盘钩子转发。
pub fn show_quick_window() -> bool {
    if let Some(window) = QUICK_WINDOW.with(|cell| cell.borrow().clone()) {
        position_quick_window(&window);
        window.show();
        return true;
    }
    let mut attributes = WindowAttributes::default();
    attributes.resizable = Some(false);
    attributes.movable = Some(false);
    attributes.minimizable = Some(false);
    attributes.maximizable = Some(false);
    attributes.closable = Some(false);
    attributes.focusable = Some(false);
    attributes.activate = Some(false);
    attributes.close_on_blur = Some(false);
    attributes.close_on_escape = Some(false);
    attributes.taskbar = Some(false);
    attributes.shadow = Some(true);
    let opened = open_window(
        app_window()
            .id("quick")
            .kind(WindowKind::Popup)
            .title(I18nKey::QuickSearchPlaceholder.text())
            .attributes(attributes)
            .on_open_change(|change| {
                if !change.open {
                    QUICK_WINDOW.with(|cell| *cell.borrow_mut() = None);
                    store::quick_window_closed();
                }
            })
            .content(crate::views::quick::screen),
    );
    match opened {
        Some(window) => {
            position_quick_window(&window);
            window.show();
            QUICK_WINDOW.with(|cell| *cell.borrow_mut() = Some(window));
            true
        }
        None => false,
    }
}

pub fn hide_quick_window() {
    if let Some(window) = QUICK_WINDOW.with(|cell| cell.borrow().clone()) {
        window.hide();
    }
}

/// 开启/关闭低层键盘钩子；钩子不可用时回退到全局快速动作热键。
pub fn configure_quick_hook(active: bool) {
    use clippi_core::platform::keyboard_hook;
    if !headless() {
        if active {
            if let Err(error) = keyboard_hook::refresh() {
                log::warn!("quick paste keyboard hook unavailable: {error}");
            }
            let type_count = if store::with_settings(|settings| settings.alt_shortcuts_enabled) {
                store::visible_type_keys().len()
            } else {
                0
            };
            keyboard_hook::set_type_shortcut_count(type_count);
            sync_quick_hook_state();
            keyboard_hook::set_enabled(true);
        } else {
            keyboard_hook::set_enabled(false);
        }
    }
    let hook_available = !headless() && keyboard_hook::is_available();
    let wanted = active && !hook_available;
    let applied = SERVICES.with(|cell| {
        let Ok(mut guard) = cell.try_borrow_mut() else {
            return false;
        };
        if let Some(services) = guard.as_mut()
            && let Some(hotkey) = services.hotkey.as_mut()
        {
            hotkey.set_quick_actions_enabled(wanted);
            return true;
        }
        false
    });
    if !applied {
        QUICK_FALLBACK_ACTIONS.with(|slot| slot.set(Some(wanted)));
    }
}

/// 同步搜索态（是否可输入、查询是否为空）到键盘钩子。
pub fn sync_quick_hook_state() {
    if headless() {
        return;
    }
    use clippi_core::platform::keyboard_hook;
    let (query, armed) = store::read(|rt| (rt.quick_query.clone(), rt.quick_search_armed));
    keyboard_hook::set_query_empty(query.trim().is_empty());
    keyboard_hook::set_search_armed(armed);
}

/// 打开独立预览窗口；已打开时显示并聚焦到前面。
pub fn open_preview_window() -> bool {
    if let Some(window) = PREVIEW_WINDOW.with(|cell| cell.borrow().clone()) {
        window.show();
        window.focus();
        return true;
    }
    let mut attributes = WindowAttributes::default();
    attributes.resizable = Some(true);
    attributes.minimizable = Some(false);
    attributes.maximizable = Some(true);
    attributes.taskbar = Some(false);
    let opened = open_window(
        app_window()
            .id("preview")
            .kind(WindowKind::Dialog)
            .title(I18nKey::PreviewTitle.text())
            .default_size(size(px(760.0), px(560.0)))
            .attributes(attributes)
            .on_open_change(|change| {
                if !change.open {
                    PREVIEW_WINDOW.with(|cell| *cell.borrow_mut() = None);
                    store::preview_window_closed();
                }
            })
            .content(crate::views::preview::window_screen),
    );
    if let Some(window) = opened {
        PREVIEW_WINDOW.with(|cell| *cell.borrow_mut() = Some(window));
        true
    } else {
        false
    }
}

/// 关闭独立预览窗口（由主界面按钮、路由切换或主窗口隐藏触发）。
pub fn close_preview_window() {
    let window = PREVIEW_WINDOW.with(|cell| cell.borrow_mut().take());
    if let Some(window) = window {
        window.close();
    }
}

/// 由主窗口渲染时登记窗口句柄，供托盘与全局热键显隐窗口。
pub fn bind_window(window: WindowRef) {
    MAIN_WINDOW.with(|cell| {
        let replace = cell
            .borrow()
            .as_ref()
            .is_none_or(|existing| existing.id() != window.id());
        if replace {
            window.on_close_press(move |_| {
                if tray_available() {
                    hide_main();
                } else {
                    quit();
                }
            });
            let bounds_window = window.clone();
            window.on_bounds_change(move |bounds| {
                if bounds_window
                    .state()
                    .is_some_and(|state| state.visible && state.mode == WindowMode::Normal)
                {
                    store::save_window_geometry(
                        bounds.origin.x.0,
                        bounds.origin.y.0,
                        bounds.size.width.0,
                        bounds.size.height.0,
                    );
                }
            });
            if !headless() {
                let focus_window = window.clone();
                window.on_focus_change(move |focused| {
                    if focused {
                        return;
                    }
                    if !store::with_settings(|settings| settings.auto_hide)
                        || store::menu_recently_opened()
                    {
                        return;
                    }
                    if store::read(|rt| rt.route != store::Route::Main || rt.confirm.is_some()) {
                        return;
                    }
                    let pending_window = focus_window.clone();
                    set_timeout(Duration::from_millis(140), move || {
                        if !store::with_settings(|settings| settings.auto_hide)
                            || store::menu_recently_opened()
                        {
                            return;
                        }
                        if store::read(|rt| rt.route != store::Route::Main || rt.confirm.is_some())
                        {
                            return;
                        }
                        if pending_window
                            .state()
                            .is_some_and(|state| state.visible && !state.focused)
                        {
                            hide_main();
                        }
                    });
                });
            }
            *cell.borrow_mut() = Some(window.clone());
            apply_window_preferences();
            if !headless() {
                set_timeout(Duration::from_millis(30), move || {
                    if window
                        .state()
                        .is_some_and(|state| state.visible && state.mode == WindowMode::Normal)
                    {
                        position_main_window(&window);
                    }
                    install_drag_out();
                });
            }
        }
    });
}

pub fn start() {
    if std::env::var_os("CLIPPI_NSH_HEADLESS").is_some() {
        return;
    }
    if STARTED.replace(true) {
        return;
    }
    let settings = store::with_settings(|settings| settings.clone());
    let sync_dirty = store::with_app(|app| app.sync_dirty.clone());
    let clipboard = GpuiClipboardService::new(
        settings.clipboard_app_blacklist.clone(),
        settings.record_images,
        settings.record_files,
    );
    let sync = sync_dirty.map(|dirty| GpuiSyncService::new(&settings, dirty));
    let transfer = GpuiTransferService::new(&settings);
    let config_sync = ConfigSyncService::new();
    let mut hotkey = create_hotkey_listener(
        &settings.hotkey,
        if settings.quick_hotkey_enabled {
            &settings.quick_hotkey
        } else {
            ""
        },
    )
    .map_err(|error| {
        log::warn!("hotkey listener unavailable: {error}");
        error
    })
    .ok();
    let applied = AppliedHotkeys {
        main: settings.hotkey.clone(),
        quick: settings.quick_hotkey.clone(),
        quick_enabled: settings.quick_hotkey_enabled,
        paste_plain: settings.paste_plain_hotkey.clone(),
        win_v: settings.replace_system_win_v,
        win_v_quick: settings.win_v_opens_quick_window,
    };
    if let Some(hk) = hotkey.as_mut() {
        if let Err(error) = hk.update_paste_plain_hotkey(&settings.paste_plain_hotkey) {
            log::warn!("paste-plain hotkey unavailable: {error}");
        }
        if let Err(error) = hk.set_win_v_takeover(settings.replace_system_win_v) {
            log::warn!("win+v takeover unavailable: {error}");
        }
        hk.set_win_v_opens_quick_window(settings.win_v_opens_quick_window);
        let item_hotkeys = store::with_app(|app| app.db.get_all_custom_item_hotkeys())
            .and_then(|result| result.ok())
            .unwrap_or_default();
        let latest: Vec<(usize, String)> = settings
            .latest_hotkeys
            .iter()
            .enumerate()
            .filter(|(_, entry)| !entry.hotkey.is_empty())
            .map(|(index, entry)| (index, entry.hotkey.clone()))
            .collect();
        hk.reload_custom_hotkeys(&item_hotkeys, &latest);
    }
    let tray = std::panic::catch_unwind(TrayManager::new)
        .map_err(|_| log::warn!("tray manager unavailable"))
        .ok();
    TRAY_AVAILABLE.store(tray.is_some(), Ordering::SeqCst);
    // GpuiSyncService 无法构造时退化为空同步服务：用 disabled 设置创建。
    let sync = sync.unwrap_or_else(|| {
        let mut disabled = settings.clone();
        disabled.sync_enabled = false;
        disabled.sync_auto_enabled = false;
        GpuiSyncService::new(&disabled, std::sync::Arc::new(AtomicBool::new(false)))
    });
    SERVICES.with(|cell| {
        *cell.borrow_mut() = Some(Services {
            clipboard,
            sync,
            transfer,
            config_sync,
            hotkey,
            tray,
            last_system: (
                clippi_core::core::settings::is_system_dark_mode(),
                clippi_core::platform::accent::read_system_accent(),
            ),
            toast_since: None,
            applied,
            hotkey_registered: true,
        });
    });
    set_interval(Duration::from_millis(200), tick);
}

fn main_window() -> Option<WindowRef> {
    MAIN_WINDOW.with(|cell| cell.borrow().clone())
}

fn show_main() {
    if let Some(window) = main_window() {
        store::restore_after_show();
        apply_window_preferences();
        position_main_window(&window);
        window.show();
        window.focus();
    }
}

fn toggle_main() {
    if let Some(window) = main_window() {
        let showing = window
            .state()
            .is_some_and(|state| state.visible && state.focused);
        if showing {
            hide_main();
        } else {
            show_main();
        }
    }
}

/// 托盘红点：有新版本可更新。
pub fn set_tray_update_available(available: bool) {
    SERVICES.with(|cell| {
        if let Some(services) = cell.borrow_mut().as_mut()
            && let Some(tray) = services.tray.as_mut()
        {
            tray.set_update_available(available);
        }
    });
}

/// 后端配置变化后重建同步服务的路由表（不触发同步）。
pub fn reload_sync_service() {
    let settings = store::with_settings(|settings| settings.clone());
    SERVICES.with(|cell| {
        let mut guard = cell.borrow_mut();
        if let Some(services) = guard.as_mut() {
            services.sync.reload_from_settings(&settings);
        }
    });
}

/// 重新加载中转站服务配置（开关、后端切换后立即生效）。
pub fn reload_transfer_service() {
    let settings = store::with_settings(|settings| settings.clone());
    SERVICES.with(|cell| {
        let mut guard = cell.borrow_mut();
        if let Some(services) = guard.as_mut() {
            services.transfer.reload_from_settings(&settings);
        }
    });
}

/// 开始上传本地配置快照；服务未启动或正忙时返回 false。
pub fn start_config_sync_upload(backend: Arc<dyn ConfigSnapshotBackend>) -> bool {
    let settings = store::with_settings(|settings| settings.clone());
    SERVICES.with(|cell| {
        let guard = cell.borrow();
        guard
            .as_ref()
            .is_some_and(|services| services.config_sync.start_upload(settings, backend))
    })
}

/// 开始下载远端配置快照；服务未启动或正忙时返回 false。
pub fn start_config_sync_download(backend: Arc<dyn ConfigSnapshotBackend>) -> bool {
    SERVICES.with(|cell| {
        let guard = cell.borrow();
        guard
            .as_ref()
            .is_some_and(|services| services.config_sync.start_download(backend))
    })
}

/// 收集配置同步后台结果并同步忙碌状态。
fn poll_config_sync() -> bool {
    let (result, busy) = SERVICES.with(|cell| {
        let guard = cell.borrow();
        let Some(services) = guard.as_ref() else {
            return (None, false);
        };
        (
            services.config_sync.take_result(),
            services.config_sync.is_busy(),
        )
    });
    let mut changed = false;
    if let Some(result) = result {
        store::apply_config_sync_result(result);
        changed = true;
    }
    if store::read(|rt| rt.config_sync_busy) != busy {
        store::update(|rt| rt.config_sync_busy = busy);
        changed = true;
    }
    changed
}

/// 立即同步单个或全部已启用后端；服务未启动时返回 false。
pub fn trigger_sync(backend_id: Option<&str>) -> bool {
    SERVICES.with(|cell| {
        let mut guard = cell.borrow_mut();
        let Some(services) = guard.as_mut() else {
            return false;
        };
        match backend_id {
            Some(id) => services.sync.trigger_backend_sync(id),
            None => services.sync.trigger_pull_all(),
        }
        true
    })
}

/// 应用剪贴板应用黑名单；热键黑名单由轮询按前台应用即时切换注册。
pub fn apply_blacklists() {
    let clipboard_blacklist =
        store::with_settings(|settings| settings.clipboard_app_blacklist.clone());
    SERVICES.with(|cell| {
        if let Some(services) = cell.borrow().as_ref() {
            services.clipboard.set_app_blacklist(clipboard_blacklist);
        }
    });
}

/// 设置页改动后同步全局热键注册（只更新发生变化的项）。
pub fn apply_hotkey_settings() {
    let current = store::with_settings(|settings| AppliedHotkeys {
        main: settings.hotkey.clone(),
        quick: settings.quick_hotkey.clone(),
        quick_enabled: settings.quick_hotkey_enabled,
        paste_plain: settings.paste_plain_hotkey.clone(),
        win_v: settings.replace_system_win_v,
        win_v_quick: settings.win_v_opens_quick_window,
    });
    SERVICES.with(|cell| {
        let mut guard = cell.borrow_mut();
        let Some(services) = guard.as_mut() else {
            return;
        };
        if services.applied == current {
            return;
        }
        let previous = services.applied.clone();
        if let Some(hk) = services.hotkey.as_mut() {
            if previous.main != current.main
                && let Err(error) = hk.update_hotkey(&current.main)
            {
                store::show_warning_toast(&error);
            }
            if previous.quick != current.quick || previous.quick_enabled != current.quick_enabled {
                let target = if current.quick_enabled {
                    current.quick.as_str()
                } else {
                    ""
                };
                if let Err(error) = hk.update_quick_hotkey(target) {
                    store::show_warning_toast(&error);
                }
            }
            if previous.paste_plain != current.paste_plain
                && let Err(error) = hk.update_paste_plain_hotkey(&current.paste_plain)
            {
                store::show_warning_toast(&error);
            }
            if previous.win_v != current.win_v
                && let Err(error) = hk.set_win_v_takeover(current.win_v)
            {
                store::show_warning_toast(&error);
            }
            if previous.win_v_quick != current.win_v_quick {
                hk.set_win_v_opens_quick_window(current.win_v_quick);
            }
        }
        services.applied = current;
    });
}

/// 开始为条目录制自定义热键；监听器不可用时返回 false。
pub fn start_item_hotkey_recording() -> bool {
    let started = SERVICES.with(|cell| {
        let mut guard = cell.borrow_mut();
        let Some(services) = guard.as_mut() else {
            return false;
        };
        let Some(hk) = services.hotkey.as_mut() else {
            return false;
        };
        hk.start_custom_recording();
        true
    });
    if started {
        schedule_recording_poll();
    }
    started
}

pub fn start_settings_hotkey_recording(target: SettingsHotkeyTarget) -> bool {
    let started = SERVICES.with(|cell| {
        let mut guard = cell.borrow_mut();
        let Some(services) = guard.as_mut() else {
            return false;
        };
        let Some(hk) = services.hotkey.as_mut() else {
            return false;
        };
        match target {
            SettingsHotkeyTarget::Latest(_) => hk.start_custom_recording(),
            _ => {
                hk.unregister();
                hk.start_recording();
            }
        }
        true
    });
    if started {
        schedule_recording_poll();
    }
    started
}

fn recording_active() -> bool {
    store::read(|rt| rt.hotkey_record.is_some() || rt.settings_hotkey_record.is_some())
}

fn schedule_recording_poll() {
    set_timeout(Duration::from_millis(60), || {
        if !recording_active() {
            return;
        }
        poll_hotkey_recording();
        if recording_active() {
            schedule_recording_poll();
        }
    });
}

fn clear_any_hotkey_recording() {
    store::clear_hotkey_recording();
    store::clear_settings_hotkey_record();
}

fn set_any_hotkey_pending(candidate: Option<String>) {
    if store::read(|rt| rt.settings_hotkey_record.is_some()) {
        store::set_settings_hotkey_pending(candidate);
    } else {
        store::set_hotkey_pending_single(candidate);
    }
}

fn poll_hotkey_recording() {
    SERVICES.with(|cell| {
        let mut guard = cell.borrow_mut();
        let Some(services) = guard.as_mut() else {
            return;
        };
        let Some(hk) = services.hotkey.as_mut() else {
            return;
        };
        while let Some(press) = hk.poll_recording_pressed() {
            match press {
                HotkeyRecordingPress::AwaitingSingle(candidate) => {
                    set_any_hotkey_pending(Some(candidate));
                }
                #[cfg(target_os = "windows")]
                HotkeyRecordingPress::AwaitingDouble(_) => {
                    set_any_hotkey_pending(None);
                    store::show_warning_toast(I18nKey::HotkeyModifierAwaiting.text());
                }
                #[cfg(target_os = "windows")]
                HotkeyRecordingPress::PendingCleared => {
                    set_any_hotkey_pending(None);
                }
                HotkeyRecordingPress::Rejected => {
                    set_any_hotkey_pending(None);
                    store::show_warning_toast(I18nKey::HotkeyProtectedSingleKey.text());
                }
                HotkeyRecordingPress::Cancel => {
                    hk.finish_recording();
                    hk.register();
                    clear_any_hotkey_recording();
                    break;
                }
                HotkeyRecordingPress::Hotkey(new_hotkey) => {
                    let item_record = store::read(|rt| rt.hotkey_record.clone());
                    let settings_record = store::read(|rt| rt.settings_hotkey_record.clone());
                    if let Some(record) = item_record {
                        hk.finish_recording();
                        if new_hotkey.is_empty() {
                            hk.register();
                            clear_any_hotkey_recording();
                        } else {
                            match hk.register_item_hotkey(record.id, &new_hotkey) {
                                Ok(()) => {
                                    hk.register();
                                    store::finish_hotkey_recording(
                                        record.id,
                                        Some(new_hotkey),
                                        record.format,
                                    );
                                }
                                Err(error) => {
                                    hk.register();
                                    store::show_warning_toast(&error);
                                    clear_any_hotkey_recording();
                                }
                            }
                        }
                    } else if let Some(record) = settings_record {
                        match record.target {
                            SettingsHotkeyTarget::Main => {
                                #[cfg(target_os = "windows")]
                                if new_hotkey.eq_ignore_ascii_case("Win+V")
                                    && !store::with_settings(|settings| {
                                        settings.replace_system_win_v
                                    })
                                {
                                    hk.finish_recording();
                                    hk.register();
                                    store::show_warning_toast(I18nKey::WinVGuideToTakeover.text());
                                    clear_any_hotkey_recording();
                                    break;
                                }
                                if new_hotkey.is_empty() {
                                    hk.finish_recording();
                                    hk.register();
                                    clear_any_hotkey_recording();
                                } else {
                                    let result = hk.update_hotkey(&new_hotkey);
                                    hk.finish_recording();
                                    hk.register();
                                    match result {
                                        Ok(()) => store::finish_settings_hotkey_record(new_hotkey),
                                        Err(error) => {
                                            store::show_warning_toast(&error);
                                            clear_any_hotkey_recording();
                                        }
                                    }
                                }
                            }
                            SettingsHotkeyTarget::Quick => {
                                hk.finish_recording();
                                hk.register();
                                if new_hotkey.is_empty() {
                                    clear_any_hotkey_recording();
                                } else {
                                    match hk.update_quick_hotkey(&new_hotkey) {
                                        Ok(()) => store::finish_settings_hotkey_record(new_hotkey),
                                        Err(error) => {
                                            store::show_warning_toast(&error);
                                            clear_any_hotkey_recording();
                                        }
                                    }
                                }
                            }
                            SettingsHotkeyTarget::PastePlain => {
                                hk.finish_recording();
                                hk.register();
                                if new_hotkey.is_empty() {
                                    clear_any_hotkey_recording();
                                } else {
                                    match hk.update_paste_plain_hotkey(&new_hotkey) {
                                        Ok(()) => store::finish_settings_hotkey_record(new_hotkey),
                                        Err(error) => {
                                            store::show_warning_toast(&error);
                                            clear_any_hotkey_recording();
                                        }
                                    }
                                }
                            }
                            SettingsHotkeyTarget::Latest(slot) => {
                                hk.finish_recording();
                                if new_hotkey.is_empty() {
                                    hk.register();
                                    clear_any_hotkey_recording();
                                } else {
                                    match hk.register_latest_hotkey(slot, &new_hotkey) {
                                        Ok(()) => {
                                            hk.register();
                                            store::finish_settings_hotkey_record(new_hotkey);
                                        }
                                        Err(error) => {
                                            hk.register();
                                            store::show_warning_toast(&error);
                                            clear_any_hotkey_recording();
                                        }
                                    }
                                }
                            }
                        }
                    } else {
                        hk.finish_recording();
                        hk.register();
                        break;
                    }
                    break;
                }
            }
        }
    });
}

pub fn confirm_pending_single_hotkey() -> bool {
    let confirmed = SERVICES.with(|cell| {
        let mut guard = cell.borrow_mut();
        guard
            .as_mut()
            .and_then(|services| services.hotkey.as_mut())
            .is_some_and(|hk| hk.confirm_pending_single())
    });
    if confirmed {
        poll_hotkey_recording();
    }
    confirmed
}

pub fn confirm_settings_pending_single_hotkey() -> bool {
    confirm_pending_single_hotkey()
}

pub fn cancel_item_hotkey_recording() {
    SERVICES.with(|cell| {
        let mut guard = cell.borrow_mut();
        let Some(services) = guard.as_mut() else {
            return;
        };
        if let Some(hk) = services.hotkey.as_mut() {
            hk.finish_recording();
            hk.register();
        }
    });
}

pub fn cancel_settings_hotkey_record() {
    cancel_item_hotkey_recording();
}

pub fn unregister_latest_hotkey(slot: usize) {
    SERVICES.with(|cell| {
        let mut guard = cell.borrow_mut();
        if let Some(hk) = guard.as_mut().and_then(|services| services.hotkey.as_mut()) {
            hk.unregister_latest_hotkey(slot);
        }
    });
}

pub fn unregister_item_hotkey(id: i64) {
    SERVICES.with(|cell| {
        let mut guard = cell.borrow_mut();
        if let Some(hk) = guard.as_mut().and_then(|services| services.hotkey.as_mut()) {
            hk.unregister_item_hotkey(id);
        }
    });
}

fn paste_plain_from_clipboard(clipboard: &GpuiClipboardService) {
    use clippi_core::core::paste_plain::{
        ClipboardContentClass, PastePlainDecision, map_to_plain_paste,
    };
    use clippi_core::platform::clipboard::{
        classify_clipboard_for_plain_paste, with_clipboard_context,
    };

    let blocked = clippi_core::platform::blacklist::is_clippi_foreground()
        || store::with_settings(|settings| {
            clippi_core::platform::focus::get_foreground_app_info()
                .map(|info| {
                    settings
                        .hotkey_blacklist
                        .iter()
                        .any(|name| name == &info.app_name)
                })
                .unwrap_or(false)
        });
    if blocked {
        return;
    }
    let class = with_clipboard_context(classify_clipboard_for_plain_paste)
        .unwrap_or(ClipboardContentClass::Empty);
    let PastePlainDecision::Paste(text) = map_to_plain_paste(class) else {
        return;
    };
    let batch_pasting = clipboard.batch_pasting();
    let skip_next = clipboard.skip_next();
    let wrote = clippi_core::state::app::AppState::with_internal_clipboard_write(
        &batch_pasting,
        &skip_next,
        || clippi_core::services::clipboard_ops::write_text_to_clipboard(&text),
    );
    if !wrote {
        log::warn!("paste-plain hotkey: failed to write plain text back to clipboard");
        return;
    }
    clippi_core::services::clipboard_ops::verify_clipboard_content(&text, 200);
    clippi_core::platform::paste::restore_paste_target();
    let shortcuts = std::sync::Arc::new(store::with_settings(|settings| {
        settings.paste_shortcuts.clone()
    }));
    clippi_core::platform::paste::paste_after_delay(shortcuts);
}

fn tick() {
    if SHOW_REQUESTED.swap(false, Ordering::SeqCst) {
        show_main();
    }
    apply_hotkey_settings();
    let visible = main_window()
        .and_then(|window| window.state())
        .is_some_and(|state| state.visible);
    let mut dirty = false;
    if store::app_update(|app| app.poll_external_editor_edits()).unwrap_or(false) {
        dirty = true;
    }
    store::poll_backend_test();
    store::poll_data_ops();
    store::poll_update();
    if poll_config_sync() {
        dirty = true;
    }
    if store::poll_periodic_maintenance() {
        dirty = true;
    }
    if clippi_core::platform::clipboard::take_thumbnail_ready()
        || clippi_core::services::favicon::take_favicon_ready()
        || clippi_core::services::file_status::take_status_changed()
    {
        dirty = true;
    }
    if clippi_core::platform::util::take_working_set_trim_request() {
        clippi_core::platform::util::trim_process_working_set();
    }
    if store::read(|rt| rt.quick_open) {
        for key in clippi_core::platform::keyboard_hook::take_events() {
            store::handle_quick_key(key);
        }
    }
    let alt_enabled = store::with_settings(|settings| settings.alt_shortcuts_enabled);
    let alt_down = alt_enabled && clippi_core::platform::hotkey::alt_is_down();
    if store::read(|rt| rt.alt_pressed) != alt_down {
        store::update(|rt| rt.alt_pressed = alt_down);
    }
    let system = (
        clippi_core::core::settings::is_system_dark_mode(),
        clippi_core::platform::accent::read_system_accent(),
    );
    let mut appearance_changed = false;
    SERVICES.with(|cell| {
        let mut guard = cell.borrow_mut();
        let Some(services) = guard.as_mut() else {
            return;
        };
        if system != services.last_system {
            services.last_system = system;
            appearance_changed = true;
        }
        if store::app_update(|app| services.clipboard.poll_state(app, visible)).unwrap_or(false) {
            dirty = true;
        }
        let sync = store::app_update(|app| services.sync.poll(app));
        if let Some(outcome) = sync {
            if outcome.data_changed
                && let Some(changed) = store::app_update(|app| {
                    app.reload_items();
                    true
                })
            {
                dirty |= changed;
            }
            dirty |= outcome.state_changed;
        }
        let transfer = store::app_update(|app| services.transfer.poll(app, visible));
        if let Some(outcome) = transfer {
            if outcome.data_changed {
                store::app_update(|app| {
                    app.reload_items();
                });
                store::prune_transfer_selection();
                dirty = true;
            }
            dirty |= outcome.state_changed;
        }
        loop {
            let event = services
                .hotkey
                .as_mut()
                .and_then(|hotkey| hotkey.poll_event());
            let Some(event) = event else {
                break;
            };
            match event {
                HotkeyEvent::Main => {
                    if store::read(|rt| rt.quick_open) {
                        store::quick_hide();
                    }
                    toggle_main()
                }
                HotkeyEvent::Quick => store::quick_toggle(),
                HotkeyEvent::QuickAction(action) => store::handle_quick_action(action),
                HotkeyEvent::PastePlain => paste_plain_from_clipboard(&services.clipboard),
                HotkeyEvent::CustomItem(id) => {
                    let format = store::with_app(|app| app.get_item_hotkey_format(id))
                        .unwrap_or(HotkeyPasteFormat::Default);
                    store::paste_item_with_format(id, format);
                    dirty = true;
                }
                HotkeyEvent::LatestItem(slot) => {
                    let id = store::with_app(|app| app.latest_hotkey_item_id(slot)).flatten();
                    let format = store::with_settings(|settings| {
                        settings
                            .latest_hotkeys
                            .get(slot)
                            .and_then(|entry| {
                                if entry.paste_format.is_empty() {
                                    None
                                } else {
                                    serde_json::from_str(&entry.paste_format).ok()
                                }
                            })
                            .unwrap_or(HotkeyPasteFormat::Default)
                    });
                    if let Some(id) = id {
                        store::paste_item_with_format(id, format);
                        dirty = true;
                    }
                }
            }
        }
        if let Some(enabled) = QUICK_FALLBACK_ACTIONS.with(|slot| slot.take())
            && let Some(hotkey) = services.hotkey.as_mut()
        {
            hotkey.set_quick_actions_enabled(enabled);
        }
        // 快捷键黑名单：前台应用命中时注销全局热键，离开后恢复。
        if store::read(|rt| rt.hotkey_record.is_none()) {
            let blacklist = store::with_settings(|settings| settings.hotkey_blacklist.clone());
            let blocked = if blacklist.is_empty() {
                false
            } else {
                let foreground = clippi_core::platform::focus::get_foreground_app_info()
                    .map(|info| info.app_name)
                    .unwrap_or_default();
                !foreground.is_empty()
                    && clippi_core::core::settings::is_app_in_list(&blacklist, &foreground)
            };
            let want_registered = !blocked;
            if services.hotkey_registered != want_registered {
                if let Some(hotkey) = services.hotkey.as_mut() {
                    if want_registered {
                        hotkey.register();
                        let _ = hotkey.set_win_v_takeover(store::with_settings(|settings| {
                            settings.replace_system_win_v
                        }));
                    } else {
                        hotkey.unregister();
                    }
                }
                services.hotkey_registered = want_registered;
            }
        }
        let tray_action = services.tray.as_ref().and_then(|tray| tray.poll());
        if let Some(action) = tray_action {
            match action {
                TrayAction::Show => show_main(),
                TrayAction::OpenSettings => {
                    store::open_settings(0);
                    show_main();
                }
                TrayAction::CheckUpdate => {
                    store::open_settings(5);
                    store::check_update_manual();
                    show_main();
                    dirty = true;
                }
                TrayAction::Restart => {
                    if let Ok(exe) = std::env::current_exe() {
                        let _ = std::process::Command::new(exe).arg("--restart").spawn();
                    }
                    quit();
                }
                TrayAction::Quit => quit(),
            }
        }
        // 提示条 3 秒自动消失；期间不让轮询每拍都触发重绘。
        let has_toast = store::with_app(|app| app.toast_message.is_some()).unwrap_or(false);
        if has_toast {
            let since = *services
                .toast_since
                .get_or_insert_with(std::time::Instant::now);
            if since.elapsed() >= std::time::Duration::from_secs(3) {
                store::app_update(|app| app.clear_toast());
                services.toast_since = None;
                dirty = true;
            }
        } else {
            services.toast_since = None;
        }
    });
    if dirty || appearance_changed {
        store::notify();
    }
}
