//! 壳层状态：共享 `AppState` 放在线程本地，UI 状态放在一个全局 NSH 信号里。
//! 当前版本任何 UI 变更都会刷新界面；第三阶段再按页面拆分订阅。

use clippi_core::core::emoji::{EmojiEntry, emojis, extra_entries};
use clippi_core::core::i18n::set_language as set_i18n_language;
use clippi_core::core::i18n_keys::I18nKey;
use clippi_core::core::settings::AppSettings;
use clippi_core::core::types::{
    ClipboardItem, ContentType, DisplayKind, FileData, HotkeyPasteFormat,
};
use clippi_core::state::app::AppState;
use nsh_core::prelude::*;
use std::cell::RefCell;
use std::time::Duration;

use crate::theme::{self, Palette};

thread_local! {
    static APP: RefCell<Option<AppState>> = const { RefCell::new(None) };
    static FALLBACK: RefCell<AppSettings> = RefCell::new(AppSettings::default());
    static LOAD_ERROR: RefCell<Option<String>> = const { RefCell::new(None) };
    static ROUTE_SIGNAL: RefCell<Option<Signal<Route>>> = const { RefCell::new(None) };
    static SEARCH_REF: RefCell<Option<ElementRef>> = const { RefCell::new(None) };
    static EDIT_FIND: RefCell<(String, String)> = const { RefCell::new((String::new(), String::new())) };
    static MENU_OPENED: RefCell<Option<std::time::Instant>> = const { RefCell::new(None) };
    static FONT_FAMILIES: RefCell<Option<Vec<String>>> = const { RefCell::new(None) };
    static BACKEND_FORM: RefCell<BackendForm> = const { RefCell::new(BackendForm::new()) };
    static PREPARED_RESTORE: RefCell<Option<clippi_core::core::backup::PreparedRestore>> =
        const { RefCell::new(None) };
    static PENDING_DB_PATH: RefCell<Option<std::path::PathBuf>> = const { RefCell::new(None) };
    static PENDING_RESTORE_SELECTION: RefCell<Option<clippi_core::core::backup::BackupContents>> =
        const { RefCell::new(None) };
    static DRAG_CANDIDATE: RefCell<Option<(i64, f32, f32)>> = const { RefCell::new(None) };
    static DRAG_DRAGGING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

static BACKEND_TEST_RESULT: std::sync::Mutex<Option<Result<(), String>>> =
    std::sync::Mutex::new(None);

#[derive(Clone, Default, Debug, PartialEq, Eq)]
pub struct BackendForm {
    pub name: String,
    pub folder_path: String,
    pub root_url: String,
    pub webdav_path: String,
    pub username: String,
    pub password: String,
}

impl BackendForm {
    const fn new() -> Self {
        Self {
            name: String::new(),
            folder_path: String::new(),
            root_url: String::new(),
            webdav_path: String::new(),
            username: String::new(),
            password: String::new(),
        }
    }
}

pub fn backend_form() -> BackendForm {
    BACKEND_FORM.with(|form| form.borrow().clone())
}

pub fn update_backend_form(change: impl FnOnce(&mut BackendForm)) {
    BACKEND_FORM.with(|form| change(&mut form.borrow_mut()));
}

/// 系统字体族列表（首次枚举后缓存）。
pub fn font_families() -> Vec<String> {
    FONT_FAMILIES.with(|cache| {
        if cache.borrow().is_none() {
            let families = clippi_core::platform::system_font::system_font_families();
            *cache.borrow_mut() = Some(families);
        }
        cache.borrow().clone().unwrap_or_default()
    })
}

/// 原生弹出菜单打开时标记，失焦自动隐藏在此期间不触发。
pub fn mark_menu_opened() {
    MENU_OPENED.with(|slot| *slot.borrow_mut() = Some(std::time::Instant::now()));
}

pub fn menu_recently_opened() -> bool {
    MENU_OPENED.with(|slot| {
        slot.borrow()
            .is_some_and(|at| at.elapsed() < Duration::from_millis(1200))
    })
}

pub fn editor_find_state() -> (String, String) {
    EDIT_FIND.with(|state| state.borrow().clone())
}

pub fn set_editor_find_state(query: String, replace: String) {
    EDIT_FIND.with(|state| *state.borrow_mut() = (query, replace));
}

fn clear_editor_find_state() {
    EDIT_FIND.with(|state| *state.borrow_mut() = (String::new(), String::new()));
}

/// 登记搜索框的 ElementRef，供 Ctrl+F 聚焦。
pub fn bind_search_ref(handle: ElementRef) {
    SEARCH_REF.with(|slot| *slot.borrow_mut() = Some(handle));
}

pub fn focus_search() {
    SEARCH_REF.with(|slot| {
        if let Some(handle) = slot.borrow().as_ref() {
            handle.focus();
        }
    });
}

/// 由根组件登记路由信号；页面只在路由切换时挂载/卸载，页面内输入框不会因数据刷新被重建。
pub fn init_route_signal(signal: Signal<Route>) {
    ROUTE_SIGNAL.with(|slot| *slot.borrow_mut() = Some(signal));
}

fn sync_route(route: Route) {
    ROUTE_SIGNAL.with(|slot| {
        if let Some(signal) = *slot.borrow()
            && signal.get_untracked() != route
        {
            signal.set(route);
        }
    });
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Route {
    #[default]
    Main,
    Settings,
    Edit,
    Emoji,
    Transfer,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum ConfirmKind {
    DeleteItem(i64),
    ClearData,
    DeleteTransfer(u64),
    DeleteTransferBatch(Vec<String>),
    DeleteTag(i64),
    RestoreBackup,
    MigrateDb,
}

#[derive(Clone)]
pub struct TagEditState {
    pub id: i64,
    pub name: String,
    pub color: String,
}

#[derive(Clone)]
pub struct ConfirmState {
    pub kind: ConfirmKind,
    pub step: u8,
    pub ready: bool,
    pub token: u64,
    pub hold_until: Option<std::time::Instant>,
}

#[derive(Clone)]
pub struct EditorState {
    pub id: Option<i64>,
    pub text: String,
    pub kind: String,
    pub html_cache: Option<crate::editor::HtmlCache>,
}

#[derive(Clone)]
pub struct EmojiCell {
    pub text: String,
    pub label: String,
}

#[derive(Clone)]
pub struct NoteEditState {
    pub id: i64,
    pub text: String,
}

#[derive(Clone)]
pub struct HotkeyRecordState {
    pub id: i64,
    pub format: String,
    pub pending_single: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SettingsHotkeyTarget {
    Main,
    Quick,
    PastePlain,
    Latest(usize),
}

#[derive(Clone)]
pub struct SettingsHotkeyRecord {
    pub target: SettingsHotkeyTarget,
    pub pending_single: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TagPickState {
    None,
    All,
    Partial,
}

#[derive(Clone)]
pub struct TagPickerState {
    pub item_id: Option<i64>,
    pub batch: bool,
}

/// 面板内拖拽排序携带的数据。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReorderDrag {
    Tag(i64),
    TypeKey(String),
}

/// 一条剪贴板条目在右键菜单 / 快捷键里可用的动作上下文。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ItemContext {
    pub is_image: bool,
    pub is_file: bool,
    pub is_color: bool,
    pub is_hex: bool,
    pub is_rich_text: bool,
    pub is_favorite: bool,
    pub is_pinned: bool,
    pub is_link: bool,
    pub is_path: bool,
    pub opens_in_editor: bool,
    pub has_hotkey: bool,
    pub has_links: bool,
    pub is_transfer: bool,
    pub transfer_enabled: bool,
}

#[derive(Clone)]
pub struct BackendEditor {
    pub edit_id: Option<String>,
    pub backend_type: String,
    pub test_pending: bool,
    pub test_result: Option<Result<(), String>>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DataDialogKind {
    Backup,
    Restore,
}

#[derive(Clone)]
pub struct DataDialogState {
    pub kind: DataDialogKind,
    pub settings: bool,
    pub data: bool,
    pub available_settings: bool,
    pub available_data: bool,
    pub busy: bool,
    pub ready: bool,
}

enum DataOpResult {
    Backup(Result<(), String>),
    RestorePrepared(Result<clippi_core::core::backup::PreparedRestore, String>),
}

static DATA_RESULT: std::sync::Mutex<Option<DataOpResult>> = std::sync::Mutex::new(None);
static MAINTENANCE_RUNNING: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);
static MAINTENANCE_RETRY_AFTER: std::sync::Mutex<Option<std::time::Instant>> =
    std::sync::Mutex::new(None);
static MAINTENANCE_RESULT: std::sync::Mutex<Option<PeriodicMaintenanceResult>> =
    std::sync::Mutex::new(None);

struct PeriodicMaintenanceResult {
    stats: Option<clippi_core::core::cache_cleanup::CleanupStats>,
    cache_marker: Option<String>,
    retention_marker: Option<String>,
    error: Option<String>,
}
static UPDATE_PHASE: std::sync::Mutex<Option<clippi_core::services::update::UpdatePhase>> =
    std::sync::Mutex::new(None);
static UPDATE_INFO: std::sync::Mutex<Option<clippi_core::services::update::UpdateInfo>> =
    std::sync::Mutex::new(None);
static UPDATE_CHECK_RUNNING: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);
static UPDATE_RESTART_RESULT: std::sync::Mutex<Option<Result<(), String>>> =
    std::sync::Mutex::new(None);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum BlacklistKind {
    Clipboard,
    Hotkey,
}

/// 可以克隆的纯 UI 状态（`Signal::update` 要求 `Clone`）。
#[derive(Clone)]
pub struct Runtime {
    pub rev: u64,
    pub route: Route,
    pub settings_tab: usize,
    pub selected: Vec<i64>,
    pub selected_id: Option<i64>,
    pub search: String,
    pub editor: Option<EditorState>,
    pub preview_id: Option<i64>,
    pub preview_window_id: Option<i64>,
    pub emoji_tab: usize,
    pub emoji_category: usize,
    pub emoji_query: String,
    pub emoji_items: Vec<EmojiCell>,
    pub emoji_recent_len: usize,
    pub emoji_selected: usize,
    pub emoji_keyboard_nav: bool,
    pub confirm: Option<ConfirmState>,
    confirm_token: u64,
    pub load_error: Option<String>,
    pub show_only_favorites: bool,
    pub note_edit: Option<NoteEditState>,
    pub hotkey_record: Option<HotkeyRecordState>,
    pub settings_hotkey_record: Option<SettingsHotkeyRecord>,
    pub tag_picker: Option<TagPickerState>,
    pub tag_panel_open: bool,
    pub tag_edit: Option<TagEditState>,
    pub type_config_open: bool,
    pub editor_find_open: bool,
    pub privacy_dialog_open: bool,
    pub app_list_dialog: Option<BlacklistKind>,
    pub font_picker_open: bool,
    pub backend_editor: Option<BackendEditor>,
    pub data_dialog: Option<DataDialogState>,
    pub update_phase: clippi_core::services::update::UpdatePhase,
    pub update_available: Option<clippi_core::services::update::UpdateInfo>,
    pub preview_zoom: f32,
    pub preview_pan_x: f32,
    pub preview_pan_y: f32,
    pub preview_markdown_source: bool,
    pub alt_pressed: bool,
    pub transfer_selected: Vec<String>,
    pub config_sync_backend: Option<String>,
    pub config_sync_upload_confirm: Option<String>,
    pub config_sync_pending_snapshot: Option<clippi_core::core::config_sync::ConfigSnapshot>,
    pub config_sync_busy: bool,
    pub quick_open: bool,
    pub quick_query: String,
    pub quick_selected: usize,
    pub quick_first_visible: usize,
    pub quick_search_armed: bool,
    pub quick_alt_index: usize,
    pub quick_pending_delete: Option<i64>,
    pub hover_preview_id: Option<i64>,
    pub hover_preview_pending: Option<i64>,
    pub hover_preview_token: u64,
    pub hover_preview_anchor_x: f32,
    pub hover_preview_anchor_y: f32,
    pub hover_preview_hold: bool,
    pub search_pending: Option<String>,
    pub search_debounce_token: u64,
}

impl Default for Runtime {
    fn default() -> Self {
        let mut runtime = Self {
            rev: 0,
            route: Route::Main,
            settings_tab: 0,
            selected: Vec::new(),
            selected_id: None,
            search: String::new(),
            editor: None,
            preview_id: None,
            preview_window_id: None,
            emoji_tab: 0,
            emoji_category: 1,
            emoji_query: String::new(),
            emoji_items: Vec::new(),
            emoji_recent_len: 0,
            emoji_selected: 0,
            emoji_keyboard_nav: false,
            confirm: None,
            confirm_token: 0,
            load_error: None,
            show_only_favorites: false,
            note_edit: None,
            hotkey_record: None,
            settings_hotkey_record: None,
            tag_picker: None,
            tag_panel_open: false,
            tag_edit: None,
            type_config_open: false,
            editor_find_open: false,
            privacy_dialog_open: false,
            app_list_dialog: None,
            font_picker_open: false,
            backend_editor: None,
            data_dialog: None,
            update_phase: clippi_core::services::update::UpdatePhase::Idle,
            update_available: None,
            preview_zoom: 1.0,
            preview_pan_x: 0.0,
            preview_pan_y: 0.0,
            preview_markdown_source: false,
            alt_pressed: false,
            transfer_selected: Vec::new(),
            config_sync_backend: None,
            config_sync_upload_confirm: None,
            config_sync_pending_snapshot: None,
            config_sync_busy: false,
            quick_open: false,
            quick_query: String::new(),
            quick_selected: 0,
            quick_first_visible: 0,
            quick_search_armed: false,
            quick_alt_index: 0,
            quick_pending_delete: None,
            hover_preview_id: None,
            hover_preview_pending: None,
            hover_preview_token: 0,
            hover_preview_anchor_x: 0.0,
            hover_preview_anchor_y: 0.0,
            hover_preview_hold: false,
            search_pending: None,
            search_debounce_token: 0,
        };
        ensure_app();
        runtime.load_error = LOAD_ERROR.with(|error| error.borrow().clone());
        runtime.refresh_emoji();
        runtime
    }
}

fn ensure_app() {
    APP.with(|cell| {
        if cell.borrow().is_some() {
            return;
        }
        let settings = AppSettings::load();
        set_i18n_language(&theme::effective_language(&settings));
        FALLBACK.with(|fallback| *fallback.borrow_mut() = settings.clone());
        match AppState::try_new(settings) {
            Ok(app) => *cell.borrow_mut() = Some(app),
            Err(error) => {
                log::error!("startup: cannot open database: {error}");
                LOAD_ERROR.with(|slot| *slot.borrow_mut() = Some(error));
            }
        }
    });
}

pub fn with_app<R>(f: impl FnOnce(&AppState) -> R) -> Option<R> {
    ensure_app();
    APP.with(|cell| cell.borrow().as_ref().map(f))
}

pub fn app_update<R>(f: impl FnOnce(&mut AppState) -> R) -> Option<R> {
    ensure_app();
    APP.with(|cell| cell.borrow_mut().as_mut().map(f))
}

pub fn with_settings<R>(f: impl FnOnce(&AppSettings) -> R) -> R {
    ensure_app();
    let app = APP.with(|cell| cell.borrow().as_ref().map(|app| app.settings.clone()));
    if let Some(settings) = app {
        f(&settings)
    } else {
        FALLBACK.with(|fallback| f(&fallback.borrow()))
    }
}

pub fn current_palette() -> Palette {
    with_settings(|settings| theme::palette(settings, theme::effective_theme(settings)))
}

pub fn current_dark() -> bool {
    with_settings(theme::effective_theme)
}

pub fn current_font_scale() -> f32 {
    with_settings(theme::font_scale)
}

pub fn runtime() -> Signal<Runtime> {
    global::<Runtime>()
}

pub fn read<R>(f: impl FnOnce(&Runtime) -> R) -> R {
    runtime().with(f)
}

pub fn update<R>(f: impl FnOnce(&mut Runtime) -> R) -> R {
    let mut result = None;
    runtime().update(|rt| {
        rt.rev = rt.rev.wrapping_add(1);
        result = Some(f(rt));
    });
    result.expect("runtime update closure runs")
}

/// AppState 已变化，通知界面重新读取。
pub fn notify() {
    runtime().update(|rt| rt.rev = rt.rev.wrapping_add(1));
}

pub const EMOJI_COLUMNS: usize = 8;

const EMOJI_CATEGORIES: [I18nKey; 9] = [
    I18nKey::EmojiCategorySmileys,
    I18nKey::EmojiCategoryPeople,
    I18nKey::EmojiCategoryNature,
    I18nKey::EmojiCategoryFood,
    I18nKey::EmojiCategoryTravel,
    I18nKey::EmojiCategoryActivities,
    I18nKey::EmojiCategoryObjects,
    I18nKey::EmojiSymbols,
    I18nKey::EmojiCategoryFlags,
];

/// 当前标签栏的分类键：索引 0 为「最近使用」，其后为各类型数据集分类。
pub fn emoji_category_labels(tab: usize) -> Vec<I18nKey> {
    let mut keys = vec![I18nKey::EmojiRecent];
    match tab {
        1 => keys.extend(
            clippi_core::core::kaomoji::CATEGORIES
                .iter()
                .map(|(key, _)| *key),
        ),
        2 => keys.extend(
            clippi_core::core::symbols::CATEGORIES
                .iter()
                .map(|(key, _)| *key),
        ),
        _ => keys.extend(EMOJI_CATEGORIES),
    }
    keys
}

fn build_emoji_items(
    tab: usize,
    category: usize,
    query: &str,
    recent: &[String],
) -> (Vec<EmojiCell>, usize) {
    let query = query.trim().to_lowercase();
    let data: &[EmojiEntry] = match tab {
        1 => extra_entries(true),
        2 => extra_entries(false),
        _ => emojis(),
    };
    let searching = !query.is_empty();
    let mut items: Vec<EmojiCell> = Vec::new();
    let mut recent_len = 0;
    if !searching && (category == 0 || (tab == 0 && category == 1)) {
        for text in recent {
            if let Some(entry) = data.iter().find(|entry| entry.text == *text)
                && !items.iter().any(|cell| cell.text == entry.text)
            {
                items.push(EmojiCell {
                    text: entry.text.clone(),
                    label: entry.label().to_owned(),
                });
            }
        }
        if category == 1 {
            items.truncate(EMOJI_COLUMNS);
        }
        recent_len = items.len();
    }
    if searching || category != 0 {
        let category_index = category.saturating_sub(1);
        for entry in data {
            if searching {
                if !entry.matches(&query) {
                    continue;
                }
            } else if tab == 2 {
                if !clippi_core::core::symbols::in_category(entry, category_index) {
                    continue;
                }
            } else if tab == 1 {
                if !clippi_core::core::kaomoji::in_category(entry, category_index) {
                    continue;
                }
            } else if entry.variant
                || entry.group != clippi_core::core::emoji::PICKER_GROUPS[category_index]
            {
                continue;
            }
            if items.iter().any(|cell| cell.text == entry.text) {
                continue;
            }
            items.push(EmojiCell {
                text: entry.text.clone(),
                label: entry.label().to_owned(),
            });
        }
        if tab == 2 && category == 1 && !searching {
            items.sort_by_key(|cell| {
                clippi_core::core::symbols::COMMON
                    .find(cell.text.as_str())
                    .unwrap_or(usize::MAX)
            });
        }
    }
    (items, recent_len)
}

/// 上下切换选中项：最近使用行可能不满一行，按实际列数落位。
pub fn emoji_vertical_target(
    selected: usize,
    down: bool,
    tab: usize,
    category: usize,
    query: &str,
    recent_len: usize,
    len: usize,
) -> usize {
    let recent = if tab == 0 && category == 1 && query.trim().is_empty() {
        recent_len
    } else {
        0
    };
    clippi_core::core::emoji::vertical_selection(selected, down, EMOJI_COLUMNS, recent, len)
}

fn toggle_transfer_hash(selected: &mut Vec<String>, hash: &str) {
    if let Some(position) = selected.iter().position(|item| item == hash) {
        selected.remove(position);
    } else {
        selected.push(hash.to_owned());
    }
}

impl Runtime {
    pub fn item_ids(&self) -> Vec<i64> {
        with_app(|app| app.items.iter().map(|item| item.id).collect()).unwrap_or_default()
    }

    fn sync_selection(&mut self) {
        let ids = self.item_ids();
        self.selected.retain(|id| ids.contains(id));
        if let Some(selected) = self.selected_id
            && !ids.contains(&selected)
        {
            self.selected_id = None;
        }
        app_update(|app| app.range_select(&self.selected));
    }

    pub fn selection_position(&self, id: i64) -> Option<usize> {
        self.selected
            .iter()
            .position(|value| *value == id)
            .map(|i| i + 1)
    }

    pub fn is_selected(&self, id: i64) -> bool {
        self.selected.contains(&id)
    }

    fn refresh_emoji(&mut self) {
        let max_category = emoji_category_labels(self.emoji_tab)
            .len()
            .saturating_sub(1);
        if self.emoji_category > max_category {
            self.emoji_category = max_category;
        }
        let recent: Vec<String> = match self.emoji_tab {
            1 => with_settings(|s| s.recent_kaomojis.clone()),
            2 => with_settings(|s| s.recent_symbols.clone()),
            _ => with_settings(|s| s.recent_emojis.clone()),
        };
        let (items, recent_len) = build_emoji_items(
            self.emoji_tab,
            self.emoji_category,
            &self.emoji_query,
            &recent,
        );
        self.emoji_items = items;
        self.emoji_recent_len = recent_len;
        self.emoji_selected = 0;
    }
}

pub fn item_at(index: usize) -> Option<ClipboardItem> {
    with_app(|app| app.items.get(index).cloned()).flatten()
}

pub fn item_count() -> usize {
    with_app(|app| app.items.len()).unwrap_or(0)
}

/// 接近列表底部时翻倍已加载页宽并重读（核心增量分页）。
pub fn load_more_items() {
    let grown = app_update(|app| app.grow_loaded_page()).unwrap_or(false);
    if grown {
        update(|rt| rt.sync_selection());
    }
}

pub fn total_count() -> u32 {
    with_app(|app| app.total_item_count).unwrap_or(0)
}

pub fn item_by_id(id: i64) -> Option<ClipboardItem> {
    with_app(|app| {
        app.items
            .iter()
            .find(|item| item.id == id)
            .cloned()
            .or_else(|| app.load_full_item(id))
    })
    .flatten()
}

pub fn toast_message() -> Option<(String, bool)> {
    with_app(|app| {
        app.toast_message
            .as_ref()
            .map(|message| (message.clone(), app.toast_is_warning))
    })
    .flatten()
}

pub fn load_error() -> Option<String> {
    with_app(|app| app.load_error.clone()).flatten()
}

pub fn source_app_names() -> Vec<String> {
    with_app(|app| app.source_app_names.clone()).unwrap_or_default()
}

pub fn active_source_app() -> Option<String> {
    None
}

pub fn hotkeys_only() -> bool {
    with_app(|app| app.filters.is_hotkeys_active()).unwrap_or(false)
}

pub fn has_hotkey_items() -> bool {
    with_app(|app| app.has_hotkey_items).unwrap_or(false)
}

pub fn toggle_hotkeys_filter() {
    app_update(|app| app.toggle_hotkeys_filter());
    update(|rt| {
        rt.preview_id = None;
        rt.sync_selection();
    });
}

pub fn visible_type_keys() -> Vec<&'static str> {
    with_settings(|settings| {
        let configured = &settings.type_filter_config;
        let mut keys: Vec<&'static str> = Vec::new();
        if !configured.is_empty() {
            for entry in configured {
                if entry.visible
                    && let Some(key) = BUILTIN_KEYS.iter().find(|key| **key == entry.key)
                {
                    keys.push(*key);
                }
            }
            for key in BUILTIN_KEYS {
                if !configured.iter().any(|entry| entry.key == *key) {
                    keys.push(key);
                }
            }
        } else {
            keys.extend_from_slice(&BUILTIN_KEYS);
        }
        keys
    })
}

const BUILTIN_KEYS: [&str; 8] = [
    "plain_text",
    "rich_text",
    "image",
    "file",
    "link",
    "path",
    "color",
    "contact",
];

pub fn set_route(route: Route) {
    let close_preview_window = read(|rt| rt.preview_window_id.is_some());
    update(|rt| {
        rt.route = route;
        rt.preview_id = None;
        rt.preview_window_id = None;
        rt.hover_preview_id = None;
        rt.hover_preview_pending = None;
        rt.hover_preview_token = rt.hover_preview_token.wrapping_add(1);
        rt.hover_preview_hold = false;
        rt.confirm = None;
        rt.tag_picker = None;
        rt.note_edit = None;
        rt.hotkey_record = None;
        rt.tag_panel_open = false;
        rt.tag_edit = None;
        rt.type_config_open = false;
        rt.privacy_dialog_open = false;
        rt.app_list_dialog = None;
        rt.font_picker_open = false;
        rt.backend_editor = None;
        rt.data_dialog = None;
        rt.emoji_selected = 0;
        rt.emoji_keyboard_nav = false;
        rt.transfer_selected.clear();
        rt.config_sync_upload_confirm = None;
        rt.config_sync_pending_snapshot = None;
        if route == Route::Emoji {
            rt.refresh_emoji();
        }
    });
    if close_preview_window {
        crate::runtime::close_preview_window();
    }
    sync_route(route);
}

pub fn open_settings(tab: usize) {
    let close_preview_window = read(|rt| rt.preview_window_id.is_some());
    update(|rt| {
        rt.route = Route::Settings;
        rt.settings_tab = tab;
        rt.preview_id = None;
        rt.preview_window_id = None;
        rt.hover_preview_id = None;
        rt.hover_preview_pending = None;
        rt.hover_preview_token = rt.hover_preview_token.wrapping_add(1);
        rt.hover_preview_hold = false;
        rt.tag_picker = None;
        rt.note_edit = None;
        rt.hotkey_record = None;
        rt.tag_panel_open = false;
        rt.tag_edit = None;
        rt.type_config_open = false;
        rt.privacy_dialog_open = false;
        rt.app_list_dialog = None;
        rt.font_picker_open = false;
        rt.backend_editor = None;
        rt.data_dialog = None;
        rt.config_sync_upload_confirm = None;
        rt.config_sync_pending_snapshot = None;
    });
    if close_preview_window {
        crate::runtime::close_preview_window();
    }
    sync_route(Route::Settings);
}

pub const SEARCH_DEBOUNCE_MS: u64 = 150;

/// 输入框即时更新，过滤延迟 150ms；空查询立即生效。
pub fn set_search_debounced(keyword: String) -> Option<(u64, u64)> {
    if keyword.trim().is_empty() {
        apply_search_keyword(keyword);
        return None;
    }
    let token = update(|rt| {
        rt.search = keyword.clone();
        rt.search_pending = Some(keyword);
        rt.search_debounce_token = rt.search_debounce_token.wrapping_add(1);
        rt.preview_id = None;
        rt.search_debounce_token
    });
    Some((token, SEARCH_DEBOUNCE_MS))
}

pub fn commit_search(token: u64) {
    let keyword = update(|rt| {
        if rt.search_debounce_token != token {
            return None;
        }
        rt.search_pending.take()
    });
    if let Some(keyword) = keyword {
        app_update(|app| app.set_keyword(&keyword));
        update(|rt| rt.sync_selection());
    }
}

/// 粘贴前落定尚未触发的延迟查询，避免回车读到旧列表。
pub fn flush_search() {
    let keyword = update(|rt| {
        rt.search_debounce_token = rt.search_debounce_token.wrapping_add(1);
        rt.search_pending.take()
    });
    if let Some(keyword) = keyword {
        app_update(|app| app.set_keyword(&keyword));
        update(|rt| rt.sync_selection());
    }
}

fn apply_search_keyword(keyword: String) {
    app_update(|app| app.set_keyword(&keyword));
    update(|rt| {
        rt.search = keyword;
        rt.search_pending = None;
        rt.search_debounce_token = rt.search_debounce_token.wrapping_add(1);
        rt.preview_id = None;
        rt.sync_selection();
    });
}

pub fn set_search(keyword: String) {
    apply_search_keyword(keyword);
}

pub fn toggle_type_filter(key: &'static str) {
    app_update(|app| app.toggle_type_filter(key));
    update(|rt| {
        rt.preview_id = None;
        rt.sync_selection();
    });
}

pub fn toggle_favorites_filter() {
    app_update(|app| app.toggle_favorites_filter());
    update(|rt| {
        rt.show_only_favorites = with_app(|app| app.filters.is_favorites_active()).unwrap_or(false);
        rt.preview_id = None;
        rt.sync_selection();
    });
}

pub fn favorites_only() -> bool {
    with_app(|app| app.filters.is_favorites_active()).unwrap_or(false)
}

pub fn set_source_filter(name: Option<String>) {
    app_update(|app| app.set_source_app_filter(name.as_deref()));
    update(|rt| rt.sync_selection());
}

pub fn clear_filters() {
    app_update(|app| {
        app.clear_all_filters();
        app.set_keyword("");
    });
    update(|rt| {
        rt.search.clear();
        rt.show_only_favorites = false;
        rt.preview_id = None;
        rt.sync_selection();
    });
}

pub fn has_active_filters() -> bool {
    with_app(|app| app.filters.has_active_filters()).unwrap_or(false)
}

pub fn type_filter_active(key: &str) -> bool {
    with_app(|app| app.filters.is_type_active(key)).unwrap_or(false)
}

pub fn select_item(id: i64, ctrl: bool, shift: bool) {
    update(|rt| {
        let ids = rt.item_ids();
        if !ids.contains(&id) {
            return;
        }
        if ctrl {
            if let Some(pos) = rt.selected.iter().position(|value| *value == id) {
                rt.selected.remove(pos);
            } else {
                rt.selected.push(id);
                rt.selected_id = Some(id);
            }
        } else if shift {
            let anchor = rt
                .selected_id
                .or_else(|| rt.selected.first().copied())
                .unwrap_or(id);
            let (Some(a), Some(b)) = (
                ids.iter().position(|value| *value == anchor),
                ids.iter().position(|value| *value == id),
            ) else {
                rt.selected = vec![id];
                rt.selected_id = Some(id);
                rt.sync_selection();
                return;
            };
            let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
            rt.selected = ids[lo..=hi].to_vec();
            rt.selected_id = Some(id);
        } else {
            rt.selected = vec![id];
            rt.selected_id = Some(id);
        }
        rt.preview_id = None;
        rt.sync_selection();
    });
}

pub fn select_none() {
    update(|rt| {
        rt.selected.clear();
        rt.selected_id = None;
        rt.preview_id = None;
        rt.sync_selection();
    });
}

pub fn select_all() {
    update(|rt| {
        rt.selected = rt.item_ids();
        rt.selected_id = rt.selected.first().copied();
        rt.sync_selection();
    });
}

pub fn force_confirm_ready() {
    update(|rt| {
        if let Some(confirm) = rt.confirm.as_mut() {
            confirm.ready = true;
            confirm.hold_until = None;
        }
    });
}

pub fn focus_next(delta: i64) {
    update(|rt| {
        let ids = rt.item_ids();
        if ids.is_empty() {
            return;
        }
        let current = rt
            .selected_id
            .and_then(|id| ids.iter().position(|value| *value == id))
            .map(|index| index as i64)
            .unwrap_or(if delta > 0 { -1 } else { ids.len() as i64 });
        let next = (current + delta).clamp(0, ids.len() as i64 - 1) as usize;
        let id = ids[next];
        rt.selected = vec![id];
        rt.selected_id = Some(id);
        rt.preview_id = None;
        rt.sync_selection();
    });
}

pub fn copy_item(id: i64) {
    let plain = with_settings(|settings| settings.copy_as_plain_text);
    app_update(|app| app.copy_item(id, plain));
}

pub fn paste_item(id: i64, plain: bool) {
    app_update(|app| app.paste_item(id, plain));
}

pub fn copy_item_selected() {
    let id = read(|rt| rt.selected_id);
    if let Some(id) = id {
        copy_item(id);
    }
}

pub fn paste_item_default(id: i64) {
    let plain = with_settings(|settings| settings.copy_as_plain_text);
    paste_item(id, plain);
}

pub fn paste_item_plain(id: i64) {
    app_update(|app| app.paste_item_plain(id));
}

pub fn paste_selected_default() {
    flush_search();
    let id = read(|rt| rt.selected_id);
    if let Some(id) = id {
        paste_item_default(id);
    }
}

pub fn paste_selected_plain() {
    let id = read(|rt| rt.selected_id);
    if let Some(id) = id {
        paste_item_plain(id);
    }
}

pub fn paste_selected_bitmap_or_default() {
    let selected = read(|rt| rt.selected.clone());
    if selected.len() == 1 {
        let image =
            item_by_id(selected[0]).is_some_and(|item| item.content_type == ContentType::Image);
        if image {
            paste_variant(selected[0], "bitmap");
            return;
        }
    }
    paste_selected_default();
}

pub fn clean_paste_selected_last() {
    let id = match read(|rt| rt.selected_id) {
        Some(id) => id,
        None => return,
    };
    let transform_id = with_settings(|settings| settings.last_clean_paste_transform()).id();
    paste_clean(id, transform_id);
}

pub fn open_selected_smart() {
    let id = match read(|rt| rt.selected_id) {
        Some(id) => id,
        None => return,
    };
    let Some(item) = item_by_id(id) else {
        return;
    };
    if item.content_type == ContentType::Image {
        with_app(|app| app.open_original_image(id));
    } else if item.meta_type == "link"
        || item.meta_type == "path"
        || item.content_type == ContentType::File
    {
        with_app(|app| app.open_item_location(id));
    } else if item.meta_type != "secret" {
        app_update(|app| app.open_item_in_editor(id));
    }
}

pub fn open_item_in_editor(id: i64) {
    app_update(|app| app.open_item_in_editor(id));
}

pub fn upload_to_transfer(id: i64) {
    app_update(|app| app.upload_to_transfer_station(id));
    update(|rt| rt.sync_selection());
}

pub fn item_context(item: &ClipboardItem) -> ItemContext {
    let transfer_enabled = with_app(|app| app.transfer_available()).unwrap_or(false);
    item_context_with(item, transfer_enabled)
}

pub fn item_context_with(item: &ClipboardItem, transfer_enabled: bool) -> ItemContext {
    let is_color = item.meta_type == "color";
    let is_file = item.content_type == ContentType::File;
    let is_image = item.content_type == ContentType::Image;
    let file_data = FileData::from_json(&item.file_data);
    let is_transfer = is_file && (file_data.is_transfer() || !file_data.remote_hash.is_empty());
    ItemContext {
        is_image,
        is_file,
        is_color,
        is_hex: is_color && clippi_core::core::color::is_hex_format(&item.full_text),
        is_rich_text: matches!(
            item.display_kind(),
            DisplayKind::Html | DisplayKind::Markdown | DisplayKind::Rtf
        ),
        is_favorite: item.is_favorite,
        is_pinned: item.pinned,
        is_link: item.meta_type == "link",
        is_path: item.meta_type == "path"
            && clippi_core::core::types::path_is_native(&item.full_text)
            && clippi_core::core::types::path_exists(&item.full_text),
        opens_in_editor: matches!(
            item.content_type,
            ContentType::PlainText | ContentType::RichText
        ) && !matches!(item.meta_type.as_str(), "link" | "path" | "secret"),
        has_hotkey: !item.custom_hotkey.is_empty(),
        has_links: item.meta_type != "link"
            && matches!(
                item.content_type,
                ContentType::PlainText | ContentType::RichText
            )
            && clippi_core::core::types::RichData::from_json(&item.rich_data).has_links
                == Some(true),
        is_transfer,
        transfer_enabled,
    }
}

pub fn context_for_id(id: i64) -> Option<(ClipboardItem, ItemContext)> {
    let item = item_by_id(id)?;
    let context = item_context(&item);
    Some((item, context))
}

pub fn toggle_favorite(id: i64) {
    app_update(|app| app.toggle_favorite(id));
    notify();
}

pub fn toggle_favorite_selected() {
    let selected = read(|rt| rt.selected.clone());
    if selected.len() > 1 {
        app_update(|app| app.batch_toggle_favorite());
        update(|rt| rt.sync_selection());
    } else if let Some(id) = read(|rt| rt.selected_id) {
        toggle_favorite(id);
    }
}

pub fn edit_selected() {
    if let Some(id) = read(|rt| rt.selected_id) {
        open_edit(id);
    }
}

pub fn open_selected_preview() {
    if let Some(id) = read(|rt| rt.selected_id) {
        open_preview(id);
    }
}

pub fn toggle_pin(id: i64) {
    app_update(|app| app.toggle_pinned(id));
    update(|rt| rt.sync_selection());
}

pub fn open_item_location(id: i64) {
    app_update(|app| app.open_item_location(id));
}

pub fn open_original_image(id: i64) {
    with_app(|app| app.open_original_image(id));
}

pub fn extract_links(id: i64) {
    app_update(|app| app.extract_item_links(id));
    update(|rt| rt.sync_selection());
}

pub fn qr_detect(id: i64) {
    app_update(|app| app.qr_detect(id));
    notify();
}

pub fn paste_variant(id: i64, variant: &str) {
    app_update(|app| match variant {
        "plain" => app.paste_item(id, true),
        "image_path" => app.paste_image_path(id),
        "file_path" => app.paste_file_path(id),
        "bitmap" => app.paste_image_as_bitmap(id),
        "ocr" => app.paste_ocr(id),
        "rgb" => app.paste_as_rgb(id),
        "hex" => app.paste_as_hex(id),
        _ => app.paste_item(id, false),
    });
}

/// 解析 `custom_hotkey_format` 中保存的粘贴格式（兼容裸名与 JSON 字符串）。
pub fn parse_hotkey_format(format: &str) -> HotkeyPasteFormat {
    if format.is_empty() {
        return HotkeyPasteFormat::Default;
    }
    serde_json::from_str(format)
        .ok()
        .or(match format {
            "PlainText" => Some(HotkeyPasteFormat::PlainText),
            "ImageBitmap" => Some(HotkeyPasteFormat::ImageBitmap),
            "ImagePath" => Some(HotkeyPasteFormat::ImagePath),
            "OcrText" => Some(HotkeyPasteFormat::OcrText),
            "FilePath" => Some(HotkeyPasteFormat::FilePath),
            "Rgb" => Some(HotkeyPasteFormat::Rgb),
            "Hex" => Some(HotkeyPasteFormat::Hex),
            "Default" => Some(HotkeyPasteFormat::Default),
            _ => None,
        })
        .unwrap_or_default()
}

pub fn hotkey_formats_for_item(item: &ClipboardItem) -> Vec<HotkeyPasteFormat> {
    let mut formats = vec![HotkeyPasteFormat::Default];
    match item.content_type {
        ContentType::Image => {
            formats.push(HotkeyPasteFormat::ImageBitmap);
            formats.push(HotkeyPasteFormat::ImagePath);
            if !item.image_path.is_empty() {
                formats.push(HotkeyPasteFormat::OcrText);
            }
        }
        ContentType::File => formats.push(HotkeyPasteFormat::FilePath),
        ContentType::PlainText | ContentType::RichText => {
            if item.meta_type == "color" {
                formats.push(HotkeyPasteFormat::Rgb);
                formats.push(HotkeyPasteFormat::Hex);
            } else if matches!(
                item.display_kind(),
                DisplayKind::Html | DisplayKind::Markdown | DisplayKind::Rtf
            ) {
                formats.push(HotkeyPasteFormat::PlainText);
            }
        }
    }
    formats
}

pub fn paste_item_with_format(id: i64, format: HotkeyPasteFormat) {
    app_update(|app| match format {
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
    });
}

pub fn batch_paste(plain: bool) {
    let ids = read(|rt| rt.selected.clone());
    app_update(|app| app.batch_paste(&ids, plain));
}

pub fn batch_toggle_favorite() {
    app_update(|app| app.batch_toggle_favorite());
}

pub fn batch_toggle_pin() {
    app_update(|app| app.batch_toggle_pinned());
    update(|rt| rt.sync_selection());
}

pub fn merge_selected() {
    app_update(|app| app.merge_selected_items());
    update(|rt| rt.sync_selection());
}

pub fn tags() -> Vec<clippi_core::core::types::TagInfo> {
    with_app(|app| app.tags.clone()).unwrap_or_default()
}

pub fn tag_filter_active(id: i64) -> bool {
    with_app(|app| app.filters.tag_ids.contains(&id)).unwrap_or(false)
}

pub fn toggle_tag_filter(id: i64) {
    app_update(|app| app.toggle_tag_filter(id));
    update(|rt| {
        rt.preview_id = None;
        rt.sync_selection();
    });
}

pub fn toggle_tag_match_mode() {
    app_update(|app| app.toggle_tag_match_mode());
    update(|rt| rt.sync_selection());
}

pub fn tag_match_all() -> bool {
    with_app(|app| app.filters.is_tag_match_all()).unwrap_or(false)
}

pub fn paste_clean(id: i64, transform_id: &'static str) {
    use clippi_core::core::text_transform::TextTransform;
    if let Some(transform) = TextTransform::from_id(transform_id) {
        app_update(|app| app.paste_item_transformed(id, transform));
    }
}

// ── 确认与时停 ────────────────────────────────────────────────────────────

const HOLD_SECONDS: u64 = 5;

pub fn request_delete(id: i64) {
    if with_settings(|settings| settings.confirm_delete) {
        update(|rt| {
            rt.confirm = Some(ConfirmState {
                kind: ConfirmKind::DeleteItem(id),
                step: 1,
                ready: true,
                token: 0,
                hold_until: None,
            });
        });
    } else {
        app_update(|app| app.delete_item(id));
        update(|rt| rt.sync_selection());
    }
}

pub fn request_delete_selected() {
    let ids = read(|rt| rt.selected.clone());
    if ids.is_empty() {
        return;
    }
    if ids.len() == 1 && with_settings(|settings| settings.confirm_delete) {
        request_delete(ids[0]);
        return;
    }
    app_update(|app| {
        app.range_select(&ids);
        app.batch_delete();
    });
    update(|rt| rt.sync_selection());
}

pub fn request_clear_data() {
    app_update(|app| app.reset_clear_data_selection());
    update(|rt| {
        rt.confirm_token += 1;
        let token = rt.confirm_token;
        rt.confirm = Some(ConfirmState {
            kind: ConfirmKind::ClearData,
            step: 1,
            ready: false,
            token,
            hold_until: Some(std::time::Instant::now() + Duration::from_secs(HOLD_SECONDS)),
        });
    });
}

pub fn toggle_clear_option(which: u8) {
    app_update(|app| {
        let (fav, tagged, noted) = (
            app.clear_data_include_favorites,
            app.clear_data_include_tagged,
            app.clear_data_include_noted,
        );
        match which {
            0 => app.set_clear_data_selection(!fav, tagged, noted),
            1 => app.set_clear_data_selection(fav, !tagged, noted),
            _ => app.set_clear_data_selection(fav, tagged, !noted),
        }
    });
    notify();
}

pub fn confirm_proceed() {
    let (kind, step, ready) = match read(|rt| {
        rt.confirm
            .as_ref()
            .map(|confirm| (confirm.kind.clone(), confirm.step, confirm.ready))
    }) {
        Some(value) => value,
        None => return,
    };
    if !ready {
        return;
    }
    match kind {
        ConfirmKind::DeleteItem(id) => {
            app_update(|app| app.delete_item(id));
            update(|rt| {
                rt.confirm = None;
                rt.confirm_token += 1;
                rt.sync_selection();
            });
        }
        ConfirmKind::ClearData => {
            if step == 1 {
                update(|rt| {
                    rt.confirm_token += 1;
                    let token = rt.confirm_token;
                    if let Some(confirm) = rt.confirm.as_mut() {
                        confirm.step = 2;
                        confirm.ready = false;
                        confirm.token = token;
                        confirm.hold_until =
                            Some(std::time::Instant::now() + Duration::from_secs(HOLD_SECONDS));
                    }
                });
            } else {
                app_update(|app| app.clear_items());
                update(|rt| {
                    rt.confirm = None;
                    rt.confirm_token += 1;
                    rt.sync_selection();
                });
            }
        }
        ConfirmKind::DeleteTag(tag_id) => {
            if step == 1 {
                update(|rt| {
                    rt.confirm_token += 1;
                    let token = rt.confirm_token;
                    if let Some(confirm) = rt.confirm.as_mut() {
                        confirm.step = 2;
                        confirm.ready = false;
                        confirm.token = token;
                        confirm.hold_until =
                            Some(std::time::Instant::now() + Duration::from_secs(HOLD_SECONDS));
                    }
                });
            } else {
                let deleted = app_update(|app| app.delete_tag(tag_id)).unwrap_or(false);
                if deleted {
                    update(|rt| {
                        rt.confirm = None;
                        rt.confirm_token += 1;
                        rt.sync_selection();
                    });
                } else {
                    app_update(|app| {
                        app.show_warning_toast(
                            clippi_core::core::i18n_keys::I18nKey::TagDeleteFailedMsg.text(),
                        );
                    });
                    update(|rt| {
                        rt.confirm_token += 1;
                        let token = rt.confirm_token;
                        if let Some(confirm) = rt.confirm.as_mut() {
                            confirm.ready = false;
                            confirm.token = token;
                            confirm.hold_until =
                                Some(std::time::Instant::now() + Duration::from_secs(HOLD_SECONDS));
                        }
                    });
                }
            }
        }
        ConfirmKind::RestoreBackup => {
            if step == 1 {
                advance_hold_confirm();
            } else {
                finish_restore_backup();
            }
        }
        ConfirmKind::MigrateDb => {
            if step == 1 {
                advance_hold_confirm();
            } else {
                finish_migrate_db();
            }
        }
        ConfirmKind::DeleteTransfer(index) => {
            let hash = with_app(|app| {
                app.transfer_entries
                    .get(index as usize)
                    .map(|entry| entry.entry.hash.clone())
            })
            .flatten();
            if let Some(hash) = hash {
                app_update(|app| app.delete_transfer_entry(&hash));
            }
            update(|rt| {
                rt.confirm = None;
                rt.confirm_token += 1;
            });
        }
        ConfirmKind::DeleteTransferBatch(hashes) => {
            app_update(|app| app.delete_transfer_entries(&hashes));
            update(|rt| {
                rt.confirm = None;
                rt.confirm_token += 1;
                rt.transfer_selected.clear();
            });
        }
    }
}

pub fn confirm_cancel() {
    let kind = read(|rt| rt.confirm.as_ref().map(|confirm| confirm.kind.clone()));
    match kind {
        Some(ConfirmKind::RestoreBackup) => {
            PENDING_RESTORE_SELECTION.with(|slot| *slot.borrow_mut() = None);
        }
        Some(ConfirmKind::MigrateDb) => {
            PENDING_DB_PATH.with(|slot| *slot.borrow_mut() = None);
        }
        _ => {}
    }
    update(|rt| {
        rt.confirm = None;
        rt.confirm_token += 1;
    });
}

// ── 预览 ──────────────────────────────────────────────────────────────────

pub fn open_preview(id: i64) {
    update(|rt| {
        rt.preview_id = Some(id);
        rt.preview_zoom = 1.0;
        rt.preview_pan_x = 0.0;
        rt.preview_pan_y = 0.0;
        rt.preview_markdown_source = false;
        rt.hover_preview_id = None;
        rt.hover_preview_pending = None;
        rt.hover_preview_token = rt.hover_preview_token.wrapping_add(1);
    });
}

/// 悬停卡片延迟计时开始；返回 (token, delay_ms)，由视图用 set_timeout 到期提交。
/// 拖出阈值：左键按下移动超过 10 逻辑像素才开始拖出。
pub fn drag_threshold_exceeded(start_x: f32, start_y: f32, x: f32, y: f32) -> bool {
    let dx = x - start_x;
    let dy = y - start_y;
    dx * dx + dy * dy >= 100.0
}

pub fn drag_candidate_begin(id: i64, x: f32, y: f32) {
    DRAG_CANDIDATE.with(|slot| *slot.borrow_mut() = Some((id, x, y)));
    DRAG_DRAGGING.with(|flag| flag.set(false));
}

pub fn drag_candidate_move(id: i64, x: f32, y: f32) {
    if DRAG_DRAGGING.with(|flag| flag.get()) {
        return;
    }
    let candidate = DRAG_CANDIDATE.with(|slot| *slot.borrow());
    let Some((candidate_id, start_x, start_y)) = candidate else {
        return;
    };
    if candidate_id != id || !drag_threshold_exceeded(start_x, start_y, x, y) {
        return;
    }
    let Some(item) = item_by_id(id) else {
        return;
    };
    if !clippi_core::platform::drag_out::item_can_drag_out(&item) {
        return;
    }
    DRAG_CANDIDATE.with(|slot| *slot.borrow_mut() = None);
    DRAG_DRAGGING.with(|flag| flag.set(true));
    app_update(|app| {
        app.write_item_for_drag_out(id);
    });
    crate::runtime::request_drag_out();
}

pub fn drag_candidate_end() {
    DRAG_CANDIDATE.with(|slot| *slot.borrow_mut() = None);
    DRAG_DRAGGING.with(|flag| flag.set(false));
}

pub fn hover_preview_enter(item_id: i64, x: f32, y: f32) -> Option<(u64, u64)> {
    if !with_settings(|settings| settings.preview_hover_enabled) {
        return None;
    }
    let delay = with_settings(|settings| settings.preview_hover_delay_normalized()) as u64;
    let blocked = read(|rt| {
        rt.route != Route::Main
            || rt.preview_id.is_some()
            || rt.preview_window_id.is_some()
            || rt.confirm.is_some()
            || rt.tag_picker.is_some()
            || rt.note_edit.is_some()
            || rt.hotkey_record.is_some()
            || rt.tag_panel_open
            || rt.type_config_open
    });
    if blocked {
        return None;
    }
    let token = update(|rt| {
        rt.hover_preview_token = rt.hover_preview_token.wrapping_add(1);
        rt.hover_preview_pending = Some(item_id);
        rt.hover_preview_anchor_x = x;
        rt.hover_preview_anchor_y = y;
        rt.hover_preview_hold = false;
        if rt.hover_preview_id != Some(item_id) {
            rt.hover_preview_id = None;
        }
        rt.hover_preview_token
    });
    Some((token, delay))
}

pub fn hover_preview_commit(token: u64) {
    update(|rt| {
        let modal = rt.preview_id.is_some()
            || rt.preview_window_id.is_some()
            || rt.confirm.is_some()
            || rt.tag_picker.is_some()
            || rt.note_edit.is_some()
            || rt.hotkey_record.is_some()
            || rt.tag_panel_open
            || rt.type_config_open
            || rt.route != Route::Main;
        if rt.hover_preview_token == token
            && !modal
            && let Some(id) = rt.hover_preview_pending
        {
            rt.hover_preview_id = Some(id);
        }
    });
}

/// 指针离开卡片：取消待显示计时；若该卡片预览已显示，返回 (token, item_id) 供宽限隐藏。
pub fn hover_preview_leave(item_id: i64) -> Option<(u64, i64)> {
    update(|rt| {
        rt.hover_preview_token = rt.hover_preview_token.wrapping_add(1);
        if rt.hover_preview_pending == Some(item_id) {
            rt.hover_preview_pending = None;
        }
        rt.hover_preview_hold = false;
        (rt.hover_preview_id == Some(item_id)).then_some((rt.hover_preview_token, item_id))
    })
}

pub fn hover_preview_maybe_hide(token: u64, item_id: i64) {
    update(|rt| {
        if rt.hover_preview_token == token
            && !rt.hover_preview_hold
            && rt.hover_preview_id == Some(item_id)
        {
            rt.hover_preview_id = None;
        }
    });
}

pub fn hover_preview_hold(hold: bool) {
    update(|rt| {
        rt.hover_preview_hold = hold;
        if hold {
            rt.hover_preview_token = rt.hover_preview_token.wrapping_add(1);
        } else {
            rt.hover_preview_id = None;
        }
    });
}

pub fn hover_preview_clear() {
    update(|rt| {
        rt.hover_preview_token = rt.hover_preview_token.wrapping_add(1);
        rt.hover_preview_pending = None;
        rt.hover_preview_id = None;
        rt.hover_preview_hold = false;
    });
}

pub fn hover_preview_expand(id: i64) {
    hover_preview_clear();
    open_preview_window(id);
}

pub fn close_preview() {
    update(|rt| rt.preview_id = None);
}

pub fn open_preview_window(id: i64) {
    let previous_overlay = read(|rt| rt.preview_id);
    update(|rt| {
        rt.preview_id = None;
        rt.preview_window_id = Some(id);
        rt.hover_preview_id = None;
        rt.hover_preview_pending = None;
        rt.hover_preview_token = rt.hover_preview_token.wrapping_add(1);
    });
    if !crate::runtime::open_preview_window() {
        update(|rt| {
            rt.preview_window_id = None;
            rt.preview_id = previous_overlay;
        });
        show_warning_toast(I18nKey::PreviewOpenFailed.text());
    }
}

pub fn close_preview_window() {
    update(|rt| rt.preview_window_id = None);
    crate::runtime::close_preview_window();
}

pub fn preview_window_closed() {
    update(|rt| rt.preview_window_id = None);
}

pub fn preview_zoom_by(delta: f32) {
    update(|rt| {
        rt.preview_zoom = (rt.preview_zoom + delta).clamp(0.25, 4.0);
        if rt.preview_zoom <= 1.0 {
            // 缩小到原始比例以下时回到中心，避免视口外留白。
            rt.preview_pan_x = rt.preview_pan_x.clamp(-2000.0, 2000.0);
        }
    });
}

pub fn preview_reset_zoom() {
    update(|rt| {
        rt.preview_zoom = 1.0;
        rt.preview_pan_x = 0.0;
        rt.preview_pan_y = 0.0;
    });
}

pub fn preview_toggle_markdown_source(source: bool) {
    update(|rt| rt.preview_markdown_source = source);
}

thread_local! {
    static PREVIEW_PAN_LAST: RefCell<Option<(f32, f32)>> = const { RefCell::new(None) };
}

pub fn preview_pan_start(x: f32, y: f32) {
    PREVIEW_PAN_LAST.with(|last| *last.borrow_mut() = Some((x, y)));
}

pub fn preview_pan_move(x: f32, y: f32) {
    let previous = PREVIEW_PAN_LAST.with(|last| *last.borrow());
    if let Some((px, py)) = previous {
        let (dx, dy) = (x - px, y - py);
        PREVIEW_PAN_LAST.with(|last| *last.borrow_mut() = Some((x, y)));
        if dx.abs() > 0.01 || dy.abs() > 0.01 {
            update(|rt| {
                rt.preview_pan_x = (rt.preview_pan_x + dx).clamp(-2000.0, 2000.0);
                rt.preview_pan_y = (rt.preview_pan_y + dy).clamp(-2000.0, 2000.0);
            });
        }
    }
}

pub fn preview_pan_end() {
    PREVIEW_PAN_LAST.with(|last| *last.borrow_mut() = None);
}

// ── 内联备注与热键录制 ────────────────────────────────────────────────────

pub fn start_note_edit(id: i64) {
    let Some(item) = item_by_id(id) else {
        return;
    };
    update(|rt| {
        rt.note_edit = Some(NoteEditState {
            id,
            text: item.note.clone(),
        });
        rt.hotkey_record = None;
        rt.tag_picker = None;
    });
}

pub fn save_note_edit(text: String) {
    let Some(id) = read(|rt| rt.note_edit.as_ref().map(|state| state.id)) else {
        return;
    };
    app_update(|app| app.update_note(id, &text));
    update(|rt| {
        rt.note_edit = None;
        rt.sync_selection();
    });
}

pub fn cancel_note_edit() {
    update(|rt| rt.note_edit = None);
}

pub fn start_hotkey_recording(id: i64) {
    let Some(item) = item_by_id(id) else {
        return;
    };
    let format = if item.custom_hotkey_format.is_empty() {
        serde_json::to_string(&HotkeyPasteFormat::Default).unwrap_or_default()
    } else {
        item.custom_hotkey_format.clone()
    };
    if !crate::runtime::start_item_hotkey_recording() {
        app_update(|app| {
            app.show_warning_toast(clippi_core::core::i18n_keys::I18nKey::HotkeyErrNoKey.text())
        });
        notify();
        return;
    }
    update(|rt| {
        rt.hotkey_record = Some(HotkeyRecordState {
            id,
            format,
            pending_single: None,
        });
        rt.settings_hotkey_record = None;
        rt.note_edit = None;
        rt.tag_picker = None;
    });
}

pub fn set_hotkey_record_format(format: HotkeyPasteFormat) {
    let serialized = serde_json::to_string(&format).unwrap_or_default();
    update(|rt| {
        if let Some(record) = rt.hotkey_record.as_mut() {
            record.format = serialized;
        }
    });
}

pub fn set_hotkey_pending_single(candidate: Option<String>) {
    update(|rt| {
        if let Some(record) = rt.hotkey_record.as_mut() {
            record.pending_single = candidate;
        }
    });
}

pub fn confirm_pending_single_hotkey() {
    crate::runtime::confirm_pending_single_hotkey();
}

/// 录制成功或取消后由运行时调用：写库并关闭录制浮层。
pub fn finish_hotkey_recording(id: i64, hotkey: Option<String>, format: String) {
    if let Some(hotkey) = hotkey {
        app_update(|app| app.update_item_hotkey(id, &hotkey, &format));
    }
    update(|rt| {
        rt.hotkey_record = None;
        rt.sync_selection();
    });
}

pub fn clear_hotkey_recording() {
    update(|rt| rt.hotkey_record = None);
}

pub fn cancel_hotkey_recording() {
    crate::runtime::cancel_item_hotkey_recording();
    clear_hotkey_recording();
}

pub fn remove_item_hotkey(id: i64) {
    crate::runtime::unregister_item_hotkey(id);
    app_update(|app| app.clear_item_hotkey(id));
    update(|rt| rt.sync_selection());
}

pub fn show_warning_toast(message: &str) {
    app_update(|app| app.show_warning_toast(message));
    notify();
}

pub fn start_settings_hotkey_record(target: SettingsHotkeyTarget) {
    if !crate::runtime::start_settings_hotkey_recording(target) {
        show_warning_toast(clippi_core::core::i18n_keys::I18nKey::HotkeyListenerUnavailable.text());
        return;
    }
    update(|rt| {
        rt.settings_hotkey_record = Some(SettingsHotkeyRecord {
            target,
            pending_single: None,
        });
        rt.hotkey_record = None;
    });
}

pub fn cancel_settings_hotkey_record() {
    crate::runtime::cancel_settings_hotkey_record();
    update(|rt| rt.settings_hotkey_record = None);
}

pub fn clear_settings_hotkey_record() {
    update(|rt| rt.settings_hotkey_record = None);
}

pub fn set_settings_hotkey_pending(candidate: Option<String>) {
    update(|rt| {
        if let Some(record) = rt.settings_hotkey_record.as_mut() {
            record.pending_single = candidate;
        }
    });
}

pub fn confirm_settings_pending_single() {
    crate::runtime::confirm_settings_pending_single_hotkey();
}

pub fn finish_settings_hotkey_record(hotkey: String) {
    let Some(target) = read(|rt| {
        rt.settings_hotkey_record
            .as_ref()
            .map(|record| record.target)
    }) else {
        return;
    };
    match target {
        SettingsHotkeyTarget::Main => save_settings(|settings| settings.hotkey = hotkey),
        SettingsHotkeyTarget::Quick => save_settings(|settings| {
            settings.quick_hotkey = hotkey;
            settings.quick_hotkey_enabled = true;
        }),
        SettingsHotkeyTarget::PastePlain => {
            save_settings(|settings| settings.paste_plain_hotkey = hotkey)
        }
        SettingsHotkeyTarget::Latest(slot) => save_settings(|settings| {
            if let Some(entry) = settings.latest_hotkeys.get_mut(slot) {
                entry.hotkey = hotkey;
            }
        }),
    }
    update(|rt| rt.settings_hotkey_record = None);
}

pub fn clear_latest_hotkey(slot: usize) {
    crate::runtime::unregister_latest_hotkey(slot);
    save_settings(|settings| {
        if let Some(entry) = settings.latest_hotkeys.get_mut(slot) {
            entry.hotkey.clear();
        }
    });
    update(|rt| {
        if rt
            .settings_hotkey_record
            .as_ref()
            .is_some_and(|record| record.target == SettingsHotkeyTarget::Latest(slot))
        {
            rt.settings_hotkey_record = None;
        }
    });
}

#[cfg(target_os = "windows")]
pub fn toggle_admin_mode() {
    use clippi_core::core::i18n_keys::I18nKey;
    use clippi_core::core::settings::{
        AutoStartChange, admin_paste_mode, set_admin_paste_mode, set_auto_start,
    };
    let enable = !admin_paste_mode();
    if let Err(error) = set_admin_paste_mode(enable) {
        log::error!("Failed to change administrator paste mode: {error}");
        show_warning_toast(I18nKey::ToastAdminPasteModeFailed.text());
        return;
    }
    let auto_start = with_settings(|settings| settings.auto_start);
    let outcome = set_auto_start(auto_start);
    if !enable
        && matches!(
            &outcome,
            Ok(AutoStartChange::KeptElevatedTask)
                | Ok(AutoStartChange::LeftoverElevatedTask)
                | Err(_)
        )
        && let Err(error) = set_admin_paste_mode(true)
    {
        log::error!("Failed to restore administrator mode after auto-start error: {error}");
    }
    match outcome {
        Ok(AutoStartChange::Applied) => {
            show_toast_info(I18nKey::ToastAdminPasteModeChanged.text());
        }
        Ok(AutoStartChange::AppliedWithoutElevation) => {
            show_warning_toast(I18nKey::ToastAdminPasteNeedsElevatedRestart.text());
        }
        Ok(AutoStartChange::KeptElevatedTask) => {
            show_warning_toast(I18nKey::ToastAutoStartKeptElevatedTask.text());
        }
        Ok(AutoStartChange::LeftoverElevatedTask) => {
            show_warning_toast(I18nKey::ToastAutoStartLeftoverTask.text());
        }
        Err(error) => {
            log::error!("Failed to update auto-start after admin mode change: {error}");
            show_warning_toast(I18nKey::ToastAutoStartFailed.text());
        }
    }
}

pub fn show_toast_info(message: &str) {
    app_update(|app| app.show_toast(message));
    notify();
}

// ── 标签选择器 ────────────────────────────────────────────────────────────

pub fn open_tag_picker_for_item(id: i64) {
    update(|rt| {
        rt.tag_picker = Some(TagPickerState {
            item_id: Some(id),
            batch: false,
        });
        rt.note_edit = None;
        rt.hotkey_record = None;
    });
}

pub fn open_tag_picker_for_selection() {
    let selected = read(|rt| rt.selected.clone());
    if selected.len() > 1 {
        update(|rt| {
            rt.tag_picker = Some(TagPickerState {
                item_id: None,
                batch: true,
            });
            rt.note_edit = None;
            rt.hotkey_record = None;
        });
    } else if let Some(id) = read(|rt| rt.selected_id.or_else(|| selected.first().copied())) {
        open_tag_picker_for_item(id);
    }
}

pub fn close_tag_picker() {
    update(|rt| rt.tag_picker = None);
}

pub fn tag_picker_state(tag_id: i64) -> TagPickState {
    let picker = match read(|rt| rt.tag_picker.clone()) {
        Some(picker) => picker,
        None => return TagPickState::None,
    };
    if picker.batch {
        let ids = read(|rt| rt.selected.clone());
        if ids.is_empty() {
            return TagPickState::None;
        }
        let mut with_tag = 0usize;
        for id in &ids {
            if item_by_id(*id).is_some_and(|item| item.tags.iter().any(|tag| tag.id == tag_id)) {
                with_tag += 1;
            }
        }
        if with_tag == 0 {
            TagPickState::None
        } else if with_tag == ids.len() {
            TagPickState::All
        } else {
            TagPickState::Partial
        }
    } else if let Some(id) = picker.item_id {
        if item_by_id(id).is_some_and(|item| item.tags.iter().any(|tag| tag.id == tag_id)) {
            TagPickState::All
        } else {
            TagPickState::None
        }
    } else {
        TagPickState::None
    }
}

pub fn tag_picker_toggle(tag_id: i64) {
    let picker = match read(|rt| rt.tag_picker.clone()) {
        Some(picker) => picker,
        None => return,
    };
    if picker.batch {
        let ids = read(|rt| rt.selected.clone());
        let state = tag_picker_state(tag_id);
        app_update(|app| {
            if state == TagPickState::None {
                app.batch_add_tag(&ids, tag_id);
            } else {
                app.batch_remove_tag(&ids, tag_id);
            }
        });
    } else if let Some(id) = picker.item_id {
        app_update(|app| app.toggle_item_tag(id, tag_id));
    }
    update(|rt| rt.sync_selection());
}

pub fn tag_picker_clear() {
    let picker = match read(|rt| rt.tag_picker.clone()) {
        Some(picker) => picker,
        None => return,
    };
    if picker.batch {
        let ids = read(|rt| rt.selected.clone());
        app_update(|app| app.clear_tags_for_items(&ids));
        update(|rt| {
            rt.tag_picker = None;
            rt.sync_selection();
        });
    } else if let Some(id) = picker.item_id {
        app_update(|app| app.clear_item_tags(id));
        update(|rt| rt.sync_selection());
    }
}

pub fn tag_picker_create(name: &str) {
    let name = name.trim();
    if name.is_empty() {
        return;
    }
    app_update(|app| app.create_tag(name));
    update(|rt| rt.sync_selection());
}

/// 标签选择器输入框回车：已有同名标签则切换，否则新建并选中。
/// 标签筛选面板输入框回车：已有同名标签则切换筛选，否则新建。
pub fn tag_filter_panel_submit(name: &str) {
    let name = name.trim();
    if name.is_empty() {
        return;
    }
    if let Some(tag) = tags()
        .into_iter()
        .find(|tag| tag.name.eq_ignore_ascii_case(name))
    {
        toggle_tag_filter(tag.id);
        return;
    }
    app_update(|app| app.create_tag(name));
    update(|rt| rt.sync_selection());
}

pub fn toggle_tag_panel() {
    update(|rt| {
        rt.tag_panel_open = !rt.tag_panel_open;
        rt.tag_edit = None;
        rt.type_config_open = false;
    });
}

pub fn close_tag_panel() {
    update(|rt| {
        rt.tag_panel_open = false;
        rt.tag_edit = None;
    });
}

pub fn clear_tag_filters() {
    app_update(|app| app.clear_tag_filters());
    update(|rt| rt.sync_selection());
}

pub fn tag_pinned(id: i64) -> bool {
    with_settings(|settings| settings.pinned_tag_ids.contains(&id))
}

pub fn toggle_pinned_tag(id: i64) {
    app_update(|app| app.toggle_pinned_tag(id));
    update(|rt| rt.sync_selection());
}

pub fn start_tag_edit(id: i64) {
    let Some(tag) = tags().into_iter().find(|tag| tag.id == id) else {
        return;
    };
    update(|rt| {
        rt.tag_edit = Some(TagEditState {
            id,
            name: tag.name,
            color: tag.color,
        });
    });
}

pub fn cancel_tag_edit() {
    app_update(|app| app.cancel_edit_tag());
    update(|rt| rt.tag_edit = None);
}

pub fn update_tag_edit(id: i64, name: &str, color: &str) {
    let name = name.trim();
    if name.is_empty() {
        return;
    }
    app_update(|app| app.update_tag(id, name, color));
    update(|rt| {
        rt.tag_edit = None;
        rt.sync_selection();
    });
}

pub fn request_delete_tag(id: i64) {
    if !tags().iter().any(|tag| tag.id == id) {
        return;
    }
    update(|rt| {
        rt.confirm_token += 1;
        let token = rt.confirm_token;
        rt.tag_edit = None;
        rt.confirm = Some(ConfirmState {
            kind: ConfirmKind::DeleteTag(id),
            step: 1,
            ready: false,
            token,
            hold_until: Some(std::time::Instant::now() + Duration::from_secs(HOLD_SECONDS)),
        });
    });
}

pub fn reorder_tag(source_id: i64, target_id: i64, after: bool) {
    app_update(|app| app.reorder_tag(source_id, target_id, after));
    update(|rt| rt.sync_selection());
}

pub fn toggle_type_config_panel() {
    update(|rt| {
        rt.type_config_open = !rt.type_config_open;
        rt.tag_panel_open = false;
        rt.tag_edit = None;
    });
}

pub fn close_type_config_panel() {
    update(|rt| rt.type_config_open = false);
}

pub fn type_filter_entries() -> Vec<clippi_core::core::settings::TypeFilterEntry> {
    with_settings(|settings| {
        if settings.type_filter_config.is_empty() {
            BUILTIN_KEYS
                .iter()
                .map(|key| clippi_core::core::settings::TypeFilterEntry {
                    key: (*key).to_owned(),
                    visible: true,
                })
                .collect()
        } else {
            settings.type_filter_config.clone()
        }
    })
}

pub fn toggle_type_visible(key: &str) {
    let mut hidden = false;
    app_update(|app| {
        if let Some(entry) = app
            .settings
            .type_filter_config
            .iter_mut()
            .find(|entry| entry.key == key)
        {
            entry.visible = !entry.visible;
            hidden = !entry.visible;
        } else {
            return;
        }
        app.settings.save();
        if hidden {
            app.deactivate_type_filter(key);
        }
    });
    update(|rt| rt.sync_selection());
}

pub fn reorder_type_filter(source_key: &str, target_key: &str, after: bool) {
    app_update(|app| app.reorder_type_filter(source_key, target_key, after));
    update(|rt| rt.sync_selection());
}

pub fn type_label_for_key(key: &str) -> String {
    use clippi_core::core::i18n_keys::I18nKey;
    let label = match key {
        "plain_text" => I18nKey::FilterTextLabel,
        "rich_text" => I18nKey::FilterRtfLabel,
        "image" => I18nKey::FilterImageLabel,
        "file" => I18nKey::FilterFilesLabel,
        "link" => I18nKey::FilterLinksLabel,
        "path" => I18nKey::FilterPathLabel,
        "color" => I18nKey::FilterColorLabel,
        _ => I18nKey::FilterContactLabel,
    };
    label.text().to_owned()
}

pub fn tag_picker_submit(name: &str) {
    let name = name.trim();
    if name.is_empty() {
        return;
    }
    if let Some(tag) = tags()
        .into_iter()
        .find(|tag| tag.name.eq_ignore_ascii_case(name))
    {
        tag_picker_toggle(tag.id);
        return;
    }
    app_update(|app| app.create_tag(name));
    if let Some(tag) = tags().into_iter().find(|tag| tag.name == name) {
        tag_picker_toggle(tag.id);
    } else {
        update(|rt| rt.sync_selection());
    }
}

// ── 编辑 ──────────────────────────────────────────────────────────────────

pub fn editor_kind_of(item: &ClipboardItem) -> &'static str {
    match item.display_kind() {
        DisplayKind::Html => "html",
        DisplayKind::Markdown => "markdown",
        DisplayKind::Rtf => "rtf",
        DisplayKind::Email => "email",
        DisplayKind::Phone => "phone",
        DisplayKind::Link => "link",
        DisplayKind::Path => "path",
        DisplayKind::Color => "color",
        DisplayKind::Secret => "secret",
        _ => "plain_text",
    }
}

