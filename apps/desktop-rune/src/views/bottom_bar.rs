//! 底栏：前台应用图标 + 名称 — 窗口标题（黑名单快捷按钮随确认对话框在阶段 3 接入）。

use clippi_core::core::i18n_keys::I18nKey;
use rune::{El, row, text};

use crate::state::State;
use crate::theme::{Palette, Typography};
use crate::ui::{self, BOTTOM_BAR_HEIGHT, icons};

pub fn view(s: &State, p: &Palette, t: &Typography) -> El {
    let has_app = !s.app.foreground_app_name.is_empty();
    let mut left = row().key("bottom-app").gap(6.0).center_y().child(ui::glyph(
        &icons::CONTACT,
        14.0,
        p.titanium_2,
    ));
    if has_app {
        left = left.child(
            text(s.app.foreground_app_name.clone())
                .font(t.body_medium)
                .color(p.titanium),
        );
        if !s.app.foreground_window_title.is_empty() {
            left = left.child(
                text(format!(" — {}", s.app.foreground_window_title))
                    .font(t.caption)
                    .color(p.titanium_2)
                    .truncate(),
            );
        }
    } else {
        left = left.child(
            text(I18nKey::BottomBarNoApp.text())
                .font(t.caption)
                .color(p.titanium_2),
        );
    }
    row()
        .key("bottom-bar")
        .w_full()
        .h(BOTTOM_BAR_HEIGHT)
        .px(12.0)
        .center_y()
        .justify_between()
        .child(left)
}
