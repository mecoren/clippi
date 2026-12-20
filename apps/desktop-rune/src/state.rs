//! 根状态：共享应用数据（[`AppState`]）+ 界面状态。
//!
//! 数据、设置、数据库、平台能力都由 `clippi-core` 提供，与 gpui 壳共用同一份实现；
//! 本壳只持有界面状态（路由、选中 / 悬停、搜索输入缓冲、提示、缩略图缓存、主题解析结果）。

use std::collections::{HashMap, HashSet, VecDeque};
use std::time::Duration;

use clippi_core::core::i18n_keys::I18nKey;
use clippi_core::core::settings::AppSettings;
use clippi_core::core::types::{ClipboardItem, ContentType, RichData};
use clippi_core::state::app::AppState;
use rune::{AppHandle, ImageCache, Key, KeyEvent, Mods, TextEdit, Tx, Waker};

use crate::actions::{self, Action, CardClickAction, CardModifier, MenuEntry};
use crate::theme::{self, Palette, Typography};

/// 搜索去抖（与 gpui 壳 `SEARCH_DEBOUNCE_MS` 一致）。
pub const SEARCH_DEBOUNCE_MS: u64 = 150;
/// 提示默认停留秒数（gpui 壳 `TOAST_DURATION` 3s）。
pub const TOAST_SECONDS: f64 = 3.0;
/// 卡片缩略图缓存上限。
const THUMB_CACHE_CAP: usize = 64;
/// 每帧最多为列表里的前 N 条图片条目请求缩略图（首屏 + 一屏余量）。
const THUMB_PREFETCH_ROWS: usize = 24;

/// 主窗口里当前展示的视图（设置 / 编辑 / Emoji 都在主窗口内切换，不是独立窗口）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum View {
    #[default]
    Clipboard,
    Settings,
    Edit,
    Emoji,
    /// 快速粘贴模式（在同一窗口内以紧凑布局呈现；由快速热键 / Win+V 接管唤起）。
    Quick,
    /// 设计令牌预览页（仅无头场景 `gallery` 使用；真实应用不会切到这里）。
    Gallery,
}

/// 当前生效的主题（由设置解析并缓存；设置或系统外观变化后调用 [`State::refresh_theme`]）。
#[derive(Clone, Copy, Debug)]
pub struct ThemeState {
    pub dark: bool,
    pub palette: Palette,
    pub typography: Typography,
    /// 字号缩放（0.8–1.6），版面里的固定尺寸需要跟着缩放时乘它。
    pub scale: f32,
}

impl ThemeState {
    pub fn resolve(settings: &AppSettings) -> Self {
        let system_dark = clippi_core::core::settings::is_system_dark_mode();
        let system_accent = if settings.theme_color == "system" {
            clippi_core::platform::accent::read_system_accent()
        } else {
            None
        };
        let palette = theme::resolve_palette(settings, system_dark, system_accent);
        let scale = theme::font_scale(settings);
        ThemeState {
            dark: palette.dark,
            palette,
            typography: Typography::for_scale(scale),
            scale,
        }
    }
}

/// 底部提示条（信息 / 警告；到期由 [`poll`] 清除）。
#[derive(Clone, Debug, PartialEq)]
pub struct Toast {
    pub message: String,
    pub warning: bool,
    /// `poll` 第一次看到它时按当前时钟填上到期时刻。
    pub expires_at: Option<f64>,
}

/// 主窗口界面状态（阶段 2：搜索缓冲、选中 / 悬停；后续阶段在此扩展面板与编辑态）。
pub struct UiState {
    /// 搜索框的输入缓冲（即时回显；去抖后才写入 `app.filters.keyword`）。
    pub search: TextEdit,
    /// 已写入应用状态的关键字（用于判断输入缓冲是否变化）。
    pub search_applied: String,
    /// 去抖截止时刻（`poll` 的秒）。
    pub search_due: Option<f64>,
    /// 当前选中的条目 id（有序：多选时序号即角标顺序）。
    pub selected_ids: Vec<i64>,
    /// Shift 区间选择的锚点。
    pub anchor_id: Option<i64>,
    /// 当前悬停的条目 id。
    pub hovered_id: Option<i64>,
    /// 当前打开的面板（右键菜单 / 确认弹窗 / 标签选择器 / 标签筛选 / 类型配置 / 备注编辑）。
    pub panel: Option<Panel>,
    /// 确认弹窗冷静期剩余秒数（`poll` 更新；0 = 可确认）。
    pub hold_left: u32,
    /// 标签面板 / 标签选择器的输入缓冲。
    pub tag_query: TextEdit,
    /// 传输站视图里选中的条目（按哈希）。
    pub transfer_selected: Vec<String>,
    /// 设置页当前标签（0 通用 / 1 剪贴板 / 2 快捷键 / 3 数据 / 4 同步 / 5 版本）。
    pub settings_tab: usize,
    /// 版本页打开的单条更新日志详情（版本号）。
    pub changelog_detail: Option<String>,
    /// 本地备份 / 恢复用的路径输入。
    pub backup_path: TextEdit,
    /// 清空数据的三个「包含」选项。
    pub clear_include_favorites: bool,
    pub clear_include_tagged: bool,
    pub clear_include_noted: bool,
    /// 编辑面板会话（打开编辑 / 新建条目时存在）。
    pub edit: Option<EditSession>,
    /// Emoji 面板状态。
    pub emoji: EmojiState,
    /// 预览浮层的目标条目 id。
    pub preview_id: Option<i64>,
    /// 预览图片缩放（0.25–8×）。
    pub preview_zoom: f32,
}

/// 编辑面板会话：输入框、类型、查找替换条。
pub struct EditSession {
    pub id: i64,
    pub is_new: bool,
    pub session: u64,
    pub text: TextEdit,
    pub editor_type: String,
    pub find: TextEdit,
    pub replace: TextEdit,
    pub find_open: bool,
    pub type_open: bool,
}

/// Emoji 面板：三个标签页、分类、搜索、选中项。
pub struct EmojiState {
    /// 0 = Emoji，1 = 颜文字，2 = 符号。
    pub tab: u8,
    /// 分类索引（0 = 最近使用，1.. = 该页分类）。
    pub category: usize,
    pub query: TextEdit,
    pub selected: usize,
    /// 上一次渲染时的窗口宽度（计算列数用；`Cell` 让只读渲染也能刷新）。
    pub last_width: std::cell::Cell<f32>,
    /// 上一次应用搜索词时的文本（`poll` 用它判断输入变化并重置选中）。
    pub applied: String,
}

