//! clippi-rune：Clippi 的 Rune + Rune Kit 桌面壳（`apps/desktop-rune`）。
//!
//! 共享逻辑（设置、数据库、剪贴板 / 热键 / 托盘平台能力、后台服务、`AppState`）由
//! `clippi-core` 提供，与仓库根的 gpui 壳共用同一份实现；本壳只做界面与窗口编排。
//! bin（`main.rs`）只保留进程准备与窗口装配；视图、状态、主题都在库里，无头测试
//! （`rune::Runtime`）直接驱动 [`views::view`]。

pub mod state;
pub mod theme;
pub mod views;

use rune::AppSpec;

use crate::state::State;

/// 主窗口默认逻辑尺寸（与 gpui 壳 `core::frontend` 的 DEFAULT 一致）。
pub const WINDOW_SIZE: (f32, f32) = (324.0, 480.0);
/// 主窗口最小逻辑尺寸。
pub const WINDOW_MIN_SIZE: (f32, f32) = (324.0, 480.0);
/// 主窗口最大逻辑尺寸。
pub const WINDOW_MAX_SIZE: (f32, f32) = (1164.0, 1200.0);
/// 自绘标题栏的高度（拖拽区 + 应用名 + 条目计数 + 圆钮）。
pub const TITLEBAR_HEIGHT: f32 = 36.0;

/// 主窗口的 `AppSpec`：标题（随渠道带 dev 标记）、尺寸、字体族、启动 / 轮询 / 按键钩子与无头场景。
pub fn desktop_spec() -> AppSpec<State> {
    AppSpec {
        min_size: Some(WINDOW_MIN_SIZE),
        families: (theme::FAMILY_UI, theme::FAMILY_MONO),
        setup: Some(state::setup),
        poll: Some(state::poll),
        on_key: Some(state::on_key),
        scenes: views::SCENES,
        ..AppSpec::new(
            clippi_core::core::channel::display_name(),
            WINDOW_SIZE,
            state::init,
            views::view,
        )
    }
}

#[cfg(test)]
mod shell_tests {
    use super::*;
    use crate::state::test_support::test_state;
    use rune::{Env, Runtime};

    fn boot(system_dark: bool) -> Runtime<State> {
        Runtime::new(
            test_state(),
            views::view,
            WINDOW_SIZE,
            Env::new(system_dark, 2.0),
        )
    }

    #[test]
    fn shell_renders_the_titlebar_and_the_theme_gallery() {
        let mut rt = boot(false);
        rt.frame(0.0);
        assert!(rt.find("root").is_some(), "root column");
        assert!(rt.find("titlebar").is_some(), "titlebar");
        assert!(rt.find("palette-grid").is_some(), "palette swatches");
        assert!(rt.find("typography-card").is_some(), "typography samples");
        assert!(rt.find("control-samples").is_some(), "control samples");
    }

    #[test]
    fn scenes_switch_theme_mode_and_font_scale() {
        let mut s = test_state();
        for (name, apply) in views::SCENES {
            apply(&mut s);
            match *name {
                "dark" => assert!(s.theme.dark, "dark scene"),
                "light" => assert!(!s.theme.dark, "light scene"),
                "large" => assert!((s.theme.scale - 1.30).abs() < 1e-6, "large scene"),
                other => panic!("unexpected scene {other}"),
            }
        }
    }

    #[test]
    fn app_spec_uses_the_channel_display_name_and_window_limits() {
        let spec = desktop_spec();
        assert_eq!(spec.title, clippi_core::core::channel::display_name());
        assert_eq!(spec.size, WINDOW_SIZE);
        assert_eq!(spec.min_size, Some(WINDOW_MIN_SIZE));
        assert_eq!(spec.families, (theme::FAMILY_UI, theme::FAMILY_MONO));
        assert!(spec.poll.is_some() && spec.on_key.is_some() && spec.setup.is_some());
    }
}
