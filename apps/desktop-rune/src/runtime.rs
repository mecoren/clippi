//! 运行时编排：把 `clippi-core` 的后台服务接到 rune 壳上。
//!
//! 负责 200ms 轮询（剪贴板采集、云端同步、传输站）、全局热键事件、托盘菜单、更新检查、
//! 窗口显示 / 隐藏 / 失焦自动隐藏，以及设置改动后重新装载服务。无头测试不构造运行时，
//! `State::runtime` 为 `None` 时所有钩子自动跳过。

use std::sync::{Arc, Mutex};
use std::time::Duration;

use clippi_core::core::i18n_keys::I18nKey;
use clippi_core::core::settings::AppSettings;
use clippi_core::core::types::{ClipboardItem, HotkeyPasteFormat};
use clippi_core::platform::hotkey::{HotkeyEvent, HotkeyListener, create_hotkey_listener};
use clippi_core::platform::tray::{TrayAction, TrayManager};
use clippi_core::services::gpui_clipboard::GpuiClipboardService;
use clippi_core::services::gpui_sync::GpuiSyncService;
use clippi_core::services::poll_loop::POLL_INTERVAL_MS;
use clippi_core::services::transfer_station::GpuiTransferService;
use clippi_core::services::update::{
    UpdateChannel, UpdateChecker, UpdateInfo, UpdatePhase, repo_slug, scheduled_update_check_due,
};
use rune::{AppHandle, Tx};

use crate::state::{State, View};

/// 失焦后多久隐藏（≈ 两次 200ms 轮询，与 gpui 壳一致）。
const AUTO_HIDE_AFTER_SECS: f64 = 0.5;
/// 窗口显示后多久内忽略失焦（防止激活过程中的瞬时失焦把面板关掉）。
const FOCUS_GRACE_SECS: f64 = 0.6;

/// 后台更新检查的结果（线程写、UI 轮询读）。
type UpdateResultSlot = Arc<Mutex<Option<Result<Option<UpdateInfo>, String>>>>;

pub struct Runtime {
    clipboard: GpuiClipboardService,
    sync: GpuiSyncService,
    transfer: GpuiTransferService,
    hotkey: Option<Box<dyn HotkeyListener>>,
    tray: Option<TrayManager>,
    handle: AppHandle<State>,
    /// 下一次轮询服务的截止时刻（秒）。
    next_tick: Option<f64>,
    /// 上一次已知的窗口可见状态。
    visible: bool,
    /// 窗口上次变为可见的时刻（秒）。
    shown_at: Option<f64>,
    /// 失焦开始的时刻（秒）；获得过焦点后才开始计时。
    blur_since: Option<f64>,
    /// 自上次显示以来是否拿到过焦点。
    foreground_since_show: bool,
    /// 更新状态（设置页「关于」与提示条读取）。
    pub update_phase: UpdatePhase,
    pub update_info: Option<UpdateInfo>,
    update_channel: UpdateChannel,
    update_slot: UpdateResultSlot,
    /// 更新下载进度（后台线程写、轮询读）。
    update_progress: Arc<Mutex<UpdatePhase>>,
    /// 下载完成后解析到的更新信息。
    update_resolved: Arc<Mutex<Option<UpdateInfo>>>,
    downloading_update: bool,
    /// 上次看到的系统明暗 / 强调色（跟随系统外观时用来发现变化）。
    last_system: (bool, Option<(u8, u8, u8)>),
    /// 正在录制哪个热键：0 主热键 / 1 快速热键 / 2 纯文本热键 / 3.. 最近 N 条（槽位 = value - 3）。
    pub recording: Option<u8>,
}

