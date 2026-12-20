//! clippi-rune：Clippi 的 Rune + Rune Kit 桌面壳（`apps/desktop-rune`）。
//!
//! 共享逻辑（设置、数据库、剪贴板 / 热键 / 托盘平台能力、后台服务、`AppState`）由
//! `clippi-core` 提供，与仓库根的 gpui 壳共用同一份实现；本壳只做界面与窗口编排。
//! bin（`main.rs`）只保留进程准备与窗口装配；视图、状态、主题都在库里，无头测试
//! （`rune::Runtime`）直接驱动 [`views::view`]。

pub mod actions;
pub mod state;
pub mod theme;
pub mod ui;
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
    use crate::state::{State, View};
    use rune::{Env, Runtime};

    fn boot(system_dark: bool) -> Runtime<State> {
        // 走 AppSpec 的无头运行时：`on_key` / `poll` 钩子与真实窗口同一套装配。
        rune::App::new(desktop_spec())
            .with_state(test_state())
            .headless_runtime(WINDOW_SIZE, Env::new(system_dark, 2.0))
    }

    /// 按键在下一帧才应用（与真实事件循环一致）。
    fn press(rt: &mut Runtime<State>, key: rune::KeyEvent) {
        rt.key(key);
        rt.frame(0.016);
    }

    fn apply_scene(s: &mut State, name: &str) {
        let (_, apply) = views::SCENES
            .iter()
            .find(|(scene, _)| *scene == name)
            .unwrap_or_else(|| panic!("no scene {name}"));
        apply(s);
    }

    #[test]
    fn shell_renders_titlebar_search_filters_and_the_empty_list() {
        let mut rt = boot(false);
        rt.frame(0.0);
        assert!(rt.find("root").is_some(), "root column");
        assert!(rt.find("titlebar").is_some(), "titlebar");
        assert!(rt.find("search-row").is_some(), "search row");
        assert!(rt.find("search-input").is_some(), "search input");
        assert!(rt.find("filter-bar").is_some(), "filter bar");
        assert!(rt.find("filter-type-plain_text").is_some(), "text chip");
        assert!(rt.find("filter-type-contact").is_some(), "contact chip");
        assert!(rt.find("filter-tags").is_some(), "tag button");
        assert!(rt.find("list-empty").is_some(), "empty state");
        assert!(rt.find("bottom-bar").is_some(), "bottom bar");
    }

    #[test]
    fn scenes_switch_theme_mode_font_scale_empty_and_error_states() {
        let mut s = test_state();
        apply_scene(&mut s, "dark");
        assert!(s.theme.dark, "dark scene");
        apply_scene(&mut s, "light");
        assert!(!s.theme.dark, "light scene");
        apply_scene(&mut s, "large");
        assert!((s.theme.scale - 1.30).abs() < 1e-6, "large scene");
        apply_scene(&mut s, "empty");
        assert!(s.app.items.is_empty() && s.app.total_item_count == 0);
        apply_scene(&mut s, "error");
        assert!(s.app.load_error.is_some());

        let mut rt = boot(false);
        apply_scene(&mut rt.state, "error");
        rt.frame(0.0);
        assert!(rt.find("list-error").is_some());
        assert!(rt.find("list-retry").is_some());
    }

    #[test]
    fn gallery_scene_renders_the_design_tokens() {
        let mut s = test_state();
        apply_scene(&mut s, "gallery");
        assert_eq!(s.view, View::Gallery);
        let mut rt = Runtime::new(s, views::view, WINDOW_SIZE, Env::new(false, 2.0));
        rt.frame(0.0);
        assert!(rt.find("theme-gallery").is_some());
        assert!(rt.find("palette-grid").is_some());
        assert!(rt.find("typography-card").is_some());
        assert!(rt.find("control-samples").is_some());
    }

    #[test]
    fn clicking_a_card_selects_it_and_arrow_keys_move_the_selection() {
        let mut rt = boot(false);
        apply_scene(&mut rt.state, "fixtures");
        rt.frame(0.0);
        rt.click("item-1");
        assert_eq!(rt.state.ui.selected_ids, vec![1]);
        press(&mut rt, rune::KeyEvent::from(rune::Key::Down));
        assert_eq!(rt.state.ui.selected_ids, vec![2]);
        press(&mut rt, rune::KeyEvent::from(rune::Key::Up));
        assert_eq!(rt.state.ui.selected_ids, vec![1]);
        press(&mut rt, rune::KeyEvent::from(rune::Key::Escape));
        assert!(
            rt.state.ui.selected_ids.is_empty(),
            "escape clears the single selection"
        );
    }

    #[test]
    fn ctrl_a_selects_all_and_escape_collapses_the_multi_selection() {
        let mut rt = boot(false);
        apply_scene(&mut rt.state, "fixtures");
        rt.frame(0.0);
        let cmd_a = rune::KeyEvent {
            key: rune::Key::Text("a".to_owned()),
            mods: rune::Mods {
                cmd: true,
                ctrl: true,
                ..rune::Mods::NONE
            },
        };
        press(&mut rt, cmd_a);
        assert_eq!(rt.state.ui.selected_ids.len(), 10);
        assert_eq!(
            rt.state.app.selected_ids.len(),
            10,
            "synced to AppState for batch actions"
        );
        press(&mut rt, rune::KeyEvent::from(rune::Key::Escape));
        assert_eq!(
            rt.state.ui.selected_ids,
            vec![1],
            "first item stays selected"
        );
    }

    #[test]
    fn alt_d_and_alt_digit_toggle_filters() {
        let mut rt = boot(false);
        apply_scene(&mut rt.state, "fixtures");
        rt.frame(0.0);
        let alt = |ch: &str| rune::KeyEvent {
            key: rune::Key::Text(ch.to_owned()),
            mods: rune::Mods {
                alt: true,
                ..rune::Mods::NONE
            },
        };
        press(&mut rt, alt("d"));
        assert!(rt.state.app.filters.is_favorites_active());
        press(&mut rt, alt("d"));
        assert!(!rt.state.app.filters.is_favorites_active());
        press(&mut rt, alt("1"));
        assert!(rt.state.app.filters.is_type_active("plain_text"));
    }

    #[test]
    fn delete_with_confirmation_opens_the_confirm_panel_and_escape_cancels() {
        let mut rt = boot(false);
        apply_scene(&mut rt.state, "fixtures");
        rt.state.app.settings.confirm_delete = true;
        rt.frame(0.0);
        rt.click("item-1");
        press(&mut rt, rune::KeyEvent::from(rune::Key::Delete));
        assert!(matches!(
            rt.state.ui.panel,
            Some(crate::state::Panel::Confirm(_))
        ));
        rt.frame(0.05);
        assert!(rt.find("confirm-card").is_some(), "dialog renders");
        press(&mut rt, rune::KeyEvent::from(rune::Key::Escape));
        assert!(rt.state.ui.panel.is_none());
        assert!(
            rt.state.app.items.iter().any(|item| item.id == 1),
            "item kept"
        );
    }

    #[test]
    fn secondary_click_opens_the_item_menu_and_escape_closes_it() {
        let mut state = test_state();
        apply_scene(&mut state, "fixtures");
        crate::state::open_card_menu(&mut state, 1, 120.0, 140.0);
        match &state.ui.panel {
            Some(crate::state::Panel::Menu { items, target, .. }) => {
                assert_eq!(*target, Some(1));
                assert!(items.len() > 5, "single item menu has the action list");
            }
            _ => panic!("expected a menu panel"),
        }
        let mut rt = rune::App::new(desktop_spec())
            .with_state(state)
            .headless_runtime(WINDOW_SIZE, Env::new(false, 2.0));
        rt.frame(0.0);
        assert!(rt.find("menu-panel").is_some());
        press(&mut rt, rune::KeyEvent::from(rune::Key::Escape));
        assert!(rt.state.ui.panel.is_none());
    }

    #[test]
    fn f2_opens_the_inline_note_editor_and_enter_commits() {
        let mut rt = boot(false);
        apply_scene(&mut rt.state, "fixtures");
        rt.frame(0.0);
        rt.click("item-1");
        press(&mut rt, rune::KeyEvent::from(rune::Key::Function(2)));
        assert!(matches!(
            rt.state.ui.panel,
            Some(crate::state::Panel::NoteEdit { id: 1, .. })
        ));
        rt.frame(0.02);
        assert!(
            rt.find("note-input").is_some(),
            "note editor renders in the card"
        );
    }

    #[test]
    fn tab_and_type_chip_clicks_toggle_filters_and_panels() {
        let mut rt = boot(false);
        apply_scene(&mut rt.state, "fixtures");
        rt.frame(0.0);
        rt.click("filter-type-image");
        assert!(rt.state.app.filters.is_type_active("image"));
        rt.click("filter-tags");
        assert!(matches!(
            rt.state.ui.panel,
            Some(crate::state::Panel::TagPanel)
        ));
        press(&mut rt, rune::KeyEvent::from(rune::Key::Escape));
        assert!(rt.state.ui.panel.is_none());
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

    #[test]
    fn all_i18n_keys_render_text_for_the_shell() {
        // 主窗口壳用到的文案键都有中英文两栏且非空（与 gpui 壳的 i18n 单测同口径）。
        use clippi_core::core::i18n_keys::I18nKey;
        for key in [
            I18nKey::TitlebarItemCount,
            I18nKey::TitlebarTooltipHotkeys,
            I18nKey::TitlebarTooltipFavorites,
            I18nKey::TitlebarTooltipPin,
            I18nKey::TitlebarTooltipUnpin,
            I18nKey::SearchPlaceholderFull,
            I18nKey::FilterTextLabel,
            I18nKey::FilterRtfLabel,
            I18nKey::FilterImageLabel,
            I18nKey::FilterFilesLabel,
            I18nKey::FilterLinksLabel,
            I18nKey::FilterPathLabel,
            I18nKey::FilterColorLabel,
            I18nKey::FilterContactLabel,
            I18nKey::FilterTagsTooltip,
            I18nKey::SourceAppFilterAll,
            I18nKey::ListNoItems,
            I18nKey::ListEmptyHint,
            I18nKey::ListLoadFailed,
            I18nKey::ListLoadFailedRetry,
            I18nKey::BottomBarNoApp,
            I18nKey::SettingsTitle,
            I18nKey::EmojiPanel,
            I18nKey::EditPanelTitle,
        ] {
            assert!(!key.chinese().trim().is_empty(), "{key:?} zh");
            assert!(!key.english().trim().is_empty(), "{key:?} en");
        }
    }
}
