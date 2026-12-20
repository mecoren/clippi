//! 视图层：主窗口壳（标题栏 / 搜索框 / 筛选条 / 列表 / 底栏 / 提示）与视图路由。
//!
//! 主窗口内切换的视图（设置 / 编辑 / Emoji）都在这一层路由；阶段 2 先落剪贴板主页，
//! 其余视图在阶段 4（编辑 / Emoji）与阶段 6（设置）接入，当前渲染占位标题。

pub mod bottom_bar;
pub mod card;
pub mod filter_bar;
pub mod fixture;
pub mod gallery;
pub mod list;
pub mod panels;
pub mod search_box;
pub mod titlebar;
pub mod toast;

use clippi_core::core::i18n_keys::I18nKey;
use rune::{Cx, El, col, text};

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
    let mut root = col()
        .key("root")
        .w_full()
        .h_full()
        .fill(p.air)
        .child(titlebar::view(s, p, t));
    root = match s.view {
        View::Clipboard => root
            .child(clipboard_view(s, p, t, window_width))
            .child(bottom_bar::view(s, p, t)),
        View::Gallery => root.child(gallery::view(s)),
        View::Settings => root.child(stub_view(p, t, I18nKey::SettingsTitle.text())),
        View::Edit => root.child(stub_view(p, t, I18nKey::EditPanelTitle.text())),
        View::Emoji => root.child(stub_view(p, t, I18nKey::EmojiPanel.text())),
    };
    if let Some(layer) = panels::view(s, p, t, window_width) {
        root = root.child(layer);
    }
    if s.toast.is_some() {
        root = root.child(toast::view(s, p, t));
    }
    root
}

fn clipboard_view(s: &State, p: &Palette, t: &Typography, window_width: f32) -> El {
    col()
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
        .child(search_box::view(s, p, t))
        .child(filter_bar::view(s, p, t, window_width))
        .child(list::view(s, p, t))
}

fn stub_view(p: &Palette, t: &Typography, title: &str) -> El {
    col()
        .key("view-stub")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .center()
        .child(text(title.to_owned()).font(t.title).color(p.titanium))
}