pub fn open_edit(id: i64) {
    let Some(item) = item_by_id(id) else {
        return;
    };
    update(|rt| {
        rt.editor = Some(EditorState {
            id: Some(id),
            text: item.full_text.clone(),
            kind: editor_kind_of(&item).to_owned(),
            html_cache: None,
        });
        rt.route = Route::Edit;
        rt.preview_id = None;
        rt.tag_panel_open = false;
        rt.tag_edit = None;
        rt.type_config_open = false;
        rt.editor_find_open = false;
    });
    clear_editor_find_state();
    sync_route(Route::Edit);
}

pub fn open_new_item() {
    update(|rt| {
        rt.editor = Some(EditorState {
            id: None,
            text: String::new(),
            kind: "plain_text".to_owned(),
            html_cache: None,
        });
        rt.route = Route::Edit;
        rt.preview_id = None;
        rt.tag_panel_open = false;
        rt.tag_edit = None;
        rt.type_config_open = false;
        rt.editor_find_open = false;
    });
    clear_editor_find_state();
    sync_route(Route::Edit);
}

pub fn editor_set_text(text: String) {
    update(|rt| {
        if let Some(editor) = rt.editor.as_mut() {
            editor.text = text;
        }
    });
}

/// 切换编辑类型并应用 HTML↔文本往返；返回需要写回输入框的新内容。
pub fn editor_switch_kind(new_kind: &str, current_text: &str) -> Option<String> {
    let mut result = None;
    update(|rt| {
        if let Some(editor) = rt.editor.as_mut() {
            let old = editor.kind.clone();
            if old == new_kind {
                editor.text = current_text.to_owned();
                return;
            }
            let switched =
                crate::editor::type_switch(&old, new_kind, current_text, editor.html_cache.take());
            editor.kind = new_kind.to_owned();
            editor.html_cache = switched.cache;
            if let Some(value) = switched.value {
                editor.text = value.clone();
                result = Some(value);
            } else {
                editor.text = current_text.to_owned();
            }
        }
    });
    result
}

