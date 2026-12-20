//! clippi-rune：Clippi 的 Rune + Rune Kit 桌面壳（`apps/desktop-rune`）。
//!
//! 共享逻辑（设置、数据库、剪贴板 / 热键 / 托盘平台能力、后台服务、`AppState`）由
//! `clippi-core` 提供，与仓库根的 gpui 壳共用同一份实现；本壳只做界面与窗口编排。
//! bin（`main.rs`）只保留进程准备与窗口装配；视图、状态、主题都在库里，无头测试
//! （`rune::Runtime`）直接驱动 [`views::view`]。

pub mod actions;
pub mod runtime;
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

    /// 高窗口无头运行时：设置页内容很长，测试里用大视口一次铺开（免去滚动）。
    fn boot_tall() -> Runtime<State> {
        rune::App::new(desktop_spec())
            .with_state(test_state())
            .headless_runtime((1000.0, 4000.0), Env::new(false, 2.0))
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
    fn edit_panel_creates_and_saves_a_new_entry() {
        let mut rt = boot(false);
        apply_scene(&mut rt.state, "fixtures");
        rt.state.app.settings.copy_sound_enabled = false;
        rt.frame(0.0);
        rt.click("search-new-item");
        assert_eq!(rt.state.view, crate::state::View::Edit);
        assert!(rt.state.ui.edit.as_ref().is_some_and(|edit| edit.is_new));
        rt.frame(0.016);
        assert!(rt.find("edit-text").is_some(), "editor renders");
        rt.click("edit-type");
        rt.click("edit-type-markdown");
        assert_eq!(rt.state.ui.edit.as_ref().unwrap().editor_type, "markdown");
        assert!(
            !rt.state.ui.edit.as_ref().unwrap().type_open,
            "dropdown closes after picking a type"
        );
        rt.state
            .ui
            .edit
            .as_mut()
            .unwrap()
            .text
            .replace_text("# 新条目\n\n内容示例");
        rt.frame(0.016);
        assert!(
            rt.find("edit-preview").is_some(),
            "markdown split preview renders"
        );
        rt.click("edit-save");
        assert_eq!(rt.state.view, crate::state::View::Clipboard);
        assert!(rt.state.ui.edit.is_none());
        assert!(
            rt.state
                .app
                .items
                .iter()
                .any(|item| item.full_text.contains("新条目")),
            "saved entry shows up in the list"
        );
    }

    #[test]
    fn edit_toolbar_transforms_and_find_replace_work() {
        let mut rt = boot(false);
        apply_scene(&mut rt.state, "fixtures");
        rt.frame(0.0);
        rt.click("search-new-item");
        rt.frame(0.016);
        rt.state
            .ui
            .edit
            .as_mut()
            .unwrap()
            .text
            .replace_text("  {\"a\":1}  ");
        rt.frame(0.016);
        rt.click("edit-json");
        assert_eq!(
            rt.state.ui.edit.as_ref().unwrap().text.text,
            "{\n  \"a\": 1\n}"
        );
        rt.click("edit-find");
        assert!(rt.state.ui.edit.as_ref().unwrap().find_open);
        rt.state
            .ui
            .edit
            .as_mut()
            .unwrap()
            .find
            .replace_text("\"a\"");
        rt.state
            .ui
            .edit
            .as_mut()
            .unwrap()
            .replace
            .replace_text("\"b\"");
        rt.frame(0.016);
        rt.click("edit-replace-all");
        assert!(
            rt.state
                .ui
                .edit
                .as_ref()
                .unwrap()
                .text
                .text
                .contains("\"b\"")
        );
        rt.state
            .ui
            .edit
            .as_mut()
            .unwrap()
            .text
            .replace_text("  a   b  \n\n c ");
        rt.frame(0.016);
        rt.click("edit-trim");
        assert_eq!(rt.state.ui.edit.as_ref().unwrap().text.text, "a b\nc");
        rt.state
            .ui
            .edit
            .as_mut()
            .unwrap()
            .text
            .replace_text("see https://example.com/x and https://example.org/y");
        rt.frame(0.016);
        rt.click("edit-extract");
        assert_eq!(
            rt.state.ui.edit.as_ref().unwrap().text.text,
            "https://example.com/x\nhttps://example.org/y"
        );
        rt.state.app.settings.edit_auto_save = false;
        press(&mut rt, rune::KeyEvent::from(rune::Key::Escape));
        assert_eq!(rt.state.view, crate::state::View::Clipboard);
        assert!(rt.state.ui.edit.is_none());
    }

    #[test]
    fn emoji_panel_tabs_keyboard_and_search() {
        let mut rt = boot(false);
        apply_scene(&mut rt.state, "fixtures");
        rt.state.app.settings.emoji_panel_enabled = true;
        rt.frame(0.0);
        rt.click("titlebar-emoji");
        assert_eq!(rt.state.view, crate::state::View::Emoji);
        rt.frame(0.016);
        assert!(rt.find("emoji-view").is_some());
        rt.click("emoji-tab-1");
        assert_eq!(rt.state.ui.emoji.tab, 1);
        assert_eq!(rt.state.ui.emoji.category, 1);
        rt.click("emoji-tab-2");
        assert_eq!(rt.state.ui.emoji.tab, 2);
        rt.click("emoji-cat-1");
        assert_eq!(rt.state.ui.emoji.category, 1);
        rt.click("emoji-tab-0");
        rt.click("emoji-cat-1");
        rt.frame(0.016);
        assert_eq!(rt.state.ui.emoji.selected, 0);
        press(&mut rt, rune::KeyEvent::from(rune::Key::Down));
        assert!(
            rt.state.ui.emoji.selected > 0,
            "arrow keys move the emoji selection"
        );
        press(&mut rt, rune::KeyEvent::from(rune::Key::Escape));
        assert_eq!(rt.state.view, crate::state::View::Clipboard);

        let mut st = test_state();
        st.ui.emoji.query.replace_text("smile");
        let (entries, _) = crate::views::emoji::entries_for(&st, 6);
        assert!(!entries.is_empty(), "english keyword search matches emoji");
        assert!(entries.iter().all(|entry| entry.matches("smile")));
    }

    #[test]
    fn transfer_view_renders_rows_and_confirms_delete() {
        let mut rt = boot(false);
        apply_scene(&mut rt.state, "fixtures");
        rt.state.app.transfer_filter_active = true;
        rt.state.app.transfer_entries = crate::views::transfer::demo_entries();
        rt.frame(0.0);
        assert!(rt.find("transfer-view").is_some());
        let hash = rt.state.app.transfer_entries[0].entry.hash.clone();
        let id = crate::actions::transfer_id_for_hash(&hash);
        let open_key = format!("transfer-open-{id}");
        rt.click(open_key.as_str());
        assert_eq!(rt.state.ui.transfer_selected, vec![hash.clone()]);
        let pin_key = format!("transfer-action-{id}-1");
        rt.click(pin_key.as_str());
        assert!(rt.state.app.pending_transfer_pin_updates.contains(&hash));
        let labels: Vec<String> = crate::actions::transfer_menu(&rt.state, id, false, false, false)
            .into_iter()
            .filter_map(|entry| match entry {
                crate::actions::MenuEntry::Item(item) => Some(item.label),
                crate::actions::MenuEntry::Separator => None,
            })
            .collect();
        assert!(
            labels.contains(
                &clippi_core::core::i18n_keys::I18nKey::DownloadTransfer
                    .text()
                    .to_owned()
            )
        );
        assert!(
            labels.contains(
                &clippi_core::core::i18n_keys::I18nKey::RemoveFromTransfer
                    .text()
                    .to_owned()
            )
        );
        rt.update(|s, tx| {
            crate::actions::dispatch(s, crate::actions::Action::DeleteTransfer, Some(id), tx);
        });
        assert!(matches!(
            rt.state.ui.panel,
            Some(crate::state::Panel::Confirm(_))
        ));
        rt.frame(0.05);
        press(&mut rt, rune::KeyEvent::from(rune::Key::Enter));
        assert!(rt.state.ui.panel.is_none());
        assert!(rt.state.ui.transfer_selected.is_empty());
        assert!(
            rt.state
                .app
                .pending_transfer_commands
                .iter()
                .any(|command| matches!(
                    command,
                    clippi_core::services::transfer_station::TransferCommand::Delete { .. }
                ))
        );
    }

    #[test]
    fn preview_overlay_opens_with_ctrl_p_zooms_and_esc_closes() {
        let mut rt = boot(false);
        apply_scene(&mut rt.state, "fixtures");
        rt.frame(0.0);
        rt.click("item-1");
        let ctrl_p = rune::KeyEvent {
            key: rune::Key::Text("p".to_owned()),
            mods: rune::Mods {
                cmd: true,
                ctrl: true,
                ..rune::Mods::NONE
            },
        };
        press(&mut rt, ctrl_p.clone());
        assert_eq!(rt.state.ui.preview_id, Some(1));
        rt.frame(0.016);
        assert!(rt.find("preview-panel").is_some());
        assert!(rt.find("preview-copy").is_some());
        assert!(rt.find("preview-text").is_some());
        press(&mut rt, rune::KeyEvent::from(rune::Key::Escape));
        assert!(rt.state.ui.preview_id.is_none());
        // 图片条目：缩放按钮更新 preview_zoom 并夹在 0.25–8。
        rt.state.ui.preview_id = Some(8);
        rt.state.ui.preview_zoom = 1.0;
        rt.frame(0.016);
        assert!(rt.find("preview-zoom-controls").is_some());
        rt.click("preview-zoom-in");
        assert!(rt.state.ui.preview_zoom > 1.0);
        rt.click("preview-zoom-reset");
        assert!((rt.state.ui.preview_zoom - 1.0).abs() < 1e-6);
        rt.click("preview-close");
        assert!(rt.state.ui.preview_id.is_none());
        let _ = ctrl_p;
    }

    #[test]
    fn tag_sidebar_shows_pinned_and_toggles_the_filter() {
        use clippi_core::core::types::TagInfo;
        let mut rt = boot(false);
        apply_scene(&mut rt.state, "fixtures");
        rt.state.app.tags = vec![
            TagInfo {
                id: 11,
                uid: "u11".into(),
                name: "工作".into(),
                color: "#3B82F6".into(),
                updated_at: String::new(),
            },
            TagInfo {
                id: 12,
                uid: "u12".into(),
                name: "私人".into(),
                color: "#22C55E".into(),
                updated_at: String::new(),
            },
        ];
        rt.state.app.settings.pinned_tag_ids = vec![11];
        rt.frame(0.0);
        assert!(rt.find("tag-sidebar").is_some());
        assert!(rt.find("sidebar-tag-11").is_some());
        assert!(rt.find("sidebar-tag-12").is_none());
        rt.click("sidebar-tag-11");
        assert!(rt.state.app.filters.tag_ids.contains(&11));
    }

    #[test]
    fn settings_tabs_switch_and_controls_persist() {
        let mut rt = boot_tall();
        rt.frame(0.0);
        rt.click("titlebar-settings");
        assert_eq!(rt.state.view, View::Settings);
        rt.frame(0.016);
        assert!(rt.find("settings-view").is_some());
        assert!(rt.find("settings-general").is_some());
        rt.click("settings-tab-1");
        rt.frame(0.016);
        assert_eq!(rt.state.ui.settings_tab, 1);
        assert!(rt.find("settings-clips").is_some());
        let before = rt.state.app.settings.confirm_delete;
        rt.click("set-confirm-delete");
        assert_eq!(rt.state.app.settings.confirm_delete, !before);
        rt.click("set-confirm-delete");
        rt.click("settings-tab-0");
        rt.frame(0.016);
        rt.click("set-theme-dark");
        assert_eq!(rt.state.app.settings.theme, "dark");
        assert!(rt.state.theme.dark, "theme applies immediately");
        rt.click("set-theme-light");
        assert!(!rt.state.theme.dark);
        // 语言切换即时生效：共享 i18n 引擎换到 English，再切回中文。
        rt.click("set-language-en");
        rt.frame(0.016);
        assert_eq!(
            clippi_core::core::i18n_keys::I18nKey::SettingsTitle.text(),
            "Settings"
        );
        rt.click("set-language-system");
        rt.frame(0.016);
        rt.click("settings-tab-2");
        rt.frame(0.016);
        assert!(rt.find("settings-keys").is_some());
        rt.click("settings-tab-3");
        rt.frame(0.016);
        assert!(rt.find("settings-data").is_some());
        rt.click("settings-tab-4");
        rt.frame(0.016);
        assert!(rt.find("settings-sync").is_some());
        rt.click("backend-add-local-action");
        assert_eq!(rt.state.app.settings.sync_backends.len(), 1);
        rt.click("settings-tab-5");
        rt.frame(0.016);
        assert!(rt.find("settings-about").is_some());
        let first_version = clippi_core::core::changelog::versions()[0].version;
        let key = format!("changelog-{first_version}");
        rt.click(key.as_str());
        rt.frame(0.016);
        assert_eq!(rt.state.ui.changelog_detail.as_deref(), Some(first_version));
        assert!(rt.find("changelog-detail").is_some());
        press(&mut rt, rune::KeyEvent::from(rune::Key::Escape));
        assert!(rt.state.ui.changelog_detail.is_none());
        press(&mut rt, rune::KeyEvent::from(rune::Key::Escape));
        assert_eq!(rt.state.view, View::Clipboard);
    }

    #[test]
    fn clear_data_requires_two_held_confirmations() {
        let mut rt = boot_tall();
        apply_scene(&mut rt.state, "fixtures");
        rt.state.open_settings_tab(3);
        rt.frame(0.0);
        rt.click("clear-data-open");
        match &rt.state.ui.panel {
            Some(crate::state::Panel::Confirm(confirm)) => {
                assert_eq!(confirm.hold_seconds, 5);
                assert!(matches!(
                    confirm.action,
                    crate::state::ConfirmAction::ClearData { step: 1 }
                ));
            }
            _ => panic!("expected clear data confirm"),
        }
        // 冷静期没走完，Enter 不放行。
        rt.frame(0.1);
        press(&mut rt, rune::KeyEvent::from(rune::Key::Enter));
        assert!(matches!(
            rt.state.ui.panel,
            Some(crate::state::Panel::Confirm(_))
        ));
        // 走完第一步冷静期：确认后进入第二步并重新计时（仍是 Confirm）。
        for _ in 0..30 {
            rt.frame(0.2);
        }
        press(&mut rt, rune::KeyEvent::from(rune::Key::Enter));
        match &rt.state.ui.panel {
            Some(crate::state::Panel::Confirm(confirm)) => {
                assert!(matches!(
                    confirm.action,
                    crate::state::ConfirmAction::ClearData { step: 2 }
                ));
                assert_eq!(confirm.hold_seconds, 5);
                assert!(rt.state.ui.hold_left > 0, "second step resets the hold");
            }
            _ => panic!("expected step 2 confirm"),
        }
    }

    #[test]
    fn quick_view_keys_navigate_and_escape_returns_to_clipboard() {
        let mut rt = boot(false);
        apply_scene(&mut rt.state, "fixtures");
        rt.state.view = View::Quick;
        rt.state.select_single(1);
        rt.frame(0.0);
        assert!(rt.find("quick-view").is_some());
        assert!(rt.find("titlebar").is_none(), "quick view has no titlebar");
        press(&mut rt, rune::KeyEvent::from(rune::Key::Down));
        assert_eq!(rt.state.ui.selected_ids, vec![2]);
        press(&mut rt, rune::KeyEvent::from(rune::Key::Up));
        assert_eq!(rt.state.ui.selected_ids, vec![1]);
        press(&mut rt, rune::KeyEvent::from(rune::Key::Escape));
        assert_eq!(rt.state.view, View::Clipboard);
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
