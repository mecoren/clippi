//! 列表：虚拟化行（`virtual_rows`）、空态、加载失败态（重试）。

use std::borrow::Cow;

use clippi_core::core::i18n_keys::I18nKey;
use rune::{El, GrowthSpec, ScrollSpec, Tx, col, el, row, text};

use crate::state::State;
use crate::theme::{Palette, Typography, radius, space};
use crate::ui::{self, icons};
use crate::views::card;

pub fn view(s: &State, p: &Palette, t: &Typography) -> El {
    if let Some(error) = &s.app.load_error {
        return load_error(s, p, t, error);
    }
    if s.app.items.is_empty() {
        return empty_state(p, t);
    }
    let count = s.app.items.len();
    let estimate = card::estimated_row_height(&s.app.settings.card_height_mode, s.theme.scale);
    let rows = col()
        .key("list-rows")
        .w_full()
        .growth(GrowthSpec::default())
        .px(8.0)
        .pt(2.0)
        .pb(8.0)
        .virtual_rows(
            count,
            estimate,
            |s: &State, i| Cow::Owned(format!("item-{}", s.app.items[i].id)),
            |s: &State, i| card::view(s, i),
        );
    col()
        .key("list-viewport")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .scroll_edge_fade(12.0)
        .child(rows)
}

fn empty_state(p: &Palette, t: &Typography) -> El {
    col()
        .key("list-empty")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(space::MD)
        .center()
        .child(
            el().size(44.0, 44.0)
                .radius(radius::PILL)
                .fill(p.glass)
                .border(1.0, p.glass_rim)
                .center()
                .child(ui::glyph(&icons::ARCHIVE, 20.0, p.titanium_2)),
        )
        .child(ui::label(I18nKey::ListNoItems.text(), t.base_medium, p.ink))
        .child(ui::label(I18nKey::ListEmptyHint.text(), t.body, p.titanium))
        .child(ui::glyph(&icons::SEARCH, 1.0, p.air).a11y_hidden())
}

fn load_error(s: &State, p: &Palette, t: &Typography, error: &str) -> El {
    let _ = s;
    col()
        .key("list-error")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(space::SM)
        .center()
        .px(space::XL)
        .child(ui::label(
            I18nKey::ListLoadFailed.text(),
            t.base_medium,
            p.ember,
        ))
        .child(
            text(error.to_owned())
                .font(t.caption)
                .color(p.titanium_2)
                .wrap()
                .max_w(280.0),
        )
        .child(
            row()
                .key("list-retry")
                .role("button")
                .label(I18nKey::ListLoadFailedRetry.text().to_owned())
                .focusable(true)
                .h(26.0)
                .px(12.0)
                .radius(radius::PILL)
                .center()
                .fill(p.accent_soft())
                .hover_fill(p.accent_soft())
                .press_fill(p.press)
                .on_press(|s: &mut State, _tx: &mut Tx| s.app.reload_items())
                .child(ui::label(
                    I18nKey::ListLoadFailedRetry.text(),
                    t.body_medium,
                    p.accent,
                )),
        )
}