pub fn editor_apply_content_and_kind(text: String, kind: &str) {
    update(|rt| {
        if let Some(editor) = rt.editor.as_mut() {
            editor.text = text;
            editor.kind = kind.to_owned();
            editor.html_cache = None;
        }
    });
}

pub fn editor_toggle_find() {
    update(|rt| rt.editor_find_open = !rt.editor_find_open);
}

pub fn editor_close_find() {
    update(|rt| rt.editor_find_open = false);
}

pub fn editor_replace_all(current: &str, query: &str, replacement: &str) -> Option<String> {
    if query.is_empty() {
        return None;
    }
    let (updated, count, first) =
        clippi_core::core::find_replace::replace_all(current, query, replacement);
    let first = first?;
    let _ = first;
    if count == 0 {
        return None;
    }
    app_update(|app| {
        app.show_toast(
            clippi_core::core::i18n_keys::I18nKey::EditReplaceDone.fmt(&[&count.to_string()]),
        );
    });
    update(|rt| {
        if let Some(editor) = rt.editor.as_mut() {
            editor.text = updated.clone();
        }
    });
    Some(updated)
}

/// 保存当前编辑内容后用系统默认编辑器打开该条目。
pub fn editor_open_external(text: String, kind: String) -> bool {
    let Some(editor) = read(|rt| rt.editor.clone()) else {
        return false;
    };
    let Some(id) = editor.id else {
        return false;
    };
    let saved = app_update(|app| app.save_edited_item(id, &text, &kind)).unwrap_or(false);
    if !saved {
        return false;
    }
    update(|rt| {
        rt.editor = None;
        rt.editor_find_open = false;
        rt.route = Route::Main;
        rt.sync_selection();
    });
    clear_editor_find_state();
    sync_route(Route::Main);
    app_update(|app| app.open_item_in_editor(id));
    true
}

