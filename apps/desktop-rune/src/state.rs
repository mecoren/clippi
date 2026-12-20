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
use rune::{AppHandle, ImageCache, KeyEvent, TextEdit, Tx, Waker};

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
    /// 当前选中的条目 id（单选；多选在阶段 3 扩展）。
    pub selected_id: Option<i64>,
    /// 当前悬停的条目 id。
    pub hovered_id: Option<i64>,
    /// 标签筛选面板是否展开（面板本身在阶段 3 接入）。
    pub tag_panel_open: bool,
    /// 类型筛选配置面板是否展开（面板本身在阶段 3 接入）。
    pub type_config_open: bool,
}

impl UiState {
    fn new() -> Self {
        UiState {
            search: TextEdit::new(""),
            search_applied: String::new(),
            search_due: None,
            selected_id: None,
            hovered_id: None,
            tag_panel_open: false,
            type_config_open: false,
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

    /// 选中某条（`None` 清空选择）。
    pub fn select_item(&mut self, id: Option<i64>) {
        self.ui.selected_id = id;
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

    /// 当前选中条目在 `app.items` 里的下标。
    pub fn selected_index(&self) -> Option<usize> {
        let id = self.ui.selected_id?;
        self.app.items.iter().position(|item| item.id == id)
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
                self.ui.selected_id = None;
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

/// `AppSpec::poll`：每帧开始调用；返回 `true` 表示状态变化需要重绘。
pub fn poll(state: &mut State, t: f64, tx: &mut Tx) -> bool {
    let mut dirty = state.expire_toast(t, tx);
    dirty |= state.apply_search_if_due(t, tx);
    state.prefetch_thumbs();
    dirty
}

/// `AppSpec::on_key`：焦点控件没消费的按键（快捷键在阶段 3 接入）。
pub fn on_key(_state: &mut State, _key: &KeyEvent, _tx: &mut Tx) -> bool {
    false
}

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
