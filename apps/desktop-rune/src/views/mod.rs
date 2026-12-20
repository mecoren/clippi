//! 视图层：主窗口壳（标题栏 / 搜索框 / 筛选条 / 列表 / 底栏 / 提示）与视图路由。
//!
//! 主窗口内切换的视图（设置 / 编辑 / Emoji）都在这一层路由；阶段 2 先落剪贴板主页，
//! 其余视图在阶段 4（编辑 / Emoji）与阶段 6（设置）接入，当前渲染占位标题。

pub mod bottom_bar;
pub mod card;
pub mod edit;
pub mod emoji;
pub mod filter_bar;
pub mod fixture;
pub mod gallery;
pub mod list;
pub mod panels;
pub mod preview;
pub mod search_box;
pub mod settings;
pub mod sidebar;
pub mod titlebar;
pub mod toast;
pub mod transfer;

use clippi_core::core::i18n_keys::I18nKey;
use rune::{Cx, El, col};

use crate::state::{State, View};
use crate::theme::{Palette, Typography};

/// 一个无头场景：名字 + 把状态改到该场景形态。
pub type Scene = (&'static str, fn(&mut State));

/// 无头场景：亮/暗/大字号、空态、加载失败、设计令牌预览页。
pub const SCENES: &[Scene] = &[
    ("light", |s| {
        s.app.settings.theme = "light".to_owned();
        s.refresh_theme();
    }),
    ("dark", |s| {
        s.app.settings.theme = "dark".to_owned();
        s.refresh_theme();
    }),
    ("large", |s| {
        s.app.settings.theme = "light".to_owned();
        s.app.settings.font_size_scale = Some(1.30);
        s.refresh_theme();
    }),
    ("fixtures", |s| {
        s.app.settings.theme = "light".to_owned();
        s.refresh_theme();
        s.app.items = fixture::demo_items();
        s.app.total_item_count = s.app.items.len() as u32;
        s.app.has_favorite_items = true;
    }),
    ("menu", |s| {
        s.app.settings.theme = "light".to_owned();
        s.refresh_theme();
        s.app.items = fixture::demo_items();
        s.ui.panel = Some(crate::state::Panel::Menu {
            items: crate::actions::clean_menu(),
            x: 90.0,
            y: 150.0,
            target: Some(1),
        });
    }),
    ("confirm", |s| {
        s.app.settings.theme = "light".to_owned();
        s.refresh_theme();
        s.app.items = fixture::demo_items();
        s.open_confirm(crate::state::Confirm {
            title: I18nKey::ConfirmDeleteSingleTitle.text().to_owned(),
            message: I18nKey::ConfirmDeleteSingleMsg.text().to_owned(),
            confirm_label: I18nKey::ConfirmDeleteLabel.text().to_owned(),
            danger: true,
            hold_seconds: 0,
            started_at: None,
            action: crate::state::ConfirmAction::Delete { ids: vec![1] },
        });
    }),
    ("gallery", |s| {
        s.app.settings.theme = "light".to_owned();
        s.refresh_theme();
        s.view = View::Gallery;
    }),
    ("edit", |s| {
        s.app.settings.theme = "light".to_owned();
        s.refresh_theme();
        s.open_new_entry();
        if let Some(edit) = s.ui.edit.as_mut() {
            edit.editor_type = "markdown".to_owned();
            edit.text.replace_text(
                "# 发布说明

- 修复 **搜索** 去抖
- 新增 `Transfer` 视图

> 示例文本，仅用于界面预览",
            );
            edit.find_open = true;
        }
    }),
    ("emoji", |s| {
        s.app.settings.theme = "light".to_owned();
        s.refresh_theme();
        s.view = View::Emoji;
        s.ui.emoji.tab = 0;
        s.ui.emoji.category = 1;
        s.app.settings.recent_emojis = vec!["😀".to_owned(), "🎉".to_owned(), "👍".to_owned()];
    }),
    ("transfer", |s| {
        s.app.settings.theme = "light".to_owned();
        s.app.settings.transfer_station_enabled = true;
        s.refresh_theme();
        s.app.transfer_filter_active = true;
        s.app.has_transfer_files = true;
        s.app.transfer_entries = transfer::demo_entries();
    }),
    ("settings", |s| {
        s.app.settings.theme = "light".to_owned();
        s.refresh_theme();
        s.open_settings_tab(0);
    }),
    ("settings-clips", |s| {
        s.app.settings.theme = "light".to_owned();
        s.refresh_theme();
        s.open_settings_tab(1);
    }),
    ("settings-keys", |s| {
        s.app.settings.theme = "light".to_owned();
        s.refresh_theme();
        s.open_settings_tab(2);
    }),
    ("settings-data", |s| {
        s.app.settings.theme = "light".to_owned();
        s.refresh_theme();
        s.open_settings_tab(3);
    }),
    ("settings-sync", |s| {
        s.app.settings.theme = "light".to_owned();
        s.refresh_theme();
        s.open_settings_tab(4);
    }),
    ("settings-about", |s| {
        s.app.settings.theme = "light".to_owned();
        s.refresh_theme();
        s.open_settings_tab(5);
    }),
    ("preview", |s| {
        s.app.settings.theme = "light".to_owned();
        s.refresh_theme();
        s.app.items = fixture::demo_items();
        s.app.total_item_count = s.app.items.len() as u32;
        s.ui.preview_id = Some(1);
    }),
    ("quick", |s| {
        s.app.settings.theme = "light".to_owned();
        s.refresh_theme();
        s.app.items = fixture::demo_items();
        s.app.total_item_count = s.app.items.len() as u32;
        s.view = View::Quick;
        s.select_single(1);
    }),
    ("empty", |s| {
        s.app.settings.theme = "light".to_owned();
        s.refresh_theme();
        s.app.items.clear();
        s.app.total_item_count = 0;
    }),
    ("error", |s| {
        s.app.settings.theme = "light".to_owned();
        s.refresh_theme();
        s.app.items.clear();
        s.app.load_error = Some("database is locked".to_owned());
    }),
];

pub fn view(s: &State, cx: &mut Cx<State>) -> El {
    let p = &s.theme.palette;
    let t = &s.theme.typography;
    let window_width = cx.window_width();
    let mut root = col().key("root").w_full().h_full().fill(p.air);
    if s.view != View::Quick {
        root = root.child(titlebar::view(s, p, t));
    }
    root = match s.view {
        View::Clipboard => root
            .child(clipboard_view(s, p, t, window_width))
            .child(bottom_bar::view(s, p, t)),
        View::Quick => root.child(quick_view(s, p, t)),
        View::Gallery => root.child(gallery::view(s)),
        View::Settings => root.child(settings::view(s, p, t, window_width)),
        View::Edit => root.child(edit::view(s, p, t, window_width)),
        View::Emoji => root.child(emoji::view(s, p, t, window_width)),
    };
    if let Some(layer) = preview::view(s, p, t, window_width) {
        root = root.child(layer);
    }
    if let Some(layer) = panels::view(s, p, t, window_width) {
        root = root.child(layer);
    }
    if s.toast.is_some() {
        root = root.child(toast::view(s, p, t));
    }
    root
}

/// 快速粘贴视图：搜索框 + 列表（紧凑布局，无标题栏 / 筛选条 / 底栏）。
fn quick_view(s: &State, p: &Palette, t: &Typography) -> El {
    col()
        .key("quick-view")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .fill(p.air)
        .pt(6.0)
        .child(search_box::view(s, p, t))
        .child(list::view(s, p, t))
}

fn clipboard_view(s: &State, p: &Palette, t: &Typography, window_width: f32) -> El {
    let mut view = col()
        .key("clipboard-view")
        .role("list")
        .label("clipboard")
        .focusable(true)
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        // 焦点在剪贴板视图上时，按键走元素自己的 on_key（列表快捷键 / Alt 组合 / Esc 链）；
        // 真实窗口里焦点控件没消费的按键还会落到 `AppSpec::on_key`（同一个处理函数）。
        .on_key(|s: &mut State, key: &rune::KeyEvent, tx: &mut rune::Tx| {
            crate::state::on_key(s, key, tx)
        })
        .child(search_box::view(s, p, t));
    if s.app.transfer_filter_active {
        // 传输站视图：搜索框 + 清单列表（不显示类型筛选条与标签侧栏，与 gpui 壳一致）。
        return view.child(transfer::view(s, p, t));
    }
    view = view.child(filter_bar::view(s, p, t, window_width));
    if let Some(strip) = sidebar::view(s, p, t) {
        view = view.child(strip);
    }
    view.child(list::view(s, p, t))
}
