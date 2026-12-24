//! 运行时服务接线：200ms 轮询（剪贴板采集、同步、传输站、热键、托盘、系统外观）。
//! 所有服务在引擎线程执行；后台线程只通过服务自身的通道回传。

use clippi_core::core::i18n_keys::I18nKey;
use clippi_core::core::types::HotkeyPasteFormat;
use clippi_core::platform::hotkey::{
    HotkeyEvent, HotkeyListener, HotkeyRecordingPress, create_hotkey_listener,
};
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

pub fn hide_main() {
    if let Some(window) = main_window() {
        window.hide();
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
    hotkey: Option<Box<dyn HotkeyListener>>,
    tray: Option<TrayManager>,
    last_system: (bool, Option<(u8, u8, u8)>),
    toast_since: Option<std::time::Instant>,
    applied: AppliedHotkeys,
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
            hotkey,
            tray,
            last_system: (
                clippi_core::core::settings::is_system_dark_mode(),
                clippi_core::platform::accent::read_system_accent(),
            ),
            toast_since: None,
            applied,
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

fn schedule_recording_poll() {
    set_timeout(Duration::from_millis(60), || {
        if store::read(|rt| rt.hotkey_record.is_none()) {
            return;
        }
        poll_hotkey_recording();
        if store::read(|rt| rt.hotkey_record.is_some()) {
            schedule_recording_poll();
        }
    });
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
                    store::set_hotkey_pending_single(Some(candidate));
                }
                #[cfg(target_os = "windows")]
                HotkeyRecordingPress::AwaitingDouble(_) => {
                    store::set_hotkey_pending_single(None);
                    store::show_warning_toast(I18nKey::HotkeyModifierAwaiting.text());
                }
                #[cfg(target_os = "windows")]
                HotkeyRecordingPress::PendingCleared => {
                    store::set_hotkey_pending_single(None);
                }
                HotkeyRecordingPress::Rejected => {
                    store::set_hotkey_pending_single(None);
                    store::show_warning_toast(I18nKey::HotkeyProtectedSingleKey.text());
                }
                HotkeyRecordingPress::Cancel => {
                    hk.finish_recording();
                    hk.register();
                    store::clear_hotkey_recording();
                    break;
                }
                HotkeyRecordingPress::Hotkey(new_hotkey) => {
                    let Some(record) = store::read(|rt| rt.hotkey_record.clone()) else {
                        hk.finish_recording();
                        hk.register();
                        break;
                    };
                    hk.finish_recording();
                    if new_hotkey.is_empty() {
                        hk.register();
                        store::clear_hotkey_recording();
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
                                store::clear_hotkey_recording();
                            }
                        }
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