impl Runtime {
    /// 构造运行时并启动后台服务。只在真实进程（`main.rs`）里调用。
    pub fn new(handle: AppHandle<State>, state: &State) -> Self {
        let settings = &state.app.settings;
        let clipboard = GpuiClipboardService::new(
            settings.clipboard_app_blacklist.clone(),
            settings.record_images,
            settings.record_files,
        );
        let sync = GpuiSyncService::new(settings, state.app.sync_dirty.clone());
        let transfer = GpuiTransferService::new(settings);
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
        let tray = Some(TrayManager::new());
        let mut runtime = Runtime {
            clipboard,
            sync,
            transfer,
            hotkey,
            tray,
            handle: handle.clone(),
            next_tick: None,
            visible: false,
            shown_at: None,
            blur_since: None,
            foreground_since_show: false,
            update_phase: UpdatePhase::Idle,
            update_info: None,
            update_channel: UpdateChannel::from_setting(&settings.update_channel),
            update_slot: Arc::new(Mutex::new(None)),
            update_progress: Arc::new(Mutex::new(UpdatePhase::Idle)),
            update_resolved: Arc::new(Mutex::new(None)),
            downloading_update: false,
            last_system: (
                clippi_core::core::settings::is_system_dark_mode(),
                clippi_core::platform::accent::read_system_accent(),
            ),
            recording: None,
        };
        runtime.apply_settings(settings, &state.app.items);
        // 记住的位置：仅「记忆」模式且保存过坐标时设置。
        if settings.window_position_mode == "remember"
            && settings.saved_window_x >= 0
            && settings.saved_window_y >= 0
        {
            handle.set_position((settings.saved_window_x, settings.saved_window_y));
        }
        if scheduled_update_check_due(&settings.update_last_check_at, chrono::Utc::now()) {
            runtime.start_update_check();
        }
        runtime
    }

    /// 托盘文案随语言切换刷新。
    pub fn refresh_language(&mut self) {
        if let Some(tray) = self.tray.as_mut() {
            tray.update_language();
        }
    }

    /// 开始录制全局热键（`slot`：0 主 / 1 快速 / 2 纯文本 / 3.. 最近 N 条）。
    pub fn start_recording(&mut self, slot: u8) {
        let Some(hk) = self.hotkey.as_mut() else {
            self.recording = Some(slot);
            return;
        };
        if slot >= 3 {
            hk.start_custom_recording();
        } else {
            hk.start_recording();
        }
        self.recording = Some(slot);
    }

    /// 轮询热键录制结果的落盘处理。
    fn poll_recording(&mut self, state: &mut State) -> bool {
        let Some(slot) = self.recording else {
            return false;
        };
        let pressed = self
            .hotkey
            .as_mut()
            .and_then(|hk| hk.poll_recording_pressed());
        let Some(pressed) = pressed else {
            return false;
        };
        use clippi_core::platform::hotkey::HotkeyRecordingPress;
        match pressed {
            HotkeyRecordingPress::Hotkey(recorded) => {
                match slot {
                    0 => state.app.settings.hotkey = recorded,
                    1 => state.app.settings.quick_hotkey = recorded,
                    2 => state.app.settings.paste_plain_hotkey = recorded,
                    _ => {
                        let index = (slot - 3) as usize;
                        if let Some(entry) = state.app.settings.latest_hotkeys.get_mut(index) {
                            entry.hotkey = recorded;
                        }
                    }
                }
                state.app.settings.save();
                self.recording = None;
                self.apply_settings(&state.app.settings, &state.app.items);
                true
            }
            HotkeyRecordingPress::Cancel => {
                self.recording = None;
                true
            }
            HotkeyRecordingPress::Rejected => {
                state.show_toast(I18nKey::HotkeyModifierDoubleOnly.text(), true);
                true
            }
            HotkeyRecordingPress::AwaitingSingle(_) => {
                state.show_toast(I18nKey::HotkeySingleAwaiting.text(), false);
                true
            }
            _ => false,
        }
    }