impl Default for EmojiState {
    fn default() -> Self {
        EmojiState {
            tab: 0,
            category: 1,
            query: TextEdit::new(""),
            selected: 0,
            last_width: std::cell::Cell::new(324.0),
            applied: String::new(),
        }
    }
}

/// 确认弹窗里的动作（阶段 3：删除；阶段 6 起扩展清空数据 / 恢复备份等）。
#[derive(Clone, Debug, PartialEq)]
pub enum ConfirmAction {
    Delete {
        ids: Vec<i64>,
    },
    DeleteTransfer {
        hashes: Vec<String>,
    },
    /// 清空剪贴板历史（两步确认；`step` 1 → 2）。
    ClearData {
        step: u8,
    },
    /// 从本地备份恢复（两步确认；`step` 1 → 2）。
    RestoreBackup {
        path: String,
        step: u8,
    },
}

/// 确认弹窗（冷静期 `hold_seconds > 0` 时倒计时走完前确认钮禁用）。
#[derive(Clone, Debug)]
pub struct Confirm {
    pub title: String,
    pub message: String,
    pub confirm_label: String,
    pub danger: bool,
    /// 冷静期秒数（0 = 无冷静期）。
    pub hold_seconds: u32,
    /// `poll` 第一次看到它时按当前时钟填上起始时刻。
    pub started_at: Option<f64>,
    pub action: ConfirmAction,
}

/// 当前打开的面板。
#[derive(Clone, Debug)]
pub enum Panel {
    /// 右键菜单 / 清洗菜单：`target` 是单条动作的目标条目（批量菜单为 `None`）。
    Menu {
        items: Vec<MenuEntry>,
        x: f32,
        y: f32,
        target: Option<i64>,
    },
    /// 卡片内联备注编辑。
    NoteEdit { id: i64, text: Box<TextEdit> },
    /// 标签选择器（单条 / 批量）。
    TagPicker { batch: bool },
    /// 标签筛选面板。
    TagPanel,
    /// 类型筛选配置面板。
    TypeConfig,
    /// 确认弹窗。
    Confirm(Confirm),
}

impl UiState {
    fn new() -> Self {
        UiState {
            search: TextEdit::new(""),
            search_applied: String::new(),
            search_due: None,
            selected_ids: Vec::new(),
            anchor_id: None,
            hovered_id: None,
            panel: None,
            hold_left: 0,
            tag_query: TextEdit::new(""),
            transfer_selected: Vec::new(),
            settings_tab: 0,
            changelog_detail: None,
            backup_path: TextEdit::new(""),
            clear_include_favorites: false,
            clear_include_tagged: false,
            clear_include_noted: false,
            edit: None,
            emoji: EmojiState::default(),
            preview_id: None,
            preview_zoom: 1.0,
        }
    }
}

pub struct State {
    /// 共享应用状态：设置 + 数据库 + 列表 / 筛选 / 标签（与 gpui 壳同一份实现）。
    pub app: AppState,
    /// 主窗口当前视图。
    pub view: View,
    /// 主题解析结果。
    pub theme: ThemeState,
    /// 主窗口界面状态。
    pub ui: UiState,
    /// 窗口置顶（标题栏固定钮；真实置顶在阶段 7 接入）。
    pub pinned: bool,
    /// 底部提示条。
    pub toast: Option<Toast>,
    /// 应用句柄（后台线程把解码结果回填状态用；无头测试里为 `None`）。
    pub handle: Option<AppHandle<State>>,
    /// 后台服务运行时（剪贴板 / 同步 / 传输站 / 热键 / 托盘 / 更新；无头测试里为 `None`）。
    pub runtime: Option<Box<crate::runtime::Runtime>>,
    /// 主窗口当前是否持有焦点（`App::on_focus` 钩子维护，用于失焦自动隐藏）。
    pub focused: bool,
    /// 图片解码缓存（`setup` 里用 waker 创建）。
    pub images: Option<std::sync::Arc<ImageCache>>,
    thumbs: HashMap<i64, rune::Image>,
    thumb_pending: HashSet<i64>,
    thumb_missing: HashSet<i64>,
    thumb_order: VecDeque<i64>,
}

impl State {
    pub fn new(app: AppState) -> Self {
        let theme = ThemeState::resolve(&app.settings);
        State {
            app,
            view: View::default(),
            theme,
            ui: UiState::new(),
            pinned: false,
            toast: None,
            handle: None,
            runtime: None,
            focused: false,
            images: None,
            thumbs: HashMap::new(),
            thumb_pending: HashSet::new(),
            thumb_missing: HashSet::new(),
            thumb_order: VecDeque::new(),
        }
    }

    /// 重新解析主题（设置里改了外观 / 主题色 / 字号，或系统外观变化后调用）。
    pub fn refresh_theme(&mut self) {
        self.theme = ThemeState::resolve(&self.app.settings);
    }

    /// 单选某条（清掉多选；锚点移到它）。
    pub fn select_single(&mut self, id: i64) {
        self.ui.selected_ids = vec![id];
        self.ui.anchor_id = Some(id);
        self.sync_selection();
    }

    /// 加选 / 取消加选（最后一条不可取消）。
    pub fn toggle_select(&mut self, id: i64) {
        if let Some(pos) = self.ui.selected_ids.iter().position(|x| *x == id) {
            if self.ui.selected_ids.len() > 1 {
                self.ui.selected_ids.remove(pos);
            }
        } else {
            self.ui.selected_ids.push(id);
            self.ui.anchor_id = Some(id);
        }
        self.sync_selection();
    }

    /// Shift 区间选择（从锚点到 `id`；向上拖时底部为 #1，与 gpui 壳一致）。
    pub fn select_range_to(&mut self, id: i64) {
        let ids: Vec<i64> = self.app.items.iter().map(|item| item.id).collect();
        let Some(anchor_pos) = self
            .ui
            .anchor_id
            .and_then(|anchor| ids.iter().position(|x| *x == anchor))
        else {
            self.select_single(id);
            return;
        };
        let Some(pos) = ids.iter().position(|x| *x == id) else {
            return;
        };
        let (lo, hi) = if anchor_pos <= pos {
            (anchor_pos, pos)
        } else {
            (pos, anchor_pos)
        };
        let mut range = ids[lo..=hi].to_vec();
        if pos < anchor_pos {
            range.reverse();
        }
        self.ui.selected_ids = range;
        self.sync_selection();
    }