pub fn editor_save() {
    let editor = read(|rt| rt.editor.clone());
    let Some(editor) = editor else {
        return;
    };
    let saved = app_update(|app| {
        if let Some(id) = editor.id {
            app.save_edited_item(id, &editor.text, &editor.kind)
        } else {
            app.save_new_item(&editor.text, &editor.kind).is_some()
        }
    })
    .unwrap_or(false);
    update(|rt| {
        if saved {
            rt.editor = None;
            rt.editor_find_open = false;
            rt.route = Route::Main;
            rt.sync_selection();
        }
    });
    if saved {
        clear_editor_find_state();
        sync_route(Route::Main);
    }
}

pub fn editor_save_with(text: String, kind: String) {
    update(|rt| {
        if let Some(editor) = rt.editor.as_mut() {
            editor.text = text;
            editor.kind = kind;
        }
    });
    editor_save();
}

pub fn editor_cancel() {
    app_update(|app| app.cancel_edit_item());
    update(|rt| {
        rt.editor = None;
        rt.editor_find_open = false;
        rt.route = Route::Main;
    });
    clear_editor_find_state();
    sync_route(Route::Main);
}

/// 编辑工具：对编辑器文本做一次变换（URL 解码、JSON 格式化、清洗文本等）。
pub fn editor_tool_text(tool: &str, text: &str) -> String {
    use clippi_core::core::edit_tools;
    match tool {
        "url_decode" => edit_tools::url_decode(text),
        "base64_decode" => edit_tools::decode_base64(text),
        "json_pretty" => edit_tools::json_format(text),
        _ => edit_tools::trim_text(text),
    }
}

// ── Emoji / 颜文字 / 符号 ─────────────────────────────────────────────────

pub fn emoji_set_tab(tab: usize) {
    update(|rt| {
        rt.emoji_tab = tab.min(2);
        rt.emoji_category = 1;
        rt.emoji_query.clear();
        rt.emoji_keyboard_nav = false;
        rt.refresh_emoji();
    });
}

pub fn emoji_set_category(category: usize) {
    update(|rt| {
        let max = emoji_category_labels(rt.emoji_tab).len().saturating_sub(1);
        rt.emoji_category = category.min(max);
        rt.emoji_query.clear();
        rt.emoji_keyboard_nav = false;
        rt.refresh_emoji();
    });
}

pub fn emoji_set_query(query: String) {
    update(|rt| {
        rt.emoji_query = query;
        rt.emoji_keyboard_nav = false;
        rt.refresh_emoji();
    });
}

pub fn emoji_move_vertical(down: bool) {
    update(|rt| {
        let len = rt.emoji_items.len();
        if len == 0 {
            return;
        }
        rt.emoji_selected = emoji_vertical_target(
            rt.emoji_selected,
            down,
            rt.emoji_tab,
            rt.emoji_category,
            &rt.emoji_query,
            rt.emoji_recent_len,
            len,
        );
        rt.emoji_keyboard_nav = true;
    });
}

pub fn emoji_move_horizontal(delta: i64) {
    update(|rt| {
        let len = rt.emoji_items.len();
        if len == 0 {
            return;
        }
        rt.emoji_selected = (rt.emoji_selected as i64 + delta).clamp(0, len as i64 - 1) as usize;
        rt.emoji_keyboard_nav = true;
    });
}

pub fn emoji_paste_selected() {
    let text = read(|rt| {
        rt.emoji_items
            .get(rt.emoji_selected)
            .map(|cell| cell.text.clone())
    });
    if let Some(text) = text {
        emoji_pick(text);
    }
}

pub fn emoji_pick(text: String) {
    if text.is_empty() {
        return;
    }
    let tab = read(|rt| rt.emoji_tab);
    app_update(|app| {
        app.paste_picker_text(&text, tab);
    });
    notify();
}

// ── 设置 ──────────────────────────────────────────────────────────────────

pub fn save_settings<F: FnOnce(&mut AppSettings)>(change: F) {
    app_update(|app| {
        change(&mut app.settings);
        app.settings.save();
    });
    crate::runtime::apply_hotkey_settings();
    crate::runtime::apply_window_preferences();
    notify();
}

pub fn set_language(language: &str) {
    save_settings(|settings| settings.language = language.to_owned());
    let effective = with_settings(theme::effective_language);
    set_i18n_language(&effective);
    update(|rt| rt.refresh_emoji());
}

