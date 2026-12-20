//! 标题栏：Logo 区（应用名 + 条目计数，整条可拖拽窗口）+ 右侧动作圆钮。
//!
//! 按钮顺序与显示条件对齐 gpui 壳 `ui/titlebar.rs`：表情面板、热键项目、传输站、收藏、固定、设置。

use clippi_core::core::channel;
use clippi_core::core::i18n_keys::I18nKey;
use rune::{El, Tx, el, row, text};

use crate::state::{State, View};
use crate::theme::{Palette, Typography};
use crate::ui::{self, icons};

pub fn view(s: &State, p: &Palette, t: &Typography) -> El {
    let settings = &s.app.settings;
    let count = I18nKey::TitlebarItemCount.fmt(&[&s.app.total_item_count.to_string()]);
    let favorites_active = s.app.filters.is_favorites_active();
    let hotkeys_active = s.app.filters.is_hotkeys_active();

    let mut buttons = row().key("titlebar-actions").gap(4.0).center_y();

    if settings.emoji_panel_enabled {
        let active = s.view == View::Emoji;
        buttons = buttons.child(ui::glass_round_button(
            p,
            "titlebar-emoji",
            &icons::FACE_SMILE,
            I18nKey::EmojiPanel.text(),
            active,
            p.accent,
            |s: &mut State, _tx: &mut Tx| {
                s.view = if s.view == View::Emoji {
                    View::Clipboard
                } else {
                    View::Emoji
                };
            },
        ));
    }
    if hotkeys_active || s.app.has_hotkey_items {
        buttons = buttons.child(ui::glass_round_button(
            p,
            "titlebar-hotkeys",
            &icons::KEYBOARD,
            I18nKey::TitlebarTooltipHotkeys.text(),
            hotkeys_active,
            p.accent,
            |s: &mut State, _tx: &mut Tx| s.app.toggle_hotkeys_filter(),
        ));
    }
    if settings.transfer_station_enabled {
        let active = s.app.transfer_filter_active;
        buttons = buttons.child(ui::glass_round_button(
            p,
            "titlebar-transfer",
            &icons::CLOUD,
            I18nKey::TransferStation.text(),
            active,
            p.accent,
            |s: &mut State, _tx: &mut Tx| {
                s.app.toggle_transfer_filter();
            },
        ));
    }
    if favorites_active || s.app.has_favorite_items {
        let (ic, tip) = if favorites_active {
            (
                &icons::STAR_FILLED,
                I18nKey::TitlebarTooltipFavorites.text(),
            )
        } else {
            (&icons::STAR, I18nKey::TitlebarTooltipFavorites.text())
        };
        buttons = buttons.child(ui::glass_round_button(
            p,
            "titlebar-favorites",
            ic,
            tip,
            favorites_active,
            p.fav,
            |s: &mut State, _tx: &mut Tx| s.app.toggle_favorites_filter(),
        ));
    }
    let pin_tip = if s.pinned {
        I18nKey::TitlebarTooltipUnpin.text()
    } else {
        I18nKey::TitlebarTooltipPin.text()
    };
    buttons = buttons.child(ui::glass_round_button(
        p,
        "titlebar-pin",
        &icons::PIN,
        pin_tip,
        s.pinned,
        p.accent,
        |s: &mut State, _tx: &mut Tx| s.pinned = !s.pinned,
    ));
    let settings_active = s.view == View::Settings;
    buttons = buttons.child(ui::glass_round_button(
        p,
        "titlebar-settings",
        &icons::SETTINGS,
        I18nKey::SettingsTitle.text(),
        settings_active,
        p.accent,
        |s: &mut State, _tx: &mut Tx| {
            s.view = if s.view == View::Settings {
                View::Clipboard
            } else {
                View::Settings
            };
        },
    ));

    row()
        .key("titlebar")
        .w_full()
        .h(crate::TITLEBAR_HEIGHT)
        .px(12.0)
        .gap(8.0)
        .center_y()
        .window_drag()
        .child(
            row()
                .key("titlebar-identity")
                .gap(8.0)
                .center_y()
                .child(el().size(20.0, 20.0).radius(6.0).fill(p.accent))
                .child(
                    text(channel::display_name())
                        .font(t.body_medium)
                        .color(p.titanium),
                )
                .child(text(count).font(t.caption).color(p.titanium_2)),
        )
        .child(el().grow(1.0))
        .child(buttons)
}