    /// 全选可见条目（待写入图片占位除外）。
    pub fn select_all(&mut self) {
        self.ui.selected_ids = self
            .app
            .items
            .iter()
            .filter(|item| !is_pending_image(item))
            .map(|item| item.id)
            .collect();
        self.ui.anchor_id = self.ui.selected_ids.first().copied();
        self.sync_selection();
    }

    pub fn clear_selection(&mut self) {
        self.ui.selected_ids.clear();
        self.ui.anchor_id = None;
        self.sync_selection();
    }

    pub fn is_selected(&self, id: i64) -> bool {
        self.ui.selected_ids.contains(&id)
    }

    /// 多选序号（1 起）。
    pub fn selection_position(&self, id: i64) -> Option<usize> {
        self.ui
            .selected_ids
            .iter()
            .position(|x| *x == id)
            .map(|pos| pos + 1)
    }

    /// 把界面选择同步到 `AppState.selected_ids`（批量动作读它）。
    pub fn sync_selection(&mut self) {
        self.app.selected_ids = self.ui.selected_ids.clone();
    }

    /// 当前主选条目（多选时为第一项）。
    pub fn primary_selected(&self) -> Option<i64> {
        self.ui.selected_ids.first().copied()
    }

    /// 打开确认弹窗（冷静期从 `poll` 第一次看到它时起算）。
    pub fn open_confirm(&mut self, confirm: Confirm) {
        self.ui.hold_left = 0;
        self.ui.panel = Some(Panel::Confirm(confirm));
    }

    /// 打开某条的编辑面板（`start_edit_item` 成功才切到编辑视图）。
    pub fn open_edit_for(&mut self, id: i64) {
        if self.app.start_edit_item(id) {
            self.begin_edit_session();
        }
    }

    /// 打新建条目编辑面板。
    pub fn open_new_entry(&mut self) {
        self.app.start_new_item();
        self.begin_edit_session();
    }

    fn begin_edit_session(&mut self) {
        let item = self.app.editing_item.clone();
        let is_new = self.app.editing_is_new;
        let editor_type = match (&item, is_new) {
            (_, true) | (None, _) => "plain_text".to_owned(),
            (Some(item), false) => item.editor_type().to_owned(),
        };
        let text = item.map(|item| item.full_text).unwrap_or_default();
        self.ui.edit = Some(EditSession {
            id: self.app.editing_item_id,
            is_new,
            session: self.app.edit_session,
            text: TextEdit::new(text),
            editor_type,
            find: TextEdit::new(""),
            replace: TextEdit::new(""),
            find_open: false,
            type_open: false,
        });
        self.view = View::Edit;
    }

    /// 保存编辑面板：成功则关闭并回到列表；失败（空内容 / 写失败）保持打开。
    pub fn save_editor(&mut self) -> bool {
        let Some(edit) = self.ui.edit.as_ref() else {
            return false;
        };
        let text = edit.text.text.clone();
        let editor_type = edit.editor_type.clone();
        let ok = if edit.is_new {
            if let Some(new_id) = self.app.save_new_item(&text, &editor_type) {
                self.select_single(new_id);
                true
            } else {
                false
            }
        } else {
            self.app.save_edited_item(edit.id, &text, &editor_type)
        };
        if ok {
            self.ui.edit = None;
            self.view = View::Clipboard;
        }
        ok
    }

    /// 关闭编辑面板：`save_on_back` 为真（`edit_auto_save` 开着）时先保存；
    /// 新建条目空白时直接丢弃，不算失败。
    pub fn close_editor(&mut self, save_on_back: bool) {
        let Some(edit) = self.ui.edit.as_ref() else {
            return;
        };
        let blank = edit.text.text.trim().is_empty();
        let save = save_on_back && !(edit.is_new && blank);
        if save && !blank && !self.save_editor() {
            return; // 保存失败：留在编辑器里（toast 已由 AppState 给出）
        }
        self.ui.edit = None;
        self.app.cancel_edit_item();
        self.view = View::Clipboard;
    }

    /// 切换编辑面板的类型下拉。
    pub fn set_editor_type(&mut self, editor_type: &str) {
        if let Some(edit) = self.ui.edit.as_mut() {
            edit.editor_type = editor_type.to_owned();
            edit.type_open = false;
        }
    }

    /// 打开某条的内联备注编辑。
    pub fn start_note_edit(&mut self, id: i64, note: &str) {
        self.ui.panel = Some(Panel::NoteEdit {
            id,
            text: Box::new(TextEdit::new(note)),
        });
    }

    /// 提交备注编辑（Enter / 对勾）。
    pub fn commit_note_edit(&mut self) {
        if let Some(Panel::NoteEdit { id, text }) = self.ui.panel.take() {
            self.app.update_note(id, &text.text);
        }
    }

    /// 标签面板 / 标签选择器输入框回车：已有同名标签则切换它，否则新建。
    pub fn submit_tag_query(&mut self) {
        let name = self.ui.tag_query.text.trim().to_owned();
        if name.is_empty() {
            return;
        }
        self.ui.tag_query.replace_text("");
        if let Some(tag) = self
            .app
            .tags
            .iter()
            .find(|tag| tag.name.eq_ignore_ascii_case(&name))
        {
            let tag_id = tag.id;
            self.toggle_tag_on_target(tag_id);
        } else {
            self.app.create_tag(&name);
        }
    }

    /// 在当前面板的语境里切换某个标签（选择器：单条/批量；标签面板：筛选）。
    pub fn toggle_tag_on_target(&mut self, tag_id: i64) {
        match &self.ui.panel {
            Some(Panel::TagPicker { batch: false }) => {
                if let Some(id) = self.ui.selected_ids.first().copied() {
                    self.app.toggle_item_tag(id, tag_id);
                }
            }
            Some(Panel::TagPicker { batch: true }) => {
                let ids = self.ui.selected_ids.clone();
                self.app.selected_ids = ids.clone();
                let all_have = ids.iter().all(|id| {
                    self.app
                        .items
                        .iter()
                        .find(|item| item.id == *id)
                        .is_some_and(|item| item.tags.iter().any(|tag| tag.id == tag_id))
                });
                if all_have {
                    self.app.batch_remove_tag(&ids, tag_id);
                } else {
                    self.app.batch_add_tag(&ids, tag_id);
                }
            }
            _ => self.app.toggle_tag_filter(tag_id),
        }
    }