pub fn set_theme(mode: &str) {
    save_settings(|settings| settings.theme = mode.to_owned());
}

pub fn set_font_scale(scale: f32) {
    save_settings(|settings| settings.font_size_scale = Some(scale.clamp(0.85, 1.5)));
}

pub fn set_settings_tab(tab: usize) {
    update(|rt| {
        rt.settings_tab = tab;
        rt.privacy_dialog_open = false;
        rt.app_list_dialog = None;
        rt.font_picker_open = false;
        rt.backend_editor = None;
    });
}

pub fn toggle_privacy_dialog() {
    update(|rt| {
        rt.privacy_dialog_open = !rt.privacy_dialog_open;
        rt.app_list_dialog = None;
        rt.font_picker_open = false;
    });
}

pub fn close_privacy_dialog() {
    update(|rt| rt.privacy_dialog_open = false);
}

pub fn privacy_type_count() -> usize {
    with_settings(|settings| {
        ["secret", "phone", "email", "link"]
            .into_iter()
            .filter(|kind| {
                settings
                    .privacy_protection_types
                    .iter()
                    .any(|value| value == kind)
            })
            .count()
    })
}

pub fn privacy_type_enabled(kind: &str) -> bool {
    with_settings(|settings| {
        settings
            .privacy_protection_types
            .iter()
            .any(|value| value == kind)
    })
}

pub fn toggle_privacy_type(kind: &'static str) {
    app_update(|app| app.toggle_privacy_protection_type(kind));
    update(|rt| rt.sync_selection());
}

pub fn toggle_blacklist_dialog(kind: BlacklistKind) {
    update(|rt| {
        rt.app_list_dialog = if rt.app_list_dialog == Some(kind) {
            None
        } else {
            Some(kind)
        };
        rt.privacy_dialog_open = false;
        rt.font_picker_open = false;
    });
}

pub fn close_blacklist_dialog() {
    update(|rt| rt.app_list_dialog = None);
}

pub fn foreground_app_name() -> String {
    clippi_core::platform::focus::get_foreground_app_info()
        .map(|info| info.app_name)
        .unwrap_or_default()
}

pub fn add_current_app_to_blacklist(kind: BlacklistKind) {
    let Some(app_name) = clippi_core::platform::focus::get_foreground_app_info()
        .map(|info| info.app_name)
        .filter(|name| !name.is_empty())
    else {
        return;
    };
    let already = with_settings(|settings| {
        let list = match kind {
            BlacklistKind::Clipboard => &settings.clipboard_app_blacklist,
            BlacklistKind::Hotkey => &settings.hotkey_blacklist,
        };
        clippi_core::core::settings::is_app_in_list(list, &app_name)
    });
    if already {
        show_toast_info(clippi_core::core::i18n_keys::I18nKey::BottomBarAlreadyInList.text());
        return;
    }
    save_settings(|settings| {
        let list = match kind {
            BlacklistKind::Clipboard => &mut settings.clipboard_app_blacklist,
            BlacklistKind::Hotkey => &mut settings.hotkey_blacklist,
        };
        list.push(app_name.clone());
    });
    crate::runtime::apply_blacklists();
}

pub fn remove_app_from_blacklist(kind: BlacklistKind, app_name: &str) {
    save_settings(|settings| {
        let list = match kind {
            BlacklistKind::Clipboard => &mut settings.clipboard_app_blacklist,
            BlacklistKind::Hotkey => &mut settings.hotkey_blacklist,
        };
        list.retain(|item| {
            !clippi_core::core::settings::is_app_in_list(std::slice::from_ref(item), app_name)
        });
    });
    crate::runtime::apply_blacklists();
}

pub fn toggle_font_picker() {
    update(|rt| {
        rt.font_picker_open = !rt.font_picker_open;
        rt.privacy_dialog_open = false;
        rt.app_list_dialog = None;
    });
}

pub fn close_font_picker() {
    update(|rt| rt.font_picker_open = false);
}

pub fn set_font_family(family: &str) {
    save_settings(|settings| settings.font_family = family.to_owned());
    update(|rt| rt.font_picker_open = false);
}

pub fn clear_toast() {
    app_update(|app| app.clear_toast());
    notify();
}

/// 保存主窗口几何（设置页「记住位置」使用）。
pub fn save_window_geometry(x: f32, y: f32, width: f32, height: f32) {
    if width <= 0.0 || height <= 0.0 || !x.is_finite() || !y.is_finite() {
        return;
    }
    app_update(|app| {
        app.settings.saved_window_x = x.round() as i32;
        app.settings.saved_window_y = y.round() as i32;
        app.settings.saved_window_width = width;
        app.settings.saved_window_height = height;
        app.settings.save();
    });
}

/// 窗口隐藏后释放列表/预览/Emoji 等缓存，显示时重新加载。
pub fn release_hidden_resources() {
    let close_preview_window = read(|rt| rt.preview_window_id.is_some());
    let close_quick_window = read(|rt| rt.quick_open);
    update(|rt| {
        rt.preview_id = None;
        rt.preview_window_id = None;
        rt.hover_preview_id = None;
        rt.hover_preview_pending = None;
        rt.hover_preview_token = rt.hover_preview_token.wrapping_add(1);
        rt.hover_preview_hold = false;
        rt.search_pending = None;
        rt.search_debounce_token = rt.search_debounce_token.wrapping_add(1);
        rt.quick_open = false;
        rt.quick_search_armed = false;
        rt.tag_picker = None;
        rt.note_edit = None;
        rt.hotkey_record = None;
        rt.tag_panel_open = false;
        rt.tag_edit = None;
        rt.type_config_open = false;
        rt.editor_find_open = false;
        rt.alt_pressed = false;
        rt.emoji_items = Vec::new();
        rt.emoji_items.shrink_to_fit();
        rt.emoji_recent_len = 0;
        rt.emoji_selected = 0;
        rt.emoji_keyboard_nav = false;
    });
    app_update(|app| {
        app.items.clear();
        app.items.shrink_to_fit();
        app.tags.shrink_to_fit();
    });
    if close_preview_window {
        crate::runtime::close_preview_window();
    }
    if close_quick_window {
        app_update(|app| app.set_quick_window_visible(false));
        crate::runtime::configure_quick_hook(false);
        crate::runtime::hide_quick_window();
    }
}

/// 窗口从隐藏重新显示时恢复列表与 Emoji 缓存。
pub fn restore_after_show() {
    app_update(|app| app.reload_items());
    update(|rt| {
        rt.sync_selection();
        rt.refresh_emoji();
    });
}

/// 注册/取消开机自启；失败与降级路径给出提示。
pub fn set_auto_start_enabled(enabled: bool) {
    use clippi_core::core::settings::{AutoStartChange, set_auto_start};
    let outcome = match set_auto_start(enabled) {
        Ok(outcome) => outcome,
        Err(error) => {
            log::error!("Failed to set auto-start: {error}");
            show_warning_toast(clippi_core::core::i18n_keys::I18nKey::ToastAutoStartFailed.text());
            return;
        }
    };
    save_settings(|settings| settings.auto_start = enabled);
    match outcome {
        AutoStartChange::Applied => {}
        #[cfg(target_os = "windows")]
        AutoStartChange::AppliedWithoutElevation => {
            show_warning_toast(
                clippi_core::core::i18n_keys::I18nKey::ToastAutoStartWithoutElevation.text(),
            );
        }
        #[cfg(target_os = "windows")]
        AutoStartChange::KeptElevatedTask => {
            show_warning_toast(
                clippi_core::core::i18n_keys::I18nKey::ToastAutoStartKeptElevatedTask.text(),
            );
        }
        #[cfg(target_os = "windows")]
        AutoStartChange::LeftoverElevatedTask => {
            show_warning_toast(
                clippi_core::core::i18n_keys::I18nKey::ToastAutoStartLeftoverTask.text(),
            );
        }
    }
}

// ── 同步后端 ──────────────────────────────────────────────────────────────

pub fn open_backend_add() {
    BACKEND_FORM.with(|form| *form.borrow_mut() = BackendForm::default());
    update(|rt| {
        rt.backend_editor = Some(BackendEditor {
            edit_id: None,
            backend_type: String::new(),
            test_pending: false,
            test_result: None,
        });
        rt.privacy_dialog_open = false;
        rt.app_list_dialog = None;
        rt.font_picker_open = false;
    });
}

pub fn open_backend_edit(id: &str) {
    let config = with_settings(|settings| {
        settings
            .sync_backends
            .iter()
            .find(|config| config.id == id)
            .cloned()
    });
    let Some(config) = config else {
        return;
    };
    let root_url = if config.webdav_root_url.trim().is_empty() {
        config.webdav_url.clone()
    } else {
        config.webdav_root_url.clone()
    };
    BACKEND_FORM.with(|form| {
        *form.borrow_mut() = BackendForm {
            name: config.name.clone(),
            folder_path: config.folder_path.clone(),
            root_url,
            webdav_path: config.webdav_path.clone(),
            username: config.webdav_username.clone(),
            password: config.webdav_password.clone(),
        };
    });
    update(|rt| {
        rt.backend_editor = Some(BackendEditor {
            edit_id: Some(config.id.clone()),
            backend_type: config.backend_type.clone(),
            test_pending: false,
            test_result: None,
        });
        rt.privacy_dialog_open = false;
        rt.app_list_dialog = None;
        rt.font_picker_open = false;
    });
}

pub fn close_backend_editor() {
    update(|rt| rt.backend_editor = None);
}

pub fn choose_backend_type(kind: &'static str) {
    update(|rt| {
        if let Some(editor) = rt.backend_editor.as_mut() {
            editor.backend_type = kind.to_owned();
            editor.test_pending = false;
            editor.test_result = None;
        }
    });
}

pub fn test_backend_connection() {
    let Some(editor) = read(|rt| rt.backend_editor.clone()) else {
        return;
    };
    if editor.test_pending {
        return;
    }
    let form = backend_form();
    if let Ok(mut slot) = BACKEND_TEST_RESULT.lock() {
        *slot = None;
    }
    if editor.backend_type != "webdav" {
        let result = local_folder_test_result(&form.folder_path);
        update(|rt| {
            if let Some(editor) = rt.backend_editor.as_mut() {
                editor.test_pending = false;
                editor.test_result = Some(result);
            }
        });
        return;
    }
    update(|rt| {
        if let Some(editor) = rt.backend_editor.as_mut() {
            editor.test_pending = true;
            editor.test_result = None;
        }
    });
    std::thread::spawn(move || {
        let url =
            clippi_core::core::settings::compose_webdav_url(&form.root_url, &form.webdav_path);
        let result = if url.trim().is_empty() {
            Err(clippi_core::core::i18n_keys::I18nKey::BackendUrlRequired
                .text()
                .to_owned())
        } else if clippi_core::services::gpui_sync::test_webdav_connection(
            &url,
            &form.username,
            &form.password,
        ) {
            Ok(())
        } else {
            Err(clippi_core::core::i18n_keys::I18nKey::BackendTestFail
                .text()
                .to_owned())
        };
        if let Ok(mut slot) = BACKEND_TEST_RESULT.lock() {
            *slot = Some(result);
        }
    });
}

fn local_folder_test_result(path: &str) -> Result<(), String> {
    let path = path.trim();
    if path.is_empty() {
        return Err(clippi_core::core::i18n_keys::I18nKey::BackendTestFail
            .text()
            .to_owned());
    }
    match std::fs::create_dir_all(path) {
        Ok(()) => Ok(()),
        Err(error) => {
            log::warn!("backend folder test failed: {error}");
            Err(clippi_core::core::i18n_keys::I18nKey::BackendTestFail
                .text()
                .to_owned())
        }
    }
}

/// 主循环轮询后台 WebDAV 测试结果。
pub fn poll_backend_test() {
    if read(|rt| rt.backend_editor.is_none()) {
        return;
    }
    let result = BACKEND_TEST_RESULT
        .lock()
        .ok()
        .and_then(|mut slot| slot.take());
    if let Some(result) = result {
        update(|rt| {
            if let Some(editor) = rt.backend_editor.as_mut() {
                editor.test_pending = false;
                editor.test_result = Some(result);
            }
        });
    }
}

pub fn save_backend_from_form() {
    let Some(editor) = read(|rt| rt.backend_editor.clone()) else {
        return;
    };
    let form = backend_form();
    let name = form.name.trim().to_owned();
    if name.is_empty() {
        show_warning_toast(clippi_core::core::i18n_keys::I18nKey::BackendNameRequired.text());
        return;
    }
    let backend_type = editor.backend_type.clone();
    if backend_type == "webdav" && form.root_url.trim().is_empty() {
        show_warning_toast(clippi_core::core::i18n_keys::I18nKey::BackendUrlRequired.text());
        return;
    }
    let url = clippi_core::core::settings::compose_webdav_url(&form.root_url, &form.webdav_path);
    app_update(|app| {
        if let Some(edit_id) = &editor.edit_id {
            if let Some(config) = app
                .settings
                .sync_backends
                .iter_mut()
                .find(|config| &config.id == edit_id)
            {
                config.name = name.clone();
                if backend_type == "webdav" {
                    config.webdav_url = url.clone();
                    config.webdav_root_url = form.root_url.trim().trim_end_matches('/').to_owned();
                    config.webdav_path = form.webdav_path.trim().trim_matches('/').to_owned();
                    config.webdav_username = form.username.clone();
                    if !form.password.is_empty() {
                        config.webdav_password = form.password.clone();
                    }
                } else {
                    config.folder_path = form.folder_path.trim().to_owned();
                }
            }
        } else {
            let (interval, device_name) = if backend_type == "webdav" {
                (
                    600,
                    clippi_core::services::backends::local_folder::hostname(),
                )
            } else {
                (60, String::new())
            };
            app.settings
                .sync_backends
                .push(clippi_core::core::settings::BackendConfig {
                    id: clippi_core::core::settings::generate_id(),
                    enabled: true,
                    backend_type: backend_type.clone(),
                    name: name.clone(),
                    folder_path: if backend_type == "webdav" {
                        String::new()
                    } else {
                        form.folder_path.trim().to_owned()
                    },
                    device_name,
                    last_sync_at: String::new(),
                    last_item_count: 0,
                    last_tag_count: 0,
                    sync_interval_secs: Some(interval),
                    webdav_url: if backend_type == "webdav" {
                        url.clone()
                    } else {
                        String::new()
                    },
                    webdav_root_url: if backend_type == "webdav" {
                        form.root_url.trim().trim_end_matches('/').to_owned()
                    } else {
                        String::new()
                    },
                    webdav_path: if backend_type == "webdav" {
                        form.webdav_path.trim().trim_matches('/').to_owned()
                    } else {
                        String::new()
                    },
                    webdav_username: if backend_type == "webdav" {
                        form.username.clone()
                    } else {
                        String::new()
                    },
                    webdav_password: if backend_type == "webdav" {
                        form.password.clone()
                    } else {
                        String::new()
                    },
                });
        }
        app.settings.save();
        app.sync = clippi_core::state::sync::SyncState::from_settings(&app.settings);
    });
    crate::runtime::reload_sync_service();
    update(|rt| {
        rt.backend_editor = None;
        rt.sync_selection();
    });
}

pub fn toggle_backend_enabled(id: &str) {
    app_update(|app| {
        if let Some(config) = app
            .settings
            .sync_backends
            .iter_mut()
            .find(|config| config.id == id)
        {
            config.enabled = !config.enabled;
        }
        app.settings.save();
        app.sync = clippi_core::state::sync::SyncState::from_settings(&app.settings);
    });
    crate::runtime::reload_sync_service();
    notify();
}

pub fn delete_backend(id: &str) {
    app_update(|app| {
        app.settings.sync_backends.retain(|config| config.id != id);
        app.settings.save();
        app.sync = clippi_core::state::sync::SyncState::from_settings(&app.settings);
    });
    crate::runtime::reload_sync_service();
    update(|rt| {
        if rt
            .backend_editor
            .as_ref()
            .is_some_and(|editor| editor.edit_id.as_deref() == Some(id))
        {
            rt.backend_editor = None;
        }
        rt.sync_selection();
    });
}

pub fn sync_backend_now(id: Option<String>) {
    if !crate::runtime::trigger_sync(id.as_deref()) {
        log::warn!("sync service unavailable; sync request ignored");
    }
    notify();
}

pub fn save_sync_settings<F: FnOnce(&mut AppSettings)>(change: F) {
    app_update(|app| {
        change(&mut app.settings);
        app.settings.save();
        app.sync.auto_enabled = app.settings.sync_auto_enabled;
        app.sync.favorites_only = app.settings.sync_favorites_only;
        app.sync.include_images = app.settings.sync_include_images;
        app.sync.compress_images = app.settings.sync_compress_images;
    });
    crate::runtime::reload_sync_service();
    notify();
}

// ── 配置同步 ──────────────────────────────────────────────────────────────

fn config_sync_backend_config(backend: &clippi_core::core::settings::BackendConfig) -> bool {
    matches!(backend.backend_type.as_str(), "local_folder" | "webdav")
}

pub fn config_sync_selected_backend() -> Option<String> {
    let selected = read(|rt| rt.config_sync_backend.clone());
    with_settings(|settings| {
        if let Some(id) = selected.as_deref()
            && settings
                .sync_backends
                .iter()
                .any(|backend| config_sync_backend_config(backend) && backend.id == id)
        {
            return Some(id.to_owned());
        }
        settings
            .sync_backends
            .iter()
            .find(|backend| config_sync_backend_config(backend))
            .map(|backend| backend.id.clone())
    })
}

pub fn config_sync_select_backend(id: &str) {
    update(|rt| rt.config_sync_backend = Some(id.to_owned()));
}

fn snapshot_backend(
    id: &str,
) -> Option<std::sync::Arc<dyn clippi_core::services::backends::ConfigSnapshotBackend>> {
    let config = with_settings(|settings| {
        settings
            .sync_backends
            .iter()
            .find(|backend| config_sync_backend_config(backend) && backend.id == id)
            .cloned()
    })?;
    clippi_core::services::backends::create_config_snapshot_backend(&config)
}

pub fn config_sync_request_upload() {
    let Some(id) = config_sync_selected_backend() else {
        return;
    };
    update(|rt| rt.config_sync_upload_confirm = Some(id));
}

pub fn config_sync_cancel_upload() {
    update(|rt| rt.config_sync_upload_confirm = None);
}

pub fn config_sync_cancel_apply() {
    update(|rt| rt.config_sync_pending_snapshot = None);
}

pub fn config_sync_cancel_dialogs() {
    update(|rt| {
        rt.config_sync_upload_confirm = None;
        rt.config_sync_pending_snapshot = None;
    });
}

pub fn config_sync_confirm_upload() {
    let Some(id) = read(|rt| rt.config_sync_upload_confirm.clone()) else {
        return;
    };
    update(|rt| rt.config_sync_upload_confirm = None);
    let Some(backend) = snapshot_backend(&id) else {
        return;
    };
    if crate::runtime::start_config_sync_upload(backend) {
        update(|rt| rt.config_sync_busy = true);
    }
}

pub fn config_sync_request_download() {
    let Some(id) = config_sync_selected_backend() else {
        return;
    };
    let Some(backend) = snapshot_backend(&id) else {
        return;
    };
    if crate::runtime::start_config_sync_download(backend) {
        update(|rt| rt.config_sync_busy = true);
    }
}

pub(crate) fn config_sync_error_text(
    error: &clippi_core::core::config_sync::ConfigSyncError,
) -> String {
    use clippi_core::core::config_sync::ConfigSyncError;
    match error {
        ConfigSyncError::RemoteNotFound => I18nKey::ConfigSyncToastNotFound.text().to_string(),
        ConfigSyncError::Transport(detail) => I18nKey::ConfigSyncToastTransport.fmt(&[detail]),
        ConfigSyncError::TooLarge => I18nKey::ConfigSyncToastTooLarge.text().to_string(),
        ConfigSyncError::InvalidSnapshot(detail)
        | ConfigSyncError::InvalidTimestamp(detail)
        | ConfigSyncError::InvalidFieldValue(detail) => {
            I18nKey::ConfigSyncToastInvalidSnapshot.fmt(&[detail])
        }
        ConfigSyncError::UnsupportedVersion(version) => {
            I18nKey::ConfigSyncToastUnsupportedVersion.fmt(&[&version.to_string()])
        }
        other => format!("{other}"),
    }
}