    /// 设置改动后重新装载服务（黑名单、记录开关、同步 / 传输配置、热键）。
    pub fn apply_settings(&mut self, settings: &AppSettings, items: &[ClipboardItem]) {
        self.clipboard
            .set_app_blacklist(settings.clipboard_app_blacklist.clone());
        self.clipboard.set_record_images(settings.record_images);
        self.clipboard.set_record_files(settings.record_files);
        self.sync.reload_from_settings(settings);
        self.transfer.reload_from_settings(settings);
        // 窗口过渡动画：设置三态（None 跟随系统，这里按开启处理；无动画的 rune 壳不影响布局）。
        clippi_core::platform::window_motion::set_enabled(settings.window_motion.unwrap_or(true));
        if let Some(hk) = self.hotkey.as_mut() {
            let _ = hk.update_hotkey(&settings.hotkey);
            let quick = if settings.quick_hotkey_enabled {
                settings.quick_hotkey.as_str()
            } else {
                ""
            };
            let _ = hk.update_quick_hotkey(quick);
            let _ = hk.update_paste_plain_hotkey(&settings.paste_plain_hotkey);
            hk.set_win_v_opens_quick_window(settings.win_v_opens_quick_window);
            let _ = hk.set_win_v_takeover(settings.replace_system_win_v);
        }
        self.sync_item_hotkeys(items, settings);
    }

    /// 同步条目级热键与「最近 N 条」热键注册（与 gpui 壳 `poll_hotkey_registrations` 同口径）。
    pub fn sync_item_hotkeys(&mut self, items: &[ClipboardItem], settings: &AppSettings) {
        let Some(hk) = self.hotkey.as_mut() else {
            return;
        };
        let item_hotkeys: Vec<(i64, String)> = items
            .iter()
            .filter(|item| !item.custom_hotkey.is_empty())
            .map(|item| (item.id, item.custom_hotkey.clone()))
            .collect();
        let latest_hotkeys: Vec<(usize, String)> = settings
            .latest_hotkeys
            .iter()
            .enumerate()
            .filter(|(_, entry)| !entry.hotkey.is_empty())
            .map(|(slot, entry)| (slot, entry.hotkey.clone()))
            .collect();
        hk.reload_custom_hotkeys(&item_hotkeys, &latest_hotkeys);
    }

    /// 后台线程检查更新（不阻塞 UI）。已经在一个检查中则忽略。
    pub fn start_update_check(&mut self) {
        if matches!(self.update_phase, UpdatePhase::Checking) {
            return;
        }
        let Some((owner, repo)) = repo_slug() else {
            return;
        };
        let channel = self.update_channel;
        let slot = Arc::clone(&self.update_slot);
        self.update_phase = UpdatePhase::Checking;
        std::thread::spawn(move || {
            let checker = UpdateChecker::new(env!("CLIPPI_APP_VERSION"), owner, repo);
            let result = checker
                .check_full(channel)
                .map_err(|error| error.user_message());
            if let Ok(mut guard) = slot.lock() {
                *guard = Some(result);
            }
        });
    }

    /// 下载并准备更新（后台线程；进度写入 `update_progress`，由轮询回传）。
    pub fn start_update_download(&mut self) {
        if self.downloading_update {
            return;
        }
        let Some(info) = self.update_info.clone() else {
            self.start_update_check();
            return;
        };
        self.downloading_update = true;
        self.update_phase = UpdatePhase::Downloading { progress: 0 };
        let channel = self.update_channel;
        let progress = Arc::clone(&self.update_progress);
        let resolved = Arc::clone(&self.update_resolved);
        if let Ok(mut guard) = progress.lock() {
            *guard = UpdatePhase::Downloading { progress: 0 };
        }
        if let Ok(mut guard) = resolved.lock() {
            *guard = Some(info);
        }
        std::thread::spawn(move || {
            let progress_cb = {
                let progress = Arc::clone(&progress);
                move |phase: UpdatePhase| {
                    if let Ok(mut guard) = progress.lock() {
                        *guard = phase;
                    }
                }
            };
            let resolved_cb = {
                let resolved = Arc::clone(&resolved);
                move |info: UpdateInfo| {
                    if let Ok(mut guard) = resolved.lock() {
                        *guard = Some(info);
                    }
                }
            };
            if let Err(error) = clippi_core::services::updater::download_latest_and_prepare(
                channel,
                progress_cb,
                resolved_cb,
            ) && let Ok(mut guard) = progress.lock()
            {
                *guard = UpdatePhase::Error(error);
            }
        });
    }