    /// 传输站行点击：普通点击单选，加选切换。
    pub fn toggle_transfer_select(&mut self, hash: &str, additive: bool) {
        if !additive {
            self.ui.transfer_selected = vec![hash.to_owned()];
            return;
        }
        if let Some(pos) = self
            .ui
            .transfer_selected
            .iter()
            .position(|item| item == hash)
        {
            self.ui.transfer_selected.remove(pos);
        } else {
            self.ui.transfer_selected.push(hash.to_owned());
        }
    }

    /// 打开设置页并切到指定标签。
    pub fn open_settings_tab(&mut self, tab: usize) {
        self.ui.settings_tab = tab;
        self.ui.changelog_detail = None;
        self.view = View::Settings;
    }

    /// 设置改动后统一收尾：主题即时生效、运行时重载服务、保存到磁盘。
    pub fn save_settings(&mut self) {
        self.app.settings.save();
        self.refresh_theme();
        let mut runtime = self.runtime.take();
        if let Some(rt) = runtime.as_mut() {
            rt.apply_settings(&self.app.settings, &self.app.items);
        }
        self.runtime = runtime;
    }

    /// 语言切换：立即应用到 i18n 引擎（所有视图下一帧按新语言重绘）、保存、刷新托盘文案。
    pub fn apply_language_now(&mut self) {
        apply_language(&self.app.settings);
        self.app.settings.save();
        if let Some(rt) = self.runtime.as_mut() {
            rt.refresh_language();
        }
    }

    /// 开始录制全局热键（无运行时 / 无头的环境只做视觉提示）。
    pub fn request_hotkey_recording(&mut self, slot: u8) {
        if let Some(rt) = self.runtime.as_mut() {
            rt.start_recording(slot);
        }
    }

    /// 手动检查更新。
    pub fn start_update_check(&mut self) {
        if let Some(rt) = self.runtime.as_mut() {
            rt.start_update_check();
        }
    }

    /// 下载并准备更新。
    pub fn start_update_download(&mut self) {
        if let Some(rt) = self.runtime.as_mut() {
            rt.start_update_download();
        }
    }

    /// 安装已准备好的更新并退出。
    pub fn install_update(&mut self) {
        let mut runtime = self.runtime.take();
        if let Some(rt) = runtime.as_mut() {
            rt.install_update(self);
        }
        self.runtime = runtime;
    }

    /// 打开「清空数据」两步确认（第 1 步）。
    pub fn request_clear_data(&mut self) {
        let count = self.clearable_count();
        let title = I18nKey::ConfirmClearDataStep1Title.text().to_owned();
        let message = I18nKey::ConfirmClearDataMsg.fmt(&[&count.to_string()]);
        self.open_confirm(Confirm {
            title,
            message,
            confirm_label: I18nKey::DialogStepContinue.text().to_owned(),
            danger: true,
            hold_seconds: 5,
            started_at: None,
            action: ConfirmAction::ClearData { step: 1 },
        });
    }

    /// 当前选项下会被清空的条数。
    pub fn clearable_count(&self) -> u32 {
        self.app
            .db
            .count_clearable_history(
                self.ui.clear_include_favorites,
                self.ui.clear_include_tagged,
                self.ui.clear_include_noted,
            )
            .unwrap_or(0)
    }

    /// 打开「恢复备份」两步确认（第 1 步）。
    pub fn request_restore_backup(&mut self, path: String) {
        let mut message = I18nKey::RestoreConfirmStep1Msg.text().to_owned();
        message.push_str(&format!("\n· {}", I18nKey::BackupSettings.text()));
        message.push_str(&format!("\n· {}", I18nKey::BackupData.text()));
        self.open_confirm(Confirm {
            title: I18nKey::RestoreConfirmStep1Title.text().to_owned(),
            message,
            confirm_label: I18nKey::DialogStepContinue.text().to_owned(),
            danger: true,
            hold_seconds: 5,
            started_at: None,
            action: ConfirmAction::RestoreBackup { path, step: 1 },
        })
    }

    /// 切换某个类型筛选在配置里的可见性（阶段 3：点击切换；拖拽排序待后续）。
    pub fn toggle_type_filter_visible(&mut self, key: &str) {
        let settings = &mut self.app.settings;
        let config = &mut settings.type_filter_config;
        if let Some(entry) = config.iter_mut().find(|entry| entry.key == key) {
            entry.visible = !entry.visible;
        } else {
            config.push(clippi_core::core::settings::TypeFilterEntry {
                key: key.to_owned(),
                visible: false,
            });
        }
        if !settings
            .type_filter_config
            .iter()
            .any(|e| e.key == key && e.visible)
        {
            self.app.deactivate_type_filter(key);
        }
        self.app.settings.save();
    }

    /// 记录悬停的条目。
    pub fn hover_item(&mut self, id: Option<i64>) {
        self.ui.hovered_id = id;
    }

    /// 显示提示条（信息 / 警告）。
    pub fn show_toast(&mut self, message: impl Into<String>, warning: bool) {
        self.toast = Some(Toast {
            message: message.into(),
            warning,
            expires_at: None,
        });
    }

    /// 当前主选条目在 `app.items` 里的下标。
    pub fn selected_index(&self) -> Option<usize> {
        let id = self.ui.selected_ids.first()?;
        self.app.items.iter().position(|item| item.id == *id)
    }

    /// 读取卡片缩略图（按条目 id）。
    pub fn thumb(&self, id: i64) -> Option<&rune::Image> {
        self.thumbs.get(&id)
    }

    fn insert_thumb(&mut self, id: i64, image: rune::Image) {
        self.thumb_pending.remove(&id);
        if !self.thumbs.contains_key(&id) {
            self.thumb_order.push_back(id);
        }
        self.thumbs.insert(id, image);
        while self.thumbs.len() > THUMB_CACHE_CAP {
            let Some(oldest) = self.thumb_order.pop_front() else {
                break;
            };
            self.thumbs.remove(&oldest);
        }
    }