pub fn apply_config_sync_result(result: clippi_core::services::config_sync::ConfigSyncResult) {
    use clippi_core::services::config_sync::ConfigSyncResult;
    match result {
        ConfigSyncResult::Uploaded => {
            app_update(|app| app.show_toast(I18nKey::ConfigSyncToastUploaded.text()));
        }
        ConfigSyncResult::Downloaded(snapshot) => {
            update(|rt| rt.config_sync_pending_snapshot = Some(*snapshot));
        }
        ConfigSyncResult::Error(error) => {
            log::warn!("config sync error: {error}");
            let message = config_sync_error_text(&error);
            app_update(|app| app.show_warning_toast(&message));
        }
    }
}

pub fn config_sync_confirm_apply() {
    let snapshot = update(|rt| rt.config_sync_pending_snapshot.take());
    let Some(snapshot) = snapshot else {
        show_warning_toast(I18nKey::ConfigSyncToastInvalidSnapshot.text());
        return;
    };
    let current = with_settings(|settings| settings.clone());
    let merged = snapshot.settings.apply_to(&current);
    let config_path = clippi_core::core::paths::config_path();
    let now = chrono::Utc::now().format("%Y%m%dT%H%M%SZ");
    let backup_path =
        config_path.with_file_name(format!("clippi.toml.before-cloud-apply.{now}.bak"));
    if let Err(error) = std::fs::copy(&config_path, &backup_path) {
        log::error!(
            "create config backup {} failed: {error}; aborting apply",
            backup_path.display()
        );
        show_warning_toast(I18nKey::ConfigSyncToastSaveFailed.text());
        return;
    }
    if let Err(error) = merged.save_atomic_to(&config_path) {
        log::error!("save merged config failed: {error}");
        show_warning_toast(I18nKey::ConfigSyncToastSaveFailed.text());
        return;
    }
    app_update(|app| app.settings = merged.clone());
    match clippi_core::core::settings::spawn_new_process() {
        Ok(()) => {
            update(|rt| {
                rt.config_sync_upload_confirm = None;
                rt.config_sync_pending_snapshot = None;
            });
            nsh_core::element::desktop::quit();
        }
        Err(error) => {
            log::error!("restart after config apply failed: {error}");
            show_warning_toast(I18nKey::ConfigSyncToastRestartFailed.text());
        }
    }
}

// ── 数据页：备份/恢复、迁移与清理 ────────────────────────────────────────

fn begin_hold_confirm(kind: ConfirmKind) {
    update(|rt| {
        rt.confirm_token += 1;
        let token = rt.confirm_token;
        rt.confirm = Some(ConfirmState {
            kind,
            step: 1,
            ready: false,
            token,
            hold_until: Some(std::time::Instant::now() + Duration::from_secs(HOLD_SECONDS)),
        });
    });
}

fn advance_hold_confirm() {
    update(|rt| {
        rt.confirm_token += 1;
        let token = rt.confirm_token;
        if let Some(confirm) = rt.confirm.as_mut() {
            confirm.step = 2;
            confirm.ready = false;
            confirm.token = token;
            confirm.hold_until =
                Some(std::time::Instant::now() + Duration::from_secs(HOLD_SECONDS));
        }
    });
}

pub fn open_backup_dialog() {
    update(|rt| {
        rt.data_dialog = Some(DataDialogState {
            kind: DataDialogKind::Backup,
            settings: true,
            data: true,
            available_settings: true,
            available_data: true,
            busy: false,
            ready: true,
        });
    });
}

pub fn open_restore_flow() {
    if read(|rt| rt.data_dialog.as_ref().is_some_and(|dialog| dialog.busy)) {
        return;
    }
    update(|rt| {
        rt.data_dialog = Some(DataDialogState {
            kind: DataDialogKind::Restore,
            settings: false,
            data: false,
            available_settings: true,
            available_data: true,
            busy: true,
            ready: false,
        });
    });
    spawn(async move {
        let answer = file_dialog()
            .title(
                clippi_core::core::i18n_keys::I18nKey::BtnLocalRestore
                    .text()
                    .to_owned(),
            )
            .button_label(
                clippi_core::core::i18n_keys::I18nKey::BtnLocalRestore
                    .text()
                    .to_owned(),
            )
            .filter(FileFilter::new("Clippi ZIP", ["zip"]))
            .open_file()
            .await;
        match answer {
            Ok(Some(path)) => {
                std::thread::spawn(move || {
                    let result = clippi_core::core::backup::prepare_restore(&path);
                    if let Ok(mut slot) = DATA_RESULT.lock() {
                        *slot = Some(DataOpResult::RestorePrepared(result));
                    }
                });
            }
            Ok(None) => update(|rt| rt.data_dialog = None),
            Err(error) => {
                log::warn!("restore file dialog failed: {error}");
                update(|rt| rt.data_dialog = None);
                show_warning_toast(
                    clippi_core::core::i18n_keys::I18nKey::LocalRestoreFailed.text(),
                );
            }
        }
    });
}

pub fn toggle_data_dialog_component(which: u8) {
    update(|rt| {
        if let Some(dialog) = rt.data_dialog.as_mut() {
            match which {
                0 if dialog.available_settings => dialog.settings = !dialog.settings,
                1 if dialog.available_data => dialog.data = !dialog.data,
                _ => {}
            }
        }
    });
}

pub fn close_data_dialog() {
    update(|rt| rt.data_dialog = None);
}

pub fn pending_restore_selection_labels() -> String {
    use clippi_core::core::i18n_keys::I18nKey;
    PENDING_RESTORE_SELECTION.with(|slot| {
        slot.borrow()
            .map(|contents| {
                let mut parts = Vec::new();
                if contents.settings {
                    parts.push(I18nKey::BackupSettings.text());
                }
                if contents.data {
                    parts.push(I18nKey::BackupData.text());
                }
                parts.join(" · ")
            })
            .unwrap_or_default()
    })
}

pub fn confirm_data_dialog() {
    let Some(dialog) = read(|rt| rt.data_dialog.clone()) else {
        return;
    };
    if dialog.busy {
        return;
    }
    let contents = clippi_core::core::backup::BackupContents {
        settings: dialog.settings,
        data: dialog.data,
    };
    if contents.is_empty() {
        show_toast_info(clippi_core::core::i18n_keys::I18nKey::BackupSelectRequired.text());
        return;
    }
    match dialog.kind {
        DataDialogKind::Backup => {
            update(|rt| {
                if let Some(dialog) = rt.data_dialog.as_mut() {
                    dialog.busy = true;
                }
            });
            let settings = with_settings(|settings| settings.clone());
            spawn(async move {
                let answer = file_dialog()
                    .title(
                        clippi_core::core::i18n_keys::I18nKey::BtnLocalBackup
                            .text()
                            .to_owned(),
                    )
                    .button_label(
                        clippi_core::core::i18n_keys::I18nKey::BtnLocalBackup
                            .text()
                            .to_owned(),
                    )
                    .file_name(format!(
                        "clippi-backup-{}.zip",
                        chrono::Local::now().format("%Y%m%d-%H%M%S")
                    ))
                    .filter(FileFilter::new("Clippi ZIP", ["zip"]))
                    .save_file()
                    .await;
                match answer {
                    Ok(Some(path)) => {
                        std::thread::spawn(move || {
                            let result = clippi_core::core::backup::create_selected(
                                &settings, &path, contents,
                            );
                            if let Ok(mut slot) = DATA_RESULT.lock() {
                                *slot = Some(DataOpResult::Backup(result));
                            }
                        });
                    }
                    Ok(None) => update(|rt| {
                        if let Some(dialog) = rt.data_dialog.as_mut() {
                            dialog.busy = false;
                        }
                    }),
                    Err(error) => {
                        log::warn!("backup file dialog failed: {error}");
                        update(|rt| {
                            if let Some(dialog) = rt.data_dialog.as_mut() {
                                dialog.busy = false;
                            }
                        });
                        show_warning_toast(
                            clippi_core::core::i18n_keys::I18nKey::LocalBackupFailed.text(),
                        );
                    }
                }
            });
        }
        DataDialogKind::Restore => {
            if !dialog.ready {
                return;
            }
            PENDING_RESTORE_SELECTION.with(|slot| *slot.borrow_mut() = Some(contents));
            begin_hold_confirm(ConfirmKind::RestoreBackup);
        }
    }
}

pub fn poll_data_ops() {
    let result = DATA_RESULT.lock().ok().and_then(|mut slot| slot.take());
    match result {
        Some(DataOpResult::Backup(Ok(()))) => {
            update(|rt| rt.data_dialog = None);
            show_toast_info(clippi_core::core::i18n_keys::I18nKey::LocalBackupDone.text());
        }
        Some(DataOpResult::Backup(Err(error))) => {
            log::error!("local backup failed: {error}");
            update(|rt| {
                if let Some(dialog) = rt.data_dialog.as_mut() {
                    dialog.busy = false;
                }
            });
            show_warning_toast(clippi_core::core::i18n_keys::I18nKey::LocalBackupFailed.text());
        }
        Some(DataOpResult::RestorePrepared(Ok(prepared))) => {
            let contents = prepared.contents();
            PREPARED_RESTORE.with(|slot| *slot.borrow_mut() = Some(prepared));
            update(|rt| {
                rt.data_dialog = Some(DataDialogState {
                    kind: DataDialogKind::Restore,
                    settings: contents.settings,
                    data: contents.data,
                    available_settings: contents.settings,
                    available_data: contents.data,
                    busy: false,
                    ready: true,
                });
            });
        }
        Some(DataOpResult::RestorePrepared(Err(error))) => {
            log::error!("local restore prepare failed: {error}");
            update(|rt| rt.data_dialog = None);
            if error == clippi_core::core::backup::PLATFORM_MISMATCH {
                show_warning_toast(
                    clippi_core::core::i18n_keys::I18nKey::LocalRestorePlatformMismatch.text(),
                );
            } else {
                show_warning_toast(
                    clippi_core::core::i18n_keys::I18nKey::LocalRestoreFailed.text(),
                );
            }
        }
        None => {}
    }
}

fn finish_restore_backup() {
    let prepared = PREPARED_RESTORE.with(|slot| slot.borrow_mut().take());
    let selection = PENDING_RESTORE_SELECTION.with(|slot| slot.borrow_mut().take());
    let (Some(prepared), Some(selection)) = (prepared, selection) else {
        update(|rt| {
            rt.confirm = None;
            rt.confirm_token += 1;
        });
        return;
    };
    let previous = with_settings(|settings| settings.clone());
    let outcome = prepared.restore(&previous, selection);
    let failure: bool;
    match outcome {
        Ok(mut settings) => {
            if !selection.settings {
                let restored_path = settings.db_path.clone();
                settings = previous.clone();
                settings.db_path = restored_path;
            } else if !selection.data {
                settings.db_path = previous.db_path.clone();
            }
            let commit = settings
                .save_atomic_to(&clippi_core::core::paths::config_path())
                .and_then(|()| clippi_core::core::settings::spawn_new_process());
            match commit {
                Ok(()) => {
                    app_update(|app| app.settings = settings);
                    update(|rt| {
                        rt.confirm = None;
                        rt.confirm_token += 1;
                        rt.data_dialog = None;
                    });
                    nsh_core::element::desktop::quit();
                    return;
                }
                Err(error) => {
                    log::error!("local restore commit/restart failed: {error}");
                    if let Err(rollback) =
                        previous.save_atomic_to(&clippi_core::core::paths::config_path())
                    {
                        log::error!("restore settings rollback failed: {rollback}");
                    }
                    failure = true;
                }
            }
        }
        Err(error) => {
            log::error!("local restore failed: {error}");
            failure = true;
        }
    }
    update(|rt| {
        rt.confirm = None;
        rt.confirm_token += 1;
        if let Some(dialog) = rt.data_dialog.as_mut() {
            dialog.busy = false;
        }
    });
    if failure {
        show_warning_toast(clippi_core::core::i18n_keys::I18nKey::LocalRestoreFailed.text());
    }
}

pub fn start_change_db_flow() {
    spawn(async move {
        let answer = file_dialog()
            .title(
                clippi_core::core::i18n_keys::I18nKey::BtnChange
                    .text()
                    .to_owned(),
            )
            .file_name("clippi.db")
            .filter(FileFilter::new("Clippi DB", ["db"]))
            .save_file()
            .await;
        match answer {
            Ok(Some(path)) => {
                let old = with_settings(|settings| settings.resolve_db_path());
                if old == path {
                    show_toast_info(clippi_core::core::i18n_keys::I18nKey::ErrSamePath.text());
                    return;
                }
                PENDING_DB_PATH.with(|slot| *slot.borrow_mut() = Some(path));
                begin_hold_confirm(ConfirmKind::MigrateDb);
            }
            Ok(None) => {}
            Err(error) => {
                log::warn!("choose database path failed: {error}");
                show_warning_toast(clippi_core::core::i18n_keys::I18nKey::ErrDataOp.text());
            }
        }
    });
}

fn finish_migrate_db() {
    let Some(new_path) = PENDING_DB_PATH.with(|slot| slot.borrow_mut().take()) else {
        update(|rt| {
            rt.confirm = None;
            rt.confirm_token += 1;
        });
        return;
    };
    let previous = with_settings(|settings| settings.clone());
    let old = previous.resolve_db_path();
    if old == new_path {
        show_toast_info(clippi_core::core::i18n_keys::I18nKey::ErrSamePath.text());
        update(|rt| {
            rt.confirm = None;
            rt.confirm_token += 1;
        });
        return;
    }
    if !clippi_core::services::usage_touch::flush() {
        show_warning_toast(clippi_core::core::i18n_keys::I18nKey::ErrUsagePending.text());
        update(|rt| {
            rt.confirm = None;
            rt.confirm_token += 1;
        });
        return;
    }
    let checkpointed = app_update(|app| app.db.checkpoint_for_migration().is_ok()).unwrap_or(false);
    if !checkpointed {
        show_warning_toast(clippi_core::core::i18n_keys::I18nKey::ErrDataOp.text());
        update(|rt| {
            rt.confirm = None;
            rt.confirm_token += 1;
        });
        return;
    }
    if let Err(error) = clippi_core::core::settings::migrate_database(&old, &new_path) {
        log::error!("migrate database failed: {error}");
        show_warning_toast(&error);
        update(|rt| {
            rt.confirm = None;
            rt.confirm_token += 1;
        });
        return;
    }
    let mut migrated = previous.clone();
    migrated.db_path = new_path.to_string_lossy().to_string();
    if let Err(error) = migrated.save_result() {
        log::error!("save migrated settings failed: {error}");
        show_warning_toast(clippi_core::core::i18n_keys::I18nKey::ErrDataOp.text());
        update(|rt| {
            rt.confirm = None;
            rt.confirm_token += 1;
        });
        return;
    }
    match clippi_core::core::settings::spawn_new_process() {
        Ok(()) => {
            app_update(|app| app.settings = migrated);
            update(|rt| {
                rt.confirm = None;
                rt.confirm_token += 1;
            });
            nsh_core::element::desktop::quit();
        }
        Err(error) => {
            log::error!("restart after database migration failed: {error}");
            if let Err(rollback) = previous.save_result() {
                log::error!("database migration rollback failed: {rollback}");
            }
            show_warning_toast(clippi_core::core::i18n_keys::I18nKey::ToastRestartFailed.text());
            update(|rt| {
                rt.confirm = None;
                rt.confirm_token += 1;
            });
        }
    }
}

pub fn cleanup_now() {
    use clippi_core::core::cache_cleanup::{CleanupOptions, CleanupSyncScope};
    let (interval, retention_days, clean_stale, include_images, favorites_only) =
        with_settings(|settings| {
            (
                settings.cleanup_interval.clone(),
                settings.retention_days,
                settings.cleanup_stale_items,
                settings.sync_include_images,
                settings.sync_favorites_only,
            )
        });
    let options = CleanupOptions {
        clean_orphan_cache: true,
        clean_expired_tombstones: true,
        retention_days: (retention_days > 0).then_some(retention_days),
        clean_stale_items: clean_stale,
    };
    let scope = CleanupSyncScope {
        include_images,
        favorites_only,
        device_name: clippi_core::services::backends::local_folder::hostname(),
    };
    let Some(stats) = with_app(|app| {
        clippi_core::core::cache_cleanup::run_cleanup_with_options(&app.db, &options, Some(&scope))
    }) else {
        show_warning_toast(
            clippi_core::core::i18n_keys::I18nKey::ToastDataMaintenanceFailed.text(),
        );
        return;
    };
    for id in &stats.deleted_hotkey_item_ids {
        crate::runtime::unregister_item_hotkey(*id);
    }
    let today = chrono::Local::now().date_naive();
    let complete = stats.scan_complete && stats.cache_remove_failed == 0 && !stats.retention_failed;
    if complete {
        let cache_marker = match interval.as_str() {
            "weekly" => {
                let week = chrono::Datelike::iso_week(&today);
                Some(format!("{}-W{:02}", week.year(), week.week()))
            }
            "never" | "" => None,
            _ => Some(today.format("%Y-%m-%d").to_string()),
        };
        let retention_marker = (retention_days > 0).then(|| today.format("%Y-%m-%d").to_string());
        save_settings(|settings| {
            if let Some(marker) = cache_marker {
                settings.cleanup_last_date = marker;
            }
            if let Some(marker) = retention_marker {
                settings.retention_cleanup_last_date = marker;
            }
        });
    }
    if stats.sync_dirty {
        app_update(|app| {
            app.sync_dirty
                .store(true, std::sync::atomic::Ordering::SeqCst);
        });
    }
    app_update(|app| app.reload_items());
    update(|rt| rt.sync_selection());
    if !complete {
        show_warning_toast(clippi_core::core::i18n_keys::I18nKey::ToastCleanupFailed.text());
    } else if stats.is_empty() {
        show_toast_info(clippi_core::core::i18n_keys::I18nKey::ToastCleanupNone.text());
    } else {
        show_toast_info(clippi_core::core::i18n_keys::I18nKey::ToastCleanupDone.text());
    }
}

// ── 快速粘贴窗口 ──────────────────────────────────────────────────────────

pub const QUICK_VISIBLE_ROWS: usize = 5;

/// 高级粘贴模式列表（按条目类型）与默认下标；末尾附带收藏/删除动作。
pub fn quick_alt_modes(item: &ClipboardItem, image_alt_mode: &str) -> (Vec<&'static str>, usize) {
    let is_image = item.content_type == ContentType::Image;
    let is_file = item.content_type == ContentType::File && !item.file_data.is_empty();
    let is_color = item.meta_type == "color";
    let (mut modes, default_index): (Vec<&'static str>, usize) = if is_image {
        let modes = vec!["bitmap", "path", "ocr"];
        let index = modes
            .iter()
            .position(|mode| *mode == image_alt_mode)
            .unwrap_or(0);
        (modes, index)
    } else if is_file {
        (vec!["file_path"], 0)
    } else if is_color {
        let current_is_hex = clippi_core::core::color::detect_color(&item.full_text)
            .map(|_| {
                item.full_text.starts_with('#')
                    || (item.full_text.len() == 6
                        && item.full_text.chars().all(|ch| ch.is_ascii_hexdigit()))
            })
            .unwrap_or(false);
        if current_is_hex {
            (vec!["rgb"], 0)
        } else {
            (vec!["hex"], 0)
        }
    } else {
        (vec!["default"], 0)
    };
    modes.push("favorite");
    modes.push("delete");
    (modes, default_index)
}

pub fn quick_count() -> usize {
    with_app(|app| app.quick_items().len()).unwrap_or(0)
}

pub fn quick_item_at(index: usize) -> Option<ClipboardItem> {
    with_app(|app| app.quick_items().get(index).cloned()).flatten()
}