    /// 轮询下载进度。
    fn poll_update_download(&mut self) -> bool {
        if !self.downloading_update {
            return false;
        }
        let phase = self
            .update_progress
            .lock()
            .ok()
            .map(|guard| guard.clone())
            .unwrap_or(UpdatePhase::Idle);
        if let Ok(mut guard) = self.update_resolved.lock()
            && let Some(info) = guard.take()
        {
            self.update_info = Some(info);
        }
        let done = matches!(phase, UpdatePhase::ReadyToRestart | UpdatePhase::Error(_));
        if done {
            self.downloading_update = false;
        }
        let changed = self.update_phase != phase;
        self.update_phase = phase;
        changed || done
    }

    /// 启动已下载好的安装程序并退出当前进程。
    pub fn install_update(&mut self, state: &mut State) {
        let Some(info) = self.update_info.clone() else {
            return;
        };
        match clippi_core::services::updater::launch_prepared_update(&info, 0) {
            Ok(()) => {
                self.prepare_shutdown(state);
                self.handle.quit();
            }
            Err(error) => {
                log::warn!("launch update failed: {error}");
                let message = I18nKey::UpdateErrDownload.fmt(&[&error]);
                state.show_toast(message, true);
            }
        }
    }

    /// 更新检查完成后的处理：写回状态并提示。
    fn poll_update_result(&mut self, state: &mut State) -> bool {
        let result = self
            .update_slot
            .lock()
            .ok()
            .and_then(|mut guard| guard.take());
        let Some(result) = result else {
            return false;
        };
        match result {
            Ok(Some(info)) => {
                log::info!("update available: {}", info.latest_version);
                state.app.settings.update_last_check_at = chrono::Utc::now().to_rfc3339();
                state.app.settings.save();
                let message = I18nKey::ToastUpdateAvailable.fmt(&[&info.latest_version]);
                state.show_toast(message, false);
                self.update_info = Some(info);
                self.update_phase = UpdatePhase::UpdateAvailable;
                if let Some(tray) = self.tray.as_mut() {
                    tray.set_update_available(true);
                }
            }
            Ok(None) => {
                state.app.settings.update_last_check_at = chrono::Utc::now().to_rfc3339();
                state.app.settings.save();
                self.update_phase = UpdatePhase::UpToDate;
            }
            Err(error) => {
                log::warn!("update check failed: {error}");
                self.update_phase = UpdatePhase::Error(error);
            }
        }
        true
    }

    /// 显示（或聚焦）主窗口：刷新列表与主题，清掉失焦计时。
    pub fn show_main(&mut self, state: &mut State, tx: &mut Tx, now: f64) {
        state.app.reload_items();
        state.refresh_theme();
        self.handle.open();
        self.visible = true;
        self.shown_at = Some(now);
        self.blur_since = None;
        self.foreground_since_show = false;
        tx.request_poll();
    }

    /// 隐藏窗口但不重读列表（关闭按钮 / 粘贴后收起）。
    pub fn hide_now(&mut self, tx: &mut Tx) {
        self.handle.hide();
        self.visible = false;
        self.blur_since = None;
        self.foreground_since_show = false;
        tx.request_poll();
    }

    /// 隐藏主窗口（保留视图状态；再次显示时 reload）。
    pub fn hide_main(&mut self, state: &mut State, tx: &mut Tx) {
        // 保存当前几何到设置。
        state.app.settings.save();
        self.handle.hide();
        self.visible = false;
        self.blur_since = None;
        self.foreground_since_show = false;
        tx.request_poll();
    }

    /// 退出前清理：WAL checkpoint、使用记录刷盘、配置落盘。
    fn prepare_shutdown(&self, state: &mut State) {
        let _ = state.app.db.checkpoint();
        clippi_core::services::usage_touch::flush();
        state.app.settings.save();
        log::info!("shutdown: clippi-rune exiting");
    }

