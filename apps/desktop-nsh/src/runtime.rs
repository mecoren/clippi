//! 运行时服务接线：200ms 轮询（剪贴板采集、同步、传输站、热键、托盘、系统外观）。
//! 所有服务在引擎线程执行；后台线程只通过服务自身的通道回传。

use clippi_core::core::i18n_keys::I18nKey;
use clippi_core::platform::hotkey::{HotkeyEvent, HotkeyListener, create_hotkey_listener};
use clippi_core::platform::tray::{TrayAction, TrayManager};
use clippi_core::services::gpui_clipboard::GpuiClipboardService;
use clippi_core::services::gpui_sync::GpuiSyncService;
use clippi_core::services::transfer_station::GpuiTransferService;
use nsh_core::element::desktop::{WindowRef, quit};

use crate::store;
use nsh_core::prelude::*;
use std::cell::{Cell, RefCell};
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

struct Services {
    clipboard: GpuiClipboardService,
    sync: GpuiSyncService,
    transfer: GpuiTransferService,
    hotkey: Option<Box<dyn HotkeyListener>>,
    tray: Option<TrayManager>,
    last_system: (bool, Option<(u8, u8, u8)>),
    toast_since: Option<std::time::Instant>,
}

thread_local! {
    static SERVICES: RefCell<Option<Services>> = const { RefCell::new(None) };
    static MAIN_WINDOW: RefCell<Option<WindowRef>> = const { RefCell::new(None) };
    static STARTED: Cell<bool> = const { Cell::new(false) };
}

/// 由主窗口渲染时登记窗口句柄，供托盘与全局热键显隐窗口。
pub fn bind_window(window: WindowRef) {
    MAIN_WINDOW.with(|cell| {
        let replace = cell
            .borrow()
            .as_ref()
            .is_none_or(|existing| existing.id() != window.id());
        if replace {
            let close_window = window.clone();
            window.on_close_press(move |_| {
                if tray_available() {
                    close_window.hide();
                } else {
                    quit();
                }
            });
            *cell.borrow_mut() = Some(window);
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
    let hotkey = create_hotkey_listener(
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
            hotkey,
            tray,
            last_system: (
                clippi_core::core::settings::is_system_dark_mode(),
                clippi_core::platform::accent::read_system_accent(),
            ),
            toast_since: None,
        });
    });
    set_interval(Duration::from_millis(200), tick);
}

fn main_window() -> Option<WindowRef> {
    MAIN_WINDOW.with(|cell| cell.borrow().clone())
}

fn show_main() {
    if let Some(window) = main_window() {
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
            window.hide();
        } else {
            window.show();
            window.focus();
        }
    }
}

fn tick() {
    if SHOW_REQUESTED.swap(false, Ordering::SeqCst) {
        show_main();
    }
    let visible = main_window()
        .and_then(|window| window.state())
        .is_some_and(|state| state.visible);
    let mut dirty = false;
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
                HotkeyEvent::Main => toggle_main(),
                HotkeyEvent::Quick => show_main(),
                HotkeyEvent::PastePlain => {
                    if let Some(id) = store::read(|rt| rt.selected_id) {
                        store::paste_item(id, true);
                    }
                }
                HotkeyEvent::CustomItem(id) => {
                    store::app_update(|app| app.paste_item(id, false));
                    dirty = true;
                }
                HotkeyEvent::LatestItem(slot) => {
                    let id = store::with_app(|app| app.latest_hotkey_item_id(slot)).flatten();
                    if let Some(id) = id {
                        store::app_update(|app| app.paste_item(id, false));
                        dirty = true;
                    }
                }
                _ => {}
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
                    store::app_update(|app| app.show_toast(I18nKey::VersionChecking.text()));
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