    /// 为列表首屏的图片条目请求缩略图（后台线程解码，完成后经 `AppHandle::update` 回填）。
    fn prefetch_thumbs(&mut self) -> bool {
        let (Some(handle), Some(cache)) = (self.handle.clone(), self.images.clone()) else {
            return false;
        };
        let mut spawned = false;
        for item in self.app.items.iter().take(THUMB_PREFETCH_ROWS) {
            if item.content_type != ContentType::Image || is_pending_image(item) {
                continue;
            }
            let id = item.id;
            if self.thumbs.contains_key(&id)
                || self.thumb_pending.contains(&id)
                || self.thumb_missing.contains(&id)
            {
                continue;
            }
            let Some(path) = clippi_core::platform::clipboard::image_thumbnail_path(
                item.content_hash,
            )
            .or_else(|| {
                let source = std::path::PathBuf::from(&item.image_path);
                source.exists().then_some(source)
            }) else {
                self.thumb_missing.insert(id);
                continue;
            };
            self.thumb_pending.insert(id);
            let handle = handle.clone();
            let cache = std::sync::Arc::clone(&cache);
            let spawned_task = rune::task::spawn("clippi-card-thumb", move || {
                let image = cache.file_scaled(&path, 240.0, 1.0);
                if image.is_not_found() {
                    handle.update(move |s, _| {
                        s.thumb_pending.remove(&id);
                        s.thumb_missing.insert(id);
                    });
                } else {
                    handle.update(move |s, tx| {
                        s.insert_thumb(id, image);
                        tx.request_poll();
                    });
                }
            });
            if spawned_task.is_err() {
                self.thumb_pending.remove(&id);
            } else {
                spawned = true;
            }
        }
        spawned
    }

    /// 搜索去抖：输入缓冲变化后 150ms 才写入 `app.set_keyword`。
    fn apply_search_if_due(&mut self, t: f64, tx: &mut Tx) -> bool {
        let pending = self.ui.search.text != self.ui.search_applied;
        if !pending {
            self.ui.search_due = None;
            return false;
        }
        match self.ui.search_due {
            None => {
                self.ui.search_due = Some(t + SEARCH_DEBOUNCE_MS as f64 / 1000.0);
                tx.wake_after(Duration::from_millis(SEARCH_DEBOUNCE_MS));
                false
            }
            Some(due) if t >= due => {
                let keyword = self.ui.search.text.clone();
                self.ui.search_applied = keyword.clone();
                self.ui.search_due = None;
                self.clear_selection();
                self.app.set_keyword(&keyword);
                true
            }
            Some(_) => false,
        }
    }

    /// 提示到期清除。
    fn expire_toast(&mut self, t: f64, tx: &mut Tx) -> bool {
        let Some(toast) = &mut self.toast else {
            return false;
        };
        match toast.expires_at {
            None => {
                toast.expires_at = Some(t + TOAST_SECONDS);
                tx.wake_after(Duration::from_secs_f64(TOAST_SECONDS + 0.05));
                false
            }
            Some(due) if t >= due => {
                self.toast = None;
                true
            }
            Some(_) => false,
        }
    }
}

/// 待写入图片占位条目（捕获线程还没把图片落盘时的临时行）。
pub fn is_pending_image(item: &ClipboardItem) -> bool {
    item.meta_type == "pending-image"
}

/// 解析条目的 `rich_data` JSON（空串或损坏时给默认值）。
pub fn rich_of(item: &ClipboardItem) -> RichData {
    RichData::from_json(&item.rich_data)
}

/// 把设置里的语言（`""` = 跟随系统）应用到共享 i18n 引擎。
pub fn apply_language(settings: &AppSettings) {
    let effective = if settings.language.is_empty() {
        clippi_core::core::settings::detect_system_language()
    } else {
        settings.language.clone()
    };
    clippi_core::core::i18n::set_language(&effective);
}

/// `AppSpec::init`：读设置 → 应用语言 → 打开数据库。便携模式判定与旧数据迁移在
/// `main.rs` 的进程准备里先于日志与设置完成（与 gpui 壳的启动顺序一致）。
pub fn init() -> State {
    let settings = AppSettings::load();
    if settings.auto_start {
        clippi_core::core::settings::sync_auto_start_path();
    }
    apply_language(&settings);
    let db_path = settings.resolve_db_path();
    clippi_core::core::paths::init_images_dir(&db_path.to_string_lossy());
    match AppState::try_new(settings) {
        Ok(app) => State::new(app),
        Err(error) => {
            log::error!("startup: cannot open database: {error}");
            clippi_core::platform::error_dialog::show_fatal(
                I18nKey::ErrDatabaseOpenTitle.text(),
                &I18nKey::ErrDatabaseOpenBody.fmt(&[&db_path.display().to_string(), &error]),
            );
            std::process::exit(1);
        }
    }
}

/// `AppSpec::setup`：启动后一次性初始化（用 waker 建图片缓存）。
pub fn setup(state: &mut State, waker: Waker) {
    state.images = Some(std::sync::Arc::new(ImageCache::new(waker)));
}

impl State {
    /// 确认弹窗的冷静期倒计时（每 120ms 唤醒一次，直到走完）。
    fn tick_hold(&mut self, t: f64, tx: &mut Tx) -> bool {
        let Some(Panel::Confirm(confirm)) = self.ui.panel.as_mut() else {
            return false;
        };
        if confirm.hold_seconds == 0 {
            self.ui.hold_left = 0;
            return false;
        }
        let started = *confirm.started_at.get_or_insert(t);
        let left = (confirm.hold_seconds as f64 - (t - started))
            .ceil()
            .clamp(0.0, confirm.hold_seconds as f64) as u32;
        let changed = left != self.ui.hold_left;
        self.ui.hold_left = left;
        if left > 0 {
            tx.wake_after(Duration::from_millis(120));
        }
        changed
    }
}

/// `AppSpec::poll`：每帧开始调用；返回 `true` 表示状态变化需要重绘。
pub fn poll(state: &mut State, t: f64, tx: &mut Tx) -> bool {
    let mut dirty = state.expire_toast(t, tx);
    dirty |= state.apply_search_if_due(t, tx);
    dirty |= state.tick_hold(t, tx);
    if !state.app.transfer_filter_active && !state.ui.transfer_selected.is_empty() {
        state.ui.transfer_selected.clear();
        dirty = true;
    }
    if state.runtime.is_some() {
        let mut runtime = state.runtime.take();
        if let Some(rt) = runtime.as_mut() {
            dirty |= rt.poll(state, t, tx);
        }
        state.runtime = runtime;
    }
    if state.view == View::Emoji && state.ui.emoji.query.text != state.ui.emoji.applied {
        state.ui.emoji.applied = state.ui.emoji.query.text.clone();
        state.ui.emoji.selected = 0;
        dirty = true;
    }
    state.prefetch_thumbs();
    dirty
}

