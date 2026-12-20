//! 根状态：共享应用数据（[`AppState`]）+ 界面状态。
//!
//! 数据、设置、数据库、平台能力都由 `clippi-core` 提供，与 gpui 壳共用同一份实现；
//! 本壳只持有界面状态（路由、主题解析结果等）。

use clippi_core::core::i18n_keys::I18nKey;
use clippi_core::core::settings::AppSettings;
use clippi_core::state::app::AppState;
use rune::{KeyEvent, Tx, Waker};

use crate::theme::{self, Palette, Typography};

/// 主窗口里当前展示的视图（设置 / 编辑 / Emoji 都在主窗口内切换，不是独立窗口）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum View {
    #[default]
    Clipboard,
    Settings,
    Edit,
    Emoji,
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

pub struct State {
    /// 共享应用状态：设置 + 数据库 + 列表 / 筛选 / 标签（与 gpui 壳同一份实现）。
    pub app: AppState,
    /// 主窗口当前视图。
    pub view: View,
    /// 主题解析结果。
    pub theme: ThemeState,
}

impl State {
    pub fn new(app: AppState) -> Self {
        let theme = ThemeState::resolve(&app.settings);
        State {
            app,
            view: View::default(),
            theme,
        }
    }

    /// 重新解析主题（设置里改了外观 / 主题色 / 字号，或系统外观变化后调用）。
    pub fn refresh_theme(&mut self) {
        self.theme = ThemeState::resolve(&self.app.settings);
    }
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

/// `AppSpec::setup`：启动后一次性初始化（后台 waker 在后续阶段接入轮询服务时使用）。
pub fn setup(_state: &mut State, _waker: Waker) {}

/// `AppSpec::poll`：每帧开始调用；返回 `true` 表示状态变化需要重绘。阶段 1 没有后台服务。
pub fn poll(_state: &mut State, _t: f64, _tx: &mut Tx) -> bool {
    false
}

/// `AppSpec::on_key`：焦点控件没消费的按键。阶段 1 没有快捷键。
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
