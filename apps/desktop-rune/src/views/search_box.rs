//! 搜索框：玻璃输入条（放大镜 + 输入框）+ 右侧「新建条目」圆钮。
//!
//! 输入缓冲在 `state::UiState.search`，150ms 去抖后由 `state::poll` 写入 `app.set_keyword`。

use clippi_core::core::i18n_keys::I18nKey;
use rune::{El, Tx, el, row, text_input};

use crate::state::State;
use crate::theme::{Palette, Typography, radius};
use crate::ui::{self, SEARCH_HEIGHT, icons};

/// 搜索框左侧放大镜尺寸。
pub const SEARCH_ICON: f32 = 14.0;

pub fn view(s: &State, p: &Palette, t: &Typography) -> El {
    let placeholder = I18nKey::SearchPlaceholderFull.text();
    let input = text_input(&s.ui.search, t.body)
        .key("search-input")
        .role("searchbox")
        .label(placeholder.to_owned())
        .grow(1.0)
        .min_w(0.0)
        .h(SEARCH_HEIGHT)
        .color(p.ink)
        .on_edit(|s: &mut State| &mut s.ui.search);

    let new_entry = el()
        .key("search-new-item")
        .role("button")
        .label(I18nKey::EditNewItem.text().to_owned())
        .help(I18nKey::EditNewItem.text().to_owned())
        .focusable(true)
        .size(SEARCH_HEIGHT, SEARCH_HEIGHT)
        .radius(radius::PILL)
        .center()
        .fill(p.primary_glass())
        .hover_fill(if p.dark {
            crate::theme::rgba(0xF1F2F6, 1.0)
        } else {
            crate::theme::rgba(0x111114, 0.94)
        })
        .press_fill(p.press)
        .on_press(|s: &mut State, _tx: &mut Tx| {
            s.open_new_entry();
        })
        .child(ui::glyph(&icons::PLUS, 16.0, p.on_primary_glass()));

    row()
        .key("search-row")
        .w_full()
        .px(12.0)
        .pt(2.0)
        .pb(6.0)
        .gap(6.0)
        .center_y()
        .child(
            row()
                .key("search-field")
                .grow(1.0)
                .min_w(0.0)
                .h(SEARCH_HEIGHT)
                .px(8.0)
                .gap(4.0)
                .center_y()
                .radius(radius::CARD)
                .fill(p.glass)
                .border(1.0, p.glass_rim)
                .child(ui::glyph(&icons::SEARCH, SEARCH_ICON, p.titanium_2))
                .child(input),
        )
        .child(new_entry)
}