/// 主修饰键（Ctrl，macOS 为 Cmd）且没按 Alt（避开 AltGr）。
fn primary_mods(key: &KeyEvent) -> bool {
    (key.mods.cmd || key.mods.ctrl) && !key.mods.alt
}

/// 按下的字母（`Key::Command(c)` 或带修饰键的 `Text`），统一成小写。
fn letter(key: &KeyEvent) -> Option<char> {
    match &key.key {
        Key::Text(text) => text.chars().next().map(|c| c.to_ascii_lowercase()),
        Key::Command(c) => Some(c.to_ascii_lowercase()),
        _ => None,
    }
}

/// 面板打开时的按键（Esc 关闭 / Enter 确认）。返回 `true` 表示已消费。
fn panel_key(s: &mut State, key: &KeyEvent) -> bool {
    let Some(panel) = s.ui.panel.as_ref() else {
        return false;
    };
    match panel {
        Panel::NoteEdit { .. } => false,
        Panel::Confirm(confirm) => match &key.key {
            Key::Escape => {
                s.ui.panel = None;
                true
            }
            Key::Enter => {
                if confirm.hold_seconds > 0 && s.ui.hold_left > 0 {
                    return true;
                }
                let action = confirm.action.clone();
                s.ui.panel = None;
                actions::run_confirm(s, &action);
                true
            }
            _ => false,
        },
        Panel::Menu { .. } | Panel::TagPicker { .. } | Panel::TagPanel | Panel::TypeConfig => {
            if matches!(&key.key, Key::Escape) {
                s.ui.panel = None;
                return true;
            }
            false
        }
    }
}

/// 方向键移动选中项（快速模式与运行时热键动作共用）。
pub fn step_selection(s: &mut State, delta: i64) {
    move_selection(s, delta);
}

fn move_selection(s: &mut State, delta: i64) {
    let count = s.app.items.len();
    if count == 0 {
        return;
    }
    let current =
        s.ui.selected_ids
            .first()
            .and_then(|id| s.app.items.iter().position(|item| item.id == *id));
    let next = match current {
        None if delta < 0 => count - 1,
        None => 0,
        Some(index) => (index as i64 + delta).clamp(0, count as i64 - 1) as usize,
    };
    let id = s.app.items[next].id;
    s.select_single(id);
}

/// 粘贴当前选中的条目（Enter / Shift+Enter；批量多选时批量粘贴）。
pub fn paste_selection(s: &mut State, plain: bool, tx: &mut Tx) {
    let ids = s.ui.selected_ids.clone();
    if ids.is_empty() {
        return;
    }
    if ids.len() > 1 {
        s.app
            .batch_paste(&ids, plain || s.app.settings.copy_as_plain_text);
    } else {
        let action = if plain {
            Action::PastePlain
        } else {
            Action::Paste
        };
        actions::dispatch(s, action, Some(ids[0]), tx);
    }
    crate::runtime::hide_after_paste(s, tx);
}

fn paste_bitmap_or_default(s: &mut State, tx: &mut Tx) {
    let Some(id) = s.primary_selected() else {
        return;
    };
    let is_image = s
        .app
        .items
        .iter()
        .find(|item| item.id == id)
        .is_some_and(|item| item.content_type == clippi_core::core::types::ContentType::Image);
    let action = if is_image {
        Action::PasteImageBitmap
    } else {
        Action::Paste
    };
    actions::dispatch(s, action, Some(id), tx);
}

fn request_delete_selection(s: &mut State) {
    let ids = s.ui.selected_ids.clone();
    if !ids.is_empty() {
        actions::request_delete(s, ids);
    }
}

/// Esc 链（列表无面板时）：收缩多选 → 清空单选 → 清空搜索 → 隐藏窗口。
fn escape(s: &mut State, tx: &mut Tx) {
    if s.ui.selected_ids.len() > 1 {
        let first = s.ui.selected_ids[0];
        s.select_single(first);
        return;
    }
    if !s.ui.selected_ids.is_empty() {
        s.clear_selection();
        return;
    }
    if !s.ui.search.text.is_empty() {
        s.ui.search.replace_text("");
        return;
    }
    let mut runtime = s.runtime.take();
    if let Some(rt) = runtime.as_mut() {
        rt.hide_now(tx);
    }
    s.runtime = runtime;
}

/// 快速模式按键：↑↓ 选择、Enter 粘贴、Shift+Enter 纯文本、Ctrl+Enter 位图、Esc 清搜索再收起。
fn quick_key(s: &mut State, key: &KeyEvent, tx: &mut Tx) -> bool {
    let cmd = primary_mods(key);
    if matches!(&key.key, Key::Escape) {
        if key.mods.shift {
            return false;
        }
        if !s.ui.search.text.is_empty() {
            s.ui.search.replace_text("");
            return true;
        }
        s.view = View::Clipboard;
        s.clear_selection();
        if let Some(runtime) = s.runtime.as_mut() {
            runtime.hide_now(tx);
        }
        return true;
    }
    if matches!(&key.key, Key::Enter) {
        if cmd {
            if key.mods.shift {
                if let Some(id) = s.primary_selected() {
                    let transform = s.app.settings.last_clean_paste_transform();
                    actions::dispatch(s, Action::CleanPaste(transform), Some(id), tx);
                }
                crate::runtime::hide_after_paste(s, tx);
            } else {
                paste_bitmap_or_default(s, tx);
            }
            crate::runtime::hide_after_paste(s, tx);
        } else {
            paste_selection(s, key.mods.shift, tx);
        }
        return true;
    }
    let alt_only =
        key.mods.alt && !key.mods.cmd && !key.mods.ctrl && !key.mods.logo && !key.mods.shift;
    if alt_only {
        if let Some(ch) = letter(key)
            && ('1'..='9').contains(&ch)
        {
            let slot = (ch as u8 - b'1') as usize;
            if let Some(type_key) = actions::type_key_at(&s.app.settings, slot) {
                s.app.toggle_type_filter(type_key);
                return true;
            }
        }
        return false;
    }
    if cmd {
        if let Some(ch) = letter(key) {
            match ch {
                'd' => {
                    s.app.toggle_favorites_filter();
                    return true;
                }
                'a' => {
                    s.select_all();
                    return true;
                }
                _ => {}
            }
        }
        return false;
    }
    match &key.key {
        Key::Up => {
            move_selection(s, -1);
            true
        }
        Key::Down => {
            move_selection(s, 1);
            true
        }
        Key::Delete | Key::Backspace => {
            request_delete_selection(s);
            true
        }
        Key::Function(2) => {
            if let Some(id) = s.primary_selected()
                && let Some(item) = s.app.items.iter().find(|item| item.id == id)
            {
                let note = item.note.clone();
                s.start_note_edit(id, &note);
                return true;
            }
            false
        }
        _ => false,
    }
}