pub fn quick_type_active(key: &str) -> bool {
    with_app(|app| app.quick_filters().is_type_active(key)).unwrap_or(false)
}

fn quick_reset_alt_index() -> usize {
    let image_alt = with_settings(|settings| settings.image_alt_mode.clone());
    with_app(|app| {
        app.quick_items().first().map(|item| {
            let (_, default_index) = quick_alt_modes(item, &image_alt);
            default_index
        })
    })
    .flatten()
    .unwrap_or(0)
}

fn quick_default_alt_for_index(index: usize) -> usize {
    let Some(item) = quick_item_at(index) else {
        return 0;
    };
    let image_alt = with_settings(|settings| settings.image_alt_mode.clone());
    quick_alt_modes(&item, &image_alt).1
}

fn clamp_quick_window(selected: usize, first: usize, len: usize) -> (usize, usize) {
    if len == 0 {
        return (0, 0);
    }
    let selected = selected.min(len - 1);
    let mut first = first.min(selected);
    if selected >= first + QUICK_VISIBLE_ROWS {
        first = selected + 1 - QUICK_VISIBLE_ROWS;
    }
    first = first.min(len.saturating_sub(QUICK_VISIBLE_ROWS));
    (selected, first)
}

fn quick_page_target(selected: usize, len: usize, delta: i64) -> (usize, usize) {
    if len == 0 {
        return (0, 0);
    }
    let current_page = (selected / QUICK_VISIBLE_ROWS) as i64;
    let offset = selected % QUICK_VISIBLE_ROWS;
    let last_page = (len - 1) / QUICK_VISIBLE_ROWS;
    let next_page = (current_page + delta).clamp(0, last_page as i64) as usize;
    let first = next_page * QUICK_VISIBLE_ROWS;
    ((first + offset).min(len - 1), first)
}

fn quick_clamp_selection(rt: &mut Runtime, len: usize) {
    let (selected, first) = clamp_quick_window(rt.quick_selected, rt.quick_first_visible, len);
    rt.quick_selected = selected;
    rt.quick_first_visible = first;
}

/// 打开/切换快速粘贴窗口；再次调用关闭。
pub fn quick_toggle() {
    if read(|rt| rt.quick_open) {
        quick_hide();
    } else {
        quick_show();
    }
}

pub fn quick_show() {
    let auto_focus = with_settings(|settings| settings.auto_focus_search);
    update(|rt| {
        rt.quick_open = true;
        rt.quick_query.clear();
        rt.quick_selected = 0;
        rt.quick_first_visible = 0;
        rt.quick_alt_index = 0;
        rt.quick_pending_delete = None;
        rt.quick_search_armed = auto_focus;
    });
    app_update(|app| {
        app.set_quick_window_visible(true);
        app.reset_quick_source_filter_for_show();
        app.reload_quick_items();
    });
    update(|rt| {
        rt.quick_alt_index = quick_reset_alt_index();
    });
    if !crate::runtime::show_quick_window() {
        update(|rt| {
            rt.quick_open = false;
            rt.quick_search_armed = false;
        });
        app_update(|app| app.set_quick_window_visible(false));
        return;
    }
    crate::runtime::configure_quick_hook(true);
    crate::runtime::sync_quick_hook_state();
}

pub fn quick_hide() {
    if !read(|rt| rt.quick_open) {
        return;
    }
    update(|rt| {
        rt.quick_open = false;
        rt.quick_search_armed = false;
        rt.quick_pending_delete = None;
    });
    app_update(|app| app.set_quick_window_visible(false));
    crate::runtime::configure_quick_hook(false);
    crate::runtime::hide_quick_window();
}

pub fn quick_window_closed() {
    if read(|rt| rt.quick_open) {
        update(|rt| {
            rt.quick_open = false;
            rt.quick_search_armed = false;
        });
        app_update(|app| app.set_quick_window_visible(false));
        crate::runtime::configure_quick_hook(false);
    }
}

pub fn quick_move(delta: i64) {
    let len = quick_count();
    update(|rt| {
        if len == 0 {
            rt.quick_selected = 0;
            rt.quick_first_visible = 0;
            return;
        }
        rt.quick_selected = (rt.quick_selected as i64 + delta).clamp(0, len as i64 - 1) as usize;
        quick_clamp_selection(rt, len);
        rt.quick_alt_index = quick_default_alt_for_index(rt.quick_selected);
        rt.quick_pending_delete = None;
    });
}

pub fn quick_page(delta: i64) {
    let len = quick_count();
    update(|rt| {
        if len == 0 {
            return;
        }
        let (selected, first) = quick_page_target(rt.quick_selected, len, delta);
        rt.quick_selected = selected;
        rt.quick_first_visible = first;
        quick_clamp_selection(rt, len);
        rt.quick_alt_index = quick_default_alt_for_index(rt.quick_selected);
        rt.quick_pending_delete = None;
    });
}

/// 选中当前可见槽位（0 起），返回选中条目 id。
pub fn quick_select_slot(slot: usize) -> Option<i64> {
    if slot >= QUICK_VISIBLE_ROWS {
        return None;
    }
    let len = quick_count();
    let index = read(|rt| rt.quick_first_visible + slot);
    if index >= len {
        return None;
    }
    let id = quick_item_at(index).map(|item| item.id);
    update(|rt| {
        rt.quick_selected = index;
        rt.quick_alt_index = quick_default_alt_for_index(index);
        rt.quick_pending_delete = None;
        quick_clamp_selection(rt, len);
    });
    id
}

pub fn quick_click_slot(slot: usize) {
    if quick_select_slot(slot).is_some() {
        quick_paste_selected();
    }
}

pub fn quick_paste_selected() {
    let id = quick_select_current();
    let Some(id) = id else {
        return;
    };
    paste_item_default(id);
    quick_hide();
}

pub fn quick_paste_plain() {
    let id = quick_select_current();
    let Some(id) = id else {
        return;
    };
    paste_item_plain(id);
    quick_hide();
}

fn quick_select_current() -> Option<i64> {
    let index = read(|rt| rt.quick_selected);
    quick_item_at(index).map(|item| item.id)
}

pub fn quick_cycle_alt(delta: i64) {
    let selected_index = read(|rt| rt.quick_selected);
    let Some(item) = quick_item_at(selected_index) else {
        return;
    };
    let image_alt = with_settings(|settings| settings.image_alt_mode.clone());
    let (modes, _) = quick_alt_modes(&item, &image_alt);
    if modes.is_empty() {
        return;
    }
    update(|rt| {
        let len = modes.len() as i64;
        rt.quick_alt_index = (rt.quick_alt_index as i64 + delta).rem_euclid(len) as usize;
        rt.quick_pending_delete = None;
    });
}

pub fn quick_execute_advanced() {
    let selected_index = read(|rt| rt.quick_selected);
    let Some(item) = quick_item_at(selected_index) else {
        return;
    };
    let id = item.id;
    let image_alt = with_settings(|settings| settings.image_alt_mode.clone());
    let (modes, _) = quick_alt_modes(&item, &image_alt);
    let index = read(|rt| rt.quick_alt_index).min(modes.len().saturating_sub(1));
    let Some(mode) = modes.get(index).copied() else {
        return;
    };
    match mode {
        "favorite" => {
            app_update(|app| app.quick_toggle_item_favorite(id));
            let len = quick_count();
            update(|rt| {
                quick_clamp_selection(rt, len);
                rt.quick_pending_delete = None;
                rt.quick_alt_index = quick_default_alt_for_index(rt.quick_selected);
            });
            notify();
        }
        "delete" => {
            if with_settings(|settings| settings.confirm_delete) {
                let pending = read(|rt| rt.quick_pending_delete);
                if pending != Some(id) {
                    update(|rt| rt.quick_pending_delete = Some(id));
                    return;
                }
            }
            app_update(|app| app.quick_delete_item(id));
            let len = quick_count();
            update(|rt| {
                quick_clamp_selection(rt, len);
                rt.quick_pending_delete = None;
                rt.quick_alt_index = quick_default_alt_for_index(rt.quick_selected);
            });
            notify();
        }
        "default" => {
            paste_item_default(id);
            quick_hide();
        }
        "bitmap" | "path" | "ocr" | "rgb" | "hex" | "file_path" => {
            let variant = match mode {
                "path" => "image_path",
                other => other,
            };
            paste_variant(id, variant);
            quick_hide();
        }
        _ => {}
    }
}

pub fn quick_set_query(query: String) {
    let keyword = query.clone();
    update(|rt| {
        rt.quick_query = query;
        rt.quick_selected = 0;
        rt.quick_first_visible = 0;
        rt.quick_pending_delete = None;
    });
    app_update(|app| app.set_quick_keyword(&keyword));
    update(|rt| {
        rt.quick_alt_index = quick_reset_alt_index();
    });
    crate::runtime::sync_quick_hook_state();
    notify();
}

pub fn quick_push_char(character: char) {
    let mut query = read(|rt| rt.quick_query.clone());
    query.push(character);
    update(|rt| rt.quick_search_armed = true);
    quick_set_query(query);
}

pub fn quick_pop_char() {
    let mut query = read(|rt| rt.quick_query.clone());
    if query.pop().is_some() {
        quick_set_query(query);
    }
}

pub fn quick_clear_query() {
    quick_set_query(String::new());
}

pub fn quick_toggle_search() {
    update(|rt| rt.quick_search_armed = !rt.quick_search_armed);
    crate::runtime::sync_quick_hook_state();
    notify();
}

pub fn quick_toggle_type_filter(key: &str) {
    app_update(|app| app.quick_toggle_type_filter(key));
    let len = quick_count();
    update(|rt| {
        rt.quick_selected = 0;
        rt.quick_first_visible = 0;
        quick_clamp_selection(rt, len);
        rt.quick_alt_index = quick_default_alt_for_index(0);
        rt.quick_pending_delete = None;
    });
    notify();
}

fn quick_toggle_type_filter_slot(slot: usize) {
    let enabled = with_settings(|settings| settings.alt_shortcuts_enabled);
    if !enabled {
        return;
    }
    let keys = visible_type_keys();
    if let Some(key) = keys.get(slot) {
        quick_toggle_type_filter(key);
    }
}

pub fn handle_quick_key(key: clippi_core::platform::keyboard_hook::QuickKey) {
    use clippi_core::platform::keyboard_hook::QuickKey;
    if !read(|rt| rt.quick_open) {
        return;
    }
    match key {
        QuickKey::Previous => quick_move(-1),
        QuickKey::Next => quick_move(1),
        QuickKey::PreviousPage => quick_page(-1),
        QuickKey::NextPage => quick_page(1),
        QuickKey::PreviousAltMode => quick_cycle_alt(-1),
        QuickKey::NextAltMode => quick_cycle_alt(1),
        QuickKey::Paste => quick_paste_selected(),
        QuickKey::PastePlain => quick_paste_plain(),
        QuickKey::PasteAdvanced => quick_execute_advanced(),
        QuickKey::Close => {
            if read(|rt| rt.quick_query.is_empty()) {
                quick_hide();
            } else {
                quick_clear_query();
            }
        }
        QuickKey::Pick(slot) => {
            if quick_select_slot(slot).is_some() {
                quick_paste_selected();
            }
        }
        QuickKey::PickPlain(slot) => {
            if quick_select_slot(slot).is_some() {
                quick_paste_plain();
            }
        }
        QuickKey::ToggleTypeFilter(slot) => quick_toggle_type_filter_slot(slot),
        QuickKey::SearchToggle => quick_toggle_search(),
        QuickKey::Char(character) => quick_push_char(character),
        QuickKey::Backspace => quick_pop_char(),
    }
}

/// 热键监听器在键盘钩子不可用时注册的全局快速动作回退。
pub fn handle_quick_action(action: clippi_core::platform::hotkey::QuickAction) {
    use clippi_core::platform::hotkey::QuickAction;
    if !read(|rt| rt.quick_open) {
        return;
    }
    match action {
        QuickAction::Previous => quick_move(-1),
        QuickAction::Next => quick_move(1),
        QuickAction::PreviousPage => quick_page(-1),
        QuickAction::NextPage => quick_page(1),
        QuickAction::Paste => quick_paste_selected(),
        QuickAction::PasteShift => quick_paste_plain(),
        QuickAction::PasteCtrl => quick_execute_advanced(),
        QuickAction::Close => {
            if read(|rt| rt.quick_query.is_empty()) {
                quick_hide();
            } else {
                quick_clear_query();
            }
        }
        QuickAction::Pick(slot) => {
            if quick_select_slot(slot).is_some() {
                quick_paste_selected();
            }
        }
        QuickAction::PreviousAltMode => quick_cycle_alt(-1),
        QuickAction::NextAltMode => quick_cycle_alt(1),
    }
}

// ── 周期性维护 ────────────────────────────────────────────────────────────

/// 周期性维护：按设置到期检查并后台执行缓存/保留期清理与传输站过期清理。
/// 返回 true 表示界面状态发生变化，需要重绘。
pub fn poll_periodic_maintenance() -> bool {
    use clippi_core::core::cache_cleanup::{
        CleanupOptions, CleanupSyncScope, cache_cleanup_due, cleanup_marker_for_interval,
        retention_cleanup_due, run_cleanup_with_options, transfer_cleanup_due,
    };
    const RETRY_BACKOFF: Duration = Duration::from_secs(3600);

    let result = MAINTENANCE_RESULT
        .lock()
        .ok()
        .and_then(|mut slot| slot.take());
    if let Some(result) = result {
        MAINTENANCE_RUNNING.store(false, std::sync::atomic::Ordering::SeqCst);
        return apply_periodic_maintenance_result(result, RETRY_BACKOFF);
    }
    if MAINTENANCE_RUNNING.load(std::sync::atomic::Ordering::SeqCst) {
        return false;
    }
    if let Ok(retry) = MAINTENANCE_RETRY_AFTER.lock()
        && let Some(when) = *retry
        && std::time::Instant::now() < when
    {
        return false;
    }
    let today = chrono::Local::now().date_naive();
    let (cache_needed, retention_needed, transfer_needed) = with_app(|app| {
        let settings = &app.settings;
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
                app.transfer_available(),
                settings.transfer_retention_days,
                &settings.transfer_cleanup_last_date,
                today,
            ),
        )
    })
    .unwrap_or((false, false, false));
    if !cache_needed && !retention_needed && !transfer_needed {
        return false;
    }
    let daily_marker = today.format("%Y-%m-%d").to_string();
    if transfer_needed {
        app_update(|app| {
            app.queue_daily_transfer_cleanup();
            app.settings.transfer_cleanup_last_date = daily_marker.clone();
            app.settings.save();
        });
    }
    if !cache_needed && !retention_needed {
        return true;
    }
    let settings = with_settings(|settings| settings.clone());
    let options = CleanupOptions {
        clean_orphan_cache: cache_needed,
        clean_expired_tombstones: cache_needed,
        retention_days: (retention_needed && settings.retention_days > 0)
            .then_some(settings.retention_days),
        clean_stale_items: settings.cleanup_stale_items && cache_needed,
    };
    let scope = CleanupSyncScope {
        include_images: settings.sync_include_images,
        favorites_only: settings.sync_favorites_only,
        device_name: clippi_core::services::backends::local_folder::hostname(),
    };
    let db_path = settings.resolve_db_path();
    let cache_marker = cache_needed
        .then(|| cleanup_marker_for_interval(settings.cleanup_interval.as_str(), today));
    let retention_marker = retention_needed.then(|| daily_marker.clone());
    MAINTENANCE_RUNNING.store(true, std::sync::atomic::Ordering::SeqCst);
    std::thread::spawn(move || {
        let result = match clippi_core::core::db::Database::open_for_job(&db_path.to_string_lossy())
        {
            Ok(db) => PeriodicMaintenanceResult {
                stats: Some(run_cleanup_with_options(&db, &options, Some(&scope))),
                cache_marker,
                retention_marker,
                error: None,
            },
            Err(error) => PeriodicMaintenanceResult {
                stats: None,
                cache_marker,
                retention_marker,
                error: Some(error.to_string()),
            },
        };
        if let Ok(mut slot) = MAINTENANCE_RESULT.lock() {
            *slot = Some(result);
        }
    });
    false
}

fn apply_periodic_maintenance_result(
    result: PeriodicMaintenanceResult,
    retry_backoff: Duration,
) -> bool {
    let Some(stats) = result.stats else {
        log::error!(
            "periodic cleanup failed: {}",
            result.error.unwrap_or_default()
        );
        if let Ok(mut slot) = MAINTENANCE_RETRY_AFTER.lock() {
            *slot = Some(std::time::Instant::now() + retry_backoff);
        }
        return false;
    };
    let cache_ok = stats.scan_complete && stats.cache_remove_failed == 0;
    let retention_ok = !stats.retention_failed;
    let need_retry = (result.cache_marker.is_some() && !cache_ok)
        || (result.retention_marker.is_some() && !retention_ok);
    if let Ok(mut slot) = MAINTENANCE_RETRY_AFTER.lock() {
        *slot = need_retry.then(|| std::time::Instant::now() + retry_backoff);
    }
    for id in &stats.deleted_hotkey_item_ids {
        crate::runtime::unregister_item_hotkey(*id);
    }
    let items_changed = stats.expired_items > 0 || stats.stale_items > 0;
    let sync_dirty = stats.sync_dirty;
    let deleted_files = stats.deleted_file_paths.clone();
    app_update(|app| {
        if sync_dirty {
            app.sync_dirty
                .store(true, std::sync::atomic::Ordering::SeqCst);
        }
        if !deleted_files.is_empty() {
            app.clear_deleted_file_transfer_associations(deleted_files);
        }
        if cache_ok && let Some(marker) = result.cache_marker.clone() {
            app.settings.cleanup_last_date = marker;
        }
        if retention_ok && let Some(marker) = result.retention_marker.clone() {
            app.settings.retention_cleanup_last_date = marker;
        }
        app.settings.save();
        if items_changed {
            app.reload_items();
        }
    });
    if items_changed {
        update(|rt| rt.sync_selection());
    }
    if !stats.is_empty() || need_retry {
        log::info!(
            "periodic cleanup: {} orphan images, {} unreferenced icons, {} expired tombstones, {} expired items, {} stale items ({} removal failures; complete: {})",
            stats.orphan_images,
            stats.unreferenced_icons,
            stats.expired_tombstones,
            stats.expired_items,
            stats.stale_items,
            stats.cache_remove_failed,
            stats.scan_complete,
        );
    }
    items_changed || !stats.is_empty() || need_retry
}

// ── 更新检查 / 下载 / 安装 ────────────────────────────────────────────────

fn update_phase_busy(phase: &clippi_core::services::update::UpdatePhase) -> bool {
    use clippi_core::services::update::UpdatePhase;
    matches!(
        phase,
        UpdatePhase::Checking
            | UpdatePhase::UpdateAvailable
            | UpdatePhase::Downloading { .. }
            | UpdatePhase::Verifying
            | UpdatePhase::Installing
            | UpdatePhase::ReadyToRestart
    )
}

fn spawn_update_check(manual: bool) {
    use clippi_core::services::update::{UpdateChannel, UpdateChecker, UpdatePhase, repo_slug};
    use std::sync::atomic::Ordering;
    if UPDATE_CHECK_RUNNING
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return;
    }
    let channel = with_settings(|settings| UpdateChannel::from_setting(&settings.update_channel));
    let _ = app_update(|app| {
        app.settings.update_last_check_at = chrono::Utc::now().to_rfc3339();
        app.settings.save();
    });
    if manual {
        update(|rt| rt.update_phase = UpdatePhase::Checking);
    }
    std::thread::spawn(move || {
        let Some((owner, repo)) = repo_slug() else {
            if let Ok(mut slot) = UPDATE_PHASE.lock() {
                *slot = Some(UpdatePhase::UpToDate);
            }
            UPDATE_CHECK_RUNNING.store(false, Ordering::Release);
            return;
        };
        let checker = UpdateChecker::new(env!("CLIPPI_APP_VERSION"), owner, repo);
        match checker.check_full(channel) {
            Ok(Some(info)) => {
                if let Ok(mut slot) = UPDATE_INFO.lock() {
                    *slot = Some(info);
                }
                if let Ok(mut slot) = UPDATE_PHASE.lock() {
                    *slot = Some(UpdatePhase::UpdateAvailable);
                }
            }
            Ok(None) => {
                if let Ok(mut slot) = UPDATE_PHASE.lock() {
                    *slot = Some(UpdatePhase::UpToDate);
                }
            }
            Err(error) => {
                log::warn!(
                    "update check failed ({:?}): {}",
                    error.kind(),
                    error.detail()
                );
                if (manual || !error.is_network_failure())
                    && let Ok(mut slot) = UPDATE_PHASE.lock()
                {
                    *slot = Some(UpdatePhase::Error(error.user_message()));
                }
            }
        }
        UPDATE_CHECK_RUNNING.store(false, Ordering::Release);
    });
}

