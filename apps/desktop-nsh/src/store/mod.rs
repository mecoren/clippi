//! 壳层状态：共享 `AppState` 放在线程本地，UI 状态放在一个全局 NSH 信号里。
//! 当前版本任何 UI 变更都会刷新界面；第三阶段再按页面拆分订阅。

use clippi_core::core::emoji::{EmojiEntry, emojis, extra_entries};
use clippi_core::core::i18n::set_language as set_i18n_language;
use clippi_core::core::settings::AppSettings;
use clippi_core::core::types::{ClipboardItem, DisplayKind};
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

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ConfirmKind {
    DeleteItem(i64),
    ClearData,
    DeleteTransfer(u64),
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
}

#[derive(Clone)]
pub struct EmojiCell {
    pub text: String,
    pub label: String,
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
    pub emoji_tab: usize,
    pub emoji_query: String,
    pub emoji_items: Vec<EmojiCell>,
    pub confirm: Option<ConfirmState>,
    confirm_token: u64,
    pub load_error: Option<String>,
    pub show_only_favorites: bool,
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
            emoji_tab: 0,
            emoji_query: String::new(),
            emoji_items: Vec::new(),
            confirm: None,
            confirm_token: 0,
            load_error: None,
            show_only_favorites: false,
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
        let query = self.emoji_query.trim().to_lowercase();
        let (recent, data): (Vec<String>, &[EmojiEntry]) = match self.emoji_tab {
            1 => (
                with_settings(|s| s.recent_kaomojis.clone()),
                extra_entries(true),
            ),
            2 => (
                with_settings(|s| s.recent_symbols.clone()),
                extra_entries(false),
            ),
            _ => (with_settings(|s| s.recent_emojis.clone()), emojis()),
        };
        let mut items = Vec::new();
        if query.is_empty() {
            for text in recent.iter().take(24) {
                let label = data
                    .iter()
                    .find(|entry| entry.text == *text)
                    .map(|entry| entry.label().to_owned())
                    .unwrap_or_default();
                items.push(EmojiCell {
                    text: text.clone(),
                    label,
                });
            }
        }
        for entry in data {
            if !query.is_empty() && !entry.matches(&query) {
                continue;
            }
            if items.iter().any(|cell| cell.text == entry.text) {
                continue;
            }
            items.push(EmojiCell {
                text: entry.text.clone(),
                label: entry.label().to_owned(),
            });
            if items.len() >= 336 {
                break;
            }
        }
        self.emoji_items = items;
    }
}

pub fn item_at(index: usize) -> Option<ClipboardItem> {
    with_app(|app| app.items.get(index).cloned()).flatten()
}

pub fn item_count() -> usize {
    with_app(|app| app.items.len()).unwrap_or(0)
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
    update(|rt| {
        rt.route = route;
        rt.preview_id = None;
        rt.confirm = None;
    });
    sync_route(route);
}

pub fn open_settings(tab: usize) {
    update(|rt| {
        rt.route = Route::Settings;
        rt.settings_tab = tab;
        rt.preview_id = None;
    });
    sync_route(Route::Settings);
}

pub fn set_search(keyword: String) {
    app_update(|app| app.set_keyword(&keyword));
    update(|rt| {
        rt.search = keyword;
        rt.preview_id = None;
        rt.sync_selection();
    });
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
    app_update(|app| app.copy_item(id, false));
}

pub fn paste_item(id: i64, plain: bool) {
    app_update(|app| app.paste_item(id, plain));
}

pub fn toggle_favorite(id: i64) {
    app_update(|app| app.toggle_favorite(id));
    notify();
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

fn arm_hold(token: u64) {
    set_timeout(Duration::from_secs(HOLD_SECONDS), move || {
        update(|rt| {
            if rt.confirm_token == token
                && let Some(confirm) = rt.confirm.as_mut()
            {
                confirm.ready = true;
            }
        });
    });
}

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
        arm_hold(token);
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
            .map(|confirm| (confirm.kind, confirm.step, confirm.ready))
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
                    arm_hold(token);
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
    }
}

pub fn confirm_cancel() {
    update(|rt| {
        rt.confirm = None;
        rt.confirm_token += 1;
    });
}

// ── 预览 ──────────────────────────────────────────────────────────────────

pub fn open_preview(id: i64) {
    update(|rt| rt.preview_id = Some(id));
}

pub fn close_preview() {
    update(|rt| rt.preview_id = None);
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
        });
        rt.route = Route::Edit;
        rt.preview_id = None;
    });
    sync_route(Route::Edit);
}

pub fn open_new_item() {
    update(|rt| {
        rt.editor = Some(EditorState {
            id: None,
            text: String::new(),
            kind: "plain_text".to_owned(),
        });
        rt.route = Route::Edit;
        rt.preview_id = None;
    });
    sync_route(Route::Edit);
}

pub fn editor_set_text(text: String) {
    update(|rt| {
        if let Some(editor) = rt.editor.as_mut() {
            editor.text = text;
        }
    });
}

pub fn editor_set_kind(kind: &str) {
    update(|rt| {
        if let Some(editor) = rt.editor.as_mut() {
            editor.kind = kind.to_owned();
        }
    });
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
            rt.route = Route::Main;
            rt.sync_selection();
        }
    });
    if saved {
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
        rt.route = Route::Main;
    });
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
        rt.emoji_tab = tab;
        rt.emoji_query.clear();
        rt.refresh_emoji();
    });
}

pub fn emoji_set_query(query: String) {
    update(|rt| {
        rt.emoji_query = query;
        rt.refresh_emoji();
    });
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

pub fn clear_toast() {
    app_update(|app| app.clear_toast());
    notify();
}

pub fn recheck_update() {
    app_update(|app| app.show_toast("Update check is handled by the background runtime."));
    notify();
}

// ── 传输站 ────────────────────────────────────────────────────────────────

pub fn open_transfer() {
    app_update(|app| {
        if !app.transfer_filter_active {
            app.toggle_transfer_filter();
        }
    });
    update(|rt| {
        rt.route = Route::Transfer;
        rt.preview_id = None;
    });
    sync_route(Route::Transfer);
}

pub fn close_transfer() {
    app_update(|app| {
        if app.transfer_filter_active {
            app.toggle_transfer_filter();
        }
    });
    update(|rt| rt.route = Route::Main);
    sync_route(Route::Main);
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