/// `App::on_focus` 钩子：记录焦点变化（失焦自动隐藏在运行时轮询里判定）。
pub fn on_focus(state: &mut State, focused: bool, tx: &mut Tx) {
    if state.focused != focused {
        state.focused = focused;
        tx.request_poll();
    }
}

/// `AppSpec::on_key`：未被焦点控件消费的按键（面板按键 / 列表快捷键 / Alt 组合 / Esc 链）。
pub fn on_key(s: &mut State, key: &KeyEvent, tx: &mut Tx) -> bool {
    if s.ui.preview_id.is_some() && matches!(&key.key, Key::Escape) {
        s.ui.preview_id = None;
        return true;
    }
    if panel_key(s, key) {
        return true;
    }
    if s.view == View::Emoji {
        return crate::views::emoji::on_key(s, key, tx);
    }
    if s.view == View::Quick {
        return quick_key(s, key, tx);
    }
    if s.view == View::Edit {
        if matches!(&key.key, Key::Escape) {
            let auto = s.app.settings.edit_auto_save;
            s.close_editor(auto);
            return true;
        }
        return false;
    }
    if s.view == View::Settings {
        if matches!(&key.key, Key::Escape) {
            if !crate::views::settings::handle_escape(s) {
                s.view = View::Clipboard;
            }
            return true;
        }
        return false;
    }
    if s.view != View::Clipboard {
        if matches!(&key.key, Key::Escape) {
            s.view = View::Clipboard;
            return true;
        }
        return false;
    }
    let cmd = primary_mods(key);
    let alt_only =
        key.mods.alt && !key.mods.cmd && !key.mods.ctrl && !key.mods.logo && !key.mods.shift;
    if alt_only {
        let Some(ch) = letter(key) else {
            return false;
        };
        match ch {
            'e' if s.app.settings.emoji_panel_enabled => {
                s.view = if s.view == View::Emoji {
                    View::Clipboard
                } else {
                    View::Emoji
                };
                return true;
            }
            't' if s.app.settings.transfer_station_enabled => {
                s.app.toggle_transfer_filter();
                return true;
            }
            'd' => {
                s.app.toggle_favorites_filter();
                return true;
            }
            'h' if s.app.has_hotkey_items || s.app.filters.is_hotkeys_active() => {
                s.app.toggle_hotkeys_filter();
                return true;
            }
            '1'..='9' => {
                let slot = (ch as u8 - b'1') as usize;
                if let Some(type_key) = actions::type_key_at(&s.app.settings, slot) {
                    s.app.toggle_type_filter(type_key);
                    return true;
                }
            }
            _ => {}
        }
        return false;
    }
    if matches!(&key.key, Key::Enter) {
        if cmd {
            if key.mods.shift {
                if let Some(id) = s.primary_selected() {
                    let transform = s.app.settings.last_clean_paste_transform();
                    actions::dispatch(s, Action::CleanPaste(transform), Some(id), tx);
                }
            } else {
                paste_bitmap_or_default(s, tx);
            }
        } else {
            paste_selection(s, key.mods.shift, tx);
        }
        return true;
    }
    if cmd {
        let Some(ch) = letter(key) else {
            return false;
        };
        match ch {
            'a' => {
                s.select_all();
                return true;
            }
            'c' => {
                if let Some(id) = s.primary_selected() {
                    actions::dispatch(s, Action::Copy, Some(id), tx);
                }
                return true;
            }
            'd' => {
                if s.ui.selected_ids.len() > 1 {
                    actions::dispatch(s, Action::BatchFav, None, tx);
                } else if let Some(id) = s.primary_selected() {
                    actions::dispatch(s, Action::ToggleFav, Some(id), tx);
                }
                return true;
            }
            'e' => {
                if let Some(id) = s.primary_selected() {
                    actions::dispatch(s, Action::Edit, Some(id), tx);
                }
                return true;
            }
            'p' => {
                if s.ui.preview_id.is_some() {
                    s.ui.preview_id = None;
                } else if let Some(id) = s.primary_selected() {
                    s.ui.preview_id = Some(id);
                    s.ui.preview_zoom = 1.0;
                }
                return true;
            }
            't' => {
                s.ui.panel = Some(Panel::TagPicker {
                    batch: s.ui.selected_ids.len() > 1,
                });
                return true;
            }
            _ => return false,
        }
    }
    match &key.key {
        Key::Escape => {
            escape(s, tx);
            true
        }
        Key::Up => {
            move_selection(s, -1);
            true
        }
        Key::Down => {
            move_selection(s, 1);
            true
        }
        Key::Delete | Key::Backspace => {
            request_delete_selection(s);
            true
        }
        Key::Function(2) => {
            if let Some(id) = s.primary_selected()
                && let Some(item) = s.app.items.iter().find(|item| item.id == id)
            {
                let note = item.note.clone();
                s.start_note_edit(id, &note);
                return true;
            }
            false
        }
        Key::Text(text)
            if text == " "
                && !key.mods.alt
                && !key.mods.cmd
                && !key.mods.ctrl
                && !key.mods.shift =>
        {
            let Some(id) = s.primary_selected() else {
                return false;
            };
            let open = s
                .app
                .items
                .iter()
                .find(|item| item.id == id)
                .and_then(actions::single_open_action);
            if let Some((_, action)) = open {
                actions::dispatch(s, action, Some(id), tx);
                true
            } else if let Some(item) = s.app.items.iter().find(|item| item.id == id)
                && item.content_type == clippi_core::core::types::ContentType::Image
            {
                actions::dispatch(s, Action::OpenImage, Some(id), tx);
                true
            } else {
                false
            }
        }
        _ => false,
    }
}