    fn quit(&mut self, state: &mut State) {
        self.prepare_shutdown(state);
        self.handle.quit();
    }

    fn restart(&mut self, state: &mut State) {
        match clippi_core::core::settings::spawn_new_process() {
            Ok(()) => {
                self.prepare_shutdown(state);
                self.handle.quit();
            }
            Err(error) => {
                log::warn!("restart failed: {error}");
                state.show_toast(I18nKey::ToastRestartFailed.text(), true);
            }
        }
    }

    /// 200ms 轮询：服务、热键、托盘、更新、自动隐藏。返回是否需要重绘。
    pub fn poll(&mut self, state: &mut State, t: f64, tx: &mut Tx) -> bool {
        if let Some(next) = self.next_tick
            && t < next
        {
            return false;
        }
        self.next_tick = Some(t + POLL_INTERVAL_MS as f64 / 1000.0);
        tx.wake_after(Duration::from_millis(POLL_INTERVAL_MS));
        let mut dirty = false;

        // --- 窗口可见性变化 ---
        let visible = self.handle.is_visible();
        if visible != self.visible {
            self.visible = visible;
            if visible {
                self.shown_at = Some(t);
                self.foreground_since_show = false;
                self.blur_since = None;
            } else {
                self.blur_since = None;
                self.foreground_since_show = false;
            }
            dirty = true;
        }

        // --- 剪贴板采集 ---
        let State { app, .. } = state;
        if self.clipboard.poll_state(app, visible) {
            dirty = true;
        }
        // --- 云端同步 ---
        let sync = self.sync.poll(app);
        if sync.data_changed {
            app.reload_items();
            dirty = true;
        }
        dirty |= sync.state_changed;
        // --- 传输站 ---
        let transfer = self.transfer.poll(app, visible);
        if transfer.data_changed {
            app.reload_items();
            dirty = true;
        }
        dirty |= transfer.state_changed;
        // --- 应用级提示（AppState 的 toast_message → rune 壳的 toast）---
        if let Some(message) = state.app.toast_message.take() {
            state.show_toast(message, false);
            dirty = true;
        }

        // --- 全局热键 ---
        let mut main_presses = 0usize;
        while let Some(event) = self.hotkey.as_mut().and_then(|hk| hk.poll_event()) {
            if matches!(event, HotkeyEvent::Main) {
                main_presses += 1;
                continue;
            }
            if main_presses > 0 {
                self.toggle_main(state, tx, t);
                main_presses = 0;
            }
            match event {
                HotkeyEvent::Main => {}
                HotkeyEvent::Quick => self.toggle_quick(state, tx, t),
                HotkeyEvent::QuickAction(action) => self.handle_quick_action(state, action, tx),
                HotkeyEvent::PastePlain => self.paste_plain_from_clipboard(state),
                HotkeyEvent::CustomItem(id) => {
                    let format = state.app.get_item_hotkey_format(id);
                    self.leave_quick(state);
                    paste_item_with_format(&mut state.app, id, format);
                    dirty = true;
                }
                HotkeyEvent::LatestItem(slot) => {
                    if let Some(id) = state.app.latest_hotkey_item_id(slot) {
                        let format = state
                            .app
                            .settings
                            .latest_hotkeys
                            .get(slot)
                            .map(|entry| parse_paste_format(&entry.paste_format))
                            .unwrap_or(HotkeyPasteFormat::Default);
                        self.leave_quick(state);
                        paste_item_with_format(&mut state.app, id, format);
                        dirty = true;
                    }
                }
            }
        }
        if main_presses > 0 {
            self.toggle_main(state, tx, t);
        }

        // --- 托盘 ---
        if let Some(action) = self.tray.as_ref().and_then(|tray| tray.poll()) {
            match action {
                TrayAction::Show => self.show_main(state, tx, t),
                TrayAction::OpenSettings => {
                    state.view = View::Settings;
                    self.show_main(state, tx, t);
                }
                TrayAction::Restart => self.restart(state),
                TrayAction::Quit => self.quit(state),
                TrayAction::CheckUpdate => {
                    state.view = View::Settings;
                    self.show_main(state, tx, t);
                    self.start_update_check();
                }
            }
            dirty = true;
        }

        // --- 热键录制结果 ---
        dirty |= self.poll_recording(state);

        // --- 更新检查结果 / 下载进度 ---
        dirty |= self.poll_update_result(state);
        dirty |= self.poll_update_download();

        // --- 系统外观变化（主题 / 强调色跟随系统时即时刷新） ---
        let system = (
            clippi_core::core::settings::is_system_dark_mode(),
            clippi_core::platform::accent::read_system_accent(),
        );
        if system != self.last_system {
            self.last_system = system;
            state.refresh_theme();
            dirty = true;
        }

        // --- 失焦自动隐藏 ---
        if state.focused {
            self.blur_since = None;
            if visible {
                self.foreground_since_show = true;
            }
        } else if visible
            && self.foreground_since_show
            && self
                .shown_at
                .is_none_or(|shown| t - shown > FOCUS_GRACE_SECS)
        {
            self.blur_since.get_or_insert(t);
        }
        if let Some(since) = self.blur_since
            && visible
            && state.app.settings.auto_hide
            && !state.pinned
            && state.ui.panel.is_none()
            && state.view != View::Settings
            && t - since >= AUTO_HIDE_AFTER_SECS
        {
            log::debug!("auto-hide after focus loss");
            self.hide_main(state, tx);
            dirty = true;
        }

        dirty
    }