pub fn check_update_manual() {
    if let Some(phase) = read(|rt| Some(rt.update_phase.clone()))
        && (update_phase_busy(&phase)
            || UPDATE_CHECK_RUNNING.load(std::sync::atomic::Ordering::Acquire))
    {
        return;
    }
    spawn_update_check(true);
}

/// 每 24 小时后台检查一次；自动检查开关关闭或正在更新时不触发。
pub fn maybe_scheduled_update_check() {
    use std::sync::atomic::Ordering;
    let due = with_settings(|settings| {
        settings.auto_check_updates
            && clippi_core::services::update::scheduled_update_check_due(
                &settings.update_last_check_at,
                chrono::Utc::now(),
            )
    });
    if !due || UPDATE_CHECK_RUNNING.load(Ordering::Acquire) {
        return;
    }
    let phase = read(|rt| rt.update_phase.clone());
    if update_phase_busy(&phase) {
        return;
    }
    spawn_update_check(false);
}

pub fn start_update_download() {
    use clippi_core::services::update::{UpdateChannel, UpdatePhase};
    let phase = read(|rt| rt.update_phase.clone());
    if update_phase_busy(&phase) || read(|rt| rt.update_available.is_none()) {
        return;
    }
    let channel = with_settings(|settings| UpdateChannel::from_setting(&settings.update_channel));
    update(|rt| rt.update_phase = UpdatePhase::Checking);
    std::thread::spawn(move || {
        let result = clippi_core::services::updater::download_latest_and_prepare(
            channel,
            |phase| {
                if let Ok(mut slot) = UPDATE_PHASE.lock() {
                    *slot = Some(phase);
                }
            },
            |info| {
                if let Ok(mut slot) = UPDATE_INFO.lock() {
                    *slot = Some(info);
                }
            },
        );
        if let Err(error) = result {
            log::error!("update download/prepare failed: {error}");
            if let Ok(mut slot) = UPDATE_PHASE.lock() {
                *slot = Some(UpdatePhase::Error(
                    clippi_core::services::update::summarize_update_error(&error),
                ));
            }
        }
    });
}

pub fn restart_to_update() {
    use clippi_core::services::update::UpdatePhase;
    let Some(info) = read(|rt| rt.update_available.clone()) else {
        return;
    };
    update(|rt| rt.update_phase = UpdatePhase::Installing);
    std::thread::spawn(move || {
        let result = clippi_core::services::updater::launch_prepared_update(&info, 0);
        if let Ok(mut slot) = UPDATE_RESTART_RESULT.lock() {
            *slot = Some(result);
        }
    });
}

pub fn open_update_releases_page() {
    if let Some(url) = clippi_core::services::update::releases_page_url() {
        std::thread::spawn(move || {
            clippi_core::services::update::open_releases_page(&url);
        });
    }
}

pub fn poll_update() {
    use clippi_core::services::update::{UpdateErrorKind, UpdatePhase};
    let info = UPDATE_INFO.lock().ok().and_then(|mut slot| slot.take());
    if let Some(info) = info {
        update(|rt| rt.update_available = Some(info));
        crate::runtime::set_tray_update_available(true);
    }
    let phase = UPDATE_PHASE.lock().ok().and_then(|mut slot| slot.take());
    if let Some(phase) = phase {
        if phase == UpdatePhase::UpToDate {
            update(|rt| rt.update_available = None);
            crate::runtime::set_tray_update_available(false);
        }
        update(|rt| rt.update_phase = phase);
    }
    let installing = read(|rt| rt.update_phase == UpdatePhase::Installing);
    let restart = if installing {
        UPDATE_RESTART_RESULT
            .lock()
            .ok()
            .and_then(|mut slot| slot.take())
    } else {
        None
    };
    if let Some(result) = restart {
        match result {
            Ok(()) => {
                log::info!("update installer launched; quitting");
                nsh_core::element::desktop::quit();
            }
            Err(error) => {
                log::error!("failed to launch prepared update: {error}");
                let message =
                    clippi_core::services::update::user_message_for_kind(UpdateErrorKind::Launch);
                update(|rt| rt.update_phase = UpdatePhase::Error(message));
            }
        }
    }
    maybe_scheduled_update_check();
}

// ── 传输站 ────────────────────────────────────────────────────────────────

pub fn open_transfer() {
    let activated = app_update(|app| {
        if app.transfer_filter_active {
            true
        } else {
            app.toggle_transfer_filter()
        }
    })
    .unwrap_or(false);
    if !activated {
        notify();
        return;
    }
    update(|rt| {
        rt.route = Route::Transfer;
        rt.preview_id = None;
        rt.tag_panel_open = false;
        rt.tag_edit = None;
        rt.type_config_open = false;
        rt.transfer_selected.clear();
    });
    sync_route(Route::Transfer);
}

pub fn close_transfer() {
    app_update(|app| {
        if app.transfer_filter_active {
            app.toggle_transfer_filter();
        }
    });
    update(|rt| {
        rt.route = Route::Main;
        rt.transfer_selected.clear();
    });
    sync_route(Route::Main);
}

pub fn toggle_transfer_station() {
    let mut changed = false;
    app_update(|app| {
        if app.settings.transfer_station_enabled && app.transfer_busy {
            app.toast_message = Some(I18nKey::TransferBusy.text().into());
            return;
        }
        if !app.settings.transfer_station_enabled
            && !app
                .settings
                .sync_backends
                .iter()
                .any(|backend| backend.enabled)
        {
            app.toast_message = Some(I18nKey::TransferNoBackend.text().into());
            return;
        }
        app.settings.transfer_station_enabled = !app.settings.transfer_station_enabled;
        if app.settings.transfer_station_enabled
            && !app
                .settings
                .sync_backends
                .iter()
                .any(|backend| backend.enabled && backend.id == app.settings.transfer_backend_id)
        {
            app.settings.transfer_backend_id = app
                .settings
                .sync_backends
                .iter()
                .find(|backend| backend.enabled)
                .map(|backend| backend.id.clone())
                .unwrap_or_default();
        }
        if !app.settings.transfer_station_enabled {
            app.transfer_filter_active = false;
            app.pending_transfer_commands.clear();
            app.pending_transfer_downloads.clear();
            app.pending_transfer_uploads.clear();
        }
        app.settings.save();
        changed = true;
    });
    if changed {
        crate::runtime::reload_transfer_service();
        update(|rt| {
            rt.transfer_selected.clear();
            if rt.route == Route::Transfer {
                rt.route = Route::Main;
                sync_route(Route::Main);
            }
        });
    }
    notify();
}

pub fn set_transfer_retention_days(days: u32) {
    app_update(|app| {
        app.settings.transfer_retention_days = days;
        app.settings.save();
    });
    notify();
}

pub fn set_transfer_backend(id: &str) {
    let mut changed = false;
    app_update(|app| {
        if app.transfer_busy && app.settings.transfer_backend_id != id {
            app.toast_message = Some(I18nKey::TransferBusy.text().into());
            return;
        }
        if app
            .settings
            .sync_backends
            .iter()
            .any(|backend| backend.enabled && backend.id == id)
        {
            app.settings.transfer_backend_id = id.to_string();
            app.transfer_entries.clear();
            app.pending_transfer_downloads.clear();
            app.pending_transfer_uploads.clear();
            if app.transfer_filter_active {
                app.pending_transfer_commands
                    .push_back(clippi_core::services::transfer_station::TransferCommand::Refresh);
            }
            app.settings.save();
            changed = true;
        }
    });
    if changed {
        crate::runtime::reload_transfer_service();
        update(|rt| rt.transfer_selected.clear());
    }
    notify();
}

pub fn transfer_toggle_selected(hash: &str) {
    update(|rt| toggle_transfer_hash(&mut rt.transfer_selected, hash));
}

pub fn transfer_select_all() {
    let hashes: Vec<String> = with_app(|app| {
        app.transfer_entries
            .iter()
            .map(|entry| entry.entry.hash.clone())
            .collect()
    })
    .unwrap_or_default();
    update(|rt| {
        if !hashes.is_empty() && rt.transfer_selected.len() == hashes.len() {
            rt.transfer_selected.clear();
        } else {
            rt.transfer_selected = hashes;
        }
    });
}

pub fn transfer_request_delete_selected() {
    let hashes = read(|rt| rt.transfer_selected.clone());
    if hashes.is_empty() {
        return;
    }
    update(|rt| {
        rt.confirm = Some(ConfirmState {
            kind: ConfirmKind::DeleteTransferBatch(hashes),
            step: 1,
            ready: true,
            token: 0,
            hold_until: None,
        });
    });
}

pub fn prune_transfer_selection() {
    let existing: std::collections::HashSet<String> = with_app(|app| {
        app.transfer_entries
            .iter()
            .map(|entry| entry.entry.hash.clone())
            .collect()
    })
    .unwrap_or_default();
    update(|rt| {
        rt.transfer_selected.retain(|hash| existing.contains(hash));
    });
}

pub fn transfer_download(hash: &str) {
    app_update(|app| app.download_transfer_entry(hash));
    notify();
}

pub fn transfer_open_location(path: &str) {
    with_app(|app| app.open_transfer_location(path));
}

pub fn transfer_set_pinned(hash: &str, pinned: bool) {
    app_update(|app| app.set_transfer_entry_pinned(hash, pinned));
    notify();
}

pub fn transfer_request_delete(index: u64) {
    update(|rt| {
        rt.confirm = Some(ConfirmState {
            kind: ConfirmKind::DeleteTransfer(index),
            step: 1,
            ready: true,
            token: 0,
            hold_until: None,
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use clippi_core::core::types::{HotkeyPasteFormat, RichData};

    fn text_item(text: &str) -> ClipboardItem {
        ClipboardItem::new_text(1, text, ContentType::PlainText, None, None)
    }

    #[test]
    fn item_context_classifies_rich_and_link_text() {
        let mut item = text_item("hello");
        item.meta_type = "html".to_owned();
        let rich = RichData {
            html: Some("<b>hello</b>".to_owned()),
            has_links: Some(true),
            ..RichData::default()
        };
        item.rich_data = rich.to_json();
        item.custom_hotkey = "Ctrl+Alt+1".to_owned();
        let context = item_context_with(&item, false);
        assert!(context.is_rich_text);
        assert!(context.opens_in_editor);
        assert!(context.has_hotkey);
        assert!(context.has_links);
        assert!(!context.is_image);
        assert!(!context.is_file);
        assert!(!context.is_color);
        assert!(!context.transfer_enabled);
    }

    #[test]
    fn item_context_marks_colors_and_transfer_files() {
        let mut color = text_item("#ff0000");
        color.meta_type = "color".to_owned();
        let context = item_context_with(&color, false);
        assert!(context.is_color);
        assert!(context.is_hex);
        assert!(context.opens_in_editor);

        let mut file = text_item("");
        file.content_type = ContentType::File;
        let data = FileData {
            remote_hash: "abc".to_owned(),
            ..FileData::default()
        };
        file.file_data = data.to_json();
        let context = item_context_with(&file, true);
        assert!(context.is_file);
        assert!(context.is_transfer);
        assert!(context.transfer_enabled);
        assert!(!context.opens_in_editor);
    }

    #[test]
    fn hotkey_formats_follow_item_type() {
        let mut image = text_item("");
        image.content_type = ContentType::Image;
        image.image_path = "/tmp/a.png".to_owned();
        let formats = hotkey_formats_for_item(&image);
        assert!(formats.contains(&HotkeyPasteFormat::ImageBitmap));
        assert!(formats.contains(&HotkeyPasteFormat::ImagePath));
        assert!(formats.contains(&HotkeyPasteFormat::OcrText));

        let mut color = text_item("#fff");
        color.meta_type = "color".to_owned();
        let formats = hotkey_formats_for_item(&color);
        assert!(formats.contains(&HotkeyPasteFormat::Rgb));
        assert!(formats.contains(&HotkeyPasteFormat::Hex));
        assert!(!formats.contains(&HotkeyPasteFormat::PlainText));
    }

    #[test]
    fn hotkey_format_round_trips_json_and_bare_names() {
        let json = serde_json::to_string(&HotkeyPasteFormat::PlainText).unwrap();
        assert_eq!(parse_hotkey_format(&json), HotkeyPasteFormat::PlainText);
        assert_eq!(
            parse_hotkey_format("ImagePath"),
            HotkeyPasteFormat::ImagePath
        );
        assert_eq!(parse_hotkey_format(""), HotkeyPasteFormat::Default);
        assert_eq!(parse_hotkey_format("unknown"), HotkeyPasteFormat::Default);
    }

    #[test]
    fn emoji_categories_cover_all_kinds() {
        assert_eq!(emoji_category_labels(0).len(), 10);
        assert_eq!(
            emoji_category_labels(1).len(),
            1 + clippi_core::core::kaomoji::CATEGORIES.len()
        );
        assert_eq!(
            emoji_category_labels(2).len(),
            1 + clippi_core::core::symbols::CATEGORIES.len()
        );
        assert_eq!(emoji_category_labels(0)[0], I18nKey::EmojiRecent);
    }

    #[test]
    fn emoji_items_split_recent_and_unicode_groups() {
        let (empty, recent) = build_emoji_items(0, 0, "", &[]);
        assert!(empty.is_empty());
        assert_eq!(recent, 0);

        let (items, recent) = build_emoji_items(0, 1, "", &["😂".to_owned()]);
        assert_eq!(recent, 1);
        assert_eq!(items[0].text, "😂");
        assert!(
            items
                .iter()
                .any(|cell| cell.text == "👋" || cell.text == "😀")
        );

        let (recent_only, recent) =
            build_emoji_items(0, 0, "", &["😂".to_owned(), "👋".to_owned()]);
        assert_eq!(recent, 2);
        assert_eq!(recent_only.len(), 2);
        assert_eq!(recent_only[0].text, "😂");

        let (people, _) = build_emoji_items(0, 2, "", &[]);
        assert!(people.iter().any(|cell| cell.text == "👋"));
        assert!(!people.iter().any(|cell| cell.text == "😂"));
    }

    #[test]
    fn emoji_search_spans_categories_and_kinds() {
        let (joy, recent) = build_emoji_items(0, 3, "joy", &[]);
        assert_eq!(recent, 0);
        assert!(joy.iter().any(|cell| cell.text == "😂"));

        let kaomoji = "(╯°□°)╯︵ ┻━┻";
        let (recent_kaomoji, recent) = build_emoji_items(1, 0, "", &[kaomoji.to_owned()]);
        assert_eq!(recent, 1);
        assert_eq!(recent_kaomoji[0].text, kaomoji);

        let (symbols, _) = build_emoji_items(2, 1, "", &[]);
        assert_eq!(symbols.first().map(|cell| cell.text.as_str()), Some("✓"));
    }

    #[test]
    fn emoji_vertical_navigation_uses_recent_row() {
        assert_eq!(emoji_vertical_target(0, true, 0, 1, "", 3, 50), 3);
        assert_eq!(emoji_vertical_target(3, false, 0, 1, "", 3, 50), 0);
        assert_eq!(emoji_vertical_target(3, true, 0, 1, "", 3, 50), 11);
        assert_eq!(emoji_vertical_target(11, false, 0, 1, "", 3, 50), 3);
        assert_eq!(emoji_vertical_target(0, true, 0, 0, "", 3, 50), 8);
        assert_eq!(emoji_vertical_target(0, true, 0, 1, "joy", 3, 50), 8);
    }

    #[test]
    fn transfer_selection_toggles_hashes() {
        let mut selected = Vec::new();
        toggle_transfer_hash(&mut selected, "a");
        toggle_transfer_hash(&mut selected, "b");
        assert_eq!(selected, vec!["a".to_owned(), "b".to_owned()]);
        toggle_transfer_hash(&mut selected, "a");
        assert_eq!(selected, vec!["b".to_owned()]);
    }

    #[test]
    fn config_sync_errors_map_to_registered_messages() {
        use clippi_core::core::config_sync::ConfigSyncError;
        assert_eq!(
            config_sync_error_text(&ConfigSyncError::RemoteNotFound),
            I18nKey::ConfigSyncToastNotFound.text()
        );
        assert_eq!(
            config_sync_error_text(&ConfigSyncError::Transport("boom".into())),
            I18nKey::ConfigSyncToastTransport.fmt(&["boom"])
        );
        assert_eq!(
            config_sync_error_text(&ConfigSyncError::UnsupportedVersion(9)),
            I18nKey::ConfigSyncToastUnsupportedVersion.fmt(&["9"])
        );
        assert_eq!(
            config_sync_error_text(&ConfigSyncError::InvalidSnapshot("bad".into())),
            I18nKey::ConfigSyncToastInvalidSnapshot.fmt(&["bad"])
        );
    }

    #[test]
    fn drag_threshold_requires_pointer_travel() {
        assert!(!drag_threshold_exceeded(10.0, 10.0, 15.0, 14.0));
        assert!(drag_threshold_exceeded(10.0, 10.0, 20.0, 10.0));
        assert!(drag_threshold_exceeded(10.0, 10.0, 10.0, 0.0));
    }

    #[test]
    fn quick_window_selection_clamps_and_pages() {
        assert_eq!(clamp_quick_window(7, 0, 20), (7, 3));
        assert_eq!(clamp_quick_window(2, 4, 20), (2, 2));
        assert_eq!(clamp_quick_window(99, 0, 20), (19, 15));
        assert_eq!(clamp_quick_window(0, 0, 0), (0, 0));
        assert_eq!(quick_page_target(1, 12, 1), (6, 5));
        assert_eq!(quick_page_target(6, 12, -1), (1, 0));
        assert_eq!(quick_page_target(10, 12, 1), (10, 10));
    }

    #[test]
    fn quick_alt_modes_follow_item_type_and_append_actions() {
        let text = text_item("hello");
        assert_eq!(
            quick_alt_modes(&text, "bitmap"),
            (vec!["default", "favorite", "delete"], 0)
        );

        let mut image = text_item("");
        image.content_type = ContentType::Image;
        assert_eq!(
            quick_alt_modes(&image, "bitmap"),
            (vec!["bitmap", "path", "ocr", "favorite", "delete"], 0)
        );
        assert_eq!(quick_alt_modes(&image, "path").1, 1);
        assert_eq!(quick_alt_modes(&image, "unknown").1, 0);

        let mut file = text_item("");
        file.content_type = ContentType::File;
        let mut data = FileData::default();
        data.files.push(clippi_core::core::types::FileInfo {
            name: "a.txt".to_owned(),
            path: "/tmp/a.txt".to_owned(),
            is_dir: false,
        });
        file.file_data = data.to_json();
        assert_eq!(
            quick_alt_modes(&file, "bitmap"),
            (vec!["file_path", "favorite", "delete"], 0)
        );

        let mut hex = text_item("#ff0000");
        hex.meta_type = "color".to_owned();
        assert_eq!(
            quick_alt_modes(&hex, "bitmap"),
            (vec!["rgb", "favorite", "delete"], 0)
        );
        let mut rgb = text_item("rgb(255, 0, 0)");
        rgb.meta_type = "color".to_owned();
        assert_eq!(
            quick_alt_modes(&rgb, "bitmap"),
            (vec!["hex", "favorite", "delete"], 0)
        );
    }
}