/// 卡片单击后的处理（点击矩阵落点；卡片与测试共用）。
pub fn apply_card_click(s: &mut State, id: i64, modifier: CardModifier, tx: &mut Tx) {
    let click_actions = s.app.settings.click_actions();
    let single_mode = click_actions.single != clippi_core::core::click_action::ClickAction::None;
    let clicked_selected = s.is_selected(id);
    let selected_count = s.ui.selected_ids.len();
    let is_image = s
        .app
        .items
        .iter()
        .find(|item| item.id == id)
        .is_some_and(|item| item.content_type == clippi_core::core::types::ContentType::Image);
    match actions::resolve_card_click_action(
        single_mode,
        clicked_selected,
        selected_count,
        modifier,
        is_image,
    ) {
        CardClickAction::SelectSingle => s.select_single(id),
        CardClickAction::ToggleSelect => s.toggle_select(id),
        CardClickAction::RangeSelect => s.select_range_to(id),
        CardClickAction::PasteDefault => match click_actions.single {
            clippi_core::core::click_action::ClickAction::Copy => {
                actions::dispatch(s, Action::Copy, Some(id), tx);
                s.select_single(id);
            }
            clippi_core::core::click_action::ClickAction::Paste => {
                actions::dispatch(s, Action::Paste, Some(id), tx);
                s.select_single(id);
            }
            clippi_core::core::click_action::ClickAction::None => s.select_single(id),
        },
        CardClickAction::PastePlain => {
            actions::dispatch(s, Action::PastePlain, Some(id), tx);
        }
        CardClickAction::PasteBitmap => {
            actions::dispatch(s, Action::PasteImageBitmap, Some(id), tx);
        }
        CardClickAction::Noop => {}
    }
}

/// 卡片双击：双击模式按 `double` 动作；单击模式下双击不再触发（只保留单击）。
pub fn apply_card_double_click(s: &mut State, id: i64, tx: &mut Tx) {
    let click_actions = s.app.settings.click_actions();
    if click_actions.single != clippi_core::core::click_action::ClickAction::None {
        return;
    }
    match click_actions.double {
        clippi_core::core::click_action::ClickAction::Paste => {
            if s.ui.selected_ids.len() > 1 && s.is_selected(id) {
                let ids = s.ui.selected_ids.clone();
                s.app.batch_paste(&ids, s.app.settings.copy_as_plain_text);
            } else {
                actions::dispatch(s, Action::Paste, Some(id), tx);
            }
        }
        clippi_core::core::click_action::ClickAction::Copy => {
            actions::dispatch(s, Action::Copy, Some(id), tx);
        }
        clippi_core::core::click_action::ClickAction::None => {}
    }
}

/// 卡片中键：按 `middle` 动作（不改选中）。
pub fn apply_card_middle_click(s: &mut State, id: i64, tx: &mut Tx) {
    match s.app.settings.click_actions().middle {
        clippi_core::core::click_action::ClickAction::Copy => {
            actions::dispatch(s, Action::Copy, Some(id), tx);
        }
        clippi_core::core::click_action::ClickAction::Paste => {
            actions::dispatch(s, Action::Paste, Some(id), tx);
        }
        clippi_core::core::click_action::ClickAction::None => {}
    }
}

/// 卡片右键：未选则先选中，然后打开单条或批量菜单。
pub fn open_card_menu(s: &mut State, id: i64, x: f32, y: f32) {
    if !s.is_selected(id) {
        s.select_single(id);
    }
    let entries = match s.app.items.iter().find(|item| item.id == id) {
        Some(_item) if s.ui.selected_ids.len() > 1 => {
            actions::batch_menu(s, s.ui.selected_ids.len())
        }
        Some(item) => actions::item_menu(s, item),
        None => return,
    };
    s.ui.panel = Some(Panel::Menu {
        items: entries,
        x,
        y,
        target: Some(id),
    });
}

/// 悬停选中：仅当选择不超过一条、没有打开的面板时（对齐 gpui 壳 hover-to-select）。
pub fn hover_select(s: &mut State, id: i64) {
    if s.ui.selected_ids.len() <= 1
        && s.ui.panel.is_none()
        && s.ui.selected_ids.first() != Some(&id)
    {
        s.select_single(id);
    }
}

/// 主修饰键的精确匹配（Windows 的 Ctrl 同时置 `cmd` + `ctrl`；macOS 的 Cmd 只置 `cmd`）。
pub const PRIMARY_CLICK_MODS: [Mods; 2] = [
    Mods {
        shift: false,
        cmd: true,
        alt: false,
        ctrl: true,
        logo: false,
    },
    Mods {
        shift: false,
        cmd: true,
        alt: false,
        ctrl: false,
        logo: false,
    },
];

/// Shift 单击的修饰位。
pub const SHIFT_CLICK_MODS: Mods = Mods {
    shift: true,
    cmd: false,
    alt: false,
    ctrl: false,
    logo: false,
};

#[cfg(test)]
pub(crate) mod test_support {
    use std::path::PathBuf;
    use std::sync::OnceLock;

    use clippi_core::core::paths;
    use clippi_core::core::settings::AppSettings;
    use clippi_core::state::app::AppState;

    use super::{State, apply_language};

    static TEST_DIR: OnceLock<PathBuf> = OnceLock::new();
    /// 并行测试会同时建 State：共享的测试库首次打开（建表 / 迁移）要串行，否则两个连接
    /// 同时跑迁移会互相锁住。之后的读写是 SQLite 自己的并发。
    static OPEN_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    /// 测试用数据目录：`paths::set_data_dir_override` 把配置 / 图片 / 日志全部重定向到临时目录，
    /// 测试里凡是会 `save()` 或碰 `images_dir()` 的调用都到不了真实的 `cn.wait.clippi(.dev)`。
    pub fn test_dir() -> &'static PathBuf {
        TEST_DIR.get_or_init(|| {
            let dir = std::env::temp_dir().join(format!("clippi-rune-test-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).expect("create test data dir");
            paths::set_data_dir_override(Some(dir.clone()));
            dir.clone()
        })
    }

    /// 建一个用临时数据库与临时配置目录的 `State`（无头 `Runtime` 测试用）。
    pub fn test_state() -> State {
        let _open = OPEN_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let dir = test_dir();
        let settings = AppSettings {
            db_path: dir.join("clippi.db").to_string_lossy().into_owned(),
            ..AppSettings::default()
        };
        apply_language(&settings);
        let db_path = settings.resolve_db_path();
        paths::init_images_dir(&db_path.to_string_lossy());
        let app = AppState::try_new(settings).expect("open test database");
        State::new(app)
    }
}