    /// 更新通道（设置页修改后调用）。
    pub fn set_update_channel(&mut self, settings: &AppSettings) {
        self.update_channel = UpdateChannel::from_setting(&settings.update_channel);
    }

    /// 设置页「版本」标签读取的更新状态。
    pub fn update_state(&self) -> (UpdatePhase, Option<UpdateInfo>) {
        (self.update_phase.clone(), self.update_info.clone())
    }

    fn toggle_main(&mut self, state: &mut State, tx: &mut Tx, t: f64) {
        if self.visible {
            // 已经显示且最近刚显示（同一手势的重复事件）时忽略，否则隐藏。
            if self.shown_at.is_some_and(|shown| t - shown < 0.35) {
                return;
            }
            self.hide_main(state, tx);
        } else {
            if state.view == View::Quick {
                state.view = View::Clipboard;
            }
            self.show_main(state, tx, t);
            focus_search(state, tx);
        }
    }

    fn toggle_quick(&mut self, state: &mut State, tx: &mut Tx, t: f64) {
        if state.view == View::Quick && self.visible {
            self.leave_quick(state);
            self.hide_main(state, tx);
            return;
        }
        state.view = View::Quick;
        state.ui.search.replace_text("");
        state.ui.search_applied.clear();
        state.app.set_keyword("");
        state.clear_selection();
        self.show_main(state, tx, t);
        focus_search(state, tx);
    }

    fn leave_quick(&mut self, state: &mut State) {
        if state.view == View::Quick {
            state.view = View::Clipboard;
        }
    }

    fn handle_quick_action(
        &mut self,
        state: &mut State,
        action: clippi_core::platform::hotkey::QuickAction,
        tx: &mut Tx,
    ) {
        use clippi_core::platform::hotkey::QuickAction;
        match action {
            QuickAction::Close => {
                self.leave_quick(state);
                self.hide_main(state, tx);
            }
            QuickAction::Previous => {
                crate::state::step_selection(state, -1);
            }
            QuickAction::Next => {
                crate::state::step_selection(state, 1);
            }
            QuickAction::Paste => {
                crate::state::paste_selection(state, false, tx);
                self.leave_quick(state);
                self.hide_main(state, tx);
            }
            QuickAction::PasteShift => {
                crate::state::paste_selection(state, true, tx);
                self.leave_quick(state);
                self.hide_main(state, tx);
            }
            _ => {}
        }
    }

    /// 快捷粘贴纯文本：把当前剪贴板内容映射成纯文本写回并粘贴（与 gpui 壳同口径）。
    fn paste_plain_from_clipboard(&mut self, state: &mut State) {
        use clippi_core::core::paste_plain::{
            ClipboardContentClass, PastePlainDecision, map_to_plain_paste,
        };
        use clippi_core::platform::clipboard::{
            classify_clipboard_for_plain_paste, with_clipboard_context,
        };
        let settings = &state.app.settings;
        if clippi_core::platform::blacklist::is_clippi_foreground() {
            return;
        }
        if let Some(info) = clippi_core::platform::focus::get_foreground_app_info()
            && settings.hotkey_blacklist.contains(&info.app_name)
        {
            return;
        }
        let class = with_clipboard_context(classify_clipboard_for_plain_paste)
            .unwrap_or(ClipboardContentClass::Empty);
        let PastePlainDecision::Paste(text) = map_to_plain_paste(class) else {
            return;
        };
        let batch_pasting = self.clipboard.batch_pasting();
        let skip_next = self.clipboard.skip_next();
        let wrote = clippi_core::state::app::AppState::with_internal_clipboard_write(
            &batch_pasting,
            &skip_next,
            || clippi_core::services::clipboard_ops::write_text_to_clipboard(&text),
        );
        if !wrote {
            log::warn!("paste-plain hotkey: failed to write plain text to clipboard");
            return;
        }
        clippi_core::services::clipboard_ops::verify_clipboard_content(&text, 200);
        clippi_core::platform::paste::restore_paste_target();
        let shortcuts = Arc::new(state.app.settings.paste_shortcuts.clone());
        clippi_core::platform::paste::paste_after_delay(shortcuts);
    }
}

/// 解析 `latest_hotkeys[].paste_format`（空 = Default；JSON 字符串或裸枚举名都接受）。
fn parse_paste_format(raw: &str) -> HotkeyPasteFormat {
    let name = raw.trim().trim_matches('"');
    match name {
        "PlainText" => HotkeyPasteFormat::PlainText,
        "ImageBitmap" => HotkeyPasteFormat::ImageBitmap,
        "ImagePath" => HotkeyPasteFormat::ImagePath,
        "OcrText" => HotkeyPasteFormat::OcrText,
        "FilePath" => HotkeyPasteFormat::FilePath,
        "Rgb" => HotkeyPasteFormat::Rgb,
        "Hex" => HotkeyPasteFormat::Hex,
        _ => HotkeyPasteFormat::Default,
    }
}

/// 把条目按指定粘贴格式粘贴（条目级热键 / 最近 N 条热键用）。
pub fn paste_item_with_format(
    app: &mut clippi_core::state::app::AppState,
    id: i64,
    format: HotkeyPasteFormat,
) {
    match format {
        HotkeyPasteFormat::Default => {
            let plain = app.settings.copy_as_plain_text;
            app.paste_item(id, plain);
        }
        HotkeyPasteFormat::PlainText => app.paste_item_plain(id),
        HotkeyPasteFormat::ImageBitmap => app.paste_image_as_bitmap(id),
        HotkeyPasteFormat::ImagePath => app.paste_image_path(id),
        HotkeyPasteFormat::OcrText => app.paste_ocr(id),
        HotkeyPasteFormat::FilePath => app.paste_file_path(id),
        HotkeyPasteFormat::Rgb => app.paste_as_rgb(id),
        HotkeyPasteFormat::Hex => app.paste_as_hex(id),
    }
}

fn focus_search(state: &mut State, tx: &mut Tx) {
    if state.app.settings.auto_focus_search {
        tx.focus("search-input", false);
    }
}

/// 供 `actions::dispatch` 在快捷模式下粘贴后收起窗口。
pub fn hide_after_paste(state: &mut State, tx: &mut Tx) {
    if state.view != View::Quick {
        return;
    }
    state.view = View::Clipboard;
    state.clear_selection();
    let mut runtime = state.runtime.take();
    if let Some(runtime) = runtime.as_mut() {
        runtime.hide_now(tx);
    }
    state.runtime = runtime;
}
